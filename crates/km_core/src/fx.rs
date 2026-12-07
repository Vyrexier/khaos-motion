//! Layer effects (Vault: 70 - Effects). An effect is a kind plus keyframable params, kept in a
//! stack on the layer. Transform effects (Wiggle, Frame Lock, Motion Blur timing) are evaluated
//! here; Shake gives the renderer a content offset; pixel effects are GPU shaders in the app and
//! only read their param values from here.
use crate::anim::Prop;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EffectKind {
    Wiggle,
    Shake,
    FrameLock,
    MotionBlur,
    Blur,
    ZoomBlur,
    Sharpen,
    Glow,
    Color,
    ChromaKey,
    Lens,
    TurbulentDisplace,
    MotionTile,
    Pixelate,
    Bulge,
}

/// How a param is edited. `Color` takes three props (r, g, b 0..255).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParamUi {
    Number,
    Choice(&'static [&'static str]),
    Color,
}

#[derive(Clone, Copy, Debug)]
pub struct ParamDef {
    pub name: &'static str,
    /// for `Color`: 0xRRGGBB
    pub default: f64,
    pub min: f64,
    pub max: f64,
    /// hot-text drag speed per pixel
    pub speed: f64,
    pub decimals: usize,
    pub unit: &'static str,
    pub ui: ParamUi,
}

const fn num(name: &'static str, default: f64, min: f64, max: f64, speed: f64, decimals: usize, unit: &'static str) -> ParamDef {
    ParamDef { name, default, min, max, speed, decimals, unit, ui: ParamUi::Number }
}

const fn choice(name: &'static str, default: f64, options: &'static [&'static str]) -> ParamDef {
    ParamDef { name, default, min: 0.0, max: (options.len() - 1) as f64, speed: 0.05, decimals: 0, unit: "", ui: ParamUi::Choice(options) }
}

const fn color(name: &'static str, rgb: u32) -> ParamDef {
    ParamDef { name, default: rgb as f64, min: 0.0, max: 255.0, speed: 1.0, decimals: 0, unit: "", ui: ParamUi::Color }
}

pub const WIGGLE_TYPES: &[&str] = &["Smooth", "Jitter", "Sine"];
pub const EDGES: &[&str] = &["None", "Tile", "Mirror"];
pub const SHAKE_STYLES: &[&str] = &["Camera", "Handheld", "Earthquake", "Vibrate", "Impact on markers"];
pub const DIRECTIONS: &[&str] = &["Both", "Horizontal", "Vertical"];
const OFF_ON: &[&str] = &["Off", "On"];

const WIGGLE: &[ParamDef] = &[
    choice("Type", 0.0, WIGGLE_TYPES),
    num("Frequency", 2.0, 0.0, 60.0, 0.05, 2, " /s"),
    num("Position X", 20.0, 0.0, 5000.0, 0.5, 1, " px"),
    num("Position Y", 20.0, 0.0, 5000.0, 0.5, 1, " px"),
    num("Scale", 0.0, 0.0, 500.0, 0.2, 1, "%"),
    num("Rotation", 0.0, 0.0, 360.0, 0.2, 1, "°"),
    num("Opacity", 0.0, 0.0, 100.0, 0.2, 1, "%"),
    num("Detail", 1.0, 1.0, 6.0, 0.02, 0, " oct"),
    num("Seed", 1.0, 0.0, 9999.0, 0.2, 0, ""),
];
const SHAKE: &[ParamDef] = &[
    num("Amount", 30.0, 0.0, 2000.0, 0.5, 1, " px"),
    num("Frequency", 8.0, 0.0, 60.0, 0.05, 2, " /s"),
    num("Rotation", 2.0, 0.0, 90.0, 0.1, 1, "°"),
    num("Zoom", 3.0, 0.0, 100.0, 0.1, 1, "%"),
    num("Twitch", 0.0, 0.0, 100.0, 0.2, 0, "%"),
    choice("Edges", 2.0, EDGES),
    num("Seed", 1.0, 0.0, 9999.0, 0.2, 0, ""),
    choice("Style", 0.0, SHAKE_STYLES),
    choice("Direction", 0.0, DIRECTIONS),
    num("Decay", 0.35, 0.02, 5.0, 0.01, 2, " s"),
];
const FRAME_LOCK: &[ParamDef] = &[num("Frame rate", 12.0, 1.0, 120.0, 0.1, 2, " fps"), num("Blur drop", 0.0, 0.0, 100.0, 0.2, 0, "%")];
const MOTION_BLUR: &[ParamDef] = &[
    num("Shutter angle", 180.0, 0.0, 720.0, 1.0, 0, "°"),
    num("Shutter phase", -90.0, -360.0, 360.0, 1.0, 0, "°"),
    num("Samples", 12.0, 2.0, 64.0, 0.1, 0, ""),
];
const BLUR: &[ParamDef] = &[num("Blurriness", 10.0, 0.0, 500.0, 0.2, 1, " px"), choice("Direction", 0.0, &["Both", "Horizontal", "Vertical"])];
const ZOOM_BLUR: &[ParamDef] = &[
    num("Amount", 30.0, 0.0, 100.0, 0.2, 1, "%"),
    num("Center X", 50.0, -100.0, 200.0, 0.2, 1, "%"),
    num("Center Y", 50.0, -100.0, 200.0, 0.2, 1, "%"),
    choice("Zoom", 0.0, &["Centered (no size change)", "In", "Out"]),
];
const SHARPEN: &[ParamDef] = &[num("Amount", 50.0, 0.0, 500.0, 0.5, 0, "%")];
const GLOW: &[ParamDef] = &[
    num("Threshold", 60.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Radius", 25.0, 0.0, 500.0, 0.2, 1, " px"),
    num("Intensity", 1.0, 0.0, 10.0, 0.01, 2, ""),
    color("Color", 0xFFFFFF),
];
const COLOR: &[ParamDef] = &[
    num("Exposure", 0.0, -5.0, 5.0, 0.01, 2, " st"),
    num("Contrast", 0.0, -100.0, 100.0, 0.2, 0, ""),
    num("Saturation", 0.0, -100.0, 100.0, 0.2, 0, ""),
    num("Temperature", 0.0, -100.0, 100.0, 0.2, 0, ""),
    num("Tint", 0.0, -100.0, 100.0, 0.2, 0, ""),
    num("Hue", 0.0, -180.0, 180.0, 0.5, 0, "°"),
    num("Gamma", 1.0, 0.1, 5.0, 0.01, 2, ""),
];
const CHROMA_KEY: &[ParamDef] = &[
    color("Key color", 0x00FF00),
    num("Tolerance", 30.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Softness", 10.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Spill", 50.0, 0.0, 100.0, 0.2, 0, "%"),
];
const LENS: &[ParamDef] = &[
    num("Distortion", 20.0, -100.0, 100.0, 0.2, 0, "%"),
    num("Zoom", 100.0, 10.0, 400.0, 0.2, 0, "%"),
    num("Chromatic", 0.0, 0.0, 50.0, 0.05, 1, " px"),
    choice("Edges", 0.0, EDGES),
];
const TURBULENT: &[ParamDef] = &[
    num("Amount", 40.0, 0.0, 1000.0, 0.5, 1, " px"),
    num("Size", 120.0, 2.0, 2000.0, 0.5, 1, " px"),
    num("Complexity", 3.0, 1.0, 6.0, 0.02, 0, ""),
    num("Evolution", 0.0, -36000.0, 36000.0, 1.0, 0, "°"),
    num("Speed", 60.0, -3600.0, 3600.0, 1.0, 0, "°/s"),
    choice("Pin edges", 1.0, OFF_ON),
    num("Seed", 1.0, 0.0, 9999.0, 0.2, 0, ""),
];
const MOTION_TILE: &[ParamDef] = &[
    num("Tile width", 100.0, 1.0, 1000.0, 0.2, 1, "%"),
    num("Tile height", 100.0, 1.0, 1000.0, 0.2, 1, "%"),
    choice("Mirror edges", 1.0, OFF_ON),
    num("Phase", 0.0, -360.0, 360.0, 0.5, 0, "°"),
    choice("Phase shift", 0.0, &["Rows", "Columns"]),
    num("Offset X", 0.0, -1000.0, 1000.0, 0.2, 1, "%"),
    num("Offset Y", 0.0, -1000.0, 1000.0, 0.2, 1, "%"),
];
const PIXELATE: &[ParamDef] = &[num("Block size", 16.0, 1.0, 500.0, 0.2, 0, " px"), choice("Shape", 0.0, &["Square", "Wide", "Tall"])];
const BULGE: &[ParamDef] = &[
    num("Amount", 50.0, -100.0, 100.0, 0.2, 0, "%"),
    num("Radius", 300.0, 1.0, 5000.0, 1.0, 0, " px"),
    num("Center X", 50.0, -100.0, 200.0, 0.2, 1, "%"),
    num("Center Y", 50.0, -100.0, 200.0, 0.2, 1, "%"),
];

impl EffectKind {
    /// Menu order, grouped by category.
    pub const ALL: [EffectKind; 15] = [
        EffectKind::Wiggle,
        EffectKind::Shake,
        EffectKind::FrameLock,
        EffectKind::MotionBlur,
        EffectKind::Blur,
        EffectKind::ZoomBlur,
        EffectKind::Sharpen,
        EffectKind::Glow,
        EffectKind::Color,
        EffectKind::ChromaKey,
        EffectKind::Lens,
        EffectKind::TurbulentDisplace,
        EffectKind::Bulge,
        EffectKind::MotionTile,
        EffectKind::Pixelate,
    ];

    pub fn name(self) -> &'static str {
        match self {
            EffectKind::Wiggle => "Wiggle",
            EffectKind::Shake => "Shake",
            EffectKind::FrameLock => "Frame Lock",
            EffectKind::MotionBlur => "Motion Blur",
            EffectKind::Blur => "Gaussian Blur",
            EffectKind::ZoomBlur => "Zoom Blur",
            EffectKind::Sharpen => "Sharpen",
            EffectKind::Glow => "Glow",
            EffectKind::Color => "Color Grade",
            EffectKind::ChromaKey => "Chroma Key",
            EffectKind::Lens => "Lens Distortion",
            EffectKind::TurbulentDisplace => "Turbulent Displace",
            EffectKind::MotionTile => "Motion Tile",
            EffectKind::Pixelate => "Pixelate",
            EffectKind::Bulge => "Bulge / Pinch",
        }
    }

    pub fn category(self) -> &'static str {
        match self {
            EffectKind::Wiggle | EffectKind::Shake | EffectKind::FrameLock | EffectKind::MotionBlur => "Motion",
            EffectKind::Blur | EffectKind::ZoomBlur | EffectKind::Sharpen => "Blur & Sharpen",
            EffectKind::Glow => "Stylize",
            EffectKind::Color => "Color",
            EffectKind::ChromaKey => "Keying",
            EffectKind::Lens | EffectKind::TurbulentDisplace | EffectKind::Bulge => "Distort",
            EffectKind::MotionTile | EffectKind::Pixelate => "Stylize",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            EffectKind::Wiggle => "Moves the layer randomly, like AE's wiggle(): position, size, rotation and opacity each with their own amount",
            EffectKind::Shake => "Shake inside the layer's frame, edges filled by tiling or mirroring. Styles: camera, handheld, earthquake, vibrate, and impact hits on the layer's markers (Mark beats). Add Motion Blur to blur it",
            EffectKind::FrameLock => "Plays this layer at a lower frame rate (AE Posterize Time). Blur drop blurs across the held frames",
            EffectKind::MotionBlur => "Blurs anything that moves: keyframes, wiggle, shake and parents. 180° is a film camera",
            EffectKind::Blur => "Blurs the layer; the blur can spread past the layer's edges",
            EffectKind::ZoomBlur => "Radial blur from a center point. Centered keeps the size; In / Out also push the picture",
            EffectKind::Sharpen => "Sharpens edges",
            EffectKind::Glow => "Bright parts bleed light around them",
            EffectKind::Color => "Exposure, contrast, saturation, white balance and hue",
            EffectKind::ChromaKey => "Removes a color (green or blue screen)",
            EffectKind::Lens => "Barrel or pincushion distortion and color fringing. Edges: Tile or Mirror fills the gaps when zoomed out",
            EffectKind::TurbulentDisplace => "Warps the picture with flowing noise. Speed animates it without keyframes",
            EffectKind::MotionTile => "Repeats the picture in tiles, mirrored or not: shrink the tile to fill edges after zooms, shakes or lens",
            EffectKind::Pixelate => "Big square pixels (mosaic)",
            EffectKind::Bulge => "Swells the picture around a point, or pinches it in with a negative amount",
        }
    }

    pub fn params(self) -> &'static [ParamDef] {
        match self {
            EffectKind::Wiggle => WIGGLE,
            EffectKind::Shake => SHAKE,
            EffectKind::FrameLock => FRAME_LOCK,
            EffectKind::MotionBlur => MOTION_BLUR,
            EffectKind::Blur => BLUR,
            EffectKind::ZoomBlur => ZOOM_BLUR,
            EffectKind::Sharpen => SHARPEN,
            EffectKind::Glow => GLOW,
            EffectKind::Color => COLOR,
            EffectKind::ChromaKey => CHROMA_KEY,
            EffectKind::Lens => LENS,
            EffectKind::TurbulentDisplace => TURBULENT,
            EffectKind::MotionTile => MOTION_TILE,
            EffectKind::Pixelate => PIXELATE,
            EffectKind::Bulge => BULGE,
        }
    }

    /// Runs on the GPU on the layer's pixels (the rest change placement or time).
    pub fn is_pixel(self) -> bool {
        !matches!(self, EffectKind::Wiggle | EffectKind::Shake | EffectKind::FrameLock | EffectKind::MotionBlur)
    }
}

/// Props used by param `i` of `kind` (a color takes three).
pub fn slots(kind: EffectKind, i: usize) -> std::ops::Range<usize> {
    let start: usize = kind.params()[..i].iter().map(|d| if d.ui == ParamUi::Color { 3 } else { 1 }).sum();
    let n = if kind.params()[i].ui == ParamUi::Color { 3 } else { 1 };
    start..start + n
}

fn default_props(def: &ParamDef) -> Vec<Prop> {
    match def.ui {
        ParamUi::Color => {
            let c = def.default as u32;
            [(c >> 16) & 255, (c >> 8) & 255, c & 255].map(|v| Prop::new(v as f64)).to_vec()
        }
        _ => vec![Prop::new(def.default)],
    }
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub id: Uuid,
    pub kind: EffectKind,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub params: Vec<Prop>,
}

impl Effect {
    pub fn new(kind: EffectKind) -> Self {
        Effect { id: Uuid::new_v4(), kind, enabled: true, params: kind.params().iter().flat_map(default_props).collect() }
    }

    /// Fill params added in a newer version (older files carry fewer).
    pub fn normalize(&mut self) {
        let want: Vec<Prop> = self.kind.params().iter().flat_map(default_props).collect();
        if self.params.len() < want.len() {
            self.params.extend_from_slice(&want[self.params.len()..]);
        }
    }

    /// Value of param `i` at `t` (first prop of a color), clamped to its range.
    pub fn value(&self, i: usize, t: f64) -> f64 {
        let def = &self.kind.params()[i];
        let v = self.params.get(slots(self.kind, i).start).map(|p| p.value_at(t)).unwrap_or(def.default);
        v.clamp(def.min, def.max)
    }

    /// A color param at `t` as 0..1 rgb.
    pub fn color(&self, i: usize, t: f64) -> [f32; 3] {
        let r = slots(self.kind, i);
        let mut out = [1.0f32; 3];
        for (k, s) in r.enumerate() {
            out[k] = (self.params.get(s).map(|p| p.value_at(t)).unwrap_or(255.0).clamp(0.0, 255.0) / 255.0) as f32;
        }
        out
    }

    pub fn choice(&self, i: usize, t: f64) -> usize {
        self.value(i, t).round() as usize
    }
}

// ---------------------------------------------------------------- noise

fn hash(seed: u32, i: i64) -> f64 {
    let mut x = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (seed as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// Smooth 1D gradient noise in about -1..1, 0 at integer x.
fn gradient(seed: u32, x: f64) -> f64 {
    let i = x.floor();
    let f = x - i;
    let (g0, g1) = (hash(seed, i as i64), hash(seed, i as i64 + 1));
    let fade = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let (a, b) = (g0 * f, g1 * (f - 1.0));
    (a + (b - a) * fade) * 2.0
}

/// Fractal noise like AE's wiggle: octaves at double frequency and half amplitude, normalized to -1..1.
fn fractal(seed: u32, x: f64, octaves: u32) -> f64 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 1.0, 1.0, 0.0);
    for o in 0..octaves.clamp(1, 6) {
        sum += gradient(seed.wrapping_add(o * 7919), x * freq) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    (sum / norm).clamp(-1.0, 1.0)
}

/// One wiggle channel at time `t`: -1..1.
fn wiggle_channel(kind: usize, seed: u32, freq: f64, octaves: u32, t: f64) -> f64 {
    match kind {
        1 => hash(seed, (t * freq).floor() as i64), // Jitter: a new random value each step, held
        2 => (std::f64::consts::TAU * (freq * t + (hash(seed, 0) + 1.0) / 2.0)).sin(), // Sine
        _ => fractal(seed, t * freq, octaves),       // Smooth
    }
}

/// What Wiggle effects add to a layer's own transform.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Delta {
    pub x: f64,
    pub y: f64,
    /// percent
    pub scale: f64,
    /// degrees
    pub rotation: f64,
    /// percent
    pub opacity: f64,
}

/// Sum of the enabled Wiggle effects at `t`.
pub fn wiggle(effects: &[Effect], t: f64) -> Delta {
    let mut d = Delta::default();
    for e in effects.iter().filter(|e| e.enabled && e.kind == EffectKind::Wiggle) {
        let (kind, freq, octaves) = (e.choice(0, t), e.value(1, t), e.value(7, t) as u32);
        let seed = e.value(8, t) as u32;
        let ch = |n: u32| wiggle_channel(kind, seed.wrapping_mul(131).wrapping_add(n * 1009), freq, octaves, t);
        d.x += ch(0) * e.value(2, t);
        d.y += ch(1) * e.value(3, t);
        d.scale += ch(2) * e.value(4, t);
        d.rotation += ch(3) * e.value(5, t);
        d.opacity += ch(4) * e.value(6, t);
    }
    d
}

/// Content shake at `t`: offset in layer pixels, rotation in degrees, zoom in percent (100 = none),
/// and the edge mode (0 none, 1 tile, 2 mirror). None when no Shake is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShakeAt {
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub zoom: f64,
    pub edges: usize,
}

/// `hits`: the layer's marker times in the same clock as `t` (Impact style shakes on each).
pub fn shake(effects: &[Effect], t: f64, hits: &[f64]) -> Option<ShakeAt> {
    let mut out: Option<ShakeAt> = None;
    for e in effects.iter().filter(|e| e.enabled && e.kind == EffectKind::Shake) {
        let (mut amount, freq, mut rot, mut zoom, twitch) = (e.value(0, t), e.value(1, t), e.value(2, t), e.value(3, t), e.value(4, t) / 100.0);
        let seed = (e.value(6, t) as u32).wrapping_mul(977);
        let (style, dir) = (e.choice(7, t), e.choice(8, t));
        // each style is the same noise with its own speed, detail and envelope
        let (speed, octaves) = match style {
            1 => (0.3, 2), // handheld: slow sway, mostly turning
            2 => (1.6, 5), // earthquake: fast and rough, in surges
            3 => (6.0, 1), // vibrate: a fine buzz
            4 => (2.0, 3), // impact
            _ => (1.0, 3), // camera
        };
        let env = match style {
            1 => {
                rot *= 1.8;
                zoom *= 0.3;
                1.0
            }
            2 => 0.45 + 0.55 * fractal(seed ^ 0xE47, t * 0.4, 1).abs() * 1.8,
            3 => {
                rot *= 0.2;
                zoom *= 0.2;
                0.35
            }
            // a hit at each marker that dies away over Decay; before the first one, still
            4 => {
                let decay = e.value(9, t).max(0.02);
                hits.iter().filter(|h| **h <= t).map(|h| (-(t - h) / decay).exp()).fold(0.0, f64::max)
            }
            _ => 1.0,
        };
        amount *= env;
        rot *= env;
        zoom *= env;
        let n = |c: u32| fractal(seed.wrapping_add(c * 4099), t * freq * speed, octaves);
        // twitch: now and then a short, strong jolt (one in ~3 steps at a quarter of the frequency)
        let step = (t * freq * 0.25).floor() as i64;
        let jolt = if twitch > 0.0 && hash(seed ^ 0x5151, step) > 0.35 {
            let f = (t * freq * 0.25).fract();
            (1.0 - f).powi(3) * twitch * 3.0
        } else {
            0.0
        };
        let k = 1.0 + jolt;
        let s = out.get_or_insert(ShakeAt { x: 0.0, y: 0.0, rotation: 0.0, zoom: 100.0, edges: e.choice(5, t) });
        s.x += if dir == 2 { 0.0 } else { n(0) * amount * k };
        s.y += if dir == 1 { 0.0 } else { n(1) * amount * k };
        s.rotation += n(2) * rot * k;
        s.zoom += zoom + n(3).abs() * zoom * k;
    }
    out
}

/// A layer's own clock with Frame Lock applied (AE Posterize Time): held to steps of 1/fps.
pub fn lock_time(effects: &[Effect], t: f64) -> f64 {
    effects
        .iter()
        .filter(|e| e.enabled && e.kind == EffectKind::FrameLock)
        .fold(t, |t, e| {
            let fps = e.value(0, t);
            ((t * fps) + 1e-6).floor() / fps
        })
}

/// Times to draw the layer at for one output frame at comp time `t` (comp frame rate `fps`), with
/// equal weight. One time without blur; Motion Blur spreads them over the shutter; Frame Lock's
/// Blur drop spreads them over the held frame.
pub fn sample_times(effects: &[Effect], t: f64, fps: f64) -> Vec<f64> {
    let mb = effects.iter().find(|e| e.enabled && e.kind == EffectKind::MotionBlur);
    let lock = effects.iter().find(|e| e.enabled && e.kind == EffectKind::FrameLock && e.value(1, t) > 0.0);
    let (from, span, n) = if let Some(l) = lock {
        let lfps = l.value(0, t);
        let start = lock_time(effects, t);
        (start, l.value(1, t) / 100.0 / lfps, mb.map(|m| m.value(2, t) as usize).unwrap_or(16))
    } else if let Some(m) = mb {
        let (angle, phase, n) = (m.value(0, t), m.value(1, t), m.value(2, t) as usize);
        (t + phase / 360.0 / fps, angle / 360.0 / fps, n)
    } else {
        return vec![t];
    };
    if span <= 1e-9 {
        return vec![t];
    }
    let n = n.clamp(2, 64);
    (0..n).map(|i| from + span * (i as f64 + 0.5) / n as f64).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_params_and_colors() {
        let e = Effect::new(EffectKind::ChromaKey);
        assert_eq!(e.params.len(), 3 + 3); // color takes three
        assert_eq!(e.color(0, 0.0), [0.0, 1.0, 0.0]);
        assert_eq!(e.value(1, 0.0), 30.0);
        assert_eq!(slots(EffectKind::Glow, 3), 3..6);
        let mut old = Effect::new(EffectKind::Wiggle);
        old.params.truncate(2);
        old.normalize();
        assert_eq!(old.params.len(), WIGGLE.len());
    }

    #[test]
    fn wiggle_moves_within_amount_and_is_repeatable() {
        let mut e = Effect::new(EffectKind::Wiggle);
        e.params[2] = Prop::new(50.0);
        let fx = vec![e];
        let mut moved = false;
        for i in 0..200 {
            let d = wiggle(&fx, i as f64 / 30.0);
            assert!(d.x.abs() <= 50.0 + 1e-9 && d.y.abs() <= 20.0 + 1e-9, "{d:?}");
            moved |= d.x.abs() > 5.0;
            assert_eq!(d, wiggle(&fx, i as f64 / 30.0));
        }
        assert!(moved);
        // jitter holds its value within one step
        let mut j = Effect::new(EffectKind::Wiggle);
        j.params[0] = Prop::new(1.0);
        let fx = vec![j];
        assert_eq!(wiggle(&fx, 0.01), wiggle(&fx, 0.4)); // 2 /s: one step lasts 0.5 s
    }

    #[test]
    fn frame_lock_and_motion_blur_times() {
        let mut lock = Effect::new(EffectKind::FrameLock);
        lock.params[0] = Prop::new(10.0);
        let fx = vec![lock.clone()];
        assert_eq!(lock_time(&fx, 0.25), 0.2);
        assert_eq!(sample_times(&fx, 0.25, 30.0), vec![0.25]);
        let mb = vec![Effect::new(EffectKind::MotionBlur)];
        let s = sample_times(&mb, 1.0, 30.0);
        assert_eq!(s.len(), 12);
        // 180° centered: from t - 1/120 to t + 1/120
        assert!((s[0] - (1.0 - 1.0 / 120.0)).abs() < 1.0 / 120.0 / 6.0 && s[11] < 1.0 + 1.0 / 120.0);
        lock.params[1] = Prop::new(100.0); // blur drop over the whole held frame
        let s = sample_times(&[lock], 0.25, 30.0);
        assert!(s[0] >= 0.2 && *s.last().unwrap() <= 0.3 && s.len() == 16);
    }

    #[test]
    fn shake_is_off_without_the_effect() {
        assert!(shake(&[], 1.0, &[]).is_none());
        let s = shake(&[Effect::new(EffectKind::Shake)], 0.3, &[]).unwrap();
        assert!(s.x.abs() <= 30.0 && s.zoom >= 100.0 && s.edges == 2);
        // impact: still before the hit, strong right after, calm again later
        let mut hit = Effect::new(EffectKind::Shake);
        hit.params[7] = Prop::new(4.0);
        let fx = [hit];
        let mag = |t: f64| shake(&fx, t, &[1.0]).map(|s| s.x.abs() + s.y.abs()).unwrap();
        assert_eq!(mag(0.9), 0.0);
        let near: f64 = (0..10).map(|i| mag(1.0 + i as f64 * 0.01)).sum();
        let late: f64 = (0..10).map(|i| mag(4.0 + i as f64 * 0.01)).sum();
        assert!(near > 1.0 && late < near * 0.01, "{near} {late}");
        // horizontal only
        let mut h = Effect::new(EffectKind::Shake);
        h.params[8] = Prop::new(1.0);
        assert_eq!(shake(&[h], 0.37, &[]).unwrap().y, 0.0);
    }
}
