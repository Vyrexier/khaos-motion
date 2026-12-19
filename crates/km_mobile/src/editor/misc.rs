//! The two small panels: Project (comps and media of the file, like the desktop's Project
//! panel) and Audio (layers with sound: speaker and level).
use super::Ctx;
use crate::ui::{self, Icon};
use egui::{Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use km_core::project::LayerKind;
use km_engine::theme::{self, LINE, MUTED, TEXT, TEXT2};

fn list_row(ui: &mut Ui, ic: Icon, name: &str, meta: &str, on: bool) -> egui::Response {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(r, 0.0, theme::SELECTED);
    }
    ui::icon(p, Rect::from_center_size(pos2(r.min.x + 24.0, r.center().y), vec2(16.0, 16.0)), ic, TEXT2);
    ui::text_fit(p, pos2(r.min.x + 42.0, r.center().y), name, theme::body(13.0), TEXT, w - 150.0);
    p.text(pos2(r.max.x - 12.0, r.center().y), egui::Align2::RIGHT_CENTER, meta, theme::mono(11.0), MUTED);
    p.hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0, LINE));
    resp
}

pub fn project(ui: &mut Ui, r: Rect, c: &mut Ctx) {
    ui.painter().rect_filled(r, 0.0, theme::BG);
    egui::ScrollArea::vertical().id_salt("project_panel").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let main = c.project.comp().id;
        for comp in &c.project.comps {
            list_row(ui, Icon::Projects, &comp.name, &format!("{}×{} · {}", comp.width, comp.height, crate::timecode(comp.duration, comp.fps)), comp.id == main);
        }
        for m in &c.project.media {
            let name = m.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "media".into());
            list_row(ui, Icon::Image, &name, "", false);
        }
        if c.project.media.is_empty() {
            ui.add_space(12.0);
            egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 0)).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new("No pictures, video or sound in this file yet (M3)").font(theme::body(12.0)).color(MUTED)).wrap());
            });
        }
    });
}

pub fn audio(ui: &mut Ui, r: Rect, c: &mut Ctx) {
    ui.painter().rect_filled(r, 0.0, theme::BG);
    let t = c.t;
    egui::ScrollArea::vertical().id_salt("audio_panel").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        // preview sound for the whole comp
        let (hr, _) = ui.allocate_exact_size(vec2(w, 46.0), Sense::hover());
        ui.painter().text(pos2(hr.min.x + 16.0, hr.center().y), egui::Align2::LEFT_CENTER, "Preview sound", theme::body(14.0), TEXT);
        let mut on = !c.st.muted;
        let mut tu = ui.new_child(egui::UiBuilder::new().max_rect(hr.shrink2(vec2(10.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        if ui::toggle(&mut tu, &mut on) {
            c.st.muted = !on;
        }
        ui.painter().hline(hr.x_range(), hr.max.y - 0.5, Stroke::new(1.0, LINE));
        let mut any = false;
        for l in c.project.comp_mut().layers.iter_mut().filter(|l| l.audio_only || matches!(l.kind, LayerKind::Media { .. })) {
            any = true;
            let (row, _) = ui.allocate_exact_size(vec2(w, 46.0), Sense::hover());
            let mut ru = ui.new_child(egui::UiBuilder::new().max_rect(row.shrink2(vec2(8.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
            if ui::icon_button_sized(&mut ru, if l.audio_on { Icon::Speaker } else { Icon::Mute }, if l.audio_on { TEXT2 } else { MUTED }, vec2(40.0, 44.0), 18.0).clicked() {
                l.audio_on = !l.audio_on;
            }
            ru.label(RichText::new(&l.name).font(theme::body(13.0)).color(TEXT));
            ru.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut db = l.audio_levels[0].value_at(t);
                if ui::drag_number(ui, &mut db, 0.1, 1, " dB", Some((-60.0, 12.0))).changed() {
                    for ch in l.audio_levels.iter_mut() {
                        ch.set_at(t, db);
                    }
                }
            });
            ui.painter().hline(row.x_range(), row.max.y - 0.5, Stroke::new(1.0, LINE));
        }
        if !any {
            ui.add_space(12.0);
            egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 0)).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new("No sound in this project yet: video and music come with media support (M3)").font(theme::body(12.0)).color(MUTED)).wrap());
            });
        }
    });
}
