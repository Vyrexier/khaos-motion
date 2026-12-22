//! Settings tab: appearance, editor defaults, performance (preview quality, preset + custom RAM
//! & disk cache limits), and MCP AI tools. Every change saves automatically to disk.
use super::PAD;
use crate::ui;
use crate::{FPS, MobileApp, QUALITY, VERSION};
use egui::{Align2, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use km_core::settings::UiAnimation;
use km_engine::theme::{self, BRAND_LINE, MUTED, TEXT};
use crate::ui::{DEEP, LINE};

const RAM_PRESETS: [(&str, u32); 4] = [("128M", 128), ("256M", 256), ("512M", 512), ("1 GB", 1024)];
const DISK_PRESETS: [(&str, u32); 4] = [("Off", 0), ("512M", 512), ("1 GB", 1024), ("2 GB", 2048)];

/// Stacked row inside a settings card: title (+ optional subtitle) above a full-width control,
/// so 4-option segmented controls never clip or overflow on narrow phone screens.
fn stacked_row(ui: &mut egui::Ui, label: &str, sub: Option<&str>, first: bool, body: impl FnOnce(&mut egui::Ui, f32)) {
    let w = ui.available_width();
    if !first {
        let (lr, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
        ui.painter().hline(lr.x_range(), lr.center().y, Stroke::new(1.0, LINE));
    }
    ui.add_space(10.0);
    ui.label(RichText::new(label).font(theme::body(15.0)).color(TEXT));
    if let Some(s) = sub {
        ui.add(egui::Label::new(RichText::new(s).font(theme::body(12.0)).color(MUTED)).wrap());
    }
    ui.add_space(6.0);
    body(ui, w);
    ui.add_space(10.0);
}

/// Clean single-box numeric MB input for Custom RAM / Disk cache limits. Returns true if changed.
fn custom_mb_box(ui: &mut egui::Ui, id: egui::Id, val: &mut u32, min: u32, max: u32, w: f32) -> bool {
    let mut changed = false;
    let bid = id.with("buf");
    let fid = id.with("foc");
    let lid = id.with("last");
    let was_foc = ui.ctx().data(|d| d.get_temp::<bool>(fid)).unwrap_or(false);
    let last_v: Option<u32> = ui.ctx().data(|d| d.get_temp(lid));
    let mut buf: String = ui.ctx().data(|d| d.get_temp(bid)).unwrap_or_else(|| val.to_string());
    if last_v != Some(*val) && !was_foc {
        buf = val.to_string();
    }
    let (r, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
    ui.painter().text(pos2(r.min.x, r.center().y), Align2::LEFT_CENTER, "Custom", theme::body(13.0), MUTED);
    let box_r = Rect::from_min_max(pos2(r.min.x + 64.0, r.min.y + 1.0), pos2(r.max.x - 36.0, r.max.y - 1.0));
    ui.painter().rect(box_r, 8.0, DEEP, Stroke::new(1.0, if was_foc { BRAND_LINE } else { LINE }), StrokeKind::Inside);
    let resp = ui::field_text(ui, box_r.shrink2(vec2(10.0, 0.0)), &mut buf, "MB", theme::mono(13.0));
    ui.painter().text(pos2(r.max.x, r.center().y), Align2::RIGHT_CENTER, "MB", theme::mono(12.0), MUTED);
    if resp.changed() {
        buf.retain(|c| c.is_ascii_digit());
        if buf.len() > 5 {
            buf.truncate(5);
        }
        if let Ok(parsed) = buf.parse::<u32>() {
            let clamped = parsed.clamp(min, max);
            if clamped != *val {
                *val = clamped;
                changed = true;
            }
        }
    }
    if resp.lost_focus() {
        buf = val.to_string();
    }
    let is_foc = resp.has_focus();
    ui.ctx().data_mut(|d| {
        d.insert_temp(bid, buf);
        d.insert_temp(fid, is_foc);
        d.insert_temp(lid, *val);
    });
    changed
}

use egui::Rect;

impl MobileApp {
    pub(crate) fn settings_screen(&mut self, ui: &mut egui::Ui, now: f64) {
        let mut restyle = false;
        let mut cache_changed = false;
        let mut clear_cache = false;
        let before = (
            self.settings.appearance.animation,
            self.settings.appearance.ui_scale.to_bits(),
            self.default_fps,
            self.desktop_mode,
            self.quality,
            self.ram_limit_mb,
            self.disk_cache_mb,
            self.update_check,
        );

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin { left: PAD, right: PAD, top: 16, bottom: 28 }).show(ui, |ui| {
                Self::title_row(ui, "Settings", None);
                ui.add_space(6.0);
                let avail_seg = (ui.available_width() - 160.0).clamp(132.0, 176.0);

                ui::group(ui, "General", |ui| {
                    ui::row(ui, "App animation", None, true, |ui| {
                        let opts = [UiAnimation::On, UiAnimation::Reduced, UiAnimation::Off];
                        let mut k = opts.iter().position(|a| *a == self.settings.appearance.animation).unwrap_or(0);
                        if ui::seg(ui, &["On", "Less", "Off"], &mut k, avail_seg, &|_| true) {
                            self.settings.appearance.animation = opts[k];
                            restyle = true;
                        }
                    });
                    ui::row(ui, "Text size", None, false, |ui| {
                        let opts = [1.0f32, 1.15, 1.3];
                        let mut k = opts.iter().position(|v| (self.settings.appearance.ui_scale - v).abs() < 0.01).unwrap_or(0);
                        if ui::seg(ui, &["100%", "115%", "130%"], &mut k, avail_seg, &|_| true) {
                            self.settings.appearance.ui_scale = opts[k];
                            restyle = true;
                        }
                    });
                });

                ui::group(ui, "Editor", |ui| {
                    ui::row(ui, "Default frame rate", None, true, |ui| {
                        let labels: Vec<String> = FPS.iter().map(|f| f.to_string()).collect();
                        let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
                        ui::seg(ui, &refs, &mut self.default_fps, avail_seg, &|_| true);
                    });
                    ui::row(ui, "Desktop mode", Some("PC layout in the editor when sideways"), false, |ui| {
                        ui::toggle(ui, &mut self.desktop_mode);
                    });
                    ui::row(ui, "Tools in two rows", Some("Every tool in view, no sideways scrolling"), false, |ui| {
                        if ui::toggle(ui, &mut self.tool_rows_two) {
                            self.save_prefs();
                        }
                    });
                });

                ui::group(ui, "Performance & Memory", |ui| {
                    stacked_row(ui, "Preview quality", Some("Lower resolution makes scrubbing and effects faster"), true, |ui, w| {
                        ui::seg(ui, &QUALITY, &mut self.quality, w, &|_| true);
                    });
                    stacked_row(ui, "RAM cache limit", Some("Pick a preset or type any custom limit (64–8192 MB)"), false, |ui, w| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for (lbl, mb) in RAM_PRESETS {
                                if ui::chip(ui, lbl, self.ram_limit_mb == mb).clicked() {
                                    self.ram_limit_mb = mb;
                                    cache_changed = true;
                                }
                            }
                        });
                        ui.add_space(6.0);
                        if custom_mb_box(ui, egui::Id::unique("ram_custom_mb"), &mut self.ram_limit_mb, 64, 8192, w) {
                            cache_changed = true;
                        }
                    });
                    stacked_row(ui, "Disk cache limit", Some("Pick a preset or type any custom limit (0–32768 MB)"), false, |ui, w| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for (lbl, mb) in DISK_PRESETS {
                                if ui::chip(ui, lbl, self.disk_cache_mb == mb).clicked() {
                                    self.disk_cache_mb = mb;
                                    cache_changed = true;
                                }
                            }
                        });
                        ui.add_space(6.0);
                        if custom_mb_box(ui, egui::Id::unique("disk_custom_mb"), &mut self.disk_cache_mb, 0, 32768, w) {
                            cache_changed = true;
                        }
                    });
                    stacked_row(ui, "Tune for this phone", Some("Times the preview and the AI frames here, then picks the fastest settings"), false, |ui, w| {
                        match &self.tune {
                            Some(t) => {
                                let (r, _) = ui.allocate_exact_size(vec2(w, 6.0), Sense::hover());
                                ui.painter().rect_filled(r, 3.0, crate::ui::RAISED);
                                ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(r.width() * t.progress(), r.height())), 3.0, theme::BRAND);
                                ui.add_space(4.0);
                                ui.label(RichText::new(if t.progress() >= 0.8 { "Testing the AI frames… (up to a minute)" } else { "Testing the preview…" }).font(theme::body(12.0)).color(MUTED));
                            }
                            None => {
                                if ui::chip(ui, if self.tune_lines.is_empty() { "Run the test" } else { "Run it again" }, false).clicked() {
                                    self.tune = Some(crate::Tune::new());
                                }
                            }
                        }
                        for l in &self.tune_lines {
                            ui.add_space(4.0);
                            ui.add(egui::Label::new(RichText::new(l).font(theme::body(12.5)).color(theme::TEXT2)).wrap());
                        }
                    });
                    ui::row(ui, "Sharper AI frames", Some("Slower; the fast way looks the same on most clips"), false, |ui| {
                        if ui::toggle(ui, &mut self.rife_sharp) {
                            km_engine::ai::set_rife_mode(!self.rife_sharp, self.rife_way);
                            self.save_prefs();
                        }
                    });
                    ui::row(ui, "Preview cache", Some("Free cached frames in RAM and disk"), false, |ui| {
                        if ui::chip(ui, "Clear cache", false).clicked() {
                            clear_cache = true;
                        }
                    });
                });

                if let Some(b) = &self.mcp {
                    use std::sync::atomic::Ordering;
                    ui::group(ui, "AI tools (MCP)", |ui| {
                        let mut usb = b.usb.load(Ordering::Relaxed);
                        ui::row(ui, "Over USB", Some("An AI on your PC edits here: khaos-motion-mcp --phone"), true, |ui| {
                            if ui::toggle(ui, &mut usb) {
                                b.usb.store(usb, Ordering::Relaxed);
                            }
                        });
                        let mut wifi = b.wifi.load(Ordering::Relaxed);
                        let addr = crate::mcp::lan_ip().map(|ip| format!("{ip}:{}", crate::mcp::PORT)).unwrap_or_else(|| "not on Wi-Fi".into());
                        let note = if wifi { format!("{addr} · code {}-{}", &b.code[..4], &b.code[4..]) } else { "Same Wi-Fi as the PC; shows the address and code".to_owned() };
                        ui::row(ui, "Over Wi-Fi", Some(&note), false, |ui| {
                            if ui::toggle(ui, &mut wifi) {
                                b.wifi.store(wifi, Ordering::Relaxed);
                            }
                        });
                    });
                }

                ui::group(ui, "About", |ui| {
                    let gpu = self.renderer.as_ref().map(|r| r.adapter.clone()).unwrap_or_else(|| "GPU unavailable".into());
                    ui::row(ui, &format!("Version {VERSION}"), Some(&format!("Free software (GNU GPL v3) · {gpu}")), true, |_| {});
                    use crate::update::State;
                    let said = match &self.update {
                        State::NotAsked => "Not checked yet".to_owned(),
                        State::Asking(_) => "Checking…".into(),
                        State::Latest => "You have the newest version".into(),
                        State::New(u) => format!("Version {} is out", u.version),
                        State::Failed => "Couldn't check. Is the phone online?".into(),
                    };
                    ui::row(ui, "Updates", Some(&said), false, |ui| match &self.update {
                        State::New(_) => {
                            if ui::button(ui, "Get", true, vec2(84.0, 38.0), None).clicked() {
                                crate::gallery::open_url(ui.ctx(), crate::update::APK);
                            }
                        }
                        State::Asking(_) => {}
                        _ => {
                            if ui::button(ui, "Check", false, vec2(84.0, 38.0), None).clicked() {
                                self.update.ask(ui.ctx(), &self.data_dir);
                            }
                        }
                    });
                    ui::row(ui, "Check when the app starts", None, false, |ui| {
                        ui::toggle(ui, &mut self.update_check);
                    });
                });
                ui.add_space(8.0);
                let w = ui.available_width();
                if ui::donate_card(ui, w) {
                    crate::gallery::open_url(ui.ctx(), km_core::DONATE_URL);
                }
            });
        });

        let after = (
            self.settings.appearance.animation,
            self.settings.appearance.ui_scale.to_bits(),
            self.default_fps,
            self.desktop_mode,
            self.quality,
            self.ram_limit_mb,
            self.disk_cache_mb,
            self.update_check,
        );
        if restyle {
            Self::style(ui.ctx(), &self.settings);
        }
        if cache_changed {
            self.apply_cache_limits();
        }
        if after != before {
            self.save_prefs();
        }
        if clear_cache {
            self.clear_preview_cache();
            self.toast("Preview cache cleared", now);
        }
    }
}
