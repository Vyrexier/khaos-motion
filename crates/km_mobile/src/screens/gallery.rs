//! Gallery: the phone's photos and videos in a grid; a tap brings one into a project.
//! From Home it starts a new project the size of the clip; from the editor it adds a layer.
use super::PAD;
use crate::gallery::{self, Item, Msg, Worker};
use crate::ui::{self, Icon, TOUCH};
use crate::{MobileApp, Screen};
use egui::{Align2, Color32, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, pos2, vec2};
use km_core::project::{Comp, LayerKind, MediaKind, Project};
use km_engine::theme::{self, BRAND, MUTED, TEXT, TEXT2};
use std::collections::HashMap;
use std::path::PathBuf;

/// Where a picked file goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    NewProject,
    Layer(usize),
    /// in the place of this media item, in every layer that uses it
    Replace(usize, uuid::Uuid),
}

#[derive(Default)]
pub struct GalleryState {
    worker: Option<Worker>,
    items: Option<Result<Vec<Item>, String>>,
    thumbs: HashMap<usize, TextureHandle>,
    /// thumbnails asked for (or that failed), so a cell asks once
    asked_thumbs: std::collections::HashSet<usize>,
    /// 0 all, 1 videos, 2 photos
    filter: usize,
    /// the item being copied in
    busy: Option<usize>,
    /// the prompt was shown once; after that the button only asks again
    asked: bool,
}

impl MobileApp {
    pub(crate) fn open_gallery(&mut self, target: Target, now: f64) {
        self.gallery_target = target;
        if self.gallery.worker.is_none() || matches!(self.gallery.items, Some(Err(_))) || self.gallery.items.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|v| v.is_empty())) {
            self.gallery = GalleryState { asked: self.gallery.asked, ..Default::default() };
        }
        self.go(Screen::Gallery, now);
    }

    /// Back to where a photo or video was asked for, with none picked.
    pub(crate) fn leave_gallery(&mut self, now: f64) {
        let back = match self.gallery_target {
            Target::Layer(i) | Target::Replace(i, _) => Screen::Editor(i),
            Target::NewProject => Screen::Tabs(self.tab),
        };
        self.go(back, now);
    }

    pub(crate) fn gallery_screen(&mut self, ui: &mut egui::Ui, now: f64) {
        let ctx = ui.ctx().clone();
        let granted = gallery::granted();
        if granted && self.gallery.worker.is_none() {
            let w = Worker::new();
            w.list();
            self.gallery.worker = Some(w);
        }
        // results from the worker threads
        let mut imported = None;
        if let Some(w) = &self.gallery.worker {
            while let Ok(m) = w.rx.try_recv() {
                match m {
                    Msg::List(r) => self.gallery.items = Some(r),
                    Msg::Thumb(i, Some((size, px))) => {
                        let img = egui::ColorImage::from_rgba_unmultiplied(size, &px);
                        self.gallery.thumbs.insert(i, ctx.load_texture(format!("gal{i}"), img, egui::TextureOptions::LINEAR));
                    }
                    Msg::Thumb(_, None) => {}
                    Msg::Imported(r) => imported = Some(r),
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some(r) = imported {
            let item = self.gallery.busy.take().and_then(|i| self.gallery.items.as_ref().and_then(|r| r.as_ref().ok()).and_then(|v| v.get(i)).cloned());
            match (r, item) {
                (Ok(path), Some(item)) => self.place_media(path, &item, now),
                (Err(e), _) => self.toast(format!("Couldn't bring it in: {e}"), now),
                _ => {}
            }
            return;
        }

        egui::Frame::new().inner_margin(egui::Margin { left: 8, right: PAD, top: 4, bottom: 0 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_height(TOUCH + 8.0);
                if ui::icon_button(ui, Icon::Back, TEXT).clicked() {
                    self.leave_gallery(now);
                }
                let title = match self.gallery_target {
                    Target::Layer(_) => "Add media",
                    Target::Replace(..) => "Replace file",
                    Target::NewProject => "New from media",
                };
                ui.label(RichText::new(title).font(theme::medium(22.0)).color(TEXT));
            });
        });
        if !granted {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(PAD, 24)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                ui.label(RichText::new("Your photos and videos").font(theme::medium(20.0)).color(TEXT));
                ui.add(egui::Label::new(RichText::new("Khaos Motion needs to see them to put them in your project. Files you pick are copied into the app, the originals stay as they are").font(theme::body(14.0)).color(TEXT2)).wrap());
                if ui::button(ui, "Allow access", true, vec2(ui.available_width(), 52.0), None).clicked() {
                    gallery::request();
                    self.gallery.asked = true;
                }
                if self.gallery.asked {
                    ui.add(egui::Label::new(RichText::new("If nothing comes up, allow Photos and videos for Khaos Motion in the phone's Settings › Apps").font(theme::body(13.0)).color(MUTED)).wrap());
                }
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
            return;
        }
        egui::Frame::new().inner_margin(egui::Margin { left: PAD, right: PAD, top: 4, bottom: 8 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (k, l) in ["All", "Videos", "Photos"].iter().enumerate() {
                    if ui::chip(ui, l, self.gallery.filter == k).clicked() {
                        self.gallery.filter = k;
                    }
                }
            });
        });
        let items = match &self.gallery.items {
            None => {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| ui.add(egui::Spinner::new().size(28.0).color(BRAND)));
                return;
            }
            Some(Err(e)) => {
                let e = e.clone();
                egui::Frame::new().inner_margin(egui::Margin::symmetric(PAD, 12)).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(format!("Couldn't list the gallery: {e}")).font(theme::body(14.0)).color(TEXT2)).wrap());
                });
                return;
            }
            Some(Ok(v)) => v.clone(),
        };
        let shown: Vec<usize> = (0..items.len()).filter(|&i| match self.gallery.filter {
            1 => items[i].video,
            2 => !items[i].video,
            _ => true,
        }).collect();
        if shown.is_empty() {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(PAD, 12)).show(ui, |ui| {
                ui.label(RichText::new("Nothing here").font(theme::body(14.0)).color(MUTED));
            });
            return;
        }
        let gap = 3.0;
        let cols = ((ui.available_width() / 130.0).floor() as usize).max(3);
        let cell = (ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32;
        let mut pick = None;
        let busy = self.gallery.busy;
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, cell + gap, shown.len().div_ceil(cols), |ui, rows| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            for row in rows {
                ui.horizontal(|ui| {
                    for &i in shown.iter().skip(row * cols).take(cols) {
                        let (r, resp) = ui.allocate_exact_size(vec2(cell, cell), Sense::click());
                        let press = crate::motion::press(ui.ctx(), resp.id, resp.is_pointer_button_down_on());
                        let r = theme::scaled(r, press);
                        let p = ui.painter();
                        p.rect_filled(r, 2.0, crate::ui::RAISED);
                        if !self.gallery.thumbs.contains_key(&i)
                            && self.gallery.asked_thumbs.insert(i)
                            && let Some(w) = &self.gallery.worker
                        {
                            w.want_thumb(i, &items[i].uri, items[i].video);
                        }
                        if let Some(t) = self.gallery.thumbs.get(&i) {
                            // fill the square, cropping the long side
                            let [w, h] = t.resolution().map(|v| v as f32);
                            let (u, v) = if w > h { ((1.0 - h / w) / 2.0, 0.0) } else { (0.0, (1.0 - w / h) / 2.0) };
                            p.image(t.id(), r, Rect::from_min_max(pos2(u, v), pos2(1.0 - u, 1.0 - v)), Color32::WHITE);
                        } else {
                            ui::icon(p, Rect::from_center_size(r.center(), vec2(24.0, 24.0)), if items[i].video { Icon::Play } else { Icon::Image }, MUTED);
                        }
                        if items[i].video {
                            let d = items[i].duration;
                            let label = format!("{}:{:02}", (d / 60.0) as u32, (d % 60.0) as u32);
                            let g = p.layout_no_wrap(label, theme::mono(11.0), Color32::WHITE);
                            let pill = Rect::from_min_size(pos2(r.max.x - g.size().x - 12.0, r.max.y - 22.0), vec2(g.size().x + 8.0, 18.0));
                            p.rect_filled(pill, 4.0, Color32::from_black_alpha(160));
                            p.galley(pill.min + vec2(4.0, 2.0), g, Color32::WHITE);
                        }
                        if busy == Some(i) {
                            p.rect_filled(r, 2.0, Color32::from_black_alpha(140));
                            p.rect_stroke(r, 2.0, Stroke::new(2.0, BRAND), StrokeKind::Inside);
                            p.text(r.center(), Align2::CENTER_CENTER, "Adding…", theme::body(13.0), TEXT);
                            ui.ctx().request_repaint();
                        }
                        if resp.clicked() && busy.is_none() {
                            pick = Some(i);
                        }
                    }
                });
            }
        });
        if let (Some(i), Some(w)) = (pick, &self.gallery.worker) {
            self.gallery.busy = Some(i);
            w.import(items[i].clone(), self.data_dir.clone());
        }
    }

    /// A copied file becomes a layer: in a new project the size of the clip, or in the open one.
    fn place_media(&mut self, path: PathBuf, item: &Item, now: f64) {
        let kind = MediaKind::from_path(&path);
        let info = match km_engine::media::probe(&path, kind) {
            Ok(i) => Some(i),
            Err(e) => {
                self.toast(format!("Couldn't read {}: {e}", item.name), now);
                return;
            }
        };
        if let (Target::Replace(i, media), Some(info)) = (self.gallery_target, info) {
            let Some(p) = self.projects.get_mut(i) else { return };
            let was = p.clone();
            let said = match p.relink(media, path, info) {
                Ok(_) => {
                    crate::editor::remember(&mut self.edit, &was);
                    format!("Now it's {}", item.name)
                }
                Err(e) => format!("Couldn't use {}: {e}", item.name),
            };
            self.edit.look_for_missing();
            self.go(Screen::Editor(i), now);
            self.toast(said, now);
            return;
        }
        let name = std::path::Path::new(&item.name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Media".into());
        let i = match self.gallery_target {
            Target::Layer(i) if i < self.projects.len() => i,
            _ => {
                let even = |v: u32| (v.max(2) + 1) & !1;
                let (w, h, fps, dur) = match info {
                    Some(i) if i.width > 0 => (even(i.width), even(i.height), if i.fps > 0.0 { i.fps } else { crate::FPS[self.default_fps] as f64 }, if i.duration > 0.0 { i.duration } else { 5.0 }),
                    _ => (1080, 1920, crate::FPS[self.default_fps] as f64, 5.0),
                };
                let mut comp = Comp::new("Main", w, h, fps, dur);
                comp.background = [0, 0, 0];
                self.add_project(Project::new(&name, comp))
            }
        };
        let pr = &mut self.projects[i];
        if matches!(self.gallery_target, Target::Layer(_)) {
            crate::editor::remember(&mut self.edit, pr);
        }
        let id = pr.import(path);
        if let Some(m) = pr.media.iter_mut().find(|m| m.id == id) {
            m.info = info;
        }
        let comp = pr.comp_mut();
        let t0 = if matches!(self.gallery_target, Target::Layer(_)) { comp.snap(self.time) } else { 0.0 };
        let layer = comp.add_layer(LayerKind::Media { media: id }, &name);
        let dur = info.map(|i| i.duration).unwrap_or(0.0);
        let cd = comp.duration;
        if let Some(l) = comp.layers.iter_mut().find(|l| l.id == layer) {
            l.start = t0;
            l.end = if dur > 0.0 { t0 + dur } else { cd.max(t0 + 1.0) };
        }
        let new = !matches!(self.gallery_target, Target::Layer(_));
        if new {
            self.open_project(i, now);
        } else {
            self.go(Screen::Editor(i), now);
        }
        self.edit.selected = Some(layer);
        self.toast(format!("Added {}", item.name), now);
    }
}
