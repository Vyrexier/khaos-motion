//! 3D workspace (Vault: 78 - 3D Workspace Design): the free Custom view beside the camera view,
//! its floor grid and camera outline, clicking 3D layers, and the gizmo that moves (arrows,
//! planes, center), turns (rings) and scales 3D layers and cameras. Ctrl snaps.
use crate::app::Doc;
use crate::theme::{self, DEEP, MUTED, PANEL, TEXT2};
use egui::{Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, pos2, vec2};
use km_core::project::{Comp, LayerKind, default_zoom};
use km_core::three::{self, Camera};
use uuid::Uuid;

type V3 = [f64; 3];

/// W: move (with the turn rings), E: turn, R: scale.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GizmoMode {
    Move,
    Rotate,
    Scale,
}

/// The Custom view's free camera (not saved in the project).
#[derive(Clone, Copy, Debug)]
pub struct Orbit {
    pub target: V3,
    pub yaw: f64,
    pub pitch: f64,
    pub dist: f64,
    /// false until placed around the comp the first time
    pub set: bool,
}

impl Default for Orbit {
    fn default() -> Self {
        Orbit { target: [0.0; 3], yaw: -35.0, pitch: -20.0, dist: 3000.0, set: false }
    }
}

/// The free views' starting angles: Custom, Top, Front.
const START: [(f64, f64); 3] = [(-35.0, -20.0), (0.0, -89.0), (0.0, 0.0)];
const PRESETS: [(&str, f64, f64); 4] = [("Front", 0.0, 0.0), ("Top", 0.0, -89.0), ("Left", 90.0, 0.0), ("Right", -90.0, 0.0)];

impl Orbit {
    pub fn reset(&mut self, comp: &Comp, slot: usize) {
        let (yaw, pitch) = START[slot.min(2)];
        *self = Orbit { target: [comp.width as f64 / 2.0, comp.height as f64 / 2.0, 0.0], dist: default_zoom(comp.width) * 2.4, set: true, yaw, pitch };
    }
}

/// One view on screen: a camera whose comp-sized picture fills `frame` (`s` points per comp px).
pub struct View {
    pub cam: Camera,
    pub frame: Rect,
    pub s: f32,
}

impl View {
    pub fn to_screen(&self, p: V3) -> Option<Pos2> {
        let (q, _) = self.cam.project(p)?;
        Some(self.frame.min + vec2(q[0] as f32, q[1] as f32) * self.s)
    }
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

const AXIS_COLORS: [Color32; 3] = [Color32::from_rgb(0xE2, 0x4B, 0x4A), Color32::from_rgb(0x63, 0xB0, 0x2E), Color32::from_rgb(0x37, 0x8A, 0xDD)];
const HOT: Color32 = Color32::from_rgb(0xF5, 0xC5, 0x42);

/// A 3D segment as a line on screen (sampled, so parts behind the camera just drop out).
fn line3(p: &egui::Painter, v: &View, a: V3, b: V3, st: Stroke) {
    let pts: Vec<Option<Pos2>> = (0..=16).map(|k| v.to_screen(add(a, mul(add(b, mul(a, -1.0)), k as f64 / 16.0)))).collect();
    for w in pts.windows(2) {
        if let (Some(x), Some(y)) = (w[0], w[1]) {
            p.line_segment([x, y], st);
        }
    }
}

/// The 3D layers (and, in the Custom view, cameras) under `pos`, nearest first.
pub fn hit(comp: &Comp, v: &View, pos: Pos2, t: f64, renderer: Option<&crate::render::Renderer>, media: &[km_core::project::Media], cameras: bool) -> Option<Uuid> {
    let mut best: Option<(f64, Uuid)> = None;
    for l in comp.layers.iter().filter(|l| t >= l.start && t < l.end) {
        if cameras && three::is_node(l) {
            let th = l.three.clone().unwrap_or_default();
            let c = [l.transform.x.value_at(t), l.transform.y.value_at(t), th.z.value_at(t)];
            if let Some(sp) = v.to_screen(c)
                && sp.distance(pos) < 14.0
            {
                return Some(l.id);
            }
            continue;
        }
        if !three::is_3d(l) {
            continue;
        }
        let Some(w) = km_core::rig::world(comp, l.id, t) else { continue };
        let size = crate::render::layer_box(l, renderer, media);
        let h = (size.x as f64 / 2.0, size.y as f64 / 2.0);
        let st = l.transform.stretch(t);
        let poly: Option<Vec<Pos2>> = [(-h.0, -h.1), (h.0, -h.1), (h.0, h.1), (-h.0, h.1)].iter().map(|(x, y)| v.to_screen(three::world_point(l, &w, t, *x, *y, st))).collect();
        let Some(poly) = poly else { continue };
        if inside(&poly, pos) {
            let d = v.cam.depth(three::world_point(l, &w, t, 0.0, 0.0, 1.0));
            if best.is_none_or(|(b, _)| d < b) {
                best = Some((d, l.id));
            }
        }
    }
    best.map(|(_, id)| id)
}

fn inside(poly: &[Pos2], p: Pos2) -> bool {
    let mut c = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
    }
    c
}

/// Outline of the selected 3D layer as the view sees it.
pub fn outline(p: &egui::Painter, comp: &Comp, v: &View, id: Uuid, t: f64, renderer: Option<&crate::render::Renderer>, media: &[km_core::project::Media]) {
    let Some(l) = comp.layers.iter().find(|l| l.id == id && three::is_3d(l)) else { return };
    let Some(w) = km_core::rig::world(comp, l.id, t) else { return };
    let size = crate::render::layer_box(l, renderer, media);
    let h = (size.x as f64 / 2.0, size.y as f64 / 2.0);
    let st = l.transform.stretch(t);
    let c = [(-h.0, -h.1), (h.0, -h.1), (h.0, h.1), (-h.0, h.1)].map(|(x, y)| three::world_point(l, &w, t, x, y, st));
    for i in 0..4 {
        line3(p, v, c[i], c[(i + 1) % 4], Stroke::new(1.0, crate::theme::BRAND_LINE));
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Handle {
    Axis(usize),
    Plane(usize, usize),
    Center,
    Ring(usize),
    ScaleAxis(usize),
    ScaleAll,
}

/// The values a drag starts from.
#[derive(Clone, Copy, Debug)]
struct Start {
    handle: Handle,
    at: Pos2,
    pos: V3,
    rot: V3,
    scale: [f64; 2],
}

/// Gizmo on the selected 3D layer or camera. Returns true while it has the mouse.
pub fn gizmo(ui: &mut egui::Ui, doc: &mut Doc, comp: &Comp, v: &View, resp: &egui::Response, salt: &str) -> bool {
    let Some(id) = doc.selected else { return false };
    let Some(l) = comp.layers.iter().find(|l| l.id == id) else { return false };
    // cameras and lights: a point with an aim
    let is_cam = three::is_node(l);
    if !is_cam && !three::is_3d(l) {
        return false;
    }
    let t = comp.snap(doc.time);
    let th = l.three.clone().unwrap_or_default();
    let tr = &l.transform;
    let (origin, local): (V3, [V3; 3]) = if is_cam {
        ([tr.x.value_at(t), tr.y.value_at(t), th.z.value_at(t)], three::node_axes(comp, l, t))
    } else {
        let Some(w) = km_core::rig::world(comp, id, t) else { return false };
        (three::world_point(l, &w, t, 0.0, 0.0, 1.0), three::layer_axes(l, &w, t))
    };
    let world = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let axes = if doc.gizmo_world && doc.gizmo != GizmoMode::Scale { world } else { local };
    let Some(p0) = v.to_screen(origin) else { return false };
    // world length that shows as ~70 points here
    let Some(p1) = v.to_screen(add(origin, v.cam.axis(0))) else { return false };
    let k = (p1 - p0).length().max(1e-6) as f64;
    let len = 70.0 / k;
    let mode = doc.gizmo;
    let tip = |i: usize, f: f64| v.to_screen(add(origin, mul(axes[i], len * f)));
    let ring = |i: usize, r: f64| -> Vec<Pos2> {
        let (u, w) = (local[(i + 1) % 3], local[(i + 2) % 3]);
        (0..=48).filter_map(|n| {
            let a = n as f64 / 48.0 * std::f64::consts::TAU;
            v.to_screen(add(origin, add(mul(u, a.cos() * r), mul(w, a.sin() * r))))
        }).collect()
    };
    let ring_r = if mode == GizmoMode::Rotate { len } else { len * 0.85 };
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let start_id = ui.make_persistent_id(("gizmo_drag", salt));
    let mut start: Option<Start> = ui.data(|d| d.get_temp(start_id)).flatten();

    // what's under the mouse (the handle being dragged stays hot)
    let seg_d = |p: Pos2, a: Pos2, b: Pos2| {
        let ab = b - a;
        let k = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
        p.distance(a + ab * k)
    };
    let mut hover: Option<Handle> = None;
    if let Some(p) = pointer.filter(|p| resp.rect.contains(*p)) {
        if p.distance(p0) < 8.0 {
            hover = Some(if mode == GizmoMode::Scale { Handle::ScaleAll } else { Handle::Center });
        }
        if hover.is_none() && mode != GizmoMode::Rotate {
            for i in 0..3 {
                if mode == GizmoMode::Scale && i == 2 && !is_cam {
                    continue; // a flat layer has no depth to scale
                }
                if let Some(e) = tip(i, 1.0)
                    && seg_d(p, p0, e) < 6.0
                {
                    hover = Some(if mode == GizmoMode::Scale { Handle::ScaleAxis(i) } else { Handle::Axis(i) });
                }
            }
        }
        if hover.is_none() && mode == GizmoMode::Move {
            for (i, j) in [(0, 1), (1, 2), (0, 2)] {
                let q: Option<Vec<Pos2>> = [(0.15, 0.15), (0.35, 0.15), (0.35, 0.35), (0.15, 0.35)]
                    .iter()
                    .map(|(a, b)| v.to_screen(add(origin, add(mul(axes[i], len * a), mul(axes[j], len * b)))))
                    .collect();
                if q.is_some_and(|q| inside(&q, p)) {
                    hover = Some(Handle::Plane(i, j));
                }
            }
        }
        if hover.is_none() && mode != GizmoMode::Scale {
            for i in 0..3 {
                let r = ring(i, ring_r);
                if r.windows(2).any(|w| seg_d(p, w[0], w[1]) < 5.0) {
                    hover = Some(Handle::Ring(i));
                }
            }
        }
    }
    let hot = start.map(|s| s.handle).or(hover);

    // draw: rings, arrows / scale bars, plane squares, center
    let painter = ui.painter_at(resp.rect);
    let col = |h: Handle, c: Color32| if hot == Some(h) { HOT } else { c };
    if mode != GizmoMode::Scale {
        for i in 0..3 {
            painter.add(Shape::line(ring(i, ring_r), Stroke::new(if hot == Some(Handle::Ring(i)) { 2.5 } else { 1.5 }, col(Handle::Ring(i), AXIS_COLORS[i]))));
        }
    }
    if mode != GizmoMode::Rotate {
        for i in 0..3 {
            if mode == GizmoMode::Scale && i == 2 && !is_cam {
                continue;
            }
            let Some(e) = tip(i, 1.0) else { continue };
            let h = if mode == GizmoMode::Scale { Handle::ScaleAxis(i) } else { Handle::Axis(i) };
            let c = col(h, AXIS_COLORS[i]);
            painter.line_segment([p0, e], Stroke::new(2.5, c));
            let dir = (e - p0).normalized();
            if mode == GizmoMode::Scale {
                painter.rect_filled(Rect::from_center_size(e, vec2(9.0, 9.0)), 1.0, c);
            } else {
                let n = vec2(-dir.y, dir.x);
                painter.add(Shape::convex_polygon(vec![e + dir * 11.0, e + n * 5.0, e - n * 5.0], c, Stroke::NONE));
            }
        }
    }
    if mode == GizmoMode::Move {
        for (i, j) in [(0, 1), (1, 2), (0, 2)] {
            let q: Option<Vec<Pos2>> =
                [(0.15, 0.15), (0.35, 0.15), (0.35, 0.35), (0.15, 0.35)].iter().map(|(a, b)| v.to_screen(add(origin, add(mul(axes[i], len * a), mul(axes[j], len * b))))).collect();
            if let Some(q) = q {
                let h = Handle::Plane(i, j);
                let c = if hot == Some(h) { HOT } else { AXIS_COLORS[3 - i - j].gamma_multiply(0.55) };
                painter.add(Shape::convex_polygon(q, c, Stroke::NONE));
            }
        }
    }
    let center_h = if mode == GizmoMode::Scale { Handle::ScaleAll } else { Handle::Center };
    painter.circle(p0, 5.0, col(center_h, Color32::from_rgb(0xF1, 0xEF, 0xE8)), Stroke::new(1.0, DEEP));

    // drag
    if resp.drag_started_by(egui::PointerButton::Primary)
        && !ui.input(|i| i.modifiers.alt)
        && let (Some(h), Some(at)) = (hover, pointer)
    {
        let sy = tr.scale_y.as_ref().map(|p| p.value_at(t)).unwrap_or(tr.scale.value_at(t));
        start = Some(Start {
            handle: h,
            at,
            pos: [tr.x.value_at(t), tr.y.value_at(t), th.z.value_at(t)],
            rot: [th.rot_x.value_at(t), th.rot_y.value_at(t), tr.rotation.value_at(t)],
            scale: [tr.scale.value_at(t), sy],
        });
    }
    let down = ui.input(|i| i.pointer.primary_down());
    if let (Some(st), Some(p)) = (start, pointer)
        && down
    {
        let d = p - st.at;
        let snap = ui.input(|i| i.modifiers.command);
        let along = |i: usize| -> f64 {
            // how far along axis i the mouse went, in world units
            let a2 = tip(i, 1.0).map(|e| e - p0).unwrap_or(egui::Vec2::ZERO);
            (d.dot(a2) / a2.length_sq().max(1e-6)) as f64 * len
        };
        let round = |x: f64, step: f64| if snap { (x / step).round() * step } else { x };
        let mut pos = st.pos;
        let mut rot = st.rot;
        let mut scale = st.scale;
        let mut scale_split = false;
        match st.handle {
            Handle::Axis(i) => {
                let m = along(i);
                pos = add(pos, mul(axes[i], m));
            }
            Handle::Plane(i, j) => {
                // solve d = u·a + v·b on screen
                let (a, b) = (tip(i, 1.0).map(|e| e - p0).unwrap_or_default(), tip(j, 1.0).map(|e| e - p0).unwrap_or_default());
                let det = a.x * b.y - a.y * b.x;
                if det.abs() > 1e-3 {
                    let u = (d.x * b.y - d.y * b.x) / det;
                    let w = (a.x * d.y - a.y * d.x) / det;
                    pos = add(pos, add(mul(axes[i], u as f64 * len), mul(axes[j], w as f64 * len)));
                }
            }
            Handle::Center => {
                pos = add(pos, add(mul(v.cam.axis(0), d.x as f64 / k), mul(v.cam.axis(1), d.y as f64 / k)));
            }
            Handle::Ring(i) => {
                let a0 = (st.at - p0).angle() as f64;
                let a1 = (p - p0).angle() as f64;
                let mut da = (a1 - a0).to_degrees();
                da = (da + 540.0).rem_euclid(360.0) - 180.0;
                // seen from behind, the ring turns the other way
                if dot(local[i], v.cam.axis(2)) > 0.0 {
                    da = -da;
                }
                rot[i] = round(st.rot[i] + da, 15.0);
            }
            Handle::ScaleAxis(i) => {
                let f = (1.0 + along(i) / len).max(0.01);
                if i == 0 {
                    scale[0] = round(st.scale[0] * f, 5.0);
                    scale_split = true;
                } else {
                    scale[1] = round(st.scale[1] * f, 5.0);
                    scale_split = true;
                }
            }
            Handle::ScaleAll => {
                let f = (1.0 + (d.x - d.y) as f64 / 120.0).max(0.01);
                scale = [round(st.scale[0] * f, 5.0), round(st.scale[1] * f, 5.0)];
            }
        }
        if matches!(st.handle, Handle::Axis(_) | Handle::Plane(..) | Handle::Center) && snap {
            pos = [0, 1, 2].map(|c| st.pos[c] + ((pos[c] - st.pos[c]) / 10.0).round() * 10.0);
        }
        // a child's Position is in its parent's space: turn the world move into that space
        if !is_cam
            && let Some(pw) = l.parent.and_then(|p| km_core::rig::world(comp, p, t))
        {
            let (dx, dy) = pw.delta_to_local(pos[0] - st.pos[0], pos[1] - st.pos[1]);
            pos[0] = st.pos[0] + dx;
            pos[1] = st.pos[1] + dy;
        }
        if let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == id) {
            let three = l.three.get_or_insert_with(km_core::project::Three::new);
            match st.handle {
                Handle::Axis(_) | Handle::Plane(..) | Handle::Center => {
                    l.transform.x.set_at(t, pos[0]);
                    l.transform.y.set_at(t, pos[1]);
                    three.z.set_at(t, pos[2]);
                }
                Handle::Ring(_) => {
                    three.rot_x.set_at(t, rot[0]);
                    three.rot_y.set_at(t, rot[1]);
                    l.transform.rotation.set_at(t, rot[2]);
                }
                Handle::ScaleAxis(_) | Handle::ScaleAll => {
                    if scale_split && l.transform.scale_y.is_none() {
                        l.transform.scale_y = Some(km_core::anim::Prop::new(st.scale[1]));
                    }
                    l.transform.scale.set_at(t, scale[0]);
                    if let Some(sy) = l.transform.scale_y.as_mut() {
                        sy.set_at(t, scale[1]);
                    }
                }
            }
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if !down {
        start = None;
    }
    ui.data_mut(|d| d.insert_temp(start_id, start));
    if hover.is_some() && start.is_none() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    start.is_some() || hover.is_some()
}

/// A free view (`slot` 0 Custom, 1 Top, 2 Front): orbit around the scene, see the camera, move
/// things with the gizmo.
pub fn custom_view(ui: &mut egui::Ui, doc: &mut Doc, mut gpu: Option<(&mut crate::render::Renderer, &eframe::egui_wgpu::RenderState)>, full: Rect, slot: usize) {
    let comp = doc.project.comp().clone();
    if !doc.orbits[slot].set {
        doc.orbits[slot].reset(&comp, slot);
    }
    let bar = Rect::from_min_size(full.min, vec2(full.width(), 24.0));
    let avail = full.with_min_y(bar.max.y);
    ui.allocate_rect(full, Sense::hover());
    let resp = ui.interact(avail, ui.make_persistent_id(("custom_canvas", slot)), Sense::click_and_drag());
    let painter = ui.painter_at(full);
    painter.rect_filled(full, 0.0, Color32::from_rgb(0x1B, 0x1B, 0x1E));

    // orbit: Alt + drag or middle drag · pan: Shift + middle · zoom: wheel · F: focus the selection
    let o = &mut doc.orbits[slot];
    if let Some(_pos) = ui.input(|i| i.pointer.hover_pos()).filter(|p| avail.contains(*p)) {
        let (wheel, middle, alt, shift, delta, primary) = ui.input(|i| (i.smooth_scroll_delta().y, i.pointer.middle_down(), i.modifiers.alt, i.modifiers.shift, i.pointer.delta(), i.pointer.primary_down()));
        if wheel.abs() > 0.0 {
            o.dist = (o.dist * (-(wheel as f64) * 0.0015).exp()).clamp(50.0, 1e6);
        }
        if (middle && !shift) || (alt && primary) {
            o.yaw += delta.x as f64 * 0.35;
            o.pitch = (o.pitch - delta.y as f64 * 0.35).clamp(-89.0, 89.0);
            ui.ctx().set_cursor_icon(egui::CursorIcon::AllScroll);
        } else if middle && shift {
            let cam = Camera::orbit(o.target, o.yaw, o.pitch, o.dist, default_zoom(comp.width), [0.0; 2]);
            let k = o.dist / default_zoom(comp.width) * 2.0;
            o.target = add(o.target, add(mul(cam.axis(0), -delta.x as f64 * k), mul(cam.axis(1), -delta.y as f64 * k)));
        }
        if ui.input(|i| i.key_pressed(egui::Key::F))
            && let Some(id) = doc.selected
            && let Some(w) = km_core::rig::world(&comp, id, doc.time)
        {
            let z = comp.layers.iter().find(|l| l.id == id).and_then(|l| l.three.as_ref()).map(|t| t.z.value_at(doc.time)).unwrap_or(0.0);
            doc.orbits[slot].target = [w.x, w.y, z];
        }
    }
    let fit = ((avail.width() - 16.0) / comp.width as f32).min((avail.height() - 16.0) / comp.height as f32).max(0.01);
    let frame = Rect::from_center_size(avail.center(), vec2(comp.width as f32, comp.height as f32) * fit);
    let o = doc.orbits[slot];
    let cam = Camera::orbit(o.target, o.yaw, o.pitch, o.dist, default_zoom(comp.width), [comp.width as f64 / 2.0, comp.height as f64 / 2.0]);
    let v = View { cam, frame, s: fit };
    let t = comp.snap(doc.time);

    // the picture: only the 3D layers (2D layers belong to the camera view)
    let mut vcomp = comp.clone();
    vcomp.background = [0x22, 0x22, 0x26];
    for l in vcomp.layers.iter_mut() {
        if !three::is_3d(l) && !matches!(l.kind, LayerKind::Null | LayerKind::Group | LayerKind::Camera) {
            l.visible = false;
        }
    }
    if let Some((r, rs)) = gpu.as_mut() {
        let res = (fit * ui.ctx().pixels_per_point()).clamp(0.1, 1.0);
        let (tex, _) = r.render_view(rs, &vcomp, &doc.project.comps, &doc.project.media, t, res, cam, slot);
        painter.image(tex, frame, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    let p = ui.painter_at(avail);

    // floor grid under the comp, and the world axes through its middle
    let (w, h) = (comp.width as f64, comp.height as f64);
    let zoom0 = default_zoom(comp.width);
    let grid = Stroke::new(1.0, Color32::from_white_alpha(22));
    for k in 0..=12 {
        let x = -w + k as f64 * w * 3.0 / 12.0;
        line3(&p, &v, [x, h, -zoom0 * 1.5], [x, h, zoom0 * 2.0], grid);
        let z = -zoom0 * 1.5 + k as f64 * zoom0 * 3.5 / 12.0;
        line3(&p, &v, [-w, h, z], [2.0 * w, h, z], grid);
    }
    let c0 = [w / 2.0, h / 2.0, 0.0];
    for (i, col) in AXIS_COLORS.iter().enumerate() {
        let mut e = c0;
        e[i] += zoom0 * 0.15;
        line3(&p, &v, c0, e, Stroke::new(1.0, col.gamma_multiply(0.6)));
    }

    // every camera: a body and a pyramid to its picture (the active one brighter)
    let active = Camera::of(&comp, t);
    for l in comp.layers.iter().filter(|l| l.kind == LayerKind::Camera) {
        let th = l.three.clone().unwrap_or_default();
        let zoom = th.zoom.value_at(t).max(1.0);
        let m = three::node_matrix(&comp, l, t);
        let pos = [l.transform.x.value_at(t), l.transform.y.value_at(t), th.z.value_at(t)];
        let at = |c: V3| add(pos, [m[0][0] * c[0] + m[0][1] * c[1] + m[0][2] * c[2], m[1][0] * c[0] + m[1][1] * c[1] + m[1][2] * c[2], m[2][0] * c[0] + m[2][1] * c[1] + m[2][2] * c[2]]);
        let is_active = (active.pos()[0] - pos[0]).abs() < 1e-6 && (active.pos()[2] - pos[2]).abs() < 1e-6;
        let sel = doc.is_selected(l.id);
        let col = if sel { HOT } else if is_active { Color32::from_rgb(0xD8, 0xD8, 0xDC) } else { MUTED };
        let st = Stroke::new(if sel { 1.6 } else { 1.0 }, col);
        let corners = [[-w / 2.0, -h / 2.0, zoom], [w / 2.0, -h / 2.0, zoom], [w / 2.0, h / 2.0, zoom], [-w / 2.0, h / 2.0, zoom]].map(at);
        for c in corners {
            line3(&p, &v, pos, c, st);
        }
        for i in 0..4 {
            line3(&p, &v, corners[i], corners[(i + 1) % 4], st);
        }
        // "up" marker on the top edge
        line3(&p, &v, at([-w * 0.1, -h / 2.0, zoom]), at([0.0, -h * 0.62, zoom]), st);
        line3(&p, &v, at([0.0, -h * 0.62, zoom]), at([w * 0.1, -h / 2.0, zoom]), st);
        if let Some(sp) = v.to_screen(pos) {
            p.rect(Rect::from_center_size(sp, vec2(16.0, 11.0)), 2.0, PANEL, st, egui::StrokeKind::Middle);
            p.text(sp + vec2(0.0, 10.0), Align2::CENTER_TOP, &l.name, theme::body(10.0), col);
        }
    }
    // lights: a dot with rays, and a line showing where it shines (not for ambient)
    for l in comp.layers.iter().filter(|l| matches!(l.kind, LayerKind::Light { .. }) && t >= l.start && t < l.end) {
        let LayerKind::Light { light, color, .. } = l.kind else { continue };
        let (pos, dir) = three::node_at(&comp, l, t);
        let sel = doc.is_selected(l.id);
        let col = if sel { HOT } else { Color32::from_rgb(color[0], color[1], color[2]) };
        if let Some(sp) = v.to_screen(pos) {
            p.circle(sp, 6.0, col.gamma_multiply(0.8), Stroke::new(1.0, DEEP));
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([sp + d * 9.0, sp + d * 13.0], Stroke::new(1.0, col));
            }
            p.text(sp + vec2(0.0, 15.0), Align2::CENTER_TOP, &l.name, theme::body(10.0), col);
        }
        if light != km_core::project::LightKind::Ambient {
            line3(&p, &v, pos, add(pos, mul(dir, default_zoom(comp.width) * 0.4)), Stroke::new(1.0, col.gamma_multiply(0.7)));
        }
    }
    if let Some(id) = doc.selected {
        outline(&p, &comp, &v, id, t, gpu.as_ref().map(|(r, _)| &**r), &doc.project.media);
    }

    // gizmo first, then clicking picks a 3D layer or a camera
    let busy = gizmo(ui, doc, &comp, &v, &resp, &format!("custom{slot}"));
    if resp.clicked()
        && !busy
        && !ui.input(|i| i.modifiers.alt)
        && let Some(pos) = resp.interact_pointer_pos()
    {
        match hit(&comp, &v, pos, t, gpu.as_ref().map(|(r, _)| &**r), &doc.project.media, true) {
            Some(id) => doc.click_select(id, ui.input(|i| i.modifiers)),
            None => doc.select_only(None),
        }
    }

    // bar: title and preset views
    painter.rect_filled(bar, 0.0, PANEL);
    painter.hline(bar.x_range(), bar.max.y, Stroke::new(1.0, DEEP));
    let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(8.0, 1.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    // named after the preset it sits on, else "Custom view"
    let title = PRESETS.iter().find(|p| p.1 == o.yaw && p.2 == o.pitch).map(|p| p.0).unwrap_or("Custom view");
    bar_ui.label(egui::RichText::new(title).font(theme::medium(11.0)).color(TEXT2));
    bar_ui.add_space(10.0);
    for (name, yaw, pitch) in PRESETS {
        if bar_ui.add(egui::Button::new(egui::RichText::new(name).font(theme::body(11.0))).frame(false)).clicked() {
            doc.orbits[slot].yaw = yaw;
            doc.orbits[slot].pitch = pitch;
        }
    }
    if bar_ui.add(egui::Button::new(egui::RichText::new("Reset").font(theme::body(11.0))).frame(false)).on_hover_text("Back to the starting view").clicked() {
        doc.orbits[slot].reset(&comp, slot);
    }
    if full.width() > 560.0 {
        bar_ui.label(egui::RichText::new("Alt drag: orbit · Shift middle: pan · wheel: zoom · F: focus").font(theme::body(10.0)).color(MUTED));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_in_polygon() {
        let sq = [pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0), pos2(0.0, 10.0)];
        assert!(inside(&sq, pos2(5.0, 5.0)) && !inside(&sq, pos2(15.0, 5.0)));
    }
}
