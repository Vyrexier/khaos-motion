//! Khaos Motion for phones (Vault: 75 - Mobile (Android)). The same engine, colors, fonts and
//! motion (expo glide) as the desktop app; a touch UI of its own.
//! Flow: intro → Home (tabs: Home, Projects, [+], Templates, Settings) → New project sheet → editor.
//! `cargo run -p km_mobile` shows it in a phone-sized window on the PC.
mod editor;
mod ui;

use egui::{Align2, Color32, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use km_core::anim::{Ease, Key};
use km_core::project::{Comp, LayerKind, Project};
use km_core::settings::{Settings, UiAnimation};
use km_engine::render::Renderer;
use km_engine::theme::{self, BRAND, BRAND_TEXT, LINE, MUTED, PANEL, RAISED, TEXT, TEXT2, glide};
use ui::{Icon, R, TOUCH};

const LOGO: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/khaos-k.png"));
const VERSION: &str = env!("CARGO_PKG_VERSION");

const ASPECTS: [(&str, Option<(u32, u32)>); 6] = [("16:9", Some((16, 9))), ("9:16", Some((9, 16))), ("4:5", Some((4, 5))), ("1:1", Some((1, 1))), ("4:3", Some((4, 3))), ("Custom", None)];
/// short side in pixels
const RESOLUTIONS: [(&str, u32); 4] = [("720p", 720), ("1080p", 1080), ("1440p", 1440), ("4K", 2160)];
const FPS: [u32; 4] = [24, 25, 30, 60];
/// Home quick-start sizes: name, what it's for, index into ASPECTS
const PRESETS: [(&str, &str, usize); 4] = [("Shorts", "9:16", 1), ("YouTube", "16:9", 0), ("Post", "4:5", 2), ("Square", "1:1", 3)];
const TIPS: [(&str, &str); 3] = [
    ("Two keyframes make motion", "Set a value, move in time, change it"),
    ("Tap the picture to play", "Drag the bar under it to scrub"),
    ("Cut on the beat", "On the PC: Mark beats, then snap cuts to them"),
];
const BACKGROUNDS: [(&str, [u8; 3]); 5] = [("Black", [0x0B, 0x0B, 0x0C]), ("Night", [0x16, 0x1A, 0x2E]), ("White", [0xF4, 0xF4, 0xF2]), ("Blue", [0x1C, 0x4F, 0xFD]), ("Green", [0x00, 0xC8, 0x3C])];

/// The sample project: a card and a title that animate in.
pub fn demo_project() -> Project {
    let mut comp = Comp::new("Main", 1080, 1920, 30.0, 4.0);
    comp.background = [0x16, 0x1A, 0x2E];
    let mut p = Project::new("Sample: first motion", comp);
    let c = p.comp_mut();
    let card = c.add_layer(LayerKind::Solid { color: [0x1C, 0x4F, 0xFD], width: 700, height: 700 }, "Card");
    let l = c.layers.iter_mut().find(|l| l.id == card).expect("card");
    l.transform.rotation.keys = vec![Key::new(0.0, -12.0), Key::new(2.0, 12.0), Key::new(4.0, -12.0)];
    l.transform.rotation.keys.iter_mut().for_each(|k| Ease::Easy.apply(k));
    l.transform.scale.keys = vec![Key::new(0.0, 60.0), Key::new(1.0, 100.0)];
    Ease::EaseOut.apply(&mut l.transform.scale.keys[1]);
    let title = c.add_layer(LayerKind::Text { text: "KHAOS MOTION".into(), size: 120.0, color: [255, 255, 255] }, "Title");
    let t = c.layers.iter_mut().find(|l| l.id == title).expect("title");
    t.transform.y.keys = vec![Key::new(0.0, 1700.0), Key::new(1.2, 1450.0)];
    Ease::EaseOut.apply(&mut t.transform.y.keys[1]);
    t.transform.opacity.keys = vec![Key::new(0.0, 0.0), Key::new(1.0, 100.0)];
    p
}

/// Width and height for an aspect and a resolution (the short side), both even.
pub fn frame_size(aspect: (u32, u32), short: u32) -> (u32, u32) {
    let (a, b) = aspect;
    let even = |v: f64| ((v / 2.0).round() as u32 * 2).max(2);
    if a >= b { (even(short as f64 * a as f64 / b as f64), short) } else { (short, even(short as f64 * b as f64 / a as f64)) }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Home,
    Projects,
    Templates,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Screen {
    Intro,
    Tabs(Tab),
    Editor(usize),
}

struct Sheet {
    name: String,
    aspect: usize,
    custom: (u32, u32),
    res: usize,
    /// index into FPS, or FPS.len() for a custom rate
    fps: usize,
    custom_fps: f64,
    bg: usize,
    opened: f64,
    closing: Option<f64>,
}

pub struct MobileApp {
    settings: Settings,
    screen: Screen,
    since: f64,
    projects: Vec<Project>,
    sheet: Option<Sheet>,
    renderer: Option<Renderer>,
    logo: Option<egui::TextureHandle>,
    time: f64,
    playing: bool,
    last: Option<f64>,
    toast: Option<(String, f64)>,
    intro_t: f64,
    edit: editor::EditState,
    /// when each project was made (unix seconds), for the Projects list
    created: std::collections::HashMap<uuid::Uuid, u64>,
    /// Projects list order: 0 newest, 1 oldest, 2 name
    sort: usize,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a.max(1) } else { gcd(b, a % b) }
}

/// "9 December 2026" from unix seconds (UTC), without a date library.
pub fn date_label(secs: u64) -> String {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    format!("{d} {} {y}", MONTHS[(m - 1) as usize])
}

impl MobileApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let renderer = cc.wgpu_render_state.as_ref().map(|rs| Renderer::new(rs, theme::DISPLAY_FONT));
        theme::install_fonts(&cc.egui_ctx);
        let sample = demo_project();
        let settings = Settings::default();
        Self::style(&cc.egui_ctx, &settings);
        MobileApp { settings, screen: Screen::Intro, since: 0.0, projects: vec![sample.clone()], sheet: None, renderer, logo: None, time: 0.0, playing: true, last: None, toast: None, intro_t: 0.0, edit: editor::EditState::default(), created: [(sample.id, unix_now())].into_iter().collect(), sort: 0 }
    }

    /// Desktop theme, then sizes for fingers.
    fn style(ctx: &egui::Context, s: &Settings) {
        theme::apply(ctx, s);
        ctx.all_styles_mut(|st| {
            st.spacing.interact_size.y = TOUCH;
            st.spacing.item_spacing = vec2(10.0, 8.0);
            st.spacing.button_padding = vec2(14.0, 10.0);
            st.text_styles.insert(egui::TextStyle::Body, theme::body(15.0));
            st.text_styles.insert(egui::TextStyle::Button, theme::body(15.0));
            st.scroll_animation = egui::style::ScrollAnimation::duration(0.25);
        });
    }

    fn go(&mut self, s: Screen, now: f64) {
        if self.screen != s {
            self.screen = s;
            self.since = now;
        }
    }

    fn open_sheet(&mut self, now: f64, aspect: usize) {
        let n = self.projects.len() + 1;
        self.sheet = Some(Sheet { name: format!("Project {n}"), aspect, custom: (1080, 1080), res: 1, fps: 2, custom_fps: 30.0, bg: 1, opened: now, closing: None });
    }
}

/// System bars drawn over the app on Android (status bar on top, gesture bar below).
/// shortcut: fixed sizes, read the real WindowInsets through JNI when they matter (notches, tablets)
fn insets() -> (f32, f32) {
    if cfg!(target_os = "android") { (30.0, 18.0) } else { (0.0, 0.0) }
}

fn ease_out(t: f64) -> f32 {
    theme::expo_out(t as f32)
}

pub(crate) fn timecode(t: f64, fps: f64) -> String {
    let frames = (t * fps).round() as i64;
    let fps_i = fps.round().max(1.0) as i64;
    let secs = frames / fps_i;
    format!("{}:{:02}.{:02}", secs / 60, secs % 60, frames % fps_i)
}

impl eframe::App for MobileApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        if self.logo.is_none()
            && let Ok(img) = image::load_from_memory(LOGO)
        {
            let img = img.to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img);
            self.logo = Some(ctx.load_texture("logo", ci, egui::TextureOptions::LINEAR));
        }
        if self.playing {
            if let Some(last) = self.last {
                let d = self.projects.first().map(|p| p.comp().duration).unwrap_or(1.0);
                let dur = match self.screen {
                    Screen::Editor(i) => self.projects.get(i).map(|p| p.comp().duration).unwrap_or(d),
                    _ => d,
                };
                self.time = (self.time + now - last) % dur.max(0.1);
            }
            ctx.request_repaint();
        }
        self.last = Some(now);

        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, theme::BG);
        let (top, bottom) = insets();
        // phones use the whole width; tablets get a centered column until the desktop layout lands
        let col = Rect::from_center_size(full.center(), vec2(full.width().min(560.0), full.height()));
        let area = Rect::from_min_max(pos2(col.min.x, col.min.y + top), pos2(col.max.x, col.max.y - bottom));

        match self.screen {
            Screen::Intro => self.intro(ui, area, now),
            Screen::Tabs(tab) => {
                let nav_h = 68.0;
                let content = area.with_max_y(area.max.y - nav_h);
                self.with_transition(ui, content, now, |app, ui| match tab {
                    Tab::Home => app.home(ui, frame, now),
                    Tab::Projects => app.projects_screen(ui, now),
                    Tab::Templates => app.templates(ui),
                    Tab::Settings => app.settings_screen(ui),
                });
                self.nav(ui, Rect::from_min_max(pos2(area.min.x, area.max.y - nav_h), area.max), tab, now);
            }
            Screen::Editor(i) => self.with_transition(ui, area, now, |app, ui| app.editor(ui, frame, i, now)),
        }
        self.sheet_ui(ui, full, area, now);
        if let Some((msg, until)) = &self.toast {
            if now < *until {
                let r = Rect::from_center_size(pos2(full.center().x, area.max.y - 110.0), vec2((full.width() - 32.0).min(420.0), 48.0));
                ui.painter().rect(r, R, theme::RAISED2, Stroke::new(1.0, LINE), StrokeKind::Inside);
                ui.painter().text(r.center(), Align2::CENTER_CENTER, msg, theme::body(14.0), TEXT);
                ctx.request_repaint();
            } else {
                self.toast = None;
            }
        }
    }
}

impl MobileApp {
    /// Slide in from the right and fade, for every screen change.
    fn with_transition(&mut self, ui: &mut egui::Ui, rect: Rect, now: f64, add: impl FnOnce(&mut Self, &mut egui::Ui)) {
        let k = if theme::motion(ui.ctx()) == 0.0 { 1.0 } else { ease_out((now - self.since) / 0.3) };
        if k < 1.0 {
            ui.ctx().request_repaint();
        }
        let r = rect.translate(vec2((1.0 - k) * 28.0, 0.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(rect);
        child.multiply_opacity(k);
        add(self, &mut child);
    }

    fn intro(&mut self, ui: &mut egui::Ui, area: Rect, now: f64) {
        // its own clock, stepped at most 1/30 s a frame: the first frames on a phone can take a
        // second (GPU start-up) and must not use up the animation before anything is on screen
        self.intro_t += ui.ctx().input(|i| i.stable_dt).min(1.0 / 30.0) as f64;
        let age = self.intro_t;
        let p = ui.painter();
        let pop = theme::expo_out(((age - 0.1) / 0.5) as f32);
        if let Some(l) = &self.logo {
            let r = Rect::from_center_size(area.center() - vec2(0.0, 30.0), vec2(96.0, 96.0) * pop.max(0.01));
            p.image(l.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        let a = ease_out((age - 0.45) / 0.35);
        let mark = ui::wordmark(p, area.center() + vec2(0.0, 48.0 + (1.0 - a) * 10.0), 26.0, Align2::CENTER_CENTER);
        p.rect_filled(mark.expand(4.0), 0.0, theme::BG.gamma_multiply(1.0 - a));
        ui.ctx().request_repaint();
        if age > 1.35 {
            self.go(Screen::Tabs(Tab::Home), now);
        }
    }

    fn top_bar(&self, ui: &mut egui::Ui, title: Option<&str>) {
        ui.horizontal(|ui| {
            ui.set_height(56.0);
            ui.add_space(14.0);
            if let Some(l) = &self.logo {
                ui.add(egui::Image::new(l).fit_to_exact_size(vec2(30.0, 30.0)).corner_radius(4));
            }
            ui.add_space(4.0);
            match title {
                Some(t) => {
                    ui.label(RichText::new(t).font(theme::medium(20.0)).color(TEXT));
                }
                None => {
                    let (r, _) = ui.allocate_exact_size(vec2(180.0, 30.0), Sense::hover());
                    ui::wordmark(ui.painter(), r.left_center(), 19.0, Align2::LEFT_CENTER);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(16.0);
                ui.label(RichText::new(format!("v{VERSION}")).font(theme::mono(12.0)).color(MUTED));
            });
        });
    }

    fn home(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame, now: f64) {
        self.top_bar(ui, None);
        let age = now - self.since;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 4)).show(ui, |ui| {
                let w = ui.available_width();
                // hero: the sample playing live on the left, the way in on the right
                let (y, a) = ui::card_motion(ui, egui::Id::unique("hero"), 0, age);
                let (rect, _) = ui.allocate_exact_size(vec2(w, 236.0), Sense::hover());
                let rect = rect.translate(vec2(0.0, y));
                let p = ui.painter().with_clip_rect(ui.clip_rect());
                ui::panel_rect(&p, rect);
                let pv_h = rect.height() - 24.0;
                let preview = Rect::from_min_size(rect.min + vec2(12.0, 12.0), vec2(pv_h * 9.0 / 16.0, pv_h));
                p.rect_filled(preview, 2.0, theme::DEEP);
                if let (Some(r), Some(rs), Some(sample)) = (self.renderer.as_mut(), frame.wgpu_render_state(), self.projects.first()) {
                    let comp = sample.comp();
                    let ppp = ui.ctx().pixels_per_point();
                    let (tex, _) = r.render(rs, comp, &sample.comps, &sample.media, self.time, (preview.width() * ppp / comp.width as f32).clamp(0.05, 1.0), false);
                    p.image(tex, preview, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(a));
                }
                let text_r = Rect::from_min_max(pos2(preview.max.x + 16.0, rect.min.y + 16.0), rect.max - vec2(14.0, 14.0));
                let mut tui = ui.new_child(egui::UiBuilder::new().max_rect(text_r));
                tui.multiply_opacity(a);
                tui.label(RichText::new("Start here").font(theme::medium(21.0)).color(TEXT));
                tui.label(RichText::new("Pick a size, add text, set two keyframes. That's an animation.").font(theme::body(14.0)).color(TEXT2));
                tui.add_space(tui.available_height() - 2.0 * (TOUCH + 4.0) - 8.0);
                let bw = tui.available_width();
                if ui::button(&mut tui, "New project", true, bw).clicked() {
                    self.open_sheet(now, 1);
                }
                tui.add_space(8.0);
                if ui::button(&mut tui, "Open sample", false, bw).clicked() {
                    self.time = 0.0;
                    self.go(Screen::Editor(0), now);
                }

                // one tap to the usual sizes
                ui::section(ui, "Quick start");
                // rows fit the width: a sideways-scrolling row would catch the finger and stop the page scrolling
                let mut quick = None;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let tw = (w - 8.0 * (PRESETS.len() - 1) as f32) / PRESETS.len() as f32;
                    for (k, (name, sub, aspect)) in PRESETS.iter().enumerate() {
                        if ui::preset_tile(ui, name, sub, ASPECTS[*aspect].1.map(|(a, b)| a as f32 / b as f32), tw, 1 + k, age).clicked() {
                            quick = Some(*aspect);
                        }
                    }
                });
                if let Some(aspect) = quick {
                    self.open_sheet(now, aspect);
                }

                // recent work, sideways so nothing is cut in half
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Recent").font(theme::medium(15.0)).color(TEXT2));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Label::new(RichText::new("See all").font(theme::body(14.0)).color(BRAND_TEXT)).sense(Sense::click())).clicked() {
                            self.go(Screen::Tabs(Tab::Projects), now);
                        }
                    });
                });
                ui.add_space(6.0);
                let mut open = None;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let tw = (w - 20.0) / 3.0;
                    for (k, (i, p)) in self.projects.iter().enumerate().rev().take(3).enumerate() {
                        if ui::project_tile(ui, p, tw, 6 + k, age, i).clicked() {
                            open = Some(i);
                        }
                    }
                });
                if let Some(i) = open {
                    self.time = 0.0;
                    self.go(Screen::Editor(i), now);
                }

                // short, real tips for the first minutes
                ui::section(ui, "Tips");
                for (k, (title, body)) in TIPS.iter().enumerate() {
                    let (y, a) = ui::card_motion(ui, egui::Id::unique(("tip", k)), 9 + k, age);
                    let (rect, _) = ui.allocate_exact_size(vec2(w, 74.0), Sense::hover());
                    let rect = rect.translate(vec2(0.0, y));
                    let p = ui.painter().with_clip_rect(ui.clip_rect());
                    ui::panel_rect(&p, rect);
                    let n = Rect::from_min_size(rect.min + vec2(14.0, 16.0), vec2(26.0, 26.0));
                    p.rect_filled(n, 2.0, theme::SELECTED.gamma_multiply(a));
                    p.text(n.center(), Align2::CENTER_CENTER, format!("{}", k + 1), theme::mono(13.0), BRAND_TEXT.gamma_multiply(a));
                    p.text(pos2(n.max.x + 12.0, rect.min.y + 22.0), Align2::LEFT_CENTER, *title, theme::medium(15.0), TEXT.gamma_multiply(a));
                    p.text(pos2(n.max.x + 12.0, rect.min.y + 48.0), Align2::LEFT_CENTER, *body, theme::body(13.0), TEXT2.gamma_multiply(a));
                    ui.add_space(8.0);
                }
                ui.add_space(12.0);
                ui.label(RichText::new(format!("New in {VERSION}: 3D, Glitch, Halftone, Bloom, voice over and this phone app")).font(theme::body(12.0)).color(MUTED));
                ui.add_space(24.0);
            });
        });
    }

    /// All projects as a list, newest first, under date headings; ⋯ opens duplicate / delete.
    fn projects_screen(&mut self, ui: &mut egui::Ui, now: f64) {
        self.top_bar(ui, Some("Projects"));
        let age = now - self.since;
        let mut order: Vec<usize> = (0..self.projects.len()).collect();
        let created = |p: &Project| self.created.get(&p.id).copied().unwrap_or(0);
        match self.sort {
            0 => order.sort_by_key(|i| std::cmp::Reverse(created(&self.projects[*i]))),
            1 => order.sort_by_key(|i| created(&self.projects[*i])),
            _ => order.sort_by_key(|i| self.projects[*i].name.to_lowercase()),
        }
        let mut open = None;
        let mut action: Option<(usize, u8)> = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 4)).show(ui, |ui| {
                let w = ui.available_width();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} on this phone", self.projects.len())).font(theme::body(13.0)).color(MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let names = ["Newest", "Oldest", "Name"];
                        egui::ComboBox::from_id_salt("sort").selected_text(RichText::new(format!("Sort: {}", names[self.sort])).font(theme::body(13.0)).color(TEXT2)).show_ui(ui, |ui| {
                            for (k, n) in names.iter().enumerate() {
                                ui.selectable_value(&mut self.sort, k, *n);
                            }
                        });
                    });
                });
                let mut last_day = None;
                for (k, &i) in order.iter().enumerate() {
                    let p = &self.projects[i];
                    let day = created(p) / 86_400;
                    if self.sort != 2 && last_day != Some(day) {
                        last_day = Some(day);
                        ui.add_space(12.0);
                        ui.label(RichText::new(date_label(created(p))).font(theme::medium(14.0)).color(TEXT2));
                        ui.add_space(4.0);
                    }
                    let (row, resp) = ui.allocate_exact_size(vec2(w, 104.0), Sense::click());
                    let (y, a) = ui::card_motion(ui, egui::Id::unique(("plist", p.id)), k, age);
                    let press = glide(ui.ctx(), resp.id.with("press"), if resp.is_pointer_button_down_on() { 0.97 } else { 1.0 });
                    let r = theme::scaled(row.translate(vec2(0.0, y)), press).shrink2(vec2(0.0, 4.0));
                    let pa = ui.painter().with_clip_rect(ui.clip_rect());
                    ui::panel_rect(&pa, r);
                    let comp = p.comp();
                    // thumbnail: the frame on its background, the length on it
                    let thumb = Rect::from_min_size(r.min + vec2(8.0, 8.0), vec2(118.0, r.height() - 16.0));
                    pa.rect_filled(thumb, 2.0, theme::DEEP);
                    let k2 = comp.width as f32 / comp.height as f32;
                    let f = if k2 >= thumb.width() / thumb.height() { vec2(thumb.width(), thumb.width() / k2) } else { vec2(thumb.height() * k2, thumb.height()) };
                    let [cr, cg, cb] = comp.background;
                    pa.rect_filled(Rect::from_center_size(thumb.center(), f * 0.94), 1.0, Color32::from_rgb(cr, cg, cb).gamma_multiply(a));
                    let len = crate::timecode(comp.duration, comp.fps);
                    let badge = Rect::from_min_size(thumb.left_bottom() + vec2(5.0, -22.0), vec2(len.len() as f32 * 7.4 + 10.0, 18.0));
                    pa.rect_filled(badge, 2.0, Color32::from_black_alpha(190));
                    pa.text(badge.center(), Align2::CENTER_CENTER, len, theme::mono(11.0), TEXT);
                    // name and the details in two columns
                    let x0 = thumb.max.x + 14.0;
                    ui::text_fit(&pa, pos2(x0, r.min.y + 22.0), &p.name, theme::medium(15.0), TEXT.gamma_multiply(a), r.max.x - x0 - 48.0);
                    let kb = serde_json::to_vec(p).map(|v| v.len()).unwrap_or(0) as f64 / 1024.0;
                    let ga = gcd(comp.width, comp.height);
                    let details = [(format!("{}:{}", comp.width / ga, comp.height / ga), format!("{}×{}", comp.width, comp.height)), (format!("{kb:.0} KB"), format!("{} fps", comp.fps))];
                    for (row_k, (left, right)) in details.iter().enumerate() {
                        let yy = r.min.y + 52.0 + row_k as f32 * 24.0;
                        pa.text(pos2(x0, yy), Align2::LEFT_CENTER, left, theme::mono(12.0), MUTED.gamma_multiply(a));
                        pa.text(pos2(x0 + 86.0, yy), Align2::LEFT_CENTER, right, theme::mono(12.0), MUTED.gamma_multiply(a));
                    }
                    // ⋯ menu
                    let more = Rect::from_center_size(pos2(r.max.x - 24.0, r.center().y), vec2(TOUCH, TOUCH));
                    let mresp = ui.interact(more, egui::Id::unique(("pmore", p.id)), Sense::click());
                    ui::icon(&pa, Rect::from_center_size(more.center(), vec2(22.0, 22.0)), Icon::More, TEXT2);
                    egui::Popup::menu(&mresp).show(|ui| {
                        if ui.button("Duplicate").clicked() {
                            action = Some((i, 0));
                        }
                        if ui.button("Delete").clicked() {
                            action = Some((i, 1));
                        }
                    });
                    if resp.clicked() {
                        open = Some(i);
                    }
                }
            });
        });
        match action {
            Some((i, 0)) => {
                let mut copy = self.projects[i].clone();
                copy.id = uuid::Uuid::new_v4();
                copy.name = format!("{} copy", copy.name);
                self.created.insert(copy.id, unix_now());
                self.projects.push(copy);
            }
            Some((i, _)) => {
                self.projects.remove(i);
            }
            None => {}
        }
        if let Some(i) = open {
            self.time = 0.0;
            self.go(Screen::Editor(i), now);
        }
    }

    fn templates(&mut self, ui: &mut egui::Ui) {
        self.top_bar(ui, Some("Templates"));
        egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 24)).show(ui, |ui| {
            ui.label(RichText::new("Ready-made animations to fill in").font(theme::medium(17.0)).color(TEXT));
            ui.label(RichText::new("Templates arrive with the next update. Each one opens as a normal project you can change.").font(theme::body(14.0)).color(TEXT2));
        });
    }

    fn settings_screen(&mut self, ui: &mut egui::Ui) {
        self.top_bar(ui, Some("Settings"));
        let mut changed = false;
        egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 8)).show(ui, |ui| {
            ui.label(RichText::new("App animation").font(theme::medium(15.0)).color(TEXT2));
            ui.horizontal(|ui| {
                for (label, v) in [("On", UiAnimation::On), ("Reduced", UiAnimation::Reduced), ("Off", UiAnimation::Off)] {
                    if ui::chip(ui, label, self.settings.appearance.animation == v, 96.0).clicked() {
                        self.settings.appearance.animation = v;
                        changed = true;
                    }
                }
            });
            ui.add_space(14.0);
            ui.label(RichText::new("Text size").font(theme::medium(15.0)).color(TEXT2));
            ui.horizontal(|ui| {
                for (label, v) in [("100%", 1.0), ("115%", 1.15), ("130%", 1.3)] {
                    if ui::chip(ui, label, (self.settings.appearance.ui_scale - v).abs() < 0.01, 96.0).clicked() {
                        self.settings.appearance.ui_scale = v;
                        changed = true;
                    }
                }
            });
            ui.add_space(22.0);
            ui.label(RichText::new(format!("Khaos Motion {VERSION}")).font(theme::medium(15.0)).color(TEXT));
            ui.label(RichText::new("Free software (GNU GPL v3). Based on Khaos Motion by KHAOS CLIP").font(theme::body(13.0)).color(MUTED));
        });
        if changed {
            Self::style(ui.ctx(), &self.settings);
        }
    }

    /// Bottom bar: four tabs and the create button raised in the middle.
    fn nav(&mut self, ui: &mut egui::Ui, rect: Rect, tab: Tab, now: f64) {
        let p = ui.painter();
        p.rect_filled(rect.expand2(vec2(0.0, 40.0)).with_min_y(rect.min.y), 0.0, PANEL);
        p.hline(rect.x_range(), rect.min.y, Stroke::new(1.0, LINE));
        let slots = [Some((Tab::Home, Icon::Home, "Home")), Some((Tab::Projects, Icon::Projects, "Projects")), None, Some((Tab::Templates, Icon::Templates, "Templates")), Some((Tab::Settings, Icon::Settings, "Settings"))];
        let w = rect.width() / slots.len() as f32;
        for (k, s) in slots.iter().enumerate() {
            let cell = Rect::from_min_size(pos2(rect.min.x + k as f32 * w, rect.min.y), vec2(w, rect.height()));
            let id = ui.scope_id().with(("nav", k));
            let resp = ui.interact(cell, id, Sense::click());
            match s {
                Some((t, ic, label)) => {
                    let on = *t == tab;
                    let lift = glide(ui.ctx(), id.with("on"), if on { 1.0 } else { 0.0 });
                    let c = if on { BRAND_TEXT } else { TEXT2 };
                    let p = ui.painter();
                    ui::icon(p, Rect::from_center_size(pos2(cell.center().x, cell.min.y + 24.0 - lift * 2.0), vec2(26.0, 26.0)), *ic, c);
                    p.text(pos2(cell.center().x, cell.min.y + 50.0), Align2::CENTER_CENTER, *label, theme::body(12.0), c);
                    p.rect_filled(Rect::from_center_size(pos2(cell.center().x, cell.min.y + 1.5), vec2(28.0 * lift, 3.0)), 1.0, BRAND);
                    if resp.clicked() && !on {
                        self.go(Screen::Tabs(*t), now);
                    }
                }
                None => {
                    let press = glide(ui.ctx(), id.with("press"), if resp.is_pointer_button_down_on() { 0.88 } else { 1.0 });
                    let b = theme::scaled(Rect::from_center_size(pos2(cell.center().x, cell.min.y + 18.0), vec2(58.0, 50.0)), press);
                    let p = ui.painter();
                    p.rect_filled(b.translate(vec2(0.0, 4.0)), 6, Color32::from_black_alpha(70));
                    p.rect_filled(b, 6, BRAND);
                    ui::icon(p, Rect::from_center_size(b.center(), vec2(28.0, 28.0)), Icon::Plus, Color32::WHITE);
                    if resp.clicked() {
                        self.open_sheet(now, 1);
                    }
                }
            }
        }
    }

    /// New project: slides up over a dimmed screen; Create opens the editor.
    fn sheet_ui(&mut self, ui: &mut egui::Ui, full: Rect, area: Rect, now: f64) {
        let Some(sheet) = &mut self.sheet else { return };
        let ctx = ui.ctx().clone();
        let k = match sheet.closing {
            Some(t) => 1.0 - ease_out((now - t) / 0.22),
            None => ease_out((now - sheet.opened) / 0.32),
        };
        if theme::motion(&ctx) > 0.0 && (k < 1.0 || sheet.closing.is_some()) {
            ctx.request_repaint();
        }
        if sheet.closing.is_some_and(|t| now - t > 0.22) {
            self.sheet = None;
            return;
        }
        let dim = ui.interact(full, egui::Id::unique("sheet_dim"), Sense::click());
        ui.painter().rect_filled(full, 0.0, Color32::from_black_alpha((150.0 * k) as u8));
        let h = (area.height() * 0.86).min(720.0);
        let top = area.max.y - h * k + (1.0 - k) * insets().1;
        let rect = Rect::from_min_max(pos2(area.min.x, top), pos2(area.max.x, full.max.y));
        ui.painter().rect(rect, egui::CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, PANEL, Stroke::new(1.0, LINE), StrokeKind::Inside);
        ui.painter().rect_filled(Rect::from_center_size(pos2(rect.center().x, rect.min.y + 10.0), vec2(40.0, 4.0)), 2.0, theme::RAISED2);
        let block = ui.interact(rect, egui::Id::unique("sheet_body"), Sense::click());
        let _ = block;
        if dim.clicked() && sheet.closing.is_none() {
            sheet.closing = Some(now);
        }
        let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(18.0, 22.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        let mut create = false;
        sui.horizontal(|ui| {
            ui.label(RichText::new("New project").font(theme::medium(22.0)).color(TEXT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui::icon_button(ui, Icon::Close, TEXT2).clicked() {
                    sheet.closing = Some(now);
                }
            });
        });
        sui.add_space(6.0);
        sui.add(egui::TextEdit::singleline(&mut sheet.name).font(theme::body(17.0)).desired_width(f32::INFINITY).margin(vec2(10.0, 10.0)));
        sui.add_space(14.0);
        sui.label(RichText::new("Shape").font(theme::medium(14.0)).color(TEXT2));
        sui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = ((ui.available_width() - 6.0 * 54.0) / 5.0).max(2.0);
            for (k, (label, ratio)) in ASPECTS.iter().enumerate() {
                if ui::aspect_tile(ui, label, ratio.map(|(a, b)| a as f32 / b as f32), sheet.aspect == k).clicked() {
                    sheet.aspect = k;
                }
            }
        });
        let (w, h) = match ASPECTS[sheet.aspect].1 {
            Some(a) => frame_size(a, RESOLUTIONS[sheet.res].1),
            None => sheet.custom,
        };
        sui.add_space(12.0);
        if ASPECTS[sheet.aspect].1.is_none() {
            sui.horizontal(|ui| {
                ui.label(RichText::new("Size").font(theme::medium(14.0)).color(TEXT2));
                ui.add(egui::DragValue::new(&mut sheet.custom.0).range(16..=8192).suffix(" w"));
                ui.add(egui::DragValue::new(&mut sheet.custom.1).range(16..=8192).suffix(" h"));
            });
        } else {
            sui.horizontal(|ui| {
                ui.label(RichText::new("Resolution").font(theme::medium(14.0)).color(TEXT2));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(format!("{w} × {h}")).font(theme::mono(13.0)).color(MUTED));
                });
            });
            sui.horizontal(|ui| {
                let cw = (ui.available_width() - 30.0) / 4.0;
                for (k, (label, _)) in RESOLUTIONS.iter().enumerate() {
                    if ui::chip(ui, label, sheet.res == k, cw).clicked() {
                        sheet.res = k;
                    }
                }
            });
        }
        sui.add_space(12.0);
        sui.label(RichText::new("Frame rate").font(theme::medium(14.0)).color(TEXT2));
        sui.horizontal(|ui| {
            let cw = (ui.available_width() - 40.0) / 5.0;
            for (k, f) in FPS.iter().enumerate() {
                if ui::chip(ui, &format!("{f}"), sheet.fps == k, cw).clicked() {
                    sheet.fps = k;
                }
            }
            if ui::chip(ui, "Custom", sheet.fps == FPS.len(), cw).clicked() {
                sheet.fps = FPS.len();
            }
        });
        if sheet.fps == FPS.len() {
            sui.add_space(4.0);
            sui.horizontal(|ui| {
                ui.label(RichText::new("Frames per second").font(theme::body(14.0)).color(TEXT2));
                ui.add(egui::DragValue::new(&mut sheet.custom_fps).range(1.0..=240.0).speed(0.1).max_decimals(3).suffix(" fps"));
            });
            sui.horizontal(|ui| {
                let cw = (ui.available_width() - 40.0) / 5.0;
                for v in [12.0, 23.976, 29.97, 50.0, 120.0] {
                    if ui::chip(ui, &format!("{v}"), (sheet.custom_fps - v).abs() < 1e-6, cw).clicked() {
                        sheet.custom_fps = v;
                    }
                }
            });
        }
        sui.add_space(12.0);
        sui.label(RichText::new("Background").font(theme::medium(14.0)).color(TEXT2));
        sui.horizontal(|ui| {
            for (k, (name, rgb)) in BACKGROUNDS.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(TOUCH, TOUCH), Sense::click());
                let on = sheet.bg == k;
                let s = glide(ui.ctx(), resp.id.with("on"), if on { 1.0 } else { 0.0 });
                ui.painter().rect(r.shrink(4.0 - s * 2.0), R, Color32::from_rgb(rgb[0], rgb[1], rgb[2]), Stroke::new(if on { 2.0 } else { 1.0 }, if on { BRAND_TEXT } else { LINE }), StrokeKind::Outside);
                if resp.on_hover_text(*name).clicked() {
                    sheet.bg = k;
                }
            }
            ui.label(RichText::new(BACKGROUNDS[sheet.bg].0).font(theme::body(14.0)).color(MUTED));
        });
        sui.add_space(20.0);
        let cw = sui.available_width();
        if ui::button(&mut sui, "Create", true, cw).clicked() {
            create = true;
        }
        if create {
            let fps = FPS.get(sheet.fps).map(|f| *f as f64).unwrap_or(sheet.custom_fps.clamp(1.0, 240.0));
            let mut comp = Comp::new("Main", w, h, fps, 5.0);
            comp.background = BACKGROUNDS[sheet.bg].1;
            let name = if sheet.name.trim().is_empty() { "Untitled".to_owned() } else { sheet.name.trim().to_owned() };
            sheet.closing = Some(now);
            let np = Project::new(&name, comp);
            self.created.insert(np.id, unix_now());
            self.projects.push(np);
            self.time = 0.0;
            self.playing = false;
            let i = self.projects.len() - 1;
            self.go(Screen::Editor(i), now);
        }
        let _ = RAISED;
    }

    fn editor(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame, i: usize, now: f64) {
        let area = ui.max_rect();
        let Some(project) = self.projects.get_mut(i) else { return };
        match editor::show(ui, area, project, &mut self.edit, self.renderer.as_mut(), frame.wgpu_render_state(), &mut self.time, &mut self.playing) {
            editor::Out::Back => {
                self.edit = editor::EditState::default();
                self.playing = true;
                self.go(Screen::Tabs(Tab::Home), now);
            }
            editor::Out::Toast(m) => self.toast = Some((m, now + 2.5)),
            editor::Out::None => {}
        }
    }
}

fn options() -> eframe::NativeOptions {
    eframe::NativeOptions { renderer: eframe::Renderer::Wgpu, ..Default::default() }
}

/// Phone-sized window on the PC, for working on the UI without the emulator.
pub fn run_desktop() -> eframe::Result {
    let mut o = options();
    o.viewport = egui::ViewportBuilder::default().with_title("Khaos Motion (phone preview)").with_inner_size([412.0, 860.0]);
    eframe::run_native("Khaos Motion Mobile", o, Box::new(|cc| Ok(Box::new(MobileApp::new(cc)))))
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("khaos-motion"));
    let mut o = options();
    o.android_app = Some(app);
    if let Err(e) = eframe::run_native("Khaos Motion", o, Box::new(|cc| Ok(Box::new(MobileApp::new(cc))))) {
        log::error!("Khaos Motion stopped: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_project_is_valid() {
        let p = demo_project();
        assert_eq!(p.comp().layers.len(), 2);
        assert!(p.comp().layers.iter().all(|l| l.end > l.start));
    }

    #[test]
    fn sizes_for_each_shape() {
        assert_eq!(frame_size((16, 9), 1080), (1920, 1080));
        assert_eq!(frame_size((9, 16), 1080), (1080, 1920));
        assert_eq!(frame_size((4, 5), 1080), (1080, 1350));
        assert_eq!(frame_size((1, 1), 720), (720, 720));
        assert_eq!(frame_size((4, 3), 2160), (2880, 2160));
        assert_eq!(timecode(65.5, 30.0), "1:05.15");
    }
}

#[cfg(test)]
mod date_tests {
    #[test]
    fn dates() {
        assert_eq!(super::date_label(0), "1 January 1970");
        assert_eq!(super::date_label(1_796_774_400), "9 December 2026");
        assert_eq!(super::date_label(951_782_400), "29 February 2000");
    }
}
