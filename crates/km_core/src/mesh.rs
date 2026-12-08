//! Solid 3D shapes as triangles (Vault: 78 - 3D Workspace Design, phase 3D-2): positions in the
//! layer's own px around its center, with a normal per corner for smooth light.
use crate::project::Primitive;

type V3 = [f64; 3];

/// One triangle: three corners and their normals.
pub type Tri = ([V3; 3], [V3; 3]);

fn norm(v: V3) -> V3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
    [v[0] / l, v[1] / l, v[2] / l]
}

/// `size` = width, height, depth in px (a sphere uses them as its three diameters).
pub fn triangles(shape: Primitive, size: [f64; 3]) -> Vec<Tri> {
    let [w, h, d] = size.map(|v| v.max(1.0) / 2.0);
    let mut out = Vec::new();
    let mut quad = |a: V3, b: V3, c: V3, e: V3, n: V3| {
        out.push(([a, b, c], [n; 3]));
        out.push(([a, c, e], [n; 3]));
    };
    match shape {
        Primitive::Plane => quad([-w, -h, 0.0], [w, -h, 0.0], [w, h, 0.0], [-w, h, 0.0], [0.0, 0.0, -1.0]),
        Primitive::Cube => {
            // x right, y down, z away: each face with its outward normal
            quad([-w, -h, -d], [w, -h, -d], [w, h, -d], [-w, h, -d], [0.0, 0.0, -1.0]);
            quad([w, -h, d], [-w, -h, d], [-w, h, d], [w, h, d], [0.0, 0.0, 1.0]);
            quad([-w, -h, d], [-w, -h, -d], [-w, h, -d], [-w, h, d], [-1.0, 0.0, 0.0]);
            quad([w, -h, -d], [w, -h, d], [w, h, d], [w, h, -d], [1.0, 0.0, 0.0]);
            quad([-w, -h, d], [w, -h, d], [w, -h, -d], [-w, -h, -d], [0.0, -1.0, 0.0]);
            quad([-w, h, -d], [w, h, -d], [w, h, d], [-w, h, d], [0.0, 1.0, 0.0]);
        }
        Primitive::Sphere => {
            let (seg, rings) = (32, 16);
            let p = |i: usize, j: usize| -> (V3, V3) {
                let th = i as f64 / seg as f64 * std::f64::consts::TAU;
                let ph = j as f64 / rings as f64 * std::f64::consts::PI;
                let u = [ph.sin() * th.cos(), -ph.cos(), ph.sin() * th.sin()];
                ([u[0] * w, u[1] * h, u[2] * d], norm([u[0] / w, u[1] / h, u[2] / d]))
            };
            for j in 0..rings {
                for i in 0..seg {
                    let (a, b, c, e) = (p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1));
                    out.push(([a.0, b.0, c.0], [a.1, b.1, c.1]));
                    out.push(([a.0, c.0, e.0], [a.1, c.1, e.1]));
                }
            }
        }
        Primitive::Cylinder | Primitive::Cone => {
            let seg = 32;
            let top = if shape == Primitive::Cone { 0.0 } else { 1.0 };
            let ring = |i: usize, y: f64, r: f64| {
                let a = i as f64 / seg as f64 * std::f64::consts::TAU;
                [a.cos() * w * r, y, a.sin() * d * r]
            };
            // the side leans in for a cone: its normals tip up by the slope
            let slope = if shape == Primitive::Cone { w / (2.0 * h) } else { 0.0 };
            let side_n = |i: usize| {
                let a = (i as f64 + 0.5) / seg as f64 * std::f64::consts::TAU;
                norm([a.cos(), -slope, a.sin()])
            };
            for i in 0..seg {
                let (a, b) = (ring(i, h, 1.0), ring(i + 1, h, 1.0));
                let (c, e) = (ring(i + 1, -h, top), ring(i, -h, top));
                let n = side_n(i);
                out.push(([a, b, c], [n; 3]));
                if top > 0.0 {
                    out.push(([a, c, e], [n; 3]));
                }
                // caps
                out.push(([[0.0, h, 0.0], b, a], [[0.0, 1.0, 0.0]; 3]));
                if top > 0.0 {
                    out.push(([[0.0, -h, 0.0], e, c], [[0.0, -1.0, 0.0]; 3]));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_have_triangles_inside_their_size() {
        for s in Primitive::ALL {
            let t = triangles(s, [200.0, 100.0, 50.0]);
            assert!(!t.is_empty(), "{s:?}");
            for (p, n) in &t {
                for v in p {
                    assert!(v[0].abs() <= 100.0 + 1e-9 && v[1].abs() <= 50.0 + 1e-9 && v[2].abs() <= 25.0 + 1e-9, "{s:?} {v:?}");
                }
                for m in n {
                    assert!(((m[0] * m[0] + m[1] * m[1] + m[2] * m[2]).sqrt() - 1.0).abs() < 1e-9);
                }
            }
        }
        assert_eq!(triangles(Primitive::Cube, [10.0; 3]).len(), 12);
    }
}
