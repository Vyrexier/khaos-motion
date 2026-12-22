//! Clean mobile layer action card (long-press → Open): centered with generous safe margins,
//! 5-button quick action bar at top, and cleanly grouped scrollable commands below.
use super::{Ctx, Out, fit_layer};
use crate::ui::{self, Icon};
use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use km_core::project::LayerKind;
use km_engine::theme::{self, BRAND_TEXT, MUTED, TEXT, TEXT2};
use crate::ui::{LINE, RAISED, RAISED2};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct LayerMenu {
    pub layer: Uuid,
    /// where the finger was (used as spring animation origin)
    pub at: Pos2,
    /// the name being edited in the menu's header
    pub name: String,
}

pub fn open(ctx: &egui::Context, c: &mut Ctx, layer: Uuid, at: Pos2) {
    let name = c.project.comp().layers.iter().find(|l| l.id == layer).map(|l| l.name.clone()).unwrap_or_default();
    c.st.selected = Some(layer);
    c.st.menu = Some(LayerMenu { layer, at, name });
    crate::motion::kick(ctx, egui::Id::unique("layer_menu_pop"), 0.0, 0.0);
}

const DANGER: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x6B);

enum Entry {
    Header(&'static str),
    Item(Icon, &'static str, u8, bool),
}

pub fn show(ui: &mut Ui, area: Rect, c: &mut Ctx) {
    let Some(menu) = c.st.menu.clone() else { return };
    let Some(l) = c.project.comp().layers.iter().find(|l| l.id == menu.layer).cloned() else {
        c.st.menu = None;
        return;
    };
    let ctx = ui.ctx().clone();
    let k = crate::motion::spring(&ctx, egui::Id::unique("layer_menu_pop"), 1.0, crate::motion::POP);
    let a = k.clamp(0.0, 1.0);
    let remap = l.time_remap.is_some();
    let is_group = l.kind == LayerKind::Group;
    let is_comp = matches!(l.kind, LayerKind::Comp { .. });
    let has_media_audio = l.audio_only || matches!(l.kind, LayerKind::Media { .. });

    let mut entries: Vec<Entry> = Vec::new();
    entries.push(Entry::Header("Organize"));
    if is_comp {
        entries.push(Entry::Item(Icon::Projects, "Open pre-comp", 14, true));
    }
    if matches!(l.kind, LayerKind::Media { .. }) {
        entries.push(Entry::Item(Icon::Image, "Replace file", 19, false));
    }
    entries.push(Entry::Item(Icon::Folder, if is_group { "Ungroup" } else { "Group" }, 11, is_group));
    entries.push(Entry::Item(Icon::Projects, "Pre-compose", 12, false));
    entries.push(Entry::Item(Icon::ChevronRight, "Bring forward", 7, false));
    entries.push(Entry::Item(Icon::Chevron, "Send backward", 6, false));

    entries.push(Entry::Header("Transform & FX"));
    entries.push(Entry::Item(Icon::Fit, "Fit to comp", 4, false));
    entries.push(Entry::Item(Icon::Stretch, "Stretch to comp", 5, false));
    entries.push(Entry::Item(Icon::Shape, "Add mask", 13, !l.masks.is_empty()));
    entries.push(Entry::Item(Icon::Sparkle, if l.adjustment { "Adjustment layer: On" } else { "Adjustment layer" }, 15, l.adjustment));
    entries.push(Entry::Item(Icon::Stopwatch, if remap { "Time remap: On" } else { "Time remap" }, 1, remap));

    if has_media_audio {
        entries.push(Entry::Header("Audio & Beat"));
        if !l.audio_only {
            entries.push(Entry::Item(Icon::Music, "Separate audio", 16, false));
        }
        entries.push(Entry::Item(Icon::Sparkle, "Analyze beats (markers)", 17, !l.markers.is_empty()));
        entries.push(Entry::Item(Icon::Graph, "Audio to keyframes", 18, false));
    }

    // Centered card with generous safe margins so nothing ever clips or hugs the phone edge
    let safe = area.shrink2(vec2(16.0, 24.0));
    let w = safe.width().clamp(250.0, 340.0);
    let h = (safe.height() * 0.78).clamp(320.0, 510.0).min(safe.height());
    let full = Rect::from_center_size(safe.center(), vec2(w, h));
    let s = 0.88 + 0.12 * k;
    let origin_pull = (menu.at - full.center()) * (1.0 - k) * 0.18;
    let r = Rect::from_center_size(full.center() + origin_pull + vec2(0.0, (1.0 - k) * 20.0), full.size() * s);

    let mut act: Option<u8> = None;
    let mut close = false;
    egui::Area::new(egui::Id::unique("layer_menu_catch")).order(egui::Order::Foreground).fixed_pos(ctx.content_rect().min).show(&ctx, |ui| {
        let sr = ctx.content_rect();
        let (cr, resp) = ui.allocate_exact_size(sr.size(), Sense::click());
        ui.painter().rect_filled(cr, 0.0, Color32::from_black_alpha((100.0 * a) as u8));
        if resp.clicked() {
            close = true;
        }
    });
    egui::Area::new(egui::Id::unique("layer_menu")).order(egui::Order::Tooltip).fixed_pos(r.min).show(&ctx, |ui| {
        ui.multiply_opacity(a);
        let p = ui.painter();
        ui::shadow(p, r, 16.0, 18.0, a);
        p.rect(r, 16.0, RAISED2, Stroke::new(1.0, LINE), StrokeKind::Inside);
        let inner = r.shrink2(vec2(12.0, 10.0));
        let mut mu = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
        mu.set_clip_rect(r);
        mu.spacing_mut().item_spacing.y = 6.0;

        // 1) Header: color dot + rename input + close X
        let (nr, _) = mu.allocate_exact_size(vec2(inner.width(), 40.0), Sense::hover());
        mu.painter().rect_filled(Rect::from_center_size(pos2(nr.min.x + 8.0, nr.center().y), vec2(10.0, 10.0)), 2.5, super::label_color(&l));
        let mut name = menu.name.clone();
        let fr = Rect::from_min_max(pos2(nr.min.x + 22.0, nr.min.y + 3.0), pos2(nr.max.x - 38.0, nr.max.y - 3.0));
        mu.painter().rect(fr, 8.0, crate::ui::DEEP, Stroke::new(1.0, LINE), StrokeKind::Inside);
        let te = ui::field_text(&mut mu, fr.shrink2(vec2(10.0, 0.0)), &mut name, "Layer name", theme::medium(14.0));
        if te.changed()
            && let Some(m) = &mut c.st.menu
        {
            m.name = name.clone();
        }
        if te.lost_focus() && !name.trim().is_empty() {
            act = Some(0);
        }
        let close_r = Rect::from_min_max(pos2(nr.max.x - 34.0, nr.min.y), nr.max);
        let mut cu = mu.new_child(egui::UiBuilder::new().max_rect(close_r));
        if ui::icon_button_sized(&mut cu, Icon::Close, TEXT2, close_r.size(), 16.0).clicked() {
            close = true;
        }

        // 2) Quick action icon strip: Split, Copy, Hide/Show, Lock, Delete
        let quick: [(Icon, &str, u8, bool); 5] = [
            (Icon::Scissors, "Split", 2, false),
            (Icon::Copy, "Copy", 3, false),
            (if l.visible { Icon::EyeOff } else { Icon::Eye }, if l.visible { "Hide" } else { "Show" }, 8, !l.visible),
            (Icon::Link, if l.locked { "Unlock" } else { "Lock" }, 9, l.locked),
            (Icon::Trash, "Delete", 10, false),
        ];
        let (qr, _) = mu.allocate_exact_size(vec2(inner.width(), 54.0), Sense::hover());
        let gap = 6.0;
        let qw = (qr.width() - gap * 4.0) / 5.0;
        for (i, (ic, lbl, qid, on)) in quick.into_iter().enumerate() {
            let cell = Rect::from_min_size(pos2(qr.min.x + i as f32 * (qw + gap), qr.min.y), vec2(qw, qr.height()));
            let resp = mu.interact(cell, mu.scope_id().with(("lm_q", qid)), Sense::click());
            let press = crate::motion::press(&ctx, resp.id, resp.is_pointer_button_down_on());
            let cr = theme::scaled(cell, press);
            let fill = if qid == 10 {
                DANGER.gamma_multiply(if resp.is_pointer_button_down_on() { 0.3 } else { 0.14 })
            } else if on {
                crate::ui::SELECTED
            } else if resp.is_pointer_button_down_on() {
                RAISED
            } else {
                crate::ui::PANEL
            };
            let col = if qid == 10 { DANGER } else if on { BRAND_TEXT } else { TEXT };
            mu.painter().rect_filled(cr, 10.0, fill);
            ui::icon(mu.painter(), Rect::from_center_size(pos2(cr.center().x, cr.min.y + 19.0), vec2(17.0, 17.0)), ic, col);
            mu.painter().text(pos2(cr.center().x, cr.max.y - 12.0), Align2::CENTER_CENTER, lbl, theme::body(10.5), col);
            if resp.clicked() {
                act = Some(qid);
            }
        }
        mu.painter().hline(qr.x_range(), qr.max.y + 3.0, Stroke::new(1.0, LINE));

        // 3) Clean scrollable grouped action list
        egui::ScrollArea::vertical().id_salt("layer_menu_rows").auto_shrink(false).show(&mut mu, |mu| {
            mu.spacing_mut().item_spacing.y = 2.0;
            let rw = mu.available_width();
            for entry in entries {
                match entry {
                    Entry::Header(title) => {
                        let (hr, _) = mu.allocate_exact_size(vec2(rw, 22.0), Sense::hover());
                        mu.painter().text(pos2(hr.min.x + 6.0, hr.center().y + 2.0), Align2::LEFT_CENTER, title, theme::medium(11.0), MUTED);
                    }
                    Entry::Item(ic, label, id, on) => {
                        let (rr, resp) = mu.allocate_exact_size(vec2(rw, 38.0), Sense::click());
                        let press = crate::motion::press(&ctx, resp.id, resp.is_pointer_button_down_on());
                        if resp.is_pointer_button_down_on() || on {
                            mu.painter().rect_filled(theme::scaled(rr, press), 8.0, if on { crate::ui::SELECTED } else { RAISED });
                        }
                        let col = if on { BRAND_TEXT } else { TEXT };
                        ui::icon(mu.painter(), Rect::from_center_size(pos2(rr.min.x + 18.0, rr.center().y), vec2(17.0, 17.0)), ic, if on { BRAND_TEXT } else { TEXT2 });
                        mu.painter().text(pos2(rr.min.x + 38.0, rr.center().y), Align2::LEFT_CENTER, label, theme::body(14.0), col);
                        if resp.clicked() {
                            act = Some(id);
                        }
                    }
                }
            }
            mu.add_space(6.0);
        });
    });

    let t = c.t;
    let id = menu.layer;
    let renamed = c.st.menu.as_ref().map(|m| m.name.trim().to_owned()).unwrap_or_default();
    if !renamed.is_empty()
        && let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id)
        && l.name != renamed
        && (act.is_some() || close)
    {
        l.name = renamed;
    }
    let multi_ids = super::selected_ids(c.st, c.project.comp());
    let target_ids = if multi_ids.len() > 1 && multi_ids.contains(&id) { multi_ids } else { vec![id] };
    match act {
        Some(1) => {
            if let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id) {
                l.toggle_time_remap();
                if l.time_remap.is_some() && !c.st.expanded.contains(&id) {
                    c.st.expanded.push(id);
                }
            }
        }
        Some(2) => match c.project.comp_mut().split_layer(id, t) {
            Some(n) => c.st.selected = Some(n),
            None => *c.out = Out::Toast("Move the playhead inside the layer to split it".into()),
        },
        Some(3) => {
            let cp = c.project.comp_mut();
            let mut last = Some(id);
            for tid in &target_ids {
                if let Some(n) = cp.duplicate_layer(*tid) {
                    last = Some(n);
                }
            }
            c.st.selected = last;
        }
        Some(4) | Some(5) => {
            if !fit_layer(c.project, id, t, act == Some(5)) {
                *c.out = Out::Toast("This layer has no size to fit".into());
            }
        }
        Some(19) => {
            if let Some(LayerKind::Media { media }) = c.project.comp().layers.iter().find(|l| l.id == id).map(|l| &l.kind) {
                *c.out = Out::Replace(*media);
            }
        }
        Some(6) => c.project.comp_mut().move_layer(id, false),
        Some(7) => c.project.comp_mut().move_layer(id, true),
        Some(8) => {
            if let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id) {
                l.visible = !l.visible;
            }
        }
        Some(9) => {
            if let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id) {
                l.locked = !l.locked;
            }
        }
        Some(10) => {
            c.project.comp_mut().layers.retain(|l| !target_ids.contains(&l.id));
            c.st.selected = None;
            c.st.multi.clear();
        }
        Some(11) => {
            let cp = c.project.comp_mut();
            if is_group {
                km_core::rig::ungroup(cp, id, t);
                c.st.selected = None;
                *c.out = Out::Toast("Ungrouped".into());
            } else {
                let n = cp.layers.iter().filter(|l| l.kind == LayerKind::Group).count() + 1;
                if let Some(gid) = km_core::rig::group(cp, &target_ids, t, &format!("Group {n}")) {
                    c.st.selected = Some(gid);
                    c.st.multi.clear();
                    c.st.multi_mode = false;
                    *c.out = Out::Toast(format!("Grouped {} layer(s)", target_ids.len()));
                }
            }
        }
        Some(12) => {
            if let Some(nid) = c.project.precompose(&target_ids) {
                c.st.selected = Some(nid);
                c.st.multi.clear();
                c.st.multi_mode = false;
                *c.out = Out::Toast("Pre-composed — double-tap to open".into());
            }
        }
        Some(13) => {
            let media = c.project.media.clone();
            let cp = c.project.comp_mut();
            if let Some(l) = cp.layers.iter_mut().find(|l| l.id == id) {
                let sz = km_engine::render::layer_box(l, None, &media);
                let (hw, hh) = ((sz.x as f64 * 0.35).max(80.0), (sz.y as f64 * 0.35).max(80.0));
                let pts = [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]].map(|p| km_core::path::Vertex { p, ..Default::default() }).to_vec();
                let n = l.masks.len() + 1;
                l.masks.push(km_core::path::Mask::new(format!("Mask {n}"), km_core::path::Path { points: pts, closed: true }));
                c.st.selected_mask = Some(l.masks.len() - 1);
                super::open_panel(c.st, super::Panel::Properties);
                *c.out = Out::Toast("Mask added — drag points in preview".into());
            }
        }
        Some(14) => {
            if let LayerKind::Comp { comp: cid } = l.kind {
                super::enter_comp(c.project, c.st, cid);
            }
        }
        Some(15) => {
            if let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id) {
                l.adjustment = !l.adjustment;
                *c.out = Out::Toast(if l.adjustment { "Adjustment layer on: effects affect layers below".into() } else { "Adjustment layer off".into() });
            }
        }
        Some(16) => match super::misc::separate_audio(c.project, id) {
            Ok(aid) => {
                c.st.selected = Some(aid);
                *c.out = Out::Toast("Audio separated into its own layer".into());
            }
            Err(e) => *c.out = Out::Toast(e),
        },
        Some(17) => match super::misc::analyze_beats(c.project, c.audio_cache, id, c.st.beat_sens) {
            Ok(n) => *c.out = Out::Toast(format!("Found {n} beats — markers added on timeline")),
            Err(e) => *c.out = Out::Toast(e),
        },
        Some(18) => match super::misc::audio_to_keyframes(c.project, c.audio_cache, id) {
            Ok((nid, n)) => {
                c.st.selected = Some(nid);
                *c.out = Out::Toast(format!("Audio Amplitude created ({n} keyframes)"));
            }
            Err(e) => *c.out = Out::Toast(e),
        },
        _ => {}
    }
    if close || act.is_some_and(|a| a != 0) {
        c.st.menu = None;
    }
}
