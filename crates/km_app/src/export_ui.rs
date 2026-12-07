//! Export dialog and Render Queue panel (Vault: 71 - Export & Render Queue).
use crate::app::Action;
use crate::queue::Shared;
use crate::theme::{self, BRAND_LINE, MUTED, RAISED, TEXT, TEXT2};
use crate::widgets::{self, dialog_button, hot_value};
use egui::{Align2, RichText, Sense, vec2};
use km_core::export::{Container, ExportSettings, Preset, Rate, builtin_presets};
use km_core::project::Comp;
use km_core::queue::Status;
use km_core::settings::Render;
use std::path::{Path, PathBuf};

/// The Export dialog's state.
pub struct ExportForm {
    pub settings: ExportSettings,
    pub preset: String,
    pub output: PathBuf,
    pub new_preset: String,
    /// changing a Render Queue item instead of adding a new one
    pub editing: Option<uuid::Uuid>,
}

pub enum FormResult {
    Cancel,
    Render,
    Queue,
    Save,
}

/// Output path with the right extension for the settings (`name_00000.png` for a sequence).
pub fn output_for(dir: &Path, stem: &str, s: &ExportSettings) -> PathBuf {
    if s.container == Container::PngSequence { dir.join(format!("{stem}_00000.png")) } else { dir.join(format!("{stem}.{}", s.container.extension())) }
}

fn stem_of(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().trim_end_matches("_00000").to_owned()).unwrap_or_else(|| "export".into())
}

fn label(ui: &mut egui::Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(104.0, 20.0), Sense::hover());
    ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, text, theme::body(12.0), TEXT2);
}

pub fn export_form(ui: &mut egui::Ui, form: &mut ExportForm, render: &mut Render, comp: &Comp) -> Option<FormResult> {
    let mut result = None;
    ui.set_width(560.0);
    ui.label(RichText::new(if form.editing.is_some() { "Output Module" } else { "Export" }).font(theme::medium(13.0)).color(TEXT));
    ui.add_space(12.0);
    let before = form.settings.clone();
    let presets: Vec<(Preset, bool)> = builtin_presets().into_iter().map(|p| (p, true)).chain(render.presets.iter().cloned().map(|p| (p, false))).collect();
    let edited = presets.iter().find(|(p, _)| p.name == form.preset).is_some_and(|(p, _)| p.settings != form.settings);
    egui::Grid::new("export").num_columns(2).spacing(vec2(12.0, 8.0)).show(ui, |ui| {
        label(ui, "Preset:");
        ui.horizontal(|ui| {
            let shown = if edited { format!("{} (edited)", form.preset) } else { form.preset.clone() };
            egui::ComboBox::from_id_salt("preset").selected_text(RichText::new(shown).font(theme::body(12.0))).width(300.0).show_ui(ui, |ui| {
                for (k, (p, builtin)) in presets.iter().enumerate() {
                    if k > 0 && !builtin && presets[k - 1].1 {
                        ui.separator();
                    }
                    if ui.selectable_label(p.name == form.preset && !edited, &p.name).clicked() {
                        form.preset = p.name.clone();
                        form.settings = p.settings.clone();
                    }
                }
            });
            if render.presets.iter().any(|p| p.name == form.preset) && ui.button("Delete").on_hover_text("Delete this preset of yours").clicked() {
                render.presets.retain(|p| p.name != form.preset);
            }
        });
        ui.end_row();

        let s = &mut form.settings;
        label(ui, "Format:");
        ui.horizontal(|ui| {
            for c in Container::ALL {
                if theme::segment(ui, s.container == c, c.label()).clicked() {
                    s.container = c;
                }
            }
        });
        ui.end_row();

        label(ui, "Codec:");
        ui.horizontal(|ui| {
            for c in s.container.codecs() {
                if theme::segment(ui, s.codec == *c, c.label()).clicked() {
                    s.codec = *c;
                }
            }
        });
        ui.end_row();

        if s.codec.has_rate() {
            label(ui, "Bitrate:");
            ui.horizontal(|ui| {
                for r in Rate::ALL {
                    if theme::segment(ui, s.rate == r, r.label()).on_hover_text(match r {
                        Rate::Quality => "Keeps a look and lets the file size follow (best for uploads)",
                        Rate::Vbr => "Average bitrate: size you can predict, quality where it's needed",
                        Rate::Cbr => "Same bitrate all the way (streaming, some platforms)",
                    }).clicked() {
                        s.rate = r;
                    }
                }
                ui.add_space(8.0);
                if s.rate == Rate::Quality {
                    let mut q = s.quality as f64;
                    if widgets::slider(ui, &mut q, 1.0..=100.0, 1.0, 0, "") {
                        s.quality = q.round() as u8;
                    }
                } else {
                    hot_value(ui, "mbps", &mut s.bitrate_mbps, 0.1, 1, " Mbps");
                }
            });
            ui.end_row();
        }

        label(ui, "Size:");
        ui.horizontal(|ui| {
            for pct in [100.0, 75.0, 50.0, 25.0] {
                if theme::segment(ui, s.size.is_none() && s.scale_percent == pct, &format!("{pct:.0}%")).clicked() {
                    s.size = None;
                    s.scale_percent = pct;
                }
            }
            if theme::segment(ui, s.size.is_some(), "Custom").clicked() && s.size.is_none() {
                s.size = Some(s.output_size(comp.width, comp.height));
            }
            if let Some([w, h]) = &mut s.size {
                let (mut fw, mut fh) = (*w as f64, *h as f64);
                if hot_value(ui, "ew", &mut fw, 2.0, 0, " ×") {
                    *w = fw.clamp(16.0, 8192.0) as u32;
                }
                if hot_value(ui, "eh", &mut fh, 2.0, 0, "") {
                    *h = fh.clamp(16.0, 8192.0) as u32;
                }
            } else {
                let [w, h] = s.output_size(comp.width, comp.height);
                ui.label(RichText::new(format!("{w} × {h}")).font(theme::mono(11.0)).color(MUTED));
            }
        });
        ui.end_row();

        label(ui, "Frame rate:");
        ui.horizontal(|ui| {
            if theme::segment(ui, s.fps.is_none(), &format!("Comp ({})", comp.fps)).clicked() {
                s.fps = None;
            }
            for f in [24.0, 25.0, 30.0, 60.0] {
                if theme::segment(ui, s.fps == Some(f), &format!("{f}")).clicked() {
                    s.fps = Some(f);
                }
            }
            let mut f = s.output_fps(comp.fps);
            if hot_value(ui, "efps", &mut f, 0.1, 2, " fps") {
                s.fps = Some(f.clamp(1.0, 240.0));
            }
        });
        ui.end_row();

        label(ui, "Options:");
        ui.horizontal(|ui| {
            ui.checkbox(&mut s.gpu_encode, "GPU encoder (NVENC)").on_hover_text("Much faster on an NVIDIA card; off uses the CPU encoder when there is one");
            if s.container != Container::PngSequence {
                ui.checkbox(&mut s.audio, "Sound");
            }
            if s.codec.has_alpha() {
                ui.checkbox(&mut s.alpha, "Transparent background");
            }
        });
        ui.end_row();

        label(ui, "Range:");
        let (ws, we) = comp.work();
        let frames = ((we - ws) * s.output_fps(comp.fps)).round();
        ui.label(RichText::new(format!("Work area {ws:.2}–{we:.2} s · {frames} frames  (B / N set it)")).font(theme::body(12.0)).color(TEXT2));
        ui.end_row();

        label(ui, "Save to:");
        ui.horizontal(|ui| {
            let mut text = form.output.display().to_string();
            if ui.add(egui::TextEdit::singleline(&mut text).desired_width(340.0).font(theme::body(12.0))).changed() {
                form.output = PathBuf::from(text);
            }
            if ui.button("Browse…").clicked() {
                let ext = s.container.extension();
                if let Some(p) = rfd::FileDialog::new().add_filter(s.container.label(), &[ext]).set_file_name(form.output.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).save_file() {
                    form.output = p;
                }
            }
        });
        ui.end_row();
    });
    form.settings.fix();
    if form.settings.container != before.container || form.settings.codec != before.codec {
        // keep the file name, follow the format's extension
        let dir = form.output.parent().map(Path::to_path_buf).unwrap_or_default();
        form.output = output_for(&dir, &stem_of(&form.output), &form.settings);
    }
    ui.add_space(8.0);
    let s = &form.settings;
    let encoder = s.codec.encoders(s.gpu_encode).into_iter().find(|e| crate::media::encoder_works(e));
    let (ws, we) = comp.work();
    let size_note = match (s.codec.has_rate(), s.rate) {
        (true, Rate::Vbr | Rate::Cbr) => format!("  ·  about {:.0} MB", s.bitrate_mbps * (we - ws) / 8.0),
        _ => String::new(),
    };
    let enc_note = match encoder {
        Some(e) => RichText::new(format!("{}  ·  encoder {e}{size_note}", s.summary(comp.width, comp.height, comp.fps))).color(MUTED),
        None => RichText::new(format!("No {} encoder works on this computer: pick another codec", s.codec.label())).color(theme::AMBER),
    };
    ui.label(enc_note.font(theme::body(11.0)));
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut form.new_preset).hint_text("Preset name").desired_width(180.0).font(theme::body(12.0)));
        let name = form.new_preset.trim().to_owned();
        let taken = builtin_presets().iter().any(|p| p.name == name);
        if ui.add_enabled(!name.is_empty() && !taken, egui::Button::new("Save as preset")).on_hover_text("Saved in your settings; shows up in every project").clicked() {
            render.presets.retain(|p| p.name != name);
            render.presets.push(Preset { name: name.clone(), settings: form.settings.clone() });
            form.preset = name;
            form.new_preset.clear();
        }
    });
    ui.add_space(16.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let ok = encoder.is_some() && !form.output.as_os_str().is_empty();
        if form.editing.is_some() {
            if ui.add_enabled_ui(ok, |ui| dialog_button(ui, "Save", true)).inner.on_hover_text("Changes this queue item (it renders again)").clicked() {
                result = Some(FormResult::Save);
            }
        } else {
            if ui.add_enabled_ui(ok, |ui| dialog_button(ui, "Render", true)).inner.on_hover_text("Adds it to the Render Queue and starts rendering").clicked() {
                result = Some(FormResult::Render);
            }
            if ui.add_enabled_ui(ok, |ui| dialog_button(ui, "Add to queue", false)).inner.on_hover_text("Renders later, with the rest of the queue").clicked() {
                result = Some(FormResult::Queue);
            }
        }
        if dialog_button(ui, "Cancel", false).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            result = Some(FormResult::Cancel);
        }
    });
    result
}

/// The Render Queue panel: items, Render / Stop, scheduled start.
pub fn queue_panel(ui: &mut egui::Ui, queue: &mut Shared, actions: &mut Vec<Action>, webhook_on: bool) {
    ui.horizontal(|ui| {
        if queue.active || queue.running.is_some() {
            if dialog_button(ui, "Stop", false).on_hover_text("Cancels the render in progress").clicked() {
                queue.stop();
            }
        } else if ui.add_enabled_ui(queue.pending() > 0, |ui| dialog_button(ui, "Render", true)).inner.clicked() {
            queue.start();
        }
        ui.add_space(8.0);
        if ui.button("Add current comp").on_hover_text("Ctrl M: choose a format, then add it").clicked() {
            actions.push(Action::Export);
        }
        if ui.button("Add projects…").on_hover_text("Batch: add other .kmo files with the last export settings").clicked() {
            actions.push(Action::QueueAddProjects);
        }
        ui.add_space(16.0);
        // scheduled start on the local clock
        let id = ui.make_persistent_id("schedule_text");
        let mut text: String = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| "02:00".into());
        match &queue.start_at {
            Some((at, label)) => {
                let left = at.saturating_duration_since(std::time::Instant::now()).as_secs();
                ui.label(RichText::new(format!("Starts at {label} (in {} h {} min)", left / 3600, left / 60 % 60)).font(theme::body(12.0)).color(widgets::hot_color()));
                if ui.button("Cancel schedule").clicked() {
                    queue.start_at = None;
                }
            }
            None => {
                ui.label(RichText::new("Start at").font(theme::body(12.0)).color(TEXT2));
                ui.add(egui::TextEdit::singleline(&mut text).desired_width(58.0).char_limit(5).font(theme::mono(12.0)));
                let parsed = crate::queue::parse_clock(&text);
                if ui.add_enabled(parsed.is_some() && queue.pending() > 0 && !queue.active, egui::Button::new("Schedule")).on_hover_text("Starts the queue at this time (24 h clock). Keep the app open").clicked()
                    && let Some((h, m)) = parsed
                {
                    queue.start_at = Some((std::time::Instant::now() + crate::queue::until_clock(h, m), format!("{h:02}:{m:02}")));
                }
                ui.data_mut(|d| d.insert_temp(id, text));
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let t = if webhook_on { "Webhook on" } else { "Webhook off" };
            if ui.add(egui::Label::new(RichText::new(t).font(theme::body(11.0)).color(if webhook_on { widgets::hot_color() } else { MUTED })).sense(Sense::click())).on_hover_text("Settings › Render: get a message when renders start, progress and finish").clicked() {
                actions.push(Action::OpenSettings);
            }
        });
    });
    ui.add_space(6.0);
    if queue.items.is_empty() {
        ui.add_space(20.0);
        ui.label(RichText::new("Nothing in the queue. Export (Ctrl M) → Add to queue, or Add projects… to batch other files").color(MUTED));
        return;
    }
    let running = queue.running.as_ref().map(|r| (r.id, r.frame, r.total, r.seconds_left()));
    let mut op: Option<(usize, u8)> = None;
    let n = queue.items.len();
    for (k, item) in queue.items.iter_mut().enumerate() {
        ui.separator();
        ui.horizontal(|ui| {
            let busy = item.status == Status::Rendering;
            ui.add_enabled(!busy, egui::Checkbox::without_text(&mut item.enabled)).on_hover_text("Render this one when Render is pressed");
            ui.label(RichText::new(format!("{}", k + 1)).font(theme::mono(11.0)).color(MUTED));
            ui.vertical(|ui| {
                ui.label(RichText::new(&item.name).font(theme::medium(12.0)).color(TEXT));
                // AE's blue links: click to change, while it isn't rendering
                let link = |ui: &mut egui::Ui, label: &str, text: String, tip: &str| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(label).font(theme::body(11.0)).color(TEXT2));
                        let col = if busy { MUTED } else { widgets::hot_color() };
                        ui.add_enabled(!busy, egui::Label::new(RichText::new(text).font(theme::body(11.0)).color(col)).sense(Sense::click())).on_hover_text(tip).clicked()
                    })
                    .inner
                };
                if link(ui, "Output Module:", format!("{} · {}", item.preset, item.settings.summary(item.comp.width, item.comp.height, item.comp.fps)), "Change format, codec, size, frame rate…") {
                    actions.push(Action::EditQueueItem(item.id));
                }
                if link(ui, "Output To:", item.output.display().to_string(), "Choose where it's saved")
                    && let Some(p) = rfd::FileDialog::new().add_filter(item.settings.container.label(), &[item.settings.container.extension()]).set_file_name(item.output.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).save_file()
                {
                    item.output = if item.settings.container == Container::PngSequence { output_for(p.parent().unwrap_or(Path::new("")), &stem_of(&p), &item.settings) } else { p };
                    if !matches!(item.status, Status::Queued) {
                        item.status = Status::Queued;
                    }
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !busy && ui.button("Remove").clicked() {
                    op = Some((k, 0));
                }
                if k + 1 < n && ui.small_button("Down").clicked() {
                    op = Some((k, 2));
                }
                if k > 0 && ui.small_button("Up").clicked() {
                    op = Some((k, 1));
                }
                match &item.status {
                    Status::Queued => {
                        ui.label(RichText::new("Queued").font(theme::body(12.0)).color(TEXT2));
                    }
                    Status::Rendering => {
                        let (frame, total, left) = running.filter(|r| r.0 == item.id).map(|r| (r.1, r.2, r.3)).unwrap_or((0, 1, None));
                        let k = frame as f32 / total.max(1) as f32;
                        ui.label(RichText::new(format!("{:.0}%  ·  {}", k * 100.0, left.map(|s| format!("{s:.0} s left")).unwrap_or_else(|| "starting".into()))).font(theme::mono(11.0)).color(widgets::hot_color()));
                        let (r, _) = ui.allocate_exact_size(vec2(160.0, 4.0), Sense::hover());
                        ui.painter().rect_filled(r, 2.0, RAISED);
                        ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(r.width() * k, 4.0)), 2.0, BRAND_LINE);
                    }
                    Status::Done { secs, encoder } => {
                        if ui.button("Show file").clicked() {
                            reveal(&item.output);
                        }
                        if ui.button("Render again").clicked() {
                            op = Some((k, 3));
                        }
                        ui.label(RichText::new(format!("Done in {secs:.1} s · {encoder}")).font(theme::body(12.0)).color(egui::Color32::from_rgb(0x3C, 0xC8, 0x6E)));
                    }
                    Status::Failed(e) => {
                        if ui.button("Try again").clicked() {
                            op = Some((k, 3));
                        }
                        ui.label(RichText::new("Failed").font(theme::body(12.0)).color(theme::RED)).on_hover_text(e);
                    }
                    Status::Cancelled => {
                        if ui.button("Render again").clicked() {
                            op = Some((k, 3));
                        }
                        ui.label(RichText::new("Cancelled").font(theme::body(12.0)).color(theme::AMBER));
                    }
                }
            });
        });
    }
    match op {
        Some((k, 0)) => {
            queue.items.remove(k);
        }
        Some((k, 1)) => queue.items.swap(k, k - 1),
        Some((k, 2)) => queue.items.swap(k, k + 1),
        Some((k, 3)) => queue.items[k].status = Status::Queued,
        _ => {}
    }
}

/// Open Explorer with the file selected.
fn reveal(path: &Path) {
    #[cfg(windows)]
    {
        let target = if path.exists() { path.to_path_buf() } else { path.parent().map(Path::to_path_buf).unwrap_or_default() };
        let _ = std::process::Command::new("explorer").arg(format!("/select,{}", target.display())).spawn();
    }
    #[cfg(not(windows))]
    let _ = path;
}
