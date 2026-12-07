//! Point tracking (AE Tracker: Track Motion / Stabilize Motion). A square feature is matched
//! frame to frame inside a search area by zero-mean sum of squared differences, coarse on half
//! resolution then exact, with a sub-pixel fit. The app feeds decoded grey frames.
use crate::anim::Prop;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A tracked point on a layer. Positions are layer pixels from the layer's center (like mask
/// points), keyed in comp time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: Uuid,
    pub name: String,
    /// half the feature box, source pixels
    pub feature: f64,
    /// half the search box, source pixels
    pub search: f64,
    /// stop tracking when the match is less sure than this (0..1, AE "If confidence is below")
    #[serde(default = "default_min_confidence")]
    pub min_confidence: f64,
    pub x: Prop,
    pub y: Prop,
}

impl Track {
    pub fn new(name: String, x: f64, y: f64) -> Self {
        Track { id: Uuid::new_v4(), name, feature: 16.0, search: 48.0, min_confidence: default_min_confidence(), x: Prop::new(x), y: Prop::new(y) }
    }
}

fn default_min_confidence() -> f64 {
    0.7
}

/// A grey frame, row by row.
pub struct Gray<'a> {
    pub w: usize,
    pub h: usize,
    pub px: &'a [u8],
}

impl Gray<'_> {
    fn at(&self, x: isize, y: isize) -> f32 {
        let (x, y) = (x.clamp(0, self.w as isize - 1) as usize, y.clamp(0, self.h as isize - 1) as usize);
        self.px[y * self.w + x] as f32
    }
}

/// Feature patch around (cx, cy): values minus their mean.
pub fn patch(img: &Gray, cx: f64, cy: f64, r: usize) -> Vec<f32> {
    let (cx, cy) = (cx.round() as isize, cy.round() as isize);
    let r = r as isize;
    let mut v: Vec<f32> = Vec::with_capacity(((2 * r + 1) * (2 * r + 1)) as usize);
    for y in -r..=r {
        for x in -r..=r {
            v.push(img.at(cx + x, cy + y));
        }
    }
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    v.iter_mut().for_each(|p| *p -= mean);
    v
}

fn ssd(img: &Gray, cx: isize, cy: isize, r: isize, tpl: &[f32], step: isize) -> f32 {
    // mean of the candidate (sampled the same way) so a brightness change doesn't throw the match
    let mut mean = 0.0;
    let mut n = 0.0;
    for y in (-r..=r).step_by(step as usize) {
        for x in (-r..=r).step_by(step as usize) {
            mean += img.at(cx + x, cy + y);
            n += 1.0;
        }
    }
    mean /= n;
    let side = 2 * r + 1;
    let mut e = 0.0;
    for y in (-r..=r).step_by(step as usize) {
        for x in (-r..=r).step_by(step as usize) {
            let t = tpl[((y + r) * side + (x + r)) as usize];
            let d = img.at(cx + x, cy + y) - mean - t;
            e += d * d;
        }
    }
    e
}

/// How alike the patch at (cx, cy) is to `tpl`, -1..1 (1 = same; normalized cross-correlation,
/// so a brightness or contrast change doesn't lower it but a different feature does).
pub fn confidence(img: &Gray, tpl: &[f32], r: usize, cx: f64, cy: f64) -> f32 {
    let c = patch(img, cx, cy, r);
    let (mut ct, mut cc, mut tt) = (0.0f32, 0.0f32, 0.0f32);
    for (a, b) in c.iter().zip(tpl) {
        ct += a * b;
        cc += a * a;
        tt += b * b;
    }
    if cc < 1e-3 || tt < 1e-3 { 0.0 } else { ct / (cc * tt).sqrt() }
}

/// Where the feature `tpl` (radius `r`, centered on `from`) moved to in `img`, searching `search`
/// pixels around `from`. Returns the new center with sub-pixel precision.
pub fn find(img: &Gray, tpl: &[f32], r: usize, from: (f64, f64), search: usize) -> (f64, f64) {
    let (fx, fy) = (from.0.round() as isize, from.1.round() as isize);
    let (r, s) = (r as isize, search as isize);
    // coarse: every 2nd position, every 2nd pixel
    let mut best = (f32::MAX, fx, fy);
    for dy in (-s..=s).step_by(2) {
        for dx in (-s..=s).step_by(2) {
            let e = ssd(img, fx + dx, fy + dy, r, tpl, 2);
            if e < best.0 {
                best = (e, fx + dx, fy + dy);
            }
        }
    }
    // fine: every position around the coarse best, every pixel
    let (cx, cy) = (best.1, best.2);
    let mut fine = (f32::MAX, cx, cy);
    let mut grid = [[0.0f32; 3]; 3];
    for dy in -2..=2 {
        for dx in -2..=2 {
            let e = ssd(img, cx + dx, cy + dy, r, tpl, 1);
            if e < fine.0 {
                fine = (e, cx + dx, cy + dy);
            }
        }
    }
    for (j, row) in grid.iter_mut().enumerate() {
        for (i, g) in row.iter_mut().enumerate() {
            *g = ssd(img, fine.1 + i as isize - 1, fine.2 + j as isize - 1, r, tpl, 1);
        }
    }
    // parabola through the three errors on each axis
    let sub = |a: f32, b: f32, c: f32| {
        let d = a - 2.0 * b + c;
        if d.abs() < 1e-6 { 0.0 } else { ((a - c) / (2.0 * d)).clamp(-0.5, 0.5) as f64 }
    };
    (fine.1 as f64 + sub(grid[1][0], grid[1][1], grid[1][2]), fine.2 as f64 + sub(grid[0][1], grid[1][1], grid[2][1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bright 9×9 square with a dark dot on a textured background, at (x, y).
    fn frame(x: isize, y: isize) -> Vec<u8> {
        let (w, h) = (96usize, 96usize);
        let mut v = vec![0u8; w * h];
        for py in 0..h {
            for px in 0..w {
                v[py * w + px] = ((px * 7 + py * 13) % 40) as u8;
            }
        }
        for dy in -4..=4 {
            for dx in -4..=4 {
                let (px, py) = ((x + dx) as usize, (y + dy) as usize);
                v[py * w + px] = if dx == 1 && dy == -1 { 60 } else { 230 };
            }
        }
        v
    }

    #[test]
    fn follows_a_moving_square() {
        let f0 = frame(30, 40);
        let tpl = patch(&Gray { w: 96, h: 96, px: &f0 }, 30.0, 40.0, 8);
        let mut at = (30.0, 40.0);
        for (k, (x, y)) in [(33, 41), (37, 43), (42, 44), (46, 47)].into_iter().enumerate() {
            let f = frame(x, y);
            at = find(&Gray { w: 96, h: 96, px: &f }, &tpl, 8, at, 12);
            assert!((at.0 - x as f64).abs() < 0.6 && (at.1 - y as f64).abs() < 0.6, "frame {k}: {at:?} vs {x},{y}");
            assert!(confidence(&Gray { w: 96, h: 96, px: &f }, &tpl, 8, at.0, at.1) > 0.9);
        }
        // the square gone: the best match is poor
        let empty: Vec<u8> = (0..96 * 96).map(|i| ((i % 96 * 7 + i / 96 * 13) % 40) as u8).collect();
        let g = Gray { w: 96, h: 96, px: &empty };
        let lost = find(&g, &tpl, 8, at, 12);
        assert!(confidence(&g, &tpl, 8, lost.0, lost.1) < 0.6);
    }
}
