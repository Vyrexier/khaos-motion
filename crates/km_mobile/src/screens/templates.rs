//! Templates tab: ready-made motion projects built in code; each opens as a normal project.
use super::PAD;
use crate::MobileApp;
use crate::ui;
use egui::{Align2, Color32, Rect, RichText, Sense, Stroke, pos2, vec2};
use km_core::anim::{Ease, Key, Prop};
use km_core::fx::{Effect, EffectKind, text_preset};
use km_core::path::{Mask, Path, Vertex};
use km_core::project::{Comp, LayerKind, Material, Primitive, Project};
use km_core::shape::{Item, Stroke as ShapeStroke, Trim, Vector};
use km_engine::theme::{self, BRAND, BRAND_TEXT, MUTED, TEXT, TEXT2};

/// name, what it is, filter chip (1 edits, 2 text, 3 transitions, 4 3D & FX)
const TEMPLATES: [(&str, &str, usize); 10] = [
    ("Beat punch edit", "6 beats · zoom & shake · 0:04", 1),
    ("Stripe wipe", "Transition · 0:02", 3),
    ("Lyric captions", "Text · word by word · 0:03", 2),
    ("Halftone flash", "Effect stack · 0:02", 1),
    ("Kinetic title", "Per-letter wave + trim bar · 0:04", 2),
    ("Circle reveal", "Mask transition · 0:02", 3),
    ("Neon star intro", "Trim paths + bloom + wiggle · 0:04", 4),
    ("3D card showcase", "Camera + 3D cube + title · 0:04", 4),
    ("Particle burst", "Particles + adjustment glow · 0:04", 4),
    ("Glitch opener", "Glitch + shake impact · 0:03", 1),
];

fn keys(pairs: &[(f64, f64)], ease: Ease) -> Vec<Key> {
    let mut v: Vec<Key> = pairs.iter().map(|(t, x)| Key::new(*t, *x)).collect();
    v.iter_mut().for_each(|k| ease.apply(k));
    v
}

/// 6 beat-synced cards with zoom punch + beat markers (swap solids with your own clips/photos).
fn beat_punch() -> Project {
    let mut p = Project::new("Beat punch edit", Comp::new("Main", 1080, 1920, 60.0, 4.0));
    let c = p.comp_mut();
    c.background = [0x0D, 0x0E, 0x14];
    let palette = [[0x1C, 0x4F, 0xFD], [0xE5, 0x48, 0x4D], [0x4E, 0xD1, 0x8B], [0xB0, 0x6B, 0xF0], [0xFF, 0x8A, 0x3D], [0xE8, 0xC4, 0x7A]];
    let beat = 0.65;
    for (k, color) in palette.into_iter().enumerate() {
        let t0 = k as f64 * beat;
        let t1 = (t0 + beat).min(4.0);
        c.markers.push(km_core::project::Marker { t: t0, label: format!("Beat {}", k + 1) });
        let id = c.add_layer(LayerKind::Solid { color, width: 920, height: 1400 }, &format!("Clip {}", k + 1));
        let l = c.layers.iter_mut().find(|l| l.id == id).expect("clip");
        l.start = t0;
        l.end = t1;
        l.transform.scale.keys = keys(&[(t0, 132.0), (t0 + 0.22, 100.0)], Ease::EaseOut);
        l.transform.rotation.keys = keys(&[(t0, if k % 2 == 0 { -6.0 } else { 6.0 }), (t0 + 0.22, 0.0)], Ease::EaseOut);
    }
    let adj = c.add_layer(LayerKind::Solid { color: [255, 255, 255], width: 1080, height: 1920 }, "Adjustment Glow");
    let al = c.layers.iter_mut().find(|l| l.id == adj).expect("adj");
    al.adjustment = true;
    al.effects.push(Effect::new(EffectKind::Glow));
    p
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

/// Kinetic title with per-letter text animator and Trim Paths underline bar.
fn kinetic_title() -> Project {
    let mut p = Project::new("Kinetic title", Comp::new("Main", 1080, 1920, 60.0, 4.0));
    let c = p.comp_mut();
    c.background = [0x0E, 0x10, 0x18];
    let mut line = Item::new(km_core::shape::Geom::Path { path: Path { points: vec![Vertex { p: [-340.0, 0.0], ..Default::default() }, Vertex { p: [340.0, 0.0], ..Default::default() }], closed: false } }, [0x1C, 0x4F, 0xFD]);
    line.fill = None;
    line.stroke = Some(ShapeStroke { color: [0x1C, 0x4F, 0xFD], width: Prop::new(14.0), opacity: Prop::new(100.0), cap: Default::default(), join: Default::default() });
    let mut trim = Trim::new();
    trim.end.keys = keys(&[(0.15, 0.0), (0.85, 100.0)], Ease::EaseOut);
    let bar = c.add_layer(LayerKind::Vector(Vector { items: vec![line], trim: Some(trim), ..Default::default() }), "Accent Line");
    if let Some(l) = c.layers.iter_mut().find(|l| l.id == bar) {
        l.transform.y.v = 1070.0;
    }
    let tid = c.add_layer(LayerKind::Text { text: "MOTION".into(), size: 170.0, color: [255, 255, 255] }, "Headline");
    if let Some(l) = c.layers.iter_mut().find(|l| l.id == tid) {
        l.transform.y.v = 920.0;
        l.tracking = 12.0;
        l.effects.push(text_preset(1, 0.0));
    }
    p
}

/// Circular mask wipe transition using animated Mask Expansion.
fn circle_reveal() -> Project {
    let mut p = Project::new("Circle reveal", Comp::new("Main", 1080, 1920, 60.0, 2.0));
    let c = p.comp_mut();
    c.background = [0x0B, 0x0B, 0x0C];
    let id = c.add_layer(LayerKind::Solid { color: [0x1C, 0x4F, 0xFD], width: 1080, height: 1920 }, "Reveal Card");
    let l = c.layers.iter_mut().find(|l| l.id == id).expect("reveal");
    let r = 180.0;
    let k = r * 0.552_284_75;
    let circle = Path {
        points: vec![
            Vertex { p: [0.0, -r], i: [-k, 0.0], o: [k, 0.0] },
            Vertex { p: [r, 0.0], i: [0.0, -k], o: [0.0, k] },
            Vertex { p: [0.0, r], i: [k, 0.0], o: [-k, 0.0] },
            Vertex { p: [-r, 0.0], i: [0.0, k], o: [0.0, -k] },
        ],
        closed: true,
    };
    let mut mask = Mask::new("Circle Mask".into(), circle);
    mask.expansion.keys = keys(&[(0.0, -180.0), (0.9, 1000.0)], Ease::Easy);
    mask.feather.v = 12.0;
    l.masks.push(mask);
    let tid = c.add_layer(LayerKind::Text { text: "REVEAL".into(), size: 140.0, color: [255, 255, 255] }, "Label");
    if let Some(t) = c.layers.iter_mut().find(|l| l.id == tid) {
        t.transform.scale.keys = keys(&[(0.2, 80.0), (0.8, 100.0)], Ease::EaseOut);
        t.transform.opacity.keys = keys(&[(0.2, 0.0), (0.5, 100.0)], Ease::EaseOut);
    }
    p
}

/// Vector star drawn with Trim Paths, Bloom glow, and Luau wiggle expression.
fn neon_star() -> Project {
    let mut p = Project::new("Neon star intro", Comp::new("Main", 1080, 1920, 60.0, 4.0));
    let c = p.comp_mut();
    c.background = [0x09, 0x0A, 0x16];
    let mut star = Item::new(Item::star(280.0), [0x7C, 0x9B, 0xFF]);
    star.fill = None;
    star.stroke = Some(ShapeStroke { color: [0x6E, 0xA8, 0xFF], width: Prop::new(14.0), opacity: Prop::new(100.0), cap: Default::default(), join: Default::default() });
    let mut trim = Trim::new();
    trim.end.keys = keys(&[(0.0, 0.0), (1.2, 100.0)], Ease::Easy);
    let sid = c.add_layer(LayerKind::Vector(Vector { items: vec![star], trim: Some(trim), ..Default::default() }), "Neon Star");
    if let Some(l) = c.layers.iter_mut().find(|l| l.id == sid) {
        l.transform.rotation.expr = Some(km_core::expr::Expr::new("time * 24"));
        l.transform.y.expr = Some(km_core::expr::Expr::new("wiggle(1.2, 22)"));
        l.effects.push(Effect::new(EffectKind::Bloom));
    }
    p
}

/// 3D showcase with Camera, rotating Cube, and floating headline.
fn showcase_3d() -> Project {
    let mut p = Project::new("3D card showcase", Comp::new("Main", 1080, 1920, 60.0, 4.0));
    let c = p.comp_mut();
    c.background = [0x10, 0x12, 0x1D];
    c.enable_3d();
    let cube = c.add_layer(LayerKind::Shape { shape: Primitive::Cube, size: [320.0; 3], color: [0x1C, 0x4F, 0xFD], material: Material::Lit }, "Hero Cube");
    if let Some(l) = c.layers.iter_mut().find(|l| l.id == cube)
        && let Some(th) = &mut l.three
    {
        th.rot_x.keys = keys(&[(0.0, -25.0), (4.0, 335.0)], Ease::Linear);
        th.rot_y.keys = keys(&[(0.0, 0.0), (4.0, 360.0)], Ease::Linear);
    }
    let tid = c.add_layer(LayerKind::Text { text: "3D STUDIO".into(), size: 110.0, color: [255, 255, 255] }, "Title");
    if let Some(l) = c.layers.iter_mut().find(|l| l.id == tid) {
        l.transform.y.v = 1480.0;
        l.transform.opacity.keys = keys(&[(0.2, 0.0), (0.8, 100.0)], Ease::EaseOut);
    }
    p
}

/// Sparks Particles emitter with an Adjustment Layer glow on top.
fn particle_burst() -> Project {
    let mut p = Project::new("Particle burst", Comp::new("Main", 1080, 1920, 60.0, 4.0));
    let c = p.comp_mut();
    c.background = [0x0A, 0x09, 0x10];
    let mut ps = km_core::particles::Particles::default();
    ps.birth_rate.v = 120.0;
    ps.spread.v = 360.0;
    ps.velocity.v = 420.0;
    ps.gravity.v = 160.0;
    c.add_layer(LayerKind::Particles(ps), "Sparks");
    let adj = c.add_layer(LayerKind::Solid { color: [255, 255, 255], width: 1080, height: 1920 }, "Glow Adjustment");
    if let Some(l) = c.layers.iter_mut().find(|l| l.id == adj) {
        l.adjustment = true;
        l.effects.push(Effect::new(EffectKind::Bloom));
    }
    p
}

/// High-impact Glitch + Shake opener.
fn glitch_opener() -> Project {
    let mut p = Project::new("Glitch opener", Comp::new("Main", 1080, 1920, 60.0, 3.0));
    let c = p.comp_mut();
    c.background = [0x08, 0x08, 0x0C];
    let tid = c.add_layer(LayerKind::Text { text: "KHAOS".into(), size: 200.0, color: [255, 255, 255] }, "Title");
    if let Some(l) = c.layers.iter_mut().find(|l| l.id == tid) {
        l.transform.scale.keys = keys(&[(0.0, 180.0), (0.28, 100.0)], Ease::EaseOut);
        let mut g = Effect::new(EffectKind::Glitch);
        if let Some(a) = g.params.first_mut() {
            a.keys = keys(&[(0.0, 95.0), (0.35, 10.0), (1.2, 80.0), (1.5, 0.0)], Ease::EaseOut);
        }
        l.effects.push(g);
        let mut sh = Effect::new(EffectKind::Shake);
        if let Some(a) = sh.params.first_mut() {
            a.keys = keys(&[(0.0, 50.0), (0.3, 0.0)], Ease::EaseOut);
        }
        l.effects.push(sh);
    }
    p
}

impl MobileApp {
    pub(crate) fn templates(&mut self, ui: &mut egui::Ui, now: f64) {
        let age = self.enter_age(now);
        let mut pick = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin { left: PAD, right: PAD, top: 16, bottom: 24 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                Self::title_row(ui, "Templates", None);
                egui::ScrollArea::horizontal().id_salt("tpl_filters").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for (k, label) in ["All", "Edits", "Text", "Transitions", "3D & FX"].iter().enumerate() {
                            if ui::chip(ui, label, self.tpl_filter == k).clicked() {
                                self.tpl_filter = k;
                            }
                        }
                    });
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
            Some(0) => Some(beat_punch()),
            Some(1) => Some(stripe_wipe()),
            Some(2) => Some(lyric_captions()),
            Some(3) => Some(halftone_flash()),
            Some(4) => Some(kinetic_title()),
            Some(5) => Some(circle_reveal()),
            Some(6) => Some(neon_star()),
            Some(7) => Some(showcase_3d()),
            Some(8) => Some(particle_burst()),
            Some(9) => Some(glitch_opener()),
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
            clip.rect_filled(r, ui::R, crate::ui::SELECTED);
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
            clip.rect_filled(r, ui::R, crate::ui::DEEP);
            for (i, c) in [Color32::from_rgb(0x0E, 0x2A, 0x99), BRAND, Color32::from_rgb(0x7C, 0x9B, 0xFF)].into_iter().enumerate() {
                let y = r.min.y + r.height() * (0.38 + 0.16 * i as f32);
                let s = r.width() * 0.28;
                clip.add(egui::Shape::convex_polygon(vec![pos2(r.min.x - 10.0, y + s), pos2(r.max.x + 10.0, y - s), pos2(r.max.x + 10.0, y - s + r.height() * 0.13), pos2(r.min.x - 10.0, y + s + r.height() * 0.13)], c, Stroke::NONE));
            }
        }
        2 => {
            clip.rect_filled(r, ui::R, crate::ui::PANEL);
            clip.text(pos2(r.min.x + 14.0, r.center().y - 12.0), Align2::LEFT_CENTER, "say it", theme::medium(22.0), TEXT);
            clip.text(pos2(r.min.x + 14.0, r.center().y + 12.0), Align2::LEFT_CENTER, "louder", theme::medium(22.0), BRAND_TEXT);
        }
        3 => {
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
        4 => {
            clip.rect_filled(r, ui::R, Color32::from_rgb(0x0E, 0x10, 0x18));
            clip.text(r.center() + vec2(0.0, -8.0), Align2::CENTER_CENTER, "MOTION", theme::medium(20.0), TEXT);
            clip.hline(r.center().x - 36.0..=r.center().x + 36.0, r.center().y + 14.0, Stroke::new(3.0, BRAND));
        }
        5 => {
            clip.rect_filled(r, ui::R, crate::ui::DEEP);
            clip.circle_filled(r.center(), r.width() * 0.32, BRAND);
            clip.circle_stroke(r.center(), r.width() * 0.36, Stroke::new(1.5, Color32::from_rgb(0xF5, 0xB8, 0x41)));
            clip.text(r.center(), Align2::CENTER_CENTER, "REVEAL", theme::medium(14.0), Color32::WHITE);
        }
        6 => {
            clip.rect_filled(r, ui::R, Color32::from_rgb(0x09, 0x0A, 0x16));
            let c = r.center();
            let pts: Vec<_> = (0..10)
                .map(|i| {
                    let a = i as f32 * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2;
                    let rad = if i % 2 == 0 { r.width() * 0.34 } else { r.width() * 0.15 };
                    c + vec2(a.cos(), a.sin()) * rad
                })
                .collect();
            clip.add(egui::Shape::closed_line(pts, Stroke::new(2.2, BRAND_TEXT)));
        }
        7 => {
            clip.rect_filled(r, ui::R, Color32::from_rgb(0x10, 0x12, 0x1D));
            let c = r.center();
            let rad = r.width() * 0.28;
            let pts: Vec<_> = (0..6)
                .map(|i| {
                    let a = i as f32 * std::f32::consts::TAU / 6.0 - std::f32::consts::FRAC_PI_2;
                    c + vec2(a.cos(), a.sin()) * rad
                })
                .collect();
            clip.add(egui::Shape::convex_polygon(pts.clone(), BRAND.gamma_multiply(0.35), Stroke::new(1.8, BRAND_TEXT)));
            for idx in [1, 3, 5] {
                clip.line_segment([c, pts[idx]], Stroke::new(1.5, BRAND_TEXT));
            }
        }
        8 => {
            clip.rect_filled(r, ui::R, Color32::from_rgb(0x0A, 0x09, 0x10));
            let c = r.center();
            for (dx, dy, rad, col) in [
                (-28.0, -24.0, 5.0, Color32::from_rgb(0xFF, 0xDC, 0x78)),
                (22.0, -30.0, 3.5, Color32::from_rgb(0xFF, 0x99, 0x44)),
                (6.0, 4.0, 7.0, Color32::from_rgb(0xFF, 0xEE, 0xA0)),
                (-18.0, 26.0, 4.0, Color32::from_rgb(0xFF, 0x6A, 0x33)),
                (30.0, 18.0, 4.5, Color32::from_rgb(0xFF, 0xDC, 0x78)),
            ] {
                clip.circle_filled(c + vec2(dx, dy), rad, col);
            }
        }
        _ => {
            clip.rect_filled(r, ui::R, Color32::from_rgb(0x08, 0x08, 0x0C));
            clip.text(r.center() + vec2(-2.0, 0.0), Align2::CENTER_CENTER, "KHAOS", theme::medium(22.0), Color32::from_rgb(0xFF, 0x45, 0x60));
            clip.text(r.center() + vec2(2.0, 0.0), Align2::CENTER_CENTER, "KHAOS", theme::medium(22.0), Color32::from_rgb(0x45, 0xE6, 0xFF));
            clip.text(r.center(), Align2::CENTER_CENTER, "KHAOS", theme::medium(22.0), TEXT);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn templates_are_valid_projects() {
        for p in [
            super::beat_punch(),
            super::stripe_wipe(),
            super::lyric_captions(),
            super::halftone_flash(),
            super::kinetic_title(),
            super::circle_reveal(),
            super::neon_star(),
            super::showcase_3d(),
            super::particle_burst(),
            super::glitch_opener(),
        ] {
            assert!(!p.comp().layers.is_empty());
            assert!(p.comp().layers.iter().all(|l| l.end > l.start), "{}", p.name);
        }
    }
}
