//! A layer's menu (the desktop's right-click menu), iPhone style: hold a layer in the timeline or
//! the viewer and it lifts while the menu pops out of your finger. Let go and pick; drag instead
//! and the menu goes away and the layer moves in the stack (timeline).
use super::{Ctx, Out, fit_layer};
use crate::ui::{self, Icon};
use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use km_engine::theme::{self, LINE, RAISED, RAISED2, TEXT, TEXT2};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct LayerMenu {
    pub layer: Uuid,
    /// where the finger was: the menu grows from here
    pub at: Pos2,
    /// the name being edited in the menu's first row
    pub name: String,
}

pub fn open(ctx: &egui::Context, c: &mut Ctx, layer: Uuid, at: Pos2) {
    let name = c.project.comp().layers.iter().find(|l| l.id == layer).map(|l| l.name.clone()).unwrap_or_default();
    c.st.selected = Some(layer);
    c.st.menu = Some(LayerMenu { layer, at, name });
    crate::motion::kick(ctx, egui::Id::unique("layer_menu_pop"), 0.0, 0.0);
}

const DANGER: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x6B);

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
    let rows: [(Icon, &str, u8, bool); 10] = [
        (Icon::Stopwatch, if remap { "Time remap: on" } else { "Time remap" }, 1, remap),
        (Icon::Scissors, "Split at the playhead", 2, false),
        (Icon::Copy, "Duplicate", 3, false),
        (Icon::Fit, "Fit to the comp", 4, false),
        (Icon::Stretch, "Stretch to the comp", 5, false),
        (Icon::Chevron, "Send backward", 6, false),
        (Icon::ChevronRight, "Bring forward", 7, false),
        (if l.visible { Icon::EyeOff } else { Icon::Eye }, if l.visible { "Hide" } else { "Show" }, 8, false),
        (Icon::Link, if l.locked { "Unlock" } else { "Lock" }, 9, l.locked),
        (Icon::Trash, "Delete", 10, false),
    ];
    let row_h = 42.0;
    let w = 248.0f32.min(area.width() - 24.0);
    let h = 56.0 + rows.len() as f32 * row_h + 8.0;
    // beside the finger, kept on screen
    let mut min = pos2(menu.at.x - w * 0.3, menu.at.y + 18.0);
    if min.y + h > area.max.y - 8.0 {
        min.y = (menu.at.y - h - 18.0).max(area.min.y + 8.0);
    }
    min.x = min.x.clamp(area.min.x + 12.0, area.max.x - 12.0 - w);
    let full = Rect::from_min_size(min, vec2(w, h));
    let s = 0.6 + 0.4 * k;
    let r = Rect::from_min_max(menu.at + (full.min - menu.at) * s, menu.at + (full.max - menu.at) * s);
    let mut act: Option<u8> = None;
    let mut close = false;
    egui::Area::new(egui::Id::unique("layer_menu_catch")).order(egui::Order::Foreground).fixed_pos(ctx.content_rect().min).show(&ctx, |ui| {
        let sr = ctx.content_rect();
        let (cr, resp) = ui.allocate_exact_size(sr.size(), Sense::click());
        ui.painter().rect_filled(cr, 0.0, Color32::from_black_alpha((90.0 * a) as u8));
        if resp.clicked() {
            close = true;
        }
    });
    egui::Area::new(egui::Id::unique("layer_menu")).order(egui::Order::Tooltip).fixed_pos(r.min).show(&ctx, |ui| {
        ui.multiply_opacity(a);
        let p = ui.painter();
        p.rect_filled(r.translate(vec2(0.0, 10.0)).expand(4.0), 16.0, Color32::from_black_alpha(80));
        p.rect(r, 14.0, RAISED2, Stroke::new(1.0, LINE), StrokeKind::Inside);
        let mut mu = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(6.0, 6.0))));
        mu.set_clip_rect(r);
        mu.spacing_mut().item_spacing.y = 0.0;
        // first row: the name, edited right here
        let (nr, _) = mu.allocate_exact_size(vec2(r.width() - 12.0, 50.0 * s), Sense::hover());
        mu.painter().rect_filled(Rect::from_center_size(pos2(nr.min.x + 14.0, nr.center().y), vec2(10.0, 10.0)), 2.0, super::label_color(&l));
        let mut name = menu.name.clone();
        let fr = Rect::from_min_max(pos2(nr.min.x + 28.0, nr.center().y - 17.0), pos2(nr.max.x - 4.0, nr.center().y + 17.0));
        mu.painter().rect(fr, 8.0, theme::DEEP, Stroke::new(1.0, LINE), StrokeKind::Inside);
        let te = ui::field_text(&mut mu, fr.shrink2(vec2(10.0, 0.0)), &mut name, "Layer name", theme::medium(15.0));
        if te.changed()
            && let Some(m) = &mut c.st.menu
        {
            m.name = name.clone();
        }
        if te.lost_focus() && !name.trim().is_empty() {
            act = Some(0);
        }
        mu.painter().hline(nr.x_range(), nr.max.y, Stroke::new(1.0, LINE));
        for (ic, label, id, on) in rows {
            let (rr, resp) = mu.allocate_exact_size(vec2(r.width() - 12.0, row_h * s), Sense::click());
            let press = crate::motion::press(&ctx, resp.id, resp.is_pointer_button_down_on());
            if resp.is_pointer_button_down_on() {
                mu.painter().rect_filled(theme::scaled(rr, press), 8.0, RAISED);
            }
            let col = if id == 10 { DANGER } else if on { theme::BRAND_TEXT } else { TEXT };
            let icon_r = Rect::from_center_size(pos2(rr.max.x - 20.0, rr.center().y), vec2(18.0, 18.0));
            ui::icon(mu.painter(), icon_r, ic, if id == 10 { DANGER } else { TEXT2 });
            mu.painter().text(pos2(rr.min.x + 12.0, rr.center().y), Align2::LEFT_CENTER, label, theme::body(15.0), col);
            if id == 6 || id == 9 {
                mu.painter().hline(rr.x_range(), rr.max.y, Stroke::new(1.0, LINE));
            }
            if resp.clicked() {
                act = Some(id);
            }
        }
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
    let cp = c.project.comp_mut();
    match act {
        Some(1) => {
            if let Some(l) = cp.layers.iter_mut().find(|l| l.id == id) {
                l.toggle_time_remap();
                if l.time_remap.is_some() && !c.st.expanded.contains(&id) {
                    c.st.expanded.push(id);
                }
            }
        }
        Some(2) => match cp.split_layer(id, t) {
            Some(n) => c.st.selected = Some(n),
            None => *c.out = Out::Toast("Move the playhead inside the layer to split it".into()),
        },
        Some(3) => c.st.selected = cp.duplicate_layer(id).or(Some(id)),
        Some(4) | Some(5) => {
            if !fit_layer(c.project, id, t, act == Some(5)) {
                *c.out = Out::Toast("This layer has no size to fit".into());
            }
        }
        Some(6) => cp.move_layer(id, false),
        Some(7) => cp.move_layer(id, true),
        Some(8) => {
            if let Some(l) = cp.layers.iter_mut().find(|l| l.id == id) {
                l.visible = !l.visible;
            }
        }
        Some(9) => {
            if let Some(l) = cp.layers.iter_mut().find(|l| l.id == id) {
                l.locked = !l.locked;
            }
        }
        Some(10) => {
            cp.layers.retain(|l| l.id != id);
            c.st.selected = None;
        }
        _ => {}
    }
    if close || act.is_some_and(|a| a != 0) {
        c.st.menu = None;
    }
}
