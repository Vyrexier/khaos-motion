//! A project's actions: hold a project (Home or Projects) or tap its ⋯ for a small sheet with
//! Open, Rename, Duplicate and Delete (Delete asks once more).
use crate::ui::{self, Icon, TOUCH};
use crate::MobileApp;
use egui::{Color32, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use km_engine::theme::{self, TEXT, TEXT2};
use crate::ui::{LINE, PANEL};

pub struct Actions {
    index: usize,
    /// the new name while renaming
    pub(crate) rename: Option<String>,
    confirm_delete: bool,
    opened: f64,
    pub(crate) closing: Option<f64>,
}

impl MobileApp {
    pub(crate) fn open_actions(&mut self, index: usize, now: f64) {
        self.actions = Some(Actions { index, rename: None, confirm_delete: false, opened: now, closing: None });
    }

    pub(crate) fn actions_ui(&mut self, ui: &mut egui::Ui, full: Rect, area: Rect, now: f64) {
        let Some(a) = &mut self.actions else { return };
        if a.index >= self.projects.len() {
            self.actions = None;
            return;
        }
        let ctx = ui.ctx().clone();
        let sid = egui::Id::unique("actions_sheet");
        let (k, drop) = crate::motion::sheet(&ctx, sid, a.opened, a.closing.is_some());
        if a.closing.is_some() && k < 0.02 {
            self.actions = None;
            return;
        }
        let dim = ui.interact(full, egui::Id::unique("act_dim"), Sense::click());
        let h = if a.rename.is_some() { 236.0 } else { 300.0 };
        ui.painter().rect_filled(full, 0.0, Color32::from_black_alpha((140.0 * (k - drop / h).clamp(0.0, 1.0)) as u8));
        let top = area.max.y - h * k + (1.0 - k) * crate::insets().1 + drop;
        let rect = Rect::from_min_max(pos2(area.min.x, top), pos2(area.max.x, full.max.y));
        ui.painter().rect(rect, egui::CornerRadius { nw: 16, ne: 16, sw: 0, se: 0 }, PANEL, Stroke::new(1.0, LINE), StrokeKind::Inside);
        ui.painter().rect_filled(Rect::from_center_size(pos2(rect.center().x, rect.min.y + 12.0), vec2(36.0, 4.0)), 2.0, ui::OFF);
        let _block = ui.interact(rect, egui::Id::unique("act_body"), Sense::click());
        if crate::motion::sheet_grab(ui, sid, Rect::from_min_size(rect.min, vec2(rect.width(), 30.0)), h) && a.closing.is_none() {
            a.closing = Some(now);
        }
        if dim.clicked() && a.closing.is_none() {
            a.closing = Some(now);
        }
        let body = Rect::from_min_max(pos2(rect.min.x + 20.0, rect.min.y + 26.0), pos2(rect.max.x - 20.0, rect.max.y));
        let mut su = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
        su.spacing_mut().item_spacing.y = 6.0;
        let w = body.width();
        let name = self.projects[a.index].name.clone();
        let mut act: Option<u8> = None;
        if let Some(new) = &mut a.rename {
            su.label(RichText::new("Rename").font(theme::medium(20.0)).color(TEXT));
            su.add_space(4.0);
            let resp = su.add_sized(vec2(w, 48.0), egui::TextEdit::singleline(new).font(theme::body(16.0)).margin(egui::Margin::symmetric(12, 12)));
            if a.closing.is_none() && !resp.has_focus() && (now - a.opened) < 10.0 && su.ctx().memory(|m| m.focused().is_none()) {
                resp.request_focus();
            }
            su.add_space(8.0);
            su.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let bw = (w - 10.0) / 2.0;
                if ui::button(ui, "Cancel", false, vec2(bw, 48.0), None).clicked() {
                    act = Some(9);
                }
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui::button(ui, "Save", true, vec2(bw, 48.0), None).clicked() || enter {
                    act = Some(10);
                }
            });
        } else {
            ui::text_fit(su.painter(), pos2(body.min.x, body.min.y + 12.0), &name, theme::medium(18.0), TEXT, w);
            su.add_space(30.0);
            let rows: [(Icon, &str, u8); 4] = [(Icon::Play, "Open", 0), (Icon::Text, "Rename", 1), (Icon::Copy, "Duplicate", 2), (Icon::Trash, if a.confirm_delete { "Delete: tap again, it can't be undone" } else { "Delete" }, 3)];
            for (ic, label, id) in rows {
                let (r, resp) = su.allocate_exact_size(vec2(w, TOUCH + 4.0), Sense::click());
                let danger = id == 3;
                let c = if danger && a.confirm_delete { Color32::from_rgb(0xFF, 0x6B, 0x6B) } else if danger { TEXT2 } else { TEXT };
                if resp.is_pointer_button_down_on() {
                    su.painter().rect_filled(r, ui::R, crate::ui::RAISED);
                }
                ui::icon(su.painter(), Rect::from_center_size(pos2(r.min.x + 14.0, r.center().y), vec2(20.0, 20.0)), ic, c);
                su.painter().text(pos2(r.min.x + 40.0, r.center().y), egui::Align2::LEFT_CENTER, label, theme::body(16.0), c);
                if resp.clicked() {
                    act = Some(id);
                }
            }
        }
        let i = a.index;
        match act {
            Some(0) => {
                a.closing = Some(now);
                self.open_project(i, now);
            }
            Some(1) => a.rename = Some(name),
            Some(2) => {
                a.closing = Some(now);
                let mut copy = self.projects[i].clone();
                copy.id = uuid::Uuid::new_v4();
                copy.name = format!("{} copy", copy.name);
                self.add_project(copy);
                self.toast("Duplicated", now);
            }
            Some(3) if !a.confirm_delete => a.confirm_delete = true,
            Some(3) => {
                self.projects.remove(i);
                self.actions = None;
                self.toast(format!("Deleted {name}"), now);
            }
            Some(9) => a.rename = None,
            Some(10) => {
                let new = a.rename.take().unwrap_or_default();
                let new = new.trim();
                if !new.is_empty() {
                    self.projects[i].name = new.to_owned();
                    self.edited.insert(self.projects[i].id, crate::unix_now());
                }
                a.closing = Some(now);
            }
            _ => {}
        }
    }
}
