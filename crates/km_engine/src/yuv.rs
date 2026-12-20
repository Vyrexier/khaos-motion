//! YUV 4:2:0 to and from RGBA (BT.601, video range) for the phone's video decoder and encoder
//! (media_android, encode_android). Kept apart so the desktop's tests check the maths.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

// MediaCodecInfo.CodecCapabilities colour formats
pub(crate) const COLOR_I420: i32 = 19;
pub(crate) const COLOR_I420_PACKED: i32 = 20;
pub(crate) const COLOR_NV12: i32 = 21;
pub(crate) const COLOR_NV12_PACKED: i32 = 39;
/// "flexible": in a memory buffer decoders lay it out as I420
pub(crate) const COLOR_FLEXIBLE: i32 = 0x7F42_0888;

/// One YUV 4:2:0 picture: each plane with its row stride and the step between samples.
pub(crate) struct Planes<'a> {
    pub y: &'a [u8],
    pub ys: usize,
    pub u: &'a [u8],
    pub us: usize,
    pub up: usize,
    pub v: &'a [u8],
    pub vs: usize,
    pub vp: usize,
}

impl Planes<'_> {
    /// The `crop` part to RGBA at `size`, turned upright, nearest sample (BT.601).
    pub(crate) fn to_rgba(&self, crop: [usize; 4], rot: i32, size: [u32; 2]) -> Vec<u8> {
        let (ow, oh) = (size[0] as usize, size[1] as usize);
        let mut px = vec![255u8; ow * oh * 4];
        let [cx, cy, sw, sh] = crop;
        let (sw, sh) = (sw.max(1), sh.max(1));
        // size of the upright picture, in source pixels
        let (uw, uh) = if rot % 180 == 90 { (sh, sw) } else { (sw, sh) };
        for oy in 0..oh {
            let ry = (oy * uh / oh).min(uh - 1);
            for ox in 0..ow {
                let rx = (ox * uw / ow).min(uw - 1);
                // upright (rx, ry) back to the stored picture
                let (sx, sy) = match rot {
                    90 => (ry, sh - 1 - rx),
                    180 => (sw - 1 - rx, sh - 1 - ry),
                    270 => (sw - 1 - ry, rx),
                    _ => (rx, ry),
                };
                let (sx, sy) = (sx + cx, sy + cy);
                let yy = *self.y.get(sy * self.ys + sx).unwrap_or(&0) as f32 - 16.0;
                let uu = *self.u.get((sy / 2) * self.us + (sx / 2) * self.up).unwrap_or(&128) as f32 - 128.0;
                let vv = *self.v.get((sy / 2) * self.vs + (sx / 2) * self.vp).unwrap_or(&128) as f32 - 128.0;
                let c = 1.164 * yy;
                let o = (oy * ow + ox) * 4;
                px[o] = (c + 1.596 * vv).clamp(0.0, 255.0) as u8;
                px[o + 1] = (c - 0.392 * uu - 0.813 * vv).clamp(0.0, 255.0) as u8;
                px[o + 2] = (c + 2.017 * uu).clamp(0.0, 255.0) as u8;
            }
        }
        px
    }
}

/// RGBA to the encoder's YUV 4:2:0 (BT.601, video range): `color` NV12 or I420, rows `stride`
/// bytes apart, `slice` rows per luma plane.
pub(crate) fn to_yuv(rgba: &[u8], size: [usize; 2], color: i32, stride: usize, slice: usize) -> Vec<u8> {
    let [w, h] = size;
    let mut out = vec![0u8; stride * slice * 3 / 2];
    let px = |x: usize, y: usize| {
        let i = (y.min(h - 1) * w + x.min(w - 1)) * 4;
        (rgba.get(i).copied().unwrap_or(0) as f32, rgba.get(i + 1).copied().unwrap_or(0) as f32, rgba.get(i + 2).copied().unwrap_or(0) as f32)
    };
    for y in 0..h {
        for x in 0..w {
            let (r, g, b) = px(x, y);
            out[y * stride + x] = (16.0 + 0.257 * r + 0.504 * g + 0.098 * b).round().clamp(0.0, 255.0) as u8;
        }
    }
    let uv0 = stride * slice;
    for y in 0..h.div_ceil(2) {
        for x in 0..w.div_ceil(2) {
            // the 2 × 2 block's average
            let mut s = (0.0, 0.0, 0.0);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (r, g, b) = px(2 * x + dx, 2 * y + dy);
                s = (s.0 + r / 4.0, s.1 + g / 4.0, s.2 + b / 4.0);
            }
            let u = (128.0 - 0.148 * s.0 - 0.291 * s.1 + 0.439 * s.2).round().clamp(0.0, 255.0) as u8;
            let v = (128.0 + 0.439 * s.0 - 0.368 * s.1 - 0.071 * s.2).round().clamp(0.0, 255.0) as u8;
            if color == COLOR_NV12 {
                let i = uv0 + y * stride + 2 * x;
                out[i] = u;
                out[i + 1] = v;
            } else {
                let q = (stride / 2) * (slice / 2);
                out[uv0 + y * (stride / 2) + x] = u;
                out[uv0 + q + y * (stride / 2) + x] = v;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A colour through the encoder's YUV and back comes out (nearly) the same, in both layouts.
    #[test]
    fn round_trip() {
        let (w, h, stride, slice) = (4usize, 4usize, 8usize, 6usize);
        for color in [COLOR_NV12, COLOR_I420] {
            for rgb in [[255u8, 0, 0], [0, 255, 0], [28, 79, 253], [255, 255, 255], [10, 10, 10]] {
                let rgba: Vec<u8> = (0..w * h).flat_map(|_| [rgb[0], rgb[1], rgb[2], 255]).collect();
                let yuv = to_yuv(&rgba, [w, h], color, stride, slice);
                let uv = stride * slice;
                let p = if color == COLOR_NV12 {
                    Planes { y: &yuv, ys: stride, u: &yuv[uv..], us: stride, up: 2, v: &yuv[uv + 1..], vs: stride, vp: 2 }
                } else {
                    Planes { y: &yuv, ys: stride, u: &yuv[uv..], us: stride / 2, up: 1, v: &yuv[uv + (stride / 2) * (slice / 2)..], vs: stride / 2, vp: 1 }
                };
                let back = p.to_rgba([0, 0, w, h], 0, [w as u32, h as u32]);
                for c in 0..3 {
                    assert!((back[c] as i32 - rgb[c] as i32).abs() <= 4, "{color} {rgb:?} -> {:?}", &back[..3]);
                }
            }
        }
    }
}
