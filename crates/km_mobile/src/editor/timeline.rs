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
use km_core::anim::{Ease, Prop};
use km_core::project::{Layer, LayerKind};
use km_engine::theme::{self, BRAND, BRAND_TEXT, LINE, MUTED, RAISED2, TEXT, TEXT2};

const ROW: f32 = 34.0;
const SUB: f32 = 28.0;

fn diamond(p: &egui::Painter, c: Pos2, r: f32, fill: Color32) {
    p.add(Shape::convex_polygon(vec![c + vec2(0.0, -r), c + vec2(r, 0.0), c + vec2(0.0, r), c + vec2(-r, 0.0)], fill, Stroke::new(1.0, theme::DEEP)));
}

/// The layer's keyframed transform properties, for the rows U shows.
/// A layer's keyframable numbers as timeline rows: (row name, its props). Position is X and Y
/// together; 3D, time remap and shape values follow the transform. Same order as `rows_mut`.
fn rows_of(l: &Layer) -> Vec<(String, Vec<&Prop>)> {
    let tf = &l.transform;
    let mut v: Vec<(String, Vec<&Prop>)> = vec![
        ("Position".into(), vec![&tf.x, &tf.y]),
        ("Scale".into(), [Some(&tf.scale), tf.scale_y.as_ref()].into_iter().flatten().collect()),
        ("Rotation".into(), vec![&tf.rotation]),
        ("Opacity".into(), vec![&tf.opacity]),
    ];
    if let Some(th) = &l.three {
        v.extend([("Position Z".into(), vec![&th.z]), ("X Rotation".into(), vec![&th.rot_x]), ("Y Rotation".into(), vec![&th.rot_y])]);
    }
    if let Some(p) = &l.time_remap {
        v.push(("Time remap".into(), vec![p]));
    }
    if let LayerKind::Vector(sh) = &l.kind {
        v.extend(sh.props().into_iter().map(|(n, _, p)| (n, vec![p])));
    }
    v
}

fn rows_mut(l: &mut Layer) -> Vec<(String, Vec<&mut Prop>)> {
    let shape_names: Vec<String> = match &l.kind {
        LayerKind::Vector(sh) => sh.props().into_iter().map(|(n, _, _)| n).collect(),
        _ => Vec::new(),
    };
    let tf = &mut l.transform;
    let mut v: Vec<(String, Vec<&mut Prop>)> = vec![
        ("Position".into(), vec![&mut tf.x, &mut tf.y]),
        ("Scale".into(), [Some(&mut tf.scale), tf.scale_y.as_mut()].into_iter().flatten().collect()),
        ("Rotation".into(), vec![&mut tf.rotation]),
        ("Opacity".into(), vec![&mut tf.opacity]),
    ];
    if let Some(th) = &mut l.three {
        v.extend([("Position Z".into(), vec![&mut th.z]), ("X Rotation".into(), vec![&mut th.rot_x]), ("Y Rotation".into(), vec![&mut th.rot_y])]);
    }
    if let Some(p) = &mut l.time_remap {
        v.push(("Time remap".into(), vec![p]));
    }
    if let LayerKind::Vector(sh) = &mut l.kind {
        v.extend(shape_names.into_iter().zip(sh.props_mut()).map(|(n, p)| (n, vec![p])));
    }
    v
}

/// The rows that have keyframes, with their key times.
fn animated(l: &Layer) -> Vec<(String, Vec<f64>)> {
    rows_of(l)
        .into_iter()
        .filter_map(|(name, ps)| {
            let mut v: Vec<f64> = ps.iter().flat_map(|p| p.keys.iter().map(|k| k.t)).collect();
            v.sort_by(f64::total_cmp);
            v.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
            (!v.is_empty()).then_some((name, v))
        })
        .collect()
}

fn key_times(l: &Layer) -> Vec<f64> {
    let mut v: Vec<f64> = animated(l).into_iter().flat_map(|(_, t)| t).collect();
    v.sort_by(f64::total_cmp);
    v.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    v
}

/// The props a timeline row's keys belong to: one property row, or all of them (the layer row).
fn props_of<'a>(l: &'a mut Layer, row: Option<&str>) -> Vec<&'a mut Prop> {
    rows_mut(l).into_iter().filter(|(n, _)| row.is_none_or(|r| r == n)).flat_map(|(_, ps)| ps).collect()
}

/// A keyframe picked by a tap: its layer, its row (None = every row of the layer) and its time.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyPick {
    layer: uuid::Uuid,
    row: Option<String>,
    t: f64,
}

const KEY_ACTIONS: [&str; 8] = ["Linear", "Ease in", "Ease out", "Easy ease", "Hold", "Copy", "Paste", "Delete"];
const EASES: [Ease; 5] = [Ease::Linear, Ease::EaseIn, Ease::EaseOut, Ease::Easy, Ease::Hold];

/// A small drawing of how ease `k` of EASES moves (value over time).
fn ease_glyph(p: &egui::Painter, r: Rect, k: usize, col: Color32) {
    let st = Stroke::new(1.6, col);
    let at = |x: f32, y: f32| pos2(r.min.x + x * r.width(), r.max.y - y * r.height());
    if k == 4 {
        p.add(Shape::line(vec![at(0.0, 0.0), at(0.85, 0.0), at(0.85, 1.0), at(1.0, 1.0)], st));
        return;
    }
    let [a, b] = [[(0.33, 0.33), (0.67, 0.67)], [(0.33, 0.33), (0.67, 1.0)], [(0.33, 0.0), (0.67, 0.67)], [(0.33, 0.0), (0.67, 1.0)]][k];
    p.add(egui::epaint::CubicBezierShape::from_points_stroke([at(0.0, 0.0), at(a.0, a.1), at(b.0, b.1), at(1.0, 1.0)], false, Color32::TRANSPARENT, st));
}

/// The picked key's actions in a small card over it: its ease, copy, paste (copied keys onto the
/// picked layer at the playhead) and delete.
fn key_strip(ui: &mut Ui, at: Pos2, lanes: Rect, c: &mut Ctx) {
    let Some(kp) = c.st.key_pick.clone() else { return };
    let ctx = ui.ctx().clone();
    let (bw, bh) = (62.0, 52.0);
    let size = vec2(bw * 5.0 + 12.0, bh * 2.0 + 12.0);
    let screen = ctx.content_rect();
    let x0 = (at.x - size.x / 2.0).clamp(screen.min.x + 6.0, screen.max.x - size.x - 6.0);
    // above the key, or under it when there is no room
    let y0 = if at.y - 16.0 - size.y > screen.min.y + 8.0 { at.y - 16.0 - size.y } else { at.y + 16.0 };
    let strip = Rect::from_min_size(pos2(x0, y0), size);
    let k_open = crate::motion::spring(&ctx, egui::Id::unique(("key_strip_k", kp.t.to_bits())), 1.0, crate::motion::POP);
    let can_paste = !c.st.key_clip.is_empty();
    let mut hit = None;
    egui::Area::new(egui::Id::unique("key_strip")).order(egui::Order::Foreground).fixed_pos(strip.min).show(&ctx, |ui| {
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        let r = theme::scaled(r, 0.9 + 0.1 * k_open);
        let p = ui.painter();
        p.rect_filled(r.translate(vec2(0.0, 4.0)), 14.0, Color32::from_black_alpha(80));
        p.rect(r, 14.0, RAISED2, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
        p.hline(r.x_range().shrink(12.0), r.min.y + 6.0 + bh, Stroke::new(1.0, LINE));
        for (k, name) in KEY_ACTIONS.iter().enumerate() {
            let cr = Rect::from_min_size(pos2(r.min.x + 6.0 + bw * (k % 5) as f32, r.min.y + 6.0 + bh * (k / 5) as f32), vec2(bw, bh));
            let resp = ui.interact(cr, ui.scope_id().with(("key_action", k)), Sense::click());
            let ok = k != 6 || can_paste;
            let col = if !ok { MUTED.gamma_multiply(0.5) } else if resp.is_pointer_button_down_on() { BRAND_TEXT } else { TEXT2 };
            let g = Rect::from_center_size(pos2(cr.center().x, cr.min.y + 19.0), vec2(20.0, 16.0));
            let p = ui.painter();
            match k {
                0..=4 => ease_glyph(p, g, k, col),
                5 | 6 => ui::icon(p, Rect::from_center_size(g.center(), vec2(18.0, 18.0)), Icon::Copy, col),
                _ => ui::icon(p, Rect::from_center_size(g.center(), vec2(18.0, 18.0)), Icon::Trash, col),
            }
            if k == 6 {
                // paste: the copy icon with a small down arrow
                let q = g.right_bottom() + vec2(-1.0, 1.0);
                p.add(Shape::line(vec![q + vec2(-3.0, -3.0), q, q + vec2(3.0, -3.0)], Stroke::new(1.4, col)));
            }
            p.text(pos2(cr.center().x, cr.min.y + 40.0), Align2::CENTER_CENTER, *name, theme::body(11.0), col);
            if resp.clicked() && ok {
                hit = Some(k);
            }
        }
    });
    // a press outside the card and the lanes drops the pick (taps on the lanes pick again)
    if hit.is_none()
        && ctx.input(|i| i.pointer.any_pressed())
        && let Some(q) = ctx.input(|i| i.pointer.interact_pos())
        && !strip.contains(q)
        && !lanes.contains(q)
    {
        c.st.key_pick = None;
    }
    let Some(k) = hit else { return };
    let here = |key: &km_core::anim::Key| (key.t - kp.t).abs() < 1e-4;
    let fps = c.project.comp().fps;
    let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == kp.layer) else { return };
    match k {
        0..=4 => {
            for p in props_of(l, kp.row.as_deref()) {
                p.keys.iter_mut().filter(|key| here(key)).for_each(|key| EASES[k].apply(key));
            }
            *c.out = super::Out::Toast(format!("{} on the key", KEY_ACTIONS[k]));
        }
        5 => {
            c.st.key_clip = rows_mut(l)
                .into_iter()
                .filter(|(n, _)| kp.row.as_deref().is_none_or(|r| r == n))
                .flat_map(|(n, ps)| ps.into_iter().enumerate().filter_map(move |(i, p)| p.keys.iter().find(|key| here(key)).map(|key| (n.clone(), i, key.clone()))))
                .collect();
            let n = c.st.key_clip.len();
            *c.out = super::Out::Toast(format!("Copied {n} key{} — pick a layer, move the playhead, Paste", if n == 1 { "" } else { "s" }));
        }
        6 => {
            let (t, target) = (c.t, c.st.selected.unwrap_or(kp.layer));
            let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == target) else { return };
            let mut done = 0;
            let mut rows = rows_mut(l);
            for (name, i, key) in &c.st.key_clip {
                if let Some(p) = rows.iter_mut().find(|(n, _)| n == name).and_then(|(_, ps)| ps.get_mut(*i)) {
                    p.keys.retain(|k| (k.t - t).abs() >= 1e-4);
                    p.keys.push(km_core::anim::Key { t, ..key.clone() });
                    p.keys.sort_by(|a, b| a.t.total_cmp(&b.t));
                    done += 1;
                }
            }
            *c.out = super::Out::Toast(if done == 0 { "This layer has none of the copied properties".into() } else { format!("Pasted {done} key{} at {}", if done == 1 { "" } else { "s" }, crate::timecode(t, fps)) });
        }
        _ => {
            for p in props_of(l, kp.row.as_deref()) {
                p.keys.retain(|key| !here(key));
            }
            c.st.key_pick = None;
        }
    }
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
    Keys { layer: uuid::Uuid, row: Option<String>, at: f64, start: f64 },
}

/// Hold a layer: two choices split out of the finger like a drop of water, Move and Open.
#[derive(Clone, Debug)]
pub struct Choice {
    pub layer: uuid::Uuid,
    pub at: Pos2,
    /// the press that opened it is still down (let go on a choice to take it)
    pub finger: bool,
}

/// A layer lifted out of the stack, floating, to be put down somewhere else.
#[derive(Clone, Debug)]
pub struct Lift {
    pub layer: uuid::Uuid,
    pub from: usize,
    /// where it would land (index in the stack once it is out)
    pub to: usize,
    /// its middle on screen, and where the finger holds it (None: waiting to be picked up)
    pub y: f32,
    pub grab: Option<f32>,
}

/// Where Move and Open end up: above the finger (below it near the top), on screen, never
/// under the finger itself (letting go there must not pick one).
fn choice_spots(at: Pos2, screen: Rect) -> [Pos2; 2] {
    let y = if at.y - 62.0 >= screen.min.y + 48.0 { at.y - 62.0 } else { at.y + 62.0 };
    let cx = at.x.clamp(screen.min.x + 124.0, screen.max.x - 124.0);
    [pos2(cx - 62.0, y), pos2(cx + 62.0, y)]
}
const PILL: egui::Vec2 = egui::Vec2::new(112.0, 46.0);

/// What a drag on the work area bar holds: one end, or the whole range (`at` = finger time - start).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WorkGrab {
    Start,
    End,
    Slide { at: f64 },
}

/// A text button for the transport row (In / Out).
fn text_button(ui: &mut Ui, label: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
    let k = crate::motion::press(ui.ctx(), resp.id, resp.is_pointer_button_down_on());
    let pill = Rect::from_center_size(r.center(), vec2(34.0, 24.0) * k);
    ui.painter().rect_stroke(pill, 6.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    ui.painter().text(pill.center(), Align2::CENTER_CENTER, label, theme::medium(11.0), TEXT2);
    resp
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
        // the work area's ends at the playhead (AE's B and N)
        let (wa, wb) = comp.work();
        let mut work = None;
        if text_button(ui, "Out").on_hover_text("Work area ends here").clicked() {
            work = Some((wa, (t + frame).max(wa + frame)));
        }
        if text_button(ui, "In").on_hover_text("Work area starts here").clicked() {
            work = Some((t.min(wb - frame), wb));
        }
        if let Some((a, b)) = work {
            c.project.comp_mut().set_work(a, b);
            *c.out = super::Out::Toast(format!("Work area {} – {}", crate::timecode_long(a, comp.fps), crate::timecode_long(b, comp.fps)));
        }
        // keyframe: on the picked layer's keyframed properties, or its position when none are
        let sel = c.st.selected;
        let on_key = sel.and_then(|id| comp.layers.iter().find(|l| l.id == id)).is_some_and(|l| key_times(l).iter().any(|k| (k - t).abs() < 1e-4));
        if ui::icon_button_sized(ui, if on_key { Icon::Key } else { Icon::KeyOutline }, if sel.is_none() { MUTED.gamma_multiply(0.5) } else if on_key { BRAND_TEXT } else { TEXT2 }, small, 15.0).clicked() {
            match sel.and_then(|id| c.project.comp_mut().layers.iter_mut().find(|l| l.id == id)) {
                Some(l) => {
                    let any = rows_of(l).iter().any(|(_, ps)| ps.iter().any(|p| p.animated()));
                    let props: Vec<&mut Prop> = if any { rows_mut(l).into_iter().flat_map(|(_, ps)| ps).filter(|p| p.animated()).collect() } else { vec![&mut l.transform.x, &mut l.transform.y] };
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
    // the ruler: the work area bar on top (14 pt to hold), seconds and scrubbing under it
    let ruler = Rect::from_min_max(pos2(r.min.x, tr.max.y), pos2(r.max.x, tr.max.y + 34.0));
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
            lp.text(pos2(x + 2.0, ruler.min.y + 22.0), Align2::LEFT_CENTER, format!("{}s", tick), theme::mono(10.0), MUTED);
        }
        tick += step;
    }
    // ---- work area: drag an end to set it, the middle to slide it, double-tap for the whole comp
    let rresp = ui.interact(Rect::from_min_max(pos2(lanes.min.x, ruler.min.y), pos2(lanes.max.x, ruler.max.y)), ui.scope_id().with("ruler"), Sense::click_and_drag());
    let band = ruler.min.y + 16.0;
    let time_at = |x: f32| (t0 + ((x - lanes.min.x) / pps) as f64).clamp(0.0, comp.duration);
    if rresp.drag_started()
        && let Some(o) = ui.ctx().input(|i| i.pointer.press_origin())
        && o.y < band + 4.0
    {
        let (wa, wb) = comp.work();
        let (da, db) = ((o.x - x_of(wa)).abs(), (o.x - x_of(wb)).abs());
        c.st.work_grab = if db <= 22.0 && db <= da {
            Some(WorkGrab::End)
        } else if da <= 22.0 {
            Some(WorkGrab::Start)
        } else if o.x > x_of(wa) && o.x < x_of(wb) {
            Some(WorkGrab::Slide { at: time_at(o.x) - wa })
        } else {
            None
        };
    }
    if rresp.double_clicked() && rresp.interact_pointer_pos().is_some_and(|q| q.y < band + 4.0) {
        c.project.comp_mut().set_work(0.0, comp.duration);
        c.st.work_grab = None;
    }
    let mut work_label = None;
    match c.st.work_grab {
        Some(g) if rresp.dragged() => {
            if let Some(q) = rresp.interact_pointer_pos() {
                let (wa, wb) = comp.work();
                // frames, and the playhead when close
                let snap = |v: f64| if (x_of(v) - x_of(t)).abs() < 10.0 { t } else { comp.snap(v) };
                let (a, b) = match g {
                    WorkGrab::Start => (snap(time_at(q.x)).min(wb - frame), wb),
                    WorkGrab::End => (wa, snap(time_at(q.x)).max(wa + frame)),
                    WorkGrab::Slide { at } => {
                        let len = wb - wa;
                        let a = comp.snap((time_at(q.x) - at).clamp(0.0, comp.duration - len));
                        (a, a + len)
                    }
                };
                c.project.comp_mut().set_work(a, b);
                work_label = Some((g, a, b));
            }
        }
        Some(_) => c.st.work_grab = None,
        None => {
            // scrub on the ruler
            if (rresp.dragged() || rresp.clicked())
                && let Some(pos) = rresp.interact_pointer_pos()
            {
                *c.time = time_at(pos.x).min(comp.duration - frame);
                *c.playing = false;
            }
        }
    }
    let (wa, wb) = c.project.comp().work();
    let green = Color32::from_rgb(0x4F, 0xA3, 0x6A);
    let bar = |a: f64, b: f64| Rect::from_min_max(pos2(x_of(a), ruler.min.y + 5.0), pos2(x_of(b), ruler.min.y + 11.0));
    lp.rect_filled(bar(0.0, comp.duration), 3.0, ui::OFF);
    lp.rect_filled(bar(wa, wb), 3.0, green);
    // the ends: brackets to hold
    for (x, left) in [(x_of(wa), true), (x_of(wb), false)] {
        let held = matches!((c.st.work_grab, left), (Some(WorkGrab::Start), true) | (Some(WorkGrab::End), false));
        let h = Rect::from_center_size(pos2(x, ruler.min.y + 8.0), vec2(if held { 10.0 } else { 8.0 }, if held { 18.0 } else { 14.0 }));
        lp.rect_filled(h, 3.0, if held { Color32::WHITE } else { green });
        lp.vline(h.center().x + if left { 1.5 } else { -1.5 }, h.min.y + 4.0..=h.max.y - 4.0, Stroke::new(1.0, Color32::from_black_alpha(120)));
    }
    if let Some((g, a, b)) = work_label {
        let (x, v) = match g {
            WorkGrab::Start => (x_of(a), a),
            WorkGrab::End => (x_of(b), b),
            WorkGrab::Slide { .. } => ((x_of(a) + x_of(b)) / 2.0, b - a),
        };
        let txt = crate::timecode_long(v, comp.fps);
        let fp = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("work_tip")));
        let g2 = fp.layout_no_wrap(txt, theme::mono(12.0), Color32::WHITE);
        let tip = Rect::from_center_size(pos2(x.clamp(lanes.min.x + 50.0, lanes.max.x - 50.0), ruler.min.y - 14.0), g2.size() + vec2(14.0, 8.0));
        fp.rect_filled(tip, 6.0, theme::RAISED2);
        fp.galley(tip.center() - g2.size() / 2.0, g2, Color32::WHITE);
    }

    // ---- rows: layers, and their keyframed properties when U is on
    enum RowKind<'a> {
        Layer(&'a Layer, usize),
        Prop(&'a Layer, String, Vec<f64>),
        /// an effect on the layer (its index) and the times of its keyframes
        Fx(&'a Layer, usize, Vec<f64>),
    }
    let mut rows: Vec<(RowKind, f32)> = Vec::new();
    for (i, l) in comp.layers.iter().enumerate() {
        rows.push((RowKind::Layer(l, i + 1), ROW));
        if c.st.expanded.contains(&l.id) {
            for (name, keys) in animated(l) {
                rows.push((RowKind::Prop(l, name, keys), SUB));
            }
            for (k, e) in l.effects.iter().enumerate() {
                let mut keys: Vec<f64> = e.params.iter().flat_map(|p| p.keys.iter().map(|k| k.t)).collect();
                keys.sort_by(f64::total_cmp);
                keys.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
                rows.push((RowKind::Fx(l, k, keys), SUB));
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
            // effect keys move in Properties for now
            RowKind::Fx(..) => Vec::new(),
        };
        keys.into_iter().filter(|kt| (x_of(*kt) - x).abs() < 14.0).min_by(|a, b| (x_of(*a) - x).abs().total_cmp(&(x_of(*b) - x).abs()))
    };
    let row_layer = |k: usize| match &rows[k].0 {
        RowKind::Layer(l, _) | RowKind::Prop(l, _, _) | RowKind::Fx(l, _, _) => l.id,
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
    if c.st.grab.is_none() && drag.is_pointer_button_down_on() && !moved_far {
        // a still finger sends no events: keep redrawing so the hold is noticed on time
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
    }
    let busy = c.st.choice.is_some() || c.st.lift.is_some();
    if c.st.grab.is_none()
        && !busy
        && drag.is_pointer_button_down_on()
        && !moved_far
        && held > 0.45
        && let Some(k) = origin.and_then(|o| row_at(o.y))
        && let RowKind::Layer(l, _) = &rows[k].0
    {
        c.st.choice = Some(Choice { layer: l.id, at: origin.unwrap_or(rows_area.center()), finger: true });
        c.st.selected = Some(l.id);
        crate::motion::kick(ui.ctx(), egui::Id::unique("tl_choice"), 0.0, 0.0);
    }
    // each layer row's middle as laid out now (for where a lifted layer lands)
    let mut mids: Vec<f32> = vec![0.0; comp.layers.len()];
    {
        let mut top = rows_area.min.y - c.st.row_off;
        for (kind, h) in &rows {
            if let RowKind::Layer(_, n) = kind {
                mids[n - 1] = top + h / 2.0;
            }
            top += h;
        }
    }
    let (ptr, down, pressed, released) = ui.ctx().input(|i| (i.pointer.interact_pos().or(i.pointer.latest_pos()), i.pointer.any_down(), i.pointer.any_pressed(), i.pointer.any_released()));
    let ctx = ui.ctx().clone();
    // the choice: let go (or tap) on Move or Open
    if let Some(ch) = c.st.choice.clone() {
        let spots = choice_spots(ch.at, ctx.content_rect());
        let hit = |q: Pos2| spots.iter().position(|s| Rect::from_center_size(*s, PILL).expand(6.0).contains(q));
        let pick = if released { ptr.and_then(hit) } else { None };
        match pick {
            Some(0) => {
                if let Some(from) = comp.layers.iter().position(|l| l.id == ch.layer) {
                    c.st.expanded.retain(|e| *e != ch.layer);
                    c.st.lift = Some(Lift { layer: ch.layer, from, to: from, y: mids[from] - 6.0, grab: None });
                    crate::motion::kick(&ctx, egui::Id::unique("tl_lift"), 0.0, 0.0);
                }
                c.st.choice = None;
            }
            Some(_) => {
                super::menu::open(&ctx, c, ch.layer, spots[1]);
                c.st.choice = None;
            }
            None if released && ch.finger => {
                if let Some(chm) = &mut c.st.choice {
                    chm.finger = false;
                }
            }
            None if pressed && !ch.finger && ptr.and_then(hit).is_none() => c.st.choice = None,
            None => {}
        }
        ctx.request_repaint();
    }
    // the lifted layer: pick it up, carry it, put it down (it lands with a little bounce)
    if let Some(mut lf) = c.st.lift.clone() {
        let float = Rect::from_center_size(pos2(r.center().x, lf.y), vec2(r.width(), ROW));
        match lf.grab {
            None if pressed => match ptr {
                Some(q) if float.expand(10.0).contains(q) => lf.grab = Some(q.y - lf.y),
                _ => {
                    // put back where it was
                    crate::motion::kick(&ctx, egui::Id::unique(("row_land", lf.layer)), lf.y - mids[lf.from], 0.0);
                    c.st.lift = None;
                }
            },
            Some(g) if down => {
                if let Some(q) = ptr {
                    lf.y = q.y - g;
                    lf.to = (0..comp.layers.len()).filter(|j| *j != lf.from && mids[*j] < lf.y).count();
                    if q.y < rows_area.min.y + 24.0 {
                        c.st.row_off = (c.st.row_off - 6.0).max(0.0);
                    } else if q.y > rows_area.max.y - 24.0 {
                        c.st.row_off = (c.st.row_off + 6.0).min(max_off);
                    }
                }
            }
            Some(_) => {
                let cp = c.project.comp_mut();
                let slot = mids[lf.to];
                if lf.from < cp.layers.len() {
                    let l = cp.layers.remove(lf.from);
                    cp.layers.insert(lf.to.min(cp.layers.len()), l);
                }
                // the rows are in their new order now: the shifts stop at once, the lifted one lands
                for l in &comp.layers {
                    crate::motion::kick(&ctx, egui::Id::unique(("row_shift", l.id)), 0.0, 0.0);
                }
                crate::motion::kick(&ctx, egui::Id::unique(("row_land", lf.layer)), lf.y - slot, 0.0);
                c.st.lift = None;
            }
            None => {}
        }
        if let Some(cur) = &mut c.st.lift {
            *cur = lf;
        }
        ctx.request_repaint();
    }
    // rows make room for the lifted one (springs), and one that just landed settles
    let lifted = c.st.lift.as_ref().map(|l| l.layer);
    let mut shifts: std::collections::HashMap<uuid::Uuid, f32> = std::collections::HashMap::new();
    for (j, l) in comp.layers.iter().enumerate() {
        let want = match &c.st.lift {
            Some(lf) if lf.layer != l.id => {
                if lf.from < lf.to && j > lf.from && j <= lf.to {
                    -ROW
                } else if lf.to < lf.from && j >= lf.to && j < lf.from {
                    ROW
                } else {
                    0.0
                }
            }
            _ => 0.0,
        };
        let v = crate::motion::spring(&ctx, egui::Id::unique(("row_shift", l.id)), want, crate::motion::SNAPPY) + crate::motion::spring(&ctx, egui::Id::unique(("row_land", l.id)), 0.0, crate::motion::POP);
        if v.abs() > 0.05 {
            shifts.insert(l.id, v);
        }
    }
    if drag.drag_started() {
        c.st.drag_axis = None;
        // a drag that starts on a keyframe moves it
        if c.st.grab.is_none()
            && !busy
            && let Some(o) = origin.filter(|o| o.x >= lanes.min.x)
            && let Some(k) = row_at(o.y)
            && let Some(kt) = key_near(k, o.x)
        {
            let row = match &rows[k].0 {
                RowKind::Prop(_, name, _) => Some(name.clone()),
                RowKind::Layer(..) | RowKind::Fx(..) => None,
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
                && move_keys(l, row.as_deref(), at, want)
            {
                if let Some(kp) = c.st.key_pick.as_mut().filter(|kp| kp.layer == layer && kp.row == row && (kp.t - at).abs() < 1e-4) {
                    kp.t = want;
                }
                c.st.grab = Some(Grab::Keys { layer, row, at: want, start });
            }
            *c.playing = false;
        }
        Some(Grab::Keys { .. }) => c.st.grab = None,
        None => {
            if drag.dragged() && !pinching && !busy {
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
    let mut open_fx: Option<String> = None;
    let mut toggle: Option<(uuid::Uuid, bool)> = None;
    let mut twirl_hit: Option<uuid::Uuid> = None;
    let tap = drag.clicked().then(|| drag.interact_pointer_pos()).flatten().filter(|_| !busy);
    // tap a keyframe: pick it (its eases and copy / paste show over it); a tap off the keys drops it
    if let Some(q) = tap.filter(|q| q.x >= lanes.min.x && rows_area.contains(*q)) {
        c.st.key_pick = row_at(q.y).and_then(|k| {
            let row = match &rows[k].0 {
                RowKind::Prop(_, n, _) => Some(n.clone()),
                _ => None,
            };
            key_near(k, q.x).map(|t| KeyPick { layer: row_layer(k), row, t })
        });
        if let Some(kp) = &c.st.key_pick {
            *c.time = kp.t;
            *c.playing = false;
        }
    }
    let mut pick_at = None;
    for (kind, h) in &rows {
        let lid = match kind {
            RowKind::Layer(l, _) | RowKind::Prop(l, _, _) | RowKind::Fx(l, _, _) => l.id,
        };
        let row = Rect::from_min_size(pos2(r.min.x, y + shifts.get(&lid).copied().unwrap_or(0.0)), vec2(r.width(), *h));
        y += h;
        if lifted == Some(lid) {
            continue;
        }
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
                // twirl: open / close the keyframed properties (only when there are some)
                let twirl = Rect::from_min_size(row.min, vec2(18.0, row.height()));
                let open = c.st.expanded.contains(&l.id);
                if !key_times(l).is_empty() || !l.effects.is_empty() {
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
                    let q = pos2(x_of(kt), bar.center().y);
                    if c.st.key_pick.as_ref().is_some_and(|kp| kp.layer == l.id && kp.row.is_none() && (kp.t - kt).abs() < 1e-4) {
                        bp.circle_filled(q, 10.0, BRAND.gamma_multiply(0.4));
                        pick_at = Some(q);
                    }
                    diamond(&bp, q, 4.5, if (kt - t).abs() < 0.5 * frame { BRAND_TEXT } else { TEXT });
                }
                if tap.is_some_and(|q| q.x >= lanes.min.x && row.contains(q)) || tap.is_some_and(|q| q.x < lanes.min.x && row.contains(q) && toggle.is_none()) {
                    tapped_row = Some(Some(l.id));
                }
            }
            RowKind::Prop(l, name, keys) => {
                // shape rows have long names ("Star › Outer radius"): cut to the names column
                ui::text_fit(&rp, pos2(row.min.x + 56.0, row.center().y), name, theme::body(11.0), TEXT2, lanes.min.x - row.min.x - 60.0);
                for kt in keys {
                    let q = pos2(x_of(*kt), row.center().y);
                    if c.st.key_pick.as_ref().is_some_and(|kp| kp.layer == l.id && kp.row.as_deref() == Some(name.as_str()) && (kp.t - kt).abs() < 1e-4) {
                        bp.circle_filled(q, 10.0, BRAND.gamma_multiply(0.4));
                        pick_at = Some(q);
                    }
                    diamond(&bp, q, 4.0, if (kt - t).abs() < 0.5 * frame { BRAND_TEXT } else { TEXT2 });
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
            RowKind::Fx(l, k, keys) => {
                let e = &l.effects[*k];
                let col = if e.enabled { TEXT2 } else { MUTED };
                let badge = Rect::from_center_size(pos2(row.min.x + 66.0, row.center().y), vec2(20.0, 14.0));
                rp.rect_stroke(badge, 3.0, Stroke::new(1.0, theme::LINE), egui::StrokeKind::Inside);
                rp.text(badge.center(), Align2::CENTER_CENTER, "fx", theme::mono(9.0), col);
                ui::text_fit(&rp, pos2(row.min.x + 82.0, row.center().y), e.kind.name(), theme::body(11.0), col, lanes.min.x - row.min.x - 88.0);
                for kt in keys {
                    diamond(&bp, pos2(x_of(*kt), row.center().y), 4.0, if (kt - t).abs() < 0.5 * frame { BRAND_TEXT } else { TEXT2 });
                }
                // tap an effect row: its controls in Properties
                if tap.is_some_and(|q| row.contains(q)) {
                    tapped_row = Some(Some(l.id));
                    open_fx = Some(format!("fx.{}", e.id));
                }
            }
        }
    }
    if let Some(key) = open_fx {
        if !c.st.is_open(&key) {
            c.st.flip(&key);
        }
        super::open_panel(c.st, super::Panel::Properties);
    }
    // the lifted layer floats over the rows; the choice bubbles over everything
    let top_p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("tl_float")));
    if let Some(lf) = &c.st.lift
        && let Some(l) = comp.layers.iter().find(|l| l.id == lf.layer)
    {
        let k = crate::motion::spring(&ctx, egui::Id::unique("tl_lift"), 1.0, crate::motion::POP);
        let now = ctx.input(|i| i.time) as f32;
        // waiting to be picked up: it hovers a little
        let bob = if lf.grab.is_none() { (now * 3.2).sin() * 2.0 } else { 0.0 };
        let row = Rect::from_center_size(pos2(r.center().x, lf.y + bob), vec2(r.width() - 8.0, ROW) * (1.0 + 0.04 * k));
        let fp = top_p.with_clip_rect(rows_area.expand2(vec2(0.0, ROW)));
        fp.rect_filled(row.translate(vec2(0.0, 6.0 + 4.0 * k)).expand(3.0), 10.0, Color32::from_black_alpha((90.0 * k) as u8));
        fp.rect(row, 8.0, theme::RAISED2, Stroke::new(1.5, BRAND), egui::StrokeKind::Inside);
        fp.rect_filled(Rect::from_center_size(pos2(row.min.x + 18.0, row.center().y), vec2(8.0, 8.0)), 2.0, label_color(l));
        ui::text_fit(&fp, pos2(row.min.x + 32.0, row.center().y), &l.name, theme::medium(13.0), TEXT, lanes.min.x - row.min.x - 36.0);
        let bar = Rect::from_min_max(pos2(x_of(l.start).max(lanes.min.x), row.min.y + 8.0), pos2(x_of(l.end).min(lanes.max.x), row.max.y - 8.0));
        if lf.grab.is_none() {
            // waiting: the bar steps back for the hint
            fp.rect_filled(bar, 4.0, label_color(l).gamma_multiply(0.45));
            fp.text(pos2(bar.max.x - 8.0, row.center().y), Align2::RIGHT_CENTER, "Drag to its new place", theme::medium(11.0), TEXT);
        } else {
            fp.rect_filled(bar, 4.0, label_color(l));
        }
    }
    if let Some(ch) = &c.st.choice {
        let k = crate::motion::spring(&ctx, egui::Id::unique("tl_choice"), 1.0, crate::motion::POP).max(0.0);
        let spots = choice_spots(ch.at, ctx.content_rect());
        let hover = ptr.filter(|_| down).and_then(|q| spots.iter().position(|s| Rect::from_center_size(*s, PILL).expand(6.0).contains(q)));
        top_p.rect_filled(r, 0.0, Color32::from_black_alpha((70.0 * k.min(1.0)) as u8));
        // one drop at the finger that splits in two: two balls pull apart, the neck between them
        // thins and breaks, then each opens into a labelled pill
        let at = ch.at;
        let centers = spots.map(|s| at + (s - at) * k);
        let rad = 22.0;
        let pinch = (k * 1.5).min(1.0);
        if pinch < 1.0 {
            for i in 0..=14 {
                let u = i as f32 / 14.0;
                let q = centers[0] + (centers[1] - centers[0]) * u;
                let rr = rad * (1.0 - pinch * (u * std::f32::consts::PI).sin());
                if rr > 1.0 {
                    top_p.circle_filled(q, rr, BRAND);
                }
            }
            // the stem back to the finger while it is still one drop
            let stem = 1.0 - (k * 2.2).min(1.0);
            if stem > 0.0 {
                let mid = centers[0] + (centers[1] - centers[0]) * 0.5;
                for i in 0..=8 {
                    let u = i as f32 / 8.0;
                    top_p.circle_filled(at + (mid - at) * u, rad * stem * (1.0 - 0.5 * u), BRAND);
                }
            }
        }
        let open = ((k - 0.45) / 0.55).clamp(0.0, 1.0);
        for (n, (cpos, label)) in centers.iter().zip(["Move", "Open"]).enumerate() {
            let grow = if hover == Some(n) { 1.08 } else { 1.0 };
            let size = vec2(2.0 * rad + (PILL.x - 2.0 * rad) * open, 2.0 * rad + (PILL.y - 2.0 * rad) * open) * grow;
            let pill = Rect::from_center_size(*cpos, size);
            top_p.rect_filled(pill.translate(vec2(0.0, 5.0)), size.y / 2.0, Color32::from_black_alpha((60.0 * open) as u8));
            top_p.rect_filled(pill, size.y / 2.0, if hover == Some(n) { theme::BRAND_LINE } else { BRAND });
            if open > 0.05 {
                let col = Color32::WHITE.gamma_multiply(open);
                let ic = if n == 0 { Icon::Grip } else { Icon::ChevronRight };
                ui::icon(&top_p, Rect::from_center_size(pos2(pill.min.x + 22.0, pill.center().y), vec2(16.0, 16.0)), ic, col);
                top_p.text(pos2(pill.min.x + 38.0, pill.center().y), Align2::LEFT_CENTER, label, theme::medium(15.0), col);
            }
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
    if let Some(q) = pick_at.filter(|q| rows_area.contains(*q) && lanes.contains(*q)) {
        key_strip(ui, q, lanes, c);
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
    // outside the work area and past the comp's end the lanes go dim (over the bars)
    let dp = p.with_clip_rect(Rect::from_min_max(pos2(lanes.min.x, ruler.max.y), lanes.max).intersect(r));
    let (wa, wb) = c.project.comp().work();
    let dim = Color32::from_black_alpha(90);
    dp.rect_filled(Rect::from_min_max(pos2(lanes.min.x, ruler.max.y), pos2(x_of(wa), lanes.max.y)), 0.0, dim);
    dp.rect_filled(Rect::from_min_max(pos2(x_of(wb), ruler.max.y), lanes.max), 0.0, dim);
    dp.rect_filled(Rect::from_min_max(pos2(x_of(comp.duration), ruler.max.y), lanes.max), 0.0, Color32::from_black_alpha(80));
    // playhead
    let hx = x_of(t);
    if hx >= lanes.min.x - 1.0 && hx <= lanes.max.x {
        let top = ruler.min.y + 16.0;
        p.vline(hx, top..=r.max.y, Stroke::new(1.5, BRAND));
        p.add(Shape::convex_polygon(vec![pos2(hx - 6.0, top), pos2(hx + 6.0, top), pos2(hx + 6.0, top + 8.0), pos2(hx, top + 14.0), pos2(hx - 6.0, top + 8.0)], BRAND, Stroke::NONE));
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
