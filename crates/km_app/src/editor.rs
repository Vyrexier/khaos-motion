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
const KEY_EPS: f64 = 1e-4;

/// Transform rows as AE shows them: Position holds X and Y in one row.
struct Group {
    name: &'static str,
    props: &'static [usize],
    unit: &'static str,
    speed: f64,
    decimals: usize,
}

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

fn row_count(layer: &Layer) -> usize {
    GROUPS.len() + layer.time_remap.is_some() as usize + layer.sliders.len()
}

/// Rows after the transform: Time Remap (when on), then the sliders.
enum Extra {
    Remap,
    Slider(usize),
}

fn extra(layer: &Layer, g: usize) -> Extra {
    let k = g - GROUPS.len();
    match (layer.time_remap.is_some(), k) {
        (true, 0) => Extra::Remap,
        (true, k) => Extra::Slider(k - 1),
        (false, k) => Extra::Slider(k),
    }
}

fn is_remap_row(layer: &Layer, g: usize) -> bool {
    g >= GROUPS.len() && matches!(extra(layer, g), Extra::Remap)
}

struct RowInfo {
    name: String,
    unit: &'static str,
    speed: f64,
    decimals: usize,
}

fn row_info(layer: &Layer, g: usize) -> RowInfo {
    match GROUPS.get(g) {
        Some(gr) => RowInfo { name: gr.name.into(), unit: gr.unit, speed: gr.speed, decimals: gr.decimals },
        None => match extra(layer, g) {
            Extra::Remap => RowInfo { name: "Time Remap".into(), unit: " s", speed: 0.01, decimals: 2 },
            Extra::Slider(i) => RowInfo { name: layer.sliders.get(i).map(|s| s.name.clone()).unwrap_or_default(), unit: "", speed: 0.5, decimals: 1 },
        },
    }
}

fn group_props(layer: &mut Layer, g: usize) -> Vec<&mut Prop> {
    match GROUPS.get(g) {
        Some(gr) => layer.transform.props_mut().into_iter().enumerate().filter(|(i, _)| gr.props.contains(i)).map(|(_, (_, _, p))| p).collect(),
        None => match extra(layer, g) {
            Extra::Remap => layer.time_remap.iter_mut().collect(),
            Extra::Slider(i) => layer.sliders.get_mut(i).map(|s| vec![&mut s.prop]).unwrap_or_default(),
        },
    }
}

fn group_props_ref(layer: &Layer, g: usize) -> Vec<&Prop> {
    let tr = &layer.transform;
    match GROUPS.get(g) {
        Some(gr) => gr.props.iter().map(|&i| [&tr.x, &tr.y, &tr.scale, &tr.rotation, &tr.opacity][i]).collect(),
        None => match extra(layer, g) {
            Extra::Remap => layer.time_remap.iter().collect(),
            Extra::Slider(i) => layer.sliders.get(i).map(|s| vec![&s.prop]).unwrap_or_default(),
        },
    }
}

pub fn show(ui: &mut egui::Ui, app: &mut KhaosApp, rs: Option<&eframe::egui_wgpu::RenderState>) {
    let peaks: Peaks = app.audio.cache.iter().map(|(p, d)| (p.clone(), std::sync::Arc::clone(&d.peaks))).collect();
    tool_bar(ui, app);
    let easy = app.settings.timeline.new_keys_easy;
    let Some(doc) = &mut app.doc else { return };

    if !ui.ctx().text_edit_focused() {
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space)) {
            doc.playing = !doc.playing;
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::F3)) {
            doc.show_graph = !doc.show_graph;
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
            let ids: Vec<Uuid> = doc.project.comp().layers.iter().map(|l| l.id).collect();
            doc.selected = ids.first().copied();
            doc.also = ids.into_iter().skip(1).collect();
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::M)) {
            add_marker(doc);
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::ALT, egui::Key::T)) {
            let ids: Vec<Uuid> = doc.selection().into_iter().filter(|id| doc.project.comp().layers.iter().any(|l| l.id == *id && matches!(l.kind, LayerKind::Media { .. }))).collect();
            let on = doc.project.comp().layers.iter().any(|l| ids.contains(&l.id) && l.time_remap.is_some());
            toggle_remap(doc, &ids, on);
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::G)) {
            if let Some(g) = doc.selected.filter(|g| doc.project.comp().layers.iter().any(|l| l.id == *g && matches!(l.kind, LayerKind::Group))) {
                let t = doc.time;
                km_core::rig::ungroup(doc.project.comp_mut(), g, t);
                doc.select_only(None);
            }
        } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::G)) {
            group_selection(doc);
        }
        for (key, forward) in [(egui::Key::K, true), (egui::Key::J, false)] {
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key)) {
                doc.time = next_stop(doc, forward).unwrap_or(doc.time);
            }
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::D)) {
            duplicate_selection(doc);
        } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete) || i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)) {
            delete_selection(doc);
        }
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
    egui_dock::DockArea::new(&mut dock)
        .style(style)
        .show_close_buttons(false)
        .show_leaf_close_all_buttons(false)
        .show_leaf_collapse_buttons(false)
        .show_inside(ui, &mut Tabs { doc, actions: &mut app.actions, easy, gpu: app.gpu.as_mut().zip(rs), peaks: &peaks });
    doc.dock = dock;
}

/// Editor menus, drawn inside the app's single title bar (see `app::title_bar`).
pub fn menus(ui: &mut egui::Ui, app: &mut KhaosApp) {
    let Some(doc) = &mut app.doc else { return };
    let actions = &mut app.actions;
    egui::MenuBar::new().ui(ui, |ui| {
        ui.menu_button("File", |ui| {
            menu_item(ui, "New project…", "Ctrl N", actions, Action::OpenNewProjectDialog);
            menu_item(ui, "Open…", "Ctrl O", actions, Action::OpenDialog);
            ui.separator();
            menu_item(ui, "Save", "Ctrl S", actions, Action::Save);
            menu_item(ui, "Save as…", "Ctrl Shift S", actions, Action::SaveAs);
            ui.separator();
            menu_item(ui, "Import…", "Ctrl I", actions, Action::ImportDialog);
            ui.separator();
            menu_item(ui, "Close project", "", actions, Action::CloseProject);
        });
        ui.menu_button("Edit", |ui| {
            if ui.add_enabled(doc.can_undo(), egui::Button::new("Undo").shortcut_text("Ctrl Z")).clicked() {
                actions.push(Action::Undo);
            }
            if ui.add_enabled(doc.can_redo(), egui::Button::new("Redo").shortcut_text("Ctrl Shift Z")).clicked() {
                actions.push(Action::Redo);
            }
            ui.separator();
            menu_item(ui, "Settings…", "Ctrl ,", actions, Action::OpenSettings);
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
            ui.separator();
            if ui.add(egui::Button::new("Group").shortcut_text("Ctrl G")).clicked() {
                group_selection(doc);
            }
            if ui.add(egui::Button::new("Ungroup").shortcut_text("Ctrl Shift G")).clicked()
                && let Some(g) = doc.selected
            {
                let t = doc.time;
                km_core::rig::ungroup(doc.project.comp_mut(), g, t);
                doc.select_only(None);
            }
            ui.separator();
            if ui.add(egui::Button::new("Add marker").shortcut_text("M")).clicked() {
                let (t, fps) = (doc.time, doc.project.comp().fps);
                km_core::rig::toggle_marker(&mut doc.project.comp_mut().markers, t, fps);
            }
        });
        ui.menu_button("Animation", |ui| {
            if ui.add(egui::Button::new("Graph editor").shortcut_text("Shift F3").selected(doc.show_graph)).clicked() {
                doc.show_graph = !doc.show_graph;
            }
        });
        ui.menu_button("Window", |ui| {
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
                icon_button(ui, true, "Selection (V)", |p, r, c| {
                    let o = r.min;
                    let pts = [o + vec2(1.0, 0.0), o + vec2(10.0, 7.5), o + vec2(5.5, 8.0), o + vec2(3.5, 12.0)];
                    p.add(Shape::convex_polygon(pts.to_vec(), c, Stroke::NONE));
                });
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
                ui.label(RichText::new("More tools (pen, shapes, hand, zoom) arrive with the renderer").font(theme::body(11.0)).color(MUTED));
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

fn add_solid(doc: &mut Doc) {
    let comp = doc.project.comp_mut();
    let (w, h) = (comp.width / 2, comp.width / 2);
    let n = comp.layers.len() + 1;
    let id = comp.add_layer(LayerKind::Solid { color: [0x1C, 0x4F, 0xFD], width: w, height: h }, &format!("Solid {n}"));
    doc.select_only(Some(id));
}

struct Tabs<'a> {
    doc: &'a mut Doc,
    actions: &'a mut Vec<Action>,
    /// Settings › Timeline › New keyframes
    easy: bool,
    gpu: Option<(&'a mut crate::render::Renderer, &'a eframe::egui_wgpu::RenderState)>,
    peaks: &'a Peaks,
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
        }
    }

    // shortcut: panels dock only; floating windows need their own frame styling first
    fn allowed_in_windows(&self, _tab: &mut Tab) -> bool {
        false
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        ui.style_mut().spacing.interact_size.y = ROW;
        ui.style_mut().spacing.button_padding = vec2(8.0, 1.0);
        match tab {
            Tab::Project => padded(ui, |ui| project_panel(ui, self.doc, self.actions)),
            Tab::Viewer => viewer(ui, self.doc, self.gpu.as_mut().map(|(r, rs)| (&mut **r, *rs))),
            Tab::Properties => {
                let r = self.gpu.as_ref().map(|(r, _)| &**r);
                padded(ui, |ui| properties(ui, self.doc, self.easy, r))
            }
            Tab::Timeline => timeline(ui, self.doc, self.easy, self.peaks),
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
fn group_row(ui: &mut egui::Ui, layer: &mut Layer, g: usize, t: f64, easy: bool, graph_sel: &mut usize, name_w: f32) -> Option<f64> {
    let group = row_info(layer, g);
    let layer_id = layer.id;
    let mut props = group_props(layer, g);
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
    if stopwatch(ui, animated).clicked() {
        for p in props.iter_mut() {
            if animated {
                p.v = p.value_at(t);
                p.keys.clear();
            } else {
                p.toggle_key(t);
                ease_new_key(p, t, 0, easy);
            }
        }
        *graph_sel = g;
    }
    let selected = *graph_sel == g;
    let (rect, resp) = ui.allocate_exact_size(vec2(name_w, ROW), Sense::click());
    let name_font = if selected { theme::medium(12.0) } else { theme::body(12.0) };
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, &group.name, name_font, if selected { TEXT } else { TEXT2 });
    if resp.on_hover_text("Show in the graph editor").clicked() {
        *graph_sel = g;
    }
    let n = props.len();
    for (i, p) in props.iter_mut().enumerate() {
        let mut v = p.value_at(t);
        let unit = if i + 1 == n { group.unit } else { "," };
        if hot_value(ui, ("hot", layer_id, g, i), &mut v, group.speed, group.decimals, unit) {
            let before = p.keys.len();
            p.set_at(t, v);
            ease_new_key(p, t, before, easy);
        }
    }
    jump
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
    for comp in &doc.project.comps {
        row(ui, IconKind::Comp, &comp.name, "Composition", comp.id == active).on_hover_text(format!("{}×{} · {} fps · {:.1} s", comp.width, comp.height, comp.fps, comp.duration));
    }
    let mut add_layer = None;
    for m in &doc.project.media {
        let (icon, kind) = match m.kind {
            MediaKind::Image => (IconKind::Image, "Image"),
            MediaKind::Video => (IconKind::Video, "Video"),
            MediaKind::Audio => (IconKind::Audio, "Audio"),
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
    if ui.add(egui::Button::new("Duplicate").shortcut_text("Ctrl D")).clicked() {
        duplicate_selection(doc);
        ui.close();
    }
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
        if ui.add(egui::Button::new(label).shortcut_text("Ctrl Alt T")).on_hover_text("Bend time with a curve: slow motion, speed ramps, freeze, reverse. Picture and sound follow").clicked() {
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
            l.transform = Transform { x: Prop::new(cw / 2.0), y: Prop::new(ch / 2.0), scale: Prop::new(100.0), rotation: Prop::new(0.0), opacity: Prop::new(100.0) };
        }
        ui.close();
    }
    ui.separator();
    if ui.add(egui::Button::new("Delete").shortcut_text("Del")).clicked() {
        delete_selection(doc);
        ui.close();
    }
}

fn viewer(ui: &mut egui::Ui, doc: &mut Doc, mut gpu: Option<(&mut crate::render::Renderer, &eframe::egui_wgpu::RenderState)>) {
    let full = ui.available_rect_before_wrap();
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
        let (tex, size) = r.render(rs, &comp, &doc.project.media, doc.time, res, doc.playing);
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
        if t < layer.start || t >= layer.end || matches!(layer.kind, LayerKind::Group) {
            continue;
        }
        let Some(w) = km_core::rig::world(&comp, layer.id, t) else { continue };
        if !w.visible {
            continue;
        }
        let size = crate::render::layer_box(layer, gpu.as_ref().map(|(r, _)| &**r), &doc.project.media);
        let p = Placed { id: layer.id, center: frame.min + vec2(w.x as f32, w.y as f32) * s, size: size * w.scale as f32 * s, angle: w.rot as f32 };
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
    if resp.clicked() {
        match resp.interact_pointer_pos().and_then(|pos| hit_test(&placed, pos)) {
            Some(id) => doc.click_select(id, mods),
            None if !mods.command && !mods.shift => doc.select_only(None),
            None => {}
        }
    }
    if resp.drag_started_by(egui::PointerButton::Primary) {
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
    if resp.drag_started_by(egui::PointerButton::Primary) && ui.data(|d| d.get_temp::<bool>(drag_id)).unwrap_or(false) {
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
    bar_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.label(RichText::new(render_info).font(theme::mono(11.0)).color(MUTED));
    });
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
    let mut ungroup_flag = false;
    let mut jump = None;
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
                layer.transform = Transform { x: Prop::new(cw / 2.0), y: Prop::new(ch / 2.0), scale: Prop::new(100.0), rotation: Prop::new(0.0), opacity: Prop::new(100.0) };
            }
        });
    });
    for g in 0..GROUPS.len() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if let Some(tj) = group_row(ui, layer, g, t, easy, &mut graph_sel, 76.0) {
                jump = Some(tj);
            }
        });
    }
    if layer.time_remap.is_some() {
        ui.add_space(8.0);
        widgets::header(ui, "Time");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if let Some(tj) = group_row(ui, layer, GROUPS.len(), t, easy, &mut graph_sel, 96.0) {
                jump = Some(tj);
            }
        });
        ui.label(RichText::new(format!("Speed here {:.0}%  ·  ease the keys in the graph editor to ramp it", layer.speed_at(t))).font(theme::body(11.0)).color(MUTED));
    }
    if !layer.sliders.is_empty() {
        ui.add_space(8.0);
        widgets::header(ui, "Effects");
        for g in GROUPS.len() + layer.time_remap.is_some() as usize..row_count(layer) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if let Some(tj) = group_row(ui, layer, g, t, easy, &mut graph_sel, 96.0) {
                    jump = Some(tj);
                }
            });
        }
    }
    ui.add_space(8.0);
    match &mut layer.kind {
        LayerKind::Text { text, size, color } => {
            widgets::header(ui, "Text");
            ui.add_space(4.0);
            ui.add(egui::TextEdit::multiline(text).desired_rows(2).desired_width(f32::INFINITY).font(theme::body(12.0)));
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
    layer.start = layer.start.max(0.0);
    layer.end = layer.end.max(layer.start + 1.0 / comp_fps);
    if graph_sel != graph_before {
        doc.graph_prop = graph_sel;
    }
    if let Some(tj) = jump {
        doc.time = tj;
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

    if ungroup_flag {
        km_core::rig::ungroup(doc.project.comp_mut(), id, t);
        doc.select_only(None);
    }
    if delete {
        delete_selection(doc);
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
    let size = crate::render::layer_box(layer, renderer, &doc.project.media) * w.scale as f32;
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
    ui.label(RichText::new("Properties: Composition").font(theme::body(12.0)).color(MUTED));
    ui.add_space(4.0);
    ui.add(egui::TextEdit::singleline(&mut comp.name).font(theme::medium(12.0)).frame(egui::Frame::NONE));
    egui::Grid::new("comp").num_columns(2).spacing(vec2(12.0, 2.0)).show(ui, |ui| {
        ui.label(RichText::new("Size").font(theme::body(12.0)).color(TEXT2));
        ui.label(RichText::new(format!("{} × {} px", comp.width, comp.height)).font(theme::mono(12.0)).color(TEXT));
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
    ui.label(RichText::new("Select a layer to see its properties").font(theme::body(12.0)).color(MUTED));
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

fn is_animated(layer: &Layer) -> bool {
    let tr = &layer.transform;
    [&tr.x, &tr.y, &tr.scale, &tr.rotation, &tr.opacity].iter().any(|p| p.animated()) || layer.sliders.iter().any(|s| s.prop.animated())
}

fn timeline(ui: &mut egui::Ui, doc: &mut Doc, easy: bool, peaks: &Peaks) {
    let comp = doc.project.comp().clone();
    let full = ui.available_rect_before_wrap();
    ui.allocate_rect(full, Sense::hover());
    let head = Rect::from_min_size(full.min, vec2(full.width(), HEAD));
    let cols = Rect::from_min_max(pos2(full.min.x, head.max.y), pos2(full.min.x + COLS_W, full.max.y));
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
    let colhead = Rect::from_min_size(cols.min, vec2(COLS_W, RULER));
    p.rect_filled(colhead, 0.0, PANEL);
    for (x, label) in [(46.0, "#"), (70.0, "Layer name"), (200.0, "Value"), (300.0, "Parent")] {
        p.text(pos2(colhead.min.x + x, colhead.center().y), Align2::LEFT_CENTER, label, theme::body(11.0), MUTED);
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
    for layer in &comp.layers {
        if hidden_by_group(layer.id) {
            continue;
        }
        rows.push((layer.id, RowKind::Layer));
        let tid = ui.make_persistent_id(("twirl", layer.id));
        if ui.data(|d| d.get_temp::<bool>(tid)).unwrap_or(is_animated(layer) || doc.selected == Some(layer.id)) {
            for g in 0..row_count(layer) {
                rows.push((layer.id, RowKind::Group(g)));
            }
        }
    }
    let body_top = colhead.max.y;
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
        let r = Rect::from_min_size(pos2(cols.min.x, body_top + i as f32 * ROW), vec2(COLS_W, ROW));
        if matches!(kind, RowKind::Layer) {
            layer_rows.push((*id, r));
        }
        if r.min.y > cols.max.y {
            break;
        }
        let selected = doc.is_selected(*id);
        let li = label_idx(*id);
        let Some(layer) = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == *id) else { continue };
        let mut row_ui = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)));
        row_ui.spacing_mut().item_spacing.x = 4.0;
        row_ui.set_clip_rect(r.intersect(cols));
        match kind {
            RowKind::Layer => {
                if selected {
                    row_ui.painter().rect_filled(r, 0.0, RAISED);
                }
                row_ui.add_space(2.0);
                let visible = layer.visible;
                let eye = icon_button(&mut row_ui, false, if visible { "Hide layer" } else { "Show layer" }, |p, rr, c| widgets::eye_icon(p, rr, c, visible));
                if eye.clicked() {
                    layer.visible = !layer.visible;
                }
                // speaker switch only on layers that carry sound
                let has_sound = matches!(layer.kind, LayerKind::Media { media } if comp.media_has_audio(&doc_media, media));
                if has_sound {
                    let on = layer.audio_on;
                    let sp = icon_button(&mut row_ui, false, if on { "Mute this layer's sound" } else { "Turn this layer's sound on" }, |p, rr, c| widgets::speaker_icon(p, rr, c, on));
                    if sp.clicked() {
                        layer.audio_on = !layer.audio_on;
                    }
                } else {
                    row_ui.add_space(24.0);
                }
                let tid = ui.make_persistent_id(("twirl", *id));
                let open = ui.data(|d| d.get_temp::<bool>(tid)).unwrap_or(is_animated(layer) || selected);
                if twirl(&mut row_ui, open).clicked() {
                    ui.data_mut(|d| d.insert_temp(tid, !open));
                }
                let (chip, _) = row_ui.allocate_exact_size(vec2(10.0, ROW), Sense::hover());
                row_ui.painter().rect_filled(Rect::from_center_size(chip.center(), vec2(9.0, 9.0)), 1.0, LABELS[li % LABELS.len()]);
                row_ui.label(RichText::new(format!("{}", li + 1)).font(theme::mono(11.0)).color(MUTED));
                let depth = km_core::rig::group_depth(&comp, *id);
                row_ui.add_space(depth as f32 * 12.0);
                let kind_now = layer.kind.clone();
                let layer_name = layer.name.clone();
                let layer_parent = layer.parent;
                if matches!(kind_now, LayerKind::Group) {
                    let cid = ui.make_persistent_id(("gcollapse", *id));
                    let closed = ui.data(|d| d.get_temp::<bool>(cid)).unwrap_or(false);
                    let folder = icon_button(&mut row_ui, false, if closed { "Show the layers in this group" } else { "Hide the layers in this group" }, |p, rr, c| {
                        let r = rr.shrink2(vec2(0.0, 1.5));
                        p.rect_stroke(r, 1.0, Stroke::new(1.1, c), StrokeKind::Inside);
                        p.hline(r.min.x..=r.min.x + r.width() * 0.45, r.min.y - 1.5, Stroke::new(1.1, c));
                        if !closed {
                            p.hline(r.x_range(), r.min.y + 3.0, Stroke::new(1.1, c));
                        }
                    });
                    if folder.clicked() {
                        ui.data_mut(|d| d.insert_temp(cid, !closed));
                    }
                } else if matches!(kind_now, LayerKind::Null) {
                    let (nb, _) = row_ui.allocate_exact_size(vec2(12.0, ROW), Sense::hover());
                    let b = Rect::from_center_size(nb.center(), vec2(9.0, 9.0));
                    row_ui.painter().rect_stroke(b, 0.0, Stroke::new(1.0, Color32::from_rgb(0xD9, 0x5B, 0x5B)), StrokeKind::Inside);
                }
                // name: click selects, drag up or down reorders the stack (all selected layers move together)
                let name_w = (r.max.x - 92.0 - row_ui.cursor().min.x).max(40.0);
                let (nr, nresp) = row_ui.allocate_exact_size(vec2(name_w, ROW), Sense::click_and_drag());
                row_ui.painter().text(nr.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, &layer_name, theme::medium(12.0), TEXT);
                if nresp.clicked() {
                    doc.click_select(*id, ui.input(|i| i.modifiers));
                } else if nresp.secondary_clicked() && !doc.is_selected(*id) {
                    doc.select_only(Some(*id));
                }
                if nresp.drag_started() {
                    if !doc.is_selected(*id) {
                        doc.select_only(Some(*id));
                    }
                    ui.data_mut(|d| d.insert_temp(reorder_id, true));
                }
                if nresp.drag_stopped() {
                    reorder_drop = Some(*id);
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
                if whip.drag_started() {
                    if !doc.is_selected(*id) {
                        doc.select_only(Some(*id));
                    }
                    ui.data_mut(|d| d.insert_temp(whip_id, Some(whip.rect.center())));
                }
                if whip.drag_stopped() {
                    whip_drop = Some(*id);
                }
                let pn = parent_name.map(|n| if n.chars().count() > 9 { format!("{}…", n.chars().take(8).collect::<String>()) } else { n }).unwrap_or_else(|| "None".into());
                row_ui.label(RichText::new(pn).font(theme::body(11.0)).color(MUTED));
            }
            RowKind::Group(g) => {
                row_ui.add_space(28.0);
                if let Some(tj) = group_row(&mut row_ui, layer, *g, t, easy, &mut graph_sel, if *g < GROUPS.len() { 80.0 } else { 96.0 }) {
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
        doc.time = comp.snap(t_of(pos.x).clamp(0.0, comp.duration));
        doc.playing = false;
    }
    let (ws, we) = comp.work();
    let wresp = ui.interact(work_bar, ui.make_persistent_id("work_area"), Sense::drag());
    let mode_id = ui.make_persistent_id("work_mode");
    if wresp.drag_started()
        && let Some(pos) = wresp.interact_pointer_pos()
    {
        let mode = if (pos.x - x_of(ws)).abs() < 8.0 { 1 } else if (pos.x - x_of(we)).abs() < 8.0 { 2 } else { 3 };
        ui.data_mut(|d| d.insert_temp(mode_id, mode));
    }
    if let Some(pos) = wresp.hover_pos() {
        let near = (pos.x - x_of(ws)).abs() < 8.0 || (pos.x - x_of(we)).abs() < 8.0;
        ui.ctx().set_cursor_icon(if near { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::Grab });
    }
    if wresp.dragged() {
        let dt = (wresp.drag_delta().x / px_per_s) as f64;
        let mode = ui.data(|d| d.get_temp::<i32>(mode_id)).unwrap_or(3);
        let pos_t = wresp.interact_pointer_pos().map(|p| t_of(p.x)).unwrap_or(ws);
        let c = doc.project.comp_mut();
        match mode {
            1 => c.set_work(pos_t, we),
            2 => c.set_work(ws, pos_t),
            _ => {
                let len = we - ws;
                let start = (c.work_start + dt).clamp(0.0, c.duration - len);
                c.work_start = start;
                c.work_end = Some(start + len);
            }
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
    let mut band = 0;
    let mut y = body.min.y;
    while y < body.max.y {
        if band % 2 == 1 {
            lp.rect_filled(Rect::from_min_size(pos2(body.min.x, y), vec2(body.width(), ROW)), 0.0, Color32::from_white_alpha(3));
            ui.painter().rect_filled(Rect::from_min_size(pos2(cols.min.x, y), vec2(COLS_W, ROW)), 0.0, Color32::from_white_alpha(3));
        }
        band += 1;
        y += ROW;
    }
    if doc.show_graph {
        if let Some(tj) = graph_editor(ui, doc, &comp, body, &x_of, &t_of, peaks) {
            jump = Some(tj);
        }
    } else {
        for (i, (id, kind)) in rows.iter().enumerate() {
            let r = Rect::from_min_size(pos2(body.min.x, body.min.y + i as f32 * ROW), vec2(body.width(), ROW));
            let Some(layer) = comp.layers.iter().find(|l| l.id == *id) else { continue };
            match kind {
                RowKind::Layer => {
                    let bar = Rect::from_min_max(pos2(x_of(layer.start), r.min.y + 3.0), pos2(x_of(layer.end), r.max.y - 3.0));
                    // click a row to select its layer; drag the bar to slide it in time (keys move with it)
                    let row_resp = ui.interact(r, ui.make_persistent_id(("lane_row", *id)), Sense::click());
                    let bar_resp = ui.interact(bar.intersect(r), ui.make_persistent_id(("lane_bar", *id)), Sense::click_and_drag());
                    let mods = ui.input(|i| i.modifiers);
                    if row_resp.clicked() || bar_resp.clicked() || bar_resp.drag_started() {
                        doc.click_select(*id, mods);
                    } else if (row_resp.secondary_clicked() || bar_resp.secondary_clicked()) && !doc.is_selected(*id) {
                        doc.select_only(Some(*id));
                    }
                    let origin_id = ui.make_persistent_id(("lane_drag", *id));
                    if bar_resp.drag_started() {
                        ui.data_mut(|d| d.insert_temp(origin_id, (layer.start, 0.0f32)));
                    }
                    if bar_resp.hovered() || bar_resp.dragged() {
                        ui.ctx().set_cursor_icon(if bar_resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
                    }
                    if bar_resp.dragged_by(egui::PointerButton::Primary)
                        && let Some((orig, dx)) = ui.data(|d| d.get_temp::<(f64, f32)>(origin_id))
                    {
                        let dx = dx + bar_resp.drag_delta().x;
                        ui.data_mut(|d| d.insert_temp(origin_id, (orig, dx)));
                        let mut target = comp.snap(orig + (dx / px_per_s) as f64);
                        // snap the bar's in or out point to the playhead, markers, work area and other layers (Alt: free)
                        if !ui.input(|i| i.modifiers.alt) {
                            let len = layer.end - layer.start;
                            let mut cands: Vec<f64> = vec![doc.time, 0.0, comp.duration, comp.work().0, comp.work().1];
                            cands.extend(comp.markers.iter().map(|m| m.t));
                            for o in comp.layers.iter().filter(|o| !doc.is_selected(o.id)) {
                                cands.extend([o.start, o.end]);
                                cands.extend(o.markers.iter().map(|m| m.t));
                            }
                            let tol = 8.0 / px_per_s as f64;
                            let mut best: Option<f64> = None;
                            for c in cands {
                                for edge in [target, target + len] {
                                    let d = c - edge;
                                    if d.abs() < tol && best.is_none_or(|b| d.abs() < b.abs()) {
                                        best = Some(d);
                                    }
                                }
                            }
                            if let Some(d) = best {
                                target += d;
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
                    bar_resp.context_menu(|ui| layer_menu(ui, doc));
                    row_resp.context_menu(|ui| layer_menu(ui, doc));
                    let c = LABELS[label_idx(*id) % LABELS.len()];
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
                    for kt in group_key_times(group_props_ref(layer, *g)) {
                        let on = (kt - doc.time).abs() < 0.5 / comp.fps;
                        let fill = if on { widgets::hot_color() } else { Color32::from_rgb(0xB4, 0xB4, 0xB8) };
                        diamond(&lp, pos2(x_of(kt), r.center().y), 4.5, fill, Stroke::new(1.0, DEEP));
                    }
                }
            }
            lp.hline(r.x_range(), r.max.y, Stroke::new(1.0, Color32::from_white_alpha(5)));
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
    let layer = doc.project.comp_mut().layers.iter_mut().find(|l| l.id == id)?;
    let g = doc.graph_prop.min(row_count(layer) - 1);
    let group = row_info(layer, g);
    let remap_row = is_remap_row(layer, g);
    let mut props = group_props(layer, g);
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
    if (resp.drag_started() || resp.clicked())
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
    if resp.dragged()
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
    if !ui.ctx().text_edit_focused() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F9)) {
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
