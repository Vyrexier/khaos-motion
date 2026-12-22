//! App state, actions and everything that touches files. Screens only push `Action`s.
use crate::{editor, home, settings_ui, theme};
use egui::{Color32, RichText};
use km_core::file::{self, Lock, SessionMarker};
use km_core::project::{Comp, LayerKind, MediaKind, Project};
use km_core::settings::{Settings, UiAnimation};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home,
    Editor,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HomeNav {
    Home,
    Projects,
    Templates,
    Plugins,
    Learn,
}

#[derive(Clone)]
pub struct NewProjectForm {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration: f64,
    pub background: [u8; 3],
}

#[derive(Clone)]
pub enum Action {
    NewProject { name: String, width: u32, height: u32 },
    OpenNewProjectDialog,
    CreateProject(NewProjectForm),
    OpenDialog,
    Open(PathBuf),
    Save,
    SaveAs,
    CloseProject,
    Quit,
    /// Run the inner action without the unsaved-changes check.
    Force(Box<Action>),
    SaveAnd(Box<Action>),
    ImportDialog,
    /// pick another file for this media item (it moved, or to swap it)
    Relink(Uuid),
    DropFiles(Vec<PathBuf>),
    Undo,
    Redo,
    OpenSettings,
    CloseSettings,
    RemoveRecent(PathBuf),
    Recover(PathBuf),
    DismissRecovery,
    FirstRunDone,
    Export,
    /// Render Queue › Add projects…
    QueueAddProjects,
    /// Render Queue › an item's Output Module link
    EditQueueItem(Uuid),
    /// AE Composition > Composition Settings (Ctrl K)
    OpenCompSettings,
    ApplyCompSettings(NewProjectForm),
    /// open the Voice Over panel (record from the microphone)
    VoiceOver,
    /// a finished take (mono 48 kHz, dry): save it and add it as a layer starting at `at`
    FinishVoice { take: Vec<f32>, at: f64, effects: Vec<km_core::fx::Effect> },
}

pub struct ConfirmButton {
    pub label: String,
    pub primary: bool,
    /// shown apart on the left, for the "throw it away" choice
    pub left: bool,
    pub action: Option<Action>,
}

pub struct Confirm {
    pub title: String,
    pub body: String,
    pub buttons: Vec<ConfirmButton>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum ToastKind {
    Info,
    Error,
}

pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub until: f64,
    pub undo: bool,
    /// when it appeared (it springs in from the side)
    pub born: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tab {
    Project,
    Viewer,
    Properties,
    Timeline,
    /// AE Audio panel: output meter and the selected layer's Audio Levels
    Audio,
    /// Render Queue (Vault: 71 - Export & Render Queue)
    Queue,
    /// AE Effects & Presets: the effect list, drag onto layers
    Effects,
    /// AE Effect Controls: the selected layer's effects only
    EffectControls,
    /// AE Tracker: track points, Stabilize, Apply to another layer
    Tracker,
    /// record from the microphone through live effects (Vault: 76 - Audio FX & Voice Over)
    VoiceOver,
    /// AE Composition Settings: the open comp's size, rate, length, background and work area
    CompSettings,
}

pub struct Doc {
    pub project: Project,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub needs_autosave: bool,
    undo: Vec<Project>,
    redo: Vec<Project>,
    frame_start: Option<Project>,
    pending: Option<Project>,
    _lock: Option<Lock>,
    /// primary selection: what Properties and the graph show
    pub selected: Option<Uuid>,
    /// other selected layers (Ctrl/Shift click, marquee); never contains `selected`
    pub also: Vec<Uuid>,
    /// property row shown in the value graph: transform groups first, then the layer's sliders
    pub graph_prop: usize,
    pub time: f64,
    pub playing: bool,
    pub show_graph: bool,
    /// AE's U: these layers are open showing only their animated properties
    pub revealed: Vec<Uuid>,
    /// keyframes picked in the timeline: (layer, row, time); they drag and delete together
    pub key_sel: Vec<(Uuid, usize, f64)>,
    /// the effect last clicked in Properties / Effect Controls / timeline (Delete removes it)
    pub fx_selected: Option<Uuid>,
    /// timeline view: first visible second and visible length (`None` = whole comp)
    pub view_start: f64,
    pub view_len: Option<f64>,
    /// viewer zoom (`None` = fit) and pan in screen points
    pub view_zoom: Option<f32>,
    pub view_pan: egui::Vec2,
    pub dock: egui_dock::DockState<Tab>,
    pub preview_res: crate::render::PreviewRes,
    /// Auto preview level (0 = Full … 3 = Quarter) and frame counters that move it
    pub auto_level: usize,
    pub slow_frames: u32,
    pub fast_frames: u32,
    /// true while the playhead follows the sound card's clock
    pub audio_clock: bool,
    /// sound analysis asked for from a menu, run by the app (it owns the decoded sound)
    pub audio_request: Option<(AudioTool, Vec<Uuid>)>,
    /// a point being tracked, and the comp time it started from
    pub tracking: Option<crate::tracker::Job>,
    pub tracking_from: f64,
    /// why the last track stopped early (lost the point), shown in the Tracker panel
    pub track_note: Option<String>,
    /// Pen tool (G) instead of Selection (V)
    pub pen: bool,
    /// 3D: the free views' cameras (Custom, then Top and Front in the 4-view layout), how many
    /// views the Viewer shows (1, 2 or 4), the gizmo (W / E / R) and whether it uses world axes
    pub orbits: [crate::view3d::Orbit; 3],
    pub views: u8,
    pub gizmo: crate::view3d::GizmoMode,
    pub gizmo_world: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum AudioTool {
    /// AE "Convert Audio to Keyframes": a new layer with the loudness keyed every frame
    Amplitude,
    /// markers on the layer at every beat; the value is the sensitivity 0..1
    Beats(f32),
}

impl Doc {
    pub fn new(project: Project, path: Option<PathBuf>, lock: Option<Lock>) -> Self {
        // splits keep the old node first (left/top) with `fraction` of the space
        let mut dock = egui_dock::DockState::new(vec![Tab::Project, Tab::EffectControls]);
        let s = dock.main_surface_mut();
        let [top, _] = s.split_below(egui_dock::NodeIndex::root(), 0.70, vec![Tab::Timeline, Tab::Queue]);
        let [_, viewer] = s.split_right(top, 0.17, vec![Tab::Viewer]);
        let [_, props] = s.split_right(viewer, 0.74, vec![Tab::Properties, Tab::CompSettings]);
        s.split_below(props, 0.58, vec![Tab::Effects, Tab::Audio]);
        let selected = project.comp().layers.first().map(|l| l.id);
        Doc {
            project,
            path,
            dirty: false,
            needs_autosave: false,
            undo: Vec::new(),
            redo: Vec::new(),
            frame_start: None,
            pending: None,
            _lock: lock,
            selected,
            also: Vec::new(),
            graph_prop: 0,
            time: 0.0,
            playing: false,
            show_graph: false,
            revealed: Vec::new(),
            key_sel: Vec::new(),
            fx_selected: None,
            view_start: 0.0,
            view_len: None,
            view_zoom: None,
            view_pan: egui::Vec2::ZERO,
            preview_res: crate::render::PreviewRes::Auto,
            auto_level: 0,
            slow_frames: 0,
            fast_frames: 0,
            audio_clock: false,
            audio_request: None,
            tracking: None,
            tracking_from: 0.0,
            track_note: None,
            pen: false,
            orbits: Default::default(),
            views: 2,
            gizmo: crate::view3d::GizmoMode::Move,
            gizmo_world: false,
            dock,
        }
    }

    pub fn title(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("{}.{}", self.project.name, file::EXT))
    }

    // shortcut: undo snapshots the whole project each frame; fine for phase 1 sizes,
    // switch to command-based undo (Vault 13 - UI Layers, layer 6) when projects get large.
    /// Bring a panel forward, or put it back if it was closed.
    pub fn open_tab(&mut self, tab: Tab) {
        match self.dock.find_tab(&tab) {
            Some(at) => {
                let _ = self.dock.set_active_tab(at);
            }
            None => self.dock.push_to_focused_leaf(tab),
        }
    }

    pub fn begin_frame(&mut self) {
        self.frame_start = Some(self.project.clone());
    }

    /// Groups everything changed during one drag or one text edit into a single undo step.
    pub fn end_frame(&mut self, interacting: bool, max_steps: usize) {
        if let Some(before) = self.frame_start.take()
            && before != self.project
        {
            self.pending.get_or_insert(before);
            self.dirty = true;
            self.needs_autosave = true;
        }
        if !interacting {
            self.commit(max_steps);
        }
    }

    fn commit(&mut self, max_steps: usize) {
        if let Some(before) = self.pending.take() {
            self.undo.push(before);
            if self.undo.len() > max_steps {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    pub fn undo(&mut self, max_steps: usize) -> bool {
        self.commit(max_steps);
        let Some(prev) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(&mut self.project, prev));
        self.after_history();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(&mut self.project, next));
        self.after_history();
        true
    }

    fn after_history(&mut self) {
        self.dirty = true;
        self.needs_autosave = true;
        let comp = self.project.comp();
        if !self.selected.is_some_and(|id| comp.layers.iter().any(|l| l.id == id)) {
            self.selected = comp.layers.first().map(|l| l.id);
        }
    }

    pub fn select_only(&mut self, id: Option<Uuid>) {
        self.selected = id;
        self.also.clear();
        self.fx_selected = None;
    }

    pub fn is_selected(&self, id: Uuid) -> bool {
        self.selected == Some(id) || self.also.contains(&id)
    }

    /// Every selected layer, primary first, in stack order after that; drops ids that no longer exist.
    pub fn selection(&self) -> Vec<Uuid> {
        let layers = &self.project.comp().layers;
        let mut out: Vec<Uuid> = self.selected.into_iter().collect();
        out.extend(layers.iter().map(|l| l.id).filter(|id| self.also.contains(id)));
        out.retain(|id| layers.iter().any(|l| l.id == *id));
        out
    }

    /// Click with AE modifiers: plain = only this, Ctrl = add/remove, Shift = range in stack order.
    pub fn click_select(&mut self, id: Uuid, mods: egui::Modifiers) {
        self.fx_selected = None;
        if mods.command {
            if self.selected == Some(id) {
                self.selected = self.also.pop();
            } else if let Some(i) = self.also.iter().position(|x| *x == id) {
                self.also.remove(i);
            } else {
                if let Some(prev) = self.selected {
                    self.also.push(prev);
                }
                self.selected = Some(id);
            }
        } else if mods.shift
            && let Some(anchor) = self.selected
        {
            let ids: Vec<Uuid> = self.project.comp().layers.iter().map(|l| l.id).collect();
            if let (Some(a), Some(b)) = (ids.iter().position(|x| *x == anchor), ids.iter().position(|x| *x == id)) {
                let (lo, hi) = (a.min(b), a.max(b));
                self.also = ids[lo..=hi].iter().copied().filter(|x| *x != anchor).collect();
            }
        } else if !self.is_selected(id) {
            self.select_only(Some(id));
        } else {
            // clicking one of several selected layers keeps the group (so it can be dragged) and makes it primary
            if let Some(prev) = self.selected.replace(id) {
                self.also.retain(|x| *x != id);
                self.also.push(prev);
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.pending.is_some()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

pub struct KhaosApp {
    pub settings: Settings,
    settings_path: PathBuf,
    settings_saved: Settings,
    pub screen: Screen,
    pub settings_return: Screen,
    pub settings_page: settings_ui::Page,
    pub home_nav: HomeNav,
    pub search: String,
    pub doc: Option<Doc>,
    pub new_project: Option<NewProjectForm>,
    /// the Composition settings dialog, reusing the New project form
    pub comp_settings: Option<NewProjectForm>,
    pub confirm: Option<Confirm>,
    pub toasts: Vec<Toast>,
    pub banners: Vec<String>,
    pub logo: egui::TextureHandle,
    pub total_ram: u64,
    pub actions: Vec<Action>,
    last_autosave: f64,
    last_title: String,
    _session: SessionMarker,
    pub gpu: Option<crate::render::Renderer>,
    /// this frame's wgpu state (for work outside the editor's draw, like the save cover)
    pub render_state: Option<eframe::egui_wgpu::RenderState>,
    /// tool calls from outside AI (Vault: 74 - MCP (AI control))
    pub mcp: Option<crate::mcp::Bridge>,
    /// microphone for Voice Over
    pub voice: crate::voice::Voice,
    /// when each open popup appeared, for its drop-in animation
    popup_open: std::collections::HashMap<egui::LayerId, (f64, egui::Pos2)>,
    pub audio: crate::audio::Audio,
    pub queue: crate::queue::RenderQueue,
    export_form: Option<crate::export_ui::ExportForm>,
    /// first frame time, for the intro
    started: Option<f64>,
    /// when the current screen appeared, for its fade-in
    pub screen_since: f64,
    shown_screen: Option<Screen>,
    /// screen change waiting for a picture of the old screen, and when it was asked for
    push_pending: Option<(Screen, f64)>,
    /// the old screen's picture and when the push began
    push: Option<(egui::TextureHandle, f64)>,
    /// where the screenshot callback leaves the old page's picture
    push_shot: std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<egui::ColorImage>>>>,
}

impl KhaosApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let (settings, warning) = Settings::load_from(&Settings::path());
        theme::install_fonts(&cc.egui_ctx);
        // Ctrl +/- belongs to the timeline; interface size lives in Settings
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        theme::apply(&cc.egui_ctx, &settings);
        let img = image::load_from_memory(crate::LOGO_PNG).expect("logo png").to_rgba8();
        let logo = cc.egui_ctx.load_texture(
            "logo",
            egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()),
            egui::TextureOptions::LINEAR,
        );
        let mut sys = sysinfo::System::new();
        sys.refresh_memory();
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        let total_ram = sys.total_memory();
        let (session, crashed) = SessionMarker::start(|pid| sys.process(sysinfo::Pid::from_u32(pid)).is_some());
        let mut app = KhaosApp {
            settings_saved: settings.clone(),
            settings,
            settings_path: Settings::path(),
            screen: Screen::Home,
            settings_return: Screen::Home,
            settings_page: settings_ui::Page::General,
            home_nav: HomeNav::Home,
            search: String::new(),
            doc: None,
            new_project: None,
            comp_settings: None,
            confirm: None,
            toasts: Vec::new(),
            banners: warning.into_iter().collect(),
            logo,
            total_ram,
            actions: Vec::new(),
            last_autosave: 0.0,
            last_title: String::new(),
            _session: session,
            gpu: None,
            render_state: None,
            audio: crate::audio::Audio::new(),
            queue: crate::queue::RenderQueue::load(),
            export_form: None,
            started: None,
            screen_since: 0.0,
            shown_screen: None,
            push_pending: None,
            push: None,
            push_shot: Default::default(),
            mcp: None,
            voice: Default::default(),
            popup_open: Default::default(),
        };
        match crate::mcp::Bridge::start(cc.egui_ctx.clone(), app.settings.general.ai_tools) {
            Ok(b) => app.mcp = Some(b),
            Err(e) => app
                .banners
                .push(format!("AI tools (MCP) couldn't start: {e}")),
        }
        // `khaos-motion.exe project.kmo` (double-click in Explorer once the installer registers .kmo)
        // a .kmo opens; pictures and clips start a project the way dropping them on Home does
        let arg_path = std::env::args_os().nth(1).map(PathBuf::from);
        if let Some(path) = arg_path.filter(|p| p.extension().is_some_and(|e| e == file::EXT) || MediaKind::from_path(p) != MediaKind::Other) {
            app.actions.push(Action::DropFiles(vec![path]));
        } else if crashed && let Some(path) = file::newest_autosave() {
            app.confirm = Some(Confirm {
                title: "Recover your work?".into(),
                body: "Khaos Motion closed unexpectedly last time. The latest autosave is ready to open".into(),
                buttons: vec![
                    ConfirmButton { label: "Discard".into(), primary: false, left: true, action: Some(Action::DismissRecovery) },
                    ConfirmButton { label: "Recover".into(), primary: true, left: false, action: Some(Action::Recover(path)) },
                ],
            });
        } else if app.settings.general.open_last_project
            && let Some(path) = app.settings.recent.first().cloned()
        {
            app.actions.push(Action::Open(path));
        }
        app
    }

    pub fn toast(&mut self, ctx: &egui::Context, text: impl Into<String>, kind: ToastKind) {
        let now = ctx.input(|i| i.time);
        self.toasts.push(Toast { text: text.into(), kind, until: now + 4.0, undo: false, born: now });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }

    fn toast_undo(&mut self, ctx: &egui::Context, text: impl Into<String>) {
        self.toast(ctx, text, ToastKind::Info);
        if let Some(t) = self.toasts.last_mut() {
            t.undo = true;
        }
    }

    pub(crate) fn open_doc(&mut self, mut project: Project, path: Option<PathBuf>) {
        let mut lock = None;
        if let Some(p) = &path {
            match Lock::acquire(p) {
                Ok((l, Some(pid))) if pid != std::process::id() => {
                    self.banners.push(format!("{} may already be open in another window (process {pid})", file_name(p)));
                    lock = Some(l);
                }
                Ok((l, _)) => lock = Some(l),
                Err(_) => {}
            }
            self.settings.push_recent(p.clone());
        }
        // files moved together with the project are found again
        if let Some(dir) = path.as_ref().and_then(|p| p.parent()) {
            project.find_missing(dir);
        }
        self.doc = Some(Doc::new(project, path, lock));
        self.screen = Screen::Editor;
    }

    pub(crate) fn new_doc(&mut self, form: &NewProjectForm) {
        let mut comp = Comp::new("Main", form.width, form.height, form.fps, form.duration);
        comp.background = form.background;
        let mut project = Project::new(&form.name, comp);
        let size = (project.comp().height as f32 / 10.0).clamp(24.0, 400.0);
        project.comp_mut().add_layer(LayerKind::Text { text: "Title".into(), size, color: [255, 255, 255] }, "Title");
        self.open_doc(project, None);
    }

    pub(crate) fn default_form(&self, name: &str, width: u32, height: u32) -> NewProjectForm {
        NewProjectForm {
            name: name.into(),
            width,
            height,
            fps: self.settings.timeline.default_fps,
            duration: self.settings.timeline.default_duration,
            background: [0, 0, 0],
        }
    }

    pub fn untitled_name(&self) -> String {
        let n = self.settings.recent.len() + 1;
        format!("Untitled {n}")
    }

    /// True if the action may run now; otherwise asks about unsaved changes first.
    fn guard(&mut self, action: &Action) -> bool {
        let Some(doc) = &self.doc else { return true };
        if !doc.dirty {
            return true;
        }
        let forced = Action::Force(Box::new(action.clone()));
        self.confirm = Some(Confirm {
            title: format!("Save changes to {}?", doc.title()),
            body: "Your changes will be lost if you don't save them".into(),
            buttons: vec![
                ConfirmButton { label: "Cancel".into(), primary: false, left: false, action: None },
                ConfirmButton { label: "Don't save".into(), primary: false, left: true, action: Some(forced.clone()) },
                ConfirmButton { label: "Save".into(), primary: true, left: false, action: Some(Action::SaveAnd(Box::new(forced))) },
            ],
        });
        false
    }

    /// The comp at the playhead as a small PNG, for the project's cover on the Home screen.
    fn cover_png(&mut self) -> Option<Vec<u8>> {
        let (doc, gpu, rs) = (self.doc.as_ref()?, self.gpu.as_mut()?, self.render_state.as_ref()?);
        let comp = doc.project.comp();
        let px = gpu.render_to_cpu(rs, comp, &doc.project.comps, &doc.project.media, doc.time, false);
        let img = image::RgbaImage::from_raw(comp.width, comp.height, px)?;
        // 2× the card's 299 px height, so it stays sharp on a 200% display
        let h = 600.min(comp.height);
        let w = ((comp.width as f64 * h as f64 / comp.height as f64).round() as u32).max(1);
        let small = image::imageops::thumbnail(&img, w, h);
        let mut out = std::io::Cursor::new(Vec::new());
        small.write_to(&mut out, image::ImageFormat::Png).ok()?;
        Some(out.into_inner())
    }

    /// Save a voice-over take as a WAV and put it on a new layer at `at`, with the mic's effects.
    fn finish_voice(&mut self, ctx: &egui::Context, take: Vec<f32>, at: f64, effects: Vec<km_core::fx::Effect>) {
        if take.len() < (crate::audio::RATE / 10) as usize {
            self.toast(ctx, "The take was too short to keep", ToastKind::Error);
            return;
        }
        let path = crate::voice::take_path(self.doc.as_ref().and_then(|d| d.path.as_deref()));
        let stereo: Vec<f32> = take.iter().flat_map(|v| [*v, *v]).collect();
        let saved = path.parent().map(std::fs::create_dir_all).transpose().and_then(|_| crate::audio::write_samples(&path, &stereo));
        if let Err(e) = saved {
            self.toast(ctx, format!("Couldn't save the take: {e}"), ToastKind::Error);
            return;
        }
        let before = self.doc.as_ref().map(|d| d.project.comp().layers.len()).unwrap_or(0);
        self.import(ctx, vec![path]);
        let Some(doc) = &mut self.doc else { return };
        if doc.project.comp().layers.len() == before {
            return;
        }
        let n = doc.project.comp().layers.iter().filter(|l| l.name.starts_with("Voice over")).count() + 1;
        let l = &mut doc.project.comp_mut().layers[0];
        l.shift_time(at - l.start);
        l.name = format!("Voice over {n}");
        l.effects = effects.into_iter().map(|mut e| {
            e.id = Uuid::new_v4();
            e
        }).collect();
        doc.dirty = true;
    }

    /// Returns false if saving failed or was cancelled.
    fn save(&mut self, ctx: &egui::Context, save_as: bool) -> bool {
        let Some(doc) = &self.doc else { return false };
        let path = match (&doc.path, save_as) {
            (Some(p), false) => p.clone(),
            _ => {
                let picked = rfd::FileDialog::new()
                    .add_filter("Khaos Motion project", &[file::EXT])
                    .set_file_name(format!("{}.{}", doc.project.name, file::EXT))
                    .save_file();
                match picked {
                    Some(p) => p,
                    None => return false,
                }
            }
        };
        match self.save_to(ctx, path) {
            Ok(()) => true,
            Err(e) => {
                self.toast(ctx, format!("Couldn't save: {e}"), ToastKind::Error);
                false
            }
        }
    }

    /// Save the open project to `path` (with its cover), and remember it as the project's file.
    pub(crate) fn save_to(&mut self, ctx: &egui::Context, path: PathBuf) -> Result<(), String> {
        let cover = self.cover_png();
        let Some(doc) = &mut self.doc else {
            return Err("no project is open".into());
        };
        file::save(&doc.project, &path, cover.as_deref()).map_err(|e| e.to_string())?;
        if doc.path.as_ref() != Some(&path) {
            doc._lock = Lock::acquire(&path).ok().map(|(l, _)| l);
            doc.path = Some(path.clone());
        }
        doc.dirty = false;
        self.settings.push_recent(path);
        self.toast(ctx, "Saved", ToastKind::Info);
        Ok(())
    }

    fn open_path(&mut self, ctx: &egui::Context, path: PathBuf) {
        match file::load(&path) {
            Ok(project) => {
                self.open_doc(project, Some(path));
                let media = self.doc.iter().flat_map(|d| &d.project.media);
                let gone: Vec<&str> = media.filter(|m| !m.path.exists()).map(|m| m.name.as_str()).collect();
                if let [first, rest @ ..] = &gone[..] {
                    let more = if rest.is_empty() { String::new() } else { format!(" and {} more", rest.len()) };
                    self.toast(ctx, format!("Can't find {first}{more}. Double-click it in the Project panel"), ToastKind::Error);
                }
            }
            Err(e) => self.toast(ctx, format!("Couldn't open {}: {e}", file_name(&path)), ToastKind::Error),
        }
    }

    fn relink(&mut self, ctx: &egui::Context, id: Uuid, path: PathBuf) {
        let info = crate::media::probe(&path, MediaKind::from_path(&path));
        let steps = self.settings.general.undo_steps as usize;
        let Some(doc) = &mut self.doc else { return };
        doc.begin_frame();
        let done = info.and_then(|i| doc.project.relink(id, path.clone(), i).map_err(str::to_owned));
        doc.end_frame(false, steps);
        match done {
            Ok(0) => self.toast_undo(ctx, format!("Linked to {}", file_name(&path))),
            Ok(n) => self.toast_undo(ctx, format!("Linked to {} and found {n} more next to it", file_name(&path))),
            Err(e) => self.toast(ctx, format!("Couldn't use {}: {e}", file_name(&path)), ToastKind::Error),
        }
    }

    pub(crate) fn import(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let media: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| MediaKind::from_path(p) != MediaKind::Other)
            .collect();
        if media.is_empty() {
            self.toast(ctx, "Those files can't be imported yet", ToastKind::Error);
            return;
        }
        // probe every file first (size, fps, length), in parallel
        let infos: Vec<Result<km_core::project::MediaInfo, String>> = std::thread::scope(|sc| {
            let hs: Vec<_> = media.iter().map(|p| sc.spawn(move || crate::media::probe(p, MediaKind::from_path(p)))).collect();
            hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("probe crashed".into()))).collect()
        });
        if self.doc.is_none() {
            // a dropped clip makes a project with its size, frame rate and length, like AE/AM
            let stem = media[0].file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let mut form = self.default_form(&stem, 1080, 1920);
            if let Some(Ok(info)) = infos.first() {
                form.width = info.width;
                form.height = info.height;
                if info.fps > 0.0 {
                    form.fps = (info.fps * 1000.0).round() / 1000.0;
                }
                if info.duration > 0.0 {
                    form.duration = info.duration;
                }
            }
            self.new_doc(&form);
            if let Some(doc) = &mut self.doc {
                doc.project.comp_mut().layers.clear(); // no placeholder title on a clip project
            }
        }
        let mut problems = Vec::new();
        let Some(doc) = &mut self.doc else { return };
        doc.begin_frame();
        let count = media.len();
        for (path, info) in media.into_iter().zip(infos) {
            let name = file_name(&path);
            let id = doc.project.import(path);
            match info {
                Ok(i) => {
                    if let Some(m) = doc.project.media.iter_mut().find(|m| m.id == id) {
                        m.info = Some(i);
                    }
                }
                Err(e) => problems.push(format!("{name}: {e}")),
            }
            // a 3D model becomes a model layer (and the comp goes 3D)
            let is_model = doc.project.media.iter().any(|m| m.id == id && m.kind == MediaKind::Model);
            let kind = if is_model {
                let c = doc.project.comp_mut();
                c.enable_3d();
                LayerKind::Model { media: id, material: km_core::project::Material::Lit, size: (c.width.min(c.height) as f64 * 0.6).round(), animate: true }
            } else {
                LayerKind::Media { media: id }
            };
            let layer = doc.project.comp_mut().add_layer(kind, &name);
            // a video layer lasts as long as the clip
            let dur = doc.project.media.iter().find(|m| m.id == id).and_then(|m| m.info).map(|i| i.duration).unwrap_or(0.0);
            if dur > 0.0
                && let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == layer)
            {
                l.end = l.start + dur;
            }
            doc.select_only(Some(layer));
        }
        self.banners.extend(problems.into_iter().map(|p| format!("Couldn't read {p}")));
        let Some(doc) = &mut self.doc else { return };
        doc.end_frame(false, self.settings.general.undo_steps as usize);
        self.toast_undo(ctx, format!("Imported {count} file{}", if count == 1 { "" } else { "s" }));
    }

    fn run(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Force(inner) => self.run_forced(ctx, *inner),
            Action::SaveAnd(next) => {
                if self.save(ctx, false) {
                    self.run(ctx, *next);
                }
            }
            a @ (Action::NewProject { .. } | Action::CreateProject(_) | Action::Open(_) | Action::OpenDialog | Action::CloseProject | Action::Quit | Action::Recover(_)) => {
                if self.guard(&a) {
                    self.run_forced(ctx, a);
                }
            }
            Action::OpenNewProjectDialog => {
                self.new_project = Some(self.default_form(&self.untitled_name(), 1080, 1920));
            }
            Action::OpenCompSettings => {
                if let Some(doc) = &self.doc {
                    let c = doc.project.comp();
                    self.comp_settings = Some(NewProjectForm { name: c.name.clone(), width: c.width, height: c.height, fps: c.fps, duration: c.duration, background: c.background });
                }
            }
            Action::ApplyCompSettings(form) => {
                self.comp_settings = None;
                if let Some(doc) = &mut self.doc {
                    doc.begin_frame();
                    let c = doc.project.comp_mut();
                    c.name = form.name.trim().to_owned();
                    c.width = km_core::project::even(form.width);
                    c.height = km_core::project::even(form.height);
                    c.fps = form.fps.clamp(1.0, 240.0);
                    c.duration = form.duration.clamp(1.0 / c.fps, 3600.0);
                    c.background = form.background;
                    doc.time = doc.time.min(c.duration);
                    doc.end_frame(false, self.settings.general.undo_steps as usize);
                }
            }
            Action::Save => {
                self.save(ctx, false);
            }
            Action::SaveAs => {
                self.save(ctx, true);
            }
            Action::ImportDialog => {
                if let Some(paths) = rfd::FileDialog::new()
                    .add_filter("Media", &["png", "jpg", "jpeg", "webp", "gif", "mp4", "mov", "mkv", "webm", "wav", "mp3", "flac", "glb", "gltf", "obj"])
                    .pick_files()
                {
                    self.import(ctx, paths);
                }
            }
            Action::Relink(id) => {
                let old = self.doc.as_ref().and_then(|d| d.project.media.iter().find(|m| m.id == id));
                let dir = old.and_then(|m| m.path.parent()).filter(|d| d.is_dir()).map(PathBuf::from);
                let mut ask = rfd::FileDialog::new().set_title(old.map(|m| format!("A file for {}", m.name)).unwrap_or_default());
                if let Some(d) = dir.or_else(|| Some(self.doc.as_ref()?.path.as_ref()?.parent()?.to_path_buf())) {
                    ask = ask.set_directory(d);
                }
                if let Some(path) = ask.pick_file() {
                    self.relink(ctx, id, path);
                }
            }
            Action::DropFiles(paths) => {
                if let Some(kmo) = paths.iter().find(|p| p.extension().is_some_and(|e| e == file::EXT)).cloned() {
                    self.run(ctx, Action::Open(kmo));
                } else {
                    self.import(ctx, paths);
                }
            }
            Action::Undo => {
                let steps = self.settings.general.undo_steps as usize;
                if let Some(doc) = &mut self.doc {
                    doc.undo(steps);
                }
            }
            Action::Redo => {
                if let Some(doc) = &mut self.doc {
                    doc.redo();
                }
            }
            Action::OpenSettings => {
                if self.screen != Screen::Settings {
                    self.settings_return = self.screen;
                    self.screen = Screen::Settings;
                }
            }
            Action::CloseSettings => self.screen = self.settings_return,
            Action::RemoveRecent(path) => self.settings.recent.retain(|p| p != &path),
            Action::DismissRecovery => {}
            Action::FirstRunDone => self.settings.general.first_run_done = true,
            Action::Export => self.open_export(ctx),
            Action::VoiceOver => {
                if let Some(doc) = &mut self.doc {
                    doc.open_tab(Tab::VoiceOver);
                }
            }
            Action::FinishVoice { take, at, effects } => self.finish_voice(ctx, take, at, effects),
            Action::QueueAddProjects => self.queue_add_projects(ctx),
            Action::EditQueueItem(id) => {
                let q = self.queue.lock();
                if let Some(item) = q.items.iter().find(|i| i.id == id && i.status != km_core::queue::Status::Rendering) {
                    self.export_form = Some(crate::export_ui::ExportForm { settings: item.settings.clone(), preset: item.preset.clone(), output: item.output.clone(), new_preset: String::new(), editing: Some(id) });
                }
            }
        }
    }

    fn run_forced(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::NewProject { name, width, height } => {
                let form = self.default_form(&name, width, height);
                self.new_doc(&form);
            }
            Action::CreateProject(form) => {
                self.new_project = None;
                self.new_doc(&form);
            }
            Action::Open(path) => self.open_path(ctx, path),
            Action::OpenDialog => {
                if let Some(path) = rfd::FileDialog::new().add_filter("Khaos Motion project", &[file::EXT]).pick_file() {
                    self.open_path(ctx, path);
                }
            }
            Action::Recover(path) => match file::load(&path) {
                Ok(project) => {
                    self.open_doc(project, None);
                    if let Some(doc) = &mut self.doc {
                        doc.dirty = true;
                    }
                    self.toast(ctx, "Recovered from autosave. Save it to keep it", ToastKind::Info);
                }
                Err(e) => self.toast(ctx, format!("Couldn't recover: {e}"), ToastKind::Error),
            },
            Action::CloseProject => {
                self.doc = None;
                self.screen = Screen::Home;
            }
            Action::Quit => {
                if let Some(doc) = &mut self.doc {
                    doc.dirty = false; // already answered; don't ask again on the next close request
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            other => self.run(ctx, other),
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use crate::keys::Cmd;
        for cmd in crate::keys::poll(ctx, &self.settings.shortcuts) {
            let action = match cmd {
                Cmd::Save => Action::Save,
                Cmd::SaveAs => Action::SaveAs,
                Cmd::Open => Action::OpenDialog,
                Cmd::New => Action::OpenNewProjectDialog,
                Cmd::Import => Action::ImportDialog,
                Cmd::Export => Action::Export,
                Cmd::Settings => Action::OpenSettings,
                Cmd::Undo => Action::Undo,
                Cmd::Redo => Action::Redo,
                _ => continue, // the editor's own (keys::pressed)
            };
            self.actions.push(action);
        }
    }

    fn autosave(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let every = self.settings.general.autosave_minutes as f64 * 60.0;
        if now - self.last_autosave < every {
            return;
        }
        self.last_autosave = now;
        if let Some(doc) = &mut self.doc
            && doc.needs_autosave
        {
            match file::autosave(&doc.project) {
                Ok(_) => doc.needs_autosave = false,
                Err(e) => self.banners.push(format!("Autosave failed: {e}")),
            }
        }
    }

    fn save_settings_if_changed(&mut self, ctx: &egui::Context) {
        if self.settings != self.settings_saved && !ctx.input(|i| i.pointer.any_down()) {
            self.settings.clamp();
            if let Err(e) = self.settings.save_to(&self.settings_path) {
                self.banners.push(format!("Couldn't save settings: {e}"));
            }
            if self.settings.appearance != self.settings_saved.appearance {
                theme::apply(ctx, &self.settings);
            }
            self.settings_saved = self.settings.clone();
        }
    }

    fn window_title(&mut self, ctx: &egui::Context) {
        let title = match &self.doc {
            Some(doc) => format!("{}{} - Khaos Motion", if doc.dirty { "• " } else { "" }, doc.title()),
            None => "Khaos Motion".into(),
        };
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }

    fn overlays(&mut self, ctx: &egui::Context) {
        if let Some(form) = &mut self.new_project {
            let mut close = false;
            let mut create = None;
            crate::widgets::modal(ctx, egui::Id::unique("new_project"), 100).frame(modal_frame(ctx)).show(ctx, |ui| {
                home::new_project_form(ui, form, "New project", &mut close, &mut create);
            });
            if close {
                self.new_project = None;
            }
            if let Some(f) = create {
                self.actions.push(Action::CreateProject(f));
            }
        }
        if let Some(form) = &mut self.comp_settings {
            let mut close = false;
            let mut apply = None;
            crate::widgets::modal(ctx, egui::Id::unique("comp_settings"), 100).frame(modal_frame(ctx)).show(ctx, |ui| {
                home::new_project_form(ui, form, "Composition settings", &mut close, &mut apply);
            });
            if close {
                self.comp_settings = None;
            }
            if let Some(f) = apply {
                self.actions.push(Action::ApplyCompSettings(f));
            }
        }

        if let Some(confirm) = &self.confirm {
            let mut chosen: Option<Option<Action>> = None;
            let modal = crate::widgets::modal(ctx, egui::Id::unique("confirm"), 140)
                .frame(egui::Frame::popup(&ctx.global_style()).inner_margin(0).corner_radius(theme::R_CARD).fill(theme::PANEL));
            let resp = modal.show(ctx, |ui| {
                ui.set_width(420.0);
                // header, like AE's dialog title strip
                egui::Frame::new().fill(theme::DEEP).inner_margin(egui::Margin::symmetric(16, 8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&confirm.title).font(theme::medium(13.0)).color(theme::TEXT));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(egui::Button::new(RichText::new("×").size(15.0).color(theme::MUTED)).frame(false)).on_hover_text("Cancel (Esc)").clicked() {
                                chosen = Some(None);
                            }
                        });
                    });
                });
                egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 16, top: 14, bottom: 16 }).show(ui, |ui| {
                    ui.label(RichText::new(&confirm.body).font(theme::body(12.0)).color(theme::TEXT2));
                    ui.add_space(20.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for b in confirm.buttons.iter().filter(|b| b.left) {
                            if crate::widgets::dialog_button(ui, &b.label, false).clicked() {
                                chosen = Some(b.action.clone());
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            for b in confirm.buttons.iter().filter(|b| !b.left).rev() {
                                let r = crate::widgets::dialog_button(ui, &b.label, b.primary);
                                if r.clicked() || (b.primary && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                                    chosen = Some(b.action.clone());
                                }
                            }
                        });
                    });
                });
            });
            if resp.should_close() && chosen.is_none() {
                chosen = Some(None); // Esc or click outside = cancel
            }
            if let Some(action) = chosen {
                self.confirm = None;
                if let Some(a) = action {
                    self.actions.push(a);
                }
            }
        }

        if !self.settings.general.first_run_done && self.confirm.is_none() {
            let mut done = false;
            crate::widgets::modal(ctx, egui::Id::unique("first_run"), 100).frame(modal_frame(ctx)).show(ctx, |ui| {
                settings_ui::first_run(ui, &mut self.settings, &mut done);
            });
            if done {
                self.actions.push(Action::FirstRunDone);
            }
        }

        let now = ctx.input(|i| i.time);
        self.toasts.retain(|t| t.until > now);
        if !self.toasts.is_empty() {
            let mut undo = false;
            let n = self.toasts.len();
            let moves = theme::moves(ctx, theme::Part::Toasts);
            for (k, t) in self.toasts.iter().enumerate() {
                // slides in from past the right edge and back out at the end
                let (age, left) = ((now - t.born) as f32, (t.until - now) as f32);
                let enter = theme::arrive(ctx, theme::Part::Toasts, theme::TOAST, age);
                let exit = if !moves || left > 0.3 { 0.0 } else { 1.0 - theme::expo_out(left / 0.3) };
                let dx = (1.0 - enter + exit) * 440.0;
                let dy = -16.0 - (n - 1 - k) as f32 * 46.0;
                let id = egui::Id::unique(("toast", t.born.to_bits(), k));
                // Tooltip order: above menus, and out of `animate_popups`' reach (it has its own motion)
                egui::Area::new(id)
                    .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0 + dx, dy))
                    .order(egui::Order::Tooltip)
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(theme::RAISED)
                            .stroke(egui::Stroke::new(1.0, if t.kind == ToastKind::Error { theme::RED } else { theme::LINE }))
                            .corner_radius(theme::R_CARD)
                            .inner_margin(egui::Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let color = if t.kind == ToastKind::Error { Color32::from_rgb(0xF2, 0x9A, 0x9C) } else { theme::TEXT };
                                    ui.label(RichText::new(&t.text).color(color));
                                    if t.undo && ui.link("Undo").clicked() {
                                        undo = true;
                                    }
                                });
                            });
                    });
            }            if self.toasts.iter().any(|t| now - t.born < 1.0 || t.until - now < 0.35) {
                ctx.request_repaint();
            }
            if undo {
                self.actions.push(Action::Undo);
                self.toasts.retain(|t| !t.undo);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}

/// Intro length at speed 1: the mark springs in (0..INTRO_SWEEP), then a blue sweep wipes it off
/// and Home is there behind it.
const INTRO: f64 = 1.45;
const INTRO_SWEEP: f32 = 0.9;

pub fn ease_out(t: f32) -> f32 {
    theme::expo_out(t)
}

/// The K mark springs in, "Khaos Motion" rises letter by letter, a thin bar fills. `secs` from the start.
fn intro_screen(p: &egui::Painter, rect: egui::Rect, logo: &egui::TextureHandle, secs: f32) {
    p.rect_filled(rect, 0.0, theme::BG);
    let c = rect.center() - egui::vec2(0.0, 24.0);
    // the mark slides up into place as it fades in (no scaling, no bounce)
    let rise = 1.0 - theme::spring_at(secs, theme::Spring { omega: 16.0, zeta: 1.0 });
    let c = c + egui::vec2(0.0, rise * 18.0);
    let size = 72.0;
    let a = ease_out(secs / 0.25);
    let tint = Color32::from_white_alpha((a * 255.0) as u8);
    p.image(logo.id(), egui::Rect::from_center_size(c, egui::vec2(size, size)), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
    // letters rise one after another on the spring
    let font = theme::medium(18.0);
    let glyphs: Vec<_> = "Khaos Motion".chars().map(|ch| p.layout_no_wrap(ch.to_string(), font.clone(), theme::TEXT)).collect();
    let total: f32 = glyphs.iter().map(|g| g.size().x).sum();
    let mut x = c.x - total / 2.0;
    for (i, g) in glyphs.into_iter().enumerate() {
        let local = secs - 0.12 - i as f32 * 0.025;
        let k = theme::spring_at(local, theme::Spring { omega: 22.0, zeta: 1.0 });
        let y = c.y + 58.0 + (1.0 - k) * 14.0 - g.size().y / 2.0;
        let w = g.size().x;
        p.galley_with_override_text_color(egui::pos2(x, y), g, theme::TEXT.gamma_multiply(ease_out(local / 0.2).clamp(0.0, 1.0)));
        x += w;
    }
    let bar = egui::Rect::from_center_size(c + egui::vec2(0.0, 90.0), egui::vec2(160.0, 2.0));
    p.rect_filled(bar, 1.0, Color32::from_white_alpha((a * 20.0) as u8));
    let fill = ease_out(secs / 0.8);
    p.rect_filled(egui::Rect::from_min_size(bar.min, egui::vec2(bar.width() * fill, 2.0)), 1.0, theme::BRAND_LINE);
}

/// The app's only title bar: logo, editor menus, the file name, and window buttons.
/// The window has no Windows decorations, so dragging, double-click maximize and edge resizing live here.
fn title_bar(ui: &mut egui::Ui, app: &mut KhaosApp) {
    use egui::{Align2, Rect, Sense, Stroke, vec2};
    const H: f32 = 32.0;
    let ctx = ui.ctx().clone();
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    egui::Panel::top("title_bar").exact_size(H).frame(egui::Frame::new().fill(theme::DEEP)).show(ui, |ui| {
        let bar = ui.max_rect();
        // the empty bar moves the window; widgets added after this sit on top of it
        let drag = ui.interact(bar, egui::Id::unique("title_drag"), Sense::click_and_drag());
        if drag.double_clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        } else if drag.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }

        // Home and Settings already show the brand in their sidebar, so the bar stays empty there
        let in_editor = app.screen == Screen::Editor && app.doc.is_some();
        if in_editor && let Some(doc) = &app.doc {
            let title = format!("{}{}", if doc.dirty { "• " } else { "" }, doc.title());
            ui.painter().text(bar.center(), Align2::CENTER_CENTER, title, theme::body(12.0), theme::TEXT2);
            let mut row = ui.new_child(egui::UiBuilder::new().max_rect(bar).layout(egui::Layout::left_to_right(egui::Align::Center)));
            row.add_space(10.0);
            let logo = egui::Image::new((app.logo.id(), vec2(18.0, 18.0))).corner_radius(theme::R_CONTROL);
            if row.add(egui::Button::image(logo).frame(false)).on_hover_text("Close project and go Home").clicked() {
                app.actions.push(Action::CloseProject);
            }
            row.add_space(4.0);
            crate::editor::menus(&mut row, app);
        }

        // window buttons, Windows-sized (46 × 32)
        let mut x = bar.max.x;
        for kind in [2, 1, 0] {
            x -= 46.0;
            let r = Rect::from_min_size(egui::pos2(x, bar.min.y), vec2(46.0, H));
            let resp = ui.interact(r, egui::Id::unique(("winbtn", kind)), Sense::click());
            let p = ui.painter();
            if resp.hovered() {
                p.rect_filled(r, 0.0, if kind == 2 { Color32::from_rgb(0xC4, 0x2B, 0x1C) } else { theme::RAISED });
            }
            let c = r.center();
            let st = Stroke::new(1.0, if resp.hovered() { Color32::WHITE } else { theme::TEXT2 });
            match kind {
                0 => {
                    p.hline(c.x - 5.0..=c.x + 5.0, c.y, st);
                }
                1 if maximized => {
                    p.rect_stroke(Rect::from_center_size(c + vec2(-1.0, 1.0), vec2(8.0, 8.0)), 0.0, st, egui::StrokeKind::Inside);
                    p.line_segment([c + vec2(-3.0, -5.0), c + vec2(5.0, -5.0)], st);
                    p.line_segment([c + vec2(5.0, -5.0), c + vec2(5.0, 3.0)], st);
                }
                1 => {
                    p.rect_stroke(Rect::from_center_size(c, vec2(10.0, 10.0)), 0.0, st, egui::StrokeKind::Inside);
                }
                _ => {
                    p.line_segment([c + vec2(-5.0, -5.0), c + vec2(5.0, 5.0)], st);
                    p.line_segment([c + vec2(5.0, -5.0), c + vec2(-5.0, 5.0)], st);
                }
            }
            if resp.clicked() {
                ctx.send_viewport_cmd(match kind {
                    0 => egui::ViewportCommand::Minimized(true),
                    1 => egui::ViewportCommand::Maximized(!maximized),
                    _ => egui::ViewportCommand::Close, // goes through the unsaved-changes check
                });
            }
        }
    });
}

/// Without Windows decorations the window edges need their own resize handles.
fn resize_edges(ctx: &egui::Context) {
    use egui::ResizeDirection as D;
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let r = ctx.content_rect();
    const E: f32 = 5.0;
    let (l, rt, t, b) = (pos.x - r.min.x < E, r.max.x - pos.x < E, pos.y - r.min.y < E, r.max.y - pos.y < E);
    let dir = match (l, rt, t, b) {
        (true, _, true, _) => Some((D::NorthWest, egui::CursorIcon::ResizeNorthWest)),
        (_, true, true, _) => Some((D::NorthEast, egui::CursorIcon::ResizeNorthEast)),
        (true, _, _, true) => Some((D::SouthWest, egui::CursorIcon::ResizeSouthWest)),
        (_, true, _, true) => Some((D::SouthEast, egui::CursorIcon::ResizeSouthEast)),
        (true, ..) => Some((D::West, egui::CursorIcon::ResizeWest)),
        (_, true, ..) => Some((D::East, egui::CursorIcon::ResizeEast)),
        (_, _, true, _) => Some((D::North, egui::CursorIcon::ResizeNorth)),
        (.., true) => Some((D::South, egui::CursorIcon::ResizeSouth)),
        _ => None,
    };
    if let Some((d, icon)) = dir {
        ctx.set_cursor_icon(icon);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(d));
        }
    }
}

impl KhaosApp {
    /// Feed the mixer and let the sound card drive the playhead while playing.
    fn sync_audio(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        for m in doc.project.media.iter().filter(|m| m.info.is_some_and(|i| i.has_audio)) {
            self.audio.want(&m.path);
        }
        self.audio.collect();
        let comp = doc.project.comp();
        let a = &mut self.audio;
        let fx = &mut a.fx;
        let clips = crate::audio::clips(comp, &doc.project.comps, &doc.project.media, &a.cache, &mut |l, p, raw| fx.get(l, p, raw));
        fx.collect();
        let clock = self.audio.sync(doc.playing, doc.time, comp.work(), clips);
        doc.audio_clock = clock.is_some();
        if let Some(t) = clock {
            doc.time = t;
        }
    }

    /// Amplitude layers and beat markers from the selected layers' sound.
    fn run_audio_tool(&mut self, ctx: &egui::Context) {
        use km_core::beat;
        use km_core::project::{LayerKind, Marker, Slider};
        let Some(doc) = &mut self.doc else { return };
        let Some((tool, ids)) = doc.audio_request.take() else { return };
        let comp = doc.project.comp();
        let jobs: Vec<(Uuid, PathBuf)> = ids
            .iter()
            .filter_map(|id| {
                let l = comp.layers.iter().find(|l| l.id == *id)?;
                let LayerKind::Media { media } = l.kind else { return None };
                let m = doc.project.media.iter().find(|m| m.id == media && m.info.is_some_and(|i| i.has_audio))?;
                Some((*id, m.path.clone()))
            })
            .collect();
        if jobs.is_empty() {
            self.toast(ctx, "Select a layer that has sound", ToastKind::Error);
            return;
        }
        let paths: Vec<PathBuf> = jobs.iter().map(|j| j.1.clone()).collect();
        self.audio.ensure(&paths);
        let Some(doc) = &mut self.doc else { return };
        let comp = doc.project.comp_mut();
        let fps = comp.fps;
        let rate = crate::audio::RATE;
        let mut found = 0usize;
        let mut new_layer = None;
        for (id, path) in jobs {
            let Some(d) = self.audio.cache.get(&path) else { continue };
            let Some(l) = comp.layers.iter().find(|l| l.id == id) else { continue };
            let (start, end, name) = (l.start, l.end, l.name.clone());
            // only the part of the sound that plays inside the layer's bar (a split piece starts mid-file)
            let from = ((start - l.source_origin.unwrap_or(start)).max(0.0) * rate as f64) as usize * 2;
            let to = (from + ((end - start) * rate as f64) as usize * 2).min(d.samples.len());
            let sound = &d.samples[from.min(to)..to];
            match tool {
                AudioTool::Amplitude => {
                    let lv = beat::levels(sound, rate, fps);
                    let nid = comp.add_layer(LayerKind::Null, &format!("{name} amplitude"));
                    let nl = &mut comp.layers[0];
                    nl.start = start;
                    nl.end = end;
                    nl.sliders = ["Left Channel", "Right Channel", "Both Channels"]
                        .iter()
                        .enumerate()
                        .map(|(c, n)| Slider { name: (*n).into(), prop: beat::keyed(lv.iter().map(|x| (x[c] as f64 * 1000.0).round() / 10.0), start, fps) })
                        .collect();
                    new_layer = Some(nid);
                }
                AudioTool::Beats(sens) => {
                    let Some(l) = comp.layers.iter_mut().find(|l| l.id == id) else { continue };
                    for b in beat::beats(sound, rate, sens) {
                        let t = ((start + b) * fps).round() / fps;
                        if !l.markers.iter().any(|m| (m.t - t).abs() < 0.5 / fps) {
                            l.markers.push(Marker { t, label: "beat".into() });
                            found += 1;
                        }
                    }
                    l.markers.sort_by(|a, b| a.t.total_cmp(&b.t));
                }
            }
        }
        match tool {
            AudioTool::Amplitude => {
                if let Some(nid) = new_layer {
                    doc.select_only(Some(nid));
                    doc.graph_prop = crate::editor::TRANSFORM_GROUPS + 2; // Both Channels
                    doc.show_graph = true;
                }
            }
            AudioTool::Beats(_) => self.toast(ctx, format!("{found} beat markers added. J / K jump between them, M adds or removes one"), ToastKind::Info),
        }
    }

    /// Ctrl M: the Export dialog for the open comp, starting from the last settings used.
    fn open_export(&mut self, ctx: &egui::Context) {
        let Some(doc) = &self.doc else { return };
        if !crate::media::available() {
            self.toast(ctx, "FFmpeg was not found, so export is unavailable", ToastKind::Error);
            return;
        }
        let r = &self.settings.render;
        let stem = doc.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| doc.project.name.clone());
        let dir = r
            .output_dir
            .clone()
            .or_else(|| doc.path.as_ref().and_then(|p| p.parent()).map(PathBuf::from))
            .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Videos")))
            .unwrap_or_default();
        let mut settings = r.last.clone();
        settings.fix();
        let preset = if r.last_preset.is_empty() { km_core::export::builtin_presets()[0].name.clone() } else { r.last_preset.clone() };
        let output = crate::export_ui::output_for(&dir, &stem, &settings);
        self.export_form = Some(crate::export_ui::ExportForm { settings, preset, output, new_preset: String::new(), editing: None });
    }

    fn export_dialog(&mut self, ctx: &egui::Context) {
        let Some(form) = &mut self.export_form else { return };
        // a queue item shows its own comp snapshot; a new export, the open comp
        let editing = form.editing;
        let comp = match editing {
            Some(id) => self.queue.lock().items.iter().find(|i| i.id == id).map(|i| i.comp.clone()),
            None => self.doc.as_ref().map(|d| d.project.comp().clone()),
        };
        let Some(comp) = comp else {
            self.export_form = None;
            return;
        };
        let mut result = None;
        crate::widgets::modal(ctx, egui::Id::unique("export"), 100).frame(modal_frame(ctx)).show(ctx, |ui| {
            result = crate::export_ui::export_form(ui, form, &mut self.settings.render, &comp);
        });
        let Some(result) = result else { return };
        let form = self.export_form.take().expect("form");
        if matches!(result, crate::export_ui::FormResult::Cancel) {
            return;
        }
        if let Some(id) = editing {
            let mut q = self.queue.lock();
            if let Some(item) = q.items.iter_mut().find(|i| i.id == id && i.status != km_core::queue::Status::Rendering) {
                item.settings = form.settings;
                item.preset = form.preset;
                item.output = form.output;
                item.status = km_core::queue::Status::Queued;
            }
            return;
        }
        let Some(doc) = &self.doc else { return };
        self.settings.render.last = form.settings.clone();
        self.settings.render.last_preset = form.preset.clone();
        let name = format!("{} · {}", doc.title().trim_end_matches(&format!(".{}", file::EXT)), comp.name);
        let mut item = km_core::queue::QueueItem::new(name, comp, doc.project.media.clone(), form.output, form.preset, form.settings);
        item.comps = doc.project.comps.clone();
        self.queue.lock().add(item);
        // show the queue so the progress is in view
        if let Some(doc) = &mut self.doc {
            match doc.dock.find_tab(&Tab::Queue) {
                Some(at) => {
                    let _ = doc.dock.set_active_tab(at);
                }
                None => doc.dock.push_to_focused_leaf(Tab::Queue),
            }
        }
        if matches!(result, crate::export_ui::FormResult::Render) {
            self.queue.lock().start();
        } else {
            self.toast(ctx, "Added to the Render Queue", ToastKind::Info);
        }
    }

    /// Batch: add other projects' active comps with the last export settings.
    fn queue_add_projects(&mut self, ctx: &egui::Context) {
        let Some(paths) = rfd::FileDialog::new().add_filter("Khaos Motion project", &[file::EXT]).pick_files() else { return };
        let r = &self.settings.render;
        let mut settings = r.last.clone();
        settings.fix();
        let preset = if r.last_preset.is_empty() { km_core::export::builtin_presets()[0].name.clone() } else { r.last_preset.clone() };
        let mut added = 0;
        for path in paths {
            match file::load(&path) {
                Ok(project) => {
                    let comp = project.comp().clone();
                    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    let dir = r.output_dir.clone().or_else(|| path.parent().map(PathBuf::from)).unwrap_or_default();
                    let output = crate::export_ui::output_for(&dir, &stem, &settings);
                    let mut item = km_core::queue::QueueItem::new(format!("{stem} · {}", comp.name), comp, project.media.clone(), output, preset.clone(), settings.clone());
                    item.comps = project.comps.clone();
                    self.queue.lock().add(item);
                    added += 1;
                }
                Err(e) => self.banners.push(format!("Couldn't add {}: {e}", file_name(&path))),
            }
        }
        if added > 0 {
            self.toast(ctx, format!("Added {added} project{} to the Render Queue", if added == 1 { "" } else { "s" }), ToastKind::Info);
        }
    }

    /// Render Queue: progress, finished renders, scheduled start.
    fn pump_queue(&mut self, ctx: &egui::Context, rs: Option<&eframe::egui_wgpu::RenderState>) {
        let r = &self.settings.render;
        for e in self.queue.sync(rs, &r.webhook_url, r.notify_progress) {
            match e {
                crate::queue::Event::Finished { name, output, secs, encoder } => self.toast(ctx, format!("Rendered {name} in {secs:.1} s ({encoder}) → {}", file_name(&output)), ToastKind::Info),
                crate::queue::Event::Failed { name, error } => self.toast(ctx, format!("Render failed: {name}: {error}"), ToastKind::Error),
                crate::queue::Event::QueueDone(n) => self.toast(ctx, format!("Render Queue finished ({n} done)"), ToastKind::Info),
            }
        }
        let q = self.queue.lock();
        if q.running.is_some() || q.active || q.start_at.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}

fn modal_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::popup(&ctx.global_style()).inner_margin(24).corner_radius(theme::R_CARD)
}

pub fn file_name(p: &std::path::Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

impl eframe::App for KhaosApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let rs = frame.wgpu_render_state().cloned();
        self.render_state.clone_from(&rs);
        if self.gpu.is_none()
            && let Some(rs) = &rs
        {
            self.gpu = Some(crate::render::Renderer::new(rs, theme::DISPLAY_FONT));
        }

        if ctx.input(|i| i.viewport().close_requested()) && self.doc.as_ref().is_some_and(|d| d.dirty) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.actions.push(Action::Quit);
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            self.actions.push(Action::DropFiles(dropped));
        }
        self.shortcuts(&ctx);

        let now = ctx.input(|i| i.time);
        let started = *self.started.get_or_insert(now);
        let anim = self.settings.appearance.animation;
        let speed = self.settings.appearance.animation_speed as f64;
        let sweep = theme::moves(&ctx, theme::Part::Sweep);
        let intro = if anim == UiAnimation::On { (if sweep { INTRO } else { INTRO_SWEEP as f64 }) / speed } else { 0.0 };
        if now - started < intro {
            let secs = ((now - started) * speed) as f32;
            ctx.request_repaint();
            if secs < INTRO_SWEEP {
                intro_screen(ui.painter(), ui.max_rect(), &self.logo, secs);
                return;
            }
            // the intro and Home side by side: Home pushes the intro out to the left (moved at the
            // end of the frame by `draw_push`); Tooltip order keeps the intro on top and unmoved by popups
            let k = theme::expo_out((secs - INTRO_SWEEP) / (INTRO as f32 - INTRO_SWEEP));
            let screen = ui.max_rect();
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("intro_push_dx"), (1.0 - k) * screen.width()));
            let top = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("intro_push")));
            let at = screen.translate(egui::vec2(-k * screen.width(), 0.0));
            intro_screen(&top.with_clip_rect(at), at, &self.logo, INTRO_SWEEP);
        }
        // Changing screens (Home, editor, Settings): the old page is photographed first (this frame
        // still draws it); colour bands then wipe it off with the new, live page behind them.
        if let Some(old) = self.shown_screen
            && old != self.screen
            && self.push_pending.is_none()
            && sweep
        {
            self.push_pending = Some((self.screen, now));
            self.screen = old;
            let (slot, c2) = (self.push_shot.clone(), ctx.clone());
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| {
                *slot.lock().expect("push shot") = Some(image);
                c2.request_repaint();
            })));
            ctx.request_repaint();
        }
        if let Some((next, asked)) = self.push_pending {
            let shot = self.push_shot.lock().expect("push shot").take();
            if let Some(image) = shot {
                let tex = ctx.load_texture("screen_push_old", (*image).clone(), egui::TextureOptions::LINEAR);
                self.screen = next;
                self.push_pending = None;
                self.push = Some((tex, now));
            } else if now - asked > 1.0 {
                // no picture came: just change (this used to compare with when the old screen
                // appeared, so it always gave up at once and there was never a transition)
                self.screen = next;
                self.push_pending = None;
            }
        }
        if self.shown_screen != Some(self.screen) {
            self.shown_screen = Some(self.screen);
            self.screen_since = now;
        }
        let fade = match anim {
            UiAnimation::On => 0.28 / speed,
            UiAnimation::Reduced => 0.12,
            UiAnimation::Off => 0.0,
        };
        let k = if fade > 0.0 && self.push.is_none() { ((now - self.screen_since) / fade).clamp(0.0, 1.0) as f32 } else { 1.0 };
        if k < 1.0 {
            ui.multiply_opacity(ease_out(k));
            ctx.request_repaint();
        }

        resize_edges(&ctx);
        title_bar(ui, self);

        let steps = self.settings.general.undo_steps as usize;
        if let Some(doc) = &mut self.doc {
            doc.begin_frame();
        }
        match self.screen {
            Screen::Home => home::show(ui, self),
            Screen::Editor if self.doc.is_some() => {
                self.sync_audio();
                editor::show(ui, self, rs.as_ref());
                self.run_audio_tool(&ctx);
            }
            Screen::Editor => self.screen = Screen::Home,
            Screen::Settings => settings_ui::show(ui, self),
        }
        crate::mcp::pump(self, &ctx);
        let interacting = ctx.input(|i| i.pointer.any_down()) || ctx.text_edit_focused();
        if let Some(doc) = &mut self.doc {
            doc.end_frame(interacting, steps);
        }

        self.overlays(&ctx);
        self.pump_queue(&ctx, rs.as_ref());
        self.export_dialog(&ctx);
        for action in std::mem::take(&mut self.actions) {
            self.run(&ctx, action);
        }
        self.autosave(&ctx);
        self.save_settings_if_changed(&ctx);
        self.window_title(&ctx);
        crate::widgets::animate_popups(&ctx, &mut self.popup_open, anim, self.settings.appearance.animation_speed);
        draw_push(self, &ctx);
    }



    fn on_exit(&mut self) {
        self.settings.clamp();
        let _ = self.settings.save_to(&self.settings_path);
    }
}

/// The intro hand-over (Home slides in beside the intro) and, between screens, the stripe wipe.
fn draw_push(app: &mut KhaosApp, ctx: &egui::Context) {
    // the intro handing over to Home: only the live page moves here, the intro draws itself
    if let Some(dx) = ctx.data_mut(|d| d.remove_temp::<f32>(egui::Id::unique("intro_push_dx"))) {
        for l in ctx.memory(|m| m.areas().visible_layer_ids()) {
            if l.order != egui::Order::Tooltip {
                ctx.transform_layer_shapes(l, egui::emath::TSTransform::from_translation(egui::vec2(dx, 0.0)));
            }
        }
    }
    let Some((tex, since)) = &app.push else { return };
    let span = 0.6 / app.settings.appearance.animation_speed.max(0.1) as f64;
    let k = ((ctx.input(|i| i.time) - since) / span) as f32;
    if k >= 1.0 {
        app.push = None;
        return;
    }
    // Stripe wipe: three slanted colour bands cross left to right, one just after another. Behind
    // them the new page is already live; ahead of the first band the old page (its picture) still
    // shows. Nothing slides: only the bands move.
    let screen = ctx.content_rect();
    // a real Area on top (a bare layer painter that no Area owns isn't painted)
    egui::Area::new(egui::Id::unique("screen_wipe")).order(egui::Order::Tooltip).fixed_pos(screen.min).interactable(false).fade_in(false).show(ctx, |ui| {
        let p = ui.painter().with_clip_rect(screen);
        let band = (screen.width() * 0.09).max(90.0);
        let slant = screen.height() * 0.3;
        let travel = screen.width() + 3.0 * band + slant;
        // leading band first (deep), then brand blue, then light, each a little later; a smooth
        // in-out ease so the bands are seen crossing (expo out would throw them across in a blink)
        let bands = [(0.0, Color32::from_rgb(0x0E, 0x2A, 0x99)), (0.05, theme::BRAND), (0.1, Color32::from_rgb(0x7C, 0x9B, 0xFF))];
        let ease = |x: f32| if x < 0.5 { 4.0 * x * x * x } else { 1.0 - (-2.0 * x + 2.0).powi(3) / 2.0 };
        let edge_of = |delay: f32| screen.min.x - band - slant + travel * ease(((k - delay) / (1.0 - 0.1)).clamp(0.0, 1.0));
        let (t, b) = (screen.min.y, screen.max.y);
        // the old page ahead of the leading band: a picture cut along the band's slanted edge
        let lead = edge_of(0.0) + band;
        let uv = |q: egui::Pos2| egui::pos2((q.x - screen.min.x) / screen.width(), (q.y - screen.min.y) / screen.height());
        let corners = [egui::pos2((lead + slant).max(screen.min.x), t), egui::pos2(screen.max.x, t), egui::pos2(screen.max.x, b), egui::pos2(lead.max(screen.min.x), b)];
        if corners[0].x < screen.max.x || corners[3].x < screen.max.x {
            let mut mesh = egui::Mesh::with_texture(tex.id());
            for q in corners {
                let q = egui::pos2(q.x.min(screen.max.x), q.y);
                mesh.vertices.push(egui::epaint::Vertex { pos: q, uv: uv(q), color: Color32::WHITE });
            }
            mesh.indices.extend([0, 1, 2, 0, 2, 3]);
            p.add(egui::Shape::mesh(mesh));
        }
        let quad = |x0: f32, x1: f32| vec![egui::pos2(x0 + slant, t), egui::pos2(x1 + slant, t), egui::pos2(x1, b), egui::pos2(x0, b)];
        // the last band first, so the leading one stays on top
        for (delay, color) in bands.iter().rev() {
            let edge = edge_of(*delay);
            p.add(egui::Shape::convex_polygon(quad(edge, edge + band), *color, egui::Stroke::NONE));
        }
    });
    ctx.request_repaint();
}
