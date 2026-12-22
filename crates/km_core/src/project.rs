//! The project data model. Every piece has a stable UUID so renames never break references.
use crate::anim::{Key, Prop};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: Uuid,
    pub name: String,
    pub media: Vec<Media>,
    pub comps: Vec<Comp>,
    pub active_comp: Uuid,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Media {
    pub id: Uuid,
    pub name: String,
    /// Absolute path when imported; relinking also tries it relative to the project file.
    pub path: PathBuf,
    pub kind: MediaKind,
    /// filled by probing the file on import (FFmpeg for video, the image header for pictures)
    #[serde(default)]
    pub info: Option<MediaInfo>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaInfo {
    pub width: u32,
    pub height: u32,
    /// frames per second (0 for still images)
    pub fps: f64,
    /// seconds (0 for still images)
    pub duration: f64,
    /// the file has a sound track
    #[serde(default)]
    pub has_audio: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaKind {
    Image,
    Video,
    Audio,
    /// a 3D model (glTF / GLB / OBJ)
    Model,
    Other,
}

impl MediaKind {
    pub fn from_path(path: &std::path::Path) -> Self {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        match ext.as_str() {
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "tif" | "tiff" | "bmp" => MediaKind::Image,
            "mp4" | "mov" | "mkv" | "webm" | "avi" => MediaKind::Video,
            "wav" | "mp3" | "aac" | "flac" | "ogg" | "m4a" => MediaKind::Audio,
            "glb" | "gltf" | "obj" => MediaKind::Model,
            _ => MediaKind::Other,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Comp {
    pub id: Uuid,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// seconds
    pub duration: f64,
    pub background: [u8; 3],
    /// index 0 is the top layer, like AE
    pub layers: Vec<Layer>,
    /// AE work area: playback loops inside it. `None` end = the whole comp.
    #[serde(default)]
    pub work_start: f64,
    #[serde(default)]
    pub work_end: Option<f64>,
    /// comp markers (beats, cuts, notes)
    #[serde(default)]
    pub markers: Vec<Marker>,
    /// 3D mode: the Viewer shows the camera and a free view with the 3D tools (Vault: 78)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub three_d: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    /// seconds, comp time
    pub t: f64,
    #[serde(default)]
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: Uuid,
    pub name: String,
    pub kind: LayerKind,
    pub start: f64,
    pub end: f64,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    pub transform: Transform,
    /// parent layer (AE "Parent & Link"): this layer's transform is relative to the parent's
    #[serde(default)]
    pub parent: Option<Uuid>,
    /// layer markers, in comp time
    #[serde(default)]
    pub markers: Vec<Marker>,
    /// speaker switch: the layer's sound plays and exports
    #[serde(default = "yes")]
    pub audio_on: bool,
    /// a sound-only copy of a video layer ("Separate audio"); nothing is drawn
    #[serde(default)]
    pub audio_only: bool,
    /// label color slot (AE label); `None` = picked from the id, so it never changes with the stack order
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<u8>,
    /// AE "Slider Control" effects: named numbers that can be keyframed (audio amplitude lives here)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sliders: Vec<Slider>,
    /// AE Time Remap: which second of the source shows at each comp time (picture and sound).
    /// `None` plays the source straight from `start`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_remap: Option<Prop>,
    /// AE Audio Levels: left and right channel gain in dB (0 = as recorded), keyframable
    #[serde(default, skip_serializing_if = "levels_untouched")]
    pub audio_levels: [Prop; 2],
    /// comp time where second 0 of the source sits; `None` = at `start`. Set by Split, so the
    /// second piece starts mid-clip (AE: a layer's start time vs its in point)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_origin: Option<f64>,
    /// effect stack, top first (Vault: 70 - Effects)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<crate::fx::Effect>,
    /// AE masks, top first (Vault: 72 - Masks, Pen & Shortcuts)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<crate::path::Mask>,
    /// move along another layer's mask path
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<Follow>,
    /// text set along one of this layer's own masks (AE Path Options)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_path: Option<TextPath>,
    /// how frames between the source's frames are made when the layer plays slower (AE Frame Blending)
    #[serde(default, skip_serializing_if = "FrameBlend::is_off")]
    pub frame_blend: FrameBlend,
    /// tracked points (AE Tracker)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<crate::track::Track>,
    /// font file of a text layer (`None` = the app's font); a missing file falls back to it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<PathBuf>,
    /// how a text layer's lines line up with each other (AE Paragraph)
    #[serde(default, skip_serializing_if = "TextAlign::is_left")]
    pub align: TextAlign,
    /// extra space between a text layer's letters, px (AE Tracking)
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tracking: f64,
    /// how the layer mixes with what's under it (AE Mode)
    #[serde(default, skip_serializing_if = "BlendMode::is_normal")]
    pub blend: BlendMode,
    /// show the layer only through another layer (AE Track Matte); the matte layer itself is hidden
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matte: Option<Matte>,
    /// 3D layer (or a camera's own values); `None` = 2D
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub three: Option<Three>,
    /// AE adjustment layer: draws nothing itself; its effects change everything under it,
    /// inside its own shape (Vault: 82 - Shape, Adjustment & Motion Paths)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adjustment: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlendMode {
    #[default]
    Normal,
    Add,
    Screen,
    Lighten,
    ColorDodge,
    Multiply,
    Darken,
    ColorBurn,
    Overlay,
    SoftLight,
    HardLight,
    Difference,
    Exclusion,
}

impl BlendMode {
    pub const ALL: [BlendMode; 13] = [
        BlendMode::Normal,
        BlendMode::Add,
        BlendMode::Screen,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::Multiply,
        BlendMode::Darken,
        BlendMode::ColorBurn,
        BlendMode::Overlay,
        BlendMode::SoftLight,
        BlendMode::HardLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
    ];

    pub fn is_normal(&self) -> bool {
        *self == BlendMode::Normal
    }

    pub fn label(self) -> &'static str {
        match self {
            BlendMode::Normal => "Normal",
            BlendMode::Add => "Add",
            BlendMode::Screen => "Screen",
            BlendMode::Lighten => "Lighten",
            BlendMode::ColorDodge => "Color Dodge",
            BlendMode::Multiply => "Multiply",
            BlendMode::Darken => "Darken",
            BlendMode::ColorBurn => "Color Burn",
            BlendMode::Overlay => "Overlay",
            BlendMode::SoftLight => "Soft Light",
            BlendMode::HardLight => "Hard Light",
            BlendMode::Difference => "Difference",
            BlendMode::Exclusion => "Exclusion",
        }
    }

    /// Index the blend shader uses.
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MatteMode {
    Alpha,
    AlphaInverted,
    Luma,
    LumaInverted,
}

impl MatteMode {
    pub const ALL: [MatteMode; 4] = [MatteMode::Alpha, MatteMode::AlphaInverted, MatteMode::Luma, MatteMode::LumaInverted];
    pub fn label(self) -> &'static str {
        match self {
            MatteMode::Alpha => "Alpha Matte",
            MatteMode::AlphaInverted => "Alpha Inverted Matte",
            MatteMode::Luma => "Luma Matte",
            MatteMode::LumaInverted => "Luma Inverted Matte",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Matte {
    pub layer: Uuid,
    pub mode: MatteMode,
}

/// 3D values (AE 3D layer switch): depth and the two extra rotations. Cameras also use `zoom`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Three {
    /// position Z: + goes away from the viewer
    pub z: Prop,
    /// degrees
    pub rot_x: Prop,
    pub rot_y: Prop,
    /// camera only: distance to the image plane in px (bigger = longer lens)
    #[serde(default)]
    pub zoom: Prop,
    /// text, solids and pictures: thickness in px (drawn as stacked slices)
    #[serde(default)]
    pub depth: f64,
    /// cameras and lights: always face this layer (AE's point of interest)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_at: Option<Uuid>,
    /// camera: distance in focus in px (0 = the zoom distance) and how much the rest blurs (0 = sharp)
    #[serde(default)]
    pub focus: Prop,
    #[serde(default)]
    pub blur: Prop,
    /// light: how dark its shadows are in % (0 = no shadows)
    #[serde(default)]
    pub shadow: f64,
}

impl Three {
    pub fn new() -> Self {
        Three { z: Prop::new(0.0), rot_x: Prop::new(0.0), rot_y: Prop::new(0.0), zoom: Prop::new(0.0), depth: 0.0, look_at: None, focus: Prop::new(0.0), blur: Prop::new(0.0), shadow: 0.0 }
    }
}

impl Default for Three {
    fn default() -> Self {
        Self::new()
    }
}

/// AE's default comp camera: a 50 mm lens (39.6° across the width).
pub fn default_zoom(width: u32) -> f64 {
    width as f64 / 2.0 / (39.6f64.to_radians() / 2.0).tan()
}

/// A layer riding a path: `progress` 0..100 % along mask `mask` of layer `layer`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Follow {
    pub layer: Uuid,
    pub mask: usize,
    pub progress: Prop,
    /// turn with the path (AE Auto-Orient Along Path)
    pub orient: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextPath {
    pub mask: usize,
    /// pixels along the path before the first letter
    pub margin: Prop,
}

/// AE Frame Blending: Off, Frame Mix (cross-fade neighbours), Pixel Motion (optical flow) or AI
/// (RIFE); the last two make a copy with `factor`× the frames once and play it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameBlend {
    #[default]
    Off,
    Mix,
    Flow { factor: u32 },
    Ai { factor: u32 },
}

impl FrameBlend {
    pub fn is_off(&self) -> bool {
        *self == FrameBlend::Off
    }
}

/// How the lines of a text layer line up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl TextAlign {
    pub const ALL: [TextAlign; 3] = [TextAlign::Left, TextAlign::Center, TextAlign::Right];
    pub fn is_left(&self) -> bool {
        *self == TextAlign::Left
    }
    /// Share of a line's spare width that goes before it.
    pub fn share(self) -> f32 {
        match self {
            TextAlign::Left => 0.0,
            TextAlign::Center => 0.5,
            TextAlign::Right => 1.0,
        }
    }
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn levels_untouched(l: &[Prop; 2]) -> bool {
    l.iter().all(|p| p.v == 0.0 && !p.animated())
}

/// dB to a linear gain; -96 dB and below is silence.
pub fn db_to_gain(db: f64) -> f32 {
    if db <= -96.0 { 0.0 } else { 10f64.powf(db / 20.0) as f32 }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slider {
    pub name: String,
    pub prop: Prop,
}

fn yes() -> bool {
    true
}

impl Layer {
    /// Which label color the layer wears: its own, or one picked from its id.
    pub fn label_index(&self) -> usize {
        match self.label {
            Some(l) => l as usize,
            None => self.id.as_bytes().iter().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(*b as usize)),
        }
    }

    /// Second of the source media that plays at comp time `t`.
    pub fn source_time(&self, t: f64) -> f64 {
        match &self.time_remap {
            Some(p) => p.value_at(t).max(0.0),
            None => t - self.source_origin.unwrap_or(self.start),
        }
    }

    /// The layer's own clock: comp time with Frame Lock applied.
    pub fn local_time(&self, t: f64) -> f64 {
        crate::fx::lock_time(&self.effects, t)
    }

    /// Playback speed at `t` in percent (100 = normal, negative = backwards).
    pub fn speed_at(&self, t: f64) -> f64 {
        let h = 1e-3;
        (self.source_time(t + h) - self.source_time(t - h)) / (2.0 * h) * 100.0
    }

    /// Turn Time Remap on like AE: a key at the in point (0 s) and one at the out point, so
    /// nothing changes until the keys or their curve are edited. Off goes back to straight play.
    pub fn toggle_time_remap(&mut self) {
        self.time_remap = match self.time_remap {
            Some(_) => None,
            None => Some(Prop { v: 0.0, keys: vec![Key::new(self.start, self.source_time(self.start)), Key::new(self.end, self.source_time(self.end))], expr: None }),
        };
    }

    /// Where the layer's own position is at `t` (x, y and Position Z), along its curved motion
    /// path when it has one. Relative to its parent like Position.
    pub fn position_at(&self, t: f64) -> [f64; 3] {
        let flat = Prop::new(0.0);
        let z = self.three.as_ref().map(|th| &th.z).unwrap_or(&flat);
        crate::motion::position([&self.transform.x, &self.transform.y, z], &self.transform.spatial, t)
    }

    /// The position props as the motion path sees them (z is a flat 0 on a 2D layer).
    pub fn position_props(&self) -> [Prop; 3] {
        [self.transform.x.clone(), self.transform.y.clone(), self.three.as_ref().map(|th| th.z.clone()).unwrap_or_default()]
    }

    /// Slide the layer in time, keyframes included (AE: dragging the layer bar).
    pub fn shift_time(&mut self, dt: f64) {
        self.start += dt;
        self.end += dt;
        self.each_key_time(|t| *t += dt);
        for p in self.tracks.iter_mut().flat_map(|tr| [&mut tr.x, &mut tr.y]) {
            for k in &mut p.keys {
                k.t += dt;
            }
        }
        for m in &mut self.markers {
            m.t += dt;
        }
        if let Some(o) = &mut self.source_origin {
            *o += dt;
        }
    }

    /// The time of every keyframe on the layer. Point tracks are left out: they hold one per frame.
    fn each_key_time(&mut self, mut f: impl FnMut(&mut f64)) {
        let mut props = self.kind.props_mut();
        props.extend(self.three.iter_mut().flat_map(|th| [&mut th.z, &mut th.rot_x, &mut th.rot_y, &mut th.zoom, &mut th.focus, &mut th.blur]));
        props.extend(self.transform.props_mut().map(|(_, _, p)| p));
        props.extend(self.sliders.iter_mut().map(|s| &mut s.prop));
        props.extend(self.time_remap.iter_mut());
        props.extend(self.audio_levels.iter_mut());
        props.extend(self.effects.iter_mut().flat_map(|e| e.params.iter_mut()));
        props.extend(self.follow.iter_mut().map(|p| &mut p.progress));
        props.extend(self.text_path.iter_mut().map(|p| &mut p.margin));
        for m in &mut self.masks {
            m.path_keys.iter_mut().for_each(|k| f(&mut k.t));
            props.extend([&mut m.feather, &mut m.opacity, &mut m.expansion]);
        }
        props.into_iter().flat_map(|p| p.keys.iter_mut()).for_each(|k| f(&mut k.t));
        self.transform.spatial.iter_mut().for_each(|s| f(&mut s.t));
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LayerKind {
    Solid { color: [u8; 3], width: u32, height: u32 },
    Text { text: String, size: f32, color: [u8; 3] },
    Media { media: Uuid },
    /// invisible handle that other layers parent to (AE Null Object)
    Null,
    /// parent that also carries visibility and opacity to its children, shown nested in the timeline
    Group,
    /// another comp of the project, drawn as one layer (AE pre-compose / nested comp)
    Comp { comp: Uuid },
    /// the view the 3D layers are seen through (position, rotations, zoom in `three`)
    Camera,
    /// a solid 3D shape: size in px (width, height, depth), its color and how light falls on it
    Shape { shape: Primitive, size: [f64; 3], color: [u8; 3], material: Material },
    /// an imported 3D model: `size` = its largest side in px; `animate` plays the file's animation
    Model { media: Uuid, material: Material, size: f64, animate: bool },
    /// lights 3D layers (position and aim from the transform and `three`)
    Light { light: LightKind, color: [u8; 3], intensity: f64, cone: f64, feather: f64 },
    /// AE shape layer: vector shapes with fill, stroke and Trim / Repeater (Vault: 82)
    Vector(crate::shape::Vector),
    /// particles flying from the layer's position (Vault: 83)
    Particles(crate::particles::Particles),
}

impl LayerKind {
    /// The kind's own keyframable numbers (shape and particle layers): (row name, unit, prop).
    pub fn props(&self) -> Vec<(String, &'static str, &Prop)> {
        match self {
            LayerKind::Vector(v) => v.props(),
            LayerKind::Particles(p) => p.props(),
            _ => Vec::new(),
        }
    }

    /// The same props as `props`, in the same order, to edit.
    pub fn props_mut(&mut self) -> Vec<&mut Prop> {
        match self {
            LayerKind::Vector(v) => v.props_mut(),
            LayerKind::Particles(p) => p.props_mut(),
            _ => Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Primitive {
    Cube,
    Sphere,
    Plane,
    Cylinder,
    Cone,
}

impl Primitive {
    pub const ALL: [Primitive; 5] = [Primitive::Cube, Primitive::Sphere, Primitive::Plane, Primitive::Cylinder, Primitive::Cone];
    pub fn label(self) -> &'static str {
        match self {
            Primitive::Cube => "Cube",
            Primitive::Sphere => "Sphere",
            Primitive::Plane => "Plane",
            Primitive::Cylinder => "Cylinder",
            Primitive::Cone => "Cone",
        }
    }
}

/// Unlit: flat color. Lit: smooth light. Toon: light in hard steps (cartoon look).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Material {
    Unlit,
    Lit,
    Toon,
}

impl Material {
    pub const ALL: [Material; 3] = [Material::Lit, Material::Toon, Material::Unlit];
    pub fn label(self) -> &'static str {
        match self {
            Material::Unlit => "Unlit",
            Material::Lit => "Lit",
            Material::Toon => "Toon",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightKind {
    Ambient,
    Directional,
    Point,
    Spot,
}

impl LightKind {
    pub const ALL: [LightKind; 4] = [LightKind::Point, LightKind::Spot, LightKind::Directional, LightKind::Ambient];
    pub fn label(self) -> &'static str {
        match self {
            LightKind::Ambient => "Ambient",
            LightKind::Directional => "Directional",
            LightKind::Point => "Point",
            LightKind::Spot => "Spot",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub x: Prop,
    pub y: Prop,
    /// percent
    pub scale: Prop,
    /// degrees
    pub rotation: Prop,
    /// percent
    pub opacity: Prop,
    /// Scale Y in percent once the Scale link is off (AE's chain icon); `None` = same as Scale.
    /// shortcut: only the layer's own picture stretches; children get the uniform Scale, upgrade with a full 2D matrix in rig
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_y: Option<Prop>,
    /// curved motion path: tangents of the position keys (empty = straight lines)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spatial: Vec<crate::motion::Spatial>,
    /// AE Auto-Orient: turn to face the way the layer travels
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub orient: bool,
}

impl Transform {
    /// Height stretch of the layer's own picture: Scale Y over Scale (1 when linked).
    pub fn stretch(&self, t: f64) -> f64 {
        match &self.scale_y {
            Some(sy) => {
                let sx = self.scale.value_at(t);
                if sx.abs() < 1e-9 { 1.0 } else { sy.value_at(t) / sx }
            }
            None => 1.0,
        }
    }

    pub fn centered(comp: &Comp) -> Self {
        Transform {
            x: Prop::new(comp.width as f64 / 2.0),
            y: Prop::new(comp.height as f64 / 2.0),
            scale: Prop::new(100.0),
            rotation: Prop::new(0.0),
            opacity: Prop::new(100.0),
            scale_y: None,
            spatial: Vec::new(),
            orient: false,
        }
    }

    /// (label, unit, prop) in display order.
    pub fn props_mut(&mut self) -> [(&'static str, &'static str, &mut Prop); 5] {
        [
            ("Position X", "px", &mut self.x),
            ("Position Y", "px", &mut self.y),
            ("Scale", "%", &mut self.scale),
            ("Rotation", "°", &mut self.rotation),
            ("Opacity", "%", &mut self.opacity),
        ]
    }
}

/// Size presets shown on the Home screen.
#[derive(Clone, Copy, Debug)]
pub struct Preset {
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
}

pub const PRESETS: [Preset; 4] = [
    Preset { name: "9:16 Shorts", width: 1080, height: 1920 },
    Preset { name: "16:9 YouTube", width: 1920, height: 1080 },
    Preset { name: "1:1 Square", width: 1080, height: 1080 },
    Preset { name: "4:5 Post", width: 1080, height: 1350 },
];

/// Video encoders need even sizes; odd input is rounded up.
pub fn even(n: u32) -> u32 {
    (n.max(2) + 1) & !1
}

impl Comp {
    pub fn new(name: &str, width: u32, height: u32, fps: f64, duration: f64) -> Self {
        Comp {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            width: even(width),
            height: even(height),
            fps: fps.clamp(1.0, 240.0),
            duration: duration.max(1.0 / fps.max(1.0)),
            background: [0, 0, 0],
            layers: Vec::new(),
            work_start: 0.0,
            work_end: None,
            markers: Vec::new(),
            three_d: false,
        }
    }

    /// Turn 3D mode on: the first time it adds a camera that sees exactly what the comp showed.
    pub fn enable_3d(&mut self) -> Option<Uuid> {
        self.three_d = true;
        if self.layers.iter().any(|l| l.kind == LayerKind::Camera) {
            return None;
        }
        Some(self.add_layer(LayerKind::Camera, "Camera 1"))
    }

    /// Work area as (start, end) seconds, always inside the comp and at least one frame long.
    pub fn work(&self) -> (f64, f64) {
        let frame = 1.0 / self.fps;
        let end = self.work_end.unwrap_or(self.duration).clamp(frame, self.duration);
        (self.work_start.clamp(0.0, end - frame), end)
    }

    pub fn set_work(&mut self, start: f64, end: f64) {
        let frame = 1.0 / self.fps;
        let end = self.snap(end).clamp(frame, self.duration);
        self.work_start = self.snap(start).clamp(0.0, end - frame);
        self.work_end = if (end - self.duration).abs() < 1e-9 { None } else { Some(end) };
    }

    /// Does this media item carry sound (probed on import)?
    pub fn media_has_audio(&self, media: &[Media], id: Uuid) -> bool {
        media.iter().any(|m| m.id == id && m.info.is_some_and(|i| i.has_audio))
    }

    /// Copy a layer just above itself, like AE's Ctrl+D.
    pub fn duplicate_layer(&mut self, id: Uuid) -> Option<Uuid> {
        let i = self.layers.iter().position(|l| l.id == id)?;
        let mut copy = self.layers[i].clone();
        copy.label = Some((copy.label_index() % 240) as u8); // the copy wears the same color
        copy.id = Uuid::new_v4();
        copy.name = format!("{} copy", copy.name);
        let new_id = copy.id;
        self.layers.insert(i, copy);
        Some(new_id)
    }

    /// Cut a layer in two at `t` (AE: Split Layer, Ctrl Shift D). The new piece goes above the old
    /// one and plays on from the same point of the source. None if `t` isn't inside the layer.
    pub fn split_layer(&mut self, id: Uuid, t: f64) -> Option<Uuid> {
        let i = self.layers.iter().position(|l| l.id == id)?;
        let frame = 1.0 / self.fps;
        let l = &mut self.layers[i];
        if t < l.start + frame * 0.5 || t > l.end - frame * 0.5 {
            return None;
        }
        let mut tail = l.clone();
        tail.label = Some((tail.label_index() % 240) as u8); // both pieces keep the color
        tail.id = Uuid::new_v4();
        tail.source_origin = Some(l.source_origin.unwrap_or(l.start));
        tail.start = t;
        tail.markers.retain(|m| m.t >= t);
        l.end = t;
        l.markers.retain(|m| m.t < t);
        let new_id = tail.id;
        self.layers.insert(i, tail);
        Some(new_id)
    }

    /// `up` moves toward the top of the stack (index 0).
    pub fn move_layer(&mut self, id: Uuid, up: bool) {
        let Some(i) = self.layers.iter().position(|l| l.id == id) else { return };
        let j = if up { i.checked_sub(1) } else { (i + 1 < self.layers.len()).then_some(i + 1) };
        if let Some(j) = j {
            self.layers.swap(i, j);
        }
    }

    pub fn frame_count(&self) -> u64 {
        (self.duration * self.fps).round() as u64
    }

    /// Snap a time to the nearest frame.
    pub fn snap(&self, t: f64) -> f64 {
        (t * self.fps).round() / self.fps
    }

    /// The nearest place to jump to after (or before) `t`: a layer's start or end, a keyframe or a
    /// marker. Looks at the layers in `only`, or at every layer when it is empty; the comp's own
    /// markers always count.
    pub fn next_stop(&self, only: &[Uuid], t: f64, forward: bool) -> Option<f64> {
        let mut stops: Vec<f64> = self.markers.iter().map(|m| m.t).collect();
        for l in self.layers.iter().filter(|l| only.is_empty() || only.contains(&l.id)) {
            stops.extend([l.start.max(0.0), l.end.min(self.duration)]);
            stops.extend(l.markers.iter().map(|m| m.t));
            l.clone().each_key_time(|k| stops.push(*k));
        }
        let (eps, last) = (0.5 / self.fps, (self.duration - 1.0 / self.fps).max(0.0));
        let stops = stops.into_iter().filter(|s| (0.0..=self.duration).contains(s)).map(|s| s.min(last));
        if forward { stops.filter(|s| *s > t + eps).min_by(f64::total_cmp) } else { stops.filter(|s| *s < t - eps).max_by(f64::total_cmp) }
    }

    pub fn add_layer(&mut self, kind: LayerKind, name: &str) -> Uuid {
        // cameras, lights and shapes live in 3D from the start
        let kind_is_camera = kind == LayerKind::Camera;
        let kind_is_3d = matches!(kind, LayerKind::Shape { .. } | LayerKind::Light { .. } | LayerKind::Model { .. });
        let layer = Layer {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            kind,
            start: 0.0,
            end: self.duration,
            visible: true,
            locked: false,
            transform: Transform::centered(self),
            parent: None,
            markers: Vec::new(),
            audio_on: true,
            audio_only: false,
            sliders: Vec::new(),
            time_remap: None,
            audio_levels: Default::default(),
            source_origin: None,
            label: None,
            effects: Vec::new(),
            masks: Vec::new(),
            follow: None,
            text_path: None,
            frame_blend: FrameBlend::Off,
            tracks: Vec::new(),
            font: None,
            align: TextAlign::Left,
            tracking: 0.0,
            blend: BlendMode::Normal,
            matte: None,
            adjustment: false,
            three: if kind_is_camera {
                Some(Three { z: Prop::new(-default_zoom(self.width)), zoom: Prop::new(default_zoom(self.width)), ..Three::new() })
            } else if kind_is_3d {
                Some(Three::new())
            } else {
                None
            },
        };
        let id = layer.id;
        self.layers.insert(0, layer);
        id
    }
}

/// A path's file name, also when the path was written on another system (a PC's on a phone).
fn last_name(p: &std::path::Path) -> String {
    let s = p.to_string_lossy();
    s.rsplit(['/', '\\']).next().unwrap_or_default().to_owned()
}

/// How many pre-comps deep picture and sound are followed.
pub const NEST_MAX: usize = 7;

impl Project {
    pub fn new(name: &str, comp: Comp) -> Self {
        Project { id: Uuid::new_v4(), name: name.to_owned(), media: Vec::new(), active_comp: comp.id, comps: vec![comp] }
    }

    pub fn comp(&self) -> &Comp {
        self.comps.iter().find(|c| c.id == self.active_comp).unwrap_or(&self.comps[0])
    }

    /// Move layers `ids` of the active comp into a new comp and put one comp layer where the
    /// topmost of them was (AE Pre-compose). Links to layers left outside are dropped. The new
    /// layer's id, or None when no id is in the comp.
    pub fn precompose(&mut self, ids: &[Uuid]) -> Option<Uuid> {
        let outer = self.comp();
        if !outer.layers.iter().any(|l| ids.contains(&l.id)) {
            return None;
        }
        let n = self.comps.len();
        let mut inner = Comp::new(&format!("{} Comp {n}", ids.len().max(1)), outer.width, outer.height, outer.fps, outer.duration);
        inner.background = outer.background;
        // keep their stack order
        inner.layers = outer.layers.iter().filter(|l| ids.contains(&l.id)).cloned().collect();
        for l in inner.layers.iter_mut() {
            if l.parent.is_some_and(|p| !ids.contains(&p)) {
                l.parent = None;
            }
        }
        let top = outer.layers.iter().position(|l| ids.contains(&l.id)).unwrap_or(0);
        let (inner_id, name) = (inner.id, inner.name.clone());
        self.comps.push(inner);
        let c = self.comp_mut();
        c.layers.retain(|l| !ids.contains(&l.id));
        let new = c.add_layer(LayerKind::Comp { comp: inner_id }, &name);
        if let Some(i) = c.layers.iter().position(|l| l.id == new) {
            let l = c.layers.remove(i);
            c.layers.insert(top.min(c.layers.len()), l);
        }
        Some(new)
    }

    /// Whether a layer carries sound: a file with a sound track, or a pre-comp with one inside.
    pub fn has_sound(&self, l: &Layer) -> bool {
        self.sounds(l, 0)
    }

    fn sounds(&self, l: &Layer, depth: usize) -> bool {
        match l.kind {
            LayerKind::Media { media } => self.media.iter().any(|m| m.id == media && m.info.is_some_and(|i| i.has_audio)),
            LayerKind::Comp { comp } => depth < NEST_MAX && self.comps.iter().any(|c| c.id == comp && c.layers.iter().any(|l| self.sounds(l, depth + 1))),
            _ => false,
        }
    }

    pub fn comp_mut(&mut self) -> &mut Comp {
        let id = self.active_comp;
        let i = self.comps.iter().position(|c| c.id == id).unwrap_or(0);
        &mut self.comps[i]
    }

    pub fn import(&mut self, path: PathBuf) -> Uuid {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let media = Media { id: Uuid::new_v4(), name, kind: MediaKind::from_path(&path), path, info: None };
        let id = media.id;
        self.media.push(media);
        id
    }

    /// Link files that are gone to files of the same name in `dir`; returns how many were found.
    pub fn find_missing(&mut self, dir: &std::path::Path) -> usize {
        let mut found = 0;
        for m in self.media.iter_mut().filter(|m| !m.path.exists()) {
            let p = dir.join(last_name(&m.path));
            if p.is_file() {
                m.path = p;
                found += 1;
            }
        }
        found
    }

    /// Put another file (`info`: what probing it said) in the place of media `id`, in every layer
    /// that uses it. Others that are gone are looked for next to it; returns how many were found.
    pub fn relink(&mut self, id: Uuid, path: PathBuf, info: MediaInfo) -> Result<usize, &'static str> {
        let kind = MediaKind::from_path(&path);
        let m = self.media.iter_mut().find(|m| m.id == id).ok_or("that file is no longer in the project")?;
        if kind == MediaKind::Other || (kind == MediaKind::Model) != (m.kind == MediaKind::Model) {
            return Err(if m.kind == MediaKind::Model { "it needs a 3D model" } else { "it needs a picture, a video or a sound" });
        }
        let dir = path.parent().map(std::path::Path::to_path_buf);
        *m = Media { id, name: last_name(&path), path, kind, info: Some(info) };
        Ok(dir.map_or(0, |d| self.find_missing(&d)))
    }

    /// A project must always have at least one comp; fix files that lost theirs.
    pub fn validate(&mut self) {
        if self.comps.is_empty() {
            self.comps.push(Comp::new("Main", 1080, 1920, 30.0, 15.0));
        }
        if !self.comps.iter().any(|c| c.id == self.active_comp) {
            self.active_comp = self.comps[0].id;
        }
        for e in self.comps.iter_mut().flat_map(|c| c.layers.iter_mut()).flat_map(|l| l.effects.iter_mut()) {
            e.normalize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_remap_maps_source_time() {
        let mut c = Comp::new("c", 100, 100, 30.0, 10.0);
        c.add_layer(LayerKind::Null, "v");
        let l = &mut c.layers[0];
        l.start = 2.0;
        l.end = 6.0;
        assert_eq!(l.source_time(3.0), 1.0);
        l.toggle_time_remap();
        assert!((l.source_time(3.0) - 1.0).abs() < 1e-9 && (l.speed_at(3.0) - 100.0).abs() < 1e-6);
        // play 4 s of comp time over 2 s of source: half speed
        l.time_remap.as_mut().unwrap().keys[1].v = 2.0;
        assert!((l.speed_at(4.0) - 50.0).abs() < 1e-6);
        l.shift_time(1.0);
        assert!((l.source_time(3.0) - 0.0).abs() < 1e-9 && (l.source_time(7.0) - 2.0).abs() < 1e-9);
        l.toggle_time_remap();
        assert!(l.time_remap.is_none());
    }

    #[test]
    fn next_stop_visits_edges_keys_and_markers() {
        let mut c = Comp::new("c", 100, 100, 10.0, 10.0);
        let a = c.add_layer(LayerKind::Null, "a");
        let b = c.add_layer(LayerKind::Null, "b");
        c.markers.push(Marker { t: 5.0, label: String::new() });
        for l in &mut c.layers {
            (l.start, l.end) = if l.id == a { (1.0, 10.0) } else { (2.0, 8.0) };
        }
        let l = c.layers.iter_mut().find(|l| l.id == a).unwrap();
        l.transform.x.keys.push(crate::anim::Key::new(3.0, 0.0));
        let mut fx = crate::fx::Effect::new(crate::fx::EffectKind::Blur);
        fx.params[0].keys.push(crate::anim::Key::new(4.0, 0.0));
        l.effects.push(fx);
        l.markers.push(Marker { t: 6.0, label: String::new() });
        let walk = |only: &[Uuid], mut t: f64, forward: bool| {
            let mut out = Vec::new();
            while let Some(s) = c.next_stop(only, t, forward) {
                out.push(s);
                t = s;
            }
            out
        };
        // a layer that ends with the comp stops on the last frame
        assert_eq!(walk(&[a], 0.0, true), [1.0, 3.0, 4.0, 5.0, 6.0, 9.9]);
        assert_eq!(walk(&[b], 9.9, false), [8.0, 5.0, 2.0]);
        assert_eq!(walk(&[], 0.0, true), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 9.9]);
    }

    #[test]
    fn relinking_one_file_finds_the_others_beside_it() {
        let dir = std::env::temp_dir().join(format!("khaos-relink-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["new.mp4", "b.png", "model.glb"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        let mut p = Project::new("p", Comp::new("Main", 100, 100, 30.0, 10.0));
        let ids = ["Z:\\gone\\a.mp4", "Z:\\gone\\b.png", "/gone/c.wav"].map(|f| p.import(f.into()));
        let info = MediaInfo { width: 4, height: 2, fps: 30.0, duration: 1.0, has_audio: false };
        assert!(p.relink(ids[0], dir.join("model.glb"), info).is_err());
        assert_eq!(p.media[0].path, PathBuf::from("Z:\\gone\\a.mp4")); // untouched
        assert_eq!(p.relink(ids[0], dir.join("new.mp4"), info), Ok(1));
        assert_eq!((p.media[0].id, p.media[0].name.as_str(), p.media[0].info), (ids[0], "new.mp4", Some(info)));
        assert_eq!(p.media[1].path, dir.join("b.png"));
        assert_eq!(p.media[2].path, PathBuf::from("/gone/c.wav"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn mask_shapes_move_with_their_layer() {
        let mut c = Comp::new("c", 100, 100, 10.0, 10.0);
        c.add_layer(LayerKind::Null, "a");
        let l = &mut c.layers[0];
        l.masks.push(crate::path::Mask::new("m".into(), crate::path::Path::default()));
        l.masks[0].toggle_path_key(1.0);
        l.shift_time(2.0);
        assert_eq!(l.masks[0].path_keys[0].t, 3.0);
    }

    #[test]
    fn even_sizes_and_snap() {
        assert_eq!(even(1081), 1082);
        assert_eq!(even(1080), 1080);
        let c = Comp::new("c", 1079, 1920, 30.0, 15.0);
        assert_eq!(c.width, 1080);
        assert_eq!(c.frame_count(), 450);
        assert!((c.snap(1.016) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn shift_moves_bar_and_keys() {
        let mut c = Comp::new("c", 1080, 1920, 30.0, 10.0);
        let id = c.add_layer(LayerKind::Text { text: "A".into(), size: 10.0, color: [0; 3] }, "A");
        let l = c.layers.iter_mut().find(|l| l.id == id).unwrap();
        l.transform.x.keys = vec![crate::anim::Key::new(1.0, 0.0)];
        l.shift_time(2.0);
        assert_eq!((l.start, l.end, l.transform.x.keys[0].t), (2.0, 12.0, 3.0));
    }

    #[test]
    fn precompose_moves_layers_into_a_new_comp() {
        let mut p = Project::new("p", Comp::new("Main", 1080, 1920, 30.0, 4.0));
        let c = p.comp_mut();
        let a = c.add_layer(LayerKind::Null, "A");
        let b = c.add_layer(LayerKind::Null, "B");
        let keep = c.add_layer(LayerKind::Null, "Keep");
        c.layers.iter_mut().find(|l| l.id == a).unwrap().parent = Some(keep);
        let new = p.precompose(&[a, b]).unwrap();
        let outer = p.comp();
        assert_eq!(outer.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Keep", "2 Comp 1"]);
        let LayerKind::Comp { comp } = outer.layers.iter().find(|l| l.id == new).unwrap().kind else { panic!() };
        let inner = p.comps.iter().find(|c| c.id == comp).unwrap();
        assert_eq!(inner.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["B", "A"]);
        assert_eq!(inner.layers[1].parent, None, "a link to a layer left outside is dropped");
        assert!(p.precompose(&[uuid::Uuid::new_v4()]).is_none());
    }

    #[test]
    fn work_area_duplicate_and_reorder() {
        let mut c = Comp::new("c", 1080, 1920, 30.0, 10.0);
        assert_eq!(c.work(), (0.0, 10.0));
        c.set_work(2.0, 4.0);
        assert_eq!(c.work(), (2.0, 4.0));
        c.set_work(5.0, 3.0); // start past end is pulled back
        assert!(c.work().0 < c.work().1);
        c.set_work(0.0, 99.0);
        assert_eq!(c.work_end, None);
        let a = c.add_layer(LayerKind::Text { text: "A".into(), size: 10.0, color: [0; 3] }, "A");
        let b = c.add_layer(LayerKind::Text { text: "B".into(), size: 10.0, color: [0; 3] }, "B");
        let a2 = c.duplicate_layer(a).unwrap();
        assert_eq!(c.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["B", "A copy", "A"]);
        c.move_layer(a2, true);
        assert_eq!(c.layers[0].id, a2);
        c.move_layer(a2, true); // already on top
        assert_eq!(c.layers[0].id, a2);
        c.move_layer(b, false);
        assert_eq!(c.layers[2].id, b);
    }

    #[test]
    fn layers_insert_on_top_and_validate() {
        let mut p = Project::new("p", Comp::new("c", 1080, 1920, 30.0, 10.0));
        p.comp_mut().add_layer(LayerKind::Text { text: "A".into(), size: 96.0, color: [255; 3] }, "A");
        p.comp_mut().add_layer(LayerKind::Text { text: "B".into(), size: 96.0, color: [255; 3] }, "B");
        assert_eq!(p.comp().layers[0].name, "B");
        p.comps.clear();
        p.validate();
        assert_eq!(p.comps.len(), 1);
        assert_eq!(p.active_comp, p.comps[0].id);
    }

    #[test]
    fn audio_levels_default_off_and_shift_with_the_layer() {
        let mut c = Comp::new("c", 100, 100, 30.0, 5.0);
        let id = c.add_layer(LayerKind::Null, "n");
        let json = serde_json::to_string(&c).unwrap();
        assert!(!json.contains("audio_levels")); // untouched levels keep old files unchanged
        let l = c.layers.iter_mut().find(|l| l.id == id).unwrap();
        l.audio_levels[0].keys.push(Key::new(1.0, -6.0));
        l.shift_time(0.5);
        assert_eq!(l.audio_levels[0].keys[0].t, 1.5);
        assert!((db_to_gain(-6.0) - 0.501).abs() < 1e-3);
        assert_eq!(db_to_gain(-120.0), 0.0);
    }

    #[test]
    fn split_keeps_the_source_running_on() {
        let mut c = Comp::new("c", 100, 100, 30.0, 10.0);
        let id = c.add_layer(LayerKind::Null, "clip");
        c.layers[0].start = 1.0;
        c.layers[0].end = 5.0;
        assert!(c.split_layer(id, 0.5).is_none()); // outside the layer
        let tail = c.split_layer(id, 3.0).unwrap();
        let (a, b) = (c.layers.iter().find(|l| l.id == id).unwrap(), c.layers.iter().find(|l| l.id == tail).unwrap());
        assert_eq!((a.start, a.end, b.start, b.end), (1.0, 3.0, 3.0, 5.0));
        assert_eq!(b.source_time(3.5), 2.5); // the clip goes on from where the cut was
        assert_eq!(c.layers[0].id, tail); // new piece on top, like AE
        let mut b2 = b.clone();
        b2.shift_time(1.0);
        assert_eq!(b2.source_time(4.5), 2.5);
    }
}
