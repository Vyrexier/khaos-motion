//! Sound analysis for animating to music (Vault: 52 - Media Loading): loudness per video frame,
//! like AE's "Convert Audio to Keyframes", and beat times to drop markers on.
//! Input is interleaved stereo f32 at `rate`, the way the app decodes every sound.
use crate::anim::{Key, Prop};

/// Peak level per video frame, 0..1: `[left, right, both]` (both = the average, as in AE).
pub fn levels(samples: &[f32], rate: u32, fps: f64) -> Vec<[f32; 3]> {
    let frames = samples.len() / 2;
    let per = rate as f64 / fps;
    let n = (frames as f64 / per).ceil() as usize;
    (0..n)
        .map(|f| {
            let a = (f as f64 * per) as usize;
            let b = (((f + 1) as f64 * per) as usize).min(frames);
            let (mut l, mut r) = (0f32, 0f32);
            for i in a..b {
                l = l.max(samples[i * 2].abs());
                r = r.max(samples[i * 2 + 1].abs());
            }
            [l, r, (l + r) / 2.0]
        })
        .collect()
}

/// One keyframe per frame from `values`, starting at comp time `start`.
pub fn keyed(values: impl IntoIterator<Item = f64>, start: f64, fps: f64) -> Prop {
    let keys: Vec<Key> = values.into_iter().enumerate().map(|(i, v)| Key::new(start + i as f64 / fps, v)).collect();
    Prop { v: keys.first().map(|k| k.v).unwrap_or(0.0), keys, expr: None }
}

/// Beat (onset) times in seconds from the start of the sound: moments where it gets suddenly
/// louder than just before. `sensitivity` 0..1, higher finds more (weaker) beats.
pub fn beats(samples: &[f32], rate: u32, sensitivity: f32) -> Vec<f64> {
    const HOP: usize = 512; // ~10 ms at 48 kHz
    const FLOOR: f32 = -13.8; // ln(1e-6): silence and hiss below this don't count
    let n = samples.len() / 2 / HOP;
    if n == 0 {
        return Vec::new();
    }
    // Three bands (under 150 Hz, 150 Hz–2 kHz, above): a heavy bass that rings on for a whole
    // beat swamps the hits above it in one overall loudness, so each band finds its own hits.
    let pole = |fc: f32| 1.0 - (-std::f32::consts::TAU * fc / rate as f32).exp();
    let (a_low, a_mid) = (pole(150.0), pole(2000.0));
    let (mut lo, mut lm) = (0f32, 0f32);
    let mut energy = vec![[0f32; 3]; n];
    for (h, e) in energy.iter_mut().enumerate() {
        let mut sum = [0f32; 3];
        for c in samples[h * HOP * 2..(h + 1) * HOP * 2].chunks_exact(2) {
            let m = (c[0] + c[1]) * 0.5;
            lo += a_low * (m - lo);
            lm += a_mid * (m - lm);
            for (s, v) in sum.iter_mut().zip([lo, lm - lo, m - lm]) {
                *s += v * v;
            }
        }
        // in log so quiet and loud passages both show their hits
        *e = sum.map(|s| (s / HOP as f32).max(1e-6).ln());
    }
    // onset strength per band: how far above the loudest of the previous ~30 ms
    let band_flux = |b: usize| -> Vec<f32> {
        (0..n)
            .map(|i| {
                let before = energy[i.saturating_sub(3)..i].iter().map(|e| e[b]).fold(FLOOR, f32::max);
                (energy[i][b] - before).max(0.0)
            })
            .collect()
    };
    // in log units a jump means the same in every band (a ratio), so they simply add up; a ringing
    // bass only wobbles a little, a hit above it jumps
    let mut flux = vec![0f32; n];
    for b in 0..3 {
        for (o, v) in flux.iter_mut().zip(band_flux(b)) {
            *o += v;
        }
    }
    // the scale of a strong hit: a high percentile, not the maximum (the jump out of silence at the
    // start, or one huge crash, would otherwise lift the bar over every real beat)
    let mut sorted = flux.clone();
    sorted.sort_by(f32::total_cmp);
    let top = sorted[(sorted.len() - 1) * 998 / 1000];
    if top <= 0.0 {
        return Vec::new();
    }
    let s = sensitivity.clamp(0.0, 1.0);
    let base = (1.0 - s) * 0.35 * top + 0.05 * top;
    let w = (0.25 * rate as f32 / HOP as f32) as usize; // local average over ±0.25 s
    let min_gap = (0.1 * rate as f32 / HOP as f32) as usize; // no two beats closer than 0.1 s
    let mut out = Vec::new();
    let mut last: Option<usize> = None;
    for i in 0..n {
        let (a, b) = (i.saturating_sub(w), (i + w + 1).min(n));
        let mean = flux[a..b].iter().sum::<f32>() / (b - a) as f32;
        let peak = flux[i.saturating_sub(3)..(i + 4).min(n)].iter().all(|&f| f <= flux[i]);
        if peak && flux[i] > mean * 1.5 + base && last.is_none_or(|l| i - l >= min_gap) {
            out.push((i * HOP) as f64 / rate as f64);
            last = Some(i);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4 s of quiet hiss with a 30 ms tone burst every 0.5 s (and a louder one every 1 s).
    fn clicks(rate: u32) -> Vec<f32> {
        let mut v = Vec::new();
        let mut seed = 1u32;
        for f in 0..rate as usize * 4 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let hiss = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.004;
            let t = f as f64 / rate as f64;
            let in_beat = (t % 0.5) < 0.03;
            let amp = if (t % 1.0) < 0.03 { 0.8 } else { 0.4 };
            let tone = if in_beat { (t * 440.0 * std::f64::consts::TAU).sin() as f32 * amp } else { 0.0 };
            v.push(tone + hiss);
            v.push(tone + hiss);
        }
        v
    }

    #[test]
    fn finds_every_beat_and_nothing_else() {
        let s = clicks(48_000);
        let b = beats(&s, 48_000, 0.5);
        assert_eq!(b.len(), 8, "{b:?}");
        for (i, t) in b.iter().enumerate() {
            assert!((t - i as f64 * 0.5).abs() < 0.015, "beat {i} at {t}");
        }
        // low sensitivity keeps only the loud ones... at least they stay on the grid
        let strong = beats(&s, 48_000, 0.0);
        assert!(!strong.is_empty() && strong.len() <= 8);
    }

    #[test]
    fn hits_over_a_heavy_bass_still_count() {
        // a loud 55 Hz bass that never stops, and quiet 2 kHz clicks every 0.5 s on top
        let rate = 48_000;
        let mut v = Vec::new();
        for f in 0..rate as usize * 4 {
            let t = f as f64 / rate as f64;
            let bass = (t * 55.0 * std::f64::consts::TAU).sin() as f32 * 0.8;
            let click = if (t % 0.5) < 0.02 { (t * 2000.0 * std::f64::consts::TAU).sin() as f32 * 0.12 } else { 0.0 };
            v.push(bass + click);
            v.push(bass + click);
        }
        let b = beats(&v, rate, 0.5);
        let on_grid = b.iter().filter(|t| ((*t + 0.25) % 0.5 - 0.25).abs() < 0.02).count();
        assert!(on_grid >= 7, "{b:?}");
        assert!(b.len() <= 9, "{b:?}");
    }

    #[test]
    fn levels_per_frame() {
        let s = clicks(48_000);
        let l = levels(&s, 48_000, 30.0);
        assert_eq!(l.len(), 120);
        assert!(l[0][2] > 0.7); // loud burst at 0 s
        assert!(l[5][2] < 0.01); // hiss between beats
        assert!(l[15][2] > 0.35 && l[15][2] < 0.45); // softer burst at 0.5 s
        let p = keyed(l.iter().map(|x| x[2] as f64 * 100.0), 2.0, 30.0);
        assert_eq!(p.keys.len(), 120);
        assert!((p.keys[1].t - (2.0 + 1.0 / 30.0)).abs() < 1e-9);
    }
}
