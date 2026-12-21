//! Projects tab: search, sort chips, the list with a ⋯ menu, and how much room they take.
use super::PAD;
use crate::ui::{self, Icon, TOUCH};
use crate::{MobileApp, unix_now};
use egui::{Align2, Rect, RichText, Sense, Stroke, pos2, vec2};
use km_core::project::Project;
use km_engine::theme::{self, MUTED, TEXT, TEXT2};
use crate::ui::{LINE, PANEL};

fn size_kb(p: &Project) -> f64 {
    serde_json::to_vec(p).map(|v| v.len()).unwrap_or(0) as f64 / 1024.0
}

impl MobileApp {
    pub(crate) fn projects_screen(&mut self, ui: &mut egui::Ui, now: f64) {
        let age = self.enter_age(now);
        let q = self.search.trim().to_lowercase();
        let mut order: Vec<usize> = (0..self.projects.len()).filter(|i| q.is_empty() || self.projects[*i].name.to_lowercase().contains(&q)).collect();
        let edited = |p: &Project| self.edited.get(&p.id).copied().unwrap_or(0);
        match self.sort {
            0 => order.sort_by_key(|i| std::cmp::Reverse(edited(&self.projects[*i]))),
            1 => order.sort_by_key(|i| self.projects[*i].name.to_lowercase()),
            2 => order.sort_by(|a, b| size_kb(&self.projects[*b]).total_cmp(&size_kb(&self.projects[*a]))),
            _ => order.sort_by(|a, b| self.projects[*b].comp().duration.total_cmp(&self.projects[*a].comp().duration)),
        }
        let mut open = None;
        let mut action: Option<usize> = None;
        let stamp = unix_now();
        for &i in &order {
            self.ensure_cover(i);
        }
        egui::Frame::new().inner_margin(egui::Margin { left: PAD, right: PAD, top: 16, bottom: 0 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            Self::title_row(ui, "Projects", None);
            ui::search_field(ui, &mut self.search, "Search", TOUCH);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (k, label) in ["Recent", "Name", "Size", "Length"].iter().enumerate() {
                    if ui::chip(ui, label, self.sort == k).clicked() {
                        self.sort = k;
                    }
                }
            });
        });
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin { left: PAD, right: PAD, top: 0, bottom: 20 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let w = ui.available_width();
                for (k, &i) in order.iter().enumerate() {
                    let p = &self.projects[i];
                    let (row, resp) = ui.allocate_exact_size(vec2(w, 72.0), Sense::click());
                    let (y, a) = ui::card_motion(ui, egui::Id::unique(("plist", p.id)), k, age);
                    let r = row.translate(vec2(0.0, y));
                    let mut pa = ui.painter().with_clip_rect(ui.clip_rect());
                    pa.set_opacity(a);
                    if resp.is_pointer_button_down_on() {
                        pa.rect_filled(r, ui::R, crate::ui::RAISED);
                    }
                    pa.hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0, LINE));
                    let comp = p.comp();
                    ui::thumb_cover(&pa, Rect::from_min_size(pos2(r.min.x, r.center().y - 28.0), vec2(56.0, 56.0)), p, self.covers.get(&p.id), false);
                    let when = crate::ago_label(self.edited.get(&p.id).copied().unwrap_or(0), stamp);
                    let when_w = pa.layout_no_wrap(when.clone(), theme::body(12.0), TEXT2).size().x;
                    let x0 = r.min.x + 68.0;
                    let text_w = r.max.x - 36.0 - when_w - 12.0 - x0;
                    ui::text_fit(&pa, pos2(x0, r.center().y - 9.0), &p.name, theme::body(15.0), TEXT, text_w);
                    let meta = format!("{}×{} · {} fps · {}", comp.width, comp.height, comp.fps, crate::timecode(comp.duration, comp.fps));
                    ui::text_fit(&pa, pos2(x0, r.center().y + 11.0), &meta, theme::mono(11.0), MUTED, text_w);
                    pa.text(pos2(r.max.x - 40.0, r.center().y), Align2::RIGHT_CENTER, &when, theme::body(12.0), TEXT2);
                    // ⋯ menu
                    let more = Rect::from_center_size(pos2(r.max.x - 16.0, r.center().y), vec2(36.0, TOUCH));
                    let mresp = ui.interact(more, egui::Id::unique(("pmore", p.id)), Sense::click());
                    ui::icon(&pa, Rect::from_center_size(more.center(), vec2(20.0, 20.0)), Icon::More, MUTED);
                    if mresp.clicked() || resp.long_touched() || resp.secondary_clicked() {
                        action = Some(i);
                    } else if resp.clicked() {
                        open = Some(i);
                    }
                }
                if order.is_empty() {
                    ui.add_space(24.0);
                    ui.label(RichText::new(if q.is_empty() { "No projects yet" } else { "No project has that name" }).font(theme::body(14.0)).color(MUTED));
                }
                // room used, from the real files
                ui.add_space(16.0);
                let total: f64 = self.projects.iter().map(size_kb).sum();
                egui::Frame::new().fill(PANEL).corner_radius(10).inner_margin(egui::Margin::symmetric(16, 14)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("{} projects · {:.0} KB", self.projects.len(), total)).font(theme::body(14.0)).color(TEXT));
                    ui.label(RichText::new("Projects are saved automatically on this device").font(theme::body(12.0)).color(MUTED));
                });
            });
        });
        if let Some(i) = action {
            self.open_actions(i, now);
        }
        if let Some(i) = open {
            self.open_project(i, now);
        }
    }
}
