//! Touch widgets for the phone UI: same colors, fonts and motion as the desktop app
//! (`km_engine::theme`), sized for fingers (44 pt targets), icons drawn as strokes (no emoji).
//! Look: the "Khaos Motion mobile screens" design (Vault: 75 - Mobile (Android), v3).
use egui::{Align2, Color32, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use km_engine::theme::{self, BRAND, BRAND_TEXT, MUTED, TEXT, TEXT2};

// The phone's neutrals. The PC's steps (#0F0F10 → #232325) read as one black on a phone screen
// (people couldn't tell the preview from the panels), so these sit further apart; the viewer's
// stage is a mid grey around the frame, like AE's pasteboard.
pub const DEEP: Color32 = Color32::from_rgb(0x11, 0x11, 0x14);
pub const BG: Color32 = Color32::from_rgb(0x18, 0x18, 0x1C);
pub const PANEL: Color32 = Color32::from_rgb(0x21, 0x21, 0x26);
pub const RAISED: Color32 = Color32::from_rgb(0x2C, 0x2C, 0x32);
pub const RAISED2: Color32 = Color32::from_rgb(0x37, 0x37, 0x3E);
/// hairlines: #EDEDED at 13%
pub const LINE: Color32 = Color32::from_rgba_premultiplied(31, 31, 31, 33);
pub const SELECTED: Color32 = Color32::from_rgb(0x1E, 0x29, 0x55);
/// the viewer around the comp frame
pub const STAGE: Color32 = Color32::from_rgb(0x34, 0x34, 0x3A);

pub const TOUCH: f32 = 44.0;
/// corner radius of buttons, fields and cards
pub const R: u8 = 8;
/// the off state of switches and empty slider tracks
pub const OFF: Color32 = Color32::from_rgb(0x3A, 0x3A, 0x3E);

#[derive(Clone, Copy, PartialEq, Debug)]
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
    Text,
    Shape,
    Image,
    Select,
    Undo,
    Redo,
    Key,
    KeyOutline,
    Eye,
    EyeOff,
    More,
    Search,
    Folder,
    Speaker,
    Mute,
    Grip,
    Maximize,
    Chevron,
    ChevronRight,
    Timeline,
    Sliders,
    Sparkle,
    Music,
    Link,
    Scissors,
    Copy,
    Trash,
    Stopwatch,
    PrevKey,
    NextKey,
    /// to the previous / next stop: a triangle against a bar
    PrevStop,
    NextStop,
    Fit,
    Stretch,
    Magnet,
    /// playhead lock: a padlock
    Lock,
    /// a marker: a flag on a pole
    Marker,
    /// to the playhead: brackets around a line
    Playhead,
    /// the move / rotate pad: a touchpad with a finger dot
    Pad,
    Graph,
    Gear,
}

/// Draw `icon` inside `r` with stroke color `c`.
pub fn icon(p: &egui::Painter, r: Rect, icon: Icon, c: Color32) {
    let s = Stroke::new(1.7, c);
    let r = r.shrink(r.width() * 0.16);
    let (cx, cy) = (r.center().x, r.center().y);
    let (w, h) = (r.width(), r.height());
    let at = |fx: f32, fy: f32| pos2(r.min.x + fx * w, r.min.y + fy * h);
    match icon {
        Icon::Home => {
            p.add(Shape::closed_line(vec![at(0.0, 0.42), at(0.5, 0.0), at(1.0, 0.42), at(1.0, 1.0), at(0.0, 1.0)], s));
        }
        Icon::Projects => {
            let q = w * 0.42;
            for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                let min = pos2(r.min.x + dx * (w - q), r.min.y + dy * (h - q));
                p.rect_stroke(Rect::from_min_size(min, vec2(q, q)), 1.5, s, StrokeKind::Middle);
            }
        }
        Icon::Templates => {
            p.rect_stroke(r.shrink2(vec2(w * 0.08, 0.0)), 2.0, s, StrokeKind::Middle);
            for (k, f) in [0.3f32, 0.5, 0.7].iter().enumerate() {
                p.hline(r.min.x + w * 0.28..=r.max.x - w * if k == 2 { 0.4 } else { 0.28 }, r.min.y + h * f, s);
            }
        }
        Icon::Settings => {
            p.circle_stroke(r.center(), w * 0.17, s);
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([r.center() + d * w * 0.32, r.center() + d * w * 0.48], s);
            }
        }
        Icon::Plus => {
            p.hline(r.x_range(), cy, Stroke::new(2.0, c));
            p.vline(cx, r.y_range(), Stroke::new(2.0, c));
        }
        Icon::Close => {
            let r = r.shrink(w * 0.08);
            p.line_segment([r.left_top(), r.right_bottom()], s);
            p.line_segment([r.right_top(), r.left_bottom()], s);
        }
        Icon::Back => {
            p.add(Shape::line(vec![at(0.62, 0.08), at(0.28, 0.5), at(0.62, 0.92)], s));
        }
        Icon::Play => {
            p.add(Shape::convex_polygon(vec![at(0.18, 0.04), at(0.95, 0.5), at(0.18, 0.96)], c, Stroke::NONE));
        }
        Icon::Pause => {
            let bw = w * 0.26;
            p.rect_filled(Rect::from_min_size(at(0.14, 0.04), vec2(bw, h * 0.92)), 1.0, c);
            p.rect_filled(Rect::from_min_size(pos2(r.max.x - w * 0.14 - bw, r.min.y + h * 0.04), vec2(bw, h * 0.92)), 1.0, c);
        }
        Icon::Text => {
            p.hline(at(0.1, 0.0).x..=at(0.9, 0.0).x, r.min.y + 1.0, s);
            p.vline(cx, r.min.y..=r.max.y, s);
        }
        Icon::Shape => {
            p.rect_stroke(Rect::from_min_max(at(0.0, 0.15), at(1.0, 0.85)), 1.0, s, StrokeKind::Middle);
        }
        Icon::Image => {
            p.rect_stroke(Rect::from_min_max(at(0.0, 0.1), at(1.0, 0.9)), 1.5, s, StrokeKind::Middle);
            p.add(Shape::line(vec![at(0.0, 0.72), at(0.3, 0.45), at(0.55, 0.68), at(0.72, 0.52), at(1.0, 0.8)], s));
        }
        Icon::Select => {
            p.add(Shape::closed_line(vec![at(0.12, 0.0), at(0.9, 0.48), at(0.52, 0.58), at(0.4, 0.96)], s));
        }
        Icon::Undo | Icon::Redo => {
            let flip = if icon == Icon::Redo { -1.0 } else { 1.0 };
            let pts: Vec<Pos2> = (0..=14)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.0 + i as f32 / 14.0);
                    pos2(cx + flip * a.cos() * w * 0.38, cy + 3.0 + a.sin() * h * 0.38)
                })
                .collect();
            let start = pts[0];
            p.add(Shape::line(pts, s));
            p.add(Shape::line(vec![start + vec2(-4.0 * flip, -5.0), start, start + vec2(5.0 * flip, -3.0)], s));
        }
        Icon::Key => {
            p.add(Shape::convex_polygon(vec![r.center_top(), r.right_center(), r.center_bottom(), r.left_center()], c, Stroke::NONE));
        }
        Icon::KeyOutline => {
            p.add(Shape::closed_line(vec![r.center_top(), r.right_center(), r.center_bottom(), r.left_center()], s));
        }
        Icon::Eye | Icon::EyeOff => {
            let (ew, eh) = (w * 0.5, h * 0.3);
            let lid = |sign: f32| -> Vec<Pos2> {
                (0..=12)
                    .map(|i| {
                        let f = i as f32 / 12.0 * 2.0 - 1.0;
                        pos2(cx + f * ew, cy + sign * eh * (1.0 - f * f))
                    })
                    .collect()
            };
            p.add(Shape::line(lid(-1.0), s));
            p.add(Shape::line(lid(1.0), s));
            p.circle_stroke(r.center(), eh * 0.62, s);
            if icon == Icon::EyeOff {
                p.line_segment([at(0.1, 0.1), at(0.9, 0.9)], s);
            }
        }
        Icon::More => {
            for k in -1..=1 {
                p.circle_filled(pos2(cx, cy + k as f32 * h * 0.34), 1.8, c);
            }
        }
        Icon::Search => {
            p.circle_stroke(at(0.42, 0.42), w * 0.32, s);
            p.line_segment([at(0.66, 0.66), at(0.98, 0.98)], s);
        }
        Icon::Folder => {
            p.add(Shape::closed_line(vec![at(0.0, 0.15), at(0.38, 0.15), at(0.48, 0.3), at(1.0, 0.3), at(1.0, 0.9), at(0.0, 0.9)], s));
        }
        Icon::Speaker | Icon::Mute => {
            p.add(Shape::closed_line(vec![at(0.0, 0.36), at(0.22, 0.36), at(0.5, 0.1), at(0.5, 0.9), at(0.22, 0.64), at(0.0, 0.64)], s));
            if icon == Icon::Speaker {
                let arc = |rad: f32| -> Vec<Pos2> {
                    (0..=8)
                        .map(|i| {
                            let a = -0.8 + i as f32 / 8.0 * 1.6;
                            pos2(r.min.x + w * 0.5 + a.cos() * rad, cy + a.sin() * rad)
                        })
                        .collect()
                };
                p.add(Shape::line(arc(w * 0.22), s));
                p.add(Shape::line(arc(w * 0.42), s));
            } else {
                p.line_segment([at(0.66, 0.34), at(0.98, 0.66)], s);
                p.line_segment([at(0.98, 0.34), at(0.66, 0.66)], s);
            }
        }
        Icon::Grip => {
            for (fx, fy) in [(0.36, 0.2), (0.64, 0.2), (0.36, 0.5), (0.64, 0.5), (0.36, 0.8), (0.64, 0.8)] {
                p.circle_filled(at(fx, fy), 1.6, c);
            }
        }
        Icon::Maximize => {
            for (corner, dx, dy) in [(r.left_top(), 1.0, 1.0), (r.right_top(), -1.0, 1.0), (r.left_bottom(), 1.0, -1.0), (r.right_bottom(), -1.0, -1.0)] {
                p.add(Shape::line(vec![corner + vec2(dx * w * 0.3, 0.0), corner, corner + vec2(0.0, dy * h * 0.3)], s));
            }
        }
        Icon::Chevron => {
            p.add(Shape::line(vec![at(0.18, 0.36), at(0.5, 0.68), at(0.82, 0.36)], s));
        }
        Icon::ChevronRight => {
            p.add(Shape::line(vec![at(0.36, 0.18), at(0.68, 0.5), at(0.36, 0.82)], s));
        }
        Icon::Timeline => {
            p.hline(at(0.0, 0.0).x..=at(1.0, 0.0).x, at(0.0, 0.2).y, s);
            p.hline(at(0.0, 0.0).x..=at(0.66, 0.0).x, cy, s);
            p.hline(at(0.0, 0.0).x..=at(0.36, 0.0).x, at(0.0, 0.8).y, s);
        }
        Icon::Sliders => {
            let rad = (h * 0.12).clamp(1.6, 2.3);
            for (k, f) in [0.16f32, 0.5, 0.84].iter().enumerate() {
                let y = r.min.y + h * f;
                let kx = r.min.x + w * [0.72, 0.28, 0.56][k];
                if kx - rad > r.min.x {
                    p.hline(r.min.x..=(kx - rad), y, s);
                }
                if kx + rad < r.max.x {
                    p.hline((kx + rad)..=r.max.x, y, s);
                }
                p.circle_stroke(pos2(kx, y), rad, s);
            }
        }
        Icon::Sparkle => {
            p.add(Shape::closed_line(vec![at(0.5, 0.0), at(0.6, 0.4), at(1.0, 0.5), at(0.6, 0.6), at(0.5, 1.0), at(0.4, 0.6), at(0.0, 0.5), at(0.4, 0.4)], s));
        }
        Icon::Music => {
            p.circle_stroke(at(0.22, 0.8), w * 0.16, s);
            p.circle_stroke(at(0.78, 0.7), w * 0.16, s);
            p.add(Shape::line(vec![at(0.38, 0.8), at(0.38, 0.12), at(0.94, 0.0), at(0.94, 0.7)], s));
        }
        Icon::Link => {
            p.rect_stroke(Rect::from_center_size(at(0.34, 0.62), vec2(w * 0.5, h * 0.3)), 6.0, s, StrokeKind::Middle);
            p.rect_stroke(Rect::from_center_size(at(0.66, 0.38), vec2(w * 0.5, h * 0.3)), 6.0, s, StrokeKind::Middle);
        }
        Icon::Scissors => {
            p.circle_stroke(at(0.2, 0.78), w * 0.16, s);
            p.circle_stroke(at(0.8, 0.78), w * 0.16, s);
            p.line_segment([at(0.3, 0.66), at(0.82, 0.0)], s);
            p.line_segment([at(0.7, 0.66), at(0.18, 0.0)], s);
        }
        Icon::Copy => {
            p.rect_stroke(Rect::from_min_max(at(0.3, 0.3), at(1.0, 1.0)), 1.5, s, StrokeKind::Middle);
            p.add(Shape::line(vec![at(0.7, 0.14), at(0.7, 0.0), at(0.0, 0.0), at(0.0, 0.7), at(0.14, 0.7)], s));
        }
        Icon::Trash => {
            p.hline(r.x_range(), at(0.0, 0.18).y, s);
            p.add(Shape::line(vec![at(0.36, 0.18), at(0.4, 0.0), at(0.6, 0.0), at(0.64, 0.18)], s));
            p.add(Shape::line(vec![at(0.12, 0.18), at(0.2, 1.0), at(0.8, 1.0), at(0.88, 0.18)], s));
        }
        Icon::Stopwatch => {
            p.circle_stroke(at(0.5, 0.58), w * 0.4, s);
            p.line_segment([at(0.5, 0.58), at(0.5, 0.36)], s);
            p.hline(at(0.38, 0.0).x..=at(0.62, 0.0).x, r.min.y + 1.0, s);
        }
        Icon::Fit => {
            p.rect_stroke(r, 1.5, s, StrokeKind::Middle);
            p.rect_stroke(Rect::from_center_size(r.center(), vec2(w * 0.5, h * 0.5)), 1.0, s, StrokeKind::Middle);
        }
        Icon::Stretch => {
            p.rect_stroke(r, 1.5, s, StrokeKind::Middle);
            for (a, b) in [(at(0.2, 0.5), at(0.8, 0.5)), (at(0.5, 0.2), at(0.5, 0.8))] {
                p.line_segment([a, b], s);
            }
            for (tip, dx, dy) in [(at(0.2, 0.5), 1.0, 0.0), (at(0.8, 0.5), -1.0, 0.0), (at(0.5, 0.2), 0.0, 1.0), (at(0.5, 0.8), 0.0, -1.0)] {
                let k = w * 0.12;
                p.add(Shape::line(vec![tip + vec2(dx * k - dy * k, dy * k - dx * k), tip, tip + vec2(dx * k + dy * k, dy * k + dx * k)], s));
            }
        }
        Icon::Lock => {
            p.rect_stroke(Rect::from_min_max(at(0.1, 0.45), at(0.9, 1.0)), 2.0, s, StrokeKind::Middle);
            let arch: Vec<Pos2> = (0..=10).map(|i| {
                let a = std::f32::consts::PI * i as f32 / 10.0;
                pos2(cx - a.cos() * w * 0.26, at(0.0, 0.42).y - a.sin() * h * 0.36)
            }).collect();
            p.add(Shape::line(arch, s));
            p.vline(cx, at(0.0, 0.66).y..=at(0.0, 0.8).y, s);
        }
        Icon::Marker => {
            p.vline(at(0.18, 0.0).x, r.min.y..=r.max.y, s);
            p.add(Shape::closed_line(vec![at(0.18, 0.0), at(0.95, 0.0), at(0.72, 0.25), at(0.95, 0.5), at(0.18, 0.5)], s));
        }
        Icon::Playhead => {
            p.vline(cx, at(0.0, 0.18).y..=r.max.y, s);
            p.add(Shape::convex_polygon(vec![at(0.34, 0.0), at(0.66, 0.0), at(0.5, 0.2)], c, Stroke::NONE));
            p.add(Shape::line(vec![at(0.2, 0.3), at(0.0, 0.3), at(0.0, 0.9), at(0.2, 0.9)], s));
            p.add(Shape::line(vec![at(0.8, 0.3), at(1.0, 0.3), at(1.0, 0.9), at(0.8, 0.9)], s));
        }
        Icon::Pad => {
            p.rect_stroke(r, 3.0, s, StrokeKind::Middle);
            p.circle_filled(at(0.6, 0.42), w * 0.11, c);
            p.add(Shape::line(vec![at(0.25, 0.72), at(0.45, 0.56)], s));
        }
        Icon::Magnet => {
            p.add(Shape::line(vec![at(0.1, 0.0), at(0.1, 0.55), at(0.2, 0.85), at(0.5, 1.0), at(0.8, 0.85), at(0.9, 0.55), at(0.9, 0.0)], s));
            p.add(Shape::line(vec![at(0.38, 0.0), at(0.38, 0.55), at(0.5, 0.68), at(0.62, 0.55), at(0.62, 0.0)], s));
            p.hline(at(0.1, 0.0).x..=at(0.38, 0.0).x, at(0.0, 0.22).y, s);
            p.hline(at(0.62, 0.0).x..=at(0.9, 0.0).x, at(0.0, 0.22).y, s);
        }
        Icon::Graph => {
            p.add(Shape::line(vec![at(0.0, 0.0), at(0.0, 1.0), at(1.0, 1.0)], s));
            let pts: Vec<_> = (0..=12).map(|i| {
                let f = i as f32 / 12.0;
                let e = 1.0 - (1.0 - f).powi(3);
                at(0.1 + f * 0.85, 0.9 - e * 0.8)
            }).collect();
            p.add(Shape::line(pts, s));
        }
        Icon::Gear => {
            p.circle_stroke(r.center(), w * 0.2, s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([r.center() + d * w * 0.32, r.center() + d * w * 0.48], Stroke::new(2.4, c));
            }
            p.circle_stroke(r.center(), w * 0.34, s);
        }
        Icon::PrevStop | Icon::NextStop => {
            let f = if icon == Icon::NextStop { 1.0 } else { -1.0 };
            let x = |k: f32| cx + f * w * k;
            p.add(Shape::convex_polygon(vec![pos2(x(-0.42), r.min.y + h * 0.08), pos2(x(0.24), cy), pos2(x(-0.42), r.max.y - h * 0.08)], c, Stroke::NONE));
            p.vline(x(0.42), r.min.y + h * 0.08..=r.max.y - h * 0.08, Stroke::new(2.0, c));
        }
        Icon::PrevKey | Icon::NextKey => {
            let f = if icon == Icon::NextKey { 1.0 } else { -1.0 };
            p.add(Shape::convex_polygon(vec![pos2(cx - f * w * 0.3, r.min.y + h * 0.15), pos2(cx + f * w * 0.3, cy), pos2(cx - f * w * 0.3, r.max.y - h * 0.15)], c, Stroke::NONE));
        }
    }
}

/// Square touch target with an icon; squashes a little while pressed.
pub fn icon_button(ui: &mut Ui, ic: Icon, color: Color32) -> Response {
    icon_button_sized(ui, ic, color, vec2(TOUCH, TOUCH), 22.0)
}

pub fn icon_button_sized(ui: &mut Ui, ic: Icon, color: Color32, size: egui::Vec2, icon_size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let k = crate::motion::press(ui.ctx(), resp.id, resp.is_pointer_button_down_on());
    if resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(theme::scaled(rect.shrink(3.0), k), R, RAISED);
    }
    icon(ui.painter(), theme::scaled(Rect::from_center_size(rect.center(), vec2(icon_size, icon_size)), k), ic, color);
    resp
}

/// Primary is brand blue, secondary is raised grey. Optional icon before the label.
pub fn button(ui: &mut Ui, label: &str, primary: bool, size: egui::Vec2, ic: Option<Icon>) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let k = crate::motion::press(ui.ctx(), resp.id, resp.is_pointer_button_down_on());
    let r = theme::scaled(rect, k);
    let p = ui.painter();
    let down = resp.is_pointer_button_down_on();
    let fill = match (primary, down) {
        (true, true) => Color32::from_rgb(0x3A, 0x66, 0xFF),
        (true, false) => BRAND,
        (false, true) => RAISED2,
        (false, false) => RAISED,
    };
    p.rect_filled(r, R, fill);
    let font = theme::medium(if size.y >= 52.0 { 17.0 } else { 15.0 });
    let galley = p.layout_no_wrap(label.to_owned(), font, TEXT);
    let icon_w = if ic.is_some() { 26.0 } else { 0.0 };
    let x0 = r.center().x - (galley.size().x + icon_w) / 2.0;
    if let Some(ic) = ic {
        icon(p, Rect::from_center_size(pos2(x0 + 10.0, r.center().y), vec2(20.0, 20.0)), ic, if primary { TEXT } else { TEXT2 });
    }
    p.galley(pos2(x0 + icon_w, r.center().y - galley.size().y / 2.0), galley, TEXT);
    resp
}

/// Segmented control: one of `items`, the picked one raised. Returns true when it changed.
/// `enabled` greys out choices that can't be used yet.
pub fn seg(ui: &mut Ui, items: &[&str], sel: &mut usize, width: f32, enabled: &dyn Fn(usize) -> bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(width, TOUCH), Sense::hover());
    ui.painter().rect_filled(rect, R, RAISED);
    let inner = rect.shrink(3.0);
    let cw = (inner.width() - 3.0 * (items.len() as f32 - 1.0)) / items.len() as f32;
    let mut changed = false;
    for (k, label) in items.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(inner.min.x + k as f32 * (cw + 3.0), inner.min.y), vec2(cw, inner.height()));
        let resp = ui.interact(cell, ui.scope_id().with(("seg", rect.min.x as i32, rect.min.y as i32, k)), Sense::click());
        let on = *sel == k;
        let ok = enabled(k);
        if on {
            ui.painter().rect_filled(cell, R - 2, OFF);
        }
        let c = if !ok { MUTED.gamma_multiply(0.5) } else if on { TEXT } else { TEXT2 };
        ui.painter().text(cell.center(), Align2::CENTER_CENTER, *label, theme::body(14.0), c);
        if resp.clicked() && ok && !on {
            *sel = k;
            changed = true;
        }
    }
    changed
}

/// On/off switch. Returns true when flipped.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(48.0, TOUCH), Sense::click());
    // iOS switch: the knob springs across (a touch past), and widens while the finger is on it
    let k = crate::motion::spring(ui.ctx(), resp.id.with("on"), if *on { 1.0 } else { 0.0 }, crate::motion::SNAPPY);
    let held = crate::motion::spring(ui.ctx(), resp.id.with("held"), if resp.is_pointer_button_down_on() { 1.0 } else { 0.0 }, crate::motion::SNAPPY);
    let track = Rect::from_center_size(rect.center(), vec2(42.0, 26.0));
    let fill = lerp_color(OFF, BRAND, k.clamp(0.0, 1.0));
    ui.painter().rect_filled(track, 13.0, fill);
    let kw = 20.0 + held * 6.0;
    let travel = track.width() - 6.0 - kw;
    let x0 = track.min.x + 3.0 + k * travel;
    let knob = Rect::from_min_size(pos2(x0, track.min.y + 3.0), vec2(kw, 20.0));
    shadow(ui.painter(), knob, 10.0, 2.0, 0.7);
    ui.painter().rect_filled(knob, 10.0, TEXT);
    if resp.clicked() {
        *on = !*on;
        return true;
    }
    false
}

pub fn lerp_color(a: Color32, b: Color32, k: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k.clamp(0.0, 1.0)) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// A small caption above a group of controls.
pub fn caption(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(theme::body(13.0)).color(MUTED));
}

/// A rounded card of rows (settings, export): `rows` adds them with [`row`].
pub fn group(ui: &mut Ui, title: &str, rows: impl FnOnce(&mut Ui)) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        caption(ui, title);
    });
    egui::Frame::new().fill(PANEL).corner_radius(12).inner_margin(egui::Margin::symmetric(14, 2)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        rows(ui);
    });
    ui.add_space(10.0);
}

/// One row in a group: label (and a muted line under it) on the left, `right` on the right.
pub fn row(ui: &mut Ui, label: &str, sub: Option<&str>, first: bool, right: impl FnOnce(&mut Ui)) {
    let h = if sub.is_some() { 56.0 } else { 48.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    if !first {
        ui.painter().hline(rect.x_range(), rect.min.y, Stroke::new(1.0, LINE));
    }
    let p = ui.painter();
    match sub {
        Some(s) => {
            p.text(pos2(rect.min.x, rect.center().y - 9.0), Align2::LEFT_CENTER, label, theme::body(15.0), TEXT);
            p.text(pos2(rect.min.x, rect.center().y + 11.0), Align2::LEFT_CENTER, s, theme::body(12.0), MUTED);
        }
        None => {
            p.text(pos2(rect.min.x, rect.center().y), Align2::LEFT_CENTER, label, theme::body(15.0), TEXT);
        }
    }
    let mut rui = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)));
    right(&mut rui);
}

/// A search box with the magnifier in front.
pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str, height: f32) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().rect_filled(rect, R, RAISED);
    icon(ui.painter(), Rect::from_center_size(pos2(rect.min.x + 22.0, rect.center().y), vec2(18.0, 18.0)), Icon::Search, MUTED);
    let field = Rect::from_min_max(pos2(rect.min.x + 40.0, rect.min.y), pos2(rect.max.x - 8.0, rect.max.y));
    field_text(ui, field, text, hint, theme::body(15.0))
}

/// Text typed pixel-centered inside `rect` (the caller draws the box), with zero extra focus box.
pub fn field_text(ui: &mut Ui, rect: Rect, text: &mut String, hint: &str, font: egui::FontId) -> Response {
    let line_h = ui.fonts_mut(|f| f.row_height(&font)).clamp(14.0, rect.height().max(14.0));
    let line = Rect::from_min_max(pos2(rect.min.x, rect.center().y - line_h * 0.5), pos2(rect.max.x, rect.center().y + line_h * 0.5));
    let salt = (rect.min.x.to_bits(), rect.min.y.to_bits(), hint);
    let mut fu = ui.new_child(egui::UiBuilder::new().id_salt(salt).max_rect(line));
    fu.set_clip_rect(rect.intersect(ui.clip_rect()));
    fu.spacing_mut().interact_size.y = line_h;
    let vis = fu.visuals_mut();
    vis.extreme_bg_color = Color32::TRANSPARENT;
    vis.widgets.inactive.bg_fill = Color32::TRANSPARENT;
    vis.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    vis.widgets.inactive.bg_stroke = Stroke::NONE;
    vis.widgets.hovered.bg_fill = Color32::TRANSPARENT;
    vis.widgets.hovered.weak_bg_fill = Color32::TRANSPARENT;
    vis.widgets.hovered.bg_stroke = Stroke::NONE;
    vis.widgets.active.bg_fill = Color32::TRANSPARENT;
    vis.widgets.active.weak_bg_fill = Color32::TRANSPARENT;
    vis.widgets.active.bg_stroke = Stroke::NONE;
    vis.selection.stroke = Stroke::NONE;
    fu.put(
        line,
        egui::TextEdit::singleline(text)
            .hint_text(egui::RichText::new(hint).color(MUTED))
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .font(font)
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(line.width()),
    )
}

/// A choice chip in a row of filters: blue when picked.
pub fn chip(ui: &mut Ui, label: &str, on: bool) -> Response {
    let font = theme::body(14.0);
    let w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), TEXT).size().x + 28.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    ui.painter().rect_filled(rect, R, if on { SELECTED } else { RAISED });
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, font, if on { BRAND_TEXT } else { TEXT2 });
    resp
}

/// A card that rises into place when its screen appears (staggered by `index`).
/// 45 ms apart, 400 ms each, ease-out expo, at most ~0.8 s for the whole group (motion-skills);
/// worked out from the screen's age, so coming back to a screen never replays it half-way.
pub fn card_motion(ui: &Ui, _id: egui::Id, index: usize, age: f64) -> (f32, f32) {
    if theme::motion(ui.ctx()) == 0.0 {
        return (0.0, 1.0);
    }
    let delay = (index.min(8) as f64) * 0.045;
    let k = theme::expo_out((((age - delay) / 0.4).clamp(0.0, 1.0)) as f32);
    if k < 1.0 {
        ui.ctx().request_repaint();
    }
    ((1.0 - k) * 16.0, k)
}

/// The Khaos logo (the K with the eye patch, the same picture as the desktop app and the
/// launcher icon) as a rounded tile.
pub fn logo_tile(p: &egui::Painter, r: Rect) {
    const ICO: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/khaos-k.ico"));
    let ctx = p.ctx();
    let id = egui::Id::unique("khaos_logo_tex");
    let tex = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)).or_else(|| {
        // the .ico's biggest picture (256 px)
        let img = image::load_from_memory_with_format(ICO, image::ImageFormat::Ico).ok()?.to_rgba8();
        let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
        let t = ctx.load_texture("khaos_logo", ci, egui::TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, t.clone()));
        Some(t)
    });
    match tex {
        Some(t) => {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.add(egui::epaint::RectShape::filled(r, (r.width() * 0.2) as u8, Color32::WHITE).with_texture(t.id(), uv));
        }
        None => {
            p.rect_filled(r, (r.width() * 0.2) as u8, BRAND);
        }
    }
}

/// One line of text cut to `max_w` with "…" (names longer than their row).
pub fn text_fit(p: &egui::Painter, at: Pos2, text: &str, font: egui::FontId, color: Color32, max_w: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(8.0));
    let galley = p.layout_job(job);
    p.galley(pos2(at.x, at.y - galley.size().y / 2.0), galley, color);
}

/// A project's cover picture for Home / Projects: uses a real cover texture when available
/// (rendered project frame or sampled gallery image), otherwise a vibrant procedural cover.
pub fn thumb(p: &egui::Painter, r: Rect, project: &km_core::project::Project, badge: bool) {
    thumb_cover(p, r, project, None, badge);
}

pub fn thumb_cover(p: &egui::Painter, r: Rect, project: &km_core::project::Project, cover: Option<&egui::TextureHandle>, badge: bool) {
    let comp = project.comp();
    p.rect_filled(r, R, DEEP);
    if let Some(tex) = cover {
        let sz = tex.resolution_vec2();
        let (tw, th) = (sz.x.max(1.0), sz.y.max(1.0));
        let (rw, rh) = (r.width().max(1.0), r.height().max(1.0));
        let ta = tw / th;
        let ra = rw / rh;
        // aspect-fill (cover crop) so the image fills the entire card cleanly without distortion
        let uv = if ta > ra {
            let keep = ra / ta;
            let off = (1.0 - keep) * 0.5;
            Rect::from_min_max(pos2(off, 0.0), pos2(1.0 - off, 1.0))
        } else {
            let keep = ta / ra;
            let off = (1.0 - keep) * 0.5;
            Rect::from_min_max(pos2(0.0, off), pos2(1.0, 1.0 - off))
        };
        p.add(egui::epaint::RectShape::filled(r, R, Color32::WHITE).with_texture(tex.id(), uv));
        p.rect_stroke(r, R, Stroke::new(1.0, Color32::from_white_alpha(22)), StrokeKind::Inside);
    } else {
        // vibrant deterministic cover art seeded by project id when no photo/frame is ready yet
        const PALETTES: [(Color32, Color32, Color32); 6] = [
            (Color32::from_rgb(0x18, 0x22, 0x52), Color32::from_rgb(0x1C, 0x4F, 0xFD), Color32::from_rgb(0x74, 0x9B, 0xFF)),
            (Color32::from_rgb(0x2B, 0x16, 0x3E), Color32::from_rgb(0x9E, 0x4B, 0xF5), Color32::from_rgb(0xF5, 0x7A, 0xB8)),
            (Color32::from_rgb(0x12, 0x33, 0x2A), Color32::from_rgb(0x28, 0xA8, 0x70), Color32::from_rgb(0x8E, 0xEB, 0xB6)),
            (Color32::from_rgb(0x3B, 0x1D, 0x14), Color32::from_rgb(0xE8, 0x6A, 0x33), Color32::from_rgb(0xFF, 0xC8, 0x6B)),
            (Color32::from_rgb(0x16, 0x2B, 0x3B), Color32::from_rgb(0x1E, 0x9E, 0xC9), Color32::from_rgb(0x7C, 0xE6, 0xFF)),
            (Color32::from_rgb(0x36, 0x15, 0x24), Color32::from_rgb(0xE5, 0x48, 0x6B), Color32::from_rgb(0xFF, 0xA4, 0x94)),
        ];
        let seed = project.id.as_bytes();
        let (c0, c1, c2) = PALETTES[(seed[0] as usize) % PALETTES.len()];
        let cp = p.with_clip_rect(r);
        cp.rect_filled(r, R, c0);
        // smooth diagonal gradient mesh
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(r.left_top(), c0);
        mesh.colored_vertex(r.right_top(), c1.gamma_multiply(0.85));
        mesh.colored_vertex(r.right_bottom(), c1);
        mesh.colored_vertex(r.left_bottom(), c0.gamma_multiply(0.8));
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        cp.add(Shape::mesh(mesh));
        // soft glowing orbs seeded by project id
        let fx = (seed[1] as f32 / 255.0) * 0.6 + 0.2;
        let fy = (seed[2] as f32 / 255.0) * 0.5 + 0.2;
        cp.circle_filled(pos2(r.min.x + r.width() * fx, r.min.y + r.height() * fy), r.height() * 0.45, c2.gamma_multiply(0.28));
        cp.circle_filled(pos2(r.max.x - r.width() * (fx * 0.5), r.max.y - r.height() * 0.22), r.height() * 0.34, c1.gamma_multiply(0.35));
        // mini comp frame preview in the center
        let k = comp.width as f32 / comp.height as f32;
        let fit = r.shrink(r.height() * 0.16);
        let f = if k >= fit.width() / fit.height() { vec2(fit.width(), fit.width() / k) } else { vec2(fit.height() * k, fit.height()) };
        let [cr, cg, cb] = comp.background;
        let frame = Rect::from_center_size(fit.center(), f);
        shadow(&cp, frame, 4.0, 6.0, 0.7);
        cp.rect_filled(frame, 4.0, Color32::from_rgb(cr, cg, cb));
        for (i, l) in comp.layers.iter().take(4).enumerate() {
            let y = frame.min.y + frame.height() * (0.25 + 0.16 * i as f32);
            let c = crate::editor::label_color(l);
            cp.rect_filled(Rect::from_min_size(pos2(frame.min.x + frame.width() * 0.15, y), vec2(frame.width() * (0.7 - 0.12 * i as f32), (frame.height() * 0.09).max(2.0))), 1.5, c);
        }
        p.rect_stroke(r, R, Stroke::new(1.0, Color32::from_white_alpha(28)), StrokeKind::Inside);
    }
    if badge {
        let len = crate::timecode(comp.duration, comp.fps);
        let g = p.layout_no_wrap(len, theme::mono(11.0), TEXT);
        let b = Rect::from_min_size(pos2(r.min.x + 6.0, r.max.y - 6.0 - 18.0), vec2(g.size().x + 10.0, 18.0));
        p.rect_filled(b, 4.0, Color32::from_rgba_unmultiplied(15, 15, 16, 210));
        p.galley(pos2(b.min.x + 5.0, b.center().y - g.size().y / 2.0), g, TEXT);
    }
}

/// A number you drag sideways to change (the desktop's hot text). Tap to type without spawning a mismatched second box.
pub fn drag_number(ui: &mut Ui, v: &mut f64, speed: f64, decimals: usize, unit: &str, range: Option<(f64, f64)>) -> Response {
    let mut dv = egui::DragValue::new(v).speed(speed).max_decimals(decimals).min_decimals(decimals.min(1)).suffix(unit);
    if let Some((lo, hi)) = range {
        dv = dv.range(lo..=hi);
    }
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 32.0;
        let vis = ui.visuals_mut();
        vis.override_text_color = Some(BRAND_TEXT);
        vis.extreme_bg_color = RAISED;
        vis.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        vis.widgets.inactive.bg_stroke = Stroke::NONE;
        vis.widgets.hovered.weak_bg_fill = RAISED;
        vis.widgets.active.weak_bg_fill = RAISED;
        vis.selection.stroke = Stroke::new(1.0, theme::BRAND_LINE);
        ui.style_mut().override_font_id = Some(theme::mono(13.0));
        ui.add_sized(vec2(84.0, 32.0), dv)
    })
    .inner
}

/// Real GPU-blurred soft drop shadow (ambient + directional) for floating cards, menus and pills.
pub fn shadow(p: &egui::Painter, r: Rect, rounding: f32, elevation: f32, alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.01 {
        return;
    }
    let cr = egui::CornerRadius::same(rounding.round().clamp(0.0, 255.0) as u8);
    let e = elevation.clamp(1.0, 24.0);
    let ambient = egui::Shadow {
        offset: [0, (e * 0.2).round() as i8],
        blur: (e * 1.1).round().clamp(4.0, 36.0) as u8,
        spread: 0,
        color: Color32::from_black_alpha((52.0 * a) as u8),
    };
    let key = egui::Shadow {
        offset: [0, (e * 0.65).round().clamp(2.0, 20.0) as i8],
        blur: (e * 2.5).round().clamp(8.0, 56.0) as u8,
        spread: 0,
        color: Color32::from_black_alpha((125.0 * a) as u8),
    };
    p.add(ambient.as_shape(r, cr));
    p.add(key.as_shape(r, cr));
}

/// The phone's Back was pressed: true once a press, for whoever asks first (holding it down does
/// not repeat).
pub fn back_key(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| {
        let mut hit = false;
        i.events.retain(|e| match e {
            egui::Event::Key { key: egui::Key::BrowserBack, pressed: true, repeat, .. } => {
                hit |= !repeat;
                false
            }
            _ => true,
        });
        hit
    })
}

const TELL: &str = "tell";
const TELL_SECS: f64 = 1.6;

/// Say what a step back (Back, Undo, Redo) just did, on a tab that slides in from the left edge.
pub fn tell(ctx: &egui::Context, ic: Icon, msg: impl Into<String>) {
    let at = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(TELL), (ic, msg.into(), at)));
    // its arrow pulls the way the step went
    crate::motion::kick(ctx, egui::Id::unique("tell_pull"), if ic == Icon::Redo { -9.0 } else { 9.0 }, 0.0);
}

/// Draws the last `tell`, over everything.
pub fn told(ctx: &egui::Context, area: Rect) {
    let id = egui::Id::unique(TELL);
    let Some((ic, msg, at)) = ctx.data(|d| d.get_temp::<(Icon, String, f64)>(id)) else { return };
    let left = at + TELL_SECS - ctx.input(|i| i.time);
    let k = crate::motion::spring(ctx, egui::Id::unique("tell_k"), if left > 0.0 { 1.0 } else { 0.0 }, crate::motion::SNAPPY);
    if left <= 0.0 && k < 0.02 {
        ctx.data_mut(|d| d.remove::<(Icon, String, f64)>(id));
        return;
    }
    let pull = crate::motion::spring(ctx, egui::Id::unique("tell_pull"), 0.0, crate::motion::POP);
    egui::Area::new(id).order(egui::Order::Tooltip).interactable(false).fixed_pos(area.min).show(ctx, |ui| {
        let p = ui.painter().clone().with_clip_rect(area);
        let w = (p.layout_no_wrap(msg.clone(), theme::medium(14.0), TEXT).size().x + 58.0).min(area.width() - 24.0);
        let r = Rect::from_min_size(pos2(area.min.x - (1.0 - k) * (w + 16.0), area.min.y + 64.0), vec2(w, 42.0));
        shadow(&p, r, 12.0, 10.0, k.clamp(0.0, 1.0));
        p.rect_filled(r, egui::CornerRadius { nw: 0, sw: 0, ne: 12, se: 12 }, theme::BRAND);
        icon(&p, Rect::from_center_size(pos2(r.min.x + 24.0 + pull, r.center().y), vec2(20.0, 20.0)), ic, Color32::WHITE);
        text_fit(&p, pos2(r.min.x + 42.0, r.center().y), &msg, theme::medium(14.0), Color32::WHITE, w - 54.0);
    });
    if left > 0.0 {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left + 0.01));
    }
}

/// A dropdown that fits the rows around it (36 pt, like the chips): tap it and its list pops
/// out of it with a spring (below, or above when there is no room); a tap outside or on the
/// button again closes it without reaching what is underneath. Returns the picked index.
pub fn dropdown(ui: &mut Ui, id: egui::Id, current: &str, width: f32, options: &[String], selected: Option<usize>) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let h = ui.available_height().clamp(26.0, 36.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    let open_id = id.with("open");
    let mut open = ctx.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    let just_opened = if resp.clicked() {
        open = !open;
        open
    } else {
        false
    };
    if open && back_key(&ctx) {
        open = false;
        tell(&ctx, Icon::Back, "Closed the list");
    }
    let k = crate::motion::press(&ctx, resp.id, resp.is_pointer_button_down_on());
    let r = theme::scaled(rect, k);
    let p = ui.painter();
    let rad = if h < 32.0 { 6u8 } else { R };
    let font_sz = if h < 32.0 { 12.5 } else { 14.0 };
    p.rect(r, rad, if open { RAISED2 } else { RAISED }, Stroke::new(1.0, if open { theme::BRAND_LINE } else { LINE }), StrokeKind::Inside);
    text_fit(p, pos2(r.min.x + 10.0, r.center().y), current, theme::body(font_sz), TEXT, r.width() - 32.0);
    let turn = crate::motion::spring(&ctx, id.with("chev"), if open { 1.0 } else { 0.0 }, crate::motion::SNAPPY);
    let c = pos2(r.max.x - 15.0, r.center().y);
    let d = 4.0 * (1.0 - 2.0 * turn.clamp(0.0, 1.0));
    p.add(Shape::line(vec![c + vec2(-4.5, -d * 0.6), c + vec2(0.0, d * 0.6), c + vec2(4.5, -d * 0.6)], Stroke::new(1.6, TEXT2)));
    let t = crate::motion::spring(&ctx, id.with("pop"), if open { 1.0 } else { 0.0 }, crate::motion::POP);
    let mut picked = None;
    if t > 0.01 {
        let screen = ctx.content_rect();
        let font = theme::body(15.0);
        let widest = options.iter().map(|o| p.layout_no_wrap(o.clone(), font.clone(), TEXT).size().x).fold(0.0f32, f32::max);
        let w = width.max(widest + 52.0).min(screen.width() - 20.0);
        let rows = options.len().clamp(1, 7);
        let h = rows as f32 * 44.0 + 8.0;
        let below = rect.max.y + 6.0 + h < screen.max.y - 12.0;
        let x = (rect.max.x - w).clamp(screen.min.x + 10.0, screen.max.x - 10.0 - w);
        let pr = Rect::from_min_size(pos2(x, if below { rect.max.y + 6.0 } else { rect.min.y - 6.0 - h }), vec2(w, h));
        // the list grows out of the button's edge
        let anchor = if below { pos2(rect.center().x.clamp(pr.min.x, pr.max.x), pr.min.y) } else { pos2(rect.center().x.clamp(pr.min.x, pr.max.x), pr.max.y) };
        let s = 0.85 + 0.15 * t;
        let sr = Rect::from_min_max(anchor + (pr.min - anchor) * s, anchor + (pr.max - anchor) * s);
        // tap catcher over everything else (including the button itself, so tapping it again closes)
        egui::Area::new(id.with("catch")).order(egui::Order::Foreground).fixed_pos(screen.min).show(&ctx, |ui| {
            let (cr, cresp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(cr, 0.0, Color32::from_black_alpha((32.0 * t.clamp(0.0, 1.0)) as u8));
            if !just_opened && cresp.clicked() {
                open = false;
            }
        });
        egui::Area::new(id.with("list")).order(egui::Order::Tooltip).fixed_pos(sr.min).show(&ctx, |ui| {
            ui.multiply_opacity(t.clamp(0.0, 1.0));
            let p = ui.painter();
            shadow(p, sr, 12.0, 12.0, t);
            p.rect(sr, 12.0, RAISED2, Stroke::new(1.0, LINE), StrokeKind::Inside);
            let mut lu = ui.new_child(egui::UiBuilder::new().max_rect(sr.shrink(4.0)));
            lu.set_clip_rect(sr.shrink(2.0));
            egui::ScrollArea::vertical().id_salt(id.with("scroll")).max_height(sr.height() - 8.0).show(&mut lu, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, o) in options.iter().enumerate() {
                    let (row, rresp) = ui.allocate_exact_size(vec2(sr.width() - 8.0, 44.0 * s), Sense::click());
                    let on = selected == Some(i);
                    if rresp.is_pointer_button_down_on() || on {
                        ui.painter().rect_filled(row, 8.0, if on { SELECTED } else { RAISED });
                    }
                    ui.painter().text(pos2(row.min.x + 12.0, row.center().y), Align2::LEFT_CENTER, o, font.clone(), if on { BRAND_TEXT } else { TEXT });
                    if on {
                        let c = pos2(row.max.x - 18.0, row.center().y);
                        ui.painter().add(Shape::line(vec![c + vec2(-5.0, 0.0), c + vec2(-1.5, 3.5), c + vec2(5.0, -4.0)], Stroke::new(1.8, BRAND_TEXT)));
                    }
                    if rresp.clicked() {
                        picked = Some(i);
                        open = false;
                    }
                }
            });
        });
    }
    ctx.data_mut(|d| d.insert_temp(open_id, open));
    picked
}

/// The small turning arrow drawn in the rotate knob.
/// An open circle going clockwise (from the right, round, to the top), its head at the top
/// pointing the way it turns.
pub fn icon_turn(p: &egui::Painter, c: Pos2, color: Color32) {
    let (a0, a1, r) = (0.35f32, std::f32::consts::PI * 1.5, 4.2);
    let pts: Vec<Pos2> = (0..=12).map(|i| {
        let a = a0 + (a1 - a0) * i as f32 / 12.0;
        c + vec2(a.cos(), a.sin()) * r
    }).collect();
    let tip = c + vec2(a1.cos(), a1.sin()) * r;
    // along the turn at the tip (y is down, so a growing angle turns clockwise), and across it
    let d = vec2(-a1.sin(), a1.cos());
    let n = vec2(-d.y, d.x);
    p.add(Shape::line(pts, Stroke::new(1.3, color)));
    p.add(Shape::line(vec![tip - d * 2.6 + n * 2.2, tip + d * 0.6, tip - d * 2.6 - n * 2.2], Stroke::new(1.3, color)));
}

/// A newer version is out: what it brings and a way to get it. True when tapped.
pub fn update_card(ui: &mut Ui, w: f32, u: &crate::update::Update) -> bool {
    let (slot, resp) = ui.allocate_exact_size(vec2(w, 60.0), Sense::click());
    let press = crate::motion::press(ui.ctx(), resp.id, resp.is_pointer_button_down_on());
    let r = theme::scaled(slot, press);
    let p = ui.painter();
    p.rect(r, 12.0, RAISED, Stroke::new(1.0, BRAND), StrokeKind::Inside);
    let get = Rect::from_min_max(pos2(r.max.x - 72.0, r.min.y + 11.0), pos2(r.max.x - 12.0, r.max.y - 11.0));
    let text_w = get.min.x - r.min.x - 28.0;
    text_fit(p, pos2(r.min.x + 16.0, r.center().y - if u.news.is_empty() { 0.0 } else { 10.0 }), &format!("Version {} is out", u.version), theme::medium(15.0), TEXT, text_w);
    text_fit(p, pos2(r.min.x + 16.0, r.center().y + 11.0), &u.news, theme::body(12.0), TEXT2, text_w);
    p.rect_filled(get, 8.0, BRAND);
    p.text(get.center(), Align2::CENTER_CENTER, "Get", theme::medium(14.0), Color32::WHITE);
    resp.clicked()
}

/// Donate: a blue card with a heart that beats now and then and a sheen that crosses it (like the
/// desktop Home), so it reads as something to do, not one more row. True when tapped.
pub fn donate_card(ui: &mut Ui, w: f32) -> bool {
    let (slot, resp) = ui.allocate_exact_size(vec2(w, 64.0), Sense::click());
    let ctx = ui.ctx().clone();
    let press = crate::motion::press(&ctx, resp.id, resp.is_pointer_button_down_on());
    let rect = theme::scaled(slot, press);
    let t = ctx.input(|i| i.time) as f32;
    let moving = theme::motion(&ctx) > 0.0;
    let p = ui.painter().with_clip_rect(rect);
    // brand blue fading to a deeper blue, rounded like the other cards
    p.rect_filled(rect, 14, Color32::from_rgb(0x12, 0x33, 0xB8));
    p.rect_filled(Rect::from_min_max(rect.min, pos2(rect.max.x, rect.center().y + 6.0)), egui::CornerRadius { nw: 14, ne: 14, sw: 0, se: 0 }, BRAND);
    let mut mesh = egui::Mesh::default();
    let (y0, y1) = (rect.center().y - 10.0, rect.center().y + 6.0);
    for (q, c) in [(pos2(rect.min.x, y0), BRAND), (pos2(rect.max.x, y0), BRAND), (pos2(rect.max.x, y1), Color32::from_rgb(0x12, 0x33, 0xB8)), (pos2(rect.min.x, y1), Color32::from_rgb(0x12, 0x33, 0xB8))] {
        mesh.colored_vertex(q, c);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(Shape::mesh(mesh));
    if moving {
        let phase = (t / 3.2).fract();
        if phase < 0.35 {
            let x = rect.min.x - 60.0 + (rect.width() + 120.0) * theme::expo_out(phase / 0.35);
            p.add(Shape::convex_polygon(vec![pos2(x, rect.min.y), pos2(x + 30.0, rect.min.y), pos2(x + 8.0, rect.max.y), pos2(x - 22.0, rect.max.y)], Color32::from_white_alpha(40), Stroke::NONE));
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(if phase < 0.4 { 16 } else { 200 }));
    }
    p.rect_stroke(rect, 14, Stroke::new(1.0, Color32::from_white_alpha(40)), StrokeKind::Inside);
    // heart in a soft circle: beats twice, then rests
    let hc = pos2(rect.min.x + 32.0, rect.center().y);
    p.circle_filled(hc, 18.0, Color32::from_white_alpha(36));
    let beat = if moving {
        let b = (t / 2.4).fract();
        1.0 + 0.2 * (b * 2.0 * std::f32::consts::TAU).sin().max(0.0) * (b < 0.5) as u8 as f32
    } else {
        1.0
    };
    let s = 7.0 * beat;
    for dx in [-0.5, 0.5] {
        p.circle_filled(hc + vec2(dx * s, -0.35 * s), s * 0.55, Color32::WHITE);
    }
    p.add(Shape::convex_polygon(vec![hc + vec2(-s * 1.02, -0.15 * s), hc + vec2(s * 1.02, -0.15 * s), hc + vec2(0.0, s * 1.05)], Color32::WHITE, Stroke::NONE));
    p.text(pos2(rect.min.x + 62.0, rect.center().y - 9.0), Align2::LEFT_CENTER, "Donate to Khaos Motion", theme::medium(16.0), Color32::WHITE);
    p.text(pos2(rect.min.x + 62.0, rect.center().y + 11.0), Align2::LEFT_CENTER, "Free and open source, kept alive by you", theme::body(12.0), Color32::from_white_alpha(210));
    icon(&p, Rect::from_center_size(pos2(rect.max.x - 22.0, rect.center().y), vec2(18.0, 18.0)), Icon::ChevronRight, Color32::WHITE);
    resp.clicked()
}
