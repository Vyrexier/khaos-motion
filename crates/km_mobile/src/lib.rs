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
mod update;

use egui::{Rect, Stroke, StrokeKind, pos2, vec2};
use km_core::anim::{Ease, Key};
use km_core::project::{Comp, LayerKind, Project};
use km_core::settings::Settings;
use km_engine::render::Renderer;
use km_engine::theme::{self, TEXT};
use crate::ui::LINE;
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
    /// project cover thumbnails (a rendered frame of the project, else a picture in it)
    covers: HashMap<uuid::Uuid, egui::TextureHandle>,
    /// the effect library's pictures (each effect on the sample scene), and whether all are there
    fx_tex: HashMap<&'static str, egui::TextureHandle>,
    fx_tex_done: bool,
    /// "Tune for this phone" while it runs, and what it found last time (kept in prefs)
    pub(crate) tune: Option<Tune>,
    pub(crate) tune_lines: Vec<String>,
    /// AI frames: the way the tune found fastest (NPU or CPU threads), full quality
    pub(crate) rife_way: km_engine::ai::RifeWay,
    pub(crate) rife_sharp: bool,
    /// the editor's tools in two rows instead of one scrolling row
    pub(crate) tool_rows_two: bool,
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
    /// the screen is being kept on (see `keep_awake`)
    awake: bool,
    update: update::State,
    /// ask for a newer version when the app starts (kept in prefs)
    update_check: bool,
    /// the tab last shown: leaving a project goes back to it
    tab: Tab,
    /// when Back last asked to be pressed once more (to leave the app, to stop an export)
    back_asked: f64,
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
        let prefs: serde_json::Value = std::fs::read_to_string(Self::prefs_path(&data_dir)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let tune_lines: Vec<String> = prefs["tune"].as_array().map(|a| a.iter().filter_map(|l| l.as_str().map(str::to_owned)).collect()).unwrap_or_default();
        let rife_way = km_engine::ai::RifeWay { npu: prefs["rife_npu"].as_bool().unwrap_or(false), threads: prefs["rife_threads"].as_u64().unwrap_or(0) as usize };
        let rife_sharp = prefs["rife_sharp"].as_bool().unwrap_or(false);
        let tool_rows_two = prefs["tool_rows_two"].as_bool().unwrap_or(false);
        km_engine::ai::set_rife_mode(!rife_sharp, rife_way);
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
            fx_tex: HashMap::new(),
            fx_tex_done: false,
            tune: None,
            tune_lines,
            rife_way,
            rife_sharp,
            tool_rows_two,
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
            awake: false,
            update: update::State::default(),
            update_check: prefs["update_check"].as_bool().unwrap_or(true),
            tab: Tab::Home,
            back_asked: f64::MIN,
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
            "tune": self.tune_lines,
            "rife_npu": self.rife_way.npu,
            "rife_threads": self.rife_way.threads,
            "rife_sharp": self.rife_sharp,
            "tool_rows_two": self.tool_rows_two,
            "update_check": self.update_check,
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

    /// Ask a background thread for project `i`'s cover: 1) its saved rendered frame
    /// (`thumbs/<id>.png`), 2) a picture inside the project; else the card draws its own art.
    /// Never the phone's gallery: covers showed someone's random photos.
    pub(crate) fn ensure_cover(&mut self, i: usize) {
        let Some(p) = self.projects.get(i) else { return };
        let id = p.id;
        if self.covers.contains_key(&id) || !self.cover_asked.insert(id) {
            return;
        }
        let thumb_path = self.data_dir.join("thumbs").join(format!("{}.png", id.simple()));
        let img_media: Vec<PathBuf> = p.media.iter().filter(|m| m.kind == km_core::project::MediaKind::Image).map(|m| m.path.clone()).collect();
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

    /// The frame the cover shows: the one picked with "Use this frame as the cover", else the
    /// middle of the work area (where a project's content usually is; its first frame is often empty).
    fn cover_time(&self, i: usize) -> f64 {
        let Some(p) = self.projects.get(i) else { return 0.0 };
        let pinned = std::fs::read_to_string(self.data_dir.join("thumbs").join(format!("{}.t", p.id.simple()))).ok().and_then(|s| s.trim().parse::<f64>().ok());
        let (a, b) = p.comp().work();
        pinned.unwrap_or((a + b) / 2.0)
    }

    fn capture_project_cover(&mut self, ctx: &egui::Context, frame: &eframe::Frame, i: usize, at: f64) {
        let (Some(r), Some(rs), Some(p)) = (self.renderer.as_mut(), frame.wgpu_render_state(), self.projects.get(i)) else {
            return;
        };
        let comp = p.comp();
        let raw = r.render_to_cpu(rs, comp, &p.comps, &p.media, at, false);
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
            // the phone's own neutrals (further apart than the PC's)
            let v = &mut st.visuals;
            (v.panel_fill, v.window_fill, v.extreme_bg_color, v.faint_bg_color) = (ui::PANEL, ui::PANEL, ui::DEEP, ui::RAISED);
            v.window_stroke.color = ui::LINE;
            v.selection.bg_fill = ui::SELECTED;
            let w = &mut v.widgets;
            for (wv, fill) in [(&mut w.noninteractive, ui::PANEL), (&mut w.inactive, ui::RAISED), (&mut w.hovered, ui::RAISED2)] {
                (wv.bg_fill, wv.weak_bg_fill) = (fill, fill);
            }
            w.noninteractive.bg_stroke.color = ui::LINE;
            w.inactive.bg_stroke.color = ui::LINE;
            st.spacing.interact_size.y = TOUCH;
            st.spacing.item_spacing = vec2(10.0, 8.0);
            st.spacing.button_padding = vec2(14.0, 10.0);
            st.text_styles.insert(egui::TextStyle::Body, theme::body(15.0));
            st.text_styles.insert(egui::TextStyle::Button, theme::body(15.0));
            st.scroll_animation = egui::style::ScrollAnimation::duration(0.25);
        });
    }

    fn go(&mut self, s: Screen, now: f64) {
        if let Screen::Tabs(tab) = s {
            self.tab = tab;
        }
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

    /// Keep the phone's screen on while it plays, exports or tunes (a dark screen pauses the app and
    /// the export with it), and for ten minutes after an AI tool's last request.
    fn keep_awake(&mut self, ctx: &egui::Context, now: f64) {
        const AI_REST: f64 = 600.0;
        let ai = self.mcp_pending.last.map_or(0.0, |t| t + AI_REST - now);
        if ai > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(ai + 0.1));
        }
        let editing = matches!(self.screen, Screen::Editor(_));
        let on = (self.playing && editing) || self.export.busy() || self.tune.is_some() || ai > 0.0;
        if self.awake != on {
            self.awake = on;
            gallery::keep_screen_on(on);
        }
    }

    /// The phone's Back (its button or a swipe from the edge): one press closes the thing on top or
    /// leaves the screen, and a tab at the left edge says what happened.
    fn back(&mut self, ctx: &egui::Context, frame: &eframe::Frame, now: f64) {
        let again = now - self.back_asked < 2.5;
        let what: String = if let Some(s) = self.sheet.as_mut().filter(|s| s.closing.is_none()) {
            s.closing = Some(now);
            "Closed New project".into()
        } else if let Some(a) = self.actions.as_mut().filter(|a| a.closing.is_none()) {
            if a.rename.take().is_some() {
                "Name left as it was".into()
            } else {
                a.closing = Some(now);
                "Closed the project's menu".into()
            }
        } else if egui::Popup::is_any_open(ctx) {
            egui::Popup::close_all(ctx);
            "Closed the list".into()
        } else {
            match self.screen {
                Screen::Intro => return,
                Screen::Tabs(Tab::Home) if again => {
                    self.back_asked = f64::MIN;
                    return gallery::leave(ctx);
                }
                Screen::Tabs(Tab::Home) => {
                    self.back_asked = now;
                    "Press Back again to leave".into()
                }
                Screen::Tabs(_) => {
                    self.go(Screen::Tabs(Tab::Home), now);
                    "Home".into()
                }
                Screen::Export(_) if self.export.busy() && !again => {
                    self.back_asked = now;
                    "Press Back again to stop the export".into()
                }
                Screen::Export(i) => {
                    let stopped = self.export.busy();
                    self.leave_export(i, now);
                    if stopped { "Stopped the export".into() } else { "Back to the project".into() }
                }
                Screen::Gallery => {
                    self.leave_gallery(now);
                    "Nothing added".into()
                }
                Screen::Editor(i) => {
                    let Some(p) = self.projects.get_mut(i) else { return };
                    match editor::back(p, &mut self.edit) {
                        Some(what) => what,
                        None => {
                            let name = p.name.clone();
                            self.leave_editor(ctx, frame, i, now);
                            format!("Saved {name}")
                        }
                    }
                }
            }
        };
        ui::tell(ctx, ui::Icon::Back, what);
    }

    /// Out of the editor to the tab it was opened from, with a fresh cover and the project saved.
    fn leave_editor(&mut self, ctx: &egui::Context, frame: &eframe::Frame, i: usize, now: f64) {
        let Some(id) = self.projects.get(i).map(|p| p.id) else { return };
        let at = self.cover_time(i);
        self.capture_project_cover(ctx, frame, i, at);
        self.store.flush(now, &self.projects);
        self.edited.insert(id, unix_now());
        self.edit = editor::EditState::default();
        self.playing = true;
        self.go(Screen::Tabs(self.tab), now);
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
        // files brought into the app are all in one folder; a project from elsewhere may know them by another
        if let Some(p) = self.projects.get_mut(i) {
            p.find_missing(&self.data_dir.join("media"));
        }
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
        self.tune_step(&ctx, frame);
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
        self.keep_awake(&ctx, now);
        self.sync_audio();
        // keep projects on storage; at once when the app goes to the background
        let leaving = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(false))));
        let written = if leaving { self.store.flush(now, &self.projects) } else { self.store.tick(now, &self.projects, false) };
        let stamp = unix_now();
        for id in written {
            self.edited.insert(id, stamp);
        }

        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, crate::ui::BG);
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
        if self.update_check && matches!(self.update, update::State::NotAsked) {
            self.update.ask(&ctx, &self.data_dir);
        }
        self.update.poll();
        // open lists took it while they were drawn; the rest is closed from the top down
        if ui::back_key(&ctx) {
            self.back(&ctx, frame, now);
            ctx.request_repaint();
        }
        ui::told(&ctx, Rect::from_min_max(pos2(full.min.x, area_full.min.y), full.max));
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
                p.rect(r, 23.0, crate::ui::RAISED2, Stroke::new(1.0, LINE), StrokeKind::Inside);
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
        let mut clips = km_engine::audio::clips(comp, &project.comps, &project.media, &a.cache, &mut |l, p, raw| fx.get(l, p, raw));
        fx.collect();
        // the timeline's speaker button: picture keeps playing, sound off
        if self.edit.muted {
            clips.clear();
        }
        if let Some(t) = a.sync(self.playing, self.time, comp.work(), clips) {
            self.time = t;
        }
    }

    /// The effect library's pictures: each effect over a small sample scene (sky, sun, card, "Fx"),
    /// rendered a few a frame on the GPU while the library is open and kept on disk, so later
    /// starts load them at once. Sound effects have none (the library draws a speaker).
    fn fx_thumbs(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        use km_core::fx::EffectKind;
        if self.fx_tex_done {
            return;
        }
        let dir = self.data_dir.join("fxthumbs").join("v2");
        let mut rendered = 0;
        let todo: Vec<EffectKind> = EffectKind::ALL.into_iter().filter(|k| !k.is_audio() && !self.fx_tex.contains_key(k.name())).collect();
        for k in todo {
            let file = dir.join(format!("{}.png", k.name()));
            let img = match image::open(&file) {
                Ok(i) => i.to_rgba8(),
                Err(_) => {
                    if rendered >= 3 {
                        break;
                    }
                    let (Some(r), Some(rs)) = (self.renderer.as_mut(), frame.wgpu_render_state()) else { return };
                    let comp = fx_sample(k);
                    let raw = r.render_to_cpu(rs, &comp, std::slice::from_ref(&comp), &[], 0.5, false);
                    let Some(img) = image::RgbaImage::from_raw(comp.width, comp.height, raw) else { return };
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = img.save(&file);
                    rendered += 1;
                    img
                }
            };
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            self.fx_tex.insert(k.name(), ctx.load_texture(format!("fx_{}", k.name()), ci, egui::TextureOptions::LINEAR));
        }
        self.fx_tex_done = EffectKind::ALL.iter().all(|k| k.is_audio() || self.fx_tex.contains_key(k.name()));
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(editor::FX_THUMBS), std::sync::Arc::new(self.fx_tex.clone())));
        if !self.fx_tex_done {
            ctx.request_repaint();
        }
    }

    /// One step of "Tune for this phone" a frame. First the preview: a frame of the sample at
    /// Full, Half and Quarter size, timed to the end of its GPU work (6 each after one to warm
    /// up); the sharpest size that keeps up with the default frame rate wins. Then the RAM
    /// cache from the phone's RAM, then the AI frames on a thread: CPU against the NPU.
    fn tune_step(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        const RES: [f32; 3] = [1.0, 0.5, 0.25];
        const NAMES: [&str; 3] = ["Full", "Half", "Quarter"];
        let Some(tune) = self.tune.as_mut() else { return };
        ctx.request_repaint();
        if let Some(k) = (0..3).find(|&k| tune.ms[k].len() < 7) {
            let (Some(r), Some(rs)) = (self.renderer.as_mut(), frame.wgpu_render_state()) else {
                self.tune = None;
                return;
            };
            let n = tune.ms.iter().map(Vec::len).sum::<usize>();
            let t0 = std::time::Instant::now();
            r.render(rs, tune.test.comp(), &tune.test.comps, &tune.test.media, n as f64 * 0.17, RES[k], false);
            let _ = rs.device.poll(eframe::wgpu::PollType::wait_indefinitely());
            tune.ms[k].push(t0.elapsed().as_secs_f64() * 1000.0);
            if tune.ms[2].len() == 7 {
                // the preview is timed: pick, then the RAM, then start the AI test
                let med = |v: &[f64]| {
                    let mut s = v[1..].to_vec();
                    s.sort_by(f64::total_cmp);
                    s[s.len() / 2]
                };
                let ms = [med(&tune.ms[0]), med(&tune.ms[1]), med(&tune.ms[2])];
                // smooth enough to edit by; the rest of the editor needs some of each frame too
                let fps = FPS[self.default_fps].min(30);
                let budget = 1000.0 / fps as f64 * 0.85;
                let pick = (0..3).find(|&k| ms[k] <= budget);
                let times = format!("Preview: Full {:.0} ms, Half {:.0} ms, Quarter {:.0} ms a frame.", ms[0], ms[1], ms[2]);
                tune.lines.push(match pick {
                    Some(0) => format!("{times} Full keeps up with {fps} fps, so Auto shows it sharp"),
                    Some(k) => format!("{times} {} is the sharpest that keeps up with {fps} fps", NAMES[k]),
                    None => format!("{times} Even Quarter can't keep up with {fps} fps: busy scenes skip frames while playing"),
                });
                self.quality = match pick {
                    Some(0) => 0,
                    Some(1) => 2,
                    _ => 3,
                };
                tune.lines.push(format!("Export always renders at full size: about {:.0} frames a second on a scene like this", 1000.0 / ms[0]));
                if let Some(total) = device_ram_mb() {
                    // an eighth of the phone: Android stops apps that hold much more
                    self.ram_limit_mb = (total / 8).clamp(256, 1536) as u32;
                    tune.lines.push(format!("RAM cache: {} MB (this phone has {:.1} GB)", self.ram_limit_mb, total as f64 / 1024.0));
                }
                if km_engine::ai::model_ready(&km_engine::ai::RIFE) {
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let _ = tx.send(km_engine::ai::rife_benchmark());
                    });
                    tune.rife = Some(rx);
                } else {
                    tune.lines.push("AI frames: get the RIFE model first (a layer's Frame blending › AI), then run this again".into());
                }
                self.apply_cache_limits();
            }
            return;
        }
        if let Some(rx) = &tune.rife {
            let Ok(res) = rx.try_recv() else {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
                return;
            };
            let ok: Vec<(km_engine::ai::RifeWay, f64)> = res.iter().filter_map(|(w, r)| r.as_ref().ok().map(|s| (*w, *s))).collect();
            let name = |w: km_engine::ai::RifeWay| match (w.npu, w.threads) {
                (true, _) => "the NPU".to_owned(),
                (false, 0) => "the CPU on every core".to_owned(),
                (false, n) => format!("the CPU on {n} threads"),
            };
            tune.lines.push(match ok.iter().min_by(|a, b| a.1.total_cmp(&b.1)) {
                Some(&(way, s)) => {
                    self.rife_way = way;
                    km_engine::ai::set_rife_mode(!self.rife_sharp, way);
                    let others: Vec<String> = ok.iter().filter(|o| o.0 != way).map(|o| format!("{} {:.2} s", name(o.0), o.1)).collect();
                    let others = if others.is_empty() { String::new() } else { format!("; {}", others.join(", ")) };
                    // a second of 30 fps video gets 30 new frames at ×2 and 90 at ×4
                    format!("AI frames: {} is fastest ({:.2} s a frame{others}). A second of 30 fps video takes about {:.0} s at ×2, {:.0} s at ×4", name(way), s, 30.0 * s, 90.0 * s)
                }
                None => format!("AI frames: the test failed ({})", res.iter().find_map(|(_, r)| r.as_ref().err()).cloned().unwrap_or_default()),
            });
        }
        let Some(tune) = self.tune.take() else { return };
        self.tune_lines = tune.lines;
        self.save_prefs();
    }

    fn editor(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame, i: usize, now: f64) {
        if self.edit.shows_effects() {
            self.fx_thumbs(ui.ctx(), frame);
        }
        let area = ui.max_rect();
        let desktop = self.desktop_mode && area.width() > area.height();
        let Some(project) = self.projects.get_mut(i) else { return };
        self.edit.quality = self.quality;
        self.edit.tool_rows = if self.tool_rows_two { 2 } else { 1 };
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
            editor::Out::Back => self.leave_editor(ui.ctx(), frame, i, now),
            editor::Out::Export => {
                self.playing = false;
                self.go(Screen::Export(i), now);
            }
            editor::Out::Cover => {
                let dir = self.data_dir.join("thumbs");
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(dir.join(format!("{}.t", id.simple())), self.time.to_string());
                let at = self.time;
                self.capture_project_cover(ui.ctx(), frame, i, at);
                self.toast("This frame is the project's cover now", now);
            }
            editor::Out::AddMedia => self.open_gallery(screens::gallery::Target::Layer(i), now),
            editor::Out::Replace(media) => self.open_gallery(screens::gallery::Target::Replace(i, media), now),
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
    // AI models download through Android's own HTTP (the phone has no curl)
    km_engine::ai::set_fetch(gallery::fetch);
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

/// The scene an effect's picture shows it on: blue sky, orange sun, pink card, white "Fx". The
/// effect sits on an adjustment layer over all of it, or on "Fx" itself for effects that work on a
/// layer's own outline or motion (a shadow, an outline, text animation, shakes).
fn fx_sample(k: km_core::fx::EffectKind) -> km_core::project::Comp {
    use km_core::anim::Prop;
    use km_core::project::{Comp, LayerKind};
    use km_core::shape::{Geom, Item, Vector};
    let mut c = Comp::new("fx", 192, 144, 30.0, 2.0);
    c.background = [0x0E, 0x12, 0x2E];
    let mut put = |kind: LayerKind, x: f64, y: f64| {
        let id = c.add_layer(kind, "s");
        if let Some(l) = c.layers.iter_mut().find(|l| l.id == id) {
            (l.transform.x, l.transform.y) = (Prop::new(x), Prop::new(y));
        }
        id
    };
    put(LayerKind::Solid { color: [0x1C, 0x4F, 0xFD], width: 192, height: 96 }, 96.0, 48.0);
    let mut card = Item::rect(84.0, 52.0);
    if let Geom::Rect { round, .. } = &mut card {
        round.v = 10.0;
    }
    put(LayerKind::Vector(Vector { items: vec![Item::new(card, [0xF5, 0x5B, 0xA8])], ..Default::default() }), 58.0, 102.0);
    put(LayerKind::Vector(Vector { items: vec![Item::new(Item::ellipse(64.0, 64.0), [0xFF, 0xA8, 0x2E])], ..Default::default() }), 138.0, 56.0);
    let text = put(LayerKind::Text { text: "Fx".into(), size: 44.0, color: [255, 255, 255] }, 36.0, 74.0);
    use km_core::fx::EffectKind as K;
    let own = matches!(k, K::DropShadow | K::Outline | K::TextAnimator | K::Wiggle | K::Shake | K::MotionBlur | K::TimeEcho | K::MotionTile | K::Glow);
    let fx = if own { text } else { put(LayerKind::Solid { color: [0, 0, 0], width: 192, height: 144 }, 96.0, 72.0) };
    if let Some(l) = c.layers.iter_mut().find(|l| l.id == fx) {
        l.adjustment = !own;
        l.effects.push(km_core::fx::Effect::new(k));
    }
    c
}

/// "Tune for this phone" while it runs: ms a preview frame takes at Full, Half and Quarter size,
/// the scene it renders, the AI test's answer, and what it found so far.
pub(crate) struct Tune {
    ms: [Vec<f64>; 3],
    test: Project,
    rife: Option<std::sync::mpsc::Receiver<km_engine::ai::RifeSpeeds>>,
    lines: Vec<String>,
}

impl Tune {
    /// The sample project with a drop shadow on its card, like an everyday edit.
    pub(crate) fn new() -> Self {
        let mut test = demo_project();
        if let Some(l) = test.comp_mut().layers.iter_mut().find(|l| l.name == "Card") {
            l.effects.push(km_core::fx::Effect::new(km_core::fx::EffectKind::DropShadow));
        }
        Tune { ms: Default::default(), test, rife: None, lines: Vec::new() }
    }

    /// How far it is, 0..1 (the AI test counts as the last fifth).
    pub(crate) fn progress(&self) -> f32 {
        let n = self.ms.iter().map(Vec::len).sum::<usize>() as f32 / 21.0;
        if self.rife.is_some() { 0.8 } else { n * 0.8 }
    }
}

/// The phone's RAM in MB (Linux and Android; none elsewhere).
fn device_ram_mb() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb: u64 = info.lines().find(|l| l.starts_with("MemTotal:"))?.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024)
}
