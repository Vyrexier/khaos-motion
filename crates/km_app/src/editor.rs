//! Editor workspace, laid out and sized after After Effects (Vault: 26 - Screen Editor,
//! 61 - After Effects Reference): menu bar, tools, Project | Composition | Properties, Timeline.
use crate::app::{Action, Doc, KhaosApp, Tab};
use crate::theme::{self, BRAND_LINE, DEEP, LINE, MUTED, PANEL, RAISED, TEXT, TEXT2};
use crate::widgets::{self, KeyNav, LABELS, ROW, diamond, hot_value, icon_button, key_nav, stopwatch, twirl};
use egui::{Align2, Color32, Frame, Margin, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};
use km_core::anim::{Ease, Prop};
use km_core::project::{Comp, Layer, LayerKind, MediaKind, Transform};
use uuid::Uuid;

const RULER: f32 = 24.0;
const HEAD: f32 = 32.0;
const COLS_W: f32 = 380.0;
/// Property rows start here in the layer columns: just past the layer row's twirl.
const PROP_X: f32 = 2.0 + 24.0 + 4.0 + 24.0 + 4.0 + 12.0;
/// One more step in for an effect's or a mask's values.
const CHILD_STEP: f32 = 14.0;
/// Timeline layer row columns: number and kind icon slots have fixed widths so rows line up.
const NUM_W: f32 = 16.0;
const KIND_W: f32 = 14.0;
/// x of the number column's right edge and of the layer name, from the row's left edge:
/// 2 margin + eye 24 + speaker 24 + twirl 14 + chip 10, each followed by 4 spacing.
const NUM_X: f32 = 2.0 + 28.0 + 28.0 + 18.0 + 14.0 + NUM_W;
const NAME_X: f32 = NUM_X + 4.0 + KIND_W + 4.0 + 4.0;
const KEY_EPS: f64 = 1e-4;

/// Transform rows as AE shows them: Position holds X and Y in one row.
struct Group {
    name: &'static str,
    props: &'static [usize],
    unit: &'static str,
    speed: f64,
    decimals: usize,
}

const SCALE_GROUP: usize = 1;
const GROUPS: [Group; 4] = [
    Group { name: "Position", props: &[0, 1], unit: "", speed: 1.0, decimals: 1 },
    Group { name: "Scale", props: &[2], unit: "%", speed: 0.5, decimals: 1 },
    Group { name: "Rotation", props: &[3], unit: "°", speed: 0.5, decimals: 1 },
    Group { name: "Opacity", props: &[4], unit: "%", speed: 0.5, decimals: 0 },
];

/// Curve colors per dimension, like AE's red X / green Y.
const DIM_COLORS: [Color32; 2] = [Color32::from_rgb(0xD9, 0x5B, 0x5B), Color32::from_rgb(0x5B, 0xB5, 0x7A)];

/// Property rows of a layer: the transform groups, then its sliders (effects).
pub const TRANSFORM_GROUPS: usize = GROUPS.len();

/// `sound`: the layer carries audio, so it gets an Audio Levels row (AE: Audio > Audio Levels).
fn row_count(layer: &Layer, sound: bool) -> usize {
    GROUPS.len() + extras(layer, sound).len()
}

/// Rows after the transform, in AE's order: each mask (header + Feather, Opacity, Expansion),
/// Time Remap, path options, Audio Levels, the sliders, then each effect (header + params).
#[derive(Clone, Copy)]
enum Extra {
    /// 3D: 0 Position Z, 1 X Rotation, 2 Y Rotation, 3 Zoom (cameras)
    Three(usize),
    /// a shape or particle layer's own number (index into `LayerKind::props`)
    Kind(usize),
    MaskHeader(usize),
    MaskParam(usize, usize),
    Remap,
    FollowProgress,
    TextMargin,
    Levels,
    Slider(usize),
    EffectHeader(usize),
    EffectParam(usize, usize),
}

const MASK_PARAMS: [(&str, &str, f64, usize); 3] = [("Mask Feather", " px", 0.2, 1), ("Mask Opacity", "%", 0.5, 0), ("Mask Expansion", " px", 0.2, 1)];

fn extras(layer: &Layer, sound: bool) -> Vec<Extra> {
    let mut v = Vec::new();
    if layer.three.is_some() {
        v.extend((0..3).map(Extra::Three));
        if layer.kind == LayerKind::Camera {
            v.extend((3..6).map(Extra::Three));
        }
    }
    v.extend((0..layer.kind.props().len()).map(Extra::Kind));
    for m in 0..layer.masks.len() {
        v.push(Extra::MaskHeader(m));
        v.extend((0..MASK_PARAMS.len()).map(|k| Extra::MaskParam(m, k)));
    }
    if layer.time_remap.is_some() {
        v.push(Extra::Remap);
    }
    if layer.follow.is_some() {
        v.push(Extra::FollowProgress);
    }
    if layer.text_path.is_some() {
        v.push(Extra::TextMargin);
    }
    if sound {
        v.push(Extra::Levels);
    }
    v.extend((0..layer.sliders.len()).map(Extra::Slider));
    for (e, fx) in layer.effects.iter().enumerate() {
        v.push(Extra::EffectHeader(e));
        v.extend((0..fx.kind.params().len()).map(|i| Extra::EffectParam(e, i)));
    }
    v
}

fn extra_at(layer: &Layer, sound: bool, g: usize) -> Option<Extra> {
    (g >= GROUPS.len()).then(|| extra(layer, sound, g))
}

fn extra(layer: &Layer, sound: bool, g: usize) -> Extra {
    // past the end (the list changed this frame): an empty row
    extras(layer, sound).get(g - GROUPS.len()).copied().unwrap_or(Extra::Slider(usize::MAX))
}

/// Param rows of a closed effect or mask are not shown (its header's twirl).
fn row_hidden(ui: &egui::Ui, layer: &Layer, sound: bool, g: usize) -> bool {
    let open = |id: (&str, Uuid)| ui.data(|d| d.get_temp::<bool>(egui::Id::unique(id))).unwrap_or(true);
    g >= GROUPS.len()
        && match extra(layer, sound, g) {
            Extra::EffectParam(e, _) => layer.effects.get(e).is_some_and(|fx| !open(("fx_open", fx.id))),
            Extra::MaskParam(m, _) => layer.masks.get(m).is_some_and(|mk| !open(("mask_open", mk.id))),
            _ => false,
        }
}

fn is_remap_row(layer: &Layer, sound: bool, g: usize) -> bool {
    g >= GROUPS.len() && matches!(extra(layer, sound, g), Extra::Remap)
}

struct RowInfo {
    name: String,
    unit: &'static str,
    speed: f64,
    decimals: usize,
    ui: km_core::fx::ParamUi,
}

fn row_info(layer: &Layer, sound: bool, g: usize) -> RowInfo {
    match GROUPS.get(g) {
        Some(gr) => RowInfo { name: gr.name.into(), unit: gr.unit, speed: gr.speed, decimals: gr.decimals, ui: NUMBER },
        None => match extra(layer, sound, g) {
            Extra::Remap => RowInfo { name: "Time Remap".into(), unit: " s", speed: 0.01, decimals: 2, ui: NUMBER },
            Extra::MaskHeader(m) => RowInfo { name: layer.masks[m].name.clone(), unit: "", speed: 0.0, decimals: 0, ui: NUMBER },
            Extra::MaskParam(_, k) => RowInfo { name: MASK_PARAMS[k].0.into(), unit: MASK_PARAMS[k].1, speed: MASK_PARAMS[k].2, decimals: MASK_PARAMS[k].3, ui: NUMBER },
            Extra::FollowProgress => RowInfo { name: "Path Progress".into(), unit: "%", speed: 0.2, decimals: 1, ui: NUMBER },
            Extra::TextMargin => RowInfo { name: "First Margin".into(), unit: " px", speed: 0.5, decimals: 1, ui: NUMBER },
            Extra::Levels => RowInfo { name: "Audio Levels".into(), unit: " dB", speed: 0.1, decimals: 1, ui: NUMBER },
            Extra::Three(k) => {
                let (name, unit, speed) = [("Position Z", " px", 1.0), ("X Rotation", "°", 0.5), ("Y Rotation", "°", 0.5), ("Zoom", " px", 2.0), ("Focus Distance", " px", 2.0), ("Blur Level", "%", 0.5)][k.min(5)];
                RowInfo { name: name.into(), unit, speed, decimals: 1, ui: NUMBER }
            }
            Extra::Slider(i) => RowInfo { name: layer.sliders.get(i).map(|s| s.name.clone()).unwrap_or_default(), unit: "", speed: 0.5, decimals: 1, ui: NUMBER },
            Extra::Kind(i) => layer.kind.props().get(i).map(|(n, u, _)| RowInfo { name: n.clone(), unit: u, speed: 0.5, decimals: 1, ui: NUMBER }).unwrap_or(RowInfo { name: String::new(), unit: "", speed: 0.5, decimals: 1, ui: NUMBER }),
            Extra::EffectHeader(e) => RowInfo { name: layer.effects[e].kind.name().into(), unit: "", speed: 0.0, decimals: 0, ui: NUMBER },
            Extra::EffectParam(e, i) => {
                let d = &layer.effects[e].kind.params()[i];
                RowInfo { name: d.name.into(), unit: d.unit, speed: d.speed, decimals: d.decimals, ui: d.ui }
            }
        },
    }
}

fn group_props(layer: &mut Layer, sound: bool, g: usize) -> Vec<&mut Prop> {
    match GROUPS.get(g) {
        // Scale: X, and Y once the link is off
        Some(_) if g == SCALE_GROUP => std::iter::once(&mut layer.transform.scale).chain(layer.transform.scale_y.as_mut()).collect(),
        Some(gr) => layer.transform.props_mut().into_iter().enumerate().filter(|(i, _)| gr.props.contains(i)).map(|(_, (_, _, p))| p).collect(),
        None => match extra(layer, sound, g) {
            Extra::Remap => layer.time_remap.iter_mut().collect(),
            Extra::MaskHeader(_) => Vec::new(),
            Extra::MaskParam(m, k) => layer.masks.get_mut(m).map(|mk| vec![[&mut mk.feather, &mut mk.opacity, &mut mk.expansion].into_iter().nth(k).expect("3 params")]).unwrap_or_default(),
            Extra::FollowProgress => layer.follow.iter_mut().map(|f| &mut f.progress).collect(),
            Extra::TextMargin => layer.text_path.iter_mut().map(|f| &mut f.margin).collect(),
            Extra::Levels => layer.audio_levels.iter_mut().collect(),
            Extra::Three(k) => layer.three.as_mut().map(|th| vec![[&mut th.z, &mut th.rot_x, &mut th.rot_y, &mut th.zoom, &mut th.focus, &mut th.blur].into_iter().nth(k).expect("6 values")]).unwrap_or_default(),
            Extra::Slider(i) => layer.sliders.get_mut(i).map(|s| vec![&mut s.prop]).unwrap_or_default(),
            Extra::Kind(i) => layer.kind.props_mut().into_iter().nth(i).into_iter().collect(),
            Extra::EffectHeader(_) => Vec::new(),
            Extra::EffectParam(e, i) => {
                let fx = &mut layer.effects[e];
                let r = km_core::fx::slots(fx.kind, i);
                fx.params.get_mut(r).map(|ps| ps.iter_mut().collect()).unwrap_or_default()
            }
        },
    }
}

fn group_props_ref(layer: &Layer, sound: bool, g: usize) -> Vec<&Prop> {
    let tr = &layer.transform;
    match GROUPS.get(g) {
        Some(_) if g == SCALE_GROUP => std::iter::once(&tr.scale).chain(tr.scale_y.as_ref()).collect(),
        Some(gr) => gr.props.iter().map(|&i| [&tr.x, &tr.y, &tr.scale, &tr.rotation, &tr.opacity][i]).collect(),
        None => match extra(layer, sound, g) {
            Extra::Remap => layer.time_remap.iter().collect(),
            Extra::MaskHeader(_) => Vec::new(),
            Extra::MaskParam(m, k) => layer.masks.get(m).map(|mk| vec![[&mk.feather, &mk.opacity, &mk.expansion][k]]).unwrap_or_default(),
            Extra::FollowProgress => layer.follow.iter().map(|f| &f.progress).collect(),
            Extra::TextMargin => layer.text_path.iter().map(|f| &f.margin).collect(),
            Extra::Levels => layer.audio_levels.iter().collect(),
            Extra::Three(k) => layer.three.as_ref().map(|th| vec![[&th.z, &th.rot_x, &th.rot_y, &th.zoom, &th.focus, &th.blur][k.min(5)]]).unwrap_or_default(),
            Extra::Slider(i) => layer.sliders.get(i).map(|s| vec![&s.prop]).unwrap_or_default(),
            Extra::Kind(i) => layer.kind.props().into_iter().nth(i).map(|(_, _, p)| vec![p]).unwrap_or_default(),
            Extra::EffectHeader(_) => Vec::new(),
            Extra::EffectParam(e, i) => {
                let fx = &layer.effects[e];
                fx.params.get(km_core::fx::slots(fx.kind, i)).map(|ps| ps.iter().collect()).unwrap_or_default()
            }
        },
    }
}

const NUMBER: km_core::fx::ParamUi = km_core::fx::ParamUi::Number;

/// Whether a layer carries sound (a media layer whose file has an audio track).
fn has_sound(layer: &Layer, media: &[km_core::project::Media]) -> bool {
    matches!(layer.kind, LayerKind::Media { media: m } if media.iter().any(|x| x.id == m && x.info.is_some_and(|i| i.has_audio)))
}

pub fn show(ui: &mut egui::Ui, app: &mut KhaosApp, rs: Option<&eframe::egui_wgpu::RenderState>) {
    let peaks: Peaks = app.audio.cache.iter().map(|(p, d)| (p.clone(), std::sync::Arc::clone(&d.peaks))).collect();
    let peak = app.audio.take_peak();
    // RAM preview cache: the Settings > Performance budget, less 1 GB for the app itself
    let p = &app.settings.performance;
    let budget = km_core::memory::ram_budget(app.total_ram, p.ram_percent, p.ram_reserve_gb).saturating_sub(km_core::memory::GB);
    if let Some(g) = app.gpu.as_mut() {
        g.set_cache_budget(budget);
        let root = p.cache_dir.clone().unwrap_or_else(|| km_core::file::data_dir().join("Cache"));
        g.set_disk_cache(root, p.disk_cache_gb as u64 * km_core::memory::GB);
    }
    let (cached, on_disk) = app.gpu.as_ref().map(|g| g.cached_frames()).unwrap_or_default();
    tool_bar(ui, app);
    let easy = app.settings.timeline.new_keys_easy;
    let Some(doc) = &mut app.doc else { return };
    // the effect clicked last frame becomes the picked one; panels read it back this frame
    if let Some(Some(fid)) = ui.data_mut(|d| d.remove_temp::<Option<Uuid>>(fx_pick_id())) {
        doc.fx_selected = Some(fid);
    }
    let fx_now = doc.fx_selected;
    // the video file behind each layer, for effects that work on the source (Depth Map)
    let sources: std::collections::HashMap<Uuid, (std::path::PathBuf, km_core::project::MediaInfo)> = doc
        .project
        .comp()
        .layers
        .iter()
        .filter_map(|l| match l.kind {
            LayerKind::Media { media } => doc.project.media.iter().find(|m| m.id == media && m.kind == km_core::project::MediaKind::Video).and_then(|m| Some((l.id, (m.path.clone(), m.info?)))),
            _ => None,
        })
        .collect();
    ui.data_mut(|d| d.insert_temp(layer_sources_id(), std::sync::Arc::new(sources)));
    ai_consent_dialog(ui);
    // a new effect would be hidden while U shows only animated properties: show everything again
    let fx_count: usize = doc.project.comp().layers.iter().map(|l| l.effects.len()).sum();
    let fx_count_id = egui::Id::unique("fx_count");
    if ui.data(|d| d.get_temp::<usize>(fx_count_id)).is_some_and(|n| fx_count > n) {
        // open those layers fully instead
        for id in std::mem::take(&mut doc.revealed) {
            ui.data_mut(|d| d.insert_temp(twirl_id(id), true));
        }
    }
    ui.data_mut(|d| d.insert_temp(fx_count_id, fx_count));
    ui.data_mut(|d| d.insert_temp(fx_now_id(), fx_now));

    {
        use crate::keys::{Cmd, pressed};
        let hit = |c: Cmd| pressed(ui.ctx(), c);
        if hit(Cmd::Play) {
            doc.playing = !doc.playing;
        }
        if hit(Cmd::Graph) {
            doc.show_graph = !doc.show_graph;
        }
        if hit(Cmd::SelectAll) {
            let ids: Vec<Uuid> = doc.project.comp().layers.iter().map(|l| l.id).collect();
            doc.selected = ids.first().copied();
            doc.also = ids.into_iter().skip(1).collect();
        }
        if hit(Cmd::Marker) {
            add_marker(doc);
        }
        if hit(Cmd::CompSettings) {
            app.actions.push(Action::OpenCompSettings);
        }
        // AE: B / N set the work area's start / end at the playhead (export renders only that range)
        if hit(Cmd::WorkStart) {
            set_work_at(doc, true);
        }
        if hit(Cmd::WorkEnd) {
            set_work_at(doc, false);
        }
        if hit(Cmd::TimeRemap) {
            let ids: Vec<Uuid> = doc.selection().into_iter().filter(|id| doc.project.comp().layers.iter().any(|l| l.id == *id && matches!(l.kind, LayerKind::Media { .. }))).collect();
            let on = doc.project.comp().layers.iter().any(|l| ids.contains(&l.id) && l.time_remap.is_some());
            toggle_remap(doc, &ids, on);
        }
        if hit(Cmd::Ungroup) {
            if let Some(g) = doc.selected.filter(|g| doc.project.comp().layers.iter().any(|l| l.id == *g && matches!(l.kind, LayerKind::Group))) {
                let t = doc.time;
                km_core::rig::ungroup(doc.project.comp_mut(), g, t);
                doc.select_only(None);
            }
        }
        if hit(Cmd::Group) {
            group_selection(doc);
        }
        if hit(Cmd::Pen) {
            doc.pen = true;
        }
        if hit(Cmd::Selection) {
            doc.pen = false;
        }
        if hit(Cmd::NextStop) {
            doc.time = next_stop(doc, true).unwrap_or(doc.time);
        }
        if hit(Cmd::PrevStop) {
            doc.time = next_stop(doc, false).unwrap_or(doc.time);
        }
        if hit(Cmd::Split) {
            split_selection(doc);
        }
        if hit(Cmd::Duplicate) {
            duplicate_selection(doc);
        }
        if hit(Cmd::Delete) {
            // a clicked effect goes first (like AE's Effect Controls), then layers
            let fid = doc.fx_selected.take();
            let removed = fid.is_some_and(|fid| {
                let sel = doc.selection();
                doc.project.comp_mut().layers.iter_mut().filter(|l| sel.contains(&l.id)).any(|l| {
                    let n = l.effects.len();
                    l.effects.retain(|e| e.id != fid);
                    l.effects.len() != n
                })
            });
            // then keyframes picked in the timeline, then layers
            if !removed && !delete_picked_keys(doc) {
                delete_selection(doc);
            }
        }
        if hit(Cmd::RevealAnimated) {
            toggle_reveal(ui.ctx(), doc);
        }
        if hit(Cmd::SearchEffects) {
            ui.data_mut(|d| d.insert_temp(egui::Id::unique("fx_search_focus"), true));
        }
        // Enter renames the selected layer (AE), unless typing somewhere or drawing with the Pen
        let renaming = ui.data(|d| d.get_temp::<Option<(Uuid, String)>>(rename_id())).flatten().is_some();
        if !renaming
            && !doc.pen
            && !ui.ctx().egui_wants_keyboard_input()
            && ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.is_none())
            && doc.also.is_empty()
            && let Some(id) = doc.selected
        {
            let name = doc.project.comp().layers.iter().find(|l| l.id == id).map(|l| l.name.clone()).unwrap_or_default();
            ui.data_mut(|d| d.insert_temp(rename_id(), Some((id, name))));
        }
        if hit(Cmd::Move3d) {
            doc.gizmo = crate::view3d::GizmoMode::Move;
        }
        if hit(Cmd::Rotate3d) {
            doc.gizmo = crate::view3d::GizmoMode::Rotate;
        }
        if hit(Cmd::Scale3d) {
            doc.gizmo = crate::view3d::GizmoMode::Scale;
        }
        if hit(Cmd::Precompose) {
            precompose(doc);
        }
        if hit(Cmd::NewCamera) {
            add_camera(doc);
        }
        if hit(Cmd::VoiceOver) {
            app.actions.push(Action::VoiceOver);
        }
    }
    poll_tracking(doc);
    if doc.tracking.is_some() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
    if doc.playing {
        // with a sound card the playhead follows the audio clock (set in app.rs); otherwise frame time
        if !doc.audio_clock {
            let dt = ui.input(|i| i.stable_dt).min(0.1) as f64;
            let (ws, we) = doc.project.comp().work();
            doc.time += dt;
            if doc.time >= we || doc.time < ws {
                doc.time = ws; // loop inside the work area, like AE
            }
        }
        ui.ctx().request_repaint();
    }

    let mut dock = std::mem::replace(&mut doc.dock, egui_dock::DockState::new(Vec::new()));
    let mut style = egui_dock::Style::from_egui(ui.style().as_ref());
    style.tab_bar.bg_fill = DEEP;
    style.tab_bar.height = 24.0;
    style.tab_bar.hline_color = DEEP;
    style.separator.color_idle = DEEP;
    style.separator.color_hovered = BRAND_LINE;
    style.separator.width = 3.0;
    style.tab.active.bg_fill = PANEL;
    style.tab.active.text_color = TEXT;
    style.tab.focused = style.tab.active.clone();
    style.tab.inactive.bg_fill = DEEP;
    style.tab.inactive.text_color = MUTED;
    style.tab.hovered.bg_fill = PANEL;
    style.tab.hovered.text_color = TEXT2;
    style.tab.tab_body.bg_fill = PANEL;
    style.tab.tab_body.stroke = Stroke::NONE;
    style.tab.tab_body.inner_margin = Margin::ZERO;
    // square tabs that join their panel body, like AE
    style.tab_bar.corner_radius = egui::CornerRadius::ZERO;
    style.tab.tab_body.corner_radius = egui::CornerRadius::ZERO;
    for t in [&mut style.tab.active, &mut style.tab.inactive, &mut style.tab.focused, &mut style.tab.hovered, &mut style.tab.active_with_kb_focus, &mut style.tab.inactive_with_kb_focus, &mut style.tab.focused_with_kb_focus] {
        t.corner_radius = egui::CornerRadius::ZERO;
    }
    let mut close: Option<Tab> = None;
    egui_dock::DockArea::new(&mut dock)
        .style(style)
        .show_close_buttons(false)
        .show_leaf_close_all_buttons(false)
        .show_leaf_collapse_buttons(false)
        .show_inside(ui, &mut Tabs { doc, actions: &mut app.actions, easy, gpu: app.gpu.as_mut().zip(rs), peaks: &peaks, peak, cached: &cached, on_disk: &on_disk, queue: &app.queue, webhook_on: !app.settings.render.webhook_url.trim().is_empty(), voice: &mut app.voice, voice_fx: &mut app.settings.voice_fx, monitor: &app.audio.monitor, close: &mut close, idle_cache: app.settings.performance.idle_cache });
    // right-click a panel's tab › Close panel (Window menu opens it again)
    if let Some(at) = close.and_then(|t| dock.find_tab(&t)) {
        dock.remove_tab(at);
    }
    doc.dock = dock;
}

/// Editor menus, drawn inside the app's single title bar (see `app::title_bar`).
pub fn menus(ui: &mut egui::Ui, app: &mut KhaosApp) {
    let Some(doc) = &mut app.doc else { return };
    let actions = &mut app.actions;
    egui::MenuBar::new().ui(ui, |ui| {
        ui.menu_button("File", |ui| {
            menu_item(ui, "New project…", &crate::keys::label(crate::keys::Cmd::New), actions, Action::OpenNewProjectDialog);
            menu_item(ui, "Open…", &crate::keys::label(crate::keys::Cmd::Open), actions, Action::OpenDialog);
            ui.separator();
            menu_item(ui, "Save", &crate::keys::label(crate::keys::Cmd::Save), actions, Action::Save);
            menu_item(ui, "Save as…", &crate::keys::label(crate::keys::Cmd::SaveAs), actions, Action::SaveAs);
            ui.separator();
            menu_item(ui, "Import…", &crate::keys::label(crate::keys::Cmd::Import), actions, Action::ImportDialog);
            ui.separator();
            menu_item(ui, "Close project", "", actions, Action::CloseProject);
        });
        ui.menu_button("Edit", |ui| {
            if ui.add_enabled(doc.can_undo(), egui::Button::new("Undo").shortcut_text(crate::keys::label(crate::keys::Cmd::Undo))).clicked() {
                actions.push(Action::Undo);
            }
            if ui.add_enabled(doc.can_redo(), egui::Button::new("Redo").shortcut_text(crate::keys::label(crate::keys::Cmd::Redo))).clicked() {
                actions.push(Action::Redo);
            }
            ui.separator();
            menu_item(ui, "Settings…", &crate::keys::label(crate::keys::Cmd::Settings), actions, Action::OpenSettings);
        });
        ui.menu_button("Layer", |ui| {
            if ui.button("New text layer").clicked() {
                add_text(doc);
            }
            if ui.button("New solid").clicked() {
                add_solid(doc);
            }
            if ui.button("New null").clicked() {
                add_null(doc);
            }
            if ui.button("New adjustment layer").on_hover_text("Its effects change every layer under it").clicked() {
                add_adjustment(doc);
            }
            ui.menu_button("New shape layer", |ui| {
                for (name, geom) in [("Rectangle", Item::rect(500.0, 360.0)), ("Ellipse", Item::ellipse(420.0, 420.0)), ("Star", Item::star(260.0)), ("Polygon", Item::polygon(240.0))] {
                    if ui.button(name).clicked() {
                        add_vector(doc, Some(geom));
                        ui.close();
                    }
                }
                if ui.button("Empty (draw with the Pen)").clicked() {
                    add_vector(doc, None);
                    ui.close();
                }
            });
            if ui.button("New particles").on_hover_text("Sparks, dust, snow or smoke flying from the layer's position").clicked() {
                let comp = doc.project.comp_mut();
                let n = comp.layers.iter().filter(|l| matches!(l.kind, LayerKind::Particles(_))).count() + 1;
                let id = comp.add_layer(LayerKind::Particles(Default::default()), &format!("Particles {n}"));
                doc.select_only(Some(id));
            }
            if ui.add(egui::Button::new("New camera").shortcut_text(crate::keys::label(crate::keys::Cmd::NewCamera))).clicked() {
                add_camera(doc);
            }
            ui.menu_button("New 3D shape", |ui| {
                for p in km_core::project::Primitive::ALL {
                    if ui.button(p.label()).clicked() {
                        add_shape(doc, p);
                        ui.close();
                    }
                }
            });
            ui.menu_button("New light", |ui| {
                for k in km_core::project::LightKind::ALL {
                    if ui.button(k.label()).clicked() {
                        add_light(doc, k);
                        ui.close();
                    }
                }
            });
            ui.separator();
            if ui.add(egui::Button::new("Pre-compose").shortcut_text(crate::keys::label(crate::keys::Cmd::Precompose))).on_hover_text("Move the selected layers into a new comp").clicked() {
                precompose(doc);
            }
            if ui.add(egui::Button::new("Group").shortcut_text(crate::keys::label(crate::keys::Cmd::Group))).clicked() {
                group_selection(doc);
            }
            if ui.add(egui::Button::new("Ungroup").shortcut_text(crate::keys::label(crate::keys::Cmd::Ungroup))).clicked()
                && let Some(g) = doc.selected
            {
                let t = doc.time;
                km_core::rig::ungroup(doc.project.comp_mut(), g, t);
                doc.select_only(None);
            }
            ui.separator();
            if ui.add(egui::Button::new("Split at playhead").shortcut_text(crate::keys::label(crate::keys::Cmd::Split))).clicked() {
                split_selection(doc);
            }
            if ui.add(egui::Button::new("Add marker").shortcut_text(crate::keys::label(crate::keys::Cmd::Marker))).clicked() {
                let (t, fps) = (doc.time, doc.project.comp().fps);
                km_core::rig::toggle_marker(&mut doc.project.comp_mut().markers, t, fps);
            }
        });
        ui.menu_button("Composition", |ui| {
            menu_item(ui, "Composition settings…", &crate::keys::label(crate::keys::Cmd::CompSettings), actions, Action::OpenCompSettings);
            ui.separator();
            if ui.add(egui::Button::new("Work area start at playhead").shortcut_text(crate::keys::label(crate::keys::Cmd::WorkStart))).clicked() {
                set_work_at(doc, true);
            }
            if ui.add(egui::Button::new("Work area end at playhead").shortcut_text(crate::keys::label(crate::keys::Cmd::WorkEnd))).clicked() {
                set_work_at(doc, false);
            }
            if ui.button("Work area to whole comp").clicked() {
                let c = doc.project.comp_mut();
                c.work_start = 0.0;
                c.work_end = None;
            }
            ui.separator();
            menu_item(ui, "Export work area…", &crate::keys::label(crate::keys::Cmd::Export), actions, Action::Export);
            menu_item(ui, "Add projects to Render Queue…", "", actions, Action::QueueAddProjects);
        });
        ui.menu_button("Effect", |ui| add_effect_menu(ui, doc));
        ui.menu_button("Animation", |ui| {
            if ui.add(egui::Button::new("Graph editor").shortcut_text(crate::keys::label(crate::keys::Cmd::Graph)).selected(doc.show_graph)).clicked() {
                doc.show_graph = !doc.show_graph;
            }
        });
        ui.menu_button("Window", |ui| {
            for (tab, name) in [(Tab::Properties, "Properties"), (Tab::CompSettings, "Composition Settings"), (Tab::EffectControls, "Effect Controls"), (Tab::Effects, "Effects & Presets"), (Tab::Audio, "Audio"), (Tab::Tracker, "Tracker"), (Tab::VoiceOver, "Voice Over"), (Tab::Queue, "Render Queue"), (Tab::Project, "Project")] {
                if ui.button(name).clicked() {
                    doc.open_tab(tab);
                }
            }
            ui.separator();
            if ui.button("Reset workspace").clicked() {
                doc.dock = Doc::new(doc.project.clone(), None, None).dock;
            }
        });
    });
}

fn tool_bar(ui: &mut egui::Ui, app: &mut KhaosApp) {
    let Some(doc) = &mut app.doc else { return };
    egui::Panel::top("editor_tools")
        .exact_size(34.0)
        .frame(Frame::new().fill(PANEL).inner_margin(Margin::symmetric(8, 0)).stroke(Stroke::new(1.0, DEEP)))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let tools = egui::Id::unique("tool_slide");
                if widgets::tool_button(ui, tools, !doc.pen, "Selection (V)", |p, r, c| {
                    let o = r.min;
                    let pts = [o + vec2(1.0, 0.0), o + vec2(10.0, 7.5), o + vec2(5.5, 8.0), o + vec2(3.5, 12.0)];
                    p.add(Shape::convex_polygon(pts.to_vec(), c, Stroke::NONE));
                })
                .clicked()
                {
                    doc.pen = false;
                }
                if widgets::tool_button(ui, tools, doc.pen, "Pen (G): click for corners, drag for curves, click the first point to close. With a layer selected it draws a mask on it; with none, a new shape", |p, r, c| {
                    let tip = r.center_bottom() + vec2(0.0, -1.0);
                    p.add(Shape::convex_polygon(vec![r.center_top() + vec2(0.0, 1.0), r.right_center() + vec2(-1.5, 0.0), tip, r.left_center() + vec2(1.5, 0.0)], Color32::TRANSPARENT, Stroke::new(1.3, c)));
                    p.circle_filled(r.center() + vec2(0.0, 1.0), 1.3, c);
                })
                .clicked()
                {
                    doc.pen = !doc.pen;
                }
                if icon_button(ui, false, "Add a text layer", |p, r, c| {
                    p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.5, c));
                    p.line_segment([r.center_top(), r.center_bottom()], Stroke::new(1.5, c));
                })
                .clicked()
                {
                    add_text(doc);
                }
                if icon_button(ui, false, "Add a solid", |p, r, c| {
                    p.rect_stroke(r.shrink2(vec2(0.0, 1.5)), 1.0, Stroke::new(1.3, c), StrokeKind::Inside);
                })
                .clicked()
                {
                    add_solid(doc);
                }
                if icon_button(ui, false, "Add a null (to link layers and move them together)", |p, r, c| {
                    let b = r.shrink(1.5);
                    p.rect_stroke(b, 0.0, Stroke::new(1.2, c), StrokeKind::Inside);
                    p.line_segment([b.left_top(), b.right_bottom()], Stroke::new(1.0, c));
                    p.line_segment([b.right_top(), b.left_bottom()], Stroke::new(1.0, c));
                })
                .clicked()
                {
                    add_null(doc);
                }
                if icon_button(ui, false, "Group selected layers (Ctrl G)", |p, r, c| {
                    let b = r.shrink2(vec2(0.0, 2.0));
                    p.rect_stroke(b, 1.0, Stroke::new(1.2, c), StrokeKind::Inside);
                    p.hline(b.min.x..=b.min.x + b.width() * 0.45, b.min.y - 1.5, Stroke::new(1.2, c));
                })
                .clicked()
                {
                    group_selection(doc);
                }
                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(RichText::new(if doc.pen { "Pen: click to add points, drag for curves, click the first point to close, Enter to end an open path, Esc to cancel" } else { "Drag effects from Effects & Presets onto a layer" }).font(theme::body(11.0)).color(MUTED));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(theme::primary("Export")).on_hover_text("Render the work area to an MP4 (Ctrl M)").clicked() {
                        app.actions.push(Action::Export);
                    }
                });
            });
        });
}

fn menu_item(ui: &mut egui::Ui, label: &str, keys: &str, actions: &mut Vec<Action>, action: Action) {
    if ui.add(egui::Button::new(label).shortcut_text(keys)).clicked() {
        actions.push(action);
    }
}

fn add_text(doc: &mut Doc) {
    let comp = doc.project.comp_mut();
    let size = (comp.height as f32 / 10.0).clamp(24.0, 400.0);
    let n = comp.layers.len() + 1;
    let id = comp.add_layer(LayerKind::Text { text: "Text".into(), size, color: [255, 255, 255] }, &format!("Text {n}"));
    doc.select_only(Some(id));
}

use km_core::shape::Item;

/// Layer › New shape layer: one shape (or none, to draw paths with the Pen and convert them).
fn add_vector(doc: &mut Doc, geom: Option<km_core::shape::Geom>) {
    let comp = doc.project.comp_mut();
    let n = comp.layers.iter().filter(|l| matches!(l.kind, LayerKind::Vector(_))).count() + 1;
    let items = geom.map(|g| vec![Item::new(g, [0x1C, 0x4F, 0xFD])]).unwrap_or_default();
    let id = comp.add_layer(LayerKind::Vector(km_core::shape::Vector { items, ..Default::default() }), &format!("Shape Layer {n}"));
    doc.select_only(Some(id));
}

/// AE Layer › New › Adjustment Layer: a comp-sized white solid with the switch on, on top.
fn add_adjustment(doc: &mut Doc) {
    let comp = doc.project.comp_mut();
    let (w, h) = (comp.width, comp.height);
    let n = comp.layers.iter().filter(|l| l.adjustment).count() + 1;
    let id = comp.add_layer(LayerKind::Solid { color: [255, 255, 255], width: w, height: h }, &format!("Adjustment Layer {n}"));
    if let Some(l) = comp.layers.iter_mut().find(|l| l.id == id) {
        l.adjustment = true;
    }
    doc.select_only(Some(id));
}

fn add_solid(doc: &mut Doc) {
    let comp = doc.project.comp_mut();
    let (w, h) = (comp.width / 2, comp.width / 2);
    let n = comp.layers.len() + 1;
    let id = comp.add_layer(LayerKind::Solid { color: [0x1C, 0x4F, 0xFD], width: w, height: h }, &format!("Solid {n}"));
    doc.select_only(Some(id));
}

struct Tabs<'a> {
    doc: &'a mut Doc,
    /// a panel closed from its tab's right-click menu this frame
    close: &'a mut Option<Tab>,
    /// Settings › Performance › Cache frames when idle
    idle_cache: bool,
    actions: &'a mut Vec<Action>,
    /// Settings › Timeline › New keyframes
    easy: bool,
    gpu: Option<(&'a mut crate::render::Renderer, &'a eframe::egui_wgpu::RenderState)>,
    peaks: &'a Peaks,
    /// output peak (left, right) since last frame, for the Audio panel's meter
    peak: [f32; 2],
    /// frames in the RAM preview cache, for the timeline's green bar
    cached: &'a [i64],
    /// frames in the disk cache, for the timeline's blue bar
    on_disk: &'a [i64],
    queue: &'a crate::queue::RenderQueue,
    webhook_on: bool,
    voice: &'a mut crate::voice::Voice,
    voice_fx: &'a mut Vec<km_core::fx::Effect>,
    monitor: &'a std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<f32>>>,
}

/// Waveform peaks per sound file, for drawing in the timeline.
type Peaks = std::collections::HashMap<std::path::PathBuf, std::sync::Arc<Vec<f32>>>;

impl egui_dock::TabViewer for Tabs<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::unique(*tab)
    }

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        let comp = self.doc.project.comp().name.clone();
        match tab {
            Tab::Project => "Project".into(),
            Tab::Viewer => format!("Composition  {comp}").into(),
            Tab::Properties => "Properties".into(),
            Tab::Timeline => comp.into(),
            Tab::Audio => "Audio".into(),
            Tab::CompSettings => "Composition Settings".into(),
            Tab::Effects => "Effects & Presets".into(),
            Tab::Tracker => "Tracker".into(),
            Tab::VoiceOver => "Voice Over".into(),
            Tab::EffectControls => match self.doc.selected.and_then(|id| self.doc.project.comp().layers.iter().find(|l| l.id == id)) {
                Some(l) => format!("Effect Controls  {}", l.name).into(),
                None => "Effect Controls".into(),
            },
            Tab::Queue => match self.queue.lock().waiting() {
                0 => "Render Queue".into(),
                n => format!("Render Queue ({n})").into(),
            },
        }
    }

    fn context_menu(&mut self, ui: &mut egui::Ui, tab: &mut Tab, _path: egui_dock::NodePath) {
        // the composition and the timeline stay: everything else can be closed and reopened from Window
        if matches!(tab, Tab::Viewer | Tab::Timeline) {
            ui.label(RichText::new("This panel always stays open").font(theme::body(12.0)).color(MUTED));
        } else if ui.button("Close panel").clicked() {
            *self.close = Some(*tab);
            ui.close();
        }
    }

    fn on_tab_button(&mut self, tab: &mut Tab, response: &egui::Response) {
        response.ctx.data_mut(|d| d.insert_temp(egui::Id::unique(("tab_btn", *tab)), response.rect));
    }

    // shortcut: panels dock only; floating windows need their own frame styling first
    fn allowed_in_windows(&self, _tab: &mut Tab) -> bool {
        false
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        ui.style_mut().spacing.interact_size.y = ROW;
        ui.style_mut().spacing.button_padding = vec2(8.0, 1.0);
        // the tab line slides; a newly opened tab's page slides in from the side it came from
        let dx = ui.data(|d| d.get_temp::<Rect>(egui::Id::unique(("tab_btn", *tab)))).map(|btn| widgets::tab_motion(ui, btn)).unwrap_or(0.0);
        if dx.abs() > 0.5 {
            // laid out shifted, but clipped to the panel so nothing slides over its neighbours
            let clip = ui.clip_rect().intersect(ui.max_rect());
            let mut moved = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect().translate(vec2(dx, 0.0))).layout(*ui.layout()));
            moved.set_clip_rect(clip);
            self.tab_body(&mut moved, tab);
            ui.allocate_rect(ui.max_rect(), Sense::hover());
        } else {
            self.tab_body(ui, tab);
        }
    }
}

impl Tabs<'_> {
    fn tab_body(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        match tab {
            Tab::Project => padded(ui, |ui| project_panel(ui, self.doc, self.actions)),
            Tab::Viewer => viewer(ui, self.doc, self.gpu.as_mut().map(|(r, rs)| (&mut **r, *rs)), self.idle_cache),
            Tab::Properties => {
                let r = self.gpu.as_ref().map(|(r, _)| &**r);
                padded(ui, |ui| properties(ui, self.doc, self.easy, r))
            }
            Tab::Timeline => timeline(ui, self.doc, self.easy, self.peaks, self.cached, self.on_disk),
            Tab::Audio => padded(ui, |ui| audio_panel(ui, self.doc, self.peak)),
            Tab::CompSettings => padded(ui, |ui| {
                let comp = self.doc.project.comp_mut();
                let about = format!("{}  ·  size, frame rate, length and work area", comp.name);
                widgets::dialog_header(ui, "Composition Settings", &about);
                ui.add_space(10.0);
                comp_settings(ui, comp);
            }),
            Tab::Effects => padded(ui, |ui| effect_library(ui, self.doc)),
            Tab::EffectControls => padded(ui, |ui| effect_controls(ui, self.doc, self.easy)),
            Tab::Tracker => padded(ui, |ui| tracker_panel(ui, self.doc)),
            Tab::VoiceOver => padded(ui, |ui| crate::voice::panel(ui, self.voice, self.voice_fx, self.monitor, self.doc, self.actions)),
            Tab::Queue => padded(ui, |ui| crate::export_ui::queue_panel(ui, &mut self.queue.lock(), self.actions, self.webhook_on)),
        }
    }
}

fn padded(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    Frame::new().inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, add);
    });
}

// ---------------------------------------------------------------- shared transform row

/// New keys start linear; with the setting on they start as Easy ease.
fn ease_new_key(prop: &mut Prop, t: f64, keys_before: usize, easy: bool) {
    if easy
        && prop.keys.len() > keys_before
        && let Some(k) = prop.keys.iter_mut().find(|k| (k.t - t).abs() < KEY_EPS)
    {
        Ease::Easy.apply(k);
    }
}

fn group_key_times<'a>(props: impl IntoIterator<Item = &'a Prop>) -> Vec<f64> {
    let mut v: Vec<f64> = props.into_iter().flat_map(|p| p.keys.iter().map(|k| k.t)).collect();
    v.sort_by(f64::total_cmp);
    v.dedup_by(|a, b| (*a - *b).abs() < KEY_EPS);
    v
}

/// One AE property row: `◀◆▶  stopwatch  Name   value, value`. Returns a time to jump to, if any.
#[allow(clippy::too_many_arguments)]
fn group_row(ui: &mut egui::Ui, layer: &mut Layer, sound: bool, g: usize, t: f64, easy: bool, graph_sel: &mut usize, name_w: f32) -> Option<f64> {
    if g >= GROUPS.len() {
        match extra(layer, sound, g) {
            Extra::EffectHeader(e) => {
                effect_header(ui, layer, e, t);
                return None;
            }
            Extra::MaskHeader(m) => {
                mask_header(ui, layer, m, t);
                return None;
            }
            _ => {}
        }
    }
    let group = row_info(layer, sound, g);
    let layer_id = layer.id;
    let mut props = group_props(layer, sound, g);
    let times = group_key_times(props.iter().map(|p| &**p));
    let animated = !times.is_empty();
    let on_key = props.iter().any(|p| p.has_key_at(t));
    let prev = times.iter().rev().find(|&&k| k < t - KEY_EPS).copied();
    let next = times.iter().find(|&&k| k > t + KEY_EPS).copied();
    let mut jump = None;

    match key_nav(ui, animated, on_key, prev.is_some(), next.is_some()) {
        KeyNav::Prev => jump = prev,
        KeyNav::Next => jump = next,
        KeyNav::Toggle => {
            for p in props.iter_mut() {
                if on_key == p.has_key_at(t) {
                    let before = p.keys.len();
                    p.toggle_key(t);
                    ease_new_key(p, t, before, easy);
                }
            }
        }
        KeyNav::None => {}
    }
    let sw = stopwatch(ui, animated);
    if sw.clicked() && ui.input(|i| i.modifiers.alt) {
        crate::expr_ui::toggle(ui, layer_id, g, &mut props);
    } else if sw.clicked() {
        for p in props.iter_mut() {
            if animated {
                p.v = p.keyed_at(t);
                p.keys.clear();
            } else {
                p.toggle_key(t);
                ease_new_key(p, t, 0, easy);
            }
        }
        *graph_sel = g;
    }
    crate::expr_ui::mark(ui, layer_id, g, &group.name, &mut props, t);
    let selected = *graph_sel == g;
    let name_font = if selected {
        theme::medium(12.0)
    } else {
        theme::body(12.0)
    };
    let galley = ui.painter().layout_no_wrap(
        group.name.to_string(),
        name_font,
        if selected { TEXT } else { TEXT2 },
    );
    // a long name (Blend with original…) pushes its value right instead of running into it
    let (rect, resp) =
        ui.allocate_exact_size(vec2(name_w.max(galley.size().x + 8.0), ROW), Sense::click());
    ui.painter().galley(
        pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
        galley,
        TEXT,
    );
    if resp.on_hover_text("Show in the graph editor").clicked() {
        *graph_sel = g;
    }
    let n = props.len();
    // AE's chain: Scale X and Y move together until it is clicked off
    let link_click = g == SCALE_GROUP
        && icon_button(ui, n == 1, if n == 1 { "Scale X and Y are linked: click to set them apart" } else { "Link Scale X and Y again" }, |p, r, c| {
            // two chain links side by side: overlapping when linked, pulled apart when not
            let w = if n == 1 { r.width() * 0.62 } else { r.width() * 0.4 };
            let h = (r.height() * 0.55).max(5.0);
            let cy = r.center().y;
            for x in [r.min.x, r.max.x - w] {
                p.rect_stroke(Rect::from_min_size(pos2(x, cy - h / 2.0), vec2(w, h)), h / 2.0, Stroke::new(1.3, c), StrokeKind::Inside);
            }
        })
        .clicked();
    let set = |props: &mut Vec<&mut Prop>, vals: &[f64]| {
        for (p, v) in props.iter_mut().zip(vals) {
            let before = p.keys.len();
            p.set_at(t, *v);
            ease_new_key(p, t, before, easy);
        }
    };
    match group.ui {
        // effect choices (Wiggle type, Shake edges…) as a dropdown
        km_core::fx::ParamUi::Choice(options) if n == 1 => {
            let cur = (props[0].value_at(t).round().max(0.0) as usize).min(options.len() - 1);
            let mut pick = None;
            egui::ComboBox::from_id_salt(("choice", layer_id, g)).selected_text(RichText::new(options[cur]).font(theme::body(11.0)).color(widgets::hot_color())).width(90.0).show_ui(ui, |ui| {
                for (k, o) in options.iter().enumerate() {
                    if ui.selectable_label(k == cur, *o).clicked() {
                        pick = Some(k);
                    }
                }
            });
            if let Some(k) = pick {
                set(&mut props, &[k as f64]);
            }
        }
        km_core::fx::ParamUi::Color if n == 3 => {
            let mut c = [0, 1, 2].map(|k| props[k].value_at(t).round().clamp(0.0, 255.0) as u8);
            if widgets::color_button(ui, ("fxcolor", layer_id, g), &mut c) {
                set(&mut props, &c.map(|v| v as f64));
            }
        }
        _ => {
            for i in 0..n {
                let mut v = props[i].value_at(t);
                let unit = if i + 1 == n { group.unit } else { "," };
                if hot_value(ui, ("hot", layer_id, g, i), &mut v, group.speed, group.decimals, unit) {
                    let before = props[i].keys.len();
                    props[i].set_at(t, v);
                    ease_new_key(props[i], t, before, easy);
                }
            }
        }
    }
    drop(props);
    if link_click {
        let tr = &mut layer.transform;
        tr.scale_y = match tr.scale_y {
            Some(_) => None,
            None => Some(tr.scale.clone()),
        };
    }
    jump
}

/// Effect header row: twirl, fx switch, name, delete; right-click for order, duplicate, reset.
/// Mesh Warp: drag the grid's points. Liquify: paint with the brush. `None` when the selected
/// layer has neither (or the Liquify brush is off), so the other viewer tools get the mouse.
#[allow(clippy::too_many_arguments)]
fn warp_tools(
    ui: &mut egui::Ui,
    doc: &mut Doc,
    comp: &Comp,
    painter: &egui::Painter,
    to_screen: &dyn Fn([f64; 2]) -> Pos2,
    to_comp: &dyn Fn(Pos2) -> [f64; 2],
    pointer: Option<Pos2>,
    pressed: bool,
    down: bool,
    over: bool,
    t: f64,
    layer_size: Option<Vec2>,
) -> Option<bool> {
    use km_core::fx::EffectKind;
    let sel = doc.selected?;
    let layer = comp.layers.iter().find(|l| l.id == sel)?;
    let ei = layer.effects.iter().position(|e| e.enabled && (e.kind == EffectKind::MeshWarp || (e.kind == EffectKind::Liquify && e.choice(0, t) == 1)))?;
    // the grid lives on the layer: its own pixels, 0,0 at its center, carried by its place in the comp
    let size = layer_size?;
    let (w, h) = (size.x as f64, size.y as f64);
    let world = km_core::rig::world(comp, sel, t)?;
    let stretch = layer.transform.stretch(t);
    // the picture Shake moves inside the layer carries the grid too (as in the render)
    let hits: Vec<f64> = layer.markers.iter().map(|m| layer.local_time(m.t)).collect();
    let (sx, sy, sr, sz) = km_core::fx::shake(&layer.effects, layer.local_time(t), &hits).map_or((0.0, 0.0, 0.0, 1.0), |sh| (sh.x, sh.y, sh.rotation.to_radians(), (sh.zoom / 100.0).max(0.05)));
    let (sn, cs) = sr.sin_cos();
    let to_screen = |p: [f64; 2]| {
        let q = [sx + sz * (p[0] * cs - p[1] * sn), sy + sz * (p[0] * sn + p[1] * cs)];
        let (x, y) = world.to_world(q[0], q[1] * stretch);
        to_screen([x, y])
    };
    let to_comp = |p: Pos2| {
        let c = to_comp(p);
        let (x, y) = world.to_local(c[0], c[1]);
        let (qx, qy) = ((x - sx) / sz, (y / stretch.max(1e-6) - sy) / sz);
        [qx * cs + qy * sn, -qx * sn + qy * cs]
    };
    let l = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == sel)?;
    let fx = &mut l.effects[ei];
    fx.fit_grid();
    let kind = fx.kind;
    // Liquify's brush (Mesh Warp has no such params)
    // the brush size is in comp pixels; on the layer it is that much divided by the layer's scale
    let (radius, pressure, tool) = if kind == EffectKind::Liquify { (fx.value(2, t) / world.scale.max(1e-6), fx.value(3, t) / 100.0, fx.choice(1, t)) } else { (1.0, 0.0, 0) };
    let grid = fx.grid.as_mut()?;
    let offs = grid.at(t);
    let pos = |i: usize| {
        let r = grid.rest(i, w, h);
        [r[0] + offs[i][0], r[1] + offs[i][1]]
    };
    let col = Color32::from_rgb(0x7C, 0xD8, 0xF0);
    if kind == EffectKind::MeshWarp {
        let (nc, nr) = (grid.cols + 1, grid.rows + 1);
        // the grid lines follow the same curves the picture bends along
        let curve = |gx: f64, gy: f64| {
            let o = grid.curve_at(&offs, gx, gy);
            let rest = [(gx / grid.cols as f64 - 0.5) * w, (gy / grid.rows as f64 - 0.5) * h];
            to_screen([rest[0] + o[0], rest[1] + o[1]])
        };
        const STEPS: usize = 12;
        for r in 0..nr {
            let line: Vec<Pos2> = (0..=grid.cols * STEPS).map(|k| curve(k as f64 / STEPS as f64, r as f64)).collect();
            painter.add(Shape::line(line, Stroke::new(1.0, col.gamma_multiply(0.75))));
        }
        for c in 0..nc {
            let line: Vec<Pos2> = (0..=grid.rows * STEPS).map(|k| curve(c as f64, k as f64 / STEPS as f64)).collect();
            painter.add(Shape::line(line, Stroke::new(1.0, col.gamma_multiply(0.75))));
        }
        let drag_id = ui.make_persistent_id("mesh_drag");
        let mut drag: Option<usize> = ui.data(|d| d.get_temp(drag_id)).flatten();
        let near = pointer.and_then(|p| (0..offs.len()).map(|i| (i, to_screen(pos(i)).distance(p))).filter(|(_, d)| *d < 8.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i));
        for i in 0..offs.len() {
            let c = to_screen(pos(i));
            let hot = Some(i) == near || Some(i) == drag;
            painter.rect(Rect::from_center_size(c, vec2(6.0, 6.0)), 0.0, if hot { col } else { DEEP }, Stroke::new(1.0, col), StrokeKind::Middle);
        }
        if pressed && over {
            drag = near;
        }
        if let (Some(i), Some(p)) = (drag, pointer)
            && down
        {
            let c = to_comp(p);
            let rest = grid.rest(i, w, h);
            grid.edit_at(t)[i] = [c[0] - rest[0], c[1] - rest[1]];
        }
        if !down {
            drag = None;
        }
        ui.data_mut(|d| d.insert_temp(drag_id, drag));
        if near.is_some() || drag.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        return Some(drag.is_some() || (near.is_some() && over));
    }
    // Liquify brush
    let last_id = ui.make_persistent_id("liquify_last");
    let last: Option<[f64; 2]> = ui.data(|d| d.get_temp(last_id)).flatten();
    if let Some(p) = pointer.filter(|_| over) {
        painter.circle_stroke(p, (radius * to_screen([1.0, 0.0]).distance(to_screen([0.0, 0.0])) as f64) as f32, Stroke::new(1.0, col));
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    let mut now = None;
    if let Some(p) = pointer
        && down
        && (over || last.is_some())
    {
        let c = to_comp(p);
        now = Some(c);
        let delta = last.map(|l| [c[0] - l[0], c[1] - l[1]]).unwrap_or([0.0; 2]);
        let rests: Vec<[f64; 2]> = (0..offs.len()).map(|i| grid.rest(i, w, h)).collect();
        let edit = grid.edit_at(t);
        for (o, r) in edit.iter_mut().zip(&rests) {
            let q = [r[0] + o[0], r[1] + o[1]];
            let d = ((q[0] - c[0]).powi(2) + (q[1] - c[1]).powi(2)).sqrt();
            if d >= radius {
                continue;
            }
            let f = (1.0 - d / radius).powi(2) * pressure;
            let nq = match tool {
                0 => [q[0] + delta[0] * f, q[1] + delta[1] * f],
                1 | 2 => {
                    let a = if tool == 1 { 0.08 } else { -0.08 } * f;
                    let (dx, dy) = (q[0] - c[0], q[1] - c[1]);
                    [c[0] + dx * a.cos() - dy * a.sin(), c[1] + dx * a.sin() + dy * a.cos()]
                }
                3 => [q[0] + (c[0] - q[0]) * 0.08 * f, q[1] + (c[1] - q[1]) * 0.08 * f],
                4 => [q[0] - (c[0] - q[0]) * 0.08 * f, q[1] - (c[1] - q[1]) * 0.08 * f],
                _ => [q[0] - o[0] * 0.15 * f, q[1] - o[1] * 0.15 * f],
            };
            *o = [nq[0] - r[0], nq[1] - r[1]];
        }
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| d.insert_temp(last_id, now));
    Some(over || now.is_some())
}

/// Font of a text layer: the fonts on this computer (searchable), a font file, or the app font.
fn font_picker(ui: &mut egui::Ui, layer_id: Uuid, font: &mut Option<std::path::PathBuf>) {
    let shown = match font.as_deref() {
        Some(p) => crate::fonts::display_name(p),
        None => "Bricolage Grotesque (app)".into(),
    };
    let missing = font.as_ref().is_some_and(|p| !p.is_file());
    let label = RichText::new(if missing {
        format!("{shown} (missing)")
    } else {
        shown
    })
    .font(theme::body(12.0))
    .color(if missing {
        theme::AMBER
    } else {
        widgets::hot_color()
    });
    ui.menu_button(label, |ui| {
        let qid = egui::Id::unique(("font_query", layer_id));
        let mut q: String = ui.data(|d| d.get_temp(qid)).unwrap_or_default();
        let r = ui.add(
            egui::TextEdit::singleline(&mut q)
                .hint_text("Search fonts")
                .desired_width(240.0),
        );
        if !r.has_focus() && q.is_empty() {
            r.request_focus();
        }
        ui.data_mut(|d| d.insert_temp(qid, q.clone()));
        ui.horizontal(|ui| {
            if ui.button("App font").clicked() {
                *font = None;
                ui.close();
            }
            if ui
                .button("Font file…")
                .on_hover_text("A .ttf or .otf file, also one that isn't installed")
                .clicked()
            {
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("Font", &["ttf", "otf", "ttc"])
                    .pick_file()
                {
                    *font = Some(p);
                }
                ui.close();
            }
        });
        ui.separator();
        match crate::fonts::list(Some(ui.ctx())) {
            None => {
                ui.label(
                    RichText::new("Reading the fonts on this computer…")
                        .font(theme::body(12.0))
                        .color(MUTED),
                );
            }
            Some(list) => {
                let ql = q.to_lowercase();
                let hits: Vec<&crate::fonts::FontEntry> = list
                    .iter()
                    .filter(|f| ql.is_empty() || f.name.to_lowercase().contains(&ql))
                    .collect();
                egui::ScrollArea::vertical().max_height(320.0).show_rows(
                    ui,
                    24.0,
                    hits.len(),
                    |ui, range| {
                        ui.spacing_mut().item_spacing.y = 0.0; // rows exactly 24 high, as show_rows expects
                        for f in &hits[range] {
                            let on = font.as_deref() == Some(f.path.as_path());
                            if ui
                                .add(
                                    egui::Button::selectable(on, &f.name)
                                        .min_size(vec2(240.0, 24.0)),
                                )
                                .clicked()
                            {
                                *font = Some(f.path.clone());
                                ui.close();
                            }
                        }
                    },
                );
                if hits.is_empty() {
                    ui.label(
                        RichText::new("No font matches")
                            .font(theme::body(12.0))
                            .color(MUTED),
                    );
                }
            }
        }
    });
}

/// Blend mode, Track Matte and the 3D switch (AE's Modes and Switches columns).
fn layer_switches(ui: &mut egui::Ui, layer: &mut Layer, matte_sources: &[(Uuid, String)], aim_targets: &[(Uuid, String)], comp_w: f64) {
    use km_core::project::{BlendMode, Matte, MatteMode, Three};
    let id = layer.id;
    ui.add_space(6.0);
    let lab = |ui: &mut egui::Ui, s: &str| {
        let (r, _) = ui.allocate_exact_size(vec2(76.0, ROW), Sense::hover());
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, s, theme::body(12.0), TEXT2);
    };
    // cameras and lights draw nothing to blend; shapes, models and lights are always 3D
    let node = matches!(layer.kind, LayerKind::Camera | LayerKind::Light { .. });
    let always_3d = matches!(layer.kind, LayerKind::Shape { .. } | LayerKind::Model { .. });
    if !node {
        ui.horizontal(|ui| {
            lab(ui, "Mode");
            let mut mode = layer.blend;
            egui::ComboBox::from_id_salt(("blend", id)).selected_text(RichText::new(mode.label()).font(theme::body(12.0)).color(widgets::hot_color())).width(130.0).show_ui(ui, |ui| {
                for m in BlendMode::ALL {
                    ui.selectable_value(&mut mode, m, m.label());
                }
            });
            layer.blend = mode;
        });
        ui.horizontal(|ui| {
            lab(ui, "Track Matte");
            let shown = layer.matte.map(|m| m.mode.label()).unwrap_or("None");
            let mut pick: Option<Option<MatteMode>> = None;
            egui::ComboBox::from_id_salt(("matte", id)).selected_text(RichText::new(shown).font(theme::body(12.0)).color(widgets::hot_color())).width(130.0).show_ui(ui, |ui| {
                if ui.selectable_label(layer.matte.is_none(), "None").clicked() {
                    pick = Some(None);
                }
                for m in MatteMode::ALL {
                    if ui.selectable_label(layer.matte.is_some_and(|x| x.mode == m), m.label()).clicked() {
                        pick = Some(Some(m));
                    }
                }
            });
            match pick {
                Some(None) => layer.matte = None,
                Some(Some(mode)) => match (layer.matte.as_mut(), matte_sources.first()) {
                    (Some(m), _) => m.mode = mode,
                    (None, Some(src)) => layer.matte = Some(Matte { layer: src.0, mode }),
                    (None, None) => {}
                },
                None => {}
            }
            if let Some(m) = layer.matte.as_mut() {
                let name = matte_sources.iter().find(|s| s.0 == m.layer).map(|s| s.1.clone()).unwrap_or_else(|| "missing layer".into());
                egui::ComboBox::from_id_salt(("matte_src", id)).selected_text(RichText::new(name).font(theme::body(12.0))).width(120.0).show_ui(ui, |ui| {
                    for (sid, sname) in matte_sources {
                        ui.selectable_value(&mut m.layer, *sid, sname);
                    }
                });
            }
        })
        .response
        .on_hover_text("Show this layer only through another layer (it gets hidden). Alpha uses its shape, Luma its brightness");
    }
    // motion path helpers once position has two keys (2D and 3D alike)
    let pp = layer.position_props();
    if km_core::motion::key_times([&pp[0], &pp[1], &pp[2]]).len() >= 2 {
        ui.horizontal(|ui| {
            lab(ui, "Motion path");
            if ui.button("Smooth").on_hover_text("Curve the path through every position key (Alt + drag a key in the viewer to pull a curve by hand)").clicked() {
                layer.transform.spatial = km_core::motion::smooth([&pp[0], &pp[1], &pp[2]]);
            }
            if ui.button("Straight").on_hover_text("Straight lines between the keys again").clicked() {
                layer.transform.spatial.clear();
            }
            ui.checkbox(&mut layer.transform.orient, "Orient").on_hover_text("Auto-Orient: turn to face the way it travels (cameras and lights fly looking ahead)");
        });
    }
    if !node && !always_3d {
        ui.horizontal(|ui| {
            lab(ui, "Adjustment");
            ui.checkbox(&mut layer.adjustment, "").on_hover_text("The layer isn't drawn: its effects change everything under it, inside its shape and masks");
        });
        ui.horizontal(|ui| {
            lab(ui, "3D Layer");
            let mut on = layer.three.is_some();
            if ui.checkbox(&mut on, "").on_hover_text("Position Z, X and Y Rotation, seen through the camera (Layer › New camera)").changed() {
                layer.three = on.then(Three::new);
            }
        });
    } else if layer.kind == LayerKind::Camera && layer.three.as_ref().is_some_and(|t| t.zoom.value_at(0.0) <= 1.0) {
        // older cameras: give them the default lens
        if let Some(t) = layer.three.as_mut() {
            t.zoom = Prop::new(km_core::project::default_zoom(comp_w as u32));
        }
    }
    let flat = matches!(layer.kind, LayerKind::Solid { .. } | LayerKind::Text { .. } | LayerKind::Media { .. } | LayerKind::Comp { .. });
    let kind = layer.kind.clone();
    let Some(th) = layer.three.as_mut() else { return };
    if flat {
        ui.horizontal(|ui| {
            lab(ui, "Thickness");
            hot_value(ui, ("depth3", id), &mut th.depth, 0.5, 0, " px");
            th.depth = th.depth.clamp(0.0, 2000.0);
        })
        .response
        .on_hover_text("Pull the layer out into a solid slab: text becomes 3D letters. Sides are a little darker");
    }
    // an ambient light has no place or aim
    if node && !matches!(kind, LayerKind::Light { light: km_core::project::LightKind::Ambient, .. }) {
        ui.horizontal(|ui| {
            lab(ui, "Look at");
            let shown = th.look_at.and_then(|a| aim_targets.iter().find(|s| s.0 == a)).map(|s| s.1.clone()).unwrap_or_else(|| "Nothing".into());
            egui::ComboBox::from_id_salt(("look_at", id)).selected_text(RichText::new(shown).font(theme::body(12.0)).color(widgets::hot_color())).width(130.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut th.look_at, None, "Nothing");
                for (sid, sname) in aim_targets {
                    ui.selectable_value(&mut th.look_at, Some(*sid), sname);
                }
            });
        })
        .response
        .on_hover_text("Always face this layer wherever either one moves (a Null makes a good target). Z Rotation still rolls it");
    }
    if matches!(kind, LayerKind::Light { light, .. } if light != km_core::project::LightKind::Ambient) {
        ui.horizontal(|ui| {
            lab(ui, "Shadows");
            hot_value(ui, ("shadow3", id), &mut th.shadow, 0.5, 0, "%");
            th.shadow = th.shadow.clamp(0.0, 100.0);
        })
        .response
        .on_hover_text("How dark the shadows this light casts are (0 = none). 3D layers, shapes and models cast and catch them; the first light with shadows is used");
    }
}

/// Move the selected layers into a new comp and put one comp layer in their place (AE Pre-compose).
pub fn precompose(doc: &mut Doc) {
    let ids = doc.selection();
    if ids.is_empty() {
        return;
    }
    let outer = doc.project.comp().clone();
    let n = doc.project.comps.len();
    let mut inner = km_core::project::Comp::new(&format!("{} Comp {n}", ids.len().max(1)), outer.width, outer.height, outer.fps, outer.duration);
    inner.background = outer.background;
    // keep their stack order; links to layers left outside are dropped
    inner.layers = outer.layers.iter().filter(|l| ids.contains(&l.id)).cloned().collect();
    for l in inner.layers.iter_mut() {
        if l.parent.is_some_and(|p| !ids.contains(&p)) {
            l.parent = None;
        }
    }
    let top = outer.layers.iter().position(|l| ids.contains(&l.id)).unwrap_or(0);
    let inner_id = inner.id;
    let name = inner.name.clone();
    doc.project.comps.push(inner);
    let c = doc.project.comp_mut();
    c.layers.retain(|l| !ids.contains(&l.id));
    let new = c.add_layer(LayerKind::Comp { comp: inner_id }, &name);
    // in the place of the topmost moved layer
    if let Some(i) = c.layers.iter().position(|l| l.id == new) {
        let l = c.layers.remove(i);
        c.layers.insert(top.min(c.layers.len()), l);
    }
    doc.select_only(Some(new));
}

/// A camera layer on top (3D layers are seen through it).
fn add_camera(doc: &mut Doc) {
    let id = doc.project.comp_mut().add_layer(LayerKind::Camera, "Camera");
    doc.select_only(Some(id));
}

/// A 3D shape in the middle of the comp (turns 3D mode on).
fn add_shape(doc: &mut Doc, shape: km_core::project::Primitive) {
    let c = doc.project.comp_mut();
    c.enable_3d();
    let s = (c.width.min(c.height) as f64 * 0.35).round();
    let size = if shape == km_core::project::Primitive::Plane { [s, s, 1.0] } else { [s, s, s] };
    let id = c.add_layer(LayerKind::Shape { shape, size, color: [0x1C, 0x4F, 0xFD], material: km_core::project::Material::Lit }, shape.label());
    if let Some(l) = c.layers.iter_mut().find(|l| l.id == id)
        && let Some(th) = l.three.as_mut()
    {
        // turned a little so it reads as 3D straight away
        th.rot_x = Prop::new(-20.0);
        th.rot_y = Prop::new(30.0);
    }
    doc.select_only(Some(id));
}

/// A light above and in front of the comp's middle, aimed at it (turns 3D mode on).
fn add_light(doc: &mut Doc, light: km_core::project::LightKind) {
    let c = doc.project.comp_mut();
    c.enable_3d();
    let (w, h) = (c.width as f64, c.height as f64);
    let n = c.layers.iter().filter(|l| matches!(l.kind, LayerKind::Light { .. })).count() + 1;
    let intensity = if light == km_core::project::LightKind::Ambient { 30.0 } else { 100.0 };
    let id = c.add_layer(LayerKind::Light { light, color: [255, 255, 255], intensity, cone: 90.0, feather: 50.0 }, &format!("{} Light {n}", light.label()));
    if let Some(l) = c.layers.iter_mut().find(|l| l.id == id)
        && let Some(th) = l.three.as_mut()
    {
        l.transform.x = Prop::new(w * 0.3);
        l.transform.y = Prop::new(h * 0.25);
        th.z = Prop::new(-w * 0.6);
        // aimed down and to the right, toward the middle
        th.rot_x = Prop::new(-20.0);
        th.rot_y = Prop::new(25.0);
    }
    doc.select_only(Some(id));
}

/// Times a timeline drag snaps to while Ctrl is held: comp start and end, the work area, comp
/// markers, and every layer's in and out points, markers and keyframes (layers in `skip`, the
/// ones being dragged, leave theirs out), plus the playhead when given.
fn snap_targets(comp: &Comp, playhead: Option<f64>, skip: &[Uuid]) -> Vec<f64> {
    let (ws, we) = comp.work();
    let mut v = vec![0.0, comp.duration, ws, we];
    v.extend(playhead);
    v.extend(comp.markers.iter().map(|m| m.t));
    for l in comp.layers.iter().filter(|l| !skip.contains(&l.id)) {
        v.extend([l.start, l.end]);
        v.extend(l.markers.iter().map(|m| m.t));
        let tr = &l.transform;
        let mut props: Vec<&Prop> = vec![&tr.x, &tr.y, &tr.scale, &tr.rotation, &tr.opacity];
        props.extend(tr.scale_y.iter());
        if let Some(th) = &l.three {
            props.extend([&th.z, &th.rot_x, &th.rot_y, &th.zoom]);
        }
        props.extend(l.effects.iter().flat_map(|e| e.params.iter()));
        v.extend(props.iter().flat_map(|p| p.keys.iter().map(|k| k.t)));
    }
    v
}

/// The smallest move that puts one of `edges` on a target within `tol` seconds.
fn snap_delta(edges: &[f64], targets: &[f64], tol: f64) -> Option<f64> {
    let mut best: Option<f64> = None;
    for c in targets {
        for e in edges {
            let d = c - e;
            if d.abs() < tol && best.is_none_or(|b: f64| d.abs() < b.abs()) {
                best = Some(d);
            }
        }
    }
    best
}

/// Show another comp of the project in the Viewer and Timeline (AE: open a precomp).
pub fn open_comp_in(doc: &mut Doc, id: Uuid) {
    if doc.project.comps.iter().any(|c| c.id == id) {
        doc.project.active_comp = id;
        doc.select_only(None);
        let d = doc.project.comp().duration;
        doc.time = doc.time.min(d);
        doc.view_start = 0.0;
        doc.view_len = None;
    }
}

/// An effect being dragged to a new place in its layer's stack.
#[derive(Clone, Copy)]
struct FxDrag {
    layer: Uuid,
    index: usize,
}

/// The effect picked this frame (Properties, Effect Controls and the timeline all draw headers;
/// the editor copies it into `Doc::fx_selected` after the panels).
fn fx_pick_id() -> egui::Id {
    egui::Id::unique("fx_pick")
}
fn fx_now_id() -> egui::Id {
    egui::Id::unique("fx_selected_now")
}

fn layer_sources_id() -> egui::Id {
    egui::Id::unique("layer_sources")
}
/// A model download the user is being asked about, and what to start once it's there.
fn ai_consent_id() -> egui::Id {
    egui::Id::unique("ai_consent")
}

type Source = (std::path::PathBuf, km_core::project::MediaInfo);

#[derive(Clone)]
enum AiAsk {
    Depth(Source),
    Rife(Source, u32),
}

fn ask_for_model(ui: &egui::Ui, ask: AiAsk) {
    ui.data_mut(|d| d.insert_temp(ai_consent_id(), Some(ask)));
}

/// Progress or the button for a model that isn't downloaded yet. Returns true when it's ready.
fn model_gate(ui: &mut egui::Ui, m: &'static crate::ai::Model, ask: impl FnOnce() -> AiAsk) -> bool {
    use crate::ai::State;
    match crate::ai::model_state(m) {
        Some(State::Ready) => true,
        Some(State::Building(k)) => {
            busy(ui, "Model", k);
            false
        }
        failed => {
            if let Some(State::Failed(e)) = failed {
                ui.label(RichText::new("Download failed").font(theme::body(11.0)).color(theme::RED)).on_hover_text(e);
            }
            if ui.small_button(format!("Get AI model ({} MB)", crate::ai::download_mb(m))).on_hover_text("Runs on your computer; it is downloaded once").clicked() {
                ask_for_model(ui, ask());
            }
            false
        }
    }
}

fn busy(ui: &mut egui::Ui, what: &str, k: f32) {
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
    ui.add(egui::ProgressBar::new(k).desired_width(70.0).desired_height(6.0));
    ui.label(RichText::new(format!("{what} {:.0}%", k * 100.0)).font(theme::mono(11.0)).color(TEXT2));
}

/// Depth Map's state on its header: get the model, analyze the clip, progress, ready.
fn depth_status(ui: &mut egui::Ui, layer_id: Uuid) {
    use crate::ai::{self, State};
    let src: Option<Source> = ui.data(|d| d.get_temp::<std::sync::Arc<std::collections::HashMap<Uuid, Source>>>(layer_sources_id())).and_then(|m| m.get(&layer_id).cloned());
    let note = |ui: &mut egui::Ui, text: &str, col: Color32| ui.label(RichText::new(text).font(theme::body(11.0)).color(col));
    let Some((path, info)) = src else {
        note(ui, "Video layers only", MUTED);
        return;
    };
    if !model_gate(ui, &ai::DEPTH, || AiAsk::Depth((path.clone(), info))) {
        return;
    }
    match ai::depth_state(&path) {
        Some(State::Ready) => {
            note(ui, "Depth ready", MUTED);
        }
        Some(State::Building(k)) => busy(ui, "Analyzing", k),
        other => {
            if let Some(State::Failed(e)) = other {
                note(ui, "Analyze failed", theme::RED).on_hover_text(e);
            }
            if ui.small_button("Analyze depth").on_hover_text("Works out the depth of the whole clip once, in the background (it can take a while)").clicked() {
                ai::ensure_depth(&path, info);
            }
        }
    }
}

/// Asks before downloading an AI model: what, from where, how big, under which license.
fn ai_consent_dialog(ui: &mut egui::Ui) {
    let Some(Some(ask)) = ui.data(|d| d.get_temp::<Option<AiAsk>>(ai_consent_id())) else { return };
    let m: &'static crate::ai::Model = match ask {
        AiAsk::Depth(_) => &crate::ai::DEPTH,
        AiAsk::Rife(..) => &crate::ai::RIFE,
    };
    let ctx = ui.ctx().clone();
    let mut close = false;
    crate::widgets::modal(&ctx, egui::Id::unique("ai_consent_modal"), 100).show(&ctx, |ui| {
        ui.set_width(440.0);
        ui.label(RichText::new(format!("Download the {}?", m.title)).font(theme::medium(18.0)).color(TEXT));
        ui.add_space(8.0);
        ui.label(RichText::new(format!("{} It runs on your computer: your video is not sent anywhere.", m.why)).font(theme::body(13.0)).color(TEXT2));
        ui.add_space(8.0);
        for f in m.files {
            ui.label(RichText::new(format!("{}  ·  {:.1} MB", f.name, f.bytes as f64 / 1e6)).font(theme::mono(11.0)).color(TEXT2));
        }
        ui.label(RichText::new(format!("from {}", m.source)).font(theme::mono(11.0)).color(MUTED));
        ui.add_space(4.0);
        ui.label(RichText::new(m.credit).font(theme::body(11.0)).color(MUTED));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button(format!("Download {} MB", crate::ai::download_mb(m))).clicked() {
                match ask.clone() {
                    AiAsk::Depth((path, info)) => crate::ai::start_model_download(m, move || crate::ai::ensure_depth(&path, info)),
                    AiAsk::Rife((path, info), factor) => crate::ai::start_model_download(m, move || crate::ai::ensure_rife(&path, info, factor)),
                }
                close = true;
            }
            if ui.button("Cancel").clicked() {
                close = true;
            }
        });
    });
    if close {
        ui.data_mut(|d| d.insert_temp::<Option<AiAsk>>(ai_consent_id(), None));
    }
}

fn effect_header(ui: &mut egui::Ui, layer: &mut Layer, e: usize, t: f64) {
    let Some(fx) = layer.effects.get(e) else { return };
    let (id, kind, on) = (fx.id, fx.kind, fx.enabled);
    // the picked effect is highlighted like a selected row; Delete or right-click › Delete removes it
    let picked = ui.data(|d| d.get_temp::<Option<Uuid>>(fx_now_id())).flatten() == Some(id);
    if picked {
        let row = ui.max_rect().with_min_x(ui.clip_rect().min.x);
        ui.painter().rect_filled(row, 0.0, theme::SELECTED);
        ui.painter().vline(row.min.x + 1.0, row.y_range(), Stroke::new(2.0, theme::BRAND_LINE));
    }
    let open_id = egui::Id::unique(("fx_open", id)); // global: the timeline reads the same switch
    let open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(true);
    if twirl(ui, open).clicked() {
        ui.data_mut(|d| d.insert_temp(open_id, !open));
    }
    let sw = icon_button(ui, on, if on { "Effect on (click to turn off)" } else { "Effect off (click to turn on)" }, |p, r, c| {
        p.text(r.center(), Align2::CENTER_CENTER, "fx", theme::mono(11.0), c);
    });
    if sw.clicked() {
        layer.effects[e].enabled = !on;
    }
    let name = ui
        .add(
            egui::Label::new(
                RichText::new(kind.name())
                    .font(theme::medium(12.0))
                    .color(if on { TEXT } else { MUTED }),
            )
            .sense(Sense::click_and_drag()),
        )
        .on_hover_text(kind.about());
    if name.clicked() || name.secondary_clicked() || name.drag_started() {
        ui.data_mut(|d| d.insert_temp(fx_pick_id(), Some(id)));
    }
    // drag the name up or down to reorder the stack (the top effect runs first)
    let layer_id = layer.id;
    if name.hovered() || name.dragged() {
        ui.ctx().set_cursor_icon(if name.dragged() {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Grab
        });
    }
    name.dnd_set_drag_payload(FxDrag {
        layer: layer_id,
        index: e,
    });
    let row = ui.interact(
        ui.min_rect().with_max_x(ui.max_rect().right()),
        ui.scope_id().with(("fx_drop", id)),
        Sense::hover(),
    );
    if let Some(from) = row.dnd_hover_payload::<FxDrag>()
        && from.layer == layer_id
        && from.index != e
    {
        let r = row.rect;
        let y = if from.index > e { r.top() } else { r.bottom() };
        ui.painter()
            .hline(r.x_range(), y, Stroke::new(2.0, theme::BRAND));
    }
    if let Some(from) = row.dnd_release_payload::<FxDrag>()
        && from.layer == layer_id
        && from.index != e
        && from.index < layer.effects.len()
    {
        let moved = layer.effects.remove(from.index);
        layer.effects.insert(e.min(layer.effects.len()), moved);
        return;
    }
    // Text Animator presets: values plus Start keyed 0 → 100 % from the playhead
    if kind == km_core::fx::EffectKind::TextAnimator {
        ui.menu_button(RichText::new("Preset").font(theme::body(11.0)).color(widgets::hot_color()), |ui| {
            for (name, vals, secs) in km_core::fx::TEXT_PRESETS {
                if ui.button(*name).clicked() {
                    let mut fresh = km_core::fx::Effect::new(kind);
                    for &(i, v) in *vals {
                        fresh.params[km_core::fx::slots(kind, i).start] = Prop::new(v);
                    }
                    if *secs > 0.0 {
                        let start = &mut fresh.params[0];
                        start.set_key(t, 0.0);
                        start.set_key(t + secs, 100.0);
                        for k in start.keys.iter_mut() {
                            km_core::anim::Ease::Easy.apply(k);
                        }
                    }
                    layer.effects[e].params = fresh.params;
                    ui.close();
                }
            }
        });
    }
    // Mesh Warp / Liquify: a stopwatch for the whole grid (shape it at another time to animate)
    if let Some(g) = layer.effects.get(e).and_then(|fx| fx.grid.as_ref()) {
        let (keyed, here) = (!g.keys.is_empty(), g.keys.iter().any(|k| (k.t - t).abs() < 1e-4));
        let tip = if keyed { "Grid keyframe at the playhead: add / remove" } else { "Animate the grid: keys it here; reshape it at another time" };
        let sw = icon_button(ui, keyed, tip, |p, r, c| {
            let cc = r.center();
            let pts = vec![cc + vec2(0.0, -4.0), cc + vec2(4.0, 0.0), cc + vec2(0.0, 4.0), cc + vec2(-4.0, 0.0)];
            p.add(if here { Shape::convex_polygon(pts, c, Stroke::NONE) } else { Shape::closed_line(pts, Stroke::new(1.2, c)) });
        });
        if sw.clicked()
            && let Some(g) = layer.effects[e].grid.as_mut()
        {
            g.toggle_key(t);
        }
        if ui.small_button("Reset grid").on_hover_text("Back to flat at the playhead").clicked()
            && let Some(g) = layer.effects[e].grid.as_mut()
        {
            g.edit_at(t).iter_mut().for_each(|o| *o = [0.0; 2]);
        }
    }
    if kind == km_core::fx::EffectKind::DepthMap {
        depth_status(ui, layer.id);
    }
    let mut op = None;
    name.context_menu(|ui| {
        for (label, k) in [("Move up", 0), ("Move down", 1), ("Duplicate", 2), ("Reset", 3), ("Delete", 4)] {
            let b = if k == 4 { egui::Button::new(label).shortcut_text(crate::keys::label(crate::keys::Cmd::Delete)) } else { egui::Button::new(label) };
            if ui.add(b).clicked() {
                op = Some(k);
                ui.close();
            }
        }
    });
    let fxs = &mut layer.effects;
    match op {
        Some(0) if e > 0 => fxs.swap(e, e - 1),
        Some(1) if e + 1 < fxs.len() => fxs.swap(e, e + 1),
        Some(2) => {
            let mut copy = fxs[e].clone();
            copy.id = Uuid::new_v4();
            fxs.insert(e + 1, copy);
        }
        Some(3) => {
            let fresh = km_core::fx::Effect::new(kind);
            fxs[e].params = fresh.params;
        }
        Some(4) => {
            fxs.remove(e);
        }
        _ => {}
    }
}

/// Mask header row, like AE: twirl, color chip, name, mode, Inverted, delete.
fn mask_header(ui: &mut egui::Ui, layer: &mut Layer, m: usize, t: f64) {
    let Some(mask) = layer.masks.get(m) else { return };
    let id = mask.id;
    let open_id = egui::Id::unique(("mask_open", id));
    let open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(true);
    if twirl(ui, open).clicked() {
        ui.data_mut(|d| d.insert_temp(open_id, !open));
    }
    let (chip, _) = ui.allocate_exact_size(vec2(10.0, ROW), Sense::hover());
    ui.painter().rect_filled(Rect::from_center_size(chip.center(), vec2(9.0, 9.0)), 1.0, MASK_COLOR);
    ui.label(RichText::new(&layer.masks[m].name).font(theme::medium(12.0)).color(TEXT));
    let mut mode = layer.masks[m].mode;
    egui::ComboBox::from_id_salt(("mask_mode", id)).selected_text(RichText::new(mode.label()).font(theme::body(11.0)).color(widgets::hot_color())).width(72.0).show_ui(ui, |ui| {
        for md in km_core::path::MaskMode::ALL {
            ui.selectable_value(&mut mode, md, md.label());
        }
    });
    layer.masks[m].mode = mode;
    ui.checkbox(&mut layer.masks[m].inverted, RichText::new("Inverted").font(theme::body(11.0)));
    // Mask Path stopwatch: animate the shape (drag points at another time to morph)
    let keyed = !layer.masks[m].path_keys.is_empty();
    let here = layer.masks[m].path_keys.iter().any(|k| (k.t - t).abs() < 1e-4);
    let tip = if keyed { "Path keyframe at the playhead: add / remove (drag points at another time to key the shape there)" } else { "Animate the path: keys its shape here; change it at another time to morph" };
    let sw = icon_button(ui, keyed, tip, |p, r, c| {
        let cc = r.center();
        let pts = vec![cc + vec2(0.0, -4.0), cc + vec2(4.0, 0.0), cc + vec2(0.0, 4.0), cc + vec2(-4.0, 0.0)];
        p.add(if here { Shape::convex_polygon(pts, c, Stroke::NONE) } else { Shape::closed_line(pts, Stroke::new(1.2, c)) });
    });
    if sw.clicked() {
        layer.masks[m].toggle_path_key(t);
    }
    // morph onto another mask's shape at the playhead: draw the upper and lower eyelid, then
    // "Morph onto Lower lid" on the upper one closes the eye
    let others: Vec<(usize, String)> = layer.masks.iter().enumerate().filter(|(k, _)| *k != m).map(|(k, mk)| (k, mk.name.clone())).collect();
    if !others.is_empty() {
        sw.context_menu(|ui| {
            for (k, name) in &others {
                if ui.button(format!("Morph onto {name} here")).clicked() {
                    let shape = layer.masks[*k].path_at(t);
                    layer.masks[m].key_shape(t, shape);
                    ui.close();
                }
            }
        });
    }
    let del = icon_button(ui, false, "Delete this mask (Ctrl Z to undo)", |p, r, c| {
        let r = r.shrink(1.5);
        p.line_segment([r.left_top(), r.right_bottom()], Stroke::new(1.3, c));
        p.line_segment([r.right_top(), r.left_bottom()], Stroke::new(1.3, c));
    });
    if del.clicked() {
        layer.masks.remove(m);
    }
}

/// Mask outlines in the viewer and their header chip (AE's pale mask yellow).
const MASK_COLOR: Color32 = Color32::from_rgb(0xF2, 0xD7, 0x8A);

/// "Add effect" menu, grouped like AE's Effect menu. Adds to every selected layer.
fn add_effect_menu(ui: &mut egui::Ui, doc: &mut Doc) {
    let ids = doc.selection();
    if let Some(kind) = pick_effect(ui, !ids.is_empty()) {
        for l in doc.project.comp_mut().layers.iter_mut().filter(|l| ids.contains(&l.id)) {
            l.effects.push(km_core::fx::Effect::new(kind));
        }
    }
}

/// The effect list, by category; returns the one clicked.
fn pick_effect(ui: &mut egui::Ui, enabled: bool) -> Option<km_core::fx::EffectKind> {
    // type to filter (focused on open); the list scrolls instead of running off the screen
    let qid = ui.make_persistent_id("pick_fx_q");
    let mut q: String = ui.data(|d| d.get_temp(qid)).unwrap_or_default();
    let search = ui.add(egui::TextEdit::singleline(&mut q).hint_text("Search effects").desired_width(180.0).font(theme::body(12.0)));
    if !search.has_focus() && q.is_empty() {
        search.request_focus();
    }
    ui.data_mut(|d| d.insert_temp(qid, q.clone()));
    let ql = q.trim().to_lowercase();
    let mut cat = "";
    let mut picked = None;
    let max_h = (ui.ctx().content_rect().height() * 0.6).max(200.0);
    egui::ScrollArea::vertical().max_height(max_h).show(ui, |ui| {
        for kind in km_core::fx::EffectKind::ALL {
            if !ql.is_empty() && !kind.name().to_lowercase().contains(&ql) && !kind.category().to_lowercase().contains(&ql) {
                continue;
            }
            if kind.category() != cat {
                cat = kind.category();
                ui.label(RichText::new(cat).font(theme::body(11.0)).color(MUTED));
            }
            if ui.add_enabled(enabled, egui::Button::new(kind.name())).on_hover_text(kind.about()).clicked() {
                picked = Some(kind);
            }
        }
    });
    // Enter takes the first match
    if picked.is_none() && !ql.is_empty() && enabled && search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        picked = km_core::fx::EffectKind::ALL.into_iter().find(|k| k.name().to_lowercase().contains(&ql));
    }
    if picked.is_some() {
        ui.data_mut(|d| d.remove_temp::<String>(qid));
        ui.close();
    }
    picked
}

/// Cut the selected layers at the playhead (AE Split Layer). The new pieces become the selection.
fn split_selection(doc: &mut Doc) {
    let t = doc.time;
    let ids = doc.selection();
    let new: Vec<Uuid> = ids.iter().filter_map(|id| doc.project.comp_mut().split_layer(*id, t)).collect();
    if let Some(first) = new.first() {
        doc.selected = Some(*first);
        doc.also = new[1..].to_vec();
    }
}

// ---------------------------------------------------------------- Project panel

fn project_panel(ui: &mut egui::Ui, doc: &mut Doc, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        if ui.button("Import").clicked() {
            actions.push(Action::ImportDialog);
        }
        if ui.button("New text").clicked() {
            add_text(doc);
        }
        if ui.button("New solid").clicked() {
            add_solid(doc);
        }
    });
    ui.add_space(6.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    let p = ui.painter();
    p.text(rect.left_center() + vec2(24.0, 0.0), Align2::LEFT_CENTER, "Name", theme::body(11.0), MUTED);
    p.text(rect.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, "Type", theme::body(11.0), MUTED);
    p.hline(rect.x_range(), rect.max.y, Stroke::new(1.0, LINE));

    let active = doc.project.active_comp;
    let mut open = None;
    for comp in &doc.project.comps {
        let r = row(ui, IconKind::Comp, &comp.name, "Composition", comp.id == active).on_hover_text(format!("{}×{} · {} fps · {:.1} s · click to open", comp.width, comp.height, comp.fps, comp.duration));
        if r.clicked() {
            open = Some(comp.id);
        }
    }
    if let Some(id) = open {
        open_comp_in(doc, id);
    }
    let mut add_layer = None;
    for m in &doc.project.media {
        let (icon, kind) = match m.kind {
            MediaKind::Image => (IconKind::Image, "Image"),
            MediaKind::Video => (IconKind::Video, "Video"),
            MediaKind::Audio => (IconKind::Audio, "Audio"),
            MediaKind::Model => (IconKind::Image, "3D model"),
            MediaKind::Other => (IconKind::Image, "File"),
        };
        let kind = if m.path.exists() { kind } else { "Missing" };
        let resp = row(ui, icon, &m.name, kind, false).on_hover_text(m.path.display().to_string());
        if resp.double_clicked() {
            add_layer = Some((m.id, m.name.clone()));
        }
        resp.context_menu(|ui| {
            if ui.button("Add to composition").clicked() {
                add_layer = Some((m.id, m.name.clone()));
            }
        });
    }
    if doc.project.media.is_empty() {
        ui.add_space(8.0);
        ui.label(RichText::new("Drop footage here or press Import").font(theme::body(12.0)).color(MUTED));
    }
    if let Some((id, name)) = add_layer {
        let layer = doc.project.comp_mut().add_layer(LayerKind::Media { media: id }, &name);
        doc.select_only(Some(layer));
    }
}

#[derive(Clone, Copy)]
enum IconKind {
    Comp,
    Image,
    Video,
    Audio,
}

fn row(ui: &mut egui::Ui, icon: IconKind, name: &str, info: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 0.0, RAISED);
    } else if resp.hovered() {
        p.rect_filled(rect, 0.0, Color32::from_white_alpha(6));
    }
    let ic = Rect::from_center_size(rect.left_center() + vec2(12.0, 0.0), vec2(12.0, 10.0));
    let st = Stroke::new(1.1, TEXT2);
    match icon {
        IconKind::Comp => {
            p.rect_stroke(ic, 1.0, st, StrokeKind::Inside);
            p.hline(ic.x_range(), ic.min.y + 3.0, st);
        }
        IconKind::Image => {
            p.rect_stroke(ic, 1.0, st, StrokeKind::Inside);
            p.line_segment([ic.left_bottom() + vec2(1.0, -1.0), ic.center() + vec2(0.0, 1.0)], st);
        }
        IconKind::Video => {
            p.rect_stroke(ic.with_max_x(ic.max.x - 3.0), 1.0, st, StrokeKind::Inside);
            p.add(Shape::convex_polygon(vec![ic.right_center() + vec2(-3.0, 0.0), ic.right_top() + vec2(1.0, 1.0), ic.right_bottom() + vec2(1.0, -1.0)], TEXT2, Stroke::NONE));
        }
        IconKind::Audio => {
            p.circle_stroke(ic.left_bottom() + vec2(3.0, -2.0), 2.0, st);
            p.vline(ic.left_bottom().x + 5.0, ic.min.y..=ic.max.y - 2.0, st);
        }
    }
    p.text(rect.left_center() + vec2(24.0, 0.0), Align2::LEFT_CENTER, name, theme::body(12.0), TEXT);
    p.text(rect.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, info, theme::body(11.0), MUTED);
    resp
}

// ---------------------------------------------------------------- Composition viewer

struct Placed {
    id: Uuid,
    center: Pos2,
    size: Vec2,
    angle: f32,
}

fn rotate(v: Vec2, angle: f32) -> Vec2 {
    let (s, c) = angle.sin_cos();
    vec2(v.x * c - v.y * s, v.x * s + v.y * c)
}

fn corners(p: &Placed) -> [Pos2; 4] {
    let h = p.size / 2.0;
    [vec2(-h.x, -h.y), vec2(h.x, -h.y), vec2(h.x, h.y), vec2(-h.x, h.y)].map(|v| p.center + rotate(v, p.angle))
}

fn with_alpha(c: [u8; 3], opacity: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], (opacity.clamp(0.0, 1.0) * 255.0) as u8)
}

fn hit_test(placed: &[Placed], pos: Pos2) -> Option<Uuid> {
    placed
        .iter()
        .rev()
        .find(|p| {
            let local = rotate(pos - p.center, -p.angle);
            local.x.abs() <= p.size.x / 2.0 && local.y.abs() <= p.size.y / 2.0
        })
        .map(|p| p.id)
}

// ---------------------------------------------------------------- Pen, masks, track points (viewer)

/// A path being drawn with the Pen, in comp pixels.
#[derive(Clone)]
struct PenDraft {
    /// the layer that gets the mask; None makes a new shape layer
    layer: Option<Uuid>,
    points: Vec<km_core::path::Vertex>,
    dragging: bool,
}

/// What the mouse is dragging in the viewer: a mask point (vertex, in or out handle) or a track point.
#[derive(Clone, Copy)]
enum PointDrag {
    Mask { mask: usize, vertex: usize, part: u8 },
    Track { track: Uuid },
}

/// Pen drawing, mask point editing and track points, drawn over the viewer. Returns true while
/// they use the mouse, so the viewer doesn't also select or move layers.
#[allow(clippy::too_many_arguments)]
fn overlay_tools(ui: &mut egui::Ui, doc: &mut Doc, comp: &Comp, resp: &egui::Response, frame: Rect, s: f32, avail: Rect, layer_size: Option<Vec2>) -> bool {
    use km_core::path::{Mask, Path, Vertex};
    let t = comp.snap(doc.time);
    let painter = ui.painter_at(avail);
    let to_screen = |p: [f64; 2]| frame.min + vec2(p[0] as f32, p[1] as f32) * s;
    let to_comp = |p: Pos2| {
        let v = (p - frame.min) / s;
        [v.x as f64, v.y as f64]
    };
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let (pressed, down, released) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.primary_released()));
    let over = pointer.is_some_and(|p| avail.contains(p)) && resp.hovered();
    let pen_id = ui.make_persistent_id("pen_draft");
    let drag_id = ui.make_persistent_id("point_drag");

    // ---- Pen
    if doc.pen {
        let mut draft: Option<PenDraft> = ui.data(|d| d.get_temp(pen_id)).flatten();
        let mut finish: Option<bool> = None; // Some(closed)
        if let Some(p) = pointer {
            let c = to_comp(p);
            if pressed && over {
                match &mut draft {
                    None => {
                        let target = doc.selected.filter(|id| comp.layers.iter().any(|l| l.id == *id && !matches!(l.kind, LayerKind::Null | LayerKind::Group) && !l.audio_only));
                        draft = Some(PenDraft { layer: target, points: vec![Vertex { p: c, ..Default::default() }], dragging: true });
                    }
                    Some(d) => {
                        let first = to_screen(d.points[0].p);
                        if d.points.len() >= 2 && first.distance(p) < 8.0 {
                            finish = Some(true);
                        } else {
                            d.points.push(Vertex { p: c, ..Default::default() });
                            d.dragging = true;
                        }
                    }
                }
            }
            if let Some(d) = &mut draft
                && d.dragging
                && down
                && let Some(last) = d.points.last_mut()
            {
                // dragging out a point pulls symmetric bezier handles, like AE's pen
                let o = [c[0] - last.p[0], c[1] - last.p[1]];
                if (o[0] * o[0] + o[1] * o[1]).sqrt() * s as f64 > 3.0 {
                    last.o = o;
                    last.i = [-o[0], -o[1]];
                }
            }
        }
        if released && let Some(d) = &mut draft {
            d.dragging = false;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) && draft.as_ref().is_some_and(|d| d.points.len() >= 2) {
            finish = Some(false);
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            draft = None;
        }
        if let Some(closed) = finish
            && let Some(d) = draft.take()
        {
            let path_comp = Path { points: d.points, closed };
            match d.layer.and_then(|id| km_core::rig::world(comp, id, t).map(|w| (id, w))) {
                Some((id, w)) => {
                    // into the layer's own pixels (from its center), handles as vectors
                    let local = |p: [f64; 2]| {
                        let (x, y) = w.to_local(p[0], p[1]);
                        [x, y]
                    };
                    let path = Path {
                        points: path_comp
                            .points
                            .iter()
                            .map(|v| {
                                let p = local(v.p);
                                let tip = |h: [f64; 2]| {
                                    let q = local([v.p[0] + h[0], v.p[1] + h[1]]);
                                    [q[0] - p[0], q[1] - p[1]]
                                };
                                Vertex { p, i: tip(v.i), o: tip(v.o) }
                            })
                            .collect(),
                        closed,
                    };
                    if let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == id) {
                        let n = l.masks.len() + 1;
                        l.masks.push(Mask::new(format!("Mask {n}"), path));
                    }
                }
                None => {
                    // no layer picked: a shape layer, the size of the comp, cut by the path
                    let (cw, ch) = (comp.width, comp.height);
                    let n = comp.layers.iter().filter(|l| l.name.starts_with("Shape")).count() + 1;
                    let c = doc.project.comp_mut();
                    let id = c.add_layer(LayerKind::Solid { color: [0x1C, 0x4F, 0xFD], width: cw, height: ch }, &format!("Shape {n}"));
                    let half = [cw as f64 / 2.0, ch as f64 / 2.0];
                    let path = Path { points: path_comp.points.iter().map(|v| Vertex { p: [v.p[0] - half[0], v.p[1] - half[1]], ..*v }).collect(), closed };
                    if let Some(l) = c.layers.iter_mut().find(|l| l.id == id) {
                        l.masks.push(Mask::new("Path 1".into(), path));
                    }
                    doc.select_only(Some(id));
                }
            }
        }
        // the draft, with the next segment following the mouse
        if let Some(d) = &draft {
            let mut poly = Path { points: d.points.clone(), closed: false }.flatten();
            if let (Some(p), false) = (pointer, d.dragging) {
                poly.push(to_comp(p));
            }
            painter.add(Shape::line(poly.into_iter().map(to_screen).collect(), Stroke::new(1.5, MASK_COLOR)));
            for (k, v) in d.points.iter().enumerate() {
                let c = to_screen(v.p);
                for h in [v.i, v.o] {
                    if h != [0.0; 2] {
                        let hp = to_screen([v.p[0] + h[0], v.p[1] + h[1]]);
                        painter.line_segment([c, hp], Stroke::new(1.0, MASK_COLOR.gamma_multiply(0.7)));
                        painter.circle_filled(hp, 2.5, MASK_COLOR);
                    }
                }
                let r = Rect::from_center_size(c, vec2(6.0, 6.0));
                painter.rect(r, 0.0, if k == 0 { MASK_COLOR } else { DEEP }, Stroke::new(1.0, MASK_COLOR), StrokeKind::Middle);
            }
        }
        if over {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        let busy = draft.is_some() || over;
        ui.data_mut(|dd| dd.insert_temp(pen_id, draft));
        return busy;
    }

    // ---- Mesh Warp points / Liquify brush of the selected layer
    if let Some(busy) = warp_tools(ui, doc, comp, &painter, &to_screen, &to_comp, pointer, pressed, down, over, t, layer_size) {
        return busy;
    }

    // ---- mask points and track points of the selected layer
    let Some(sel) = doc.selected else { return false };
    let Some(layer) = comp.layers.iter().find(|l| l.id == sel) else { return false };
    let Some(w) = km_core::rig::world(comp, sel, t) else { return false };
    let lw = |p: [f64; 2]| {
        let (x, y) = w.to_world(p[0], p[1]);
        to_screen([x, y])
    };
    let mut hits: Vec<(Pos2, PointDrag)> = Vec::new();
    for (mi, m) in layer.masks.iter().enumerate() {
        let shape = m.path_at(t);
        let poly: Vec<Pos2> = shape.flatten().into_iter().map(lw).collect();
        painter.add(Shape::line(poly, Stroke::new(1.0, MASK_COLOR)));
        for (vi, v) in shape.points.iter().enumerate() {
            let c = lw(v.p);
            for (part, h) in [(1u8, v.i), (2u8, v.o)] {
                if h != [0.0; 2] {
                    let hp = lw([v.p[0] + h[0], v.p[1] + h[1]]);
                    painter.line_segment([c, hp], Stroke::new(1.0, MASK_COLOR.gamma_multiply(0.6)));
                    painter.circle_filled(hp, 2.5, MASK_COLOR);
                    hits.push((hp, PointDrag::Mask { mask: mi, vertex: vi, part }));
                }
            }
            painter.rect(Rect::from_center_size(c, vec2(5.0, 5.0)), 0.0, DEEP, Stroke::new(1.0, MASK_COLOR), StrokeKind::Middle);
            hits.push((c, PointDrag::Mask { mask: mi, vertex: vi, part: 0 }));
        }
    }
    let track_col = Color32::from_rgb(0xF5, 0xC5, 0x42);
    for tr in &layer.tracks {
        let (x, y) = (tr.x.value_at(t), tr.y.value_at(t));
        let boxed = |r: f64| [[-r, -r], [r, -r], [r, r], [-r, r]].map(|d| lw([x + d[0], y + d[1]])).to_vec();
        painter.add(Shape::closed_line(boxed(tr.search), Stroke::new(1.0, track_col.gamma_multiply(0.5))));
        painter.add(Shape::closed_line(boxed(tr.feature), Stroke::new(1.0, track_col)));
        let c = lw([x, y]);
        painter.line_segment([c - vec2(4.0, 0.0), c + vec2(4.0, 0.0)], Stroke::new(1.0, track_col));
        painter.line_segment([c - vec2(0.0, 4.0), c + vec2(0.0, 4.0)], Stroke::new(1.0, track_col));
        painter.text(c + vec2(0.0, -(tr.search as f32) * s * w.scale as f32 - 4.0), Align2::CENTER_BOTTOM, &tr.name, theme::body(10.0), track_col);
        hits.push((c, PointDrag::Track { track: tr.id }));
    }
    let mut drag: Option<PointDrag> = ui.data(|d| d.get_temp(drag_id)).flatten();
    if pressed
        && over
        && let Some(p) = pointer
        && let Some((_, h)) = hits.iter().filter(|(c, _)| c.distance(p) < 7.0).min_by(|a, b| a.0.distance(p).total_cmp(&b.0.distance(p)))
    {
        drag = Some(*h);
    }
    if let (Some(dr), Some(p)) = (drag, pointer)
        && down
    {
        let (x, y) = to_comp(p).into();
        let (lx, ly) = w.to_local(x, y);
        let alt = ui.input(|i| i.modifiers.alt);
        if let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == sel) {
            match dr {
                PointDrag::Mask { mask, vertex, part } => {
                    // an animated path gets a key here (AE: editing a keyed shape keys it)
                    if let Some(v) = l.masks.get_mut(mask).and_then(|m| m.path_mut_at(t).points.get_mut(vertex)) {
                        match part {
                            0 => v.p = [lx, ly],
                            1 => {
                                v.i = [lx - v.p[0], ly - v.p[1]];
                                if !alt {
                                    v.o = [-v.i[0], -v.i[1]]; // smooth point; Alt breaks the handles apart
                                }
                            }
                            _ => {
                                v.o = [lx - v.p[0], ly - v.p[1]];
                                if !alt {
                                    v.i = [-v.o[0], -v.o[1]];
                                }
                            }
                        }
                    }
                }
                PointDrag::Track { track } => {
                    if let Some(tr) = l.tracks.iter_mut().find(|tr| tr.id == track) {
                        tr.x.set_at(t, lx);
                        tr.y.set_at(t, ly);
                    }
                }
            }
        }
    }
    if released {
        drag = None;
    }
    let busy = drag.is_some();
    ui.data_mut(|d| d.insert_temp(drag_id, drag));
    busy
}

/// Effects dragged from the Effect Library drop onto the layer under the mouse (or the selection).
fn effect_drop(ui: &mut egui::Ui, doc: &mut Doc, resp: &egui::Response, placed: &[Placed]) {
    let pointer = ui.input(|i| i.pointer.hover_pos());
    if resp.dnd_hover_payload::<km_core::fx::FxItem>().is_some()
        && let Some(p) = pointer
    {
        if let Some(pl) = hit_test(placed, p).and_then(|id| placed.iter().find(|pl| pl.id == id)) {
            ui.painter().add(Shape::closed_line(corners(pl).to_vec(), Stroke::new(2.0, BRAND_LINE)));
        }
    }
    if let Some(kind) = resp.dnd_release_payload::<km_core::fx::FxItem>() {
        let targets = match pointer.and_then(|p| hit_test(placed, p)) {
            Some(id) => vec![id],
            None => doc.selection(),
        };
        for l in doc.project.comp_mut().layers.iter_mut().filter(|l| targets.contains(&l.id)) {
            l.effects.push(kind.effect());
        }
        if let Some(first) = targets.first() {
            doc.select_only(Some(*first));
        }
    }
}

fn group_selection(doc: &mut Doc) {
    let sel = doc.selection();
    if sel.is_empty() {
        return;
    }
    let t = doc.project.comp().snap(doc.time);
    let n = doc.project.comp().layers.iter().filter(|l| matches!(l.kind, LayerKind::Group)).count() + 1;
    if let Some(g) = km_core::rig::group(doc.project.comp_mut(), &sel, t, &format!("Group {n}")) {
        doc.select_only(Some(g));
    }
}

/// Time Remap on (or off) for these layers; on opens the graph editor on it.
fn toggle_remap(doc: &mut Doc, ids: &[Uuid], on: bool) {
    for l in doc.project.comp_mut().layers.iter_mut().filter(|l| ids.contains(&l.id) && l.time_remap.is_some() == on) {
        l.toggle_time_remap();
    }
    if !on {
        doc.graph_prop = TRANSFORM_GROUPS;
        doc.show_graph = true;
    }
}

/// M: marker at the playhead on the selected layers, or on the comp when none is selected. Again removes it.
/// Move the work area's start or end to the playhead (AE: B / N).
fn set_work_at(doc: &mut Doc, start: bool) {
    let t = doc.time;
    let c = doc.project.comp_mut();
    let (ws, we) = c.work();
    if start {
        c.set_work(t, we.max(t + 1.0 / c.fps));
    } else {
        c.set_work(ws.min(t - 1.0 / c.fps), t);
    }
}

fn add_marker(doc: &mut Doc) {
    let (t, sel) = (doc.time, doc.selection());
    let comp = doc.project.comp_mut();
    let fps = comp.fps;
    if sel.is_empty() {
        km_core::rig::toggle_marker(&mut comp.markers, t, fps);
    } else {
        for l in comp.layers.iter_mut().filter(|l| sel.contains(&l.id)) {
            km_core::rig::toggle_marker(&mut l.markers, t, fps);
        }
    }
}

fn add_null(doc: &mut Doc) {
    let comp = doc.project.comp_mut();
    let n = comp.layers.iter().filter(|l| matches!(l.kind, LayerKind::Null)).count() + 1;
    let id = comp.add_layer(LayerKind::Null, &format!("Null {n}"));
    doc.select_only(Some(id));
}

/// Next (or previous) marker or keyframe from the playhead, for J / K like AE.
fn next_stop(doc: &Doc, forward: bool) -> Option<f64> {
    let comp = doc.project.comp();
    let mut stops: Vec<f64> = comp.markers.iter().map(|m| m.t).collect();
    for l in &comp.layers {
        stops.extend(l.markers.iter().map(|m| m.t));
        let tr = &l.transform;
        for p in [&tr.x, &tr.y, &tr.scale, &tr.rotation, &tr.opacity] {
            stops.extend(p.keys.iter().map(|k| k.t));
        }
    }
    let eps = 0.5 / comp.fps;
    if forward {
        stops.into_iter().filter(|s| *s > doc.time + eps).min_by(f64::total_cmp)
    } else {
        stops.into_iter().filter(|s| *s < doc.time - eps).max_by(f64::total_cmp)
    }
}

fn duplicate_selection(doc: &mut Doc) {
    let ids = doc.selection();
    let copies: Vec<Uuid> = ids.iter().filter_map(|id| doc.project.comp_mut().duplicate_layer(*id)).collect();
    doc.selected = copies.first().copied();
    doc.also = copies.into_iter().skip(1).collect();
}

fn delete_selection(doc: &mut Doc) {
    let ids = doc.selection();
    doc.project.comp_mut().layers.retain(|l| !ids.contains(&l.id));
    doc.select_only(None);
}

/// Right-click menu for the selected layers (viewer and timeline share it).
/// The layer whose name is being edited in the timeline, and the text so far.
fn rename_id() -> egui::Id {
    egui::Id::unique("layer_rename")
}

fn layer_menu(ui: &mut egui::Ui, doc: &mut Doc) {
    let ids = doc.selection();
    if ids.is_empty() {
        ui.label(RichText::new("No layer here").color(MUTED));
        return;
    }
    if ids.len() > 1 {
        ui.label(RichText::new(format!("{} layers", ids.len())).font(theme::body(11.0)).color(MUTED));
    }
    let (cw, ch) = {
        let c = doc.project.comp();
        (c.width as f64, c.height as f64)
    };
    if ids.len() == 1 && ui.add(egui::Button::new("Rename").shortcut_text("Enter")).clicked() {
        let name = doc.project.comp().layers.iter().find(|l| l.id == ids[0]).map(|l| l.name.clone()).unwrap_or_default();
        ui.data_mut(|d| d.insert_temp(rename_id(), Some((ids[0], name))));
        ui.close();
    }
    if ui.add(egui::Button::new("Duplicate").shortcut_text(crate::keys::label(crate::keys::Cmd::Duplicate))).clicked() {
        duplicate_selection(doc);
        ui.close();
    }
    if ui.add(egui::Button::new("Split at playhead").shortcut_text(crate::keys::label(crate::keys::Cmd::Split))).on_hover_text("Cuts the layer in two where the playhead is").clicked() {
        split_selection(doc);
        ui.close();
    }
    ui.menu_button("Add effect", |ui| add_effect_menu(ui, doc));
    // video layer with sound: split the sound onto its own layer (the video layer goes quiet)
    let splittable: Vec<Uuid> = ids
        .iter()
        .copied()
        .filter(|id| {
            let c = doc.project.comp();
            c.layers.iter().any(|l| l.id == *id && !l.audio_only && matches!(l.kind, LayerKind::Media { media } if doc.project.media.iter().any(|m| m.id == media && m.kind == MediaKind::Video && m.info.is_some_and(|i| i.has_audio))))
        })
        .collect();
    if !splittable.is_empty() && ui.button("Separate audio").on_hover_text("Puts the sound on its own layer so you can move, cut or mute it apart from the picture").clicked() {
        let comp = doc.project.comp_mut();
        for id in splittable {
            let Some(i) = comp.layers.iter().position(|l| l.id == id) else { continue };
            let mut sound = comp.layers[i].clone();
            sound.id = Uuid::new_v4();
            sound.name = format!("{} audio", sound.name);
            sound.audio_only = true;
            sound.audio_on = true;
            sound.parent = None;
            comp.layers[i].audio_on = false;
            comp.layers.insert(i + 1, sound);
        }
        ui.close();
    }
    // sound analysis (run by the app, which holds the decoded sound)
    let with_sound: Vec<Uuid> = ids
        .iter()
        .copied()
        .filter(|id| doc.project.comp().layers.iter().any(|l| l.id == *id && matches!(l.kind, LayerKind::Media { media } if doc.project.comp().media_has_audio(&doc.project.media, media))))
        .collect();
    if !with_sound.is_empty() {
        if ui.button("Convert audio to keyframes").on_hover_text("New layer with the loudness keyed every frame (Left, Right, Both Channels), to drive animation like AE").clicked() {
            doc.audio_request = Some((crate::app::AudioTool::Amplitude, with_sound.clone()));
            ui.close();
        }
        ui.menu_button("Mark beats", |ui| {
            for (label, tip, sens) in [("Strong beats", "Only the hardest hits (kick, drop)", 0.15), ("Normal", "Most beats", 0.5), ("Every hit", "Also softer hits (hats, notes)", 0.85)] {
                if ui.button(label).on_hover_text(tip).clicked() {
                    doc.audio_request = Some((crate::app::AudioTool::Beats(sens), with_sound.clone()));
                    ui.close();
                }
            }
        });
    }
    let media_ids: Vec<Uuid> = ids.iter().copied().filter(|id| doc.project.comp().layers.iter().any(|l| l.id == *id && matches!(l.kind, LayerKind::Media { .. }))).collect();
    if !media_ids.is_empty() {
        let on = doc.project.comp().layers.iter().any(|l| media_ids.contains(&l.id) && l.time_remap.is_some());
        let label = if on { "Remove time remap" } else { "Time remap" };
        if ui.add(egui::Button::new(label).shortcut_text(crate::keys::label(crate::keys::Cmd::TimeRemap))).on_hover_text("Bend time with a curve: slow motion, speed ramps, freeze, reverse. Picture and sound follow").clicked() {
            toggle_remap(doc, &media_ids, on);
            ui.close();
        }
    }
    if doc.project.comp().layers.iter().any(|l| ids.contains(&l.id) && !l.markers.is_empty()) && ui.button("Clear markers").clicked() {
        for l in doc.project.comp_mut().layers.iter_mut().filter(|l| ids.contains(&l.id)) {
            l.markers.clear();
        }
        ui.close();
    }
    let comp = doc.project.comp_mut();
    if ui.button("Bring forward").clicked() {
        for id in &ids {
            comp.move_layer(*id, true);
        }
        ui.close();
    }
    if ui.button("Send backward").clicked() {
        for id in ids.iter().rev() {
            comp.move_layer(*id, false);
        }
        ui.close();
    }
    if ui.button("Reset transform").clicked() {
        for l in comp.layers.iter_mut().filter(|l| ids.contains(&l.id)) {
            l.transform = Transform { x: Prop::new(cw / 2.0), y: Prop::new(ch / 2.0), scale: Prop::new(100.0), rotation: Prop::new(0.0), opacity: Prop::new(100.0), scale_y: None, spatial: Vec::new(), orient: false };
        }
        ui.close();
    }
    ui.separator();
    if ui.add(egui::Button::new("Delete").shortcut_text(crate::keys::label(crate::keys::Cmd::Delete))).clicked() {
        delete_selection(doc);
        ui.close();
    }
}

/// The Viewer: the comp through its camera, and in 3D mode the free Custom view beside it.
fn viewer(ui: &mut egui::Ui, doc: &mut Doc, mut gpu: Option<(&mut crate::render::Renderer, &eframe::egui_wgpu::RenderState)>, idle_cache: bool) {
    let full = ui.available_rect_before_wrap();
    if !doc.project.comp().three_d {
        camera_view(ui, doc, gpu, full, idle_cache);
        return;
    }
    let (mid, mid_y) = (full.center().x, full.center().y);
    let line = Stroke::new(2.0, DEEP);
    match doc.views {
        1 => camera_view(ui, doc, gpu, full, idle_cache),
        4 => {
            // Camera · Custom over Top · Front
            let top = full.with_max_y(mid_y - 1.0);
            let bottom = full.with_min_y(mid_y + 1.0);
            camera_view(ui, doc, gpu.as_mut().map(|(r, rs)| (&mut **r, *rs)), top.with_max_x(mid - 1.0), idle_cache);
            crate::view3d::custom_view(ui, doc, gpu.as_mut().map(|(r, rs)| (&mut **r, *rs)), top.with_min_x(mid + 1.0), 0);
            crate::view3d::custom_view(ui, doc, gpu.as_mut().map(|(r, rs)| (&mut **r, *rs)), bottom.with_max_x(mid - 1.0), 1);
            crate::view3d::custom_view(ui, doc, gpu.as_mut().map(|(r, rs)| (&mut **r, *rs)), bottom.with_min_x(mid + 1.0), 2);
            ui.painter().vline(mid, full.y_range(), line);
            ui.painter().hline(full.x_range(), mid_y, line);
        }
        _ => {
            camera_view(ui, doc, gpu.as_mut().map(|(r, rs)| (&mut **r, *rs)), full.with_max_x(mid - 1.0), idle_cache);
            crate::view3d::custom_view(ui, doc, gpu.as_mut().map(|(r, rs)| (&mut **r, *rs)), full.with_min_x(mid + 1.0), 0);
            ui.painter().vline(mid, full.y_range(), line);
        }
    }
}

fn camera_view(ui: &mut egui::Ui, doc: &mut Doc, mut gpu: Option<(&mut crate::render::Renderer, &eframe::egui_wgpu::RenderState)>, full: Rect, idle_cache: bool) {
    let bar = Rect::from_min_max(pos2(full.min.x, full.max.y - 28.0), full.max);
    let avail = full.with_max_y(bar.min.y);
    ui.allocate_rect(full, Sense::hover());
    let resp = ui.interact(avail, ui.make_persistent_id("canvas"), Sense::click_and_drag());
    let painter = ui.painter_at(full);
    painter.rect_filled(avail, 0.0, PANEL);

    let comp = doc.project.comp().clone();
    let fit = ((avail.width() - 48.0) / comp.width as f32).min((avail.height() - 48.0) / comp.height as f32).max(0.01);

    // mouse: wheel zooms toward the cursor, middle button drags the view (AE / most editors)
    if let Some(pos) = ui.input(|i| i.pointer.hover_pos()).filter(|p| avail.contains(*p)) {
        let (wheel, pinch, middle, delta) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta(), i.pointer.middle_down(), i.pointer.delta()));
        let factor = (wheel * 0.0015).exp() * pinch;
        if (factor - 1.0).abs() > 1e-4 {
            let s0 = doc.view_zoom.unwrap_or(fit);
            let s1 = (s0 * factor).clamp(0.02, 8.0);
            let rel = pos - (avail.center() + doc.view_pan);
            doc.view_pan += rel - rel * (s1 / s0);
            doc.view_zoom = Some(s1);
        }
        if middle {
            doc.view_pan += delta;
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
    }
    let s = doc.view_zoom.unwrap_or(fit);
    let frame = Rect::from_center_size(avail.center() + doc.view_pan, vec2(comp.width as f32, comp.height as f32) * s);

    // Auto preview: drop a level when playback can't keep the comp frame rate, climb back when there is room
    if doc.playing {
        let dt = ui.input(|i| i.unstable_dt);
        let budget = 1.0 / comp.fps as f32;
        if dt > budget * 1.25 {
            doc.slow_frames += 1;
            doc.fast_frames = 0;
        } else if dt < budget * 0.6 {
            doc.fast_frames += 1;
            doc.slow_frames = doc.slow_frames.saturating_sub(1);
        }
        if doc.slow_frames > 6 && doc.auto_level < 3 {
            doc.auto_level += 1;
            doc.slow_frames = 0;
        } else if doc.fast_frames > 90 && doc.auto_level > 0 {
            doc.auto_level -= 1;
            doc.fast_frames = 0;
        }
    } else {
        doc.auto_level = 0;
    }
    // never render more pixels than the screen shows
    let ppp = ui.ctx().pixels_per_point();
    let res = doc.preview_res.factor(doc.auto_level).min(s * ppp).clamp(0.05, 1.0);
    let mut render_info = String::from("No GPU");
    if let Some((r, rs)) = gpu.as_mut() {
        let on_screen: Vec<std::path::PathBuf> = comp
            .layers
            .iter()
            .filter_map(|l| match l.kind {
                LayerKind::Media { media } => doc.project.media.iter().find(|m| m.id == media).map(|m| m.path.clone()),
                _ => None,
            })
            .collect();
        r.trim_videos(&on_screen);
        // a fixed lower preview decodes the video smaller too (less to copy every frame)
        r.decode_scale = if doc.preview_res == crate::render::PreviewRes::Auto { 1.0 } else { doc.preview_res.factor(0) };
        let interactive = !doc.playing && ui.input(|i| i.pointer.any_down());
        // idle: render the next uncached frame of the work area into the cache (AE: Cache Frames
        // When Idle), then the playhead's frame below comes straight from the cache
        let now = ui.input(|i| i.time);
        let idle_id = egui::Id::unique("idle_since");
        let busy = doc.playing || interactive || ui.input(|i| !i.events.is_empty() || i.pointer.is_moving());
        if busy {
            ui.data_mut(|d| d.insert_temp(idle_id, now));
        }
        let idle_for = now - ui.data(|d| d.get_temp::<f64>(idle_id)).unwrap_or(now);
        if idle_cache && !busy && idle_for <= 1.0 {
            // nothing else wakes the window up when nothing happens
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(1100));
        }
        if idle_cache && !busy && idle_for > 1.0 && r.loading() == 0 && r.can_cache() {
            let (ram, disk) = r.cached_frames();
            let have = |f: i64| ram.binary_search(&f).is_ok() || disk.binary_search(&f).is_ok();
            let cur = (doc.time * comp.fps).round() as i64;
            let tried_id = egui::Id::unique("idle_tried");
            let tried: Vec<i64> = ui.data(|d| d.get_temp(tried_id)).unwrap_or_default();
            let (ws, we) = ((comp.work_start * comp.fps).round() as i64, (comp.work_end.unwrap_or(comp.duration) * comp.fps).round() as i64);
            // on from the playhead to the end of the work area, then from its start
            // only once the playhead's own frame is cached (else the two would fight over the video decoder)
            if have(cur)
                && let Some(f) = (cur.max(ws)..we).chain(ws..cur.min(we)).find(|f| !have(*f) && !tried.contains(f))
            {
                r.render(rs, &comp, &doc.project.comps, &doc.project.media, f as f64 / comp.fps, res, false);
                let mut tried = tried;
                tried.push(f);
                if tried.len() > 8 {
                    tried.remove(0);
                }
                ui.data_mut(|d| d.insert_temp(tried_id, tried));
                ui.ctx().request_repaint();
            }
        }
        let (tex, size) = r.render(rs, &comp, &doc.project.comps, &doc.project.media, doc.time, res, interactive);
        if doc.playing || r.loading() > 0 {
            ui.ctx().request_repaint();
        }
        painter.image(tex, frame, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        let loading = r.loading();
        render_info = format!("{} × {}  ·  {}  ·  {} decode threads{}", size[0], size[1], r.adapter, r.threads, if loading > 0 { format!("  ·  loading {loading}") } else { String::new() });
        if loading > 0 {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        }
    } else {
        painter.rect_filled(frame, 0.0, with_alpha(comp.background, 1.0));
    }

    // layer boxes for selection and hit testing, in screen space
    let t = doc.time;
    let mut placed = Vec::new();
    for layer in comp.layers.iter().rev() {
        // 3D layers and cameras are picked and moved with the 3D tools instead
        if t < layer.start || t >= layer.end || matches!(layer.kind, LayerKind::Group | LayerKind::Camera) || km_core::three::is_3d(layer) {
            continue;
        }
        let Some(w) = km_core::rig::world(&comp, layer.id, t) else { continue };
        if !w.visible {
            continue;
        }
        let size = crate::render::layer_box(layer, gpu.as_ref().map(|(r, _)| &**r), &doc.project.media);
        let p = Placed { id: layer.id, center: frame.min + vec2(w.x as f32, w.y as f32) * s, size: size * vec2(1.0, layer.transform.stretch(t) as f32) * w.scale as f32 * s, angle: w.rot as f32 };
        if matches!(layer.kind, LayerKind::Null) {
            // nulls don't render; show them as an outlined square with a cross, like AE
            let c = corners(&p);
            let st = Stroke::new(1.0, Color32::from_rgb(0xD9, 0x5B, 0x5B));
            painter.add(Shape::closed_line(c.to_vec(), st));
            painter.line_segment([c[0], c[2]], st);
            painter.line_segment([c[1], c[3]], st);
        }
        placed.push(p);
    }

    // click selects (Ctrl adds, Shift extends), dragging a layer moves every selected layer,
    // dragging empty space draws a selection box
    let mods = ui.input(|i| i.modifiers);
    let drag_id = ui.make_persistent_id("drag_layer");
    let marquee_id = ui.make_persistent_id("marquee");
    // pen, mask points and track points take the mouse before selecting and moving layers;
    // in 3D the gizmo goes first
    let view = crate::view3d::View { cam: km_core::three::Camera::of(&comp, comp.snap(t)), frame, s };
    if comp.three_d
        && let Some(id) = doc.selected
    {
        crate::view3d::outline(&painter, &comp, &view, id, comp.snap(t), gpu.as_ref().map(|(r, _)| &**r), &doc.project.media);
    }
    // the selected layer's motion path: 3D layers through the camera, 2D ones flat
    let path_busy = (comp.three_d && crate::motionpath::edit(ui, doc, &comp, &view, &resp, "camera", true))
        || crate::motionpath::edit(ui, doc, &comp, &crate::motionpath::Flat { frame, s }, &resp, "flat", false);
    let gizmo_used = comp.three_d && crate::view3d::gizmo(ui, doc, &comp, &view, &resp, "camera", path_busy);
    let gizmo_busy = path_busy || gizmo_used;
    let sel_size = doc.selected.and_then(|id| comp.layers.iter().find(|l| l.id == id)).map(|l| crate::render::layer_box(l, gpu.as_ref().map(|(r, _)| &**r), &doc.project.media));
    let tool_busy = gizmo_busy || overlay_tools(ui, doc, &comp, &resp, frame, s, avail, sel_size);
    effect_drop(ui, doc, &resp, &placed);
    if resp.clicked() && !tool_busy {
        let hit3 = |pos: Pos2| crate::view3d::hit(&comp, &view, pos, comp.snap(t), gpu.as_ref().map(|(r, _)| &**r), &doc.project.media, false);
        match resp.interact_pointer_pos().and_then(|pos| hit_test(&placed, pos).or_else(|| hit3(pos))) {
            Some(id) => doc.click_select(id, mods),
            None if !mods.command && !mods.shift => doc.select_only(None),
            None => {}
        }
    }
    if resp.drag_started_by(egui::PointerButton::Primary) && !tool_busy {
        let start = resp.interact_pointer_pos();
        let hit = start.and_then(|pos| hit_test(&placed, pos));
        if let Some(id) = hit {
            doc.click_select(id, mods);
        }
        ui.data_mut(|d| {
            d.insert_temp(drag_id, hit.is_some());
            d.insert_temp(marquee_id, if hit.is_none() { start } else { None });
        });
    }
    if resp.secondary_clicked()
        && let Some(id) = resp.interact_pointer_pos().and_then(|pos| hit_test(&placed, pos))
        && !doc.is_selected(id)
    {
        doc.select_only(Some(id));
    }
    // move: every selected layer (except ones whose parent also moves) by the same screen distance,
    // with the primary layer's box snapping to the comp and to other layers (hold Alt to move freely)
    let move_id = ui.make_persistent_id("move_state");
    if resp.drag_started_by(egui::PointerButton::Primary) && !tool_busy && ui.data(|d| d.get_temp::<bool>(drag_id)).unwrap_or(false) {
        let ts = comp.snap(doc.time);
        let sel = doc.selection();
        let movers: Vec<(Uuid, f64, f64)> = sel
            .iter()
            .filter(|id| !sel.iter().any(|other| other != *id && km_core::rig::is_descendant(&comp, **id, *other)))
            .filter(|id| comp.layers.iter().any(|l| l.id == **id && !l.locked))
            .filter_map(|id| km_core::rig::world(&comp, *id, ts).map(|w| (*id, w.x, w.y)))
            .collect();
        let start = resp.interact_pointer_pos().unwrap_or_default();
        ui.data_mut(|d| d.insert_temp(move_id, (start, movers)));
    }
    if resp.dragged_by(egui::PointerButton::Primary)
        && !tool_busy
        && ui.data(|d| d.get_temp::<bool>(drag_id)).unwrap_or(false)
        && let Some((start, movers)) = ui.data(|d| d.get_temp::<(Pos2, Vec<(Uuid, f64, f64)>)>(move_id))
        && let Some(now) = resp.interact_pointer_pos()
    {
        let ts = comp.snap(doc.time);
        let mut d = ((now - start) / s).to_pos2();
        // snapping on the primary layer's screen box
        let mut guides: Vec<(bool, f32)> = Vec::new();
        if !mods.alt
            && let Some(prim) = doc.selected.and_then(|id| placed.iter().find(|p| p.id == id))
            && let Some(&(_, ox, oy)) = movers.iter().find(|m| Some(m.0) == doc.selected)
        {
            let half = {
                let c = corners(prim);
                let r = Rect::from_points(&c);
                (r.size() / 2.0) / s
            };
            let (cx, cy) = (ox as f32 + d.x, oy as f32 + d.y);
            let mut xs = vec![0.0, comp.width as f32 / 2.0, comp.width as f32];
            let mut ys = vec![0.0, comp.height as f32 / 2.0, comp.height as f32];
            for p in placed.iter().filter(|p| !movers.iter().any(|m| m.0 == p.id)) {
                let r = Rect::from_points(&corners(p));
                let (l, c, rr) = ((r.min.x - frame.min.x) / s, (r.center().x - frame.min.x) / s, (r.max.x - frame.min.x) / s);
                let (tp, m, b) = ((r.min.y - frame.min.y) / s, (r.center().y - frame.min.y) / s, (r.max.y - frame.min.y) / s);
                xs.extend([l, c, rr]);
                ys.extend([tp, m, b]);
            }
            let tol = 8.0 / s;
            let best = |edges: [f32; 3], targets: &[f32]| -> Option<(f32, f32)> {
                let mut out: Option<(f32, f32)> = None;
                for e in edges {
                    for &tg in targets {
                        let diff = tg - e;
                        if diff.abs() < tol && out.is_none_or(|(o, _)| diff.abs() < o.abs()) {
                            out = Some((diff, tg));
                        }
                    }
                }
                out
            };
            if let Some((dx, at)) = best([cx - half.x, cx, cx + half.x], &xs) {
                d.x += dx;
                guides.push((true, at));
            }
            if let Some((dy, at)) = best([cy - half.y, cy, cy + half.y], &ys) {
                d.y += dy;
                guides.push((false, at));
            }
        }
        for (id, ox, oy) in &movers {
            let (wx, wy) = (ox + d.x as f64, oy + d.y as f64);
            let c = doc.project.comp_mut();
            let parent_space = c.layers.iter().find(|l| l.id == *id).and_then(|l| l.parent).and_then(|p| km_core::rig::world(c, p, ts));
            let (lx, ly) = match parent_space {
                Some(pw) => pw.to_local(wx, wy),
                None => (wx, wy),
            };
            if let Some(layer) = c.layers.iter_mut().find(|l| l.id == *id) {
                layer.transform.x.set_at(ts, lx);
                layer.transform.y.set_at(ts, ly);
            }
        }
        for (vertical, at) in guides {
            let st = Stroke::new(1.0, Color32::from_rgb(0xE5, 0x5B, 0xD0));
            if vertical {
                let x = frame.min.x + at * s;
                painter.vline(x, frame.y_range(), st);
            } else {
                let y = frame.min.y + at * s;
                painter.hline(frame.x_range(), y, st);
            }
        }
    }
    if let Some(Some(start)) = ui.data(|d| d.get_temp::<Option<Pos2>>(marquee_id))
        && let Some(now) = ui.input(|i| i.pointer.interact_pos())
    {
        let r = Rect::from_two_pos(start, now);
        painter.rect(r, 0.0, BRAND_LINE.gamma_multiply(0.12), Stroke::new(1.0, BRAND_LINE), StrokeKind::Inside);
        let inside: Vec<Uuid> = placed.iter().filter(|p| r.contains(p.center)).map(|p| p.id).collect();
        if resp.drag_stopped() {
            if !mods.command && !mods.shift {
                doc.select_only(None);
            }
            for id in inside {
                if !doc.is_selected(id) {
                    doc.click_select(id, egui::Modifiers::COMMAND);
                }
            }
            ui.data_mut(|d| d.insert_temp::<Option<Pos2>>(marquee_id, None));
        }
    }
    resp.context_menu(|ui| layer_menu(ui, doc));
    for p in placed.iter().filter(|p| doc.also.contains(&p.id)) {
        painter.add(Shape::closed_line(corners(p).to_vec(), Stroke::new(1.0, BRAND_LINE.gamma_multiply(0.7))));
    }
    if let Some(p) = placed.iter().find(|p| Some(p.id) == doc.selected) {
        let c = corners(p);
        painter.add(Shape::closed_line(c.to_vec(), Stroke::new(1.0, BRAND_LINE)));
        for corner in c {
            painter.rect(Rect::from_center_size(corner, vec2(5.0, 5.0)), 0.0, Color32::WHITE, Stroke::new(1.0, BRAND_LINE), StrokeKind::Middle);
        }
        painter.circle_stroke(p.center, 3.0, Stroke::new(1.0, BRAND_LINE));
    }

    // AE-style viewer bar
    painter.rect_filled(bar, 0.0, PANEL);
    painter.hline(bar.x_range(), bar.min.y, Stroke::new(1.0, DEEP));
    let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(8.0, 2.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let zoom_label = if doc.view_zoom.is_some() { format!("{:.0}%", s * 100.0) } else { format!("Fit {:.0}%", s * 100.0) };
    let zoom_btn = egui::Button::new(RichText::new(zoom_label).font(theme::mono(11.0)).color(TEXT2)).frame(false);
    if bar_ui.add(zoom_btn).on_hover_text("Scroll to zoom, hold the middle mouse button to move. Click to fit").clicked() {
        doc.view_zoom = None;
        doc.view_pan = Vec2::ZERO;
    }
    bar_ui.add_space(8.0);
    bar_ui.label(RichText::new(timecode(doc.time, comp.fps)).font(theme::mono(11.0)).color(widgets::hot_color()));
    bar_ui.add_space(8.0);
    // 3D mode: a camera and the Custom view; W / E / R pick the gizmo
    let on3 = comp.three_d;
    if bar_ui.add(egui::Button::selectable(on3, RichText::new("3D").font(theme::medium(11.0)))).on_hover_text("3D mode: adds a camera, shows a free view beside this one, and the move / turn / scale tool (W E R)").clicked() {
        if on3 {
            doc.project.comp_mut().three_d = false;
        } else if let Some(cam) = doc.project.comp_mut().enable_3d() {
            doc.select_only(Some(cam));
        }
    }
    if on3 {
        for (m, label, key) in [(crate::view3d::GizmoMode::Move, "Move", crate::keys::Cmd::Move3d), (crate::view3d::GizmoMode::Rotate, "Rotate", crate::keys::Cmd::Rotate3d), (crate::view3d::GizmoMode::Scale, "Scale", crate::keys::Cmd::Scale3d)] {
            if bar_ui.add(egui::Button::selectable(doc.gizmo == m, RichText::new(label).font(theme::body(11.0)))).on_hover_text(format!("{} ({})", label, crate::keys::label(key))).clicked() {
                doc.gizmo = m;
            }
        }
        let views = doc.views;
        egui::ComboBox::from_id_salt("views3d")
            .selected_text(RichText::new(format!("{views} view{}", if views == 1 { "" } else { "s" })).font(theme::body(11.0)))
            .width(64.0)
            .show_ui(&mut bar_ui, |ui| {
                ui.selectable_value(&mut doc.views, 1, "1 view (camera)");
                ui.selectable_value(&mut doc.views, 2, "2 views (+ custom)");
                ui.selectable_value(&mut doc.views, 4, "4 views (+ top, front)");
            })
            .response
            .on_hover_text("How many views the Viewer shows in 3D");
        let wl = if doc.gizmo_world { "World" } else { "Local" };
        if bar_ui.add(egui::Button::new(RichText::new(wl).font(theme::body(11.0))).frame(false)).on_hover_text("Arrows along the layer's own axes (Local) or the world's. Hold Ctrl to snap").clicked() {
            doc.gizmo_world = !doc.gizmo_world;
        }
    }
    bar_ui.add_space(12.0);
    let auto_note = if doc.preview_res == crate::render::PreviewRes::Auto && doc.auto_level > 0 {
        format!(" ({})", crate::render::PreviewRes::ALL[doc.auto_level + 1].label())
    } else {
        String::new()
    };
    egui::ComboBox::from_id_salt("preview_res")
        .selected_text(RichText::new(format!("{}{auto_note}", doc.preview_res.label())).font(theme::body(11.0)))
        .width(110.0)
        .show_ui(&mut bar_ui, |ui| {
            for r in crate::render::PreviewRes::ALL {
                ui.selectable_value(&mut doc.preview_res, r, r.label());
            }
        })
        .response
        .on_hover_text("Preview resolution. Auto drops to Half, Third or Quarter while playing if the frame rate can't keep up, and never renders more pixels than the screen shows");
    // the GPU line only where it fits (the 3D split halves the bar)
    if bar_ui.available_width() > 420.0 {
        bar_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(render_info).font(theme::mono(11.0)).color(MUTED));
        });
    }
}

// ---------------------------------------------------------------- Properties (AE 2024 style)

fn properties(ui: &mut egui::Ui, doc: &mut Doc, easy: bool, renderer: Option<&crate::render::Renderer>) {
    let (comp_fps, cw, ch) = {
        let c = doc.project.comp();
        (c.fps, c.width as f64, c.height as f64)
    };
    let t = (doc.time * comp_fps).round() / comp_fps;
    let Some(id) = doc.selected else {
        comp_settings(ui, doc.project.comp_mut());
        return;
    };
    let media_names: Vec<(Uuid, String, bool)> = doc.project.media.iter().map(|m| (m.id, m.name.clone(), m.path.exists())).collect();
    let mut graph_sel = doc.graph_prop;
    let graph_before = graph_sel; // a menu may also set it this frame
    let mut delete = false;
    let mut open_tracker = false;
    let mut ungroup_flag = false;
    let mut open_comp: Option<Uuid> = None;
    let comp_names: Vec<(Uuid, String)> = doc.project.comps.iter().map(|c| (c.id, c.name.clone())).collect();
    // other layers for Track Matte, the one just above first (AE's default)
    let matte_sources: Vec<(Uuid, String)> = {
        let ls = &doc.project.comp().layers;
        let at = ls.iter().position(|l| Some(l.id) == doc.selected).unwrap_or(0);
        let mut v: Vec<(Uuid, String)> = ls.iter().enumerate().filter(|(i, l)| *i != at && !matches!(l.kind, LayerKind::Null | LayerKind::Group | LayerKind::Camera)).map(|(_, l)| (l.id, l.name.clone())).collect();
        if let Some(k) = at.checked_sub(1).and_then(|a| v.iter().position(|x| Some(x.0) == ls.get(a).map(|l| l.id))) {
            let above = v.remove(k);
            v.insert(0, above);
        }
        v
    };
    let aim_targets: Vec<(Uuid, String)> =
        doc.project.comp().layers.iter().filter(|l| l.id != id && !matches!(l.kind, LayerKind::Camera | LayerKind::Light { .. } | LayerKind::Group)).map(|l| (l.id, l.name.clone())).collect();
    let mut jump = None;
    let sound = doc.project.comp().layers.iter().find(|l| l.id == id).is_some_and(|l| has_sound(l, &doc.project.media));
    let media_kinds: Vec<(Uuid, MediaKind)> = doc.project.media.iter().map(|m| (m.id, m.kind)).collect();
    let media_info = doc.project.comp().layers.iter().find(|l| l.id == id).and_then(|l| match l.kind {
        LayerKind::Media { media } => doc.project.media.iter().find(|m| m.id == media).map(|m| (m.path.clone(), m.info)),
        _ => None,
    });
    // layers with masks this one could ride along
    let path_sources: Vec<(Uuid, String, Vec<String>)> =
        doc.project.comp().layers.iter().filter(|l| l.id != id && !l.masks.is_empty()).map(|l| (l.id, l.name.clone(), l.masks.iter().map(|m| m.name.clone()).collect())).collect();
    let Some(layer) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == id) else {
        doc.select_only(None);
        return;
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new("Properties:").font(theme::body(12.0)).color(MUTED));
        ui.add(egui::TextEdit::singleline(&mut layer.name).font(theme::medium(12.0)).desired_width(ui.available_width() - 60.0).frame(egui::Frame::NONE));
        if ui.add(egui::Button::new(RichText::new("Delete").font(theme::body(11.0))).frame(false)).on_hover_text("Delete layer (Ctrl Z to undo)").clicked() {
            delete = true;
        }
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Layer Transform").font(theme::medium(12.0)).color(TEXT2));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let reset = ui.add(egui::Label::new(RichText::new("Reset").font(theme::body(12.0)).color(widgets::hot_color())).sense(Sense::click()));
            if reset.on_hover_text("Back to the center, 100%, no rotation (removes keyframes)").clicked() {
                layer.transform = Transform { x: Prop::new(cw / 2.0), y: Prop::new(ch / 2.0), scale: Prop::new(100.0), rotation: Prop::new(0.0), opacity: Prop::new(100.0), scale_y: None, spatial: Vec::new(), orient: false };
            }
        });
    });
    for g in 0..GROUPS.len() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if let Some(tj) = group_row(ui, layer, sound, g, t, easy, &mut graph_sel, 76.0) {
                jump = Some(tj);
            }
        });
    }
    // 3D values right under the transform (AE puts them in Transform too)
    let three_rows: Vec<usize> = extras(layer, sound).iter().enumerate().filter(|(_, e)| matches!(e, Extra::Three(_))).map(|(i, _)| GROUPS.len() + i).collect();
    for g in three_rows {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if let Some(tj) = group_row(ui, layer, sound, g, t, easy, &mut graph_sel, 76.0) {
                jump = Some(tj);
            }
        });
    }
    layer_switches(ui, layer, &matte_sources, &aim_targets, cw);
    // the rest of the rows, grouped into AE-like sections
    let rows: Vec<(usize, Extra)> = extras(layer, sound).into_iter().enumerate().map(|(i, e)| (GROUPS.len() + i, e)).collect();
    let section = |ui: &mut egui::Ui, layer: &mut Layer, keep: &dyn Fn(Extra) -> bool, jump: &mut Option<f64>, graph_sel: &mut usize| {
        let kept: Vec<(usize, Extra)> = rows.iter().copied().filter(|(_, e)| keep(*e)).collect();
        // an effect's or a mask's params, under its twirl: (slide key, open)
        let owner = |layer: &Layer, e: Extra| match e {
            Extra::EffectParam(i, _) => layer.effects.get(i).map(|fx| (egui::Id::unique(("fx_slide_props", fx.id)), ("fx_open", fx.id))),
            Extra::MaskParam(i, _) => layer.masks.get(i).map(|mk| (egui::Id::unique(("mask_slide_props", mk.id)), ("mask_open", mk.id))),
            _ => None,
        };
        let mut j = 0;
        while j < kept.len() {
            let Some((key, open_id)) = owner(layer, kept[j].1) else {
                let g = kept[j].0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if let Some(tj) = group_row(ui, layer, sound, g, t, easy, graph_sel, 96.0) {
                        *jump = Some(tj);
                    }
                });
                j += 1;
                continue;
            };
            let run: Vec<usize> = kept[j..].iter().take_while(|(_, e)| owner(layer, *e).is_some_and(|(k, _)| k == key)).map(|(g, _)| *g).collect();
            j += run.len();
            // twirled open or shut: the params slide down from under the header (or back up), clipped to the room opened so far
            let open = ui.data(|d| d.get_temp::<bool>(egui::Id::unique(open_id))).unwrap_or(true);
            let k = theme::spring_to(ui.ctx(), theme::Part::Rows, key, if open { 1.0 } else { 0.0 }, theme::ROWS).clamp(0.0, 1.0);
            if k <= 0.0 {
                continue;
            }
            let h_id = key.with("h");
            let full_h = ui.data(|d| d.get_temp::<f32>(h_id)).unwrap_or(run.len() as f32 * (ROW + 4.0));
            let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), full_h * k), Sense::hover());
            let inner = Rect::from_min_size(room.min - vec2(0.0, (1.0 - k) * full_h), vec2(room.width(), full_h.max(1.0) + 400.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
            child.set_clip_rect(room.intersect(ui.clip_rect()));
            for g in run {
                child.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if let Some(tj) = group_row(ui, layer, sound, g, t, easy, graph_sel, 96.0) {
                        *jump = Some(tj);
                    }
                });
            }
            let h = child.min_rect().height();
            if (h - full_h).abs() > 0.5 {
                ui.data_mut(|d| d.insert_temp(h_id, h));
                ui.ctx().request_repaint();
            }
        }
    };
    if !layer.masks.is_empty() {
        ui.add_space(8.0);
        widgets::header(ui, "Masks");
        section(ui, layer, &|e| matches!(e, Extra::MaskHeader(_) | Extra::MaskParam(..)), &mut jump, &mut graph_sel);
    }
    let is_video = matches!(layer.kind, LayerKind::Media { media } if media_kinds.iter().any(|(m, k)| *m == media && *k == MediaKind::Video));
    if layer.time_remap.is_some() || is_video {
        ui.add_space(8.0);
        widgets::header(ui, "Time");
        section(ui, layer, &|e| matches!(e, Extra::Remap), &mut jump, &mut graph_sel);
        if layer.time_remap.is_some() {
            ui.label(RichText::new(format!("Speed here {:.0}%  ·  ease the keys in the graph editor to ramp it", layer.speed_at(t))).font(theme::body(11.0)).color(MUTED));
        }
        if is_video {
            frame_blend_ui(ui, layer, media_info);
        }
    }
    // path: ride along another layer's mask, or set text along this layer's own mask
    path_ui(ui, layer, &path_sources, t);
    section(ui, layer, &|e| matches!(e, Extra::FollowProgress | Extra::TextMargin), &mut jump, &mut graph_sel);
    if sound {
        ui.add_space(8.0);
        widgets::header(ui, "Audio");
        section(ui, layer, &|e| matches!(e, Extra::Levels), &mut jump, &mut graph_sel);
        ui.label(RichText::new("Left, right in dB  ·  0 = as recorded  ·  more in the Audio panel").font(theme::body(11.0)).color(MUTED));
    }
    if is_video && ui.link(RichText::new("Track or stabilize this clip: Window › Tracker").font(theme::body(11.0))).clicked() {
        open_tracker = true;
    }
    if !layer.sliders.is_empty() || !layer.effects.is_empty() {
        ui.add_space(8.0);
        widgets::header(ui, "Effects");
        section(ui, layer, &|e| matches!(e, Extra::Slider(_) | Extra::EffectHeader(_) | Extra::EffectParam(..)), &mut jump, &mut graph_sel);
    }
    ui.add_space(4.0);
    ui.menu_button(RichText::new("Add effect").font(theme::body(12.0)).color(widgets::hot_color()), |ui| {
        if let Some(kind) = pick_effect(ui, true) {
            layer.effects.push(km_core::fx::Effect::new(kind));
        }
    });
    ui.add_space(8.0);
    let font = &mut layer.font;
    match &mut layer.kind {
        LayerKind::Vector(v) => crate::shapes_ui::panel(ui, v, &mut layer.masks, id, t),
        LayerKind::Particles(ps) => crate::shapes_ui::particles_panel(ui, ps, id, t),
        LayerKind::Text { text, size, color } => {
            widgets::header(ui, "Text");
            ui.add_space(4.0);
            ui.add(egui::TextEdit::multiline(text).desired_rows(2).desired_width(f32::INFINITY).font(theme::body(12.0)));
            ui.horizontal(|ui| {
                ui.label(RichText::new("Font").font(theme::body(12.0)).color(TEXT2));
                font_picker(ui, id, font);
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Size").font(theme::body(12.0)).color(TEXT2));
                let mut v = *size as f64;
                if hot_value(ui, ("tsize", id), &mut v, 0.5, 0, " px") {
                    *size = v.clamp(4.0, 1000.0) as f32;
                }
                ui.add_space(12.0);
                ui.label(RichText::new("Fill").font(theme::body(12.0)).color(TEXT2));
                widgets::color_button(ui, ("layer_color", id), color);
            });
        }
        LayerKind::Solid { color, width, height } => {
            widgets::header(ui, "Solid");
            ui.horizontal(|ui| {
                let (mut w, mut h) = (*width as f64, *height as f64);
                if hot_value(ui, ("sw", id), &mut w, 1.0, 0, ",") {
                    *width = w.clamp(1.0, 16384.0) as u32;
                }
                if hot_value(ui, ("sh", id), &mut h, 1.0, 0, " px") {
                    *height = h.clamp(1.0, 16384.0) as u32;
                }
                ui.add_space(12.0);
                widgets::color_button(ui, ("layer_color", id), color);
            });
        }
        LayerKind::Media { media } => {
            widgets::header(ui, "Source");
            let (name, ok) = media_names.iter().find(|m| m.0 == *media).map(|m| (m.1.clone(), m.2)).unwrap_or(("unknown".into(), false));
            ui.label(RichText::new(name).font(theme::body(12.0)).color(TEXT));
            if !ok {
                ui.label(RichText::new("File not found. Relinking arrives with media loading in phase 2").font(theme::body(11.0)).color(theme::AMBER));
            }
        }
        LayerKind::Null => {
            widgets::header(ui, "Null");
            ui.label(RichText::new("Doesn't render. Link layers to it (Parent below, or drag the link icon in the timeline) and move, scale or rotate them together").font(theme::body(11.0)).color(MUTED));
        }
        LayerKind::Group => {
            widgets::header(ui, "Group");
            ui.label(RichText::new("Its transform, opacity and visibility apply to every layer inside").font(theme::body(11.0)).color(MUTED));
            if ui.button("Ungroup").on_hover_text("Ctrl Shift G").clicked() {
                ungroup_flag = true;
            }
        }
        LayerKind::Comp { comp } => {
            widgets::header(ui, "Comp");
            let name = comp_names.iter().find(|c| c.0 == *comp).map(|c| c.1.clone()).unwrap_or_else(|| "missing comp".into());
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).font(theme::body(12.0)).color(TEXT));
                if ui.button("Open").on_hover_text("Edit the comp inside (double-click the layer works too)").clicked() {
                    open_comp = Some(*comp);
                }
            });
        }
        LayerKind::Camera => {
            widgets::header(ui, "Camera");
            ui.label(RichText::new("3D layers are seen through the topmost camera. Move it with Position, Position Z, X / Y Rotation and Zoom in the timeline").font(theme::body(11.0)).color(MUTED));
        }
        LayerKind::Shape { shape, size, color, material } => {
            use km_core::project::{Material, Primitive};
            widgets::header(ui, "3D Shape");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("prim", id)).selected_text(shape.label()).width(90.0).show_ui(ui, |ui| {
                    for p in Primitive::ALL {
                        ui.selectable_value(shape, p, p.label());
                    }
                });
                egui::ComboBox::from_id_salt(("mat", id)).selected_text(material.label()).width(70.0).show_ui(ui, |ui| {
                    for m in Material::ALL {
                        ui.selectable_value(material, m, m.label());
                    }
                })
                .response
                .on_hover_text("Lit: smooth light · Toon: light in hard bands (cartoon) · Unlit: flat color");
                widgets::color_button(ui, ("shape_color", id), color);
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Size").font(theme::body(12.0)).color(TEXT2));
                for (k, (sfx, salt)) in [(", ", "sw3"), (", ", "sh3"), (" px", "sd3")].iter().enumerate() {
                    let mut v = size[k];
                    if hot_value(ui, (*salt, id), &mut v, 1.0, 0, sfx) {
                        size[k] = v.clamp(1.0, 20000.0);
                    }
                }
            });
        }
        LayerKind::Model { media, material, size, animate } => {
            use km_core::project::Material;
            widgets::header(ui, "3D Model");
            let (name, ok) = media_names.iter().find(|m| m.0 == *media).map(|m| (m.1.clone(), m.2)).unwrap_or(("missing".into(), false));
            ui.label(RichText::new(if ok { name } else { format!("{name} (missing)") }).font(theme::body(12.0)).color(if ok { TEXT } else { theme::AMBER }));
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("mmat", id)).selected_text(material.label()).width(70.0).show_ui(ui, |ui| {
                    for m in Material::ALL {
                        ui.selectable_value(material, m, m.label());
                    }
                })
                .response
                .on_hover_text("Lit: smooth light · Toon: light in hard bands · Unlit: the file's colors as they are");
                ui.label(RichText::new("Size").font(theme::body(12.0)).color(TEXT2));
                hot_value(ui, ("msize", id), size, 1.0, 0, " px");
                *size = size.clamp(1.0, 50000.0);
            });
            ui.checkbox(animate, RichText::new("Play the file's animation").font(theme::body(12.0)))
                .on_hover_text("The first animation in a glTF file, looped on the layer's clock. Moving, turning and scaling parts play; bones and morphs don't yet");
        }
        LayerKind::Light { light, color, intensity, cone, feather } => {
            use km_core::project::LightKind;
            widgets::header(ui, "Light");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("light", id)).selected_text(light.label()).width(100.0).show_ui(ui, |ui| {
                    for k in LightKind::ALL {
                        ui.selectable_value(light, k, k.label());
                    }
                });
                widgets::color_button(ui, ("light_color", id), color);
                ui.label(RichText::new("Intensity").font(theme::body(12.0)).color(TEXT2));
                hot_value(ui, ("intensity", id), intensity, 0.5, 0, "%");
                *intensity = intensity.clamp(0.0, 1000.0);
            });
            if *light == LightKind::Spot {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Cone").font(theme::body(12.0)).color(TEXT2));
                    hot_value(ui, ("cone", id), cone, 0.5, 0, "°");
                    *cone = cone.clamp(2.0, 178.0);
                    ui.label(RichText::new("Feather").font(theme::body(12.0)).color(TEXT2));
                    hot_value(ui, ("feather", id), feather, 0.5, 0, "%");
                    *feather = feather.clamp(0.0, 100.0);
                });
            }
            ui.label(RichText::new("Aim it with X / Y Rotation (or the rings of the 3D tool). With any light in the comp, 3D layers are lit only by lights").font(theme::body(11.0)).color(MUTED));
        }
    }
    ui.add_space(8.0);
    widgets::header(ui, "Timing");
    ui.horizontal(|ui| {
        ui.label(RichText::new("In").font(theme::body(12.0)).color(TEXT2));
        hot_value(ui, ("in", id), &mut layer.start, 0.02, 2, " s");
        ui.add_space(12.0);
        ui.label(RichText::new("Out").font(theme::body(12.0)).color(TEXT2));
        hot_value(ui, ("out", id), &mut layer.end, 0.02, 2, " s");
    });
    // a layer may start before the comp does (dragged past its start, like AE): never trim it here
    layer.end = layer.end.max(layer.start + 1.0 / comp_fps);
    if graph_sel != graph_before {
        doc.graph_prop = graph_sel;
    }
    if let Some(tj) = jump {
        doc.time = tj;
    }
    if open_tracker {
        doc.open_tab(Tab::Tracker);
    }

    // Parent & Link: applies to every selected layer at once (AM links one layer at a time)
    ui.add_space(8.0);
    widgets::header(ui, "Parent & Link");
    let sel = doc.selection();
    let comp = doc.project.comp();
    let current = comp.layers.iter().find(|l| l.id == id).and_then(|l| l.parent);
    let name_of = |pid: Option<Uuid>| pid.and_then(|p| comp.layers.iter().find(|l| l.id == p)).map(|l| l.name.clone()).unwrap_or_else(|| "None".into());
    let choices: Vec<(Uuid, String)> = comp
        .layers
        .iter()
        .filter(|l| sel.iter().all(|s| km_core::rig::can_parent(comp, *s, l.id)))
        .map(|l| (l.id, l.name.clone()))
        .collect();
    let mut pick: Option<Option<Uuid>> = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new(if sel.len() > 1 { format!("{} layers to", sel.len()) } else { "Parent".into() }).font(theme::body(12.0)).color(TEXT2));
        egui::ComboBox::from_id_salt(("parent_pick", id)).selected_text(RichText::new(name_of(current)).font(theme::body(12.0))).width(160.0).show_ui(ui, |ui| {
            if ui.selectable_label(current.is_none(), "None").clicked() {
                pick = Some(None);
            }
            for (pid, name) in &choices {
                if ui.selectable_label(current == Some(*pid), name).clicked() {
                    pick = Some(Some(*pid));
                }
            }
        });
    });
    if let Some(p) = pick {
        km_core::rig::set_parent(doc.project.comp_mut(), &sel, p, t);
    }
    align_panel(ui, doc, renderer);

    if let Some(c) = open_comp {
        open_comp_in(doc, c);
    }
    if ungroup_flag {
        km_core::rig::ungroup(doc.project.comp_mut(), id, t);
        doc.select_only(None);
    }
    if delete {
        delete_selection(doc);
    }
}

/// Frame blending for a video layer (AE): Off, Frame Mix, or optical flow (Pixel Motion / Twixtor-like).
fn frame_blend_ui(ui: &mut egui::Ui, layer: &mut Layer, media: Option<(std::path::PathBuf, Option<km_core::project::MediaInfo>)>) {
    use km_core::project::FrameBlend;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Frame blending").font(theme::body(12.0)).color(TEXT2));
        for (label, fb, tip) in [
            ("Off", FrameBlend::Off, "Slow parts repeat frames"),
            ("Mix", FrameBlend::Mix, "Cross-fades the two nearest frames (AE Frame Mix)"),
            ("Optical flow", FrameBlend::Flow { factor: 4 }, "Builds new in-between frames from the motion, like Twixtor (made once, then cached)"),
            ("AI", FrameBlend::Ai { factor: 4 }, "RIFE 4.25 draws the in-between frames: cleaner than optical flow on fast motion (made once, then cached)"),
        ] {
            let on = std::mem::discriminant(&layer.frame_blend) == std::mem::discriminant(&fb);
            if theme::segment(ui, on, label).on_hover_text(tip).clicked() && !on {
                layer.frame_blend = fb;
            }
        }
    });
    if let FrameBlend::Flow { factor } = &mut layer.frame_blend {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Frames ×").font(theme::body(12.0)).color(TEXT2));
            for f in [2u32, 4, 8] {
                if theme::segment(ui, *factor == f, &format!("{f}")).on_hover_text(format!("{f}× the frames: smooth down to {}% speed", 100 / f)).clicked() {
                    *factor = f;
                }
            }
        });
        let factor = *factor;
        if let Some((path, Some(info))) = &media {
            let (path, info) = (path.clone(), *info);
            crate::flow::ensure(&path, info, factor);
            let (text, col) = match crate::flow::state(&path, factor) {
                Some(crate::flow::State::Ready) => ("Optical flow ready".to_owned(), MUTED),
                Some(crate::flow::State::Building(k)) => {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
                    (format!("Building optical flow… {:.0}%  (plays with Frame Mix until it's done)", k * 100.0), widgets::hot_color())
                }
                Some(crate::flow::State::Failed(e)) => (format!("Optical flow failed: {e}"), theme::AMBER),
                None => (String::new(), MUTED),
            };
            ui.label(RichText::new(text).font(theme::body(11.0)).color(col));
        }
    }
    if let FrameBlend::Ai { factor } = &mut layer.frame_blend {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Frames ×").font(theme::body(12.0)).color(TEXT2));
            for f in [2u32, 4, 8] {
                if theme::segment(ui, *factor == f, &format!("{f}")).on_hover_text(format!("{f}× the frames: smooth down to {}% speed", 100 / f)).clicked() {
                    *factor = f;
                }
            }
        });
        let factor = *factor;
        if let Some((path, Some(info))) = media {
            ui.horizontal(|ui| {
                if !model_gate(ui, &crate::ai::RIFE, || AiAsk::Rife((path.clone(), info), factor)) {
                    return;
                }
                crate::ai::ensure_rife(&path, info, factor);
                match crate::ai::rife_state(&path, factor) {
                    Some(crate::ai::State::Ready) => {
                        ui.label(RichText::new("AI frames ready").font(theme::body(11.0)).color(MUTED));
                    }
                    Some(crate::ai::State::Building(k)) => busy(ui, "Making AI frames", k),
                    Some(crate::ai::State::Failed(e)) => {
                        ui.label(RichText::new("AI frames failed").font(theme::body(11.0)).color(theme::RED)).on_hover_text(e);
                    }
                    None => {}
                }
            });
        }
    }
    if layer.frame_blend != FrameBlend::Off && layer.time_remap.is_none() {
        ui.label(RichText::new("Slow the layer down with Time Remap (Ctrl Alt T) to see it").font(theme::body(11.0)).color(MUTED));
    }
}

/// Path options: ride another layer's mask (any layer), or set text along this layer's mask.
fn path_ui(ui: &mut egui::Ui, layer: &mut Layer, sources: &[(Uuid, String, Vec<String>)], _t: f64) {
    let is_text = matches!(layer.kind, LayerKind::Text { .. });
    if sources.is_empty() && !(is_text && !layer.masks.is_empty()) && layer.follow.is_none() {
        return;
    }
    ui.add_space(8.0);
    widgets::header(ui, "Path");
    if !sources.is_empty() || layer.follow.is_some() {
        let current = layer.follow.as_ref().and_then(|f| sources.iter().find(|s| s.0 == f.layer).map(|s| format!("{} · {}", s.1, s.2.get(f.mask).cloned().unwrap_or_default()))).unwrap_or_else(|| "None".into());
        let mut pick: Option<Option<(Uuid, usize)>> = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Ride along").font(theme::body(12.0)).color(TEXT2)).on_hover_text("The layer moves along another layer's mask path; animate Path Progress");
            egui::ComboBox::from_id_salt(("follow", layer.id)).selected_text(RichText::new(current).font(theme::body(12.0))).width(170.0).show_ui(ui, |ui| {
                if ui.selectable_label(layer.follow.is_none(), "None").clicked() {
                    pick = Some(None);
                }
                for (lid, name, masks) in sources {
                    for (k, m) in masks.iter().enumerate() {
                        if ui.selectable_label(layer.follow.as_ref().is_some_and(|f| f.layer == *lid && f.mask == k), format!("{name} · {m}")).clicked() {
                            pick = Some(Some((*lid, k)));
                        }
                    }
                }
            });
            if let Some(f) = &mut layer.follow {
                ui.checkbox(&mut f.orient, RichText::new("Turn with path").font(theme::body(11.0)));
            }
        });
        match pick {
            Some(None) => layer.follow = None,
            Some(Some((lid, k))) => {
                // start at the beginning and run to the end over the layer's length
                let mut progress = Prop::new(0.0);
                progress.keys = vec![km_core::anim::Key::new(layer.start, 0.0), km_core::anim::Key::new(layer.end, 100.0)];
                layer.follow = Some(km_core::project::Follow { layer: lid, mask: k, progress, orient: true });
            }
            None => {}
        }
    }
    if is_text && !layer.masks.is_empty() {
        let names: Vec<String> = layer.masks.iter().map(|m| m.name.clone()).collect();
        let current = layer.text_path.as_ref().and_then(|p| names.get(p.mask).cloned()).unwrap_or_else(|| "None".into());
        ui.horizontal(|ui| {
            ui.label(RichText::new("Text on path").font(theme::body(12.0)).color(TEXT2));
            egui::ComboBox::from_id_salt(("text_path", layer.id)).selected_text(RichText::new(current).font(theme::body(12.0))).width(170.0).show_ui(ui, |ui| {
                if ui.selectable_label(layer.text_path.is_none(), "None").clicked() {
                    layer.text_path = None;
                }
                for (k, n) in names.iter().enumerate() {
                    if ui.selectable_label(layer.text_path.as_ref().is_some_and(|p| p.mask == k), n).clicked() {
                        layer.text_path = Some(km_core::project::TextPath { mask: k, margin: Prop::new(0.0) });
                        // a path for text shouldn't also cut the text away
                        layer.masks[k].mode = km_core::path::MaskMode::None;
                    }
                }
            });
        });
    }
}

/// Tracker actions, run after the panel lets go of the layer.
enum TrackOp {
    Add,
    Track(Uuid),
    Cancel,
    Delete(Uuid),
    Apply(Uuid, Uuid),
    Stabilize(Uuid),
    MinConfidence(Uuid, f64),
}

/// AE Tracker panel (Window › Tracker): track points of the selected video layer, then Stabilize
/// it or make another layer (a text, a null) follow the point.
fn tracker_panel(ui: &mut egui::Ui, doc: &mut Doc) {
    let comp = doc.project.comp();
    let layer = doc.selected.and_then(|id| comp.layers.iter().find(|l| l.id == id));
    let video = layer.filter(|l| matches!(l.kind, LayerKind::Media { media } if doc.project.media.iter().any(|m| m.id == media && m.kind == MediaKind::Video)));
    let Some(layer) = video.cloned() else {
        ui.label(RichText::new("Select a video layer to track or stabilize it").font(theme::body(12.0)).color(MUTED));
        return;
    };
    let id = layer.id;
    ui.label(RichText::new(&layer.name).font(theme::medium(13.0)).color(TEXT));
    let running = doc.tracking.as_ref().filter(|j| j.layer == id).map(|j| (j.track, j.done_frames.load(std::sync::atomic::Ordering::Relaxed) as f32 / j.frames.max(1) as f32));
    let targets: Vec<(Uuid, String)> = comp.layers.iter().filter(|l| l.id != id && !l.audio_only).map(|l| (l.id, l.name.clone())).collect();
    let t = comp.snap(doc.time);
    let mut op = None;
    tracking_ui(ui, &layer, &targets, &mut op, running);
    if let Some(note) = &doc.track_note {
        ui.add_space(6.0);
        ui.label(RichText::new(note).font(theme::body(11.0)).color(theme::AMBER));
    }
    if let Some(op) = op {
        track_op(doc, id, op, t);
    }
}

fn tracking_ui(ui: &mut egui::Ui, layer: &Layer, targets: &[(Uuid, String)], op: &mut Option<TrackOp>, running: Option<(Uuid, f32)>) {
    ui.add_space(8.0);
    for tr in &layer.tracks {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&tr.name).font(theme::medium(12.0)).color(TEXT));
            match running {
                Some((id, k)) if id == tr.id => {
                    ui.label(RichText::new(format!("Tracking… {:.0}%", k * 100.0)).font(theme::mono(11.0)).color(widgets::hot_color()));
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                    if ui.button("Stop").clicked() {
                        *op = Some(TrackOp::Cancel);
                    }
                }
                _ => {
                    if ui.add_enabled(running.is_none(), egui::Button::new("Track forward")).on_hover_text("Follows the point from the playhead to the end of the layer, and stops if it loses it").clicked() {
                        *op = Some(TrackOp::Track(tr.id));
                    }
                    if ui.small_button("Delete").clicked() {
                        *op = Some(TrackOp::Delete(tr.id));
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Stop below").font(theme::body(11.0)).color(TEXT2));
            let mut v = tr.min_confidence * 100.0;
            if hot_value(ui, ("track_conf", tr.id), &mut v, 0.5, 0, "% match") {
                *op = Some(TrackOp::MinConfidence(tr.id, (v / 100.0).clamp(0.0, 0.99)));
            }
        });
        let keys = tr.x.keys.len();
        ui.label(RichText::new(if keys > 1 { format!("{keys} tracked frames  ·  drag the point in the viewer to fix a frame") } else { "Drag the point onto something with clear detail, then Track".into() }).font(theme::body(11.0)).color(MUTED));
        if keys > 1 {
            ui.horizontal(|ui| {
                if ui.button("Stabilize").on_hover_text("Moves this layer against the tracked motion so the point stays still").clicked() {
                    *op = Some(TrackOp::Stabilize(tr.id));
                }
                ui.label(RichText::new("or move").font(theme::body(11.0)).color(TEXT2));
                let id = ui.make_persistent_id(("track_target", tr.id));
                let mut target: Option<Uuid> = ui.data(|d| d.get_temp(id)).flatten();
                let name = target.and_then(|t| targets.iter().find(|x| x.0 == t)).map(|x| x.1.clone()).unwrap_or_else(|| "a layer…".into());
                egui::ComboBox::from_id_salt(("track_target_pick", tr.id)).selected_text(RichText::new(name).font(theme::body(11.0))).width(120.0).show_ui(ui, |ui| {
                    for (lid, n) in targets {
                        ui.selectable_value(&mut target, Some(*lid), n);
                    }
                });
                if ui.add_enabled(target.is_some(), egui::Button::new("Apply")).on_hover_text("The chosen layer follows the tracked point (AE Apply Motion)").clicked()
                    && let Some(tg) = target
                {
                    *op = Some(TrackOp::Apply(tr.id, tg));
                }
                ui.data_mut(|d| d.insert_temp(id, target));
            });
        }
    }
    if ui.add_enabled(running.is_none(), egui::Button::new("Add track point")).on_hover_text("A point to follow, placed in the middle of the layer").clicked() {
        *op = Some(TrackOp::Add);
    }
}

fn track_op(doc: &mut Doc, layer_id: Uuid, op: TrackOp, t: f64) {
    let comp = doc.project.comp().clone();
    let Some(layer) = comp.layers.iter().find(|l| l.id == layer_id) else { return };
    match op {
        TrackOp::Add => {
            let n = layer.tracks.len() + 1;
            if let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == layer_id) {
                l.tracks.push(km_core::track::Track::new(format!("Track Point {n}"), 0.0, 0.0));
            }
        }
        TrackOp::MinConfidence(tid, v) => {
            if let Some(tr) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == layer_id).and_then(|l| l.tracks.iter_mut().find(|tr| tr.id == tid)) {
                tr.min_confidence = v;
            }
        }
        TrackOp::Delete(tid) => {
            if let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == layer_id) {
                l.tracks.retain(|tr| tr.id != tid);
            }
        }
        TrackOp::Cancel => {
            if let Some(j) = &doc.tracking {
                j.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        TrackOp::Track(tid) => {
            let Some(tr) = layer.tracks.iter().find(|tr| tr.id == tid) else { return };
            let LayerKind::Media { media } = layer.kind else { return };
            let Some(m) = doc.project.media.iter().find(|m| m.id == media) else { return };
            let Some(info) = m.info else { return };
            let t0 = comp.snap(t);
            let frames = ((layer.end.min(comp.duration) - t0) * info.fps).floor().max(0.0) as u64;
            // layer pixels from the center → source pixels from the top-left
            let (hx, hy) = (info.width as f64 / 2.0, info.height as f64 / 2.0);
            doc.tracking = Some(crate::tracker::start(crate::tracker::Request {
                layer: layer_id,
                track: tid,
                media: m.path.clone(),
                size: [info.width, info.height],
                from: layer.source_time(t0),
                frames,
                start: (tr.x.value_at(t0) + hx, tr.y.value_at(t0) + hy),
                feature: tr.feature,
                search: tr.search,
                min_confidence: tr.min_confidence,
            }));
            doc.track_note = None;
            doc.tracking_from = t0;
        }
        TrackOp::Apply(tid, target) => {
            // the target keeps where it is now relative to the point, and follows it from there
            let Some(tr) = layer.tracks.iter().find(|tr| tr.id == tid) else { return };
            let point = |at: f64| km_core::rig::world(&comp, layer_id, at).map(|w| w.to_world(tr.x.value_at(at), tr.y.value_at(at)));
            let (Some(p0), Some(tw)) = (point(t), km_core::rig::world(&comp, target, t)) else { return };
            let off = (tw.x - p0.0, tw.y - p0.1);
            let parent = comp.layers.iter().find(|l| l.id == target).and_then(|l| l.parent);
            let mut keys = Vec::new();
            for k in &tr.x.keys {
                if let Some(p) = point(k.t) {
                    let (wx, wy) = (p.0 + off.0, p.1 + off.1);
                    let (lx, ly) = match parent.and_then(|pid| km_core::rig::world(&comp, pid, k.t)) {
                        Some(pw) => pw.to_local(wx, wy),
                        None => (wx, wy),
                    };
                    keys.push((k.t, lx, ly));
                }
            }
            if let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == target) {
                for (kt, x, y) in keys {
                    l.transform.x.set_key(kt, x);
                    l.transform.y.set_key(kt, y);
                }
            }
        }
        TrackOp::Stabilize(tid) => {
            // hold the point where it is at the playhead: move the layer by minus its tracked motion
            let Some(tr) = layer.tracks.iter().find(|tr| tr.id == tid) else { return };
            let (x0, y0) = (tr.x.value_at(t), tr.y.value_at(t));
            let mut keys = Vec::new();
            for k in &tr.x.keys {
                let w = km_core::rig::world(&comp, layer_id, k.t);
                let (dx, dy) = (tr.x.value_at(k.t) - x0, tr.y.value_at(k.t) - y0);
                if let Some(w) = w {
                    // the drift in comp pixels, taken off the layer's own position
                    let (s, c) = w.rot.sin_cos();
                    let (wx, wy) = ((c * dx - s * dy) * w.scale, (s * dx + c * dy) * w.scale);
                    keys.push((k.t, layer.transform.x.value_at(k.t) - wx, layer.transform.y.value_at(k.t) - wy));
                }
            }
            if let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == layer_id) {
                for (kt, x, y) in keys {
                    l.transform.x.set_key(kt, x);
                    l.transform.y.set_key(kt, y);
                }
            }
        }
    }
}

/// A finished tracking job writes its points as keyframes (layer pixels from the center).
fn poll_tracking(doc: &mut Doc) {
    let Some(job) = &doc.tracking else { return };
    let Ok(result) = job.result.try_recv() else { return };
    let (layer_id, tid) = (job.layer, job.track);
    doc.tracking = None;
    let Ok((points, stop)) = result else { return };
    doc.track_note = stop;
    let comp = doc.project.comp_mut();
    let fps = comp.fps;
    let t0 = doc.tracking_from;
    let Some(l) = comp.layers.iter_mut().find(|l| l.id == layer_id) else { return };
    let LayerKind::Media { media } = l.kind else { return };
    let info = doc.project.media.iter().find(|m| m.id == media).and_then(|m| m.info);
    let Some(info) = info else { return };
    let comp = doc.project.comp_mut();
    let Some(l) = comp.layers.iter_mut().find(|l| l.id == layer_id) else { return };
    let Some(tr) = l.tracks.iter_mut().find(|tr| tr.id == tid) else { return };
    let (hx, hy) = (info.width as f64 / 2.0, info.height as f64 / 2.0);
    let (sx, sy) = (tr.x.value_at(t0), tr.y.value_at(t0));
    tr.x.set_key(t0, sx);
    tr.y.set_key(t0, sy);
    for (k, (x, y)) in points.into_iter().enumerate() {
        // one source frame per comp step of 1/source fps (the layer plays at normal speed)
        let kt = ((t0 + (k + 1) as f64 / info.fps) * fps).round() / fps;
        tr.x.set_key(kt, x - hx);
        tr.y.set_key(kt, y - hy);
    }
}

/// World-space move of one layer, written into its own (parent-relative) position.
fn move_world(doc: &mut Doc, id: Uuid, dx: f64, dy: f64, t: f64) {
    let c = doc.project.comp_mut();
    let Some(w) = km_core::rig::world(c, id, t) else { return };
    let parent = c.layers.iter().find(|l| l.id == id).and_then(|l| l.parent).and_then(|p| km_core::rig::world(c, p, t));
    let (lx, ly) = match parent {
        Some(pw) => pw.to_local(w.x + dx, w.y + dy),
        None => (w.x + dx, w.y + dy),
    };
    if let Some(l) = c.layers.iter_mut().find(|l| l.id == id) {
        l.transform.x.set_at(t, lx);
        l.transform.y.set_at(t, ly);
    }
}

/// Axis-aligned world box of a layer (comp px), for align and distribute.
fn world_box(doc: &Doc, id: Uuid, t: f64, renderer: Option<&crate::render::Renderer>) -> Option<Rect> {
    let comp = doc.project.comp();
    let layer = comp.layers.iter().find(|l| l.id == id)?;
    let w = km_core::rig::world(comp, id, t)?;
    let size = crate::render::layer_box(layer, renderer, &doc.project.media) * vec2(1.0, layer.transform.stretch(t) as f32) * w.scale as f32;
    let p = Placed { id, center: pos2(w.x as f32, w.y as f32), size, angle: w.rot as f32 };
    Some(Rect::from_points(&corners(&p)))
}

#[derive(Clone, Copy)]
enum Align {
    Left,
    CenterX,
    Right,
    Top,
    CenterY,
    Bottom,
}

/// AE Align panel: one layer aligns to the composition, several align to their shared box;
/// three or more can be spread evenly.
fn align_panel(ui: &mut egui::Ui, doc: &mut Doc, renderer: Option<&crate::render::Renderer>) {
    let t = doc.project.comp().snap(doc.time);
    let sel = doc.selection();
    let comp = doc.project.comp();
    let movers: Vec<Uuid> = sel.iter().copied().filter(|id| !sel.iter().any(|o| o != id && km_core::rig::is_descendant(comp, *id, *o))).collect();
    if movers.is_empty() {
        return;
    }
    ui.add_space(8.0);
    widgets::header(ui, if movers.len() > 1 { "Align to selection" } else { "Align to composition" });
    let boxes: Vec<(Uuid, Rect)> = movers.iter().filter_map(|id| world_box(doc, *id, t, renderer).map(|b| (*id, b))).collect();
    let target = if boxes.len() > 1 {
        boxes.iter().skip(1).fold(boxes[0].1, |a, (_, b)| a.union(*b))
    } else {
        Rect::from_min_size(Pos2::ZERO, vec2(comp.width as f32, comp.height as f32))
    };
    let mut action: Option<Align> = None;
    let mut distribute: Option<bool> = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        // AE-style align icons: a guide line and two bars of different length lined up against it
        let icon = |ui: &mut egui::Ui, tip: &str, vertical_axis: bool, at: f32| {
            icon_button(ui, false, tip, |p, r, c| {
                let st = Stroke::new(1.0, c);
                let bar = |len: f32, off: f32| -> Rect {
                    if vertical_axis {
                        let x0 = r.min.x + (r.width() - len) * at;
                        Rect::from_min_size(pos2(x0, r.min.y + off), vec2(len, 3.0))
                    } else {
                        let y0 = r.min.y + (r.height() - len) * at;
                        Rect::from_min_size(pos2(r.min.x + off, y0), vec2(3.0, len))
                    }
                };
                p.rect_filled(bar(r.width() * 0.95, 1.5), 0.5, c);
                p.rect_filled(bar(r.width() * 0.55, 6.5), 0.5, c);
                if vertical_axis {
                    let x = r.min.x + r.width() * at;
                    p.vline(x.clamp(r.min.x + 0.5, r.max.x - 0.5), r.y_range(), st);
                } else {
                    let y = r.min.y + r.height() * at;
                    p.hline(r.x_range(), y.clamp(r.min.y + 0.5, r.max.y - 0.5), st);
                }
            })
        };
        for (tip, v, at, a) in [
            ("Align left", true, 0.0, Align::Left),
            ("Align horizontal centers", true, 0.5, Align::CenterX),
            ("Align right", true, 1.0, Align::Right),
            ("Align top", false, 0.0, Align::Top),
            ("Align vertical centers", false, 0.5, Align::CenterY),
            ("Align bottom", false, 1.0, Align::Bottom),
        ] {
            if icon(ui, tip, v, at).clicked() {
                action = Some(a);
            }
        }
        if boxes.len() >= 3 {
            ui.add_space(8.0);
            if ui.button(RichText::new("Spread H").font(theme::body(11.0))).on_hover_text("Distribute centers evenly left to right").clicked() {
                distribute = Some(true);
            }
            if ui.button(RichText::new("Spread V").font(theme::body(11.0))).on_hover_text("Distribute centers evenly top to bottom").clicked() {
                distribute = Some(false);
            }
        }
    });
    if let Some(a) = action {
        for (id, b) in &boxes {
            let (dx, dy) = match a {
                Align::Left => (target.min.x - b.min.x, 0.0),
                Align::CenterX => (target.center().x - b.center().x, 0.0),
                Align::Right => (target.max.x - b.max.x, 0.0),
                Align::Top => (0.0, target.min.y - b.min.y),
                Align::CenterY => (0.0, target.center().y - b.center().y),
                Align::Bottom => (0.0, target.max.y - b.max.y),
            };
            move_world(doc, *id, dx as f64, dy as f64, t);
        }
    }
    if let Some(horizontal) = distribute {
        let mut v = boxes.clone();
        let key = |r: &Rect| if horizontal { r.center().x } else { r.center().y };
        v.sort_by(|a, b| key(&a.1).total_cmp(&key(&b.1)));
        let (first, last) = (key(&v[0].1), key(&v[v.len() - 1].1));
        let step = (last - first) / (v.len() - 1) as f32;
        for (i, (id, r)) in v.iter().enumerate() {
            let d = first + step * i as f32 - key(r);
            if horizontal {
                move_world(doc, *id, d as f64, 0.0, t);
            } else {
                move_world(doc, *id, 0.0, d as f64, t);
            }
        }
    }
}

fn comp_settings(ui: &mut egui::Ui, comp: &mut Comp) {
    egui::Grid::new("comp").num_columns(2).spacing(vec2(12.0, 2.0)).show(ui, |ui| {
        ui.label(RichText::new("Name").font(theme::body(12.0)).color(TEXT2));
        ui.add(egui::TextEdit::singleline(&mut comp.name).font(theme::medium(12.0)).desired_width(180.0));
        ui.end_row();
        ui.label(RichText::new("Size").font(theme::body(12.0)).color(TEXT2));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (mut w, mut h) = (comp.width as f64, comp.height as f64);
            if hot_value(ui, "cw", &mut w, 2.0, 0, " ×") {
                comp.width = km_core::project::even(w.clamp(16.0, 8192.0) as u32);
            }
            if hot_value(ui, "ch", &mut h, 2.0, 0, " px") {
                comp.height = km_core::project::even(h.clamp(16.0, 8192.0) as u32);
            }
        });
        ui.end_row();
        ui.label(RichText::new("Frame rate").font(theme::body(12.0)).color(TEXT2));
        hot_value(ui, "cfps", &mut comp.fps, 0.1, 2, " fps");
        ui.end_row();
        ui.label(RichText::new("Duration").font(theme::body(12.0)).color(TEXT2));
        hot_value(ui, "cdur", &mut comp.duration, 0.05, 2, " s");
        ui.end_row();
        ui.label(RichText::new("Background").font(theme::body(12.0)).color(TEXT2));
        widgets::color_button(ui, "comp_bg", &mut comp.background);
        ui.end_row();
    });
    comp.fps = comp.fps.clamp(1.0, 240.0);
    comp.duration = comp.duration.clamp(0.1, 3600.0);
    ui.add_space(8.0);
    widgets::header(ui, "Work area");
    // the range that plays in a loop and that Export renders (also: drag the bar over the ruler, or B / N)
    let (mut ws, mut we) = comp.work();
    egui::Grid::new("work").num_columns(2).spacing(vec2(12.0, 2.0)).show(ui, |ui| {
        ui.label(RichText::new("Start").font(theme::body(12.0)).color(TEXT2));
        if hot_value(ui, "wstart", &mut ws, 0.02, 2, " s") {
            comp.set_work(ws, we);
        }
        ui.end_row();
        ui.label(RichText::new("End").font(theme::body(12.0)).color(TEXT2));
        if hot_value(ui, "wend", &mut we, 0.02, 2, " s") {
            comp.set_work(ws, we);
        }
        ui.end_row();
        let (ws, we) = comp.work();
        ui.label(RichText::new("Length").font(theme::body(12.0)).color(TEXT2));
        ui.label(RichText::new(format!("{:.2} s · {} frames", we - ws, ((we - ws) * comp.fps).round())).font(theme::mono(12.0)).color(TEXT));
        ui.end_row();
    });
    ui.label(RichText::new("Export renders only this range. B / N set it at the playhead").font(theme::body(11.0)).color(MUTED));
    ui.add_space(8.0);
    ui.label(RichText::new("Select a layer to see its properties  ·  Ctrl K for all settings").font(theme::body(11.0)).color(MUTED));
}

// ---------------------------------------------------------------- Effects & Presets, Effect Controls

/// AE Effects & Presets: search, categories, drag an effect onto a layer (viewer or timeline) or
/// double-click it to add it to the selected layers.
fn effect_library(ui: &mut egui::Ui, doc: &mut Doc) {
    use km_core::fx::EffectKind;
    let qid = ui.make_persistent_id("fx_search");
    let mut q: String = ui.data(|d| d.get_temp(qid)).unwrap_or_default();
    let search = ui.add(egui::TextEdit::singleline(&mut q).hint_text("Search effects  (Ctrl F)").desired_width(f32::INFINITY).font(theme::body(12.0)));
    // Ctrl+F: jump here and select what was typed before
    if ui.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("fx_search_focus"))).unwrap_or(false) {
        search.request_focus();
        if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), search.id) {
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(q.chars().count()))));
            st.store(ui.ctx(), search.id);
        }
    }
    ui.data_mut(|d| d.insert_temp(qid, q.clone()));
    let ql = q.trim().to_lowercase();
    let matches = |k: EffectKind| ql.is_empty() || k.name().to_lowercase().contains(&ql) || k.category().to_lowercase().contains(&ql) || k.about().to_lowercase().contains(&ql);
    ui.add_space(4.0);
    let mut cat = "";
    let mut open = true;
    let mut add: Option<EffectKind> = None;
    for kind in EffectKind::ALL.into_iter().filter(|k| matches(*k)) {
        if kind.category() != cat {
            cat = kind.category();
            let oid = ui.make_persistent_id(("fx_cat", cat));
            open = ui.data(|d| d.get_temp::<bool>(oid)).unwrap_or(true) || !ql.is_empty();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if twirl(ui, open).clicked() {
                    ui.data_mut(|d| d.insert_temp(oid, !open));
                }
                if ui.add(egui::Label::new(RichText::new(cat).font(theme::medium(12.0)).color(TEXT2)).sense(Sense::click())).clicked() {
                    ui.data_mut(|d| d.insert_temp(oid, !open));
                }
            });
        }
        if !open {
            continue;
        }
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
        if resp.hovered() || resp.dragged() {
            ui.painter().rect_filled(r, 2.0, RAISED);
        }
        let chip = Rect::from_min_size(r.min + vec2(18.0, 3.0), vec2(18.0, ROW - 6.0));
        ui.painter().rect_stroke(chip, 2.0, Stroke::new(1.0, MUTED), StrokeKind::Inside);
        ui.painter().text(chip.center(), Align2::CENTER_CENTER, "fx", theme::mono(10.0), TEXT2);
        ui.painter().text(chip.right_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, kind.name(), theme::body(12.0), TEXT);
        resp.dnd_set_drag_payload(km_core::fx::FxItem { kind, preset: None });
        if resp.dragged() {
            // a label that follows the mouse while dragging
            if let Some(p) = ui.input(|i| i.pointer.hover_pos()) {
                egui::Area::new(ui.make_persistent_id("fx_drag_ghost")).fixed_pos(p + vec2(12.0, 8.0)).order(egui::Order::Tooltip).show(ui.ctx(), |ui| {
                    Frame::popup(ui.style()).show(ui, |ui| {
                        ui.label(RichText::new(format!("fx  {}", kind.name())).font(theme::body(12.0)).color(TEXT));
                    });
                });
            }
        }
        if resp.double_clicked() {
            add = Some(kind);
        }
        resp.on_hover_text(kind.about());
    }
    // presets: an effect with its values already set (Wiggle rotation, …)
    let mut add_item: Option<km_core::fx::FxItem> = add.map(|kind| km_core::fx::FxItem { kind, preset: None });
    let presets: Vec<(usize, &str, EffectKind)> = km_core::fx::PRESETS.iter().enumerate().filter(|(_, (n, k, _))| ql.is_empty() || n.to_lowercase().contains(&ql) || k.name().to_lowercase().contains(&ql)).map(|(i, (n, k, _))| (i, *n, *k)).collect();
    if !presets.is_empty() {
        let oid = ui.make_persistent_id(("fx_cat", "Presets"));
        let open = ui.data(|d| d.get_temp::<bool>(oid)).unwrap_or(true) || !ql.is_empty();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if twirl(ui, open).clicked() {
                ui.data_mut(|d| d.insert_temp(oid, !open));
            }
            ui.label(RichText::new("Presets").font(theme::medium(12.0)).color(TEXT2));
        });
        if open {
            for (i, name, kind) in presets {
                let item = km_core::fx::FxItem { kind, preset: Some(i) };
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
                if resp.hovered() || resp.dragged() {
                    ui.painter().rect_filled(r, 2.0, RAISED);
                }
                let chip = Rect::from_min_size(r.min + vec2(18.0, 3.0), vec2(18.0, ROW - 6.0));
                ui.painter().rect_filled(chip, 2.0, theme::SELECTED);
                ui.painter().text(chip.center(), Align2::CENTER_CENTER, "fx", theme::mono(10.0), theme::BRAND_TEXT);
                ui.painter().text(chip.right_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, name, theme::body(12.0), TEXT);
                resp.dnd_set_drag_payload(item);
                if resp.double_clicked() {
                    add_item = Some(item);
                }
                resp.on_hover_text(format!("{} with these values set: drag onto a layer or double-click", kind.name()));
            }
        }
    }
    if let Some(item) = add_item {
        let ids = doc.selection();
        for l in doc.project.comp_mut().layers.iter_mut().filter(|l| ids.contains(&l.id)) {
            l.effects.push(item.effect());
        }
    }
    // transitions: keyframes at the selected layers' start (In) or end (Out)
    let styles: Vec<(usize, &str)> = km_core::transition::STYLES.iter().copied().enumerate().filter(|(_, n)| ql.is_empty() || n.to_lowercase().contains(&ql) || "transition".contains(&ql)).collect();
    if !styles.is_empty() {
        let oid = ui.make_persistent_id(("fx_cat", "Transitions"));
        let open = ui.data(|d| d.get_temp::<bool>(oid)).unwrap_or(true) || !ql.is_empty();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if twirl(ui, open).clicked() {
                ui.data_mut(|d| d.insert_temp(oid, !open));
            }
            ui.label(RichText::new("Transitions").font(theme::medium(12.0)).color(TEXT2));
        });
        let mut apply: Option<(usize, bool)> = None;
        if open {
            for (i, name) in styles {
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    ui.label(RichText::new(name).font(theme::body(12.0)).color(TEXT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Out").on_hover_text(format!("{name} on the end of the selected layers")).clicked() {
                            apply = Some((i, true));
                        }
                        if ui.small_button("In").on_hover_text(format!("{name} on the start of the selected layers")).clicked() {
                            apply = Some((i, false));
                        }
                    });
                });
            }
        }
        if let Some((style, out)) = apply {
            let ids = doc.selection();
            let c = doc.project.comp_mut();
            let (fps, cw, ch) = (c.fps, c.width as f64, c.height as f64);
            for l in c.layers.iter_mut().filter(|l| ids.contains(&l.id)) {
                km_core::transition::apply(l, style, out, fps, cw, ch);
            }
        }
    }
    ui.add_space(8.0);
    ui.label(RichText::new("Drag onto a layer in the viewer or timeline, or double-click to add to the selected layers").font(theme::body(11.0)).color(MUTED));
}

/// AE Effect Controls: only the selected layer's effects (and sliders), with keyframes.
fn effect_controls(ui: &mut egui::Ui, doc: &mut Doc, easy: bool) {
    let Some(id) = doc.selected else {
        ui.label(RichText::new("Select a layer to see its effects").font(theme::body(12.0)).color(MUTED));
        return;
    };
    let fps = doc.project.comp().fps;
    let t = (doc.time * fps).round() / fps;
    let sound = doc.project.comp().layers.iter().find(|l| l.id == id).is_some_and(|l| has_sound(l, &doc.project.media));
    let mut graph_sel = doc.graph_prop;
    let graph_before = graph_sel;
    let mut jump = None;
    let Some(layer) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == id) else { return };
    let rows: Vec<(usize, Extra)> = extras(layer, sound).into_iter().enumerate().map(|(i, e)| (GROUPS.len() + i, e)).collect();
    let mut any = false;
    for (g, e) in rows {
        if !matches!(e, Extra::Slider(_) | Extra::EffectHeader(_) | Extra::EffectParam(..)) || row_hidden(ui, layer, sound, g) {
            continue;
        }
        any = true;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if let Some(tj) = group_row(ui, layer, sound, g, t, easy, &mut graph_sel, 96.0) {
                jump = Some(tj);
            }
        });
    }
    if !any {
        ui.label(RichText::new("No effects yet. Drag one in from Effects & Presets").font(theme::body(12.0)).color(MUTED));
    }
    ui.add_space(4.0);
    ui.menu_button(RichText::new("Add effect").font(theme::body(12.0)).color(widgets::hot_color()), |ui| {
        if let Some(kind) = pick_effect(ui, true) {
            layer.effects.push(km_core::fx::Effect::new(kind));
        }
    });
    if graph_sel != graph_before {
        doc.graph_prop = graph_sel;
    }
    if let Some(tj) = jump {
        doc.time = tj;
    }
}

// ---------------------------------------------------------------- Audio panel (AE: Window > Audio)

/// dB range of the meter and the faders, top to bottom (AE's Audio panel: +12 to -48).
const DB_TOP: f64 = 12.0;
const DB_BOTTOM: f64 = -48.0;

fn db_y(db: f64, r: Rect) -> f32 {
    let k = ((DB_TOP - db) / (DB_TOP - DB_BOTTOM)).clamp(0.0, 1.0) as f32;
    r.min.y + k * r.height()
}

/// Vertical level fader. Drag to change (Shift: fine), double-click for 0 dB.
fn fader(ui: &mut egui::Ui, salt: usize, rect: Rect, db: &mut f64) -> bool {
    let resp = ui.interact(rect.expand2(vec2(4.0, 6.0)), ui.make_persistent_id(("fader", salt)), Sense::click_and_drag());
    let mut changed = false;
    if resp.dragged() {
        let per_px = (DB_TOP - DB_BOTTOM) / rect.height() as f64 * if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
        *db = (*db - resp.drag_delta().y as f64 * per_px).clamp(DB_BOTTOM - 48.0, DB_TOP);
        changed = true;
    }
    if resp.double_clicked() {
        *db = 0.0;
        changed = true;
    }
    let p = ui.painter();
    p.vline(rect.center().x, rect.y_range(), Stroke::new(2.0, RAISED));
    let y = db_y(*db, rect);
    p.vline(rect.center().x, y..=db_y(DB_BOTTOM, rect), Stroke::new(2.0, BRAND_LINE));
    let knob = Rect::from_center_size(pos2(rect.center().x, y), vec2(16.0, 7.0));
    let hot = resp.hovered() || resp.dragged();
    p.rect_filled(knob, 2.0, if hot { TEXT } else { TEXT2 });
    p.hline(knob.x_range(), y, Stroke::new(1.0, DEEP));
    resp.on_hover_cursor(egui::CursorIcon::ResizeVertical).on_hover_text("Drag to change (Shift: fine), double-click for 0 dB");
    changed
}

fn audio_panel(ui: &mut egui::Ui, doc: &mut Doc, peak: [f32; 2]) {
    // meter: jumps up at once, falls back at ~24 dB a second like AE's
    let meter_id = ui.make_persistent_id("audio_meter");
    let dt = ui.input(|i| i.stable_dt).min(0.1);
    let mut shown: [f32; 2] = ui.data(|d| d.get_temp(meter_id)).unwrap_or_default();
    for ch in 0..2 {
        let fall = shown[ch] * 10f32.powf(-24.0 * dt / 20.0);
        shown[ch] = peak[ch].max(fall);
        if shown[ch] < 1e-4 {
            shown[ch] = 0.0;
        }
    }
    ui.data_mut(|d| d.insert_temp(meter_id, shown));
    if shown.iter().any(|v| *v > 0.0) {
        ui.ctx().request_repaint();
    }

    let t = doc.time;
    let media = doc.project.media.clone();
    let ids: Vec<Uuid> = doc.selection().into_iter().filter(|id| doc.project.comp().layers.iter().any(|l| l.id == *id && has_sound(l, &media))).collect();
    let link_id = ui.make_persistent_id("audio_link");
    let mut linked = ui.data(|d| d.get_temp::<bool>(link_id)).unwrap_or(true);
    let first = ids.first().and_then(|id| doc.project.comp().layers.iter().find(|l| l.id == *id)).map(|l| (l.name.clone(), [l.audio_levels[0].value_at(t), l.audio_levels[1].value_at(t)]));

    let h = (ui.available_height() - 70.0).clamp(90.0, 260.0);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width().min(230.0), h + 24.0), Sense::hover());
    // meter/fader column, with room under it for the L / R labels
    let col = Rect::from_min_max(area.min + vec2(0.0, 6.0), area.max - vec2(0.0, 18.0));
    let p = ui.painter().clone();
    // dB scale
    let scale_x = col.min.x + 24.0;
    for db in [12.0, 6.0, 0.0, -6.0, -12.0, -24.0, -36.0, -48.0] {
        let y = db_y(db, col);
        p.text(pos2(scale_x, y), Align2::RIGHT_CENTER, format!("{db:.0}"), theme::mono(9.0), if db == 0.0 { TEXT2 } else { MUTED });
        p.hline(scale_x + 3.0..=scale_x + 6.0, y, Stroke::new(1.0, MUTED));
    }
    // meter bars: green, amber above -6 dB, red above 0 dB
    for (ch, v) in shown.iter().enumerate() {
        let bar = Rect::from_min_size(pos2(scale_x + 10.0 + ch as f32 * 12.0, col.min.y), vec2(9.0, col.height()));
        p.rect_filled(bar, 1.0, DEEP);
        if *v > 0.0 {
            let db = 20.0 * (*v as f64).log10();
            let segs = [(DB_BOTTOM, -6.0, Color32::from_rgb(0x3C, 0xC8, 0x6E)), (-6.0, 0.0, theme::AMBER), (0.0, DB_TOP, theme::RED)];
            for (lo, hi, c) in segs {
                if db > lo {
                    let r = Rect::from_x_y_ranges(bar.x_range(), db_y(db.min(hi), bar)..=db_y(lo, bar));
                    p.rect_filled(r, 0.0, c);
                }
            }
        }
        p.text(pos2(bar.center().x, area.max.y), Align2::CENTER_BOTTOM, ["L", "R"][ch], theme::body(10.0), MUTED);
    }
    // faders for the selected layers' Audio Levels
    let fx = scale_x + 10.0 + 24.0 + 28.0;
    let mut new_levels = None;
    if let Some((_, mut lv)) = first.clone() {
        for ch in 0..2 {
            let r = Rect::from_min_size(pos2(fx + ch as f32 * 34.0, col.min.y), vec2(16.0, col.height()));
            let before = lv[ch];
            if fader(ui, ch, r, &mut lv[ch]) {
                if linked {
                    let d = lv[ch] - before;
                    lv[1 - ch] = (lv[1 - ch] + d).clamp(DB_BOTTOM - 48.0, DB_TOP);
                }
                new_levels = Some(lv);
            }
            p.text(pos2(r.center().x, area.max.y), Align2::CENTER_BOTTOM, ["L", "R"][ch], theme::body(10.0), MUTED);
        }
    }

    match first {
        None => {
            ui.label(RichText::new("Select a layer with sound to set its levels").font(theme::body(12.0)).color(MUTED));
        }
        Some((name, mut lv)) => {
            ui.label(RichText::new(if ids.len() > 1 { format!("Audio Levels · {} layers", ids.len()) } else { format!("Audio Levels · {name}") }).font(theme::body(11.0)).color(TEXT2));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (ch, label) in ["L", "R"].into_iter().enumerate() {
                    ui.label(RichText::new(label).font(theme::body(11.0)).color(MUTED));
                    let before = lv[ch];
                    if hot_value(ui, ("alv", ch), &mut lv[ch], 0.1, 1, " dB") {
                        if linked {
                            lv[1 - ch] += lv[ch] - before;
                        }
                        new_levels = Some(lv);
                    }
                }
                let chain = icon_button(ui, linked, if linked { "Left and right move together (click to unlink)" } else { "Left and right move apart (click to link)" }, |p, r, c| {
                    let a = Rect::from_center_size(r.center() - vec2(2.5, 0.0), vec2(7.0, 5.0));
                    let b = Rect::from_center_size(r.center() + vec2(2.5, 0.0), vec2(7.0, 5.0));
                    p.rect_stroke(a, 2.5, Stroke::new(1.2, c), StrokeKind::Inside);
                    p.rect_stroke(b, 2.5, Stroke::new(1.2, c), StrokeKind::Inside);
                });
                if chain.clicked() {
                    linked = !linked;
                    ui.data_mut(|d| d.insert_temp(link_id, linked));
                }
            });
        }
    }
    // write back to every selected layer with sound (keyframes when its stopwatch is on, like AE)
    if let Some(lv) = new_levels {
        for l in doc.project.comp_mut().layers.iter_mut().filter(|l| ids.contains(&l.id)) {
            for ch in 0..2 {
                l.audio_levels[ch].set_at(t, lv[ch].clamp(DB_BOTTOM - 48.0, DB_TOP));
            }
        }
    }
}

// ---------------------------------------------------------------- Timeline + graph editor

fn timecode(t: f64, fps: f64) -> String {
    let frames = (t * fps).round() as u64;
    let f = fps.round().max(1.0) as u64;
    let secs = frames / f;
    format!("{}:{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60, frames % f)
}

enum RowKind {
    Layer,
    Group(usize),
}

/// A timeline keyframe drag: the time grabbed, how far the keys have moved so far, and the motion
/// path points riding along (layer, their indices).
type KeyDrag = (f64, f64, Vec<(Uuid, Vec<usize>)>);

fn key_drag_id() -> egui::Id {
    egui::Id::unique("key_drag")
}

/// The (layer, row) pairs that have picked keys, each once, with whether the layer has sound.
fn picked_rows(doc: &Doc, sel: &[(Uuid, usize, f64)]) -> Vec<(Uuid, usize, bool)> {
    let mut out: Vec<(Uuid, usize, bool)> = Vec::new();
    for (l, g, _) in sel {
        if !out.iter().any(|(ol, og, _)| ol == l && og == g)
            && let Some(layer) = doc.project.comp().layers.iter().find(|x| x.id == *l)
        {
            out.push((*l, *g, has_sound(layer, &doc.project.media)));
        }
    }
    out
}

/// Position rows also move the motion path's points at those times.
fn moves_path(l: &Layer, sound: bool, g: usize) -> bool {
    g == 0 || matches!(extra_at(l, sound, g), Some(Extra::Three(0)))
}

/// Flag the picked keys as moving; returns the motion path points that go with them.
fn start_key_drag(doc: &mut Doc) -> Vec<(Uuid, Vec<usize>)> {
    let sel = doc.key_sel.clone();
    let rows = picked_rows(doc, &sel);
    let mut spatial: Vec<(Uuid, Vec<usize>)> = Vec::new();
    for (lid, g, sound) in rows {
        let times: Vec<f64> = sel.iter().filter(|(l, gg, _)| *l == lid && *gg == g).map(|s| s.2).collect();
        let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|x| x.id == lid) else { continue };
        if moves_path(l, sound, g) {
            let idx: Vec<usize> = l.transform.spatial.iter().enumerate().filter(|(_, sp)| times.iter().any(|t| (sp.t - t).abs() < KEY_EPS)).map(|(i, _)| i).collect();
            spatial.push((lid, idx));
        }
        for p in group_props(l, sound, g) {
            for k in p.keys.iter_mut().filter(|k| times.iter().any(|t| (k.t - t).abs() < KEY_EPS)) {
                k.moving = true;
            }
        }
    }
    spatial
}

/// Slide every moving key (and its path points) by `step` seconds, keeping the lists in time order.
fn move_picked_keys(doc: &mut Doc, step: f64, spatial: &[(Uuid, Vec<usize>)]) {
    for (lid, g, sound) in picked_rows(doc, &doc.key_sel) {
        let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|x| x.id == lid) else { continue };
        for p in group_props(l, sound, g) {
            p.keys.iter_mut().filter(|k| k.moving).for_each(|k| k.t += step);
            p.keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        }
    }
    for (lid, idx) in spatial {
        if let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|x| x.id == *lid) {
            for &i in idx {
                if let Some(sp) = l.transform.spatial.get_mut(i) {
                    sp.t += step;
                }
            }
        }
    }
    for s in doc.key_sel.iter_mut() {
        s.2 += step;
    }
}

/// Drop: a moved key replaces a key that was already where it landed (AE), then nothing is moving.
fn end_key_drag(doc: &mut Doc, spatial: &[(Uuid, Vec<usize>)]) {
    for (lid, g, sound) in picked_rows(doc, &doc.key_sel) {
        let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|x| x.id == lid) else { continue };
        for p in group_props(l, sound, g) {
            let landed: Vec<f64> = p.keys.iter().filter(|k| k.moving).map(|k| k.t).collect();
            p.keys.retain(|k| k.moving || !landed.iter().any(|t| (k.t - t).abs() < KEY_EPS));
            p.keys.iter_mut().for_each(|k| k.moving = false);
        }
    }
    for (lid, idx) in spatial {
        if let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|x| x.id == *lid) {
            let landed: Vec<f64> = idx.iter().filter_map(|&i| l.transform.spatial.get(i).map(|sp| sp.t)).collect();
            let mut i = 0;
            l.transform.spatial.retain(|sp| {
                let keep = idx.contains(&i) || !landed.iter().any(|t| (sp.t - t).abs() < KEY_EPS);
                i += 1;
                keep
            });
            l.transform.spatial.sort_by(|a, b| a.t.total_cmp(&b.t));
        }
    }
}

/// Delete the keyframes picked in the timeline. Returns false when none were picked.
fn delete_picked_keys(doc: &mut Doc) -> bool {
    if doc.key_sel.is_empty() {
        return false;
    }
    let sel = std::mem::take(&mut doc.key_sel);
    for (lid, g, sound) in picked_rows(doc, &sel) {
        let times: Vec<f64> = sel.iter().filter(|(l, gg, _)| *l == lid && *gg == g).map(|s| s.2).collect();
        let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|x| x.id == lid) else { continue };
        if moves_path(l, sound, g) {
            l.transform.spatial.retain(|sp| !times.iter().any(|t| (sp.t - t).abs() < KEY_EPS));
        }
        for p in group_props(l, sound, g) {
            p.keys.retain(|k| !times.iter().any(|t| (k.t - t).abs() < KEY_EPS));
        }
    }
    true
}

/// A layer's twirl (open in the timeline); global so U can open and close it from anywhere.
fn twirl_id(id: Uuid) -> egui::Id {
    egui::Id::unique(("twirl", id))
}

/// U: open the selected layers (every layer when none is); pressing it again closes them fully.
/// Layers with keyframes open on what is animated (AE's U), the rest show everything.
fn toggle_reveal(ctx: &egui::Context, doc: &mut Doc) {
    let sel = doc.selection();
    let targets: Vec<Uuid> = if sel.is_empty() { doc.project.comp().layers.iter().map(|l| l.id).collect() } else { sel };
    let open = |id: &Uuid| doc.revealed.contains(id) || ctx.data(|d| d.get_temp::<bool>(twirl_id(*id))).unwrap_or(false);
    if targets.iter().all(open) {
        doc.revealed.retain(|id| !targets.contains(id));
        ctx.data_mut(|d| targets.iter().for_each(|id| { d.insert_temp(twirl_id(*id), false); }));
    } else {
        for id in targets {
            if !doc.revealed.contains(&id) {
                doc.revealed.push(id);
            }
        }
    }
}

fn timeline(ui: &mut egui::Ui, doc: &mut Doc, easy: bool, peaks: &Peaks, cached: &[i64], on_disk: &[i64]) {
    let comp = doc.project.comp().clone();
    let whole = ui.available_rect_before_wrap();
    ui.allocate_rect(whole, Sense::hover());
    // the graph editor opens under the layers (both at once), sharing their time ruler
    let graph_area = doc.show_graph.then(|| whole.with_min_y(whole.center().y + 2.0));
    let full = if doc.show_graph { whole.with_max_y(whole.center().y - 2.0) } else { whole };
    let head = Rect::from_min_size(full.min, vec2(full.width(), HEAD));
    // the layer columns: drag their right edge to resize; narrower than the content scrolls sideways
    let cols_w_id = ui.make_persistent_id("tl_cols_w");
    let cols_w = ui.data(|d| d.get_temp::<f32>(cols_w_id)).unwrap_or(COLS_W).clamp(160.0, (full.width() - 160.0).max(160.0));
    let cols = Rect::from_min_max(pos2(full.min.x, head.max.y), pos2(full.min.x + cols_w, full.max.y));
    let content_w = COLS_W.max(cols_w);
    let hscroll_id = ui.make_persistent_id("tl_hscroll");
    let mut hscroll = ui.data(|d| d.get_temp::<f32>(hscroll_id)).unwrap_or(0.0);
    if ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| cols.contains(p)) {
        // Shift+wheel or a sideways trackpad swipe
        hscroll -= ui.input(|i| if i.modifiers.shift { i.smooth_scroll_delta().y + i.smooth_scroll_delta().x } else { i.smooth_scroll_delta().x });
    }
    let hscroll = hscroll.clamp(0.0, (content_w - cols_w).max(0.0));
    ui.data_mut(|d| d.insert_temp(hscroll_id, hscroll));
    let split = ui.interact(Rect::from_x_y_ranges(cols.max.x - 3.0..=cols.max.x + 3.0, cols.y_range()), ui.make_persistent_id("tl_cols_split"), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeColumn);
    if split.dragged_by(egui::PointerButton::Primary) {
        ui.data_mut(|d| d.insert_temp(cols_w_id, cols_w + split.drag_delta().x));
    }
    let lanes = Rect::from_min_max(pos2(cols.max.x + 1.0, head.max.y), full.max);
    let p = ui.painter_at(full);
    p.hline(full.x_range(), head.max.y, Stroke::new(1.0, DEEP));
    p.vline(cols.max.x, cols.y_range(), Stroke::new(1.0, DEEP));

    // header: current time in blue like AE, play, graph editor toggle
    let mut head_ui = ui.new_child(egui::UiBuilder::new().max_rect(head.shrink2(vec2(10.0, 2.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    head_ui.label(RichText::new(timecode(doc.time, comp.fps)).font(theme::mono(16.0)).color(widgets::hot_color()));
    head_ui.label(RichText::new(format!("{} fps", comp.fps)).font(theme::mono(10.0)).color(MUTED));
    head_ui.add_space(16.0);
    let playing = doc.playing;
    let play = icon_button(&mut head_ui, playing, "Play / pause (Space)", |p, r, c| {
        if playing {
            p.rect_filled(Rect::from_min_size(r.min + vec2(1.0, 0.0), vec2(3.0, r.height())), 0.0, c);
            p.rect_filled(Rect::from_min_size(r.min + vec2(7.0, 0.0), vec2(3.0, r.height())), 0.0, c);
        } else {
            p.add(Shape::convex_polygon(vec![r.left_top() + vec2(1.0, 0.0), r.left_bottom() + vec2(1.0, 0.0), r.right_center()], c, Stroke::NONE));
        }
    });
    if play.clicked() {
        doc.playing = !doc.playing;
    }
    let show_graph = doc.show_graph;
    head_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let g = icon_button(ui, show_graph, "Graph editor (Shift F3)", |p, r, c| {
            p.rect_stroke(r, 1.0, Stroke::new(1.0, c), StrokeKind::Inside);
            p.add(Shape::line(vec![r.left_bottom() + vec2(2.0, -2.0), r.center() + vec2(-1.0, 2.0), r.center() + vec2(1.0, -2.0), r.right_top() + vec2(-2.0, 2.0)], Stroke::new(1.2, c)));
        });
        if g.clicked() {
            doc.show_graph = !doc.show_graph;
        }
        // AE's U: open the selected layers on what is animated; again closes them
        let sel = doc.selection();
        let open = |id: &Uuid| doc.revealed.contains(id) || ui.data(|d| d.get_temp::<bool>(twirl_id(*id))).unwrap_or(false);
        let u_on = if sel.is_empty() { doc.project.comp().layers.iter().any(|l| open(&l.id)) } else { sel.iter().all(open) };
        let u = icon_button(ui, u_on, "Open the selected layers (or all): keyframed ones on what is animated, the rest fully. Again closes them (U)", |p, r, c| {
            p.text(r.center(), Align2::CENTER_CENTER, "U", theme::medium(13.0), c);
        });
        if u.clicked() {
            toggle_reveal(ui.ctx(), doc);
        }
        let tip = if doc.selection().is_empty() { "Add or remove a comp marker at the playhead (M)" } else { "Add or remove a marker on the selected layers at the playhead (M)" };
        let mk = icon_button(ui, false, tip, |p, r, c| {
            let r = r.shrink(1.0);
            p.add(Shape::convex_polygon(vec![r.left_top(), r.right_top(), r.right_center() + vec2(0.0, 1.0), r.center_bottom(), r.left_center() + vec2(0.0, 1.0)], Color32::TRANSPARENT, Stroke::new(1.2, c)));
        });
        if mk.clicked() {
            add_marker(doc);
        }
    });

    // column header
    let colhead = Rect::from_min_size(cols.min, vec2(cols_w, RULER));
    p.rect_filled(colhead, 0.0, PANEL);
    let hp = ui.painter_at(colhead);
    let hx = colhead.min.x - hscroll;
    hp.text(pos2(hx + NUM_X, colhead.center().y), Align2::RIGHT_CENTER, "#", theme::body(11.0), MUTED);
    // "Parent" sits over the pick-whip: names end 92 px before the row's right edge
    for (x, label) in [(NAME_X, "Layer name"), (content_w - 88.0, "Parent")] {
        hp.text(pos2(hx + x, colhead.center().y), Align2::LEFT_CENTER, label, theme::body(11.0), MUTED);
    }
    p.hline(colhead.x_range(), colhead.max.y, Stroke::new(1.0, DEEP));

    // rows: every layer, and its transform properties when twirled open (open by default if animated)
    let mut rows: Vec<(Uuid, RowKind)> = Vec::new();
    // a closed Group hides the layers inside it
    let collapsed = |gid: Uuid| ui.data(|d| d.get_temp::<bool>(ui.make_persistent_id(("gcollapse", gid)))).unwrap_or(false);
    let hidden_by_group = |id: Uuid| {
        let mut cur = comp.layers.iter().find(|l| l.id == id).and_then(|l| l.parent);
        let mut n = 0;
        while let Some(p) = cur {
            let Some(pl) = comp.layers.iter().find(|l| l.id == p) else { break };
            if matches!(pl.kind, LayerKind::Group) && collapsed(p) {
                return true;
            }
            n += 1;
            if n > 32 {
                break;
            }
            cur = pl.parent;
        }
        false
    };
    // Twirling a layer, an effect or a mask open slides its rows down from under its header like a
    // card, and the rows below move with them; shut, they slide back under. `row_y` is each row's top
    // in the list, `row_clip` the line it is hidden above (its header's bottom) while it slides.
    let mut row_y: Vec<f32> = Vec::new();
    let mut row_clip: Vec<f32> = Vec::new();
    let mut y_end = 0.0f32;
    let mut slides = false;
    {
        let ctx = ui.ctx().clone();
        let mut slide = |key: egui::Id, open: bool| {
            let k = theme::spring_to(&ctx, theme::Part::Rows, key, if open { 1.0 } else { 0.0 }, theme::ROWS).clamp(0.0, 1.0);
            slides |= k > 0.0 && k < 1.0;
            k
        };
        let open_of = |id: (&str, Uuid)| ui.data(|d| d.get_temp::<bool>(egui::Id::unique(id))).unwrap_or(true);
        for layer in &comp.layers {
            if hidden_by_group(layer.id) {
                continue;
            }
            rows.push((layer.id, RowKind::Layer));
            row_y.push(y_end);
            row_clip.push(f32::NEG_INFINITY);
            y_end += ROW;
            let tid = twirl_id(layer.id);
            let sound = has_sound(layer, &doc.project.media);
            let any_animated = || (0..row_count(layer, sound)).any(|g| group_props_ref(layer, sound, g).iter().any(|p| p.animated()));
            let u_mode = doc.revealed.contains(&layer.id) && any_animated();
            let open = doc.revealed.contains(&layer.id) || ui.data(|d| d.get_temp::<bool>(tid)).unwrap_or(false);
            let kl = if u_mode { 1.0 } else { slide(egui::Id::unique(("twirl_anim", layer.id)), open) };
            if kl <= 0.0 {
                continue;
            }
            // the layer's rows, each with how far open its effect or mask is (params slide under their header)
            let mut block: Vec<(usize, Option<(egui::Id, f32)>)> = Vec::new();
            for g in 0..row_count(layer, sound) {
                let section = match extra_at(layer, sound, g) {
                    Some(Extra::EffectParam(e, _)) => layer.effects.get(e).map(|fx| (egui::Id::unique(("fx_slide", fx.id)), open_of(("fx_open", fx.id)))),
                    Some(Extra::MaskParam(m, _)) => layer.masks.get(m).map(|mk| (egui::Id::unique(("mask_slide", mk.id)), open_of(("mask_open", mk.id)))),
                    _ => None,
                };
                if u_mode {
                    // U: what is animated, plus what was added to the layer: effects, masks, sliders, time remap
                    let animated = group_props_ref(layer, sound, g).iter().any(|p| p.animated());
                    let added = matches!(extra_at(layer, sound, g), Some(Extra::EffectHeader(_) | Extra::EffectParam(..) | Extra::MaskHeader(_) | Extra::MaskParam(..) | Extra::Slider(_) | Extra::Remap));
                    if !(animated || added) {
                        continue;
                    }
                }
                let sec = section.map(|(key, o)| (key, slide(key, o)));
                if sec.is_some_and(|(_, k)| k <= 0.0) {
                    continue;
                }
                block.push((g, sec));
            }
            // lay the block out: a section's rows sit under its header, pulled up by what is still shut
            let mut local: Vec<(f32, f32)> = Vec::new(); // (top, hidden above) within the block
            let mut by = 0.0f32;
            let mut j = 0;
            while j < block.len() {
                match block[j].1 {
                    Some((key, k)) => {
                        let n = block[j..].iter().take_while(|b| b.1.is_some_and(|(kk, _)| kk == key)).count();
                        let pull = (1.0 - k) * n as f32 * ROW;
                        for q in 0..n {
                            local.push((by + q as f32 * ROW - pull, by));
                        }
                        by += k * n as f32 * ROW;
                        j += n;
                    }
                    None => {
                        local.push((by, f32::NEG_INFINITY));
                        by += ROW;
                        j += 1;
                    }
                }
            }
            let (head_bottom, pull) = (y_end, (1.0 - kl) * by);
            for ((g, _), (top, clip)) in block.iter().zip(local) {
                rows.push((layer.id, RowKind::Group(*g)));
                row_y.push(head_bottom + top - pull);
                row_clip.push((head_bottom + clip - pull).max(head_bottom));
            }
            y_end += kl * by;
        }
    }
    if slides {
        ui.ctx().request_repaint();
    }
    let body_top = colhead.max.y;
    // vertical scroll: plain wheel over the layer list or the lanes (Shift+wheel pans time, Ctrl+wheel zooms)
    let scroll_id = ui.make_persistent_id("tl_scroll");
    let max_scroll = (y_end + ROW - (full.max.y - body_top)).max(0.0);
    let mut scroll = ui.data(|d| d.get_temp::<f32>(scroll_id)).unwrap_or(0.0);
    if ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| p.y > body_top && (cols.contains(p) || lanes.contains(p))) {
        scroll -= ui.input(|i| if i.modifiers.command || i.modifiers.shift { 0.0 } else { i.smooth_scroll_delta().y });
    }
    let scroll = scroll.clamp(0.0, max_scroll);
    ui.data_mut(|d| d.insert_temp(scroll_id, scroll));
    let row_top = |i: usize| body_top - scroll + row_y[i];
    // a sliding row shows only below its header
    let row_shown = |i: usize, r: Rect| r.with_min_y(r.min.y.max(body_top - scroll + row_clip[i]));
    let cols_body = cols.with_min_y(body_top);
    let mut jump = None;
    let mut graph_sel = doc.graph_prop;
    let graph_before = graph_sel; // a menu may also set it this frame
    let label_idx = |id: Uuid| comp.layers.iter().position(|l| l.id == id).unwrap_or(0);
    let t = comp.snap(doc.time);
    let doc_media = doc.project.media.clone();
    let mut layer_rows: Vec<(Uuid, Rect)> = Vec::new();
    let reorder_id = ui.make_persistent_id("reorder_drag");
    let whip_id = ui.make_persistent_id("pick_whip");
    let mut reorder_drop: Option<Uuid> = None;
    let mut whip_drop: Option<Uuid> = None;
    for (i, (id, kind)) in rows.iter().enumerate() {
        let r = Rect::from_min_size(pos2(cols.min.x - hscroll, row_top(i)), vec2(content_w, ROW));
        if matches!(kind, RowKind::Layer) {
            layer_rows.push((*id, r.intersect(cols)));
        }
        // rows scrolled out of view: still listed above as drop targets, but not drawn
        if r.max.y <= body_top || r.min.y > cols.max.y {
            continue;
        }
        let selected = doc.is_selected(*id);
        let li = label_idx(*id);
        let Some(layer) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == *id) else { continue };
        let vis = row_shown(i, r).intersect(cols_body);
        if vis.height() <= 0.0 {
            continue;
        }
        let mut row_ui = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)));
        row_ui.spacing_mut().item_spacing.x = 4.0;
        row_ui.set_clip_rect(vis);
        match kind {
            RowKind::Layer => {
                if selected {
                    row_ui.painter().rect_filled(r, 0.0, RAISED);
                }
                row_ui.add_space(2.0);
                let visible = layer.visible;
                // a switched eye or speaker pops a little and settles
                let k_eye = theme::pop(ui.ctx(), egui::Id::unique(("eye_pop", *id)), visible);
                let eye = icon_button(&mut row_ui, false, if visible { "Hide layer" } else { "Show layer" }, |p, rr, c| widgets::eye_icon(p, theme::scaled(rr, k_eye), c, visible));
                if eye.clicked() {
                    layer.visible = !layer.visible;
                }
                // speaker switch only on layers that carry sound
                let has_sound = matches!(layer.kind, LayerKind::Media { media } if comp.media_has_audio(&doc_media, media));
                if has_sound {
                    let on = layer.audio_on;
                    let k_sp = theme::pop(ui.ctx(), egui::Id::unique(("speaker_pop", *id)), on);
                    let sp = icon_button(&mut row_ui, false, if on { "Mute this layer's sound" } else { "Turn this layer's sound on" }, |p, rr, c| widgets::speaker_icon(p, theme::scaled(rr, k_sp), c, on));
                    if sp.clicked() {
                        layer.audio_on = !layer.audio_on;
                    }
                } else {
                    // empty slot the same size as the speaker button (incl. spacing) so every column lines up
                    row_ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                }
                let tid = twirl_id(*id);
                let revealed = doc.revealed.contains(id);
                let open = revealed || ui.data(|d| d.get_temp::<bool>(tid)).unwrap_or(false);
                if twirl(&mut row_ui, open).clicked() {
                    // closing a U-opened layer closes it for good
                    doc.revealed.retain(|r| r != id);
                    ui.data_mut(|d| d.insert_temp(tid, !open));
                }
                let (chip, _) = row_ui.allocate_exact_size(vec2(10.0, ROW), Sense::hover());
                row_ui.painter().rect_filled(Rect::from_center_size(chip.center(), vec2(9.0, 9.0)), 1.0, LABELS[layer.label_index() % LABELS.len()]);
                // fixed-width number column: "9" and "10" must not push the names sideways
                let (num, _) = row_ui.allocate_exact_size(vec2(NUM_W, ROW), Sense::hover());
                row_ui.painter().text(num.right_center(), Align2::RIGHT_CENTER, format!("{}", li + 1), theme::mono(11.0), MUTED);
                let depth = km_core::rig::group_depth(&comp, *id);
                row_ui.add_space(depth as f32 * 12.0);
                let kind_now = layer.kind.clone();
                let layer_name = layer.name.clone();
                let layer_parent = layer.parent;
                // kind slot: same width on every layer (folder for groups, red box for nulls, empty otherwise)
                let (slot, slot_resp) = row_ui.allocate_exact_size(vec2(KIND_W, ROW), if matches!(kind_now, LayerKind::Group) { Sense::click() } else { Sense::hover() });
                if matches!(kind_now, LayerKind::Group) {
                    let cid = ui.make_persistent_id(("gcollapse", *id));
                    let closed = ui.data(|d| d.get_temp::<bool>(cid)).unwrap_or(false);
                    let c = if slot_resp.hovered() { TEXT } else { TEXT2 };
                    let r = Rect::from_center_size(slot.center() + vec2(0.0, 1.0), vec2(12.0, 9.0));
                    let p = row_ui.painter();
                    p.rect_stroke(r, 1.0, Stroke::new(1.1, c), StrokeKind::Inside);
                    p.hline(r.min.x..=r.min.x + r.width() * 0.45, r.min.y - 1.5, Stroke::new(1.1, c));
                    if !closed {
                        p.hline(r.x_range(), r.min.y + 3.0, Stroke::new(1.1, c));
                    }
                    if slot_resp.on_hover_text(if closed { "Show the layers in this group" } else { "Hide the layers in this group" }).clicked() {
                        ui.data_mut(|d| d.insert_temp(cid, !closed));
                    }
                } else if matches!(kind_now, LayerKind::Null) {
                    let b = Rect::from_center_size(slot.center(), vec2(9.0, 9.0));
                    row_ui.painter().rect_stroke(b, 0.0, Stroke::new(1.0, Color32::from_rgb(0xD9, 0x5B, 0x5B)), StrokeKind::Inside);
                }
                // name: click selects, drag up or down reorders the stack (all selected layers move together)
                let name_w = (r.max.x - 92.0 - row_ui.cursor().min.x).max(40.0);
                let (nr, nresp) = row_ui.allocate_exact_size(vec2(name_w, ROW), Sense::click_and_drag());
                // renaming: a text box in place of the name (double-click, Enter, or right-click › Rename)
                let renaming = ui.data(|d| d.get_temp::<Option<(Uuid, String)>>(rename_id())).flatten().filter(|(rid, _)| rid == id);
                if let Some((_, mut text)) = renaming {
                    let te = row_ui.put(nr.shrink2(vec2(0.0, 1.0)), egui::TextEdit::singleline(&mut text).font(theme::medium(12.0)).margin(vec2(4.0, 0.0)));
                    if !te.has_focus() && !te.lost_focus() {
                        te.request_focus();
                    }
                    let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
                    if esc {
                        ui.data_mut(|d| d.insert_temp::<Option<(Uuid, String)>>(rename_id(), None));
                    } else if enter || te.lost_focus() {
                        let name = text.trim().to_owned();
                        if !name.is_empty()
                            && let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == *id)
                        {
                            l.name = name;
                        }
                        ui.data_mut(|d| d.insert_temp::<Option<(Uuid, String)>>(rename_id(), None));
                    } else {
                        ui.data_mut(|d| d.insert_temp(rename_id(), Some((*id, text))));
                    }
                } else {
                    // clipped to its column so long names don't run under the pick-whip and Parent
                    row_ui.painter_at(nr.with_max_x(nr.max.x - 2.0)).text(nr.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, &layer_name, theme::medium(12.0), TEXT);
                }
                if nresp.double_clicked()
                    && let LayerKind::Comp { comp: cid } = kind_now
                {
                    open_comp_in(doc, cid);
                } else if nresp.double_clicked() {
                    ui.data_mut(|d| d.insert_temp(rename_id(), Some((*id, layer_name.clone()))));
                } else if nresp.clicked() {
                    doc.click_select(*id, ui.input(|i| i.modifiers));
                } else if nresp.secondary_clicked() && !doc.is_selected(*id) {
                    doc.select_only(Some(*id));
                }
                if nresp.drag_started_by(egui::PointerButton::Primary) {
                    if !doc.is_selected(*id) {
                        doc.select_only(Some(*id));
                    }
                    ui.data_mut(|d| d.insert_temp(reorder_id, true));
                }
                if nresp.drag_stopped_by(egui::PointerButton::Primary) {
                    reorder_drop = Some(*id);
                }
                if nresp.dnd_hover_payload::<km_core::fx::FxItem>().is_some() {
                    row_ui.painter().rect_stroke(r, 0.0, Stroke::new(1.5, BRAND_LINE), StrokeKind::Inside);
                }
                if let Some(kind) = nresp.dnd_release_payload::<km_core::fx::FxItem>()
                    && let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == *id)
                {
                    l.effects.push(kind.effect());
                }
                nresp.context_menu(|ui| layer_menu(ui, doc));

                // Parent & Link: drag the spiral onto another layer to link every selected layer to it
                let parent_name = layer_parent.and_then(|p| comp.layers.iter().find(|l| l.id == p)).map(|l| l.name.clone());
                let whip = icon_button(&mut row_ui, parent_name.is_some(), "Drag onto a layer to link to it (all selected layers)", |p, rr, c| {
                    let cc = rr.center();
                    let pts: Vec<Pos2> = (0..18).map(|k| {
                        let a = k as f32 * 0.6;
                        let rad = 1.0 + k as f32 * 0.28;
                        cc + vec2(a.cos() * rad, a.sin() * rad)
                    }).collect();
                    p.add(Shape::line(pts, Stroke::new(1.1, c)));
                });
                let whip = row_ui.interact(whip.rect, whip.id.with("whip_drag"), Sense::drag()).on_hover_cursor(egui::CursorIcon::Alias);
                if whip.drag_started_by(egui::PointerButton::Primary) {
                    if !doc.is_selected(*id) {
                        doc.select_only(Some(*id));
                    }
                    ui.data_mut(|d| d.insert_temp(whip_id, Some(whip.rect.center())));
                }
                if whip.drag_stopped_by(egui::PointerButton::Primary) {
                    whip_drop = Some(*id);
                }
                let pn = parent_name.map(|n| if n.chars().count() > 9 { format!("{}…", n.chars().take(8).collect::<String>()) } else { n }).unwrap_or_else(|| "None".into());
                row_ui.label(RichText::new(pn).font(theme::body(11.0)).color(MUTED));
            }
            RowKind::Group(g) => {
                // a tree like AE: properties start under the layer's name (past its twirl), the
                // values of an effect or mask one step further in, and layers inside groups deeper still
                let sound = has_sound(layer, &doc_media);
                let child = *g >= GROUPS.len() && matches!(extra(layer, sound, *g), Extra::EffectParam(..) | Extra::MaskParam(..));
                let indent = PROP_X + km_core::rig::group_depth(&comp, *id) as f32 * 12.0 + if child { CHILD_STEP } else { 0.0 };
                row_ui.add_space(indent);
                // shorter name column for deeper rows, so values still line up
                let name_w = 80.0 - if child { CHILD_STEP } else { 0.0 };
                if let Some(tj) = group_row(&mut row_ui, layer, sound, *g, t, easy, &mut graph_sel, name_w) {
                    jump = Some(tj);
                }
                if graph_sel == *g && doc.graph_prop != *g {
                    doc.select_only(Some(*id));
                }
            }
        }
        ui.painter().hline(r.x_range(), r.max.y, Stroke::new(1.0, Color32::from_white_alpha(5)));
    }
    if graph_sel != graph_before {
        doc.graph_prop = graph_sel;
    }
    // scroll bars (thin, AE-like): drag them, or use the wheel / Shift+wheel
    let body_h = cols.max.y - body_top;
    if max_scroll > 0.0 {
        let track = Rect::from_x_y_ranges(cols.max.x - 6.0..=cols.max.x - 2.0, body_top..=cols.max.y - 8.0);
        let total = max_scroll + body_h;
        let thumb_h = (track.height() * body_h / total).max(18.0);
        let thumb_y = track.min.y + (track.height() - thumb_h) * scroll / max_scroll;
        let thumb = Rect::from_x_y_ranges(track.x_range(), thumb_y..=thumb_y + thumb_h);
        let resp = ui.interact(thumb.expand2(vec2(3.0, 0.0)), ui.make_persistent_id("tl_vbar"), Sense::drag());
        if resp.dragged_by(egui::PointerButton::Primary) {
            let ns = scroll + resp.drag_delta().y * max_scroll / (track.height() - thumb_h).max(1.0);
            ui.data_mut(|d| d.insert_temp(scroll_id, ns.clamp(0.0, max_scroll)));
        }
        ui.painter().rect_filled(thumb, 2.0, if resp.hovered() || resp.dragged_by(egui::PointerButton::Primary) { TEXT2 } else { Color32::from_white_alpha(40) });
    }
    if content_w > cols_w + 0.5 {
        let track = Rect::from_x_y_ranges(cols.min.x + 2.0..=cols.max.x - 8.0, cols.max.y - 6.0..=cols.max.y - 2.0);
        let thumb_w = (track.width() * cols_w / content_w).max(18.0);
        let max_h = content_w - cols_w;
        let thumb_x = track.min.x + (track.width() - thumb_w) * hscroll / max_h;
        let thumb = Rect::from_x_y_ranges(thumb_x..=thumb_x + thumb_w, track.y_range());
        let resp = ui.interact(thumb.expand2(vec2(0.0, 3.0)), ui.make_persistent_id("tl_hbar"), Sense::drag());
        if resp.dragged_by(egui::PointerButton::Primary) {
            let nh = hscroll + resp.drag_delta().x * max_h / (track.width() - thumb_w).max(1.0);
            ui.data_mut(|d| d.insert_temp(hscroll_id, nh.clamp(0.0, max_h)));
        }
        ui.painter().rect_filled(thumb, 2.0, if resp.hovered() || resp.dragged_by(egui::PointerButton::Primary) { TEXT2 } else { Color32::from_white_alpha(40) });
    }

    // finish a drag-to-reorder: insertion line while dragging, move on release
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let target_row = |y: f32| -> usize {
        let order: Vec<Uuid> = comp.layers.iter().map(|l| l.id).collect();
        for (lid, rr) in &layer_rows {
            if y < rr.center().y {
                return order.iter().position(|x| x == lid).unwrap_or(0);
            }
        }
        order.len()
    };
    if ui.data(|d| d.get_temp::<bool>(reorder_id)).unwrap_or(false)
        && let Some(pos) = pointer
    {
        let line_y = layer_rows.iter().find(|(_, rr)| pos.y < rr.center().y).map(|(_, rr)| rr.min.y).unwrap_or_else(|| layer_rows.last().map(|(_, rr)| rr.max.y).unwrap_or(cols.min.y));
        ui.painter().hline(cols.min.x..=full.max.x, line_y, Stroke::new(2.0, BRAND_LINE));
        if reorder_drop.is_some() {
            let to = target_row(pos.y);
            let sel = doc.selection();
            km_core::rig::move_layers_to(doc.project.comp_mut(), &sel, to);
            km_core::rig::regroup(doc.project.comp_mut(), &sel, t);
            ui.data_mut(|d| d.insert_temp(reorder_id, false));
        }
    }
    // finish a pick-whip: a line follows the mouse, dropping on a layer links the selection to it
    if let Some(Some(from)) = ui.data(|d| d.get_temp::<Option<Pos2>>(whip_id))
        && let Some(pos) = pointer
    {
        ui.painter().line_segment([from, pos], Stroke::new(1.5, BRAND_LINE));
        let over = layer_rows.iter().find(|(_, rr)| rr.y_range().contains(pos.y)).map(|(lid, _)| *lid);
        if let Some((_, rr)) = layer_rows.iter().find(|(lid, _)| Some(*lid) == over) {
            ui.painter().rect_stroke(*rr, 0.0, Stroke::new(1.0, BRAND_LINE), StrokeKind::Inside);
        }
        if whip_drop.is_some() {
            if let Some(target) = over {
                let sel = doc.selection();
                km_core::rig::set_parent(doc.project.comp_mut(), &sel, Some(target), t);
            }
            ui.data_mut(|d| d.insert_temp::<Option<Pos2>>(whip_id, None));
        }
    }

    // visible time range: Ctrl+wheel or = / - zoom around the mouse, Shift+wheel or middle drag pan
    let full_len = comp.duration;
    let min_len = (10.0 / comp.fps).min(full_len);
    let mut v_len = doc.view_len.unwrap_or(full_len).clamp(min_len, full_len);
    let mut v_start = doc.view_start;
    if let Some(pos) = ui.input(|i| i.pointer.hover_pos()).filter(|p| lanes.contains(*p)) {
        let typing = ui.ctx().text_edit_focused();
        let (pinch, keys, pan_x, middle, delta) = ui.input(|i| {
            let k = if typing {
                1.0
            } else if i.key_pressed(egui::Key::Equals) || i.key_pressed(egui::Key::Plus) {
                1.3
            } else if i.key_pressed(egui::Key::Minus) {
                1.0 / 1.3
            } else {
                1.0
            };
            (i.zoom_delta() as f64, k, i.smooth_scroll_delta().x, i.pointer.middle_down(), i.pointer.delta().x)
        });
        let z = pinch * keys;
        if (z - 1.0).abs() > 1e-6 {
            let t_mouse = v_start + ((pos.x - lanes.min.x) / lanes.width()) as f64 * v_len;
            let new_len = (v_len / z).clamp(min_len, full_len);
            v_start = t_mouse - (t_mouse - v_start) * new_len / v_len;
            v_len = new_len;
        }
        let dx = pan_x + if middle { delta } else { 0.0 };
        if dx != 0.0 {
            v_start -= dx as f64 / lanes.width() as f64 * v_len;
        }
    }
    v_start = v_start.clamp(0.0, (full_len - v_len).max(0.0));
    doc.view_start = v_start;
    doc.view_len = if (v_len - full_len).abs() < 1e-9 { None } else { Some(v_len) };
    let px_per_s = lanes.width() / v_len as f32;
    let x_of = |t: f64| lanes.min.x + (t - v_start) as f32 * px_per_s;
    let t_of = |x: f32| v_start + ((x - lanes.min.x) / px_per_s) as f64;

    // ruler: click or drag to move the time; the bar on top is the work area (drag its ends or middle)
    let ruler = Rect::from_min_size(lanes.min, vec2(lanes.width(), RULER));
    let work_bar = Rect::from_min_size(ruler.min + vec2(0.0, 1.0), vec2(ruler.width(), 8.0));
    let rresp = ui.interact(ruler.with_min_y(work_bar.max.y), ui.make_persistent_id("ruler"), Sense::click_and_drag());
    if (rresp.clicked() || rresp.dragged_by(egui::PointerButton::Primary))
        && let Some(pos) = rresp.interact_pointer_pos()
    {
        let mut tt = comp.snap(t_of(pos.x).clamp(0.0, comp.duration));
        // Ctrl: the playhead lands on markers, in/out points and keyframes
        if ui.input(|i| i.modifiers.command)
            && let Some(d) = snap_delta(&[tt], &snap_targets(&comp, None, &[]), (10.0 / px_per_s as f64).max(1.5 / comp.fps))
        {
            tt += d;
            ui.data_mut(|dd| dd.insert_temp(ui.make_persistent_id("snap_line"), Some(tt)));
        }
        doc.time = tt;
        doc.playing = false;
    }
    let (ws, we) = comp.work();
    let wresp = ui.interact(work_bar, ui.make_persistent_id("work_area"), Sense::drag());
    let mode_id = ui.make_persistent_id("work_mode");
    if wresp.drag_started_by(egui::PointerButton::Primary)
        && let Some(pos) = wresp.interact_pointer_pos()
    {
        let mode = if (pos.x - x_of(ws)).abs() < 8.0 { 1 } else if (pos.x - x_of(we)).abs() < 8.0 { 2 } else { 3 };
        ui.data_mut(|d| d.insert_temp(mode_id, mode));
        // where the bar and the mouse were when the drag began (moving the whole area)
        ui.data_mut(|d| d.insert_temp(mode_id.with("origin"), (ws, t_of(pos.x))));
    }
    if let Some(pos) = wresp.hover_pos() {
        let near = (pos.x - x_of(ws)).abs() < 8.0 || (pos.x - x_of(we)).abs() < 8.0;
        ui.ctx().set_cursor_icon(if near { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::Grab });
    }
    if wresp.dragged_by(egui::PointerButton::Primary) {
        let mode = ui.data(|d| d.get_temp::<i32>(mode_id)).unwrap_or(3);
        let pos_t = wresp.interact_pointer_pos().map(|p| t_of(p.x)).unwrap_or(ws);
        // ends land on frames; Ctrl also snaps them to the playhead, markers, in/out points and keyframes
        let tol = (10.0 / px_per_s as f64).max(1.5 / comp.fps);
        let ctrl = ui.input(|i| i.modifiers.command);
        let targets = snap_targets(&comp, Some(doc.time), &[]);
        let snap = |edges: &[f64]| if ctrl { snap_delta(edges, &targets, tol) } else { None };
        let mut line = None;
        match mode {
            1 | 2 => {
                let mut tt = comp.snap(pos_t);
                if let Some(d) = snap(&[tt]) {
                    tt += d;
                    line = Some(tt);
                }
                let c = doc.project.comp_mut();
                if mode == 1 { c.set_work(tt, we) } else { c.set_work(ws, tt) }
            }
            _ => {
                let len = we - ws;
                let (ws0, t0) = ui.data(|d| d.get_temp::<(f64, f64)>(mode_id.with("origin"))).unwrap_or((ws, pos_t));
                let mut start = comp.snap(ws0 + (pos_t - t0));
                if let Some(d) = snap(&[start, start + len]) {
                    start += d;
                    line = [start, start + len].into_iter().find(|e| targets.iter().any(|c| (c - e).abs() < 1e-6));
                }
                let c = doc.project.comp_mut();
                let start = start.clamp(0.0, (c.duration - len).max(0.0));
                c.work_start = start;
                c.work_end = Some(start + len);
            }
        }
        if line.is_some() {
            ui.data_mut(|dd| dd.insert_temp(ui.make_persistent_id("snap_line"), line));
        }
    }
    let (ws, we) = doc.project.comp().work();
    let lp = ui.painter_at(lanes);
    lp.rect_filled(ruler, 0.0, PANEL);
    lp.rect_filled(work_bar.shrink2(vec2(0.0, 1.5)), 2.0, Color32::from_rgb(0x34, 0x34, 0x38));
    let wr = Rect::from_min_max(pos2(x_of(ws), work_bar.min.y), pos2(x_of(we), work_bar.max.y));
    lp.rect_filled(wr.shrink2(vec2(0.0, 1.5)), 2.0, Color32::from_rgb(0x6A, 0x6A, 0x72));
    for x in [wr.min.x, wr.max.x] {
        lp.rect_filled(Rect::from_center_size(pos2(x, wr.center().y), vec2(3.0, wr.height())), 1.0, BRAND_LINE);
    }
    // AE's cache line: green = in RAM, blue = on disk; both play back without rendering
    for (frames, col) in [(on_disk, Color32::from_rgb(0x4A, 0x8C, 0xF0)), (cached, Color32::from_rgb(0x3C, 0xC8, 0x6E))] {
        let mut k = 0;
        while k < frames.len() {
            let mut j = k;
            while j + 1 < frames.len() && frames[j + 1] == frames[j] + 1 {
                j += 1;
            }
            let (a, b) = (x_of(frames[k] as f64 / comp.fps), x_of((frames[j] + 1) as f64 / comp.fps));
            lp.rect_filled(Rect::from_x_y_ranges(a..=b.max(a + 1.0), work_bar.max.y - 1.0..=work_bar.max.y + 1.5), 0.0, col);
            k = j + 1;
        }
    }
    let frame = 1.0 / comp.fps;
    let step = [frame, 2.0 * frame, 5.0 * frame, 10.0 * frame, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0]
        .into_iter()
        .find(|s| *s as f32 * px_per_s > 60.0)
        .unwrap_or(60.0);
    let tick_label = |t: f64| {
        let frames = (t * comp.fps).round() as i64;
        let fps = comp.fps.round() as i64;
        if frames % fps == 0 { format!("{}s", frames / fps) } else { format!("{}s {}f", frames / fps, frames % fps) }
    };
    let mut s = (v_start / step).floor() * step;
    while s <= v_start + v_len + 1e-9 {
        let x = x_of(s);
        lp.vline(x, ruler.max.y - 6.0..=ruler.max.y, Stroke::new(1.0, MUTED));
        lp.text(pos2(x + 3.0, ruler.max.y - 4.0), Align2::LEFT_BOTTOM, tick_label(s), theme::mono(10.0), MUTED);
        s += step;
    }
    lp.hline(lanes.x_range(), ruler.max.y, Stroke::new(1.0, DEEP));
    let marker_col = Color32::from_rgb(0xE8, 0xC4, 0x7A);
    for m in &comp.markers {
        let x = x_of(m.t);
        lp.add(Shape::convex_polygon(vec![pos2(x - 4.0, ruler.min.y + 9.0), pos2(x + 4.0, ruler.min.y + 9.0), pos2(x, ruler.min.y + 15.0)], marker_col, Stroke::NONE));
        lp.vline(x, ruler.max.y..=lanes.max.y, Stroke::new(1.0, marker_col.gamma_multiply(0.25)));
    }

    let body = lanes.with_min_y(ruler.max.y);
    lp.rect_filled(body, 0.0, Color32::from_rgb(0x1E, 0x1E, 0x20));
    let mut gs = (v_start / step).floor() * step;
    while gs <= v_start + v_len + 1e-9 {
        lp.vline(x_of(gs), body.y_range(), Stroke::new(1.0, Color32::from_white_alpha(7)));
        gs += step;
    }
    // AE-style row bands so an empty timeline still reads as rows
    // bands scroll with the rows
    let bp = ui.painter_at(body);
    let cp = ui.painter_at(cols_body);
    let mut band = (scroll / ROW).floor() as usize;
    let mut y = body.min.y - scroll % ROW;
    while y < body.max.y {
        if band % 2 == 1 {
            bp.rect_filled(Rect::from_min_size(pos2(body.min.x, y), vec2(body.width(), ROW)), 0.0, Color32::from_white_alpha(3));
            cp.rect_filled(Rect::from_min_size(pos2(cols.min.x, y), vec2(cols_w, ROW)), 0.0, Color32::from_white_alpha(3));
        }
        band += 1;
        y += ROW;
    }
    if let Some(ga) = graph_area {
        let gp = ui.painter_at(ga);
        gp.rect_filled(ga.with_max_x(body.min.x), 0.0, PANEL);
        gp.hline(ga.x_range(), ga.min.y - 2.0, Stroke::new(1.0, DEEP));
        gp.text(pos2(ga.min.x + 10.0, ga.min.y + 12.0), Align2::LEFT_CENTER, "Graph editor", theme::medium(12.0), TEXT2);
        if let Some(tj) = graph_editor(ui, doc, &comp, Rect::from_x_y_ranges(body.x_range(), ga.y_range()), &x_of, &t_of, peaks) {
            jump = Some(tj);
        }
    }
    {
        // marquee: drag on empty lane space to select every layer whose bar it touches (Shift adds)
        let marquee = ui.interact(body, ui.make_persistent_id("lane_marquee"), Sense::drag());
        let mut bars: Vec<(Uuid, Rect)> = Vec::new();
        let mut key_spots: Vec<(Uuid, usize, f64, Pos2)> = Vec::new();
        for (i, (id, kind)) in rows.iter().enumerate() {
            let r = Rect::from_min_size(pos2(body.min.x, row_top(i)), vec2(body.width(), ROW));
            if r.max.y <= body.min.y || r.min.y > body.max.y {
                continue;
            }
            // a row half under the ruler must not catch the ruler's clicks; a sliding one shows below its header
            let shown = row_shown(i, r).intersect(body);
            if shown.height() <= 0.0 {
                continue;
            }
            let row_painter = bp.with_clip_rect(shown);
            let lp = &row_painter;
            let Some(layer) = comp.layers.iter().find(|l| l.id == *id) else { continue };
            match kind {
                RowKind::Layer => {
                    let bar = Rect::from_min_max(pos2(x_of(layer.start), r.min.y + 3.0), pos2(x_of(layer.end), r.max.y - 3.0));
                    // click a row to select its layer; drag the bar to slide it in time (keys move with it)
                    let row_resp = ui.interact(shown, ui.make_persistent_id(("lane_row", *id)), Sense::click());
                    let bar_resp = ui.interact(bar.intersect(shown), ui.make_persistent_id(("lane_bar", *id)), Sense::click_and_drag());
                    bars.push((*id, bar));
                    // trim like AE: drag either end of the bar to move the in or out point; the picture stays put in time
                    let grip = |x: f32| Rect::from_center_size(pos2(x, bar.center().y), vec2(8.0, bar.height())).intersect(shown);
                    let trims = [(true, ui.interact(grip(bar.min.x), ui.make_persistent_id(("trim_in", *id)), Sense::drag())), (false, ui.interact(grip(bar.max.x), ui.make_persistent_id(("trim_out", *id)), Sense::drag()))];
                    for (is_in, tr) in &trims {
                        if tr.hovered() || tr.dragged_by(egui::PointerButton::Primary) {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                        }
                        if tr.dragged_by(egui::PointerButton::Primary)
                            && let Some(pos) = tr.interact_pointer_pos()
                        {
                            let fr = 1.0 / comp.fps;
                            let mut tt = comp.snap(t_of(pos.x));
                            if ui.input(|i| i.modifiers.command)
                                && let Some(d) = snap_delta(&[tt], &snap_targets(&comp, Some(doc.time), &[*id]), (10.0 / px_per_s as f64).max(1.5 / comp.fps))
                            {
                                tt += d;
                                ui.data_mut(|dd| dd.insert_temp(ui.make_persistent_id("snap_line"), Some(tt)));
                            }
                            // a clip can't show before its first frame or after its last (a time-remapped one can hold)
                            let origin = layer.source_origin.unwrap_or(layer.start);
                            let len = match layer.kind {
                                LayerKind::Media { media } if layer.time_remap.is_none() => doc.project.media.iter().find(|m| m.id == media).and_then(|m| m.info).map(|i| i.duration).filter(|d| *d > 0.0),
                                _ => None,
                            };
                            let (lo, hi) = len.map(|d| (origin, origin + d)).unwrap_or((f64::MIN, f64::MAX));
                            if let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == *id) {
                                if *is_in {
                                    if l.time_remap.is_none() {
                                        l.source_origin = Some(origin);
                                    }
                                    l.start = tt.clamp(lo, l.end - fr);
                                } else {
                                    l.end = tt.clamp(l.start + fr, hi);
                                }
                            }
                        }
                    }
                    let trimming = trims.iter().any(|(_, tr)| tr.dragged_by(egui::PointerButton::Primary) || tr.hovered());
                    let mods = ui.input(|i| i.modifiers);
                    if row_resp.clicked() || bar_resp.clicked() {
                        doc.click_select(*id, mods);
                    } else if bar_resp.drag_started_by(egui::PointerButton::Primary) && !doc.is_selected(*id) {
                        // Ctrl while dragging means snap, not add-to-selection
                        doc.click_select(*id, if mods.command { egui::Modifiers::NONE } else { mods });
                    } else if (row_resp.secondary_clicked() || bar_resp.secondary_clicked()) && !doc.is_selected(*id) {
                        doc.select_only(Some(*id));
                    }
                    let origin_id = ui.make_persistent_id(("lane_drag", *id));
                    if bar_resp.drag_started_by(egui::PointerButton::Primary) {
                        ui.data_mut(|d| d.insert_temp(origin_id, (layer.start, 0.0f32)));
                    }
                    if bar_resp.hovered() || bar_resp.dragged_by(egui::PointerButton::Primary) {
                        ui.ctx().set_cursor_icon(if bar_resp.dragged_by(egui::PointerButton::Primary) { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
                    }
                    if bar_resp.dragged_by(egui::PointerButton::Primary)
                        && !trimming
                        && let Some((orig, dx)) = ui.data(|d| d.get_temp::<(f64, f32)>(origin_id))
                    {
                        let dx = dx + bar_resp.drag_delta().x;
                        ui.data_mut(|d| d.insert_temp(origin_id, (orig, dx)));
                        let mut target = comp.snap(orig + (dx / px_per_s) as f64);
                        // Ctrl: snap the bar's in or out point (or one of its own markers) to the playhead,
                        // markers, work area, comp start/end and other layers' in/out points and keyframes
                        if ui.input(|i| i.modifiers.command) {
                            let len = layer.end - layer.start;
                            let mut edges = vec![target, target + len];
                            edges.extend(layer.markers.iter().map(|m| target + (m.t - layer.start)));
                            let moving: Vec<Uuid> = doc.selection();
                            if let Some(d) = snap_delta(&edges, &snap_targets(&comp, Some(doc.time), &moving), (10.0 / px_per_s as f64).max(1.5 / comp.fps)) {
                                target += d;
                                let hit = edges.iter().map(|e| e + d).find(|e| snap_targets(&comp, Some(doc.time), &moving).iter().any(|c| (c - e).abs() < 1e-6));
                                ui.data_mut(|dd| dd.insert_temp(ui.make_persistent_id("snap_line"), hit));
                            }
                        }
                        let ids = doc.selection();
                        let step = doc.project.comp().layers.iter().find(|l| l.id == *id).map(|l| target - l.start).unwrap_or(0.0);
                        if step.abs() > 1e-9 {
                            for l in doc.project.comp_mut().layers.iter_mut().filter(|l| ids.contains(&l.id)) {
                                l.shift_time(step); // every selected layer slides together
                            }
                        }
                    }
                    if row_resp.dnd_hover_payload::<km_core::fx::FxItem>().is_some() || bar_resp.dnd_hover_payload::<km_core::fx::FxItem>().is_some() {
                        lp.rect_stroke(shown, 0.0, Stroke::new(1.5, BRAND_LINE), StrokeKind::Inside);
                    }
                    if let Some(kind) = row_resp.dnd_release_payload::<km_core::fx::FxItem>().or_else(|| bar_resp.dnd_release_payload::<km_core::fx::FxItem>())
                        && let Some(l) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == *id)
                    {
                        l.effects.push(kind.effect());
                    }
                    bar_resp.context_menu(|ui| layer_menu(ui, doc));
                    row_resp.context_menu(|ui| layer_menu(ui, doc));
                    let c = LABELS[layer.label_index() % LABELS.len()];
                    let selected = doc.is_selected(*id);
                    let fill = if selected { c } else { c.gamma_multiply(0.7) };
                    lp.rect_filled(bar, 3.0, fill);
                    // waveform of the layer's sound, drawn inside its bar
                    if let LayerKind::Media { media } = layer.kind
                        && let Some(m) = doc.project.media.iter().find(|m| m.id == media)
                        && let Some(pk) = peaks.get(&m.path)
                    {
                        let wave = Color32::from_black_alpha(if layer.audio_on { 110 } else { 45 });
                        let per_sec = crate::audio::RATE as f64 / crate::audio::PEAK_FRAMES as f64;
                        let (x0, x1) = (bar.min.x.max(lanes.min.x), bar.max.x.min(lanes.max.x));
                        let mut x = x0;
                        while x < x1 {
                            let local = layer.source_time(t_of(x));
                            let i = (local * per_sec) as usize;
                            let v = pk.get(i).copied().unwrap_or(0.0).min(1.0);
                            let h = (bar.height() - 2.0) * v / 2.0;
                            lp.vline(x, bar.center().y - h..=bar.center().y + h, Stroke::new(1.0, wave));
                            x += 1.0;
                        }
                    }
                    for m in &layer.markers {
                        let x = x_of(m.t);
                        lp.add(Shape::convex_polygon(vec![pos2(x - 3.5, bar.min.y + 1.0), pos2(x + 3.5, bar.min.y + 1.0), pos2(x, bar.min.y + 6.0)], marker_col, Stroke::NONE));
                        lp.vline(x, bar.y_range(), Stroke::new(1.0, marker_col));
                    }
                    if selected {
                        lp.rect_stroke(bar, 3.0, Stroke::new(1.0, Color32::from_white_alpha(120)), StrokeKind::Inside);
                    }
                }
                RowKind::Group(g) => {
                    let sound = has_sound(layer, &doc.project.media);
                    // a mask's header row shows its path keys
                    let times = match (*g >= GROUPS.len()).then(|| extra(layer, sound, *g)) {
                        Some(Extra::MaskHeader(m)) => layer.masks.get(m).map(|mk| mk.path_keys.iter().map(|k| k.t).collect()).unwrap_or_default(),
                        _ => group_key_times(group_props_ref(layer, sound, *g)),
                    };
                    let key_dragging = ui.data(|d| d.get_temp::<Option<KeyDrag>>(key_drag_id())).flatten().is_some();
                    for (k, &kt) in times.iter().enumerate() {
                        // drag a keyframe along the row (all values of the row's keys at that time move together),
                        // never past its neighbours; click jumps the playhead to it
                        let at = pos2(x_of(kt), r.center().y);
                        let kr = ui.interact(Rect::from_center_size(at, vec2(11.0, 11.0)).intersect(shown), ui.make_persistent_id(("lane_key", *id, *g, k)), Sense::click_and_drag());
                        if kr.hovered() || key_dragging {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                        }
                        key_spots.push((*id, *g, kt, at));
                        let picked = doc.key_sel.iter().any(|(l, gg, tt)| l == id && gg == g && (tt - kt).abs() < KEY_EPS);
                        let shift = ui.input(|i| i.modifiers.shift);
                        // click picks the key (Shift adds or removes) and jumps to it; dragging a
                        // picked key moves every picked key, past neighbours too
                        if kr.clicked_by(egui::PointerButton::Primary) {
                            if shift {
                                if picked {
                                    doc.key_sel.retain(|(l, gg, tt)| !(l == id && gg == g && (tt - kt).abs() < KEY_EPS));
                                } else {
                                    doc.key_sel.push((*id, *g, kt));
                                }
                            } else {
                                doc.key_sel = vec![(*id, *g, kt)];
                            }
                            jump = Some(kt);
                        }
                        if kr.drag_started_by(egui::PointerButton::Primary) {
                            if !picked {
                                if !shift {
                                    doc.key_sel.clear();
                                }
                                doc.key_sel.push((*id, *g, kt));
                            }
                            let spatial = start_key_drag(doc);
                            ui.data_mut(|d| d.insert_temp(key_drag_id(), Some((kt, 0.0f64, spatial))));
                        }
                        let picked = picked || doc.key_sel.iter().any(|(l, gg, tt)| l == id && gg == g && (tt - kt).abs() < KEY_EPS);
                        let on = (kt - doc.time).abs() < 0.5 / comp.fps;
                        let fill = if picked { widgets::hot_color() } else if on { Color32::from_rgb(0xE6, 0xE6, 0xEA) } else if kr.hovered() { Color32::WHITE } else { Color32::from_rgb(0xB4, 0xB4, 0xB8) };
                        diamond(lp, at, 4.5, fill, Stroke::new(1.0, DEEP));
                    }
                }
            }
            lp.hline(r.x_range(), r.max.y, Stroke::new(1.0, Color32::from_white_alpha(5)));
        }
        // picked keyframes follow the mouse while it is held; on release they replace any key where they land
        if let Some(Some((anchor, last, spatial))) = ui.data(|d| d.get_temp::<Option<KeyDrag>>(key_drag_id())) {
            if ui.input(|i| i.pointer.primary_down()) {
                if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                    let mut to = comp.snap(t_of(pos.x));
                    if ui.input(|i| i.modifiers.command)
                        && let Some(d) = snap_delta(&[to], &snap_targets(&comp, Some(doc.time), &[]).into_iter().filter(|c| (c - anchor).abs() > 1e-6).collect::<Vec<_>>(), (10.0 / px_per_s as f64).max(1.5 / comp.fps))
                    {
                        to += d;
                        ui.data_mut(|dd| dd.insert_temp(ui.make_persistent_id("snap_line"), Some(to)));
                    }
                    let step = (to - anchor) - last;
                    if step.abs() > 1e-9 {
                        move_picked_keys(doc, step, &spatial);
                        ui.data_mut(|d| d.insert_temp(key_drag_id(), Some((anchor, last + step, spatial.clone()))));
                    }
                }
            } else {
                end_key_drag(doc, &spatial);
                ui.data_mut(|d| d.insert_temp::<Option<KeyDrag>>(key_drag_id(), None));
            }
        }
        // the line a Ctrl drag snapped to, while the drag lasts
        let sid = ui.make_persistent_id("snap_line");
        if let Some(Some(st)) = ui.data(|d| d.get_temp::<Option<f64>>(sid)) {
            if ui.input(|i| i.pointer.any_down() && i.modifiers.command) {
                lp.vline(x_of(st), lanes.y_range(), Stroke::new(1.5, theme::AMBER));
            } else {
                ui.data_mut(|d| d.insert_temp::<Option<f64>>(sid, None));
            }
        }
        if marquee.clicked() {
            doc.key_sel.clear();
        }
        if marquee.dragged_by(egui::PointerButton::Primary)
            && let (Some(a), Some(b)) = (ui.input(|i| i.pointer.press_origin()), marquee.interact_pointer_pos())
        {
            let area = Rect::from_two_pos(a, b);
            bp.rect(area, 0.0, BRAND_LINE.gamma_multiply(0.12), Stroke::new(1.0, BRAND_LINE), StrokeKind::Inside);
            let hit: Vec<Uuid> = bars.iter().filter(|(_, br)| br.intersects(area)).map(|(id, _)| *id).collect();
            // keyframes inside the box are picked too (Shift adds)
            let mut keys: Vec<(Uuid, usize, f64)> = if ui.input(|i| i.modifiers.shift) { doc.key_sel.clone() } else { Vec::new() };
            for (lid, g, kt, _) in key_spots.iter().filter(|(_, _, _, p)| area.contains(*p)) {
                if !keys.iter().any(|(l, gg, tt)| l == lid && gg == g && (tt - kt).abs() < KEY_EPS) {
                    keys.push((*lid, *g, *kt));
                }
            }
            doc.key_sel = keys;
            let mut sel = if ui.input(|i| i.modifiers.shift) { doc.selection() } else { Vec::new() };
            sel.extend(hit.into_iter().filter(|h| !sel.contains(h)).collect::<Vec<_>>());
            doc.select_only(sel.first().copied());
            doc.also = sel.into_iter().skip(1).collect();
        }
    }
    // current-time indicator
    let x = x_of(doc.time);
    lp.vline(x, ruler.min.y..=lanes.max.y, Stroke::new(1.0, BRAND_LINE));
    let head_pts = vec![pos2(x - 5.0, ruler.min.y + 2.0), pos2(x + 5.0, ruler.min.y + 2.0), pos2(x + 5.0, ruler.min.y + 9.0), pos2(x, ruler.min.y + 14.0), pos2(x - 5.0, ruler.min.y + 9.0)];
    lp.add(Shape::convex_polygon(head_pts, BRAND_LINE, Stroke::NONE));
    if let Some(tj) = jump {
        doc.time = tj;
    }
}

#[derive(Clone, Copy, PartialEq)]
enum GraphDrag {
    Key(usize, usize),
    Out(usize, usize),
    In(usize, usize),
}

/// AE-style value graph for the selected property group. Returns a time to jump to.
fn graph_editor(ui: &mut egui::Ui, doc: &mut Doc, comp: &Comp, area: Rect, x_of: &dyn Fn(f64) -> f32, t_of: &dyn Fn(f32) -> f64, peaks: &Peaks) -> Option<f64> {
    let tools = Rect::from_min_max(pos2(area.min.x, area.max.y - 28.0), area.max);
    let body = area.with_max_y(tools.min.y);
    let painter = ui.painter_at(area);
    painter.rect_filled(body, 0.0, Color32::from_rgb(0x26, 0x26, 0x29));
    let Some(id) = doc.selected else {
        painter.text(body.center(), Align2::CENTER_CENTER, "Select a layer, then a property, to see its graph", theme::body(12.0), MUTED);
        return None;
    };
    let mut jump = None;
    // the layer's sound behind the curves, so keys can be put on the hits
    if let Some(l) = comp.layers.iter().find(|l| l.id == id)
        && let LayerKind::Media { media } = l.kind
        && let Some(m) = doc.project.media.iter().find(|m| m.id == media)
        && let Some(pk) = peaks.get(&m.path)
    {
        let per_sec = crate::audio::RATE as f64 / crate::audio::PEAK_FRAMES as f64;
        let wave = Color32::from_white_alpha(14);
        let mut x = x_of(l.start).max(body.min.x);
        while x < x_of(l.end).min(body.max.x) {
            let v = pk.get((l.source_time(t_of(x)).max(0.0) * per_sec) as usize).copied().unwrap_or(0.0).min(1.0);
            let h = body.height() * 0.45 * v;
            painter.vline(x, body.center().y - h..=body.center().y + h, Stroke::new(1.0, wave));
            x += 1.0;
        }
    }
    // layer markers stay visible (and clickable) while the graph is open; M adds one at the playhead
    if let Some(l) = comp.layers.iter().find(|l| l.id == id) {
        let col = Color32::from_rgb(0xE8, 0xC4, 0x7A);
        for (k, m) in l.markers.iter().enumerate() {
            let x = x_of(m.t);
            if !body.x_range().contains(x) {
                continue;
            }
            painter.vline(x, body.y_range(), Stroke::new(1.0, col.gamma_multiply(0.45)));
            let tri = Rect::from_center_size(pos2(x, body.min.y + 5.0), vec2(10.0, 10.0));
            painter.add(Shape::convex_polygon(vec![pos2(x - 4.0, body.min.y + 1.0), pos2(x + 4.0, body.min.y + 1.0), pos2(x, body.min.y + 8.0)], col, Stroke::NONE));
            let r = ui.interact(tri, ui.make_persistent_id(("graph_marker", id, k)), Sense::click()).on_hover_text(if m.label.is_empty() { "Marker: click to go here".to_owned() } else { format!("{}: click to go here", m.label) });
            if r.clicked() {
                jump = Some(m.t);
            }
        }
    }
    let sound = doc.project.comp().layers.iter().find(|l| l.id == id).is_some_and(|l| has_sound(l, &doc.project.media));
    let layer = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == id)?;
    let g = doc.graph_prop.min(row_count(layer, sound) - 1);
    let group = row_info(layer, sound, g);
    let remap_row = is_remap_row(layer, sound, g);
    let mut props = group_props(layer, sound, g);
    if props.iter().all(|p| p.keys.len() < 2) {
        let msg = format!("{} needs two keyframes. Turn on its stopwatch, move in time, then change the value", group.name);
        painter.text(body.center(), Align2::CENTER_CENTER, msg, theme::body(12.0), MUTED);
        return None;
    }

    let (t0, t1) = (t_of(area.min.x).max(0.0), t_of(area.max.x).min(comp.duration));
    let samples: Vec<Vec<(f64, f64)>> = props.iter().map(|p| (0..=300).map(|i| t0 + (t1 - t0) * i as f64 / 300.0).map(|t| (t, p.value_at(t))).collect()).collect();
    let (mut lo, mut hi) = samples.iter().flatten().fold((f64::MAX, f64::MIN), |(a, b), &(_, v)| (a.min(v), b.max(v)));
    if (hi - lo).abs() < 1e-6 {
        lo -= 1.0;
        hi += 1.0;
    }
    let pad = (hi - lo) * 0.12;
    let (lo, hi) = (lo - pad, hi + pad);
    let inner = body.shrink2(vec2(0.0, 12.0));
    let y_of = |v: f64| inner.max.y - ((v - lo) / (hi - lo)) as f32 * inner.height();
    let v_of = |y: f32| lo + ((inner.max.y - y) / inner.height()) as f64 * (hi - lo);

    let grid = Stroke::new(1.0, Color32::from_rgb(0x1C, 0x1C, 0x1E));
    let step = nice_step((hi - lo) / 5.0);
    let mut v = (lo / step).ceil() * step;
    while v <= hi {
        let y = y_of(v);
        painter.hline(body.x_range(), y, grid);
        let unit = if g == 0 { " px" } else { group.unit };
        let dec = if step < 1.0 { 2 } else { 0 };
        painter.text(pos2(body.min.x + 4.0, y - 2.0), Align2::LEFT_BOTTOM, format!("{:.dec$}{unit}", if v.abs() < step * 1e-6 { 0.0 } else { v }), theme::mono(10.0), MUTED);
        v += step;
    }
    let mut s = 0.0;
    while s <= comp.duration {
        painter.vline(x_of(s), body.y_range(), grid);
        s += 1.0;
    }

    // Time Remap: the speed it gives, as a second curve (amber, its own scale on the right)
    if remap_row {
        let sp: Vec<(f64, f64)> = samples[0].windows(2).map(|w| ((w[0].0 + w[1].0) / 2.0, (w[1].1 - w[0].1) / (w[1].0 - w[0].0) * 100.0)).collect();
        let top = sp.iter().fold(100.0f64, |m, s| m.max(s.1.abs())) * 1.15;
        let ys = |v: f64| inner.center().y - (v / top) as f32 * inner.height() * 0.5;
        let amber = Color32::from_rgb(0xE8, 0xC4, 0x7A);
        painter.hline(body.x_range(), ys(0.0), Stroke::new(1.0, amber.gamma_multiply(0.15)));
        painter.hline(body.x_range(), ys(100.0), Stroke::new(1.0, amber.gamma_multiply(0.15)));
        painter.text(pos2(body.max.x - 4.0, ys(100.0) - 2.0), Align2::RIGHT_BOTTOM, "100% speed", theme::mono(10.0), amber.gamma_multiply(0.7));
        painter.add(Shape::line(sp.iter().map(|&(t, v)| pos2(x_of(t), ys(v))).collect(), Stroke::new(1.2, amber.gamma_multiply(0.8))));
    }
    let multi = props.len() > 1;
    let color_of = |d: usize| if multi { DIM_COLORS[d % 2] } else { widgets::hot_color() };
    for (d, smp) in samples.iter().enumerate() {
        let pts: Vec<Pos2> = smp.iter().map(|&(t, v)| pos2(x_of(t), y_of(v))).collect();
        painter.add(Shape::line(pts, Stroke::new(1.6, color_of(d))));
    }

    let sel_id = ui.make_persistent_id(("graph_sel", id, g));
    // keys every frame (audio amplitude): handles would bury the curve, so show them only when there is room
    let show_handles = props.iter().all(|p| p.keys.windows(2).all(|w| x_of(w[1].t) - x_of(w[0].t) > 24.0));
    let selected: Option<(usize, usize)> = ui.data(|dd| dd.get_temp(sel_id)).flatten();
    let handle_col = Color32::from_rgb(0xC8, 0xC8, 0xCC);
    let mut targets: Vec<(GraphDrag, Pos2)> = Vec::new();
    for (d, p) in props.iter().enumerate() {
        let n = p.keys.len();
        for i in 0..n.saturating_sub(1) {
            let (a, b) = (&p.keys[i], &p.keys[i + 1]);
            if a.hold || !show_handles {
                continue;
            }
            let (dt, dv) = (b.t - a.t, b.v - a.v);
            let dv_draw = if dv.abs() < 1e-9 { (hi - lo) * 0.2 } else { dv };
            let p_out = pos2(x_of(a.t + a.o.x * dt), y_of(a.v + a.o.y * dv_draw));
            let p_in = pos2(x_of(a.t + b.i.x * dt), y_of(a.v + b.i.y * dv_draw));
            painter.line_segment([pos2(x_of(a.t), y_of(a.v)), p_out], Stroke::new(1.0, handle_col));
            painter.line_segment([pos2(x_of(b.t), y_of(b.v)), p_in], Stroke::new(1.0, handle_col));
            for hp in [p_out, p_in] {
                painter.circle(hp, 3.5, Color32::from_rgb(0x26, 0x26, 0x29), Stroke::new(1.2, handle_col));
            }
            targets.push((GraphDrag::Out(d, i), p_out));
            targets.push((GraphDrag::In(d, i + 1), p_in));
        }
        for (i, k) in p.keys.iter().enumerate() {
            let c = pos2(x_of(k.t), y_of(k.v));
            let fill = if selected == Some((d, i)) { Color32::WHITE } else { color_of(d) };
            painter.rect(Rect::from_center_size(c, vec2(7.0, 7.0)), 0.0, fill, Stroke::new(1.0, DEEP), StrokeKind::Middle);
            targets.push((GraphDrag::Key(d, i), c));
        }
    }

    let resp = ui.interact(body.with_min_y(body.min.y + 10.0), ui.make_persistent_id("graph"), Sense::click_and_drag()); // top strip: marker clicks
    let drag_id = ui.make_persistent_id("graph_drag");
    if (resp.drag_started_by(egui::PointerButton::Primary) || resp.clicked())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let hit = targets.iter().filter(|(_, tp)| tp.distance(pos) < 9.0).min_by(|a, b| a.1.distance(pos).total_cmp(&b.1.distance(pos))).map(|t| t.0);
        ui.data_mut(|dd| dd.insert_temp(drag_id, hit));
        match hit {
            Some(GraphDrag::Key(d, i)) => {
                ui.data_mut(|dd| dd.insert_temp(sel_id, Some((d, i))));
                jump = Some(props[d].keys[i].t);
            }
            None if resp.clicked() => {
                ui.data_mut(|dd| dd.insert_temp::<Option<(usize, usize)>>(sel_id, None));
            }
            _ => {}
        }
    }
    if resp.dragged_by(egui::PointerButton::Primary)
        && let Some(Some(target)) = ui.data(|dd| dd.get_temp::<Option<GraphDrag>>(drag_id))
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let t_at = t_of;
        match target {
            GraphDrag::Key(d, i) => {
                let p = &mut props[d];
                let n = p.keys.len();
                let lo_t = if i > 0 { p.keys[i - 1].t + 1.0 / comp.fps } else { 0.0 };
                let hi_t = if i + 1 < n { p.keys[i + 1].t - 1.0 / comp.fps } else { comp.duration };
                p.keys[i].t = comp.snap(t_at(pos.x).clamp(lo_t, hi_t.max(lo_t)));
                p.keys[i].v = v_of(pos.y);
            }
            GraphDrag::Out(d, i) | GraphDrag::In(d, i) => {
                let p = &mut props[d];
                let out = matches!(target, GraphDrag::Out(..));
                let seg = if out { i } else { i - 1 };
                let (a, b) = (p.keys[seg].clone(), p.keys[seg + 1].clone());
                let x = ((t_at(pos.x) - a.t) / (b.t - a.t)).clamp(0.0, 1.0);
                let dv = b.v - a.v;
                let h = if out { &mut p.keys[seg].o } else { &mut p.keys[seg + 1].i };
                h.x = x;
                if dv.abs() > 1e-9 {
                    h.y = (v_of(pos.y) - a.v) / dv;
                }
            }
        }
    }

    // right-click a key: its ease, or delete it
    if resp.secondary_clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let hit = targets.iter().filter(|(tg, tp)| matches!(tg, GraphDrag::Key(..)) && tp.distance(pos) < 9.0).min_by(|a, b| a.1.distance(pos).total_cmp(&b.1.distance(pos))).map(|t| t.0);
        let pick = match hit {
            Some(GraphDrag::Key(d, i)) => Some((d, i)),
            _ => None,
        };
        ui.data_mut(|dd| dd.insert_temp(sel_id, pick));
    }
    let picked: Option<(usize, usize)> = ui.data(|dd| dd.get_temp::<Option<(usize, usize)>>(sel_id)).flatten().filter(|(d, i)| props.get(*d).is_some_and(|p| *i < p.keys.len()));
    resp.context_menu(|ui| {
        if picked.is_none() {
            ui.label(RichText::new("Every key of this property").font(theme::body(11.0)).color(MUTED));
        }
        for (name, ease) in [("Linear", Ease::Linear), ("Easy ease", Ease::Easy), ("Ease in", Ease::EaseIn), ("Ease out", Ease::EaseOut), ("Hold", Ease::Hold)] {
            let b = if ease == Ease::Easy { egui::Button::new(name).shortcut_text(crate::keys::label(crate::keys::Cmd::EasyEase)) } else { egui::Button::new(name) };
            if ui.add(b).clicked() {
                apply_ease(&mut props, picked, ease);
                ui.close();
            }
        }
        if let Some((d, i)) = picked {
            ui.separator();
            if ui.add(egui::Button::new("Delete key").shortcut_text(crate::keys::label(crate::keys::Cmd::Delete))).clicked() {
                props[d].keys.remove(i);
                ui.data_mut(|dd| dd.insert_temp::<Option<(usize, usize)>>(sel_id, None));
                ui.close();
            }
        }
    });

    // bottom toolbar, centered like AE's graph editor tools
    painter.rect_filled(tools, 0.0, PANEL);
    painter.hline(tools.x_range(), tools.min.y, Stroke::new(1.0, DEEP));
    let row = Rect::from_center_size(tools.center(), vec2(5.0 * 84.0, 22.0));
    let mut tui = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)));
    tui.spacing_mut().item_spacing.x = 4.0;
    let target = if selected.is_some() { "the selected key" } else { "every key of this property" };
    for (name, ease) in [("Linear", Ease::Linear), ("Easy ease", Ease::Easy), ("Ease in", Ease::EaseIn), ("Ease out", Ease::EaseOut), ("Hold", Ease::Hold)] {
        let b = egui::Button::new(RichText::new(name).font(theme::body(11.0)).color(TEXT2)).min_size(vec2(80.0, 20.0)).fill(RAISED).stroke(Stroke::NONE);
        let tip = format!("Apply to {target}{}", if name == "Easy ease" { " (F9)" } else { "" });
        if tui.add(b).on_hover_text(tip).clicked() {
            apply_ease(&mut props, selected, ease);
        }
    }
    if crate::keys::pressed(ui.ctx(), crate::keys::Cmd::EasyEase) {
        apply_ease(&mut props, selected, Ease::Easy);
    }
    jump
}

fn apply_ease(props: &mut [&mut Prop], selected: Option<(usize, usize)>, ease: Ease) {
    match selected {
        Some((d, i)) if d < props.len() && i < props[d].keys.len() => ease.apply(&mut props[d].keys[i]),
        _ => props.iter_mut().flat_map(|p| p.keys.iter_mut()).for_each(|k| ease.apply(k)),
    }
}

fn nice_step(raw: f64) -> f64 {
    let mag = 10f64.powf(raw.abs().max(1e-9).log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|m| m * mag).find(|s| *s >= raw).unwrap_or(10.0 * mag)
}
