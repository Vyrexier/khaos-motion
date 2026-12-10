//! Home screen (Vault: 24 - Screen Home) and the New project dialog (25).
use crate::app::{Action, HomeNav, KhaosApp, NewProjectForm, file_name};
use crate::theme::{self, BG, BRAND_LINE, DEEP, LINE, MUTED, R_CARD, R_CONTROL, RAISED, TEXT, TEXT2};
use egui::{Align2, Color32, Frame, Margin, RichText, Sense, Stroke, StrokeKind, vec2};
use km_core::project::PRESETS;
use std::path::PathBuf;

pub fn show(ui: &mut egui::Ui, app: &mut KhaosApp) {
    egui::Panel::left("home_nav")
        .exact_size(240.0)
        .resizable(false)
        .frame(Frame::new().fill(DEEP).inner_margin(Margin::symmetric(12, 16)).stroke(Stroke::new(1.0, LINE)))
        .show(ui, |ui| nav(ui, app));

    egui::CentralPanel::default()
        .frame(Frame::new().fill(BG).inner_margin(Margin { left: 32, right: 32, top: 24, bottom: 24 }))
        .show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                banners(ui, app);
                match app.home_nav {
                    HomeNav::Home => home_page(ui, app),
                    HomeNav::Projects => projects_page(ui, app),
                    HomeNav::Templates => empty(ui, "Templates", "Ready-made projects arrive in a later phase"),
                    HomeNav::Plugins => empty(ui, "Plugins", "Luau plugins arrive in phase 4. Plugin folders will be listed here"),
                    HomeNav::Learn => learn_page(ui),
                }
            });
        });
}

fn nav(ui: &mut egui::Ui, app: &mut KhaosApp) {
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.add(egui::Image::new((app.logo.id(), vec2(28.0, 28.0))).corner_radius(R_CONTROL));
        ui.label(RichText::new("Khaos Motion").font(theme::medium(17.0)).color(TEXT));
    });
    ui.add_space(24.0);
    ui.spacing_mut().item_spacing.y = 2.0;
    for (nav, label) in [
        (HomeNav::Home, "Home"),
        (HomeNav::Projects, "Projects"),
        (HomeNav::Templates, "Templates"),
        (HomeNav::Plugins, "Plugins"),
        (HomeNav::Learn, "Learn"),
    ] {
        if nav_item(ui, label, app.home_nav == nav).clicked() {
            app.home_nav = nav;
        }
    }
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        ui.label(RichText::new(format!("v{} · open source", km_core::APP_VERSION)).font(theme::mono(11.0)).color(MUTED));
        ui.add_space(8.0);
        if donate_button(ui).on_hover_text(format!("Khaos Motion is free and open source. Support it: {}", km_core::DONATE_URL)).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(km_core::DONATE_URL));
        }
        if nav_item(ui, "Settings", false).clicked() {
            app.actions.push(Action::OpenSettings);
        }
    });
}

/// Donate: a brand-blue card with a heart that beats now and then and a sheen that crosses it, so
/// it reads as something to do rather than one more menu entry.
fn donate_button(ui: &mut egui::Ui) -> egui::Response {
    let (slot, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    let ctx = ui.ctx().clone();
    let rect = crate::widgets::squash(ui, slot, &resp, 0.96, 1.02);
    let t = ctx.input(|i| i.time) as f32;
    let moving = theme::motion(&ctx) > 0.0;
    let p = ui.painter().with_clip_rect(rect.expand(2.0));
    let top = if resp.hovered() { Color32::from_rgb(0x3A, 0x66, 0xFF) } else { theme::BRAND };
    // two-tone fill: brand blue fading to a deeper blue toward the bottom
    let mut mesh = egui::Mesh::default();
    let deep = Color32::from_rgb(0x12, 0x33, 0xB8);
    for (pos, col) in [(rect.left_top(), top), (rect.right_top(), top), (rect.right_bottom(), deep), (rect.left_bottom(), deep)] {
        mesh.colored_vertex(pos, col);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(mesh));
    // a sheen crosses every few seconds
    if moving {
        let phase = (t / 3.2).fract();
        let x = rect.min.x - 60.0 + (rect.width() + 120.0) * theme::expo_out(phase / 0.35);
        if phase < 0.35 {
            let sheen = vec![egui::pos2(x, rect.min.y), egui::pos2(x + 28.0, rect.min.y), egui::pos2(x + 8.0, rect.max.y), egui::pos2(x - 20.0, rect.max.y)];
            p.add(egui::Shape::convex_polygon(sheen, Color32::from_white_alpha(38), Stroke::NONE));
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(if phase < 0.4 { 16 } else { 200 }));
    }
    p.rect_stroke(rect, R_CARD, Stroke::new(1.0, Color32::from_white_alpha(40)), StrokeKind::Inside);
    // heart: beats twice, then rests
    let beat = if moving { let b = (t / 2.4).fract(); 1.0 + 0.18 * ((b * 2.0 * std::f32::consts::TAU).sin().max(0.0)) * (b < 0.5) as u8 as f32 } else { 1.0 };
    let hc = rect.left_center() + vec2(22.0, 1.0);
    let s = 6.0 * beat;
    // two lobes and a point (egui fills only convex shapes)
    let r = s * 0.55;
    for dx in [-0.5, 0.5] {
        p.circle_filled(hc + vec2(dx * s, -0.35 * s), r, Color32::WHITE);
    }
    p.add(egui::Shape::convex_polygon(vec![hc + vec2(-s * 1.02, -0.15 * s), hc + vec2(s * 1.02, -0.15 * s), hc + vec2(0.0, s * 1.05)], Color32::WHITE, Stroke::NONE));
    p.text(rect.left_center() + vec2(40.0, -8.0), Align2::LEFT_CENTER, "Support Khaos Motion", theme::medium(13.0), Color32::WHITE);
    p.text(rect.left_center() + vec2(40.0, 9.0), Align2::LEFT_CENTER, "Free and open source", theme::body(11.0), Color32::from_white_alpha(200));
    resp
}

pub fn nav_item(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    // the picked item's highlight slides between items: it is drawn into a slot kept under the
    // first item of the list each frame, so it passes under the other labels
    let group = ui.scope_id().with("nav_slide");
    let slot = crate::widgets::slide_slot(ui, group);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() && !active {
        p.rect_filled(rect, R_CONTROL, RAISED);
    }
    if active {
        let r = crate::widgets::slide_rect(ui.ctx(), group, rect);
        let bar = egui::Rect::from_min_size(r.min, vec2(2.0, r.height()));
        p.set(slot, egui::Shape::Vec(vec![egui::Shape::rect_filled(r, R_CONTROL, RAISED), egui::Shape::rect_filled(bar, 0.0, theme::BRAND)]));
    }
    let color = if active { TEXT } else { TEXT2 };
    p.text(rect.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, label, theme::body(14.0), color);
    resp
}

fn banners(ui: &mut egui::Ui, app: &mut KhaosApp) {
    let mut dismiss = None;
    for (i, text) in app.banners.iter().enumerate() {
        Frame::new()
            .fill(theme::AMBER_BG)
            .stroke(Stroke::new(1.0, theme::AMBER.gamma_multiply(0.2)))
            .corner_radius(R_CARD)
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    let c = r.center();
                    ui.painter().add(egui::Shape::convex_polygon(vec![c + vec2(0.0, -6.0), c + vec2(6.5, 5.0), c + vec2(-6.5, 5.0)], Color32::TRANSPARENT, Stroke::new(1.3, theme::AMBER)));
                    ui.painter().vline(c.x, c.y - 2.0..=c.y + 1.5, Stroke::new(1.3, theme::AMBER));
                    ui.label(RichText::new(text).color(theme::AMBER));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new("×").color(theme::AMBER)).frame(false)).on_hover_text("Dismiss").clicked() {
                            dismiss = Some(i);
                        }
                    });
                });
            });
        ui.add_space(8.0);
    }
    if let Some(i) = dismiss {
        app.banners.remove(i);
    }
    if !app.banners.is_empty() {
        ui.add_space(8.0);
    }
}

fn home_page(ui: &mut egui::Ui, app: &mut KhaosApp) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("New project").font(theme::medium(28.0)).color(TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            theme::keycap(ui, "Ctrl N");
            ui.add(egui::TextEdit::singleline(&mut app.search).hint_text("Search").desired_width(220.0));
        });
    });
    ui.add_space(20.0);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
        for (i, p) in PRESETS.into_iter().enumerate() {
            let size = format!("{} × {}", p.width, p.height);
            let (a, rise) = stagger(ui, app, i);
            if ui.scope(|ui| { ui.multiply_opacity(a); preset_card(ui, p.name, &size, Some((p.width as f32, p.height as f32)), rise) }).inner.clicked() {
                let name = app.untitled_name();
                app.actions.push(Action::NewProject { name, width: p.width, height: p.height });
            }
        }
        let (a, rise) = stagger(ui, app, PRESETS.len());
        if ui.scope(|ui| { ui.multiply_opacity(a); preset_card(ui, "Custom", "any size, any fps", None, rise) }).inner.clicked() {
            app.actions.push(Action::OpenNewProjectDialog);
        }
    });
    ui.add_space(16.0);

    let hovering_files = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
    let stroke = Stroke::new(1.0, if hovering_files { BRAND_LINE } else { Color32::from_white_alpha(40) });
    let r = rect.shrink(0.5);
    for (a, b) in [(r.left_top(), r.right_top()), (r.right_top(), r.right_bottom()), (r.right_bottom(), r.left_bottom()), (r.left_bottom(), r.left_top())] {
        ui.painter().extend(egui::Shape::dashed_line(&[a, b], stroke, 6.0, 4.0));
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        "Drop a video, image or .kmo file anywhere to start",
        theme::body(14.0),
        if hovering_files { theme::BRAND_TEXT } else { TEXT2 },
    );
    ui.add_space(28.0);

    ui.horizontal(|ui| {
        ui.label(RichText::new("Recent").font(theme::medium(18.0)).color(TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Open file").clicked() {
                app.actions.push(Action::OpenDialog);
            }
        });
    });
    ui.add_space(12.0);
    let recent = filtered_recent(app);
    if recent.is_empty() {
        ui.label(RichText::new(if app.search.is_empty() { "Projects you save show up here" } else { "No project matches that search" }).color(MUTED));
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(16.0, 16.0);
        for (i, path) in recent.into_iter().enumerate() {
            let (a, rise) = stagger(ui, app, 6 + i);
            ui.scope(|ui| {
                ui.multiply_opacity(a);
                recent_card(ui, app, &path, rise);
            });
        }
    });
}

/// Cards pop in one after another (45 ms apart) when Home appears: fade plus a rise that
/// overshoots a touch. Returns (opacity, y offset). Off when app animation is off.
fn stagger(ui: &egui::Ui, app: &KhaosApp, i: usize) -> (f32, f32) {
    use km_core::settings::UiAnimation;
    if app.settings.appearance.animation != UiAnimation::On {
        return (1.0, 0.0);
    }
    let speed = app.settings.appearance.animation_speed as f64;
    let t = ((ui.input(|inp| inp.time) - app.screen_since - i as f64 * 0.045 / speed) / (0.38 / speed)) as f32;
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    (crate::app::ease_out(t * 1.6), (1.0 - theme::expo_out(t)) * 22.0)
}

fn filtered_recent(app: &KhaosApp) -> Vec<PathBuf> {
    let q = app.search.to_lowercase();
    app.settings.recent.iter().filter(|p| q.is_empty() || file_name(p).to_lowercase().contains(&q)).cloned().collect()
}

fn preset_card(ui: &mut egui::Ui, name: &str, size: &str, aspect: Option<(f32, f32)>, rise: f32) -> egui::Response {
    let (slot, resp) = ui.allocate_exact_size(vec2(168.0, 152.0), Sense::click());
    let (lift, press) = crate::widgets::card_motion(ui, &resp);
    let rect = crate::widgets::scaled(slot.translate(vec2(0.0, rise - lift)), press);
    let p = ui.painter();
    if lift > 0.5 {
        p.rect_filled(slot.translate(vec2(0.0, 6.0)).shrink(6.0), R_CARD, Color32::from_black_alpha((lift * 18.0) as u8));
    }
    let fill = if resp.hovered() { RAISED } else { theme::PANEL };
    p.rect(rect, R_CARD, fill, Stroke::new(1.0, LINE), StrokeKind::Inside);
    let shape_center = rect.center_top() + vec2(0.0, 56.0);
    match aspect {
        Some((w, h)) => {
            let s = 72.0 / w.max(h);
            let shape = egui::Rect::from_center_size(shape_center, vec2(w * s, h * s));
            p.rect(shape, R_CONTROL, RAISED, Stroke::new(1.5, Color32::from_white_alpha(80)), StrokeKind::Inside);
        }
        None => {
            let shape = egui::Rect::from_center_size(shape_center, vec2(60.0, 60.0));
            p.rect_stroke(shape, R_CONTROL, Stroke::new(1.0, Color32::from_white_alpha(60)), StrokeKind::Inside);
            p.text(shape.center(), Align2::CENTER_CENTER, "+", theme::body(24.0), TEXT2);
        }
    }
    p.text(rect.center_bottom() - vec2(0.0, 38.0), Align2::CENTER_CENTER, name, theme::medium(15.0), TEXT);
    p.text(rect.center_bottom() - vec2(0.0, 18.0), Align2::CENTER_CENTER, size, theme::mono(11.0), MUTED);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn ago(path: &PathBuf) -> Option<String> {
    let secs = std::fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()?.as_secs();
    Some(match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86_399 => format!("{} hours ago", secs / 3600),
        86_400..=172_799 => "yesterday".into(),
        _ => format!("{} days ago", secs / 86_400),
    })
}

fn recent_card(ui: &mut egui::Ui, app: &mut KhaosApp, path: &PathBuf, rise: f32) {
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let when = ago(path);
    let missing = when.is_none();
    let (slot, resp) = ui.allocate_exact_size(vec2(168.0, 299.0 + 44.0), Sense::click());
    let (lift, press) = crate::widgets::card_motion(ui, &resp);
    let rect = crate::widgets::scaled(slot.translate(vec2(0.0, rise - lift)), press);
    let thumb = egui::Rect::from_min_size(rect.min, vec2(168.0, 299.0));
    let p = ui.painter();
    match cover(ui.ctx(), path) {
        // cover saved in the project: fill the card, cropped to its shape
        Some(tex) => {
            let [w, h] = tex.resolution().map(|v| v as f32);
            let (cw, ch) = (thumb.width() / thumb.height(), w / h);
            let uv = if ch > cw {
                let k = cw / ch;
                egui::Rect::from_min_max(egui::pos2((1.0 - k) / 2.0, 0.0), egui::pos2((1.0 + k) / 2.0, 1.0))
            } else {
                let k = ch / cw;
                egui::Rect::from_min_max(egui::pos2(0.0, (1.0 - k) / 2.0), egui::pos2(1.0, (1.0 + k) / 2.0))
            };
            egui::Image::new(&tex).uv(uv).corner_radius(R_CARD).paint_at(ui, thumb);
        }
        // no cover yet (saved before covers existed, or never rendered): say so with a picture icon
        None => {
            p.rect_filled(thumb, R_CARD, theme::RAISED);
            no_picture_icon(p, thumb.center() - vec2(0.0, 10.0), TEXT2);
            p.text(thumb.center() + vec2(0.0, 26.0), Align2::CENTER_CENTER, "No preview", theme::body(12.0), MUTED);
            p.text(thumb.center() + vec2(0.0, 44.0), Align2::CENTER_CENTER, "save once to make one", theme::body(11.0), MUTED);
        }
    }
    let border = if resp.hovered() { Color32::from_white_alpha(60) } else { LINE };
    p.rect_stroke(thumb, R_CARD, Stroke::new(1.0, border), StrokeKind::Inside);
    if missing {
        p.rect_filled(thumb, R_CARD, Color32::from_black_alpha(140));
        p.text(thumb.center_bottom() - vec2(0.0, 20.0), Align2::CENTER_CENTER, "File not found", theme::body(12.0), theme::AMBER);
    }
    let galley = p.layout(name.clone(), theme::medium(14.0), if missing { MUTED } else { TEXT }, 168.0);
    p.galley(thumb.left_bottom() + vec2(0.0, 8.0), galley, TEXT);
    p.text(thumb.left_bottom() + vec2(0.0, 30.0), Align2::LEFT_TOP, when.unwrap_or_else(|| "moved or deleted".into()), theme::body(12.0), MUTED);

    let resp = resp.on_hover_text(path.display().to_string());
    if resp.clicked() {
        if missing {
            app.actions.push(Action::RemoveRecent(path.clone()));
        } else {
            app.actions.push(Action::Open(path.clone()));
        }
    }
    resp.context_menu(|ui| {
        if !missing && ui.button("Open").clicked() {
            app.actions.push(Action::Open(path.clone()));
        }
        if ui.button("Remove from list").clicked() {
            app.actions.push(Action::RemoveRecent(path.clone()));
        }
    });
}

/// A project's cover texture, read once from its file and kept until the file changes.
fn cover(ctx: &egui::Context, path: &PathBuf) -> Option<egui::TextureHandle> {
    type Covers = std::collections::HashMap<PathBuf, (Option<std::time::SystemTime>, Option<egui::TextureHandle>)>;
    let id = egui::Id::unique("project_covers");
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    if let Some((m, tex)) = ctx.data(|d| d.get_temp::<Covers>(id)).and_then(|c| c.get(path).cloned())
        && m == modified
    {
        return tex;
    }
    let tex = km_core::file::thumbnail(path).and_then(|png| image::load_from_memory(&png).ok()).map(|img| {
        let img = img.to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        ctx.load_texture(format!("cover {}", path.display()), egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR)
    });
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Covers>(id).insert(path.clone(), (modified, tex.clone())));
    tex
}

/// A framed landscape with a slash: "there is no picture here".
fn no_picture_icon(p: &egui::Painter, c: egui::Pos2, col: Color32) {
    let r = egui::Rect::from_center_size(c, vec2(44.0, 34.0));
    let s = Stroke::new(1.6, col);
    p.rect_stroke(r, 3.0, s, StrokeKind::Inside);
    p.circle_stroke(r.left_top() + vec2(12.0, 11.0), 4.0, s);
    p.line(vec![r.left_bottom() + vec2(4.0, -5.0), r.center() + vec2(-2.0, 2.0), r.center() + vec2(5.0, 8.0), r.right_center() + vec2(-8.0, 0.0), r.right_bottom() + vec2(-4.0, -5.0)], s);
    p.line_segment([r.left_top() + vec2(-4.0, -4.0), r.right_bottom() + vec2(4.0, 4.0)], Stroke::new(2.0, col));
}

fn projects_page(ui: &mut egui::Ui, app: &mut KhaosApp) {
    ui.label(RichText::new("Projects").font(theme::medium(28.0)).color(TEXT));
    ui.add_space(16.0);
    if app.settings.recent.is_empty() {
        ui.label(RichText::new("No saved projects yet").color(MUTED));
    }
    for path in app.settings.recent.clone() {
        let row = ui.horizontal(|ui| {
            ui.set_min_height(36.0);
            ui.label(RichText::new(file_name(&path)).color(TEXT));
            ui.label(RichText::new(path.parent().map(|d| d.display().to_string()).unwrap_or_default()).font(theme::mono(11.0)).color(MUTED));
        });
        if row.response.interact(Sense::click()).clicked() {
            app.actions.push(Action::Open(path));
        }
    }
}

fn learn_page(ui: &mut egui::Ui) {
    ui.label(RichText::new("Shortcuts").font(theme::medium(28.0)).color(TEXT));
    ui.add_space(16.0);
    egui::Grid::new("keys").spacing(vec2(24.0, 10.0)).show(ui, |ui| {
        for (keys, what) in [
            ("Ctrl N", "New project"),
            ("Ctrl O", "Open project"),
            ("Ctrl S", "Save"),
            ("Ctrl Shift S", "Save as"),
            ("Ctrl I", "Import media"),
            ("Ctrl Z", "Undo"),
            ("Ctrl D", "Duplicate layer"),
            ("Del", "Delete layer"),
            ("Ctrl wheel or = / -", "Zoom the timeline"),
            ("Wheel / middle drag", "Zoom / move the composition view"),
            ("Ctrl Shift Z", "Redo"),
            ("Space", "Play and pause"),
            ("Ctrl ,", "Settings"),
        ] {
            theme::keycap(ui, keys);
            ui.label(RichText::new(what).color(TEXT2));
            ui.end_row();
        }
    });
}

pub fn empty(ui: &mut egui::Ui, title: &str, text: &str) {
    ui.label(RichText::new(title).font(theme::medium(28.0)).color(TEXT));
    ui.add_space(12.0);
    ui.label(RichText::new(text).color(MUTED));
}

/// New project, and (same fields) Composition settings for the open comp.
pub fn new_project_form(ui: &mut egui::Ui, form: &mut NewProjectForm, title: &str, close: &mut bool, create: &mut Option<NewProjectForm>) {
    use crate::widgets::{dialog_button, hot_value};
    ui.set_width(440.0);
    let about = if title.starts_with("Composition") { "Size, frame rate and length of the open comp" } else { "Size, frame rate and length of the new project" };
    crate::widgets::dialog_header(ui, title, about);
    ui.add_space(14.0);
    let label = |ui: &mut egui::Ui, text: &str| {
        let (r, _) = ui.allocate_exact_size(vec2(96.0, 20.0), Sense::hover());
        ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, text, theme::body(12.0), TEXT2);
    };
    egui::Grid::new("np").num_columns(2).spacing(vec2(12.0, 8.0)).show(ui, |ui| {
        label(ui, "Name:");
        ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(280.0).font(theme::body(12.0)));
        ui.end_row();

        label(ui, "Preset:");
        let current = PRESETS.iter().find(|p| p.width == form.width && p.height == form.height).map(|p| p.name).unwrap_or("Custom");
        egui::ComboBox::from_id_salt("preset").selected_text(RichText::new(current).font(theme::body(12.0))).width(280.0).show_ui(ui, |ui| {
            for p in PRESETS {
                if ui.selectable_label(current == p.name, p.name).clicked() {
                    form.width = p.width;
                    form.height = p.height;
                }
            }
        });
        ui.end_row();

        let (mut w, mut h) = (form.width as f64, form.height as f64);
        label(ui, "Width:");
        if hot_value(ui, "np_w", &mut w, 2.0, 0, " px") {
            form.width = w.clamp(16.0, 8192.0) as u32;
        }
        ui.end_row();
        label(ui, "Height:");
        if hot_value(ui, "np_h", &mut h, 2.0, 0, " px") {
            form.height = h.clamp(16.0, 8192.0) as u32;
        }
        ui.end_row();

        label(ui, "Frame rate:");
        ui.horizontal(|ui| {
            if hot_value(ui, "np_fps", &mut form.fps, 0.1, 2, " fps") {
                form.fps = form.fps.clamp(1.0, 240.0);
            }
            ui.add_space(12.0);
            for fps in [24.0, 25.0, 30.0, 60.0] {
                if theme::segment(ui, form.fps == fps, &format!("{fps}")).clicked() {
                    form.fps = fps;
                }
            }
        });
        ui.end_row();

        label(ui, "Duration:");
        if hot_value(ui, "np_dur", &mut form.duration, 0.1, 2, " s") {
            form.duration = form.duration.clamp(0.1, 3600.0);
        }
        ui.end_row();

        label(ui, "Background:");
        crate::widgets::color_button(ui, "np_bg", &mut form.background);
        ui.end_row();
    });
    ui.add_space(8.0);
    let note = if form.width % 2 == 1 || form.height % 2 == 1 { "Odd sizes are rounded up to even numbers, which video encoders need" } else { "Drag a blue number sideways to change it, or click it to type" };
    ui.label(RichText::new(note).font(theme::body(11.0)).color(MUTED));
    ui.add_space(16.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let can = !form.name.trim().is_empty();
        if (dialog_button(ui, "OK", true).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter))) && can {
            *create = Some(form.clone());
        }
        if dialog_button(ui, "Cancel", false).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            *close = true;
        }
    });
}
