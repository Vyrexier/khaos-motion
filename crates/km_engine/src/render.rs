//! GPU compositor (Vault: 50 - Systems Overview, 52 - Media Loading). Draws a composition frame
//! into an offscreen wgpu texture (DX12 on Windows) that the Viewer shows as an egui image.
//! Every layer is one textured quad: solids use a 1×1 white texture, text is rasterized once per
//! (text, size) and cached, images are decoded on worker threads and uploaded when ready.
use eframe::egui_wgpu::{self, wgpu};
use egui::{Pos2, Vec2, pos2, vec2};
use km_core::project::{Comp, Layer, LayerKind, Media, MediaKind};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use crate::fxgpu;
use std::sync::{Arc, Mutex};
use wgpu::util::DeviceExt;

const SHADER: &str = r#"
struct VOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) color: vec4<f32>, @location(2) @interpolate(flat) mode: f32, @location(3) light: f32, @location(4) @interpolate(flat) steps: f32, @location(5) lp: vec4<f32>, @location(6) face: f32 };
// p: clip position (screen × w); w: depth of a 3D corner (1 for 2D), so textures stay straight in
// perspective and the GPU cuts what reaches behind the camera; z: its depth for
// the depth test. light/steps: Toon brightness and how many bands (-1 / 0 = none)
// lp: where the corner is as the shadow light sees it (clip space of the shadow map); face: how
// much it faces that light (sides turned away are dark already and would only show stripes)
@vertex fn vs(@location(0) p: vec2<f32>, @location(1) uv: vec2<f32>, @location(2) c: vec4<f32>, @location(3) m: f32, @location(4) w: f32, @location(5) z: f32, @location(6) light: f32, @location(7) steps: f32, @location(8) lp: vec4<f32>, @location(9) face: f32) -> VOut {
    var o: VOut; o.pos = vec4<f32>(p, z, w); o.uv = uv; o.color = c; o.mode = m; o.light = light; o.steps = steps; o.lp = lp; o.face = face; return o;
}
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
// the shadow map: what the shadow light sees nearest; dist = near / (1 - depth·za)
struct Sh { on: f32, dark: f32, size: f32, za: f32, near: f32, p0: f32, p1: f32, p2: f32 };
@group(1) @binding(0) var smap: texture_depth_2d;
@group(1) @binding(1) var<uniform> sh: Sh;
fn sdist(d: f32) -> f32 {
    return sh.near / max(1.0 - d * sh.za, 1e-12);
}
// 0 lit … 1 in shadow (3×3 samples for a soft edge)
fn shadowed(lp: vec4<f32>) -> f32 {
    if (sh.on < 0.5 || lp.w <= 0.0) { return 0.0; }
    let ndc = lp.xyz / lp.w;
    if (abs(ndc.x) > 1.0 || abs(ndc.y) > 1.0 || ndc.z <= 0.0 || ndc.z >= 1.0) { return 0.0; }
    let at = vec2<i32>(vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * sh.size);
    let me = sdist(ndc.z);
    let bias = 2.0 + me * 0.006;
    let top = vec2<i32>(i32(sh.size) - 1);
    var hit = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let d = textureLoad(smap, clamp(at + vec2<i32>(dx, dy), vec2<i32>(0), top), 0);
            hit += select(0.0, 1.0, d < 1.0 && sdist(d) < me - bias);
        }
    }
    return hit / 9.0;
}
// mode (Shake edges): 0 plain, 1 transparent outside the picture, 2 tile, 3 mirror
fn px(i: VOut) -> vec4<f32> {
    var uv = i.uv;
    var keep = 1.0;
    if (i.mode > 2.5) {
        uv = 1.0 - abs(fract(uv * 0.5) * 2.0 - 1.0);
    } else if (i.mode > 1.5) {
        uv = fract(uv);
    } else if (i.mode > 0.5) {
        keep = select(0.0, 1.0, all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0)));
    }
    var c = textureSample(tex, smp, uv) * i.color * keep;
    if (i.steps > 0.5) {
        // Toon: light in hard bands
        let k = min(floor(i.light * i.steps + 0.35) / i.steps, 1.4);
        c = vec4<f32>(c.rgb * k, c.a);
    }
    return c;
}
@fragment fn fs(i: VOut) -> @location(0) vec4<f32> {
    return px(i);
}
// 3D: see-through pixels don't hide what's behind them
@fragment fn fs3(i: VOut) -> @location(0) vec4<f32> {
    let c = px(i);
    if (c.a < 0.01) { discard; }
    let k = 1.0 - shadowed(i.lp) * sh.dark * clamp(i.face * 5.0, 0.0, 1.0);
    return vec4<f32>(c.rgb * k, c.a);
}
// the shadow map pass: only depth, see-through pixels cast nothing
struct SOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) a: f32 };
@vertex fn vs_shadow(@location(1) uv: vec2<f32>, @location(2) c: vec4<f32>, @location(8) lp: vec4<f32>) -> SOut {
    var o: SOut; o.pos = lp; o.uv = uv; o.a = c.a; return o;
}
@fragment fn fs_shadow(i: SOut) {
    if (textureSample(tex, smp, i.uv).a * i.a < 0.5) { discard; }
}
"#;

/// Camera depth of field, run on the frame right after its last 3D layer: each pixel gathers the
/// pixels whose blur circle reaches it (sharp pixels don't pick up the far background, and a
/// blurred near object spreads over what's behind it). Circle size comes from the depth buffer.
const DOF_SHADER: &str = r#"
struct P { focus: f32, k: f32, maxr: f32, za: f32 };
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dep: texture_depth_2d;
@group(0) @binding(2) var<uniform> p: P;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}
// distance from the camera (px); the cleared depth (no 3D layer there) is "in focus"
fn dist(c: vec2<i32>) -> f32 {
    let d = textureLoad(dep, c, 0);
    if (d >= 1.0) { return -1.0; }
    return 1.0 / max(1.0 - d * p.za, 1e-12);
}
fn coc(z: f32) -> f32 {
    if (z < 0.0) { return 0.0; }
    return min(p.k * abs(z - p.focus) / z, p.maxr);
}
@fragment fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let dim = vec2<i32>(textureDimensions(src));
    let c = vec2<i32>(pos.xy);
    let z0 = dist(c);
    let r0 = coc(z0);
    var sum = textureLoad(src, c, 0);
    var wsum = 1.0;
    let n = 96;
    for (var i = 1; i < n; i++) {
        let fi = f32(i);
        let rr = sqrt(fi / f32(n)) * p.maxr;
        let a = fi * 2.39996;
        let q = clamp(c + vec2<i32>(round(vec2<f32>(cos(a), sin(a)) * rr)), vec2<i32>(0), dim - 1);
        let zq = dist(q);
        let rq = coc(zq);
        // nearer pixels spread over this one by their own blur; others only inside both blurs
        let nearer = zq >= 0.0 && (z0 < 0.0 || zq < z0);
        let reach = select(min(r0, rq), rq, nearer);
        let w = clamp(reach - rr + 1.0, 0.0, 1.0);
        sum += textureLoad(src, q, 0) * w;
        wsum += w;
    }
    return sum / wsum;
}
"#;

/// Shadows: the depth-only pass from the light, its map, and a 1×1 stand-in when there are none.
pub struct ShadowGpu {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    map: (wgpu::Texture, wgpu::TextureView),
    none: (wgpu::Texture, wgpu::TextureView),
}

pub struct DofGpu {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

impl DofGpu {
    fn new(device: &wgpu::Device) -> DofGpu {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("km_dof"), source: wgpu::ShaderSource::Wgsl(DOF_SHADER.into()) });
        let tex = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("km_dof"),
            entries: &[
                tex(0, wgpu::TextureSampleType::Float { filterable: false }),
                tex(1, wgpu::TextureSampleType::Depth),
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("km_dof"), bind_group_layouts: &[Some(&layout)], ..Default::default() });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("km_dof"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        DofGpu { pipeline, layout }
    }
}

/// Depth of field for one frame: after which draw, and the lens (sizes in frame px).
#[derive(Clone, Copy)]
struct Dof {
    after: usize,
    focus: f32,
    k: f32,
    maxr: f32,
}

/// The shadow map: its size and depth range (px from the light; a far-off near plane keeps the
/// depth precise at the distances lights sit at).
const SHADOW_SIZE: u32 = 2048;
const SHADOW_NEAR: f32 = 50.0;
const SHADOW_FAR: f32 = 400_000.0;

/// Depth range for the depth test of 3D layers (px from the camera).
const NEAR: f32 = 1.0;
const FAR: f32 = 200_000.0;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Preview resolution, like AE's Full / Half / Third / Quarter / Auto.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PreviewRes {
    Auto,
    Full,
    Half,
    Third,
    Quarter,
}

impl PreviewRes {
    pub const ALL: [PreviewRes; 5] = [PreviewRes::Auto, PreviewRes::Full, PreviewRes::Half, PreviewRes::Third, PreviewRes::Quarter];

    pub fn label(self) -> &'static str {
        match self {
            PreviewRes::Auto => "Auto",
            PreviewRes::Full => "Full",
            PreviewRes::Half => "Half",
            PreviewRes::Third => "Third",
            PreviewRes::Quarter => "Quarter",
        }
    }

    /// Factor for fixed levels; Auto levels are 0 = Full … 3 = Quarter.
    pub fn factor(self, auto_level: usize) -> f32 {
        match self {
            PreviewRes::Full => 1.0,
            PreviewRes::Half => 0.5,
            PreviewRes::Third => 1.0 / 3.0,
            PreviewRes::Quarter => 0.25,
            PreviewRes::Auto => [1.0, 0.5, 1.0 / 3.0, 0.25][auto_level.min(3)],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
    /// Shake edge mode, see the shader
    mode: f32,
    /// perspective depth (3D layers), 1 for 2D
    w: f32,
    /// depth test value (clip z)
    z: f32,
    /// Toon brightness and bands (steps 0 = not Toon)
    light: f32,
    steps: f32,
    /// clip position as the shadow light sees it (zeros without shadows), and how much it faces it
    lp: [f32; 4],
    face: f32,
}

/// One layer's share of a frame: its quads, and whether it goes through an effect buffer.
struct Draw {
    first: usize,
    count: usize,
    /// motion blur samples: add up in the buffer instead of stacking
    additive: bool,
    offscreen: bool,
    fx: Vec<fxgpu::Fx>,
    /// cut by this layer's mask texture first
    mask: Option<uuid::Uuid>,
    /// BlendMode index (0 = Normal)
    blend: usize,
    /// track matte: the matte's draw index (MAX when it isn't drawn now), mode, matte layer
    matte: Option<(usize, u32, uuid::Uuid)>,
    /// this draw is someone's matte: never put on the frame by itself
    hidden: bool,
    /// 3D: tested against (and writes) the depth of the other 3D layers
    depth: bool,
    /// adjustment layer: its quads are only the area; its effects run on the frame under it
    adjust: bool,
}

/// A frame ready to encode: vertices (6 per quad, then one full-frame quad), each quad's
/// texture, the layers, and whether every video frame was exact.
struct Built {
    verts: Vec<Vertex>,
    binds: Vec<Bind>,
    draws: Vec<Draw>,
    exact: bool,
    dof: Option<Dof>,
    /// shadow darkness (0..1) when a light casts shadows; `verts` then carry their shadow-map spots
    shadow: Option<f32>,
}

struct GpuTex {
    bind: wgpu::BindGroup,
    /// size in the units the quad should use (comp px for text, image px for images)
    size: Vec2,
}

#[derive(Hash, PartialEq, Eq, Clone)]
enum TexKey {
    /// text, raster px, font file (`None` = the app font)
    Text(String, u32, Option<PathBuf>),
    Image(PathBuf),
    /// a 3D model's picture (file, image index)
    Model(PathBuf, usize),
    /// a shape layer's picture, drawn at full frame size
    Vector(uuid::Uuid),
    /// a particle's dot: 0 soft, 1 hard round, 2 square
    Dot(u8),
}

struct Target {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    id: egui::TextureId,
    size: [u32; 2],
}

type Decoded = (PathBuf, Result<image::RgbaImage, String>);

/// A rendered frame being copied back from the GPU into the cache.
struct Readback {
    frame: i64,
    size: [u32; 2],
    /// what the frame depends on (see `frame_hash`)
    hash: u64,
    buffer: wgpu::Buffer,
    ready: Arc<std::sync::atomic::AtomicBool>,
}

/// Preview cache (Vault 53): rendered frames by frame index and viewer size, as GPU rows padded
/// to 256 bytes, each with the hash of what it shows. RAM first (AE's green bar); when RAM is
/// full, frames go to disk (blue). An edit drops only the frames whose layers changed.
#[derive(Default)]
struct FrameCache {
    frames: HashMap<(i64, [u32; 2]), (u64, Vec<u8>)>,
    bytes: u64,
    budget: u64,
    pending: Vec<Readback>,
    disk: DiskCache,
    /// per-layer content hashes and the other comps' hash, redone when the comp changes
    layer_hashes: HashMap<uuid::Uuid, u64>,
    others: u64,
}

impl FrameCache {
    fn clear(&mut self) {
        self.frames.clear();
        self.pending.clear();
        self.bytes = 0;
        self.disk.clear();
    }

    fn pending_bytes(&self) -> u64 {
        self.pending.iter().map(|r| r.buffer.size()).sum()
    }

    /// After an edit: new layer hashes, and drop the frames that now look different.
    fn edited(&mut self, comp: &Comp, comps: &[Comp]) {
        use std::hash::{Hash, Hasher};
        let h = |bytes: &[u8]| {
            let mut s = std::collections::hash_map::DefaultHasher::new();
            bytes.hash(&mut s);
            s.finish()
        };
        self.layer_hashes = comp.layers.iter().map(|l| (l.id, h(&serde_json::to_vec(l).unwrap_or_default()))).collect();
        self.others = h(&serde_json::to_vec(&comps.iter().filter(|c| c.id != comp.id).collect::<Vec<_>>()).unwrap_or_default());
        let fps = comp.fps;
        let keep: Vec<(i64, [u32; 2])> = self.frames.iter().filter(|((f, _), (hash, _))| *hash == self.frame_hash(comp, *f as f64 / fps)).map(|(k, _)| *k).collect();
        let before = std::mem::take(&mut self.frames);
        for (k, v) in before {
            if keep.contains(&k) {
                self.frames.insert(k, v);
            }
        }
        self.bytes = self.frames.values().map(|(_, px)| px.len() as u64).sum();
        self.pending.clear();
        let stale: Vec<(i64, [u32; 2])> = self.disk.index.iter().filter(|((f, _), (hash, ..))| *hash != self.frame_hash(comp, *f as f64 / fps)).map(|(k, _)| *k).collect();
        for k in stale {
            self.disk.remove(k);
        }
    }

    /// Everything a frame at `t` depends on: the comp's look and the layers that show (or move
    /// others) then. Editing a layer elsewhere in time leaves this frame cached.
    fn frame_hash(&self, comp: &Comp, t: f64) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut s = std::collections::hash_map::DefaultHasher::new();
        (comp.width, comp.height, comp.fps.to_bits(), comp.background).hash(&mut s);
        let mut nested = false;
        for (i, l) in comp.layers.iter().enumerate() {
            let shows = t >= l.start && t < l.end;
            // parents, cameras and mattes reach other layers: always count them
            let rig = matches!(l.kind, LayerKind::Null | LayerKind::Group | LayerKind::Camera | LayerKind::Light { .. }) || comp.layers.iter().any(|o| o.parent == Some(l.id) || o.matte.is_some_and(|m| m.layer == l.id));
            if shows || rig {
                (i, self.layer_hashes.get(&l.id)).hash(&mut s);
                nested |= matches!(l.kind, LayerKind::Comp { .. });
            }
        }
        if nested {
            self.others.hash(&mut s);
        }
        s.finish()
    }
}

/// Frames that don't fit in RAM, as files in the cache folder (Settings › Performance).
#[derive(Default)]
struct DiskCache {
    dir: Option<PathBuf>,
    budget: u64,
    bytes: u64,
    index: HashMap<(i64, [u32; 2]), (u64, PathBuf, u64)>,
    writer: Option<Sender<(PathBuf, Vec<u8>)>>,
}

impl DiskCache {
    /// This window's own folder under `root` (emptied now and when the app closes).
    fn set(&mut self, root: PathBuf, budget: u64) {
        self.budget = budget;
        let dir = root.join(format!("frames-{}", std::process::id()));
        if self.dir.as_ref() == Some(&dir) {
            return;
        }
        let _ = std::fs::remove_dir_all(&dir);
        // folders left by windows that crashed or were killed (theirs are removed on close)
        if let Ok(rd) = std::fs::read_dir(&root) {
            let mut sys = sysinfo::System::new();
            sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let dead = name.strip_prefix("frames-").and_then(|p| p.parse::<u32>().ok()).is_some_and(|pid| sys.process(sysinfo::Pid::from_u32(pid)).is_none());
                if dead {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let (tx, rx) = channel::<(PathBuf, Vec<u8>)>();
        let _ = std::thread::Builder::new().name("km-disk-cache".into()).spawn(move || {
            while let Ok((p, px)) = rx.recv() {
                let _ = std::fs::write(p, px);
            }
        });
        self.writer = Some(tx);
        self.dir = Some(dir);
    }

    fn put(&mut self, key: (i64, [u32; 2]), hash: u64, px: Vec<u8>) -> bool {
        let (Some(dir), Some(w)) = (&self.dir, &self.writer) else { return false };
        let len = px.len() as u64;
        if self.bytes + len > self.budget {
            return false;
        }
        let path = dir.join(format!("{}_{}x{}.raw", key.0, key.1[0], key.1[1]));
        if w.send((path.clone(), px)).is_err() {
            return false;
        }
        self.bytes += len;
        if let Some((_, _, old)) = self.index.insert(key, (hash, path, len)) {
            self.bytes -= old;
        }
        true
    }

    fn get(&self, key: (i64, [u32; 2]), hash: u64) -> Option<Vec<u8>> {
        let (h, path, len) = self.index.get(&key)?;
        // the writer may not have finished the file yet
        std::fs::read(path).ok().filter(|px| *h == hash && px.len() as u64 == *len)
    }

    fn remove(&mut self, key: (i64, [u32; 2])) {
        if let Some((_, path, len)) = self.index.remove(&key) {
            let _ = std::fs::remove_file(path);
            self.bytes -= len;
        }
    }

    fn clear(&mut self) {
        for (_, (_, path, _)) in self.index.drain() {
            let _ = std::fs::remove_file(path);
        }
        self.bytes = 0;
    }
}

impl Drop for DiskCache {
    fn drop(&mut self) {
        if let Some(d) = &self.dir {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

/// GPU copies need rows padded to 256 bytes.
fn padded_row(width: u32) -> u32 {
    (4 * width).div_ceil(256) * 256
}
/// file, decode size, slot (0, or 1 for the next frame when frame blending)
pub(crate) type VideoKey = (PathBuf, [u32; 2], u8);
/// A textured quad (or a triangle: its last corner repeats the third): corners in comp pixels,
/// uvs, premultiplied color per corner, Shake edge mode, texture, perspective w, Toon light.
struct Quad {
    c: [Pos2; 4],
    uv: [[f32; 2]; 4],
    color: [[f32; 4]; 4],
    mode: f32,
    bind: Bind,
    w: [f32; 4],
    light: [f32; 4],
    steps: f32,
    /// corners in the 3D world (for shadows; unused in 2D) and, for shapes and models, their
    /// normals (a flat layer's comes from its corners and counts on both sides)
    wp: [[f64; 3]; 4],
    normal: Option<[[f64; 3]; 4]>,
}

impl Quad {
    fn flat(c: [Pos2; 4], uv: [[f32; 2]; 4], color: [f32; 4], mode: f32, bind: Bind, w: [f32; 4]) -> Quad {
        Quad { c, uv, color: [color; 4], mode, bind, w, light: [0.0; 4], steps: 0.0, wp: [[0.0; 3]; 4], normal: None }
    }
}

/// A nested comp's frame, drawn by its comp layer.
struct Precomp {
    texture: wgpu::Texture,
    #[allow(dead_code)] // kept alive with the texture
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
    size: [u32; 2],
}

/// A layer's mask coverage on the GPU, remade when the masks or the layer's placement change.
struct MaskTex {
    key: u64,
    size: [u32; 2],
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

struct VideoLayer {
    stream: crate::media::VideoStream,
    texture: wgpu::Texture,
    bind: wgpu::BindGroup,
    /// time of the frame currently in `texture`
    shown: Option<f64>,
}

#[derive(Clone, PartialEq)]
enum Bind {
    White,
    Tex(TexKey),
    Video(VideoKey),
    Precomp(uuid::Uuid),
}

pub struct Renderer {
    /// Video decode size against the comp (1 = up to 1280 px). Set from a fixed preview resolution
    /// (Half, Third, Quarter), never from Auto: a new size restarts FFmpeg (~0.4 s).
    pub decode_scale: f32,
    pipeline: wgpu::RenderPipeline,
    /// same quads, added up (motion blur samples into a layer buffer)
    additive: wgpu::RenderPipeline,
    /// onto the frame, which has a depth buffer: 2D layers (no depth test) and 3D layers
    frame2d: wgpu::RenderPipeline,
    frame3d: wgpu::RenderPipeline,
    shadow: ShadowGpu,
    /// a depth buffer per frame size
    depths: HashMap<[u32; 2], (wgpu::Texture, wgpu::TextureView)>,
    dof: DofGpu,
    fx: fxgpu::FxGpu,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white: GpuTex,
    target: Option<Target>,
    /// the 3D Custom view's picture
    /// the free 3D views' pictures (Custom, Top, Front)
    view_targets: [Option<Target>; 3],
    textures: HashMap<TexKey, GpuTex>,
    font: ab_glyph::FontArc,
    /// text layers' own fonts by file (`None`: couldn't be read)
    fonts: HashMap<PathBuf, Option<ab_glyph::FontArc>>,
    jobs: Sender<PathBuf>,
    done: Receiver<Decoded>,
    waiting: std::collections::HashSet<PathBuf>,
    failed: HashMap<PathBuf, String>,
    /// pictures that failed because the file wasn't there
    gone: Vec<PathBuf>,
    videos: HashMap<VideoKey, VideoLayer>,
    export_target: Option<(wgpu::Texture, [u32; 2])>,
    /// what the viewer texture last showed: comp, time, size, cached texture count
    last: Option<(Comp, f64, [u32; 2], usize)>,
    cache: FrameCache,
    masks: HashMap<uuid::Uuid, MaskTex>,
    /// what each shape layer's picture was last drawn from (redrawn when it changes)
    vectors: HashMap<uuid::Uuid, u64>,
    precomps: HashMap<uuid::Uuid, Precomp>,
    /// 3D models by file (`None`: couldn't be read), and why
    models: HashMap<PathBuf, Option<Arc<crate::model::Model>>>,
    pub model_errors: HashMap<PathBuf, String>,
    /// the project's comps at the last render (a nested comp's edit changes its layer's frames)
    last_comps: Vec<Comp>,
    /// the file each media item had, to see one being replaced
    last_media: Vec<(uuid::Uuid, PathBuf)>,
    /// nested comps' sizes in comp px, for their layers' boxes
    comp_sizes: HashMap<uuid::Uuid, Vec2>,
    /// the last render had every video frame exact
    last_exact: bool,
    /// rendering at draft resolution while a drag edits the comp
    draft: bool,
    pub adapter: String,
    pub threads: usize,
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

fn srgb_to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

impl Renderer {
    pub fn new(rs: &egui_wgpu::RenderState, display_font: &'static [u8]) -> Self {
        let device = &rs.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("km_composite"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("km_layer"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("km_composite"), bind_group_layouts: &[Some(&layout)], ..Default::default() });
        let attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32, 4 => Float32, 5 => Float32, 6 => Float32, 7 => Float32, 8 => Float32x4, 9 => Float32];
        // 3D layers also read the shadow map (group 1)
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("km_shadow"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
            ],
        });
        let pl3 = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("km_composite3d"), bind_group_layouts: &[Some(&layout), Some(&shadow_layout)], ..Default::default() });
        let depth_tex = |size: u32, label: &str| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let v = t.create_view(&Default::default());
            (t, v)
        };
        let shadow_map = depth_tex(SHADOW_SIZE, "km_shadow_map");
        let shadow_none = depth_tex(1, "km_shadow_none");
        // frame passes carry a depth buffer: 2D layers ignore it, 3D layers test and write it
        let depth_state = |test: bool| wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(test),
            depth_compare: Some(if test { wgpu::CompareFunction::LessEqual } else { wgpu::CompareFunction::Always }),
            stencil: Default::default(),
            bias: Default::default(),
        };
        let quad_pipeline_in = |pl: &wgpu::PipelineLayout, blend: wgpu::BlendState, depth: Option<wgpu::DepthStencilState>, fs: &str| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("km_composite"),
            layout: Some(pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: depth,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let quad_pipeline = |blend: wgpu::BlendState, depth: Option<wgpu::DepthStencilState>, fs: &str| quad_pipeline_in(&pl, blend, depth, fs);
        let pipeline = quad_pipeline(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING, None, "fs");
        let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let additive = quad_pipeline(wgpu::BlendState { color: add, alpha: add }, None, "fs");
        let frame2d = quad_pipeline(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING, Some(depth_state(false)), "fs");
        let frame3d = quad_pipeline_in(&pl3, wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING, Some(depth_state(true)), "fs3");
        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("km_shadow"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shadow"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs })],
            },
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("fs_shadow"), compilation_options: Default::default(), targets: &[] }),
            primitive: wgpu::PrimitiveState::default(),
            // surfaces at a grazing angle to the light would shadow themselves in stripes
            depth_stencil: Some(wgpu::DepthStencilState { bias: wgpu::DepthBiasState { constant: 0, slope_scale: 3.0, clamp: 0.0 }, ..depth_state(true) }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        // image decoding runs on every spare core; the GPU thread only uploads finished pixels
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).saturating_sub(1).max(1);
        let (jobs, job_rx) = channel::<PathBuf>();
        let (done_tx, done) = channel::<Decoded>();
        let job_rx = Arc::new(Mutex::new(job_rx));
        for i in 0..threads {
            let rx = Arc::clone(&job_rx);
            let tx = done_tx.clone();
            let _ = std::thread::Builder::new().name(format!("km-decode-{i}")).spawn(move || {
                loop {
                    let Ok(path) = rx.lock().map(|r| r.recv()) else { return };
                    let Ok(path) = path else { return };
                    let img = image::open(&path).map(|i| i.to_rgba8()).map_err(|e| e.to_string());
                    if tx.send((path, img)).is_err() {
                        return;
                    }
                }
            });
        }

        let info = rs.adapter.get_info();
        let mut r = Renderer {
            pipeline,
            additive,
            frame2d,
            frame3d,
            shadow: ShadowGpu { pipeline: shadow_pipeline, layout: shadow_layout, map: shadow_map, none: shadow_none },
            depths: HashMap::new(),
            dof: DofGpu::new(device),
            fx: fxgpu::FxGpu::new(device, FORMAT),
            layout,
            sampler,
            white: GpuTex { bind: dummy_bind(device), size: vec2(1.0, 1.0) },
            target: None,
            view_targets: [None, None, None],
            textures: HashMap::new(),
            font: ab_glyph::FontArc::try_from_slice(display_font).expect("display font"),
            fonts: HashMap::new(),
            jobs,
            done,
            waiting: Default::default(),
            failed: HashMap::new(),
            gone: Vec::new(),
            videos: HashMap::new(),
            export_target: None,
            last: None,
            cache: FrameCache::default(),
            masks: HashMap::new(),
            vectors: HashMap::new(),
            precomps: HashMap::new(),
            models: HashMap::new(),
            model_errors: HashMap::new(),
            last_comps: Vec::new(),
            last_media: Vec::new(),
            comp_sizes: HashMap::new(),
            last_exact: false,
            draft: false,
            decode_scale: 1.0,
            adapter: format!("{:?} · {}", info.backend, info.name),
            threads,
        };
        r.white = r.upload(rs, 1, 1, &[255, 255, 255, 255], vec2(1.0, 1.0));
        r
    }

    fn upload(&self, rs: &egui_wgpu::RenderState, w: u32, h: u32, rgba_premul: &[u8], size: Vec2) -> GpuTex {
        let tex = rs.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("km_layer_tex"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        rs.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            rgba_premul,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let view = tex.create_view(&Default::default());
        let bind = rs.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) }],
        });
        GpuTex { bind, size }
    }

    /// Text as a white coverage mask (premultiplied), cached per text and pixel size.
    /// A text layer's font: loaded once, the app font when there is none or it can't be read.
    pub fn font_for(&mut self, path: Option<&PathBuf>) -> ab_glyph::FontArc {
        let Some(p) = path else {
            return self.font.clone();
        };
        let loaded = self
            .fonts
            .entry(p.clone())
            .or_insert_with(|| crate::fonts::load(p));
        loaded.clone().unwrap_or_else(|| self.font.clone())
    }

    fn text_tex(
        &mut self,
        rs: &egui_wgpu::RenderState,
        text: &str,
        px: f32,
        font_path: Option<&PathBuf>,
    ) -> Option<&GpuTex> {
        use ab_glyph::{Font, PxScale, ScaleFont, point};
        let raster_px = px.clamp(4.0, 1024.0).round() as u32;
        let key = TexKey::Text(text.to_owned(), raster_px, font_path.cloned());
        if !self.textures.contains_key(&key) {
            let face = self.font_for(font_path);
            if self.textures.len() > 512 {
                self.textures.retain(|k, _| matches!(k, TexKey::Image(_) | TexKey::Model(..))); // shortcut: crude eviction, replace with the RAM/VRAM budget cache (Vault 53)
            }
            let font = face.as_scaled(PxScale::from(raster_px as f32));
            let line_h = font.ascent() - font.descent() + font.line_gap();
            let lines: Vec<&str> = text.split('\n').collect();
            let width = lines
                .iter()
                .map(|l| {
                    let mut x = 0.0;
                    let mut prev = None;
                    for c in l.chars() {
                        let g = font.glyph_id(c);
                        if let Some(p) = prev {
                            x += font.kern(p, g);
                        }
                        x += font.h_advance(g);
                        prev = Some(g);
                    }
                    x
                })
                .fold(1.0f32, f32::max);
            let (w, h) = ((width.ceil() as u32 + 4).min(8192), ((line_h * lines.len() as f32).ceil() as u32 + 4).min(8192));
            let mut buf = vec![0u8; (w * h * 4) as usize];
            for (li, l) in lines.iter().enumerate() {
                let mut x = 2.0;
                let base = 2.0 + font.ascent() + li as f32 * line_h;
                let mut prev = None;
                for c in l.chars() {
                    let id = font.glyph_id(c);
                    if let Some(p) = prev {
                        x += font.kern(p, id);
                    }
                    let glyph = id.with_scale_and_position(PxScale::from(raster_px as f32), point(x, base));
                    x += font.h_advance(id);
                    prev = Some(id);
                    if let Some(o) = face.outline_glyph(glyph) {
                        let b = o.px_bounds();
                        o.draw(|gx, gy, cov| {
                            let (px_, py_) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                            if px_ >= 0 && py_ >= 0 && (px_ as u32) < w && (py_ as u32) < h {
                                let i = ((py_ as u32 * w + px_ as u32) * 4) as usize;
                                let a = (cov.min(1.0) * 255.0) as u8;
                                let a = a.max(buf[i + 3]);
                                buf[i..i + 4].copy_from_slice(&[a, a, a, a]);
                            }
                        });
                    }
                }
            }
            let scale = px / raster_px as f32;
            let tex = self.upload(rs, w, h, &buf, vec2(w as f32, h as f32) * scale);
            self.textures.insert(key.clone(), tex);
        }
        self.textures.get(&key)
    }

    /// A 3D model, read the first time it's drawn (its pictures go to the GPU then).
    // shortcut: read on the UI thread; move to a worker like pictures if big files stall the UI
    fn model(&mut self, rs: &egui_wgpu::RenderState, path: &PathBuf) -> Option<Arc<crate::model::Model>> {
        if let Some(m) = self.models.get(path) {
            return m.clone();
        }
        let loaded = match crate::model::load(path) {
            Ok(m) => {
                for (i, img) in m.images.iter().enumerate() {
                    let (w, h) = img.dimensions();
                    let mut px = img.as_raw().clone();
                    for p in px.chunks_exact_mut(4) {
                        let a = p[3] as u16;
                        for c in &mut p[..3] {
                            *c = ((*c as u16 * a) / 255) as u8;
                        }
                    }
                    let tex = self.upload(rs, w.max(1), h.max(1), &px, vec2(w as f32, h as f32));
                    self.textures.insert(TexKey::Model(path.clone(), i), tex);
                }
                Some(Arc::new(m))
            }
            Err(e) => {
                self.model_errors.insert(path.clone(), e);
                None
            }
        };
        self.models.insert(path.clone(), loaded.clone());
        loaded
    }

    fn image_tex(&mut self, path: &PathBuf) -> Option<&GpuTex> {
        let key = TexKey::Image(path.clone());
        if !self.textures.contains_key(&key) && !self.waiting.contains(path) && !self.failed.contains_key(path) {
            self.waiting.insert(path.clone());
            let _ = self.jobs.send(path.clone());
        }
        self.textures.get(&key)
    }

    /// Move finished decodes to the GPU. Returns true if anything new arrived (the frame must redraw).
    fn collect_decoded(&mut self, rs: &egui_wgpu::RenderState) -> bool {
        // a file that is back is read again
        let n = self.gone.len();
        self.gone.retain(|p| {
            let back = p.exists();
            if back {
                self.failed.remove(p);
            }
            !back
        });
        let mut any = self.gone.len() != n;
        while let Ok((path, result)) = self.done.try_recv() {
            self.waiting.remove(&path);
            match result {
                Ok(img) => {
                    let (w, h) = img.dimensions();
                    let mut px = img.into_raw();
                    for p in px.chunks_exact_mut(4) {
                        let a = p[3] as u16;
                        for c in &mut p[..3] {
                            *c = ((*c as u16 * a) / 255) as u8;
                        }
                    }
                    let tex = self.upload(rs, w, h, &px, vec2(w as f32, h as f32));
                    self.textures.insert(TexKey::Image(path), tex);
                }
                Err(e) => {
                    if !path.exists() {
                        self.gone.push(path.clone());
                    }
                    self.failed.insert(path, e);
                }
            }
            any = true;
        }
        any
    }

    pub fn loading(&self) -> usize {
        self.waiting.len()
    }

    /// Current frame of a video layer as a texture, decoded by an FFmpeg stream at `size`.
    /// Waits for the exact frame, also while playing. Returns (bind group key, exact): `exact` is
    /// false when the decoder timed out and an older frame is showing.
    fn video_frame(&mut self, rs: &egui_wgpu::RenderState, media: &Media, local_t: f64, size: [u32; 2], slot: u8) -> (Option<VideoKey>, bool) {
        let Some(info) = media.info else { return (None, false) };
        let key: VideoKey = (media.path.clone(), size, slot);
        let local_t = local_t.clamp(0.0, (info.duration - 1.0 / info.fps.max(1.0)).max(0.0));
        let fps = if info.fps > 0.0 { info.fps } else { 30.0 };
        let ok = match self.videos.get_mut(&key) {
            Some(v) => v.stream.seek_forward(local_t).is_some(),
            None => false,
        };
        if !ok {
            match crate::media::VideoStream::open(&media.path, local_t, size, fps) {
                Ok(stream) => {
                    let tex = rs.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("km_video"),
                        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: FORMAT,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    });
                    let view = tex.create_view(&Default::default());
                    let bind = rs.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: None,
                        layout: &self.layout,
                        entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) }],
                    });
                    // keep the texture and its last picture if we only reopened the stream (seek)
                    let old = self.videos.remove(&key);
                    let (texture, bind, shown) = match old {
                        Some(o) => (o.texture, o.bind, o.shown),
                        None => (tex, bind, None),
                    };
                    let mut v = VideoLayer { stream, texture, bind, shown };
                    v.stream.seek_forward(local_t);
                    self.videos.insert(key.clone(), v);
                }
                Err(e) => {
                    self.failed.insert(media.path.clone(), e);
                    return (None, false);
                }
            }
        }
        let v = self.videos.get_mut(&key).expect("video stream");
        if let Some((t, px)) = &v.stream.current
            && v.shown != Some(*t)
        {
            rs.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &v.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                px,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * size[0]), rows_per_image: Some(size[1]) },
                wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            );
            v.shown = Some(*t);
        }
        let exact = v.stream.current.as_ref().is_some_and(|(ct, _)| (local_t - ct).abs() < 1.0 / fps);
        (v.shown.map(|_| key), exact)
    }

    /// Render target; copyable both ways (export / cache readback, and cache hits written back).
    fn make_target(rs: &egui_wgpu::RenderState, size: [u32; 2]) -> wgpu::Texture {
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        rs.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("km_frame_target"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage,
            view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
        })
    }

    /// Render `comp` at time `t` into the viewer texture at `res` (0..1 of comp size).
    /// Time snaps to the comp's frames. A frame already in the RAM cache is copied back instead
    /// of rendered (AE's green bar); otherwise it is rendered and, once exact, read back into the
    /// cache in the background. Skips the GPU work when nothing that affects the picture changed.
    /// `interactive`: the mouse is held (dragging a layer or a value). Edits made then render at
    /// half resolution and skip the cache, like AE's adaptive resolution; letting go renders full.
    pub fn render(&mut self, rs: &egui_wgpu::RenderState, comp: &Comp, comps: &[Comp], media: &[Media], t: f64, res: f32, interactive: bool) -> (egui::TextureId, [u32; 2]) {
        let arrived = self.collect_decoded(rs);
        self.collect_readbacks(rs);
        let frame = (t * comp.fps).round() as i64;
        let t = frame as f64 / comp.fps;
        // a media item pointed at another file: the comps are the same, the picture isn't
        let swapped = self.last_media.iter().any(|(id, path)| media.iter().any(|m| m.id == *id && m.path != *path));
        if !self.last_media.iter().map(|(id, path)| (id, path)).eq(media.iter().map(|m| (&m.id, &m.path))) {
            self.last_media = media.iter().map(|m| (m.id, m.path.clone())).collect();
        }
        let changed = swapped || self.last.as_ref().is_none_or(|(c, ..)| c != comp) || self.last_comps.as_slice() != comps;
        self.draft = interactive && (changed || self.draft);
        let res = if self.draft { (res * 0.5).max(0.05) } else { res };
        let size = [((comp.width as f32 * res).round() as u32).clamp(1, 8192), ((comp.height as f32 * res).round() as u32).clamp(1, 8192)];
        let need_target = self.target.as_ref().is_none_or(|tg| tg.size != size);
        if need_target {
            let texture = Self::make_target(rs, size);
            let view = texture.create_view(&Default::default());
            // egui blends in gamma space and wants the stored sRGB bytes as they are: a plain Unorm
            // view of the same texture (sampling the sRGB view would decode it and darken the viewer)
            let shown = texture.create_view(&wgpu::TextureViewDescriptor { format: Some(wgpu::TextureFormat::Rgba8Unorm), ..Default::default() });
            let mut egui_r = rs.renderer.write();
            let id = match &self.target {
                Some(old) => {
                    egui_r.update_egui_texture_from_wgpu_texture(&rs.device, &shown, wgpu::FilterMode::Linear, old.id);
                    old.id
                }
                None => egui_r.register_native_texture(&rs.device, &shown, wgpu::FilterMode::Linear),
            };
            self.target = Some(Target { texture, view, id, size });
        }
        // compare, don't serialize: audio-to-keyframes comps hold thousands of keys (MBs of JSON per frame)
        let comp_same = !changed;
        if arrived || swapped {
            self.cache.clear(); // a picture finishing loading can change any frame
        }
        if !comp_same {
            self.cache.edited(comp, comps);
            self.last_comps = comps.to_vec();
        }
        let hash = self.cache.frame_hash(comp, t);
        let same = comp_same && self.last.as_ref().is_some_and(|(_, lt, ls, n)| *lt == t && *ls == size && *n == self.textures.len());
        let out = self.target.as_ref().map(|tg| (tg.id, tg.size)).expect("target");
        let n = self.textures.len();
        let remember = |r: &mut Self| match &mut r.last {
            // playback only moves t: keep the stored comp instead of cloning it every frame
            Some(last) if last.0 == *comp => (last.1, last.2, last.3) = (t, size, n),
            _ => r.last = Some((comp.clone(), t, size, n)),
        };
        // a video frame that timed out is retried next time instead of staying wrong
        if same && !need_target && !arrived && self.last_exact {
            return out;
        }
        let hit = match self.cache.frames.get(&(frame, size)) {
            Some((h, px)) if *h == hash => Some(px.clone()),
            _ => self.cache.disk.get((frame, size), hash),
        };
        if let Some(px) = hit {
            let tg = self.target.as_ref().expect("target");
            rs.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tg.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &px,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded_row(size[0])), rows_per_image: Some(size[1]) },
                wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            );
            remember(self);
            return out;
        }
        // Decode size follows the comp and a fixed preview resolution (`decode_scale`), never Auto: a
        // new size means a new FFmpeg process (~0.4 s to start), and Auto changing levels mid-playback
        // made playback stutter.
        // shortcut: a fixed 1280 px cap for video in the preview, raise it with the RAM/VRAM budget (Vault 53)
        let video_cap = ((comp.width.max(comp.height) as f32 * self.decode_scale).round() as u32).clamp(256, 1280);
        let built = self.build(rs, comp, comps, media, t, res, video_cap, 0, None);
        remember(self);
        self.last_exact = built.exact;
        let exact = built.exact;
        self.prepare(rs, &built, size);
        let tg = self.target.as_ref().expect("target");
        let mut enc = self.encode(rs, &tg.texture, &tg.view, size, comp, &built, false);
        // only a finished picture goes in the cache: no image still loading, every video frame exact
        let bytes = padded_row(size[0]) as u64 * size[1] as u64;
        // over the RAM budget it still reads back, for the disk cache
        let ram_room = self.cache.bytes + self.cache.pending_bytes() + bytes <= self.cache.budget;
        let disk_room = self.cache.disk.dir.is_some() && self.cache.disk.bytes + bytes <= self.cache.disk.budget;
        let cache_it = exact && !self.draft && self.waiting.is_empty() && (ram_room || disk_room) && self.cache.pending.len() < 8;
        let readback = cache_it.then(|| {
            let buffer = rs.device.create_buffer(&wgpu::BufferDescriptor { label: Some("km_cache_readback"), size: bytes, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo { texture: &tg.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded_row(size[0])), rows_per_image: Some(size[1]) } },
                wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            );
            buffer
        });
        rs.queue.submit([enc.finish()]);
        if let Some(buffer) = readback {
            let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let flag = Arc::clone(&ready);
            buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| flag.store(r.is_ok(), std::sync::atomic::Ordering::Release));
            self.cache.pending.push(Readback { frame, size, hash, buffer, ready });
        }
        out
    }

    /// The 3D Custom view (Vault: 78): `comp` seen through a free camera into its own texture,
    /// never cached.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    pub fn render_view(&mut self, rs: &egui_wgpu::RenderState, comp: &Comp, comps: &[Comp], media: &[Media], t: f64, res: f32, cam: km_core::three::Camera, slot: usize) -> (egui::TextureId, [u32; 2]) {
        self.collect_decoded(rs);
        let size = [((comp.width as f32 * res).round() as u32).clamp(1, 8192), ((comp.height as f32 * res).round() as u32).clamp(1, 8192)];
        if self.view_targets[slot].as_ref().is_none_or(|tg| tg.size != size) {
            let texture = Self::make_target(rs, size);
            let view = texture.create_view(&Default::default());
            let shown = texture.create_view(&wgpu::TextureViewDescriptor { format: Some(wgpu::TextureFormat::Rgba8Unorm), ..Default::default() });
            let mut egui_r = rs.renderer.write();
            let id = match &self.view_targets[slot] {
                Some(old) => {
                    egui_r.update_egui_texture_from_wgpu_texture(&rs.device, &shown, wgpu::FilterMode::Linear, old.id);
                    old.id
                }
                None => egui_r.register_native_texture(&rs.device, &shown, wgpu::FilterMode::Linear),
            };
            self.view_targets[slot] = Some(Target { texture, view, id, size });
        }
        let video_cap = ((comp.width.max(comp.height) as f32 * self.decode_scale).round() as u32).clamp(256, 1280);
        let built = self.build(rs, comp, comps, media, t, res, video_cap, 0, Some(cam));
        self.prepare(rs, &built, size);
        let tg = self.view_targets[slot].as_ref().expect("view target");
        let enc = self.encode(rs, &tg.texture, &tg.view, size, comp, &built, false);
        rs.queue.submit([enc.finish()]);
        (tg.id, size)
    }

    /// Move finished readbacks into the cache (never blocks).
    fn collect_readbacks(&mut self, rs: &egui_wgpu::RenderState) {
        if self.cache.pending.is_empty() {
            return;
        }
        let _ = rs.device.poll(wgpu::PollType::Poll);
        let pending = std::mem::take(&mut self.cache.pending);
        for rb in pending {
            if !rb.ready.load(std::sync::atomic::Ordering::Acquire) {
                self.cache.pending.push(rb);
                continue;
            }
            let px = rb.buffer.slice(..).get_mapped_range().expect("readback mapped").to_vec();
            rb.buffer.unmap();
            if self.cache.bytes + px.len() as u64 <= self.cache.budget {
                self.cache.bytes += px.len() as u64;
                if let Some((_, old)) = self.cache.frames.insert((rb.frame, rb.size), (rb.hash, px)) {
                    self.cache.bytes -= old.len() as u64;
                }
            } else {
                self.cache.disk.put((rb.frame, rb.size), rb.hash, px);
            }
        }
    }

    /// RAM the frame cache may fill (Settings > Performance).
    pub fn set_cache_budget(&mut self, bytes: u64) {
        self.cache.budget = bytes;
    }

    /// Frames cached at the viewer's current size: in RAM (green bar) and on disk (blue).
    pub fn cached_frames(&self) -> (Vec<i64>, Vec<i64>) {
        let Some(size) = self.target.as_ref().map(|t| t.size) else { return Default::default() };
        let mut ram: Vec<i64> = self.cache.frames.keys().filter(|(_, s)| *s == size).map(|(f, _)| *f).collect();
        let mut disk: Vec<i64> = self.cache.disk.index.keys().filter(|(f, s)| *s == size && !ram.contains(f)).map(|(f, _)| *f).collect();
        ram.sort_unstable();
        disk.sort_unstable();
        (ram, disk)
    }

    /// Room to cache one more frame of the viewer's size (RAM or disk), and few readbacks waiting.
    pub fn can_cache(&self) -> bool {
        let Some(size) = self.target.as_ref().map(|t| t.size) else { return false };
        let bytes = padded_row(size[0]) as u64 * size[1] as u64;
        let ram = self.cache.bytes + self.cache.pending_bytes() + bytes <= self.cache.budget;
        let disk = self.cache.disk.dir.is_some() && self.cache.disk.bytes + bytes <= self.cache.disk.budget;
        self.cache.pending.len() < 4 && (ram || disk)
    }

    /// Disk cache folder and size (Settings › Performance).
    pub fn set_disk_cache(&mut self, root: PathBuf, bytes: u64) {
        self.cache.disk.set(root, bytes);
    }

    /// Full-resolution frame for export, read back as tightly packed RGBA (sRGB) rows.
    /// `transparent`: no background (for formats with alpha).
    pub fn render_to_cpu(&mut self, rs: &egui_wgpu::RenderState, comp: &Comp, comps: &[Comp], media: &[Media], t: f64, transparent: bool) -> Vec<u8> {
        self.collect_decoded(rs);
        // pictures still decoding must be ready before the frame is written
        while !self.waiting.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.collect_decoded(rs);
        }
        let size = [comp.width, comp.height];
        if self.export_target.as_ref().is_none_or(|(_, s)| *s != size) {
            self.export_target = Some((Self::make_target(rs, size), size));
        }
        let mut built = self.build(rs, comp, comps, media, t, 1.0, u32::MAX, 0, None);
        // a picture first needed in this frame starts loading during build: wait for it and build
        // again, or the frame shows the grey placeholder (one grey frame where each picture starts)
        while !self.waiting.is_empty() {
            while !self.waiting.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(5));
                self.collect_decoded(rs);
            }
            built = self.build(rs, comp, comps, media, t, 1.0, u32::MAX, 0, None);
        }
        self.prepare(rs, &built, size);
        let (texture, _) = self.export_target.as_ref().expect("export target");
        let view = texture.create_view(&Default::default());
        let mut enc = self.encode(rs, texture, &view, size, comp, &built, transparent);
        let row = 4 * size[0];
        let padded = padded_row(size[0]);
        let buffer = rs.device.create_buffer(&wgpu::BufferDescriptor { label: Some("km_readback"), size: (padded * size[1]) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(size[1]) } },
            wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        );
        rs.queue.submit([enc.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = rs.device.poll(wgpu::PollType::wait_indefinitely());
        let data = slice.get_mapped_range().expect("readback mapped");
        let mut out = Vec::with_capacity((row * size[1]) as usize);
        for y in 0..size[1] as usize {
            out.extend_from_slice(&data[y * padded as usize..y * padded as usize + row as usize]);
        }
        drop(data);
        buffer.unmap();
        out
    }

    /// Quads for every visible layer, bottom first, grouped per layer with the layer's pixel
    /// effects. A layer with Motion Blur gets one quad per shutter sample. 3D layers are seen
    /// through the camera (far ones first); comp layers draw their comp into a texture first.
    #[allow(clippy::too_many_arguments)]
    fn build(&mut self, rs: &egui_wgpu::RenderState, comp: &Comp, comps: &[Comp], media: &[Media], t: f64, res: f32, video_cap: u32, depth: u32, view: Option<km_core::three::Camera>) -> Built {
        use km_core::fx;
        use km_core::three;
        let mut quads: Vec<Quad> = Vec::new();
        let mut draws: Vec<Draw> = Vec::new();
        let mut all_exact = true;
        let target = [((comp.width as f32 * res).round() as u32).clamp(1, 8192), ((comp.height as f32 * res).round() as u32).clamp(1, 8192)];
        let cam = view.unwrap_or_else(|| three::Camera::of(comp, t));
        let lights = three::lights_at(comp, t);
        // shapes are shaded even with no lights in the comp: a soft key light from the camera's upper left
        let shape_lights = if lights.is_empty() {
            let fwd = cam.axis(2);
            let (r, d) = (cam.axis(0), cam.axis(1));
            let dir = [fwd[0] + r[0] * 0.6 + d[0] * 0.8, fwd[1] + r[1] * 0.6 + d[1] * 0.8, fwd[2] + r[2] * 0.6 + d[2] * 0.8];
            let l = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
            vec![
                three::Light { kind: km_core::project::LightKind::Ambient, rgb: [0.35; 3], pos: [0.0; 3], dir: [0.0; 3], cos_out: 0.0, cos_in: 1.0, shadow: 0.0 },
                three::Light { kind: km_core::project::LightKind::Directional, rgb: [0.8; 3], pos: [0.0; 3], dir: [dir[0] / l, dir[1] / l, dir[2] / l], cos_out: 0.0, cos_in: 1.0, shadow: 0.0 },
            ]
        } else {
            lights.clone()
        };
        // layers used as someone's track matte are drawn only into that layer
        let mattes: Vec<uuid::Uuid> = comp.layers.iter().filter_map(|l| l.matte.map(|m| m.layer)).collect();
        // bottom first; a run of 3D layers is drawn far to near
        let mut order: Vec<&Layer> = comp.layers.iter().rev().collect();
        let depth_of = |l: &Layer| {
            km_core::rig::world(comp, l.id, t).map(|w| cam.depth(three::world_point(l, &w, t, 0.0, 0.0, 1.0))).unwrap_or(0.0)
        };
        let mut i = 0;
        while i < order.len() {
            if !three::is_3d(order[i]) {
                i += 1;
                continue;
            }
            let j = (i..order.len()).find(|&k| !three::is_3d(order[k])).unwrap_or(order.len());
            order[i..j].sort_by(|a, b| depth_of(b).total_cmp(&depth_of(a)));
            i = j;
        }
        let mut draw_of: HashMap<uuid::Uuid, usize> = HashMap::new();
        for layer in order {
            if t < layer.start || t >= layer.end || layer.audio_only || matches!(layer.kind, LayerKind::Null | LayerKind::Group | LayerKind::Camera | LayerKind::Light { .. }) {
                continue;
            }
            let is_matte = mattes.contains(&layer.id);
            // world placement walks the parent chain (Null/Group parents, AE "Parent & Link")
            let Some(w) = km_core::rig::world(comp, layer.id, t) else { continue };
            if !w.visible && !is_matte {
                continue;
            }
            let lt = layer.local_time(t);
            let scale = w.scale as f32;
            let is3 = three::is_3d(layer);
            // a point of the layer (layer px from its center) on screen, and its perspective w
            // `push`: layer px back along the layer's own Z (the slices of a thick layer)
            let place = |w: &km_core::rig::World, ts: f64, x: f32, y: f32, stretch: f32, push: f32| -> Option<(Pos2, f32, [f64; 3])> {
                if is3 {
                    let mut wp = three::world_point(layer, w, ts, x as f64, y as f64, stretch as f64);
                    if push != 0.0 {
                        let back = three::layer_axes(layer, w, ts)[2];
                        for k in 0..3 {
                            wp[k] += back[k] * push as f64 * w.scale;
                        }
                    }
                    let (p, d) = cam.clip(wp);
                    Some((pos2(p[0] as f32, p[1] as f32), d as f32, wp))
                } else {
                    let (x, y) = w.to_world(x as f64, (y * stretch) as f64);
                    Some((pos2(x as f32, y as f32), 1.0, [x, y, 0.0]))
                }
            };
            let first = quads.len();
            // an imported 3D model: like a shape, with the file's colors and pictures
            if let LayerKind::Model { media: mid, material, size, animate } = &layer.kind {
                let Some(path) = media.iter().find(|m| m.id == *mid).map(|m| m.path.clone()) else { continue };
                let Some(model) = self.model(rs, &path) else { continue };
                let mats = model.node_matrices(animate.then_some(lt as f32));
                let k = *size / model.extent.max(1e-6) as f64;
                let c0 = model.center;
                let (sx, sy) = (w.scale, w.scale * layer.transform.stretch(t));
                let rm = three::layer_rot(layer, &w, t);
                let o = w.opacity as f32;
                let z = layer.position_at(t)[2];
                let toon = *material == km_core::project::Material::Toon;
                for prim in &model.prims {
                    let mm = mats.get(prim.node).copied().unwrap_or([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);
                    let mat = &model.mats[prim.material.min(model.mats.len() - 1)];
                    let bind = mat.texture.map(|i| Bind::Tex(TexKey::Model(path.clone(), i))).unwrap_or(Bind::White);
                    // each corner once: where it is, on screen, and its light (files are y-up, z toward you)
                    let verts: Vec<Option<([f64; 2], f64, [f32; 4], f32, ([f64; 3], [f64; 3]))>> = prim
                        .positions
                        .iter()
                        .zip(&prim.normals)
                        .map(|(p, n)| {
                            let q = crate::model::point(&mm, *p);
                            let local = [(q[0] - c0[0]) as f64 * k, -((q[1] - c0[1]) as f64) * k, -((q[2] - c0[2]) as f64) * k];
                            let v = three::apply(&rm, [local[0] * sx, local[1] * sy, local[2] * w.scale]);
                            let wp = [w.x + v[0], w.y + v[1], z + v[2]];
                            let (sp, depth) = cam.clip(wp);
                            let wp3 = (wp, [0.0; 3]);
                            let nm = crate::model::dir(&mm, *n);
                            let nn = three::apply(&rm, [nm[0] as f64, -nm[1] as f64, -nm[2] as f64]);
                            let l = (nn[0] * nn[0] + nn[1] * nn[1] + nn[2] * nn[2]).sqrt().max(1e-9);
                            let nn = [nn[0] / l, nn[1] / l, nn[2] / l];
                            let wp3 = (wp3.0, nn);
                            let (rgb, bright) = if *material == km_core::project::Material::Unlit { ([1.0; 3], 1.0) } else { three::shade(&shape_lights, wp, nn, false) };
                            let tint = if toon {
                                let m = rgb[0].max(rgb[1]).max(rgb[2]).max(1e-6);
                                rgb.map(|c| c / m)
                            } else {
                                rgb
                            };
                            let a = mat.color[3] * o;
                            Some((sp, depth, [mat.color[0] * tint[0] as f32 * a, mat.color[1] * tint[1] as f32 * a, mat.color[2] * tint[2] as f32 * a, a], bright as f32, wp3))
                        })
                        .collect();
                    for tri in prim.indices.chunks_exact(3) {
                        let Some(vs) = tri.iter().map(|i| verts.get(*i as usize).copied().flatten()).collect::<Option<Vec<_>>>() else { continue };
                        let uv = |i: usize| prim.uvs.get(tri[i] as usize).copied().unwrap_or([0.0; 2]);
                        let pt = |i: usize| pos2(vs[i].0[0] as f32, vs[i].0[1] as f32);
                        quads.push(Quad {
                            c: [pt(0), pt(1), pt(2), pt(2)],
                            uv: [uv(0), uv(1), uv(2), uv(2)],
                            color: [vs[0].2, vs[1].2, vs[2].2, vs[2].2],
                            mode: 0.0,
                            bind: bind.clone(),
                            w: [vs[0].1 as f32, vs[1].1 as f32, vs[2].1 as f32, vs[2].1 as f32],
                            light: [vs[0].3, vs[1].3, vs[2].3, vs[2].3],
                            steps: if toon { 3.0 } else { 0.0 },
                            wp: [vs[0].4.0, vs[1].4.0, vs[2].4.0, vs[2].4.0],
                            normal: Some([vs[0].4.1, vs[1].4.1, vs[2].4.1, vs[2].4.1]),
                        });
                    }
                }
                let effects: Vec<fxgpu::Fx> = layer.effects.iter().filter(|e| e.enabled && e.kind.is_pixel()).filter_map(|e| fxgpu::Fx::from_effect(e, lt, res)).collect();
                let blend = layer.blend.index();
                draw_of.insert(layer.id, draws.len());
                draws.push(Draw {
                    first,
                    count: quads.len() - first,
                    additive: false,
                    offscreen: !effects.is_empty() || blend != 0 || layer.matte.is_some() || is_matte,
                    fx: effects,
                    mask: None,
                    blend,
                    matte: layer.matte.map(|m| (usize::MAX, m.mode as u32, m.layer)),
                    hidden: is_matte,
                    depth: true,
                    adjust: false,
                });
                continue;
            }
            // a 3D shape: its triangles, lit per corner, depth-tested against the other 3D layers
            if let LayerKind::Shape { shape, size, color, material } = &layer.kind {
                let tris = km_core::mesh::triangles(*shape, *size);
                let base = color.map(srgb_to_linear);
                let (sx, sy) = (w.scale, w.scale * layer.transform.stretch(t));
                let rm = three::layer_rot(layer, &w, t);
                let o = w.opacity as f32;
                let z = layer.position_at(t)[2];
                for (ps, ns) in &tris {
                    let world = ps.map(|p| {
                        let v = three::apply(&rm, [p[0] * sx, p[1] * sy, p[2] * w.scale]);
                        [w.x + v[0], w.y + v[1], z + v[2]]
                    });
                    let placed: Option<Vec<([f64; 2], f64)>> = world.iter().map(|p| Some(cam.clip(*p))).collect();
                    let Some(pl) = placed else { continue };
                    let mut col = [[0.0f32; 4]; 4];
                    let mut light = [0.0f32; 4];
                    for k in 0..3 {
                        let n = three::apply(&rm, ns[k]);
                        let (rgb, bright) = if *material == km_core::project::Material::Unlit { ([1.0; 3], 1.0) } else { three::shade(&shape_lights, world[k], n, false) };
                        let tintk = if *material == km_core::project::Material::Toon {
                            // Toon: the light's color, its strength in bands (done per pixel)
                            light[k] = bright as f32;
                            let m = rgb[0].max(rgb[1]).max(rgb[2]).max(1e-6);
                            rgb.map(|c| c / m)
                        } else {
                            rgb
                        };
                        col[k] = [base[0] * tintk[0] as f32 * o, base[1] * tintk[1] as f32 * o, base[2] * tintk[2] as f32 * o, o];
                    }
                    let pt = |k: usize| pos2(pl[k].0[0] as f32, pl[k].0[1] as f32);
                    quads.push(Quad {
                        c: [pt(0), pt(1), pt(2), pt(2)],
                        uv: [[0.5; 2]; 4],
                        color: [col[0], col[1], col[2], col[2]],
                        mode: 0.0,
                        bind: Bind::White,
                        w: [pl[0].1 as f32, pl[1].1 as f32, pl[2].1 as f32, pl[2].1 as f32],
                        light: [light[0], light[1], light[2], light[2]],
                        steps: if *material == km_core::project::Material::Toon { 3.0 } else { 0.0 },
                        wp: [world[0], world[1], world[2], world[2]],
                        normal: Some([0, 1, 2, 2].map(|k| three::apply(&rm, ns[k]))),
                    });
                }
                let effects: Vec<fxgpu::Fx> = layer.effects.iter().filter(|e| e.enabled && e.kind.is_pixel()).filter_map(|e| fxgpu::Fx::from_effect(e, lt, res)).collect();
                let blend = layer.blend.index();
                draw_of.insert(layer.id, draws.len());
                draws.push(Draw {
                    first,
                    count: quads.len() - first,
                    additive: false,
                    offscreen: !effects.is_empty() || blend != 0 || layer.matte.is_some() || is_matte,
                    fx: effects,
                    mask: None,
                    blend,
                    matte: layer.matte.map(|m| (usize::MAX, m.mode as u32, m.layer)),
                    hidden: is_matte,
                    depth: true,
                    adjust: false,
                });
                continue;
            }
            // particles: one small quad each, born where the layer was (Vault: 83)
            if let LayerKind::Particles(ps) = &layer.kind {
                let look = ps.look as u8;
                let tk = TexKey::Dot(look);
                if !self.textures.contains_key(&tk) {
                    const N: usize = 64;
                    let px: Vec<u8> = (0..N * N)
                        .flat_map(|k| {
                            let (x, y) = ((k % N) as f32 + 0.5 - N as f32 / 2.0, (k / N) as f32 + 0.5 - N as f32 / 2.0);
                            let r = (x * x + y * y).sqrt() / (N as f32 / 2.0);
                            let a = match look {
                                0 => (1.0 - r).clamp(0.0, 1.0).powf(1.6),
                                1 => (1.0 - (r - 0.94) / 0.06).clamp(0.0, 1.0),
                                _ => 1.0,
                            };
                            let v = (a * 255.0).round() as u8;
                            [v, v, v, v]
                        })
                        .collect();
                    let tex = self.upload(rs, N as u32, N as u32, &px, vec2(1.0, 1.0));
                    self.textures.insert(tk.clone(), tex);
                }
                let start = layer.start;
                let list = ps.at(lt, |tau| km_core::rig::world(comp, layer.id, start + tau).map(|e| [e.x, e.y]).unwrap_or([w.x, w.y]));
                let o = w.opacity as f32;
                for q in list {
                    let h = (q.size * w.scale / 2.0) as f32;
                    let (cx, cy) = (q.pos[0] as f32, q.pos[1] as f32);
                    let a = q.rgba[3] * o;
                    let col = [q.rgba[0] * a, q.rgba[1] * a, q.rgba[2] * a, a];
                    quads.push(Quad::flat([pos2(cx - h, cy - h), pos2(cx + h, cy - h), pos2(cx + h, cy + h), pos2(cx - h, cy + h)], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], col, 0.0, Bind::Tex(tk.clone()), [1.0; 4]));
                }
                let effects: Vec<fxgpu::Fx> = layer.effects.iter().filter(|e| e.enabled && e.kind.is_pixel()).filter_map(|e| fxgpu::Fx::from_effect(e, lt, res)).collect();
                let mask = self.mask_texture(rs, layer, &w, lt, res, target).then_some(layer.id);
                let blend = layer.blend.index();
                let has_fx = !effects.is_empty();
                draw_of.insert(layer.id, draws.len());
                draws.push(Draw {
                    first,
                    count: quads.len() - first,
                    additive: false,
                    offscreen: has_fx || mask.is_some() || blend != 0 || layer.matte.is_some() || is_matte,
                    fx: effects,
                    mask,
                    blend,
                    matte: layer.matte.map(|m| (usize::MAX, m.mode as u32, m.layer)),
                    hidden: is_matte || (layer.adjustment && !has_fx),
                    depth: false,
                    adjust: layer.adjustment && has_fx,
                });
                continue;
            }
            // a shape layer: its shapes drawn on the CPU at the frame's size, laid over the whole frame
            if let LayerKind::Vector(vec) = &layer.kind {
                let key = {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    format!("{:?}{:?}{}", vec, w, res).hash(&mut h);
                    if vec.animated() || layer.effects.iter().any(|e| e.enabled && matches!(e.kind, fx::EffectKind::TimeEcho | fx::EffectKind::MotionBlur)) {
                        lt.to_bits().hash(&mut h);
                    }
                    target.hash(&mut h);
                    h.finish()
                };
                let tk = TexKey::Vector(layer.id);
                if self.vectors.get(&layer.id) != Some(&key) || !self.textures.contains_key(&tk) {
                    let (tw, th) = (target[0] as usize, target[1] as usize);
                    let r = res as f64;
                    // Echo stacks copies from other times (oldest under); Motion Blur averages
                    // shutter samples; otherwise one picture at t
                    let echo = fx::echo_samples(&layer.effects, t);
                    let samples: Vec<(f64, f32)> = match &echo {
                        Some(e) => e.clone(),
                        None => {
                            let ts = fx::sample_times(&layer.effects, t, comp.fps);
                            let k = 1.0 / ts.len() as f32;
                            ts.into_iter().map(|x| (x, k)).collect()
                        }
                    };
                    let mut buf = vec![[0.0f32; 4]; tw * th];
                    for &(ts, wgt) in &samples {
                        let Some(ws) = (if samples.len() == 1 { Some(w) } else { km_core::rig::world(comp, layer.id, ts) }) else { continue };
                        let one = km_core::shape::raster(vec, layer.local_time(ts), tw, th, ws.scale * r, |p| {
                            let (x, y) = ws.to_world(p[0], p[1]);
                            [x * r, y * r]
                        });
                        for (d, c) in buf.iter_mut().zip(&one) {
                            if echo.is_some() {
                                let a = c[3] * wgt;
                                for i in 0..3 {
                                    d[i] = c[i] * wgt + d[i] * (1.0 - a);
                                }
                                d[3] = a + d[3] * (1.0 - a);
                            } else {
                                for i in 0..4 {
                                    d[i] += c[i] * wgt;
                                }
                            }
                        }
                    }
                    let enc = |v: f32| {
                        let v = v.clamp(0.0, 1.0);
                        let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
                        (s * 255.0).round() as u8
                    };
                    let px: Vec<u8> = buf.iter().flat_map(|c| [enc(c[0]), enc(c[1]), enc(c[2]), (c[3].clamp(0.0, 1.0) * 255.0).round() as u8]).collect();
                    let tex = self.upload(rs, target[0], target[1], &px, vec2(comp.width as f32, comp.height as f32));
                    self.textures.insert(tk.clone(), tex);
                    self.vectors.insert(layer.id, key);
                }
                let o = w.opacity as f32;
                let (cw, ch) = (comp.width as f32, comp.height as f32);
                quads.push(Quad::flat([pos2(0.0, 0.0), pos2(cw, 0.0), pos2(cw, ch), pos2(0.0, ch)], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], [o; 4], 0.0, Bind::Tex(tk), [1.0; 4]));
                let mut effects: Vec<fxgpu::Fx> = layer.effects.iter().filter(|e| e.enabled && e.kind.is_pixel()).filter_map(|e| fxgpu::Fx::from_effect(e, lt, res)).collect();
                if layer.adjustment {
                    let hits: Vec<f64> = layer.markers.iter().map(|m| layer.local_time(m.t)).collect();
                    if let Some(sh) = fx::shake(&layer.effects, lt, &hits) {
                        effects.insert(0, fxgpu::Fx::Transform { offset: [sh.x as f32 * res, sh.y as f32 * res], scale: (sh.zoom / 100.0).max(0.05) as f32, rot: sh.rotation.to_radians() as f32, edges: sh.edges as f32 });
                    }
                    if layer.effects.iter().any(|e| e.enabled && e.kind == fx::EffectKind::Wiggle) {
                        let wg = fx::wiggle(&layer.effects, lt);
                        effects.insert(0, fxgpu::Fx::Transform { offset: [wg.x as f32 * res, wg.y as f32 * res], scale: (1.0 + wg.scale / 100.0).max(0.05) as f32, rot: wg.rotation.to_radians() as f32, edges: 2.0 });
                    }
                }
                let (s_, c_) = w.rot.sin_cos();
                let k = w.scale as f32 * res;
                let (cx, cy, bx) = match km_core::shape::bounds(vec, lt) {
                    Some((lo, hi)) => {
                        let (mx, my) = w.to_world((lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5);
                        (mx, my, vec2((hi[0] - lo[0]).max(1.0) as f32, (hi[1] - lo[1]).max(1.0) as f32))
                    }
                    None => (w.x, w.y, vec2(1.0, 1.0)),
                };
                fxgpu::place_on_layer(&mut effects, fxgpu::Placement { center: [cx as f32 * res, cy as f32 * res], axis: [c_ as f32 * k, s_ as f32 * k], size: [bx.x, bx.y], stretch: 1.0 });
                let mask = self.mask_texture(rs, layer, &w, lt, res, target).then_some(layer.id);
                let blend = layer.blend.index();
                let has_fx = !effects.is_empty();
                draw_of.insert(layer.id, draws.len());
                draws.push(Draw {
                    first,
                    count: quads.len() - first,
                    additive: false,
                    offscreen: has_fx || mask.is_some() || blend != 0 || layer.matte.is_some() || is_matte,
                    fx: effects,
                    mask,
                    blend,
                    matte: layer.matte.map(|m| (usize::MAX, m.mode as u32, m.layer)),
                    hidden: is_matte || (layer.adjustment && !has_fx),
                    depth: false,
                    adjust: layer.adjustment && has_fx,
                });
                continue;
            }
            // what the layer shows: its size in layer pixels, a tint, and one or more textures with
            // weights (two neighbouring video frames when frame blending)
            let mut parts: Vec<(Bind, f32)> = Vec::new();
            let mut letters: Option<(Vec<([[f32; 2]; 4], Bind)>, Vec<fx::Letter>)> = None;
            let mut depth_key: Option<VideoKey> = None;
            let (size, tint) = match &layer.kind {
                LayerKind::Null | LayerKind::Group | LayerKind::Camera | LayerKind::Light { .. } | LayerKind::Shape { .. } | LayerKind::Model { .. } | LayerKind::Vector(_) | LayerKind::Particles(_) => continue,
                LayerKind::Solid { color, width, height } => {
                    parts.push((Bind::White, 1.0));
                    (vec2(*width as f32, *height as f32), *color)
                }
                LayerKind::Comp { comp: cid } => {
                    // a nested comp: rendered into its own texture at this layer's clock
                    let Some(inner) = comps.iter().find(|c| c.id == *cid && c.id != comp.id) else { continue };
                    if depth as usize >= km_core::project::NEST_MAX {
                        continue;
                    }
                    let it = layer.source_time(lt);
                    if !self.render_nested(rs, inner, comps, media, it, res * scale.max(0.05), video_cap, depth + 1) {
                        all_exact = false;
                    }
                    parts.push((Bind::Precomp(*cid), 1.0));
                    (vec2(inner.width as f32, inner.height as f32), [255, 255, 255])
                }
                LayerKind::Text { text, size, color } => {
                    if let Some(tp) = &layer.text_path
                        && let Some(mask) = layer.masks.get(tp.mask)
                    {
                        // text on a path: one quad per letter, placed and turned along the path
                        let shaped = km_core::path::Mask { path: mask.path_at(lt), path_keys: Vec::new(), ..mask.clone() };
                        let glyphs = self.path_glyphs(rs, text, *size, scale * res, &shaped, tp.margin.value_at(lt), layer.font.as_ref());
                        let n = glyphs.len();
                        letters = Some((glyphs, vec![fx::Letter { dx: 0.0, dy: 0.0, scale: 1.0, rot: 0.0, opacity: 1.0 }; n]));
                        (layer_box(layer, Some(self), media), *color)
                    } else if let Some((anim, tracking)) = fx::text_letters(&layer.effects, lt, text) {
                        // Text Animator: one quad per letter, each moved by its share of the animator
                        let (glyphs, keep) = self.line_glyphs(rs, text, *size, scale * res, (tracking + layer.tracking) as f32, layer.align, layer.font.as_ref());
                        let anim = keep.into_iter().map(|i| anim[i]).collect();
                        letters = Some((glyphs, anim));
                        (layer_box(layer, Some(self), media), *color)
                    } else if layer.tracking != 0.0 || (!layer.align.is_left() && text.contains('\n')) {
                        // letter spacing or lined-up lines: laid out letter by letter, none moved
                        let (glyphs, _) = self.line_glyphs(rs, text, *size, scale * res, layer.tracking as f32, layer.align, layer.font.as_ref());
                        let n = glyphs.len();
                        letters = Some((glyphs, vec![fx::Letter { dx: 0.0, dy: 0.0, scale: 1.0, rot: 0.0, opacity: 1.0 }; n]));
                        (layer_box(layer, Some(self), media), *color)
                    } else {
                        let px = size * scale * res;
                        match self.text_tex(rs, text, px, layer.font.as_ref()) {
                            Some(g) => {
                                let sz = g.size / (scale * res).max(1e-3);
                                parts.push((Bind::Tex(TexKey::Text(text.clone(), px.clamp(4.0, 1024.0).round() as u32, layer.font.clone())), 1.0));
                                (sz, *color)
                            }
                            None => continue,
                        }
                    }
                }
                LayerKind::Media { media: mid } => match media.iter().find(|m| m.id == *mid) {
                    Some(m) if m.kind == MediaKind::Audio => continue, // sound files draw nothing
                    Some(m) if m.kind == MediaKind::Image => match self.image_tex(&m.path) {
                        Some(g) => {
                            parts.push((Bind::Tex(TexKey::Image(m.path.clone())), 1.0));
                            (g.size, [255, 255, 255])
                        }
                        None => {
                            parts.push((Bind::White, 1.0));
                            (vec2(600.0, 340.0), [40, 40, 44])
                        }
                    },
                    Some(m) if m.kind == MediaKind::Video && m.info.is_some() => {
                        let info = m.info.expect("checked");
                        let k = (video_cap as f32 / info.width.max(info.height) as f32).min(1.0);
                        let even = |v: f32| ((v.round() as u32).max(2) + 1) & !1;
                        let dec = [even(info.width as f32 * k), even(info.height as f32 * k)];
                        // optical flow: play the proxy with `factor`× the frames once it's made
                        let mut src = m.clone();
                        // the copy with more frames only pays off where the clip plays slower than real
                        // time; at full speed or faster it is 2–8× the frames to decode for nothing
                        let dt = 0.5 / comp.fps;
                        let speed = (layer.source_time(lt + dt) - layer.source_time(lt)).abs() / dt;
                        let mut st = layer.source_time(lt);
                        // a copy covers only the slowed part of the clip: it starts at source second `from`
                        let proxy = if speed > 0.95 { None } else { match layer.frame_blend {
                            km_core::project::FrameBlend::Flow { factor } => crate::flow::ready(&m.path, factor, st).map(|(p, from)| (p, from, factor)),
                            km_core::project::FrameBlend::Ai { factor } => crate::ai::rife_ready(&m.path, factor, st).map(|(p, from)| (p, from, factor)),
                            _ => None,
                        } };
                        if let Some((proxy, from, factor)) = proxy
                            && let Some(i) = &mut src.info
                        {
                            src.path = proxy;
                            i.fps *= factor as f64;
                            st -= from;
                        }
                        let fps = src.info.map(|i| i.fps).unwrap_or(30.0).max(1.0);
                        let pos = st * fps;
                        let (a, f) = (pos.floor(), (pos - pos.floor()) as f32);
                        if layer.frame_blend != km_core::project::FrameBlend::Off && f > 0.01 && f < 0.99 {
                            // between two source frames: cross-fade them (AE Frame Mix)
                            for (slot, ft, wgt) in [(0u8, a / fps, 1.0 - f), (1u8, (a + 1.0) / fps, f)] {
                                let (key, exact) = self.video_frame(rs, &src, ft, dec, slot);
                                all_exact &= exact;
                                parts.push((key.map(Bind::Video).unwrap_or(Bind::White), wgt));
                            }
                        } else {
                            let (key, exact) = self.video_frame(rs, &src, st, dec, 0);
                            all_exact &= exact;
                            parts.push((key.map(Bind::Video).unwrap_or(Bind::White), 1.0));
                        }
                        // Depth Map: the AI depth clip's frame for the same moment of the source
                        #[cfg(not(target_os = "android"))]
                        if layer.effects.iter().any(|e| e.enabled && e.kind == km_core::fx::EffectKind::DepthMap)
                            && let Some(path) = crate::ai::depth_ready(&m.path)
                        {
                            let [_, _, dw, dh] = crate::ai::depth_box(info.width, info.height);
                            let dm = Media { path, info: Some(km_core::project::MediaInfo { width: dw as u32, height: dh as u32, ..info }), ..m.clone() };
                            let (key, exact) = self.video_frame(rs, &dm, layer.source_time(lt), [dw as u32, dh as u32], 3);
                            all_exact &= exact;
                            depth_key = key;
                        }
                        let full = vec2(info.width as f32, info.height as f32);
                        (full, if parts.iter().any(|p| matches!(p.0, Bind::White)) { [40, 40, 44] } else { [255, 255, 255] })
                    }
                    _ => {
                        parts.push((Bind::White, 1.0));
                        (vec2(600.0, 340.0), [40, 40, 44])
                    }
                },
            };
            // one set of quads per shutter sample (a single one without motion blur), equal weights
            // Echo (time): copies at other times, oldest first, each with its own strength, stacked
            // normally (newest on top); otherwise motion-blur samples of equal weight that add up
            // shortcut: echoes repeat the layer's movement, not older video frames
            let echo = fx::echo_samples(&layer.effects, t);
            let times: Vec<(f64, f32)> = match &echo {
                Some(e) => e.clone(),
                None => {
                    let ts = fx::sample_times(&layer.effects, t, comp.fps);
                    let wgt = 1.0 / ts.len() as f32;
                    ts.into_iter().map(|x| (x, wgt)).collect()
                }
            };
            let blur_drop = layer.effects.iter().any(|e| e.enabled && e.kind == fx::EffectKind::FrameLock && e.value(1, t) > 0.0);
            // a thick 3D layer: copies stacked back to front, the inner ones darker so the sides read
            // shortcut: no extrusion with motion blur or frame mixing (their additive passes would sum the slices)
            let thick = if is3 && times.len() == 1 && parts.len() <= 1 { layer.three.as_ref().map(|th| th.depth as f32).unwrap_or(0.0) } else { 0.0 };
            let slices: Vec<(f32, f32)> = if thick > 0.0 {
                let n = (thick / 1.5).ceil().clamp(2.0, 240.0) as usize;
                (0..=n).rev().map(|i| (thick * i as f32 / n as f32, if i == 0 || i == n { 1.0 } else { 0.6 })).collect()
            } else {
                vec![(0.0, 1.0)]
            };
            for &(ts, weight) in &times {
                let w = if times.len() == 1 {
                    Some(w)
                } else if blur_drop {
                    km_core::rig::world_unlocked(comp, layer.id, ts)
                } else {
                    km_core::rig::world(comp, layer.id, ts)
                };
                let Some(w) = w else { continue };
                let stretch = layer.transform.stretch(ts) as f32;
                if let Some((glyphs, anim)) = &letters {
                    for ((corners, bind), l) in glyphs.iter().zip(anim) {
                        // each letter turns and scales around its own center, then moves
                        let c = [(corners[0][0] + corners[2][0]) / 2.0, (corners[0][1] + corners[2][1]) / 2.0];
                        let (sn, cs) = (l.rot as f32).to_radians().sin_cos();
                        let k = l.scale as f32;
                        let pts = corners.map(|p| {
                            let (x, y) = ((p[0] - c[0]) * k, (p[1] - c[1]) * k);
                            [c[0] + x * cs - y * sn + l.dx as f32, c[1] + x * sn + y * cs + l.dy as f32]
                        });
                        let o = w.opacity as f32 * weight * l.opacity.clamp(0.0, 1.0) as f32;
                        if o <= 0.0 {
                            continue;
                        }
                        for &(push, dark) in &slices {
                            let placed: Option<Vec<(Pos2, f32, [f64; 3])>> = pts.iter().map(|p| place(&w, ts, p[0], p[1], 1.0, push)).collect();
                            let Some(placed) = placed else { continue };
                            let col = [srgb_to_linear(tint[0]) * o * dark, srgb_to_linear(tint[1]) * o * dark, srgb_to_linear(tint[2]) * o * dark, o];
                            let mut q = Quad::flat([placed[0].0, placed[1].0, placed[2].0, placed[3].0], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], col, 0.0, bind.clone(), [placed[0].1, placed[1].1, placed[2].1, placed[3].1]);
                            q.wp = [placed[0].2, placed[1].2, placed[2].2, placed[3].2];
                            quads.push(q);
                        }
                    }
                    continue;
                }
                let h = vec2(size.x / 2.0, size.y / 2.0);
                // Shake moves the picture inside the layer's frame, not the frame
                let base = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
                let hits: Vec<f64> = layer.markers.iter().map(|m| if blur_drop { m.t } else { layer.local_time(m.t) }).collect();
                let (uvs, mode) = match fx::shake(&layer.effects, if blur_drop { ts } else { layer.local_time(ts) }, &hits) {
                    None => (base, 0.0),
                    Some(sh) => {
                        let (s, c) = (-(sh.rotation as f32).to_radians()).sin_cos();
                        let z = (sh.zoom as f32 / 100.0).max(0.05);
                        let uv = base.map(|[u, v]| {
                            let (px, py) = ((u - 0.5) * size.x - sh.x as f32, (v - 0.5) * size.y - sh.y as f32);
                            let (qx, qy) = ((px * c - py * s) / z, (px * s + py * c) / z);
                            [qx / size.x.max(1e-3) + 0.5, qy / size.y.max(1e-3) + 0.5]
                        });
                        (uv, [1.0, 2.0, 3.0][sh.edges.min(2)])
                    }
                };
                // lights fall on 3D layers (with none in the comp they show as they are, like AE)
                let lit: Option<[[f64; 3]; 4]> = (is3 && !lights.is_empty()).then(|| {
                    let n = three::apply(&three::layer_rot(layer, &w, ts), [0.0, 0.0, -1.0]);
                    [vec2(-h.x, -h.y), vec2(h.x, -h.y), vec2(h.x, h.y), vec2(-h.x, h.y)].map(|v| three::shade(&lights, three::world_point(layer, &w, ts, v.x as f64, v.y as f64, stretch as f64), n, true).0)
                });
                for &(push, dark) in &slices {
                    let placed: Option<Vec<(Pos2, f32, [f64; 3])>> = [vec2(-h.x, -h.y), vec2(h.x, -h.y), vec2(h.x, h.y), vec2(-h.x, h.y)].iter().map(|v| place(&w, ts, v.x, v.y, stretch, push)).collect();
                    // corners behind the camera still come back; the GPU cuts the layer at the near plane
                    let Some(placed) = placed else { continue };
                    let corners = [placed[0].0, placed[1].0, placed[2].0, placed[3].0];
                    let ws = [placed[0].1, placed[1].1, placed[2].1, placed[3].1];
                    for (bind, pw) in &parts {
                        let o = w.opacity as f32 * weight * pw;
                        let color = [srgb_to_linear(tint[0]) * o * dark, srgb_to_linear(tint[1]) * o * dark, srgb_to_linear(tint[2]) * o * dark, o];
                        let mut q = Quad::flat(corners, uvs, color, mode, bind.clone(), ws);
                        q.wp = [placed[0].2, placed[1].2, placed[2].2, placed[3].2];
                        if let Some(l) = lit {
                            for (c, rgb) in q.color.iter_mut().zip(l) {
                                for k in 0..3 {
                                    c[k] *= rgb[k] as f32;
                                }
                            }
                        }
                        quads.push(q);
                    }
                }
            }
            let mut effects: Vec<fxgpu::Fx> = layer.effects.iter().filter(|e| e.enabled && e.kind.is_pixel()).filter_map(|e| fxgpu::Fx::from_effect(e, lt, res)).collect();
            // Mesh Warp / Liquify ride on the layer (its place now, in target pixels) and on the
            // picture Shake moves inside it
            let stretch_now = layer.transform.stretch(t);
            let hits: Vec<f64> = layer.markers.iter().map(|m| layer.local_time(m.t)).collect();
            if layer.adjustment {
                if let Some(sh) = fx::shake(&layer.effects, lt, &hits) {
                    effects.insert(0, fxgpu::Fx::Transform { offset: [sh.x as f32 * res, sh.y as f32 * res], scale: (sh.zoom / 100.0).max(0.05) as f32, rot: sh.rotation.to_radians() as f32, edges: sh.edges as f32 });
                }
                if layer.effects.iter().any(|e| e.enabled && e.kind == fx::EffectKind::Wiggle) {
                    let wg = fx::wiggle(&layer.effects, lt);
                    effects.insert(0, fxgpu::Fx::Transform { offset: [wg.x as f32 * res, wg.y as f32 * res], scale: (1.0 + wg.scale / 100.0).max(0.05) as f32, rot: wg.rotation.to_radians() as f32, edges: 2.0 });
                }
            }
            let (mut cx, mut cy, mut rot, mut k) = (w.x, w.y, w.rot, w.scale);
            if let Some(sh) = fx::shake(&layer.effects, lt, &hits) {
                (cx, cy) = w.to_world(sh.x, sh.y * stretch_now);
                rot += sh.rotation.to_radians();
                k *= (sh.zoom / 100.0).max(0.05);
            }
            let (sn, cs) = (rot as f32).sin_cos();
            let k = k as f32 * res;
            fxgpu::set_depth(&mut effects, depth_key);
            fxgpu::place_on_layer(&mut effects, fxgpu::Placement { center: [cx as f32 * res, cy as f32 * res], axis: [cs * k, sn * k], size: [size.x, size.y], stretch: stretch_now as f32 });
            // shortcut: masks use the layer's 2D placement, also on 3D layers
            let mask = self.mask_texture(rs, layer, &w, lt, res, target).then_some(layer.id);
            let count = quads.len() - first;
            let additive = (echo.is_none() && times.len() > 1) || parts.len() > 1;
            let blend = layer.blend.index();
            let has_fx = !effects.is_empty();
            draw_of.insert(layer.id, draws.len());
            draws.push(Draw {
                first,
                count,
                additive,
                offscreen: additive || !effects.is_empty() || mask.is_some() || blend != 0 || layer.matte.is_some() || is_matte,
                fx: effects,
                mask,
                blend,
                matte: layer.matte.map(|m| (usize::MAX, m.mode as u32, m.layer)),
                // an adjustment layer without effects changes nothing
                hidden: is_matte || (layer.adjustment && !has_fx),
                depth: is3,
                adjust: layer.adjustment && has_fx,
            });
        }
        // point each matted layer at its matte's draw (the matte is usually above, so drawn later)
        for d in draws.iter_mut() {
            if let Some((_, mode, src)) = d.matte {
                d.matte = Some((draw_of.get(&src).copied().unwrap_or(usize::MAX), mode, src));
            }
        }
        let (cw, ch) = (comp.width as f32, comp.height as f32);
        // corners hold screen × w (w = 1 in 2D)
        let to_clip = |p: Pos2, w: f32| [p.x / cw * 2.0 - w, w - p.y / ch * 2.0];
        let mut verts: Vec<Vertex> = Vec::with_capacity(quads.len() * 6 + 6);
        let mut binds = Vec::with_capacity(quads.len());
        // depth for the test: linear in the camera's distance (w × zoom), from NEAR to FAR
        let zoom = cam.zoom as f32;
        let zc = |w: f32| FAR / (FAR - NEAR) * (w - NEAR / zoom);
        // shadows: each 3D corner also where the light sees it (w = its distance from the light)
        let shadow = three::shadow_view(comp, t).filter(|_| draws.iter().any(|d| d.depth));
        let light_at = shadow.as_ref().map(|(lc, _)| lc.pos()).unwrap_or([0.0; 3]);
        let face_of = |p: [f64; 3], n: [f64; 3], both: bool| -> f32 {
            let to = [light_at[0] - p[0], light_at[1] - p[1], light_at[2] - p[2]];
            let len = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt().max(1e-9) * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-9);
            let d = ((n[0] * to[0] + n[1] * to[1] + n[2] * to[2]) / len) as f32;
            if both { d.abs() } else { d }
        };
        let lp_of = |p: [f64; 3]| -> [f32; 4] {
            let Some((lc, _)) = &shadow else { return [0.0; 4] };
            let c = lc.view_space(p);
            let k = lc.zoom as f32;
            let z = c[2] as f32;
            [c[0] as f32 * k, -(c[1] as f32) * k, SHADOW_FAR / (SHADOW_FAR - SHADOW_NEAR) * (z - SHADOW_NEAR), z]
        };
        for q in quads {
            let (lp, face) = if shadow.is_some() {
                let face = match q.normal {
                    Some(ns) => [0, 1, 2, 3].map(|i| face_of(q.wp[i], ns[i], false)),
                    None => {
                        let (a, b, c) = (q.wp[0], q.wp[1], q.wp[3]);
                        let (e, f) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                        let n = [e[1] * f[2] - e[2] * f[1], e[2] * f[0] - e[0] * f[2], e[0] * f[1] - e[1] * f[0]];
                        [0, 1, 2, 3].map(|i| face_of(q.wp[i], n, true))
                    }
                };
                (q.wp.map(lp_of), face)
            } else {
                ([[0.0; 4]; 4], [0.0; 4])
            };
            for i in [0, 1, 2, 0, 2, 3] {
                verts.push(Vertex { pos: to_clip(q.c[i], q.w[i]), uv: q.uv[i], color: q.color[i], mode: q.mode, w: q.w[i], z: zc(q.w[i]), light: q.light[i], steps: q.steps, lp: lp[i], face: face[i] });
            }
            binds.push(q.bind);
        }
        // last: a full-frame quad for putting a layer's effect buffer onto the frame
        let full = [[-1.0, 1.0], [1.0, 1.0], [1.0, -1.0], [-1.0, -1.0]];
        let fuv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        for i in [0, 1, 2, 0, 2, 3] {
            verts.push(Vertex { pos: full[i], uv: fuv[i], color: [1.0; 4], mode: 0.0, w: 1.0, z: 0.0, light: 0.0, steps: 0.0, lp: [0.0; 4], face: 0.0 });
        }
        // the comp camera's depth of field, after the last 3D layer drawn on the frame (not in free views)
        let dof = view.is_none().then(|| comp.layers.iter().find(|l| l.kind == LayerKind::Camera && l.visible && t >= l.start && t < l.end)).flatten().and_then(|l| {
            let th = l.three.as_ref()?;
            let blur = th.blur.value_at(t) as f32;
            let after = draws.iter().rposition(|d| d.depth && !d.hidden)?;
            let focus = th.focus.value_at(t) as f32;
            // Blur Level 100% blurs the far distance by 2.5% of the frame width
            let k = blur / 100.0 * 0.025 * target[0] as f32;
            (k >= 0.3).then_some(Dof { after, focus: if focus > 1.0 { focus } else { zoom }, k, maxr: (k * 2.0).min(64.0) })
        });
        Built { verts, binds, draws, exact: all_exact, dof, shadow: shadow.map(|s| s.1 as f32) }
    }

    /// A nested comp at its time `t` into its own texture (transparent background). False if a
    /// video frame in it wasn't exact.
    #[allow(clippy::too_many_arguments)]
    fn render_nested(&mut self, rs: &egui_wgpu::RenderState, inner: &Comp, comps: &[Comp], media: &[Media], t: f64, res: f32, video_cap: u32, depth: u32) -> bool {
        let res = res.min(1.0);
        self.comp_sizes.insert(inner.id, vec2(inner.width as f32, inner.height as f32));
        let size = [((inner.width as f32 * res).round() as u32).clamp(1, 8192), ((inner.height as f32 * res).round() as u32).clamp(1, 8192)];
        let built = self.build(rs, inner, comps, media, t, res, video_cap, depth, None);
        self.prepare(rs, &built, size);
        if self.precomps.get(&inner.id).is_none_or(|p| p.size != size) {
            let texture = Self::make_target(rs, size);
            let view = texture.create_view(&Default::default());
            let bind = rs.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("km_precomp"),
                layout: &self.layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) }],
            });
            self.precomps.insert(inner.id, Precomp { texture, view, bind, size });
        }
        let pc = self.precomps.get(&inner.id).expect("precomp target");
        let enc = self.encode(rs, &pc.texture, &pc.view, size, inner, &built, true);
        rs.queue.submit([enc.finish()]);
        built.exact
    }

    /// Letters of a text in lines (layer px, centered like the whole text), for the Text Animator:
    /// each letter's quad and texture, and which char of `text` it is. `tracking` adds spacing;
    /// `align` lines the lines up inside the block.
    #[allow(clippy::too_many_arguments)]
    fn line_glyphs(&mut self, rs: &egui_wgpu::RenderState, text: &str, size: f32, px_per_unit: f32, tracking: f32, align: km_core::project::TextAlign, font_path: Option<&PathBuf>) -> (Vec<([[f32; 2]; 4], Bind)>, Vec<usize>) {
        use ab_glyph::{Font, PxScale, ScaleFont};
        let font = self.font_for(font_path);
        let f = font.as_scaled(PxScale::from(size));
        let line_h = f.ascent() - f.descent() + f.line_gap();
        let px = (size * px_per_unit).clamp(4.0, 1024.0);
        let pad = 2.0 / px_per_unit.max(1e-3);
        let lines: Vec<&str> = text.split('\n').collect();
        let line_w = |l: &str| l.chars().map(|c| f.h_advance(f.glyph_id(c))).sum::<f32>() + tracking * l.chars().count().saturating_sub(1) as f32;
        let block_w = lines.iter().map(|l| line_w(l)).fold(1.0f32, f32::max) + 2.0 * pad;
        let block_h = line_h * lines.len() as f32 + 2.0 * pad;
        let mut out = Vec::new();
        let mut keep = Vec::new();
        let mut idx = 0;
        for (li, l) in lines.iter().enumerate() {
            let mut x = pad + (block_w - 2.0 * pad - line_w(l)) * align.share();
            for c in l.chars() {
                let adv = f.h_advance(f.glyph_id(c));
                if !c.is_whitespace() {
                    let s = c.to_string();
                    if let Some(g) = self.text_tex(rs, &s, px, font_path) {
                        let gs = g.size / px_per_unit.max(1e-3);
                        let (x0, y0) = (-block_w / 2.0 + x, -block_h / 2.0 + li as f32 * line_h);
                        out.push(([[x0, y0], [x0 + gs.x, y0], [x0 + gs.x, y0 + gs.y], [x0, y0 + gs.y]], Bind::Tex(TexKey::Text(s, px.round() as u32, font_path.cloned()))));
                        keep.push(idx);
                    }
                }
                x += adv + tracking;
                idx += 1;
            }
            idx += 1; // the line break
        }
        (out, keep)
    }

    /// Update this layer's mask texture for the frame. False when no mask cuts the layer.
    fn mask_texture(&mut self, rs: &egui_wgpu::RenderState, layer: &Layer, w: &km_core::rig::World, t: f64, res: f32, size: [u32; 2]) -> bool {
        if !layer.masks.iter().any(|m| m.cuts()) {
            self.masks.remove(&layer.id);
            return false;
        }
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            format!("{:?}{:?}{}", layer.masks, w, res).hash(&mut h);
            // keyframed feather/opacity/expansion change with time
            if layer.masks.iter().any(|m| !m.path_keys.is_empty() || [&m.feather, &m.opacity, &m.expansion].iter().any(|p| p.animated())) {
                t.to_bits().hash(&mut h);
            }
            size.hash(&mut h);
            h.finish()
        };
        if self.masks.get(&layer.id).is_some_and(|m| m.key == key) {
            return true;
        }
        let (bw, bh) = (size[0] as usize, size[1] as usize);
        let r = res as f64;
        let Some(cov) = km_core::path::mask_coverage(&layer.masks, t, bw, bh, w.scale * r, |p| {
            let (x, y) = w.to_world(p[0], p[1]);
            [x * r, y * r]
        }) else {
            return false;
        };
        let px: Vec<u8> = cov.iter().flat_map(|c| [255, 255, 255, (c.clamp(0.0, 1.0) * 255.0).round() as u8]).collect();
        if self.masks.get(&layer.id).is_none_or(|m| m.size != size) {
            let texture = rs.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("km_mask"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            self.masks.insert(layer.id, MaskTex { key: 0, size, texture, view });
        }
        let m = self.masks.get_mut(&layer.id).expect("mask texture");
        rs.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &m.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &px,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * size[0]), rows_per_image: Some(size[1]) },
            wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        );
        m.key = key;
        true
    }

    /// Letters of `text` along `mask`'s path, in layer pixels: the four corners of each letter's
    /// quad and its texture. `px_per_unit` turns layer pixels into target pixels (for rasterizing).
    #[allow(clippy::too_many_arguments)]
    fn path_glyphs(
        &mut self,
        rs: &egui_wgpu::RenderState,
        text: &str,
        size: f32,
        px_per_unit: f32,
        mask: &km_core::path::Mask,
        margin: f64,
        font_path: Option<&PathBuf>,
    ) -> Vec<([[f32; 2]; 4], Bind)> {
        use ab_glyph::{Font, PxScale, ScaleFont};
        let pts = mask.path.flatten();
        let font = self.font_for(font_path);
        let f = font.as_scaled(PxScale::from(size));
        let ascent = f.ascent();
        let px = (size * px_per_unit).clamp(4.0, 1024.0);
        let pad = 2.0 / px_per_unit.max(1e-3); // the 2 px border text_tex leaves around letters
        let mut out = Vec::new();
        let mut along = margin;
        for c in text.chars().filter(|c| *c != '\n') {
            let adv = f.h_advance(f.glyph_id(c)) as f64;
            let mid = along + adv / 2.0;
            along += adv;
            if c.is_whitespace() {
                continue;
            }
            let Some((p, angle)) = km_core::path::point_at(&pts, mid) else { continue };
            let s = c.to_string();
            let Some(g) = self.text_tex(rs, &s, px, font_path) else {
                continue;
            };
            let gs = g.size / px_per_unit.max(1e-3);
            // texture center relative to the letter's baseline point
            let (cx, cy) = (0.0f32, gs.y / 2.0 - (pad + ascent));
            let (sn, cs) = (angle as f32).sin_cos();
            let at = |x: f32, y: f32| {
                let (x, y) = (x + cx, y + cy);
                [p[0] as f32 + x * cs - y * sn, p[1] as f32 + x * sn + y * cs]
            };
            let (hx, hy) = (gs.x / 2.0, gs.y / 2.0);
            out.push((
                [at(-hx, -hy), at(hx, -hy), at(hx, hy), at(-hx, hy)],
                Bind::Tex(TexKey::Text(s, px.round() as u32, font_path.cloned())),
            ));
        }
        out
    }

    fn bind_of(&self, b: &Bind) -> &wgpu::BindGroup {
        match b {
            Bind::White => &self.white.bind,
            Bind::Tex(k) => self.textures.get(k).map(|g| &g.bind).unwrap_or(&self.white.bind),
            Bind::Video(k) => self.videos.get(k).map(|v| &v.bind).unwrap_or(&self.white.bind),
            Bind::Precomp(id) => self.precomps.get(id).map(|p| &p.bind).unwrap_or(&self.white.bind),
        }
    }

    /// Effect buffers for this target size (before `encode`, which only reads them).
    fn prepare(&mut self, rs: &egui_wgpu::RenderState, built: &Built, size: [u32; 2]) {
        if built.draws.iter().any(|d| d.offscreen) || built.dof.is_some() {
            self.fx.ensure_pool(rs, size, FORMAT, &self.layout, &self.sampler);
        }
        if !self.depths.contains_key(&size) {
            if self.depths.len() > 6 {
                self.depths.clear();
            }
            let t = rs.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("km_depth"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let v = t.create_view(&Default::default());
            self.depths.insert(size, (t, v));
        }
    }

    /// Record the frame: runs of plain layers go straight onto the frame; a layer with effects,
    /// motion blur, a mask, a track matte or a blend mode is drawn into a buffer, run through its
    /// effects (and matte), then laid onto the frame or blended with what's there.
    #[allow(clippy::too_many_arguments)]
    fn encode(&self, rs: &egui_wgpu::RenderState, texture: &wgpu::Texture, view: &wgpu::TextureView, size: [u32; 2], comp: &Comp, built: &Built, transparent: bool) -> wgpu::CommandEncoder {
        let bg = comp.background.map(srgb_to_linear);
        let bg_a = if transparent { 0.0 } else { 1.0 };
        let bg = bg.map(|c| c * bg_a);
        let mut enc = rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("km_frame") });
        let vbuf = rs.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("km_quads"), contents: bytemuck::cast_slice(&built.verts), usage: wgpu::BufferUsages::VERTEX });
        let full_quad = (built.verts.len() - 6) as u32;
        // runs of quads with the same texture go in one draw (a 3D shape is hundreds of triangles)
        let draw_quads = |pass: &mut wgpu::RenderPass, d: &Draw| {
            let mut q = d.first;
            while q < d.first + d.count {
                let mut e = q + 1;
                while e < d.first + d.count && built.binds[e] == built.binds[q] {
                    e += 1;
                }
                pass.set_bind_group(0, self.bind_of(&built.binds[q]), &[]);
                pass.draw((q * 6) as u32..(e * 6) as u32, 0..1);
                q = e;
            }
        };
        let depth_view = &self.depths.get(&size).expect("depth made in prepare").1;
        let target_pass = |enc: &mut wgpu::CommandEncoder, clear: bool| {
            let load = if clear { wgpu::LoadOp::Clear(wgpu::Color { r: bg[0] as f64, g: bg[1] as f64, b: bg[2] as f64, a: bg_a as f64 }) } else { wgpu::LoadOp::Load };
            enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("km_frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, depth_slice: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations { load: if clear { wgpu::LoadOp::Clear(1.0) } else { wgpu::LoadOp::Load }, store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                ..Default::default()
            })
            .forget_lifetime()
        };
        // one layer into the effect buffers: quads, mask, effects. Returns the buffer holding it.
        // one layer's quads (and mask) into buffer 0, before its effects
        let paint = |enc: &mut wgpu::CommandEncoder, d: &Draw| -> usize {
            let pool = self.fx.pool(size);
            {
                let mut pass = enc
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("km_layer_buffer"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &pool.views[0],
                            resolve_target: None,
                            depth_slice: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                        })],
                        ..Default::default()
                    })
                    .forget_lifetime();
                // motion blur samples add up (each carries 1/n of the weight)
                pass.set_pipeline(if d.additive { &self.additive } else { &self.pipeline });
                pass.set_vertex_buffer(0, vbuf.slice(..));
                draw_quads(&mut pass, d);
            }
            let mut cur = 0;
            if let Some(m) = d.mask.and_then(|id| self.masks.get(&id)) {
                cur = self.fx.apply_mask(rs, enc, pool, cur, &m.view);
            }
            cur
        };
        let run_fx = |enc: &mut wgpu::CommandEncoder, fxs: &[fxgpu::Fx], mut cur: usize| -> usize {
            let pool = self.fx.pool(size);
            for f in fxs {
                cur = match f {
                    fxgpu::Fx::Depth { video, .. } => match video.as_ref().and_then(|k| self.videos.get(k)) {
                        Some(v) => self.fx.apply_depth(rs, enc, pool, cur, f, &v.texture.create_view(&Default::default())),
                        None => cur,
                    },
                    _ => self.fx.apply(rs, enc, pool, cur, f),
                };
            }
            cur
        };
        // one layer into the effect buffers: quads, mask, effects. Returns the buffer holding it.
        let to_buffer = |enc: &mut wgpu::CommandEncoder, d: &Draw| -> usize {
            let cur = paint(enc, d);
            run_fx(enc, &d.fx, cur)
        };
        // shadows: the 3D layers' depth from the light first
        if built.shadow.is_some() {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("km_shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow.map.1,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.shadow.pipeline);
            pass.set_vertex_buffer(0, vbuf.slice(..));
            for d in built.draws.iter().filter(|d| d.depth && !d.hidden) {
                draw_quads(&mut pass, d);
            }
        }
        let sh: [f32; 8] = [built.shadow.is_some() as u8 as f32, built.shadow.unwrap_or(0.0), SHADOW_SIZE as f32, (SHADOW_FAR - SHADOW_NEAR) / SHADOW_FAR, SHADOW_NEAR, 0.0, 0.0, 0.0];
        let sh_buf = rs.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("km_shadow"), contents: bytemuck::cast_slice(&sh), usage: wgpu::BufferUsages::UNIFORM });
        let sh_bind = rs.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("km_shadow"),
            layout: &self.shadow.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(if built.shadow.is_some() { &self.shadow.map.1 } else { &self.shadow.none.1 }) },
                wgpu::BindGroupEntry { binding: 1, resource: sh_buf.as_entire_binding() },
            ],
        });
        let mut cleared = false;
        let mut i = 0;
        let mut dof = built.dof;
        loop {
            // plain layers in one pass (also clears the frame the first time); a run stops for depth of field
            let start = i;
            while i < built.draws.len() && !built.draws[i].offscreen && dof.is_none_or(|d| i != d.after + 1) {
                i += 1;
            }
            if i > start || !cleared {
                let mut pass = target_pass(&mut enc, !cleared);
                cleared = true;
                pass.set_vertex_buffer(0, vbuf.slice(..));
                pass.set_bind_group(1, &sh_bind, &[]);
                for d in &built.draws[start..i] {
                    if d.hidden {
                        continue;
                    }
                    pass.set_pipeline(if d.depth { &self.frame3d } else { &self.frame2d });
                    draw_quads(&mut pass, d);
                }
            }
            if let Some(f) = dof.filter(|d| i == d.after + 1) {
                dof = None;
                self.depth_of_field(rs, &mut enc, texture, view, size, f);
            }
            let Some(d) = built.draws.get(i) else { break };
            i += 1;
            if d.hidden {
                continue; // a track matte: drawn only into the layer it cuts
            }
            let pool = self.fx.pool(size);
            let mut cur;
            if d.adjust {
                // the layer's own shape is the area (parked in 4); the frame so far goes through
                // its effects, is cut to that area and laid back on top
                let area = paint(&mut enc, d);
                self.fx.store(rs, &mut enc, pool, area, 4);
                enc.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    wgpu::TexelCopyTextureInfo { texture: &pool._tex[0], mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                );
                cur = run_fx(&mut enc, &d.fx, 0);
                cur = self.fx.apply_matte(rs, &mut enc, pool, cur, 0);
            } else if let Some((mi, mode, _)) = d.matte {
                match built.draws.get(mi) {
                    // the matte first, parked in buffer 4, then this layer cut by it
                    Some(md) => {
                        let mc = to_buffer(&mut enc, md);
                        self.fx.store(rs, &mut enc, pool, mc, 4);
                        cur = to_buffer(&mut enc, d);
                        cur = self.fx.apply_matte(rs, &mut enc, pool, cur, mode);
                    }
                    // no matte at this time: an inverted matte shows everything, a plain one nothing
                    None if mode == 1 || mode == 3 => cur = to_buffer(&mut enc, d),
                    None => continue,
                }
            } else {
                cur = to_buffer(&mut enc, d);
            }
            if d.blend != 0 {
                // blend modes need what's under the layer: copy the frame aside, mix into the frame
                enc.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    wgpu::TexelCopyTextureInfo { texture: &pool._tex[5], mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                );
                self.fx.blend_onto(rs, &mut enc, pool, cur, view, d.blend as f32);
                continue;
            }
            let mut pass = target_pass(&mut enc, false);
            pass.set_pipeline(&self.frame2d);
            pass.set_vertex_buffer(0, vbuf.slice(..));
            pass.set_bind_group(0, &pool.quad_binds[cur], &[]);
            pass.draw(full_quad..full_quad + 6, 0..1);
        }
        enc
    }

    /// Blur the frame by depth: copy it aside, then gather it back through the depth buffer.
    #[allow(clippy::too_many_arguments)]
    fn depth_of_field(&self, rs: &egui_wgpu::RenderState, enc: &mut wgpu::CommandEncoder, texture: &wgpu::Texture, view: &wgpu::TextureView, size: [u32; 2], f: Dof) {
        let pool = self.fx.pool(size);
        enc.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyTextureInfo { texture: &pool._tex[5], mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        );
        let params: [f32; 4] = [f.focus, f.k, f.maxr, (FAR - NEAR) / FAR];
        // dist = NEAR / (1 - depth·za); NEAR is 1 so the shader leaves it out
        let ubuf = rs.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("km_dof"), contents: bytemuck::cast_slice(&params), usage: wgpu::BufferUsages::UNIFORM });
        let depth_only = depth_view_of(&self.depths.get(&size).expect("depth made in prepare").0);
        let bind = rs.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("km_dof"),
            layout: &self.dof.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&pool.views[5]) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&depth_only) },
                wgpu::BindGroupEntry { binding: 2, resource: ubuf.as_entire_binding() },
            ],
        });
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("km_dof"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, depth_slice: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            ..Default::default()
        });
        pass.set_pipeline(&self.dof.pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Drop decoders for files no longer on screen (keeps FFmpeg processes to what's visible).
    pub fn trim_videos(&mut self, keep: &[PathBuf]) {
        self.videos.retain(|(p, ..), _| keep.contains(p) || p.starts_with(km_core::file::data_dir()));
    }
}

/// The depth buffer as a texture to read (its depth aspect).
fn depth_view_of(t: &wgpu::Texture) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor { aspect: wgpu::TextureAspect::DepthOnly, ..Default::default() })
}

fn dummy_bind(device: &wgpu::Device) -> wgpu::BindGroup {
    // replaced by the real 1×1 white texture right after construction
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[] });
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &layout, entries: &[] })
}

/// Layer size in comp pixels for hit testing and selection boxes (matches what the GPU draws).
pub fn layer_box(layer: &Layer, renderer: Option<&Renderer>, media: &[Media]) -> Vec2 {
    match &layer.kind {
        LayerKind::Comp { comp } => renderer.and_then(|r| r.comp_sizes.get(comp)).copied().unwrap_or(vec2(1080.0, 1920.0)),
        LayerKind::Camera | LayerKind::Light { .. } => vec2(0.0, 0.0),
        LayerKind::Shape { size, .. } => vec2(size[0] as f32, size[1] as f32),
        LayerKind::Model { size, .. } => vec2(*size as f32, *size as f32),
        // centered box that holds the shapes (at the start; shortcut: animated shapes keep that box)
        LayerKind::Particles(_) => vec2(80.0, 80.0),
        LayerKind::Vector(v) => km_core::shape::bounds(v, 0.0).map(|(lo, hi)| vec2((lo[0].abs().max(hi[0].abs()) * 2.0) as f32, (lo[1].abs().max(hi[1].abs()) * 2.0) as f32)).unwrap_or(vec2(100.0, 100.0)),
        LayerKind::Solid { width, height, .. } => vec2(*width as f32, *height as f32),
        LayerKind::Text { text, size, .. } => {
            use ab_glyph::{Font, PxScale, ScaleFont};
            let Some(r) = renderer else {
                return vec2(size * text.len() as f32 * 0.6, *size);
            };
            // fonts load while drawing; until then (and for unreadable files) the app font
            let face = layer
                .font
                .as_ref()
                .and_then(|p| r.fonts.get(p).cloned().flatten())
                .unwrap_or_else(|| r.font.clone());
            let f = face.as_scaled(PxScale::from(*size));
            let lines: Vec<&str> = text.split('\n').collect();
            let track = layer.tracking as f32;
            let w = lines.iter().map(|l| l.chars().map(|c| f.h_advance(f.glyph_id(c))).sum::<f32>() + track * l.chars().count().saturating_sub(1) as f32).fold(1.0f32, f32::max);
            vec2(w + 4.0, (f.ascent() - f.descent() + f.line_gap()) * lines.len() as f32 + 4.0)
        }
        LayerKind::Null => vec2(100.0, 100.0),
        LayerKind::Group => vec2(0.0, 0.0),
        LayerKind::Media { .. } if layer.audio_only => vec2(0.0, 0.0),
        LayerKind::Media { media: mid } => {
            let m = media.iter().find(|m| m.id == *mid);
            if m.is_some_and(|m| m.kind == MediaKind::Audio) {
                return vec2(0.0, 0.0);
            }
            m.and_then(|m| m.info)
                .map(|i| vec2(i.width as f32, i.height as f32))
                .or_else(|| m.and_then(|m| renderer.and_then(|r| r.textures.get(&TexKey::Image(m.path.clone())))).map(|g| g.size))
                .unwrap_or(vec2(600.0, 340.0))
        }
    }
}
