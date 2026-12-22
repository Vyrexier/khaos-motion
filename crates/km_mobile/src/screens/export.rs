//! Export: settings, then one frame rendered per screen update (the app stays responsive and
//! shows progress) into an MP4 (the phone's H.264 + AAC encoders, with the comp's sound), a GIF
//! or PNG frames. MP4 and GIF land in the phone's gallery (Movies / Pictures › Khaos Motion).
use crate::ui::{self, Icon};
use crate::{MobileApp, RESOLUTIONS, Screen};
use egui::{Align2, Rect, RichText, Sense, Stroke, pos2, vec2};
use km_engine::theme::{self, BRAND, MUTED, TEXT, TEXT2};
use crate::ui::{LINE, PANEL};
use std::path::PathBuf;

const FORMATS: [&str; 3] = ["MP4", "GIF", "PNG seq"];
const MP4: usize = 0;
const GIF: usize = 1;
/// GIFs stay small: at most this short side and frame rate
const GIF_SHORT: u32 = 480;
const GIF_FPS: f64 = 15.0;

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

impl ExportState {
    pub fn busy(&self) -> bool {
        self.job.as_ref().is_some_and(Job::running)
    }
}

/// Where the frames go.
enum Sink {
    Png(PathBuf),
    Gif(Box<image::codecs::gif::GifEncoder<std::fs::File>>, PathBuf),
    #[cfg(target_os = "android")]
    Mp4(Option<km_engine::encode_android::Mp4>, PathBuf),
}

struct Job {
    sink: Sink,
    frame: u64,
    total: u64,
    start: f64,
    /// comp frames per written frame (GIFs skip some), and the comp's frame rate
    step: u64,
    fps: f64,
    size: (u32, u32),
    error: Option<String>,
    /// where the finished file went
    done: Option<String>,
}

impl Job {
    fn running(&self) -> bool {
        self.done.is_none() && self.error.is_none()
    }

    /// Write one frame (RGBA at `size`).
    fn write(&mut self, img: image::RgbaImage) -> Result<(), String> {
        match &mut self.sink {
            Sink::Png(dir) => img.save(dir.join(format!("frame_{:05}.png", self.frame + 1))).map_err(|e| e.to_string()),
            Sink::Gif(enc, _) => {
                // each GIF frame lasts `step` comp frames
                let delay = image::Delay::from_numer_denom_ms((100_000.0 * self.step as f64) as u32, (self.fps * 100.0).round().max(1.0) as u32);
                enc.encode_frame(image::Frame::from_parts(img, 0, 0, delay)).map_err(|e| e.to_string())
            }
            #[cfg(target_os = "android")]
            Sink::Mp4(mp4, _) => mp4.as_mut().ok_or("the video was already closed")?.push(img.as_raw()),
        }
    }

    /// After the last frame: close the file and hand it to the gallery.
    fn finish(&mut self) -> Result<String, String> {
        match std::mem::replace(&mut self.sink, Sink::Png(PathBuf::new())) {
            Sink::Png(dir) => Ok(dir.display().to_string()),
            Sink::Gif(enc, path) => {
                drop(enc);
                crate::gallery::publish(&path, "image/gif", "Pictures/Khaos Motion")
            }
            #[cfg(target_os = "android")]
            Sink::Mp4(mp4, path) => {
                mp4.ok_or("the video was already closed")?.finish()?;
                let r = crate::gallery::publish(&path, "video/mp4", "Movies/Khaos Motion");
                // the copy in the gallery is the one kept
                if r.as_ref().is_ok_and(|w| !w.starts_with('/')) {
                    let _ = std::fs::remove_file(&path);
                }
                r
            }
        }
    }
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
    /// An MP4 for project `i`, with the comp's sound from `t0` for `frames` frames.
    #[cfg(target_os = "android")]
    fn mp4_sink(&mut self, i: usize, path: &std::path::Path, size: (u32, u32), t0: f64, frames: u64) -> Result<Sink, String> {
        use km_engine::audio;
        std::fs::create_dir_all(path.parent().unwrap_or(path)).map_err(|e| e.to_string())?;
        let project = &self.projects[i];
        let comp = project.comp();
        // every sound decoded (waits for any still being read), mixed for the span
        let a = self.audio.get_or_insert_with(audio::Audio::new);
        let paths: Vec<PathBuf> = project.media.iter().filter(|m| m.info.is_some_and(|i| i.has_audio)).map(|m| m.path.clone()).collect();
        a.ensure(&paths);
        let clips = audio::clips(comp, &project.comps, &project.media, &a.cache, &mut audio::fx_now);
        let sound = (!clips.is_empty()).then(|| {
            let mut pcm = vec![0.0f32; ((frames as f64 / comp.fps) * audio::RATE as f64) as usize * 2];
            audio::mix_into(&mut pcm, &clips, t0);
            pcm
        });
        let mp4 = km_engine::encode_android::Mp4::create(path, size.0, size.1, comp.fps, sound.as_deref())?;
        Ok(Sink::Mp4(Some(mp4), path.to_path_buf()))
    }

    #[cfg(not(target_os = "android"))]
    fn mp4_sink(&mut self, _i: usize, _path: &std::path::Path, _size: (u32, u32), _t0: f64, _frames: u64) -> Result<Sink, String> {
        Err("MP4 export uses the phone's encoder: export MP4 from the phone, or PNG / GIF here".into())
    }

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
        let gif = self.export.format == GIF;
        let short = if gif { Some(short.unwrap_or(GIF_SHORT).min(GIF_SHORT).min(comp.width.min(comp.height))) } else { short };
        // video encoders need even sizes
        let size = out_size(comp.width, comp.height, short);
        let size = (size.0.max(2) & !1, size.1.max(2) & !1);
        let step = if gif { (comp.fps / GIF_FPS).ceil().max(1.0) as u64 } else { 1 };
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
        ui::seg(&mut b, &FORMATS, &mut self.export.format, w, &|_| true);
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
                let fps = if gif { comp.fps / step as f64 } else { comp.fps };
                ui.label(RichText::new(format!("{} fps", (fps * 100.0).round() / 100.0)).font(theme::body(14.0)).color(TEXT2));
            });
            let to = match self.export.format {
                MP4 => "Gallery › Movies › Khaos Motion".to_owned(),
                GIF => "Gallery › Pictures › Khaos Motion".to_owned(),
                _ => self.data_dir.join("exports").display().to_string(),
            };
            ui::row(ui, "Save to", None, false, |ui| {
                ui::text_fit(ui.painter(), pos2(ui.max_rect().max.x - 220.0, ui.max_rect().center().y), &to, theme::body(12.0), TEXT2, 220.0);
            });
        });
        let note = match self.export.format {
            MP4 => "H.264 video with the comp's sound (AAC).",
            GIF => "GIFs are kept small: 480 px on the short side, up to 15 fps, no sound.",
            _ => "One PNG per frame, with transparency kept.",
        };
        b.label(RichText::new(note).font(theme::body(12.0)).color(MUTED));

        // footer: size estimate / progress, and the button
        let foot = Rect::from_min_max(pos2(area.min.x, area.max.y - foot_h), area.max);
        ui.painter().rect_filled(foot, 0.0, PANEL);
        ui.painter().hline(foot.x_range(), foot.min.y, Stroke::new(1.0, LINE));
        let inner = foot.shrink2(vec2(20.0, 14.0));
        let mut fui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(egui::Align::Center)));
        let running = self.export.job.as_ref().is_some_and(Job::running);
        let label = if running { "Stop" } else { "Export" };
        let clicked = ui::button(&mut fui, label, !running, vec2(132.0, 52.0), None).clicked();
        let p = ui.painter();
        match &self.export.job {
            Some(j) => {
                let kind = FORMATS[self.export.format];
                let (line1, line2) = match (&j.error, &j.done) {
                    (Some(e), _) => ("Export failed".to_owned(), e.clone()),
                    (None, Some(w)) => (format!("Done · {} frames", j.total), format!("Saved to {w}")),
                    (None, None) if j.frame >= j.total => ("Finishing…".to_owned(), format!("{} × {} {kind}", j.size.0, j.size.1)),
                    (None, None) => (format!("Frame {} of {}", j.frame + 1, j.total), format!("{} × {} {kind}", j.size.0, j.size.1)),
                };
                p.text(pos2(inner.min.x, inner.center().y - 12.0), Align2::LEFT_CENTER, line1, theme::mono(13.0), TEXT);
                ui::text_fit(p, pos2(inner.min.x, inner.center().y + 10.0), &line2, theme::body(12.0), MUTED, inner.width() - 150.0);
                let bar = Rect::from_min_size(pos2(foot.min.x, foot.min.y), vec2(foot.width() * (j.frame as f32 / j.total.max(1) as f32), 3.0));
                p.rect_filled(bar, 0.0, BRAND);
            }
            None => {
                let secs = frames as f64 / comp.fps;
                let (mb, line) = match self.export.format {
                    MP4 => ((size.0 as f64 * size.1 as f64 * comp.fps * 0.12).clamp(2e6, 40e6) * secs / 8.0 / 1_048_576.0, format!("MP4 · {} × {} · {}", size.0, size.1, crate::timecode(secs, comp.fps))),
                    GIF => (size.0 as f64 * size.1 as f64 * 0.25 / 1_048_576.0 * (frames / step) as f64, format!("GIF · {} × {} · {} frames", size.0, size.1, frames / step)),
                    _ => (size.0 as f64 * size.1 as f64 * 0.6 / 1_048_576.0 * frames as f64, format!("PNG · {} × {} · {} files", size.0, size.1, frames)),
                };
                p.text(pos2(inner.min.x, inner.center().y - 10.0), Align2::LEFT_CENTER, format!("≈ {mb:.0} MB"), theme::mono(13.0), TEXT);
                p.text(pos2(inner.min.x, inner.center().y + 10.0), Align2::LEFT_CENTER, line, theme::body(12.0), MUTED);
            }
        }
        if clicked {
            if running {
                self.export.job = None;
            } else {
                let stamp = crate::unix_now();
                let base = self.data_dir.join("exports");
                let name = format!("{}_{}", safe_name(&project.name), stamp);
                let sink = match self.export.format {
                    MP4 => self.mp4_sink(i, &base.join(format!("{name}.mp4")), size, t0, frames),
                    GIF => std::fs::create_dir_all(&base).map_err(|e| e.to_string()).and_then(|_| {
                        let path = base.join(format!("{name}.gif"));
                        let file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
                        let mut enc = image::codecs::gif::GifEncoder::new_with_speed(file, 10);
                        enc.set_repeat(image::codecs::gif::Repeat::Infinite).map_err(|e| e.to_string())?;
                        Ok(Sink::Gif(Box::new(enc), path))
                    }),
                    _ => {
                        let dir = base.join(&name);
                        std::fs::create_dir_all(&dir).map(|_| Sink::Png(dir)).map_err(|e| e.to_string())
                    }
                };
                let (sink, error) = match sink {
                    Ok(s) => (s, None),
                    Err(e) => (Sink::Png(PathBuf::new()), Some(e)),
                };
                self.export.job = Some(Job { sink, frame: 0, total: frames.div_ceil(step), start: t0, step, fps: comp.fps, size, error, done: None });
            }
        }
        // one frame per update while running
        let project = &self.projects[i];
        if let Some(j) = &mut self.export.job
            && j.running()
        {
            if j.frame >= j.total {
                match j.finish() {
                    Ok(w) => j.done = Some(w),
                    Err(e) => j.error = Some(e),
                }
            } else {
                match (self.renderer.as_mut(), frame.wgpu_render_state()) {
                    (Some(r), Some(rs)) => {
                        let t = j.start + (j.frame * j.step) as f64 / comp.fps;
                        // MP4 and GIF have no transparency: the comp's background shows
                        let transparent = matches!(j.sink, Sink::Png(_));
                        let rgba = r.render_to_cpu(rs, &comp, &project.comps, &project.media, t, transparent);
                        let written = image::RgbaImage::from_raw(comp.width, comp.height, rgba)
                            .ok_or_else(|| "the frame came back the wrong size".to_owned())
                            .map(|img| if (comp.width, comp.height) == j.size { img } else { image::imageops::resize(&img, j.size.0, j.size.1, image::imageops::FilterType::Triangle) })
                            .and_then(|img| j.write(img));
                        match written {
                            Ok(()) => j.frame += 1,
                            Err(e) => j.error = Some(e),
                        }
                    }
                    _ => j.error = Some("no GPU to render with".into()),
                }
            }
            ui.ctx().request_repaint();
        }
        if back {
            self.leave_export(i, now);
        }
    }

    /// Back to the editor; an export still running stops.
    pub(crate) fn leave_export(&mut self, i: usize, now: f64) {
        self.export.job = None;
        self.go(Screen::Editor(i), now);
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
