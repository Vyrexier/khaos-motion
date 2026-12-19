//! Timeline panel, laid out like the desktop: transport row (time, fps, play, sound, keyframe),
//! ruler with the work area, and a row per layer (twirl, eye or speaker, label, number, name,
//! parent) with its bar and keyframes.
//! - Drag the ruler to scrub; drag the lanes sideways through time or up and down; pinch to zoom.
//! - Tap a row to pick its layer; double-tap it (or tap its twirl) to show its keyframed
//!   properties under it (the desktop's U).
//! - Hold a row, then drag: move the layer up or down the stack.
//! - Drag a keyframe sideways to move it (frames; sticks to the playhead with Snap on).
use super::{Ctx, label_color};
use crate::ui::{self, Icon};
use egui::{Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use km_core::anim::Prop;
use km_core::project::{Layer, LayerKind};
use km_engine::theme::{self, BRAND, BRAND_TEXT, LINE, MUTED, TEXT, TEXT2};

const ROW: f32 = 34.0;
const SUB: f32 = 28.0;

fn diamond(p: &egui::Painter, c: Pos2, r: f32, fill: Color32) {
    p.add(Shape::convex_polygon(vec![c + vec2(0.0, -r), c + vec2(r, 0.0), c + vec2(0.0, r), c + vec2(-r, 0.0)], fill, Stroke::new(1.0, theme::DEEP)));
}

/// The layer's keyframed transform properties, for the rows U shows.
fn animated(l: &Layer) -> Vec<(&'static str, Vec<f64>)> {
    let tr = &l.transform;
    let times = |ps: &[&Prop]| {
        let mut v: Vec<f64> = ps.iter().flat_map(|p| p.keys.iter().map(|k| k.t)).collect();
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        v
    };
    let remap = l.time_remap.as_ref().map(|p| times(&[p])).unwrap_or_default();
    [("Position", times(&[&tr.x, &tr.y])), ("Scale", times(&[&tr.scale])), ("Rotation", times(&[&tr.rotation])), ("Opacity", times(&[&tr.opacity])), ("Time remap", remap)].into_iter().filter(|(_, v)| !v.is_empty()).collect()
}

fn key_times(l: &Layer) -> Vec<f64> {
    let mut v: Vec<f64> = animated(l).into_iter().flat_map(|(_, t)| t).collect();
    v.sort_by(f64::total_cmp);
    v.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    v
}

/// The props a timeline row's keys belong to: one property row, or all of them (the layer row).
fn props_of<'a>(l: &'a mut Layer, row: Option<&str>) -> Vec<&'a mut Prop> {
    let tf = &mut l.transform;
    let mut out: Vec<&mut Prop> = Vec::new();
    let all = row.is_none();
    if all || row == Some("Position") {
        out.push(&mut tf.x);
        out.push(&mut tf.y);
    }
    if all || row == Some("Scale") {
        out.push(&mut tf.scale);
        if let Some(sy) = &mut tf.scale_y {
            out.push(sy);
        }
    }
    if all || row == Some("Rotation") {
        out.push(&mut tf.rotation);
    }
    if all || row == Some("Opacity") {
        out.push(&mut tf.opacity);
    }
    if (all || row == Some("Time remap"))
        && let Some(p) = &mut l.time_remap
    {
        out.push(p);
    }
    out
}

/// Move the keys at `from` to `to` (a key already at `to` blocks the move). True if any moved.
fn move_keys(l: &mut Layer, row: Option<&str>, from: f64, to: f64) -> bool {
    let props = props_of(l, row);
    if props.iter().any(|p| p.keys.iter().any(|k| (k.t - to).abs() < 1e-4)) {
        return false;
    }
    let mut moved = false;
    for p in props {
        for k in p.keys.iter_mut().filter(|k| (k.t - from).abs() < 1e-4) {
            k.t = to;
            moved = true;
        }
        p.keys.sort_by(|a, b| a.t.total_cmp(&b.t));
    }
    moved
}

/// What a press on the lanes turned into.
#[derive(Clone, Debug, PartialEq)]
pub enum Grab {
    /// keys of a layer (row = None) or of one property row, now at `at`
    Keys { layer: uuid::Uuid, row: Option<&'static str>, at: f64, start: f64 },
    /// a layer lifted to a new place in the stack (index it would land on)
    Reorder { layer: uuid::Uuid, to: usize },
}

fn has_sound(l: &Layer) -> bool {
    l.audio_only || matches!(l.kind, LayerKind::Media { .. })
}

pub fn show(ui: &mut Ui, r: Rect, c: &mut Ctx) {
    let comp = c.project.comp().clone();
    let frame = 1.0 / comp.fps;
    let t = c.t;
    let p = ui.painter().with_clip_rect(r);
    p.rect_filled(r, 0.0, theme::BG);

    // ---- transport
    let tr = Rect::from_min_size(r.min, vec2(r.width(), 42.0));
    p.text(pos2(tr.min.x + 10.0, tr.center().y), Align2::LEFT_CENTER, crate::timecode_long(t, comp.fps), theme::mono(16.0), BRAND_TEXT);
    p.text(pos2(tr.min.x + 122.0, tr.center().y), Align2::LEFT_CENTER, format!("{} fps", comp.fps), theme::body(11.0), MUTED);
    let mut tu = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(tr.min.x + 160.0, tr.min.y), tr.max)).layout(egui::Layout::left_to_right(egui::Align::Center)));
    tu.spacing_mut().item_spacing.x = 0.0;
    let small = vec2(38.0, 40.0);
    if ui::icon_button_sized(&mut tu, if *c.playing { Icon::Pause } else { Icon::Play }, TEXT, small, 16.0).clicked() {
        *c.playing = !*c.playing;
    }
    if ui::icon_button_sized(&mut tu, if c.st.muted { Icon::Mute } else { Icon::Speaker }, if c.st.muted { BRAND_TEXT } else { TEXT2 }, small, 18.0).on_hover_text("Preview sound").clicked() {
        c.st.muted = !c.st.muted;
    }
    tu.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        // keyframe: on the picked layer's keyframed properties, or its position when none are
        let sel = c.st.selected;
        let on_key = sel.and_then(|id| comp.layers.iter().find(|l| l.id == id)).is_some_and(|l| key_times(l).iter().any(|k| (k - t).abs() < 1e-4));
        if ui::icon_button_sized(ui, if on_key { Icon::Key } else { Icon::KeyOutline }, if sel.is_none() { MUTED.gamma_multiply(0.5) } else if on_key { BRAND_TEXT } else { TEXT2 }, small, 15.0).clicked() {
            match sel.and_then(|id| c.project.comp_mut().layers.iter_mut().find(|l| l.id == id)) {
                Some(l) => {
                    let tf = &mut l.transform;
                    let mut props: Vec<&mut Prop> = [&mut tf.x, &mut tf.y, &mut tf.scale, &mut tf.rotation, &mut tf.opacity].into_iter().filter(|p| p.animated()).collect();
                    if props.is_empty() {
                        props = vec![&mut tf.x, &mut tf.y];
                    }
                    for pr in props {
                        if pr.has_key_at(t) == on_key {
                            pr.toggle_key(t);
                        }
                    }
                }
                None => *c.out = super::Out::Toast("Pick a layer first".into()),
            }
        }
    });

    // ---- columns and time mapping
    let names_w = if c.compact { (r.width() * 0.3).clamp(170.0, 240.0) } else { 150.0 };
    let ruler = Rect::from_min_max(pos2(r.min.x, tr.max.y), pos2(r.max.x, tr.max.y + 24.0));
    let lanes = Rect::from_min_max(pos2(r.min.x + names_w, ruler.min.y), r.max);
    // refit when the panel changes width (rotated phone, split view)
    let fit_pps = ((lanes.width() - 16.0) / comp.duration.max(0.1) as f32).max(1.0);
    if c.st.pps <= 0.0 || (c.st.lanes_w - lanes.width()).abs() > 1.0 {
        c.st.lanes_w = lanes.width();
        c.st.pps = fit_pps;
        c.st.view_t0 = 0.0;
    }
    // never further out than the whole comp, never past its ends
    c.st.pps = c.st.pps.max(fit_pps);
    let pps = c.st.pps;
    let max_t0 = (comp.duration - ((lanes.width() - 16.0) / pps) as f64).max(0.0);
    // (the ends are kept by the momentum scroller below, which lets them stretch and spring back)
    // keep the playhead in view while playing
    let span = (lanes.width() / pps) as f64;
    if *c.playing && (t < c.st.view_t0 || t > c.st.view_t0 + span * 0.95) {
        c.st.view_t0 = (t - span * 0.1).clamp(0.0, max_t0);
        crate::motion::stop(ui.ctx(), ui.scope_id().with("tl_x"));
    }
    let t0 = c.st.view_t0;
    let x_of = |tt: f64| lanes.min.x + ((tt - t0) as f32) * pps;
    p.hline(r.x_range(), ruler.max.y - 0.5, Stroke::new(1.0, LINE));
    p.vline(lanes.min.x, ruler.min.y..=r.max.y, Stroke::new(1.0, LINE));
    p.text(pos2(r.min.x + 8.0, ruler.center().y), Align2::LEFT_CENTER, "Layer", theme::body(11.0), MUTED);
    if c.compact {
        p.text(pos2(lanes.min.x - 10.0, ruler.center().y), Align2::RIGHT_CENTER, "Parent", theme::body(11.0), MUTED);
    }
    let lp = p.with_clip_rect(lanes.intersect(r));
    let step = [0.5, 1.0, 2.0, 3.0, 5.0, 10.0, 30.0, 60.0].into_iter().find(|s| *s as f32 * pps > 54.0).unwrap_or(60.0);
    let mut tick = (t0 / step).floor() * step;
    while x_of(tick) < lanes.max.x {
        if tick >= 0.0 && tick <= comp.duration + 1e-9 {
            let x = x_of(tick);
            lp.vline(x, ruler.max.y - 5.0..=ruler.max.y, Stroke::new(1.0, ui::OFF));
            lp.text(pos2(x + 2.0, ruler.min.y + 9.0), Align2::LEFT_CENTER, format!("{}s", tick), theme::mono(10.0), MUTED);
        }
        tick += step;
    }
    let (wa, wb) = comp.work();
    lp.rect_filled(Rect::from_min_max(pos2(x_of(0.0), ruler.min.y + 2.0), pos2(x_of(comp.duration), ruler.min.y + 6.0)), 2.0, ui::OFF);
    lp.rect_filled(Rect::from_min_max(pos2(x_of(wa), ruler.min.y + 2.0), pos2(x_of(wb), ruler.min.y + 6.0)), 2.0, Color32::from_rgb(0x4F, 0xA3, 0x6A));
    lp.rect_filled(Rect::from_min_max(pos2(x_of(comp.duration), lanes.min.y + 24.0), lanes.max), 0.0, Color32::from_black_alpha(80));

    // scrub on the ruler
    let rresp = ui.interact(Rect::from_min_max(pos2(lanes.min.x, ruler.min.y), pos2(lanes.max.x, ruler.max.y)), ui.scope_id().with("ruler"), Sense::click_and_drag());
    if (rresp.dragged() || rresp.clicked())
        && let Some(pos) = rresp.interact_pointer_pos()
    {
        *c.time = (t0 + ((pos.x - lanes.min.x) / pps) as f64).clamp(0.0, comp.duration - frame);
        *c.playing = false;
    }

    // ---- rows: layers, and their keyframed properties when U is on
    enum RowKind<'a> {
        Layer(&'a Layer, usize),
        Prop(&'a Layer, &'static str, Vec<f64>),
    }
    let mut rows: Vec<(RowKind, f32)> = Vec::new();
    for (i, l) in comp.layers.iter().enumerate() {
        rows.push((RowKind::Layer(l, i + 1), ROW));
        if c.st.expanded.contains(&l.id) {
            for (name, keys) in animated(l) {
                rows.push((RowKind::Prop(l, name, keys), SUB));
            }
        }
    }
    let rows_area = Rect::from_min_max(pos2(r.min.x, ruler.max.y), r.max);
    let total: f32 = rows.iter().map(|(_, h)| h).sum();
    let max_off = (total - rows_area.height() + 8.0).max(0.0);
    let drag = ui.interact(Rect::from_min_max(pos2(r.min.x, rows_area.min.y), rows_area.max), ui.scope_id().with("lanes"), Sense::click_and_drag());
    // which row is under a point, and the keys near it
    let off0 = c.st.row_off;
    let row_at = |y: f32| -> Option<usize> {
        let mut top = rows_area.min.y - off0;
        for (k, (_, h)) in rows.iter().enumerate() {
            if y >= top && y < top + h {
                return Some(k);
            }
            top += h;
        }
        None
    };
    let key_near = |k: usize, x: f32| -> Option<f64> {
        let keys = match &rows[k].0 {
            RowKind::Layer(l, _) => key_times(l),
            RowKind::Prop(_, _, keys) => keys.clone(),
        };
        keys.into_iter().filter(|kt| (x_of(*kt) - x).abs() < 14.0).min_by(|a, b| (x_of(*a) - x).abs().total_cmp(&(x_of(*b) - x).abs()))
    };
    let row_layer = |k: usize| match &rows[k].0 {
        RowKind::Layer(l, _) | RowKind::Prop(l, _, _) => l.id,
    };
    // hold still on a layer row: lift it (then drag it up or down the stack)
    let (origin, held, moved_far) = ui.ctx().input(|i| {
        let o = i.pointer.press_origin();
        let held = i.pointer.press_start_time().map(|s| i.time - s).unwrap_or(0.0);
        let far = match (o, i.pointer.interact_pos()) {
            (Some(o), Some(q)) => (q - o).length() > 8.0,
            _ => false,
        };
        (o, held, far)
    });
    if c.st.grab.is_none()
        && drag.is_pointer_button_down_on()
        && !moved_far
        && held > 0.45
        && let Some(k) = origin.and_then(|o| row_at(o.y))
        && let RowKind::Layer(l, n) = &rows[k].0
    {
        c.st.grab = Some(Grab::Reorder { layer: l.id, to: n - 1 });
        let at = origin.unwrap_or(rows_area.center());
        super::menu::open(ui.ctx(), c, l.id, at);
    }
    if drag.drag_started() {
        c.st.drag_axis = None;
        // a drag that starts on a keyframe moves it
        if c.st.grab.is_none()
            && let Some(o) = origin.filter(|o| o.x >= lanes.min.x)
            && let Some(k) = row_at(o.y)
            && let Some(kt) = key_near(k, o.x)
        {
            let row = match &rows[k].0 {
                RowKind::Prop(_, name, _) => Some(*name),
                RowKind::Layer(..) => None,
            };
            c.st.grab = Some(Grab::Keys { layer: row_layer(k), row, at: kt, start: kt });
            c.st.selected = Some(row_layer(k));
        }
    }
    let pointer = ui.ctx().input(|i| i.pointer.interact_pos());
    let pinching = ui.ctx().input(|i| i.multi_touch()).is_some();
    let mut pan = egui::Vec2::ZERO;
    match c.st.grab.clone() {
        Some(Grab::Keys { layer, row, at, start }) if drag.dragged() => {
            let x0 = origin.map(|o| o.x).unwrap_or(0.0);
            let mut want = start + ((pointer.map(|q| q.x).unwrap_or(x0) - x0) / pps) as f64;
            want = comp.snap(want.clamp(0.0, comp.duration));
            if c.st.snap && (x_of(want) - x_of(t)).abs() < 10.0 {
                want = t;
            }
            if (want - at).abs() > 1e-6
                && let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == layer)
                && move_keys(l, row, at, want)
            {
                c.st.grab = Some(Grab::Keys { layer, row, at: want, start });
            }
            *c.playing = false;
        }
        Some(Grab::Reorder { layer, .. }) if drag.is_pointer_button_down_on() || drag.dragged() => {
            // moving the lifted layer: the menu gives way to the reorder
            if moved_far {
                c.st.menu = None;
            }
            // the layer row under the finger is where it lands
            if let Some(q) = pointer {
                let n = comp.layers.len();
                let mut top = rows_area.min.y - c.st.row_off;
                let mut to = n.saturating_sub(1);
                for (kind, h) in &rows {
                    if let RowKind::Layer(_, num) = kind
                        && q.y < top + h
                    {
                        to = num - 1;
                        break;
                    }
                    top += h;
                }
                // drag near the top or bottom edge: scroll
                if q.y < rows_area.min.y + 20.0 {
                    c.st.row_off = (c.st.row_off - 6.0).clamp(0.0, max_off);
                } else if q.y > rows_area.max.y - 20.0 {
                    c.st.row_off = (c.st.row_off + 6.0).clamp(0.0, max_off);
                }
                c.st.grab = Some(Grab::Reorder { layer, to });
                ui.ctx().request_repaint();
            }
        }
        Some(Grab::Reorder { layer, to }) => {
            let cp = c.project.comp_mut();
            if let Some(i) = cp.layers.iter().position(|l| l.id == layer) {
                let l = cp.layers.remove(i);
                cp.layers.insert(to.min(cp.layers.len()), l);
            }
            c.st.grab = None;
        }
        Some(Grab::Keys { .. }) => c.st.grab = None,
        None => {
            if drag.dragged() && !pinching {
                let d = drag.drag_delta();
                if c.st.drag_axis.is_none() && d.length() > 1.0 {
                    c.st.drag_axis = Some(d.x.abs() >= d.y.abs());
                }
                match c.st.drag_axis {
                    Some(true) => pan.x = d.x,
                    Some(false) => pan.y = d.y,
                    None => {}
                }
            }
        }
    }
    // sideways and up/down with momentum and a rubber band at the ends (one axis per drag)
    let finger = drag.is_pointer_button_down_on() && c.st.grab.is_none() && !pinching;
    let vx = crate::motion::kinetic(ui.ctx(), ui.scope_id().with("tl_x"), c.st.view_t0 as f32 * pps, -pan.x, finger && c.st.drag_axis == Some(true), 0.0, max_t0 as f32 * pps, lanes.width());
    c.st.view_t0 = (vx / pps) as f64;
    c.st.row_off = crate::motion::kinetic(ui.ctx(), ui.scope_id().with("tl_y"), c.st.row_off, -pan.y, finger && c.st.drag_axis == Some(false), 0.0, max_off, rows_area.height());
    // still holding (no drag yet): keep the frames coming so the hold can be noticed
    if drag.is_pointer_button_down_on() && c.st.grab.is_none() {
        ui.ctx().request_repaint();
    }
    // pinch (two fingers, sideways) or ctrl + wheel: zoom time around the fingers
    let zoom = match ui.ctx().input(|i| i.multi_touch()).filter(|m| r.contains(m.center_pos)) {
        Some(m) => Some((m.zoom_delta_2d.x.max(0.01), m.center_pos.x)),
        None if drag.hovered() || rresp.hovered() => {
            let z = ui.ctx().input(|i| i.zoom_delta());
            ((z - 1.0).abs() > 1e-4).then(|| (z, ui.ctx().input(|i| i.pointer.hover_pos()).map_or(x_of(t), |p| p.x)))
        }
        None => None,
    };
    if let Some((z, at_x)) = zoom
        && (z - 1.0).abs() > 1e-4
    {
        let at_x = at_x.max(lanes.min.x);
        let keep = t0 + ((at_x - lanes.min.x) / pps) as f64;
        c.st.pps = (c.st.pps * z).clamp(fit_pps, 2400.0);
        c.st.view_t0 = (keep - ((at_x - lanes.min.x) / c.st.pps) as f64).clamp(0.0, comp.duration);
        crate::motion::stop(ui.ctx(), ui.scope_id().with("tl_x"));
    }
    // double-tap a layer row: its keyframed properties open under it (and close again)
    if drag.double_clicked()
        && let Some(k) = drag.interact_pointer_pos().and_then(|q| row_at(q.y))
    {
        let id = row_layer(k);
        match c.st.expanded.iter().position(|e| *e == id) {
            Some(i) => {
                c.st.expanded.remove(i);
            }
            None => c.st.expanded.push(id),
        }
    }
    let rp = p.with_clip_rect(rows_area.intersect(r));
    let bp = rp.with_clip_rect(lanes.intersect(rows_area).intersect(r));
    let mut y = rows_area.min.y - c.st.row_off;
    let mut tapped_row = None;
    let mut toggle: Option<(uuid::Uuid, bool)> = None;
    let mut twirl_hit: Option<uuid::Uuid> = None;
    let tap = drag.clicked().then(|| drag.interact_pointer_pos()).flatten();
    for (kind, h) in &rows {
        let row = Rect::from_min_size(pos2(r.min.x, y), vec2(r.width(), *h));
        y += h;
        if row.max.y < rows_area.min.y || row.min.y > rows_area.max.y {
            continue;
        }
        match kind {
            RowKind::Layer(l, n) => {
                let on = c.st.selected == Some(l.id);
                if on {
                    rp.rect_filled(row, 0.0, theme::SELECTED);
                }
                rp.hline(row.x_range(), row.max.y - 0.5, Stroke::new(1.0, Color32::from_white_alpha(8)));
                if let Some(Grab::Reorder { layer, .. }) = &c.st.grab
                    && *layer == l.id
                {
                    rp.rect_stroke(row.shrink(1.0), 3.0, Stroke::new(1.5, BRAND), egui::StrokeKind::Inside);
                }
                // twirl: open / close the keyframed properties (only when there are some)
                let twirl = Rect::from_min_size(row.min, vec2(18.0, row.height()));
                let open = c.st.expanded.contains(&l.id);
                if !key_times(l).is_empty() {
                    ui::icon(&rp, Rect::from_center_size(twirl.center() + vec2(3.0, 0.0), vec2(12.0, 12.0)), if open { Icon::Chevron } else { Icon::ChevronRight }, MUTED);
                    if tap.is_some_and(|q| twirl.contains(q)) {
                        twirl_hit = Some(l.id);
                    }
                }
                // eye (pictures) or speaker (sound only); media gets both
                let mut x = row.min.x + 20.0;
                let switch = |x: f32| Rect::from_min_size(pos2(x, row.min.y), vec2(24.0, row.height()));
                if !l.audio_only {
                    let er = switch(x);
                    ui::icon(&rp, Rect::from_center_size(er.center(), vec2(16.0, 16.0)), if l.visible { Icon::Eye } else { Icon::EyeOff }, if l.visible { TEXT2 } else { MUTED });
                    if tap.is_some_and(|q| er.contains(q)) {
                        toggle = Some((l.id, false));
                    }
                    x += 24.0;
                }
                if has_sound(l) {
                    let sr = switch(x);
                    ui::icon(&rp, Rect::from_center_size(sr.center(), vec2(16.0, 16.0)), if l.audio_on { Icon::Speaker } else { Icon::Mute }, if l.audio_on { TEXT2 } else { MUTED });
                    if tap.is_some_and(|q| sr.contains(q)) {
                        toggle = Some((l.id, true));
                    }
                    x += 24.0;
                }
                rp.rect_filled(Rect::from_center_size(pos2(x + 5.0, row.center().y), vec2(8.0, 8.0)), 2.0, label_color(l));
                rp.text(pos2(x + 14.0, row.center().y), Align2::LEFT_CENTER, n.to_string(), theme::mono(10.0), MUTED);
                let name_x = x + 28.0;
                let parent = l.parent.and_then(|pid| comp.layers.iter().find(|o| o.id == pid));
                let name_end = if c.compact { lanes.min.x - 70.0 } else if parent.is_some() { lanes.min.x - 22.0 } else { lanes.min.x - 6.0 };
                ui::text_fit(&rp, pos2(name_x, row.center().y), &l.name, if on { theme::medium(12.0) } else { theme::body(12.0) }, TEXT, name_end - name_x);
                if c.compact {
                    ui::text_fit(&rp, pos2(lanes.min.x - 64.0, row.center().y), parent.map(|p| p.name.as_str()).unwrap_or("None"), theme::body(11.0), MUTED, 58.0);
                } else if parent.is_some() {
                    ui::icon(&rp, Rect::from_center_size(pos2(lanes.min.x - 12.0, row.center().y), vec2(13.0, 13.0)), Icon::Link, theme::BRAND_LINE);
                }
                // the bar and its keyframes
                let bar = Rect::from_min_max(pos2(x_of(l.start), row.min.y + 8.0), pos2(x_of(l.end), row.max.y - 8.0));
                let col = label_color(l);
                if l.audio_only {
                    bp.rect_filled(bar, 4.0, col.gamma_multiply(0.35));
                } else {
                    bp.rect_filled(bar, 4.0, if on { col } else { col.gamma_multiply(0.8) });
                }
                if on {
                    bp.rect_stroke(bar, 4.0, Stroke::new(1.5, TEXT), egui::StrokeKind::Inside);
                }
                for kt in key_times(l) {
                    diamond(&bp, pos2(x_of(kt), bar.center().y), 4.5, if (kt - t).abs() < 0.5 * frame { BRAND_TEXT } else { TEXT });
                }
                if tap.is_some_and(|q| q.x >= lanes.min.x && row.contains(q)) || tap.is_some_and(|q| q.x < lanes.min.x && row.contains(q) && toggle.is_none()) {
                    tapped_row = Some(Some(l.id));
                }
            }
            RowKind::Prop(l, name, keys) => {
                rp.text(pos2(row.min.x + 56.0, row.center().y), Align2::LEFT_CENTER, *name, theme::body(11.0), TEXT2);
                for kt in keys {
                    diamond(&bp, pos2(x_of(*kt), row.center().y), 4.0, if (kt - t).abs() < 0.5 * frame { BRAND_TEXT } else { TEXT2 });
                }
                // tap a property row: jump to its nearest keyframe
                if let Some(q) = tap.filter(|q| row.contains(*q) && q.x >= lanes.min.x) {
                    let at = t0 + ((q.x - lanes.min.x) / pps) as f64;
                    if let Some(k) = keys.iter().min_by(|a, b| (*a - at).abs().total_cmp(&(*b - at).abs())) {
                        *c.time = *k;
                        *c.playing = false;
                    }
                    tapped_row = Some(Some(l.id));
                }
            }
        }
    }
    if let Some(Grab::Reorder { to, .. }) = &c.st.grab {
        let mut top = rows_area.min.y - c.st.row_off;
        for (kind, h) in &rows {
            if let RowKind::Layer(_, num) = kind
                && num - 1 == *to
            {
                rp.hline(r.x_range(), top + 1.0, Stroke::new(2.0, BRAND));
                rp.text(pos2(r.max.x - 10.0, top + 10.0), Align2::RIGHT_CENTER, "Move here", theme::body(11.0), BRAND_TEXT);
                break;
            }
            top += h;
        }
    }
    if comp.layers.is_empty() {
        rp.text(pos2(lanes.min.x + 12.0, rows_area.min.y + 30.0), Align2::LEFT_CENTER, "Add text or a shape with the tools", theme::body(13.0), MUTED);
    }
    if let Some(id) = twirl_hit {
        match c.st.expanded.iter().position(|e| *e == id) {
            Some(i) => {
                c.st.expanded.remove(i);
            }
            None => c.st.expanded.push(id),
        }
    } else if let Some((id, sound)) = toggle
        && let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id)
    {
        if sound {
            l.audio_on = !l.audio_on;
        } else {
            l.visible = !l.visible;
        }
    } else if let Some(sel) = tapped_row {
        c.st.selected = sel;
    } else if tap.is_some() {
        c.st.selected = None;
    }
    // carrying an effect: the layer row under the finger takes it
    if c.st.dnd.is_some()
        && let Some(q) = ui.ctx().input(|i| i.pointer.latest_pos()).filter(|q| rows_area.contains(*q))
        && let Some(k) = row_at(q.y)
    {
        let id = row_layer(k);
        let mut top = rows_area.min.y - off0;
        for (j, (_, h)) in rows.iter().enumerate() {
            if j == k {
                let rr = Rect::from_min_size(pos2(r.min.x, top), vec2(r.width(), *h));
                rp.rect(rr.shrink(1.0), 4.0, BRAND.gamma_multiply(0.25), Stroke::new(2.0, BRAND), egui::StrokeKind::Inside);
                break;
            }
            top += h;
        }
        let name = comp.layers.iter().find(|l| l.id == id).map(|l| l.name.clone()).unwrap_or_default();
        if let Some(d) = &mut c.st.dnd {
            d.target = Some((id, name));
        }
    }
    // playhead
    let hx = x_of(t);
    if hx >= lanes.min.x - 1.0 && hx <= lanes.max.x {
        p.vline(hx, ruler.min.y + 8.0..=r.max.y, Stroke::new(1.5, BRAND));
        p.add(Shape::convex_polygon(vec![pos2(hx - 6.0, ruler.min.y + 8.0), pos2(hx + 6.0, ruler.min.y + 8.0), pos2(hx + 6.0, ruler.min.y + 16.0), pos2(hx, ruler.min.y + 22.0), pos2(hx - 6.0, ruler.min.y + 16.0)], BRAND, Stroke::NONE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use km_core::anim::Key;
    use km_core::project::Comp;

    #[test]
    fn keys_move_and_never_stack() {
        let mut comp = Comp::new("c", 100, 100, 30.0, 4.0);
        let id = comp.add_layer(LayerKind::Solid { color: [0; 3], width: 10, height: 10 }, "s");
        let l = comp.layers.iter_mut().find(|l| l.id == id).expect("layer");
        l.transform.x.keys = vec![Key::new(0.0, 0.0), Key::new(1.0, 10.0)];
        l.transform.opacity.keys = vec![Key::new(1.0, 50.0), Key::new(2.0, 100.0)];
        // the layer row moves every key at 1 s
        assert!(move_keys(l, None, 1.0, 1.5));
        assert_eq!(l.transform.x.keys[1].t, 1.5);
        assert_eq!(l.transform.opacity.keys[0].t, 1.5);
        // a property row moves only its own; onto another key is refused
        assert!(!move_keys(l, Some("Opacity"), 1.5, 2.0));
        assert!(move_keys(l, Some("Position"), 0.0, 0.5));
        assert_eq!(l.transform.x.keys[0].t, 0.5);
        assert_eq!(l.transform.opacity.keys[0].t, 1.5);
    }
}
