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
    DirectionalBlur,
    Minimax,
    LightSweep,
    Optics,
    Glitch,
    Warp,
    Swirl,
    Swipe,
    Bloom,
    Toner,
    BubbleWarp,
    ChromaWarp,
    Ripple,
    Equalizer,
    Compressor,
    Limiter,
    NoiseReduction,
    Reverb,
    Delay,
    Echo,
    Distortion,
    Flanger,
    PitchShift,
    AutoTune,
    MeshWarp,
    Liquify,
    TextAnimator,
    Halftone,
    Posterize,
    DepthMap,
    Fill,
    GradientRamp,
    FractalNoise,
    Levels,
    RadialBlur,
    Outline,
    DropShadow,
    TimeEcho,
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

impl ParamDef {
    /// Whether `max` is a wall. For open-ended amounts (blur, size, distance, strength …) it only
    /// ends the useful drag range, and typed or dragged values past it keep working (AE sliders).
    /// Choices, colors, shares of a whole (0..100 %), counts, 0..255 levels and angle of view stay
    /// inside; signed strengths (-100..100 %: Lens, Bulge, Warp …) don't. Sound effects are kept in
    /// range by `Effect::value`.
    pub fn capped(&self) -> bool {
        !matches!(self.ui, ParamUi::Number)
            || (self.unit == "%" && self.min >= 0.0 && self.max <= 100.0 && !matches!(self.name, "Zoom" | "Amount"))
            || (self.decimals == 0 && self.max <= 64.0)
            || self.max == 255.0
            || self.name == "Field of view"
    }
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
pub const SHAKE_STYLES: &[&str] = &["Camera", "Handheld", "Earthquake", "Vibrate", "Impact on markers", "Swing (side to side)"];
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
    // Swing: the line it swings along, 0° = left-right, 90° = up-down
    num("Swing angle", 0.0, -360.0, 360.0, 0.5, 1, "°"),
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
    // AE Output Width/Height: how far the tiles reach past the layer, the picture keeps its size
    num("Output width", 100.0, 1.0, 1000.0, 0.5, 0, "%"),
    num("Output height", 100.0, 1.0, 1000.0, 0.5, 0, "%"),
];
const PIXELATE: &[ParamDef] = &[num("Block size", 16.0, 1.0, 500.0, 0.2, 0, " px"), choice("Shape", 0.0, &["Square", "Wide", "Tall"])];
const BULGE: &[ParamDef] = &[
    num("Amount", 50.0, -100.0, 100.0, 0.2, 0, "%"),
    num("Radius", 300.0, 1.0, 5000.0, 1.0, 0, " px"),
    num("Center X", 50.0, -100.0, 200.0, 0.2, 1, "%"),
    num("Center Y", 50.0, -100.0, 200.0, 0.2, 1, "%"),
];
const DIRECTIONAL_BLUR: &[ParamDef] = &[
    num("Direction", 0.0, -3600.0, 3600.0, 0.5, 1, "°"),
    num("Blur length", 30.0, 0.0, 2000.0, 0.5, 1, " px"),
];
const MINIMAX: &[ParamDef] = &[
    choice(
        "Operation",
        0.0,
        &["Maximum", "Minimum", "Min then Max", "Max then Min"],
    ),
    num("Radius", 5.0, 0.0, 200.0, 0.1, 1, " px"),
    choice(
        "Direction",
        0.0,
        &["Horizontal & Vertical", "Horizontal", "Vertical"],
    ),
];
const LIGHT_SWEEP: &[ParamDef] = &[
    num("Center X", 30.0, -200.0, 300.0, 0.2, 1, "%"),
    num("Center Y", 50.0, -200.0, 300.0, 0.2, 1, "%"),
    num("Direction", 35.0, -3600.0, 3600.0, 0.5, 1, "°"),
    choice("Shape", 1.0, &["Linear", "Smooth", "Sharp"]),
    num("Width", 60.0, 1.0, 3000.0, 0.5, 1, " px"),
    num("Sweep intensity", 50.0, 0.0, 400.0, 0.5, 0, ""),
    num("Edge intensity", 100.0, 0.0, 400.0, 0.5, 0, ""),
    num("Edge thickness", 2.0, 0.0, 50.0, 0.05, 1, " px"),
    color("Light color", 0xFFFFFF),
    choice("Light reception", 0.0, &["Add", "Composite", "Cutout"]),
];
const OPTICS: &[ParamDef] = &[
    num("Field of view", 60.0, 0.0, 178.0, 0.2, 1, "°"),
    choice("Reverse lens distortion", 0.0, OFF_ON),
    choice(
        "FOV orientation",
        0.0,
        &["Horizontal", "Vertical", "Diagonal"],
    ),
    num("Center X", 50.0, -100.0, 200.0, 0.2, 1, "%"),
    num("Center Y", 50.0, -100.0, 200.0, 0.2, 1, "%"),
];
const GLITCH: &[ParamDef] = &[
    num("Amount", 60.0, 0.0, 3000.0, 0.5, 0, " px"),
    num("Block size", 40.0, 2.0, 1000.0, 0.2, 0, " px"),
    num("Density", 30.0, 0.0, 100.0, 0.2, 0, "%"),
    num("RGB split", 10.0, 0.0, 300.0, 0.2, 1, " px"),
    num("Speed", 12.0, 0.0, 60.0, 0.05, 1, " /s"),
    num("Scanlines", 15.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Seed", 1.0, 0.0, 9999.0, 0.2, 0, ""),
];
pub const WARP_STYLES: &[&str] = &[
    "Arc", "Arch", "Bulge", "Flag", "Wave", "Rise", "Inflate", "Squeeze", "Twist",
];
const WARP: &[ParamDef] = &[
    choice("Style", 0.0, WARP_STYLES),
    num("Bend", 50.0, -100.0, 100.0, 0.2, 0, "%"),
    num("Horizontal distortion", 0.0, -100.0, 100.0, 0.2, 0, "%"),
    num("Vertical distortion", 0.0, -100.0, 100.0, 0.2, 0, "%"),
    choice("Axis", 0.0, &["Horizontal", "Vertical"]),
    num("Center X", 50.0, -100.0, 200.0, 0.2, 1, "%"),
    num("Center Y", 50.0, -100.0, 200.0, 0.2, 1, "%"),
    num("Size", 100.0, 1.0, 500.0, 0.2, 0, "%"),
];
const SWIRL: &[ParamDef] = &[
    num("Angle", 180.0, -36000.0, 36000.0, 1.0, 0, "°"),
    num("Radius", 400.0, 1.0, 10000.0, 1.0, 0, " px"),
    num("Center X", 50.0, -100.0, 200.0, 0.2, 1, "%"),
    num("Center Y", 50.0, -100.0, 200.0, 0.2, 1, "%"),
];
const SWIPE: &[ParamDef] = &[
    num("Progress", 0.0, -200.0, 200.0, 0.2, 1, "%"),
    num("Direction", 90.0, -3600.0, 3600.0, 0.5, 1, "°"),
    num("Motion blur", 80.0, 0.0, 3000.0, 0.5, 0, " px"),
    choice("Edges", 0.0, EDGES),
];
const BLOOM: &[ParamDef] = &[
    num("Radius", 150.0, 1.0, 3000.0, 0.5, 0, " px"),
    num("Exposure", 1.0, 0.0, 20.0, 0.01, 2, ""),
    num("Threshold", 50.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Falloff", 50.0, 0.0, 100.0, 0.2, 0, "%"),
    color("Color", 0xFFFFFF),
];
const TONER: &[ParamDef] = &[
    color("Shadows", 0x000000),
    color("Midtones", 0x6F5A45),
    color("Highlights", 0xFFFFFF),
    num("Blend with original", 0.0, 0.0, 100.0, 0.2, 0, "%"),
];
const HALFTONE: &[ParamDef] = &[
    choice("Mode", 0.0, &["Black & white", "Color (CMYK)", "Original colors"]),
    choice("Shape", 0.0, &["Dots", "Lines", "Squares"]),
    num("Dot size", 10.0, 2.0, 400.0, 0.2, 1, " px"),
    num("Angle", 45.0, -3600.0, 3600.0, 0.5, 1, "°"),
    color("Ink", 0x000000),
    color("Paper", 0xFFFFFF),
    num("Contrast", 0.0, -100.0, 100.0, 0.2, 0, "%"),
    num("Blend with original", 0.0, 0.0, 100.0, 0.2, 0, "%"),
];
const FILL: &[ParamDef] = &[color("Color", 0xFF3B30), num("Opacity", 100.0, 0.0, 100.0, 0.2, 0, "%")];
const GRADIENT_RAMP: &[ParamDef] = &[
    choice("Shape", 0.0, &["Linear", "Radial"]),
    num("Start X", 50.0, -200.0, 300.0, 0.2, 1, "%"),
    num("Start Y", 0.0, -200.0, 300.0, 0.2, 1, "%"),
    color("Start color", 0x000000),
    num("End X", 50.0, -200.0, 300.0, 0.2, 1, "%"),
    num("End Y", 100.0, -200.0, 300.0, 0.2, 1, "%"),
    color("End color", 0xFFFFFF),
    num("Blend with original", 0.0, 0.0, 100.0, 0.2, 0, "%"),
];
const FRACTAL_NOISE: &[ParamDef] = &[
    choice("Type", 0.0, &["Basic", "Turbulent"]),
    num("Contrast", 100.0, 0.0, 1000.0, 0.5, 0, "%"),
    num("Brightness", 0.0, -200.0, 200.0, 0.2, 0, "%"),
    num("Scale", 200.0, 4.0, 10000.0, 1.0, 0, " px"),
    num("Complexity", 6.0, 1.0, 6.0, 0.02, 0, ""),
    num("Evolution", 0.0, -36000.0, 36000.0, 1.0, 0, "°"),
    num("Speed", 60.0, -3600.0, 3600.0, 1.0, 0, "°/s"),
    num("Offset X", 0.0, -100000.0, 100000.0, 1.0, 0, " px"),
    num("Offset Y", 0.0, -100000.0, 100000.0, 1.0, 0, " px"),
    choice("Invert", 0.0, &["Off", "On"]),
    num("Opacity", 100.0, 0.0, 100.0, 0.2, 0, "%"),
];
const LEVELS: &[ParamDef] = &[
    num("Input black", 0.0, 0.0, 255.0, 0.2, 0, ""),
    num("Input white", 255.0, 0.0, 255.0, 0.2, 0, ""),
    num("Gamma", 1.0, 0.1, 10.0, 0.01, 2, ""),
    num("Output black", 0.0, 0.0, 255.0, 0.2, 0, ""),
    num("Output white", 255.0, 0.0, 255.0, 0.2, 0, ""),
];
const RADIAL_BLUR: &[ParamDef] = &[
    num("Amount", 10.0, 0.0, 360.0, 0.2, 1, ""),
    num("Center X", 50.0, -100.0, 200.0, 0.2, 1, "%"),
    num("Center Y", 50.0, -100.0, 200.0, 0.2, 1, "%"),
    choice("Type", 0.0, &["Spin", "Zoom"]),
];
const OUTLINE: &[ParamDef] = &[
    color("Color", 0xFFFFFF),
    num("Width", 8.0, 0.0, 200.0, 0.2, 1, " px"),
    num("Opacity", 100.0, 0.0, 100.0, 0.2, 0, "%"),
];
const DROP_SHADOW: &[ParamDef] = &[
    color("Shadow color", 0x000000),
    num("Opacity", 50.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Direction", 135.0, -3600.0, 3600.0, 0.5, 0, "°"),
    num("Distance", 20.0, 0.0, 5000.0, 0.5, 0, " px"),
    num("Softness", 20.0, 0.0, 500.0, 0.2, 0, " px"),
    choice("Shadow only", 0.0, OFF_ON),
];
const TIME_ECHO: &[ParamDef] = &[
    num("Echo time", -0.05, -2.0, 2.0, 0.002, 3, " s"),
    num("Number of echoes", 6.0, 1.0, 30.0, 0.05, 0, ""),
    num("Starting intensity", 100.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Decay", 70.0, 0.0, 100.0, 0.2, 0, "%"),
];
const POSTERIZE: &[ParamDef] = &[
    num("Levels", 6.0, 2.0, 64.0, 0.05, 0, ""),
    num("Solarize", 0.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Blend with original", 0.0, 0.0, 100.0, 0.2, 0, "%"),
];
const BUBBLE_WARP: &[ParamDef] = &[
    num("Amount", 40.0, 0.0, 2000.0, 0.5, 1, " px"),
    num("Bubble size", 150.0, 4.0, 4000.0, 0.5, 0, " px"),
    num("Evolution", 0.0, -36000.0, 36000.0, 1.0, 0, "°"),
    num("Speed", 60.0, -3600.0, 3600.0, 1.0, 0, "°/s"),
    num("Seed", 1.0, 0.0, 9999.0, 0.2, 0, ""),
];
const CHROMA_WARP: &[ParamDef] = &[
    num("Amount", 30.0, 0.0, 1000.0, 0.5, 1, " px"),
    num("Size", 200.0, 2.0, 4000.0, 0.5, 0, " px"),
    num("Spread", 50.0, 0.0, 200.0, 0.2, 0, "%"),
    num("Complexity", 2.0, 1.0, 6.0, 0.02, 0, ""),
    num("Evolution", 0.0, -36000.0, 36000.0, 1.0, 0, "°"),
    num("Speed", 90.0, -3600.0, 3600.0, 1.0, 0, "°/s"),
    num("Seed", 1.0, 0.0, 9999.0, 0.2, 0, ""),
];
const RIPPLE: &[ParamDef] = &[
    num("Center X", 50.0, -100.0, 200.0, 0.2, 1, "%"),
    num("Center Y", 50.0, -100.0, 200.0, 0.2, 1, "%"),
    num("Radius", 800.0, 1.0, 20000.0, 1.0, 0, " px"),
    num("Wavelength", 60.0, 2.0, 4000.0, 0.2, 0, " px"),
    num("Amplitude", 15.0, 0.0, 1000.0, 0.2, 1, " px"),
    num("Speed", 2.0, -60.0, 60.0, 0.02, 2, " waves/s"),
    num("Phase", 0.0, -36000.0, 36000.0, 1.0, 0, "°"),
];

const EQUALIZER: &[ParamDef] = &[
    num("Low cut", 20.0, 20.0, 2000.0, 1.0, 0, " Hz"),
    num("Low gain", 0.0, -24.0, 24.0, 0.05, 1, " dB"),
    num("Low freq", 120.0, 30.0, 1000.0, 1.0, 0, " Hz"),
    num("Mid gain", 0.0, -24.0, 24.0, 0.05, 1, " dB"),
    num("Mid freq", 1000.0, 100.0, 10000.0, 5.0, 0, " Hz"),
    num("Mid Q", 1.0, 0.1, 10.0, 0.01, 2, ""),
    num("High gain", 0.0, -24.0, 24.0, 0.05, 1, " dB"),
    num("High freq", 8000.0, 1000.0, 18000.0, 10.0, 0, " Hz"),
    num("High cut", 20000.0, 1000.0, 20000.0, 20.0, 0, " Hz"),
];
const COMPRESSOR: &[ParamDef] = &[
    num("Threshold", -18.0, -60.0, 0.0, 0.1, 1, " dB"),
    num("Ratio", 4.0, 1.0, 20.0, 0.02, 1, ":1"),
    num("Attack", 10.0, 0.1, 200.0, 0.1, 1, " ms"),
    num("Release", 120.0, 5.0, 2000.0, 1.0, 0, " ms"),
    num("Knee", 6.0, 0.0, 24.0, 0.05, 1, " dB"),
    num("Makeup", 0.0, 0.0, 30.0, 0.05, 1, " dB"),
];
const LIMITER: &[ParamDef] = &[num("Input gain", 0.0, -12.0, 24.0, 0.05, 1, " dB"), num("Ceiling", -1.0, -24.0, 0.0, 0.05, 1, " dB"), num("Release", 60.0, 1.0, 1000.0, 0.5, 0, " ms")];
const NOISE_REDUCTION: &[ParamDef] = &[num("Reduction", 15.0, 0.0, 40.0, 0.1, 1, " dB"), num("Sensitivity", 2.0, 0.5, 6.0, 0.01, 2, "×"), num("Smoothing", 50.0, 0.0, 95.0, 0.2, 0, "%")];
const REVERB: &[ParamDef] = &[
    num("Room size", 60.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Damping", 50.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Pre-delay", 10.0, 0.0, 200.0, 0.2, 0, " ms"),
    num("Width", 100.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Mix", 30.0, 0.0, 100.0, 0.2, 0, "%"),
];
const DELAY: &[ParamDef] = &[
    num("Time", 250.0, 1.0, 2000.0, 1.0, 0, " ms"),
    num("Feedback", 35.0, 0.0, 95.0, 0.2, 0, "%"),
    num("Mix", 35.0, 0.0, 100.0, 0.2, 0, "%"),
    choice("Ping-pong", 0.0, OFF_ON),
];
const ECHO: &[ParamDef] = &[
    num("Delay", 380.0, 20.0, 2000.0, 1.0, 0, " ms"),
    num("Decay", 50.0, 0.0, 95.0, 0.2, 0, "%"),
    num("Darkening", 50.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Mix", 40.0, 0.0, 100.0, 0.2, 0, "%"),
];
const DISTORTION: &[ParamDef] = &[
    choice("Type", 0.0, &["Soft clip", "Hard clip", "Fuzz", "Bitcrush"]),
    num("Drive", 12.0, 0.0, 48.0, 0.1, 1, " dB"),
    num("Tone", 6000.0, 300.0, 20000.0, 10.0, 0, " Hz"),
    num("Bits", 8.0, 2.0, 16.0, 0.02, 0, ""),
    num("Output", -6.0, -24.0, 12.0, 0.05, 1, " dB"),
    num("Mix", 100.0, 0.0, 100.0, 0.2, 0, "%"),
];
const FLANGER: &[ParamDef] = &[
    num("Rate", 0.3, 0.01, 10.0, 0.005, 2, " Hz"),
    num("Depth", 2.0, 0.0, 10.0, 0.01, 2, " ms"),
    num("Delay", 1.0, 0.1, 10.0, 0.01, 2, " ms"),
    num("Feedback", 50.0, -95.0, 95.0, 0.2, 0, "%"),
    num("Mix", 50.0, 0.0, 100.0, 0.2, 0, "%"),
];
const PITCH_SHIFT: &[ParamDef] = &[num("Semitones", 0.0, -24.0, 24.0, 0.02, 1, " st"), num("Cents", 0.0, -100.0, 100.0, 0.2, 0, ""), num("Mix", 100.0, 0.0, 100.0, 0.2, 0, "%")];
pub const KEYS: &[&str] = &["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
pub const SCALES: &[&str] = &["Chromatic", "Major", "Minor", "Major pentatonic", "Minor pentatonic"];
pub const ANIM_SHAPES: &[&str] = &["Square", "Ramp up", "Ramp down", "Triangle", "Round", "Smooth"];
const TEXT_ANIMATOR: &[ParamDef] = &[
    num("Start", 0.0, 0.0, 100.0, 0.2, 1, "%"),
    num("End", 100.0, 0.0, 100.0, 0.2, 1, "%"),
    num("Offset", 0.0, -100.0, 100.0, 0.2, 1, "%"),
    choice("Shape", 0.0, ANIM_SHAPES),
    choice("Based on", 0.0, &["Characters", "Words", "Lines"]),
    choice("Randomize order", 0.0, OFF_ON),
    num("Seed", 1.0, 0.0, 9999.0, 0.2, 0, ""),
    num("Position X", 0.0, -10000.0, 10000.0, 0.5, 1, " px"),
    num("Position Y", 0.0, -10000.0, 10000.0, 0.5, 1, " px"),
    num("Scale", 100.0, 0.0, 2000.0, 0.5, 0, "%"),
    num("Rotation", 0.0, -3600.0, 3600.0, 0.5, 0, "°"),
    num("Opacity", 100.0, 0.0, 100.0, 0.5, 0, "%"),
    num("Tracking", 0.0, -500.0, 2000.0, 0.2, 1, " px"),
    num("Wave height", 0.0, -2000.0, 2000.0, 0.2, 1, " px"),
    num("Wave speed", 1.0, -30.0, 30.0, 0.01, 2, " /s"),
    num("Wave length", 6.0, 1.0, 100.0, 0.05, 1, " letters"),
];
pub const DEPTH_OUTPUTS: &[&str] = &["Depth", "Fog", "Keep near", "Keep far"];
const DEPTH_MAP: &[ParamDef] = &[
    choice("Output", 0.0, DEPTH_OUTPUTS),
    // the clip's depth 0..100 % (farthest .. nearest) stretched between these two
    num("Near point", 100.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Far point", 0.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Cut at", 50.0, 0.0, 100.0, 0.2, 0, "%"),
    num("Softness", 8.0, 0.0, 50.0, 0.1, 0, "%"),
    num("Fog amount", 80.0, 0.0, 100.0, 0.2, 0, "%"),
    color("Fog color", 0xC8D2E6),
];
const MESH_WARP: &[ParamDef] = &[num("Rows", 3.0, 1.0, 32.0, 0.02, 0, ""), num("Columns", 3.0, 1.0, 32.0, 0.02, 0, ""), num("Amount", 100.0, 0.0, 200.0, 0.2, 0, "%")];
pub const LIQUIFY_TOOLS: &[&str] = &["Push", "Twirl clockwise", "Twirl counterclockwise", "Pucker", "Bloat", "Reconstruct"];
const LIQUIFY: &[ParamDef] = &[
    choice("Brush in viewer", 1.0, OFF_ON),
    choice("Tool", 0.0, LIQUIFY_TOOLS),
    num("Brush size", 120.0, 5.0, 2000.0, 0.5, 0, " px"),
    num("Brush pressure", 50.0, 1.0, 100.0, 0.2, 0, "%"),
    num("Amount", 100.0, 0.0, 200.0, 0.2, 0, "%"),
];
const AUTO_TUNE: &[ParamDef] = &[
    choice("Key", 0.0, KEYS),
    choice("Scale", 1.0, SCALES),
    num("Retune speed", 20.0, 0.0, 400.0, 0.5, 0, " ms"),
    num("Mix", 100.0, 0.0, 100.0, 0.2, 0, "%"),
];

impl EffectKind {
    /// Menu order, grouped by category (categories stay together).
    pub const ALL: [EffectKind; 53] = [
        EffectKind::Wiggle,
        EffectKind::Shake,
        EffectKind::FrameLock,
        EffectKind::MotionBlur,
        EffectKind::TimeEcho,
        EffectKind::Blur,
        EffectKind::DirectionalBlur,
        EffectKind::ZoomBlur,
        EffectKind::RadialBlur,
        EffectKind::Sharpen,
        EffectKind::Minimax,
        EffectKind::DepthMap,
        EffectKind::Color,
        EffectKind::Toner,
        EffectKind::Posterize,
        EffectKind::Levels,
        EffectKind::ChromaKey,
        EffectKind::Lens,
        EffectKind::Optics,
        EffectKind::TurbulentDisplace,
        EffectKind::Bulge,
        EffectKind::Swirl,
        EffectKind::Ripple,
        EffectKind::Warp,
        EffectKind::BubbleWarp,
        EffectKind::ChromaWarp,
        EffectKind::MeshWarp,
        EffectKind::Liquify,
        EffectKind::Glow,
        EffectKind::Bloom,
        EffectKind::LightSweep,
        EffectKind::Glitch,
        EffectKind::MotionTile,
        EffectKind::Pixelate,
        EffectKind::Halftone,
        EffectKind::Fill,
        EffectKind::GradientRamp,
        EffectKind::FractalNoise,
        EffectKind::Outline,
        EffectKind::DropShadow,
        EffectKind::Swipe,
        EffectKind::TextAnimator,
        EffectKind::Equalizer,
        EffectKind::Compressor,
        EffectKind::Limiter,
        EffectKind::NoiseReduction,
        EffectKind::Reverb,
        EffectKind::Delay,
        EffectKind::Echo,
        EffectKind::Distortion,
        EffectKind::Flanger,
        EffectKind::PitchShift,
        EffectKind::AutoTune,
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
            EffectKind::DirectionalBlur => "Directional Blur",
            EffectKind::Minimax => "Minimax",
            EffectKind::LightSweep => "Light Sweep",
            EffectKind::Optics => "Optics Compensation",
            EffectKind::Glitch => "Glitch",
            EffectKind::Warp => "Warp",
            EffectKind::Swirl => "Swirl",
            EffectKind::Swipe => "Swipe",
            EffectKind::Bloom => "Bloom",
            EffectKind::Toner => "Toner",
            EffectKind::Halftone => "Halftone",
            EffectKind::Posterize => "Posterize",
            EffectKind::BubbleWarp => "Bubble Warp",
            EffectKind::ChromaWarp => "Chroma Warp",
            EffectKind::Ripple => "Ripple",
            EffectKind::Equalizer => "Equalizer",
            EffectKind::Compressor => "Compressor",
            EffectKind::Limiter => "Limiter",
            EffectKind::NoiseReduction => "Noise Reduction",
            EffectKind::Reverb => "Reverb",
            EffectKind::Delay => "Delay",
            EffectKind::Echo => "Echo",
            EffectKind::Distortion => "Distortion",
            EffectKind::Flanger => "Flanger",
            EffectKind::PitchShift => "Pitch Shift",
            EffectKind::AutoTune => "Auto-Tune",
            EffectKind::MeshWarp => "Mesh Warp",
            EffectKind::DepthMap => "Depth Map",
            EffectKind::Fill => "Fill",
            EffectKind::GradientRamp => "Gradient Ramp",
            EffectKind::FractalNoise => "Fractal Noise",
            EffectKind::Levels => "Levels",
            EffectKind::RadialBlur => "Radial Blur",
            EffectKind::Outline => "Stroke",
            EffectKind::DropShadow => "Drop Shadow",
            EffectKind::TimeEcho => "Echo (time)",
            EffectKind::Liquify => "Liquify",
            EffectKind::TextAnimator => "Text Animator",
        }
    }

    pub fn category(self) -> &'static str {
        match self {
            EffectKind::Wiggle
            | EffectKind::Shake
            | EffectKind::FrameLock
            | EffectKind::MotionBlur
            | EffectKind::TimeEcho => "Motion",
            EffectKind::Blur
            | EffectKind::DirectionalBlur
            | EffectKind::ZoomBlur
            | EffectKind::RadialBlur
            | EffectKind::Sharpen => "Blur & Sharpen",
            EffectKind::Minimax | EffectKind::DepthMap => "Channel",
            EffectKind::Color | EffectKind::Toner | EffectKind::Posterize | EffectKind::Levels => "Color",
            EffectKind::ChromaKey => "Keying",
            EffectKind::Lens
            | EffectKind::Optics
            | EffectKind::TurbulentDisplace
            | EffectKind::Bulge
            | EffectKind::Swirl
            | EffectKind::Ripple
            | EffectKind::Warp
            | EffectKind::BubbleWarp
            | EffectKind::ChromaWarp
            | EffectKind::MeshWarp
            | EffectKind::Liquify => "Distort",
            EffectKind::Glow
            | EffectKind::Bloom
            | EffectKind::LightSweep
            | EffectKind::Glitch
            | EffectKind::MotionTile
            | EffectKind::Pixelate
            | EffectKind::Halftone => "Stylize",
            EffectKind::Fill
            | EffectKind::GradientRamp
            | EffectKind::FractalNoise
            | EffectKind::Outline
            | EffectKind::DropShadow => "Generate",
            EffectKind::Swipe => "Transition",
            EffectKind::TextAnimator => "Text",
            _ => "Audio",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            EffectKind::Wiggle => "Moves the layer randomly, like AE's wiggle(): position, size, rotation and opacity each with their own amount",
            EffectKind::Shake => "Shake inside the layer's frame, edges filled by tiling or mirroring. Styles: camera, handheld, earthquake, vibrate, swing (back and forth along Swing angle), and impact hits on the layer's markers (Mark beats). Add Motion Blur to blur it",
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
            EffectKind::MotionTile => "Repeats the layer in tiles, mirrored or not. Output width/height spreads the tiles past the layer (and the frame) while the picture keeps its size; Tile width/height makes each tile smaller",
            EffectKind::Pixelate => "Big square pixels (mosaic)",
            EffectKind::Halftone => "Print dot screen: black & white, CMYK color or the picture's own colors, as dots, lines or squares",
            EffectKind::Posterize => "Fewer color steps (flat poster look); Solarize flips the bright half for a burnt, overexposed look",
            EffectKind::Bulge => {
                "Swells the picture around a point, or pinches it in with a negative amount"
            }
            EffectKind::DirectionalBlur => {
                "Blurs along one direction, like fast movement. 0° blurs up and down"
            }
            EffectKind::Minimax => {
                "Grows (Maximum) or shrinks (Minimum) bright areas and edges; Min then Max cleans specks, Max then Min fills holes"
            }
            EffectKind::LightSweep => {
                "A band of light across the layer with a shine on its edges (like CC Light Sweep). Keyframe Center to sweep it"
            }
            EffectKind::Optics => {
                "Fisheye lens bend from a field of view, or Reverse to straighten a wide-angle shot"
            }
            EffectKind::Glitch => {
                "Digital glitch: torn rows that jump sideways, RGB split and scanlines. Moves by itself at Speed"
            }
            EffectKind::Warp => {
                "Bends the picture like text warp: arc, arch, bulge, flag, wave, rise, inflate, squeeze, twist"
            }
            EffectKind::Swirl => "Twists the picture around a center (twirl)",
            EffectKind::Swipe => {
                "Slides the picture out of the frame with motion blur. Keyframe Progress 0 → 100% for a swipe transition"
            }
            EffectKind::Bloom => {
                "Deep, physically based glow: bright parts bloom with a hot core and a wide soft falloff (like Deep Glow)"
            }
            EffectKind::Toner => {
                "Maps dark, middle and bright tones to three colors (tritone / duotone)"
            }
            EffectKind::BubbleWarp => {
                "Bulging bubbles that magnify the picture and drift (warp bubble). Speed animates it without keyframes"
            }
            EffectKind::ChromaWarp => {
                "Flowing warp that pulls red, green and blue apart (warp chroma)"
            }
            EffectKind::Ripple => "Water ripples spreading from a point. Speed animates them without keyframes",
            EffectKind::Equalizer => "Sound: low cut, low / mid / high bands and high cut (EQ)",
            EffectKind::Compressor => "Sound: evens out loud and quiet parts",
            EffectKind::Limiter => "Sound: never louder than the ceiling (no clipping)",
            EffectKind::NoiseReduction => "Sound: removes steady hiss, hum and room noise (learns the noise by itself)",
            EffectKind::Reverb => "Sound: room echo, from a small room to a hall",
            EffectKind::Delay => "Sound: repeats the sound after a time; Ping-pong bounces left and right",
            EffectKind::Echo => "Sound: fading repeats that get darker, like a canyon or tape echo",
            EffectKind::Distortion => "Sound: drive, clip, fuzz or bitcrush",
            EffectKind::Flanger => "Sound: sweeping jet-plane whoosh",
            EffectKind::PitchShift => "Sound: higher or lower voice without changing speed",
            EffectKind::TextAnimator => "Animates a text layer letter by letter (AE text animator): the letters in the range get the position, scale, rotation and opacity here. Key Start / End / Offset, or pick a preset on its header (typewriter, fade up, pop, wave …)",
            EffectKind::Fill => "Paints the layer one color, keeping its shape",
            EffectKind::GradientRamp => "A color gradient between two points (linear or radial), inside the layer's shape",
            EffectKind::FractalNoise => "Cloudy noise for smoke, fog, textures and transitions. Basic or Turbulent; Speed moves it without keyframes",
            EffectKind::Levels => "Input and output black / white points and gamma (AE Levels)",
            EffectKind::RadialBlur => "Blurs around a point: Spin turns, Zoom rushes toward the center",
            EffectKind::Outline => "An outline around the layer's shape (cut-out characters, text), drawn behind it",
            EffectKind::DropShadow => "A soft shadow from the layer's shape, at a direction and distance. Shadow only hides the layer",
            EffectKind::TimeEcho => "Earlier (or later) frames of the layer trail behind it, fading by Decay",
            EffectKind::DepthMap => "AI depth of a video layer (near = white): show it, add fog by distance, or keep only what's near or far (text behind a person). Analyze the clip once; the depth stays steady from frame to frame",
            EffectKind::MeshWarp => "A grid over the frame: drag its points in the viewer to bend the picture. Click the stopwatch on its header to animate the grid",
            EffectKind::Liquify => "Paint the picture like wet paint in the viewer: push, twirl, pucker, bloat, reconstruct (Liquify brush). Animate with the stopwatch on its header",
            EffectKind::AutoTune => "Sound: pulls a singing voice onto the notes of a key and scale (auto tune; 0 ms is the robotic hard tune)",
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
            EffectKind::DirectionalBlur => DIRECTIONAL_BLUR,
            EffectKind::Minimax => MINIMAX,
            EffectKind::LightSweep => LIGHT_SWEEP,
            EffectKind::Optics => OPTICS,
            EffectKind::Glitch => GLITCH,
            EffectKind::Warp => WARP,
            EffectKind::Swirl => SWIRL,
            EffectKind::Swipe => SWIPE,
            EffectKind::Bloom => BLOOM,
            EffectKind::Toner => TONER,
            EffectKind::Halftone => HALFTONE,
            EffectKind::Posterize => POSTERIZE,
            EffectKind::BubbleWarp => BUBBLE_WARP,
            EffectKind::ChromaWarp => CHROMA_WARP,
            EffectKind::Ripple => RIPPLE,
            EffectKind::Equalizer => EQUALIZER,
            EffectKind::Compressor => COMPRESSOR,
            EffectKind::Limiter => LIMITER,
            EffectKind::NoiseReduction => NOISE_REDUCTION,
            EffectKind::Reverb => REVERB,
            EffectKind::Delay => DELAY,
            EffectKind::Echo => ECHO,
            EffectKind::Distortion => DISTORTION,
            EffectKind::Flanger => FLANGER,
            EffectKind::PitchShift => PITCH_SHIFT,
            EffectKind::AutoTune => AUTO_TUNE,
            EffectKind::MeshWarp => MESH_WARP,
            EffectKind::DepthMap => DEPTH_MAP,
            EffectKind::Fill => FILL,
            EffectKind::GradientRamp => GRADIENT_RAMP,
            EffectKind::FractalNoise => FRACTAL_NOISE,
            EffectKind::Levels => LEVELS,
            EffectKind::RadialBlur => RADIAL_BLUR,
            EffectKind::Outline => OUTLINE,
            EffectKind::DropShadow => DROP_SHADOW,
            EffectKind::TimeEcho => TIME_ECHO,
            EffectKind::Liquify => LIQUIFY,
            EffectKind::TextAnimator => TEXT_ANIMATOR,
        }
    }

    /// Runs on the GPU on the layer's pixels (the rest change placement or time).
    pub fn is_pixel(self) -> bool {
        !matches!(self, EffectKind::Wiggle | EffectKind::Shake | EffectKind::FrameLock | EffectKind::MotionBlur | EffectKind::TimeEcho | EffectKind::TextAnimator) && !self.is_audio()
    }

    /// Changes the layer's sound (Vault: 76 - Audio FX & Voice Over), not its picture.
    pub fn is_audio(self) -> bool {
        matches!(
            self,
            EffectKind::Equalizer
                | EffectKind::Compressor
                | EffectKind::Limiter
                | EffectKind::NoiseReduction
                | EffectKind::Reverb
                | EffectKind::Delay
                | EffectKind::Echo
                | EffectKind::Distortion
                | EffectKind::Flanger
                | EffectKind::PitchShift
                | EffectKind::AutoTune
        )
    }
}

/// Ready-made settings of an effect (Effects & Presets › Presets): name, effect, (param, value).
pub const PRESETS: &[(&str, EffectKind, &[(usize, f64)])] = &[
    ("Wiggle rotation", EffectKind::Wiggle, &[(2, 0.0), (3, 0.0), (5, 15.0)]),
    ("Wiggle scale", EffectKind::Wiggle, &[(2, 0.0), (3, 0.0), (4, 12.0)]),
    ("Wiggle position and rotation", EffectKind::Wiggle, &[(2, 30.0), (3, 30.0), (5, 10.0)]),
    ("Wiggle everything", EffectKind::Wiggle, &[(2, 25.0), (3, 25.0), (4, 8.0), (5, 10.0), (6, 20.0)]),
];

/// What the effect library hands to a layer: an effect, or one of its presets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FxItem {
    pub kind: EffectKind,
    /// index into `PRESETS`
    pub preset: Option<usize>,
}

impl FxItem {
    pub fn effect(self) -> Effect {
        let mut e = Effect::new(self.kind);
        if let Some((_, kind, vals)) = self.preset.and_then(|i| PRESETS.get(i))
            && *kind == self.kind
        {
            for &(i, v) in *vals {
                e.params[slots(self.kind, i).start] = Prop::new(v);
            }
        }
        e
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
    /// Mesh Warp's points / Liquify's painted field (offsets in comp pixels)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<Grid>,
}

/// Liquify paints on a grid this fine over the frame.
pub const LIQUIFY_CELLS: usize = 47;

/// Points over the layer, `cols + 1` × `rows + 1`, each moved by an offset in the layer's own
/// pixels, so the mesh rides along when the layer moves, turns or scales; keyframes hold the
/// whole set (like AE's Distortion Mesh).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
    pub offsets: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<GridKey>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GridKey {
    pub t: f64,
    pub offsets: Vec<[f64; 2]>,
}

impl Grid {
    pub fn new(cols: usize, rows: usize) -> Self {
        Grid { cols, rows, offsets: vec![[0.0; 2]; (cols + 1) * (rows + 1)], keys: Vec::new() }
    }

    /// Offsets at `t` (eased between keys).
    pub fn at(&self, t: f64) -> Vec<[f64; 2]> {
        let k = &self.keys;
        let (Some(first), Some(last)) = (k.first(), k.last()) else { return self.offsets.clone() };
        if t <= first.t {
            return first.offsets.clone();
        }
        if t >= last.t {
            return last.offsets.clone();
        }
        let j = k.iter().position(|key| key.t >= t).unwrap_or(k.len() - 1);
        let (a, b) = (&k[j - 1], &k[j]);
        let x = (t - a.t) / (b.t - a.t);
        let e = x * x * (3.0 - 2.0 * x);
        a.offsets.iter().zip(&b.offsets).map(|(p, q)| [p[0] + (q[0] - p[0]) * e, p[1] + (q[1] - p[1]) * e]).collect()
    }

    /// The offsets to edit at `t` (a key there once the grid is animated).
    pub fn edit_at(&mut self, t: f64) -> &mut Vec<[f64; 2]> {
        if self.keys.is_empty() {
            return &mut self.offsets;
        }
        let i = match self.keys.iter().position(|k| (k.t - t).abs() < 1e-4) {
            Some(i) => i,
            None => {
                let offsets = self.at(t);
                self.keys.push(GridKey { t, offsets });
                self.keys.sort_by(|a, b| a.t.total_cmp(&b.t));
                self.keys.iter().position(|k| (k.t - t).abs() < 1e-4).expect("just added")
            }
        };
        &mut self.keys[i].offsets
    }

    pub fn toggle_key(&mut self, t: f64) {
        if let Some(i) = self.keys.iter().position(|k| (k.t - t).abs() < 1e-4) {
            let o = self.keys.remove(i).offsets;
            if self.keys.is_empty() {
                self.offsets = o;
            }
        } else {
            let offsets = self.at(t);
            self.keys.push(GridKey { t, offsets });
            self.keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        }
    }

    /// Rest position of point `i` in the layer's own pixels (0, 0 at its center) for a layer
    /// `w` × `h` big.
    pub fn rest(&self, i: usize, w: f64, h: f64) -> [f64; 2] {
        let (c, r) = (i % (self.cols + 1), i / (self.cols + 1));
        [(c as f64 / self.cols as f64 - 0.5) * w, (r as f64 / self.rows as f64 - 0.5) * h]
    }

    /// The offset at fractional grid position (`gx` 0..cols, `gy` 0..rows), along Catmull-Rom
    /// curves through the points: a bent grid bends smoothly instead of in straight pieces.
    pub fn curve_at(&self, offs: &[[f64; 2]], gx: f64, gy: f64) -> [f64; 2] {
        let (nc, nr) = (self.cols + 1, self.rows + 1);
        let at = |c: isize, r: isize| offs[(r.clamp(0, nr as isize - 1) as usize) * nc + c.clamp(0, nc as isize - 1) as usize];
        let cr = |p0: f64, p1: f64, p2: f64, p3: f64, t: f64| 0.5 * (2.0 * p1 + (p2 - p0) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t * t * t);
        let rx = (gx.floor() as isize).clamp(0, self.cols as isize - 1);
        let ry = (gy.floor() as isize).clamp(0, self.rows as isize - 1);
        let (tx, ty) = (gx - rx as f64, gy - ry as f64);
        let mut v = [0.0; 2];
        for (k, vk) in v.iter_mut().enumerate() {
            let row = |r: isize| cr(at(rx - 1, r)[k], at(rx, r)[k], at(rx + 1, r)[k], at(rx + 2, r)[k], tx);
            *vk = cr(row(ry - 1), row(ry), row(ry + 1), row(ry + 2), ty);
        }
        v
    }

    /// The offsets resampled to `n + 1` × `n + 1` points along those curves (for the GPU).
    pub fn smooth(&self, offs: &[[f64; 2]], n: usize) -> Vec<[f64; 2]> {
        let mut out = Vec::with_capacity((n + 1) * (n + 1));
        for j in 0..=n {
            for i in 0..=n {
                out.push(self.curve_at(offs, i as f64 / n as f64 * self.cols as f64, j as f64 / n as f64 * self.rows as f64));
            }
        }
        out
    }
}

impl Effect {
    pub fn new(kind: EffectKind) -> Self {
        let grid = match kind {
            EffectKind::MeshWarp => Some(Grid::new(3, 3)),
            EffectKind::Liquify => Some(Grid::new(LIQUIFY_CELLS, LIQUIFY_CELLS)),
            _ => None,
        };
        Effect { id: Uuid::new_v4(), kind, enabled: true, params: kind.params().iter().flat_map(default_props).collect(), grid }
    }

    /// Fill params added in a newer version (older files carry fewer).
    pub fn normalize(&mut self) {
        let want: Vec<Prop> = self.kind.params().iter().flat_map(default_props).collect();
        if self.params.len() < want.len() {
            self.params.extend_from_slice(&want[self.params.len()..]);
        }
    }

    /// Mesh Warp: make the grid match its Rows / Columns (a new size starts flat, like AE).
    pub fn fit_grid(&mut self) {
        if self.kind != EffectKind::MeshWarp {
            if self.kind == EffectKind::Liquify && self.grid.is_none() {
                self.grid = Some(Grid::new(LIQUIFY_CELLS, LIQUIFY_CELLS));
            }
            return;
        }
        let (cols, rows) = (self.value(1, 0.0).round() as usize, self.value(0, 0.0).round() as usize);
        if self.grid.as_ref().is_none_or(|g| g.cols != cols || g.rows != rows) {
            self.grid = Some(Grid::new(cols.max(1), rows.max(1)));
        }
    }

    /// Value of param `i` at `t` (first prop of a color), kept above its min and, when
    /// `capped` (or a sound effect), below its max.
    pub fn value(&self, i: usize, t: f64) -> f64 {
        let def = &self.kind.params()[i];
        let v = self.params.get(slots(self.kind, i).start).map(|p| p.value_at(t)).unwrap_or(def.default);
        if def.capped() || self.kind.is_audio() { v.clamp(def.min, def.max) } else { v.max(def.min) }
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
        if style == 5 {
            // swing: a smooth back-and-forth along the angle (Amount = how far, Frequency = swings a second),
            // tilting with Rotation as it goes; Twitch still adds jolts
            let a = e.value(10, t).to_radians();
            let wave = (std::f64::consts::TAU * freq * t + (hash(seed, 0) + 1.0) * 0.5).sin() * k;
            s.x += amount * wave * a.cos();
            s.y += amount * wave * a.sin();
            s.rotation += rot * wave;
            s.zoom += zoom;
            continue;
        }
        s.x += if dir == 2 { 0.0 } else { n(0) * amount * k };
        s.y += if dir == 1 { 0.0 } else { n(1) * amount * k };
        s.rotation += n(2) * rot * k;
        s.zoom += zoom + n(3).abs() * zoom * k;
    }
    out
}

/// How one letter of a text layer moves: added offset (px), scale factor, rotation (°), opacity factor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letter {
    pub dx: f64,
    pub dy: f64,
    pub scale: f64,
    pub rot: f64,
    pub opacity: f64,
}

/// Per-character state from the layer's Text Animators (one entry per char of `text`), plus the
/// extra letter spacing. None when the layer has no enabled animator.
pub fn text_letters(effects: &[Effect], t: f64, text: &str) -> Option<(Vec<Letter>, f64)> {
    let anims: Vec<&Effect> = effects.iter().filter(|e| e.enabled && e.kind == EffectKind::TextAnimator).collect();
    if anims.is_empty() {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = vec![Letter { dx: 0.0, dy: 0.0, scale: 1.0, rot: 0.0, opacity: 1.0 }; chars.len()];
    let mut tracking = 0.0;
    for e in anims {
        let v = |i: usize| e.value(i, t);
        tracking += v(12);
        // unit of each char (letter / word / line); spaces and line breaks belong to none
        let based = e.choice(4, t);
        let mut unit = vec![None; chars.len()];
        let mut n = 0usize;
        let mut in_word = false;
        for (i, c) in chars.iter().enumerate() {
            match based {
                1 => {
                    if c.is_whitespace() {
                        in_word = false;
                    } else {
                        if !in_word {
                            n += 1;
                            in_word = true;
                        }
                        unit[i] = Some(n - 1);
                    }
                }
                2 => {
                    if *c == '\n' {
                        in_word = false;
                    } else {
                        if !in_word {
                            n += 1;
                            in_word = true;
                        }
                        unit[i] = Some(n - 1);
                    }
                }
                _ => {
                    if !c.is_whitespace() {
                        unit[i] = Some(n);
                        n += 1;
                    }
                }
            }
        }
        if n == 0 {
            continue;
        }
        // shuffled order (Randomize), the same every frame for a seed
        let mut order: Vec<usize> = (0..n).collect();
        if e.choice(5, t) == 1 {
            let seed = v(6) as u32;
            for k in (1..n).rev() {
                let j = ((hash(seed, k as i64) + 1.0) / 2.0 * (k + 1) as f64) as usize;
                order.swap(k, j.min(k));
            }
        }
        let (mut s, mut en) = ((v(0) + v(2)) / 100.0 * n as f64, (v(1) + v(2)) / 100.0 * n as f64);
        if s > en {
            std::mem::swap(&mut s, &mut en);
        }
        let shape = e.choice(3, t);
        let amount = |u: f64| -> f64 {
            if shape == 0 {
                return ((u + 1.0).min(en) - u.max(s)).clamp(0.0, 1.0);
            }
            let c = u + 0.5;
            if en - s < 1e-9 || c < s || c > en {
                return 0.0;
            }
            let x = (c - s) / (en - s);
            match shape {
                1 => x,
                2 => 1.0 - x,
                3 => 1.0 - (2.0 * x - 1.0).abs(),
                4 => (1.0 - (2.0 * x - 1.0).powi(2)).max(0.0).sqrt(),
                _ => {
                    let k = 1.0 - (2.0 * x - 1.0).abs();
                    k * k * (3.0 - 2.0 * k)
                }
            }
        };
        let (wave_h, wave_f, wave_l) = (v(13), v(14), v(15).max(0.01));
        for (i, l) in out.iter_mut().enumerate() {
            let Some(u) = unit[i] else { continue };
            let a = amount(order[u] as f64);
            l.dx += v(7) * a;
            l.dy += v(8) * a + wave_h * (std::f64::consts::TAU * (wave_f * t - u as f64 / wave_l)).sin();
            l.scale *= 1.0 + (v(9) / 100.0 - 1.0) * a;
            l.rot += v(10) * a;
            l.opacity *= 1.0 + (v(11) / 100.0 - 1.0) * a;
        }
    }
    Some((out, tracking))
}

/// Ready-made Text Animator settings: (name, values by param index, Start keyed 0 → 100 over `secs`).
pub const TEXT_PRESETS: &[(&str, &[(usize, f64)], f64)] = &[
    ("Typewriter", &[(11, 0.0), (3, 0.0)], 1.0),
    ("Fade up", &[(11, 0.0), (8, 60.0), (3, 1.0)], 1.0),
    ("Pop in", &[(11, 0.0), (9, 0.0), (3, 1.0)], 0.8),
    ("Slide in", &[(11, 0.0), (7, -200.0), (3, 1.0)], 1.0),
    ("Random letters", &[(11, 0.0), (5, 1.0), (3, 0.0)], 1.0),
    ("Spin in", &[(11, 0.0), (10, -180.0), (9, 0.0), (3, 1.0)], 1.0),
    ("Wave", &[(13, 30.0), (14, 1.5)], 0.0),
];

/// A fresh Text Animator set to preset `k` of TEXT_PRESETS, Start keyed 0 → 100 % from `t`.
pub fn text_preset(k: usize, t: f64) -> Effect {
    let (_, vals, secs) = TEXT_PRESETS[k];
    let mut fresh = Effect::new(EffectKind::TextAnimator);
    for &(i, v) in vals {
        fresh.params[slots(EffectKind::TextAnimator, i).start] = Prop::new(v);
    }
    if secs > 0.0 {
        let start = &mut fresh.params[0];
        start.set_key(t, 0.0);
        start.set_key(t + secs, 100.0);
        for k in start.keys.iter_mut() {
            crate::anim::Ease::Easy.apply(k);
        }
    }
    fresh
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
/// Echo (time): the layer at earlier (or later) times, oldest first, with each copy's opacity;
/// the newest is the frame itself. `None` without an enabled Echo.
pub fn echo_samples(effects: &[Effect], t: f64) -> Option<Vec<(f64, f32)>> {
    let e = effects.iter().find(|e| e.enabled && e.kind == EffectKind::TimeEcho)?;
    let (dt, n) = (e.value(0, t), e.value(1, t).round().clamp(1.0, 30.0) as usize);
    let (first, decay) = ((e.value(2, t) / 100.0).clamp(0.0, 1.0), (e.value(3, t) / 100.0).clamp(0.0, 1.0));
    // copy k (0 = the frame) sits k echo-times away with intensity first × decay^k
    Some((0..=n).rev().map(|k| (t + dt * k as f64, if k == 0 { 1.0 } else { (first * decay.powi(k as i32 - 1)) as f32 })).collect())
}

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
    fn open_ended_values_go_past_the_slider() {
        let param = |k: EffectKind, name: &str| *k.params().iter().find(|d| d.name == name).unwrap();
        assert!(!param(EffectKind::Blur, "Blurriness").capped());
        assert!(!param(EffectKind::RadialBlur, "Amount").capped());
        assert!(!param(EffectKind::Glow, "Radius").capped());
        assert!(param(EffectKind::Fill, "Opacity").capped());
        assert!(param(EffectKind::Levels, "Input white").capped());
        assert!(param(EffectKind::MotionBlur, "Samples").capped());
        assert!(param(EffectKind::TimeEcho, "Number of echoes").capped());
        assert!(param(EffectKind::Optics, "Field of view").capped());
        for (k, name) in [(EffectKind::Lens, "Distortion"), (EffectKind::Bulge, "Amount"), (EffectKind::Warp, "Bend"), (EffectKind::ZoomBlur, "Amount"), (EffectKind::Shake, "Rotation"), (EffectKind::Shake, "Zoom")] {
            assert!(!param(k, name).capped(), "{name}");
        }
        assert!(param(EffectKind::Shake, "Twitch").capped());
        let mut e = Effect::new(EffectKind::Blur);
        e.params[0] = crate::anim::Prop::new(2000.0);
        assert_eq!(e.value(0, 0.0), 2000.0);
        e.params[0] = crate::anim::Prop::new(-5.0);
        assert_eq!(e.value(0, 0.0), 0.0);
    }

    #[test]
    fn menu_lists_every_effect_once_with_categories_together() {
        let mut seen = std::collections::HashSet::new();
        let mut cats: Vec<&str> = Vec::new();
        for k in EffectKind::ALL {
            assert!(seen.insert(k), "{k:?} twice");
            if cats.last() != Some(&k.category()) {
                assert!(
                    !cats.contains(&k.category()),
                    "{} split in the menu",
                    k.category()
                );
                cats.push(k.category());
            }
            let e = Effect::new(k);
            assert_eq!(
                e.params.len(),
                (0..k.params().len())
                    .map(|i| slots(k, i).len())
                    .sum::<usize>()
            );
        }
    }

    #[test]
    fn text_animator_typewriter_and_wave() {
        let mut e = Effect::new(EffectKind::TextAnimator);
        e.params[11] = Prop::new(0.0); // opacity 0 in the range
        e.params[0] = Prop::new(50.0); // the range starts halfway: the first half shows
        let (l, _) = text_letters(&[e.clone()], 0.0, "ab cd").unwrap();
        assert_eq!(l.iter().map(|x| x.opacity).collect::<Vec<_>>(), vec![1.0, 1.0, 1.0, 0.0, 0.0]);
        e.params[4] = Prop::new(1.0); // by words: 2 units, start at 50% hides the second word
        let (l, _) = text_letters(&[e.clone()], 0.0, "ab cd").unwrap();
        assert_eq!((l[1].opacity, l[3].opacity), (1.0, 0.0));
        let mut w = Effect::new(EffectKind::TextAnimator);
        w.params[13] = Prop::new(10.0);
        let (l, _) = text_letters(&[w], 0.1, "abcdef").unwrap();
        assert!(l.iter().any(|x| x.dy > 5.0) && l.iter().any(|x| x.dy < 0.0) && l.iter().all(|x| x.opacity == 1.0));
        assert!(text_letters(&[], 0.0, "x").is_none());
    }

    #[test]
    fn mesh_rests_on_the_layer_and_smooths_through_its_points() {
        let mut g = Grid::new(2, 2);
        assert_eq!(g.rest(0, 200.0, 100.0), [-100.0, -50.0]);
        assert_eq!(g.rest(8, 200.0, 100.0), [100.0, 50.0]);
        g.offsets[4] = [10.0, 0.0]; // the middle point pushed right
        let s = g.smooth(&g.offsets, 8);
        assert_eq!(s.len(), 81);
        // the curve passes through the moved point, and is between 0 and it nearby
        assert!((s[4 * 9 + 4][0] - 10.0).abs() < 1e-9);
        let near = s[4 * 9 + 3][0];
        assert!(near > 0.0 && near < 10.0, "{near}");
        assert!(s[0][0].abs() < 1e-9);
    }

    #[test]
    fn presets_set_their_values() {
        for (k, (name, kind, vals)) in PRESETS.iter().enumerate() {
            let e = FxItem { kind: *kind, preset: Some(k) }.effect();
            for &(i, v) in *vals {
                assert_eq!(e.value(i, 0.0), v, "{name}");
            }
        }
        let rot = FxItem { kind: EffectKind::Wiggle, preset: Some(0) }.effect();
        assert_eq!(rot.value(5, 0.0), 15.0); // Rotation
    }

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
        // swing: back and forth along 90° (up-down), never sideways, reaching Amount
        let mut sw = Effect::new(EffectKind::Shake);
        sw.params[7] = Prop::new(5.0);
        sw.params[10] = Prop::new(90.0);
        let fx = [sw];
        let ys: Vec<f64> = (0..300).map(|i| shake(&fx, i as f64 / 300.0, &[]).unwrap().y).collect();
        assert!(ys.iter().cloned().fold(0.0, f64::max) > 29.0 && ys.iter().cloned().fold(0.0, f64::min) < -29.0);
        assert!(shake(&fx, 0.123, &[]).unwrap().x.abs() < 1e-9);
        // horizontal only
        let mut h = Effect::new(EffectKind::Shake);
        h.params[8] = Prop::new(1.0);
        assert_eq!(shake(&[h], 0.37, &[]).unwrap().y, 0.0);
    }
}
