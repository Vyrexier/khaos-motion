//! GPU side of pixel effects (Vault: 70 - Effects). A layer with pixel effects (or motion blur)
//! is first drawn into a transparent buffer the size of the comp, so a blur or glow can spread
//! past the layer's own edges; each effect is then a full-screen shader pass between buffers.
use eframe::egui_wgpu::{self, wgpu};
use km_core::fx::{Effect, EffectKind};
use wgpu::util::DeviceExt;

const SHADER: &str = r#"
struct P { a: vec4<f32>, b: vec4<f32>, c: vec4<f32>, px: vec4<f32> }; // px = (w, h, 1/w, 1/h)
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var aux: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;
@group(0) @binding(3) var<uniform> p: P;
struct V { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
    var o: V;
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    o.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    o.uv = vec2<f32>(x, y);
    return o;
}

fn at(uv: vec2<f32>) -> vec4<f32> { return textureSampleLevel(src, smp, uv, 0.0); }
fn luma(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)); }
fn inside(uv: vec2<f32>) -> f32 { return select(0.0, 1.0, all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0))); }
// read past the frame: 0 = transparent, 1 = tile, 2 = mirror
fn edge(uv: vec2<f32>, mode: f32) -> vec4<f32> {
    if (mode < 0.5) { return at(uv) * inside(uv); }
    if (mode < 1.5) { return at(fract(uv)); }
    let m = abs(uv - 2.0 * floor((uv + 1.0) * 0.5)); // triangle wave 0..1..0
    return at(m);
}
fn h3(p: vec3<f32>) -> f32 { return fract(sin(dot(p, vec3<f32>(127.1, 311.7, 74.7))) * 43758.5453) * 2.0 - 1.0; }
// smooth value noise in 3D, about -1..1 (z = evolution)
fn vnoise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(mix(h3(i), h3(i + vec3<f32>(1.0, 0.0, 0.0)), u.x), mix(h3(i + vec3<f32>(0.0, 1.0, 0.0)), h3(i + vec3<f32>(1.0, 1.0, 0.0)), u.x), u.y);
    let b = mix(mix(h3(i + vec3<f32>(0.0, 0.0, 1.0)), h3(i + vec3<f32>(1.0, 0.0, 1.0)), u.x), mix(h3(i + vec3<f32>(0.0, 1.0, 1.0)), h3(i + vec3<f32>(1.0, 1.0, 1.0)), u.x), u.y);
    return mix(a, b, u.z);
}
fn fbm(p: vec3<f32>, octaves: i32) -> f32 {
    var s = 0.0;
    var a = 1.0;
    var n = 0.0;
    var q = p;
    for (var k = 0; k < 6; k++) {
        if (k >= octaves) { break; }
        s += vnoise(q) * a;
        n += a;
        a *= 0.5;
        q = q * 2.03 + vec3<f32>(17.0, 31.0, 0.0);
    }
    return s / n;
}

// a = (dir x, dir y, sigma px, 0)
@fragment fn blur(i: V) -> @location(0) vec4<f32> {
    let sigma = max(p.a.z, 0.001);
    let reach = min(3.0 * sigma, 600.0);
    let step = max(reach / 32.0, 1.0);
    let d = p.a.xy * p.px.zw;
    var sum = vec4<f32>(0.0);
    var wsum = 0.0;
    for (var k = -32; k <= 32; k++) {
        let o = f32(k) * step;
        if (abs(o) <= reach + 0.5) {
            let w = exp(-0.5 * o * o / (sigma * sigma));
            sum += at(i.uv + d * o) * w;
            wsum += w;
        }
    }
    return sum / wsum;
}

// a = (center u, center v, amount 0..1, mode 0 centered / 1 in / 2 out)
@fragment fn zoom(i: V) -> @location(0) vec4<f32> {
    let c = p.a.xy;
    // centered spreads the samples both sides of 1, so the picture keeps its size
    var s0 = 1.0;
    var s1 = 1.0 - p.a.z;
    if (p.a.w < 0.5) { s0 = 1.0 + p.a.z * 0.5; s1 = 1.0 - p.a.z * 0.5; }
    if (p.a.w > 1.5) { s1 = 1.0 + p.a.z; }
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < 48; k++) {
        let s = mix(s0, s1, f32(k) / 47.0);
        sum += at(c + (i.uv - c) * s) * inside(c + (i.uv - c) * s);
    }
    return sum / 48.0;
}

// a = (amount, 0, 0, 0)
@fragment fn sharpen(i: V) -> @location(0) vec4<f32> {
    let e = p.px.zw;
    let c = at(i.uv);
    let edges = 4.0 * c - at(i.uv + vec2<f32>(e.x, 0.0)) - at(i.uv - vec2<f32>(e.x, 0.0)) - at(i.uv + vec2<f32>(0.0, e.y)) - at(i.uv - vec2<f32>(0.0, e.y));
    let o = max(c + edges * p.a.x, vec4<f32>(0.0));
    return vec4<f32>(min(o.rgb, vec3<f32>(o.a)), min(o.a, 1.0));
}

// a = (threshold, 0, 0, 0), b = (tint rgb, 0): the bright part of the picture
@fragment fn glow_extract(i: V) -> @location(0) vec4<f32> {
    let c = at(i.uv);
    let a = max(c.a, 0.00001);
    let rgb = c.rgb / a;
    let k = max(luma(rgb) - p.a.x, 0.0) / max(1.0 - p.a.x, 0.001);
    return vec4<f32>(rgb * p.b.rgb * k * c.a, k * c.a);
}

// src = picture, aux = blurred bright part; b.w = intensity. Screen blend.
@fragment fn glow_combine(i: V) -> @location(0) vec4<f32> {
    let o = at(i.uv);
    let g = min(textureSampleLevel(aux, smp, i.uv, 0.0) * p.b.w, vec4<f32>(1.0));
    return vec4<f32>(o.rgb + g.rgb * (1.0 - o.rgb), o.a + g.a * (1.0 - o.a));
}

// a = (exposure, contrast, saturation, gamma), b = (temperature, tint, hue radians, 0)
@fragment fn grade(i: V) -> @location(0) vec4<f32> {
    let c = at(i.uv);
    if (c.a <= 0.0) { return c; }
    var rgb = c.rgb / c.a * exp2(p.a.x);
    rgb *= vec3<f32>(1.0 + p.b.x * 0.004, 1.0, 1.0 - p.b.x * 0.004);
    rgb *= vec3<f32>(1.0 + p.b.y * 0.002, 1.0 - p.b.y * 0.004, 1.0 + p.b.y * 0.002);
    rgb = 0.18 * pow(max(rgb, vec3<f32>(0.0)) / 0.18, vec3<f32>(1.0 + p.a.y / 100.0));
    let l = luma(rgb);
    rgb = mix(vec3<f32>(l), rgb, 1.0 + p.a.z / 100.0);
    // hue: rotate around the grey axis
    let k = vec3<f32>(0.57735);
    let cs = cos(p.b.z);
    rgb = rgb * cs + cross(k, rgb) * sin(p.b.z) + k * dot(k, rgb) * (1.0 - cs);
    rgb = pow(max(rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / max(p.a.w, 0.01)));
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * c.a, c.a);
}

// a = (key rgb linear, tolerance), b = (softness, spill, dominant channel, 0)
@fragment fn key(i: V) -> @location(0) vec4<f32> {
    let c = at(i.uv);
    if (c.a <= 0.0) { return c; }
    var rgb = c.rgb / c.a;
    // compare chroma (color without brightness) so shadows on the screen still key out
    let ck = p.a.rgb / max(luma(p.a.rgb), 0.001);
    let cc = rgb / max(luma(rgb), 0.001);
    let d = length(cc - ck) / 2.0 + abs(luma(rgb) - luma(p.a.rgb)) * 0.15;
    let alpha = smoothstep(p.a.w, p.a.w + p.b.x + 0.0001, d);
    // spill: pull the key's main channel down to the others
    let ch = u32(p.b.z);
    var lim = 0.0;
    if (ch == 0u) { lim = max(rgb.g, rgb.b); } else if (ch == 1u) { lim = max(rgb.r, rgb.b); } else { lim = max(rgb.r, rgb.g); }
    let v = rgb[ch];
    rgb[ch] = mix(v, min(v, lim), p.b.y);
    let a = c.a * alpha;
    return vec4<f32>(rgb * a, a);
}

// aux = the layer's mask coverage (alpha): cuts the layer
@fragment fn mask(i: V) -> @location(0) vec4<f32> {
    return at(i.uv) * textureSampleLevel(aux, smp, i.uv, 0.0).a;
}

// a = (k, zoom, chromatic px, aspect w/h)
@fragment fn lens(i: V) -> @location(0) vec4<f32> {
    let q = (i.uv - 0.5) * vec2<f32>(p.a.w, 1.0);
    let r2 = dot(q, q);
    let warp = (1.0 + p.a.x * r2) / p.a.y;
    let dir = normalize(q + vec2<f32>(0.00001)) * p.a.z * p.px.w;
    let base = q * warp;
    let ug = base / vec2<f32>(p.a.w, 1.0) + 0.5;
    let ur = (base + dir) / vec2<f32>(p.a.w, 1.0) + 0.5;
    let ub = (base - dir) / vec2<f32>(p.a.w, 1.0) + 0.5;
    let g = edge(ug, p.b.x);
    let r = edge(ur, p.b.x);
    let b = edge(ub, p.b.x);
    return vec4<f32>(r.r, g.g, b.b, max(g.a, max(r.a, b.a)));
}

// a = (amount px, size px, octaves, evolution turns), b = (pin edges, seed, 0, 0)
@fragment fn turb(i: V) -> @location(0) vec4<f32> {
    let px = i.uv * p.px.xy;
    let q = vec3<f32>(px / max(p.a.y, 1.0) + vec2<f32>(p.b.y * 13.1), p.a.w);
    let o = i32(p.a.z);
    var d = vec2<f32>(fbm(q, o), fbm(q + vec3<f32>(41.3, 7.7, 0.0), o)) * p.a.x;
    // pinned: no movement at the frame's edges, so nothing pulls in from outside
    if (p.b.x > 0.5) {
        let e = min(min(i.uv.x, 1.0 - i.uv.x), min(i.uv.y, 1.0 - i.uv.y));
        d *= smoothstep(0.0, 0.08, e);
    }
    return edge((px + d) * p.px.zw, 0.0);
}

// a = (tile w, tile h, mirror, phase 0..1), b = (phase on columns, offset u, offset v, 0)
@fragment fn tile(i: V) -> @location(0) vec4<f32> {
    var q = (i.uv - 0.5) / max(p.a.xy, vec2<f32>(0.001)) + 0.5 - p.b.yz / max(p.a.xy, vec2<f32>(0.001));
    if (p.b.x > 0.5) {
        q.y += p.a.w * (floor(q.x) % 2.0);
    } else {
        q.x += p.a.w * (floor(q.y) % 2.0);
    }
    return edge(q, select(1.0, 2.0, p.a.z > 0.5));
}

// a = (block w px, block h px, 0, 0)
@fragment fn pixelate(i: V) -> @location(0) vec4<f32> {
    let b = max(p.a.xy, vec2<f32>(1.0));
    let px = (floor(i.uv * p.px.xy / b) + 0.5) * b;
    return at(px * p.px.zw);
}

// a = (center u, center v, radius px, amount -1..1)
@fragment fn bulge(i: V) -> @location(0) vec4<f32> {
    let d = (i.uv - p.a.xy) * p.px.xy;
    let r = length(d) / max(p.a.z, 1.0);
    if (r >= 1.0) { return at(i.uv); }
    // inside the radius: read closer to the center (swell) or farther (pinch), smooth at the rim
    let k = 1.0 - p.a.w * (1.0 - r) * (1.0 - r);
    return edge(p.a.xy + d * k * p.px.zw, 0.0);
}
"#;

const ENTRIES: [&str; 13] = ["blur", "zoom", "sharpen", "glow_extract", "glow_combine", "grade", "key", "lens", "mask", "turb", "tile", "pixelate", "bulge"];

/// One pixel effect with its values at the frame's time, in target pixels.
pub enum Fx {
    Blur { sigma: f32, h: bool, v: bool },
    Zoom { center: [f32; 2], amount: f32, mode: f32 },
    Sharpen(f32),
    Glow { threshold: f32, sigma: f32, intensity: f32, tint: [f32; 3] },
    Grade { a: [f32; 4], b: [f32; 4] },
    Key { color: [f32; 3], tolerance: f32, softness: f32, spill: f32, channel: f32 },
    Lens { k: f32, zoom: f32, chroma: f32, edges: f32 },
    Turb { amount: f32, size: f32, octaves: f32, evolution: f32, pin: f32, seed: f32 },
    Tile { size: [f32; 2], mirror: f32, phase: f32, columns: f32, offset: [f32; 2] },
    Pixelate([f32; 2]),
    Bulge { center: [f32; 2], radius: f32, amount: f32 },
}

fn lin(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

impl Fx {
    /// `res`: target pixels per comp pixel (preview resolution).
    pub fn from_effect(e: &Effect, t: f64, res: f32) -> Option<Fx> {
        let v = |i: usize| e.value(i, t) as f32;
        Some(match e.kind {
            EffectKind::Blur => {
                let dir = e.choice(1, t);
                Fx::Blur { sigma: v(0) * res / 2.0, h: dir != 2, v: dir != 1 }
            }
            EffectKind::ZoomBlur => Fx::Zoom { center: [v(1) / 100.0, v(2) / 100.0], amount: (v(0) / 100.0).clamp(0.0, 0.95), mode: e.choice(3, t) as f32 },
            EffectKind::Sharpen => Fx::Sharpen(v(0) / 100.0),
            EffectKind::Glow => Fx::Glow { threshold: v(0) / 100.0, sigma: v(1) * res / 2.0, intensity: v(2), tint: e.color(3, t).map(lin) },
            EffectKind::Color => Fx::Grade { a: [v(0), v(1), v(2), v(6)], b: [v(3), v(4), v(5).to_radians(), 0.0] },
            EffectKind::ChromaKey => {
                let c = e.color(0, t);
                let channel = (0..3).max_by(|a, b| c[*a].total_cmp(&c[*b])).unwrap_or(1) as f32;
                Fx::Key { color: c.map(lin), tolerance: v(1) / 100.0 * 0.5, softness: v(2) / 100.0 * 0.3, spill: v(3) / 100.0, channel }
            }
            EffectKind::Lens => Fx::Lens { k: v(0) / 100.0 * 0.6, zoom: v(1) / 100.0, chroma: v(2) * res, edges: e.choice(3, t) as f32 },
            // evolution in turns of the noise's z; Speed keeps it moving without keyframes
            EffectKind::TurbulentDisplace => Fx::Turb {
                amount: v(0) * res,
                size: v(1) * res,
                octaves: v(2).round(),
                evolution: ((e.value(3, t) + e.value(4, t) * t) / 360.0) as f32,
                pin: e.choice(5, t) as f32,
                seed: v(6),
            },
            EffectKind::MotionTile => Fx::Tile {
                size: [v(0) / 100.0, v(1) / 100.0],
                mirror: e.choice(2, t) as f32,
                phase: v(3) / 360.0,
                columns: e.choice(4, t) as f32,
                offset: [v(5) / 100.0, v(6) / 100.0],
            },
            EffectKind::Pixelate => {
                let b = v(0) * res;
                Fx::Pixelate(match e.choice(1, t) {
                    1 => [b * 2.0, b],
                    2 => [b, b * 2.0],
                    _ => [b, b],
                })
            }
            EffectKind::Bulge => Fx::Bulge { center: [v(2) / 100.0, v(3) / 100.0], radius: v(1) * res, amount: (v(0) / 100.0).clamp(-1.0, 0.95) },
            _ => return None,
        })
    }
}

/// Four comp-sized buffers for one target size, with bind groups to composite them.
pub struct Pool {
    pub size: [u32; 2],
    /// kept so the buffers outlive their views
    pub _tex: Vec<wgpu::Texture>,
    pub views: Vec<wgpu::TextureView>,
    /// for drawing a buffer onto the frame with the quad pipeline
    pub quad_binds: Vec<wgpu::BindGroup>,
}

pub struct FxGpu {
    layout: wgpu::BindGroupLayout,
    pipelines: Vec<wgpu::RenderPipeline>,
    sampler: wgpu::Sampler,
    pools: Vec<Pool>,
}

impl FxGpu {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("km_fx"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("km_fx"),
            entries: &[
                tex(0),
                tex(1),
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("km_fx"), bind_group_layouts: &[Some(&layout)], ..Default::default() });
        let pipelines = ENTRIES
            .iter()
            .map(|entry| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(entry),
                    layout: Some(&pl),
                    vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                })
            })
            .collect();
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        FxGpu { layout, pipelines, sampler, pools: Vec::new() }
    }

    /// Buffers for `size`, made on first use. Keeps two sizes (preview and export).
    pub fn ensure_pool(&mut self, rs: &egui_wgpu::RenderState, size: [u32; 2], format: wgpu::TextureFormat, quad_layout: &wgpu::BindGroupLayout, quad_sampler: &wgpu::Sampler) {
        if self.pools.iter().any(|p| p.size == size) {
            return;
        }
        if self.pools.len() >= 2 {
            self.pools.remove(0);
        }
        let tex: Vec<wgpu::Texture> = (0..4)
            .map(|_| {
                rs.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("km_fx_buffer"),
                    size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
            })
            .collect();
        let views: Vec<wgpu::TextureView> = tex.iter().map(|t| t.create_view(&Default::default())).collect();
        let quad_binds = views
            .iter()
            .map(|v| {
                rs.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: quad_layout,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(v) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(quad_sampler) }],
                })
            })
            .collect();
        self.pools.push(Pool { size, _tex: tex, views, quad_binds });
    }

    pub fn pool(&self, size: [u32; 2]) -> &Pool {
        self.pools.iter().find(|p| p.size == size).expect("fx pool made before encoding")
    }

    /// One full-screen pass: `src` (+ `aux`) through shader `entry` into buffer `dst`.
    #[allow(clippy::too_many_arguments)]
    fn pass(&self, rs: &egui_wgpu::RenderState, enc: &mut wgpu::CommandEncoder, pool: &Pool, entry: usize, src: usize, aux: usize, dst: usize, a: [f32; 4], b: [f32; 4]) {
        self.pass_views(rs, enc, pool, entry, &pool.views[src], &pool.views[aux], dst, a, b);
    }

    #[allow(clippy::too_many_arguments)]
    fn pass_views(&self, rs: &egui_wgpu::RenderState, enc: &mut wgpu::CommandEncoder, pool: &Pool, entry: usize, src: &wgpu::TextureView, aux: &wgpu::TextureView, dst: usize, a: [f32; 4], b: [f32; 4]) {
        let [w, h] = pool.size.map(|v| v as f32);
        let params: [[f32; 4]; 4] = [a, b, [0.0; 4], [w, h, 1.0 / w, 1.0 / h]];
        let ubuf = rs.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("km_fx_params"), contents: bytemuck::cast_slice(&params), usage: wgpu::BufferUsages::UNIFORM });
        let bind = rs.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(src) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(aux) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: ubuf.as_entire_binding() },
            ],
        });
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(ENTRIES[entry]),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &pool.views[dst],
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        rp.set_pipeline(&self.pipelines[entry]);
        rp.set_bind_group(0, &bind, &[]);
        rp.draw(0..3, 0..1);
    }

    #[allow(clippy::too_many_arguments)]
    fn blur(&self, rs: &egui_wgpu::RenderState, enc: &mut wgpu::CommandEncoder, pool: &Pool, buf: usize, tmp: usize, sigma: f32, h: bool, v: bool) {
        if sigma < 0.05 {
            return;
        }
        // separable: horizontal into tmp, vertical back (a one-direction blur copies back unchanged)
        self.pass(rs, enc, pool, 0, buf, buf, tmp, [if h { 1.0 } else { 0.0 }, 0.0, sigma, 0.0], [0.0; 4]);
        self.pass(rs, enc, pool, 0, tmp, tmp, buf, [0.0, if v { 1.0 } else { 0.0 }, if v { sigma } else { 0.001 }, 0.0], [0.0; 4]);
    }

    /// Cut the picture in buffer `cur` with a mask coverage texture. Returns the buffer now holding it.
    pub fn apply_mask(&self, rs: &egui_wgpu::RenderState, enc: &mut wgpu::CommandEncoder, pool: &Pool, cur: usize, mask: &wgpu::TextureView) -> usize {
        let other = 1 - cur;
        self.pass_views(rs, enc, pool, 8, &pool.views[cur], mask, other, [0.0; 4], [0.0; 4]);
        other
    }

    /// Run one effect on the picture in buffer `cur` (0 or 1). Returns the buffer now holding it.
    pub fn apply(&self, rs: &egui_wgpu::RenderState, enc: &mut wgpu::CommandEncoder, pool: &Pool, cur: usize, fx: &Fx) -> usize {
        let other = 1 - cur;
        let [w, h] = pool.size.map(|v| v as f32);
        match *fx {
            Fx::Blur { sigma, h, v } => {
                self.blur(rs, enc, pool, cur, other, sigma, h, v);
                cur
            }
            Fx::Zoom { center, amount, mode } => {
                self.pass(rs, enc, pool, 1, cur, cur, other, [center[0], center[1], amount, mode], [0.0; 4]);
                other
            }
            Fx::Sharpen(a) => {
                self.pass(rs, enc, pool, 2, cur, cur, other, [a, 0.0, 0.0, 0.0], [0.0; 4]);
                other
            }
            Fx::Glow { threshold, sigma, intensity, tint } => {
                self.pass(rs, enc, pool, 3, cur, cur, 2, [threshold, 0.0, 0.0, 0.0], [tint[0], tint[1], tint[2], 0.0]);
                self.blur(rs, enc, pool, 2, 3, sigma.max(0.5), true, true);
                self.pass(rs, enc, pool, 4, cur, 2, other, [0.0; 4], [0.0, 0.0, 0.0, intensity]);
                other
            }
            Fx::Grade { a, b } => {
                self.pass(rs, enc, pool, 5, cur, cur, other, a, b);
                other
            }
            Fx::Key { color, tolerance, softness, spill, channel } => {
                self.pass(rs, enc, pool, 6, cur, cur, other, [color[0], color[1], color[2], tolerance], [softness, spill, channel, 0.0]);
                other
            }
            Fx::Lens { k, zoom, chroma, edges } => {
                self.pass(rs, enc, pool, 7, cur, cur, other, [k, zoom.max(0.05), chroma, w / h], [edges, 0.0, 0.0, 0.0]);
                other
            }
            Fx::Turb { amount, size, octaves, evolution, pin, seed } => {
                self.pass(rs, enc, pool, 9, cur, cur, other, [amount, size, octaves, evolution], [pin, seed, 0.0, 0.0]);
                other
            }
            Fx::Tile { size, mirror, phase, columns, offset } => {
                self.pass(rs, enc, pool, 10, cur, cur, other, [size[0], size[1], mirror, phase], [columns, offset[0], offset[1], 0.0]);
                other
            }
            Fx::Pixelate(b) => {
                self.pass(rs, enc, pool, 11, cur, cur, other, [b[0], b[1], 0.0, 0.0], [0.0; 4]);
                other
            }
            Fx::Bulge { center, radius, amount } => {
                self.pass(rs, enc, pool, 12, cur, cur, other, [center[0], center[1], radius, amount], [0.0; 4]);
                other
            }
        }
    }
}
