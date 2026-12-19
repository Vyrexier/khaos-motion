//! Templates tab: small ready projects built here in code; each opens as a normal project.
use super::PAD;
use crate::MobileApp;
use crate::ui;
use egui::{Align2, Color32, Rect, RichText, Sense, Stroke, pos2, vec2};
use km_core::anim::{Ease, Key};
use km_core::fx::{Effect, EffectKind};
use km_core::project::{Comp, LayerKind, Project};
use km_engine::theme::{self, BRAND, BRAND_TEXT, MUTED, TEXT, TEXT2};

/// name, what it is, filter chip (1 edits, 2 text, 3 transitions)
const TEMPLATES: [(&str, &str, usize); 4] = [("Beat edit from stills", "6 pictures · 0:15 · beat-synced", 1), ("Stripe wipe", "Transition · 0:02", 3), ("Lyric captions", "Text · word by word", 2), ("Halftone flash", "Effect stack · 0:02", 1)];

fn keys(pairs: &[(f64, f64)], ease: Ease) -> Vec<Key> {
    let mut v: Vec<Key> = pairs.iter().map(|(t, x)| Key::new(*t, *x)).collect();
    v.iter_mut().for_each(|k| ease.apply(k));
    v
}

/// Three slanted bands sweep across, as in the desktop's screen change.
fn stripe_wipe() -> Project {
    let mut p = Project::new("Stripe wipe", Comp::new("Main", 1080, 1920, 60.0, 2.0));
    let c = p.comp_mut();
    for (k, color) in [[0x0E, 0x2A, 0x99], [0x1C, 0x4F, 0xFD], [0x7C, 0x9B, 0xFF]].into_iter().enumerate() {
        let id = c.add_layer(LayerKind::Solid { color, width: 3200, height: 640 }, &format!("Stripe {}", k + 1));
        let l = c.layers.iter_mut().find(|l| l.id == id).expect("stripe");
        let d = k as f64 * 0.08;
        l.transform.rotation.keys = vec![Key::new(0.0, -14.0)];
        l.transform.y.keys = vec![Key::new(0.0, 600.0 + k as f64 * 360.0)];
        l.transform.x.keys = keys(&[(0.1 + d, -2200.0), (0.7 + d, 540.0), (1.3 + d, 3300.0)], Ease::Easy);
    }
    p
}

/// Two words pop in on the beat.
fn lyric_captions() -> Project {
    let mut p = Project::new("Lyric captions", Comp::new("Main", 1080, 1920, 30.0, 3.0));
    let c = p.comp_mut();
    for (k, (word, color)) in [("say it", [255, 255, 255]), ("louder", [0x9D, 0xB0, 0xFF])].into_iter().enumerate() {
        let id = c.add_layer(LayerKind::Text { text: word.into(), size: 160.0, color }, word);
        let l = c.layers.iter_mut().find(|l| l.id == id).expect("word");
        let t0 = k as f64 * 0.6;
        l.start = t0;
        l.transform.y.keys = vec![Key::new(0.0, 860.0 + k as f64 * 200.0)];
        l.transform.scale.keys = keys(&[(t0, 160.0), (t0 + 0.25, 100.0)], Ease::EaseOut);
        l.transform.opacity.keys = keys(&[(t0, 0.0), (t0 + 0.1, 100.0)], Ease::Linear);
    }
    p
}

/// A dot screen that punches in.
fn halftone_flash() -> Project {
    let mut p = Project::new("Halftone flash", Comp::new("Main", 1080, 1920, 60.0, 2.0));
    p.comp_mut().background = [0x21, 0x1D, 0x14];
    let c = p.comp_mut();
    let id = c.add_layer(LayerKind::Solid { color: [0xE8, 0xC4, 0x7A], width: 900, height: 900 }, "Flash");
    let l = c.layers.iter_mut().find(|l| l.id == id).expect("flash");
    l.transform.scale.keys = keys(&[(0.0, 140.0), (0.35, 100.0)], Ease::EaseOut);
    l.transform.opacity.keys = keys(&[(1.2, 100.0), (2.0, 0.0)], Ease::Linear);
    l.effects.push(Effect::new(EffectKind::Halftone));
    p
}

impl MobileApp {
    pub(crate) fn templates(&mut self, ui: &mut egui::Ui, now: f64) {
        let age = self.enter_age(now);
        let mut pick = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin { left: PAD, right: PAD, top: 16, bottom: 24 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                if Self::title_row(ui, "Templates", Some("Import .kmo")) {
                    self.toast("Opening files from the phone comes with media support (M3)", now);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (k, label) in ["All", "Edits", "Text", "Transitions"].iter().enumerate() {
                        if ui::chip(ui, label, self.tpl_filter == k).clicked() {
                            self.tpl_filter = k;
                        }
                    }
                });
                let w = ui.available_width();
                let tw = (w - 12.0) / 2.0;
                let shown: Vec<usize> = (0..TEMPLATES.len()).filter(|k| self.tpl_filter == 0 || TEMPLATES[*k].2 == self.tpl_filter).collect();
                for pair in shown.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        for &k in pair {
                            let (name, sub, _) = TEMPLATES[k];
                            let (rect, resp) = ui.allocate_exact_size(vec2(tw, tw * 4.0 / 3.0 + 50.0), Sense::click());
                            let (y, a) = ui::card_motion(ui, resp.id, k, age);
                            let press = crate::motion::press(ui.ctx(), resp.id, resp.is_pointer_button_down_on());
                            let r = theme::scaled(rect.translate(vec2(0.0, y)), press);
                            let mut p = ui.painter().with_clip_rect(ui.clip_rect());
                            p.set_opacity(a);
                            let art = Rect::from_min_size(r.min, vec2(r.width(), r.width() * 4.0 / 3.0));
                            draw_art(&p, art, k);
                            ui::text_fit(&p, pos2(r.min.x, art.max.y + 16.0), name, theme::body(15.0), TEXT, r.width());
                            ui::text_fit(&p, pos2(r.min.x, art.max.y + 35.0), sub, theme::body(12.0), TEXT2, r.width());
                            if resp.clicked() {
                                pick = Some(k);
                            }
                        }
                    });
                }
                ui.label(RichText::new("A template opens as a normal project. Change anything in it.").font(theme::body(13.0)).color(MUTED));
            });
        });
        let project = match pick {
            Some(0) => {
                self.toast("Beat edits need pictures from the phone (M3); on the PC: Mark beats", now);
                None
            }
            Some(1) => Some(stripe_wipe()),
            Some(2) => Some(lyric_captions()),
            Some(3) => Some(halftone_flash()),
            _ => None,
        };
        if let Some(p) = project {
            let i = self.add_project(p);
            self.open_project(i, now);
        }
    }
}

/// The card picture of each template.
fn draw_art(p: &egui::Painter, r: Rect, k: usize) {
    let clip = p.with_clip_rect(r.intersect(p.clip_rect()));
    match k {
        0 => {
            clip.rect_filled(r, ui::R, theme::SELECTED);
            let card = |dx: f32, ang: f32, c: Color32| {
                let ctr = r.center() + vec2(dx, -r.height() * 0.08);
                let (hw, hh) = (r.width() * 0.28, r.height() * 0.31);
                let rot = |x: f32, y: f32| ctr + vec2(x * ang.cos() - y * ang.sin(), x * ang.sin() + y * ang.cos());
                clip.add(egui::Shape::convex_polygon(vec![rot(-hw, -hh), rot(hw, -hh), rot(hw, hh), rot(-hw, hh)], c, Stroke::NONE));
            };
            card(r.width() * 0.04, -0.1, TEXT);
            card(-r.width() * 0.02, 0.09, BRAND);
            for (i, h) in [0.4f32, 0.9, 0.55, 1.0, 0.3, 0.7].iter().enumerate() {
                let bw = r.width() * 0.84 / 6.0;
                let x = r.min.x + r.width() * 0.08 + i as f32 * bw;
                clip.rect_filled(Rect::from_min_max(pos2(x + 1.5, r.max.y - 12.0 - 22.0 * h), pos2(x + bw - 1.5, r.max.y - 12.0)), 0.0, BRAND_TEXT);
            }
        }
        1 => {
            clip.rect_filled(r, ui::R, theme::DEEP);
            for (i, c) in [Color32::from_rgb(0x0E, 0x2A, 0x99), BRAND, Color32::from_rgb(0x7C, 0x9B, 0xFF)].into_iter().enumerate() {
                let y = r.min.y + r.height() * (0.38 + 0.16 * i as f32);
                let s = r.width() * 0.28;
                clip.add(egui::Shape::convex_polygon(vec![pos2(r.min.x - 10.0, y + s), pos2(r.max.x + 10.0, y - s), pos2(r.max.x + 10.0, y - s + r.height() * 0.13), pos2(r.min.x - 10.0, y + s + r.height() * 0.13)], c, Stroke::NONE));
            }
        }
        2 => {
            clip.rect_filled(r, ui::R, theme::PANEL);
            clip.text(pos2(r.min.x + 14.0, r.center().y - 12.0), Align2::LEFT_CENTER, "say it", theme::medium(22.0), TEXT);
            clip.text(pos2(r.min.x + 14.0, r.center().y + 12.0), Align2::LEFT_CENTER, "louder", theme::medium(22.0), BRAND_TEXT);
        }
        _ => {
            clip.rect_filled(r, ui::R, theme::AMBER_BG);
            let c = r.center();
            let rad = r.width() * 0.32;
            let step = 9.0;
            let mut y = c.y - rad;
            while y <= c.y + rad {
                let mut x = c.x - rad;
                while x <= c.x + rad {
                    if (pos2(x, y) - c).length() < rad {
                        clip.circle_filled(pos2(x, y), 2.2, theme::AMBER);
                    }
                    x += step;
                }
                y += step;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn templates_are_valid_projects() {
        for p in [super::stripe_wipe(), super::lyric_captions(), super::halftone_flash()] {
            assert!(!p.comp().layers.is_empty());
            assert!(p.comp().layers.iter().all(|l| l.end > l.start), "{}", p.name);
        }
    }
}
