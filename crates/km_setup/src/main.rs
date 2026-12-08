//! Khaos Motion Setup (Vault: 73 - Setup & Updates): one small program that installs the app,
//! starts it from the shortcuts after checking for an update, updates it, and uninstalls it.
//!
//! - no arguments, not installed yet: the installer
//! - no arguments or `--update`, installed: version, change log, Update / Keep version, Uninstall
//! - `--launch` (the shortcuts): check quickly; up to date or offline starts the app at once,
//!   an update shows its change log with Update / Keep version first
//! - `--uninstall` (Apps & features)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod install;
mod release;

use egui::{Color32, CornerRadius, RichText, Stroke, vec2};
use install::Options;
use release::Release;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

const LOGO: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/khaos-k.png"));
const BRAND: Color32 = Color32::from_rgb(0x1C, 0x4F, 0xFD);
const BG: Color32 = Color32::from_rgb(0x16, 0x16, 0x18);
const PANEL: Color32 = Color32::from_rgb(0x1E, 0x1E, 0x21);
const TEXT: Color32 = Color32::from_rgb(0xEC, 0xEC, 0xEE);
const TEXT2: Color32 = Color32::from_rgb(0xA8, 0xA8, 0xB0);
const MUTED: Color32 = Color32::from_rgb(0x70, 0x70, 0x78);
const AMBER: Color32 = Color32::from_rgb(0xE8, 0xC4, 0x7A);

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Install,
    Manage,
    Launch,
    Uninstall,
}

#[derive(Default)]
struct Work {
    step: String,
    total: u64,
    got: Arc<AtomicU64>,
    result: Option<Result<(), String>>,
}

enum Screen {
    /// installer form, or the installed version with its actions
    Main,
    /// launcher: checking, the app starts unless an update is found
    Checking,
    Update(Release),
    Working(Arc<Mutex<Work>>, bool),
    Done(String),
    Error(String),
    ConfirmUninstall,
    Uninstalled,
}

struct Setup {
    mode: Mode,
    dir: String,
    desktop: bool,
    start_menu: bool,
    launch_after: bool,
    installed: Option<String>,
    latest: Option<Result<Release, String>>,
    fetch: Option<Receiver<Result<Release, String>>>,
    screen: Screen,
    logo: Option<egui::TextureHandle>,
}

impl Setup {
    fn new(mode: Mode, dir: PathBuf) -> Self {
        let installed = install::installed_version(&dir);
        let (tx, rx) = channel();
        if mode != Mode::Uninstall {
            std::thread::spawn(move || {
                let _ = tx.send(release::fetch());
            });
        }
        let screen = match mode {
            Mode::Launch => Screen::Checking,
            Mode::Uninstall => Screen::ConfirmUninstall,
            _ => Screen::Main,
        };
        Setup { mode, dir: dir.to_string_lossy().into(), desktop: true, start_menu: true, launch_after: true, installed, latest: None, fetch: Some(rx), screen, logo: None }
    }

    fn dir(&self) -> PathBuf {
        PathBuf::from(self.dir.trim())
    }

    /// Download and install `rel` on a worker thread; shortcuts only on a fresh install.
    fn start_install(&mut self, rel: Release, fresh: bool) {
        let work = Arc::new(Mutex::new(Work { step: "Downloading".into(), total: rel.zip_size, ..Default::default() }));
        let (w, dir) = (Arc::clone(&work), self.dir());
        let opts = Options { desktop: fresh && self.desktop, start_menu: fresh && self.start_menu };
        std::thread::spawn(move || {
            let got = Arc::clone(&w.lock().expect("work").got);
            let zip = std::env::temp_dir().join("khaos-motion-download.zip");
            let set_step = |s: &str| w.lock().expect("work").step = s.to_owned();
            let r = install::download(&rel, &zip, &got).and_then(|_| install::install(&dir, &zip, &rel.tag, &opts, &set_step));
            w.lock().expect("work").result = Some(r);
        });
        self.screen = Screen::Working(work, fresh);
    }

    fn launch_and_close(&mut self, ctx: &egui::Context) {
        match install::launch_app(&self.dir()) {
            Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => self.screen = Screen::Error(e),
        }
    }

    /// An update worth offering: newer than what is installed and not set aside with Keep version.
    fn offer(&self) -> Option<Release> {
        let rel = self.latest.as_ref()?.as_ref().ok()?;
        let installed = self.installed.as_deref()?;
        let skipped = install::skipped(&self.dir());
        (release::newer(&rel.tag, installed) && (self.mode != Mode::Launch || skipped.as_deref() != Some(rel.tag.as_str()))).then(|| rel.clone())
    }
}

impl eframe::App for Setup {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.logo.is_none()
            && let Ok(img) = image::load_from_memory(LOGO)
        {
            let img = img.to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img);
            self.logo = Some(ctx.load_texture("logo", ci, egui::TextureOptions::LINEAR));
        }
        if let Some(rx) = &self.fetch
            && let Ok(r) = rx.try_recv()
        {
            self.latest = Some(r);
            self.fetch = None;
            if matches!(self.screen, Screen::Checking) {
                match self.offer() {
                    Some(rel) => self.screen = Screen::Update(rel),
                    None => self.launch_and_close(&ctx),
                }
            }
        }
        if self.fetch.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }

        egui::Frame::new().fill(BG).inner_margin(28).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.horizontal(|ui| {
                if let Some(l) = &self.logo {
                    ui.add(egui::Image::new(l).fit_to_exact_size(vec2(40.0, 40.0)).corner_radius(6));
                }
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new("Khaos Motion").size(22.0).strong().color(TEXT));
                    let sub = match &self.installed {
                        Some(v) => format!("Installed: {}", v.trim_start_matches('v')),
                        None => "Setup".into(),
                    };
                    ui.label(RichText::new(sub).size(12.0).color(MUTED));
                });
            });
            ui.add_space(20.0);
            self.body(ui, &ctx);
        });
    }
}

fn primary(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let b = egui::Button::new(RichText::new(label).size(14.0).color(Color32::WHITE)).fill(BRAND).corner_radius(CornerRadius::same(4)).min_size(vec2(120.0, 34.0));
    ui.add_enabled(enabled, b).clicked()
}

fn secondary(ui: &mut egui::Ui, label: &str) -> bool {
    let b = egui::Button::new(RichText::new(label).size(14.0).color(TEXT)).fill(PANEL).stroke(Stroke::new(1.0, Color32::from_white_alpha(20))).corner_radius(CornerRadius::same(4)).min_size(vec2(120.0, 34.0));
    ui.add(b).clicked()
}

/// The release text as written (Markdown), lightly cleaned for reading.
fn notes(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new().fill(PANEL).corner_radius(4).inner_margin(12).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::ScrollArea::vertical().max_height(ui.available_height() - 60.0).auto_shrink([false, false]).show(ui, |ui| {
            if text.trim().is_empty() {
                ui.label(RichText::new("No notes for this version").color(MUTED));
            }
            for line in text.lines() {
                let l = line.trim_end();
                if let Some(h) = l.strip_prefix('#') {
                    ui.add_space(4.0);
                    ui.label(RichText::new(h.trim_start_matches('#').trim()).size(14.0).strong().color(TEXT));
                } else if let Some(item) = l.trim_start().strip_prefix("- ").or_else(|| l.trim_start().strip_prefix("* ")) {
                    ui.label(RichText::new(format!("•  {}", item.replace("**", ""))).color(TEXT2));
                } else {
                    ui.label(RichText::new(l.replace("**", "")).color(TEXT2));
                }
            }
        });
    });
}

impl Setup {
    fn body(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut next: Option<Screen> = None;
        let mut launch_now = false;
        match &self.screen {
            Screen::Main if self.mode == Mode::Install => {
                ui.label(RichText::new("Install Khaos Motion").size(18.0).color(TEXT));
                ui.add_space(4.0);
                let status = match &self.latest {
                    None => ("Looking for the latest version…".to_owned(), MUTED),
                    Some(Ok(r)) => (format!("Version {} will be downloaded ({:.0} MB)", r.tag.trim_start_matches('v'), r.zip_size as f64 / 1e6), TEXT2),
                    Some(Err(e)) => (format!("Can't install right now: {e}"), AMBER),
                };
                ui.label(RichText::new(status.0).color(status.1));
                ui.add_space(16.0);
                ui.label(RichText::new("Install to").color(TEXT2));
                ui.add(egui::TextEdit::singleline(&mut self.dir).desired_width(f32::INFINITY));
                ui.label(RichText::new("Just for you, no administrator rights needed").size(11.0).color(MUTED));
                ui.add_space(12.0);
                ui.checkbox(&mut self.desktop, "Create a desktop icon");
                ui.checkbox(&mut self.start_menu, "Add to the Start menu");
                ui.checkbox(&mut self.launch_after, "Open Khaos Motion when done");
                ui.add_space(18.0);
                let rel = self.latest.as_ref().and_then(|r| r.as_ref().ok()).cloned();
                ui.horizontal(|ui| {
                    if primary(ui, "Install", rel.is_some() && !self.dir.trim().is_empty())
                        && let Some(rel) = rel
                    {
                        self.start_install(rel, true);
                    }
                    if matches!(self.latest, Some(Err(_))) && secondary(ui, "Try again") {
                        *self = Setup::new(Mode::Install, self.dir());
                    }
                });
            }
            Screen::Main => {
                // installed: what's there, what's new, and the actions
                match (&self.latest, self.offer()) {
                    (None, _) => {
                        ui.label(RichText::new("Checking for updates…").color(TEXT2));
                    }
                    (Some(Err(e)), _) => {
                        ui.label(RichText::new(format!("Couldn't check for updates: {e}")).color(AMBER));
                    }
                    (Some(Ok(_)), Some(rel)) => next = Some(Screen::Update(rel)),
                    (Some(Ok(_)), None) => {
                        ui.label(RichText::new("You have the latest version").size(16.0).color(TEXT));
                    }
                }
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    if primary(ui, "Open Khaos Motion", true) {
                        self.launch_and_close(ctx);
                    }
                    if secondary(ui, "Uninstall…") {
                        next = Some(Screen::ConfirmUninstall);
                    }
                });
            }
            Screen::Checking => {
                ui.label(RichText::new("Checking for updates…").color(TEXT2));
                ui.add_space(12.0);
                if secondary(ui, "Start now") {
                    self.launch_and_close(ctx);
                }
            }
            Screen::Update(rel) => {
                let rel = rel.clone();
                let have = self.installed.clone().unwrap_or_default();
                ui.label(RichText::new(format!("Version {} is available", rel.tag.trim_start_matches('v'))).size(18.0).color(TEXT));
                ui.label(RichText::new(format!("You have {}  ·  download {:.0} MB", have.trim_start_matches('v'), rel.zip_size as f64 / 1e6)).color(MUTED));
                ui.add_space(10.0);
                ui.label(RichText::new("What's new").color(TEXT2));
                notes(ui, &rel.notes);
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if primary(ui, "Update", true) {
                        self.start_install(rel.clone(), false);
                    }
                    if secondary(ui, "Keep version") {
                        install::skip(&self.dir(), &rel.tag);
                        if self.mode == Mode::Launch {
                            self.launch_and_close(ctx);
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                });
                if self.mode == Mode::Launch {
                    ui.label(RichText::new("Keep version opens this version now and won't ask about this update again").size(11.0).color(MUTED));
                }
            }
            Screen::Working(work, fresh) => {
                let w = work.lock().expect("work");
                let (got, total) = (w.got.load(Ordering::Relaxed), w.total.max(1));
                let downloading = w.step == "Downloading";
                ui.label(RichText::new(if *fresh { "Installing" } else { "Updating" }).size(18.0).color(TEXT));
                ui.add_space(10.0);
                let frac = if downloading { got as f32 / total as f32 } else { 1.0 };
                ui.add(egui::ProgressBar::new(frac.min(1.0)).fill(BRAND).desired_height(8.0));
                let detail = if downloading { format!("Downloading  {:.1} of {:.1} MB", got as f64 / 1e6, total as f64 / 1e6) } else { w.step.clone() };
                ui.label(RichText::new(detail).color(TEXT2));
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                match &w.result {
                    Some(Ok(())) => {
                        let v = self.latest.as_ref().and_then(|r| r.as_ref().ok()).map(|r| r.tag.trim_start_matches('v').to_owned()).unwrap_or_default();
                        next = Some(Screen::Done(format!("Khaos Motion {v} is ready")));
                        // open it once, right as it finishes (not on every frame of the Done screen)
                        launch_now = self.mode == Mode::Install && self.launch_after || self.mode == Mode::Launch;
                    }
                    Some(Err(e)) => next = Some(Screen::Error(e.clone())),
                    None => {}
                }
            }
            Screen::Done(msg) => {
                let msg = msg.clone();
                ui.label(RichText::new(msg).size(18.0).color(TEXT));
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    if primary(ui, "Open Khaos Motion", true) {
                        self.launch_and_close(ctx);
                    }
                    if secondary(ui, "Close") {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            }
            Screen::Error(e) => {
                ui.label(RichText::new("Something went wrong").size(18.0).color(TEXT));
                ui.add_space(6.0);
                ui.label(RichText::new(e).color(AMBER));
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    if primary(ui, "Back", true) {
                        let mode = if install::installed_version(&self.dir()).is_some() && self.mode == Mode::Install { Mode::Manage } else { self.mode };
                        *self = Setup::new(if mode == Mode::Launch { Mode::Manage } else { mode }, self.dir());
                    }
                    if self.installed.is_some() && secondary(ui, "Open this version") {
                        self.launch_and_close(ctx);
                    }
                });
            }
            Screen::ConfirmUninstall => {
                ui.label(RichText::new("Uninstall Khaos Motion?").size(18.0).color(TEXT));
                ui.add_space(6.0);
                ui.label(RichText::new("Removes the app, its shortcuts and its entry in Apps & features. Your projects, settings and autosaves stay.").color(TEXT2));
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    if primary(ui, "Uninstall", true) {
                        next = Some(match install::uninstall(&self.dir()) {
                            Ok(()) => Screen::Uninstalled,
                            Err(e) => Screen::Error(e),
                        });
                    }
                    if secondary(ui, "Cancel") {
                        if self.mode == Mode::Uninstall {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        } else {
                            next = Some(Screen::Main);
                        }
                    }
                });
            }
            Screen::Uninstalled => {
                ui.label(RichText::new("Khaos Motion was removed").size(18.0).color(TEXT));
                ui.add_space(18.0);
                if primary(ui, "Close", true) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        if let Some(s) = next {
            self.screen = s;
        }
        if launch_now {
            self.launch_and_close(ctx);
        }
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    // the install folder: where this setup lives once installed, else the default (or KHAOS_INSTALL_DIR for tests)
    let own = install::own_install_dir();
    let dir = std::env::var_os("KHAOS_INSTALL_DIR").map(PathBuf::from).or(own).unwrap_or_else(install::default_dir);
    if let Ok(me) = std::env::current_exe() {
        let _ = std::fs::remove_file(me.with_extension("old")); // left from updating this setup itself
    }
    let installed = install::installed_version(&dir).is_some();
    // Settings › General › Auto update off: the shortcuts open the app without checking
    if has("--launch")
        && installed
        && !km_core::settings::Settings::load_from(&km_core::settings::Settings::path())
            .0
            .general
            .auto_update
    {
        return match install::launch_app(&dir) {
            Ok(()) => Ok(()),
            Err(_) => run(Mode::Manage, dir),
        };
    }
    let mode = if has("--uninstall") {
        Mode::Uninstall
    } else if has("--launch") && installed {
        Mode::Launch
    } else if installed {
        Mode::Manage
    } else {
        Mode::Install
    };
    run(mode, dir)
}

fn run(mode: Mode, dir: PathBuf) -> eframe::Result {
    let icon = image::load_from_memory(LOGO).map(|i| i.to_rgba8()).ok();
    let mut viewport = egui::ViewportBuilder::default().with_title("Khaos Motion Setup").with_inner_size([600.0, 470.0]).with_resizable(false);
    if let Some(i) = icon {
        viewport = viewport.with_icon(egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() });
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(
        "Khaos Motion Setup",
        options,
        Box::new(move |cc| {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert("brand".into(), Arc::new(egui::FontData::from_static(include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/BricolageGrotesque-Regular.ttf")))));
            fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "brand".into());
            cc.egui_ctx.set_fonts(fonts);
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(Setup::new(mode, dir)))
        }),
    )
}
