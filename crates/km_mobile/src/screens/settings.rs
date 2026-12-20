//! Settings tab: only what works on the phone today.
use super::PAD;
use crate::ui::{self};
use crate::{FPS, MobileApp, QUALITY, VERSION};
use km_core::settings::UiAnimation;

impl MobileApp {
    pub(crate) fn settings_screen(&mut self, ui: &mut egui::Ui, _now: f64) {
        let mut restyle = false;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin { left: PAD, right: PAD, top: 16, bottom: 24 }).show(ui, |ui| {
                Self::title_row(ui, "Settings", None);
                ui.add_space(6.0);
                let seg_w = 168.0;
                ui::group(ui, "General", |ui| {
                    ui::row(ui, "App animation", None, true, |ui| {
                        let opts = [UiAnimation::On, UiAnimation::Reduced, UiAnimation::Off];
                        let mut k = opts.iter().position(|a| *a == self.settings.appearance.animation).unwrap_or(0);
                        if ui::seg(ui, &["On", "Less", "Off"], &mut k, seg_w, &|_| true) {
                            self.settings.appearance.animation = opts[k];
                            restyle = true;
                        }
                    });
                    ui::row(ui, "Text size", None, false, |ui| {
                        let opts = [1.0f32, 1.15, 1.3];
                        let mut k = opts.iter().position(|v| (self.settings.appearance.ui_scale - v).abs() < 0.01).unwrap_or(0);
                        if ui::seg(ui, &["100%", "115%", "130%"], &mut k, seg_w, &|_| true) {
                            self.settings.appearance.ui_scale = opts[k];
                            restyle = true;
                        }
                    });
                });
                ui::group(ui, "Editor", |ui| {
                    ui::row(ui, "Default frame rate", None, true, |ui| {
                        let labels: Vec<String> = FPS.iter().map(|f| f.to_string()).collect();
                        let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
                        ui::seg(ui, &refs, &mut self.default_fps, seg_w, &|_| true);
                    });
                    ui::row(ui, "Desktop mode", Some("PC layout in the editor, turn the phone sideways"), false, |ui| {
                        ui::toggle(ui, &mut self.desktop_mode);
                    });
                });
                ui::group(ui, "Performance", |ui| {
                    ui::row(ui, "Preview quality", None, true, |ui| {
                        ui::seg(ui, &QUALITY, &mut self.quality, seg_w, &|_| true);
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
                    ui::row(ui, &format!("Version {VERSION}"), Some("Free software (GNU GPL v3) by KHAOS CLIP"), true, |_| {});
                });
                ui.add_space(8.0);
                let w = ui.available_width();
                if ui::donate_card(ui, w) {
                    crate::gallery::open_url(ui.ctx(), km_core::DONATE_URL);
                }
            });
        });
        if restyle {
            Self::style(ui.ctx(), &self.settings);
        }
    }
}
