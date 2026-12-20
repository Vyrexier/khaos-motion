//! The viewer: the rendered frame, tap a layer to pick it, drag to move it, its box and handles;
//! under it the viewer bar (fit, time, quality) like the desktop.
use super::{Ctx, Env};
use crate::ui;
use egui::{Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use km_core::project::{Layer, Project};
use km_engine::render::Renderer;
use km_engine::theme::{self, BRAND, BRAND_LINE, BRAND_TEXT, PANEL, TEXT, TEXT2};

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
    use km_core::path::{Path, Vertex};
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
        Some(q) => {
            let cp = to_comp(q);
            let pulling = presp.drag_started();
            match pen.layer {
                Some(id) if pen_path(c.project, id).is_some() => {
                    if let Some((path, at, fill)) = pen_path(c.project, id) {
                        let first = path.points[0].p;
                        if path.points.len() >= 3 && (to_scr([first[0] + at[0], first[1] + at[1]]) - q).length() < 20.0 {
                            path.closed = true;
                            *fill = Some(km_core::shape::Fill { color: [0x1C, 0x4F, 0xFD], opacity: km_core::anim::Prop::new(100.0) });
                            end = true;
                        } else {
                            path.points.push(Vertex { p: [cp[0] - at[0], cp[1] - at[1]], i: [0.0; 2], o: [0.0; 2] });
                            pen.pull = pulling.then_some(path.points.len() - 1);
                        }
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
        }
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
    if end {
        // a path of one point is no shape: take it away again
        if let Some(id) = pen.layer {
            let short = pen_path(c.project, id).is_some_and(|(path, _, _)| path.points.len() < 2);
            if short {
                c.project.comp_mut().layers.retain(|l| l.id != id);
            } else {
                recenter(c.project, id);
                c.st.selected = Some(id);
            }
        }
        c.st.pen = None;
    } else {
        c.st.pen = Some(pen);
    }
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
    p.rect_filled(stage, 0.0, theme::DEEP);
    let aspect = comp.width as f32 / comp.height as f32;
    let fit = stage.shrink(10.0);
    let size = if fit.width() / fit.height() > aspect { vec2(fit.height() * aspect, fit.height()) } else { vec2(fit.width(), fit.width() / aspect) };
    // two fingers zoom and move the view (ctrl + wheel and the wheel on the PC); double tap = fit
    let gesture = if ui.rect_contains_pointer(stage) { ctx.input(|i| i.multi_touch()) } else { None };
    let (wheel_zoom, wheel_pan) = if ui.rect_contains_pointer(stage) { ctx.input(|i| (i.zoom_delta(), i.smooth_scroll_delta)) } else { (1.0, egui::Vec2::ZERO) };
    let pivot = ctx.input(|i| i.pointer.hover_pos()).unwrap_or(fit.center()) - fit.center();
    let view = Rect::from_center_size(fit.center() + c.st.vpan, size * c.st.vzoom);
    let s = view.width() / comp.width as f32;
    let to_screen = |x: f64, y: f64| view.min + vec2(x as f32, y as f32) * s;
    let ppp = ctx.pixels_per_point();
    let res = match c.st.quality {
        1 => 1.0,
        2 => 0.5,
        3 => 0.25,
        _ => (size.x * ppp / comp.width as f32).clamp(0.05, 1.0),
    };
    let renderer_ref = match (env.renderer, env.rs) {
        (Some(r), Some(rs)) => {
            let (tex, _) = r.render(rs, &comp, &c.project.comps, &c.project.media, t, res, c.st.quality == 0 && touching && !*c.playing);
            p.image(tex, view, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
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
    // carrying an effect: the layer under the finger takes it (it lights up)
    if c.st.dnd.is_some()
        && let Some(q) = ctx.input(|i| i.pointer.latest_pos()).filter(|q| stage.contains(*q))
        && let Some(id) = under(c.project, q)
        && let Some(l) = comp.layers.iter().find(|l| l.id == id)
        && let Some(cs) = layer_corners(c.project, l, t, renderer_ref, &to_screen)
    {
        p.add(Shape::convex_polygon(cs.to_vec(), BRAND.gamma_multiply(0.22), Stroke::new(3.0, BRAND)));
        if let Some(d) = &mut c.st.dnd {
            d.target = Some((id, l.name.clone()));
        }
    }
    let resp = ui.interact(stage, ui.scope_id().with("stage"), Sense::click_and_drag());
    // drawing with the Pen: its own touch area on top takes taps and drags (two fingers still zoom)
    if c.st.pen.is_some() {
        pen(ui, &ctx, stage, view, s, c);
    }
    // the box's handles: corners scale, side middles stretch, the knob above turns it
    let handles = sel_corners.map(|cs| box_handles(&cs)).unwrap_or_default();
    if resp.double_clicked() {
        c.st.vzoom = 1.0;
        c.st.vpan = egui::Vec2::ZERO;
    }
    let two = gesture.is_some();
    // hold a layer: its menu
    if (resp.long_touched() || resp.secondary_clicked())
        && c.st.handle.is_none()
        && let Some(pos) = resp.interact_pointer_pos()
        && let Some(id) = under(c.project, pos)
    {
        super::menu::open(&ctx, c, id, pos);
    }
    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        c.st.selected = under(c.project, pos);
    }
    // a drag that starts on a layer moves it; on empty space it moves the view
    if resp.drag_started()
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
    } else if resp.drag_started() {
        c.st.drag_raw = None;
        if let Some(pos) = resp.interact_pointer_pos()
            && let Some(id) = under(c.project, pos)
        {
            c.st.selected = Some(id);
            if let Some(l) = c.project.comp().layers.iter().find(|l| l.id == id) {
                c.st.drag_raw = Some((l.transform.x.value_at(t), l.transform.y.value_at(t)));
            }
        }
    }
    let mut guides: Vec<(bool, f64)> = Vec::new();
    if resp.dragged() && !two && c.st.handle.is_none() {
        match c.st.drag_raw {
            Some((rx, ry)) if c.st.selected.is_some() => {
                let d = resp.drag_delta() / s;
                let (rx, ry) = (rx + d.x as f64, ry + d.y as f64);
                c.st.drag_raw = Some((rx, ry));
                let id = c.st.selected.expect("checked");
                // snap the layer's box (left, middle, right / top, middle, bottom) to the comp's
                let (mut x, mut y) = (rx, ry);
                if c.st.snap
                    && let Some(l) = c.project.comp().layers.iter().find(|l| l.id == id)
                    && let Some(cs) = layer_corners(c.project, l, t, renderer_ref, &to_screen)
                {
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
    for (vertical, at) in guides {
        let a = to_screen(if vertical { at } else { 0.0 }, if vertical { 0.0 } else { at });
        let b = to_screen(if vertical { at } else { comp.width as f64 }, if vertical { comp.height as f64 } else { at });
        p.line_segment([a, b], Stroke::new(1.0, Color32::from_rgb(0xFF, 0x4F, 0xD8)));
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

    // viewer bar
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
    // preview resolution: tap to pick
    let qr = Rect::from_min_max(pos2(bar.max.x - 104.0, bar.min.y + 1.0), pos2(bar.max.x - 6.0, bar.max.y - 1.0));
    let mut qu = ui.new_child(egui::UiBuilder::new().max_rect(qr).layout(egui::Layout::right_to_left(egui::Align::Center)));
    let opts: Vec<String> = crate::QUALITY.iter().map(|s| s.to_string()).collect();
    let q = c.st.quality.min(opts.len() - 1);
    if let Some(k) = ui::dropdown(&mut qu, egui::Id::unique("preview_res"), &opts[q], 96.0, &opts, Some(q)) {
        c.st.quality = k;
    }
}
