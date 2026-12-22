//! New project: a sheet that slides up over the dimmed screen; Create opens the editor.
use crate::ui::{self, Icon, R, TOUCH};
use crate::{ASPECTS, BACKGROUNDS, FPS, MobileApp, RESOLUTIONS, frame_size};
use egui::{Align2, Color32, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use km_core::project::{Comp, Project};
use km_engine::theme::{self, BRAND_LINE, BRAND_TEXT, MUTED, TEXT, TEXT2};
use crate::ui::{LINE, PANEL, RAISED};

pub struct Sheet {
    name: String,
    aspect: usize,
    custom: (u32, u32),
    res: usize,
    /// index into FPS, or FPS.len() for a custom rate
    fps: usize,
    custom_fps: f64,
    bg: usize,
    opened: f64,
    pub(crate) closing: Option<f64>,
}

impl MobileApp {
    pub(crate) fn open_sheet(&mut self, now: f64, aspect: usize) {
        let n = self.projects.len() + 1;
        self.sheet = Some(Sheet { name: format!("Untitled {n}"), aspect, custom: (1080, 1080), res: 1, fps: self.default_fps, custom_fps: 30.0, bg: 0, opened: now, closing: None });
    }

    pub(crate) fn sheet_ui(&mut self, ui: &mut egui::Ui, full: Rect, area: Rect, now: f64) {
        let Some(sheet) = &mut self.sheet else { return };
        let ctx = ui.ctx().clone();
        let sid = egui::Id::unique("new_sheet");
        let (k, drop) = crate::motion::sheet(&ctx, sid, sheet.opened, sheet.closing.is_some());
        if sheet.closing.is_some() && k < 0.02 {
            self.sheet = None;
            return;
        }
        let dim = ui.interact(full, egui::Id::unique("sheet_dim"), Sense::click());
        let h = (area.height() * 0.9).min(720.0);
        let shade = (k - drop / h).clamp(0.0, 1.0);
        ui.painter().rect_filled(full, 0.0, Color32::from_black_alpha((140.0 * shade) as u8));
        let top = area.max.y - h * k + (1.0 - k) * crate::insets().1 + drop;
        let rect = Rect::from_min_max(pos2(area.min.x, top), pos2(area.max.x, full.max.y));
        ui.painter().rect(rect, egui::CornerRadius { nw: 16, ne: 16, sw: 0, se: 0 }, PANEL, Stroke::new(1.0, LINE), StrokeKind::Inside);
        ui.painter().rect_filled(Rect::from_center_size(pos2(rect.center().x, rect.min.y + 12.0), vec2(36.0, 4.0)), 2.0, ui::OFF);
        let _block = ui.interact(rect, egui::Id::unique("sheet_body"), Sense::click());
        if crate::motion::sheet_grab(ui, sid, Rect::from_min_size(rect.min, vec2(rect.width(), 40.0)), h) && sheet.closing.is_none() {
            sheet.closing = Some(now);
        }
        if dim.clicked() && sheet.closing.is_none() {
            sheet.closing = Some(now);
        }
        let body = Rect::from_min_max(pos2(rect.min.x + 20.0, rect.min.y + 24.0), pos2(rect.max.x - 20.0, area.max.y - 20.0));
        let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
        sui.spacing_mut().item_spacing.y = 8.0;
        let w = body.width();
        sui.horizontal(|ui| {
            ui.label(RichText::new("New project").font(theme::medium(22.0)).color(TEXT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui::icon_button(ui, Icon::Close, TEXT2).clicked() {
                    sheet.closing = Some(now);
                }
            });
        });
        ui::caption(&mut sui, "Name");
        egui::Frame::new().fill(RAISED).corner_radius(R).stroke(Stroke::new(1.0, LINE)).inner_margin(egui::Margin::symmetric(12, 10)).show(&mut sui, |ui| {
            ui.add(egui::TextEdit::singleline(&mut sheet.name).frame(egui::Frame::NONE).font(theme::body(16.0)).desired_width(f32::INFINITY));
        });
        sui.add_space(6.0);
        ui::caption(&mut sui, "Aspect");
        let tw = (w - 16.0) / 3.0;
        for row in ASPECTS.chunks(3).enumerate() {
            sui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (j, (label, ratio)) in row.1.iter().enumerate() {
                    let k = row.0 * 3 + j;
                    if aspect_tile(ui, label, ratio.map(|(a, b)| a as f32 / b as f32), sheet.aspect == k, tw).clicked() {
                        sheet.aspect = k;
                    }
                }
            });
        }
        let (fw, fh) = match ASPECTS[sheet.aspect].1 {
            Some(a) => frame_size(a, RESOLUTIONS[sheet.res].1),
            None => sheet.custom,
        };
        sui.add_space(6.0);
        if ASPECTS[sheet.aspect].1.is_none() {
            ui::caption(&mut sui, "Size");
            sui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut sheet.custom.0).range(16..=8192).suffix(" w"));
                ui.add(egui::DragValue::new(&mut sheet.custom.1).range(16..=8192).suffix(" h"));
            });
        } else {
            ui::caption(&mut sui, "Resolution");
            let labels: Vec<&str> = RESOLUTIONS.iter().map(|r| r.0).collect();
            ui::seg(&mut sui, &labels, &mut sheet.res, w, &|_| true);
        }
        sui.add_space(6.0);
        ui::caption(&mut sui, "Frame rate");
        let fps_labels = ["24", "30", "60", "Custom"];
        ui::seg(&mut sui, &fps_labels, &mut sheet.fps, w, &|_| true);
        if sheet.fps == FPS.len() {
            sui.horizontal(|ui| {
                ui.label(RichText::new("Frames per second").font(theme::body(14.0)).color(TEXT2));
                ui.add(egui::DragValue::new(&mut sheet.custom_fps).range(1.0..=240.0).speed(0.1).max_decimals(3).suffix(" fps"));
            });
        }
        sui.add_space(6.0);
        ui::caption(&mut sui, "Background");
        sui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for (k, (name, rgb)) in BACKGROUNDS.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(TOUCH, TOUCH), Sense::click());
                let on = sheet.bg == k;
                ui.painter().rect(r, R, Color32::from_rgb(rgb[0], rgb[1], rgb[2]), Stroke::new(1.0, Color32::from_white_alpha(36)), StrokeKind::Inside);
                if on {
                    ui.painter().rect_stroke(r.expand(3.0), R + 2, Stroke::new(2.0, BRAND_LINE), StrokeKind::Outside);
                }
                if resp.on_hover_text(*name).clicked() {
                    sheet.bg = k;
                }
            }
        });
        // summary and Create at the bottom of the sheet
        let fps = FPS.get(sheet.fps).map(|f| *f as f64).unwrap_or(sheet.custom_fps.clamp(1.0, 240.0));
        let foot = Rect::from_min_max(pos2(body.min.x, body.max.y - 52.0), body.max);
        let mut fui = ui.new_child(egui::UiBuilder::new().max_rect(foot).layout(egui::Layout::right_to_left(egui::Align::Center)));
        let create = ui::button(&mut fui, "Create", true, vec2(120.0, 52.0), None).clicked();
        ui.painter().text(pos2(foot.min.x, foot.center().y - 9.0), Align2::LEFT_CENTER, format!("{fw} × {fh}"), theme::mono(12.0), TEXT2);
        ui.painter().text(pos2(foot.min.x, foot.center().y + 9.0), Align2::LEFT_CENTER, format!("{fps} fps · {}", BACKGROUNDS[sheet.bg].0.to_lowercase()), theme::mono(12.0), TEXT2);
        if create && sheet.closing.is_none() {
            let mut comp = Comp::new("Main", fw, fh, fps, 5.0);
            comp.background = BACKGROUNDS[sheet.bg].1;
            let name = if sheet.name.trim().is_empty() { "Untitled".to_owned() } else { sheet.name.trim().to_owned() };
            sheet.closing = Some(now);
            let i = self.add_project(Project::new(&name, comp));
            self.open_project(i, now);
        }
    }
}

/// Aspect tile: the frame drawn in its own shape over its label.
fn aspect_tile(ui: &mut egui::Ui, label: &str, ratio: Option<f32>, on: bool, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 64.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, R, if on { crate::ui::SELECTED } else { RAISED });
    if on {
        p.rect_stroke(rect, R, Stroke::new(1.0, BRAND_LINE), StrokeKind::Inside);
    }
    let c = if on { BRAND_TEXT } else { TEXT2 };
    let area = Rect::from_center_size(pos2(rect.center().x, rect.min.y + 24.0), vec2(26.0, 26.0));
    match ratio {
        Some(a) => {
            let f = if a >= 1.0 { vec2(26.0, 26.0 / a) } else { vec2(26.0 * a, 26.0) };
            p.rect_stroke(Rect::from_center_size(area.center(), f), 3.0, Stroke::new(1.6, c), StrokeKind::Middle);
        }
        None => ui::icon(p, area, Icon::Maximize, c),
    }
    p.text(pos2(rect.center().x, rect.max.y - 12.0), Align2::CENTER_CENTER, label, theme::body(12.0), if on { BRAND_TEXT } else { MUTED });
    resp
}
