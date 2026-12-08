//! Sound effects (Vault: 76 - Audio FX & Voice Over): one streaming processor per audio effect,
//! run on interleaved stereo at 48 kHz in blocks of 64 frames with the params read at each
//! block's time (so keyframes work). The same chain renders a layer offline (`process`) and runs
//! live on the microphone.
use crate::fx::{Effect, EffectKind};
use std::f32::consts::PI;
use uuid::Uuid;

pub const RATE: f32 = 48_000.0;
const BLOCK: usize = 64;

fn db(v: f64) -> f32 {
    10f32.powf(v as f32 / 20.0)
}

fn ms(v: f64) -> f32 {
    v as f32 * RATE / 1000.0
}

/// One-pole smoothing coefficient for a time constant in samples.
fn coef(samples: f32) -> f32 {
    if samples <= 1.0 { 0.0 } else { (-1.0 / samples).exp() }
}

// ---------------------------------------------------------------- biquad (RBJ cookbook)

#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [[f32; 2]; 2],
}

#[derive(Clone, Copy)]
enum Filt {
    Low,
    High,
    Peak,
    LowShelf,
    HighShelf,
}

impl Biquad {
    fn set(&mut self, kind: Filt, f: f32, q: f32, gain_db: f32) {
        let w = 2.0 * PI * (f / RATE).clamp(1e-4, 0.49);
        let (cw, sw) = (w.cos(), w.sin());
        let alpha = sw / (2.0 * q.max(0.05));
        let a_ = 10f32.powf(gain_db / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            Filt::Low => ((1.0 - cw) / 2.0, 1.0 - cw, (1.0 - cw) / 2.0, 1.0 + alpha, -2.0 * cw, 1.0 - alpha),
            Filt::High => ((1.0 + cw) / 2.0, -(1.0 + cw), (1.0 + cw) / 2.0, 1.0 + alpha, -2.0 * cw, 1.0 - alpha),
            Filt::Peak => (1.0 + alpha * a_, -2.0 * cw, 1.0 - alpha * a_, 1.0 + alpha / a_, -2.0 * cw, 1.0 - alpha / a_),
            Filt::LowShelf => {
                let k = 2.0 * a_.sqrt() * alpha;
                (a_ * ((a_ + 1.0) - (a_ - 1.0) * cw + k), 2.0 * a_ * ((a_ - 1.0) - (a_ + 1.0) * cw), a_ * ((a_ + 1.0) - (a_ - 1.0) * cw - k), (a_ + 1.0) + (a_ - 1.0) * cw + k, -2.0 * ((a_ - 1.0) + (a_ + 1.0) * cw), (a_ + 1.0) + (a_ - 1.0) * cw - k)
            }
            Filt::HighShelf => {
                let k = 2.0 * a_.sqrt() * alpha;
                (a_ * ((a_ + 1.0) + (a_ - 1.0) * cw + k), -2.0 * a_ * ((a_ - 1.0) + (a_ + 1.0) * cw), a_ * ((a_ + 1.0) + (a_ - 1.0) * cw - k), (a_ + 1.0) - (a_ - 1.0) * cw + k, 2.0 * ((a_ - 1.0) - (a_ + 1.0) * cw), (a_ + 1.0) - (a_ - 1.0) * cw - k)
            }
        };
        self.b = [b0 / a0, b1 / a0, b2 / a0];
        self.a = [a1 / a0, a2 / a0];
    }

    fn run(&mut self, x: f32, ch: usize) -> f32 {
        // transposed direct form II
        let z = &mut self.z[ch];
        let y = self.b[0] * x + z[0];
        z[0] = self.b[1] * x - self.a[0] * y + z[1];
        z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

// ---------------------------------------------------------------- delay line

#[derive(Clone)]
struct Line {
    buf: Vec<f32>,
    w: usize,
}

impl Line {
    fn new(len: usize) -> Self {
        Line { buf: vec![0.0; len.max(2)], w: 0 }
    }
    fn push(&mut self, x: f32) {
        self.buf[self.w] = x;
        self.w = (self.w + 1) % self.buf.len();
    }
    /// Value `d` samples ago (fractional, linear), d >= 1.
    fn tap(&self, d: f32) -> f32 {
        let n = self.buf.len();
        let d = d.clamp(1.0, (n - 2) as f32);
        let i = d.floor() as usize;
        let f = d - i as f32;
        let a = self.buf[(self.w + n - i) % n];
        let b = self.buf[(self.w + n - i - 1) % n];
        a + (b - a) * f
    }
}

// ---------------------------------------------------------------- pitch shifter (two crossfading heads)

#[derive(Clone)]
struct Shifter {
    line: Line,
    phase: f32,
    window: f32,
}

impl Shifter {
    fn new(window_ms: f32) -> Self {
        let window = window_ms * RATE / 1000.0;
        Shifter { line: Line::new(window as usize * 2 + 8), phase: 0.0, window }
    }
    fn run(&mut self, x: f32, ratio: f32) -> f32 {
        self.line.push(x);
        // the read heads drift through the window at (1 - ratio); a head far from its window's
        // ends is heard, the other one fades out while it jumps
        self.phase = (self.phase + (1.0 - ratio) / self.window).rem_euclid(1.0);
        let p2 = (self.phase + 0.5) % 1.0;
        let g1 = (PI * self.phase).sin().powi(2);
        let g2 = (PI * p2).sin().powi(2);
        self.line.tap(1.0 + self.phase * self.window) * g1 + self.line.tap(1.0 + p2 * self.window) * g2
    }
}

// ---------------------------------------------------------------- FFT for noise reduction

fn fft(re: &mut [f32], im: &mut [f32], inverse: bool) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = 2.0 * PI / len as f32 * if inverse { 1.0 } else { -1.0 };
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
        }
        len <<= 1;
    }
    if inverse {
        for v in re.iter_mut().chain(im.iter_mut()) {
            *v /= n as f32;
        }
    }
}

const NR_N: usize = 1024;
const NR_HOP: usize = 256;

/// Spectral subtraction with a noise floor that follows the quietest level of each band.
struct Denoise {
    input: [Vec<f32>; 2],
    out: [Vec<f32>; 2],
    noise: [Vec<f32>; 2],
    /// each band's level smoothed over time (the noise floor follows its minimum)
    level: [Vec<f32>; 2],
    gain: [Vec<f32>; 2],
    window: Vec<f32>,
    fill: usize,
    started: bool,
}

impl Denoise {
    fn new() -> Self {
        let window = (0..NR_N).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / NR_N as f32).cos()).collect();
        let z = || [vec![0.0; NR_N], vec![0.0; NR_N]];
        Denoise { input: z(), out: z(), noise: [vec![0.0; NR_N / 2 + 1], vec![0.0; NR_N / 2 + 1]], level: [vec![0.0; NR_N / 2 + 1], vec![0.0; NR_N / 2 + 1]], gain: [vec![1.0; NR_N / 2 + 1], vec![1.0; NR_N / 2 + 1]], window, fill: 0, started: false }
    }

    fn frame(&mut self, floor: f32, sens: f32, smooth: f32) {
        for ch in 0..2 {
            let mut re: Vec<f32> = self.input[ch].iter().zip(&self.window).map(|(x, w)| x * w).collect();
            let mut im = vec![0.0; NR_N];
            fft(&mut re, &mut im, false);
            for k in 0..=NR_N / 2 {
                let mag = (re[k] * re[k] + im[k] * im[k]).sqrt();
                let lv = &mut self.level[ch][k];
                *lv = if self.started { *lv * 0.85 + mag * 0.15 } else { mag };
                let n = &mut self.noise[ch][k];
                // minimum tracking of the smoothed level: drop at once, creep up slowly (~1 s);
                // the minimum of a noisy level sits under its average, hence the 1.6
                *n = if !self.started || *lv < *n { *lv } else { *n * 1.004 + 1e-9 };
                let target = ((mag - *n * 1.6 * sens) / mag.max(1e-9)).clamp(floor, 1.0);
                let g = &mut self.gain[ch][k];
                *g = *g * smooth + target * (1.0 - smooth);
                let gk = *g;
                re[k] *= gk;
                im[k] *= gk;
                if k > 0 && k < NR_N / 2 {
                    re[NR_N - k] *= gk;
                    im[NR_N - k] *= gk;
                }
            }
            fft(&mut re, &mut im, true);
            // overlap-add: Hann in and out at 1/4 hop sums to 1.5
            let o = &mut self.out[ch];
            for i in 0..NR_N {
                o[i] += re[i] * self.window[i] / 1.5;
            }
        }
        self.started = true;
    }

    fn run(&mut self, l: f32, r: f32, floor: f32, sens: f32, smooth: f32) -> (f32, f32) {
        let pos = NR_N - NR_HOP + self.fill;
        self.input[0][pos] = l;
        self.input[1][pos] = r;
        let y = (self.out[0][self.fill], self.out[1][self.fill]);
        self.fill += 1;
        if self.fill == NR_HOP {
            self.fill = 0;
            self.frame(floor, sens, smooth);
            for ch in 0..2 {
                self.input[ch].copy_within(NR_HOP.., 0);
                self.out[ch].copy_within(NR_HOP.., 0);
                let n = self.out[ch].len();
                self.out[ch][n - NR_HOP..].fill(0.0);
            }
        }
        y
    }
}

// ---------------------------------------------------------------- pitch detection (YIN)

/// Fundamental frequency of `x` (mono, 48 kHz) between 70 and 1000 Hz, or None if unvoiced.
pub fn detect_pitch(x: &[f32]) -> Option<f32> {
    let (min_lag, max_lag) = ((RATE / 1000.0) as usize, (RATE / 70.0) as usize);
    let w = x.len().checked_sub(max_lag)?;
    if x.iter().map(|v| v * v).sum::<f32>() / (x.len() as f32) < 1e-6 {
        return None; // silence
    }
    let mut d = vec![0.0f32; max_lag + 1];
    for (lag, dv) in d.iter_mut().enumerate().skip(1) {
        *dv = (0..w).map(|i| (x[i] - x[i + lag]).powi(2)).sum();
    }
    // cumulative mean normalized difference; the first dip under the threshold is the period
    let mut sum = 0.0;
    let mut cm = vec![1.0f32; max_lag + 1];
    for lag in 1..=max_lag {
        sum += d[lag];
        cm[lag] = d[lag] * lag as f32 / sum.max(1e-12);
    }
    let mut lag = (min_lag..max_lag).find(|&l| cm[l] < 0.15 && cm[l] <= cm[l + 1])?;
    while lag + 1 < max_lag && cm[lag + 1] < cm[lag] {
        lag += 1;
    }
    // parabolic peak for a fractional lag
    let (a, b, c) = (cm[lag - 1], cm[lag], cm[lag + 1]);
    let den = a - 2.0 * b + c;
    let shift = if den.abs() > 1e-9 { 0.5 * (a - c) / den } else { 0.0 };
    Some(RATE / (lag as f32 + shift.clamp(-1.0, 1.0)))
}

/// Nearest note of `key` (0 = C) and `scale` (index of fx::SCALES) to a MIDI pitch.
pub fn snap_note(midi: f32, key: usize, scale: usize) -> f32 {
    let steps: &[i32] = match scale {
        1 => &[0, 2, 4, 5, 7, 9, 11],
        2 => &[0, 2, 3, 5, 7, 8, 10],
        3 => &[0, 2, 4, 7, 9],
        4 => &[0, 3, 5, 7, 10],
        _ => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    };
    let base = midi.round() as i32;
    (base - 7..=base + 7).filter(|n| steps.contains(&((n - key as i32).rem_euclid(12)))).map(|n| n as f32).min_by(|a, b| (a - midi).abs().total_cmp(&(b - midi).abs())).unwrap_or(midi)
}

// ---------------------------------------------------------------- units

enum Unit {
    Eq([Biquad; 5]),
    Comp { env: f32, gain_db: f32 },
    Limit { gain: f32 },
    Denoise(Box<Denoise>),
    Reverb(Box<Freeverb>),
    Delay([Line; 2]),
    Echo { lines: [Line; 2], lp: [f32; 2] },
    Dist { lp: [f32; 2], hold: [f32; 2], count: u32 },
    Flanger { lines: [Line; 2], lfo: f32 },
    Pitch([Shifter; 2]),
    Tune { shifters: [Shifter; 2], hist: Vec<f32>, ratio: f32, target: f32, since: usize },
    None,
}

struct Freeverb {
    combs: [[(Line, usize, f32); 8]; 2],
    allpass: [[(Line, usize); 4]; 2],
    pre: [Line; 2],
}

impl Freeverb {
    fn new() -> Self {
        const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
        const AP: [usize; 4] = [556, 441, 341, 225];
        let k = RATE / 44_100.0;
        let mk = |spread: usize| {
            let combs = COMBS.map(|c| {
                let n = ((c + spread) as f32 * k) as usize;
                (Line::new(n + 2), n, 0.0)
            });
            let allpass = AP.map(|a| {
                let n = ((a + spread) as f32 * k) as usize;
                (Line::new(n + 2), n)
            });
            (combs, allpass)
        };
        let (l, la) = mk(0);
        let (r, ra) = mk(23);
        Freeverb { combs: [l, r], allpass: [la, ra], pre: [Line::new(ms(210.0) as usize), Line::new(ms(210.0) as usize)] }
    }

    fn run(&mut self, x: f32, ch: usize, feedback: f32, damp: f32, pre: f32) -> f32 {
        self.pre[ch].push(x);
        let input = if pre >= 1.0 { self.pre[ch].tap(pre) } else { x } * 0.015;
        let mut out = 0.0;
        for (line, n, store) in self.combs[ch].iter_mut() {
            let y = line.tap(*n as f32);
            *store = y * (1.0 - damp) + *store * damp;
            line.push(input + *store * feedback);
            out += y;
        }
        for (line, n) in self.allpass[ch].iter_mut() {
            let b = line.tap(*n as f32);
            line.push(out + b * 0.5);
            out = b - out;
        }
        out
    }
}

impl Unit {
    fn new(kind: EffectKind) -> Unit {
        match kind {
            EffectKind::Equalizer => Unit::Eq([Biquad::default(); 5]),
            EffectKind::Compressor => Unit::Comp { env: 0.0, gain_db: 0.0 },
            EffectKind::Limiter => Unit::Limit { gain: 1.0 },
            EffectKind::NoiseReduction => Unit::Denoise(Box::new(Denoise::new())),
            EffectKind::Reverb => Unit::Reverb(Box::new(Freeverb::new())),
            EffectKind::Delay => Unit::Delay([Line::new(ms(2010.0) as usize), Line::new(ms(2010.0) as usize)]),
            EffectKind::Echo => Unit::Echo { lines: [Line::new(ms(2010.0) as usize), Line::new(ms(2010.0) as usize)], lp: [0.0; 2] },
            EffectKind::Distortion => Unit::Dist { lp: [0.0; 2], hold: [0.0; 2], count: 0 },
            EffectKind::Flanger => Unit::Flanger { lines: [Line::new(ms(25.0) as usize), Line::new(ms(25.0) as usize)], lfo: 0.0 },
            EffectKind::PitchShift => Unit::Pitch([Shifter::new(50.0), Shifter::new(50.0)]),
            EffectKind::AutoTune => Unit::Tune { shifters: [Shifter::new(30.0), Shifter::new(30.0)], hist: Vec::new(), ratio: 1.0, target: 1.0, since: 0 },
            _ => Unit::None,
        }
    }

    /// Samples of delay this unit adds (the offline render shifts its output back by it).
    fn latency(&self) -> usize {
        match self {
            Unit::Denoise(_) => NR_N - NR_HOP,
            _ => 0,
        }
    }

    fn run(&mut self, e: &Effect, t: f64, buf: &mut [f32]) {
        let v = |i: usize| e.value(i, t);
        let frames = buf.len() / 2;
        match self {
            Unit::None => {}
            Unit::Eq(f) => {
                let stages = [
                    (v(0) > 20.5).then_some((Filt::High, v(0), 0.707, 0.0)),
                    (v(1).abs() > 0.01).then_some((Filt::LowShelf, v(2), 0.707, v(1))),
                    (v(3).abs() > 0.01).then_some((Filt::Peak, v(4), v(5), v(3))),
                    (v(6).abs() > 0.01).then_some((Filt::HighShelf, v(7), 0.707, v(6))),
                    (v(8) < 19_999.0).then_some((Filt::Low, v(8), 0.707, 0.0)),
                ];
                for (bq, st) in f.iter_mut().zip(stages) {
                    let Some((kind, freq, q, g)) = st else { continue };
                    bq.set(kind, freq as f32, q as f32, g as f32);
                    for fr in 0..frames {
                        for ch in 0..2 {
                            buf[fr * 2 + ch] = bq.run(buf[fr * 2 + ch], ch);
                        }
                    }
                }
            }
            Unit::Comp { env, gain_db } => {
                let (thr, ratio, knee, makeup) = (v(0) as f32, v(1) as f32, v(4) as f32, v(5) as f32);
                let (att, rel) = (coef(ms(v(2))), coef(ms(v(3))));
                for fr in 0..frames {
                    let x = buf[fr * 2].abs().max(buf[fr * 2 + 1].abs());
                    *env = if x > *env { x } else { x + (*env - x) * coef(ms(5.0)) };
                    let lvl = 20.0 * env.max(1e-6).log10();
                    let over = lvl - thr;
                    // soft knee: the ratio fades in across the knee
                    let cut = if 2.0 * over < -knee {
                        0.0
                    } else if 2.0 * over > knee {
                        over * (1.0 - 1.0 / ratio)
                    } else {
                        (1.0 - 1.0 / ratio) * (over + knee / 2.0).powi(2) / (2.0 * knee.max(1e-3))
                    };
                    let c = if -cut < *gain_db { att } else { rel };
                    *gain_db = -cut + (*gain_db + cut) * c;
                    let g = 10f32.powf((*gain_db + makeup) / 20.0);
                    buf[fr * 2] *= g;
                    buf[fr * 2 + 1] *= g;
                }
            }
            Unit::Limit { gain } => {
                let (input, ceil, rel) = (db(v(0)), db(v(1)), coef(ms(v(2))));
                for fr in 0..frames {
                    let (l, r) = (buf[fr * 2] * input, buf[fr * 2 + 1] * input);
                    let peak = l.abs().max(r.abs());
                    let want = if peak > ceil { ceil / peak } else { 1.0 };
                    *gain = if want < *gain { want } else { want + (*gain - want) * rel };
                    buf[fr * 2] = (l * *gain).clamp(-ceil, ceil);
                    buf[fr * 2 + 1] = (r * *gain).clamp(-ceil, ceil);
                }
            }
            Unit::Denoise(d) => {
                let (floor, sens, smooth) = (db(-v(0)), v(1) as f32, (v(2) / 100.0) as f32);
                for fr in 0..frames {
                    let (l, r) = d.run(buf[fr * 2], buf[fr * 2 + 1], floor, sens, smooth);
                    buf[fr * 2] = l;
                    buf[fr * 2 + 1] = r;
                }
            }
            Unit::Reverb(rv) => {
                let feedback = (v(0) / 100.0) as f32 * 0.28 + 0.7;
                let damp = (v(1) / 100.0) as f32 * 0.4;
                let (pre, width, mix) = (ms(v(2)), (v(3) / 100.0) as f32, (v(4) / 100.0) as f32);
                for fr in 0..frames {
                    let (l, r) = (buf[fr * 2], buf[fr * 2 + 1]);
                    let x = (l + r) * 0.5;
                    let (wl, wr) = (rv.run(x, 0, feedback, damp, pre), rv.run(x, 1, feedback, damp, pre));
                    // width blends the two tails toward mono
                    let (a, b) = ((1.0 + width) / 2.0, (1.0 - width) / 2.0);
                    let (ol, or) = (wl * a + wr * b, wr * a + wl * b);
                    buf[fr * 2] = l * (1.0 - mix) + ol * mix * 3.0;
                    buf[fr * 2 + 1] = r * (1.0 - mix) + or * mix * 3.0;
                }
            }
            Unit::Delay(lines) => {
                let (d, fb, mix, pp) = (ms(v(0)), (v(1) / 100.0) as f32, (v(2) / 100.0) as f32, e.choice(3, t) == 1);
                for fr in 0..frames {
                    let (l, r) = (buf[fr * 2], buf[fr * 2 + 1]);
                    let (yl, yr) = (lines[0].tap(d), lines[1].tap(d));
                    if pp {
                        // the left repeat feeds the right line and back: repeats bounce side to side
                        lines[0].push((l + r) * 0.5 + yr * fb);
                        lines[1].push(yl * fb);
                    } else {
                        lines[0].push(l + yl * fb);
                        lines[1].push(r + yr * fb);
                    }
                    buf[fr * 2] = l + yl * mix;
                    buf[fr * 2 + 1] = r + yr * mix;
                }
            }
            Unit::Echo { lines, lp } => {
                let (d, fb, dark, mix) = (ms(v(0)), (v(1) / 100.0) as f32, (v(2) / 100.0) as f32 * 0.9, (v(3) / 100.0) as f32);
                for fr in 0..frames {
                    for ch in 0..2 {
                        let x = buf[fr * 2 + ch];
                        let y = lines[ch].tap(d);
                        lp[ch] = y * (1.0 - dark) + lp[ch] * dark;
                        lines[ch].push(x + lp[ch] * fb);
                        buf[fr * 2 + ch] = x + y * mix;
                    }
                }
            }
            Unit::Dist { lp, hold, count } => {
                let (kind, drive, tone, bits, out, mix) = (e.choice(0, t), db(v(1)), v(2) as f32, v(3) as f32, db(v(4)), (v(5) / 100.0) as f32);
                let k = 1.0 - (-2.0 * PI * tone / RATE).exp();
                let step = 2f32.powf(bits - 1.0);
                // bitcrush also lowers the sample rate as the drive rises
                let every = 1 + (drive.log10() * 8.0).max(0.0) as u32;
                for fr in 0..frames {
                    *count += 1;
                    let take = *count >= every;
                    if take {
                        *count = 0;
                    }
                    for ch in 0..2 {
                        let x = buf[fr * 2 + ch];
                        let d = x * drive;
                        let y = match kind {
                            1 => d.clamp(-1.0, 1.0),
                            2 => {
                                let s = d.signum();
                                s * (1.0 - (-d.abs() * 2.0).exp()) + 0.1 * d.clamp(-1.0, 1.0)
                            }
                            3 => {
                                if take {
                                    hold[ch] = (x * step).round() / step;
                                }
                                hold[ch]
                            }
                            _ => d.tanh(),
                        };
                        lp[ch] += (y - lp[ch]) * k;
                        buf[fr * 2 + ch] = x * (1.0 - mix) + lp[ch] * out * mix;
                    }
                }
            }
            Unit::Flanger { lines, lfo } => {
                let (rate, depth, base, fb, mix) = (v(0) as f32, ms(v(1)), ms(v(2)), (v(3) / 100.0) as f32, (v(4) / 100.0) as f32);
                for fr in 0..frames {
                    *lfo = (*lfo + rate / RATE) % 1.0;
                    for ch in 0..2 {
                        let ph = *lfo + ch as f32 * 0.25;
                        let d = base + depth * (0.5 + 0.5 * (2.0 * PI * ph).sin());
                        let x = buf[fr * 2 + ch];
                        let y = lines[ch].tap(d.max(1.0));
                        lines[ch].push(x + y * fb);
                        buf[fr * 2 + ch] = x * (1.0 - mix * 0.5) + y * mix * 0.5;
                    }
                }
            }
            Unit::Pitch(sh) => {
                let ratio = 2f32.powf((v(0) + v(1) / 100.0) as f32 / 12.0);
                let mix = (v(2) / 100.0) as f32;
                for fr in 0..frames {
                    for ch in 0..2 {
                        let x = buf[fr * 2 + ch];
                        buf[fr * 2 + ch] = x * (1.0 - mix) + sh[ch].run(x, ratio) * mix;
                    }
                }
            }
            Unit::Tune { shifters, hist, ratio, target, since } => {
                let (key, scale, speed, mix) = (e.choice(0, t), e.choice(1, t), ms(v(2)), (v(3) / 100.0) as f32);
                const WIN: usize = 2048;
                hist.extend((0..frames).map(|fr| (buf[fr * 2] + buf[fr * 2 + 1]) * 0.5));
                if hist.len() > WIN {
                    hist.drain(..hist.len() - WIN);
                }
                *since += frames;
                // look at the pitch every 256 samples
                if *since >= 256 && hist.len() == WIN {
                    *since = 0;
                    *target = match detect_pitch(hist) {
                        Some(f) => {
                            let midi = 69.0 + 12.0 * (f / 440.0).log2();
                            2f32.powf((snap_note(midi, key, scale) - midi) / 12.0)
                        }
                        None => 1.0,
                    };
                }
                let c = coef(speed);
                for fr in 0..frames {
                    *ratio = *target + (*ratio - *target) * c;
                    for ch in 0..2 {
                        let x = buf[fr * 2 + ch];
                        buf[fr * 2 + ch] = x * (1.0 - mix) + shifters[ch].run(x, *ratio) * mix;
                    }
                }
            }
        }
    }
}

/// The audio effects of a stack, with their running state (one per effect id).
#[derive(Default)]
pub struct Chain {
    units: Vec<(Uuid, EffectKind, Unit)>,
}

impl Chain {
    /// Run `buf` (interleaved stereo starting at comp time `t0`) through the enabled audio effects.
    pub fn run(&mut self, effects: &[Effect], t0: f64, buf: &mut [f32]) {
        let live: Vec<&Effect> = effects.iter().filter(|e| e.enabled && e.kind.is_audio()).collect();
        // keep the state of effects still there (in their new order), start new ones fresh
        let mut old = std::mem::take(&mut self.units);
        for e in &live {
            let unit = match old.iter().position(|(id, k, _)| *id == e.id && *k == e.kind) {
                Some(i) => old.swap_remove(i).2,
                None => Unit::new(e.kind),
            };
            self.units.push((e.id, e.kind, unit));
        }
        let frames = buf.len() / 2;
        let mut f = 0;
        while f < frames {
            let n = BLOCK.min(frames - f);
            let t = t0 + f as f64 / RATE as f64;
            let block = &mut buf[f * 2..(f + n) * 2];
            for (e, (_, _, unit)) in live.iter().zip(self.units.iter_mut()) {
                unit.run(e, t, block);
            }
            f += n;
        }
    }

    pub fn latency(&self) -> usize {
        self.units.iter().map(|(_, _, u)| u.latency()).sum()
    }
}

/// Whether a stack changes the sound at all.
pub fn has_audio(effects: &[Effect]) -> bool {
    effects.iter().any(|e| e.enabled && e.kind.is_audio())
}

/// A whole sound through a layer's audio effects. `origin`: the comp time of sample 0 (for
/// keyframes). Two seconds of tail are added so reverb and echo can ring out.
pub fn process(samples: &[f32], effects: &[Effect], origin: f64) -> Vec<f32> {
    let mut chain = Chain::default();
    chain.run(effects, origin, &mut []); // build the units to know the latency
    let lat = chain.latency();
    let tail = RATE as usize * 2;
    let mut buf = Vec::with_capacity(samples.len() + (tail + lat) * 2);
    buf.extend_from_slice(samples);
    buf.resize(samples.len() + (tail + lat) * 2, 0.0);
    chain.run(effects, origin, &mut buf);
    buf.drain(..lat * 2);
    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::Prop;

    fn tone(freq: f32, secs: f32, amp: f32) -> Vec<f32> {
        (0..(secs * RATE) as usize).flat_map(|i| [(2.0 * PI * freq * i as f32 / RATE).sin() * amp; 2]).collect()
    }
    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }
    fn fx(kind: EffectKind, set: &[(usize, f64)]) -> Effect {
        let mut e = Effect::new(kind);
        for &(i, v) in set {
            e.params[crate::fx::slots(kind, i).start] = Prop::new(v);
        }
        e
    }
    /// zero crossings per second of the left channel
    fn freq_of(x: &[f32]) -> f32 {
        let l: Vec<f32> = x.iter().step_by(2).copied().collect();
        let n = l.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        n as f32 / (l.len() as f32 / RATE)
    }

    #[test]
    fn fft_round_trip() {
        let mut re: Vec<f32> = (0..64).map(|i| (i as f32 * 0.3).sin()).collect();
        let orig = re.clone();
        let mut im = vec![0.0; 64];
        fft(&mut re, &mut im, false);
        fft(&mut re, &mut im, true);
        assert!(re.iter().zip(&orig).all(|(a, b)| (a - b).abs() < 1e-4));
    }

    #[test]
    fn eq_compressor_limiter() {
        let low = tone(50.0, 0.5, 0.5);
        let cut = process(&low, &[fx(EffectKind::Equalizer, &[(0, 400.0)])], 0.0);
        assert!(rms(&cut[12_000..48_000]) < rms(&low) * 0.2);
        let loud = tone(440.0, 0.5, 0.9);
        let squeezed = process(&loud, &[fx(EffectKind::Compressor, &[(0, -30.0), (1, 10.0)])], 0.0);
        assert!(rms(&squeezed[24_000..48_000]) < rms(&loud) * 0.3);
        let lim = process(&loud, &[fx(EffectKind::Limiter, &[(0, 12.0), (1, -6.0)])], 0.0);
        assert!(lim.iter().all(|v| v.abs() <= db(-6.0) + 1e-4));
    }

    #[test]
    fn reverb_and_echo_ring_out() {
        let mut click = vec![0.0f32; RATE as usize * 2];
        click[0] = 1.0;
        click[1] = 1.0;
        for kind in [EffectKind::Reverb, EffectKind::Echo, EffectKind::Delay] {
            let out = process(&click, &[Effect::new(kind)], 0.0);
            let later = &out[24_000..96_000];
            assert!(rms(later) > 1e-4, "{kind:?} has no tail");
        }
    }

    #[test]
    fn pitch_shift_doubles_frequency() {
        let x = tone(220.0, 1.0, 0.5);
        let up = process(&x, &[fx(EffectKind::PitchShift, &[(0, 12.0)])], 0.0);
        let f = freq_of(&up[48_000..96_000]);
        assert!((f - 440.0).abs() < 40.0, "{f}");
    }

    #[test]
    fn auto_tune_pulls_to_the_note() {
        let mut win = tone(452.0, 0.1, 0.5).into_iter().step_by(2).collect::<Vec<_>>();
        win.truncate(2048);
        let f = detect_pitch(&win).unwrap();
        assert!((f - 452.0).abs() < 3.0, "{f}");
        assert_eq!(snap_note(69.4, 0, 1), 69.0); // A in C major
        assert_eq!(snap_note(66.2, 0, 1), 67.0); // F# is not in C major: the nearer of F and G
        let x = tone(452.0, 1.5, 0.5);
        let tuned = process(&x, &[fx(EffectKind::AutoTune, &[(1, 0.0), (2, 0.0)])], 0.0);
        let f = freq_of(&tuned[72_000..144_000]);
        assert!((f - 440.0).abs() < 8.0, "{f}");
    }

    #[test]
    fn noise_reduction_keeps_tone_and_cuts_hiss() {
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
        };
        let hiss: Vec<f32> = (0..RATE as usize * 4).map(|_| noise() * 0.02).collect();
        let out = process(&hiss, &[Effect::new(EffectKind::NoiseReduction)], 0.0);
        assert!(rms(&out[96_000..192_000]) < rms(&hiss) * 0.5);
        // speech-like: a tone in 0.25 s bursts (a steady tone counts as hum and goes too)
        let mut voice = tone(300.0, 2.0, 0.3);
        for (i, (v, h)) in voice.iter_mut().zip(&hiss).enumerate() {
            if (i / 2 / 12_000) % 2 == 1 {
                *v = 0.0;
            }
            *v += h;
        }
        let kept = process(&voice, &[Effect::new(EffectKind::NoiseReduction)], 0.0);
        let r = rms(&kept[148_000..164_000]);
        assert!(r > 0.3 / 2f32.sqrt() * 0.8, "{r}");
        assert_eq!(out.len(), hiss.len() + RATE as usize * 4); // two seconds of tail, latency removed
    }
}
