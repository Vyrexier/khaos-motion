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
use std::sync::{Arc, Mutex};
use wgpu::util::DeviceExt;

const SHADER: &str = r#"
struct VOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) color: vec4<f32> };
@vertex fn vs(@location(0) p: vec2<f32>, @location(1) uv: vec2<f32>, @location(2) c: vec4<f32>) -> VOut {
    var o: VOut; o.pos = vec4<f32>(p, 0.0, 1.0); o.uv = uv; o.color = c; return o;
}
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
@fragment fn fs(i: VOut) -> @location(0) vec4<f32> { return textureSample(tex, smp, i.uv) * i.color; }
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
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    id: egui::TextureId,
    size: [u32; 2],
}

type Decoded = (PathBuf, Result<image::RgbaImage, String>);
type VideoKey = (PathBuf, [u32; 2]);

struct VideoLayer {
    stream: crate::media::VideoStream,
    texture: wgpu::Texture,
    bind: wgpu::BindGroup,
    /// time of the frame currently in `texture`
    shown: Option<f64>,
}

enum Bind {
    White,
    Tex(TexKey),
    Video(VideoKey),
}

pub struct Renderer {
    pipeline: wgpu::RenderPipeline,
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
    last_key: u64,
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
        let attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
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
            last_key: 0,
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
    /// `wait` blocks briefly for the exact frame (scrubbing, export). Returns (bind group key, changed).
    fn video_frame(&mut self, rs: &egui_wgpu::RenderState, media: &Media, local_t: f64, size: [u32; 2], wait: bool) -> (Option<VideoKey>, bool) {
        let Some(info) = media.info else { return (None, false) };
        let key: VideoKey = (media.path.clone(), size);
        let local_t = local_t.clamp(0.0, (info.duration - 1.0 / info.fps.max(1.0)).max(0.0));
        let fps = if info.fps > 0.0 { info.fps } else { 30.0 };
        let mut reopened = false;
        let ok = match self.videos.get_mut(&key) {
            Some(v) => {
                let first = v.stream.current.is_none();
                v.stream.seek_forward(local_t, wait || first).is_some()
            }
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
                    v.stream.seek_forward(local_t, true);
                    self.videos.insert(key.clone(), v);
                    reopened = true;
                }
                Err(e) => {
                    self.failed.insert(media.path.clone(), e);
                    return (None, false);
                }
            }
        }
        let v = self.videos.get_mut(&key).expect("video stream");
        let mut changed = reopened;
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
            changed = true;
        }
        (v.shown.map(|_| key), changed)
    }

    fn make_target(rs: &egui_wgpu::RenderState, size: [u32; 2], readback: bool) -> wgpu::Texture {
        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        if readback {
            usage |= wgpu::TextureUsages::COPY_SRC;
        }
        rs.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("km_frame_target"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage,
            view_formats: &[],
        })
    }

    /// Render `comp` at time `t` into the viewer texture at `res` (0..1 of comp size).
    /// Skips the GPU work when nothing that affects the picture changed.
    pub fn render(&mut self, rs: &egui_wgpu::RenderState, comp: &Comp, media: &[Media], t: f64, res: f32, playing: bool) -> (egui::TextureId, [u32; 2]) {
        let arrived = self.collect_decoded(rs);
        let size = [((comp.width as f32 * res).round() as u32).clamp(1, 8192), ((comp.height as f32 * res).round() as u32).clamp(1, 8192)];
        let need_target = self.target.as_ref().is_none_or(|tg| tg.size != size);
        if need_target {
            let texture = Self::make_target(rs, size, false);
            let view = texture.create_view(&Default::default());
            let mut egui_r = rs.renderer.write();
            let id = match &self.target {
                Some(old) => {
                    egui_r.update_egui_texture_from_wgpu_texture(&rs.device, &view, wgpu::FilterMode::Linear, old.id);
                    old.id
                }
                None => egui_r.register_native_texture(&rs.device, &view, wgpu::FilterMode::Linear),
            };
            self.target = Some(Target { _texture: texture, view, id, size });
        }
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            serde_json_key(comp).hash(&mut h);
            t.to_bits().hash(&mut h);
            size.hash(&mut h);
            self.textures.len().hash(&mut h);
            h.finish()
        };
        let out = self.target.as_ref().map(|tg| (tg.id, tg.size)).expect("target");
        let has_video = comp.layers.iter().any(|l| matches!(l.kind, LayerKind::Media { media: m } if media.iter().any(|x| x.id == m && x.kind == MediaKind::Video)));
        if key == self.last_key && !need_target && !arrived && !has_video {
            return out;
        }
        // shortcut: a fixed 1280 px cap for video in the preview, raise it with the RAM/VRAM budget (Vault 53)
        let video_cap = ((comp.width.max(comp.height) as f32 * res) as u32).clamp(256, 1280);
        let (verts, binds, video_changed) = self.build(rs, comp, media, t, res, video_cap, !playing);
        if key == self.last_key && !need_target && !arrived && !video_changed {
            return out;
        }
        self.last_key = key;
        let view = &self.target.as_ref().expect("target").view;
        let enc = self.encode(rs, view, comp, &verts, &binds);
        rs.queue.submit([enc.finish()]);
        out
    }

    /// Full-resolution frame for export, read back as tightly packed RGBA (sRGB) rows.
    pub fn render_to_cpu(&mut self, rs: &egui_wgpu::RenderState, comp: &Comp, media: &[Media], t: f64) -> Vec<u8> {
        self.collect_decoded(rs);
        // pictures still decoding must be ready before the frame is written
        while !self.waiting.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.collect_decoded(rs);
        }
        let size = [comp.width, comp.height];
        if self.export_target.as_ref().is_none_or(|(_, s)| *s != size) {
            self.export_target = Some((Self::make_target(rs, size, true), size));
        }
        let (verts, binds, _) = self.build(rs, comp, media, t, 1.0, u32::MAX, true);
        let (texture, _) = self.export_target.as_ref().expect("export target");
        let view = texture.create_view(&Default::default());
        let mut enc = self.encode(rs, &view, comp, &verts, &binds);
        let row = 4 * size[0];
        let padded = row.div_ceil(256) * 256; // copies need 256-byte aligned rows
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

    /// Quads for every visible layer, bottom first. Returns vertices, the texture of each quad,
    /// and whether a video layer got a new frame.
    #[allow(clippy::too_many_arguments)]
    fn build(&mut self, rs: &egui_wgpu::RenderState, comp: &Comp, media: &[Media], t: f64, res: f32, video_cap: u32, wait: bool) -> (Vec<Vertex>, Vec<Bind>, bool) {
        let mut quads: Vec<([Pos2; 4], [f32; 4], Bind)> = Vec::new();
        let mut video_changed = false;
        for layer in comp.layers.iter().rev() {
            if t < layer.start || t >= layer.end || layer.audio_only || matches!(layer.kind, LayerKind::Null | LayerKind::Group) {
                continue;
            }
            // world placement walks the parent chain (Null/Group parents, AE "Parent & Link")
            let Some(w) = km_core::rig::world(comp, layer.id, t) else { continue };
            if !w.visible {
                continue;
            }
            let scale = w.scale as f32;
            let opacity = w.opacity as f32;
            let center = pos2(w.x as f32, w.y as f32);
            let angle = w.rot as f32;
            let (size, tint, bind) = match &layer.kind {
                LayerKind::Null | LayerKind::Group => continue,
                LayerKind::Solid { color, width, height } => (vec2(*width as f32, *height as f32), *color, Bind::White),
                LayerKind::Text { text, size, color } => {
                    let px = size * scale * res;
                    match self.text_tex(rs, text, px) {
                        Some(g) => (g.size / (scale * res).max(1e-3), *color, Bind::Tex(TexKey::Text(text.clone(), px.clamp(4.0, 1024.0).round() as u32))),
                        None => continue,
                    }
                }
                LayerKind::Media { media: mid } => match media.iter().find(|m| m.id == *mid) {
                    Some(m) if m.kind == MediaKind::Audio => continue, // sound files draw nothing
                    Some(m) if m.kind == MediaKind::Image => match self.image_tex(&m.path) {
                        Some(g) => (g.size, [255, 255, 255], Bind::Tex(TexKey::Image(m.path.clone()))),
                        None => (vec2(600.0, 340.0), [40, 40, 44], Bind::White),
                    },
                    Some(m) if m.kind == MediaKind::Video && m.info.is_some() => {
                        let info = m.info.expect("checked");
                        let k = (video_cap as f32 / info.width.max(info.height) as f32).min(1.0);
                        let even = |v: f32| ((v.round() as u32).max(2) + 1) & !1;
                        let dec = [even(info.width as f32 * k), even(info.height as f32 * k)];
                        let (key, changed) = self.video_frame(rs, m, layer.source_time(t), dec, wait);
                        video_changed |= changed;
                        let full = vec2(info.width as f32, info.height as f32);
                        match key {
                            Some(k) => (full, [255, 255, 255], Bind::Video(k)),
                            None => (full, [40, 40, 44], Bind::White),
                        }
                    }
                    _ => (vec2(600.0, 340.0), [40, 40, 44], Bind::White),
                },
            };
            let h = size * scale / 2.0;
            let rot = |v: Vec2| {
                let (s, c) = angle.sin_cos();
                center + vec2(v.x * c - v.y * s, v.x * s + v.y * c)
            };
            let corners = [rot(vec2(-h.x, -h.y)), rot(vec2(h.x, -h.y)), rot(vec2(h.x, h.y)), rot(vec2(-h.x, h.y))];
            let color = [srgb_to_linear(tint[0]) * opacity, srgb_to_linear(tint[1]) * opacity, srgb_to_linear(tint[2]) * opacity, opacity];
            quads.push((corners, color, bind));
        }
        let (cw, ch) = (comp.width as f32, comp.height as f32);
        let to_clip = |p: Pos2| [p.x / cw * 2.0 - 1.0, 1.0 - p.y / ch * 2.0];
        let mut verts: Vec<Vertex> = Vec::with_capacity(quads.len() * 6);
        let mut binds = Vec::with_capacity(quads.len());
        for (c, color, bind) in quads {
            let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
            for i in [0, 1, 2, 0, 2, 3] {
                verts.push(Vertex { pos: to_clip(c[i]), uv: uv[i], color });
            }
            binds.push(bind);
        }
        (verts, binds, video_changed)
    }

    fn encode(&self, rs: &egui_wgpu::RenderState, view: &wgpu::TextureView, comp: &Comp, verts: &[Vertex], binds: &[Bind]) -> wgpu::CommandEncoder {
        let bg = comp.background.map(srgb_to_linear);
        let mut enc = rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("km_frame") });
        {
            let vbuf = (!verts.is_empty()).then(|| rs.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("km_quads"), contents: bytemuck::cast_slice(verts), usage: wgpu::BufferUsages::VERTEX }));
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("km_frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: bg[0] as f64, g: bg[1] as f64, b: bg[2] as f64, a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            if let Some(vbuf) = &vbuf {
                pass.set_pipeline(&self.pipeline);
                pass.set_vertex_buffer(0, vbuf.slice(..));
                for (i, b) in binds.iter().enumerate() {
                    let group = match b {
                        Bind::White => &self.white.bind,
                        Bind::Tex(k) => self.textures.get(k).map(|g| &g.bind).unwrap_or(&self.white.bind),
                        Bind::Video(k) => self.videos.get(k).map(|v| &v.bind).unwrap_or(&self.white.bind),
                    };
                    pass.set_bind_group(0, group, &[]);
                    let first = (i * 6) as u32;
                    pass.draw(first..first + 6, 0..1);
                }
            }
        }
        enc
    }

    /// Drop decoders for files no longer on screen (keeps FFmpeg processes to what's visible).
    pub fn trim_videos(&mut self, keep: &[PathBuf]) {
        self.videos.retain(|(p, _), _| keep.contains(p));
    }
}

/// Cheap change detection: the comp's JSON is small next to a GPU frame.
fn serde_json_key(comp: &Comp) -> String {
    serde_json::to_string(comp).unwrap_or_default()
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
