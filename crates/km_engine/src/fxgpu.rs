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
// -1..1 for a whole-numbered point. In integers: with sin() the compiler's rounding differed between
// neighbouring cells on some PCs, which tore the noise along the cells' edges
fn h3(p: vec3<f32>) -> f32 {
    let i = bitcast<vec3<u32>>(vec3<i32>(p)) * vec3<u32>(0x8da6b343u, 0xd8163841u, 0xcb1ab31fu);
    var h = i.x ^ i.y ^ i.z;
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    h = h ^ (h >> 15u);
    return f32(h >> 8u) / 8388608.0 - 1.0;
}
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
    let reach = 3.0 * sigma;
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

// How many samples a streak `len` pixels long needs: one per 1.5 px, so long blurs stay smooth.
// shortcut: at most 256, past ~380 px the gaps show as fine grain (jit) instead of copies
fn steps(len: f32) -> i32 { return i32(clamp(ceil(abs(len) / 1.5), 8.0, 256.0)); }
// per-pixel offset in -0.5..0.5 so the samples of neighbouring pixels interleave
fn jit(uv: vec2<f32>) -> f32 { return fract(sin(dot(uv * p.px.xy, vec2<f32>(12.9898, 78.233))) * 43758.5453) - 0.5; }

// a = (center u, center v, amount 0..1, mode 0 centered / 1 in / 2 out)
@fragment fn zoom(i: V) -> @location(0) vec4<f32> {
    let c = p.a.xy;
    // centered spreads the samples both sides of 1, so the picture keeps its size
    var s0 = 1.0;
    var s1 = shrink(p.a.z);
    if (p.a.w < 0.5) { s0 = 1.0 + p.a.z * 0.5; s1 = shrink(p.a.z * 0.5); }
    if (p.a.w > 1.5) { s1 = 1.0 + p.a.z; }
    var sum = vec4<f32>(0.0);
    let n = steps((s0 - s1) * length((i.uv - c) * p.px.xy));
    let j = jit(i.uv);
    for (var k = 0; k < n; k++) {
        let s = mix(s0, s1, (f32(k) + 0.5 + j) / f32(n));
        sum += at(c + (i.uv - c) * s) * inside(c + (i.uv - c) * s);
    }
    return sum / f32(n);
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
    // picked with a mask: Direct3D's own compiler (FXC) can't write rgb[ch]
    let main = vec3<f32>(f32(ch == 0u), f32(ch == 1u), f32(ch >= 2u));
    let v = dot(rgb, main);
    rgb += main * (mix(v, min(v, lim), p.b.y) - v);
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

// In layer units: x across the layer is -0.5..0.5, y is -H/2..H/2 (H = height / width).
// a = (tile w, tile h, output w (< 0: mirror), output h (< 0: phase on columns))
// b = (phase 0..1, offset x, offset y, H), c = (layer center px, layer x axis in px per unit)
@fragment fn tile(i: V) -> @location(0) vec4<f32> {
    let ax = p.c.zw;
    let ay = vec2<f32>(-ax.y, ax.x);
    let d = i.uv * p.px.xy - p.c.xy;
    let l = vec2<f32>(dot(d, ax), dot(d, ay)) / max(dot(ax, ax), 1e-6);
    let outer = abs(p.a.zw) * vec2<f32>(1.0, p.b.w);
    if (any(abs(l) > outer * 0.5)) { return vec4<f32>(0.0); }
    let size = max(p.a.xy * vec2<f32>(1.0, p.b.w), vec2<f32>(1e-4));
    var q = (l - p.b.yz * vec2<f32>(1.0, p.b.w)) / size + 0.5;
    if (p.a.w < 0.0) {
        q.y += p.b.x * abs(floor(q.x) % 2.0);
    } else {
        q.x += p.b.x * abs(floor(q.y) % 2.0);
    }
    if (p.a.z < 0.0) {
        q = abs(q - 2.0 * floor((q + 1.0) * 0.5)); // mirror: triangle wave 0..1..0
    } else {
        q = fract(q);
    }
    let src = (q - 0.5) * vec2<f32>(1.0, p.b.w);
    return at((p.c.xy + src.x * ax + src.y * ay) * p.px.zw);
}

// a = (block w px, block h px, 0, 0)
@fragment fn pixelate(i: V) -> @location(0) vec4<f32> {
    let b = max(p.a.xy, vec2<f32>(1.0));
    let px = (floor(i.uv * p.px.xy / b) + 0.5) * b;
    return at(px * p.px.zw);
}

// 1 - x, but past 0.9 it eases toward 0 instead of crossing it (which flipped the picture), so
// amounts past 100 % keep getting stronger; same value and slope at 0.9
fn shrink(x: f32) -> f32 {
    return select(1.0 - x, 0.1 * exp((0.9 - x) * 10.0), x > 0.9);
}

// a = (center u, center v, radius px, amount: -1 pinch .. 1 swell, more past 1)
@fragment fn bulge(i: V) -> @location(0) vec4<f32> {
    let d = (i.uv - p.a.xy) * p.px.xy;
    let r = length(d) / max(p.a.z, 1.0);
    if (r >= 1.0) { return at(i.uv); }
    // inside the radius: read closer to the center (swell) or farther (pinch), smooth at the rim
    let k = shrink(p.a.w * (1.0 - r) * (1.0 - r));
    return edge(p.a.xy + d * k * p.px.zw, 0.0);
}
// a = (dir x, dir y, length px, 0)
@fragment fn dblur(i: V) -> @location(0) vec4<f32> {
    let d = p.a.xy * p.px.zw * p.a.z;
    var sum = vec4<f32>(0.0);
    let n = steps(p.a.z);
    let j = jit(i.uv);
    for (var k = 0; k < n; k++) {
        let q = i.uv + d * ((f32(k) + 0.5 + j) / f32(n) - 0.5);
        sum += at(q) * inside(q);
    }
    return sum / f32(n);
}

// a = (dir x, dir y, radius px, 0 max / 1 min)
@fragment fn minmax(i: V) -> @location(0) vec4<f32> {
    let n = i32(min(ceil(p.a.z), 64.0));
    let step = p.a.z / max(f32(n), 1.0);
    let d = p.a.xy * p.px.zw * step;
    var m = at(i.uv);
    for (var k = -64; k <= 64; k++) {
        if (abs(k) > n) { continue; }
        let q = i.uv + d * f32(k);
        let c = at(q) * inside(q);
        if (p.a.w < 0.5) { m = max(m, c); } else { m = min(m, c); }
    }
    return m;
}

// a = (center u, center v, direction rad, width px), b = (light rgb, sweep), c = (edge, edge thickness px, shape, reception)
@fragment fn sweep(i: V) -> @location(0) vec4<f32> {
    let o = at(i.uv);
    let rel = i.uv * p.px.xy - p.a.xy * p.px.xy;
    let x = abs(dot(rel, vec2<f32>(cos(p.a.z), sin(p.a.z)))) / max(p.a.w, 0.5);
    var band = exp(-x * x * 3.0);
    if (p.c.z < 0.5) { band = max(1.0 - x, 0.0); } else if (p.c.z > 1.5) { band = select(0.0, 1.0, x < 1.0); }
    // rim: how far the alpha drops within the edge thickness around this pixel
    let e = max(p.c.y, 0.5) * p.px.zw;
    var lo = o.a;
    for (var k = 0; k < 8; k++) {
        let ang = f32(k) * 0.785398;
        lo = min(lo, at(i.uv + vec2<f32>(cos(ang), sin(ang)) * e).a);
    }
    let rim = clamp(o.a - lo, 0.0, 1.0);
    let light = clamp(band * p.b.w * o.a + band * p.c.x * rim, 0.0, 4.0);
    if (p.c.w > 1.5) { // cutout: only the light, inside the layer
        let a = clamp(light, 0.0, 1.0);
        return vec4<f32>(p.b.rgb * a, a);
    }
    var rgb = o.rgb + p.b.rgb * light;
    var a = o.a;
    if (p.c.w > 0.5) { // composite: the band also shows where the layer is empty
        let la = clamp(band * p.b.w, 0.0, 1.0) * (1.0 - o.a);
        rgb += p.b.rgb * la;
        a += la;
    }
    return vec4<f32>(min(rgb, vec3<f32>(a)), a);
}

// a = (center u, center v, half fov rad, reverse), b = (radius px of the fov edge, 0, 0, 0)
@fragment fn optics(i: V) -> @location(0) vec4<f32> {
    let c = p.a.xy * p.px.xy;
    let d = i.uv * p.px.xy - c;
    let r = length(d) / max(p.b.x, 1.0);
    let f = max(p.a.z, 0.001);
    var rs = atan(r * tan(f)) / f;
    if (p.a.w < 0.5) {
        if (r * f >= 1.5707) { return vec4<f32>(0.0); }
        rs = tan(r * f) / tan(f);
    }
    let src = c + d * (rs / max(r, 0.00001));
    return edge(src * p.px.zw, 0.0);
}

fn h1(x: f32) -> f32 { return fract(sin(x * 12.9898 + 78.233) * 43758.5453); }
// a = (shift px, block px, rgb split px, step), b = (density, seed, scanlines, row px)
@fragment fn glitch(i: V) -> @location(0) vec4<f32> {
    let px = i.uv * p.px.xy;
    let s = p.a.w * 7.13 + p.b.y * 3.7;
    let row = floor(px.y / max(p.a.y, 1.0));
    let hit = h1(row * 1.31 + s) < p.b.x;
    var dx = 0.0;
    if (hit) { dx = (h1(row * 2.7 + s + 5.0) * 2.0 - 1.0) * p.a.x; }
    // now and then a wide tear jumps further
    let big = floor(px.y / max(p.a.y * 4.0, 1.0));
    if (h1(big * 0.77 + s + 11.0) < p.b.x * 0.35) { dx += (h1(big + s) * 2.0 - 1.0) * p.a.x * 1.5; }
    let uv = vec2<f32>((px.x + dx) * p.px.z, i.uv.y);
    let o = vec2<f32>(p.a.z * select(0.35, 1.0, hit) * p.px.z, 0.0);
    let cr = at(uv + o) * inside(uv + o);
    let cg = at(uv) * inside(uv);
    let cb = at(uv - o) * inside(uv - o);
    let line = 1.0 - p.b.z * 0.6 * f32(i32(floor(px.y / max(p.b.w, 1.0))) % 2);
    return vec4<f32>(vec3<f32>(cr.r, cg.g, cb.b) * line, max(cg.a, max(cr.a, cb.a)));
}

// a = (center u, center v, half size u, half size v), b = (style, bend, h distortion, v distortion), c = (vertical axis, 0, 0, 0)
@fragment fn warp(i: V) -> @location(0) vec4<f32> {
    let half = max(p.a.zw, vec2<f32>(0.0001));
    var q = (i.uv - p.a.xy) / half;
    let vert = p.c.x > 0.5;
    if (vert) { q = q.yx; }
    let b = p.b.y;
    var s = q;
    switch i32(p.b.x + 0.5) {
        case 0: { // arc: rows bend around a circle below (or above) the middle
            if (abs(b) > 0.001) {
                let rad = 1.0 / abs(b);
                let sg = sign(b);
                let qy = q.y * sg;
                let rho = length(vec2<f32>(q.x, qy - rad));
                let phi = atan2(q.x, rad - qy);
                s = vec2<f32>(phi * rad, (rad - rho) * sg);
            }
        }
        case 1: { s.y = q.y + b * 0.5 * (1.0 - q.x * q.x); }
        case 2: { s.y = q.y / max(1.0 + b * 0.6 * max(1.0 - q.x * q.x, 0.0), 0.05); }
        case 3: { s.y = q.y - b * 0.3 * sin(q.x * 3.14159); }
        case 4: { s.y = q.y - b * 0.2 * sin(q.x * 6.28318); }
        case 5: { s.y = q.y + b * 0.5 * q.x; }
        case 6: { s = q * (1.0 - b * 0.5 * max(1.0 - dot(q, q), 0.0)); }
        case 7: { s.x = q.x / max(1.0 - b * 0.5 * max(1.0 - q.y * q.y, 0.0), 0.05); }
        default: { // twist: turns most in the middle
            let k = max(1.0 - length(q), 0.0);
            let ang = b * 3.14159 * k * k;
            s = vec2<f32>(q.x * cos(ang) - q.y * sin(ang), q.x * sin(ang) + q.y * cos(ang));
        }
    }
    // perspective-like: one side taller (horizontal) or wider (vertical)
    s.y = s.y / max(1.0 + p.b.z * 0.5 * q.x, 0.05);
    s.x = s.x / max(1.0 + p.b.w * 0.5 * q.y, 0.05);
    if (vert) { s = s.yx; }
    return edge(p.a.xy + s * half, 0.0);
}

// a = (center u, center v, radius px, angle rad)
@fragment fn swirl(i: V) -> @location(0) vec4<f32> {
    let d = (i.uv - p.a.xy) * p.px.xy;
    let r = length(d) / max(p.a.z, 1.0);
    if (r >= 1.0) { return at(i.uv); }
    let k = 1.0 - r;
    let ang = -p.a.w * k * k;
    let s = vec2<f32>(d.x * cos(ang) - d.y * sin(ang), d.x * sin(ang) + d.y * cos(ang));
    return edge(p.a.xy + s * p.px.zw, 0.0);
}

// a = (dir x, dir y, offset px, blur px), b = (edges, 0, 0, 0)
@fragment fn swipe(i: V) -> @location(0) vec4<f32> {
    let d = p.a.xy * p.px.zw;
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < 32; k++) {
        sum += edge(i.uv - d * (p.a.z + (f32(k) / 31.0 - 0.5) * p.a.w), p.b.x);
    }
    return sum / 32.0;
}

// src = picture, aux = light; b.w = weight. Light adds (hot cores burn to white).
@fragment fn add_light(i: V) -> @location(0) vec4<f32> {
    let o = at(i.uv);
    let g = textureSampleLevel(aux, smp, i.uv, 0.0) * p.b.w;
    return clamp(vec4<f32>(o.rgb + g.rgb, o.a + g.a * (1.0 - o.a)), vec4<f32>(0.0), vec4<f32>(1.0));
}

// a = (shadows rgb, blend), b = (midtones rgb, 0), c = (highlights rgb, 0)
@fragment fn toner(i: V) -> @location(0) vec4<f32> {
    let c = at(i.uv);
    if (c.a <= 0.0) { return c; }
    let rgb = c.rgb / c.a;
    let l = sqrt(clamp(luma(rgb), 0.0, 1.0)); // closer to how bright it looks
    var t = mix(p.a.rgb, p.b.rgb, clamp(l * 2.0, 0.0, 1.0));
    if (l > 0.5) { t = mix(p.b.rgb, p.c.rgb, clamp(l * 2.0 - 1.0, 0.0, 1.0)); }
    return vec4<f32>(mix(t, rgb, p.a.w) * c.a, c.a);
}

// one ink's coverage (0..1) at pixel `px`: a screen of cells `s` px wide turned by `ang`; the cell
// samples the picture at its middle and `ink` picks the amount from it. shape: 0 dots, 1 lines, 2 squares
fn ht_cell(px: vec2<f32>, s: f32, ang: f32) -> vec2<f32> {
    let cs = vec2<f32>(cos(ang), sin(ang));
    return vec2<f32>(px.x * cs.x + px.y * cs.y, -px.x * cs.y + px.y * cs.x) / s;
}
fn ht_center(q: vec2<f32>, s: f32, ang: f32) -> vec2<f32> {
    let m = (floor(q) + 0.5) * s;
    let cs = vec2<f32>(cos(ang), sin(ang));
    return vec2<f32>(m.x * cs.x - m.y * cs.y, m.x * cs.y + m.y * cs.x);
}
fn ht_cover(q: vec2<f32>, v: f32, shape: f32, s: f32) -> f32 {
    let f = fract(q) - 0.5;
    var d = length(f);
    var r = sqrt(max(v, 0.0) / 3.14159265);
    if (shape > 1.5) { d = max(abs(f.x), abs(f.y)); r = sqrt(max(v, 0.0)) * 0.5; }
    else if (shape > 0.5) { d = abs(f.y); r = max(v, 0.0) * 0.5; }
    let aa = 0.75 / max(s, 1.0); // about one pixel of soft edge
    return 1.0 - smoothstep(r - aa, r + aa, d);
}
fn ht_straight(uv: vec2<f32>) -> vec4<f32> {
    let c = at(uv);
    return vec4<f32>(c.rgb / max(c.a, 1e-5), c.a);
}
fn ht_contrast(v: f32, k: f32) -> f32 { return clamp((v - 0.5) * k + 0.5, 0.0, 1.0); }
// a = (cell px, angle rad, mode 0 b&w / 1 cmyk / 2 own colors, shape), b = (ink rgb, blend), c = (paper rgb, contrast factor)
@fragment fn halftone(i: V) -> @location(0) vec4<f32> {
    let px = i.uv * p.px.xy;
    let s = max(p.a.x, 2.0);
    let k = p.c.w;
    let orig = at(i.uv);
    var rgb: vec3<f32>;
    if (p.a.z > 0.5 && p.a.z < 1.5) {
        // CMYK: four screens at their own angles (C 15°, M 75°, Y 0°, K 45° from the Angle)
        let base = p.a.y - 0.7853982;
        let angs = vec4<f32>(base + 0.2617994, base + 1.3089969, base, base + 0.7853982);
        var cov = vec4<f32>(0.0);
        for (var n = 0; n < 4; n++) {
            let q = ht_cell(px, s, angs[n]);
            let c = ht_straight(ht_center(q, s, angs[n]) * p.px.zw);
            let g = pow(clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
            let kk = 1.0 - max(max(g.r, g.g), g.b);
            let cmy = (1.0 - g - kk) / max(1.0 - kk, 1e-4);
            let amt = vec4<f32>(cmy, kk)[n];
            cov[n] = ht_cover(q, ht_contrast(amt, k) * c.a, p.a.w, s);
        }
        // inks on the paper color
        rgb = p.c.rgb * pow((vec3<f32>(1.0) - cov.xyz) * (1.0 - cov.w), vec3<f32>(2.2));
    } else {
        let q = ht_cell(px, s, p.a.y);
        let c = ht_straight(ht_center(q, s, p.a.y) * p.px.zw);
        let l = pow(clamp(luma(c.rgb), 0.0, 1.0), 1.0 / 2.2);
        if (p.a.z < 0.5) {
            // two colors: the ink grows where the picture is as dark (or, light ink on dark paper,
            // as bright) as the ink, so the picture stays the right way round
            let amt = select(1.0 - l, l, luma(p.b.rgb) > luma(p.c.rgb));
            let cov = ht_cover(q, ht_contrast(amt, k) * c.a, p.a.w, s);
            rgb = mix(p.c.rgb, p.b.rgb, cov);
        } else {
            // the picture's own colors: bright parts get big dots of their color
            let cov = ht_cover(q, ht_contrast(l, k) * c.a, p.a.w, s);
            rgb = mix(p.c.rgb, c.rgb, cov);
        }
    }
    // the paper covers the layer's shape; mix back toward the original
    let a = orig.a;
    let out = vec4<f32>(rgb * a, a);
    return mix(out, orig, p.b.w);
}

// a = (levels, solarize 0..1, blend 0..1, 0): steps even to the eye (in display gamma)
@fragment fn posterize(i: V) -> @location(0) vec4<f32> {
    let c = at(i.uv);
    if (c.a <= 0.0) { return c; }
    var g = pow(clamp(c.rgb / c.a, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
    g = mix(g, select(g, 1.0 - g, g > vec3<f32>(0.5)) * 2.0, p.a.y);
    let n = max(p.a.x, 2.0) - 1.0;
    g = clamp(round(g * n) / n, vec3<f32>(0.0), vec3<f32>(1.0));
    let out = vec4<f32>(pow(g, vec3<f32>(2.2)) * c.a, c.a);
    return mix(out, c, p.a.z);
}

// ---- group 2 (Vault: 83 - Everyday Effects, Particles & Transitions)
fn to_lin(v: vec3<f32>) -> vec3<f32> { return pow(clamp(v, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(2.2)); }
fn to_gam(v: vec3<f32>) -> vec3<f32> { return pow(clamp(v, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2)); }

// a = (color rgb, opacity)
@fragment fn fill(i: V) -> @location(0) vec4<f32> {
    let c = at(i.uv);
    return mix(c, vec4<f32>(p.a.rgb * c.a, c.a), p.a.w);
}

// a = (start px, end px), b = (start rgb, shape 0 linear / 1 radial), c = (end rgb, blend with original)
@fragment fn gradient(i: V) -> @location(0) vec4<f32> {
    let c = at(i.uv);
    let px = i.uv * p.px.xy;
    let d = p.a.zw - p.a.xy;
    var k = 0.0;
    if (p.b.w > 0.5) {
        k = length(px - p.a.xy) / max(length(d), 1e-3);
    } else {
        k = dot(px - p.a.xy, d) / max(dot(d, d), 1e-3);
    }
    k = clamp(k, 0.0, 1.0);
    // mix in display space so the middle looks halfway
    let col = to_lin(mix(to_gam(p.b.rgb), to_gam(p.c.rgb), k));
    return mix(vec4<f32>(col * c.a, c.a), c, p.c.w);
}

// a = (scale px, contrast, brightness, octaves), b = (offset px xy, evolution, type), c = (invert, opacity, 0, 0)
@fragment fn fractal(i: V) -> @location(0) vec4<f32> {
    let c = at(i.uv);
    let q = (i.uv * p.px.xy + p.b.xy) / max(p.a.x, 1.0);
    var n = fbm(vec3<f32>(q, p.b.z), i32(p.a.w));
    if (p.b.w > 0.5) { n = abs(n) * 2.0 - 1.0; } // turbulent: ridges
    var v = clamp((n * 0.5) * p.a.y + 0.5 + p.a.z, 0.0, 1.0);
    if (p.c.x > 0.5) { v = 1.0 - v; }
    let g = pow(v, 2.2);
    return mix(c, vec4<f32>(vec3<f32>(g) * c.a, c.a), p.c.y);
}

// a = (input black, input white, gamma, 0), b = (output black, output white, 0, 0), all 0..1
@fragment fn levels(i: V) -> @location(0) vec4<f32> {
    let c = at(i.uv);
    if (c.a <= 0.0) { return c; }
    var g = to_gam(c.rgb / c.a);
    g = clamp((g - p.a.x) / max(p.a.y - p.a.x, 1e-4), vec3<f32>(0.0), vec3<f32>(1.0));
    g = pow(g, vec3<f32>(1.0 / max(p.a.z, 0.01)));
    g = p.b.x + g * (p.b.y - p.b.x);
    return vec4<f32>(to_lin(g) * c.a, c.a);
}

// a = (center px, amount, type 0 spin (degrees) / 1 zoom (%))
@fragment fn radial(i: V) -> @location(0) vec4<f32> {
    let px = i.uv * p.px.xy;
    let d = px - p.a.xy;
    var sum = vec4<f32>(0.0);
    var len = p.a.z / 100.0 * length(d);
    if (p.a.w < 0.5) { len = radians(p.a.z) * length(d); }
    let n = steps(len);
    let j = jit(i.uv);
    for (var k = 0; k < n; k++) {
        let f = (f32(k) + j) / f32(n) - 0.5 + 0.5 / f32(n);
        var q = px;
        if (p.a.w < 0.5) {
            let a = radians(p.a.z) * f;
            let cs = vec2<f32>(cos(a), sin(a));
            q = p.a.xy + vec2<f32>(d.x * cs.x - d.y * cs.y, d.x * cs.y + d.y * cs.x);
        } else {
            q = p.a.xy + d * (1.0 - p.a.z / 100.0 * (f + 0.5));
        }
        sum += at(q * p.px.zw) * inside(q * p.px.zw);
    }
    return sum / f32(n);
}

// a = (width px, opacity, 0, 0), b = (color rgb, 0): the layer's shape grown by width, behind it
@fragment fn outline(i: V) -> @location(0) vec4<f32> {
    let c = at(i.uv);
    let r = p.a.x;
    var m = c.a;
    if (r > 0.01) {
        for (var ring = 1; ring <= 4; ring++) {
            let rr = r * f32(ring) / 4.0;
            for (var k = 0; k < 32; k++) {
                let a = 6.2831853 * f32(k) / 32.0;
                m = max(m, at(i.uv + vec2<f32>(cos(a), sin(a)) * rr * p.px.zw).a);
            }
        }
    }
    let s = vec4<f32>(p.b.rgb * m, m) * p.a.y;
    return c + s * (1.0 - c.a);
}

// a = (offset px, opacity, 0), b = (color rgb, 0): the shadow, before its blur
@fragment fn shadow_make(i: V) -> @location(0) vec4<f32> {
    let a = edge(i.uv - p.a.xy * p.px.zw, 0.0).a * p.a.z;
    return vec4<f32>(p.b.rgb * a, a);
}

// src = the layer, aux = its blurred shadow; a.x = shadow only
@fragment fn shadow_combine(i: V) -> @location(0) vec4<f32> {
    let c = at(i.uv);
    let sh = textureSampleLevel(aux, smp, i.uv, 0.0);
    if (p.a.x > 0.5) { return sh * (1.0 - c.a); }
    return c + sh * (1.0 - c.a);
}

fn h2(q: vec2<f32>, s: f32) -> vec2<f32> { return fract(sin(vec2<f32>(dot(q, vec2<f32>(127.1, 311.7)), dot(q, vec2<f32>(269.5, 183.3))) + s) * 43758.5453); }
// a = (amount px, size px, evolution rad, seed)
@fragment fn bubble(i: V) -> @location(0) vec4<f32> {
    let px = i.uv * p.px.xy;
    let q = px / max(p.a.y, 1.0);
    let cell = floor(q);
    var best = 9.0;
    var fp = vec2<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let c = cell + vec2<f32>(f32(x), f32(y));
            let h = h2(c, p.a.w);
            let pt = c + 0.5 + 0.38 * sin(vec2<f32>(p.a.z) + h * 6.2831);
            let d = length(q - pt);
            if (d < best) { best = d; fp = pt; }
        }
    }
    let k = max(1.0 - best * 1.4, 0.0);
    return edge((px - (q - fp) * p.a.x * k * k) * p.px.zw, 0.0);
}

// a = (amount px, size px, octaves, evolution turns), b = (spread, seed, 0, 0)
@fragment fn cwarp(i: V) -> @location(0) vec4<f32> {
    let px = i.uv * p.px.xy;
    let q = vec3<f32>(px / max(p.a.y, 1.0) + vec2<f32>(p.b.y * 13.1), p.a.w);
    let o = i32(p.a.z);
    let d = vec2<f32>(fbm(q, o), fbm(q + vec3<f32>(41.3, 7.7, 0.0), o)) * p.a.x;
    let r = edge((px + d * (1.0 + p.b.x)) * p.px.zw, 0.0);
    let g = edge((px + d) * p.px.zw, 0.0);
    let b = edge((px + d * (1.0 - p.b.x)) * p.px.zw, 0.0);
    return vec4<f32>(r.r, g.g, b.b, max(g.a, max(r.a, b.a)));
}

@fragment fn copy(i: V) -> @location(0) vec4<f32> {
    return at(i.uv);
}

// aux = the matte layer; a.x = 0 alpha, 1 alpha inverted, 2 luma, 3 luma inverted
@fragment fn matte(i: V) -> @location(0) vec4<f32> {
    let m = textureSampleLevel(aux, smp, i.uv, 0.0);
    var k = m.a;
    // luma as it looks (gamma), of the matte over black
    if (p.a.x > 1.5) { k = pow(clamp(luma(m.rgb), 0.0, 1.0), 1.0 / 2.2); }
    if (abs(p.a.x - 1.0) < 0.5 || p.a.x > 2.5) { k = 1.0 - k; }
    return at(i.uv) * k;
}

fn gam(c: vec3<f32>) -> vec3<f32> { return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2)); }
fn ungam(c: vec3<f32>) -> vec3<f32> { return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2)); }
fn screen3(b: vec3<f32>, s: vec3<f32>) -> vec3<f32> { return b + s - b * s; }
fn hard3(b: vec3<f32>, s: vec3<f32>) -> vec3<f32> { return select(screen3(b, 2.0 * s - 1.0), 2.0 * b * s, s <= vec3<f32>(0.5)); }
// the blend modes on gamma colors (like AE): b = what's under, s = the layer
fn mix_mode(m: i32, b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    let one = vec3<f32>(1.0);
    switch m {
        case 2: { return screen3(b, s); }
        case 3: { return max(b, s); }
        case 4: { return select(min(one, b / max(one - s, vec3<f32>(0.0001))), one, s >= one) * select(one, vec3<f32>(0.0), b <= vec3<f32>(0.0)); }
        case 5: { return b * s; }
        case 6: { return min(b, s); }
        case 7: { return select(select(one - min(one, (one - b) / max(s, vec3<f32>(0.0001))), vec3<f32>(0.0), s <= vec3<f32>(0.0)), one, b >= one); }
        case 8: { return hard3(s, b); }
        case 9: {
            let d = select(sqrt(b), ((16.0 * b - 12.0) * b + 4.0) * b, b <= vec3<f32>(0.25));
            return select(b + (2.0 * s - 1.0) * (d - b), b - (1.0 - 2.0 * s) * b * (1.0 - b), s <= vec3<f32>(0.5));
        }
        case 10: { return hard3(b, s); }
        case 11: { return abs(b - s); }
        case 12: { return b + s - 2.0 * b * s; }
        default: { return s; }
    }
}

// src = the layer (premultiplied), aux = the frame under it; a.x = blend mode
@fragment fn blend(i: V) -> @location(0) vec4<f32> {
    let s = at(i.uv);
    let d = textureSampleLevel(aux, smp, i.uv, 0.0);
    let m = i32(p.a.x + 0.5);
    if (m == 1) { return min(d + s, vec4<f32>(1.0)); } // Add
    if (s.a <= 0.0) { return d; }
    let cs = s.rgb / s.a;
    let cb = d.rgb / max(d.a, 0.00001);
    let mixed = ungam(clamp(mix_mode(m, gam(cb), gam(cs)), vec3<f32>(0.0), vec3<f32>(1.0)));
    // W3C compositing: the mode where both are there, each alone elsewhere
    let rgb = s.a * (1.0 - d.a) * cs + s.a * d.a * mixed + (1.0 - s.a) * d.rgb;
    return vec4<f32>(rgb, s.a + d.a * (1.0 - s.a));
}

// Depth Map: aux = the layer's AI depth clip frame (near = white), placed like Mesh Warp:
// b = (layer center px, x axis cos·scale, sin·scale), c = (box w, box h, height stretch, 0);
// a.xy = (near point, far point) the depth is stretched between.
fn depth_g(uv: vec2<f32>) -> vec3<f32> {
    let d = uv * p.px.xy - p.b.xy;
    let s2 = max(dot(p.b.zw, p.b.zw), 1e-12);
    var loc = vec2<f32>((d.x * p.b.z + d.y * p.b.w) / s2, (-d.x * p.b.w + d.y * p.b.z) / s2);
    loc.y = loc.y / max(p.c.z, 1e-4);
    let g = loc / max(p.c.xy, vec2<f32>(1.0)) + 0.5;
    return vec3<f32>(g, inside(g));
}
fn depth_x(g: vec2<f32>) -> f32 {
    // the clip is stored as plain 8-bit gray; the sRGB texture hands it back linear
    let d = gam(textureSampleLevel(aux, smp, g, 0.0).rgb).r;
    let span = p.a.x - p.a.y;
    return clamp((d - p.a.y) / select(span, 1e-4, abs(span) < 1e-4), 0.0, 1.0);
}
@fragment fn depth_show(i: V) -> @location(0) vec4<f32> {
    let s = at(i.uv);
    let g = depth_g(i.uv);
    if (g.z < 0.5) { return s; }
    return vec4<f32>(ungam(vec3<f32>(depth_x(g.xy))) * s.a, s.a);
}
// a.z = amount, a.w = fog color packed as r·65536 + g·256 + b
@fragment fn depth_fog(i: V) -> @location(0) vec4<f32> {
    let s = at(i.uv);
    let g = depth_g(i.uv);
    if (g.z < 0.5) { return s; }
    let k = u32(p.a.w);
    let col = ungam(vec3<f32>(f32((k >> 16u) & 255u), f32((k >> 8u) & 255u), f32(k & 255u)) / 255.0);
    let f = (1.0 - depth_x(g.xy)) * p.a.z;
    return vec4<f32>(mix(s.rgb, col * s.a, f), s.a);
}
// a.z = cut, a.w = softness (negative: keep what is far)
@fragment fn depth_keep(i: V) -> @location(0) vec4<f32> {
    let s = at(i.uv);
    let g = depth_g(i.uv);
    if (g.z < 0.5) { return s; }
    let soft = max(abs(p.a.w), 1e-3);
    var m = smoothstep(p.a.z - soft, p.a.z + soft, depth_x(g.xy));
    if (p.a.w < 0.0) { m = 1.0 - m; }
    return s * m;
}

// Mesh Warp / Liquify on the layer itself: aux = offsets of a grid of points over the layer's box
// (in box units, rg); a = (grid points x, grid points y, amount, height stretch),
// b = (layer center px, layer x axis px: cos·scale, sin·scale), c = (box w, box h) in layer px.
// A point moved by d shows what was at its rest place: find the source by stepping back.
@fragment fn displace(i: V) -> @location(0) vec4<f32> {
    let n = max(p.a.xy, vec2<f32>(2.0));
    let d = i.uv * p.px.xy - p.b.xy;
    let s2 = max(dot(p.b.zw, p.b.zw), 1e-12);
    var loc = vec2<f32>((d.x * p.b.z + d.y * p.b.w) / s2, (-d.x * p.b.w + d.y * p.b.z) / s2);
    loc.y = loc.y / max(p.a.w, 1e-4);
    let g = loc / max(p.c.xy, vec2<f32>(1.0)) + 0.5;
    if (any(g < vec2<f32>(0.0)) || any(g > vec2<f32>(1.0))) { return at(i.uv); }
    var s = g;
    for (var k = 0; k < 10; k++) {
        let f = (clamp(s, vec2<f32>(0.0), vec2<f32>(1.0)) * (n - 1.0) + 0.5) / n;
        s = g - textureSampleLevel(aux, smp, f, 0.0).xy * p.a.z;
    }
    var sl = (s - 0.5) * p.c.xy;
    sl.y = sl.y * p.a.w;
    let suv = (p.b.xy + vec2<f32>(sl.x * p.b.z - sl.y * p.b.w, sl.x * p.b.w + sl.y * p.b.z)) * p.px.zw;
    return at(suv) * inside(suv) * inside(s);
}

// a = (center u, center v, radius px, wavelength px), b = (amplitude px, phase turns, 0, 0)
@fragment fn ripple(i: V) -> @location(0) vec4<f32> {
    let c = p.a.xy * p.px.xy;
    let d = i.uv * p.px.xy - c;
    let r = length(d);
    if (r >= p.a.z || r < 0.001) { return at(i.uv); }
    let off = p.b.x * sin(6.2831853 * (r / max(p.a.w, 1.0) - p.b.y)) * (1.0 - r / p.a.z);
    return edge((c + d / r * (r + off)) * p.px.zw, 0.0);
}

// a = (offset x px, offset y px, scale, rot radians), b = (edges mode 0..2, 0, 0, 0)
@fragment fn xform(i: V) -> @location(0) vec4<f32> {
    let c = p.px.xy * 0.5;
    let d = i.uv * p.px.xy - c - p.a.xy;
    let cs = cos(-p.a.w);
    let sn = sin(-p.a.w);
    let inv_s = 1.0 / max(p.a.z, 0.01);
    let src = vec2<f32>(d.x * cs - d.y * sn, d.x * sn + d.y * cs) * inv_s + c;
    return edge(src * p.px.zw, p.b.x);
}
"#;

const ENTRIES: [&str; 44] = [
    "blur",
    "zoom",
    "sharpen",
    "glow_extract",
    "glow_combine",
    "grade",
    "key",
    "lens",
    "mask",
    "turb",
    "tile",
    "pixelate",
    "bulge", // 0..12
    "dblur",
    "minmax",
    "sweep",
    "optics",
    "glitch",
    "warp",
    "swirl",
    "swipe",
    "add_light",
    "toner",
    "bubble",
    "cwarp",
    "ripple", // 13..25
    "displace", // 26
    "copy",     // 27
    "matte",    // 28
    "blend",    // 29
    "halftone", // 30
    "posterize", // 31
    "depth_show", // 32
    "depth_fog",  // 33
    "depth_keep", // 34
    "fill",       // 35
    "gradient",   // 36
    "fractal",    // 37
    "levels",     // 38
    "radial",     // 39
    "outline",    // 40
    "shadow_make", // 41
    "shadow_combine", // 42
    "xform",          // 43
];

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
    /// `place`: the layer box the tiles repeat (set by the renderer), else the frame
    Tile { size: [f32; 2], mirror: f32, phase: f32, columns: f32, offset: [f32; 2], out: [f32; 2], place: Option<Placement> },
    Pixelate([f32; 2]),
    Bulge {
        center: [f32; 2],
        radius: f32,
        amount: f32,
    },
    /// 2D frame transform (Shake / Wiggle on adjustment layers)
    Transform {
        offset: [f32; 2],
        scale: f32,
        rot: f32,
        edges: f32,
    },
    /// unit direction, length in target px
    DirBlur {
        dir: [f32; 2],
        length: f32,
    },
    /// passes of (horizontal?, vertical?, minimum?) in order
    Minimax {
        radius: f32,
        ops: Vec<(bool, bool, bool)>,
    },
    Sweep {
        a: [f32; 4],
        b: [f32; 4],
        c: [f32; 4],
    },
    Optics {
        center: [f32; 2],
        half_fov: f32,
        reverse: f32,
        edge_px: f32,
    },
    Glitch {
        a: [f32; 4],
        b: [f32; 4],
    },
    Warp {
        a: [f32; 4],
        b: [f32; 4],
        vertical: f32,
    },
    Swirl {
        center: [f32; 2],
        radius: f32,
        angle: f32,
    },
    Swipe {
        dir: [f32; 2],
        offset: f32,
        blur: f32,
        edges: f32,
    },
    Bloom {
        threshold: f32,
        sigma: f32,
        exposure: f32,
        falloff: f32,
        tint: [f32; 3],
    },
    Toner {
        shadows: [f32; 3],
        mids: [f32; 3],
        highs: [f32; 3],
        blend: f32,
    },
    Halftone { abc: [[f32; 4]; 3] },
    Posterize { levels: f32, solarize: f32, blend: f32 },
    Fill { color: [f32; 3], opacity: f32 },
    /// points in % of the frame, colors linear, shape 0 linear / 1 radial
    Gradient { from: [f32; 2], to: [f32; 2], c0: [f32; 3], c1: [f32; 3], shape: f32, blend: f32 },
    Fractal { scale: f32, contrast: f32, brightness: f32, octaves: f32, offset: [f32; 2], evolution: f32, turbulent: f32, invert: f32, opacity: f32 },
    Levels { input: [f32; 2], gamma: f32, output: [f32; 2] },
    /// center in % of the frame
    Radial { center: [f32; 2], amount: f32, zoom: f32 },
    Outline { color: [f32; 3], width: f32, opacity: f32 },
    Shadow { color: [f32; 3], opacity: f32, offset: [f32; 2], sigma: f32, only: f32 },
    Bubble {
        amount: f32,
        size: f32,
        evolution: f32,
        seed: f32,
    },
    ChromaWarp {
        amount: f32,
        size: f32,
        octaves: f32,
        evolution: f32,
        spread: f32,
        seed: f32,
    },
    Ripple {
        center: [f32; 2],
        radius: f32,
        wavelength: f32,
        amplitude: f32,
        phase: f32,
    },
    /// AI depth (Depth Map): `entry` 32 show, 33 fog, 34 keep; `a` as in the shader; `video` is
    /// the depth clip's frame, `place` where the layer sits (set by the renderer)
    Depth { entry: usize, a: [f32; 4], place: Option<Placement>, video: Option<crate::render::VideoKey> },
    /// grid points (cols + 1, rows + 1) and their offsets in the layer's own pixels; `place` puts
    /// the grid on the layer (`place_on_layer`), else it covers the frame (offsets in comp px)
    Displace { points: [u32; 2], offsets: Vec<[f32; 2]>, amount: f32, res: f32, place: Option<Placement> },
}

/// Where a layer sits in the target: center (px), its x axis (cos·scale, sin·scale in target px per
/// layer px), its box (layer px) and its height stretch (Scale Y ÷ Scale).
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub center: [f32; 2],
    pub axis: [f32; 2],
    pub size: [f32; 2],
    pub stretch: f32,
}

/// Put the layer's Mesh Warp / Liquify grids and Depth Map on the layer, so they ride along with it.
pub fn place_on_layer(fx: &mut [Fx], place: Placement) {
    for f in fx {
        if let Fx::Displace { place: p, .. } | Fx::Depth { place: p, .. } | Fx::Tile { place: p, .. } = f {
            *p = Some(place);
        }
    }
}

/// Hand Depth Map its depth clip frame (none yet: the effect passes the picture through).
pub fn set_depth(fx: &mut [Fx], video: Option<crate::render::VideoKey>) {
    for f in fx {
        if let Fx::Depth { video: v, .. } = f {
            v.clone_from(&video);
        }
    }
}

/// f32 → IEEE half (for the small offset texture of Mesh Warp / Liquify).
fn half(v: f32) -> u16 {
    let b = v.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xFF) as i32 - 127 + 15;
    let man = b & 0x7F_FFFF;
    if exp <= 0 {
        return sign; // too small: zero
    }
    if exp >= 31 {
        return sign | 0x7C00;
    }
    sign | ((exp as u16) << 10) | (man >> 13) as u16
}

/// AE angles: 0° points up, clockwise. As a unit vector in y-down picture space.
fn ae_dir(deg: f32) -> [f32; 2] {
    let r = deg.to_radians();
    [r.sin(), -r.cos()]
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
            EffectKind::ZoomBlur => Fx::Zoom { center: [v(1) / 100.0, v(2) / 100.0], amount: v(0) / 100.0, mode: e.choice(3, t) as f32 },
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
                out: [v(7) / 100.0, v(8) / 100.0],
                place: None,
            },
            EffectKind::Pixelate => {
                let b = v(0) * res;
                Fx::Pixelate(match e.choice(1, t) {
                    1 => [b * 2.0, b],
                    2 => [b, b * 2.0],
                    _ => [b, b],
                })
            }
            EffectKind::Bulge => Fx::Bulge {
                center: [v(2) / 100.0, v(3) / 100.0],
                radius: v(1) * res,
                amount: v(0) / 100.0,
            },
            EffectKind::DirectionalBlur => Fx::DirBlur {
                dir: ae_dir(v(0)),
                length: v(1) * res,
            },
            EffectKind::Minimax => {
                let (h, vv) = match e.choice(2, t) {
                    1 => (true, false),
                    2 => (false, true),
                    _ => (true, true),
                };
                let ops = match e.choice(0, t) {
                    1 => vec![(h, vv, true)],
                    2 => vec![(h, vv, true), (h, vv, false)],
                    3 => vec![(h, vv, false), (h, vv, true)],
                    _ => vec![(h, vv, false)],
                };
                Fx::Minimax {
                    radius: v(1) * res,
                    ops,
                }
            }
            EffectKind::LightSweep => {
                let c = e.color(8, t).map(lin);
                Fx::Sweep {
                    a: [v(0) / 100.0, v(1) / 100.0, v(2).to_radians(), v(4) * res],
                    b: [c[0], c[1], c[2], v(5) / 100.0],
                    c: [
                        v(6) / 100.0,
                        v(7) * res,
                        e.choice(3, t) as f32,
                        e.choice(9, t) as f32,
                    ],
                }
            }
            // the FOV edge radius is filled in by `apply`, which knows the buffer size
            EffectKind::Optics => Fx::Optics {
                center: [v(3) / 100.0, v(4) / 100.0],
                half_fov: (v(0) / 2.0).to_radians(),
                reverse: e.choice(1, t) as f32,
                edge_px: e.choice(2, t) as f32,
            },
            EffectKind::Glitch => {
                // a new glitch pattern Speed times a second
                let step = (t * e.value(4, t)).floor() as f32;
                Fx::Glitch {
                    a: [v(0) * res, v(1) * res, v(3) * res, step],
                    b: [v(2) / 100.0, v(6), v(5) / 100.0, (2.0 * res).max(1.0)],
                }
            }
            EffectKind::Warp => {
                let size = v(7) / 100.0;
                Fx::Warp {
                    a: [v(5) / 100.0, v(6) / 100.0, size / 2.0, size / 2.0],
                    b: [
                        e.choice(0, t) as f32,
                        v(1) / 100.0,
                        v(2) / 100.0,
                        v(3) / 100.0,
                    ],
                    vertical: e.choice(4, t) as f32,
                }
            }
            EffectKind::Swirl => Fx::Swirl {
                center: [v(2) / 100.0, v(3) / 100.0],
                radius: v(1) * res,
                angle: v(0).to_radians(),
            },
            // progress is a fraction of the distance that takes the picture fully out; `apply` scales it
            EffectKind::Swipe => Fx::Swipe {
                dir: ae_dir(v(1)),
                offset: v(0) / 100.0,
                blur: v(2) * res,
                edges: e.choice(3, t) as f32,
            },
            EffectKind::Bloom => Fx::Bloom {
                threshold: v(2) / 100.0,
                sigma: v(0) * res / 2.0,
                exposure: v(1),
                falloff: v(3) / 100.0,
                tint: e.color(4, t).map(lin),
            },
            EffectKind::Toner => Fx::Toner {
                shadows: e.color(0, t).map(lin),
                mids: e.color(1, t).map(lin),
                highs: e.color(2, t).map(lin),
                blend: v(3) / 100.0,
            },
            EffectKind::Halftone => {
                let (ink, paper) = (e.color(4, t).map(lin), e.color(5, t).map(lin));
                // Contrast -100..100 % → 0..∞ slope around the middle (1 = as is)
                let k = (v(6) / 100.0 * 2.0).exp2();
                Fx::Halftone {
                    abc: [
                        [(v(2) * res).max(2.0), v(3).to_radians(), e.choice(0, t) as f32, e.choice(1, t) as f32],
                        [ink[0], ink[1], ink[2], v(7) / 100.0],
                        [paper[0], paper[1], paper[2], k],
                    ],
                }
            }
            EffectKind::Posterize => Fx::Posterize { levels: v(0).round(), solarize: v(1) / 100.0, blend: v(2) / 100.0 },
            EffectKind::Fill => Fx::Fill { color: e.color(0, t).map(lin), opacity: v(1) / 100.0 },
            EffectKind::GradientRamp => Fx::Gradient {
                from: [v(1) / 100.0, v(2) / 100.0],
                to: [v(4) / 100.0, v(5) / 100.0],
                c0: e.color(3, t).map(lin),
                c1: e.color(6, t).map(lin),
                shape: e.choice(0, t) as f32,
                blend: v(7) / 100.0,
            },
            EffectKind::FractalNoise => Fx::Fractal {
                scale: v(3) * res,
                contrast: v(1) / 100.0,
                brightness: v(2) / 100.0,
                octaves: v(4).round(),
                offset: [v(7) * res, v(8) * res],
                // Evolution + Speed in turns of the noise's depth
                evolution: ((e.value(5, t) + e.value(6, t) * t) / 360.0) as f32,
                turbulent: e.choice(0, t) as f32,
                invert: e.choice(9, t) as f32,
                opacity: v(10) / 100.0,
            },
            EffectKind::Levels => Fx::Levels { input: [v(0) / 255.0, v(1) / 255.0], gamma: v(2), output: [v(3) / 255.0, v(4) / 255.0] },
            EffectKind::RadialBlur => Fx::Radial { center: [v(1) / 100.0, v(2) / 100.0], amount: v(0), zoom: e.choice(3, t) as f32 },
            EffectKind::Outline => Fx::Outline { color: e.color(0, t).map(lin), width: v(1) * res, opacity: v(2) / 100.0 },
            EffectKind::DropShadow => {
                // AE direction: 0° points up, clockwise; the shadow goes that way
                let d = ae_dir(v(2));
                Fx::Shadow { color: e.color(0, t).map(lin), opacity: v(1) / 100.0, offset: [d[0] * v(3) * res, d[1] * v(3) * res], sigma: v(4) * res / 2.0, only: e.choice(5, t) as f32 }
            }
            EffectKind::BubbleWarp => Fx::Bubble {
                amount: v(0) * res,
                size: v(1) * res,
                evolution: ((e.value(2, t) + e.value(3, t) * t).to_radians()) as f32,
                seed: v(4),
            },
            EffectKind::ChromaWarp => Fx::ChromaWarp {
                amount: v(0) * res,
                size: v(1) * res,
                octaves: v(3).round(),
                evolution: ((e.value(4, t) + e.value(5, t) * t) / 360.0) as f32,
                spread: v(2) / 100.0,
                seed: v(6),
            },
            EffectKind::Ripple => Fx::Ripple {
                center: [v(0) / 100.0, v(1) / 100.0],
                radius: v(2) * res,
                wavelength: v(3) * res,
                amplitude: v(4) * res,
                phase: (e.value(5, t) * t + e.value(6, t) / 360.0) as f32,
            },
            EffectKind::DepthMap => {
                let (near, far) = (v(1) / 100.0, v(2) / 100.0);
                let (cut, soft) = (v(3) / 100.0, v(4) / 100.0);
                let c = e.color(6, t);
                let packed = ((c[0] * 255.0).round() as u32) << 16 | ((c[1] * 255.0).round() as u32) << 8 | (c[2] * 255.0).round() as u32;
                let (entry, a) = match e.choice(0, t) {
                    0 => (32, [near, far, 0.0, 0.0]),
                    1 => (33, [near, far, v(5) / 100.0, packed as f32]),
                    2 => (34, [near, far, cut, soft]),
                    _ => (34, [near, far, cut, -soft.max(1e-3)]),
                };
                Fx::Depth { entry, a, place: None, video: None }
            }
            EffectKind::MeshWarp | EffectKind::Liquify => {
                let g = e.grid.as_ref()?;
                let amount = (e.value(if e.kind == EffectKind::MeshWarp { 2 } else { 4 }, t) / 100.0) as f32;
                let at = g.at(t);
                // Mesh Warp bends along curves between its few points; Liquify's dense field is used as is
                let (points, offs) = if e.kind == EffectKind::MeshWarp {
                    // a few samples per cell so the curves stay smooth on fine grids too
                    let n = (g.cols.max(g.rows) * 4).clamp(32, 128);
                    ([n as u32 + 1; 2], g.smooth(&at, n))
                } else {
                    ([g.cols as u32 + 1, g.rows as u32 + 1], at)
                };
                Fx::Displace { points, offsets: offs.iter().map(|o| [o[0] as f32, o[1] as f32]).collect(), amount, res, place: None }
            }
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
        // preview, export and nested comps can each want their own size
        if self.pools.len() >= 4 {
            self.pools.remove(0);
        }
        // 0/1 ping-pong, 2/3 scratch, 4 a track matte, 5 the frame under a blended layer
        let tex: Vec<wgpu::Texture> = (0..6)
            .map(|_| {
                rs.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("km_fx_buffer"),
                    size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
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
    fn pass(
        &self,
        rs: &egui_wgpu::RenderState,
        enc: &mut wgpu::CommandEncoder,
        pool: &Pool,
        entry: usize,
        src: usize,
        aux: usize,
        dst: usize,
        a: [f32; 4],
        b: [f32; 4],
    ) {
        self.pass_views(
            rs,
            enc,
            pool,
            entry,
            &pool.views[src],
            &pool.views[aux],
            dst,
            [a, b, [0.0; 4]],
        );
    }

    /// A pass that needs a third vec4 of params.
    #[allow(clippy::too_many_arguments)]
    fn pass3(
        &self,
        rs: &egui_wgpu::RenderState,
        enc: &mut wgpu::CommandEncoder,
        pool: &Pool,
        entry: usize,
        src: usize,
        dst: usize,
        abc: [[f32; 4]; 3],
    ) {
        self.pass_views(
            rs,
            enc,
            pool,
            entry,
            &pool.views[src],
            &pool.views[src],
            dst,
            abc,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn pass_views(
        &self,
        rs: &egui_wgpu::RenderState,
        enc: &mut wgpu::CommandEncoder,
        pool: &Pool,
        entry: usize,
        src: &wgpu::TextureView,
        aux: &wgpu::TextureView,
        dst: usize,
        abc: [[f32; 4]; 3],
    ) {
        self.pass_into(rs, enc, pool, entry, src, aux, &pool.views[dst], abc);
    }

    /// A pass that writes into any view of the pool's size (the frame, for blend modes).
    #[allow(clippy::too_many_arguments)]
    fn pass_into(&self, rs: &egui_wgpu::RenderState, enc: &mut wgpu::CommandEncoder, pool: &Pool, entry: usize, src: &wgpu::TextureView, aux: &wgpu::TextureView, dst: &wgpu::TextureView, [a, b, c]: [[f32; 4]; 3]) {
        let [w, h] = pool.size.map(|v| v as f32);
        let params: [[f32; 4]; 4] = [a, b, c, [w, h, 1.0 / w, 1.0 / h]];
        let ubuf = rs
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("km_fx_params"),
                contents: bytemuck::cast_slice(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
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
                view: dst,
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
        // separable: horizontal into tmp, vertical back (a one-direction blur copies back unchanged).
        // A pass takes 65 taps, so a wide one skips pixels; blurs add up (σ² + σ² …), so big ones
        // run as a chain where each pass is at most 8× what is already blurred and the taps never skip detail.
        for s in blur_chain(sigma) {
            self.pass(rs, enc, pool, 0, buf, buf, tmp, [if h { 1.0 } else { 0.0 }, 0.0, s, 0.0], [0.0; 4]);
            self.pass(rs, enc, pool, 0, tmp, tmp, buf, [0.0, if v { 1.0 } else { 0.0 }, if v { s } else { 0.001 }, 0.0], [0.0; 4]);
        }
    }

    /// Cut the picture in buffer `cur` with a mask coverage texture. Returns the buffer now holding it.
    pub fn apply_mask(&self, rs: &egui_wgpu::RenderState, enc: &mut wgpu::CommandEncoder, pool: &Pool, cur: usize, mask: &wgpu::TextureView) -> usize {
        let other = 1 - cur;
        self.pass_views(
            rs,
            enc,
            pool,
            8,
            &pool.views[cur],
            mask,
            other,
            [[0.0; 4]; 3],
        );
        other
    }

    /// Copy buffer `cur` into buffer `dst` (parks a track matte in 4).
    pub fn store(&self, rs: &egui_wgpu::RenderState, enc: &mut wgpu::CommandEncoder, pool: &Pool, cur: usize, dst: usize) {
        self.pass_views(rs, enc, pool, 27, &pool.views[cur], &pool.views[cur], dst, [[0.0; 4]; 3]);
    }

    /// Cut buffer `cur` by the matte in buffer 4 (mode: 0 alpha, 1 alpha inverted, 2 luma, 3 luma inverted).
    pub fn apply_matte(&self, rs: &egui_wgpu::RenderState, enc: &mut wgpu::CommandEncoder, pool: &Pool, cur: usize, mode: u32) -> usize {
        let other = 1 - cur;
        self.pass_views(rs, enc, pool, 28, &pool.views[cur], &pool.views[4], other, [[mode as f32, 0.0, 0.0, 0.0], [0.0; 4], [0.0; 4]]);
        other
    }

    /// Blend buffer `cur` over the frame copy in buffer 5, writing the result to `frame`.
    pub fn blend_onto(&self, rs: &egui_wgpu::RenderState, enc: &mut wgpu::CommandEncoder, pool: &Pool, cur: usize, frame: &wgpu::TextureView, mode: f32) {
        self.pass_into(rs, enc, pool, 29, &pool.views[cur], &pool.views[5], frame, [[mode, 0.0, 0.0, 0.0], [0.0; 4], [0.0; 4]]);
    }

    /// Depth Map with its depth frame `depth` (the renderer looks the frame up).
    pub fn apply_depth(&self, rs: &egui_wgpu::RenderState, enc: &mut wgpu::CommandEncoder, pool: &Pool, cur: usize, fx: &Fx, depth: &wgpu::TextureView) -> usize {
        let Fx::Depth { entry, a, place: Some(pl), .. } = fx else { return cur };
        let other = 1 - cur;
        self.pass_views(rs, enc, pool, *entry, &pool.views[cur], depth, other, [*a, [pl.center[0], pl.center[1], pl.axis[0], pl.axis[1]], [pl.size[0], pl.size[1], pl.stretch, 0.0]]);
        other
    }

    /// Run one effect on the picture in buffer `cur` (0 or 1). Returns the buffer now holding it.
    pub fn apply(&self, rs: &egui_wgpu::RenderState, enc: &mut wgpu::CommandEncoder, pool: &Pool, cur: usize, fx: &Fx) -> usize {
        let other = 1 - cur;
        let [w, h] = pool.size.map(|v| v as f32);
        match fx {
            Fx::Minimax { radius, ops } => {
                let mut cur = cur;
                for &(hz, vt, min) in ops {
                    for (on, dir) in [(hz, [1.0, 0.0]), (vt, [0.0, 1.0])] {
                        if on && *radius > 0.0 {
                            self.pass(
                                rs,
                                enc,
                                pool,
                                14,
                                cur,
                                cur,
                                1 - cur,
                                [dir[0], dir[1], *radius, if min { 1.0 } else { 0.0 }],
                                [0.0; 4],
                            );
                            cur = 1 - cur;
                        }
                    }
                }
                return cur;
            }
            Fx::Displace { points, offsets, amount, res, place } => {
                // not placed on a layer: the grid covers the frame, offsets in comp pixels
                let pl = place.unwrap_or(Placement { center: [w / 2.0, h / 2.0], axis: [*res, 0.0], size: [w / res.max(1e-6), h / res.max(1e-6)], stretch: 1.0 });
                // the offsets as a small half-float texture in box units; the sampler blends between points
                let data: Vec<u16> = offsets.iter().flat_map(|o| [half(o[0] / pl.size[0].max(1.0)), half(o[1] / pl.size[1].max(1.0)), 0, 0]).collect();
                let size = wgpu::Extent3d { width: points[0], height: points[1], depth_or_array_layers: 1 };
                let tex = rs.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("km_displace"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                rs.queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    bytemuck::cast_slice(&data),
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(points[0] * 8), rows_per_image: Some(points[1]) },
                    size,
                );
                let view = tex.create_view(&Default::default());
                self.pass_views(rs, enc, pool, 26, &pool.views[cur], &view, other, [[points[0] as f32, points[1] as f32, *amount, pl.stretch], [pl.center[0], pl.center[1], pl.axis[0], pl.axis[1]], [pl.size[0], pl.size[1], 0.0, 0.0]]);
                return other;
            }
            Fx::Bloom {
                threshold,
                sigma,
                exposure,
                falloff,
                tint,
            } => {
                // the bright part, blurred wider and wider (each level on top of the last), every
                // level added on: a hot core with a long soft tail
                self.pass(
                    rs,
                    enc,
                    pool,
                    3,
                    cur,
                    cur,
                    2,
                    [*threshold, 0.0, 0.0, 0.0],
                    [tint[0], tint[1], tint[2], 0.0],
                );
                let (mut cur, mut prev) = (cur, 0.0f32);
                let keep = 1.0 - 0.5 * falloff;
                for lvl in 0..6 {
                    let s = sigma / 2f32.powi(5 - lvl);
                    let inc = (s * s - prev * prev).max(0.0).sqrt();
                    prev = s;
                    self.blur(rs, enc, pool, 2, 3, inc.max(0.5), true, true);
                    let weight = exposure * 0.9 * keep.powi(lvl);
                    self.pass(
                        rs,
                        enc,
                        pool,
                        21,
                        cur,
                        2,
                        1 - cur,
                        [0.0; 4],
                        [0.0, 0.0, 0.0, weight],
                    );
                    cur = 1 - cur;
                }
                return cur;
            }
            _ => {}
        }
        match *fx {
            Fx::Minimax { .. } | Fx::Bloom { .. } | Fx::Displace { .. } => unreachable!("handled above"),
            Fx::Depth { .. } => return cur, // needs its depth frame: `apply_depth`
            Fx::DirBlur { dir, length } => {
                self.pass(
                    rs,
                    enc,
                    pool,
                    13,
                    cur,
                    cur,
                    other,
                    [dir[0], dir[1], length, 0.0],
                    [0.0; 4],
                );
                other
            }
            Fx::Sweep { a, b, c } => {
                self.pass3(rs, enc, pool, 15, cur, other, [a, b, c]);
                other
            }
            Fx::Optics {
                center,
                half_fov,
                reverse,
                edge_px,
            } => {
                let r = match edge_px as u32 {
                    1 => h / 2.0,
                    2 => (w * w + h * h).sqrt() / 2.0,
                    _ => w / 2.0,
                };
                self.pass(
                    rs,
                    enc,
                    pool,
                    16,
                    cur,
                    cur,
                    other,
                    [center[0], center[1], half_fov, reverse],
                    [r, 0.0, 0.0, 0.0],
                );
                other
            }
            Fx::Glitch { a, b } => {
                self.pass(rs, enc, pool, 17, cur, cur, other, a, b);
                other
            }
            Fx::Warp { a, b, vertical } => {
                self.pass3(
                    rs,
                    enc,
                    pool,
                    18,
                    cur,
                    other,
                    [a, b, [vertical, 0.0, 0.0, 0.0]],
                );
                other
            }
            Fx::Swirl {
                center,
                radius,
                angle,
            } => {
                self.pass(
                    rs,
                    enc,
                    pool,
                    19,
                    cur,
                    cur,
                    other,
                    [center[0], center[1], radius, angle],
                    [0.0; 4],
                );
                other
            }
            Fx::Swipe {
                dir,
                offset,
                blur,
                edges,
            } => {
                // 100% = far enough along `dir` for the whole frame to leave
                let travel = dir[0].abs() * w + dir[1].abs() * h;
                self.pass(
                    rs,
                    enc,
                    pool,
                    20,
                    cur,
                    cur,
                    other,
                    [dir[0], dir[1], offset * travel, blur],
                    [edges, 0.0, 0.0, 0.0],
                );
                other
            }
            Fx::Toner {
                shadows,
                mids,
                highs,
                blend,
            } => {
                let c3 = |c: [f32; 3], w: f32| [c[0], c[1], c[2], w];
                self.pass3(
                    rs,
                    enc,
                    pool,
                    22,
                    cur,
                    other,
                    [c3(shadows, blend), c3(mids, 0.0), c3(highs, 0.0)],
                );
                other
            }
            Fx::Bubble {
                amount,
                size,
                evolution,
                seed,
            } => {
                self.pass(
                    rs,
                    enc,
                    pool,
                    23,
                    cur,
                    cur,
                    other,
                    [amount, size, evolution, seed],
                    [0.0; 4],
                );
                other
            }
            Fx::ChromaWarp {
                amount,
                size,
                octaves,
                evolution,
                spread,
                seed,
            } => {
                self.pass(
                    rs,
                    enc,
                    pool,
                    24,
                    cur,
                    cur,
                    other,
                    [amount, size, octaves, evolution],
                    [spread, seed, 0.0, 0.0],
                );
                other
            }
            Fx::Ripple {
                center,
                radius,
                wavelength,
                amplitude,
                phase,
            } => {
                self.pass(
                    rs,
                    enc,
                    pool,
                    25,
                    cur,
                    cur,
                    other,
                    [center[0], center[1], radius, wavelength],
                    [amplitude, phase, 0.0, 0.0],
                );
                other
            }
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
            Fx::Tile { size, mirror, phase, columns, offset, out, place } => {
                // not placed on a layer: the frame is the tile
                let pl = place.unwrap_or(Placement { center: [w / 2.0, h / 2.0], axis: [1.0, 0.0], size: [w, h], stretch: 1.0 });
                let ax = [pl.axis[0] * pl.size[0], pl.axis[1] * pl.size[0]];
                let tall = pl.size[1] * pl.stretch / pl.size[0].max(1e-6);
                let sign = |on: f32, v: f32| if on > 0.5 { -v } else { v };
                let abc = [
                    [size[0], size[1], sign(mirror, out[0]), sign(columns, out[1])],
                    [phase, offset[0], offset[1], tall],
                    [pl.center[0], pl.center[1], ax[0], ax[1]],
                ];
                self.pass3(rs, enc, pool, 10, cur, other, abc);
                other
            }
            Fx::Pixelate(b) => {
                self.pass(rs, enc, pool, 11, cur, cur, other, [b[0], b[1], 0.0, 0.0], [0.0; 4]);
                other
            }
            Fx::Halftone { abc } => {
                self.pass3(rs, enc, pool, 30, cur, other, abc);
                other
            }
            Fx::Posterize { levels, solarize, blend } => {
                self.pass(rs, enc, pool, 31, cur, cur, other, [levels, solarize, blend, 0.0], [0.0; 4]);
                other
            }
            Fx::Fill { color, opacity } => {
                self.pass(rs, enc, pool, 35, cur, cur, other, [color[0], color[1], color[2], opacity], [0.0; 4]);
                other
            }
            Fx::Gradient { from, to, c0, c1, shape, blend } => {
                let abc = [[from[0] * w, from[1] * h, to[0] * w, to[1] * h], [c0[0], c0[1], c0[2], shape], [c1[0], c1[1], c1[2], blend]];
                self.pass3(rs, enc, pool, 36, cur, other, abc);
                other
            }
            Fx::Fractal { scale, contrast, brightness, octaves, offset, evolution, turbulent, invert, opacity } => {
                let abc = [[scale, contrast, brightness, octaves], [offset[0], offset[1], evolution, turbulent], [invert, opacity, 0.0, 0.0]];
                self.pass3(rs, enc, pool, 37, cur, other, abc);
                other
            }
            Fx::Levels { input, gamma, output } => {
                self.pass(rs, enc, pool, 38, cur, cur, other, [input[0], input[1], gamma, 0.0], [output[0], output[1], 0.0, 0.0]);
                other
            }
            Fx::Radial { center, amount, zoom } => {
                self.pass(rs, enc, pool, 39, cur, cur, other, [center[0] * w, center[1] * h, amount, zoom], [0.0; 4]);
                other
            }
            Fx::Outline { color, width, opacity } => {
                self.pass(rs, enc, pool, 40, cur, cur, other, [width, opacity, 0.0, 0.0], [color[0], color[1], color[2], 0.0]);
                other
            }
            Fx::Shadow { color, opacity, offset, sigma, only } => {
                self.pass(rs, enc, pool, 41, cur, cur, 2, [offset[0], offset[1], opacity, 0.0], [color[0], color[1], color[2], 0.0]);
                self.blur(rs, enc, pool, 2, 3, sigma.max(0.0), true, true);
                self.pass(rs, enc, pool, 42, cur, 2, other, [only, 0.0, 0.0, 0.0], [0.0; 4]);
                other
            }
            Fx::Bulge { center, radius, amount } => {
                self.pass(rs, enc, pool, 12, cur, cur, other, [center[0], center[1], radius, amount], [0.0; 4]);
                other
            }
            Fx::Transform { offset, scale, rot, edges } => {
                self.pass(rs, enc, pool, 43, cur, cur, other, [offset[0], offset[1], scale, rot], [edges, 0.0, 0.0, 0.0]);
                other
            }
        }
    }
}

/// The pass sizes that add up to a Gaussian blur of `sigma`: one pass up to 10 px, then each next
/// pass at most 8× the blur so far (its tap spacing, 3σ/32, stays under what is already smooth).
fn blur_chain(sigma: f32) -> Vec<f32> {
    let (mut done, mut out) = (0.0f32, Vec::new());
    while sigma * sigma - done * done > 0.01 {
        let s = (sigma * sigma - done * done).sqrt().min(10.0f32.max(done * 8.0));
        out.push(s);
        done = (done * done + s * s).sqrt();
    }
    out
}

#[cfg(test)]
mod chain_tests {
    #[test]
    fn blur_chain_adds_up() {
        for sigma in [0.5f32, 10.0, 30.0, 200.0, 2000.0] {
            let c = super::blur_chain(sigma);
            let total = c.iter().map(|s| s * s).sum::<f32>().sqrt();
            assert!((total - sigma).abs() < 0.05 * sigma.max(1.0), "{sigma}: {c:?}");
            assert!(c.len() <= 5, "{sigma}: {c:?}");
        }
        assert_eq!(super::blur_chain(8.0).len(), 1);
    }
}
