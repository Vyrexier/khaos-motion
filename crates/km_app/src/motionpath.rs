//! The selected layer's motion path in the viewers (Vault: 82 - Shape, Adjustment & Motion Paths):
//! the route it travels, a dot per frame, its position keys as squares and their curve handles.
//! Drag a key to move it, Alt + drag a key to pull a curve out of it, drag a handle to bend
//! (the other side follows; Alt breaks them apart). Works in the 2D viewer and in the 3D views.
use crate::app::Doc;
use egui::{Color32, Pos2, Rect, Stroke, StrokeKind, Vec2, vec2};
use km_core::motion::{self, Spatial, V3};
use km_core::project::Comp;

const PATH: Color32 = Color32::from_rgb(0xC9, 0x8B, 0xFF);

/// How a viewer shows the world: a world point on screen, and a screen move at a point as a
/// world move.
pub trait Mapper {
    fn to_screen(&self, p: V3) -> Option<Pos2>;
    fn world_delta(&self, at: V3, d: Vec2) -> V3;
}

/// The flat 2D viewer: comp pixels drawn at `s` from `frame.min`; depth plays no part.
pub struct Flat {
    pub frame: Rect,
    pub s: f32,
}

impl Mapper for Flat {
    fn to_screen(&self, p: V3) -> Option<Pos2> {
        Some(self.frame.min + vec2(p[0] as f32, p[1] as f32) * self.s)
    }
    fn world_delta(&self, _: V3, d: Vec2) -> V3 {
        [(d.x / self.s) as f64, (d.y / self.s) as f64, 0.0]
    }
}

impl Mapper for crate::view3d::View {
    fn to_screen(&self, p: V3) -> Option<Pos2> {
        crate::view3d::View::to_screen(self, p)
    }
    fn world_delta(&self, at: V3, d: Vec2) -> V3 {
        // move in the plane facing the camera, at the point's depth
        let (r, dn) = (self.cam.axis(0), self.cam.axis(1));
        let (Some(a), Some(b)) = (self.to_screen(at), self.to_screen([at[0] + r[0], at[1] + r[1], at[2] + r[2]])) else { return [0.0; 3] };
        let k = (b - a).length().max(1e-6) as f64;
        [0, 1, 2].map(|i| (r[i] * d.x as f64 + dn[i] * d.y as f64) / k)
    }
}

#[derive(Clone, Copy, Debug)]
enum Part {
    Key,
    In,
    Out,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    key: f64,
    part: Part,
    from: Pos2,
    /// the key's point and tangents when the drag began (parent space)
    p: V3,
    i: V3,
    o: V3,
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// Draws the selected layer's motion path and lets its keys and handles be dragged. True while
/// it uses the mouse (or the mouse is on one of its points), so the viewer leaves it alone.
pub fn edit(ui: &mut egui::Ui, doc: &mut Doc, comp: &Comp, map: &dyn Mapper, resp: &egui::Response, salt: &str, three: bool) -> bool {
    let Some(id) = doc.selected else { return false };
    let Some(layer) = comp.layers.iter().find(|l| l.id == id) else { return false };
    // 3D views show 3D layers, cameras and lights; the flat viewer the 2D ones
    if three != (layer.three.is_some()) {
        return false;
    }
    let props = layer.position_props();
    let p3 = [&props[0], &props[1], &props[2]];
    let times = motion::key_times(p3);
    if times.len() < 2 {
        return false;
    }
    let t = comp.snap(doc.time);
    // parent space → world: the parent's placement for x and y, depth as it is
    let parent = layer.parent.and_then(|p| km_core::rig::world(comp, p, t));
    let world = |p: V3| -> V3 {
        match parent {
            Some(pw) => {
                let (x, y) = pw.to_world(p[0], p[1]);
                [x, y, p[2]]
            }
            None => p,
        }
    };
    let to_local_delta = |d: V3| -> V3 {
        match parent {
            Some(pw) => {
                let (x, y) = pw.delta_to_local(d[0], d[1]);
                [x, y, d[2]]
            }
            None => d,
        }
    };
    let spatial = &layer.transform.spatial;
    let painter = ui.painter_at(resp.rect);
    // the route, and a dot per frame (AE shows the spacing this way)
    let (t0, t1) = (times[0], *times.last().expect("2 keys"));
    let step = 1.0 / comp.fps.max(1.0);
    let n = (((t1 - t0) / step).ceil() as usize).clamp(1, 4000);
    let pts: Vec<Option<Pos2>> = (0..=n).map(|k| map.to_screen(world(motion::position(p3, spatial, t0 + (t1 - t0) * k as f64 / n as f64)))).collect();
    for w in pts.windows(2) {
        if let (Some(a), Some(b)) = (w[0], w[1]) {
            painter.line_segment([a, b], Stroke::new(1.2, PATH.gamma_multiply(0.8)));
        }
    }
    let per_frame = ((t1 - t0) / step) as usize;
    if per_frame <= 600 {
        for k in 0..=per_frame {
            if let Some(q) = map.to_screen(world(motion::position(p3, spatial, t0 + k as f64 * step))) {
                painter.circle_filled(q, 1.4, PATH);
            }
        }
    }
    let here = map.to_screen(world(layer.position_at(t)));
    let alt = ui.input(|i| i.modifiers.alt);
    // keys and handles (handles only once a key has a curve)
    let mut hits: Vec<(Pos2, f64, Part)> = Vec::new();
    for &kt in &times {
        let p = motion::position(p3, &[], kt);
        let Some(c) = map.to_screen(world(p)) else { continue };
        if let Some(s) = motion::at(spatial, kt) {
            for (part, h) in [(Part::In, s.i), (Part::Out, s.o)] {
                if h != [0.0; 3]
                    && let Some(hp) = map.to_screen(world(add(p, h)))
                {
                    painter.line_segment([c, hp], Stroke::new(1.0, PATH.gamma_multiply(0.6)));
                    painter.circle_filled(hp, 3.0, PATH);
                    hits.push((hp, kt, part));
                }
            }
        }
        let on_key = (kt - t).abs() < 1e-4;
        painter.rect(Rect::from_center_size(c, vec2(7.0, 7.0)), 0.0, if on_key { PATH } else { crate::theme::DEEP }, Stroke::new(1.2, PATH), StrokeKind::Middle);
        // the key under the layer itself belongs to the move tool unless Alt pulls a curve
        if alt || here.is_none_or(|h| h.distance(c) > 9.0) {
            hits.push((c, kt, Part::Key));
        }
    }

    let drag_id = ui.make_persistent_id(("motion_path_drag", salt));
    let mut drag: Option<Drag> = ui.data(|d| d.get_temp(drag_id)).flatten();
    let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| resp.rect.contains(*p));
    let near = pointer.and_then(|p| hits.iter().filter(|h| h.0.distance(p) < 7.0).min_by(|a, b| a.0.distance(p).total_cmp(&b.0.distance(p))).copied());
    // a drag starts where the button went down (the mouse has moved a few px by now)
    let origin = ui.input(|i| i.pointer.press_origin());
    let grabbed = origin.and_then(|o| hits.iter().filter(|h| h.0.distance(o) < 7.0).min_by(|a, b| a.0.distance(o).total_cmp(&b.0.distance(o))).copied());
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let (Some((_, kt, part)), Some(from)) = (grabbed, origin)
    {
        let s = motion::at(spatial, kt).copied().unwrap_or(Spatial { t: kt, ..Default::default() });
        drag = Some(Drag { key: kt, part, from, p: motion::position(p3, &[], kt), i: s.i, o: s.o });
    }
    let down = ui.input(|i| i.pointer.primary_down());
    if let (Some(dr), Some(p), true) = (drag, pointer, down) {
        let d = to_local_delta(map.world_delta(world(dr.p), p - dr.from));
        let keep_3d = layer.three.is_some();
        if let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == id) {
            match (dr.part, alt) {
                (Part::Key, false) => {
                    // move the key: x, y (and z) at the key's time
                    let np = add(dr.p, d);
                    l.transform.x.set_key(dr.key, np[0]);
                    l.transform.y.set_key(dr.key, np[1]);
                    if keep_3d && let Some(th) = l.three.as_mut() {
                        th.z.set_key(dr.key, np[2]);
                    }
                }
                (part, _) => {
                    // pull or bend a curve: Out (or a key pulled with Alt) leads, In mirrors it
                    let (o, i) = match part {
                        Part::In => {
                            let i = add(dr.i, d);
                            (if alt { dr.o } else { i.map(|v| -v) }, i)
                        }
                        Part::Out => {
                            let o = add(dr.o, d);
                            (o, if alt { dr.i } else { o.map(|v| -v) })
                        }
                        Part::Key => (d, d.map(|v| -v)),
                    };
                    let (o, i) = if keep_3d { (o, i) } else { ([o[0], o[1], 0.0], [i[0], i[1], 0.0]) };
                    let sp = &mut l.transform.spatial;
                    match sp.iter_mut().find(|s| (s.t - dr.key).abs() < 1e-4) {
                        Some(s) => {
                            s.i = i;
                            s.o = o;
                        }
                        None => sp.push(Spatial { t: dr.key, i, o }),
                    }
                }
            }
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if !down {
        drag = None;
    }
    if near.is_some() && drag.is_none() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    let busy = drag.is_some() || near.is_some() || (ui.input(|i| i.pointer.primary_down()) && grabbed.is_some());
    ui.data_mut(|d| d.insert_temp(drag_id, drag));
    busy
}
