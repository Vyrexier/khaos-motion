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
struct VOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) color: vec4<f32>, @location(2) @interpolate(flat) mode: f32 };
@vertex fn vs(@location(0) p: vec2<f32>, @location(1) uv: vec2<f32>, @location(2) c: vec4<f32>, @location(3) m: f32) -> VOut {
    var o: VOut; o.pos = vec4<f32>(p, 0.0, 1.0); o.uv = uv; o.color = c; o.mode = m; return o;
}
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
// mode (Shake edges): 0 plain, 1 transparent outside the picture, 2 tile, 3 mirror
@fragment fn fs(i: VOut) -> @location(0) vec4<f32> {
    var uv = i.uv;
    var keep = 1.0;
    if (i.mode > 2.5) {
        uv = 1.0 - abs(fract(uv * 0.5) * 2.0 - 1.0);
    } else if (i.mode > 1.5) {
        uv = fract(uv);
    } else if (i.mode > 0.5) {
        keep = select(0.0, 1.0, all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0)));
    }
    return textureSample(tex, smp, uv) * i.color * keep;
}
"#;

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
}

/// A frame ready to encode: vertices (6 per quad, then one full-frame quad), each quad's
/// texture, the layers, and whether every video frame was exact.
struct Built {
    verts: Vec<Vertex>,
    binds: Vec<Bind>,
    draws: Vec<Draw>,
    exact: bool,
}

struct GpuTex {
    bind: wgpu::BindGroup,
    /// size in the units the quad should use (comp px for text, image px for images)
    size: Vec2,
}

#[derive(Hash, PartialEq, Eq, Clone)]
enum TexKey {
    Text(String, u32),
    Image(PathBuf),
}

struct Target {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    id: egui::TextureId,
    size: [u32; 2],
}

type Decoded = (PathBuf, Result<image::RgbaImage, String>);

/// A rendered frame being copied back from the GPU into the RAM cache.
struct Readback {
    frame: i64,
    size: [u32; 2],
    buffer: wgpu::Buffer,
    ready: Arc<std::sync::atomic::AtomicBool>,
}

/// RAM preview cache (AE's green bar, Vault 53): rendered frames of the current comp state,
/// by frame index and viewer size, as GPU rows padded to 256 bytes. Cleared on any edit.
#[derive(Default)]
struct FrameCache {
    frames: HashMap<(i64, [u32; 2]), Vec<u8>>,
    bytes: u64,
    budget: u64,
    pending: Vec<Readback>,
}

impl FrameCache {
    fn clear(&mut self) {
        self.frames.clear();
        self.pending.clear();
        self.bytes = 0;
    }

    fn pending_bytes(&self) -> u64 {
        self.pending.iter().map(|r| r.buffer.size()).sum()
    }
}

/// GPU copies need rows padded to 256 bytes.
fn padded_row(width: u32) -> u32 {
    (4 * width).div_ceil(256) * 256
}
/// file, decode size, slot (0, or 1 for the next frame when frame blending)
type VideoKey = (PathBuf, [u32; 2], u8);
/// corners in comp pixels, their uvs, premultiplied color, Shake edge mode, texture
type Quad = ([Pos2; 4], [[f32; 2]; 4], [f32; 4], f32, Bind);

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

#[derive(Clone)]
enum Bind {
    White,
    Tex(TexKey),
    Video(VideoKey),
}

pub struct Renderer {
    pipeline: wgpu::RenderPipeline,
    /// same quads, added up (motion blur samples into a layer buffer)
    additive: wgpu::RenderPipeline,
    fx: fxgpu::FxGpu,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white: GpuTex,
    target: Option<Target>,
    textures: HashMap<TexKey, GpuTex>,
    font: ab_glyph::FontArc,
    jobs: Sender<PathBuf>,
    done: Receiver<Decoded>,
    waiting: std::collections::HashSet<PathBuf>,
    failed: HashMap<PathBuf, String>,
    videos: HashMap<VideoKey, VideoLayer>,
    export_target: Option<(wgpu::Texture, [u32; 2])>,
    /// what the viewer texture last showed: comp, time, size, cached texture count
    last: Option<(Comp, f64, [u32; 2], usize)>,
    cache: FrameCache,
    masks: HashMap<uuid::Uuid, MaskTex>,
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
        let attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32];
        let quad_pipeline = |blend: wgpu::BlendState| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("km_composite"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let pipeline = quad_pipeline(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let additive = quad_pipeline(wgpu::BlendState { color: add, alpha: add });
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
            fx: fxgpu::FxGpu::new(device, FORMAT),
            layout,
            sampler,
            white: GpuTex { bind: dummy_bind(device), size: vec2(1.0, 1.0) },
            target: None,
            textures: HashMap::new(),
            font: ab_glyph::FontArc::try_from_slice(display_font).expect("display font"),
            jobs,
            done,
            waiting: Default::default(),
            failed: HashMap::new(),
            videos: HashMap::new(),
            export_target: None,
            last: None,
            cache: FrameCache::default(),
            masks: HashMap::new(),
            last_exact: false,
            draft: false,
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
    fn text_tex(&mut self, rs: &egui_wgpu::RenderState, text: &str, px: f32) -> Option<&GpuTex> {
        use ab_glyph::{Font, PxScale, ScaleFont, point};
        let raster_px = px.clamp(4.0, 1024.0).round() as u32;
        let key = TexKey::Text(text.to_owned(), raster_px);
        if !self.textures.contains_key(&key) {
            if self.textures.len() > 512 {
                self.textures.retain(|k, _| matches!(k, TexKey::Image(_))); // shortcut: crude eviction, replace with the RAM/VRAM budget cache (Vault 53)
            }
            let font = self.font.as_scaled(PxScale::from(raster_px as f32));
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
                    if let Some(o) = self.font.outline_glyph(glyph) {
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
        let mut any = false;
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
    pub fn render(&mut self, rs: &egui_wgpu::RenderState, comp: &Comp, media: &[Media], t: f64, res: f32, interactive: bool) -> (egui::TextureId, [u32; 2]) {
        let arrived = self.collect_decoded(rs);
        self.collect_readbacks(rs);
        let frame = (t * comp.fps).round() as i64;
        let t = frame as f64 / comp.fps;
        let changed = self.last.as_ref().is_none_or(|(c, ..)| c != comp);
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
        if !comp_same || arrived {
            self.cache.clear(); // any edit (or a picture finishing loading) changes every cached frame
        }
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
        if let Some(px) = self.cache.frames.get(&(frame, size)) {
            let tg = self.target.as_ref().expect("target");
            rs.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tg.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                px,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded_row(size[0])), rows_per_image: Some(size[1]) },
                wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            );
            remember(self);
            return out;
        }
        // Decode size follows the comp, never the preview resolution: a new size means a new FFmpeg
        // process (~0.4 s to start), and Auto changing levels mid-playback made playback stutter.
        // shortcut: a fixed 1280 px cap for video in the preview, raise it with the RAM/VRAM budget (Vault 53)
        let video_cap = comp.width.max(comp.height).clamp(256, 1280);
        let built = self.build(rs, comp, media, t, res, video_cap);
        remember(self);
        self.last_exact = built.exact;
        let exact = built.exact;
        self.prepare(rs, &built, size);
        let tg = self.target.as_ref().expect("target");
        let mut enc = self.encode(rs, &tg.view, size, comp, &built, false);
        // only a finished picture goes in the cache: no image still loading, every video frame exact
        let bytes = padded_row(size[0]) as u64 * size[1] as u64;
        let cache_it = exact && !self.draft && self.waiting.is_empty() && self.cache.bytes + self.cache.pending_bytes() + bytes <= self.cache.budget;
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
            self.cache.pending.push(Readback { frame, size, buffer, ready });
        }
        out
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
            self.cache.bytes += px.len() as u64;
            if let Some(old) = self.cache.frames.insert((rb.frame, rb.size), px) {
                self.cache.bytes -= old.len() as u64;
            }
        }
    }

    /// RAM the frame cache may fill (Settings > Performance).
    pub fn set_cache_budget(&mut self, bytes: u64) {
        self.cache.budget = bytes;
    }

    /// Frames cached at the viewer's current size, for the timeline's green bar.
    pub fn cached_frames(&self) -> Vec<i64> {
        let Some(size) = self.target.as_ref().map(|t| t.size) else { return Vec::new() };
        let mut f: Vec<i64> = self.cache.frames.keys().filter(|(_, s)| *s == size).map(|(f, _)| *f).collect();
        f.sort_unstable();
        f
    }

    /// Full-resolution frame for export, read back as tightly packed RGBA (sRGB) rows.
    /// `transparent`: no background (for formats with alpha).
    pub fn render_to_cpu(&mut self, rs: &egui_wgpu::RenderState, comp: &Comp, media: &[Media], t: f64, transparent: bool) -> Vec<u8> {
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
        let built = self.build(rs, comp, media, t, 1.0, u32::MAX);
        self.prepare(rs, &built, size);
        let (texture, _) = self.export_target.as_ref().expect("export target");
        let view = texture.create_view(&Default::default());
        let mut enc = self.encode(rs, &view, size, comp, &built, transparent);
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
    /// effects. A layer with Motion Blur gets one quad per shutter sample.
    #[allow(clippy::too_many_arguments)]
    fn build(&mut self, rs: &egui_wgpu::RenderState, comp: &Comp, media: &[Media], t: f64, res: f32, video_cap: u32) -> Built {
        use km_core::fx;
        let mut quads: Vec<Quad> = Vec::new();
        let mut draws: Vec<Draw> = Vec::new();
        let mut all_exact = true;
        let target = [((comp.width as f32 * res).round() as u32).clamp(1, 8192), ((comp.height as f32 * res).round() as u32).clamp(1, 8192)];
        for layer in comp.layers.iter().rev() {
            if t < layer.start || t >= layer.end || layer.audio_only || matches!(layer.kind, LayerKind::Null | LayerKind::Group) {
                continue;
            }
            // world placement walks the parent chain (Null/Group parents, AE "Parent & Link")
            let Some(w) = km_core::rig::world(comp, layer.id, t) else { continue };
            if !w.visible {
                continue;
            }
            let lt = layer.local_time(t);
            let scale = w.scale as f32;
            // what the layer shows: its size in layer pixels, a tint, and one or more textures with
            // weights (two neighbouring video frames when frame blending)
            let mut parts: Vec<(Bind, f32)> = Vec::new();
            let (size, tint) = match &layer.kind {
                LayerKind::Null | LayerKind::Group => continue,
                LayerKind::Solid { color, width, height } => {
                    parts.push((Bind::White, 1.0));
                    (vec2(*width as f32, *height as f32), *color)
                }
                LayerKind::Text { text, size, color } => {
                    if let Some(tp) = &layer.text_path
                        && let Some(mask) = layer.masks.get(tp.mask)
                    {
                        // text on a path: one quad per letter, placed and turned along the path
                        let glyphs = self.path_glyphs(rs, text, *size, scale * res, mask, tp.margin.value_at(lt));
                        let times = fx::sample_times(&layer.effects, t, comp.fps);
                        let weight = 1.0 / times.len() as f32;
                        let first = quads.len();
                        for &ts in &times {
                            let Some(w) = (if times.len() == 1 { Some(w) } else { km_core::rig::world(comp, layer.id, ts) }) else { continue };
                            let o = w.opacity as f32 * weight;
                            let col = [srgb_to_linear(color[0]) * o, srgb_to_linear(color[1]) * o, srgb_to_linear(color[2]) * o, o];
                            for (local, bind) in &glyphs {
                                let c = local.map(|p| {
                                    let (x, y) = w.to_world(p[0] as f64, p[1] as f64);
                                    pos2(x as f32, y as f32)
                                });
                                quads.push((c, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], col, 0.0, bind.clone()));
                            }
                        }
                        let effects: Vec<fxgpu::Fx> = layer.effects.iter().filter(|e| e.enabled && e.kind.is_pixel()).filter_map(|e| fxgpu::Fx::from_effect(e, lt, res)).collect();
                        let count = quads.len() - first;
                        draws.push(Draw { first, count, additive: times.len() > 1, offscreen: times.len() > 1 || !effects.is_empty(), fx: effects, mask: None });
                        continue;
                    }
                    let px = size * scale * res;
                    match self.text_tex(rs, text, px) {
                        Some(g) => {
                            let sz = g.size / (scale * res).max(1e-3);
                            parts.push((Bind::Tex(TexKey::Text(text.clone(), px.clamp(4.0, 1024.0).round() as u32)), 1.0));
                            (sz, *color)
                        }
                        None => continue,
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
                        if let km_core::project::FrameBlend::Flow { factor } = layer.frame_blend
                            && let Some(proxy) = crate::flow::ready(&m.path, factor)
                            && let Some(i) = &mut src.info
                        {
                            src.path = proxy;
                            i.fps *= factor as f64;
                        }
                        let fps = src.info.map(|i| i.fps).unwrap_or(30.0).max(1.0);
                        let st = layer.source_time(lt);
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
                        let full = vec2(info.width as f32, info.height as f32);
                        (full, if parts.iter().any(|p| matches!(p.0, Bind::White)) { [40, 40, 44] } else { [255, 255, 255] })
                    }
                    _ => {
                        parts.push((Bind::White, 1.0));
                        (vec2(600.0, 340.0), [40, 40, 44])
                    }
                },
            };
            // one quad per shutter sample (a single one without motion blur), equal weights
            let times = fx::sample_times(&layer.effects, t, comp.fps);
            let blur_drop = layer.effects.iter().any(|e| e.enabled && e.kind == fx::EffectKind::FrameLock && e.value(1, t) > 0.0);
            let weight = 1.0 / times.len() as f32;
            let first = quads.len();
            for &ts in &times {
                let w = if times.len() == 1 {
                    Some(w)
                } else if blur_drop {
                    km_core::rig::world_unlocked(comp, layer.id, ts)
                } else {
                    km_core::rig::world(comp, layer.id, ts)
                };
                let Some(w) = w else { continue };
                let h = vec2(size.x / 2.0, size.y / 2.0 * layer.transform.stretch(ts) as f32);
                let corners = [vec2(-h.x, -h.y), vec2(h.x, -h.y), vec2(h.x, h.y), vec2(-h.x, h.y)].map(|v| {
                    let (x, y) = w.to_world(v.x as f64, v.y as f64);
                    pos2(x as f32, y as f32)
                });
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
                for (bind, pw) in &parts {
                    let o = w.opacity as f32 * weight * pw;
                    let color = [srgb_to_linear(tint[0]) * o, srgb_to_linear(tint[1]) * o, srgb_to_linear(tint[2]) * o, o];
                    quads.push((corners, uvs, color, mode, bind.clone()));
                }
            }
            let effects: Vec<fxgpu::Fx> = layer.effects.iter().filter(|e| e.enabled && e.kind.is_pixel()).filter_map(|e| fxgpu::Fx::from_effect(e, lt, res)).collect();
            let mask = self.mask_texture(rs, layer, &w, lt, res, target).then_some(layer.id);
            let count = quads.len() - first;
            let additive = times.len() > 1 || parts.len() > 1;
            draws.push(Draw { first, count, additive, offscreen: additive || !effects.is_empty() || mask.is_some(), fx: effects, mask });
        }
        let (cw, ch) = (comp.width as f32, comp.height as f32);
        let to_clip = |p: Pos2| [p.x / cw * 2.0 - 1.0, 1.0 - p.y / ch * 2.0];
        let mut verts: Vec<Vertex> = Vec::with_capacity(quads.len() * 6 + 6);
        let mut binds = Vec::with_capacity(quads.len());
        for (c, uv, color, mode, bind) in quads {
            for i in [0, 1, 2, 0, 2, 3] {
                verts.push(Vertex { pos: to_clip(c[i]), uv: uv[i], color, mode });
            }
            binds.push(bind);
        }
        // last: a full-frame quad for putting a layer's effect buffer onto the frame
        let full = [[-1.0, 1.0], [1.0, 1.0], [1.0, -1.0], [-1.0, -1.0]];
        let fuv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        for i in [0, 1, 2, 0, 2, 3] {
            verts.push(Vertex { pos: full[i], uv: fuv[i], color: [1.0; 4], mode: 0.0 });
        }
        Built { verts, binds, draws, exact: all_exact }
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
            if layer.masks.iter().any(|m| [&m.feather, &m.opacity, &m.expansion].iter().any(|p| !p.keys.is_empty())) {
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
    fn path_glyphs(&mut self, rs: &egui_wgpu::RenderState, text: &str, size: f32, px_per_unit: f32, mask: &km_core::path::Mask, margin: f64) -> Vec<([[f32; 2]; 4], Bind)> {
        use ab_glyph::{Font, PxScale, ScaleFont};
        let pts = mask.path.flatten();
        let font = self.font.clone();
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
            let Some(g) = self.text_tex(rs, &s, px) else { continue };
            let gs = g.size / px_per_unit.max(1e-3);
            // texture center relative to the letter's baseline point
            let (cx, cy) = (0.0f32, gs.y / 2.0 - (pad + ascent));
            let (sn, cs) = (angle as f32).sin_cos();
            let at = |x: f32, y: f32| {
                let (x, y) = (x + cx, y + cy);
                [p[0] as f32 + x * cs - y * sn, p[1] as f32 + x * sn + y * cs]
            };
            let (hx, hy) = (gs.x / 2.0, gs.y / 2.0);
            out.push(([at(-hx, -hy), at(hx, -hy), at(hx, hy), at(-hx, hy)], Bind::Tex(TexKey::Text(s, px.round() as u32))));
        }
        out
    }

    fn bind_of(&self, b: &Bind) -> &wgpu::BindGroup {
        match b {
            Bind::White => &self.white.bind,
            Bind::Tex(k) => self.textures.get(k).map(|g| &g.bind).unwrap_or(&self.white.bind),
            Bind::Video(k) => self.videos.get(k).map(|v| &v.bind).unwrap_or(&self.white.bind),
        }
    }

    /// Effect buffers for this target size (before `encode`, which only reads them).
    fn prepare(&mut self, rs: &egui_wgpu::RenderState, built: &Built, size: [u32; 2]) {
        if built.draws.iter().any(|d| d.offscreen) {
            self.fx.ensure_pool(rs, size, FORMAT, &self.layout, &self.sampler);
        }
    }

    /// Record the frame: runs of plain layers go straight onto the frame; a layer with effects or
    /// motion blur is drawn into a buffer, run through its effects, then laid onto the frame.
    fn encode(&self, rs: &egui_wgpu::RenderState, view: &wgpu::TextureView, size: [u32; 2], comp: &Comp, built: &Built, transparent: bool) -> wgpu::CommandEncoder {
        let bg = comp.background.map(srgb_to_linear);
        let bg_a = if transparent { 0.0 } else { 1.0 };
        let bg = bg.map(|c| c * bg_a);
        let mut enc = rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("km_frame") });
        let vbuf = rs.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("km_quads"), contents: bytemuck::cast_slice(&built.verts), usage: wgpu::BufferUsages::VERTEX });
        let full_quad = (built.verts.len() - 6) as u32;
        let draw_quads = |pass: &mut wgpu::RenderPass, d: &Draw| {
            for q in d.first..d.first + d.count {
                pass.set_bind_group(0, self.bind_of(&built.binds[q]), &[]);
                let first = (q * 6) as u32;
                pass.draw(first..first + 6, 0..1);
            }
        };
        let target_pass = |enc: &mut wgpu::CommandEncoder, clear: bool| {
            let load = if clear { wgpu::LoadOp::Clear(wgpu::Color { r: bg[0] as f64, g: bg[1] as f64, b: bg[2] as f64, a: bg_a as f64 }) } else { wgpu::LoadOp::Load };
            enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("km_frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, depth_slice: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } })],
                ..Default::default()
            })
            .forget_lifetime()
        };
        let mut cleared = false;
        let mut i = 0;
        loop {
            // plain layers in one pass (also clears the frame the first time)
            let start = i;
            while i < built.draws.len() && !built.draws[i].offscreen {
                i += 1;
            }
            if i > start || !cleared {
                let mut pass = target_pass(&mut enc, !cleared);
                cleared = true;
                pass.set_pipeline(&self.pipeline);
                pass.set_vertex_buffer(0, vbuf.slice(..));
                for d in &built.draws[start..i] {
                    draw_quads(&mut pass, d);
                }
            }
            let Some(d) = built.draws.get(i) else { break };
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
                cur = self.fx.apply_mask(rs, &mut enc, pool, cur, &m.view);
            }
            for f in &d.fx {
                cur = self.fx.apply(rs, &mut enc, pool, cur, f);
            }
            let mut pass = target_pass(&mut enc, false);
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, vbuf.slice(..));
            pass.set_bind_group(0, &pool.quad_binds[cur], &[]);
            pass.draw(full_quad..full_quad + 6, 0..1);
            drop(pass);
            i += 1;
        }
        enc
    }

    /// Drop decoders for files no longer on screen (keeps FFmpeg processes to what's visible).
    pub fn trim_videos(&mut self, keep: &[PathBuf]) {
        self.videos.retain(|(p, ..), _| keep.contains(p) || p.starts_with(km_core::file::data_dir()));
    }
}

fn dummy_bind(device: &wgpu::Device) -> wgpu::BindGroup {
    // replaced by the real 1×1 white texture right after construction
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[] });
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &layout, entries: &[] })
}

/// Layer size in comp pixels for hit testing and selection boxes (matches what the GPU draws).
pub fn layer_box(layer: &Layer, renderer: Option<&Renderer>, media: &[Media]) -> Vec2 {
    match &layer.kind {
        LayerKind::Solid { width, height, .. } => vec2(*width as f32, *height as f32),
        LayerKind::Text { text, size, .. } => {
            use ab_glyph::{Font, PxScale, ScaleFont};
            let Some(r) = renderer else { return vec2(size * text.len() as f32 * 0.6, *size) };
            let f = r.font.as_scaled(PxScale::from(*size));
            let lines: Vec<&str> = text.split('\n').collect();
            let w = lines.iter().map(|l| l.chars().map(|c| f.h_advance(f.glyph_id(c))).sum::<f32>()).fold(1.0f32, f32::max);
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
