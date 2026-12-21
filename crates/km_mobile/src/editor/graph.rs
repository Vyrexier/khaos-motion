//! Graph editor (value graph, like the desktop's): the picked layer's keyframed property as a
//! curve over time. Drag a key to move it in time and value; tap a key for its bezier handles
//! (drag them to shape the curve) and ease presets. Two fingers zoom (sideways = time, up-down =
//! values) and move; one finger on empty space moves; double-tap fits. Chips choose the property.
use super::Ctx;
use crate::ui;
use egui::{Align2, Color32, Rect, RichText, Sense, Shape, Stroke, Ui, pos2, vec2};
use km_core::anim::{Ease, Prop};
use km_core::project::Layer;
use km_engine::theme::{self, BRAND, BRAND_TEXT, MUTED, TEXT, TEXT2};
use crate::ui::LINE;

/// Flatten a layer's keyframable properties into individual scalar curves: (label, prop).
fn graph_props(l: &Layer) -> Vec<(String, &Prop)> {
    const AXES: [&str; 2] = ["X", "Y"];
    let mut out = Vec::new();
    for (name, ps) in super::layer_rows(l) {
        if ps.len() == 1 {
            out.push((name, ps[0]));
        } else {
            for (i, p) in ps.into_iter().enumerate() {
                let suffix = AXES.get(i).copied().unwrap_or("2");
                out.push((format!("{name} {suffix}"), p));
            }
        }
    }
    out
}

fn graph_prop_mut(l: &mut Layer, idx: usize) -> Option<&mut Prop> {
    let mut cur = 0usize;
    for (_, ps) in super::layer_rows_mut(l) {
        for p in ps {
            if cur == idx {
                return Some(p);
            }
            cur += 1;
        }
    }
    None
}

pub fn show(ui: &mut Ui, r: Rect, c: &mut Ctx) {
    ui.painter().rect_filled(r, 0.0, crate::ui::BG);
    let Some(id) = c.st.selected else {
        hint(ui, r, "Pick a layer to see its curves");
        return;
    };
    let comp = c.project.comp().clone();
    let Some(layer) = comp.layers.iter().find(|l| l.id == id) else { return };
    let all = graph_props(layer);
    let animated: Vec<(usize, String)> = all.iter().enumerate().filter(|(_, (_, p))| p.animated()).map(|(k, (n, _))| (k, n.clone())).collect();
    if animated.is_empty() {
        hint(ui, r, "This layer has no keyframes yet: add one with the diamond in Properties or the timeline");
        return;
    }
    if !animated.iter().any(|(k, _)| *k == c.st.graph_prop) {
        c.st.graph_prop = animated[0].0;
    }
    // property chips (scrollable when many animated properties exist)
    let chips = Rect::from_min_size(r.min, vec2(r.width(), 44.0));
    let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(chips.shrink2(vec2(10.0, 6.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    egui::ScrollArea::horizontal().id_salt("graph_props").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(&mut cu, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (k, name) in &animated {
                if ui::chip(ui, name, c.st.graph_prop == *k).clicked() {
                    c.st.graph_prop = *k;
                    c.st.graph_key = None;
                    c.st.graph_view = None;
                }
            }
        });
    });
    // ease presets for the picked key
    let eases = Rect::from_min_max(pos2(r.min.x, r.max.y - 44.0), r.max);
    let area = Rect::from_min_max(pos2(r.min.x + 44.0, chips.max.y + 8.0), pos2(r.max.x - 12.0, eases.min.y - 14.0));
    if area.height() < 40.0 {
        return;
    }
    let pk = c.st.graph_prop;
    let pr = all[pk].1.clone();
    let ctx = ui.ctx().clone();
    // the curve's own range (fit), unless zoomed / moved: (t0, t1, lo, hi)
    let fit = {
        let (t0, t1) = (0.0, comp.duration.max(0.1));
        let (mut lo, mut hi) = (0..=160).map(|i| pr.value_at(t0 + (t1 - t0) * i as f64 / 160.0)).fold((f64::MAX, f64::MIN), |a, v| (a.0.min(v), a.1.max(v)));
        for k in &pr.keys {
            lo = lo.min(k.v);
            hi = hi.max(k.v);
        }
        if (hi - lo).abs() < 1e-6 {
            lo -= 1.0;
            hi += 1.0;
        }
        let pad = (hi - lo) * 0.12;
        (t0, t1, lo - pad, hi + pad)
    };
    let (t0, t1, lo, hi) = c.st.graph_view.unwrap_or(fit);
    let to_screen = |tt: f64, v: f64| pos2(area.min.x + ((tt - t0) / (t1 - t0)) as f32 * area.width(), area.max.y - ((v - lo) / (hi - lo)) as f32 * area.height());
    let to_tv = |q: egui::Pos2| (t0 + ((q.x - area.min.x) / area.width()) as f64 * (t1 - t0), lo + ((area.max.y - q.y) / area.height()) as f64 * (hi - lo));
    let p = ui.painter().with_clip_rect(r);
    let pa = ui.painter().with_clip_rect(area.expand(8.0));
    // grid: value lines with labels, seconds along the bottom
    for i in 0..=4 {
        let v = lo + (hi - lo) * i as f64 / 4.0;
        let y = to_screen(t0, v).y;
        pa.hline(area.x_range(), y, Stroke::new(1.0, Color32::from_white_alpha(10)));
        p.text(pos2(r.min.x + 6.0, y), Align2::LEFT_CENTER, if (hi - lo) < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") }, theme::mono(9.0), MUTED);
    }
    let span = t1 - t0;
    let step = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0].into_iter().find(|s| span / s <= 8.0).unwrap_or(60.0);
    let mut s = (t0 / step).ceil() * step;
    while s <= t1 + 1e-9 {
        let x = to_screen(s, lo).x;
        pa.vline(x, area.y_range(), Stroke::new(1.0, Color32::from_white_alpha(6)));
        p.text(pos2(x, area.max.y + 7.0), Align2::CENTER_CENTER, format!("{}s", (s * 100.0).round() / 100.0), theme::mono(9.0), MUTED);
        s += step;
    }
    let samples: Vec<egui::Pos2> = (0..=240).map(|i| {
        let tt = t0 + span * i as f64 / 240.0;
        to_screen(tt, pr.value_at(tt))
    }).collect();
    pa.add(Shape::line(samples, Stroke::new(2.0, BRAND_TEXT)));
    // the playhead, with a knob on top to grab (its line and the seconds row drag it too)
    let head_x = to_screen(c.t, lo).x;
    let grabbed = matches!(c.st.graph_grab, Some(GraphGrab::Head));
    pa.vline(head_x, area.y_range(), Stroke::new(if grabbed { 2.0 } else { 1.5 }, BRAND));
    if area.x_range().contains(head_x) {
        let kn = Rect::from_center_size(pos2(head_x, area.min.y + 2.0), vec2(14.0, 14.0) * if grabbed { 1.25 } else { 1.0 });
        pa.rect_filled(kn, 4.0, BRAND);
        pa.vline(head_x, kn.shrink(4.0).y_range(), Stroke::new(1.2, Color32::WHITE));
    }

    // the picked key's handles (bezier, like the desktop): its in-handle on the curve that
    // arrives, its out-handle on the curve that leaves; each in that curve's own 0..1 box
    let picked = c.st.graph_key.filter(|i| *i < pr.keys.len());
    let mut handles: Vec<(bool, usize, egui::Pos2)> = Vec::new(); // (out?, segment start key, spot)
    if let Some(i) = picked {
        if i > 0 && !pr.keys[i - 1].hold {
            let (a, b) = (&pr.keys[i - 1], &pr.keys[i]);
            handles.push((false, i - 1, to_screen(a.t + b.i.x * (b.t - a.t), a.v + b.i.y * (b.v - a.v))));
        }
        if i + 1 < pr.keys.len() && !pr.keys[i].hold {
            let (a, b) = (&pr.keys[i], &pr.keys[i + 1]);
            handles.push((true, i, to_screen(a.t + a.o.x * (b.t - a.t), a.v + a.o.y * (b.v - a.v))));
        }
    }

    // reaches down over the seconds row (a place to scrub)
    let resp = ui.interact(Rect::from_min_max(area.min - vec2(10.0, 10.0), pos2(area.max.x + 10.0, area.max.y + 14.0)), ui.scope_id().with("graph"), Sense::click_and_drag());
    let on_head = |q: egui::Pos2| (q.x - head_x).abs() < 18.0 || q.y > area.max.y;
    let frame = 1.0 / comp.fps;
    let near_key = |q: egui::Pos2| pr.keys.iter().enumerate().map(|(i, k)| (i, (to_screen(k.t, k.v) - q).length())).filter(|(_, d)| *d < 22.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i);
    let near_handle = |q: egui::Pos2| handles.iter().enumerate().map(|(j, h)| (j, (h.2 - q).length())).filter(|(_, d)| *d < 22.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(j, _)| j);
    let pinch = ctx.input(|i| i.multi_touch()).filter(|m| area.contains(m.center_pos));
    if resp.drag_started()
        && let Some(q) = resp.interact_pointer_pos()
    {
        c.st.graph_grab = match (near_handle(q), near_key(q)) {
            (Some(j), _) => Some(GraphGrab::Handle(j)),
            (None, Some(i)) => {
                c.st.graph_key = Some(i);
                *c.time = pr.keys[i].t;
                *c.playing = false;
                Some(GraphGrab::Key(i))
            }
            _ if on_head(q) => Some(GraphGrab::Head),
            _ => Some(GraphGrab::Pan),
        };
    }
    if resp.clicked()
        && let Some(q) = resp.interact_pointer_pos()
    {
        c.st.graph_key = near_key(q);
        if let Some(i) = c.st.graph_key {
            *c.time = pr.keys[i].t;
            *c.playing = false;
        } else if q.y > area.max.y {
            // a tap on the seconds row puts the playhead there
            *c.time = comp.snap(to_tv(q).0).clamp(0.0, (comp.duration - frame).max(0.0));
            *c.playing = false;
        }
    }
    if resp.double_clicked() {
        c.st.graph_view = None;
    }
    if let Some(m) = pinch {
        // two fingers: sideways zooms time, up-down zooms values, moving pans
        let (ct, cv) = to_tv(m.center_pos);
        let (zx, zy) = (m.zoom_delta_2d.x.max(0.01) as f64, m.zoom_delta_2d.y.max(0.01) as f64);
        let (dt_, dv_) = (-(m.translation_delta.x / area.width()) as f64 * span, (m.translation_delta.y / area.height()) as f64 * (hi - lo));
        c.st.graph_view = Some((ct + (t0 - ct) / zx + dt_, ct + (t1 - ct) / zx + dt_, cv + (lo - cv) / zy + dv_, cv + (hi - cv) / zy + dv_));
        c.st.graph_grab = None;
    } else if resp.dragged()
        && let Some(q) = resp.interact_pointer_pos()
    {
        match c.st.graph_grab {
            Some(GraphGrab::Head) => {
                *c.time = comp.snap(to_tv(q).0).clamp(0.0, (comp.duration - frame).max(0.0));
                *c.playing = false;
                c.st.scrubbing = true;
            }
            Some(GraphGrab::Pan) => {
                let d = resp.drag_delta();
                let (dt_, dv_) = (-(d.x / area.width()) as f64 * span, (d.y / area.height()) as f64 * (hi - lo));
                c.st.graph_view = Some((t0 + dt_, t1 + dt_, lo + dv_, hi + dv_));
            }
            Some(GraphGrab::Key(i)) => {
                if let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id && !l.locked)
                    && let Some(pr) = graph_prop_mut(l, pk)
                    && i < pr.keys.len()
                {
                    let (tt, v) = to_tv(q);
                    let keys = &mut pr.keys;
                    // a key can't pass its neighbours; time snaps to frames
                    let before = if i > 0 { keys[i - 1].t + 1.0 / comp.fps } else { 0.0 };
                    let after = if i + 1 < keys.len() { keys[i + 1].t - 1.0 / comp.fps } else { comp.duration };
                    keys[i].t = comp.snap(tt).clamp(before, after.max(before));
                    keys[i].v = v;
                    *c.time = keys[i].t;
                }
            }
            Some(GraphGrab::Handle(j)) => {
                if let Some(&(out, a_i, _)) = handles.get(j)
                    && let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id && !l.locked)
                    && let Some(pr) = graph_prop_mut(l, pk)
                    && a_i + 1 < pr.keys.len()
                {
                    let (tt, v) = to_tv(q);
                    let (at, av, bt, bv) = (pr.keys[a_i].t, pr.keys[a_i].v, pr.keys[a_i + 1].t, pr.keys[a_i + 1].v);
                    let hx = ((tt - at) / (bt - at).max(1e-9)).clamp(0.0, 1.0);
                    let dv = bv - av;
                    let h = if out { &mut pr.keys[a_i].o } else { &mut pr.keys[a_i + 1].i };
                    h.x = hx;
                    // a flat curve has no value range to shape: only its timing moves
                    if dv.abs() > 1e-9 {
                        h.y = ((v - av) / dv).clamp(-4.0, 5.0);
                    }
                    pr.keys[a_i].hold = false;
                }
            }
            None => {}
        }
    }
    if resp.drag_stopped() {
        // the finger's last spot (its last move can fall between frames)
        if matches!(c.st.graph_grab, Some(GraphGrab::Head))
            && let Some(q) = ctx.input(|i| i.pointer.latest_pos())
        {
            *c.time = comp.snap(to_tv(q).0).clamp(0.0, (comp.duration - frame).max(0.0));
        }
        c.st.graph_grab = None;
    }
    // draw the handles, then the keys over them
    for (out, _, spot) in &handles {
        let i = picked.unwrap_or(0);
        let k = &pr.keys[i];
        let base = to_screen(k.t, k.v);
        pa.line_segment([base, *spot], Stroke::new(1.2, Color32::from_rgb(0xC8, 0xC8, 0xCC)));
        let held = matches!(c.st.graph_grab, Some(GraphGrab::Handle(_)));
        pa.circle(*spot, if held { 7.0 } else { 5.5 }, crate::ui::DEEP, Stroke::new(1.5, if *out { TEXT } else { TEXT2 }));
    }
    for (i, k) in pr.keys.iter().enumerate() {
        let at = to_screen(k.t, k.v);
        let on = picked == Some(i);
        let rr = if on { 7.0 } else { 5.0 };
        pa.add(Shape::convex_polygon(vec![at + vec2(0.0, -rr), at + vec2(rr, 0.0), at + vec2(0.0, rr), at + vec2(-rr, 0.0)], if on { BRAND_TEXT } else { TEXT }, Stroke::new(1.0, crate::ui::DEEP)));
    }
    if let Some(i) = picked {
        let k = &pr.keys[i];
        pa.text(to_screen(k.t, k.v) + vec2(0.0, -18.0), Align2::CENTER_CENTER, format!("{:.1} @ {}", k.v, crate::timecode(k.t, comp.fps)), theme::mono(10.0), TEXT2);
    }
    if c.st.graph_view.is_some() {
        p.text(pos2(area.max.x - 4.0, area.min.y + 8.0), Align2::RIGHT_CENTER, "Double-tap: fit", theme::body(10.0), MUTED);
    }

    ui.painter().hline(eases.x_range(), eases.min.y, Stroke::new(1.0, LINE));
    let mut eu = ui.new_child(egui::UiBuilder::new().max_rect(eases.shrink2(vec2(10.0, 6.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    eu.spacing_mut().item_spacing.x = 6.0;
    if picked.is_none() {
        eu.label(RichText::new("Tap a key to shape it: drag its handles, or pick an ease").font(theme::body(12.0)).color(MUTED));
        return;
    }
    egui::ScrollArea::horizontal().id_salt("eases").show(&mut eu, |eu| {
        eu.horizontal(|eu| {
            for (name, e) in [("Linear", Ease::Linear), ("Easy", Ease::Easy), ("Ease in", Ease::EaseIn), ("Ease out", Ease::EaseOut), ("Hold", Ease::Hold)] {
                if ui::chip(eu, name, false).clicked()
                    && let Some(i) = picked
                    && let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id && !l.locked)
                    && let Some(k) = graph_prop_mut(l, pk).and_then(|p| p.keys.get_mut(i))
                {
                    e.apply(k);
                }
            }
        });
    });
}

/// What a drag in the graph moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GraphGrab {
    Key(usize),
    /// one of the picked key's handles (index into that frame's handle list)
    Handle(usize),
    /// the playhead (its knob, its line or the seconds row)
    Head,
    Pan,
}

fn hint(ui: &mut Ui, r: Rect, text: &str) {
    let mut hu = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(16.0, 16.0))));
    hu.add(egui::Label::new(RichText::new(text).font(theme::body(13.0)).color(MUTED)).wrap());
}
