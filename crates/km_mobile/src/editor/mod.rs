//! The phone editor (Vault: 75 - Mobile (Android), design v3), in the desktop's order:
//! top bar → viewer + viewer bar → tools → panels → panel tabs.
//! - Panels: Timeline, Properties, Effects, Project, Audio. One at a time, or two stacked
//!   (long-press a tab). The bar between two panels resizes them; a panel's grip resizes the
//!   viewer (drag it up past the viewer to give the panels the whole screen) or swaps the panels.
//! - Desktop mode (Settings), phone sideways: the PC layout, with the same panels.
mod effects;
mod expr;
mod graph;
mod menu;
mod misc;
mod pad;
mod props;
mod timeline;
mod undo;
mod viewer;

use crate::ui::{self, Icon, R, TOUCH};
use egui::{Align2, Color32, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, pos2, vec2};
use km_core::anim::Prop;
use km_core::project::{Layer, LayerKind, LightKind, Material, Primitive, Project};
use km_engine::render::Renderer;
use km_engine::theme::{self, BRAND, BRAND_LINE, BRAND_TEXT, MUTED, TEXT, TEXT2};
use crate::ui::{LINE, PANEL};
use uuid::Uuid;

/// Label colors, the same as the desktop timeline.
const LABELS: [Color32; 6] = [
    Color32::from_rgb(0xA8, 0x4B, 0x4B),
    Color32::from_rgb(0xA8, 0x8E, 0x45),
    Color32::from_rgb(0x4A, 0x6E, 0xB8),
    Color32::from_rgb(0x4E, 0x91, 0x6B),
    Color32::from_rgb(0x84, 0x5E, 0xA8),
    Color32::from_rgb(0x4E, 0x8E, 0x9A),
];

/// Every keyframable row of a layer: (row name, its props).
/// Shared across Timeline, Keyframe copy/paste, Graph Editor, and Expression Editor.
pub(crate) fn layer_rows(l: &Layer) -> Vec<(String, Vec<&Prop>)> {
    let tf = &l.transform;
    let mut v: Vec<(String, Vec<&Prop>)> = vec![
        ("Position".into(), vec![&tf.x, &tf.y]),
        ("Scale".into(), [Some(&tf.scale), tf.scale_y.as_ref()].into_iter().flatten().collect()),
        ("Rotation".into(), vec![&tf.rotation]),
        ("Opacity".into(), vec![&tf.opacity]),
    ];
    if let Some(th) = &l.three {
        v.extend([("Position Z".into(), vec![&th.z]), ("X Rotation".into(), vec![&th.rot_x]), ("Y Rotation".into(), vec![&th.rot_y])]);
        if l.kind == LayerKind::Camera {
            v.extend([("Zoom".into(), vec![&th.zoom]), ("Focus distance".into(), vec![&th.focus]), ("Depth blur".into(), vec![&th.blur])]);
        }
    }
    if let Some(p) = &l.time_remap {
        v.push(("Time remap".into(), vec![p]));
    }
    match &l.kind {
        LayerKind::Vector(sh) => v.extend(sh.props().into_iter().map(|(n, _, p)| (n, vec![p]))),
        LayerKind::Particles(ps) => v.extend(ps.props().into_iter().map(|(n, _, p)| (format!("Particles › {n}"), vec![p]))),
        _ => {}
    }
    for sl in &l.sliders {
        v.push((sl.name.clone(), vec![&sl.prop]));
    }
    for m in &l.masks {
        v.push((format!("{} › Feather", m.name), vec![&m.feather]));
        v.push((format!("{} › Opacity", m.name), vec![&m.opacity]));
        v.push((format!("{} › Expansion", m.name), vec![&m.expansion]));
    }
    for e in &l.effects {
        let defs = e.kind.params();
        for (pi, p) in e.params.iter().enumerate() {
            let pname = defs.get(pi).map(|d| d.name).unwrap_or("Param");
            v.push((format!("{} › {pname}", e.kind.name()), vec![p]));
        }
    }
    v
}

/// Same rows as `layer_rows`, mutable, in the exact same order.
pub(crate) fn layer_rows_mut(l: &mut Layer) -> Vec<(String, Vec<&mut Prop>)> {
    let kind_names: Vec<String> = match &l.kind {
        LayerKind::Vector(sh) => sh.props().into_iter().map(|(n, _, _)| n).collect(),
        LayerKind::Particles(ps) => ps.props().into_iter().map(|(n, _, _)| format!("Particles › {n}")).collect(),
        _ => Vec::new(),
    };
    let is_camera = l.kind == LayerKind::Camera;
    let tf = &mut l.transform;
    let mut v: Vec<(String, Vec<&mut Prop>)> = vec![
        ("Position".into(), vec![&mut tf.x, &mut tf.y]),
        ("Scale".into(), [Some(&mut tf.scale), tf.scale_y.as_mut()].into_iter().flatten().collect()),
        ("Rotation".into(), vec![&mut tf.rotation]),
        ("Opacity".into(), vec![&mut tf.opacity]),
    ];
    if let Some(th) = &mut l.three {
        v.extend([("Position Z".into(), vec![&mut th.z]), ("X Rotation".into(), vec![&mut th.rot_x]), ("Y Rotation".into(), vec![&mut th.rot_y])]);
        if is_camera {
            v.extend([("Zoom".into(), vec![&mut th.zoom]), ("Focus distance".into(), vec![&mut th.focus]), ("Depth blur".into(), vec![&mut th.blur])]);
        }
    }
    if let Some(p) = &mut l.time_remap {
        v.push(("Time remap".into(), vec![p]));
    }
    match &mut l.kind {
        LayerKind::Vector(sh) => v.extend(kind_names.into_iter().zip(sh.props_mut()).map(|(n, p)| (n, vec![p]))),
        LayerKind::Particles(ps) => v.extend(kind_names.into_iter().zip(ps.props_mut()).map(|(n, p)| (n, vec![p]))),
        _ => {}
    }
    for sl in &mut l.sliders {
        v.push((sl.name.clone(), vec![&mut sl.prop]));
    }
    for m in &mut l.masks {
        let mn = m.name.clone();
        v.push((format!("{mn} › Feather"), vec![&mut m.feather]));
        v.push((format!("{mn} › Opacity"), vec![&mut m.opacity]));
        v.push((format!("{mn} › Expansion"), vec![&mut m.expansion]));
    }
    for e in &mut l.effects {
        let ename = e.kind.name();
        let defs = e.kind.params();
        for (pi, p) in e.params.iter_mut().enumerate() {
            let pname = defs.get(pi).map(|d| d.name).unwrap_or("Param");
            v.push((format!("{ename} › {pname}"), vec![p]));
        }
    }
    v
}

/// Enter a nested comp (Pre-compose), remembering where we came from.
pub(crate) fn enter_comp(project: &mut Project, st: &mut EditState, target: Uuid) {
    if project.active_comp != target && project.comps.iter().any(|c| c.id == target) {
        st.comp_stack.push(project.active_comp);
        project.active_comp = target;
        st.selected = None;
        st.selected_mask = None;
        st.key_pick = None;
        st.pps = 0.0;
    }
}

/// Go back to the parent comp (or the main comp).
pub(crate) fn exit_comp(project: &mut Project, st: &mut EditState) {
    let target = st.comp_stack.pop().filter(|id| project.comps.iter().any(|c| c.id == *id)).unwrap_or_else(|| project.comps[0].id);
    project.active_comp = target;
    st.selected = None;
    st.selected_mask = None;
    st.key_pick = None;
    st.pps = 0.0;
}

pub fn label_color(l: &Layer) -> Color32 {
    LABELS[l.label_index() % LABELS.len()]
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Panel {
    Timeline,
    Properties,
    Effects,
    Graph,
    Project,
    Audio,
    /// the panels that don't fit in the bottom bar, as a page of tiles
    More,
}

impl Panel {
    /// the bottom bar; the rest live under More
    const TABS: [Panel; 5] = [Panel::Timeline, Panel::Properties, Panel::Effects, Panel::Graph, Panel::More];
    const MORE: [Panel; 2] = [Panel::Project, Panel::Audio];

    fn name(self) -> &'static str {
        match self {
            Panel::Timeline => "Timeline",
            Panel::Properties => "Properties",
            Panel::Effects => "Effects",
            Panel::Project => "Project",
            Panel::Audio => "Audio",
            Panel::Graph => "Graph",
            Panel::More => "More",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Panel::Timeline => Icon::Timeline,
            Panel::Properties => Icon::Sliders,
            Panel::Effects => Icon::Sparkle,
            Panel::Project => Icon::Folder,
            Panel::Audio => Icon::Music,
            Panel::Graph => Icon::Graph,
            Panel::More => Icon::More,
        }
    }
}

pub struct EditState {
    pub selected: Option<Uuid>,
    /// multi-select mode in the timeline + extra selected layer ids
    pub multi_mode: bool,
    pub multi: Vec<Uuid>,
    /// true while actively dragging the playhead (keeps preview fast & smooth while scrubbing)
    pub scrubbing: bool,
    pub scrub_t: f64,
    pub scrub_last_render: f64,
    /// sensitivity (0..1) for beat detection in the Audio panel
    pub beat_sens: f32,
    /// timeline: points per second (0 = fit on the next frame), first second shown, rows scrolled
    pps: f32,
    lanes_w: f32,
    view_t0: f64,
    row_off: f32,
    /// a timeline drag goes one way only, decided when it starts (true = sideways)
    drag_axis: Option<bool>,
    /// layers whose keyframed properties show under them (double-tap the row; the desktop's U)
    expanded: Vec<Uuid>,
    /// collapsed Group layers in the timeline
    collapsed_groups: Vec<Uuid>,
    /// a keyframe or layer bar being dragged in the timeline
    grab: Option<timeline::Grab>,
    work_grab: Option<timeline::WorkGrab>,
    /// the Shape tool's strip of shapes is open (its middle on screen), and the + Layer strip
    shape_menu: Option<f32>,
    add_menu: Option<f32>,
    /// the To-playhead strip (cut / move a layer's ends to the playhead, jump between markers)
    /// the Playhead strip, opened above this spot (the top of the timeline's Playhead button)
    head_menu: Option<Pos2>,
    /// the playhead stays in the middle of the timeline and a sideways drag moves time under it
    pub lock_head: bool,
    /// bring the playhead into the timeline's view once (after a jump)
    reveal: bool,
    /// the move / rotate pad in place of the panels
    pub pad: Option<pad::Mode>,
    /// the Pad's move while a finger is on it, before Snap (the viewer places the layer)
    pub pad_raw: Option<(f64, f64)>,
    /// the tool strip in one scrolling row or two rows (Settings)
    pub tool_rows: u8,
    /// the preview shows the 3D Custom view (a free camera) instead of the comp's camera
    pub custom_view: bool,
    pub orbit: viewer::Orbit,
    /// the pad's cursor for the Pen, in comp px
    pen_cursor: Option<[f64; 2]>,
    /// the viewer's screen points per comp pixel (last frame)
    view_scale: f32,
    /// the keyframe tapped in the timeline (its eases and copy / paste show over it), and the
    /// copied keys: (row name, prop of the row, key)
    key_pick: Option<timeline::KeyPick>,
    key_clip: Vec<(String, usize, km_core::anim::Key)>,
    pub(crate) pen: Option<viewer::Pen>,
    pub(crate) mask_pen: Option<viewer::MaskPen>,
    mask_grab: Option<viewer::MaskGrab>,
    path_grab: Option<viewer::PathGrab>,
    pub(crate) selected_mask: Option<usize>,
    /// auto-scroll Properties to this newly added or tapped effect
    pub(crate) scroll_to_fx: Option<Uuid>,
    /// open expression editor sheet
    pub(crate) expr_edit: Option<expr::ExprEdit>,
    /// breadcrumb stack of parent comps when editing a precomp
    pub(crate) comp_stack: Vec<Uuid>,
    /// hold on a layer: Move or Open; a layer being moved in the stack
    choice: Option<timeline::Choice>,
    lift: Option<timeline::Lift>,
    /// snapping: layers to the comp's middle and edges in the viewer, times to the playhead
    pub snap: bool,
    /// viewer zoom (1 = fit) and pan in points, and the unsnapped spot of a layer being dragged
    vzoom: f32,
    vpan: egui::Vec2,
    drag_raw: Option<(f64, f64)>,
    /// a handle of the picked layer's box being dragged; who two fingers move (true = the layer)
    handle: Option<viewer::HandleGrab>,
    pinch_layer: Option<bool>,
    /// preview resolution (index into QUALITY), kept in the app
    pub quality: usize,
    /// a layer's long-press menu
    menu: Option<menu::LayerMenu>,
    /// an effect or preset being carried to a layer, and the layer under the finger this frame
    dnd: Option<Drag>,
    /// the layer whose box last popped in
    sel_pop: Option<Uuid>,
    /// preview sound off (export is not affected)
    pub muted: bool,
    /// the open panels (one or two, top first), which one tabs replace, and how they share room
    panels: Vec<Panel>,
    active: usize,
    split: f32,
    hidden: [bool; 2],
    /// panels take the whole screen (viewer and tools hidden)
    maximized: bool,
    viewer_h: Option<f32>,
    /// Desktop mode: the panel on the left and on the right
    desk_left: Panel,
    desk_right: Panel,
    fx_search: String,
    /// Graph editor: which property (index into its list) and which key is picked
    graph_prop: usize,
    graph_key: Option<usize>,
    /// graph zoom (time from, to, value from, to); None = fit the curve. And what a drag moves.
    graph_view: Option<(f64, f64, f64, f64)>,
    graph_grab: Option<graph::GraphGrab>,
    /// closed sections in Properties / Effects, by name
    closed: Vec<String>,
    undo: Vec<Project>,
    redo: Vec<Project>,
    /// the project as it was when the current touch began (one undo step per gesture)
    pending: Option<Project>,
    /// the text field the last undo step was typed in: typing on there stays one step
    typed_in: Option<egui::Id>,
    /// media whose file is gone, looked up every two seconds
    missing: Vec<Uuid>,
    missing_at: f64,
    /// Undo (false) or Redo (true) was tapped; it runs once this frame's own edits are kept
    step: Option<bool>,
}

impl Default for EditState {
    fn default() -> Self {
        EditState {
            selected: None,
            multi_mode: false,
            multi: Vec::new(),
            scrubbing: false,
            scrub_t: 0.0,
            scrub_last_render: -1.0,
            beat_sens: 0.55,
            pps: 0.0,
            lanes_w: 0.0,
            view_t0: 0.0,
            row_off: 0.0,
            drag_axis: None,
            expanded: Vec::new(),
            collapsed_groups: Vec::new(),
            grab: None,
            work_grab: None,
            shape_menu: None,
            add_menu: None,
            head_menu: None,
            lock_head: false,
            reveal: false,
            pad: None,
            pad_raw: None,
            tool_rows: 1,
            custom_view: false,
            orbit: Default::default(),
            pen_cursor: None,
            view_scale: 1.0,
            key_pick: None,
            key_clip: Vec::new(),
            pen: None,
            mask_pen: None,
            mask_grab: None,
            path_grab: None,
            selected_mask: None,
            scroll_to_fx: None,
            expr_edit: None,
            comp_stack: Vec::new(),
            choice: None,
            lift: None,
            snap: true,
            vzoom: 1.0,
            vpan: egui::Vec2::ZERO,
            drag_raw: None,
            handle: None,
            pinch_layer: None,
            quality: 0,
            menu: None,
            dnd: None,
            sel_pop: None,
            muted: false,
            panels: vec![Panel::Timeline],
            active: 0,
            split: 0.5,
            hidden: [false; 2],
            maximized: false,
            viewer_h: None,
            desk_left: Panel::Project,
            desk_right: Panel::Properties,
            fx_search: String::new(),
            graph_prop: 0,
            graph_key: None,
            graph_view: None,
            graph_grab: None,
            closed: vec!["Motion".into(), "Distort".into(), "Blur & Sharpen".into(), "Color".into(), "Stylize".into(), "Generate".into(), "Keying".into(), "Channel".into(), "Transition".into(), "Text".into(), "Audio".into()],
            undo: Vec::new(),
            redo: Vec::new(),
            pending: None,
            typed_in: None,
            missing: Vec::new(),
            missing_at: f64::MIN,
            step: None,
        }
    }
}

impl EditState {
    fn is_open(&self, name: &str) -> bool {
        !self.closed.iter().any(|c| c == name)
    }

    fn flip(&mut self, name: &str) {
        match self.closed.iter().position(|c| c == name) {
            Some(i) => {
                self.closed.remove(i);
            }
            None => self.closed.push(name.to_owned()),
        }
    }
}

/// All currently selected layer IDs in comp order (primary + multi-select).
pub(crate) fn selected_ids(st: &EditState, comp: &km_core::project::Comp) -> Vec<Uuid> {
    let mut ids: Vec<Uuid> = comp
        .layers
        .iter()
        .filter(|l| st.selected == Some(l.id) || st.multi.contains(&l.id))
        .map(|l| l.id)
        .collect();
    if ids.is_empty()
        && let Some(id) = st.selected
        && comp.layers.iter().any(|l| l.id == id)
    {
        ids.push(id);
    }
    ids
}

pub struct Env<'a> {
    pub renderer: Option<&'a mut Renderer>,
    pub rs: Option<&'a eframe::egui_wgpu::RenderState>,
    pub desktop: bool,
    pub audio_cache: Option<&'a std::collections::HashMap<std::path::PathBuf, km_engine::audio::Decoded>>,
}

/// Where the app leaves the effect library's pictures (egui data, `Arc<HashMap<name, texture>>`).
pub const FX_THUMBS: &str = "fx_thumbs";

impl EditState {
    /// Check now which files are gone, not at the next look.
    pub(crate) fn look_for_missing(&mut self) {
        self.missing_at = f64::MIN;
    }

    /// The effect library is on screen (its pictures are being made).
    pub fn shows_effects(&self) -> bool {
        self.panels.contains(&Panel::Effects) || self.desk_right == Panel::Effects
    }
}

pub enum Out {
    None,
    Back,
    Export,
    /// open the gallery to add a photo or video layer
    AddMedia,
    /// open the gallery for a file to put in this media item's place
    Replace(Uuid),
    /// the frame at the playhead becomes the project's cover
    Cover,
    Toast(String),
}

/// What every panel gets.
pub struct Ctx<'a> {
    pub project: &'a mut Project,
    pub st: &'a mut EditState,
    pub t: f64,
    pub time: &'a mut f64,
    pub playing: &'a mut bool,
    pub out: &'a mut Out,
    pub compact: bool,
    pub audio_cache: Option<&'a std::collections::HashMap<std::path::PathBuf, km_engine::audio::Decoded>>,
}

pub fn show(ui: &mut Ui, area: Rect, project: &mut Project, st: &mut EditState, env: Env, time: &mut f64, playing: &mut bool) -> Out {
    let mut out = Out::None;
    let before = project.clone();
    let touching = ui.ctx().input(|i| i.pointer.any_down());
    let now = ui.input(|i| i.time);
    if now - st.missing_at > 2.0 {
        st.missing_at = now;
        st.missing = project.media.iter().filter(|m| !m.path.exists()).map(|m| m.id).collect();
    }
    let comp = project.comp();
    let frame = 1.0 / comp.fps;
    let t = comp.snap(*time).min(comp.duration - frame).max(0.0);
    if st.selected.is_some_and(|id| !comp.layers.iter().any(|l| l.id == id)) {
        st.selected = None;
    }
    st.multi.retain(|id| comp.layers.iter().any(|l| l.id == *id));
    if !touching {
        st.scrubbing = false;
    }
    let desktop = env.desktop;
    let audio_cache = env.audio_cache;
    // Only clear target while finger is still down; on the Android release frame (!touching),
    // keep the last hovered target so dropping onto a highlighted layer always succeeds.
    if touching && let Some(d) = &mut st.dnd {
        d.target = None;
    }
    if desktop {
        desktop_layout(ui, area, project, st, env, t, time, playing, &mut out);
    } else {
        phone_layout(ui, area, project, st, env, t, time, playing, &mut out);
    }
    {
        let mut c = Ctx { project, st, t, time, playing, out: &mut out, compact: desktop, audio_cache };
        drag_frame(ui, area, &mut c);
        menu::show(ui, area, &mut c);
        expr::show(ui, area, &mut c);
    }
    // one undo step per change, or per whole gesture while a finger is down, or per text typed in
    // one field; looking into a pre-comp and out again is no change
    let nav = before.active_comp != project.active_comp;
    let mut was = before;
    let from = std::mem::replace(&mut was.active_comp, project.active_comp);
    if *project != was {
        was.active_comp = from;
        st.pending.get_or_insert(was);
        // ensure the viewer redraws on the very next frame after any edit (e.g. adding an effect)
        ui.ctx().request_repaint();
    } else if nav {
        ui.ctx().request_repaint();
    }
    if !touching && let Some(b) = st.pending.take() {
        let typing = ui.ctx().input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Key { .. } | egui::Event::Ime(_) | egui::Event::Paste(_))));
        let field = ui.ctx().memory(|m| m.focused()).filter(|_| typing);
        if field.is_some() && field == st.typed_in {
            st.redo.clear();
        } else {
            undo::keep(st, b);
        }
        st.typed_in = field;
    }
    if let Some(redo) = st.step.take() {
        let icon = if redo { Icon::Redo } else { Icon::Undo };
        let word = if redo { "Redo" } else { "Undo" };
        match undo::step(project, st, redo) {
            Some(what) => ui::tell(ui.ctx(), icon, format!("{word}: {what}")),
            None => ui::tell(ui.ctx(), icon, format!("Nothing to {}", word.to_lowercase())),
        }
        ui.ctx().request_repaint();
    }
    out
}

pub(crate) use undo::{remember, step};

/// The phone's Back in the editor: closes or leaves the one thing on top and says what that was;
/// None = nothing is open, so the editor itself is left.
pub(crate) fn back(project: &mut Project, st: &mut EditState) -> Option<String> {
    let closed = if st.expr_edit.take().is_some() {
        "Closed the expression"
    } else if st.menu.take().is_some() || st.choice.take().is_some() {
        "Closed the layer menu"
    } else if st.shape_menu.take().is_some() {
        "Closed the shapes"
    } else if st.add_menu.take().is_some() {
        "Closed the layer list"
    } else if st.head_menu.take().is_some() {
        "Closed the playhead tools"
    } else if st.key_pick.take().is_some() {
        "Closed the keyframe tools"
    } else if let Some(pen) = st.pen.take() {
        let was = project.clone();
        viewer::pen_end(project, st, &pen);
        if *project != was {
            undo::keep(st, was);
        }
        "Put the Pen away"
    } else if st.mask_pen.take().is_some() {
        "Put the Mask Pen away"
    } else if st.pad.take().is_some() {
        "Closed the Pad"
    } else if st.multi_mode {
        st.multi_mode = false;
        st.multi.clear();
        "Left Multi"
    } else if st.maximized {
        st.maximized = false;
        "Showing the preview again"
    } else if !st.panels.contains(&Panel::Timeline) {
        open_panel(st, Panel::Timeline);
        "Back to the Timeline"
    } else if in_precomp(project) {
        exit_comp(project, st);
        return Some(format!("Back to {}", project.comp().name));
    } else {
        return None;
    };
    Some(closed.to_owned())
}

fn in_precomp(project: &Project) -> bool {
    project.comps.len() > 1 && project.active_comp != project.comps[0].id
}

/// Top bar: back, name and size, undo, redo, Export.
fn top_bar(ui: &mut Ui, r: Rect, project: &mut Project, st: &mut EditState, out: &mut Out) {
    ui.painter().rect_filled(r, 0.0, PANEL);
    ui.painter().hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0, LINE));
    let mut tui = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(6.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    tui.spacing_mut().item_spacing.x = 0.0;
    if ui::icon_button_sized(&mut tui, Icon::Back, TEXT2, vec2(40.0, TOUCH), 20.0).clicked() {
        if in_precomp(project) {
            exit_comp(project, st);
        } else {
            *out = Out::Back;
        }
    }
    let in_precomp = in_precomp(project);
    let comp = project.comp();
    let name_w = (tui.available_width() - 80.0 - 92.0).max(40.0);
    // tap the name: the comp's settings (size, fps, length) in Properties
    let (nr, nresp) = tui.allocate_exact_size(vec2(name_w, r.height()), Sense::click());
    let title = if in_precomp { format!("← {}", comp.name) } else { project.name.clone() };
    ui::text_fit(tui.painter(), pos2(nr.min.x, nr.center().y - 8.0), &title, theme::medium(15.0), if in_precomp { BRAND_TEXT } else { TEXT }, name_w);
    let meta = format!("{} · {}×{} · {} fps", comp.name, comp.width, comp.height, comp.fps);
    let mw = tui.painter().layout_no_wrap(meta.clone(), theme::mono(10.0), MUTED).size().x.min(name_w - 16.0);
    ui::text_fit(tui.painter(), pos2(nr.min.x, nr.center().y + 10.0), &meta, theme::mono(10.0), MUTED, name_w - 16.0);
    ui::icon(tui.painter(), Rect::from_center_size(pos2(nr.min.x + mw + 9.0, nr.center().y + 10.0), vec2(12.0, 12.0)), Icon::Chevron, MUTED);
    if nresp.clicked() {
        st.selected = None;
        open_panel(st, Panel::Properties);
    }
    let (cu, cr) = (!st.undo.is_empty(), !st.redo.is_empty());
    if ui::icon_button_sized(&mut tui, Icon::Undo, if cu { TEXT2 } else { MUTED.gamma_multiply(0.5) }, vec2(40.0, TOUCH), 20.0).clicked() {
        st.step = Some(false);
    }
    if ui::icon_button_sized(&mut tui, Icon::Redo, if cr { TEXT2 } else { MUTED.gamma_multiply(0.5) }, vec2(40.0, TOUCH), 20.0).clicked() {
        st.step = Some(true);
    }
    tui.add_space(6.0);
    if ui::button(&mut tui, "Export", true, vec2(80.0, 34.0), None).clicked() {
        *out = Out::Export;
    }
}

const SHAPES: [&str; 6] = ["Rectangle", "Rounded", "Ellipse", "Star", "Polygon", "Pen"];

/// A small drawing of shape `k` of SHAPES.
fn shape_glyph(p: &egui::Painter, r: Rect, k: usize, col: Color32) {
    let st = Stroke::new(1.7, col);
    let c = r.center();
    let ring = |n: usize, outer: f32, inner: f32| -> Vec<Pos2> {
        (0..n * 2)
            .map(|i| {
                let a = i as f32 * std::f32::consts::PI / n as f32 - std::f32::consts::FRAC_PI_2;
                let rad = if i % 2 == 0 { outer } else { inner };
                c + vec2(a.cos(), a.sin()) * rad
            })
            .collect()
    };
    match k {
        0 => {
            p.rect_stroke(r.shrink(2.0), 0.0, st, egui::StrokeKind::Middle);
        }
        1 => {
            p.rect_stroke(r.shrink(2.0), 5.0, st, egui::StrokeKind::Middle);
        }
        2 => {
            p.circle_stroke(c, r.width() / 2.0 - 2.0, st);
        }
        3 => {
            p.add(Shape::closed_line(ring(5, r.width() / 2.0, r.width() / 4.6), st));
        }
        4 => {
            p.add(Shape::closed_line(ring(3, r.width() / 2.0 - 1.0, r.width() / 2.0 - 1.0), st));
        }
        _ => {
            // a curve and its two points
            let (a, b) = (r.left_bottom() + vec2(2.0, -3.0), r.right_top() + vec2(-2.0, 3.0));
            p.add(egui::epaint::CubicBezierShape::from_points_stroke([a, pos2(a.x, b.y), pos2(b.x, a.y), b], false, Color32::TRANSPARENT, st));
            p.circle_filled(a, 2.5, col);
            p.circle_filled(b, 2.5, col);
        }
    }
}

/// The Shape tool's strip over the tools row: pick one to add it, or the Pen to draw.
fn shape_strip(ui: &mut Ui, tools: Rect, cell: Option<Rect>, c: &mut Ctx) {
    let Some(ax) = c.st.shape_menu else { return };
    let ctx = ui.ctx().clone();
    let k_open = crate::motion::spring(&ctx, egui::Id::unique("shape_strip_k"), 1.0, crate::motion::POP);
    let bw = 60.0;
    let size = vec2(bw * SHAPES.len() as f32 + 12.0, 66.0);
    let x0 = (ax - size.x / 2.0).clamp(tools.min.x + 6.0, tools.max.x - size.x - 6.0);
    let strip = Rect::from_min_size(pos2(x0, tools.min.y - size.y - 8.0), size);
    let mut pick = None;
    egui::Area::new(egui::Id::unique("shape_strip")).order(egui::Order::Foreground).fixed_pos(strip.min).show(&ctx, |ui| {
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        let r = theme::scaled(r, 0.9 + 0.1 * k_open);
        let p = ui.painter();
        ui::shadow(p, r, 14.0, 12.0, k_open);
        p.rect(r, 14.0, crate::ui::RAISED2, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
        for (k, name) in SHAPES.iter().enumerate() {
            let cr = Rect::from_min_size(pos2(r.min.x + 6.0 + bw * k as f32, r.min.y), vec2(bw, r.height()));
            let resp = ui.interact(cr, ui.scope_id().with(("shape", k)), Sense::click());
            let col = if resp.is_pointer_button_down_on() { BRAND_TEXT } else { TEXT2 };
            shape_glyph(ui.painter(), Rect::from_center_size(pos2(cr.center().x, cr.min.y + 24.0), vec2(20.0, 20.0)), k, col);
            ui.painter().text(pos2(cr.center().x, cr.min.y + 50.0), Align2::CENTER_CENTER, *name, theme::body(11.0), col);
            if resp.clicked() {
                pick = Some(k);
            }
        }
    });
    // a tap anywhere else closes it
    if pick.is_none()
        && ctx.input(|i| i.pointer.any_pressed())
        && let Some(q) = ctx.input(|i| i.pointer.interact_pos())
        && !strip.contains(q)
        && !cell.is_some_and(|cr| cr.contains(q))
    {
        c.st.shape_menu = None;
    }
    let Some(k) = pick else { return };
    c.st.shape_menu = None;
    if k == 5 {
        c.st.pen = Some(viewer::Pen::default());
        c.st.selected = None;
        return;
    }
    use km_core::shape::{Geom, Item, Vector};
    let cp = c.project.comp_mut();
    let side = cp.width.min(cp.height) as f64 * 0.4;
    let geom = match k {
        0 | 1 => {
            let mut g = Item::rect(side, side);
            if let (1, Geom::Rect { round, .. }) = (k, &mut g) {
                round.v = side * 0.18;
            }
            g
        }
        2 => Item::ellipse(side, side),
        3 => Item::star(side / 2.0),
        _ => Item::polygon(side / 2.0),
    };
    let n = cp.layers.iter().filter(|l| matches!(l.kind, LayerKind::Vector(_))).count() + 1;
    let item = Item::new(geom, [0x1C, 0x4F, 0xFD]);
    let name = format!("{} {n}", item.geom.label());
    c.st.selected = Some(cp.add_layer(LayerKind::Vector(Vector { items: vec![item], ..Default::default() }), &name));
    open_panel(c.st, Panel::Properties);
}

const ADD_LAYERS: [&str; 7] = ["Null", "Adjustment", "Particles", "Camera", "Light", "3D Cube", "Solid"];

fn add_glyph(p: &egui::Painter, r: Rect, k: usize, col: Color32) {
    let st = Stroke::new(1.6, col);
    let c = r.center();
    match k {
        0 => {
            // Null: red/accent dashed-look box with crosshair
            p.rect_stroke(r.shrink(2.0), 1.0, st, egui::StrokeKind::Middle);
            p.line_segment([pos2(c.x - 4.0, c.y), pos2(c.x + 4.0, c.y)], st);
            p.line_segment([pos2(c.x, c.y - 4.0), pos2(c.x, c.y + 4.0)], st);
        }
        1 => {
            // Adjustment (Effect Layer): half-filled circle
            p.circle_stroke(c, r.width() / 2.0 - 2.0, st);
            p.text(c, Align2::CENTER_CENTER, "fx", theme::mono(9.0), col);
        }
        2 => {
            // Particles: scattered dots
            for (dx, dy, rad) in [(-4.0, -3.0, 2.2), (3.5, -4.0, 1.8), (0.0, 1.5, 2.5), (-4.5, 4.5, 1.5), (5.0, 3.5, 1.8)] {
                p.circle_filled(c + vec2(dx, dy), rad, col);
            }
        }
        3 => {
            // Camera: body + lens triangle
            let body = Rect::from_min_max(pos2(r.min.x + 1.0, c.y - 5.0), pos2(c.x + 3.0, c.y + 5.0));
            p.rect_stroke(body, 2.0, st, egui::StrokeKind::Middle);
            p.add(Shape::closed_line(vec![pos2(body.max.x + 1.0, c.y), pos2(r.max.x - 1.0, c.y - 4.5), pos2(r.max.x - 1.0, c.y + 4.5)], st));
        }
        4 => {
            // Light: bulb/sun rays
            p.circle_stroke(c, 4.0, st);
            for i in 0..6 {
                let a = i as f32 * std::f32::consts::TAU / 6.0;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * 6.0, c + d * 8.5], st);
            }
        }
        5 => {
            // 3D Cube: hexagon with center Y
            let rad = r.width() * 0.45;
            let pts: Vec<Pos2> = (0..6).map(|i| {
                let a = i as f32 * std::f32::consts::TAU / 6.0 - std::f32::consts::FRAC_PI_2;
                c + vec2(a.cos(), a.sin()) * rad
            }).collect();
            p.add(Shape::closed_line(pts.clone(), st));
            for idx in [1, 3, 5] {
                p.line_segment([c, pts[idx]], st);
            }
        }
        _ => {
            // Solid: filled square
            p.rect_filled(r.shrink(3.0), 2.0, col);
        }
    }
}

/// The "+ Layer" strip: Null, Adjustment, Particles, Camera, Light, 3D Cube, Solid.
fn add_strip(ui: &mut Ui, tools: Rect, cell: Option<Rect>, c: &mut Ctx) {
    let Some(ax) = c.st.add_menu else { return };
    let ctx = ui.ctx().clone();
    let k_open = crate::motion::spring(&ctx, egui::Id::unique("add_strip_k"), 1.0, crate::motion::POP);
    let bw = 64.0;
    let cols = 4usize;
    let rows = ADD_LAYERS.len().div_ceil(cols);
    let size = vec2(bw * cols as f32 + 12.0, 62.0 * rows as f32 + 12.0);
    let x0 = (ax - size.x / 2.0).clamp(tools.min.x + 6.0, tools.max.x - size.x - 6.0);
    let strip = Rect::from_min_size(pos2(x0, (tools.min.y - size.y - 8.0).max(ctx.content_rect().min.y + 8.0)), size);
    let mut pick = None;
    egui::Area::new(egui::Id::unique("add_strip")).order(egui::Order::Foreground).fixed_pos(strip.min).show(&ctx, |ui| {
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        let r = theme::scaled(r, 0.9 + 0.1 * k_open);
        let p = ui.painter();
        ui::shadow(p, r, 14.0, 12.0, k_open);
        p.rect(r, 14.0, crate::ui::RAISED2, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
        for (k, name) in ADD_LAYERS.iter().enumerate() {
            let cr = Rect::from_min_size(pos2(r.min.x + 6.0 + bw * (k % cols) as f32, r.min.y + 6.0 + 62.0 * (k / cols) as f32), vec2(bw, 62.0));
            let resp = ui.interact(cr, ui.scope_id().with(("add_layer", k)), Sense::click());
            let col = if resp.is_pointer_button_down_on() { BRAND_TEXT } else { TEXT2 };
            add_glyph(ui.painter(), Rect::from_center_size(pos2(cr.center().x, cr.min.y + 22.0), vec2(20.0, 20.0)), k, col);
            ui.painter().text(pos2(cr.center().x, cr.min.y + 48.0), Align2::CENTER_CENTER, *name, theme::body(11.0), col);
            if resp.clicked() {
                pick = Some(k);
            }
        }
    });
    if pick.is_none()
        && ctx.input(|i| i.pointer.any_pressed())
        && let Some(q) = ctx.input(|i| i.pointer.interact_pos())
        && !strip.contains(q)
        && !cell.is_some_and(|cr| cr.contains(q))
    {
        c.st.add_menu = None;
    }
    let Some(k) = pick else { return };
    c.st.add_menu = None;
    let cp = c.project.comp_mut();
    let (cw, ch) = (cp.width, cp.height);
    let id = match k {
        0 => {
            let n = cp.layers.iter().filter(|l| l.kind == LayerKind::Null).count() + 1;
            cp.add_layer(LayerKind::Null, &format!("Null {n}"))
        }
        1 => {
            let n = cp.layers.iter().filter(|l| l.adjustment).count() + 1;
            let id = cp.add_layer(LayerKind::Solid { color: [255, 255, 255], width: cw, height: ch }, &format!("Adjustment {n}"));
            if let Some(l) = cp.layers.iter_mut().find(|l| l.id == id) {
                l.adjustment = true;
            }
            *c.out = Out::Toast("Adjustment layer added — add effects to affect layers below".into());
            id
        }
        2 => {
            let n = cp.layers.iter().filter(|l| matches!(l.kind, LayerKind::Particles(_))).count() + 1;
            cp.add_layer(LayerKind::Particles(Default::default()), &format!("Particles {n}"))
        }
        3 => {
            cp.three_d = true;
            let n = cp.layers.iter().filter(|l| l.kind == LayerKind::Camera).count() + 1;
            cp.add_layer(LayerKind::Camera, &format!("Camera {n}"))
        }
        4 => {
            cp.three_d = true;
            let n = cp.layers.iter().filter(|l| matches!(l.kind, LayerKind::Light { .. })).count() + 1;
            let id = cp.add_layer(LayerKind::Light { light: LightKind::Point, color: [255, 255, 255], intensity: 120.0, cone: 60.0, feather: 50.0 }, &format!("Light {n}"));
            if let Some(l) = cp.layers.iter_mut().find(|l| l.id == id)
                && let Some(th) = &mut l.three
            {
                th.z.v = -400.0;
            }
            id
        }
        5 => {
            cp.three_d = true;
            let side = cw.min(ch) as f64 * 0.28;
            let n = cp.layers.iter().filter(|l| matches!(l.kind, LayerKind::Shape { .. })).count() + 1;
            let id = cp.add_layer(LayerKind::Shape { shape: Primitive::Cube, size: [side; 3], color: [0x1C, 0x4F, 0xFD], material: Material::Lit }, &format!("Cube {n}"));
            if let Some(l) = cp.layers.iter_mut().find(|l| l.id == id)
                && let Some(th) = &mut l.three
            {
                th.rot_x.v = 20.0;
                th.rot_y.v = 30.0;
            }
            id
        }
        _ => {
            let n = cp.layers.iter().filter(|l| matches!(l.kind, LayerKind::Solid { .. }) && !l.adjustment).count() + 1;
            cp.add_layer(LayerKind::Solid { color: [0x1C, 0x4F, 0xFD], width: cw, height: ch }, &format!("Solid {n}"))
        }
    };
    c.st.selected = Some(id);
    if k == 1 {
        open_panel(c.st, Panel::Effects);
    } else {
        open_panel(c.st, Panel::Properties);
    }
}

/// Height of the tools row (icon over its name).
pub const TOOLS_H: f32 = 58.0;

/// The tools row, every tool named: pick, add layer / text / shape / media, split, duplicate, delete,
/// fit or stretch to the comp, snapping. Slides sideways when the screen is narrow.
/// One tool: its icon over its name, lit while its menu or mode is on. True when tapped.
fn tool_cell(ui: &Ui, cell: Rect, resp: &egui::Response, (ic, label, ok): (Icon, &str, bool), on: bool, named: bool) -> bool {
    let press = crate::motion::press(ui.ctx(), resp.id, resp.is_pointer_button_down_on() && ok);
    let p = ui.painter();
    if on {
        p.rect_filled(theme::scaled(cell.shrink2(vec2(5.0, 5.0)), press), R, crate::ui::SELECTED);
    }
    let color = if !ok { MUTED.gamma_multiply(0.45) } else if on { BRAND_TEXT } else { TEXT2 };
    let iy = if named { cell.min.y + 22.0 } else { cell.center().y };
    let ir = theme::scaled(Rect::from_center_size(pos2(cell.center().x, iy), vec2(20.0, 20.0)), press);
    ui::icon(p, ir, ic, color);
    if named {
        p.text(pos2(cell.center().x, cell.min.y + 43.0), Align2::CENTER_CENTER, label, theme::body(11.0), color);
    }
    resp.clicked() && ok
}

/// The tool strip's height: one row, or two (Settings › Tools in two rows) on the phone layout.
pub fn tools_h(st: &EditState) -> f32 {
    if st.tool_rows == 2 { TOOLS_H * 2.0 - 8.0 } else { TOOLS_H }
}

fn tools(ui: &mut Ui, r: Rect, c: &mut Ctx) {
    ui.painter().hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0, LINE));
    let sel = c.st.selected;
    let items: [(Icon, &str, bool); 12] = [
        (Icon::Select, "Select", true),
        (Icon::Plus, "Layer", true),
        (Icon::Text, "Text", true),
        (Icon::Shape, "Shape", true),
        (Icon::Image, "Media", true),
        (Icon::Scissors, "Split", sel.is_some()),
        (Icon::Copy, "Copy", sel.is_some()),
        (Icon::Trash, "Delete", sel.is_some()),
        (Icon::Fit, "Fit", sel.is_some()),
        (Icon::Stretch, "Stretch", sel.is_some()),
        (Icon::Magnet, "Snap", true),
        (Icon::Pad, "Pad", sel.is_some() || c.st.pen.is_some()),
    ];
    let lit = [sel.is_none(), c.st.add_menu.is_some(), false, c.st.shape_menu.is_some(), false, false, false, false, false, false, c.st.snap, c.st.pad.is_some()];
    // Desktop mode's top bar has no room for names: icons only (names on hover)
    let named = !c.compact;
    let mut hit = None;
    let mut add_cell = None;
    let mut shape_cell = None;
    if named && c.st.tool_rows == 2 {
        // two rows, all in view
        let cols = items.len().div_ceil(2);
        let (cw, ch) = (r.width() / cols as f32, (r.height() - 1.0) / 2.0);
        for (k, it) in items.iter().enumerate() {
            let cell = Rect::from_min_size(pos2(r.min.x + cw * (k % cols) as f32, r.min.y + ch * (k / cols) as f32), vec2(cw, ch));
            let resp = ui.interact(cell, ui.scope_id().with(("tool", k)), Sense::click());
            if tool_cell(ui, cell, &resp, *it, lit[k], true) {
                hit = Some(k);
            }
            if k == 1 {
                add_cell = Some(cell);
            }
            if k == 3 {
                shape_cell = Some(cell);
            }
        }
    } else {
        let cell_w = if named { (r.width() / items.len() as f32).max(56.0) } else { r.width() / items.len() as f32 };
        let mut tu = ui.new_child(egui::UiBuilder::new().max_rect(r));
        tu.set_clip_rect(r.intersect(ui.clip_rect()));
        egui::ScrollArea::horizontal().id_salt("tools").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(&mut tu, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.horizontal(|ui| {
                for (k, it) in items.iter().enumerate() {
                    let (cell, resp) = ui.allocate_exact_size(vec2(cell_w, r.height()), Sense::click());
                    if tool_cell(ui, cell, &resp, *it, lit[k], named) {
                        hit = Some(k);
                    }
                    if !named {
                        resp.on_hover_text(it.1);
                    }
                    if k == 1 {
                        add_cell = Some(cell);
                    }
                    if k == 3 {
                        shape_cell = Some(cell);
                    }
                }
            });
        });
    }
    add_strip(ui, r, add_cell, c);
    shape_strip(ui, r, shape_cell, c);
    let Some(k) = hit else { return };
    let t = c.t;
    let cp = c.project.comp_mut();
    match k {
        0 => c.st.selected = None,
        1 => {
            c.st.shape_menu = None;
            c.st.add_menu = if c.st.add_menu.is_some() { None } else { add_cell.map(|r| r.center().x) };
        }
        2 => {
            let size = (cp.height.min(cp.width) as f32 * 0.12).max(24.0);
            c.st.selected = Some(cp.add_layer(LayerKind::Text { text: "Text".into(), size, color: [255, 255, 255] }, "Text"));
            open_panel(c.st, Panel::Properties);
        }
        3 => {
            c.st.add_menu = None;
            c.st.shape_menu = if c.st.shape_menu.is_some() { None } else { shape_cell.map(|r| r.center().x) };
        }
        4 => *c.out = Out::AddMedia,
        5 => match sel.and_then(|id| cp.split_layer(id, t)) {
            Some(nid) => c.st.selected = Some(nid),
            None => *c.out = Out::Toast("Move the playhead inside the layer to split it".into()),
        },
        6 => {
            let ids = selected_ids(c.st, cp);
            let mut last = sel;
            for id in ids {
                if let Some(n) = cp.duplicate_layer(id) {
                    last = Some(n);
                }
            }
            c.st.selected = last;
        }
        7 => {
            let ids = selected_ids(c.st, cp);
            cp.layers.retain(|l| !ids.contains(&l.id));
            c.st.selected = None;
            c.st.multi.clear();
        }
        8 | 9 => {
            if let Some(id) = sel
                && !fit_layer(c.project, id, t, k == 9)
            {
                *c.out = Out::Toast("This layer has no size to fit".into());
            }
        }
        10 => {
            c.st.snap = !c.st.snap;
            *c.out = Out::Toast(if c.st.snap { "Snap on: layers stick to the middle and the edges".into() } else { "Snap off".into() });
        }
        11 => {
            c.st.pad = if c.st.pad.is_some() { None } else { Some(pad::Mode::Move) };
            // the pad needs the picture in view
            c.st.maximized = false;
        }
        _ => {}
    }
}

/// The timeline's Marker button: a marker at the playhead on the picked layer, else on the
/// comp; on a frame that has one already, it takes it away.
pub(super) fn toggle_marker(c: &mut Ctx) {
    let t = c.t;
    let sel = c.st.selected;
    let cp = c.project.comp_mut();
    let fps = cp.fps;
    let (markers, owner) = match sel.and_then(|id| cp.layers.iter_mut().find(|l| l.id == id)) {
        Some(l) => (&mut l.markers, l.name.clone()),
        None => (&mut cp.markers, "the comp".to_owned()),
    };
    if let Some(i) = markers.iter().position(|m| (m.t - t).abs() < 0.5 / fps) {
        markers.remove(i);
        *c.out = Out::Toast(format!("Marker removed from {owner}"));
    } else {
        markers.push(km_core::project::Marker { t, label: String::new() });
        markers.sort_by(|a, b| a.t.total_cmp(&b.t));
        *c.out = Out::Toast(format!("Marker on {owner} at {}", crate::timecode(t, fps)));
    }
}

/// The ◀ ▶ beside play: the playhead to the next (or previous) layer edge, keyframe or marker, on
/// the picked layers, else on every layer.
pub(super) fn hop(c: &mut Ctx, forward: bool) {
    let comp = c.project.comp();
    match comp.next_stop(&selected_ids(c.st, comp), *c.time, forward) {
        Some(t) => {
            *c.time = t;
            *c.playing = false;
            c.st.reveal = true;
        }
        None => *c.out = Out::Toast(if forward { "Nothing after the playhead" } else { "Nothing before the playhead" }.into()),
    }
}

/// The timeline's Playhead button opens the Playhead strip above it.
pub(super) fn toggle_head_strip(c: &mut Ctx, anchor: Pos2) {
    c.st.add_menu = None;
    c.st.shape_menu = None;
    c.st.head_menu = if c.st.head_menu.is_some() { None } else { Some(anchor) };
}

/// The Playhead strip is open (its button is drawn lit).
pub(super) fn head_strip_open(st: &EditState) -> bool {
    st.head_menu.is_some()
}

const HEAD_ITEMS: [(&str, &str); 7] = [("Cut", "start"), ("Cut", "end"), ("Start", "here"), ("End", "here"), ("Work", "start"), ("Work", "end"), ("Lock", "middle")];

/// The To-playhead strip over the tools: a layer's start or end cut to the playhead (the picture
/// stays where it was) or moved there whole, and the work area's ends (AE's B and N).
pub(super) fn head_strip(ui: &mut Ui, span: egui::Rangef, c: &mut Ctx) {
    let Some(anchor) = c.st.head_menu else { return };
    let ctx = ui.ctx().clone();
    let k_open = crate::motion::spring(&ctx, egui::Id::unique("head_strip_k"), 1.0, crate::motion::POP);
    let bw = ((span.span() - 24.0) / HEAD_ITEMS.len() as f32).min(62.0);
    let size = vec2(bw * HEAD_ITEMS.len() as f32 + 12.0, 66.0);
    let x0 = (anchor.x - size.x / 2.0).clamp(span.min + 6.0, (span.max - size.x - 6.0).max(span.min + 6.0));
    let strip = Rect::from_min_size(pos2(x0, anchor.y - size.y - 6.0), size);
    // the button under the anchor opens and closes it itself
    let cell = Some(Rect::from_center_size(anchor + vec2(0.0, 20.0), vec2(40.0, 40.0)));
    let has_layer = c.st.selected.is_some();
    let mut pick = None;
    egui::Area::new(egui::Id::unique("head_strip")).order(egui::Order::Foreground).fixed_pos(strip.min).show(&ctx, |ui| {
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        let r = theme::scaled(r, 0.9 + 0.1 * k_open);
        let p = ui.painter();
        ui::shadow(p, r, 14.0, 12.0, k_open);
        p.rect(r, 14.0, crate::ui::RAISED2, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
        for (k, (a, b)) in HEAD_ITEMS.iter().enumerate() {
            let cr = Rect::from_min_size(pos2(r.min.x + 6.0 + bw * k as f32, r.min.y), vec2(bw, r.height()));
            let ok = k >= 4 || has_layer;
            let resp = ui.interact(cr, ui.scope_id().with(("head", k)), Sense::click());
            let lit = k == 6 && c.st.lock_head;
            if lit {
                ui.painter().rect_filled(cr.shrink2(vec2(3.0, 6.0)), 10.0, crate::ui::SELECTED);
            }
            let col = if !ok { MUTED.gamma_multiply(0.5) } else if resp.is_pointer_button_down_on() || lit { BRAND_TEXT } else { TEXT2 };
            if k == 6 {
                ui::icon(ui.painter(), Rect::from_center_size(pos2(cr.center().x, cr.min.y + 20.0), vec2(18.0, 18.0)), Icon::Lock, col);
            } else {
                head_glyph(ui.painter(), Rect::from_center_size(pos2(cr.center().x, cr.min.y + 20.0), vec2(34.0_f32.min(bw - 8.0), 18.0)), k, col);
            }
            ui.painter().text(pos2(cr.center().x, cr.min.y + 40.0), Align2::CENTER_CENTER, *a, theme::body(10.5), col);
            ui.painter().text(pos2(cr.center().x, cr.min.y + 53.0), Align2::CENTER_CENTER, *b, theme::body(10.5), col);
            if resp.clicked() && ok {
                pick = Some(k);
            }
        }
    });
    if pick.is_none()
        && ctx.input(|i| i.pointer.any_pressed())
        && let Some(q) = ctx.input(|i| i.pointer.interact_pos())
        && !strip.contains(q)
        && !cell.is_some_and(|cr| cr.contains(q))
    {
        c.st.head_menu = None;
    }
    let Some(k) = pick else { return };
    let t = *c.time;
    if k == 6 {
        c.st.lock_head = !c.st.lock_head;
        c.st.head_menu = None;
        *c.out = Out::Toast(if c.st.lock_head { "Playhead locked in the middle: drag the timeline to move time".into() } else { "Playhead unlocked".into() });
        return;
    }
    c.st.head_menu = None;
    let comp = c.project.comp_mut();
    let frame = 1.0 / comp.fps;
    if k >= 4 {
        let (a, b) = comp.work();
        let (a, b) = if k == 4 { (t.min(b - frame), b) } else { (a, (t + frame).max(a + frame)) };
        comp.set_work(a, b);
        *c.out = Out::Toast(format!("Work area {} – {}", crate::timecode_long(a, comp.fps), crate::timecode_long(b, comp.fps)));
        return;
    }
    let ids = selected_ids(c.st, comp);
    let mut done = 0;
    for l in comp.layers.iter_mut().filter(|l| ids.contains(&l.id) && !l.locked) {
        match k {
            // cut: the picture stays put in time (AE Alt+[ / Alt+])
            0 if t > l.start && t < l.end - frame => {
                if l.source_origin.is_none() {
                    l.source_origin = Some(l.start);
                }
                l.start = t;
            }
            1 if t > l.start + frame && t < l.end => l.end = t,
            // move the whole layer so that end meets the playhead (AE [ / ])
            2 => l.shift_time(t - l.start),
            3 => l.shift_time(t - l.end),
            _ => continue,
        }
        done += 1;
    }
    if done == 0 {
        *c.out = Out::Toast(if k < 2 { "Put the playhead inside the layer to cut it there".into() } else { "Pick a layer first".into() });
    }
}

/// Small drawings for the To-playhead strip: a layer bar and the playhead.
fn head_glyph(p: &egui::Painter, r: Rect, k: usize, col: Color32) {
    let st = Stroke::new(1.6, col);
    let bar = |a: f32, b: f32, fill: bool| {
        let br = Rect::from_min_max(pos2(r.min.x + a * r.width(), r.center().y - 4.0), pos2(r.min.x + b * r.width(), r.center().y + 4.0));
        if fill { p.rect_filled(br, 2.0, col.gamma_multiply(0.55)) } else { p.rect_stroke(br, 2.0, Stroke::new(1.0, col.gamma_multiply(0.6)), egui::StrokeKind::Middle) }
    };
    let head = |x: f32| p.vline(r.min.x + x * r.width(), r.min.y..=r.max.y, st);
    match k {
        0 => {
            bar(0.0, 0.5, false);
            bar(0.5, 1.0, true);
            head(0.5);
        }
        1 => {
            bar(0.0, 0.5, true);
            bar(0.5, 1.0, false);
            head(0.5);
        }
        2 => {
            bar(0.5, 0.95, true);
            head(0.5);
            p.arrow(pos2(r.min.x + 0.05 * r.width(), r.min.y + 2.0), vec2(r.width() * 0.3, 0.0), Stroke::new(1.2, col));
        }
        3 => {
            bar(0.05, 0.5, true);
            head(0.5);
            p.arrow(pos2(r.max.x - 0.05 * r.width(), r.min.y + 2.0), vec2(-r.width() * 0.3, 0.0), Stroke::new(1.2, col));
        }
        _ => {
            // the work area's strip on the ruler, starting or ending at the playhead
            let (a, b, x) = if k == 4 { (0.25, 1.0, 0.25) } else { (0.0, 0.75, 0.75) };
            p.rect_filled(Rect::from_min_max(pos2(r.min.x + a * r.width(), r.min.y), pos2(r.min.x + b * r.width(), r.min.y + 6.0)), 1.0, col.gamma_multiply(0.55));
            head(x);
        }
    }
}

/// What is being carried.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DragItem {
    Effect(km_core::fx::EffectKind),
    Preset(usize),
}

#[derive(Clone, Debug)]
pub struct Drag {
    item: DragItem,
    label: String,
    /// the layer the finger is over (set by the viewer and the timeline each frame)
    target: Option<(Uuid, String)>,
    /// the panels before the drag swapped Effects for the Timeline (put back after)
    restore: Option<Vec<Panel>>,
}

/// Held still on it for a moment (touch or mouse): the start of a drag-out.
pub fn held(ui: &Ui, resp: &egui::Response) -> bool {
    if !resp.is_pointer_button_down_on() {
        return false;
    }
    // a still finger sends no events, so nothing would redraw to notice the time has passed
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
    ui.ctx().input(|i| {
            let long = i.pointer.press_start_time().is_some_and(|s| i.time - s > 0.18);
            let still = match (i.pointer.press_origin(), i.pointer.interact_pos()) {
                (Some(o), Some(q)) => (q - o).length() < 14.0,
                _ => false,
            };
            long && still
        })
}

/// Lift an effect or preset out of the list. The Timeline takes the Effects panel's place so the
/// layers are there to drop on (the viewer works too); Effects comes back after.
pub fn start_drag(st: &mut EditState, item: DragItem, label: &str, ctx: &egui::Context) {
    let restore = (!st.panels.contains(&Panel::Timeline)).then(|| st.panels.clone());
    if restore.is_some() {
        open_panel(st, Panel::Timeline);
    }
    st.dnd = Some(Drag { item, label: label.to_owned(), target: None, restore });
    crate::motion::kick(ctx, egui::Id::unique("dnd_lift"), 0.0, 0.0);
    crate::motion::kick(ctx, egui::Id::unique("dnd_bin"), 0.0, 0.0);
}

/// The carried card under the finger, the bin to drop it in to cancel, and the drop itself.
fn drag_frame(ui: &mut Ui, area: Rect, c: &mut Ctx) {
    let Some(d) = c.st.dnd.clone() else { return };
    let ctx = ui.ctx().clone();
    let (pos, down) = ctx.input(|i| (i.pointer.latest_pos().unwrap_or(area.center()), i.pointer.any_down()));
    let bin = pos2(area.center().x, area.max.y - 118.0);
    let over_bin = (pos - bin).length() < 46.0;
    let target = if over_bin { None } else { d.target.clone() };
    let show = crate::motion::spring(&ctx, egui::Id::unique("dnd_bin"), 1.0, crate::motion::POP);
    let lift = crate::motion::spring(&ctx, egui::Id::unique("dnd_lift"), 1.0, crate::motion::POP);
    let grow = crate::motion::spring(&ctx, egui::Id::unique("dnd_bin_grow"), if over_bin { 1.0 } else { 0.0 }, crate::motion::POP);
    // the card trails the finger a touch, and tilts/sways with drag velocity like a real held card
    let at = crate::motion::spring2(&ctx, egui::Id::unique("dnd_pos"), pos.to_vec2(), crate::motion::SNAPPY).to_pos2();
    let now = ctx.input(|i| i.time) as f32;
    let want_tilt = ((pos.x - at.x) * 0.011).clamp(-0.24, 0.24) + (now * 4.2).sin() * 0.025;
    let tilt = crate::motion::spring(&ctx, egui::Id::unique("dnd_tilt"), want_tilt, crate::motion::POP);
    let bob = (now * 5.0).sin() * 2.0;
    let target_pop = crate::motion::spring(&ctx, egui::Id::unique("dnd_target_pop"), if target.is_some() { 1.0 } else { 0.0 }, crate::motion::POP);
    egui::Area::new(egui::Id::unique("dnd_layer")).order(egui::Order::Tooltip).fixed_pos(area.min).interactable(false).show(&ctx, |ui| {
        let p = ui.painter();
        // bin
        let br = 28.0 + grow * 8.0;
        let bc = bin + vec2(0.0, (1.0 - show) * 80.0);
        ui::shadow(p, Rect::from_center_size(bc, vec2(br * 2.0, br * 2.0)), br, 10.0, show);
        p.circle(bc, br, if over_bin { Color32::from_rgb(0xD9, 0x3B, 0x3B) } else { crate::ui::RAISED2 }, Stroke::new(1.0, LINE));
        ui::icon(p, Rect::from_center_size(bc, vec2(20.0 + grow * 4.0, 20.0 + grow * 4.0)), Icon::Close, TEXT);
        p.text(bc + vec2(0.0, br + 14.0), Align2::CENTER_CENTER, if over_bin { "Let go to cancel" } else { "Drop here to cancel" }, theme::body(12.0), TEXT2.gamma_multiply(show.clamp(0.0, 1.0)));
        // card with real blurred shadow and lively tilt/sway
        let label = match &target {
            Some((_, n)) => format!("{} → {}", d.label, n),
            None => d.label.clone(),
        };
        let k = ((0.9 + 0.12 * lift + 0.05 * target_pop) * (1.0 - grow * 0.25)).max(0.3);
        let g = p.layout_no_wrap(label, theme::medium(14.0 * k), TEXT);
        let center = at + vec2(0.0, -46.0 + bob);
        let card = Rect::from_center_size(center, vec2(g.size().x + 54.0 * k, 44.0 * k));
        let (sn, cs) = tilt.sin_cos();
        let rot = |q: Pos2| {
            let d = q - center;
            center + vec2(d.x * cs - d.y * sn, d.x * sn + d.y * cs)
        };
        let r_corner = (12.0 * k).min(card.height() * 0.45);
        let mut poly: Vec<Pos2> = Vec::with_capacity(20);
        for (corner, a0) in [
            (pos2(card.max.x - r_corner, card.max.y - r_corner), 0.0f32),
            (pos2(card.min.x + r_corner, card.max.y - r_corner), std::f32::consts::FRAC_PI_2),
            (pos2(card.min.x + r_corner, card.min.y + r_corner), std::f32::consts::PI),
            (pos2(card.max.x - r_corner, card.min.y + r_corner), std::f32::consts::PI * 1.5),
        ] {
            for s in 0..=4 {
                let a = a0 + s as f32 * (std::f32::consts::FRAC_PI_2 / 4.0);
                poly.push(rot(corner + vec2(a.cos(), a.sin()) * r_corner));
            }
        }
        ui::shadow(p, card.translate(vec2(tilt * 14.0, 4.0)), 12.0 * k, 16.0, lift);
        p.add(egui::Shape::convex_polygon(
            poly,
            if target.is_some() { BRAND } else { crate::ui::RAISED2 },
            Stroke::new(1.0, if target.is_some() { BRAND_LINE } else { LINE }),
        ));
        let ic_pos = rot(pos2(card.min.x + 22.0 * k, card.center().y));
        ui::icon(p, Rect::from_center_size(ic_pos, vec2(18.0, 18.0) * k), Icon::Sparkle, TEXT);
        let txt_pos = rot(pos2(card.min.x + 40.0 * k, card.center().y - g.size().y / 2.0));
        let mut ts = egui::epaint::TextShape::new(txt_pos, g, TEXT);
        ts.angle = tilt;
        p.add(egui::Shape::Text(ts));
    });
    ctx.request_repaint();
    if down {
        return;
    }
    // let go
    let t = c.t;
    let mut landed = false;
    if let Some((id, name)) = target
        && let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == id && !l.locked)
    {
        match d.item {
            DragItem::Effect(k) => {
                l.effects.push(km_core::fx::Effect::new(k));
                let eid = l.effects.last().map(|e| e.id).unwrap_or_default();
                let key = format!("fx.{eid}");
                if !c.st.is_open(&key) {
                    c.st.flip(&key);
                }
                c.st.scroll_to_fx = Some(eid);
                *c.out = Out::Toast(format!("{} added to {name}", k.name()));
                landed = true;
                if !c.st.expanded.contains(&id) {
                    c.st.expanded.push(id);
                }
            }
            DragItem::Preset(k) => {
                effects::apply_preset(l, k, t);
                *c.out = Out::Toast(format!("{} on {name}", effects::PRESETS[k]));
            }
        }
        c.st.selected = Some(id);
        c.st.sel_pop = None; // its box pops again: it took the effect
    }
    if let Some(r) = d.restore {
        c.st.panels = r;
        c.st.active = c.st.active.min(c.st.panels.len() - 1);
    }
    // an effect landed: show its controls (defaults can be too gentle to see on a small preview)
    if landed {
        open_panel(c.st, Panel::Properties);
    }
    c.st.dnd = None;
}

/// Fit a layer inside the comp (or stretch it to fill it), centered. False if it has no size.
pub fn fit_layer(project: &mut Project, id: Uuid, t: f64, stretch: bool) -> bool {
    let media = project.media.clone();
    let cp = project.comp_mut();
    let (cw, ch) = (cp.width as f64, cp.height as f64);
    let Some(l) = cp.layers.iter_mut().find(|l| l.id == id && !l.locked) else { return true };
    let b = km_engine::render::layer_box(l, None, &media);
    let (bw, bh) = (b.x as f64, b.y as f64);
    if bw <= 0.0 || bh <= 0.0 {
        return false;
    }
    l.transform.x.set_at(t, cw / 2.0);
    l.transform.y.set_at(t, ch / 2.0);
    if stretch {
        l.transform.scale.set_at(t, cw / bw * 100.0);
        l.transform.scale_y.get_or_insert_with(|| km_core::anim::Prop::new(100.0)).set_at(t, ch / bh * 100.0);
    } else {
        l.transform.scale.set_at(t, (cw / bw).min(ch / bh) * 100.0);
        l.transform.scale_y = None;
    }
    true
}

/// Show `p` in the panel the tabs act on (used when an action needs a panel, like Add text).
fn open_panel(st: &mut EditState, p: Panel) {
    if let Some(k) = st.panels.iter().position(|x| *x == p) {
        st.active = k;
        st.hidden[k] = false;
    } else {
        let a = st.active.min(st.panels.len() - 1);
        st.panels[a] = p;
    }
}

fn panel_body(ui: &mut Ui, r: Rect, kind: Panel, c: &mut Ctx) {
    // a panel that just appeared fades up into place (it was not drawn last frame)
    let ctx = ui.ctx().clone();
    let seen_id = egui::Id::unique(("panel_seen", kind.name()));
    let pass = ctx.cumulative_pass_nr();
    let last = ctx.data(|d| d.get_temp::<u64>(seen_id));
    ctx.data_mut(|d| d.insert_temp(seen_id, pass));
    let in_id = egui::Id::unique(("panel_in", kind.name()));
    if last.is_none_or(|l| l + 1 < pass) {
        crate::motion::kick(&ctx, in_id, 0.0, 0.0);
    }
    let k = crate::motion::spring(&ctx, in_id, 1.0, crate::motion::SMOOTH);
    let mut pu = ui.new_child(egui::UiBuilder::new().max_rect(r.translate(vec2(0.0, (1.0 - k) * 14.0))).layout(egui::Layout::top_down(egui::Align::Min)));
    pu.set_clip_rect(r.intersect(ui.clip_rect()));
    pu.multiply_opacity(k.clamp(0.0, 1.0));
    match kind {
        Panel::Timeline => timeline::show(&mut pu, r, c),
        Panel::Properties => props::show(&mut pu, r, c),
        Panel::Effects => effects::show(&mut pu, r, c),
        Panel::Project => misc::project(&mut pu, r, c),
        Panel::Audio => misc::audio(&mut pu, r, c),
        Panel::Graph => graph::show(&mut pu, r, c),
        Panel::More => more(&mut pu, r, c),
    }
}

/// More: the other panels as big tiles; a tap shows that panel here.
fn more(ui: &mut Ui, r: Rect, c: &mut Ctx) {
    ui.painter().rect_filled(r, 0.0, crate::ui::BG);
    let pad = 12.0;
    let w = (r.width() - pad * 3.0) / 2.0;
    for (k, kind) in Panel::MORE.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(r.min.x + pad + (k % 2) as f32 * (w + pad), r.min.y + pad + (k / 2) as f32 * 92.0), vec2(w, 80.0));
        let resp = ui.interact(cell, ui.scope_id().with(("more", k)), Sense::click());
        let press = crate::motion::press(ui.ctx(), resp.id, resp.is_pointer_button_down_on());
        let cr = theme::scaled(cell, press);
        let p = ui.painter();
        p.rect(cr, R, crate::ui::RAISED, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
        ui::icon(p, Rect::from_center_size(pos2(cr.min.x + 26.0, cr.min.y + 26.0), vec2(22.0, 22.0)), kind.icon(), TEXT2);
        p.text(pos2(cr.min.x + 14.0, cr.max.y - 18.0), Align2::LEFT_CENTER, kind.name(), theme::medium(14.0), TEXT);
        if resp.clicked() {
            open_panel(c.st, *kind);
        }
    }
    // the project's cover in Projects: this frame
    let rows = Panel::MORE.len().div_ceil(2) as f32;
    let cell = Rect::from_min_size(pos2(r.min.x + pad, r.min.y + pad + rows * 92.0), vec2(r.width() - pad * 2.0, 52.0));
    let resp = ui.interact(cell, ui.scope_id().with("cover"), Sense::click());
    let press = crate::motion::press(ui.ctx(), resp.id, resp.is_pointer_button_down_on());
    let cr = theme::scaled(cell, press);
    let p = ui.painter();
    p.rect(cr, R, crate::ui::RAISED, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    ui::icon(p, Rect::from_center_size(pos2(cr.min.x + 26.0, cr.center().y), vec2(20.0, 20.0)), Icon::Image, TEXT2);
    p.text(pos2(cr.min.x + 48.0, cr.center().y), Align2::LEFT_CENTER, "Use this frame as the cover", theme::medium(14.0), TEXT);
    if resp.clicked() {
        *c.out = Out::Cover;
    }
}

/// A panel's header in split view: grip, name, hide, fill screen, close.
/// Returns how far the grip was dragged up or down this frame.
fn panel_header(ui: &mut Ui, r: Rect, k: usize, st: &mut EditState, active: bool) -> f32 {
    let p = ui.painter();
    p.rect_filled(r, 0.0, PANEL);
    p.hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0, LINE));
    let kind = st.panels[k];
    let grip = Rect::from_min_size(r.min, vec2(36.0, r.height()));
    let gresp = ui.interact(grip.union(Rect::from_min_size(r.min, vec2(r.width() - 3.0 * 36.0, r.height()))), ui.scope_id().with(("grip", k)), Sense::click_and_drag());
    ui::icon(p, Rect::from_center_size(grip.center(), vec2(18.0, 18.0)), Icon::Grip, Color32::from_rgb(0x5B, 0x5B, 0x60));
    ui::icon(p, Rect::from_center_size(pos2(grip.max.x + 6.0, r.center().y), vec2(16.0, 16.0)), kind.icon(), if active { BRAND_TEXT } else { TEXT2 });
    p.text(pos2(grip.max.x + 20.0, r.center().y), Align2::LEFT_CENTER, kind.name(), theme::medium(13.0), TEXT);
    let two = st.panels.len() == 2;
    let buttons: Vec<(Icon, u8)> = if two { vec![(Icon::Chevron, 0), (Icon::Maximize, 1), (Icon::Close, 2)] } else { vec![(Icon::Maximize, 1)] };
    for (j, (ic, what)) in buttons.iter().rev().enumerate() {
        let b = Rect::from_min_size(pos2(r.max.x - (j as f32 + 1.0) * 36.0, r.min.y), vec2(36.0, r.height()));
        let resp = ui.interact(b, ui.scope_id().with(("phb", k, *what)), Sense::click());
        let on = (*what == 0 && st.hidden[k]) || (*what == 1 && st.maximized);
        let ic = if *what == 0 && st.hidden[k] { Icon::ChevronRight } else { *ic };
        ui::icon(ui.painter(), Rect::from_center_size(b.center(), vec2(16.0, 16.0)), ic, if on { BRAND_TEXT } else { MUTED });
        if resp.clicked() {
            match what {
                0 => st.hidden[k] = !st.hidden[k],
                1 => st.maximized = !st.maximized,
                _ => {
                    st.panels.remove(k);
                    st.active = 0;
                    st.hidden = [false; 2];
                }
            }
        }
    }
    if gresp.clicked() {
        st.active = k;
        st.hidden[k] = false;
    }
    if gresp.dragged() { gresp.drag_delta().y } else { 0.0 }
}

/// Bottom tabs: tap = show it in the active panel, long-press = open it as a second panel.
fn panel_tabs(ui: &mut Ui, r: Rect, st: &mut EditState) {
    let p = ui.painter();
    p.rect_filled(r, 0.0, PANEL);
    p.hline(r.x_range(), r.min.y, Stroke::new(1.0, LINE));
    let w = r.width() / Panel::TABS.len() as f32;
    // the pill under the panel the tabs act on slides over (spring)
    let tab_of = |p: Panel| Panel::TABS.iter().position(|t| *t == p || (*t == Panel::More && Panel::MORE.contains(&p)));
    if let Some(cur) = st.panels.get(st.active.min(st.panels.len().saturating_sub(1))).and_then(|p| tab_of(*p)) {
        let px = crate::motion::spring(ui.ctx(), ui.scope_id().with("tab_pill"), r.min.x + (cur as f32 + 0.5) * w, crate::motion::POP);
        ui.painter().rect_filled(Rect::from_center_size(pos2(px, r.min.y + 21.0), vec2(52.0, 28.0)), 14.0, crate::ui::SELECTED);
    }
    for (k, kind) in Panel::TABS.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(r.min.x + k as f32 * w, r.min.y), vec2(w, r.height()));
        let resp = ui.interact(cell, ui.scope_id().with(("ptab", k)), Sense::click());
        let open = st.panels.contains(kind) || (*kind == Panel::More && st.panels.iter().any(|p| Panel::MORE.contains(p)));
        let c = if open { BRAND_TEXT } else { MUTED };
        let bid = ui.scope_id().with(("tab_bounce", k));
        if resp.clicked() || resp.long_touched() {
            crate::motion::kick(ui.ctx(), bid, 0.7, 0.0);
        }
        let b = crate::motion::spring(ui.ctx(), bid, 1.0, crate::motion::POP);
        ui::icon(ui.painter(), Rect::from_center_size(pos2(cell.center().x, cell.min.y + 21.0), vec2(22.0, 22.0) * b), kind.icon(), c);
        ui.painter().text(pos2(cell.center().x, cell.min.y + 43.0), Align2::CENTER_CENTER, kind.name(), theme::body(11.0), c);
        if resp.long_touched() || resp.secondary_clicked() {
            if !open {
                if st.panels.len() < 2 {
                    st.panels.push(*kind);
                    st.split = 0.5;
                } else {
                    let other = 1 - st.active.min(1);
                    st.panels[other] = *kind;
                }
                st.hidden = [false; 2];
            }
        } else if resp.clicked() {
            open_panel(st, *kind);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn phone_layout(ui: &mut Ui, area: Rect, project: &mut Project, st: &mut EditState, env: Env, t: f64, time: &mut f64, playing: &mut bool, out: &mut Out) {
    let top = Rect::from_min_size(area.min, vec2(area.width(), 52.0));
    top_bar(ui, top, project, st, out);
    let tabs = Rect::from_min_max(pos2(area.min.x, area.max.y - 60.0), area.max);
    let below = Rect::from_min_max(pos2(area.min.x, top.max.y), pos2(area.max.x, tabs.min.y));
    let vh_default = (below.height() * 0.42).clamp(160.0, 420.0);
    let want_h = if st.maximized { 0.0 } else { st.viewer_h.unwrap_or(vh_default).clamp(120.0, below.height() - 200.0) };
    // with a finger on it, it follows exactly; let go (maximize, a fold), it springs there
    let vh_id = ui.scope_id().with("viewer_h_anim");
    let finger = ui.ctx().input(|i| i.pointer.any_down());
    if finger {
        crate::motion::kick(ui.ctx(), vh_id, want_h, 0.0);
    }
    let viewer_h = crate::motion::spring(ui.ctx(), vh_id, want_h, crate::motion::SMOOTH).max(0.0);
    let audio_cache = env.audio_cache;
    let mut y = below.min.y;
    {
        let mut c = Ctx { project, st, t, time, playing, out, compact: false, audio_cache };
        if viewer_h > 8.0 {
            let vr = Rect::from_min_size(pos2(area.min.x, y), vec2(area.width(), viewer_h + 36.0));
            viewer::show(ui, vr, &mut c, env);
            y = vr.max.y;
            let tr = Rect::from_min_size(pos2(area.min.x, y), vec2(area.width(), tools_h(c.st)));
            tools(ui, tr, &mut c);
            y = tr.max.y;
        }
    }
    let panels_r = Rect::from_min_max(pos2(area.min.x, y), pos2(area.max.x, tabs.min.y));
    // the pad stands in for the panels while it's open
    if st.pad.is_some() {
        let mut c = Ctx { project, st, t, time, playing, out, compact: false, audio_cache };
        pad::show(ui, panels_r, &mut c);
        panel_tabs(ui, tabs, st);
        return;
    }
    let head = 32.0;
    let n = st.panels.len();
    let divider = if n == 2 { 18.0 } else { 0.0 };
    let room = (panels_r.height() - head * n as f32 - divider).max(0.0);
    let shares: Vec<f32> = if n == 1 {
        vec![room]
    } else {
        let want = match st.hidden {
            [true, false] => 0.0,
            [false, true] => 1.0,
            [true, true] => 0.0,
            _ => st.split,
        };
        let sid = ui.scope_id().with("split_anim");
        if finger {
            crate::motion::kick(ui.ctx(), sid, want, 0.0);
        }
        let k = crate::motion::spring(ui.ctx(), sid, want, crate::motion::SMOOTH).clamp(0.0, 1.0);
        if st.hidden == [true, true] { vec![0.0, 0.0] } else { vec![room * k, room * (1.0 - k)] }
    };
    let mut py = panels_r.min.y;
    let mut grip_drag = [0.0f32; 2];
    for k in 0..n {
        let hr = Rect::from_min_size(pos2(area.min.x, py), vec2(area.width(), head));
        grip_drag[k] = panel_header(ui, hr, k, st, k == st.active && n == 2);
        if k >= st.panels.len() {
            break; // closed just now
        }
        let br = Rect::from_min_size(pos2(area.min.x, hr.max.y), vec2(area.width(), shares[k]));
        if br.height() > 8.0 {
            let kind = st.panels[k];
            let mut c = Ctx { project, st, t, time, playing, out, compact: false, audio_cache };
            panel_body(ui, br, kind, &mut c);
        }
        py = br.max.y;
        if k == 0 && n == 2 {
            let dr = Rect::from_min_size(pos2(area.min.x, py), vec2(area.width(), divider));
            let resp = ui.interact(dr, ui.scope_id().with("divider"), Sense::drag());
            let p = ui.painter();
            p.rect_filled(dr, 0.0, crate::ui::DEEP);
            p.rect_filled(Rect::from_center_size(dr.center(), vec2(40.0, 4.0)), 2.0, if resp.dragged() { BRAND } else { BRAND_LINE });
            if resp.dragged() && room > 0.0 {
                st.hidden = [false; 2];
                st.split = (st.split + resp.drag_delta().y / room).clamp(0.0, 1.0);
                // dragged all the way: that panel folds to its header
                if st.split < 0.04 {
                    st.hidden[0] = true;
                    st.split = 0.5;
                } else if st.split > 0.96 {
                    st.hidden[1] = true;
                    st.split = 0.5;
                }
            }
            py = dr.max.y;
        }
    }
    // the top panel's grip resizes the viewer; past its smallest the panels fill the screen
    if grip_drag[0] != 0.0 {
        if st.maximized {
            if grip_drag[0] > 6.0 {
                st.maximized = false;
                st.viewer_h = Some(130.0);
            }
        } else {
            let nh = viewer_h + grip_drag[0];
            if nh < 100.0 {
                st.maximized = true;
            } else {
                st.viewer_h = Some(nh);
            }
        }
    }
    // the second panel's grip, dragged well up, swaps the two
    if st.panels.len() == 2 {
        let acc_id = ui.scope_id().with("swap_acc");
        let mut acc = ui.ctx().data(|d| d.get_temp::<f32>(acc_id)).unwrap_or(0.0) + grip_drag[1];
        if grip_drag[1] == 0.0 && !ui.ctx().input(|i| i.pointer.any_down()) {
            acc = 0.0;
        }
        if acc < -60.0 {
            st.panels.swap(0, 1);
            st.hidden.swap(0, 1);
            st.active = 1 - st.active.min(1);
            acc = 0.0;
        }
        ui.ctx().data_mut(|d| d.insert_temp(acc_id, acc));
    }
    panel_tabs(ui, tabs, st);
}

/// Desktop mode: Project / Audio on the left, the viewer in the middle, Properties / Effects on
/// the right and the timeline below, like the PC.
#[allow(clippy::too_many_arguments)]
fn desktop_layout(ui: &mut Ui, area: Rect, project: &mut Project, st: &mut EditState, env: Env, t: f64, time: &mut f64, playing: &mut bool, out: &mut Out) {
    // top bar: back, name, badge, tools, time, play, sound, Export
    let top = Rect::from_min_size(area.min, vec2(area.width(), 44.0));
    ui.painter().rect_filled(top, 0.0, PANEL);
    ui.painter().hline(top.x_range(), top.max.y - 0.5, Stroke::new(1.0, LINE));
    let mut tui = ui.new_child(egui::UiBuilder::new().max_rect(top.shrink2(vec2(6.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    tui.spacing_mut().item_spacing.x = 4.0;
    if ui::icon_button_sized(&mut tui, Icon::Back, TEXT2, vec2(36.0, 40.0), 18.0).clicked() {
        *out = Out::Back;
    }
    tui.label(RichText::new(&project.name).font(theme::medium(13.0)).color(TEXT));
    egui::Frame::new().fill(crate::ui::SELECTED).corner_radius(5).inner_margin(egui::Margin::symmetric(7, 3)).show(&mut tui, |ui| {
        ui.label(RichText::new("Desktop mode").font(theme::body(11.0)).color(BRAND_TEXT));
    });
    let (cu, cr) = (!st.undo.is_empty(), !st.redo.is_empty());
    if ui::icon_button_sized(&mut tui, Icon::Undo, if cu { TEXT2 } else { MUTED.gamma_multiply(0.5) }, vec2(36.0, 40.0), 18.0).clicked() {
        st.step = Some(false);
    }
    if ui::icon_button_sized(&mut tui, Icon::Redo, if cr { TEXT2 } else { MUTED.gamma_multiply(0.5) }, vec2(36.0, 40.0), 18.0).clicked() {
        st.step = Some(true);
    }
    let audio_cache = env.audio_cache;
    let tools_w = 15.0 * 36.0;
    let (tr, _) = tui.allocate_exact_size(vec2(tools_w, 40.0), Sense::hover());
    {
        let mut c = Ctx { project, st, t, time, playing, out, compact: true, audio_cache };
        tools(ui, tr, &mut c);
    }
    // Export and the time sit at the right end, outside the left-to-right row
    let ex = Rect::from_min_size(pos2(top.max.x - 84.0, top.center().y - 15.0), vec2(76.0, 30.0));
    let mut eu = ui.new_child(egui::UiBuilder::new().max_rect(ex).id_salt("desk_export"));
    if ui::button(&mut eu, "Export", true, ex.size(), None).clicked() {
        *out = Out::Export;
    }
    ui.painter().text(pos2(ex.min.x - 10.0, top.center().y), Align2::RIGHT_CENTER, crate::timecode_long(t, project.comp().fps), theme::mono(13.0), BRAND_TEXT);

    let tl_h = ((area.height() - top.height()) * 0.42).max(130.0);
    let mid = Rect::from_min_max(pos2(area.min.x, top.max.y), pos2(area.max.x, area.max.y - tl_h));
    let left = Rect::from_min_size(mid.min, vec2((area.width() * 0.22).clamp(170.0, 260.0), mid.height()));
    let right = Rect::from_min_max(pos2(mid.max.x - (area.width() * 0.27).clamp(210.0, 320.0), mid.min.y), mid.max);
    let center = Rect::from_min_max(pos2(left.max.x, mid.min.y), pos2(right.min.x, mid.max.y));
    let bottom = Rect::from_min_max(pos2(area.min.x, mid.max.y), area.max);
    let mut c = Ctx { project, st, t, time, playing, out, compact: true, audio_cache };
    viewer::show(ui, center, &mut c, env);
    for (r, which) in [(left, 0), (right, 1)] {
        let p = ui.painter();
        p.rect_filled(r, 0.0, PANEL);
        p.vline(if which == 0 { r.max.x } else { r.min.x }, r.y_range(), Stroke::new(1.0, LINE));
        let opts: &[Panel] = if which == 0 { &[Panel::Project, Panel::Audio] } else { &[Panel::Properties, Panel::Effects, Panel::Graph] };
        let cur = if which == 0 { c.st.desk_left } else { c.st.desk_right };
        let head = Rect::from_min_size(r.min, vec2(r.width(), 30.0));
        p.hline(head.x_range(), head.max.y - 0.5, Stroke::new(1.0, LINE));
        let mut x = head.min.x + 10.0;
        for &o in opts {
            let g = ui.painter().layout_no_wrap(o.name().to_owned(), theme::body(12.0), TEXT);
            let cell = Rect::from_min_size(pos2(x - 6.0, head.min.y), vec2(g.size().x + 12.0, head.height()));
            if ui.interact(cell, ui.scope_id().with(("dtab", which, o.name())), Sense::click()).clicked() {
                if which == 0 {
                    c.st.desk_left = o;
                } else {
                    c.st.desk_right = o;
                }
            }
            ui.painter().galley(pos2(x, head.center().y - g.size().y / 2.0), g, if o == cur { TEXT } else { MUTED });
            x += cell.width() + 6.0;
        }
        panel_body(ui, Rect::from_min_max(pos2(r.min.x, head.max.y), r.max), cur, &mut c);
    }
    ui.painter().rect_filled(bottom, 0.0, crate::ui::BG);
    ui.painter().hline(bottom.x_range(), bottom.min.y, Stroke::new(1.0, LINE));
    panel_body(ui, bottom, Panel::Timeline, &mut c);
}

#[cfg(test)]
mod tests {
    use super::*;
    use km_core::fx::{Effect, EffectKind};
    use km_core::path::{Mask, Path, Vertex};
    use km_core::project::Comp;

    #[test]
    fn layer_rows_match_mut_for_all_features() {
        let mut comp = Comp::new("Main", 1080, 1920, 30.0, 4.0);
        let cam = comp.add_layer(LayerKind::Camera, "Camera 1");
        let ps = comp.add_layer(LayerKind::Particles(Default::default()), "Particles 1");
        let solid = comp.add_layer(LayerKind::Solid { color: [255; 3], width: 200, height: 200 }, "Box");
        let l = comp.layers.iter_mut().find(|l| l.id == solid).expect("solid");
        l.masks.push(Mask::new("Mask 1".into(), Path { points: vec![Vertex::default(); 3], closed: true }));
        l.effects.push(Effect::new(EffectKind::Blur));
        for id in [cam, ps, solid] {
            let l = comp.layers.iter_mut().find(|l| l.id == id).expect("layer");
            let ro: Vec<(String, usize)> = layer_rows(l).into_iter().map(|(n, ps)| (n, ps.len())).collect();
            let rw: Vec<(String, usize)> = layer_rows_mut(l).into_iter().map(|(n, ps)| (n, ps.len())).collect();
            assert_eq!(ro, rw);
            assert!(ro.len() >= 4);
        }
    }

    #[test]
    fn precomp_navigation_stack_roundtrips() {
        let mut p = Project::new("p", Comp::new("Main", 1080, 1920, 30.0, 4.0));
        let main_id = p.active_comp;
        let a = p.comp_mut().add_layer(LayerKind::Null, "A");
        let pre = p.precompose(&[a]).expect("precomp");
        let LayerKind::Comp { comp: cid } = p.comp().layers.iter().find(|l| l.id == pre).expect("layer").kind else { panic!() };
        let mut st = EditState::default();
        enter_comp(&mut p, &mut st, cid);
        assert_eq!(p.active_comp, cid);
        exit_comp(&mut p, &mut st);
        assert_eq!(p.active_comp, main_id);
    }
}
