//! 3D models from other apps (Vault: 78 - 3D Workspace Design, phase 3D-3): glTF / GLB (what
//! Blender exports) and OBJ. Meshes, base colors, color textures and node animation (moving,
//! turning and scaling parts). Model files are y-up; the renderer flips them into the comp's
//! y-down, z-away space.
use std::path::Path;

pub struct Prim {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub material: usize,
    pub node: usize,
}

pub struct Mat {
    /// linear rgba
    pub color: [f32; 4],
    /// index into `images`
    pub texture: Option<usize>,
}

#[derive(Clone, Copy)]
pub struct Node {
    pub parent: Option<usize>,
    pub t: [f32; 3],
    /// quaternion x, y, z, w
    pub r: [f32; 4],
    pub s: [f32; 3],
}

/// One animated value of one node: 0 translation, 1 rotation, 2 scale.
pub struct Channel {
    pub node: usize,
    pub prop: u8,
    pub times: Vec<f32>,
    pub values: Vec<[f32; 4]>,
    pub step: bool,
}

pub struct Model {
    pub prims: Vec<Prim>,
    pub mats: Vec<Mat>,
    pub images: Vec<image::RgbaImage>,
    pub nodes: Vec<Node>,
    pub channels: Vec<Channel>,
    /// length of the first animation in seconds (0 = none)
    pub duration: f32,
    /// middle of the model at rest, and its largest size (model units)
    pub center: [f32; 3],
    pub extent: f32,
    pub triangles: usize,
}

pub type M4 = [[f32; 4]; 4];

const ID: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

/// Column-major matrix from translation, rotation (quaternion) and scale, like glTF.
fn trs(t: [f32; 3], q: [f32; 4], s: [f32; 3]) -> M4 {
    let [x, y, z, w] = q;
    let r = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w)],
        [2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w)],
        [2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y)],
    ];
    [
        [r[0][0] * s[0], r[0][1] * s[0], r[0][2] * s[0], 0.0],
        [r[1][0] * s[1], r[1][1] * s[1], r[1][2] * s[1], 0.0],
        [r[2][0] * s[2], r[2][1] * s[2], r[2][2] * s[2], 0.0],
        [t[0], t[1], t[2], 1.0],
    ]
}

fn mul(a: &M4, b: &M4) -> M4 {
    let mut o = [[0.0; 4]; 4];
    for (c, col) in o.iter_mut().enumerate() {
        for (r, v) in col.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    o
}

pub fn point(m: &M4, p: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|r| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r])
}

/// A direction (no translation), for normals (exact for uniform scale).
pub fn dir(m: &M4, v: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|r| m[0][r] * v[0] + m[1][r] * v[1] + m[2][r] * v[2])
}

fn slerp(a: [f32; 4], b: [f32; 4], k: f32) -> [f32; 4] {
    let mut d: f32 = (0..4).map(|i| a[i] * b[i]).sum();
    let b = if d < 0.0 {
        d = -d;
        b.map(|v| -v)
    } else {
        b
    };
    let (wa, wb) = if d > 0.9995 {
        (1.0 - k, k)
    } else {
        let th = d.acos();
        (((1.0 - k) * th).sin() / th.sin(), (k * th).sin() / th.sin())
    };
    let q = [0, 1, 2, 3].map(|i| a[i] * wa + b[i] * wb);
    let n = q.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    q.map(|v| v / n)
}

impl Model {
    /// Each node's matrix in model space at animation time `t` (looped), or at rest.
    pub fn node_matrices(&self, t: Option<f32>) -> Vec<M4> {
        let mut nodes = self.nodes.clone();
        if let Some(t) = t.filter(|_| self.duration > 0.0) {
            let t = t.rem_euclid(self.duration);
            for ch in &self.channels {
                let Some(n) = nodes.get_mut(ch.node) else { continue };
                let (Some(first), Some(last)) = (ch.times.first(), ch.times.last()) else { continue };
                let v = if t <= *first {
                    ch.values[0]
                } else if t >= *last {
                    *ch.values.last().expect("values")
                } else {
                    let j = ch.times.iter().position(|x| *x >= t).unwrap_or(1).max(1);
                    let (a, b) = (ch.values[j - 1], ch.values[j]);
                    let k = if ch.step { 0.0 } else { (t - ch.times[j - 1]) / (ch.times[j] - ch.times[j - 1]).max(1e-9) };
                    if ch.prop == 1 { slerp(a, b, k) } else { [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * k) }
                };
                match ch.prop {
                    0 => n.t = [v[0], v[1], v[2]],
                    1 => n.r = v,
                    _ => n.s = [v[0], v[1], v[2]],
                }
            }
        }
        let local: Vec<M4> = nodes.iter().map(|n| trs(n.t, n.r, n.s)).collect();
        let mut world = vec![ID; nodes.len()];
        for i in 0..nodes.len() {
            // walk up to the root (cycles are cut by the depth limit)
            let mut m = local[i];
            let mut p = nodes[i].parent;
            let mut depth = 0;
            while let Some(pi) = p {
                m = mul(&local[pi], &m);
                p = nodes[pi].parent;
                depth += 1;
                if depth > 64 {
                    break;
                }
            }
            world[i] = m;
        }
        world
    }

    /// Middle and largest size at rest (sets `center` / `extent`).
    fn measure(&mut self) {
        let mats = self.node_matrices(None);
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in &self.prims {
            let m = mats.get(p.node).copied().unwrap_or(ID);
            for v in &p.positions {
                let q = point(&m, *v);
                for k in 0..3 {
                    lo[k] = lo[k].min(q[k]);
                    hi[k] = hi[k].max(q[k]);
                }
            }
        }
        if lo[0] > hi[0] {
            return;
        }
        self.center = [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0);
        self.extent = (0..3).map(|k| hi[k] - lo[k]).fold(1e-6, f32::max);
        self.triangles = self.prims.iter().map(|p| p.indices.len() / 3).sum();
    }
}

/// Smooth normals from the triangles (files without normals).
fn normals_for(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut n = vec![[0.0f32; 3]; positions.len()];
    for t in indices.chunks_exact(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| positions.get(i as usize).copied().unwrap_or_default());
        let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let f = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for i in t {
            if let Some(x) = n.get_mut(*i as usize) {
                for k in 0..3 {
                    x[k] += f[k];
                }
            }
        }
    }
    n.iter().map(|v| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
        [v[0] / l, v[1] / l, v[2] / l]
    }).collect()
}

fn lin(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

pub fn load(path: &Path) -> Result<Model, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mut m = match ext.as_str() {
        "glb" | "gltf" => load_gltf(path)?,
        "obj" => load_obj(path)?,
        _ => return Err("not a 3D model (glb, gltf or obj)".into()),
    };
    m.measure();
    if m.triangles == 0 {
        return Err("the model has no triangles".into());
    }
    Ok(m)
}

fn load_gltf(path: &Path) -> Result<Model, String> {
    let (doc, buffers, images) = gltf::import(path).map_err(|e| e.to_string())?;
    let mut nodes: Vec<Node> = doc
        .nodes()
        .map(|n| {
            let (t, r, s) = n.transform().decomposed();
            Node { parent: None, t, r, s }
        })
        .collect();
    for n in doc.nodes() {
        for c in n.children() {
            if let Some(x) = nodes.get_mut(c.index()) {
                x.parent = Some(n.index());
            }
        }
    }
    let mut mats: Vec<Mat> = doc
        .materials()
        .map(|mt| {
            let pbr = mt.pbr_metallic_roughness();
            Mat { color: pbr.base_color_factor(), texture: pbr.base_color_texture().map(|t| t.texture().source().index()) }
        })
        .collect();
    let default_mat = mats.len();
    mats.push(Mat { color: [0.8, 0.8, 0.8, 1.0], texture: None });
    let mut prims = Vec::new();
    for node in doc.nodes() {
        let Some(mesh) = node.mesh() else { continue };
        for p in mesh.primitives() {
            if p.mode() != gltf::mesh::Mode::Triangles {
                continue; // shortcut: lines, points and strips are skipped
            }
            let r = p.reader(|b| Some(&buffers[b.index()]));
            let Some(pos) = r.read_positions() else { continue };
            let positions: Vec<[f32; 3]> = pos.collect();
            let indices: Vec<u32> = r.read_indices().map(|i| i.into_u32().collect()).unwrap_or_else(|| (0..positions.len() as u32).collect());
            let normals = r.read_normals().map(|n| n.collect()).unwrap_or_else(|| normals_for(&positions, &indices));
            let uvs = r.read_tex_coords(0).map(|t| t.into_f32().collect()).unwrap_or_else(|| vec![[0.0; 2]; positions.len()]);
            prims.push(Prim { positions, normals, uvs, indices, material: p.material().index().unwrap_or(default_mat), node: node.index() });
        }
    }
    let images = images
        .into_iter()
        .map(|d| {
            use gltf::image::Format;
            let px: Vec<u8> = match d.format {
                Format::R8G8B8A8 => d.pixels,
                Format::R8G8B8 => d.pixels.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
                Format::R8G8 => d.pixels.chunks_exact(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
                Format::R8 => d.pixels.iter().flat_map(|c| [*c, *c, *c, 255]).collect(),
                // shortcut: 16-bit and float pictures show white
                _ => vec![255; (d.width * d.height * 4) as usize],
            };
            image::RgbaImage::from_raw(d.width, d.height, px).unwrap_or_else(|| image::RgbaImage::new(1, 1))
        })
        .collect();
    // a picture on an opaque material shows no see-through parts (glTF alphaMode OPAQUE)
    let mut images: Vec<image::RgbaImage> = images;
    for mt in doc.materials() {
        if mt.alpha_mode() == gltf::material::AlphaMode::Opaque
            && let Some(img) = mt.pbr_metallic_roughness().base_color_texture().and_then(|t| images.get_mut(t.texture().source().index()))
        {
            img.pixels_mut().for_each(|p| p[3] = 255);
        }
    }
    // the first animation plays (most files have one)
    let mut channels = Vec::new();
    let mut duration = 0.0f32;
    if let Some(anim) = doc.animations().next() {
        for ch in anim.channels() {
            let r = ch.reader(|b| Some(&buffers[b.index()]));
            let Some(times) = r.read_inputs().map(|i| i.collect::<Vec<f32>>()) else { continue };
            use gltf::animation::util::ReadOutputs;
            let (prop, mut values): (u8, Vec<[f32; 4]>) = match r.read_outputs() {
                Some(ReadOutputs::Translations(it)) => (0, it.map(|v| [v[0], v[1], v[2], 0.0]).collect()),
                Some(ReadOutputs::Rotations(it)) => (1, it.into_f32().collect()),
                Some(ReadOutputs::Scales(it)) => (2, it.map(|v| [v[0], v[1], v[2], 0.0]).collect()),
                _ => continue, // shortcut: morph targets (and skins) don't play
            };
            let interp = ch.sampler().interpolation();
            if interp == gltf::animation::Interpolation::CubicSpline {
                // in-tangent, value, out-tangent: keep the values
                values = values.chunks_exact(3).map(|c| c[1]).collect();
            }
            if values.len() != times.len() || times.is_empty() {
                continue;
            }
            duration = duration.max(*times.last().expect("times"));
            channels.push(Channel { node: ch.target().node().index(), prop, times, values, step: interp == gltf::animation::Interpolation::Step });
        }
    }
    Ok(Model { prims, mats, images, nodes, channels, duration, center: [0.0; 3], extent: 1.0, triangles: 0 })
}

fn load_obj(path: &Path) -> Result<Model, String> {
    let opts = tobj::LoadOptions { single_index: true, triangulate: true, ..Default::default() };
    let (models, mtls) = tobj::load_obj(path, &opts).map_err(|e| e.to_string())?;
    let mtls = mtls.unwrap_or_default();
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut images = Vec::new();
    let mut mats: Vec<Mat> = mtls
        .iter()
        .map(|m| {
            let c = m.diffuse.unwrap_or([0.8; 3]);
            let opaque = m.dissolve.unwrap_or(1.0) >= 1.0;
            let texture = m.diffuse_texture.as_ref().and_then(|f| image::open(dir.join(f)).ok()).map(|img| {
                let mut img = img.to_rgba8();
                if opaque {
                    img.pixels_mut().for_each(|p| p[3] = 255);
                }
                images.push(img);
                images.len() - 1
            });
            Mat { color: [lin(c[0]), lin(c[1]), lin(c[2]), m.dissolve.unwrap_or(1.0)], texture }
        })
        .collect();
    let default_mat = mats.len();
    mats.push(Mat { color: [0.8, 0.8, 0.8, 1.0], texture: None });
    let prims = models
        .into_iter()
        .map(|md| {
            let m = md.mesh;
            let positions: Vec<[f32; 3]> = m.positions.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
            let normals = if m.normals.len() == m.positions.len() { m.normals.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect() } else { normals_for(&positions, &m.indices) };
            // OBJ's v runs up the picture
            let uvs = if m.texcoords.len() / 2 == positions.len() { m.texcoords.chunks_exact(2).map(|c| [c[0], 1.0 - c[1]]).collect() } else { vec![[0.0; 2]; positions.len()] };
            Prim { positions, normals, uvs, indices: m.indices, material: m.material_id.unwrap_or(default_mat), node: 0 }
        })
        .collect();
    Ok(Model { prims, mats, images, nodes: vec![Node { parent: None, t: [0.0; 3], r: [0.0, 0.0, 0.0, 1.0], s: [1.0; 3] }], channels: Vec::new(), duration: 0.0, center: [0.0; 3], extent: 1.0, triangles: 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obj_cube_loads_and_animation_math() {
        let dir = std::env::temp_dir().join(format!("km_obj_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("cube.obj");
        std::fs::write(&p, "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nv 0 0 2\nv 2 0 2\nv 2 2 2\nv 0 2 2\nf 1 2 3 4\nf 5 6 7 8\nf 1 2 6 5\n").unwrap();
        let m = load(&p).unwrap();
        assert_eq!(m.triangles, 6);
        assert_eq!(m.center, [1.0, 1.0, 1.0]);
        assert!((m.extent - 2.0).abs() < 1e-6);
        std::fs::remove_dir_all(dir).unwrap();
        // a 90° turn about Y moves +x to -z
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let r = trs([0.0; 3], [0.0, h, 0.0, h], [1.0; 3]);
        let v = point(&r, [1.0, 0.0, 0.0]);
        assert!((v[2] + 1.0).abs() < 1e-5 && v[0].abs() < 1e-5, "{v:?}");
        let q = slerp([0.0, 0.0, 0.0, 1.0], [0.0, h, 0.0, h], 0.5);
        assert!((q[1] - (std::f32::consts::PI / 8.0).sin()).abs() < 1e-5);
    }
}
