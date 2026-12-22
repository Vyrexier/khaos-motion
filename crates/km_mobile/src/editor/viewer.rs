//! The viewer: the rendered frame, tap a layer to pick it, drag to move it, its box and handles;
//! under it the viewer bar (fit, time, quality) like the desktop.
use super::{Ctx, Env};
use crate::ui;
use egui::{Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use km_core::project::{Layer, Project};
use km_engine::render::Renderer;
use km_engine::theme::{self, BRAND, BRAND_LINE, BRAND_TEXT, TEXT, TEXT2};
use crate::ui::PANEL;

/// Corners of a layer on screen (comp px → screen through `to_screen`).
fn layer_corners(p: &Project, l: &Layer, t: f64, r: Option<&Renderer>, to_screen: &dyn Fn(f64, f64) -> Pos2) -> Option<[Pos2; 4]> {
    let w = km_core::rig::world(p.comp(), l.id, t)?;
    let size = km_engine::render::layer_box(l, r, &p.media);
    let (hw, hh) = (size.x as f64 / 2.0, size.y as f64 / 2.0 * l.transform.stretch(t));
    if hw <= 0.0 || hh <= 0.0 {
        return None;
    }
    Some([(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)].map(|(x, y)| {
        let (a, b) = w.to_world(x, y);
        to_screen(a, b)
    }))
}

fn inside(c: &[Pos2; 4], p: Pos2) -> bool {
    let mut sign = 0.0f32;
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        let cross = (b - a).x * (p - a).y - (b - a).y * (p - a).x;
        if cross.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    true
}

/// The box's handles on screen: 4 corners, the middle of each side long enough to have room for
/// one (on a short side it would sit on the corners and hide the outline), and the turn knob.
fn box_handles(cs: &[Pos2; 4]) -> Vec<(Handle, Pos2)> {
    let ctr = cs[0] + (cs[2] - cs[0]) * 0.5;
    let mut v: Vec<(Handle, Pos2)> = cs.iter().map(|q| (Handle::Corner, *q)).collect();
    for (i, kind) in [Handle::Top, Handle::Right, Handle::Bottom, Handle::Left].into_iter().enumerate() {
        let (a, b) = (cs[i], cs[(i + 1) % 4]);
        if (b - a).length() >= 44.0 {
            v.push((kind, a + (b - a) * 0.5));
        }
    }
    let top = cs[0] + (cs[1] - cs[0]) * 0.5;
    v.push((Handle::Turn, top + (top - ctr).normalized() * 34.0));
    v
}

/// A handle on the picked layer's box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Handle {
    Corner,
    Top,
    Right,
    Bottom,
    Left,
    Turn,
}

/// A handle being dragged: where the layer's middle and the finger started, its axes on screen,
/// and its scale / height / turn when it started.
#[derive(Clone, Debug)]
pub struct HandleGrab {
    handle: Handle,
    ctr: Pos2,
    start: Pos2,
    ux: egui::Vec2,
    uy: egui::Vec2,
    s0: f64,
    sy0: f64,
    r0: f64,
}

/// The Pen: drawing a path point by point on the preview. Tap to add a point, drag right away to
/// pull its curve handles, tap the first point to close it (it fills), Done to keep it open.
#[derive(Clone, Debug, Default)]
pub struct Pen {
    /// the path's layer, once the first point is down
    layer: Option<uuid::Uuid>,
    /// the point whose handles the finger is pulling
    pull: Option<usize>,
}

/// Drawing a custom Mask on a layer point by point in the preview.
#[derive(Clone, Debug)]
pub struct MaskPen {
    pub layer: uuid::Uuid,
    pub mask: Option<usize>,
    pub pull: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
enum MaskPart {
    Point,
    In,
    Out,
}

#[derive(Clone, Copy, Debug)]
pub struct MaskGrab {
    mask: usize,
    vertex: usize,
    part: MaskPart,
}

#[derive(Clone, Copy, Debug)]
enum PathPart {
    Key,
    In,
    Out,
}

#[derive(Clone, Copy, Debug)]
pub struct PathGrab {
    key: f64,
    part: PathPart,
    from: Pos2,
    p: [f64; 3],
    i: [f64; 3],
    o: [f64; 3],
}

const PATH_COL: Color32 = Color32::from_rgb(0xC9, 0x8B, 0xFF);
const MASK_COL: Color32 = Color32::from_rgb(0xF5, 0xB8, 0x41);
const NULL_COL: Color32 = Color32::from_rgb(0xFF, 0x5A, 0x5F);

/// The path of a Pen layer (its first shape), where the layer stands, and the shape's fill.
fn pen_path(project: &mut Project, id: uuid::Uuid) -> Option<(&mut km_core::path::Path, [f64; 2], &mut Option<km_core::shape::Fill>)> {
    let l = project.comp_mut().layers.iter_mut().find(|l| l.id == id)?;
    let at = [l.transform.x.v, l.transform.y.v];
    let km_core::project::LayerKind::Vector(v) = &mut l.kind else { return None };
    let km_core::shape::Item { geom, fill, .. } = v.items.first_mut()?;
    let km_core::shape::Geom::Path { path } = geom else { return None };
    Some((path, at, fill))
}

/// Stand a drawn shape's layer in the middle of its path (the box and turning go around the
/// shape, not around the first point), keeping the drawing where it is.
fn recenter(project: &mut Project, id: uuid::Uuid) {
    let Some(l) = project.comp_mut().layers.iter_mut().find(|l| l.id == id) else { return };
    let km_core::project::LayerKind::Vector(v) = &mut l.kind else { return };
    let Some((lo, hi)) = km_core::shape::bounds(v, 0.0) else { return };
    let m = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    if let Some(km_core::shape::Item { geom: km_core::shape::Geom::Path { path }, .. }) = v.items.first_mut() {
        for pt in &mut path.points {
            pt.p = [pt.p[0] - m[0], pt.p[1] - m[1]];
        }
    }
    l.transform.x.v += m[0];
    l.transform.y.v += m[1];
}

fn pen(ui: &mut Ui, ctx: &egui::Context, stage: Rect, view: Rect, s: f32, c: &mut Ctx) {
    let presp = ui.interact(stage, ui.scope_id().with("pen"), Sense::click_and_drag());
    let to_comp = |q: Pos2| [((q.x - view.min.x) / s) as f64, ((q.y - view.min.y) / s) as f64];
    let to_scr = |p: [f64; 2]| view.min + vec2(p[0] as f32, p[1] as f32) * s;
    let mut pen = c.st.pen.clone().unwrap_or_default();
    let done_r = Rect::from_center_size(pos2(stage.center().x, stage.min.y + 26.0), vec2(92.0, 34.0));
    let press = if presp.drag_started() {
        ctx.input(|i| i.pointer.press_origin())
    } else if presp.clicked() {
        presp.interact_pointer_pos()
    } else {
        None
    };
    let mut end = false;
    match press {
        Some(q) if done_r.contains(q) => end = true,
        Some(q) => end = pen_add_with(c, &mut pen, to_comp(q), 20.0 / s as f64, presp.drag_started()),
        None => {}
    }
    // pulling the new point's handles: out where the finger is, in the opposite way (smooth)
    if let (Some(k), Some(id)) = (pen.pull, pen.layer)
        && presp.dragged()
        && let Some(q) = presp.interact_pointer_pos()
        && let Some((path, at, _)) = pen_path(c.project, id)
        && let Some(v) = path.points.get_mut(k)
    {
        let cq = to_comp(q);
        let h = [cq[0] - at[0] - v.p[0], cq[1] - at[1] - v.p[1]];
        v.o = h;
        v.i = [-h[0], -h[1]];
    }
    if presp.drag_stopped() {
        pen.pull = None;
    }
    // draw the points over the picture
    let p = ui.painter().with_clip_rect(stage);
    if let Some(id) = pen.layer
        && let Some((path, at, _)) = pen_path(c.project, id)
    {
        for (k, v) in path.points.iter().enumerate() {
            let q = to_scr([v.p[0] + at[0], v.p[1] + at[1]]);
            if pen.pull == Some(k) || v.o != [0.0; 2] {
                for h in [v.i, v.o] {
                    let hq = to_scr([v.p[0] + h[0] + at[0], v.p[1] + h[1] + at[1]]);
                    p.line_segment([q, hq], Stroke::new(1.0, BRAND_LINE));
                    p.circle_filled(hq, 3.5, BRAND_LINE);
                }
            }
            // the first point is where tapping closes the shape
            let r = if k == 0 && path.points.len() >= 3 { 8.0 } else { 5.0 };
            p.circle(q, r, if k == 0 { BRAND } else { Color32::WHITE }, Stroke::new(1.5, BRAND));
        }
    }
    let hint = match pen.layer {
        None => "Tap to place the first point",
        Some(_) => "Tap to add · drag to curve · tap the first point to close",
    };
    p.text(pos2(stage.center().x, done_r.max.y + 14.0), Align2::CENTER_TOP, hint, theme::body(12.0), TEXT);
    p.rect_filled(done_r, 17.0, BRAND);
    p.text(done_r.center(), Align2::CENTER_CENTER, "Done", theme::medium(14.0), Color32::WHITE);
    // the pad's cursor (Pad open with the Pen)
    if c.st.pad.is_some()
        && let Some(cur) = c.st.pen_cursor
    {
        let q = to_scr(cur);
        let st = Stroke::new(1.5, Color32::WHITE);
        p.circle_stroke(q, 9.0, Stroke::new(3.0, Color32::from_black_alpha(120)));
        p.circle_stroke(q, 9.0, st);
        for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
            p.line_segment([q + d * 5.0, q + d * 16.0], st);
        }
    }
    if end {
        pen_end(c.project, c.st, &pen);
    } else {
        c.st.pen = Some(pen);
    }
    ctx.request_repaint();
}

/// A point of the Pen at comp spot `cp` (the first one makes the shape layer). Near the first
/// point (`close_r`, comp px) it closes the shape: true = the shape is done. `pulling`: the
/// finger goes on to pull the point's handles.
fn pen_add_with(c: &mut Ctx, pen: &mut Pen, cp: [f64; 2], close_r: f64, pulling: bool) -> bool {
    use km_core::path::{Path, Vertex};
    match pen.layer {
        Some(id) if pen_path(c.project, id).is_some() => {
            if let Some((path, at, fill)) = pen_path(c.project, id) {
                let first = path.points[0].p;
                if path.points.len() >= 3 && ((first[0] + at[0] - cp[0]).hypot(first[1] + at[1] - cp[1])) < close_r {
                    path.closed = true;
                    *fill = Some(km_core::shape::Fill { color: [0x1C, 0x4F, 0xFD], opacity: km_core::anim::Prop::new(100.0) });
                    return true;
                }
                path.points.push(Vertex { p: [cp[0] - at[0], cp[1] - at[1]], i: [0.0; 2], o: [0.0; 2] });
                pen.pull = pulling.then_some(path.points.len() - 1);
            }
        }
        _ => {
            // the first point: a new shape layer standing on it, the path drawn around it
            let mut item = km_core::shape::Item::new(km_core::shape::Geom::Path { path: Path { points: vec![Vertex { p: [0.0; 2], i: [0.0; 2], o: [0.0; 2] }], closed: false } }, [0x1C, 0x4F, 0xFD]);
            item.fill = None;
            item.stroke = Some(km_core::shape::Stroke { color: [0x1C, 0x4F, 0xFD], width: km_core::anim::Prop::new(8.0), opacity: km_core::anim::Prop::new(100.0), cap: km_core::shape::Cap::Round, join: km_core::shape::Join::Round });
            let comp = c.project.comp_mut();
            let n = comp.layers.iter().filter(|l| matches!(l.kind, km_core::project::LayerKind::Vector(_))).count() + 1;
            let id = comp.add_layer(km_core::project::LayerKind::Vector(km_core::shape::Vector { items: vec![item], ..Default::default() }), &format!("Path {n}"));
            if let Some(l) = comp.layers.iter_mut().find(|l| l.id == id) {
                l.transform.x = km_core::anim::Prop::new(cp[0]);
                l.transform.y = km_core::anim::Prop::new(cp[1]);
            }
            pen.layer = Some(id);
            pen.pull = pulling.then_some(0);
        }
    }
    false
}

/// The Pen is done: a path of one point is no shape and goes away again.
pub(super) fn pen_end(project: &mut Project, st: &mut super::EditState, pen: &Pen) {
    if let Some(id) = pen.layer {
        let short = pen_path(project, id).is_some_and(|(path, _, _)| path.points.len() < 2);
        if short {
            project.comp_mut().layers.retain(|l| l.id != id);
        } else {
            recenter(project, id);
            st.selected = Some(id);
        }
    }
    st.pen = None;
    st.pad = None;
}

/// The pad's Add point: a point at its cursor.
pub(super) fn pen_add(c: &mut Ctx, cp: [f64; 2], close_r: f64) {
    let mut pen = c.st.pen.clone().unwrap_or_default();
    if pen_add_with(c, &mut pen, cp, close_r, false) {
        pen_end(c.project, c.st, &pen);
    } else {
        c.st.pen = Some(pen);
    }
}

/// The pad with Curve on: pulls the newest point's handles by `d` comp px (smooth both ways).
pub(super) fn pen_pull_by(c: &mut Ctx, d: [f64; 2]) {
    let Some(id) = c.st.pen.as_ref().and_then(|p| p.layer) else { return };
    if let Some((path, _, _)) = pen_path(c.project, id)
        && let Some(v) = path.points.last_mut()
    {
        v.o = [v.o[0] + d[0], v.o[1] + d[1]];
        v.i = [-v.o[0], -v.o[1]];
    }
}

/// Draw a custom mask directly on the selected layer in the preview.
fn mask_pen(ui: &mut Ui, ctx: &egui::Context, stage: Rect, view: Rect, s: f32, c: &mut Ctx) {
    use km_core::path::{Mask, MaskMode, Path, Vertex};
    let Some(mut mp) = c.st.mask_pen.clone() else { return };
    let t = c.t;
    let Some(world) = km_core::rig::world(c.project.comp(), mp.layer, t) else {
        c.st.mask_pen = None;
        return;
    };
    let presp = ui.interact(stage, ui.scope_id().with("mask_pen"), Sense::click_and_drag());
    let to_local = |q: Pos2| {
        let cx = ((q.x - view.min.x) / s) as f64;
        let cy = ((q.y - view.min.y) / s) as f64;
        let (lx, ly) = world.to_local(cx, cy);
        [lx, ly]
    };
    let to_scr = |p: [f64; 2]| {
        let (wx, wy) = world.to_world(p[0], p[1]);
        view.min + vec2(wx as f32, wy as f32) * s
    };
    let done_r = Rect::from_center_size(pos2(stage.center().x, stage.min.y + 26.0), vec2(92.0, 34.0));
    let press = if presp.drag_started() {
        ctx.input(|i| i.pointer.press_origin())
    } else if presp.clicked() {
        presp.interact_pointer_pos()
    } else {
        None
    };
    let mut end = false;
    match press {
        Some(q) if done_r.contains(q) => end = true,
        Some(q) => {
            let lp = to_local(q);
            let pulling = presp.drag_started();
            if let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == mp.layer) {
                match mp.mask.and_then(|mi| l.masks.get_mut(mi)) {
                    Some(m) => {
                        let path = m.path_mut_at(t);
                        let close_hit = path.points.len() >= 3 && (to_scr(path.points[0].p) - q).length() < 22.0;
                        if close_hit {
                            path.closed = true;
                            m.mode = MaskMode::Add;
                            end = true;
                        } else {
                            path.points.push(Vertex { p: lp, i: [0.0; 2], o: [0.0; 2] });
                            mp.pull = pulling.then_some(path.points.len() - 1);
                        }
                    }
                    None => {
                        let n = l.masks.len() + 1;
                        let mut m = Mask::new(format!("Mask {n}"), Path { points: vec![Vertex { p: lp, i: [0.0; 2], o: [0.0; 2] }], closed: false });
                        m.mode = MaskMode::None;
                        l.masks.push(m);
                        mp.mask = Some(l.masks.len() - 1);
                        c.st.selected_mask = mp.mask;
                        mp.pull = pulling.then_some(0);
                    }
                }
            }
        }
        None => {}
    }
    if let (Some(k), Some(mi)) = (mp.pull, mp.mask)
        && presp.dragged()
        && let Some(q) = presp.interact_pointer_pos()
        && let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == mp.layer)
        && let Some(m) = l.masks.get_mut(mi)
        && let Some(v) = m.path_mut_at(t).points.get_mut(k)
    {
        let lq = to_local(q);
        let h = [lq[0] - v.p[0], lq[1] - v.p[1]];
        v.o = h;
        v.i = [-h[0], -h[1]];
    }
    if presp.drag_stopped() {
        mp.pull = None;
    }
    let p = ui.painter().with_clip_rect(stage);
    if let Some(mi) = mp.mask
        && let Some(l) = c.project.comp().layers.iter().find(|l| l.id == mp.layer)
        && let Some(m) = l.masks.get(mi)
    {
        let path = m.path_at(t);
        let flat: Vec<Pos2> = path.flatten().into_iter().map(&to_scr).collect();
        if flat.len() >= 2 {
            p.add(Shape::line(flat, Stroke::new(1.6, MASK_COL)));
        }
        for (k, v) in path.points.iter().enumerate() {
            let q = to_scr(v.p);
            if mp.pull == Some(k) || v.o != [0.0; 2] {
                for h in [v.i, v.o] {
                    let hq = to_scr([v.p[0] + h[0], v.p[1] + h[1]]);
                    p.line_segment([q, hq], Stroke::new(1.0, MASK_COL));
                    p.circle_filled(hq, 3.5, MASK_COL);
                }
            }
            let r = if k == 0 && path.points.len() >= 3 { 8.0 } else { 5.0 };
            p.circle(q, r, if k == 0 { MASK_COL } else { Color32::WHITE }, Stroke::new(1.5, MASK_COL));
        }
    }
    let hint = match mp.mask {
        None => "Mask Pen: tap on the layer to start",
        Some(_) => "Tap to add · drag to curve · tap first point to close & cut",
    };
    p.text(pos2(stage.center().x, done_r.max.y + 14.0), Align2::CENTER_TOP, hint, theme::body(12.0), TEXT);
    p.rect_filled(done_r, 17.0, MASK_COL);
    p.text(done_r.center(), Align2::CENTER_CENTER, "Done", theme::medium(14.0), Color32::BLACK);
    if end {
        if let Some(mi) = mp.mask
            && let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == mp.layer)
            && let Some(m) = l.masks.get_mut(mi)
        {
            let pts_len = m.path_at(t).points.len();
            if pts_len < 3 {
                l.masks.remove(mi);
                c.st.selected_mask = None;
            } else if !m.path_at(t).closed {
                m.path_mut_at(t).closed = true;
                m.mode = MaskMode::Add;
            }
        }
        c.st.mask_pen = None;
    } else {
        c.st.mask_pen = Some(mp);
    }
    ctx.request_repaint();
}

/// Draw and edit the selected layer's motion path (purple curve, dots per frame, draggable keys
/// and bezier handles). Returns true when a motion path handle is actively being dragged.
#[allow(clippy::too_many_arguments)]
fn motion_path(p: &egui::Painter, ctx: &egui::Context, resp: &egui::Response, comp: &km_core::project::Comp, c: &mut Ctx, s: f32, to_screen: &dyn Fn(f64, f64) -> Pos2, two: bool) -> bool {
    use km_core::motion::{self, Spatial};
    let Some(id) = c.st.selected else {
        c.st.path_grab = None;
        return false;
    };
    let Some(layer) = comp.layers.iter().find(|l| l.id == id) else {
        c.st.path_grab = None;
        return false;
    };
    let props = layer.position_props();
    let p3 = [&props[0], &props[1], &props[2]];
    let times = motion::key_times(p3);
    if times.len() < 2 {
        c.st.path_grab = None;
        return false;
    }
    let t = c.t;
    let parent = layer.parent.and_then(|pid| km_core::rig::world(comp, pid, t));
    let world = |pt: [f64; 3]| -> [f64; 3] {
        match parent {
            Some(pw) => {
                let (x, y) = pw.to_world(pt[0], pt[1]);
                [x, y, pt[2]]
            }
            None => pt,
        }
    };
    let to_local_delta = |d: [f64; 3]| -> [f64; 3] {
        match parent {
            Some(pw) => {
                let (x, y) = pw.delta_to_local(d[0], d[1]);
                [x, y, d[2]]
            }
            None => d,
        }
    };
    let spatial = &layer.transform.spatial;
    let (t0, t1) = (times[0], *times.last().expect("2 keys"));
    let step = 1.0 / comp.fps.max(1.0);
    let n = (((t1 - t0) / step).ceil() as usize).clamp(1, 2000);
    let pts: Vec<Pos2> = (0..=n)
        .map(|k| {
            let w = world(motion::position(p3, spatial, t0 + (t1 - t0) * k as f64 / n as f64));
            to_screen(w[0], w[1])
        })
        .collect();
    if pts.len() >= 2 {
        p.add(Shape::line(pts, Stroke::new(1.5, PATH_COL.gamma_multiply(0.85))));
    }
    let per_frame = ((t1 - t0) / step) as usize;
    if per_frame <= 300 {
        for k in 0..=per_frame {
            let w = world(motion::position(p3, spatial, t0 + k as f64 * step));
            p.circle_filled(to_screen(w[0], w[1]), 1.6, PATH_COL);
        }
    }
    let here_w = world(layer.position_at(t));
    let here = to_screen(here_w[0], here_w[1]);
    let mut hits: Vec<(Pos2, f64, PathPart)> = Vec::new();
    for &kt in &times {
        let pt = motion::position(p3, &[], kt);
        let wp = world(pt);
        let sc = to_screen(wp[0], wp[1]);
        if let Some(sp) = motion::at(spatial, kt) {
            for (part, h) in [(PathPart::In, sp.i), (PathPart::Out, sp.o)] {
                if h != [0.0; 3] {
                    let hw = world([pt[0] + h[0], pt[1] + h[1], pt[2] + h[2]]);
                    let hs = to_screen(hw[0], hw[1]);
                    p.line_segment([sc, hs], Stroke::new(1.2, PATH_COL.gamma_multiply(0.7)));
                    p.circle(hs, 5.5, crate::ui::DEEP, Stroke::new(1.5, PATH_COL));
                    hits.push((hs, kt, part));
                }
            }
        }
        let on_key = (kt - t).abs() < 1e-4;
        p.rect(Rect::from_center_size(sc, vec2(9.0, 9.0)), 1.5, if on_key { PATH_COL } else { crate::ui::DEEP }, Stroke::new(1.5, PATH_COL), egui::StrokeKind::Middle);
        if here.distance(sc) > 16.0 {
            hits.push((sc, kt, PathPart::Key));
        }
    }
    let origin = ctx.input(|i| i.pointer.press_origin());
    if resp.drag_started()
        && !two
        && c.st.handle.is_none()
        && c.st.mask_grab.is_none()
        && let Some(o) = origin
        && let Some((_, kt, part)) = hits.iter().filter(|h| h.0.distance(o) < 22.0).min_by(|a, b| a.0.distance(o).total_cmp(&b.0.distance(o))).copied()
    {
        let sp = motion::at(spatial, kt).copied().unwrap_or(Spatial { t: kt, ..Default::default() });
        c.st.path_grab = Some(PathGrab { key: kt, part, from: o, p: motion::position(p3, &[], kt), i: sp.i, o: sp.o });
    }
    if let Some(pg) = c.st.path_grab {
        if resp.dragged()
            && !two
            && let Some(q) = resp.interact_pointer_pos()
            && let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id && !l.locked)
        {
            let wd = [((q.x - pg.from.x) / s) as f64, ((q.y - pg.from.y) / s) as f64, 0.0];
            let d = to_local_delta(wd);
            match pg.part {
                PathPart::Key => {
                    l.transform.x.set_key(pg.key, pg.p[0] + d[0]);
                    l.transform.y.set_key(pg.key, pg.p[1] + d[1]);
                }
                PathPart::In | PathPart::Out => {
                    let (o, i) = match pg.part {
                        PathPart::In => {
                            let ni = [pg.i[0] + d[0], pg.i[1] + d[1], 0.0];
                            ([-ni[0], -ni[1], 0.0], ni)
                        }
                        _ => {
                            let no = [pg.o[0] + d[0], pg.o[1] + d[1], 0.0];
                            (no, [-no[0], -no[1], 0.0])
                        }
                    };
                    let sp = &mut l.transform.spatial;
                    match sp.iter_mut().find(|s| (s.t - pg.key).abs() < 1e-4) {
                        Some(s) => {
                            s.i = i;
                            s.o = o;
                        }
                        None => sp.push(Spatial { t: pg.key, i, o }),
                    }
                }
            }
            *c.playing = false;
        }
        if resp.drag_stopped() || !ctx.input(|i| i.pointer.any_down()) {
            c.st.path_grab = None;
        }
        return true;
    }
    false
}

/// Draw and edit the selected layer's masks in the preview (amber outlines + draggable points/handles).
#[allow(clippy::too_many_arguments)]
fn edit_masks(p: &egui::Painter, ctx: &egui::Context, resp: &egui::Response, comp: &km_core::project::Comp, c: &mut Ctx, view: Rect, s: f32, two: bool) -> bool {
    let Some(id) = c.st.selected else {
        c.st.mask_grab = None;
        return false;
    };
    let Some(layer) = comp.layers.iter().find(|l| l.id == id) else {
        c.st.mask_grab = None;
        return false;
    };
    if layer.masks.is_empty() {
        c.st.mask_grab = None;
        return false;
    }
    let t = c.t;
    let Some(world) = km_core::rig::world(comp, id, t) else {
        c.st.mask_grab = None;
        return false;
    };
    let to_scr = |pt: [f64; 2]| {
        let (wx, wy) = world.to_world(pt[0], pt[1]);
        view.min + vec2(wx as f32, wy as f32) * s
    };
    let to_local = |q: Pos2| {
        let (cx, cy) = (((q.x - view.min.x) / s) as f64, ((q.y - view.min.y) / s) as f64);
        let (lx, ly) = world.to_local(cx, cy);
        [lx, ly]
    };
    let active_mi = c.st.selected_mask.filter(|&i| i < layer.masks.len()).unwrap_or(0);
    let mut hits: Vec<(Pos2, usize, usize, MaskPart)> = Vec::new();
    for (mi, m) in layer.masks.iter().enumerate() {
        let path = m.path_at(t);
        let flat: Vec<Pos2> = path.flatten().into_iter().map(&to_scr).collect();
        let active = mi == active_mi;
        if flat.len() >= 2 {
            p.add(Shape::line(flat, Stroke::new(if active { 1.8 } else { 1.1 }, if active { MASK_COL } else { MASK_COL.gamma_multiply(0.55) })));
        }
        if !active {
            continue;
        }
        for (vi, v) in path.points.iter().enumerate() {
            let q = to_scr(v.p);
            for (part, h) in [(MaskPart::In, v.i), (MaskPart::Out, v.o)] {
                if h != [0.0; 2] {
                    let hq = to_scr([v.p[0] + h[0], v.p[1] + h[1]]);
                    p.line_segment([q, hq], Stroke::new(1.0, MASK_COL.gamma_multiply(0.75)));
                    p.circle(hq, 4.5, crate::ui::DEEP, Stroke::new(1.3, MASK_COL));
                    hits.push((hq, mi, vi, part));
                }
            }
            let held = c.st.mask_grab.is_some_and(|g| g.mask == mi && g.vertex == vi && matches!(g.part, MaskPart::Point));
            p.circle(q, if held { 7.0 } else { 5.0 }, Color32::WHITE, Stroke::new(1.6, MASK_COL));
            hits.push((q, mi, vi, MaskPart::Point));
        }
    }
    let origin = ctx.input(|i| i.pointer.press_origin());
    if resp.drag_started()
        && !two
        && c.st.handle.is_none()
        && let Some(o) = origin
        && let Some((_, mask, vertex, part)) = hits.iter().filter(|h| h.0.distance(o) < 22.0).min_by(|a, b| a.0.distance(o).total_cmp(&b.0.distance(o))).copied()
    {
        c.st.mask_grab = Some(MaskGrab { mask, vertex, part });
    }
    if let Some(mg) = c.st.mask_grab {
        if resp.dragged()
            && !two
            && let Some(q) = resp.interact_pointer_pos()
            && let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id && !l.locked)
            && let Some(m) = l.masks.get_mut(mg.mask)
            && let Some(v) = m.path_mut_at(t).points.get_mut(mg.vertex)
        {
            let lp = to_local(q);
            match mg.part {
                MaskPart::Point => v.p = lp,
                MaskPart::In => v.i = [lp[0] - v.p[0], lp[1] - v.p[1]],
                MaskPart::Out => v.o = [lp[0] - v.p[0], lp[1] - v.p[1]],
            }
            *c.playing = false;
        }
        if resp.drag_stopped() || !ctx.input(|i| i.pointer.any_down()) {
            c.st.mask_grab = None;
        }
        return true;
    }
    false
}

/// Where layer `l` dragged to `(rx, ry)` lands with Snap on: its box (left, middle, right / top,
/// middle, bottom) sticks to the comp's edges and middle within 10 screen points; the guide lines
/// to draw go in `guides` (vertical?, at).
#[allow(clippy::too_many_arguments)]
fn snap_spot(project: &Project, l: &Layer, t: f64, r: Option<&Renderer>, to_screen: &dyn Fn(f64, f64) -> Pos2, view: Rect, s: f32, (rx, ry): (f64, f64), guides: &mut Vec<(bool, f64)>) -> (f64, f64) {
    let (mut x, mut y) = (rx, ry);
    let Some(cs) = layer_corners(project, l, t, r, to_screen) else { return (x, y) };
    let to_comp = |q: Pos2| ((q - view.min) / s).to_pos2();
    let pts = cs.map(to_comp);
    let (cx0, cx1) = pts.iter().fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q.x), a.1.max(q.x)));
    let (cy0, cy1) = pts.iter().fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q.y), a.1.max(q.y)));
    let (px, py) = (l.transform.x.value_at(t), l.transform.y.value_at(t));
    // where the box would be at the unsnapped spot
    let (ox, oy) = (rx - px, ry - py);
    let tol = 10.0 / s as f64;
    let best = |edges: [f64; 3], targets: [f64; 3]| -> Option<(f64, f64)> {
        let mut out: Option<(f64, f64)> = None;
        for e in edges {
            for tg in targets {
                let dd = tg - e;
                if dd.abs() < tol && out.is_none_or(|o| dd.abs() < o.0.abs()) {
                    out = Some((dd, tg));
                }
            }
        }
        out
    };
    let comp = project.comp();
    let (cw, ch) = (comp.width as f64, comp.height as f64);
    let ex = [cx0 as f64 + ox, (cx0 + cx1) as f64 / 2.0 + ox, cx1 as f64 + ox];
    let ey = [cy0 as f64 + oy, (cy0 + cy1) as f64 / 2.0 + oy, cy1 as f64 + oy];
    if let Some((dd, g)) = best(ex, [0.0, cw / 2.0, cw]) {
        x += dd;
        guides.push((true, g));
    }
    if let Some((dd, g)) = best(ey, [0.0, ch / 2.0, ch]) {
        y += dd;
        guides.push((false, g));
    }
    (x, y)
}

/// The 3D Custom view's free camera (not saved in the project), like the PC's.
#[derive(Clone, Copy, Debug, Default)]
pub struct Orbit {
    target: [f64; 3],
    yaw: f64,
    pitch: f64,
    dist: f64,
    /// false until placed around the comp the first time (and after a double tap)
    set: bool,
}

/// The 3D Custom view (like the PC's): the 3D layers seen from a free camera. One finger turns
/// it around the scene, two fingers zoom and move it, a double tap puts it back. 2D layers belong
/// to the comp camera's picture, so they're left out; a floor grid, the comp's frame and its
/// camera show where things are.
#[allow(clippy::too_many_arguments)]
fn custom_view(ui: &mut Ui, ctx: &egui::Context, stage: Rect, gpu: Option<(&mut Renderer, &eframe::egui_wgpu::RenderState)>, c: &mut Ctx, comp: &km_core::project::Comp, t: f64, res: f32) {
    use km_core::project::LayerKind;
    use km_core::three::Camera;
    let zoom0 = km_core::project::default_zoom(comp.width);
    let (w, h) = (comp.width as f64, comp.height as f64);
    if !c.st.orbit.set {
        c.st.orbit = Orbit { target: [w / 2.0, h / 2.0, 0.0], yaw: -35.0, pitch: -20.0, dist: zoom0 * 2.4, set: true };
    }
    let fit_r = stage.shrink(10.0);
    let fit = (fit_r.width() / comp.width as f32).min(fit_r.height() / comp.height as f32).max(0.01);
    let frame = Rect::from_center_size(fit_r.center(), vec2(comp.width as f32, comp.height as f32) * fit);
    let resp = ui.interact(stage, ui.scope_id().with("custom_view"), Sense::click_and_drag());
    let o = &mut c.st.orbit;
    let gesture = ctx.input(|i| i.multi_touch()).filter(|g| stage.contains(g.center_pos));
    let wheel = if ui.rect_contains_pointer(stage) { ctx.input(|i| i.zoom_delta()) } else { 1.0 };
    if let Some(g) = gesture {
        // world units per screen point at the target's depth
        let k = o.dist / zoom0 / fit as f64;
        let now = Camera::orbit(o.target, o.yaw, o.pitch, o.dist, zoom0, [0.0; 2]);
        let (ax, ay) = (now.axis(0), now.axis(1));
        for i in 0..3 {
            o.target[i] -= (ax[i] * g.translation_delta.x as f64 + ay[i] * g.translation_delta.y as f64) * k;
        }
        o.dist = (o.dist / g.zoom_delta.max(0.01) as f64).clamp(50.0, 1e6);
    } else if resp.dragged() {
        let d = resp.drag_delta();
        o.yaw += d.x as f64 * 0.35;
        o.pitch = (o.pitch - d.y as f64 * 0.35).clamp(-89.0, 89.0);
    }
    if wheel != 1.0 {
        o.dist = (o.dist / wheel as f64).clamp(50.0, 1e6);
    }
    if resp.double_clicked() {
        o.set = false;
    }
    let o = c.st.orbit;
    let cam = Camera::orbit(o.target, o.yaw, o.pitch, o.dist, zoom0, [w / 2.0, h / 2.0]);
    let mut vcomp = comp.clone();
    vcomp.background = [0x22, 0x22, 0x26];
    for l in vcomp.layers.iter_mut() {
        if !km_core::three::is_3d(l) && !matches!(l.kind, LayerKind::Null | LayerKind::Group | LayerKind::Camera) {
            l.visible = false;
        }
    }
    let p = ui.painter().with_clip_rect(stage);
    match gpu {
        Some((r, rs)) => {
            let (tex, _) = r.render_view(rs, &vcomp, &c.project.comps, &c.project.media, t, res, cam, 0);
            p.image(tex, frame, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => {
            p.rect_filled(frame, 0.0, PANEL);
        }
    }
    let to_scr = |q: [f64; 3]| cam.project(q).map(|(pp, _)| frame.min + vec2(pp[0] as f32, pp[1] as f32) * fit);
    // a 3D segment as a line on screen (sampled, so parts behind the camera just drop out)
    let line3 = |a: [f64; 3], b: [f64; 3], st: Stroke| {
        let pts: Vec<Option<Pos2>> = (0..=16).map(|k| {
            let f = k as f64 / 16.0;
            to_scr([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f])
        }).collect();
        for w in pts.windows(2) {
            if let (Some(x), Some(y)) = (w[0], w[1]) {
                p.line_segment([x, y], st);
            }
        }
    };
    // the floor under the comp
    let grid = Stroke::new(1.0, Color32::from_white_alpha(22));
    for k in 0..=12 {
        let x = -w + k as f64 * w * 3.0 / 12.0;
        line3([x, h, -zoom0 * 1.5], [x, h, zoom0 * 2.0], grid);
        let z = -zoom0 * 1.5 + k as f64 * zoom0 * 3.5 / 12.0;
        line3([-w, h, z], [2.0 * w, h, z], grid);
    }
    // the comp's frame, and the camera that films it
    let edge = Stroke::new(1.0, Color32::from_white_alpha(60));
    let corners = [[0.0, 0.0, 0.0], [w, 0.0, 0.0], [w, h, 0.0], [0.0, h, 0.0]];
    for i in 0..4 {
        line3(corners[i], corners[(i + 1) % 4], edge);
    }
    let cc = Camera::of(comp, t);
    let d = cc.zoom * 0.3;
    let apex = cc.to_world([0.0, 0.0, 0.0]);
    let face = [[-w, -h], [w, -h], [w, h], [-w, h]].map(|[x, y]| cc.to_world([x * 0.15, y * 0.15, d]));
    let cam_st = Stroke::new(1.4, BRAND_TEXT);
    for i in 0..4 {
        line3(apex, face[i], cam_st);
        line3(face[i], face[(i + 1) % 4], cam_st);
    }
    p.text(pos2(stage.min.x + 10.0, stage.min.y + 10.0), Align2::LEFT_TOP, "Custom view · drag to turn · pinch to zoom · double tap to reset", theme::body(11.0), Color32::from_white_alpha(150));
    ctx.request_repaint();
}

/// `rect` holds the picture and, at its bottom, the 36 pt viewer bar.
pub fn show(ui: &mut Ui, rect: Rect, c: &mut Ctx, env: Env) {
    let ctx = ui.ctx().clone();
    let touching = ctx.input(|i| i.pointer.any_down());
    let bar = Rect::from_min_max(pos2(rect.min.x, rect.max.y - 36.0), rect.max);
    let stage = Rect::from_min_max(rect.min, pos2(rect.max.x, bar.min.y));
    let comp = c.project.comp().clone();
    let t = c.t;
    let p = ui.painter().with_clip_rect(stage);
    p.rect_filled(stage, 0.0, crate::ui::STAGE);
    let aspect = comp.width as f32 / comp.height as f32;
    let fit = stage.shrink(10.0);
    let size = if fit.width() / fit.height() > aspect { vec2(fit.height() * aspect, fit.height()) } else { vec2(fit.width(), fit.width() / aspect) };
    // two fingers zoom and move the view (ctrl + wheel and the wheel on the PC); double tap = fit
    let gesture = if ui.rect_contains_pointer(stage) { ctx.input(|i| i.multi_touch()) } else { None };
    let (wheel_zoom, wheel_pan) = if ui.rect_contains_pointer(stage) { ctx.input(|i| (i.zoom_delta(), i.smooth_scroll_delta)) } else { (1.0, egui::Vec2::ZERO) };
    let pivot = ctx.input(|i| i.pointer.hover_pos()).unwrap_or(fit.center()) - fit.center();
    let view = Rect::from_center_size(fit.center() + c.st.vpan, size * c.st.vzoom);
    let s = view.width() / comp.width as f32;
    c.st.view_scale = s;
    let to_screen = |x: f64, y: f64| view.min + vec2(x as f32, y as f32) * s;
    let ppp = ctx.pixels_per_point();
    let res_base = match c.st.quality {
        1 => 1.0,
        2 => 0.5,
        3 => 0.25,
        _ => (size.x * ppp / comp.width as f32).clamp(0.05, 1.0),
    };
    // While actively scrubbing the playhead, drop resolution & pace video decodes (~18 fps) so
    // dragging the blue playhead stays 60fps smooth instead of stalling on every 1px touch move.
    let now_s = ctx.input(|i| i.time);
    let (render_t, res, interactive) = if c.st.scrubbing && !*c.playing {
        if now_s - c.st.scrub_last_render >= 0.055 || (t - c.st.scrub_t).abs() < 1e-6 {
            c.st.scrub_t = t;
            c.st.scrub_last_render = now_s;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(55));
        (c.st.scrub_t, (res_base * 0.45).clamp(0.12, 0.45), true)
    } else {
        c.st.scrub_t = t;
        (t, res_base, c.st.quality == 0 && touching && !*c.playing)
    };
    // 3D: the Custom view instead of the comp's camera (Camera / Custom in the viewer bar)
    let has3d = comp.layers.iter().any(km_core::three::is_3d);
    if c.st.custom_view && has3d {
        let gpu = match (env.renderer, env.rs) {
            (Some(r), Some(rs)) => Some((r, rs)),
            _ => None,
        };
        custom_view(ui, &ctx, stage, gpu, c, &comp, render_t, res);
        // the Pad still moves the picked layer here (no snapping: the guides are 2D)
        if let (Some((x, y)), Some(id)) = (c.st.pad_raw, c.st.selected)
            && let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id && !l.locked)
        {
            l.transform.x.set_at(t, x);
            l.transform.y.set_at(t, y);
        }
        viewer_bar(ui, bar, c, &comp, s, t, has3d);
        return;
    }
    let renderer_ref = match (env.renderer, env.rs) {
        (Some(r), Some(rs)) => {
            let (tex, _) = r.render(rs, &comp, &c.project.comps, &c.project.media, render_t, res, interactive);
            // the frame lifts off the grey stage even when the comp is black
            p.rect_filled(view.translate(vec2(0.0, 3.0)).expand(2.0), 2.0, Color32::from_black_alpha(70));
            p.image(tex, view, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            p.rect_stroke(view, 0.0, Stroke::new(1.0, Color32::from_white_alpha(46)), egui::StrokeKind::Outside);
            Some(&*r)
        }
        _ => {
            p.rect_filled(view, 0.0, PANEL);
            None
        }
    };
    let under = |project: &Project, pos: Pos2| {
        comp.layers.iter().filter(|l| t >= l.start && t < l.end && l.visible && !l.audio_only).find(|l| layer_corners(project, l, t, renderer_ref, &to_screen).is_some_and(|cs| inside(&cs, pos))).map(|l| l.id)
    };
    // two fingers: on the picked layer they scale, turn and move it (like photos in a phone
    // editor); anywhere else they zoom and move the view. Decided when the fingers land.
    let sel_corners = c.st.selected.and_then(|id| comp.layers.iter().find(|l| l.id == id)).and_then(|l| layer_corners(c.project, l, t, renderer_ref, &to_screen));
    match &gesture {
        None => c.st.pinch_layer = None,
        Some(g) if c.st.pinch_layer.is_none() => c.st.pinch_layer = Some(sel_corners.is_some_and(|cs| inside(&cs, g.center_pos))),
        _ => {}
    }
    if let (Some(g), Some(true)) = (&gesture, c.st.pinch_layer) {
        if let Some(l) = c.st.selected.and_then(|id| c.project.comp_mut().layers.iter_mut().find(|l| l.id == id && !l.locked)) {
            let tf = &mut l.transform;
            let sc = tf.scale.value_at(t) * g.zoom_delta as f64;
            tf.scale.set_at(t, sc);
            if let Some(sy) = &mut tf.scale_y {
                let v = sy.value_at(t) * g.zoom_delta as f64;
                sy.set_at(t, v);
            }
            let r = tf.rotation.value_at(t) + g.rotation_delta.to_degrees() as f64;
            tf.rotation.set_at(t, r);
            let (x, y) = (tf.x.value_at(t) + (g.translation_delta.x / s) as f64, tf.y.value_at(t) + (g.translation_delta.y / s) as f64);
            tf.x.set_at(t, x);
            tf.y.set_at(t, y);
            *c.playing = false;
        }
    } else {
        let (zd, pan) = match &gesture {
            Some(g) => (g.zoom_delta, g.translation_delta),
            None => (wheel_zoom, if wheel_zoom == 1.0 { wheel_pan } else { egui::Vec2::ZERO }),
        };
        if zd != 1.0 || pan != egui::Vec2::ZERO {
            let nz = (c.st.vzoom * zd).clamp(0.25, 16.0);
            let k = nz / c.st.vzoom;
            c.st.vpan = pivot + (c.st.vpan - pivot) * k + pan;
            c.st.vzoom = nz;
        }
    }
    // carrying an effect: check both finger position and floating card center (-46pt)
    if c.st.dnd.is_some()
        && let Some(raw) = ctx.input(|i| i.pointer.latest_pos())
        && let Some(id) = [raw, raw + vec2(0.0, -46.0)].into_iter().filter(|q| stage.contains(*q)).find_map(|q| under(c.project, q))
        && let Some(l) = comp.layers.iter().find(|l| l.id == id)
        && let Some(cs) = layer_corners(c.project, l, t, renderer_ref, &to_screen)
    {
        p.add(Shape::convex_polygon(cs.to_vec(), BRAND.gamma_multiply(0.22), Stroke::new(3.0, BRAND)));
        if let Some(d) = &mut c.st.dnd {
            d.target = Some((id, l.name.clone()));
        }
    }
    let resp = ui.interact(stage, ui.scope_id().with("stage"), Sense::click_and_drag());
    // drawing with the Pen or Mask Pen: its own touch area on top takes taps and drags
    if c.st.pen.is_some() {
        pen(ui, &ctx, stage, view, s, c);
    } else if c.st.mask_pen.is_some() {
        mask_pen(ui, &ctx, stage, view, s, c);
    }
    let two = gesture.is_some();
    let dnd_busy = c.st.dnd.is_some();
    // mask vertices/handles and motion path keys/handles take priority over moving the whole layer
    let mask_busy = dnd_busy || (c.st.pen.is_none() && c.st.mask_pen.is_none() && edit_masks(&p, &ctx, &resp, &comp, c, view, s, two));
    let path_busy = dnd_busy || (c.st.pen.is_none() && c.st.mask_pen.is_none() && !mask_busy && motion_path(&p, &ctx, &resp, &comp, c, s, &to_screen, two));
    // the box's handles: corners scale, side middles stretch, the knob above turns it
    let handles = sel_corners.map(|cs| box_handles(&cs)).unwrap_or_default();
    if resp.double_clicked() && !mask_busy && !path_busy {
        c.st.vzoom = 1.0;
        c.st.vpan = egui::Vec2::ZERO;
    }
    // hold a layer: its menu
    if (resp.long_touched() || resp.secondary_clicked())
        && c.st.handle.is_none()
        && !mask_busy
        && !path_busy
        && let Some(pos) = resp.interact_pointer_pos()
        && let Some(id) = under(c.project, pos)
    {
        super::menu::open(&ctx, c, id, pos);
    }
    if resp.clicked()
        && !mask_busy
        && !path_busy
        && let Some(pos) = resp.interact_pointer_pos()
    {
        c.st.selected = under(c.project, pos);
    }
    // a drag that starts on a layer moves it; on empty space it moves the view
    if resp.drag_started()
        && !mask_busy
        && !path_busy
        && let (Some(o), Some(cs)) = (ctx.input(|i| i.pointer.press_origin()), sel_corners)
        && let Some((h, _)) = handles.iter().filter(|(_, q)| (*q - o).length() < 22.0).min_by(|a, b| (a.1 - o).length().total_cmp(&(b.1 - o).length()))
        && let Some(l) = c.st.selected.and_then(|id| comp.layers.iter().find(|l| l.id == id))
    {
        let ctr = cs[0] + (cs[2] - cs[0]) * 0.5;
        let tf = &l.transform;
        let s0 = tf.scale.value_at(t);
        c.st.handle = Some(HandleGrab {
            handle: *h,
            ctr,
            start: o,
            ux: ((cs[1] + (cs[2] - cs[1]) * 0.5) - ctr).normalized(),
            uy: ((cs[2] + (cs[3] - cs[2]) * 0.5) - ctr).normalized(),
            s0,
            sy0: tf.scale_y.as_ref().map_or(s0, |p| p.value_at(t)),
            r0: tf.rotation.value_at(t),
        });
    }
    if let Some(hg) = c.st.handle.clone() {
        if resp.dragged()
            && !two
            && let Some(q) = resp.interact_pointer_pos()
            && let Some(l) = c.st.selected.and_then(|id| c.project.comp_mut().layers.iter_mut().find(|l| l.id == id && !l.locked))
        {
            let along = |u: egui::Vec2| {
                let a = (hg.start - hg.ctr).dot(u);
                if a.abs() < 1.0 { 1.0 } else { ((q - hg.ctr).dot(u) / a).max(0.01) as f64 }
            };
            let tf = &mut l.transform;
            match hg.handle {
                Handle::Corner => {
                    let f = ((q - hg.ctr).length() / (hg.start - hg.ctr).length().max(1.0)) as f64;
                    tf.scale.set_at(t, hg.s0 * f);
                    if let Some(sy) = &mut tf.scale_y {
                        sy.set_at(t, hg.sy0 * f);
                    }
                }
                Handle::Left | Handle::Right => {
                    tf.scale.set_at(t, hg.s0 * along(hg.ux));
                    tf.scale_y.get_or_insert_with(|| km_core::anim::Prop::new(hg.sy0)).set_at(t, hg.sy0);
                }
                Handle::Top | Handle::Bottom => {
                    tf.scale_y.get_or_insert_with(|| km_core::anim::Prop::new(hg.sy0)).set_at(t, hg.sy0 * along(hg.uy));
                }
                Handle::Turn => {
                    let a0 = (hg.start - hg.ctr).angle();
                    let a1 = (q - hg.ctr).angle();
                    let mut r = hg.r0 + (a1 - a0).to_degrees() as f64;
                    // with Snap on, sticks to every 15 degrees
                    if c.st.snap && ((r / 15.0).round() * 15.0 - r).abs() < 3.0 {
                        r = (r / 15.0).round() * 15.0;
                    }
                    tf.rotation.set_at(t, r);
                }
            }
            *c.playing = false;
        }
        if resp.drag_stopped() || !touching {
            c.st.handle = None;
        }
    } else if resp.drag_started() && !mask_busy && !path_busy {
        c.st.drag_raw = None;
        if let Some(pos) = ctx.input(|i| i.pointer.press_origin()).or_else(|| resp.interact_pointer_pos())
            && let Some(id) = under(c.project, pos)
        {
            c.st.selected = Some(id);
            if let Some(l) = c.project.comp().layers.iter().find(|l| l.id == id) {
                c.st.drag_raw = Some((l.transform.x.value_at(t), l.transform.y.value_at(t)));
            }
        }
    }
    let mut guides: Vec<(bool, f64)> = Vec::new();
    if resp.dragged() && !two && c.st.handle.is_none() && !mask_busy && !path_busy {
        match c.st.drag_raw {
            Some((rx, ry)) if c.st.selected.is_some() => {
                let d = resp.drag_delta() / s;
                let (rx, ry) = (rx + d.x as f64, ry + d.y as f64);
                c.st.drag_raw = Some((rx, ry));
                let id = c.st.selected.expect("checked");
                let (mut x, mut y) = (rx, ry);
                if c.st.snap
                    && let Some(l) = c.project.comp().layers.iter().find(|l| l.id == id)
                {
                    (x, y) = snap_spot(c.project, l, t, renderer_ref, &to_screen, view, s, (rx, ry), &mut guides);
                }
                if let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id && !l.locked) {
                    l.transform.x.set_at(t, x);
                    l.transform.y.set_at(t, y);
                }
                *c.playing = false;
            }
            _ => c.st.vpan += resp.drag_delta(),
        }
    }
    if resp.drag_stopped() {
        c.st.drag_raw = None;
    }
    // the Pad moves the picked layer through here, so Snap and its guides work as for a finger
    if let (Some(raw), Some(id)) = (c.st.pad_raw, c.st.selected) {
        let (mut x, mut y) = raw;
        if c.st.snap
            && let Some(l) = c.project.comp().layers.iter().find(|l| l.id == id)
        {
            (x, y) = snap_spot(c.project, l, t, renderer_ref, &to_screen, view, s, raw, &mut guides);
        }
        if let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id && !l.locked) {
            l.transform.x.set_at(t, x);
            l.transform.y.set_at(t, y);
        }
    }
    for (vertical, at) in guides {
        let a = to_screen(if vertical { at } else { 0.0 }, if vertical { 0.0 } else { at });
        let b = to_screen(if vertical { at } else { comp.width as f64 }, if vertical { comp.height as f64 } else { at });
        p.line_segment([a, b], Stroke::new(1.0, Color32::from_rgb(0xFF, 0x4F, 0xD8)));
    }
    // visible Null objects always show a subtle AE-style red frame + crosshair
    for nl in comp.layers.iter().filter(|l| l.visible && l.kind == km_core::project::LayerKind::Null && t >= l.start && t < l.end) {
        if let Some(cs) = layer_corners(c.project, nl, t, renderer_ref, &to_screen) {
            let ctr = cs[0] + (cs[2] - cs[0]) * 0.5;
            p.add(Shape::closed_line(cs.to_vec(), Stroke::new(1.2, NULL_COL.gamma_multiply(0.85))));
            p.line_segment([ctr + vec2(-8.0, 0.0), ctr + vec2(8.0, 0.0)], Stroke::new(1.2, NULL_COL));
            p.line_segment([ctr + vec2(0.0, -8.0), ctr + vec2(0.0, 8.0)], Stroke::new(1.2, NULL_COL));
        }
    }
    if let Some(l) = c.st.selected.and_then(|id| c.project.comp().layers.iter().find(|l| l.id == id))
        && let Some(cs) = layer_corners(c.project, l, t, renderer_ref, &to_screen)
    {
        // a newly picked layer's box pops into place
        let pop_id = ui.scope_id().with("selpop");
        if c.st.sel_pop != Some(l.id) {
            c.st.sel_pop = Some(l.id);
            crate::motion::kick(&ctx, pop_id, 0.0, 0.0);
        }
        let k = crate::motion::spring(&ctx, pop_id, 1.0, crate::motion::POP);
        let ctr = cs[0] + (cs[2] - cs[0]) * 0.5;
        let grow = 1.0 + (1.0 - k) * 0.1;
        let cs = cs.map(|q| ctr + (q - ctr) * grow);
        let a = k.clamp(0.0, 1.0);
        p.add(Shape::closed_line(cs.to_vec(), Stroke::new(1.2, BRAND_LINE.gamma_multiply(a))));
        let top_mid = cs[0] + (cs[1] - cs[0]) * 0.5;
        let held = c.st.handle.as_ref().map(|h| h.handle);
        for (kind, q) in box_handles(&cs) {
            if kind == Handle::Turn {
                p.line_segment([top_mid, q], Stroke::new(1.0, BRAND_LINE.gamma_multiply(a)));
                p.circle(q, (if held == Some(kind) { 10.0 } else { 8.0 }) * a, TEXT, Stroke::new(1.2, BRAND));
                ui::icon_turn(&p, q, BRAND);
            } else {
                p.circle(q, (if held == Some(kind) { 6.0 } else { 4.0 }) * a, TEXT, Stroke::new(1.2, BRAND));
            }
        }
        p.circle_stroke(ctr, 7.0 * a, Stroke::new(1.5, TEXT.gamma_multiply(a)));
    }

    viewer_bar(ui, bar, c, &comp, s, t, has3d);
}

/// The bar under the picture: fit / zoom, the time, Camera or Custom view (3D), preview quality.
fn viewer_bar(ui: &mut Ui, bar: Rect, c: &mut Ctx, comp: &km_core::project::Comp, s: f32, t: f64, has3d: bool) {
    let bp = ui.painter();
    bp.rect_filled(bar, 0.0, PANEL);
    let y = bar.center().y;
    let fit_r = Rect::from_min_size(pos2(bar.min.x, bar.min.y), vec2(70.0, bar.height()));
    let zoomed = (c.st.vzoom - 1.0).abs() > 0.01 || c.st.vpan != egui::Vec2::ZERO;
    if ui.interact(fit_r, ui.scope_id().with("fit"), Sense::click()).clicked() {
        c.st.vzoom = 1.0;
        c.st.vpan = egui::Vec2::ZERO;
    }
    bp.text(pos2(bar.min.x + 12.0, y), Align2::LEFT_CENTER, if zoomed { format!("{:.0}%", s * 100.0) } else { format!("Fit {:.0}%", s * 100.0) }, theme::body(12.0), if zoomed { BRAND_TEXT } else { TEXT2 });
    bp.text(pos2(bar.min.x + 76.0, y), Align2::LEFT_CENTER, crate::timecode_long(t, comp.fps), theme::mono(12.0), BRAND_TEXT);
    // preview resolution: tap to pick (compact 26pt height inside the 36pt bar)
    let qr = Rect::from_min_max(pos2(bar.max.x - 94.0, bar.min.y + 5.0), pos2(bar.max.x - 8.0, bar.max.y - 5.0));
    let mut qu = ui.new_child(egui::UiBuilder::new().max_rect(qr).layout(egui::Layout::right_to_left(egui::Align::Center)));
    let opts: Vec<String> = crate::QUALITY.iter().map(|s| s.to_string()).collect();
    let q = c.st.quality.min(opts.len() - 1);
    if let Some(k) = ui::dropdown(&mut qu, egui::Id::unique("preview_res"), &opts[q], 84.0, &opts, Some(q)) {
        c.st.quality = k;
    }
    // 3D: which camera the picture comes from
    if has3d {
        let w = 128.0;
        let x0 = (bar.center().x - w / 2.0).clamp(bar.min.x + 160.0, (bar.max.x - 100.0 - w).max(bar.min.x + 160.0));
        let seg = Rect::from_min_size(pos2(x0, bar.min.y + 5.0), vec2(w, bar.height() - 10.0));
        let bp = ui.painter();
        bp.rect(seg, 8.0, crate::ui::RAISED, Stroke::new(1.0, crate::ui::LINE), egui::StrokeKind::Inside);
        for (k, name) in ["Camera", "Custom"].into_iter().enumerate() {
            let cr = Rect::from_min_size(pos2(seg.min.x + k as f32 * w / 2.0, seg.min.y), vec2(w / 2.0, seg.height()));
            let on = c.st.custom_view == (k == 1);
            if on {
                ui.painter().rect_filled(cr.shrink(2.0), 6.0, crate::ui::SELECTED);
            }
            ui.painter().text(cr.center(), Align2::CENTER_CENTER, name, theme::medium(11.0), if on { BRAND_TEXT } else { TEXT2 });
            if ui.interact(cr, ui.scope_id().with(("view3d", k)), Sense::click()).clicked() {
                c.st.custom_view = k == 1;
            }
        }
    }
}
