//! The phone editor (Vault: 75 - Mobile (Android), M2). Desktop ideas in a phone shape:
//! - the picture on top; tap a layer to pick it, drag to move it
//! - a control row: undo, redo, jump to start, play, jump to end, marker, fit
//! - a timeline with the playhead fixed near the left of the lanes: drag sideways to move through
//!   time, pinch to zoom, drag up and down for more layers; each row has the desktop's eye, color
//!   chip and name, and its bar with keyframes and markers
//! - picking a layer opens the edit panel: actions on the left (close, keyframe, ease, more),
//!   the control in the middle (a dial for rotate / scale / opacity, a pad for move), modes on the right
use crate::ui::{self, Icon, R, TOUCH};
use egui::{Align2, Color32, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use km_core::anim::{Ease, Prop};
use km_core::project::{Comp, Layer, LayerKind, Project};
use km_engine::render::Renderer;
use km_engine::theme::{self, BRAND, BRAND_LINE, BRAND_TEXT, LINE, MUTED, PANEL, RAISED, TEXT, TEXT2};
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
const SWATCHES: [[u8; 3]; 8] = [[0xFF, 0xFF, 0xFF], [0x0B, 0x0B, 0x0C], [0x1C, 0x4F, 0xFD], [0xE5, 0x48, 0x4D], [0xE8, 0xC4, 0x7A], [0x4E, 0xD1, 0x8B], [0xB0, 0x6B, 0xF0], [0xFF, 0x8A, 0x3D]];
const MARKER: Color32 = Color32::from_rgb(0xE8, 0xC4, 0x7A);
const ROW: f32 = 44.0;
const NAMES_W: f32 = 112.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Move,
    Rotate,
    Scale,
    Opacity,
    Style,
    More,
}

impl Tool {
    fn props(self, l: &mut Layer) -> Vec<&mut Prop> {
        let t = &mut l.transform;
        match self {
            Tool::Move => vec![&mut t.x, &mut t.y],
            Tool::Scale => vec![&mut t.scale],
            Tool::Rotate => vec![&mut t.rotation],
            Tool::Opacity => vec![&mut t.opacity],
            Tool::Style | Tool::More => Vec::new(),
        }
    }
}

pub struct EditState {
    pub selected: Option<Uuid>,
    pub tool: Tool,
    /// timeline zoom (points per second) and how far the rows are scrolled
    pps: f32,
    row_off: f32,
    /// a timeline drag goes one way only, decided when it starts (true = sideways)
    drag_axis: Option<bool>,
    undo: Vec<Project>,
    redo: Vec<Project>,
    /// the project as it was when the current touch began (one undo step per gesture)
    pending: Option<Project>,
}

impl Default for EditState {
    fn default() -> Self {
        EditState { selected: None, tool: Tool::Move, pps: 110.0, row_off: 0.0, drag_axis: None, undo: Vec::new(), redo: Vec::new(), pending: None }
    }
}

pub enum Out {
    None,
    Back,
    Toast(String),
}

fn label_color(l: &Layer) -> Color32 {
    LABELS[l.label_index() % LABELS.len()]
}

/// Corners of a layer on screen (comp px → screen through `to_screen`).
fn layer_corners(p: &Project, l: &Layer, t: f64, r: Option<&Renderer>, to_screen: &dyn Fn(f64, f64) -> Pos2) -> Option<[Pos2; 4]> {
    let w = km_core::rig::world(p.comp(), l.id, t)?;
    let size = km_engine::render::layer_box(l, r, &p.media);
    let (hw, hh) = (size.x as f64 / 2.0, size.y as f64 / 2.0 * l.transform.stretch(t));
    if hw <= 0.0 || hh <= 0.0 {
        return None;
    }
    Some([(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)].map(|(x, y)| {
        let (a, b) = w.to_world(x, y);
        to_screen(a, b)
    }))
}

fn inside(c: &[Pos2; 4], p: Pos2) -> bool {
    let mut sign = 0.0f32;
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        let cross = (b - a).x * (p - a).y - (b - a).y * (p - a).x;
        if cross.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    true
}

fn key_times(l: &Layer) -> Vec<f64> {
    let tr = &l.transform;
    let mut v: Vec<f64> = [&tr.x, &tr.y, &tr.scale, &tr.rotation, &tr.opacity].iter().flat_map(|p| p.keys.iter().map(|k| k.t)).collect();
    v.sort_by(f64::total_cmp);
    v.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    v
}

fn diamond(p: &egui::Painter, c: Pos2, r: f32, fill: Color32) {
    p.add(Shape::convex_polygon(vec![c + vec2(0.0, -r), c + vec2(r, 0.0), c + vec2(0.0, r), c + vec2(-r, 0.0)], fill, Stroke::new(1.0, theme::DEEP)));
}

#[allow(clippy::too_many_arguments)]
pub fn show(ui: &mut Ui, area: Rect, project: &mut Project, st: &mut EditState, renderer: Option<&mut Renderer>, rs: Option<&eframe::egui_wgpu::RenderState>, time: &mut f64, playing: &mut bool) -> Out {
    let mut out = Out::None;
    let before = project.clone();
    let ctx = ui.ctx().clone();
    let touching = ctx.input(|i| i.pointer.any_down());
    let comp = project.comp().clone();
    let frame = 1.0 / comp.fps;
    let t = comp.snap(*time).min(comp.duration - frame).max(0.0);
    if st.selected.is_some_and(|id| !comp.layers.iter().any(|l| l.id == id)) {
        st.selected = None;
    }
    let sel = st.selected.and_then(|id| comp.layers.iter().find(|l| l.id == id)).cloned();
    let editing = sel.is_some();

    // ---- top bar: leave, name, project settings, export
    let top = Rect::from_min_size(area.min, vec2(area.width(), 52.0));
    ui.painter().rect_filled(top, 0.0, PANEL);
    let mut tui = ui.new_child(egui::UiBuilder::new().max_rect(top).layout(egui::Layout::left_to_right(egui::Align::Center)));
    if ui::icon_button(&mut tui, Icon::Back, TEXT).clicked() {
        out = Out::Back;
    }
    let name_w = (tui.available_width() - 2.0 * TOUCH - 8.0).max(40.0);
    tui.allocate_ui(vec2(name_w, 52.0), |ui| ui.add(egui::Label::new(RichText::new(&project.name).font(theme::medium(17.0)).color(TEXT)).truncate()));
    tui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.add_space(4.0);
        if ui::icon_button(ui, Icon::Export, BRAND_TEXT).clicked() {
            out = Out::Toast("Export on the phone comes with video support (M3)".into());
        }
        if ui::icon_button(ui, Icon::Gear, TEXT2).clicked() {
            out = Out::Toast(format!("{} × {} · {} fps · {:.1} s", comp.width, comp.height, comp.fps, comp.duration));
        }
    });

    // ---- heights from the bottom: edit panel (when a layer is picked), timeline, control row
    let panel_h = if editing { 236.0 } else { 0.0 };
    // at least three rows: the + button sits in the empty space below the bars
    let shown_rows = if editing { 1.0 } else { (comp.layers.len() as f32 + 1.0).clamp(3.0, 5.0) };
    let timeline_h = 34.0 + shown_rows * ROW + 6.0;
    let ctrl_h = 52.0;
    let panel = Rect::from_min_max(pos2(area.min.x, area.max.y - panel_h), area.max);
    let timeline = Rect::from_min_max(pos2(area.min.x, panel.min.y - timeline_h), pos2(area.max.x, panel.min.y));
    let ctrl = Rect::from_min_max(pos2(area.min.x, timeline.min.y - ctrl_h), pos2(area.max.x, timeline.min.y));
    let stage = Rect::from_min_max(pos2(area.min.x, top.max.y), pos2(area.max.x, ctrl.min.y));

    // ---- the picture
    let p = ui.painter().clone();
    p.rect_filled(stage, 0.0, theme::DEEP);
    let aspect = comp.width as f32 / comp.height as f32;
    let fit = stage.shrink(8.0);
    let size = if fit.width() / fit.height() > aspect { vec2(fit.height() * aspect, fit.height()) } else { vec2(fit.width(), fit.width() / aspect) };
    let view = Rect::from_center_size(fit.center(), size);
    let s = view.width() / comp.width as f32;
    let to_screen = |x: f64, y: f64| view.min + vec2(x as f32, y as f32) * s;
    let renderer_ref = match (renderer, rs) {
        (Some(r), Some(rs)) => {
            let ppp = ctx.pixels_per_point();
            let (tex, _) = r.render(rs, &comp, &project.comps, &project.media, t, (size.x * ppp / comp.width as f32).clamp(0.05, 1.0), touching && !*playing);
            p.image(tex, view, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            Some(&*r)
        }
        _ => {
            p.rect_filled(view, 0.0, PANEL);
            None
        }
    };
    let under = |project: &Project, pos: Pos2| comp.layers.iter().filter(|l| t >= l.start && t < l.end && l.visible).find(|l| layer_corners(project, l, t, renderer_ref, &to_screen).is_some_and(|c| inside(&c, pos))).map(|l| l.id);
    let stage_resp = ui.interact(stage, ui.scope_id().with("stage"), Sense::click_and_drag());
    if stage_resp.clicked()
        && let Some(pos) = stage_resp.interact_pointer_pos()
    {
        st.selected = under(project, pos);
        if st.selected.is_some() && st.tool == Tool::More {
            st.tool = Tool::Move;
        }
    }
    if stage_resp.drag_started()
        && let Some(pos) = stage_resp.interact_pointer_pos()
        && let Some(id) = under(project, pos)
    {
        st.selected = Some(id);
    }
    if stage_resp.dragged()
        && let Some(id) = st.selected
        && let Some(l) = project.comp_mut().layers.iter_mut().find(|l| l.id == id)
    {
        let d = stage_resp.drag_delta() / s;
        let (x, y) = (l.transform.x.value_at(t) + d.x as f64, l.transform.y.value_at(t) + d.y as f64);
        l.transform.x.set_at(t, x);
        l.transform.y.set_at(t, y);
        *playing = false;
    }
    if let Some(l) = st.selected.and_then(|id| project.comp().layers.iter().find(|l| l.id == id))
        && let Some(c) = layer_corners(project, l, t, renderer_ref, &to_screen)
    {
        let pc = p.with_clip_rect(stage);
        pc.add(Shape::closed_line(c.to_vec(), Stroke::new(1.5, BRAND_LINE)));
        for k in c {
            pc.rect(Rect::from_center_size(k, vec2(10.0, 10.0)), 1.0, TEXT, Stroke::new(1.0, BRAND), StrokeKind::Middle);
        }
    }

    // ---- control row
    p.rect_filled(ctrl, 0.0, theme::BG);
    let slot = ctrl.width() / 7.0;
    let mut clicked = [false; 7];
    let (can_undo, can_redo) = (!st.undo.is_empty(), !st.redo.is_empty());
    let icons = [
        (Icon::Undo, if can_undo { TEXT } else { MUTED.gamma_multiply(0.6) }),
        (Icon::Redo, if can_redo { TEXT } else { MUTED.gamma_multiply(0.6) }),
        (Icon::ToStart, TEXT),
        (if *playing { Icon::Pause } else { Icon::Play }, TEXT),
        (Icon::ToEnd, TEXT),
        (Icon::Marker, MARKER),
        (Icon::Fit, TEXT),
    ];
    for (k, (ic, c)) in icons.iter().enumerate() {
        let r = Rect::from_center_size(pos2(ctrl.min.x + slot * (k as f32 + 0.5), ctrl.center().y), vec2(TOUCH, TOUCH));
        let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(r));
        clicked[k] = ui::icon_button(&mut cu, *ic, *c).clicked();
    }
    if clicked[0]
        && let Some(prev) = st.undo.pop()
    {
        st.redo.push(std::mem::replace(project, prev));
    }
    if clicked[1]
        && let Some(next) = st.redo.pop()
    {
        st.undo.push(std::mem::replace(project, next));
    }
    if clicked[2] {
        *time = 0.0;
        *playing = false;
    }
    if clicked[3] {
        *playing = !*playing;
    }
    if clicked[4] {
        *time = comp.duration - frame;
        *playing = false;
    }
    // marker: on the picked layer, or on the project when nothing is picked (tap again to remove)
    if clicked[5] {
        let c = project.comp_mut();
        let added = match st.selected.and_then(|id| c.layers.iter_mut().find(|l| l.id == id)) {
            Some(l) => km_core::rig::toggle_marker(&mut l.markers, t, comp.fps),
            None => km_core::rig::toggle_marker(&mut c.markers, t, comp.fps),
        };
        out = Out::Toast(format!("{} {}", if added { "Marker at" } else { "Removed the marker at" }, crate::timecode(t, comp.fps)));
    }
    if clicked[6] {
        st.pps = ((timeline.width() - NAMES_W - 24.0) / comp.duration as f32).max(8.0);
        st.row_off = 0.0;
    }

    // ---- timeline: the playhead stays put, time moves under it
    p.rect_filled(timeline, 0.0, PANEL);
    p.hline(timeline.x_range(), timeline.min.y, Stroke::new(1.0, LINE));
    let lanes = Rect::from_min_max(pos2(timeline.min.x + NAMES_W, timeline.min.y), timeline.max);
    let head_x = lanes.min.x + (lanes.width() * 0.3).max(40.0);
    let pps = st.pps;
    let x_of = |tt: f64| head_x + ((tt - t) as f32) * pps;
    let ruler = Rect::from_min_max(pos2(lanes.min.x, timeline.min.y), pos2(lanes.max.x, timeline.min.y + 34.0));
    let lp = p.with_clip_rect(lanes);
    let step = [1.0 / comp.fps, 2.0 / comp.fps, 5.0 / comp.fps, 0.5, 1.0, 2.0, 5.0, 10.0].into_iter().find(|s| *s as f32 * pps > 9.0).unwrap_or(10.0);
    let mut tick = (((t - (head_x - lanes.min.x) as f64 / pps as f64) / step).floor() * step).max(0.0);
    while tick <= comp.duration + 1e-9 && x_of(tick) < lanes.max.x {
        let x = x_of(tick);
        let whole = (tick - tick.round()).abs() < 1e-6;
        lp.vline(x, ruler.max.y - if whole { 10.0 } else { 5.0 }..=ruler.max.y, Stroke::new(1.0, if whole { TEXT2 } else { MUTED.gamma_multiply(0.6) }));
        if whole && (x - head_x).abs() > 52.0 {
            lp.text(pos2(x + 3.0, ruler.max.y - 12.0), Align2::LEFT_BOTTOM, format!("{}s", tick.round()), theme::mono(10.0), MUTED);
        }
        tick += step;
    }
    for m in &comp.markers {
        let x = x_of(m.t);
        lp.vline(x, ruler.min.y + 4.0..=timeline.max.y, Stroke::new(1.0, MARKER.gamma_multiply(0.5)));
        lp.add(Shape::convex_polygon(vec![pos2(x - 5.0, ruler.min.y + 4.0), pos2(x + 5.0, ruler.min.y + 4.0), pos2(x, ruler.min.y + 11.0)], MARKER, Stroke::NONE));
    }
    // shade outside the comp's time, so it's clear where time starts and stops
    lp.rect_filled(Rect::from_min_max(pos2(x_of(comp.duration), lanes.min.y), lanes.max), 0.0, Color32::from_black_alpha(90));
    lp.rect_filled(Rect::from_min_max(lanes.min, pos2(x_of(0.0), lanes.max.y)), 0.0, Color32::from_black_alpha(90));

    let rows_area = Rect::from_min_max(pos2(timeline.min.x, ruler.max.y), pos2(timeline.max.x, timeline.max.y - 6.0));
    let list: Vec<&Layer> = match &sel {
        Some(l) => vec![l],
        None => comp.layers.iter().collect(),
    };
    let max_off = (list.len() as f32 * ROW - rows_area.height()).max(0.0);
    st.row_off = st.row_off.clamp(0.0, max_off);
    // one gesture on the lanes: sideways moves through time, up and down scrolls the rows
    let drag = ui.interact(Rect::from_min_max(pos2(lanes.min.x, timeline.min.y), lanes.max), ui.scope_id().with("lanes"), Sense::click_and_drag());
    if drag.drag_started() {
        st.drag_axis = None;
    }
    if drag.dragged() {
        let d = drag.drag_delta();
        if st.drag_axis.is_none() && d.length() > 1.0 {
            st.drag_axis = Some(d.x.abs() >= d.y.abs());
        }
        match st.drag_axis {
            Some(true) => {
                *time = (*time - (d.x / pps) as f64).clamp(0.0, comp.duration - frame);
                *playing = false;
            }
            Some(false) => st.row_off = (st.row_off - d.y).clamp(0.0, max_off),
            None => {}
        }
    }
    // two fingers: zoom the time
    if drag.hovered() || drag.dragged() {
        let z = ctx.input(|i| i.zoom_delta());
        if (z - 1.0).abs() > 1e-4 {
            st.pps = (st.pps * z).clamp(8.0, 2400.0);
        }
    }
    let rp = p.with_clip_rect(rows_area);
    let mut picked = None;
    let mut toggle_vis = None;
    for (k, l) in list.iter().enumerate() {
        let row = Rect::from_min_size(pos2(timeline.min.x, rows_area.min.y + k as f32 * ROW - st.row_off), vec2(timeline.width(), ROW));
        if row.max.y < rows_area.min.y || row.min.y > rows_area.max.y {
            continue;
        }
        let on = st.selected == Some(l.id);
        if on {
            rp.rect_filled(row, 0.0, theme::SELECTED);
        }
        // name column like the desktop: eye, color chip, name
        let names = Rect::from_min_size(row.min, vec2(NAMES_W, ROW)).shrink2(vec2(4.0, 4.0));
        rp.rect(names, 18.0, RAISED, Stroke::NONE, StrokeKind::Inside);
        let eye = Rect::from_min_size(names.min, vec2(34.0, names.height()));
        ui::icon(&rp, Rect::from_center_size(eye.center(), vec2(22.0, 22.0)), if l.visible { Icon::Eye } else { Icon::EyeOff }, if l.visible { TEXT2 } else { MUTED });
        rp.rect_filled(Rect::from_center_size(pos2(eye.max.x + 6.0, names.center().y), vec2(9.0, 9.0)), 1.0, label_color(l));
        ui::text_fit(&rp, pos2(eye.max.x + 16.0, names.center().y), &l.name, theme::medium(12.0), if on { TEXT } else { TEXT2 }, names.max.x - eye.max.x - 20.0);
        let eye_resp = ui.interact(eye.intersect(rows_area), ui.scope_id().with(("eye", l.id)), Sense::click());
        if eye_resp.clicked() {
            toggle_vis = Some(l.id);
        }
        let name_resp = ui.interact(Rect::from_min_max(pos2(eye.max.x, names.min.y), names.max).intersect(rows_area), ui.scope_id().with(("name", l.id)), Sense::click());
        if name_resp.clicked() {
            picked = Some(l.id);
        }
        // the bar, its keyframes and markers
        let bar = Rect::from_min_max(pos2(x_of(l.start).max(lanes.min.x - 4.0), row.min.y + 7.0), pos2(x_of(l.end).min(lanes.max.x + 4.0), row.max.y - 7.0));
        let bp = rp.with_clip_rect(lanes.intersect(rows_area));
        if bar.width() > 0.0 {
            let c = label_color(l);
            bp.rect(bar, R, if on { c } else { c.gamma_multiply(0.6) }, if on { Stroke::new(1.5, Color32::WHITE.gamma_multiply(0.85)) } else { Stroke::NONE }, StrokeKind::Inside);
            for kt in key_times(l) {
                diamond(&bp, pos2(x_of(kt), bar.center().y), 5.5, if (kt - t).abs() < 0.5 * frame { BRAND_TEXT } else { TEXT });
            }
            for m in &l.markers {
                let x = x_of(m.t);
                bp.vline(x, bar.y_range(), Stroke::new(1.5, MARKER));
                bp.add(Shape::convex_polygon(vec![pos2(x - 4.0, bar.min.y), pos2(x + 4.0, bar.min.y), pos2(x, bar.min.y + 6.0)], MARKER, Stroke::NONE));
            }
        }
    }
    if comp.layers.is_empty() {
        rp.text(pos2(lanes.min.x + 12.0, rows_area.center().y), Align2::LEFT_CENTER, "Add text or a shape with +", theme::body(13.0), MUTED);
    }
    // a tap on a bar picks its layer
    if drag.clicked()
        && let Some(pos) = drag.interact_pointer_pos()
        && pos.y > ruler.max.y
    {
        let k = ((pos.y - rows_area.min.y + st.row_off) / ROW) as usize;
        picked = list.get(k).map(|l| l.id).or(picked);
    }
    if let Some(id) = picked {
        st.selected = if st.selected == Some(id) && !editing { None } else { Some(id) };
        if st.tool == Tool::More {
            st.tool = Tool::Move;
        }
    }
    if let Some(id) = toggle_vis
        && let Some(l) = project.comp_mut().layers.iter_mut().find(|l| l.id == id)
    {
        l.visible = !l.visible;
    }
    // the playhead and the time on it
    p.vline(head_x, timeline.min.y + 2.0..=timeline.max.y, Stroke::new(2.0, TEXT));
    let tc = Rect::from_center_size(pos2(head_x, timeline.min.y + 13.0), vec2(96.0, 20.0));
    p.rect_filled(tc, R, theme::DEEP);
    p.text(tc.center(), Align2::CENTER_CENTER, crate::timecode(t, comp.fps), theme::mono(12.0), TEXT);

    // ---- add button (nothing picked) or the edit panel (a layer picked)
    match st.selected {
        None => add_button(ui, &ctx, timeline, project, st, &mut out),
        Some(id) => {
            if let Some(o) = edit_panel(ui, panel, project, st, id, t, &comp) {
                out = o;
            }
        }
    }

    // one undo step per change, or per whole gesture while a finger is down
    if *project != before {
        st.pending.get_or_insert(before);
    }
    if !touching && let Some(b) = st.pending.take() {
        st.undo.push(b);
        if st.undo.len() > 200 {
            st.undo.remove(0);
        }
        st.redo.clear();
    }
    out
}

/// The + in the corner and its menu: Text, Shape, Picture or video.
fn add_button(ui: &mut Ui, ctx: &egui::Context, timeline: Rect, project: &mut Project, st: &mut EditState, out: &mut Out) {
    let p = ui.painter().clone();
    let fab = Rect::from_center_size(pos2(timeline.max.x - 40.0, timeline.max.y - 40.0), vec2(56.0, 56.0));
    let resp = ui.interact(fab, ui.scope_id().with("fab"), Sense::click());
    let k = theme::glide(ctx, resp.id.with("press"), if resp.is_pointer_button_down_on() { 0.88 } else { 1.0 });
    let fr = theme::scaled(fab, k);
    p.rect_filled(fr.translate(vec2(0.0, 3.0)), 8.0, Color32::from_black_alpha(80));
    p.rect_filled(fr, 8.0, BRAND);
    ui::icon(&p, Rect::from_center_size(fr.center(), vec2(26.0, 26.0)), Icon::Plus, Color32::WHITE);
    let menu_id = ui.scope_id().with("add_menu");
    let open = ctx.data(|d| d.get_temp::<bool>(menu_id)).unwrap_or(false);
    if resp.clicked() {
        ctx.data_mut(|d| d.insert_temp(menu_id, !open));
    }
    if !open {
        return;
    }
    let m = Rect::from_min_max(pos2(fab.min.x - 170.0, fab.min.y - 3.0 * 48.0 - 22.0), pos2(fab.max.x, fab.min.y - 8.0));
    p.rect(m, R, theme::RAISED2, Stroke::new(1.0, LINE), StrokeKind::Inside);
    let mut mui = ui.new_child(egui::UiBuilder::new().max_rect(m.shrink(6.0)).layout(egui::Layout::top_down(egui::Align::Min)));
    mui.spacing_mut().item_spacing.y = 2.0;
    for (k, (ic, label, ok)) in [(Icon::Text, "Text", true), (Icon::Shape, "Shape", true), (Icon::Image, "Picture or video", false)].into_iter().enumerate() {
        let (r, resp) = mui.allocate_exact_size(vec2(m.width() - 12.0, 48.0), Sense::click());
        let c = if ok { TEXT } else { MUTED };
        if resp.is_pointer_button_down_on() {
            mui.painter().rect_filled(r, R, RAISED);
        }
        ui::icon(mui.painter(), Rect::from_center_size(pos2(r.min.x + 22.0, r.center().y), vec2(22.0, 22.0)), ic, c);
        mui.painter().text(pos2(r.min.x + 44.0, r.center().y), Align2::LEFT_CENTER, label, theme::body(15.0), c);
        if resp.clicked() {
            ctx.data_mut(|d| d.insert_temp(menu_id, false));
            let c = project.comp_mut();
            match k {
                0 => {
                    let size = (c.height.min(c.width) as f32 * 0.12).max(24.0);
                    st.selected = Some(c.add_layer(LayerKind::Text { text: "Text".into(), size, color: [255, 255, 255] }, "Text"));
                    st.tool = Tool::Style;
                }
                1 => {
                    let side = (c.width.min(c.height) as f32 * 0.4) as u32;
                    let n = c.layers.iter().filter(|l| l.name.starts_with("Shape")).count() + 1;
                    st.selected = Some(c.add_layer(LayerKind::Solid { color: [0x1C, 0x4F, 0xFD], width: side, height: side }, &format!("Shape {n}")));
                    st.tool = Tool::Move;
                }
                _ => *out = Out::Toast("Pictures and video from the phone come next (M3)".into()),
            }
        }
    }
}

/// The panel for the picked layer: actions on the left, the control in the middle, modes on the right.
fn edit_panel(ui: &mut Ui, panel: Rect, project: &mut Project, st: &mut EditState, id: Uuid, t: f64, comp: &Comp) -> Option<Out> {
    // the frame a layer gets picked, the layout was already made without the panel: show it next frame
    if panel.height() < 120.0 {
        ui.ctx().request_repaint();
        return None;
    }
    let mut out = None;
    let p = ui.painter().clone();
    p.rect_filled(panel, 0.0, theme::BG);
    p.hline(panel.x_range(), panel.min.y, Stroke::new(1.0, LINE));
    let side = 60.0;
    let left = Rect::from_min_size(panel.min, vec2(side, panel.height()));
    let right = Rect::from_min_max(pos2(panel.max.x - side, panel.min.y), panel.max);
    let mid = Rect::from_min_max(pos2(left.max.x, panel.min.y), pos2(right.min.x, panel.max.y));
    p.rect_filled(left, 0.0, PANEL);
    p.rect_filled(right, 0.0, PANEL);
    let is_text = project.comp().layers.iter().any(|l| l.id == id && matches!(l.kind, LayerKind::Text { .. }));

    // left: close, keyframe, ease, more
    let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(left.shrink2(vec2(8.0, 6.0))).layout(egui::Layout::top_down(egui::Align::Center)));
    lui.spacing_mut().item_spacing.y = 6.0;
    if ui::icon_button(&mut lui, Icon::Back, TEXT).clicked() {
        st.selected = None;
        st.tool = Tool::Move;
        return None;
    }
    let tool = st.tool;
    let on_key = project.comp_mut().layers.iter_mut().find(|l| l.id == id).map(|l| tool.props(l).iter().any(|p| p.has_key_at(t))).unwrap_or(false);
    let keyable = !matches!(tool, Tool::Style | Tool::More);
    if ui::icon_button(&mut lui, Icon::Key, if !keyable { MUTED.gamma_multiply(0.5) } else if on_key { BRAND_TEXT } else { TEXT2 }).clicked() {
        if keyable && let Some(l) = project.comp_mut().layers.iter_mut().find(|l| l.id == id) {
            for p in tool.props(l) {
                if p.has_key_at(t) == on_key {
                    p.toggle_key(t);
                }
            }
        } else {
            out = Some(Out::Toast("Pick Move, Rotate, Scale or Opacity: the diamond keys it".into()));
        }
    }
    if ui::icon_button(&mut lui, Icon::Ease, if on_key { TEXT2 } else { MUTED.gamma_multiply(0.5) }).clicked() {
        if on_key && let Some(l) = project.comp_mut().layers.iter_mut().find(|l| l.id == id) {
            for p in tool.props(l) {
                for k in p.keys.iter_mut().filter(|k| (k.t - t).abs() < 1e-4) {
                    Ease::Easy.apply(k);
                }
            }
            out = Some(Out::Toast("Easy ease on this keyframe".into()));
        } else {
            out = Some(Out::Toast("Move the playhead onto a keyframe to ease it".into()));
        }
    }
    if ui::icon_button(&mut lui, Icon::More, if tool == Tool::More { BRAND_TEXT } else { TEXT2 }).clicked() {
        st.tool = if tool == Tool::More { Tool::Move } else { Tool::More };
    }

    // right: what the middle edits
    let mut rui = ui.new_child(egui::UiBuilder::new().max_rect(right.shrink2(vec2(8.0, 6.0))).layout(egui::Layout::top_down(egui::Align::Center)));
    rui.spacing_mut().item_spacing.y = 0.0;
    for (tl, ic) in [(Tool::Move, Icon::Move), (Tool::Rotate, Icon::Rotate), (Tool::Scale, Icon::Scale), (Tool::Opacity, Icon::Opacity), (Tool::Style, if is_text { Icon::Text } else { Icon::Color })] {
        let on = st.tool == tl;
        let (r, resp) = rui.allocate_exact_size(vec2(44.0, 44.0), Sense::click());
        if on {
            rui.painter().rect_filled(r, R, theme::SELECTED);
        }
        ui::icon(rui.painter(), Rect::from_center_size(r.center(), vec2(24.0, 24.0)), ic, if on { BRAND_TEXT } else { TEXT2 });
        if resp.clicked() {
            st.tool = tl;
        }
    }

    // middle
    let mut mui = ui.new_child(egui::UiBuilder::new().max_rect(mid.shrink2(vec2(10.0, 8.0))).layout(egui::Layout::top_down(egui::Align::Center)));
    let Some(l) = project.comp_mut().layers.iter_mut().find(|l| l.id == id) else { return out };
    let dial = (mid.height() - 16.0).min(mid.width() - 20.0);
    match st.tool {
        Tool::Rotate => {
            let v = l.transform.rotation.value_at(t);
            let turns = (v / 360.0).trunc();
            let d = ui::dial(&mut mui, dial, &format!("{:.0}°", v - turns * 360.0), &if turns != 0.0 { format!("{turns:+.0}×") } else { String::new() });
            if d != 0.0 {
                l.transform.rotation.set_at(t, v + d as f64);
            }
        }
        Tool::Scale => {
            let v = l.transform.scale.value_at(t);
            // one full turn = 100 %
            let d = ui::dial(&mut mui, dial, &format!("{v:.0}%"), "scale");
            if d != 0.0 {
                l.transform.scale.set_at(t, (v + d as f64 / 3.6).max(0.0));
            }
        }
        Tool::Opacity => {
            let v = l.transform.opacity.value_at(t);
            let d = ui::dial(&mut mui, dial, &format!("{v:.0}%"), "opacity");
            if d != 0.0 {
                l.transform.opacity.set_at(t, (v + d as f64 / 3.6).clamp(0.0, 100.0));
            }
        }
        Tool::Move => {
            // a pad: drag in it to nudge finely (the layer moves a quarter as far as the finger)
            let (x, y) = (l.transform.x.value_at(t), l.transform.y.value_at(t));
            mui.label(RichText::new(format!("X {x:.1}    Y {y:.1}")).font(theme::mono(15.0)).color(BRAND_TEXT));
            let (pad, resp) = mui.allocate_exact_size(vec2(mid.width() - 28.0, mid.height() - 60.0), Sense::drag());
            let pp = mui.painter();
            pp.rect(pad, R, RAISED, Stroke::new(1.0, LINE), StrokeKind::Inside);
            ui::icon(pp, Rect::from_center_size(pad.center() - vec2(0.0, 8.0), vec2(34.0, 34.0)), Icon::Move, TEXT2);
            pp.text(pad.center() + vec2(0.0, 26.0), Align2::CENTER_CENTER, "drag here to nudge", theme::body(12.0), MUTED);
            if resp.dragged() {
                let d = resp.drag_delta() * 0.25 * (comp.width as f32 / 400.0);
                l.transform.x.set_at(t, x + d.x as f64);
                l.transform.y.set_at(t, y + d.y as f64);
            }
        }
        Tool::Style => {
            if let LayerKind::Text { text, size, .. } = &mut l.kind {
                mui.add(egui::TextEdit::singleline(text).font(theme::body(16.0)).desired_width(f32::INFINITY).margin(vec2(10.0, 8.0)));
                mui.horizontal(|ui| {
                    ui.label(RichText::new("Size").font(theme::medium(13.0)).color(TEXT2));
                    if let Some(nv) = ui::big_slider(ui, *size as f64, 8.0, 400.0) {
                        *size = nv as f32;
                    }
                });
            }
            mui.label(RichText::new("Color").font(theme::medium(13.0)).color(TEXT2));
            mui.horizontal_wrapped(|ui| {
                let cur = match &l.kind {
                    LayerKind::Text { color, .. } | LayerKind::Solid { color, .. } => Some(*color),
                    _ => None,
                };
                for sw in SWATCHES {
                    let (r, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
                    let on = cur == Some(sw);
                    ui.painter().rect(r.shrink(if on { 1.0 } else { 3.0 }), R, Color32::from_rgb(sw[0], sw[1], sw[2]), Stroke::new(if on { 2.0 } else { 1.0 }, if on { BRAND_TEXT } else { LINE }), StrokeKind::Outside);
                    if resp.clicked() {
                        match &mut l.kind {
                            LayerKind::Text { color, .. } | LayerKind::Solid { color, .. } => *color = sw,
                            _ => {}
                        }
                    }
                }
            });
        }
        Tool::More => {
            let bw = (mid.width() - 40.0) / 2.0;
            let mut act = None;
            mui.horizontal(|ui| {
                if ui::button(ui, "Split here", false, bw).clicked() {
                    act = Some(0);
                }
                if ui::button(ui, "Duplicate", false, bw).clicked() {
                    act = Some(1);
                }
            });
            mui.add_space(6.0);
            mui.horizontal(|ui| {
                if ui::button(ui, "Forward", false, bw).clicked() {
                    act = Some(2);
                }
                if ui::button(ui, "Backward", false, bw).clicked() {
                    act = Some(3);
                }
            });
            mui.add_space(6.0);
            if ui::button(&mut mui, "Delete layer", false, bw * 2.0 + 10.0).clicked() {
                act = Some(4);
            }
            let c = project.comp_mut();
            match act {
                Some(0) => match c.split_layer(id, t) {
                    Some(nid) => st.selected = Some(nid),
                    None => out = Some(Out::Toast("Move the playhead inside the layer to split it".into())),
                },
                Some(1) => st.selected = c.duplicate_layer(id).or(st.selected),
                Some(2) => c.move_layer(id, true),
                Some(3) => c.move_layer(id, false),
                Some(4) => {
                    c.layers.retain(|l| l.id != id);
                    st.selected = None;
                    st.tool = Tool::Move;
                }
                _ => {}
            }
        }
    }
    out
}
