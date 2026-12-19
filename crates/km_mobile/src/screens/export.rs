//! Export: settings, then a PNG sequence rendered one frame per screen update (the app stays
//! responsive and shows progress). Video formats wait for Android's encoder (MediaCodec, M3).
use crate::ui::{self, Icon};
use crate::{MobileApp, RESOLUTIONS, Screen};
use egui::{Align2, Rect, RichText, Sense, Stroke, pos2, vec2};
use km_engine::theme::{self, BRAND, LINE, MUTED, PANEL, TEXT, TEXT2};
use std::path::PathBuf;

const FORMATS: [&str; 4] = ["PNG seq", "MP4", "MOV", "GIF"];

pub struct ExportState {
    format: usize,
    /// index into RESOLUTIONS, or RESOLUTIONS.len() = the comp's own size
    res: usize,
    work_area: bool,
    job: Option<Job>,
}

impl Default for ExportState {
    fn default() -> Self {
        ExportState { format: 0, res: RESOLUTIONS.len(), work_area: false, job: None }
    }
}

struct Job {
    dir: PathBuf,
    frame: u64,
    total: u64,
    start: f64,
    size: (u32, u32),
    error: Option<String>,
}

/// Output size: the comp scaled so its short side is `short` (even numbers).
fn out_size(w: u32, h: u32, short: Option<u32>) -> (u32, u32) {
    match short {
        None => (w, h),
        Some(s) => {
            let k = s as f64 / w.min(h) as f64;
            let even = |v: f64| ((v / 2.0).round() as u32 * 2).max(2);
            (even(w as f64 * k), even(h as f64 * k))
        }
    }
}

fn safe_name(s: &str) -> String {
    let n: String = s.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    if n.is_empty() { "export".into() } else { n }
}

impl MobileApp {
    pub(crate) fn export_screen(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame, i: usize, now: f64) {
        let Some(project) = self.projects.get(i) else { return };
        let comp = project.comp().clone();
        let area = ui.max_rect();
        // header
        let mut back = false;
        ui.horizontal(|ui| {
            ui.set_height(52.0);
            ui.add_space(6.0);
            back = ui::icon_button(ui, Icon::Back, TEXT2).clicked();
            ui.label(RichText::new("Export").font(theme::medium(20.0)).color(TEXT));
        });
        let (t0, t1) = if self.export.work_area { comp.work() } else { (0.0, comp.duration) };
        let frames = ((t1 - t0) * comp.fps).round().max(1.0) as u64;
        let short = RESOLUTIONS.get(self.export.res).map(|r| r.1);
        let size = out_size(comp.width, comp.height, short);
        let foot_h = 90.0;
        let body = Rect::from_min_max(pos2(area.min.x + 20.0, area.min.y + 60.0), pos2(area.max.x - 20.0, area.max.y - foot_h));
        let mut b = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
        b.spacing_mut().item_spacing.y = 8.0;
        let w = body.width();
        b.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(72.0, 128.0), Sense::hover());
            ui::thumb(ui.painter(), r, project, false);
            ui.vertical(|ui| {
                ui.add_space(36.0);
                ui.label(RichText::new(&project.name).font(theme::medium(17.0)).color(TEXT));
                ui.label(RichText::new(format!("{} · {}\n{} frames", comp.name, crate::timecode(t1 - t0, comp.fps), frames)).font(theme::mono(12.0)).color(TEXT2));
            });
        });
        b.add_space(8.0);
        ui::caption(&mut b, "Format");
        ui::seg(&mut b, &FORMATS, &mut self.export.format, w, &|k| k == 0);
        ui::caption(&mut b, "Resolution");
        let mut labels: Vec<&str> = RESOLUTIONS.iter().map(|r| r.0).collect();
        labels.push("Comp");
        ui::seg(&mut b, &labels, &mut self.export.res, w, &|_| true);
        b.add_space(6.0);
        ui::group(&mut b, "Output", |ui| {
            ui::row(ui, "Work area only", Some(&format!("{} – {}", crate::timecode(comp.work().0, comp.fps), crate::timecode(comp.work().1, comp.fps))), true, |ui| {
                ui::toggle(ui, &mut self.export.work_area);
            });
            ui::row(ui, "Frame rate", None, false, |ui| {
                ui.label(RichText::new(format!("{} fps", comp.fps)).font(theme::body(14.0)).color(TEXT2));
            });
            ui::row(ui, "Save to", None, false, |ui| {
                ui::text_fit(ui.painter(), pos2(ui.max_rect().max.x - 200.0, ui.max_rect().center().y), &self.data_dir.join("exports").display().to_string(), theme::body(12.0), TEXT2, 200.0);
            });
        });
        b.label(RichText::new("MP4, MOV and GIF need the phone's video encoder: they arrive with media support (M3).").font(theme::body(12.0)).color(MUTED));

        // footer: size estimate / progress, and the button
        let foot = Rect::from_min_max(pos2(area.min.x, area.max.y - foot_h), area.max);
        ui.painter().rect_filled(foot, 0.0, PANEL);
        ui.painter().hline(foot.x_range(), foot.min.y, Stroke::new(1.0, LINE));
        let inner = foot.shrink2(vec2(20.0, 14.0));
        let mut fui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(egui::Align::Center)));
        let running = self.export.job.as_ref().is_some_and(|j| j.frame < j.total && j.error.is_none());
        let label = if running { "Stop" } else { "Export" };
        let clicked = ui::button(&mut fui, label, !running, vec2(132.0, 52.0), None).clicked();
        let p = ui.painter();
        match &self.export.job {
            Some(j) => {
                let (line1, line2) = match &j.error {
                    Some(e) => ("Export failed".to_owned(), e.clone()),
                    None if j.frame >= j.total => (format!("Done · {} frames", j.total), j.dir.display().to_string()),
                    None => (format!("Frame {} of {}", j.frame + 1, j.total), format!("{} × {} PNG", j.size.0, j.size.1)),
                };
                p.text(pos2(inner.min.x, inner.center().y - 12.0), Align2::LEFT_CENTER, line1, theme::mono(13.0), TEXT);
                ui::text_fit(p, pos2(inner.min.x, inner.center().y + 10.0), &line2, theme::body(12.0), MUTED, inner.width() - 150.0);
                let bar = Rect::from_min_size(pos2(foot.min.x, foot.min.y), vec2(foot.width() * (j.frame as f32 / j.total.max(1) as f32), 3.0));
                p.rect_filled(bar, 0.0, BRAND);
            }
            None => {
                let mb = (size.0 as f64 * size.1 as f64 * 0.6 / 1_048_576.0) * frames as f64;
                p.text(pos2(inner.min.x, inner.center().y - 10.0), Align2::LEFT_CENTER, format!("≈ {mb:.0} MB"), theme::mono(13.0), TEXT);
                p.text(pos2(inner.min.x, inner.center().y + 10.0), Align2::LEFT_CENTER, format!("PNG · {} × {} · {} files", size.0, size.1, frames), theme::body(12.0), MUTED);
            }
        }
        if clicked {
            if running {
                self.export.job = None;
            } else {
                let stamp = crate::unix_now();
                let dir = self.data_dir.join("exports").join(format!("{}_{}", safe_name(&project.name), stamp));
                let error = std::fs::create_dir_all(&dir).err().map(|e| e.to_string());
                self.export.job = Some(Job { dir, frame: 0, total: frames, start: t0, size, error });
            }
        }
        // one frame per update while running
        if let Some(j) = &mut self.export.job
            && j.frame < j.total
            && j.error.is_none()
        {
            match (self.renderer.as_mut(), frame.wgpu_render_state()) {
                (Some(r), Some(rs)) => {
                    let t = j.start + j.frame as f64 / comp.fps;
                    let rgba = r.render_to_cpu(rs, &comp, &project.comps, &project.media, t, false);
                    let saved = image::RgbaImage::from_raw(comp.width, comp.height, rgba)
                        .ok_or_else(|| "the frame came back the wrong size".to_owned())
                        .map(|img| if (comp.width, comp.height) == j.size { img } else { image::imageops::resize(&img, j.size.0, j.size.1, image::imageops::FilterType::Triangle) })
                        .and_then(|img| img.save(j.dir.join(format!("frame_{:05}.png", j.frame + 1))).map_err(|e| e.to_string()));
                    match saved {
                        Ok(()) => j.frame += 1,
                        Err(e) => j.error = Some(e),
                    }
                }
                _ => j.error = Some("no GPU to render with".into()),
            }
            ui.ctx().request_repaint();
        }
        if back {
            self.export.job = None;
            self.go(Screen::Editor(i), now);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn output_sizes() {
        assert_eq!(super::out_size(1080, 1920, None), (1080, 1920));
        assert_eq!(super::out_size(1080, 1920, Some(720)), (720, 1280));
        assert_eq!(super::out_size(1920, 1080, Some(2160)), (3840, 2160));
        assert_eq!(super::safe_name("Gyro edit: v2"), "Gyro_edit__v2");
    }
}
