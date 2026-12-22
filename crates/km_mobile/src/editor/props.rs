//! Properties panel, like the desktop's: the picked layer's parent, Transform (each value with
//! keyframe navigation ◀ ◆ ▶ and a stopwatch), Layer (mode, track matte, 3D), its own look
//! (text, color) and its effects with their values. Nothing picked: the comp's settings.
use super::Ctx;
use crate::ui::{self, Icon, R};
use egui::{Align2, Color32, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use km_core::anim::Prop;
use km_core::fx::ParamUi;
use km_core::path::{Mask, MaskMode, Path, Vertex};
use km_core::project::{BlendMode, LayerKind, LightKind, Material, Matte, MatteMode, Primitive, Three};
use km_engine::theme::{self, BRAND_LINE, BRAND_TEXT, MUTED, TEXT, TEXT2};
use crate::ui::{LINE, PANEL};
use uuid::Uuid;

const ERR_COL: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x6B);

const SWATCHES: [[u8; 3]; 8] = [[0xFF, 0xFF, 0xFF], [0x0B, 0x0B, 0x0C], [0x1C, 0x4F, 0xFD], [0xE5, 0x48, 0x4D], [0xE8, 0xC4, 0x7A], [0x4E, 0xD1, 0x8B], [0xB0, 0x6B, 0xF0], [0xFF, 0x8A, 0x3D]];

/// Section header that opens and closes; returns whether it is open.
pub fn section(ui: &mut Ui, st: &mut super::EditState, key: &str, title: &str, extra: impl FnOnce(&mut Ui)) -> bool {
    let open = st.is_open(key);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    let p = ui.painter();
    let ch = Rect::from_center_size(pos2(r.min.x + 20.0, r.center().y), vec2(14.0, 14.0));
    ui::icon(p, ch, if open { Icon::Chevron } else { Icon::ChevronRight }, TEXT2);
    p.text(pos2(r.min.x + 34.0, r.center().y), Align2::LEFT_CENTER, title, theme::medium(13.0), TEXT);
    let mut eu = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(8.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
    extra(&mut eu);
    if resp.clicked() {
        st.flip(key);
    }
    open
}

/// One keyframable row: ◀ ◆ ▶, stopwatch, `=` expression button, name, the values.
/// Returns true if the user tapped `=` to open the expression editor for this row.
#[allow(clippy::too_many_arguments)]
fn prop_row(ui: &mut Ui, name: &str, props: &mut [&mut Prop], t: f64, time: &mut f64, playing: &mut bool, unit: &str, speed: f64, dec: usize, range: Option<(f64, f64)>) -> bool {
    let animated = props.iter().any(|p| p.animated());
    let on_key = props.iter().any(|p| p.has_key_at(t));
    let expr_on = props.iter().any(|p| p.expr.as_ref().is_some_and(|e| e.on));
    let expr_has = props.iter().any(|p| p.expr.is_some());
    let expr_err = props.iter().filter_map(|p| p.expr.as_ref()).any(|e| e.on && km_core::expr::error(&e.src).is_some());
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let mut ru = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(6.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    ru.spacing_mut().item_spacing.x = 0.0;
    let nav_c = if animated { TEXT } else { ui::OFF };
    let sz = vec2(22.0, 40.0);
    let all_keys = || {
        let mut v: Vec<f64> = props.iter().flat_map(|p| p.keys.iter().map(|k| k.t)).collect();
        v.sort_by(f64::total_cmp);
        v
    };
    if ui::icon_button_sized(&mut ru, Icon::PrevKey, nav_c, sz, 10.0).clicked()
        && let Some(k) = all_keys().into_iter().rev().find(|k| *k < t - 1e-4)
    {
        *time = k;
        *playing = false;
    }
    let key_c = if animated { if on_key { TEXT } else { TEXT2 } } else { ui::OFF };
    let toggle = ui::icon_button_sized(&mut ru, if on_key { Icon::Key } else { Icon::KeyOutline }, key_c, sz, 11.0).clicked();
    if ui::icon_button_sized(&mut ru, Icon::NextKey, nav_c, sz, 10.0).clicked()
        && let Some(k) = all_keys().into_iter().find(|k| *k > t + 1e-4)
    {
        *time = k;
        *playing = false;
    }
    let watch = ui::icon_button_sized(&mut ru, Icon::Stopwatch, if animated { BRAND_LINE } else { MUTED }, vec2(26.0, 40.0), 15.0).clicked();
    // `=` expression button (blue when active, red when error, subtle when unused)
    let (er, eresp) = ru.allocate_exact_size(vec2(24.0, 40.0), Sense::click());
    let ecol = if expr_err {
        ERR_COL
    } else if expr_on {
        BRAND_TEXT
    } else if expr_has {
        TEXT2
    } else {
        MUTED.gamma_multiply(0.55)
    };
    if expr_on || expr_err {
        ru.painter().rect_filled(Rect::from_center_size(er.center(), vec2(18.0, 18.0)), 4.0, if expr_err { ERR_COL.gamma_multiply(0.2) } else { crate::ui::SELECTED });
    }
    ru.painter().text(er.center(), Align2::CENTER_CENTER, "=", theme::mono(13.0), ecol);
    let open_expr = eresp.on_hover_text("Expression (wiggle, loop)").clicked();
    ru.add_space(4.0);
    ru.label(RichText::new(name).font(theme::body(13.5)).color(TEXT));
    ru.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        for p in props.iter_mut().rev() {
            let mut v = p.value_at(t);
            if ui::drag_number(ui, &mut v, speed, dec, unit, range).changed() {
                p.set_at(t, v);
                *playing = false;
            }
        }
    });
    if toggle && animated {
        for p in props.iter_mut() {
            if p.has_key_at(t) == on_key {
                p.toggle_key(t);
            }
        }
    }
    if watch {
        for p in props.iter_mut() {
            if animated {
                let v = p.value_at(t);
                p.keys.clear();
                p.v = v;
            } else {
                let v = p.value_at(t);
                p.set_key(t, v);
            }
        }
    }
    open_expr
}

fn pick_row(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
    ui.painter().text(pos2(r.min.x + 40.0, r.center().y), Align2::LEFT_CENTER, name, theme::body(14.0), TEXT);
    let mut ru = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(10.0, 4.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
    add(&mut ru);
}

fn swatches(ui: &mut Ui, color: &mut [u8; 3]) {
    let open_id = ui.next_auto_id().with("free_color");
    let mut open = ui.ctx().data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    ui.horizontal_wrapped(|ui| {
        ui.add_space(34.0);
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for sw in SWATCHES {
            let (r, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
            let on = *color == sw;
            ui.painter().rect_filled(r.shrink(2.0), R, Color32::from_rgb(sw[0], sw[1], sw[2]));
            ui.painter().rect_stroke(r.shrink(2.0), R, Stroke::new(if on { 2.0 } else { 1.0 }, if on { BRAND_TEXT } else { LINE }), egui::StrokeKind::Outside);
            if resp.clicked() {
                *color = sw;
            }
        }
        // any colour: a hue ring with the current colour in it
        let (r, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
        let custom = !SWATCHES.contains(color);
        let c = r.center();
        for k in 0..24 {
            let a0 = k as f32 / 24.0 * std::f32::consts::TAU;
            let a1 = (k + 1) as f32 / 24.0 * std::f32::consts::TAU;
            let hue: Color32 = egui::ecolor::Hsva::new(k as f32 / 24.0, 0.85, 1.0, 1.0).into();
            ui.painter().add(egui::Shape::convex_polygon(vec![c, c + vec2(a0.cos(), a0.sin()) * 14.0, c + vec2(a1.cos(), a1.sin()) * 14.0], hue, Stroke::NONE));
        }
        ui.painter().circle(c, 8.0, Color32::from_rgb(color[0], color[1], color[2]), Stroke::new(1.5, crate::ui::BG));
        if custom || open {
            ui.painter().circle_stroke(c, 15.5, Stroke::new(2.0, BRAND_TEXT));
        }
        if resp.clicked() {
            open = !open;
        }
    });
    if open {
        ui.horizontal(|ui| {
            ui.add_space(34.0);
            free_color(ui, open_id, color);
        });
        ui.add_space(4.0);
    }
    ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
}

/// Parse `#RRGGBB`, `RRGGBB`, `#RGB`, or `RGB` into `[r, g, b]`.
fn parse_hex_rgb(s: &str) -> Option<[u8; 3]> {
    let hex = s.trim().trim_start_matches('#');
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some([r, g, b])
        }
        3 => {
            let d = |i| u8::from_str_radix(&hex[i..i + 1], 16).ok().map(|v| v * 17);
            Some([d(0)?, d(1)?, d(2)?])
        }
        _ => None,
    }
}

/// Any colour: a saturation / brightness square over a hue bar, plus live HEX and RGB inputs
/// (the hue is kept while the colour is grey, so dragging back out of white or black keeps it).
fn free_color(ui: &mut Ui, id: egui::Id, color: &mut [u8; 3]) {
    use egui::ecolor::Hsva;
    let w = (ui.available_width() - 16.0).clamp(160.0, 360.0);
    let hid = id.with("hue");
    let mut hsv = Hsva::from_srgb(*color);
    let kept: Option<f32> = ui.ctx().data(|d| d.get_temp(hid));
    if hsv.s < 0.01 || hsv.v < 0.01 {
        hsv.h = kept.unwrap_or(hsv.h);
    }
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 10.0;
        let (sq, sresp) = ui.allocate_exact_size(vec2(w, w * 0.56), Sense::click_and_drag());
        let (bar, bresp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click_and_drag());
        if let Some(q) = sresp.interact_pointer_pos().filter(|_| sresp.is_pointer_button_down_on() || sresp.clicked()) {
            hsv.s = ((q.x - sq.min.x) / sq.width()).clamp(0.0, 1.0);
            hsv.v = 1.0 - ((q.y - sq.min.y) / sq.height()).clamp(0.0, 1.0);
        }
        if let Some(q) = bresp.interact_pointer_pos().filter(|_| bresp.is_pointer_button_down_on() || bresp.clicked()) {
            hsv.h = ((q.x - bar.min.x) / bar.width()).clamp(0.0, 0.9999);
        }
        let p = ui.painter();
        // the square: a grid of cells with their corner colours (smooth enough, no texture)
        let n = 12;
        let mut mesh = egui::Mesh::default();
        for j in 0..=n {
            for i in 0..=n {
                let (u, v) = (i as f32 / n as f32, j as f32 / n as f32);
                let c: Color32 = Hsva::new(hsv.h, u, 1.0 - v, 1.0).into();
                mesh.colored_vertex(sq.min + vec2(u * sq.width(), v * sq.height()), c);
            }
        }
        for j in 0..n {
            for i in 0..n {
                let k = (j * (n + 1) + i) as u32;
                let row = (n + 1) as u32;
                mesh.add_triangle(k, k + 1, k + row);
                mesh.add_triangle(k + 1, k + row + 1, k + row);
            }
        }
        p.add(mesh);
        p.rect_stroke(sq, 0.0, Stroke::new(1.0, LINE), egui::StrokeKind::Outside);
        let dot = pos2(sq.min.x + hsv.s * sq.width(), sq.min.y + (1.0 - hsv.v) * sq.height());
        p.circle(dot, 9.0, Color32::from_rgb(color[0], color[1], color[2]), Stroke::new(2.0, Color32::WHITE));
        // the hue bar
        let seg = 24;
        for k in 0..seg {
            let x0 = bar.min.x + bar.width() * k as f32 / seg as f32;
            let x1 = bar.min.x + bar.width() * (k + 1) as f32 / seg as f32;
            let c: Color32 = Hsva::new((k as f32 + 0.5) / seg as f32, 1.0, 1.0, 1.0).into();
            p.rect_filled(Rect::from_min_max(pos2(x0, bar.min.y), pos2(x1 + 0.5, bar.max.y)), 0.0, c);
        }
        let hx = bar.min.x + hsv.h * bar.width();
        p.rect_stroke(Rect::from_center_size(pos2(hx, bar.center().y), vec2(8.0, bar.height() + 6.0)), 3.0, Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Middle);
        if sresp.dragged() || bresp.dragged() || sresp.clicked() || bresp.clicked() {
            *color = hsv.to_srgb();
        }
        // HEX input row (#RRGGBB)
        let hex_id = id.with("hex_str");
        let last_id = id.with("hex_rgb");
        let mut hex_str: String = ui.ctx().data(|d| d.get_temp(hex_id)).unwrap_or_else(|| format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2]));
        let last_rgb: Option<[u8; 3]> = ui.ctx().data(|d| d.get_temp(last_id));
        if last_rgb != Some(*color) {
            hex_str = format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2]);
        }
        let (hr, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
        let sw_r = Rect::from_min_size(pos2(hr.min.x, hr.center().y - 13.0), vec2(26.0, 26.0));
        ui.painter().rect_filled(sw_r, 6.0, Color32::from_rgb(color[0], color[1], color[2]));
        ui.painter().rect_stroke(sw_r, 6.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
        ui.painter().text(pos2(sw_r.max.x + 10.0, hr.center().y), Align2::LEFT_CENTER, "HEX", theme::mono(11.0), MUTED);
        let box_r = Rect::from_min_max(pos2(sw_r.max.x + 42.0, hr.min.y + 1.0), pos2(hr.max.x, hr.max.y - 1.0));
        let hex_focus = ui.ctx().data(|d| d.get_temp::<bool>(id.with("hex_foc"))).unwrap_or(false);
        ui.painter().rect(box_r, 8.0, crate::ui::DEEP, Stroke::new(1.0, if hex_focus { BRAND_LINE } else { LINE }), egui::StrokeKind::Inside);
        let te = ui::field_text(ui, box_r.shrink2(vec2(10.0, 0.0)), &mut hex_str, "#RRGGBB", theme::mono(13.0));
        let hex_is_foc = te.has_focus();
        ui.ctx().data_mut(|d| d.insert_temp(id.with("hex_foc"), hex_is_foc));
        if te.changed()
            && let Some(parsed) = parse_hex_rgb(&hex_str)
        {
            *color = parsed;
            let nh = Hsva::from_srgb(parsed);
            if nh.s >= 0.01 && nh.v >= 0.01 {
                hsv.h = nh.h;
            }
        }
        if te.lost_focus() {
            hex_str = format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2]);
        }
        // RGB direct text boxes (single clean box, never spawns a mismatched overlay on tap)
        let (rr, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
        let gap = 6.0;
        let cw = (w - gap * 2.0) / 3.0;
        const CH_LABELS: [(&str, Color32); 3] = [("R", Color32::from_rgb(0xF0, 0x6A, 0x6A)), ("G", Color32::from_rgb(0x5B, 0xD9, 0x8F)), ("B", Color32::from_rgb(0x6B, 0x9F, 0xFF))];
        let mut rgb_changed = false;
        for ch in 0..3 {
            let cell = Rect::from_min_size(pos2(rr.min.x + ch as f32 * (cw + gap), rr.min.y + 1.0), vec2(cw, rr.height() - 2.0));
            let cid = id.with(("rgb_buf", ch));
            let fid = id.with(("rgb_foc", ch));
            let was_foc = ui.ctx().data(|d| d.get_temp::<bool>(fid)).unwrap_or(false);
            let mut buf: String = ui.ctx().data(|d| d.get_temp(cid)).unwrap_or_else(|| color[ch].to_string());
            if last_rgb != Some(*color) && !was_foc {
                buf = color[ch].to_string();
            }
            ui.painter().rect(cell, 8.0, crate::ui::DEEP, Stroke::new(1.0, if was_foc { BRAND_LINE } else { LINE }), egui::StrokeKind::Inside);
            ui.painter().text(pos2(cell.min.x + 10.0, cell.center().y), Align2::LEFT_CENTER, CH_LABELS[ch].0, theme::mono(11.0), CH_LABELS[ch].1);
            let vr = Rect::from_min_max(pos2(cell.min.x + 24.0, cell.min.y), pos2(cell.max.x - 6.0, cell.max.y));
            let rresp = ui::field_text(ui, vr, &mut buf, "0", theme::mono(13.0));
            if rresp.changed() {
                buf.retain(|c| c.is_ascii_digit());
                if buf.len() > 3 {
                    buf.truncate(3);
                }
                if let Ok(v) = buf.parse::<u16>() {
                    color[ch] = v.min(255) as u8;
                    rgb_changed = true;
                }
            }
            if rresp.lost_focus() {
                buf = color[ch].to_string();
            }
            let r_foc = rresp.has_focus();
            ui.ctx().data_mut(|d| {
                d.insert_temp(cid, buf);
                d.insert_temp(fid, r_foc);
            });
        }
        if rgb_changed {
            hex_str = format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2]);
            let nh = Hsva::from_srgb(*color);
            if nh.s >= 0.01 && nh.v >= 0.01 {
                hsv.h = nh.h;
            }
        }
        ui.ctx().data_mut(|d| {
            d.insert_temp(hex_id, hex_str);
            d.insert_temp(last_id, *color);
        });
    });
    ui.ctx().data_mut(|d| d.insert_temp(hid, hsv.h));
}

/// A text layer's font (the phone's own fonts), how its lines line up, and its letter spacing.
fn text_style(ui: &mut Ui, id: Uuid, font: &mut Option<std::path::PathBuf>, align: &mut km_core::project::TextAlign, tracking: &mut f64) {
    pick_row(ui, "Font", |ui| match km_engine::fonts::list(Some(ui.ctx())) {
        // shortcut: one long list without search; add a search field if people have many fonts
        Some(list) => {
            let mut names = vec!["App font".to_owned()];
            names.extend(list.iter().map(|f| f.name.clone()));
            let sel = match font {
                None => Some(0),
                Some(p) => list.iter().position(|f| &f.path == p).map(|i| i + 1),
            };
            let cur = sel.map(|i| names[i].clone()).unwrap_or_else(|| font.as_deref().map(km_engine::fonts::display_name).unwrap_or_default());
            if let Some(k) = ui::dropdown(ui, egui::Id::unique(("font", id)), &cur, 190.0, &names, sel) {
                *font = (k > 0).then(|| list[k - 1].path.clone());
            }
        }
        None => {
            ui.label(RichText::new("Finding fonts…").font(theme::body(13.0)).color(MUTED));
        }
    });
    pick_row(ui, "Align", |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for a in km_core::project::TextAlign::ALL.into_iter().rev() {
            if ui::chip(ui, &format!("{a:?}"), *align == a).clicked() {
                *align = a;
            }
        }
    });
    pick_row(ui, "Letter spacing", |ui| {
        ui::drag_number(ui, tracking, 0.2, 1, " px", Some((-200.0, 2000.0)));
    });
}

/// Ready-made letter-by-letter moves: one tap sets the layer's Text Animator (adds one if needed),
/// starting at the playhead.
fn letter_presets(ui: &mut Ui, effects: &mut Vec<km_core::fx::Effect>, t: f64) {
    use km_core::fx::{EffectKind, TEXT_PRESETS, text_preset};
    sub_caption(ui, "Animate letters");
    ui.horizontal_wrapped(|ui| {
        ui.add_space(40.0);
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (k, (name, _, _)) in TEXT_PRESETS.iter().enumerate() {
            if ui::chip(ui, name, false).clicked() {
                let fresh = text_preset(k, t);
                match effects.iter_mut().find(|e| e.kind == EffectKind::TextAnimator) {
                    Some(e) => e.params = fresh.params,
                    None => effects.push(fresh),
                }
            }
        }
    });
}

/// Frame blending of a video layer (AE Frame Blending): Off repeats frames where it plays slow,
/// Mix cross-fades the two nearest, Optical flow and AI make real in-between frames once (a
/// copy with 2, 4 or 8 times the frames, kept in the cache).
fn frame_blend_rows(ui: &mut Ui, l: &mut km_core::project::Layer, path: &std::path::Path, info: km_core::project::MediaInfo, fps: f64) {
    use km_core::project::FrameBlend;
    let factor = match l.frame_blend {
        FrameBlend::Flow { factor } | FrameBlend::Ai { factor } => factor,
        _ => 4,
    };
    ui.horizontal_wrapped(|ui| {
        ui.add_space(40.0);
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (label, fb) in [("Off", FrameBlend::Off), ("Mix", FrameBlend::Mix), ("Optical flow", FrameBlend::Flow { factor }), ("AI", FrameBlend::Ai { factor })] {
            let on = std::mem::discriminant(&l.frame_blend) == std::mem::discriminant(&fb);
            if ui::chip(ui, label, on).clicked() && !on {
                l.frame_blend = fb;
            }
        }
    });
    let (FrameBlend::Flow { factor } | FrameBlend::Ai { factor }) = &mut l.frame_blend else {
        sub_caption(ui, "For slow motion: Mix fades between frames, Optical flow and AI draw new ones");
        return;
    };
    pick_row(ui, "Frames ×", |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for f in [8u32, 4, 2] {
            if ui::chip(ui, &format!("{f}×"), *factor == f).clicked() {
                *factor = f;
            }
        }
    });
    let factor = *factor;
    // new frames are made only for the part the layer plays slowly
    let Some(span) = km_engine::flow::slow_span(l, fps, info.duration) else {
        sub_caption(ui, "Slow the layer down (Time remap) and the new frames are made for the slow part");
        return;
    };
    let status = match l.frame_blend {
        FrameBlend::Flow { .. } => {
            km_engine::flow::ensure(path, info, factor, span);
            match km_engine::flow::state(path, factor, span) {
                Some(km_engine::flow::State::Ready) => format!("Ready: smooth down to {}% speed", 100 / factor),
                Some(km_engine::flow::State::Building(k)) => {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
                    format!("Making the in-between frames… {:.0}%  (plays with Mix until done)", k * 100.0)
                }
                Some(km_engine::flow::State::Failed(e)) => format!("Couldn't make them: {e}"),
                None => String::new(),
            }
        }
        _ => {
            use km_engine::ai::{self, RIFE, State};
            if ai::model_ready(&RIFE) {
                ai::ensure_rife(path, info, factor, span);
                match ai::rife_state(path, factor, span) {
                    Some(State::Ready) => format!("Ready: smooth down to {}% speed", 100 / factor),
                    Some(State::Building(k)) => {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
                        format!("RIFE is drawing the in-between frames… {:.0}%  (plays with Mix until done)", k * 100.0)
                    }
                    Some(State::Failed(e)) => format!("RIFE couldn't make them: {e}"),
                    None => String::new(),
                }
            } else {
                match ai::model_state(&RIFE) {
                    Some(State::Building(k)) => {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
                        format!("Downloading RIFE… {:.0}%", k * 100.0)
                    }
                    state => {
                        // nothing is fetched before the person taps the button
                        if let Some(State::Failed(e)) = state {
                            sub_caption(ui, &format!("The download failed: {e}"));
                        }
                        sub_caption(ui, &format!("AI frames need the RIFE 4.25 model: a {} MB download, once", ai::download_mb(&RIFE)));
                        ui.horizontal(|ui| {
                            ui.add_space(40.0);
                            if ui::button(ui, &format!("Download RIFE ({} MB)", ai::download_mb(&RIFE)), true, vec2(200.0, 36.0), None).clicked() {
                                ai::start_model_download(&RIFE, || {});
                            }
                        });
                        sub_caption(ui, RIFE.credit);
                        String::new()
                    }
                }
            }
        }
    };
    if !status.is_empty() {
        sub_caption(ui, &status);
    }
}

/// A small grey heading inside a section.
fn sub_caption(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(40.0);
        ui.label(RichText::new(text).font(theme::medium(12.0)).color(MUTED));
    });
    ui.add_space(2.0);
}

/// A shape layer's controls: fill and stroke (with colours) per shape, the modifiers to switch on,
/// then every value as a keyframable row, grouped as the engine names them ("Star › Points").
fn shape_rows(ui: &mut Ui, v: &mut km_core::shape::Vector, t: f64, time: &mut f64, playing: &mut bool, expr_hit: &mut Option<String>) {
    use km_core::shape::{Repeater, Stroke as Line, Trim, Wiggle};
    for it in &mut v.items {
        sub_caption(ui, &it.name);
        pick_row(ui, "Fill", |ui| {
            let mut on = it.fill.is_some();
            if ui::toggle(ui, &mut on) {
                it.fill = on.then(|| km_core::shape::Fill { color: [0x1C, 0x4F, 0xFD], opacity: Prop::new(100.0) });
            }
        });
        if let Some(f) = &mut it.fill {
            swatches(ui, &mut f.color);
        }
        pick_row(ui, "Stroke", |ui| {
            let mut on = it.stroke.is_some();
            if ui::toggle(ui, &mut on) {
                it.stroke = on.then(|| Line { color: [255, 255, 255], width: Prop::new(8.0), opacity: Prop::new(100.0), cap: Default::default(), join: Default::default() });
            }
        });
        if let Some(st) = &mut it.stroke {
            swatches(ui, &mut st.color);
        }
    }
    sub_caption(ui, "Add to the shape");
    let switch = |ui: &mut Ui, name: &str, on: bool| -> Option<bool> {
        let mut v = on;
        let mut changed = false;
        pick_row(ui, name, |ui| changed = ui::toggle(ui, &mut v));
        changed.then_some(v)
    };
    if let Some(on) = switch(ui, "Trim Paths", v.trim.is_some()) {
        v.trim = on.then(Trim::new);
    }
    if let Some(on) = switch(ui, "Repeater", v.repeater.is_some()) {
        v.repeater = on.then(Repeater::new);
    }
    if let Some(on) = switch(ui, "Wiggle", v.wiggle.is_some()) {
        v.wiggle = on.then(Wiggle::new);
    }
    if let Some(on) = switch(ui, "Offset Paths", v.offset.is_some()) {
        v.offset = on.then(|| Prop::new(0.0));
    }
    let names: Vec<(String, &'static str)> = v.props().into_iter().map(|(n, u, _)| (n, u)).collect();
    let mut group = String::new();
    for ((name, unit), p) in names.iter().zip(v.props_mut()) {
        let (head, label) = name.split_once(" › ").unwrap_or(("", name.as_str()));
        if head != group {
            group = head.to_owned();
            sub_caption(ui, head);
        }
        // how fast a drag changes it, decimals, and the range that makes sense
        let (speed, dec, range) = match (label, unit.trim()) {
            ("Points", _) => (0.05, 0, Some((3.0, 64.0))),
            ("Copies", _) => (0.05, 0, Some((1.0, 200.0))),
            ("Detail", _) => (0.05, 0, Some((1.0, 10.0))),
            ("Scale", _) => (0.5, 0, None),
            (_, "%") => (0.5, 0, Some((0.0, 100.0))),
            (_, "°") => (0.5, 1, None),
            ("Width" | "Height" | "Roundness" | "Outer radius" | "Inner radius" | "Radius" | "Stroke width" | "Size", _) => (1.0, 0, Some((0.0, 100_000.0))),
            _ => (1.0, 0, None),
        };
        if prop_row(ui, label, &mut [p], t, time, playing, unit, speed, dec, range) {
            *expr_hit = Some(name.clone());
        }
    }
}

/// Particle emitter controls: look, start/end colors, seed, and all 13 keyframable properties.
fn particle_rows(ui: &mut Ui, ps: &mut km_core::particles::Particles, t: f64, time: &mut f64, playing: &mut bool, expr_hit: &mut Option<String>) {
    pick_row(ui, "Look", |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for lk in km_core::particles::Look::ALL.into_iter().rev() {
            if ui::chip(ui, lk.label(), ps.look == lk).clicked() {
                ps.look = lk;
            }
        }
    });
    sub_caption(ui, "Start color");
    swatches(ui, &mut ps.color);
    sub_caption(ui, "End color");
    swatches(ui, &mut ps.end_color);
    pick_row(ui, "Seed", |ui| {
        let mut s = ps.seed as f64;
        if ui::drag_number(ui, &mut s, 0.2, 0, "", Some((0.0, 99999.0))).changed() {
            ps.seed = s.round().max(0.0) as u32;
        }
    });
    let names: Vec<(String, &'static str)> = ps.props().into_iter().map(|(n, u, _)| (n, u)).collect();
    for ((name, unit), p) in names.iter().zip(ps.props_mut()) {
        let (speed, dec, range) = match (name.as_str(), unit.trim()) {
            ("Lifetime", _) => (0.02, 2, Some((0.05, 60.0))),
            ("Birth rate", _) => (0.5, 1, Some((0.0, 2000.0))),
            ("Spread", _) => (0.5, 0, Some((0.0, 360.0))),
            (_, "%") => (0.5, 0, Some((0.0, 100.0))),
            (_, "°") => (0.5, 1, None),
            ("Size" | "Emitter width" | "Emitter height", _) => (0.5, 0, Some((0.0, 5000.0))),
            _ => (1.0, 0, None),
        };
        if prop_row(ui, name, &mut [p], t, time, playing, unit, speed, dec, range) {
            *expr_hit = Some(format!("Particles › {name}"));
        }
    }
}

/// Build a centered rectangle or ellipse mask path matching the layer's size.
fn make_mask_path(hw: f64, hh: f64, ellipse: bool) -> Path {
    if ellipse {
        let (kx, ky) = (hw * 0.552_284_75, hh * 0.552_284_75);
        Path {
            points: vec![
                Vertex { p: [0.0, -hh], i: [-kx, 0.0], o: [kx, 0.0] },
                Vertex { p: [hw, 0.0], i: [0.0, -ky], o: [0.0, ky] },
                Vertex { p: [0.0, hh], i: [kx, 0.0], o: [-kx, 0.0] },
                Vertex { p: [-hw, 0.0], i: [0.0, ky], o: [0.0, -ky] },
            ],
            closed: true,
        }
    } else {
        Path { points: [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]].map(|p| Vertex { p, ..Default::default() }).to_vec(), closed: true }
    }
}

pub fn show(ui: &mut Ui, r: Rect, c: &mut Ctx) {
    ui.painter().rect_filled(r, 0.0, crate::ui::BG);
    let Some(id) = c.st.selected else {
        comp_settings(ui, c);
        return;
    };
    let t = c.t;
    let comp_snapshot: Vec<(Uuid, String)> = c.project.comp().layers.iter().map(|l| (l.id, l.name.clone())).collect();
    let can_parent: Vec<(Uuid, String)> = comp_snapshot.iter().filter(|(o, _)| km_core::rig::can_parent(c.project.comp(), id, *o)).cloned().collect();
    let Some(li) = c.project.comp().layers.iter().position(|l| l.id == id) else { return };
    // header: label, name, parent
    let mut new_parent: Option<Option<Uuid>> = None;
    {
        let l = &c.project.comp().layers[li];
        let (hr, _) = ui.allocate_exact_size(vec2(r.width(), 46.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(hr, 0.0, PANEL);
        p.hline(hr.x_range(), hr.max.y - 0.5, Stroke::new(1.0, LINE));
        p.rect_filled(Rect::from_center_size(pos2(hr.min.x + 19.0, hr.center().y), vec2(10.0, 10.0)), 2.0, super::label_color(l));
        ui::text_fit(p, pos2(hr.min.x + 34.0, hr.center().y), &l.name, theme::medium(15.0), TEXT, hr.width() - 200.0);
        let mut hu = ui.new_child(egui::UiBuilder::new().max_rect(hr.shrink2(vec2(10.0, 6.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        let cur = l.parent.and_then(|p| comp_snapshot.iter().find(|(i, _)| *i == p)).map(|(_, n)| n.clone()).unwrap_or_else(|| "None".into());
        let names: Vec<String> = std::iter::once("None".to_owned()).chain(can_parent.iter().map(|(_, n)| n.clone())).collect();
        let sel = match l.parent {
            None => Some(0),
            Some(p) => can_parent.iter().position(|(i, _)| *i == p).map(|i| i + 1),
        };
        if let Some(k) = ui::dropdown(&mut hu, egui::Id::unique(("parent", id)), &cur, 120.0, &names, sel) {
            new_parent = Some(if k == 0 { None } else { Some(can_parent[k - 1].0) });
        }
        hu.label(RichText::new("Parent").font(theme::body(12.0)).color(MUTED));
    }
    if let Some(np) = new_parent {
        km_core::rig::set_parent(c.project.comp_mut(), &[id], np, t);
    }
    if let LayerKind::Media { media } = c.project.comp().layers[li].kind
        && c.st.missing.contains(&media)
    {
        let (mr, _) = ui.allocate_exact_size(vec2(r.width(), 52.0), Sense::hover());
        ui.painter().rect_filled(mr, 0.0, theme::AMBER_BG);
        ui::text_fit(ui.painter(), pos2(mr.min.x + 16.0, mr.center().y), "This layer's file is gone", theme::body(14.0), theme::AMBER, mr.width() - 140.0);
        let mut mu = ui.new_child(egui::UiBuilder::new().max_rect(mr.shrink2(vec2(10.0, 6.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        if ui::button(&mut mu, "Find it", true, vec2(96.0, 40.0), None).clicked() {
            *c.out = super::Out::Replace(media);
        }
    }
    let mut fx_action: Option<(usize, u8)> = None;
    let mut expr_hit: Option<String> = None;
    let mut enter_precomp: Option<Uuid> = None;
    let mut mask_delete: Option<usize> = None;
    let mut mask_add: Option<u8> = None;
    let scroll_fx = c.st.scroll_to_fx.take();
    egui::ScrollArea::vertical().id_salt("props").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.set_width(r.width());
        let (time, playing) = (&mut *c.time, &mut *c.playing);
        let st = &mut *c.st;
        let is_camera = c.project.comp().layers[li].kind == LayerKind::Camera;
        let is_light = matches!(c.project.comp().layers[li].kind, LayerKind::Light { .. });
        let is_3d_shape = matches!(c.project.comp().layers[li].kind, LayerKind::Shape { .. });
        if section(ui, st, "p.transform", "Transform", |_| {}) {
            let l = &mut c.project.comp_mut().layers[li];
            let tf = &mut l.transform;
            if prop_row(ui, "Position", &mut [&mut tf.x, &mut tf.y], t, time, playing, "", 1.0, 0, None) {
                expr_hit = Some("Position".into());
            }
            if prop_row(ui, "Scale", &mut [&mut tf.scale], t, time, playing, "%", 0.5, 0, None) {
                expr_hit = Some("Scale".into());
            }
            if prop_row(ui, "Rotation", &mut [&mut tf.rotation], t, time, playing, "°", 0.5, 1, None) {
                expr_hit = Some("Rotation".into());
            }
            if prop_row(ui, "Opacity", &mut [&mut tf.opacity], t, time, playing, "%", 0.5, 0, Some((0.0, 100.0))) {
                expr_hit = Some("Opacity".into());
            }
            // Motion path controls when 2+ position keyframes exist
            let pos_props = l.position_props();
            let p3 = [&pos_props[0], &pos_props[1], &pos_props[2]];
            if km_core::motion::key_times(p3).len() >= 2 {
                pick_row(ui, "Motion path", |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui::chip(ui, "Straight", l.transform.spatial.is_empty()).clicked() {
                        l.transform.spatial.clear();
                    }
                    if ui::chip(ui, "Smooth", !l.transform.spatial.is_empty()).clicked() {
                        l.transform.spatial = km_core::motion::smooth(p3);
                    }
                });
                pick_row(ui, "Auto-orient", |ui| {
                    ui::toggle(ui, &mut l.transform.orient);
                });
            }
            // 3D: always on for Camera/Light/3D Shape, switchable for 2D layers
            if !is_camera && !is_light && !is_3d_shape {
                pick_row(ui, "3D layer", |ui| {
                    let mut on = l.three.is_some();
                    if ui::toggle(ui, &mut on) {
                        l.three = on.then(Three::new);
                    }
                });
            }
            if let Some(th) = &mut l.three {
                if prop_row(ui, "Position Z", &mut [&mut th.z], t, time, playing, "", 1.0, 0, None) {
                    expr_hit = Some("Position Z".into());
                }
                if prop_row(ui, "X Rotation", &mut [&mut th.rot_x], t, time, playing, "°", 0.5, 1, None) {
                    expr_hit = Some("X Rotation".into());
                }
                if prop_row(ui, "Y Rotation", &mut [&mut th.rot_y], t, time, playing, "°", 0.5, 1, None) {
                    expr_hit = Some("Y Rotation".into());
                }
                if !is_camera && !is_light && !is_3d_shape {
                    pick_row(ui, "Thickness", |ui| {
                        ui::drag_number(ui, &mut th.depth, 0.5, 0, " px", Some((0.0, 2000.0)));
                    });
                }
            }
        }
        if is_camera {
            divider(ui);
            if section(ui, st, "p.camera", "Camera", |_| {}) {
                let others: Vec<(Uuid, String)> = comp_snapshot.iter().filter(|(o, _)| *o != id).cloned().collect();
                let l = &mut c.project.comp_mut().layers[li];
                if let Some(th) = &mut l.three {
                    if prop_row(ui, "Zoom", &mut [&mut th.zoom], t, time, playing, " px", 2.0, 0, Some((50.0, 20000.0))) {
                        expr_hit = Some("Zoom".into());
                    }
                    if prop_row(ui, "Focus distance", &mut [&mut th.focus], t, time, playing, " px", 2.0, 0, Some((0.0, 50000.0))) {
                        expr_hit = Some("Focus distance".into());
                    }
                    if prop_row(ui, "Depth blur", &mut [&mut th.blur], t, time, playing, "%", 0.5, 0, Some((0.0, 200.0))) {
                        expr_hit = Some("Depth blur".into());
                    }
                    pick_row(ui, "Look at", |ui| {
                        let cur = th.look_at.and_then(|o| others.iter().find(|(i, _)| *i == o)).map(|(_, n)| n.clone()).unwrap_or_else(|| "None".into());
                        let names: Vec<String> = std::iter::once("None".to_owned()).chain(others.iter().map(|(_, n)| n.clone())).collect();
                        let sel = match th.look_at {
                            None => Some(0),
                            Some(o) => others.iter().position(|(i, _)| *i == o).map(|i| i + 1),
                        };
                        if let Some(k) = ui::dropdown(ui, egui::Id::unique(("lookat", id)), &cur, 140.0, &names, sel) {
                            th.look_at = (k > 0).then(|| others[k - 1].0);
                        }
                    });
                }
            }
        }
        if is_light {
            divider(ui);
            if section(ui, st, "p.light", "Light", |_| {}) {
                let others: Vec<(Uuid, String)> = comp_snapshot.iter().filter(|(o, _)| *o != id).cloned().collect();
                let l = &mut c.project.comp_mut().layers[li];
                if let LayerKind::Light { light, color, intensity, cone, feather } = &mut l.kind {
                    pick_row(ui, "Type", |ui| {
                        let names: Vec<String> = LightKind::ALL.iter().map(|k| k.label().to_owned()).collect();
                        let sel = LightKind::ALL.iter().position(|k| k == light);
                        if let Some(k) = ui::dropdown(ui, egui::Id::unique(("light_kind", id)), light.label(), 140.0, &names, sel) {
                            *light = LightKind::ALL[k];
                        }
                    });
                    pick_row(ui, "Intensity", |ui| {
                        ui::drag_number(ui, intensity, 0.5, 0, "%", Some((0.0, 1000.0)));
                    });
                    if *light == LightKind::Spot {
                        pick_row(ui, "Cone", |ui| {
                            ui::drag_number(ui, cone, 0.5, 0, "°", Some((1.0, 179.0)));
                        });
                        pick_row(ui, "Feather", |ui| {
                            ui::drag_number(ui, feather, 0.5, 0, "%", Some((0.0, 100.0)));
                        });
                    }
                    swatches(ui, color);
                }
                if let Some(th) = &mut l.three {
                    pick_row(ui, "Shadow", |ui| {
                        ui::drag_number(ui, &mut th.shadow, 0.5, 0, "%", Some((0.0, 100.0)));
                    });
                    pick_row(ui, "Look at", |ui| {
                        let cur = th.look_at.and_then(|o| others.iter().find(|(i, _)| *i == o)).map(|(_, n)| n.clone()).unwrap_or_else(|| "None".into());
                        let names: Vec<String> = std::iter::once("None".to_owned()).chain(others.iter().map(|(_, n)| n.clone())).collect();
                        let sel = match th.look_at {
                            None => Some(0),
                            Some(o) => others.iter().position(|(i, _)| *i == o).map(|i| i + 1),
                        };
                        if let Some(k) = ui::dropdown(ui, egui::Id::unique(("light_lookat", id)), &cur, 140.0, &names, sel) {
                            th.look_at = (k > 0).then(|| others[k - 1].0);
                        }
                    });
                }
            }
        }
        if is_3d_shape {
            divider(ui);
            if section(ui, st, "p.3dshape", "3D Shape", |_| {}) {
                let l = &mut c.project.comp_mut().layers[li];
                if let LayerKind::Shape { shape, size, color, material } = &mut l.kind {
                    pick_row(ui, "Primitive", |ui| {
                        let names: Vec<String> = Primitive::ALL.iter().map(|p| p.label().to_owned()).collect();
                        let sel = Primitive::ALL.iter().position(|p| p == shape);
                        if let Some(k) = ui::dropdown(ui, egui::Id::unique(("prim", id)), shape.label(), 140.0, &names, sel) {
                            *shape = Primitive::ALL[k];
                        }
                    });
                    pick_row(ui, "Material", |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for m in Material::ALL.into_iter().rev() {
                            if ui::chip(ui, m.label(), *material == m).clicked() {
                                *material = m;
                            }
                        }
                    });
                    pick_row(ui, "Width", |ui| {
                        ui::drag_number(ui, &mut size[0], 1.0, 0, " px", Some((4.0, 10000.0)));
                    });
                    pick_row(ui, "Height", |ui| {
                        ui::drag_number(ui, &mut size[1], 1.0, 0, " px", Some((4.0, 10000.0)));
                    });
                    pick_row(ui, "Depth", |ui| {
                        ui::drag_number(ui, &mut size[2], 1.0, 0, " px", Some((4.0, 10000.0)));
                    });
                    swatches(ui, color);
                }
            }
        }
        if matches!(c.project.comp().layers[li].kind, LayerKind::Vector(_)) {
            divider(ui);
            if section(ui, st, "p.shape", "Shape", |_| {}) {
                let l = &mut c.project.comp_mut().layers[li];
                if let LayerKind::Vector(v) = &mut l.kind {
                    shape_rows(ui, v, t, time, playing, &mut expr_hit);
                }
            }
        }
        if matches!(c.project.comp().layers[li].kind, LayerKind::Particles(_)) {
            divider(ui);
            if section(ui, st, "p.particles", "Particles", |_| {}) {
                let l = &mut c.project.comp_mut().layers[li];
                if let LayerKind::Particles(ps) = &mut l.kind {
                    particle_rows(ui, ps, t, time, playing, &mut expr_hit);
                }
            }
        }
        // a video's slow parts: how the frames between its own frames are made
        let video = match c.project.comp().layers[li].kind {
            LayerKind::Media { media } => c.project.media.iter().find(|m| m.id == media && m.kind == km_core::project::MediaKind::Video).and_then(|m| m.info.map(|i| (m.path.clone(), i))),
            _ => None,
        };
        if let Some((path, info)) = video {
            divider(ui);
            if section(ui, st, "p.blend", "Frame blending", |_| {}) {
                let fps = c.project.comp().fps;
                frame_blend_rows(ui, &mut c.project.comp_mut().layers[li], &path, info, fps);
            }
        }
        divider(ui);
        if section(ui, st, "p.layer", "Layer", |_| {}) {
            let others: Vec<(Uuid, String)> = comp_snapshot.iter().filter(|(o, _)| *o != id).cloned().collect();
            let l = &mut c.project.comp_mut().layers[li];
            if let LayerKind::Comp { comp: cid } = l.kind {
                ui.horizontal(|ui| {
                    ui.add_space(40.0);
                    if ui::button(ui, "Open pre-comp", true, vec2(156.0, 36.0), None).clicked() {
                        enter_precomp = Some(cid);
                    }
                });
                ui.add_space(6.0);
            }
            pick_row(ui, "Mode", |ui| {
                let names: Vec<String> = BlendMode::ALL.iter().map(|m| m.label().to_owned()).collect();
                let sel = BlendMode::ALL.iter().position(|m| *m == l.blend);
                if let Some(k) = ui::dropdown(ui, egui::Id::unique(("blend", id)), l.blend.label(), 130.0, &names, sel) {
                    l.blend = BlendMode::ALL[k];
                }
            });
            pick_row(ui, "Track matte", |ui| {
                let cur = l.matte.as_ref().and_then(|m| others.iter().find(|(o, _)| *o == m.layer)).map(|(_, n)| n.clone()).unwrap_or_else(|| "None".into());
                let names: Vec<String> = std::iter::once("None".to_owned()).chain(others.iter().map(|(_, n)| n.clone())).collect();
                let sel = match &l.matte {
                    None => Some(0),
                    Some(m) => others.iter().position(|(o, _)| *o == m.layer).map(|i| i + 1),
                };
                if let Some(k) = ui::dropdown(ui, egui::Id::unique(("matte", id)), &cur, 130.0, &names, sel) {
                    l.matte = if k == 0 { None } else { Some(Matte { layer: others[k - 1].0, mode: MatteMode::Alpha }) };
                }
            });
            if !matches!(l.kind, LayerKind::Null | LayerKind::Group | LayerKind::Camera | LayerKind::Light { .. }) {
                pick_row(ui, "Adjustment layer", |ui| {
                    ui::toggle(ui, &mut l.adjustment);
                });
            }
            let (font, align, tracking, effects) = (&mut l.font, &mut l.align, &mut l.tracking, &mut l.effects);
            match &mut l.kind {
                LayerKind::Text { text, size, color } => {
                    ui.horizontal(|ui| {
                        ui.add_space(40.0);
                        ui.add(egui::TextEdit::multiline(text).desired_rows(1).font(theme::body(16.0)).desired_width(ui.available_width() - 14.0).margin(vec2(10.0, 8.0)));
                    });
                    pick_row(ui, "Size", |ui| {
                        let mut v = *size as f64;
                        if ui::drag_number(ui, &mut v, 0.5, 0, " px", Some((4.0, 2000.0))).changed() {
                            *size = v as f32;
                        }
                    });
                    swatches(ui, color);
                    text_style(ui, id, font, align, tracking);
                    letter_presets(ui, effects, t);
                    ui.add_space(8.0);
                }
                LayerKind::Solid { color, .. } => {
                    swatches(ui, color);
                    ui.add_space(8.0);
                }
                _ => {}
            }
        }
        // Shape Masks section (on visual layers)
        if !matches!(c.project.comp().layers[li].kind, LayerKind::Null | LayerKind::Group | LayerKind::Camera | LayerKind::Light { .. }) {
            divider(ui);
            let m_count = c.project.comp().layers[li].masks.len();
            let m_title = if m_count == 0 { "Masks".to_owned() } else { format!("Masks ({m_count})") };
            if section(ui, st, "p.masks", &m_title, |_| {}) {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(40.0);
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    if ui::chip(ui, "+ Rect", false).clicked() {
                        mask_add = Some(0);
                    }
                    if ui::chip(ui, "+ Ellipse", false).clicked() {
                        mask_add = Some(1);
                    }
                    if ui::chip(ui, "+ Pen", st.mask_pen.is_some()).clicked() {
                        mask_add = Some(2);
                    }
                });
                ui.add_space(4.0);
                let l = &mut c.project.comp_mut().layers[li];
                for mi in 0..l.masks.len() {
                    let m = &mut l.masks[mi];
                    let active = st.selected_mask.unwrap_or(0) == mi;
                    let mname = m.name.clone();
                    ui.horizontal(|ui| {
                        ui.add_space(40.0);
                        if ui::chip(ui, &mname, active).clicked() {
                            st.selected_mask = Some(mi);
                        }
                        if ui::chip(ui, if m.path_keys.is_empty() { "Key shape" } else { "Shape keyed" }, !m.path_keys.is_empty()).clicked() {
                            m.toggle_path_key(t);
                        }
                        if ui::icon_button_sized(ui, Icon::Trash, ERR_COL, vec2(34.0, 32.0), 15.0).clicked() {
                            mask_delete = Some(mi);
                        }
                    });
                    pick_row(ui, "Mode", |ui| {
                        let names: Vec<String> = MaskMode::ALL.iter().map(|mm| mm.label().to_owned()).collect();
                        let sel = MaskMode::ALL.iter().position(|mm| *mm == m.mode);
                        if let Some(k) = ui::dropdown(ui, egui::Id::unique(("mmode", m.id)), m.mode.label(), 130.0, &names, sel) {
                            m.mode = MaskMode::ALL[k];
                        }
                    });
                    pick_row(ui, "Inverted", |ui| {
                        ui::toggle(ui, &mut m.inverted);
                    });
                    if prop_row(ui, "Feather", &mut [&mut m.feather], t, time, playing, " px", 0.3, 1, Some((0.0, 500.0))) {
                        expr_hit = Some(format!("{mname} › Feather"));
                    }
                    if prop_row(ui, "Opacity", &mut [&mut m.opacity], t, time, playing, "%", 0.5, 0, Some((0.0, 100.0))) {
                        expr_hit = Some(format!("{mname} › Opacity"));
                    }
                    if prop_row(ui, "Expansion", &mut [&mut m.expansion], t, time, playing, " px", 0.3, 1, Some((-500.0, 500.0))) {
                        expr_hit = Some(format!("{mname} › Expansion"));
                    }
                }
            }
        }
        let n_sliders = c.project.comp().layers[li].sliders.len();
        if n_sliders > 0 {
            divider(ui);
            if section(ui, st, "Sliders", "Sliders", |_| {}) {
                let l = &mut c.project.comp_mut().layers[li];
                for sl in &mut l.sliders {
                    let sname = sl.name.clone();
                    if prop_row(ui, &sname, &mut [&mut sl.prop], t, time, playing, "", 0.2, 1, None) {
                        expr_hit = Some(sname);
                    }
                }
            }
        }
        divider(ui);
        let n_fx = c.project.comp().layers[li].effects.len();
        for e in 0..n_fx {
            let (kind, enabled_now, eid) = {
                let fx = &c.project.comp().layers[li].effects[e];
                (fx.kind, fx.enabled, fx.id)
            };
            if scroll_fx == Some(eid) {
                ui.scroll_to_cursor(Some(egui::Align::TOP));
            }
            let key = format!("fx.{eid}");
            let mut enabled = enabled_now;
            let open = section(ui, st, &key, kind.name(), |ui| {
                let mresp = ui::icon_button_sized(ui, Icon::More, MUTED, vec2(36.0, 38.0), 16.0);
                egui::Popup::menu(&mresp).show(|ui| {
                    if ui.button("Move up").clicked() {
                        fx_action = Some((e, 0));
                    }
                    if ui.button("Move down").clicked() {
                        fx_action = Some((e, 1));
                    }
                    if ui.button("Delete").clicked() {
                        fx_action = Some((e, 2));
                    }
                });
                ui::toggle(ui, &mut enabled);
            });
            let l = &mut c.project.comp_mut().layers[li];
            l.effects[e].enabled = enabled;
            if open {
                for (pi, def) in kind.params().iter().enumerate() {
                    let Some(prop) = l.effects[e].params.get_mut(pi) else { continue };
                    match def.ui {
                        ParamUi::Number => {
                            let range = def.capped().then_some((def.min, def.max));
                            if prop_row(ui, def.name, &mut [prop], t, time, playing, def.unit, def.speed, def.decimals, range) {
                                expr_hit = Some(format!("{} › {}", kind.name(), def.name));
                            }
                        }
                        ParamUi::Choice(opts) => pick_row(ui, def.name, |ui| {
                            let mut k = (prop.value_at(t).round().max(0.0) as usize).min(opts.len().saturating_sub(1));
                            let names: Vec<String> = opts.iter().map(|o| (*o).to_owned()).collect();
                            if let Some(j) = ui::dropdown(ui, egui::Id::unique(("choice", eid, pi)), opts.get(k).copied().unwrap_or(""), 140.0, &names, Some(k)) {
                                k = j;
                            }
                            if (k as f64 - prop.value_at(t)).abs() > 0.5 {
                                prop.set_at(t, k as f64);
                            }
                        }),
                        ParamUi::Color => {
                            let v = prop.value_at(t).max(0.0) as u32;
                            let mut rgb = [(v >> 16) as u8, (v >> 8) as u8, v as u8];
                            let before_rgb = rgb;
                            sub_caption(ui, def.name);
                            swatches(ui, &mut rgb);
                            if rgb != before_rgb {
                                prop.set_at(t, ((rgb[0] as u32) << 16 | (rgb[1] as u32) << 8 | rgb[2] as u32) as f64);
                            }
                        }
                    }
                }
            }
            divider(ui);
        }
        if n_fx == 0 {
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(RichText::new("No effects yet: add one from the Effects tab").font(theme::body(13.0)).color(MUTED));
            });
        }
        ui.add_space(24.0);
    });
    if let Some(row) = expr_hit {
        super::expr::open(ui.ctx(), c.st, id, row);
    }
    if let Some(cid) = enter_precomp {
        super::enter_comp(c.project, c.st, cid);
    }
    if let Some(mi) = mask_delete {
        let masks = &mut c.project.comp_mut().layers[li].masks;
        if mi < masks.len() {
            masks.remove(mi);
        }
        c.st.selected_mask = (!masks.is_empty()).then_some(0);
    }
    if let Some(kind) = mask_add {
        if kind == 2 {
            c.st.mask_pen = Some(super::viewer::MaskPen { layer: id, mask: None, pull: None });
            *c.out = super::Out::Toast("Mask Pen active: tap on the preview to draw".into());
        } else {
            let media = c.project.media.clone();
            let l = &mut c.project.comp_mut().layers[li];
            let sz = km_engine::render::layer_box(l, None, &media);
            let (hw, hh) = ((sz.x as f64 * 0.35).max(80.0), (sz.y as f64 * 0.35).max(80.0));
            let n = l.masks.len() + 1;
            l.masks.push(Mask::new(format!("Mask {n}"), make_mask_path(hw, hh, kind == 1)));
            c.st.selected_mask = Some(l.masks.len() - 1);
            *c.out = super::Out::Toast("Mask added — drag points in preview".into());
        }
    }
    if let Some((e, what)) = fx_action {
        let fx = &mut c.project.comp_mut().layers[li].effects;
        match what {
            0 if e > 0 => fx.swap(e, e - 1),
            1 if e + 1 < fx.len() => fx.swap(e, e + 1),
            2 => {
                fx.remove(e);
            }
            _ => {}
        }
    }
}

fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, LINE));
}

/// Nothing picked (or the comp's name tapped in the top bar): the comp's own settings, changed
/// while working: name, size, frame rate, length, background.
fn comp_settings(ui: &mut Ui, c: &mut Ctx) {
    egui::ScrollArea::vertical().id_salt("comp_settings").auto_shrink(false).show(ui, |ui| {
        egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            let comp = c.project.comp_mut();
            ui.horizontal(|ui| {
                ui::icon(ui.painter(), Rect::from_min_size(ui.cursor().min, vec2(18.0, 18.0)), Icon::Gear, TEXT2);
                ui.add_space(24.0);
                ui.label(RichText::new("Composition").font(theme::medium(15.0)).color(TEXT));
            });
            let lw = 92.0;
            let label = |ui: &mut Ui, t: &str| {
                ui.add_sized(vec2(lw, 30.0), egui::Label::new(RichText::new(t).font(theme::body(14.0)).color(TEXT2)));
            };
            ui.horizontal(|ui| {
                label(ui, "Name");
                ui.add(egui::TextEdit::singleline(&mut comp.name).font(theme::body(14.0)).desired_width(ui.available_width()));
            });
            let (mut w, mut h) = (comp.width as f64, comp.height as f64);
            ui.horizontal(|ui| {
                label(ui, "Size");
                ui::drag_number(ui, &mut w, 2.0, 0, "", Some((16.0, 8192.0)));
                ui.label(RichText::new("×").color(MUTED));
                ui::drag_number(ui, &mut h, 2.0, 0, "", Some((16.0, 8192.0)));
            });
            ui.horizontal(|ui| {
                ui.add_space(lw + 8.0);
                ui.spacing_mut().item_spacing.x = 6.0;
                let short = w.min(h);
                for (name, (a, b)) in [("9:16", (9.0, 16.0)), ("16:9", (16.0, 9.0)), ("1:1", (1.0, 1.0)), ("4:5", (4.0, 5.0))] {
                    let on = ((w / h) - a / b).abs() < 0.01;
                    if ui::chip(ui, name, on).clicked() {
                        let even = |v: f64| ((v / 2.0).round() * 2.0).max(2.0);
                        if a >= b { (w, h) = (even(short * a / b), short) } else { (w, h) = (short, even(short * b / a)) }
                    }
                }
            });
            // resolution: the short side at 720 / 1080 / 1440 / 2160, same shape
            ui.horizontal(|ui| {
                label(ui, "Resolution");
                ui.spacing_mut().item_spacing.x = 6.0;
                for (name, px) in [("720p", 720.0), ("1080p", 1080.0), ("2K", 1440.0), ("4K", 2160.0)] {
                    let short = w.min(h);
                    if ui::chip(ui, name, (short - px).abs() < 0.5).clicked() {
                        let k = px / short;
                        let even = |v: f64| ((v / 2.0).round() * 2.0).max(2.0);
                        (w, h) = (even(w * k), even(h * k));
                    }
                }
            });
            let (nw, nh) = ((w.round() as u32).max(2), (h.round() as u32).max(2));
            if (nw, nh) != (comp.width, comp.height) {
                // keep the picture centered, as AE does when the comp size changes
                let (dx, dy) = ((nw as f64 - comp.width as f64) / 2.0, (nh as f64 - comp.height as f64) / 2.0);
                for l in comp.layers.iter_mut().filter(|l| l.parent.is_none()) {
                    for (pr, d) in [(&mut l.transform.x, dx), (&mut l.transform.y, dy)] {
                        pr.v += d;
                        pr.keys.iter_mut().for_each(|k| k.v += d);
                    }
                }
                comp.width = nw;
                comp.height = nh;
            }
            // how sharp the viewer draws while working (not the export)
            ui.horizontal(|ui| {
                label(ui, "Preview");
                ui.spacing_mut().item_spacing.x = 6.0;
                for (k, name) in crate::QUALITY.iter().enumerate() {
                    if ui::chip(ui, name, c.st.quality == k).clicked() {
                        c.st.quality = k;
                    }
                }
            });
            ui.horizontal(|ui| {
                label(ui, "Frame rate");
                ui.spacing_mut().item_spacing.x = 6.0;
                for f in [24.0, 25.0, 30.0, 60.0] {
                    if ui::chip(ui, &format!("{f}"), (comp.fps - f).abs() < 1e-6).clicked() {
                        comp.fps = f;
                    }
                }
                let mut fps = comp.fps;
                if ui::drag_number(ui, &mut fps, 0.1, 3, "", Some((1.0, 240.0))).changed() {
                    comp.fps = fps;
                }
            });
            ui.horizontal(|ui| {
                label(ui, "Duration");
                let mut d = comp.duration;
                if ui::drag_number(ui, &mut d, 0.05, 2, " s", Some((0.1, 3600.0))).changed() {
                    comp.duration = d;
                }
            });
            ui.horizontal(|ui| {
                label(ui, "Background");
            });
            swatches(ui, &mut comp.background);
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new("Tap a layer in the viewer or the timeline to see its own properties").font(theme::body(13.0)).color(MUTED)).wrap());
        });
    });
}

#[cfg(test)]
mod tests {
    use super::{free_color, parse_hex_rgb};

    #[test]
    fn hex_rgb_parsing() {
        assert_eq!(parse_hex_rgb("#1C4FFD"), Some([0x1C, 0x4F, 0xFD]));
        assert_eq!(parse_hex_rgb("1c4ffd"), Some([0x1C, 0x4F, 0xFD]));
        assert_eq!(parse_hex_rgb("  #f80 "), Some([0xFF, 0x88, 0x00]));
        assert_eq!(parse_hex_rgb("000"), Some([0, 0, 0]));
        assert_eq!(parse_hex_rgb("#12345"), None);
        assert_eq!(parse_hex_rgb("#ZZZZZZ"), None);
    }

    #[test]
    fn free_color_renders_without_panicking() {
        let ctx = egui::Context::default();
        let mut color = [0x1C, 0x4F, 0xFD];
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                free_color(ui, egui::Id::unique("test_fc"), &mut color);
            });
            out.textures_delta.clear();
        }
    }
}
