//! 3D layers and the camera (Vault: 77 - 3D, Precomp, Blend & Matte). AE's space: x right, y
//! down, z away from the viewer. A 3D layer is its 2D placement (`rig::World`) plus depth and
//! X/Y rotation; the camera sees it in perspective. Without a camera layer the view is AE's
//! default 50 mm camera, which shows z = 0 exactly like 2D.
use crate::project::{Comp, Layer, LayerKind, default_zoom};
use crate::rig::World;

type V3 = [f64; 3];

/// Rotation matrix for AE's order: X, then Y, then Z (degrees).
pub fn rot(x: f64, y: f64, z: f64) -> [V3; 3] {
    let (sx, cx) = x.to_radians().sin_cos();
    let (sy, cy) = y.to_radians().sin_cos();
    let (sz, cz) = z.to_radians().sin_cos();
    // Rz * Ry * Rx
    [
        [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
        [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
        [-sy, cy * sx, cy * cx],
    ]
}

fn mul(m: &[V3; 3], v: V3) -> V3 {
    [0, 1, 2].map(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2])
}

/// Transposed product (the inverse of a rotation).
fn mul_t(m: &[V3; 3], v: V3) -> V3 {
    [0, 1, 2].map(|c| m[0][c] * v[0] + m[1][c] * v[1] + m[2][c] * v[2])
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pos: V3,
    m: [V3; 3],
    pub zoom: f64,
    center: [f64; 2],
}

impl Camera {
    /// The topmost camera layer showing at `t`, else AE's default camera.
    pub fn of(comp: &Comp, t: f64) -> Camera {
        let center = [comp.width as f64 / 2.0, comp.height as f64 / 2.0];
        let dz = default_zoom(comp.width);
        let cam = comp.layers.iter().find(|l| l.kind == LayerKind::Camera && l.visible && t >= l.start && t < l.end);
        match cam {
            Some(l) => {
                let th = l.three.clone().unwrap_or_default();
                let zoom = th.zoom.value_at(t);
                let (pos, _) = node_at(comp, l, t);
                Camera { pos, m: node_matrix(comp, l, t), zoom: if zoom > 1.0 { zoom } else { dz }, center }
            }
            None => Camera { pos: [center[0], center[1], -dz], m: rot(0.0, 0.0, 0.0), zoom: dz, center },
        }
    }

    /// A world point on screen (comp px) and its depth factor for perspective-correct texturing
    /// (1 on the default camera's focus plane). None behind the camera.
    pub fn project(&self, p: V3) -> Option<([f64; 2], f64)> {
        let c = mul_t(&self.m, [p[0] - self.pos[0], p[1] - self.pos[1], p[2] - self.pos[2]]);
        if c[2] < 1.0 {
            return None;
        }
        let k = self.zoom / c[2];
        Some(([self.center[0] + c[0] * k, self.center[1] + c[1] * k], c[2] / self.zoom))
    }

    /// For drawing: a world point's screen position (comp px) times its depth factor w, and w.
    /// Unlike `project` this also holds behind the camera (w ≤ 0), so the GPU can cut a layer
    /// at the near plane instead of the whole layer vanishing.
    pub fn clip(&self, p: V3) -> ([f64; 2], f64) {
        let c = self.view_space(p);
        let w = c[2] / self.zoom;
        ([self.center[0] * w + c[0], self.center[1] * w + c[1]], w)
    }

    /// A camera at `pos` looking along `forward` (for shadows: what a light sees).
    pub fn looking(pos: V3, forward: V3, zoom: f64, center: [f64; 2]) -> Camera {
        Camera { pos, m: basis(forward, 0.0), zoom, center }
    }

    /// A free camera that circles `target`: `yaw` turns around Y, `pitch` tips up and down
    /// (degrees), `dist` away; the picture is centered on `center` (the view's middle).
    pub fn orbit(target: V3, yaw: f64, pitch: f64, dist: f64, zoom: f64, center: [f64; 2]) -> Camera {
        let m = rot(pitch, yaw, 0.0);
        let f = mul(&m, [0.0, 0.0, 1.0]);
        Camera { pos: [target[0] - f[0] * dist, target[1] - f[1] * dist, target[2] - f[2] * dist], m, zoom, center }
    }

    pub fn pos(&self) -> V3 {
        self.pos
    }

    /// The camera's right (0), down (1) and forward (2) directions in the world.
    pub fn axis(&self, i: usize) -> V3 {
        [self.m[0][i], self.m[1][i], self.m[2][i]]
    }

    /// A point given in the camera's own space (x right, y down, z ahead) in the world.
    pub fn to_world(&self, c: V3) -> V3 {
        let v = mul(&self.m, c);
        [self.pos[0] + v[0], self.pos[1] + v[1], self.pos[2] + v[2]]
    }

    /// A world point in the camera's own space (x right, y down, z ahead).
    pub fn view_space(&self, p: V3) -> V3 {
        mul_t(&self.m, [p[0] - self.pos[0], p[1] - self.pos[1], p[2] - self.pos[2]])
    }

    /// Distance along the view, for drawing far layers first.
    pub fn depth(&self, p: V3) -> f64 {
        mul_t(&self.m, [p[0] - self.pos[0], p[1] - self.pos[1], p[2] - self.pos[2]])[2]
    }
}

/// A point of a 3D layer (layer pixels from its center; `stretch` = Scale Y / Scale) in world space.
pub fn world_point(layer: &Layer, w: &World, t: f64, x: f64, y: f64, stretch: f64) -> V3 {
    let th = layer.three.clone().unwrap_or_default();
    let m = rot(th.rot_x.value_at(t), th.rot_y.value_at(t), w.rot.to_degrees());
    let v = mul(&m, [x * w.scale, y * w.scale * stretch, 0.0]);
    [w.x + v[0], w.y + v[1], layer.position_at(t)[2] + v[2]]
}

/// A 3D layer's own X, Y, Z directions in the world (its rotations applied).
pub fn layer_axes(layer: &Layer, w: &World, t: f64) -> [V3; 3] {
    let th = layer.three.clone().unwrap_or_default();
    let m = rot(th.rot_x.value_at(t), th.rot_y.value_at(t), w.rot.to_degrees());
    [0, 1, 2].map(|i| [m[0][i], m[1][i], m[2][i]])
}

/// Whether a layer is drawn in 3D.
pub fn is_3d(layer: &Layer) -> bool {
    layer.three.is_some() && !matches!(layer.kind, LayerKind::Camera | LayerKind::Light { .. })
}

/// Cameras and lights: a point with an aim, moved by the gizmo, never drawn.
pub fn is_node(layer: &Layer) -> bool {
    matches!(layer.kind, LayerKind::Camera | LayerKind::Light { .. })
}

/// Axes (right, down, forward as columns) facing `forward`, kept upright, then rolled.
fn basis(forward: V3, roll_deg: f64) -> [V3; 3] {
    let n = |v: V3| {
        let l = dot(v, v).sqrt().max(1e-12);
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let cross = |a: V3, b: V3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let f = n(forward);
    let mut r = cross([0.0, 1.0, 0.0], f);
    if dot(r, r) < 1e-9 {
        r = [1.0, 0.0, 0.0]; // looking straight up or down
    }
    let r = n(r);
    let d = cross(f, r);
    let (s, c) = roll_deg.to_radians().sin_cos();
    let (r, d) = ([0, 1, 2].map(|i| r[i] * c + d[i] * s), [0, 1, 2].map(|i| d[i] * c - r[i] * s));
    [[r[0], d[0], f[0]], [r[1], d[1], f[1]], [r[2], d[2], f[2]]]
}

/// A layer's middle in the world (its 2D placement plus its depth).
pub fn layer_pos(comp: &Comp, id: uuid::Uuid, t: f64) -> Option<V3> {
    let l = comp.layers.iter().find(|l| l.id == id)?;
    let w = crate::rig::world(comp, id, t)?;
    Some([w.x, w.y, l.position_at(t)[2]])
}

/// A camera's or light's turn: toward its look-at layer when it has one, else its X, Y, Z rotation.
pub fn node_matrix(comp: &Comp, layer: &Layer, t: f64) -> [V3; 3] {
    let th = layer.three.clone().unwrap_or_default();
    let tr = &layer.transform;
    let pos = layer.position_at(t);
    if let Some(target) = th.look_at.filter(|id| *id != layer.id).and_then(|id| layer_pos(comp, id, t)) {
        let f = [target[0] - pos[0], target[1] - pos[1], target[2] - pos[2]];
        if dot(f, f) > 1e-6 {
            return basis(f, tr.rotation.value_at(t));
        }
    }
    // Auto-Orient: a camera or light without a target looks the way it flies along its path
    if tr.orient {
        let p = layer.position_props();
        let h = crate::motion::heading([&p[0], &p[1], &p[2]], &tr.spatial, t);
        if dot(h, h) > 1e-9 {
            return basis(h, tr.rotation.value_at(t));
        }
    }
    rot(th.rot_x.value_at(t), th.rot_y.value_at(t), tr.rotation.value_at(t))
}

/// Where a camera or light is, and the way it faces.
pub fn node_at(comp: &Comp, layer: &Layer, t: f64) -> (V3, V3) {
    let m = node_matrix(comp, layer, t);
    (layer.position_at(t), mul(&m, [0.0, 0.0, 1.0]))
}

/// A camera's or light's full turn (right, down, forward as columns).
pub fn node_axes(comp: &Comp, layer: &Layer, t: f64) -> [V3; 3] {
    let m = node_matrix(comp, layer, t);
    [0, 1, 2].map(|i| [m[0][i], m[1][i], m[2][i]])
}

/// One light at a time, ready for shading.
#[derive(Clone, Copy, Debug)]
pub struct Light {
    pub kind: crate::project::LightKind,
    /// linear rgb × intensity
    pub rgb: [f64; 3],
    pub pos: V3,
    /// where it shines (directional, spot)
    pub dir: V3,
    /// spot: cos of the half angle at the edge, and where the soft edge starts
    pub cos_out: f64,
    pub cos_in: f64,
    /// shadow darkness 0..1 (0 = casts none)
    pub shadow: f64,
}

fn lin(c: u8) -> f64 {
    let c = c as f64 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// The comp's lights showing at `t`. None of them = 3D layers aren't lit (AE).
pub fn lights_at(comp: &Comp, t: f64) -> Vec<Light> {
    comp.layers
        .iter()
        .filter(|l| l.visible && t >= l.start && t < l.end)
        .filter_map(|l| match l.kind {
            LayerKind::Light { light, color, intensity, cone, feather } => {
                let (pos, dir) = node_at(comp, l, t);
                let k = intensity / 100.0;
                let half = (cone / 2.0).clamp(1.0, 89.0).to_radians();
                Some(Light {
                    kind: light,
                    rgb: color.map(|c| lin(c) * k),
                    pos,
                    dir,
                    cos_out: half.cos(),
                    cos_in: (half * (1.0 - (feather / 100.0).clamp(0.0, 1.0))).cos(),
                    shadow: l.three.as_ref().map(|th| th.shadow / 100.0).unwrap_or(0.0).clamp(0.0, 1.0),
                })
            }
            _ => None,
        })
        .collect()
}

/// Light reaching a point with normal `n`: rgb, and its brightness for Toon steps. `both`: a flat
/// layer, lit on either face; a closed shape is lit only on the side facing the light.
pub fn shade(lights: &[Light], p: V3, n: V3, both: bool) -> ([f64; 3], f64) {
    let face = |d: f64| if both { d.abs() } else { d.max(0.0) };
    use crate::project::LightKind;
    let mut rgb = [0.0; 3];
    for l in lights {
        let k = match l.kind {
            LightKind::Ambient => 1.0,
            LightKind::Directional => face(-dot(n, l.dir)),
            LightKind::Point | LightKind::Spot => {
                let d = [l.pos[0] - p[0], l.pos[1] - p[1], l.pos[2] - p[2]];
                let len = dot(d, d).sqrt().max(1e-6);
                let to = [d[0] / len, d[1] / len, d[2] / len];
                let mut k = face(dot(n, to));
                if l.kind == LightKind::Spot {
                    let c = -dot(to, l.dir);
                    let e = ((c - l.cos_out) / (l.cos_in - l.cos_out).max(1e-6)).clamp(0.0, 1.0);
                    k *= e * e * (3.0 - 2.0 * e);
                }
                k
            }
        };
        for c in 0..3 {
            rgb[c] += l.rgb[c] * k;
        }
    }
    let bright = (rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722).max(0.0);
    (rgb, bright)
}

/// What the first shadow-casting light sees, and how dark its shadows are: a camera aimed over the
/// 3D layers whose zoom is 1 / tan(half its view). A spot looks along its cone; a point light
/// and the sun look at the middle of the 3D layers (shortcut: a point light throws shadows only
/// toward the 3D layers, not all around; a cube map would do all sides).
pub fn shadow_view(comp: &Comp, t: f64) -> Option<(Camera, f64)> {
    use crate::project::LightKind;
    let light = lights_at(comp, t).into_iter().find(|l| l.shadow > 0.0 && l.kind != LightKind::Ambient)?;
    let pts: Vec<V3> = comp.layers.iter().filter(|l| is_3d(l) && l.visible && t >= l.start && t < l.end).filter_map(|l| layer_pos(comp, l.id, t)).collect();
    if pts.is_empty() {
        return None;
    }
    let n = pts.len() as f64;
    let mid = [0, 1, 2].map(|k| pts.iter().map(|p| p[k]).sum::<f64>() / n);
    let far = pts.iter().map(|p| dot([p[0] - mid[0], p[1] - mid[1], p[2] - mid[2]], [p[0] - mid[0], p[1] - mid[1], p[2] - mid[2]]).sqrt()).fold(0.0, f64::max);
    let r = far + comp.width.max(comp.height) as f64 * 0.75;
    let cam = match light.kind {
        LightKind::Spot => Camera::looking(light.pos, light.dir, 1.0 / (light.cos_out.acos() + 5f64.to_radians()).min(80f64.to_radians()).tan(), [0.0; 2]),
        LightKind::Point => {
            let f = [mid[0] - light.pos[0], mid[1] - light.pos[1], mid[2] - light.pos[2]];
            let d = dot(f, f).sqrt();
            Camera::looking(light.pos, if d > 1.0 { f } else { [0.0, 0.0, 1.0] }, (d / r).max(0.27), [0.0; 2])
        }
        _ => {
            let d = r * 3.0 + 2000.0;
            let pos = [mid[0] - light.dir[0] * d, mid[1] - light.dir[1] * d, mid[2] - light.dir[2] * d];
            Camera::looking(pos, light.dir, d / r, [0.0; 2])
        }
    };
    Some((cam, light.shadow))
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// A layer's own rotation (X, Y, then its Z), for turning its mesh and normals.
pub fn layer_rot(layer: &Layer, w: &World, t: f64) -> [V3; 3] {
    let th = layer.three.clone().unwrap_or_default();
    rot(th.rot_x.value_at(t), th.rot_y.value_at(t), w.rot.to_degrees())
}

pub fn apply(m: &[V3; 3], v: V3) -> V3 {
    mul(m, v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::Prop;
    use crate::project::Three;

    #[test]
    fn default_camera_shows_z0_like_2d_and_depth_shrinks() {
        let mut comp = Comp::new("c", 1920, 1080, 30.0, 5.0);
        let id = comp.add_layer(LayerKind::Null, "n");
        let cam = Camera::of(&comp, 0.0);
        let (p, w) = cam.project([100.0, 200.0, 0.0]).unwrap();
        assert!((p[0] - 100.0).abs() < 1e-6 && (p[1] - 200.0).abs() < 1e-6 && (w - 1.0).abs() < 1e-9);
        // farther away: closer to the center
        let (q, _) = cam.project([100.0, 200.0, cam.zoom]).unwrap();
        assert!((q[0] - (960.0 + (100.0 - 960.0) / 2.0)).abs() < 1e-6);
        assert!(cam.project([0.0, 0.0, -cam.zoom - 10.0]).is_none());
        // a layer turned 90° around Y is edge-on: its left and right edges meet in x
        let l = comp.layers.iter_mut().find(|l| l.id == id).unwrap();
        l.three = Some(Three { rot_y: Prop::new(90.0), ..Three::new() });
        let w0 = World { x: 960.0, y: 540.0, rot: 0.0, scale: 1.0, opacity: 1.0, visible: true };
        let a = world_point(l, &w0, 0.0, -100.0, 0.0, 1.0);
        let b = world_point(l, &w0, 0.0, 100.0, 0.0, 1.0);
        assert!((a[0] - b[0]).abs() < 1e-6 && (a[2] - b[2]).abs() > 199.0);
        // a camera layer moved closer makes things bigger
        let cam_id = comp.add_layer(LayerKind::Camera, "Camera");
        let cl = comp.layers.iter_mut().find(|l| l.id == cam_id).unwrap();
        cl.transform.x = Prop::new(960.0);
        cl.transform.y = Prop::new(540.0);
        cl.three.as_mut().unwrap().z = Prop::new(-cam.zoom / 2.0);
        let near = Camera::of(&comp, 0.0);
        let (r, _) = near.project([1060.0, 540.0, 0.0]).unwrap();
        assert!((r[0] - 1160.0).abs() < 1e-6, "{r:?}");
        // clip = screen × w in front of the camera, and still a number behind it
        let (h, w) = near.clip([1060.0, 540.0, 0.0]);
        assert!((h[0] / w - 1160.0).abs() < 1e-6 && (h[1] / w - 540.0).abs() < 1e-6);
        let (_, wb) = near.clip([960.0, 540.0, -5000.0]);
        assert!(wb < 0.0);
        // an orbit camera looking straight ahead from `dist` sees its target in the middle
        let o = Camera::orbit([960.0, 540.0, 0.0], 0.0, 0.0, cam.zoom, cam.zoom, [960.0, 540.0]);
        let (c, w) = o.project([960.0, 540.0, 0.0]).unwrap();
        assert!((c[0] - 960.0).abs() < 1e-6 && (w - 1.0).abs() < 1e-9);
        let turned = Camera::orbit([960.0, 540.0, 0.0], 90.0, 0.0, 1000.0, 1000.0, [960.0, 540.0]);
        assert!((turned.pos()[0] - (960.0 - 1000.0)).abs() < 1e-6, "{:?}", turned.pos());
        // a point light right in front lights a face toward it fully, a face turned away not at all
        let lid = comp.add_layer(LayerKind::Light { light: crate::project::LightKind::Point, color: [255; 3], intensity: 100.0, cone: 90.0, feather: 50.0 }, "Light");
        let ll = comp.layers.iter_mut().find(|l| l.id == lid).unwrap();
        ll.transform.x = Prop::new(0.0);
        ll.transform.y = Prop::new(0.0);
        ll.three.as_mut().unwrap().z = Prop::new(-100.0);
        let lights = lights_at(&comp, 0.0);
        assert_eq!(lights.len(), 1);
        let (rgb, b) = shade(&lights, [0.0, 0.0, 0.0], [0.0, 0.0, -1.0], true);
        assert!((rgb[0] - 1.0).abs() < 1e-9 && (b - 1.0).abs() < 1e-9);
        let (_, b) = shade(&lights, [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], true);
        assert!(b.abs() < 1e-9);
        // a closed shape's face turned away from the light stays dark
        let (_, b) = shade(&lights, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], false);
        assert!(b.abs() < 1e-9);
        // a camera told to look at a layer turns toward it
        let target = comp.add_layer(LayerKind::Null, "target");
        let tl = comp.layers.iter_mut().find(|l| l.id == target).unwrap();
        tl.transform.x = Prop::new(2000.0);
        tl.transform.y = Prop::new(540.0);
        let cl = comp.layers.iter_mut().find(|l| l.id == cam_id).unwrap();
        cl.three.as_mut().unwrap().look_at = Some(target);
        let aimed = Camera::of(&comp, 0.0);
        let (mid, _) = aimed.project([2000.0, 540.0, 0.0]).unwrap();
        assert!((mid[0] - 960.0).abs() < 1e-6 && (mid[1] - 540.0).abs() < 1e-6, "{mid:?}");
        // shadows come only from a light with Shadows above 0, looking at the 3D layers
        assert!(shadow_view(&comp, 0.0).is_none());
        let ll = comp.layers.iter_mut().find(|l| l.id == lid).unwrap();
        ll.three.as_mut().unwrap().shadow = 60.0;
        let (sc, dark) = shadow_view(&comp, 0.0).expect("a shadow light");
        assert!((dark - 0.6).abs() < 1e-9);
        let seen = sc.view_space([960.0, 540.0, 0.0]);
        assert!(seen[2] > 0.0 && (seen[0] / seen[2]).abs() < 1e-6, "{seen:?}");
        let mut comp2 = Comp::new("c", 100, 100, 30.0, 1.0);
        assert!(comp2.enable_3d().is_some() && comp2.enable_3d().is_none() && comp2.three_d);
    }
}
