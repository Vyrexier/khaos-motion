//! Khaos Motion for phones (Vault: 75 - Mobile (Android)). The same engine, colors, fonts and
//! motion as the desktop app; a touch UI of its own, laid out as the "mobile screens" design (v3).
//! Flow: splash → tabs (Home, Projects, Templates, Settings) → New project sheet → editor → export.
//! `cargo run -p km_mobile` shows it in a phone-sized window on the PC.
mod editor;
mod gallery;
mod mcp;
mod motion;
mod screens;
mod store;
mod ui;

use egui::{Rect, Stroke, StrokeKind, pos2, vec2};
use km_core::anim::{Ease, Key};
use km_core::project::{Comp, LayerKind, Project};
use km_core::settings::Settings;
use km_engine::render::Renderer;
use km_engine::theme::{self, LINE, TEXT};
use std::collections::HashMap;
use std::path::PathBuf;
use ui::TOUCH;

const VERSION: &str = env!("CARGO_PKG_VERSION");

const ASPECTS: [(&str, Option<(u32, u32)>); 6] = [("9:16", Some((9, 16))), ("16:9", Some((16, 9))), ("1:1", Some((1, 1))), ("4:5", Some((4, 5))), ("4:3", Some((4, 3))), ("Custom", None)];
/// short side in pixels
const RESOLUTIONS: [(&str, u32); 4] = [("720p", 720), ("1080p", 1080), ("1440p", 1440), ("4K", 2160)];
const FPS: [u32; 3] = [24, 30, 60];
const BACKGROUNDS: [(&str, [u8; 3]); 4] = [("Black", [0x00, 0x00, 0x00]), ("White", [0xFF, 0xFF, 0xFF]), ("Khaos blue", [0x1C, 0x4F, 0xFD]), ("Night", [0x16, 0x1A, 0x2E])];
/// Preview resolution: Auto (the screen's own pixels), or a share of the comp's size.
const QUALITY: [&str; 4] = ["Auto", "Full", "Half", "Quarter"];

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
    Export(usize),
    Gallery,
}

pub struct MobileApp {
    settings: Settings,
    /// Settings › Editor › Desktop mode: the PC layout when the phone is sideways
    desktop_mode: bool,
    /// index into FPS for new projects
    default_fps: usize,
    /// index into QUALITY: how sharp the viewer renders
    quality: usize,
    /// RAM & disk preview cache budgets in MB (configurable in Settings › Performance)
    ram_limit_mb: u32,
    disk_cache_mb: u32,
    /// project cover thumbnails (rendered project frames or random gallery covers)
    covers: HashMap<uuid::Uuid, egui::TextureHandle>,
    cover_asked: std::collections::HashSet<uuid::Uuid>,
    cover_tx: std::sync::mpsc::Sender<(uuid::Uuid, [usize; 2], Vec<u8>)>,
    cover_rx: std::sync::mpsc::Receiver<(uuid::Uuid, [usize; 2], Vec<u8>)>,
    screen: Screen,
    /// the screen before, for the kind of transition, and screens opened so far
    from: Screen,
    seen: Vec<Screen>,
    first_visit: bool,
    /// a screen change happened: its spring starts over next frame
    kick_screen: bool,
    since: f64,
    projects: Vec<Project>,
    /// when each project was made and last edited (unix seconds)
    created: HashMap<uuid::Uuid, u64>,
    edited: HashMap<uuid::Uuid, u64>,
    sheet: Option<screens::sheet::Sheet>,
    renderer: Option<Renderer>,
    time: f64,
    playing: bool,
    last: Option<f64>,
    toast: Option<(String, f64)>,
    intro_t: f64,
    edit: editor::EditState,
    /// Projects list: sort (0 recent, 1 name, 2 size, 3 length) and search text
    sort: usize,
    search: String,
    /// Templates filter chip
    tpl_filter: usize,
    export: screens::export::ExportState,
    /// where exports are written (the app's own folder on Android)
    data_dir: PathBuf,
    gallery: screens::gallery::GalleryState,
    /// a project's Open / Rename / Duplicate / Delete sheet
    actions: Option<screens::actions::Actions>,
    gallery_target: screens::gallery::Target,
    /// AI tools over USB / Wi-Fi, and what they wait for (a screenshot, a touch being played)
    mcp: Option<mcp::Bridge>,
    mcp_pending: mcp::Pending,
    /// sound out (made when an editor first opens, so the app doesn't hold the speaker before)
    audio: Option<km_engine::audio::Audio>,
    /// projects kept on the phone's storage
    store: store::Store,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// "12 min ago", "Yesterday", "9 December 2026".
pub fn ago_label(secs: u64, now: u64) -> String {
    let d = now.saturating_sub(secs);
    match d {
        0..60 => "Just now".into(),
        60..3600 => format!("{} min ago", d / 60),
        3600..86_400 => format!("{} h ago", d / 3600),
        86_400..172_800 => "Yesterday".into(),
        _ => date_label(secs),
    }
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

pub(crate) fn timecode(t: f64, fps: f64) -> String {
    let frames = (t * fps).round() as i64;
    let fps_i = fps.round().max(1.0) as i64;
    let secs = frames / fps_i;
    format!("{}:{:02}.{:02}", secs / 60, secs % 60, frames % fps_i)
}

/// The desktop's long timecode, 0:00:09:34.
pub(crate) fn timecode_long(t: f64, fps: f64) -> String {
    let fps_i = fps.round().max(1.0) as i64;
    let frames = (t * fps).round() as i64;
    let s = frames / fps_i;
    format!("{}:{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60, frames % fps_i)
}

impl MobileApp {
    pub fn new(cc: &eframe::CreationContext<'_>, data_dir: PathBuf) -> Self {
        let renderer = cc.wgpu_render_state.as_ref().map(|rs| Renderer::new(rs, theme::DISPLAY_FONT));
        theme::install_fonts(&cc.egui_ctx);
        // saved projects; the sample only on a first run
        let (store, loaded) = store::Store::open(&data_dir);
        let now_s = unix_now();
        let saved: Vec<(Project, u64, u64)> = if loaded.is_empty() {
            vec![(demo_project(), now_s, now_s)]
        } else {
            loaded.into_iter().map(|l| (l.project, l.created, l.edited)).collect()
        };
        let mut settings = Settings::default();
        let (desktop_mode, default_fps, quality, ram_limit_mb, disk_cache_mb) = Self::load_prefs(&data_dir, &mut settings);
        Self::style(&cc.egui_ctx, &settings);
        let (cover_tx, cover_rx) = std::sync::mpsc::channel();
        let data_dir_for_mcp = data_dir.clone();
        let mut app = MobileApp {
            settings,
            desktop_mode,
            default_fps,
            quality,
            ram_limit_mb,
            disk_cache_mb,
            covers: HashMap::new(),
            cover_asked: std::collections::HashSet::new(),
            cover_tx,
            cover_rx,
            screen: Screen::Intro,
            from: Screen::Intro,
            seen: Vec::new(),
            first_visit: true,
            kick_screen: false,
            since: 0.0,
            created: saved.iter().map(|(p, c, _)| (p.id, *c)).collect(),
            edited: saved.iter().map(|(p, _, e)| (p.id, *e)).collect(),
            projects: saved.into_iter().map(|(p, _, _)| p).collect(),
            sheet: None,
            renderer,
            time: 0.0,
            playing: true,
            last: None,
            toast: None,
            intro_t: 0.0,
            edit: editor::EditState::default(),
            sort: 0,
            search: String::new(),
            tpl_filter: 0,
            export: Default::default(),
            data_dir,
            gallery: Default::default(),
            actions: None,
            gallery_target: screens::gallery::Target::NewProject,
            mcp: match mcp::Bridge::start(cc.egui_ctx.clone(), &data_dir_for_mcp) {
                Ok(b) => Some(b),
                Err(e) => {
                    log::warn!("AI tools: {e}");
                    None
                }
            },
            mcp_pending: Default::default(),
            audio: None,
            store,
        };
        app.apply_cache_limits();
        app
    }

    fn prefs_path(dir: &std::path::Path) -> PathBuf {
        dir.join("mobile_settings.json")
    }

    fn load_prefs(dir: &std::path::Path, settings: &mut Settings) -> (bool, usize, usize, u32, u32) {
        let Ok(raw) = std::fs::read_to_string(Self::prefs_path(dir)) else {
            return (false, 2, 0, 256, 512);
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return (false, 2, 0, 256, 512);
        };
        if let Some(a) = v["animation"].as_u64() {
            settings.appearance.animation = match a {
                1 => km_core::settings::UiAnimation::Reduced,
                2 => km_core::settings::UiAnimation::Off,
                _ => km_core::settings::UiAnimation::On,
            };
        }
        if let Some(sc) = v["ui_scale"].as_f64() {
            settings.appearance.ui_scale = (sc as f32).clamp(0.85, 1.5);
        }
        let desktop_mode = v["desktop_mode"].as_bool().unwrap_or(false);
        let default_fps = (v["default_fps"].as_u64().unwrap_or(2) as usize).min(FPS.len() - 1);
        let quality = (v["quality"].as_u64().unwrap_or(0) as usize).min(QUALITY.len() - 1);
        let ram_limit_mb = v["ram_limit_mb"].as_u64().unwrap_or(256).clamp(64, 8192) as u32;
        let disk_cache_mb = v["disk_cache_mb"].as_u64().unwrap_or(512).min(32768) as u32;
        (desktop_mode, default_fps, quality, ram_limit_mb, disk_cache_mb)
    }

    pub(crate) fn save_prefs(&self) {
        let anim = match self.settings.appearance.animation {
            km_core::settings::UiAnimation::On => 0u8,
            km_core::settings::UiAnimation::Reduced => 1,
            km_core::settings::UiAnimation::Off => 2,
        };
        let v = serde_json::json!({
            "animation": anim,
            "ui_scale": self.settings.appearance.ui_scale,
            "desktop_mode": self.desktop_mode,
            "default_fps": self.default_fps,
            "quality": self.quality,
            "ram_limit_mb": self.ram_limit_mb,
            "disk_cache_mb": self.disk_cache_mb,
        });
        let _ = std::fs::create_dir_all(&self.data_dir);
        let _ = std::fs::write(Self::prefs_path(&self.data_dir), serde_json::to_string_pretty(&v).unwrap_or_default());
    }

    pub(crate) fn apply_cache_limits(&mut self) {
        if let Some(r) = &mut self.renderer {
            r.set_cache_budget(self.ram_limit_mb as u64 * 1024 * 1024);
            r.set_disk_cache(self.data_dir.join("cache"), self.disk_cache_mb as u64 * 1024 * 1024);
        }
    }

    pub(crate) fn clear_preview_cache(&mut self) {
        if let Some(r) = &mut self.renderer {
            r.set_cache_budget(0);
            r.set_disk_cache(self.data_dir.join("cache"), 0);
        }
        self.apply_cache_limits();
    }

    /// Ask a background thread for a real cover picture for project `i`:
    /// 1) saved rendered frame (`thumbs/<id>.png`), 2) image media inside the project,
    /// 3) a random photo/video thumb sampled from the phone's gallery (if permission granted).
    pub(crate) fn ensure_cover(&mut self, i: usize) {
        let Some(p) = self.projects.get(i) else { return };
        let id = p.id;
        if self.covers.contains_key(&id) || !self.cover_asked.insert(id) {
            return;
        }
        let thumb_path = self.data_dir.join("thumbs").join(format!("{}.png", id.simple()));
        let img_media: Vec<PathBuf> = p.media.iter().filter(|m| m.kind == km_core::project::MediaKind::Image).map(|m| m.path.clone()).collect();
        let seed = id.as_bytes()[0] as usize ^ ((id.as_bytes()[1] as usize) << 4) ^ (i * 13);
        let tx = self.cover_tx.clone();
        std::thread::spawn(move || {
            let load_file = |path: &std::path::Path| -> Option<([usize; 2], Vec<u8>)> {
                let img = image::open(path).ok()?.thumbnail(360, 360).to_rgba8();
                Some(([img.width() as usize, img.height() as usize], img.into_raw()))
            };
            if let Some((sz, px)) = load_file(&thumb_path) {
                let _ = tx.send((id, sz, px));
                return;
            }
            for mp in &img_media {
                if let Some((sz, px)) = load_file(mp) {
                    let _ = tx.send((id, sz, px));
                    return;
                }
            }
            if gallery::granted()
                && let Ok(items) = gallery::list()
                && !items.is_empty()
            {
                let start = seed % items.len();
                for off in 0..items.len().min(8) {
                    let it = &items[(start + off) % items.len()];
                    if let Some((sz, px)) = gallery::thumb(&it.uri, it.video) {
                        let _ = tx.send((id, sz, px));
                        return;
                    }
                }
            }
        });
    }

    fn poll_covers(&mut self, ctx: &egui::Context) {
        while let Ok((id, sz, px)) = self.cover_rx.try_recv() {
            let ci = egui::ColorImage::from_rgba_unmultiplied(sz, &px);
            let tex = ctx.load_texture(format!("cover_{}", id.simple()), ci, egui::TextureOptions::LINEAR);
            self.covers.insert(id, tex);
            ctx.request_repaint();
        }
    }

    fn capture_project_cover(&mut self, ctx: &egui::Context, frame: &eframe::Frame, i: usize) {
        let (Some(r), Some(rs), Some(p)) = (self.renderer.as_mut(), frame.wgpu_render_state(), self.projects.get(i)) else {
            return;
        };
        let comp = p.comp();
        let raw = r.render_to_cpu(rs, comp, &p.comps, &p.media, self.time, false);
        let Some(img) = image::RgbaImage::from_raw(comp.width, comp.height, raw) else { return };
        let small = image::DynamicImage::ImageRgba8(img).thumbnail(360, 360).to_rgba8();
        let sz = [small.width() as usize, small.height() as usize];
        let dir = self.data_dir.join("thumbs");
        let _ = std::fs::create_dir_all(&dir);
        let _ = small.save(dir.join(format!("{}.png", p.id.simple())));
        let ci = egui::ColorImage::from_rgba_unmultiplied(sz, small.as_raw());
        let tex = ctx.load_texture(format!("cover_{}", p.id.simple()), ci, egui::TextureOptions::LINEAR);
        self.covers.insert(p.id, tex);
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
            self.from = self.screen;
            self.screen = s;
            self.since = now;
            self.first_visit = !self.seen.contains(&s);
            self.kick_screen = true;
            if self.first_visit {
                self.seen.push(s);
            }
        }
    }

    /// How long ago the screen appeared, for the cards rising into place: only the first time a
    /// screen is opened; after that it is just there (no replay on every tab switch).
    fn enter_age(&self, now: f64) -> f64 {
        if self.first_visit { now - self.since } else { 10.0 }
    }

    fn toast(&mut self, msg: impl Into<String>, now: f64) {
        self.toast = Some((msg.into(), now + 2.5));
    }

    fn open_project(&mut self, i: usize, now: f64) {
        self.time = 0.0;
        self.playing = false;
        self.edit = editor::EditState::default();
        self.go(Screen::Editor(i), now);
    }

    fn add_project(&mut self, p: Project) -> usize {
        let now = unix_now();
        self.created.insert(p.id, now);
        self.edited.insert(p.id, now);
        self.projects.push(p);
        self.projects.len() - 1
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

impl eframe::App for MobileApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.mcp_touch(ctx, raw_input);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.mcp_pump(&ctx, frame);
        self.poll_covers(&ctx);
        let now = ctx.input(|i| i.time);
        if self.playing {
            if let Some(last) = self.last {
                // play loops inside the work area (the sound clock below does the same while it runs)
                let (wa, wb) = match self.screen {
                    Screen::Editor(i) | Screen::Export(i) => self.projects.get(i).map(|p| p.comp().work()),
                    _ => self.projects.first().map(|p| p.comp().work()),
                }
                .unwrap_or((0.0, 1.0));
                let len = (wb - wa).max(0.05);
                let t = if self.time < wa || self.time >= wb { wa } else { self.time + now - last };
                self.time = wa + (t - wa).rem_euclid(len);
            }
            ctx.request_repaint();
        }
        self.last = Some(now);
        self.sync_audio();
        // keep projects on storage; at once when the app goes to the background
        let leaving = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(false))));
        let written = if leaving { self.store.flush(now, &self.projects) } else { self.store.tick(now, &self.projects, false) };
        let stamp = unix_now();
        for id in written {
            self.edited.insert(id, stamp);
        }

        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, theme::BG);
        let (top, bottom) = insets();
        let area_full = Rect::from_min_max(pos2(full.min.x, full.min.y + top), pos2(full.max.x, full.max.y - bottom));
        // phone screens use the whole width; on tablets the app screens stay a readable column
        let col = Rect::from_center_size(area_full.center(), vec2(area_full.width().min(560.0), area_full.height()));

        match self.screen {
            Screen::Intro => self.intro(ui, col, now),
            Screen::Tabs(tab) => {
                let nav_h = 68.0;
                let content = col.with_max_y(col.max.y - nav_h);
                self.with_transition(ui, content, now, |app, ui| match tab {
                    Tab::Home => app.home(ui, now),
                    Tab::Projects => app.projects_screen(ui, now),
                    Tab::Templates => app.templates(ui, now),
                    Tab::Settings => app.settings_screen(ui, now),
                });
                self.nav(ui, Rect::from_min_max(pos2(area_full.min.x, col.max.y - nav_h), pos2(area_full.max.x, col.max.y)), tab, now);
            }
            Screen::Editor(i) => self.with_transition(ui, area_full, now, |app, ui| app.editor(ui, frame, i, now)),
            Screen::Export(i) => self.with_transition(ui, col, now, |app, ui| app.export_screen(ui, frame, i, now)),
            Screen::Gallery => self.with_transition(ui, col, now, |app, ui| app.gallery_screen(ui, now)),
        }
        self.sheet_ui(ui, full, col, now);
        self.actions_ui(ui, full, col, now);
        if let Some((msg, until)) = self.toast.clone() {
            // rises in with a little bounce, sinks away when its time is up
            let id = egui::Id::unique("toast");
            let k = motion::spring(&ctx, id, if now < until { 1.0 } else { 0.0 }, motion::POP);
            if now >= until && k < 0.02 {
                self.toast = None;
            } else {
                let a = k.clamp(0.0, 1.0);
                let g = ui.painter().layout_no_wrap(msg.clone(), theme::body(14.0), TEXT);
                let w = (g.size().x + 40.0).min(full.width() - 32.0).max(160.0);
                let r = Rect::from_center_size(pos2(full.center().x, col.max.y - 110.0 + (1.0 - k) * 40.0), vec2(w, 46.0) * (0.9 + 0.1 * k));
                let mut p = ui.painter().clone();
                p.set_opacity(a);
                ui::shadow(&p, r, 23.0, 10.0, a);
                p.rect(r, 23.0, theme::RAISED2, Stroke::new(1.0, LINE), StrokeKind::Inside);
                ui::text_fit(&p, pos2(r.min.x + 20.0, r.center().y), &msg, theme::body(14.0), TEXT, r.width() - 40.0);
                ctx.request_repaint();
            }
        }
    }
}

impl MobileApp {
    /// Screen changes (motion-skills timings): between tabs a short cross-fade (150 ms, no
    /// movement: they are side by side, not deeper); into a deeper screen (editor, export,
    /// gallery) it comes in from the right with a fade (300 ms, ease-out expo); going back it
    /// settles in from the left (220 ms).
    fn with_transition(&mut self, ui: &mut egui::Ui, rect: Rect, now: f64, add: impl FnOnce(&mut Self, &mut egui::Ui)) {
        let tab = |s: Screen| matches!(s, Screen::Tabs(_) | Screen::Intro);
        // a spring, so it lands softly (iOS push); tabs just cross-fade, quicker
        let (spring, dx) = match (tab(self.from), tab(self.screen)) {
            (true, true) => (motion::SNAPPY, 0.0),
            (false, true) => (motion::SMOOTH, -48.0),
            _ => (motion::SMOOTH, 72.0),
        };
        let id = egui::Id::unique("screen_k");
        if self.kick_screen {
            self.kick_screen = false;
            motion::kick(ui.ctx(), id, 0.0, 0.0);
        }
        let k = motion::spring(ui.ctx(), id, 1.0, spring);
        let _ = now;
        let r = rect.translate(vec2((1.0 - k) * dx, 0.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(rect);
        child.multiply_opacity(k.clamp(0.0, 1.0));
        add(self, &mut child);
    }

    /// The open project's sound goes to the mixer, and while it plays the sound clock moves the
    /// playhead (as on the desktop). Anywhere but the editor it stays quiet.
    fn sync_audio(&mut self) {
        let project = match self.screen {
            Screen::Editor(i) => self.projects.get(i),
            _ => None,
        };
        let Some(project) = project else {
            if let Some(a) = &mut self.audio {
                a.sync(false, self.time, (0.0, f64::MAX), Vec::new());
            }
            return;
        };
        let a = self.audio.get_or_insert_with(km_engine::audio::Audio::new);
        for m in project.media.iter().filter(|m| m.info.is_some_and(|i| i.has_audio)) {
            a.want(&m.path);
        }
        if a.collect() {
            for (p, e) in &a.errors {
                log::warn!("sound of {}: {e}", p.display());
            }
        }
        let comp = project.comp();
        let fx = &mut a.fx;
        let mut clips = km_engine::audio::clips(comp, &project.media, &a.cache, &mut |l, p, raw| fx.get(l, p, raw));
        fx.collect();
        // the timeline's speaker button: picture keeps playing, sound off
        if self.edit.muted {
            clips.clear();
        }
        if let Some(t) = a.sync(self.playing, self.time, comp.work(), clips) {
            self.time = t;
        }
    }

    fn editor(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame, i: usize, now: f64) {
        let area = ui.max_rect();
        let desktop = self.desktop_mode && area.width() > area.height();
        let Some(project) = self.projects.get_mut(i) else { return };
        self.edit.quality = self.quality;
        let audio_cache = self.audio.as_ref().map(|a| &a.cache);
        let env = editor::Env { renderer: self.renderer.as_mut(), rs: frame.wgpu_render_state(), desktop, audio_cache };
        let out = editor::show(ui, area, project, &mut self.edit, env, &mut self.time, &mut self.playing);
        let id = project.id;
        // picked in the viewer bar or Composition settings
        if self.quality != self.edit.quality {
            self.quality = self.edit.quality;
            self.save_prefs();
        }
        match out {
            editor::Out::Back => {
                self.capture_project_cover(ui.ctx(), frame, i);
                self.edited.insert(id, unix_now());
                self.edit = editor::EditState::default();
                self.playing = true;
                self.go(Screen::Tabs(Tab::Home), now);
            }
            editor::Out::Export => {
                self.playing = false;
                self.go(Screen::Export(i), now);
            }
            editor::Out::AddMedia => self.open_gallery(screens::gallery::Target::Layer(i), now),
            editor::Out::Toast(m) => self.toast(m, now),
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
    // KHAOS_MOTION_HOME keeps a test run's projects apart, as on the desktop app
    let dir = km_core::home_override().map(|h| h.join("mobile")).unwrap_or_else(|| std::env::temp_dir().join("khaos-motion-mobile"));
    eframe::run_native("Khaos Motion Mobile", o, Box::new(move |cc| Ok(Box::new(MobileApp::new(cc, dir)))))
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("khaos-motion"));
    // the app's own folder on shared storage (Android/data/<package>/files): no permission needed
    let dir = app.external_data_path().or_else(|| app.internal_data_path()).unwrap_or_else(std::env::temp_dir);
    gallery::set_app(app.clone());
    let mut o = options();
    o.android_app = Some(app);
    if let Err(e) = eframe::run_native("Khaos Motion", o, Box::new(move |cc| Ok(Box::new(MobileApp::new(cc, dir))))) {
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
    fn sizes_and_times() {
        assert_eq!(frame_size((16, 9), 1080), (1920, 1080));
        assert_eq!(frame_size((9, 16), 1080), (1080, 1920));
        assert_eq!(frame_size((4, 5), 1080), (1080, 1350));
        assert_eq!(frame_size((1, 1), 720), (720, 720));
        assert_eq!(frame_size((4, 3), 2160), (2880, 2160));
        assert_eq!(timecode(65.5, 30.0), "1:05.15");
        assert_eq!(timecode_long(9.0 + 34.0 / 60.0, 60.0), "0:00:09:34");
    }

    #[test]
    fn dates() {
        assert_eq!(date_label(0), "1 January 1970");
        assert_eq!(date_label(1_796_774_400), "9 December 2026");
        assert_eq!(date_label(951_782_400), "29 February 2000");
        assert_eq!(ago_label(1000, 1030), "Just now");
        assert_eq!(ago_label(1000, 1000 + 720), "12 min ago");
        assert_eq!(ago_label(1000, 1000 + 90_000), "Yesterday");
    }
}
