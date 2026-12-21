//! Motion-compensated in-between frames on the CPU: the phone's optical flow (the PC uses FFmpeg's
//! minterpolate). How each 16 px block moved between two frames is found on a small grey
//! pyramid, measured from the moment halfway between them so every block of the new frame gets a
//! motion (no holes). An in-between frame samples both pictures along that motion and blends
//! them, leaning on the nearer picture where the two disagree (things that appear or vanish).
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

const BLOCK: usize = 16;
const LEVELS: usize = 3;

/// The motion of every block, A → B, in pixels of the full frame, and both frames in grey.
pub struct Motion {
    cols: usize,
    rows: usize,
    v: Vec<[f32; 2]>,
    ga: Grey,
    gb: Grey,
}

/// One grey picture of the pyramid.
struct Grey {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Grey {
    fn of(rgba: &[u8], w: usize, h: usize) -> Grey {
        let px = rgba.as_chunks::<4>().0.iter().map(|p| ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8).collect();
        Grey { w, h, px }
    }

    fn half(&self) -> Grey {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let mut px = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let (x0, y0) = ((x * 2).min(self.w - 1), (y * 2).min(self.h - 1));
                let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
                let s = self.px[y0 * self.w + x0] as u32 + self.px[y0 * self.w + x1] as u32 + self.px[y1 * self.w + x0] as u32 + self.px[y1 * self.w + x1] as u32;
                px[y * w + x] = (s / 4) as u8;
            }
        }
        Grey { w, h, px }
    }

    #[inline]
    fn at(&self, x: isize, y: isize) -> i32 {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.px[y * self.w + x] as i32
    }
}

fn threads() -> usize {
    // one core is left for the app's own screen
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).saturating_sub(1).max(1)
}

/// Run `f(row, out_row)` over the rows of `out` (`row_len` items each) on several threads.
fn par_rows<T: Send>(out: &mut [T], row_len: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    let rows = out.len() / row_len.max(1);
    let per = rows.div_ceil(threads()).max(1);
    std::thread::scope(|s| {
        for (k, chunk) in out.chunks_mut(per * row_len).enumerate() {
            let f = &f;
            s.spawn(move || {
                for (i, row) in chunk.chunks_mut(row_len).enumerate() {
                    f(k * per + i, row);
                }
            });
        }
    });
}

/// How the blocks of `a` moved to `b` (both RGBA, `w` × `h`).
pub fn estimate(a: &[u8], b: &[u8], w: usize, h: usize) -> Motion {
    let mut pa = vec![Grey::of(a, w, h)];
    let mut pb = vec![Grey::of(b, w, h)];
    for _ in 1..LEVELS {
        let (na, nb) = (pa.last().expect("level").half(), pb.last().expect("level").half());
        pa.push(na);
        pb.push(nb);
    }
    let (cols, rows) = (w.div_ceil(BLOCK), h.div_ceil(BLOCK));
    let mut v = vec![[0i32; 2]; cols * rows];
    // the same blocks on every level, each level twice the size of the one above it:
    // a wide search on the smallest picture, then small corrections on the bigger ones
    for level in (0..LEVELS).rev() {
        let (ga, gb) = (&pa[level], &pb[level]);
        let size = (BLOCK >> level).max(1) as isize;
        let reach: isize = if level == LEVELS - 1 { 8 } else { 2 };
        let prev: Vec<[i32; 2]> = v.iter().map(|m| if level == LEVELS - 1 { [0, 0] } else { [m[0] * 2, m[1] * 2] }).collect();
        let cost = |bx: usize, by: usize, m: [i32; 2], best: i64| -> i64 {
            // measured from the middle moment: A half a step back, B half a step on
            let (ax, ay) = (m[0].div_euclid(2) as isize, m[1].div_euclid(2) as isize);
            let (bx2, by2) = (m[0] as isize - ax, m[1] as isize - ay);
            let (x0, y0) = (bx as isize * size, by as isize * size);
            let mut sad = 0i64;
            for y in y0..y0 + size {
                for x in x0..x0 + size {
                    sad += (ga.at(x - ax, y - ay) - gb.at(x + bx2, y + by2)).unsigned_abs() as i64;
                }
                if sad >= best {
                    return sad;
                }
            }
            sad
        };
        par_rows(&mut v, cols, |by, out| {
            for (bx, slot) in out.iter_mut().enumerate() {
                let i = by * cols + bx;
                // search around this block's guess, and a little around its neighbours' guesses and
                // no motion (a thin thing the small picture lost is found next to where it was)
                let mut seeds = vec![(prev[i], reach), ([0, 0], 1)];
                for (ok, j) in [(bx > 0, i.wrapping_sub(1)), (bx + 1 < cols, i + 1), (by > 0, i.wrapping_sub(cols)), (by + 1 < rows, i + cols)] {
                    if ok && !seeds.iter().any(|(s, _)| *s == prev[j]) {
                        seeds.push((prev[j], 1));
                    }
                }
                let mut best = (i64::MAX, prev[i]);
                for (s, r) in seeds {
                    for dy in -r..=r {
                        for dx in -r..=r {
                            let m = [s[0] + dx as i32, s[1] + dy as i32];
                            // a small push towards no motion keeps flat areas from wandering
                            let pen = (m[0].abs() + m[1].abs()) as i64 * size as i64 / 4;
                            let c = cost(bx, by, m, best.0.saturating_sub(pen)) + pen;
                            if c < best.0 {
                                best = (c, m);
                            }
                        }
                    }
                }
                *slot = best.1;
            }
        });
        if level == 0 {
            // a block takes a neighbour's motion when it fits better: motion found on part of a
            // thin line spreads along it
            for _ in 0..2 {
                let cur = v.clone();
                par_rows(&mut v, cols, |by, out| {
                    for (bx, slot) in out.iter_mut().enumerate() {
                        let pen = |m: [i32; 2]| (m[0].abs() + m[1].abs()) as i64 * size as i64 / 4;
                        let mut best = (cost(bx, by, *slot, i64::MAX) + pen(*slot), *slot);
                        for y in by.saturating_sub(1)..(by + 2).min(rows) {
                            for x in bx.saturating_sub(1)..(bx + 2).min(cols) {
                                let m = cur[y * cols + x];
                                if m != best.1 {
                                    let c = cost(bx, by, m, best.0) + pen(m);
                                    if c < best.0 {
                                        best = (c, m);
                                    }
                                }
                            }
                        }
                        *slot = best.1;
                    }
                });
            }
        }
    }
    // a block that moves like none of its neighbours is a wrong match: it takes their median
    // (a plain median would also wipe out small moving things)
    let mut out = vec![[0f32; 2]; cols * rows];
    for by in 0..rows {
        for bx in 0..cols {
            let me = v[by * cols + bx];
            let mut xs = Vec::with_capacity(9);
            let mut ys = Vec::with_capacity(9);
            let mut alike = false;
            for y in by.saturating_sub(1)..(by + 2).min(rows) {
                for x in bx.saturating_sub(1)..(bx + 2).min(cols) {
                    let n = v[y * cols + x];
                    if (x, y) != (bx, by) {
                        alike |= (n[0] - me[0]).abs() + (n[1] - me[1]).abs() <= 2;
                        xs.push(n[0]);
                        ys.push(n[1]);
                    }
                }
            }
            out[by * cols + bx] = if alike || xs.is_empty() {
                [me[0] as f32, me[1] as f32]
            } else {
                xs.sort_unstable();
                ys.sort_unstable();
                [xs[xs.len() / 2] as f32, ys[ys.len() / 2] as f32]
            };
        }
    }
    let (ga, gb) = (pa.swap_remove(0), pb.swap_remove(0));
    Motion { cols, rows, v: out, ga, gb }
}

impl Motion {
    /// The motion at a pixel smoothly between the block middles, the four blocks around it and
    /// their middles.
    fn around(&self, x: f32, y: f32) -> ([f32; 2], [[f32; 2]; 4], [[f32; 2]; 4]) {
        let fx = ((x - BLOCK as f32 / 2.0) / BLOCK as f32).clamp(0.0, (self.cols - 1) as f32);
        let fy = ((y - BLOCK as f32 / 2.0) / BLOCK as f32).clamp(0.0, (self.rows - 1) as f32);
        let (x0, y0) = (fx as usize, fy as usize);
        let (x1, y1) = ((x0 + 1).min(self.cols - 1), (y0 + 1).min(self.rows - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let g = |x: usize, y: usize| self.v[y * self.cols + x];
        let four = [g(x0, y0), g(x1, y0), g(x0, y1), g(x1, y1)];
        let mid = |x: usize, y: usize| [(x * BLOCK + BLOCK / 2) as f32, (y * BLOCK + BLOCK / 2) as f32];
        let centers = [mid(x0, y0), mid(x1, y0), mid(x0, y1), mid(x1, y1)];
        let mut smooth = [0.0; 2];
        for (c, o) in smooth.iter_mut().enumerate() {
            let top = four[0][c] * (1.0 - tx) + four[1][c] * tx;
            let bot = four[2][c] * (1.0 - tx) + four[3][c] * tx;
            *o = top * (1.0 - ty) + bot * ty;
        }
        (smooth, four, centers)
    }
}

/// Bilinear RGBA sample at (x, y), clamped at the edges.
#[inline]
fn sample(img: &[u8], w: usize, h: usize, x: f32, y: f32) -> [f32; 4] {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = (x - x0 as f32, y - y0 as f32);
    let p = |x: usize, y: usize, c: usize| img[(y * w + x) * 4 + c] as f32;
    let mut out = [0.0; 4];
    for (c, o) in out.iter_mut().enumerate() {
        let top = p(x0, y0, c) * (1.0 - tx) + p(x1, y0, c) * tx;
        let bot = p(x0, y1, c) * (1.0 - tx) + p(x1, y1, c) * tx;
        *o = top * (1.0 - ty) + bot * ty;
    }
    out
}

/// The picture at `f` (0 = `a`, 1 = `b`) between two frames, following `motion`.
pub fn between(a: &[u8], b: &[u8], w: usize, h: usize, motion: &Motion, f: f32) -> Vec<u8> {
    let (ga, gb) = (&motion.ga, &motion.gb);
    let mut out = vec![0u8; w * h * 4];
    par_rows(&mut out, w * 4, |y, row| {
        for x in 0..w {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (smooth, four, centers) = motion.around(px, py);
            // each pixel takes the motion (of the blocks around it, their blend, or none) whose two
            // source pixels agree best: edges of moving things stay sharp, and a wrong match that
            // still finds the same colour does no harm
            let miss = |m: [f32; 2]| -> i32 {
                let (ax, ay) = ((x as f32 - f * m[0]).round() as isize, (y as f32 - f * m[1]).round() as isize);
                let (bx, by) = ((x as f32 + (1.0 - f) * m[0]).round() as isize, (y as f32 + (1.0 - f) * m[1]).round() as isize);
                [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)].iter().map(|(dx, dy)| (ga.at(ax + dx, ay + dy) - gb.at(bx + dx, by + dy)).abs()).sum()
            };
            let mut best = (miss(smooth), smooth);
            for m in four.into_iter().chain([[0.0, 0.0]]) {
                // a little more than the blend must be won, so flat areas keep the smooth motion
                let e = miss(m) + 6;
                if e < best.0 {
                    best = (e, m);
                }
            }
            let m = best.1;
            let pa = sample(a, w, h, x as f32 - f * m[0], y as f32 - f * m[1]);
            let pb = sample(b, w, h, x as f32 + (1.0 - f) * m[0], y as f32 + (1.0 - f) * m[1]);
            // where even the best motion disagrees, something is being covered or uncovered by a
            // neighbour that moves differently: covered (it comes this way) exists only in `a`,
            // uncovered (it leaves) only in `b`
            let k = ((best.0 as f32 / 5.0 - 24.0) / 48.0).clamp(0.0, 1.0);
            let near = if k > 0.0 {
                let (mut far, mut d) = (0.0f32, [0.0f32; 2]);
                for (v, c) in four.iter().zip(&centers) {
                    let dv = [v[0] - m[0], v[1] - m[1]];
                    let size = dv[0].abs() + dv[1].abs();
                    if size > far {
                        far = size;
                        d = [dv[0] * (c[0] - px) + dv[1] * (c[1] - py), 0.0];
                    }
                }
                if far < 1.0 {
                    if f < 0.5 { 0.0 } else { 1.0 }
                } else if d[0] < 0.0 {
                    0.0
                } else {
                    1.0
                }
            } else {
                f
            };
            let wb = f + (near - f) * k;
            for c in 0..4 {
                row[x * 4 + c] = (pa[c] * (1.0 - wb) + pb[c] * wb).round().clamp(0.0, 255.0) as u8;
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame of `w` × `h`: a soft gradient with a noisy 32 px square at `sx`.
    fn frame(w: usize, h: usize, sx: usize) -> Vec<u8> {
        let mut img = vec![0u8; w * h * 4];
        let mut seed = 7u32;
        let mut noise = vec![0u8; 32 * 32];
        for n in noise.iter_mut() {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            *n = (seed >> 16) as u8;
        }
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                // a background that changes both ways, like a real scene
                let g = (60.0 + 40.0 * ((x as f32 * 0.21).sin() + (y as f32 * 0.17).cos()) + x as f32 * 0.3) as u8;
                img[i..i + 4].copy_from_slice(&[g, g / 2 + 40, 255 - g, 255]);
                if (sx..sx + 32).contains(&x) && (40..72).contains(&y) {
                    let n = noise[(y - 40) * 32 + (x - sx)];
                    img[i..i + 4].copy_from_slice(&[n, 255 - n, n / 2, 255]);
                }
            }
        }
        img
    }

    fn diff(a: &[u8], b: &[u8]) -> f64 {
        a.iter().zip(b).map(|(x, y)| (*x as f64 - *y as f64).abs()).sum::<f64>() / a.len() as f64
    }

    /// Two frames from files (KM_INTERP_A, KM_INTERP_B) → their middle frame in KM_INTERP_DUMP.
    #[test]
    #[ignore]
    fn middle_of_two_files() {
        let (Some(fa), Some(fb), Some(dir)) = (std::env::var_os("KM_INTERP_A"), std::env::var_os("KM_INTERP_B"), std::env::var_os("KM_INTERP_DUMP")) else { return };
        let (a, b) = (image::open(fa).unwrap().to_rgba8(), image::open(fb).unwrap().to_rgba8());
        let (w, h) = (a.width() as usize, a.height() as usize);
        let t0 = std::time::Instant::now();
        let m = estimate(&a, &b, w, h);
        let t1 = t0.elapsed();
        let got = between(&a, &b, w, h, &m, 0.5);
        eprintln!("estimate {t1:?}, between {:?}", t0.elapsed() - t1);
        image::save_buffer(std::path::Path::new(&dir).join("mid.png"), &got, w as u32, h as u32, image::ColorType::Rgba8).unwrap();
    }

    #[test]
    fn the_middle_frame_follows_the_motion() {
        let (w, h) = (160, 112);
        let (a, b, mid) = (frame(w, h, 40), frame(w, h, 64), frame(w, h, 52));
        let m = estimate(&a, &b, w, h);
        let got = between(&a, &b, w, h, &m, 0.5);
        // a plain cross-fade shows two faded squares; following the motion puts one in the middle
        let fade: Vec<u8> = a.iter().zip(&b).map(|(x, y)| ((*x as u16 + *y as u16) / 2) as u8).collect();
        let (moved, faded) = (diff(&got, &mid), diff(&fade, &mid));
        if let Some(dir) = std::env::var_os("KM_INTERP_DUMP") {
            let dir = std::path::PathBuf::from(dir);
            for (n, img) in [("a", &a), ("b", &b), ("mid", &mid), ("got", &got)] {
                image::save_buffer(dir.join(format!("{n}.png")), img, w as u32, h as u32, image::ColorType::Rgba8).unwrap();
            }
        }
        assert!(moved < faded * 0.5, "motion-following error {moved:.2} vs cross-fade {faded:.2}");
        // the ends are the frames themselves
        assert!(diff(&between(&a, &b, w, h, &m, 0.0), &a) < 0.5);
    }
}
