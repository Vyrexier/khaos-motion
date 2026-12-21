//! The pad (Vault: 75 - Mobile (Android)): moves, turns and scales the picked layer with a finger
//! away from the picture, like a laptop touchpad, so the finger never covers what it moves.
//! 2D: one trackpad for X/Y and a dial for rotation. 3D layers: a Z strip next to the trackpad, and
//! a trackball (sideways turns Y, up and down turns X, the ring around it turns Z). With the Pen
//! tool on it moves a cursor on the preview instead and puts points there.
use super::Ctx;
use crate::ui::{self, Icon, LINE, PANEL, RAISED};
use egui::{Align, Align2, Color32, Layout, Rect, Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2};
use km_engine::theme::{self, BRAND, BRAND_TEXT, MUTED, TEXT, TEXT2};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Move,
    Rotate,
    Scale,
}

/// How far the layer goes for a finger move across the whole pad: one comp width (Fine: a quarter).
fn gain(ui: &Ui, comp_w: f32, pad_w: f32) -> f32 {
    comp_w / pad_w.max(1.0) * if fine(ui) { 0.25 } else { 1.0 }
}

/// A value a finger is changing: `upd` makes the next unsnapped value from the last (None: the
/// finger is up). The unsnapped one rides along in egui's memory while the finger is down, so it
/// can leave a snap point again; with `snap` = (step, reach) the result sticks to the nearest
/// multiple of `step` within `reach`. Some(new value) while the finger is down.
fn moved(ui: &Ui, id: egui::Id, now: f64, upd: Option<impl FnOnce(f64) -> f64>, snap: Option<(f64, f64)>) -> Option<f64> {
    let Some(upd) = upd else {
        ui.ctx().data_mut(|m| m.remove::<f64>(id));
        return None;
    };
    let raw = upd(ui.ctx().data(|m| m.get_temp::<f64>(id)).unwrap_or(now));
    ui.ctx().data_mut(|m| m.insert_temp(id, raw));
    Some(match snap {
        Some((step, reach)) if ((raw / step).round() * step - raw).abs() < reach => (raw / step).round() * step,
        _ => raw,
    })
}

fn fine(ui: &Ui) -> bool {
    ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::unique("pad_fine"))).unwrap_or(false)
}

pub fn show(ui: &mut Ui, r: Rect, c: &mut Ctx) {
    ui.painter().rect_filled(r, 0.0, PANEL);
    ui.painter().hline(r.x_range(), r.min.y + 0.5, Stroke::new(1.0, LINE));
    let Some(mode) = c.st.pad else { return };
    let drawing = c.st.pen.is_some();
    // header: what the pad does, Fine, close
    let head = Rect::from_min_size(r.min, vec2(r.width(), 48.0));
    let mut hu = ui.new_child(UiBuilder::new().max_rect(head.shrink2(vec2(12.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
    hu.spacing_mut().item_spacing.x = 6.0;
    if drawing {
        hu.label(egui::RichText::new("Pen pad").font(theme::medium(14.0)).color(TEXT));
    } else {
        for (m, name) in [(Mode::Move, "Move"), (Mode::Rotate, "Rotate"), (Mode::Scale, "Scale")] {
            if ui::chip(&mut hu, name, mode == m).clicked() {
                c.st.pad = Some(m);
            }
        }
    }
    hu.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if ui::icon_button_sized(ui, Icon::Close, TEXT2, vec2(40.0, 40.0), 18.0).clicked() {
            c.st.pad = None;
            c.st.pad_raw = None;
        }
        let f = fine(ui);
        if ui::chip(ui, "Fine", f).clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("pad_fine"), !f));
        }
    });
    let body = Rect::from_min_max(pos2(r.min.x + 12.0, head.max.y), pos2(r.max.x - 12.0, r.max.y - 8.0));
    if drawing {
        pen_pad(ui, body, c);
        return;
    }
    let t = c.t;
    let comp_w = c.project.comp().width as f32;
    let Some(id) = c.st.selected else {
        ui.painter().text(body.center(), Align2::CENTER_CENTER, "Pick a layer to move it with the pad", theme::body(13.0), MUTED);
        return;
    };
    let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id) else { return };
    if l.locked {
        ui.painter().text(body.center(), Align2::CENTER_CENTER, "This layer is locked", theme::body(13.0), MUTED);
        return;
    }
    let three = l.three.is_some();
    // Snap (the tool strip) works here too: moves like a finger on the preview (the viewer does
    // that, with its guides), turns at every 15°, scale at every 25%, Z at 0
    let snap = c.st.snap;
    if mode != Mode::Move {
        c.st.pad_raw = None;
    }
    // the bottom line: the values, and a key for them at the playhead
    let foot = Rect::from_min_max(pos2(body.min.x, body.max.y - 36.0), body.max);
    let area = Rect::from_min_max(body.min, pos2(body.max.x, foot.min.y - 6.0));
    let side = area.height().min(area.width() - if three && mode == Mode::Move { 76.0 } else { 0.0 }).max(60.0);
    let readout;
    match mode {
        Mode::Move => {
            let zw = if three { 64.0 } else { 0.0 };
            let total = side + if three { zw + 12.0 } else { 0.0 };
            let padr = Rect::from_min_size(pos2(area.center().x - total / 2.0, area.min.y), vec2(side, side));
            let g = gain(ui, comp_w, padr.width());
            let tf = &mut l.transform;
            // the viewer places the layer from this (so Snap and its guides work the same)
            c.st.pad_raw = trackpad(ui, padr, ui.scope_id().with("pad_xy")).map(|d| {
                let raw = c.st.pad_raw.unwrap_or((tf.x.value_at(t), tf.y.value_at(t)));
                (raw.0 + (d.x * g) as f64, raw.1 + (d.y * g) as f64)
            });
            let (x, y) = (tf.x.value_at(t), tf.y.value_at(t));
            readout = match l.three.as_mut() {
                Some(th) => {
                    let zr = Rect::from_min_size(pos2(padr.max.x + 12.0, area.min.y), vec2(zw, side));
                    let dz = strip(ui, zr, ui.scope_id().with("pad_z"), "Z");
                    // Z sticks at 0 (a step so big only 0 is in reach)
                    if let Some(z) = moved(ui, ui.scope_id().with("pad_z_raw"), th.z.value_at(t), dz.map(|dz| move |r: f64| r - (dz * g) as f64), snap.then_some((1e12, 20.0))) {
                        th.z.set_at(t, z);
                    }
                    format!("X {x:.0}   Y {y:.0}   Z {:.0}", th.z.value_at(t))
                }
                None => format!("X {x:.0}   Y {y:.0}"),
            };
        }
        Mode::Rotate => {
            let k = if fine(ui) { 0.25 } else { 1.0 };
            let dial_r = Rect::from_center_size(pos2(area.center().x, area.min.y + side / 2.0), vec2(side, side));
            match l.three.as_mut() {
                Some(th) => {
                    let (ball, ring) = trackball(ui, dial_r, ui.scope_id().with("pad_ball"), l.transform.rotation.value_at(t) as f32, th.rot_x.value_at(t) as f32, th.rot_y.value_at(t) as f32);
                    let deg = snap.then_some((15.0, 3.0));
                    if let Some(v) = moved(ui, ui.scope_id().with("pad_ry"), th.rot_y.value_at(t), ball.map(|b| move |r: f64| r + (b.x * 0.5 * k) as f64), deg) {
                        th.rot_y.set_at(t, v);
                    }
                    if let Some(v) = moved(ui, ui.scope_id().with("pad_rx"), th.rot_x.value_at(t), ball.map(|b| move |r: f64| r - (b.y * 0.5 * k) as f64), deg) {
                        th.rot_x.set_at(t, v);
                    }
                    if let Some(v) = moved(ui, ui.scope_id().with("pad_rz"), l.transform.rotation.value_at(t), ring.map(|a| move |r: f64| r + (a * k) as f64), deg) {
                        l.transform.rotation.set_at(t, v);
                    }
                    readout = format!("X {:.1}°   Y {:.1}°   Z {:.1}°", th.rot_x.value_at(t), th.rot_y.value_at(t), l.transform.rotation.value_at(t));
                }
                None => {
                    let rot = l.transform.rotation.value_at(t);
                    let (turn, reset) = dial(ui, dial_r, ui.scope_id().with("pad_dial"), rot as f32);
                    if reset {
                        l.transform.rotation.set_at(t, 0.0);
                    } else if let Some(v) = moved(ui, ui.scope_id().with("pad_rot"), rot, turn.map(|a| move |r: f64| r + (a * k) as f64), snap.then_some((15.0, 3.0))) {
                        l.transform.rotation.set_at(t, v);
                    }
                    readout = format!("Rotation {:.1}°", l.transform.rotation.value_at(t));
                }
            }
        }
        Mode::Scale => {
            let padr = Rect::from_center_size(pos2(area.center().x, area.min.y + side / 2.0), vec2(side, side));
            let d = trackpad(ui, padr, ui.scope_id().with("pad_scale"));
            let pinch = ui.ctx().input(|i| i.multi_touch()).filter(|m| padr.contains(m.center_pos)).map(|m| m.zoom_delta);
            let k = if fine(ui) { 0.25 } else { 1.0 };
            // up = bigger: 200 pt of finger doubles it
            let f = ((-d.unwrap_or_default().y * k / 200.0).exp2() * pinch.unwrap_or(1.0)) as f64;
            let tf = &mut l.transform;
            let s = tf.scale.value_at(t);
            let on = (d.is_some() || pinch.is_some()).then_some(move |r: f64| (r * f).max(0.1));
            if let Some(v) = moved(ui, ui.scope_id().with("pad_scale_raw"), s, on, snap.then_some((25.0, 2.0)))
                && (v - s).abs() > 1e-9
            {
                tf.scale.set_at(t, v);
                if let Some(sy) = tf.scale_y.as_mut() {
                    let w = sy.value_at(t);
                    sy.set_at(t, (w * v / s.max(1e-6)).max(0.1));
                }
            }
            let p = ui.painter();
            p.text(pos2(padr.center().x, padr.min.y + 16.0), Align2::CENTER_CENTER, "drag up: bigger · pinch", theme::body(11.0), MUTED);
            readout = format!("Scale {:.1}%", l.transform.scale.value_at(t));
        }
    }
    // values, and a keyframe for what this pad changes
    ui.painter().text(pos2(foot.min.x, foot.center().y), Align2::LEFT_CENTER, readout, theme::mono(13.0), BRAND_TEXT);
    let kr = Rect::from_min_size(pos2(foot.max.x - 96.0, foot.min.y), vec2(96.0, foot.height()));
    let mut ku = ui.new_child(UiBuilder::new().max_rect(kr).layout(Layout::right_to_left(Align::Center)));
    if ui::chip(&mut ku, "Key here", false).clicked() {
        let tf = &mut l.transform;
        let mut keys: Vec<&mut km_core::anim::Prop> = match mode {
            Mode::Move => vec![&mut tf.x, &mut tf.y],
            Mode::Rotate => vec![&mut tf.rotation],
            Mode::Scale => vec![&mut tf.scale],
        };
        if let Some(th) = l.three.as_mut() {
            match mode {
                Mode::Move => keys.push(&mut th.z),
                Mode::Rotate => keys.extend([&mut th.rot_x, &mut th.rot_y]),
                Mode::Scale => {}
            }
        }
        for p in keys {
            let v = p.value_at(t);
            p.set_key(t, v);
        }
        *c.out = super::Out::Toast(format!("Keys at {}", crate::timecode(t, c.project.comp().fps)));
    }
}

/// A touchpad: the finger's move this frame while it's on (a dot follows the finger).
fn trackpad(ui: &mut Ui, r: Rect, id: egui::Id) -> Option<egui::Vec2> {
    let resp = ui.interact(r, id, Sense::drag());
    let p = ui.painter();
    p.rect(r, 14.0, RAISED, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    let grid = Stroke::new(1.0, Color32::from_white_alpha(14));
    for k in 1..4 {
        let f = k as f32 / 4.0;
        p.vline(r.min.x + r.width() * f, r.y_range(), grid);
        p.hline(r.x_range(), r.min.y + r.height() * f, grid);
    }
    if let Some(q) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
        p.circle_filled(q, 16.0, BRAND.gamma_multiply(0.35));
        p.circle_filled(q, 6.0, BRAND_TEXT);
    } else {
        p.text(r.center(), Align2::CENTER_CENTER, "drag here", theme::body(12.0), MUTED);
    }
    resp.dragged().then(|| resp.drag_delta())
}

/// A tall strip for one value (Z): its move up or down this frame while a finger is on, + = up.
fn strip(ui: &mut Ui, r: Rect, id: egui::Id, name: &str) -> Option<f32> {
    let resp = ui.interact(r, id, Sense::drag());
    let p = ui.painter();
    p.rect(r, 14.0, RAISED, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    p.text(pos2(r.center().x, r.min.y + 16.0), Align2::CENTER_CENTER, "far", theme::body(10.5), MUTED);
    p.text(pos2(r.center().x, r.max.y - 16.0), Align2::CENTER_CENTER, "near", theme::body(10.5), MUTED);
    p.text(r.center(), Align2::CENTER_CENTER, name, theme::medium(15.0), TEXT2);
    if let Some(q) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
        p.circle_filled(pos2(r.center().x, q.y.clamp(r.min.y + 8.0, r.max.y - 8.0)), 7.0, BRAND_TEXT);
    }
    resp.dragged().then(|| -resp.drag_delta().y)
}

/// A dial: the finger turns it around its middle. Its turn this frame in degrees (clockwise +)
/// while a finger is on, and whether the middle was double-tapped (back to 0).
fn dial(ui: &mut Ui, r: Rect, id: egui::Id, deg: f32) -> (Option<f32>, bool) {
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let (o, rad) = (r.center(), r.width() / 2.0 - 4.0);
    let p = ui.painter();
    p.circle(o, rad, RAISED, Stroke::new(1.0, LINE));
    p.circle_stroke(o, rad * 0.62, Stroke::new(1.0, LINE));
    for k in 0..24 {
        let a = (k as f32 * 15.0).to_radians();
        let len = if k % 6 == 0 { 12.0 } else { 6.0 };
        let dir = vec2(a.sin(), -a.cos());
        p.line_segment([o + dir * (rad - len), o + dir * (rad - 2.0)], Stroke::new(1.2, if k % 6 == 0 { TEXT2 } else { MUTED }));
    }
    let a = deg.to_radians();
    let dir = vec2(a.sin(), -a.cos());
    p.line_segment([o + dir * rad * 0.62, o + dir * (rad - 14.0)], Stroke::new(3.0, BRAND_TEXT));
    p.circle_filled(o + dir * (rad - 14.0), 7.0, BRAND_TEXT);
    p.text(o, Align2::CENTER_CENTER, format!("{deg:.1}°"), theme::mono(16.0), TEXT);
    p.text(o + vec2(0.0, 22.0), Align2::CENTER_CENTER, "double-tap: 0°", theme::body(10.5), MUTED);
    let mut turn = resp.dragged().then_some(0.0);
    if resp.dragged()
        && let Some(q) = resp.interact_pointer_pos()
    {
        let prev = q - resp.drag_delta();
        let (a0, a1) = ((prev - o).angle(), (q - o).angle());
        let mut d = (a1 - a0).to_degrees();
        if d > 180.0 {
            d -= 360.0;
        } else if d < -180.0 {
            d += 360.0;
        }
        // near the middle an angle jumps about: only the outer part turns
        if (q - o).length() > rad * 0.25 {
            turn = Some(d);
        }
    }
    (turn, resp.double_clicked())
}

/// A trackball for 3D turns: drag on the ball turns X and Y (its move this frame), drag on the
/// ring around it turns Z (degrees this frame); each Some while a finger is on it. The ball's
/// lines follow the turn.
fn trackball(ui: &mut Ui, r: Rect, id: egui::Id, z: f32, x: f32, y: f32) -> (Option<egui::Vec2>, Option<f32>) {
    let resp = ui.interact(r, id, Sense::drag());
    let (o, rad) = (r.center(), r.width() / 2.0 - 4.0);
    let ball = rad * 0.76;
    let p = ui.painter();
    p.circle(o, rad, PANEL, Stroke::new(1.0, LINE));
    p.circle(o, ball, RAISED, Stroke::new(1.0, LINE));
    // the ring's mark shows Z
    let az = z.to_radians();
    p.circle_filled(o + vec2(az.sin(), -az.cos()) * (ball + (rad - ball) / 2.0), 6.0, BRAND_TEXT);
    p.text(o + vec2(0.0, -(ball + (rad - ball) / 2.0)) + vec2(0.0, 0.0), Align2::CENTER_CENTER, "", theme::body(10.0), MUTED);
    // meridian and equator, squeezed by the Y and X turns
    let line = Stroke::new(1.4, TEXT2);
    p.add(Shape::ellipse_stroke(o, vec2(ball * y.to_radians().cos().abs().max(0.04), ball), line));
    p.add(Shape::ellipse_stroke(o, vec2(ball, ball * x.to_radians().cos().abs().max(0.04)), line));
    p.text(o + vec2(0.0, ball + (rad - ball) / 2.0), Align2::CENTER_CENTER, "Z ring", theme::body(10.0), MUTED);
    // where the drag started picks ball or ring, for the whole drag
    let ring_id = id.with("ring");
    if resp.drag_started()
        && let Some(q) = ui.ctx().input(|i| i.pointer.press_origin())
    {
        let on_ring = (q - o).length() > ball;
        ui.ctx().data_mut(|d| d.insert_temp(ring_id, on_ring));
    }
    if !resp.dragged() {
        return (None, None);
    }
    if let Some(q) = resp.interact_pointer_pos() {
        p.circle_filled(q, 6.0, BRAND_TEXT);
    }
    if ui.ctx().data(|d| d.get_temp::<bool>(ring_id)).unwrap_or(false) {
        let Some(q) = resp.interact_pointer_pos() else { return (None, Some(0.0)) };
        let prev = q - resp.drag_delta();
        let mut d = ((q - o).angle() - (prev - o).angle()).to_degrees();
        if d > 180.0 {
            d -= 360.0;
        } else if d < -180.0 {
            d += 360.0;
        }
        (None, Some(d))
    } else {
        (Some(resp.drag_delta()), None)
    }
}

/// The Pen tool on the pad: drag moves the cursor on the preview, Add point puts a point there,
/// and with Curve on, drags pull that point's handles instead.
fn pen_pad(ui: &mut Ui, body: Rect, c: &mut Ctx) {
    let comp = c.project.comp();
    let (cw, ch) = (comp.width as f64, comp.height as f64);
    let cursor = *c.st.pen_cursor.get_or_insert([cw / 2.0, ch / 2.0]);
    let foot = Rect::from_min_max(pos2(body.min.x, body.max.y - 44.0), body.max);
    let area = Rect::from_min_max(body.min, pos2(body.max.x, foot.min.y - 6.0));
    let side = area.height().min(area.width()).max(60.0);
    let padr = Rect::from_center_size(pos2(area.center().x, area.min.y + side / 2.0), vec2(side, side));
    let g = gain(ui, cw as f32, padr.width()) as f64;
    let d = trackpad(ui, padr, ui.scope_id().with("pen_pad")).unwrap_or_default();
    let curve = ui.ctx().data(|dd| dd.get_temp::<bool>(egui::Id::unique("pen_curve"))).unwrap_or(false);
    if d != egui::Vec2::ZERO {
        if curve {
            super::viewer::pen_pull_by(c, [d.x as f64 * g, d.y as f64 * g]);
        } else {
            c.st.pen_cursor = Some([(cursor[0] + d.x as f64 * g).clamp(0.0, cw), (cursor[1] + d.y as f64 * g).clamp(0.0, ch)]);
        }
    }
    let mut fu = ui.new_child(UiBuilder::new().max_rect(foot).layout(Layout::left_to_right(Align::Center)));
    fu.spacing_mut().item_spacing.x = 8.0;
    if ui::button(&mut fu, "Add point", true, vec2(118.0, 38.0), None).clicked() {
        let at = c.st.pen_cursor.unwrap_or(cursor);
        super::viewer::pen_add(c, at, 24.0 / (comp_scale(c).max(0.01)) as f64);
        ui.ctx().data_mut(|dd| dd.insert_temp(egui::Id::unique("pen_curve"), false));
    }
    if ui::chip(&mut fu, "Curve", curve).clicked() {
        ui.ctx().data_mut(|dd| dd.insert_temp(egui::Id::unique("pen_curve"), !curve));
    }
    fu.label(egui::RichText::new(if curve { "drag: pull the handles" } else { "drag: move the cursor" }).font(theme::body(11.0)).color(MUTED));
}

/// About how many screen points a comp pixel takes in the viewer (for the "close the shape" reach).
fn comp_scale(c: &Ctx) -> f32 {
    c.st.view_scale
}
