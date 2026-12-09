//! Touch widgets for the phone UI: same colors, fonts and motion as the desktop app
//! (`km_engine::theme`), sized for fingers (44 pt targets), icons drawn as strokes (no emoji).
use egui::{Align2, Color32, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use km_engine::theme::{self, BRAND, BRAND_TEXT, LINE, MUTED, PANEL, RAISED, RAISED2, TEXT, TEXT2, glide};

pub const TOUCH: f32 = 44.0;
pub const R: u8 = 4; // corner radius: small and square-ish, like the desktop cards

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Home,
    Projects,
    Templates,
    Settings,
    Plus,
    Close,
    Back,
    Play,
    Pause,
    Pencil,
    Export,
    Text,
    Shape,
    Image,
    Move,
    Scale,
    Rotate,
    Opacity,
    Color,
    Undo,
    Redo,
    Key,
    Eye,
    EyeOff,
    ToStart,
    ToEnd,
    Marker,
    Fit,
    Gear,
    Ease,
    More,
}

/// Draw `icon` inside `r` with stroke color `c`.
pub fn icon(p: &egui::Painter, r: Rect, icon: Icon, c: Color32) {
    let s = Stroke::new(1.8, c);
    let r = r.shrink(r.width() * 0.18);
    let (cx, cy) = (r.center().x, r.center().y);
    match icon {
        Icon::Home => {
            let roof = vec![pos2(r.min.x, cy - 1.0), pos2(cx, r.min.y), pos2(r.max.x, cy - 1.0)];
            p.add(Shape::line(roof, s));
            p.rect_stroke(Rect::from_min_max(pos2(r.min.x + r.width() * 0.16, cy - 2.0), pos2(r.max.x - r.width() * 0.16, r.max.y)), 1.0, s, StrokeKind::Middle);
        }
        Icon::Projects => {
            let h = r.width() * 0.44;
            for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                let min = pos2(r.min.x + dx * (r.width() - h), r.min.y + dy * (r.height() - h));
                p.rect_stroke(Rect::from_min_size(min, vec2(h, h)), 1.5, s, StrokeKind::Middle);
            }
        }
        Icon::Templates => {
            p.rect_stroke(r, 2.0, s, StrokeKind::Middle);
            p.hline(r.x_range(), r.min.y + r.height() * 0.32, s);
            p.vline(r.min.x + r.width() * 0.38, r.min.y + r.height() * 0.32..=r.max.y, s);
        }
        Icon::Settings => {
            // three sliders
            for (k, f) in [0.25f32, 0.5, 0.75].iter().enumerate() {
                let y = r.min.y + r.height() * f;
                p.hline(r.x_range(), y, s);
                let kx = r.min.x + r.width() * [0.7, 0.3, 0.55][k];
                p.circle(pos2(kx, y), 2.6, PANEL, s);
            }
        }
        Icon::Plus => {
            p.hline(r.x_range(), cy, Stroke::new(2.4, c));
            p.vline(cx, r.y_range(), Stroke::new(2.4, c));
        }
        Icon::Close => {
            p.line_segment([r.left_top(), r.right_bottom()], s);
            p.line_segment([r.right_top(), r.left_bottom()], s);
        }
        Icon::Back => {
            p.add(Shape::line(vec![pos2(cx + 3.0, r.min.y), pos2(cx - 5.0, cy), pos2(cx + 3.0, r.max.y)], s));
        }
        Icon::Play => {
            p.add(Shape::convex_polygon(vec![pos2(r.min.x + 3.0, r.min.y), pos2(r.max.x, cy), pos2(r.min.x + 3.0, r.max.y)], c, Stroke::NONE));
        }
        Icon::Pause => {
            let w = r.width() * 0.28;
            p.rect_filled(Rect::from_min_size(r.min + vec2(r.width() * 0.12, 0.0), vec2(w, r.height())), 1.0, c);
            p.rect_filled(Rect::from_min_size(pos2(r.max.x - r.width() * 0.12 - w, r.min.y), vec2(w, r.height())), 1.0, c);
        }
        Icon::Pencil => {
            p.line_segment([r.left_bottom(), r.right_top()], Stroke::new(2.2, c));
            p.line_segment([r.left_bottom(), r.left_bottom() + vec2(5.0, 0.0)], s);
        }
        Icon::Text => {
            p.hline(r.x_range(), r.min.y + 1.0, Stroke::new(2.2, c));
            p.vline(cx, r.min.y..=r.max.y, Stroke::new(2.2, c));
        }
        Icon::Shape => {
            p.rect_stroke(r.shrink(1.0), 1.0, s, StrokeKind::Middle);
        }
        Icon::Image => {
            p.rect_stroke(r, 1.5, s, StrokeKind::Middle);
            p.add(Shape::line(vec![pos2(r.min.x + 2.0, r.max.y - 3.0), pos2(cx - 2.0, cy), pos2(cx + 3.0, cy + 4.0), pos2(r.max.x - 2.0, cy - 2.0)], s));
            p.circle_stroke(pos2(r.min.x + r.width() * 0.3, r.min.y + r.height() * 0.3), 2.0, s);
        }
        Icon::Move => {
            p.hline(r.x_range(), cy, s);
            p.vline(cx, r.y_range(), s);
            for (a, b, d) in [(r.left_center(), vec2(4.0, 4.0), vec2(4.0, -4.0)), (r.right_center(), vec2(-4.0, 4.0), vec2(-4.0, -4.0)), (r.center_top(), vec2(4.0, 4.0), vec2(-4.0, 4.0)), (r.center_bottom(), vec2(4.0, -4.0), vec2(-4.0, -4.0))] {
                p.add(Shape::line(vec![a + b, a, a + d], s));
            }
        }
        Icon::Scale => {
            p.rect_stroke(Rect::from_min_size(r.min, r.size() * 0.55), 1.0, s, StrokeKind::Middle);
            p.line_segment([r.center(), r.right_bottom()], s);
            p.add(Shape::line(vec![r.right_bottom() + vec2(-6.0, 0.0), r.right_bottom(), r.right_bottom() + vec2(0.0, -6.0)], s));
        }
        Icon::Rotate => {
            let pts: Vec<Pos2> = (0..=20).map(|i| {
                let a = 0.6 + i as f32 / 20.0 * 4.6;
                r.center() + vec2(a.cos(), a.sin()) * r.width() * 0.45
            }).collect();
            let end = *pts.last().expect("points");
            p.add(Shape::line(pts, s));
            p.add(Shape::line(vec![end + vec2(-5.0, -1.0), end, end + vec2(0.0, 5.0)], s));
        }
        Icon::Opacity => {
            p.circle_stroke(r.center(), r.width() * 0.45, s);
            let pts: Vec<Pos2> = (0..=16).map(|i| {
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 / 16.0 * std::f32::consts::PI;
                r.center() + vec2(a.cos(), a.sin()) * r.width() * 0.45
            }).collect();
            p.add(Shape::convex_polygon(pts, c, Stroke::NONE));
        }
        Icon::Color => {
            p.rect_filled(r.shrink(2.0), 2.0, c);
        }
        Icon::Undo | Icon::Redo => {
            let flip = if icon == Icon::Redo { -1.0 } else { 1.0 };
            let pts: Vec<Pos2> = (0..=14).map(|i| {
                let a = std::f32::consts::PI * (1.0 + i as f32 / 14.0);
                pos2(cx + flip * a.cos() * r.width() * 0.38, cy + 3.0 + a.sin() * r.height() * 0.38)
            }).collect();
            let start = pts[0];
            p.add(Shape::line(pts, s));
            p.add(Shape::line(vec![start + vec2(-4.0 * flip, -5.0), start, start + vec2(5.0 * flip, -3.0)], s));
        }
        Icon::Key => {
            p.add(Shape::convex_polygon(vec![r.center_top(), r.right_center(), r.center_bottom(), r.left_center()], c, Stroke::NONE));
        }
        Icon::Eye | Icon::EyeOff => {
            let (w, h) = (r.width() * 0.5, r.height() * 0.32);
            let lid = |sign: f32| -> Vec<Pos2> { (0..=12).map(|i| { let f = i as f32 / 12.0 * 2.0 - 1.0; pos2(cx + f * w, cy + sign * h * (1.0 - f * f)) }).collect() };
            p.add(Shape::line(lid(-1.0), s));
            p.add(Shape::line(lid(1.0), s));
            p.circle_filled(r.center(), h * 0.6, c);
            if icon == Icon::EyeOff {
                p.line_segment([r.left_top() + vec2(2.0, 2.0), r.right_bottom() - vec2(2.0, 2.0)], Stroke::new(2.0, c));
            }
        }
        Icon::ToStart | Icon::ToEnd => {
            let f = if icon == Icon::ToEnd { -1.0 } else { 1.0 };
            let bar_x = cx - f * r.width() * 0.42;
            p.vline(bar_x, r.y_range(), s);
            p.hline(bar_x.min(cx + f * r.width() * 0.42)..=bar_x.max(cx + f * r.width() * 0.42), cy, s);
            let tip = pos2(bar_x + f * 2.0, cy);
            p.add(Shape::line(vec![tip + vec2(f * 6.0, -6.0), tip, tip + vec2(f * 6.0, 6.0)], s));
        }
        Icon::Marker => {
            p.add(Shape::convex_polygon(vec![r.left_top(), r.right_top(), pos2(r.max.x, cy), pos2(cx, r.max.y), pos2(r.min.x, cy)], Color32::TRANSPARENT, s));
        }
        Icon::Fit => {
            for (corner, dx, dy) in [(r.left_top(), 1.0, 1.0), (r.right_top(), -1.0, 1.0), (r.left_bottom(), 1.0, -1.0), (r.right_bottom(), -1.0, -1.0)] {
                p.add(Shape::line(vec![corner + vec2(dx * 7.0, 0.0), corner, corner + vec2(0.0, dy * 7.0)], s));
            }
        }
        Icon::Gear => {
            p.circle_stroke(r.center(), r.width() * 0.2, s);
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([r.center() + d * r.width() * 0.32, r.center() + d * r.width() * 0.48], Stroke::new(2.4, c));
            }
        }
        Icon::Ease => {
            p.rect_stroke(r, 1.0, Stroke::new(1.0, c.gamma_multiply(0.5)), StrokeKind::Middle);
            let pts: Vec<Pos2> = (0..=16).map(|i| { let t = i as f32 / 16.0; let e = t * t * (3.0 - 2.0 * t); pos2(r.min.x + t * r.width(), r.max.y - e * r.height()) }).collect();
            p.add(Shape::line(pts, s));
        }
        Icon::More => {
            for k in -1..=1 {
                p.circle_filled(pos2(cx + k as f32 * r.width() * 0.32, cy), 2.4, c);
            }
        }
        Icon::Export => {
            p.vline(cx, r.min.y..=cy + 3.0, s);
            p.add(Shape::line(vec![pos2(cx - 5.0, r.min.y + 5.0), pos2(cx, r.min.y), pos2(cx + 5.0, r.min.y + 5.0)], s));
            p.add(Shape::line(vec![pos2(r.min.x, cy), pos2(r.min.x, r.max.y), pos2(r.max.x, r.max.y), pos2(r.max.x, cy)], s));
        }
    }
}

/// Square touch target with an icon; squashes a little while pressed.
pub fn icon_button(ui: &mut Ui, ic: Icon, color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(TOUCH, TOUCH), Sense::click());
    let k = glide(ui.ctx(), resp.id.with("press"), if resp.is_pointer_button_down_on() { 0.86 } else { 1.0 });
    if resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(theme::scaled(rect.shrink(4.0), k), R, RAISED);
    }
    icon(ui.painter(), theme::scaled(Rect::from_center_size(rect.center(), vec2(24.0, 24.0)), k), ic, color);
    resp
}

/// Full-width or fixed-width button: primary is brand blue, secondary is a raised outline.
pub fn button(ui: &mut Ui, label: &str, primary: bool, width: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, TOUCH + 4.0), Sense::click());
    let k = glide(ui.ctx(), resp.id.with("press"), if resp.is_pointer_button_down_on() { 0.96 } else { 1.0 });
    let r = theme::scaled(rect, k);
    let p = ui.painter();
    if primary {
        p.rect_filled(r, R, if resp.is_pointer_button_down_on() { Color32::from_rgb(0x3A, 0x66, 0xFF) } else { BRAND });
        p.text(r.center(), Align2::CENTER_CENTER, label, theme::medium(16.0), Color32::WHITE);
    } else {
        p.rect(r, R, if resp.is_pointer_button_down_on() { RAISED2 } else { RAISED }, Stroke::new(1.0, Color32::from_white_alpha(22)), StrokeKind::Inside);
        p.text(r.center(), Align2::CENTER_CENTER, label, theme::medium(15.0), TEXT);
    }
    resp
}

/// A choice chip (frame rate, background): blue when picked.
pub fn chip(ui: &mut Ui, label: &str, on: bool, width: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
    let fill = if on { theme::SELECTED } else { RAISED };
    let stroke = if on { Stroke::new(1.5, BRAND_TEXT) } else { Stroke::new(1.0, LINE) };
    ui.painter().rect(rect, R, fill, stroke, StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, theme::mono(14.0), if on { TEXT } else { TEXT2 });
    resp
}

/// Aspect ratio picker tile: the frame drawn in its own shape.
pub fn aspect_tile(ui: &mut Ui, label: &str, ratio: Option<f32>, on: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(54.0, 64.0), Sense::click());
    let k = glide(ui.ctx(), resp.id.with("pick"), if on { 1.0 } else { 0.0 });
    let p = ui.painter();
    let box_area = Rect::from_min_size(rect.min, vec2(rect.width(), 46.0)).shrink(4.0);
    // every shape fits the same square, so 1:1 isn't drawn bigger than 16:9
    let side = box_area.width().min(box_area.height());
    let frame = match ratio {
        Some(a) if a >= 1.0 => Rect::from_center_size(box_area.center(), vec2(side, side / a)),
        Some(a) => Rect::from_center_size(box_area.center(), vec2(side * a, side)),
        None => Rect::from_center_size(box_area.center(), vec2(side * 0.8, side * 0.8)),
    };
    let fill = Color32::from_rgb(0x1C, 0x4F, 0xFD).gamma_multiply(0.15 + 0.85 * k);
    p.rect(frame, 2.0, if on { fill } else { Color32::TRANSPARENT }, Stroke::new(1.5, if on { BRAND_TEXT } else { TEXT2 }), StrokeKind::Inside);
    if ratio.is_none() {
        icon(p, frame.shrink(5.0), Icon::Pencil, if on { TEXT } else { TEXT2 });
    }
    p.text(pos2(rect.center().x, rect.max.y - 7.0), Align2::CENTER_CENTER, label, theme::mono(11.0), if on { TEXT } else { MUTED });
    resp
}

/// Section title in the feed.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(18.0);
    ui.label(egui::RichText::new(title).font(theme::medium(15.0)).color(TEXT2));
    ui.add_space(6.0);
}

/// A card that rises into place when its screen appears (staggered by `index`), and squashes on press.
pub fn card_motion(ui: &Ui, id: egui::Id, index: usize, age: f64) -> (f32, f32) {
    let shown = age > 0.05 + index as f64 * 0.07;
    let y = glide(ui.ctx(), id.with("rise"), if shown { 0.0 } else { 28.0 });
    let a = glide(ui.ctx(), id.with("fade"), if shown { 1.0 } else { 0.0 }).clamp(0.0, 1.0);
    (y, a)
}

pub fn panel_rect(p: &egui::Painter, r: Rect) {
    p.rect(r, R, PANEL, Stroke::new(1.0, LINE), StrokeKind::Inside);
}

pub fn wordmark(p: &egui::Painter, at: Pos2, size: f32, align: Align2) -> Rect {
    p.text(at, align, "KHAOS MOTION", egui::FontId::new(size, egui::FontFamily::Name("display".into())), TEXT)
}

/// Quick-start size on Home: the frame in its own shape, a name and what it's for.
pub fn preset_tile(ui: &mut Ui, name: &str, sub: &str, ratio: Option<f32>, width: f32, index: usize, age: f64) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 120.0), Sense::click());
    let (y, a) = card_motion(ui, resp.id, index, age);
    let press = glide(ui.ctx(), resp.id.with("press"), if resp.is_pointer_button_down_on() { 0.94 } else { 1.0 });
    let r = theme::scaled(rect.translate(vec2(0.0, y)), press);
    let p = ui.painter();
    panel_rect(p, r);
    let area = Rect::from_min_size(r.min + vec2(0.0, 10.0), vec2(r.width(), 56.0)).shrink2(vec2(14.0, 4.0));
    let side = area.width().min(area.height());
    let f = match ratio {
        Some(k) if k >= 1.0 => vec2(side, side / k),
        Some(k) => vec2(side * k, side),
        None => vec2(side, side),
    };
    let fr = Rect::from_center_size(area.center(), f);
    p.rect(fr, 2.0, BRAND.gamma_multiply(0.18 * a), Stroke::new(1.5, BRAND_TEXT.gamma_multiply(a)), StrokeKind::Inside);
    p.text(pos2(r.center().x, r.max.y - 38.0), Align2::CENTER_CENTER, name, theme::medium(14.0), TEXT.gamma_multiply(a));
    p.text(pos2(r.center().x, r.max.y - 18.0), Align2::CENTER_CENTER, sub, theme::mono(11.0), MUTED.gamma_multiply(a));
    resp
}

/// A project in a sideways row: its frame on its background color, name and size.
pub fn project_tile(ui: &mut Ui, p: &km_core::project::Project, width: f32, index: usize, age: f64, salt: usize) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, width * 1.25 + 48.0), Sense::click());
    let id = resp.id.with(salt);
    let (y, a) = card_motion(ui, id, index, age);
    let press = glide(ui.ctx(), id.with("press"), if resp.is_pointer_button_down_on() { 0.95 } else { 1.0 });
    let r = theme::scaled(rect.translate(vec2(0.0, y)), press);
    let pa = ui.painter();
    panel_rect(pa, r);
    let comp = p.comp();
    let thumb = Rect::from_min_size(r.min + vec2(8.0, 8.0), vec2(r.width() - 16.0, r.width() * 1.25 - 16.0));
    pa.rect_filled(thumb, 2.0, theme::DEEP);
    let k = comp.width as f32 / comp.height as f32;
    let f = if k >= thumb.width() / thumb.height() { vec2(thumb.width(), thumb.width() / k) } else { vec2(thumb.height() * k, thumb.height()) };
    let [cr, cg, cb] = comp.background;
    pa.rect_filled(Rect::from_center_size(thumb.center(), f * 0.92), 1.0, Color32::from_rgb(cr, cg, cb).gamma_multiply(a));
    let n = comp.layers.len();
    pa.text(thumb.center(), Align2::CENTER_CENTER, if n == 0 { "empty".to_owned() } else { format!("{n} layers") }, theme::mono(11.0), Color32::from_white_alpha(110).gamma_multiply(a));
    text_fit(pa, pos2(r.min.x + 10.0, thumb.max.y + 16.0), &p.name, theme::medium(13.0), TEXT.gamma_multiply(a), r.width() - 20.0);
    pa.text(pos2(r.min.x + 10.0, thumb.max.y + 34.0), Align2::LEFT_CENTER, format!("{}×{}", comp.width, comp.height), theme::mono(11.0), MUTED.gamma_multiply(a));
    resp
}

/// One line of text cut to `max_w` with "…" (names longer than their card).
pub fn text_fit(p: &egui::Painter, at: Pos2, text: &str, font: egui::FontId, color: Color32, max_w: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(8.0));
    let galley = p.layout_job(job);
    p.galley(pos2(at.x, at.y - galley.size().y / 2.0), galley, color);
}

/// Big horizontal value slider for fingers: drag anywhere on it; returns the new value if it moved.
pub fn big_slider(ui: &mut Ui, value: f64, lo: f64, hi: f64) -> Option<f64> {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), vec2(rect.width() - 24.0, 4.0));
    let f = ((value - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
    let x = track.min.x + f * track.width();
    let p = ui.painter();
    p.rect_filled(track, 2.0, RAISED);
    p.rect_filled(track.with_max_x(x), 2.0, BRAND);
    let active = resp.is_pointer_button_down_on();
    p.circle(pos2(x, track.center().y), if active { 13.0 } else { 11.0 }, TEXT, Stroke::NONE);
    let pos = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked())?;
    let nf = ((pos.x - track.min.x) / track.width()).clamp(0.0, 1.0) as f64;
    Some(lo + nf * (hi - lo))
}

/// A ring you turn with a finger (rotation, scale, opacity): returns how many degrees it was turned
/// this frame. The value and its unit go in the middle.
pub fn dial(ui: &mut Ui, size: f32, value_text: &str, sub: &str) -> f32 {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::drag());
    let c = rect.center();
    let rad = size * 0.42;
    let p = ui.painter();
    p.circle_stroke(c, rad, Stroke::new(6.0, BRAND));
    let id = resp.id.with("angle");
    let mut turned = 0.0;
    if let Some(pos) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
        let a = (pos - c).angle();
        let prev = ui.ctx().data(|d| d.get_temp::<f32>(id));
        if let Some(prev) = prev {
            let mut d = a - prev;
            if d > std::f32::consts::PI {
                d -= std::f32::consts::TAU;
            } else if d < -std::f32::consts::PI {
                d += std::f32::consts::TAU;
            }
            turned = d.to_degrees();
        }
        ui.ctx().data_mut(|dd| dd.insert_temp(id, a));
    } else {
        ui.ctx().data_mut(|dd| dd.remove::<f32>(id));
    }
    // the knob sits where the finger is (or where it last was)
    let knob_id = resp.id.with("knob");
    let ka = resp.interact_pointer_pos().filter(|_| resp.dragged()).map(|pos| (pos - c).angle()).unwrap_or_else(|| ui.ctx().data(|d| d.get_temp::<f32>(knob_id)).unwrap_or(0.8));
    ui.ctx().data_mut(|d| d.insert_temp(knob_id, ka));
    p.circle(c + vec2(ka.cos(), ka.sin()) * rad, 15.0, TEXT, Stroke::new(1.0, theme::DEEP));
    let box_r = Rect::from_center_size(c + vec2(0.0, 8.0), vec2(size * 0.52, 44.0));
    p.rect_filled(box_r, R, RAISED);
    p.text(box_r.center(), Align2::CENTER_CENTER, value_text, theme::mono(22.0), BRAND_TEXT);
    p.text(c - vec2(0.0, 30.0), Align2::CENTER_CENTER, sub, theme::mono(12.0), MUTED);
    turned
}
