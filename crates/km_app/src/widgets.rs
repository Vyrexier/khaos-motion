//! Small editor widgets modelled on After Effects (Vault: 61 - After Effects Reference).
use crate::theme::{self, BRAND, DEEP, LINE, MUTED, R_CONTROL, TEXT, TEXT2};
use egui::{Align2, Color32, CursorIcon, Pos2, Rect, RichText, Sense, Shape, Stroke, Vec2, pos2, vec2};

pub const ROW: f32 = 20.0;
const HOT: Color32 = Color32::from_rgb(0x6E, 0x8D, 0xFF);

#[derive(Clone, Default)]
struct HotEdit {
    text: String,
    /// first frame of editing: select all so typing replaces the value, like AE
    fresh: bool,
}

/// AE "hot text": a blue number without a box. Drag sideways to scrub (Shift ×10, Ctrl ÷10),
/// click to type (simple math like `1080/2` works), Esc cancels. Returns true when the value changed.
pub fn hot_value(ui: &mut egui::Ui, salt: impl std::hash::Hash + std::fmt::Debug, value: &mut f64, speed: f64, decimals: usize, suffix: &str) -> bool {
    let id = egui::Id::unique((ui.scope_id(), salt)); // scoped per panel: Properties and Timeline show the same value
    let editing: Option<HotEdit> = ui.data(|d| d.get_temp(id));
    if let Some(mut edit) = editing {
        let out = egui::TextEdit::singleline(&mut edit.text)
            .font(theme::mono(12.0))
            .desired_width(56.0)
            .margin(vec2(2.0, 0.0))
            .background_color(DEEP)
            .show(ui);
        let resp = out.response;
        resp.request_focus();
        if edit.fresh {
            edit.fresh = false;
            let mut state = out.state;
            let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(edit.text.chars().count()));
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), resp.id);
        }
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let mut changed = false;
        if enter || (resp.lost_focus() && !esc) {
            if let Some(v) = eval(&edit.text) {
                *value = v;
                changed = true;
            }
            ui.data_mut(|d| d.remove::<HotEdit>(id));
        } else if esc {
            ui.data_mut(|d| d.remove::<HotEdit>(id));
        } else {
            ui.data_mut(|d| d.insert_temp(id, edit));
        }
        return changed;
    }

    let text = format!("{:.*}{}", decimals, value, suffix);
    let galley = ui.painter().layout_no_wrap(text, theme::mono(12.0), HOT);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x, ROW), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
    let y = rect.center().y - galley.size().y / 2.0;
    let hovered = resp.hovered() || resp.dragged();
    ui.painter().galley(pos2(rect.min.x, y), galley, HOT);
    if hovered {
        let uy = rect.center().y + 7.0;
        ui.painter().extend(Shape::dashed_line(&[pos2(rect.min.x, uy), pos2(rect.max.x, uy)], Stroke::new(1.0, HOT), 2.0, 2.0));
    }
    if resp.clicked_by(egui::PointerButton::Primary) { // not keyboard Enter, which would reopen the field right after committing
        ui.data_mut(|d| d.insert_temp(id, HotEdit { text: format!("{:.*}", decimals, value), fresh: true }));
    }
    if resp.dragged() {
        let dx = resp.drag_delta().x as f64;
        let m = ui.input(|i| i.modifiers);
        let mul = if m.shift { 10.0 } else if m.ctrl { 0.1 } else { 1.0 };
        if dx != 0.0 {
            *value += dx * speed * mul;
            return true;
        }
    }
    false
}

/// `+ - * /` with left-to-right precedence for `*` and `/`; enough for typed field math.
/// Text typed with the Thai keyboard layout still on: Thai digits, and the keys of the number row
/// (Kedmanee: ๅ / - ภ ถ ุ ึ ค ต จ for 1 2 3 4 5 6 7 8 9 0, ใ for the dot) read as the digits on them.
fn thai_keys(s: &str) -> String {
    // "2" and "3" on the Thai layout type `/` and `-`, which alone look like math: with no digit at all, read them as keys too
    if !s.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c) || c.is_ascii_digit()) && s.contains(['/', '-']) {
        return s.replace('/', "2").replace('-', "3");
    }
    if !s.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c)) {
        return s.to_owned();
    }
    s.chars()
        .map(|c| match c {
            '๐'..='๙' => char::from(b'0' + (c as u32 - '๐' as u32) as u8),
            'ๅ' => '1',
            '/' => '2',
            '-' => '3',
            'ภ' => '4',
            'ถ' => '5',
            'ุ' => '6',
            'ึ' => '7',
            'ค' => '8',
            'ต' => '9',
            'จ' => '0',
            'ข' => '-',
            'ใ' => '.',
            c => c,
        })
        .collect()
}

fn eval(s: &str) -> Option<f64> {
    let s = thai_keys(s.trim()).replace(',', ".");
    // a unit typed after the number ("50%", "20 px", "90°") is what the field shows anyway
    let s = s.trim_end_matches(|c: char| c.is_alphabetic() || c == '%' || c == '°' || c == ' ');
    if s.is_empty() {
        return None;
    }
    let mut total = 0.0;
    let mut sign = 1.0;
    for term in split_keep(&s, &['+', '-']) {
        match term.as_str() {
            "+" => sign = 1.0,
            "-" => sign = -sign,
            t if !t.trim().is_empty() => {
                let mut acc: Option<f64> = None;
                let mut op = '*';
                for part in split_keep(t, &['*', '/']) {
                    match part.as_str() {
                        "*" | "/" => op = part.chars().next()?,
                        p => {
                            let v: f64 = p.trim().parse().ok()?;
                            acc = Some(match (acc, op) {
                                (None, _) => v,
                                (Some(a), '*') => a * v,
                                (Some(a), _) => a / v,
                            });
                        }
                    }
                }
                total += sign * acc?;
                sign = 1.0;
            }
            _ => {}
        }
    }
    total.is_finite().then_some(total)
}

fn split_keep(s: &str, ops: &[char]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if ops.contains(&c) {
            if !cur.trim().is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            out.push(c.to_string());
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

/// AE stopwatch icon: blue when the property is animated.
pub fn stopwatch(ui: &mut egui::Ui, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(16.0, ROW), Sense::click());
    let c = rect.center() + vec2(0.0, 1.0);
    let col = if active { HOT } else if resp.hovered() { TEXT } else { MUTED };
    let p = ui.painter();
    p.circle_stroke(c, 5.0, Stroke::new(1.2, col));
    p.line_segment([c + vec2(0.0, -5.0), c + vec2(0.0, -7.5)], Stroke::new(1.5, col));
    p.line_segment([c, c + vec2(2.5, -2.5)], Stroke::new(1.2, col));
    resp.on_hover_text(if active { "Stop animating (removes all keyframes)" } else { "Animate this property" })
}

pub enum KeyNav {
    None,
    Prev,
    Toggle,
    Next,
}

/// `◀ ◆ ▶` keyframe navigator; the middle diamond is filled when a key sits at the current time.
pub fn key_nav(ui: &mut egui::Ui, animated: bool, on_key: bool, has_prev: bool, has_next: bool) -> KeyNav {
    let (rect, _) = ui.allocate_exact_size(vec2(36.0, ROW), Sense::hover());
    let mut out = KeyNav::None;
    let cells = [(rect.min.x + 6.0, 0), (rect.center().x, 1), (rect.max.x - 6.0, 2)];
    for (x, i) in cells {
        let c = pos2(x, rect.center().y);
        let hit = Rect::from_center_size(c, vec2(12.0, ROW));
        let resp = ui.interact(hit, egui::Id::unique(("keynav", rect.min.x as i32, rect.min.y as i32, i)), Sense::click());
        let enabled = match i {
            0 => has_prev,
            2 => has_next,
            _ => animated,
        };
        let col = if !enabled { Color32::from_white_alpha(30) } else if resp.hovered() { TEXT } else { TEXT2 };
        let p = ui.painter();
        match i {
            0 => {
                p.add(Shape::convex_polygon(vec![c + vec2(2.5, -3.5), c + vec2(2.5, 3.5), c + vec2(-2.5, 0.0)], col, Stroke::NONE));
            }
            2 => {
                p.add(Shape::convex_polygon(vec![c + vec2(-2.5, -3.5), c + vec2(-2.5, 3.5), c + vec2(2.5, 0.0)], col, Stroke::NONE));
            }
            _ => {
                if animated {
                    let fill = if on_key { HOT } else { Color32::TRANSPARENT };
                    diamond(p, c, 4.0, fill, Stroke::new(1.0, if on_key { HOT } else { col }));
                }
            }
        }
        if enabled && resp.clicked() {
            out = match i {
                0 => KeyNav::Prev,
                2 => KeyNav::Next,
                _ => KeyNav::Toggle,
            };
        }
    }
    out
}

pub fn diamond(p: &egui::Painter, c: Pos2, r: f32, fill: Color32, stroke: Stroke) {
    p.add(Shape::convex_polygon(vec![c + vec2(0.0, -r), c + vec2(r, 0.0), c + vec2(0.0, r), c + vec2(-r, 0.0)], fill, stroke));
}

/// Twirl arrow (▸ / ▾).
pub fn twirl(ui: &mut egui::Ui, open: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(14.0, ROW), Sense::click());
    let c = rect.center();
    let col = if resp.hovered() { TEXT } else { TEXT2 };
    // the arrow swings open on the expo glide instead of snapping
    let angle = glide(ui.ctx(), resp.id.with("turn"), if open { std::f32::consts::FRAC_PI_2 } else { 0.0 });
    let (s, co) = angle.sin_cos();
    let rot = |v: Vec2| c + vec2(v.x * co - v.y * s, v.x * s + v.y * co);
    let pts = vec![rot(vec2(-1.5, -3.5)), rot(vec2(-1.5, 3.5)), rot(vec2(2.5, 0.0))];
    ui.painter().add(Shape::convex_polygon(pts, col, Stroke::NONE));
    resp
}

/// Square icon button with a painted icon; `on` shows the pressed state.
pub fn icon_button(ui: &mut egui::Ui, on: bool, tip: &str, paint: impl FnOnce(&egui::Painter, Rect, Color32)) -> egui::Response {
    let (slot, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    let rect = squash(ui, slot, &resp, 0.8, 1.1);
    let p = ui.painter();
    if on {
        p.rect_filled(rect, R_CONTROL, Color32::from_rgb(0x1A, 0x21, 0x40));
    } else if resp.hovered() {
        p.rect_filled(rect, R_CONTROL, theme::RAISED);
    }
    let col = if on { HOT } else if resp.hovered() { TEXT } else { TEXT2 };
    paint(p, rect.shrink(6.0), col);
    resp.on_hover_text(tip)
}

/// Dialog buttons: equal width, primary filled with the brand blue, secondary as an outline.
pub fn dialog_button(ui: &mut egui::Ui, label: &str, primary: bool) -> egui::Response {
    let (slot, resp) = ui.allocate_exact_size(vec2(88.0, 26.0), Sense::click());
    let rect = squash(ui, slot, &resp, 0.92, 1.04);
    let p = ui.painter();
    let r = R_CONTROL as f32;
    if primary {
        let fill = if resp.hovered() { Color32::from_rgb(0x3A, 0x66, 0xFF) } else { BRAND };
        p.rect_filled(rect, r, fill);
        p.text(rect.center(), Align2::CENTER_CENTER, label, theme::medium(12.0), Color32::WHITE);
    } else {
        let stroke = if resp.hovered() { Color32::from_white_alpha(120) } else { Color32::from_white_alpha(60) };
        p.rect_stroke(rect, r, Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
        p.text(rect.center(), Align2::CENTER_CENTER, label, theme::medium(12.0), TEXT);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Thin panel header row like AE's "Layer Transform      Reset".
pub fn header(ui: &mut egui::Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, text, theme::medium(12.0), TEXT2);
    ui.painter().hline(rect.x_range(), rect.max.y - 0.5, Stroke::new(1.0, LINE));
}

/// Layer label colors (AE-style), muted to sit on the dark ramp.
pub const LABELS: [Color32; 6] = [
    Color32::from_rgb(0xA8, 0x4B, 0x4B),
    Color32::from_rgb(0xA8, 0x8E, 0x45),
    Color32::from_rgb(0x4A, 0x6E, 0xB8),
    Color32::from_rgb(0x4E, 0x91, 0x6B),
    Color32::from_rgb(0x84, 0x5E, 0xA8),
    Color32::from_rgb(0x4E, 0x8E, 0x9A),
];

/// Slim slider: a 2 px rail filled in blue up to a small round knob, then the value as hot text
/// (drag or click to type). Clicking the rail rounds to `step`.
pub fn slider(ui: &mut egui::Ui, value: &mut f64, range: std::ops::RangeInclusive<f64>, step: f64, decimals: usize, suffix: &str) -> bool {
    let (lo, hi) = (*range.start(), *range.end());
    let (rect, resp) = ui.allocate_exact_size(vec2(170.0, ROW), Sense::click_and_drag());
    let rail = Rect::from_center_size(rect.center(), vec2(rect.width() - 12.0, 2.0));
    let mut changed = false;
    if (resp.dragged() || resp.clicked())
        && let Some(p) = resp.interact_pointer_pos()
    {
        let f = ((p.x - rail.min.x) / rail.width()).clamp(0.0, 1.0) as f64;
        let v = (((lo + f * (hi - lo)) / step).round() * step).clamp(lo, hi);
        if (v - *value).abs() > 1e-9 {
            *value = v;
            changed = true;
        }
    }
    let x = rail.min.x + (((*value - lo) / (hi - lo)).clamp(0.0, 1.0) as f32) * rail.width();
    let p = ui.painter();
    p.rect_filled(rail, 1.0, LINE);
    p.rect_filled(rail.with_max_x(x), 1.0, theme::BRAND_LINE);
    let active = resp.hovered() || resp.dragged();
    p.circle_filled(pos2(x, rail.center().y), if active { 6.0 } else { 5.0 }, TEXT);
    let mut v = *value;
    if hot_value(ui, ("slider", resp.id), &mut v, (hi - lo) / 300.0, decimals, suffix) {
        *value = v.clamp(lo, hi);
        changed = true;
    }
    changed
}

pub fn hot_color() -> Color32 {
    HOT
}


#[cfg(test)]
mod tests {
    use super::eval;

    #[test]
    fn eval_reads_math_and_thai_layout() {
        assert_eq!(eval("12.5"), Some(12.5));
        assert_eq!(eval("10+5*2"), Some(20.0));
        assert_eq!(eval("/ถ"), Some(25.0)); // "25" typed with the Thai layout on
        assert_eq!(eval("๓๐"), Some(30.0));
        assert_eq!(eval("ๅใถ"), Some(1.5));
        assert_eq!(eval("50%"), Some(50.0));
        assert_eq!(eval("20 px"), Some(20.0));
        assert_eq!(eval("/"), Some(2.0)); // "2" on the Thai layout, no Thai letter in it
        assert_eq!(eval("-/"), Some(32.0));
        assert_eq!(eval("/ใ-"), Some(2.3));
        assert_eq!(eval("abc"), None);
    }

    #[test]
    fn typed_math() {
        assert_eq!(eval("1080/2"), Some(540.0));
        assert_eq!(eval("10 + 2*3"), Some(16.0));
        assert_eq!(eval("-5"), Some(-5.0));
        assert_eq!(eval("100 - 25"), Some(75.0));
        assert_eq!(eval("1,5"), Some(1.5));
        assert_eq!(eval("abc"), None);
        assert_eq!(eval("1/0"), None);
    }
}

// ---------------------------------------------------------------- color picker

/// sRGB → HSV (h, s, v all 0..1). Plain sRGB HSV like AE's picker, not egui's linear one.
pub fn rgb_to_hsv([r, g, b]: [u8; 3]) -> [f32; 3] {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    [h, if max == 0.0 { 0.0 } else { d / max }, max]
}

pub fn hsv_to_rgb([h, s, v]: [f32; 3]) -> [u8; 3] {
    let h6 = (h.rem_euclid(1.0)) * 6.0;
    let c = v * s;
    let x = c * (1.0 - (h6 % 2.0 - 1.0).abs());
    let (r, g, b) = match h6 as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r, g, b].map(|u| ((u + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

#[derive(Clone)]
struct PickerState {
    hsv: [f32; 3],
    hex: String,
}

/// Swatch that opens a compact picker: saturation/brightness square, hue strip, hex and R G B.
/// No emoji, no copy buttons; drag anywhere in the square or strip. Returns true on change.
pub fn color_button(ui: &mut egui::Ui, salt: impl std::hash::Hash + std::fmt::Debug, color: &mut [u8; 3]) -> bool {
    let id = egui::Id::unique((ui.scope_id(), salt));
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 16.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, 2.0, rgb(*color));
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, Color32::from_white_alpha(if resp.hovered() { 90 } else { 40 })), egui::StrokeKind::Inside);
    let mut state: Option<PickerState> = ui.data(|d| d.get_temp(id));
    if resp.clicked() {
        state = match state {
            Some(_) => None,
            None => Some(PickerState { hsv: rgb_to_hsv(*color), hex: hex_of(*color) }),
        };
    }
    let Some(mut st) = state else {
        ui.data_mut(|d| d.remove::<PickerState>(id));
        return false;
    };
    let mut changed = false;
    let area = egui::Area::new(id.with("popup"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.left_bottom() + vec2(0.0, 6.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(theme::PANEL)
                .stroke(Stroke::new(1.0, Color32::from_white_alpha(28)))
                .corner_radius(theme::R_CARD)
                .inner_margin(10)
                .shadow(egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(110) })
                .show(ui, |ui| {
                    let size = vec2(200.0, 140.0);
                    // saturation (x) / brightness (y) square, drawn as a fine mesh
                    let (sq, sq_resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
                    let mut mesh = egui::Mesh::default();
                    let n = 24;
                    for j in 0..=n {
                        for i in 0..=n {
                            let (s, v) = (i as f32 / n as f32, 1.0 - j as f32 / n as f32);
                            let pos = sq.min + vec2(sq.width() * i as f32 / n as f32, sq.height() * j as f32 / n as f32);
                            mesh.colored_vertex(pos, rgb(hsv_to_rgb([st.hsv[0], s, v])));
                        }
                    }
                    for j in 0..n {
                        for i in 0..n {
                            let a = j * (n + 1) + i;
                            mesh.add_triangle(a, a + 1, a + n + 1);
                            mesh.add_triangle(a + 1, a + n + 2, a + n + 1);
                        }
                    }
                    ui.painter().add(mesh);
                    if let Some(pos) = sq_resp.interact_pointer_pos().filter(|_| sq_resp.is_pointer_button_down_on()) {
                        st.hsv[1] = ((pos.x - sq.min.x) / sq.width()).clamp(0.0, 1.0);
                        st.hsv[2] = 1.0 - ((pos.y - sq.min.y) / sq.height()).clamp(0.0, 1.0);
                        changed = true;
                    }
                    let knob = sq.min + vec2(st.hsv[1] * sq.width(), (1.0 - st.hsv[2]) * sq.height());
                    ui.painter().circle_stroke(knob, 5.0, Stroke::new(2.0, Color32::WHITE));
                    ui.painter().circle_stroke(knob, 6.5, Stroke::new(1.0, Color32::from_black_alpha(120)));

                    ui.add_space(8.0);
                    let (strip, strip_resp) = ui.allocate_exact_size(vec2(size.x, 10.0), Sense::click_and_drag());
                    let mut hue = egui::Mesh::default();
                    let n = 36;
                    for i in 0..=n {
                        let t = i as f32 / n as f32;
                        let c = rgb(hsv_to_rgb([t, 1.0, 1.0]));
                        hue.colored_vertex(pos2(strip.min.x + strip.width() * t, strip.min.y), c);
                        hue.colored_vertex(pos2(strip.min.x + strip.width() * t, strip.max.y), c);
                    }
                    for i in 0..n {
                        let a = (i * 2) as u32;
                        hue.add_triangle(a, a + 1, a + 2);
                        hue.add_triangle(a + 1, a + 3, a + 2);
                    }
                    ui.painter().add(hue);
                    if let Some(pos) = strip_resp.interact_pointer_pos().filter(|_| strip_resp.is_pointer_button_down_on()) {
                        st.hsv[0] = ((pos.x - strip.min.x) / strip.width()).clamp(0.0, 0.9999);
                        changed = true;
                    }
                    let hx = strip.min.x + st.hsv[0] * strip.width();
                    ui.painter().rect_stroke(Rect::from_center_size(pos2(hx, strip.center().y), vec2(5.0, 14.0)), 1.0, Stroke::new(1.5, Color32::WHITE), egui::StrokeKind::Middle);

                    if changed {
                        *color = hsv_to_rgb(st.hsv);
                        st.hex = hex_of(*color);
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(RichText::new("Hex").font(theme::body(11.0)).color(MUTED));
                        let hex = ui.add(egui::TextEdit::singleline(&mut st.hex).font(theme::mono(12.0)).desired_width(68.0).char_limit(7));
                        if hex.changed()
                            && let Some(c) = parse_hex(&st.hex)
                        {
                            *color = c;
                            st.hsv = rgb_to_hsv(c);
                            changed = true;
                        }
                        ui.add_space(4.0);
                        let mut rgbv = color.map(|c| c as f64);
                        for (k, label) in ["R", "G", "B"].iter().enumerate() {
                            ui.label(RichText::new(*label).font(theme::body(11.0)).color(MUTED));
                            if hot_value(ui, ("rgb", k), &mut rgbv[k], 1.0, 0, "") {
                                color[k] = rgbv[k].round().clamp(0.0, 255.0) as u8;
                                st.hsv = rgb_to_hsv(*color);
                                st.hex = hex_of(*color);
                                changed = true;
                            }
                        }
                    });
                });
        });
    // click outside closes it (the swatch click itself toggles above)
    let clicked_outside = ui.input(|i| i.pointer.any_pressed())
        && ui.input(|i| i.pointer.interact_pos()).is_some_and(|pos| !area.response.rect.contains(pos) && !rect.contains(pos));
    if clicked_outside || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.data_mut(|d| d.remove::<PickerState>(id));
    } else {
        ui.data_mut(|d| d.insert_temp(id, st));
    }
    changed
}

fn hex_of(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

#[cfg(test)]
mod color_tests {
    use super::*;

    #[test]
    fn hsv_roundtrip_and_hex() {
        for c in [[0, 0, 0], [255, 255, 255], [28, 79, 253], [255, 0, 0], [12, 200, 90], [128, 128, 128]] {
            assert_eq!(hsv_to_rgb(rgb_to_hsv(c)), c);
        }
        assert_eq!(parse_hex("#1C4FFD"), Some([28, 79, 253]));
        assert_eq!(hex_of([28, 79, 253]), "#1C4FFD");
        assert_eq!(parse_hex("12"), None);
    }
}

// ---------------------------------------------------------------- motion

// shared with the mobile app
pub use km_engine::theme::{glide, scaled};

/// A highlight that slides to whichever item is picked instead of jumping (sidebar, tool group,
/// tabs): returns where to draw it this frame, easing on expo from where it was. `group` names the
/// set of items; `target` is the picked item's box.
pub fn slide_rect(ctx: &egui::Context, group: egui::Id, target: Rect) -> Rect {
    use theme::{Part, SLIDE, spring_to};
    let s = |k: &str, v: f32| spring_to(ctx, Part::Buttons, group.with(k), v, SLIDE);
    Rect::from_min_max(pos2(s("x0", target.min.x), s("y0", target.min.y)), pos2(s("x1", target.max.x), s("y1", target.max.y)))
}

/// A paint slot kept under the first item of a set this frame, for that set's sliding highlight
/// (so the highlight passes under every item's label, not over the ones drawn before it).
pub fn slide_slot(ui: &egui::Ui, group: egui::Id) -> egui::layers::ShapeIdx {
    let frame = ui.ctx().cumulative_frame_nr();
    match ui.data(|d| d.get_temp::<(u64, egui::layers::ShapeIdx)>(group.with("slot"))) {
        Some((f, idx)) if f == frame => idx,
        _ => {
            let idx = ui.painter().add(Shape::Noop);
            ui.data_mut(|d| d.insert_temp(group.with("slot"), (frame, idx)));
            idx
        }
    }
}

/// `icon_button` for a set where one is picked (tools): the picked one's fill slides between them.
pub fn tool_button(ui: &mut egui::Ui, group: egui::Id, on: bool, tip: &str, paint: impl FnOnce(&egui::Painter, Rect, Color32)) -> egui::Response {
    let slot = slide_slot(ui, group);
    let (slot_rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    let rect = squash(ui, slot_rect, &resp, 0.8, 1.1);
    let p = ui.painter();
    if on {
        let r = slide_rect(ui.ctx(), group, slot_rect);
        p.set(slot, Shape::rect_filled(r, R_CONTROL, Color32::from_rgb(0x1A, 0x21, 0x40)));
    } else if resp.hovered() {
        p.rect_filled(rect, R_CONTROL, theme::RAISED);
    }
    let col = if on { HOT } else if resp.hovered() { TEXT } else { TEXT2 };
    paint(p, rect.shrink(6.0), col);
    resp.on_hover_text(tip)
}
/// A dialog's header: the title in large type with a line of help under it, sliding in as the dialog
/// opens, and a brand line that draws itself across under them.
pub fn dialog_header(ui: &mut egui::Ui, title: &str, about: &str) {
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    let frame = ctx.cumulative_frame_nr();
    let key = ui.scope_id().with(("dialog_header", title));
    // (shown since, last frame shown): a gap means it was closed in between
    let (since, last) = ctx.data(|d| d.get_temp::<(f64, u64)>(key)).unwrap_or((now, frame));
    let since = if frame > last + 1 { now } else { since };
    ctx.data_mut(|d| d.insert_temp(key, (since, frame)));
    let age = (now - since) as f32;
    let k = theme::arrive(&ctx, theme::Part::Dialogs, theme::SLIDE, age);
    let k2 = theme::arrive(&ctx, theme::Part::Dialogs, theme::SLIDE, age - 0.06);
    let line = theme::arrive(&ctx, theme::Part::Dialogs, theme::Spring { omega: 9.0, zeta: 1.0 }, age - 0.08);
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 50.0), Sense::hover());
    let p = ui.painter();
    p.text(rect.left_top() + vec2((1.0 - k) * -14.0, 0.0), Align2::LEFT_TOP, title, theme::medium(18.0), TEXT.gamma_multiply(k.clamp(0.0, 1.0)));
    p.text(rect.left_top() + vec2((1.0 - k2) * -14.0, 26.0), Align2::LEFT_TOP, about, theme::body(12.0), MUTED.gamma_multiply(k2.clamp(0.0, 1.0)));
    p.rect_filled(Rect::from_min_size(pos2(rect.min.x, rect.max.y - 2.0), vec2(w * line.clamp(0.0, 1.0), 2.0)), 1.0, BRAND);
    if k2 < 1.0 || line < 1.0 {
        ctx.request_repaint();
    }
}
/// A docked panel tab: a brand line under the open tab of each tab bar slides to the newly opened
/// one, and the new tab's content slides in from that side. Call at the start of the tab's `ui`
/// with its button's box (from `on_tab_button`); returns the content's sideways offset.
pub fn tab_motion(ui: &egui::Ui, btn: Rect) -> f32 {
    use theme::{Part, SLIDE};
    let ctx = ui.ctx();
    let frame = ctx.cumulative_frame_nr();
    let now = ctx.input(|i| i.time);
    let group = egui::Id::unique(("tab_bar", btn.min.y.round() as i32, ui.max_rect().min.x.round() as i32));
    // the open tab changed: remember from which side the new one came
    let (last_x, last_frame, since, dir) = ctx.data(|d| d.get_temp::<(f32, u64, f64, f32)>(group)).unwrap_or((btn.min.x, frame, f64::NEG_INFINITY, 0.0));
    let (since, dir) = if (last_x - btn.min.x).abs() > 1.0 && last_frame + 2 >= frame { (now, (btn.min.x - last_x).signum()) } else { (since, dir) };
    ctx.data_mut(|d| d.insert_temp(group, (btn.min.x, frame, since, dir)));
    let line = slide_rect(ctx, group.with("line"), Rect::from_min_max(pos2(btn.min.x, btn.max.y - 2.0), btn.max));
    let bar = Rect::from_x_y_ranges(ui.max_rect().x_range(), btn.y_range());
    // its own layer above the dock, which paints its tab bar after the tab's content
    ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, group.with("line_layer"))).with_clip_rect(bar).rect_filled(line, 0.0, BRAND);
    let p = theme::arrive(ctx, Part::Tabs, SLIDE, (now - since) as f32);
    (1.0 - p) * dir * 56.0
}
/// A button's box as it moves: pressed it squashes to `press` on the PRESS spring; hovered it
/// swells to `hover`, width and height on different springs so it wobbles like a drop (Liquid Glass).
pub fn squash(ui: &egui::Ui, slot: Rect, resp: &egui::Response, press: f32, hover: f32) -> Rect {
    use theme::{HOVER_X, HOVER_Y, PRESS, Part, spring_to};
    let ctx = ui.ctx();
    let k = spring_to(ctx, Part::Buttons, resp.id.with("press"), if resp.is_pointer_button_down_on() { press } else { 1.0 }, PRESS);
    let on = resp.hovered() && !resp.is_pointer_button_down_on();
    let sx = spring_to(ctx, Part::Buttons, resp.id.with("hx"), if on { hover } else { 1.0 }, HOVER_X);
    let sy = spring_to(ctx, Part::Buttons, resp.id.with("hy"), if on { hover } else { 1.0 }, HOVER_Y);
    Rect::from_center_size(slot.center(), slot.size() * vec2(k * sx, k * sy))
}

/// Hover lift (px) and press squash (scale) for a clickable card, both gliding on the expo curve.
pub fn card_motion(ui: &egui::Ui, resp: &egui::Response) -> (f32, f32) {
    let ctx = ui.ctx();
    let lift = glide(ctx, resp.id.with("lift"), if resp.hovered() { 4.0 } else { 0.0 });
    let press = theme::spring_to(ctx, theme::Part::Buttons, resp.id.with("press"), if resp.is_pointer_button_down_on() { 0.93 } else { 1.0 }, theme::PRESS);
    (lift, press)
}

/// Eye (layer visible): an almond outline with a pupil; crossed out when hidden.
pub fn eye_icon(p: &egui::Painter, r: Rect, c: Color32, open: bool) {
    let c = if open { c } else { Color32::from_white_alpha(70) };
    let ctr = r.center();
    let (w, h) = (r.width() * 0.5 + 1.0, r.height() * 0.34);
    let lid = |sign: f32| -> Vec<Pos2> {
        (0..=12)
            .map(|i| {
                let t = i as f32 / 12.0;
                let x = -w + 2.0 * w * t;
                let y = sign * h * (1.0 - (x / w).powi(2));
                ctr + vec2(x, y)
            })
            .collect()
    };
    p.add(Shape::line(lid(-1.0), Stroke::new(1.1, c)));
    p.add(Shape::line(lid(1.0), Stroke::new(1.1, c)));
    if open {
        p.circle_filled(ctr, 1.9, c);
    } else {
        p.line_segment([ctr + vec2(-w, h + 1.0), ctr + vec2(w, -h - 1.0)], Stroke::new(1.1, c));
    }
}

/// Speaker (layer sound on/off): a speaker cone with sound waves, or with an x when muted.
pub fn speaker_icon(p: &egui::Painter, r: Rect, c: Color32, on: bool) {
    let c = if on { c } else { Color32::from_white_alpha(70) };
    let ctr = r.center() - vec2(2.0, 0.0);
    let body = vec![ctr + vec2(-4.0, -1.6), ctr + vec2(-1.5, -1.6), ctr + vec2(1.5, -4.0), ctr + vec2(1.5, 4.0), ctr + vec2(-1.5, 1.6), ctr + vec2(-4.0, 1.6)];
    p.add(Shape::convex_polygon(body, c, Stroke::NONE));
    if on {
        for (rad, n) in [(3.2f32, 6), (5.6, 8)] {
            let arc: Vec<Pos2> = (0..=n).map(|i| {
                let a = -0.8 + 1.6 * i as f32 / n as f32;
                ctr + vec2(2.2 + rad * a.cos(), rad * a.sin())
            }).collect();
            p.add(Shape::line(arc, Stroke::new(1.0, c)));
        }
    } else {
        let x = ctr + vec2(5.0, 0.0);
        p.line_segment([x + vec2(-2.0, -2.0), x + vec2(2.0, 2.0)], Stroke::new(1.1, c));
        p.line_segment([x + vec2(2.0, -2.0), x + vec2(-2.0, 2.0)], Stroke::new(1.1, c));
    }
}


/// A dialog whose dim backdrop fades in on its own layer (the dialog itself grows in through
/// `animate_popups`), so the backdrop never scales or moves. `dim` is the backdrop's black alpha.
pub fn modal(ctx: &egui::Context, id: egui::Id, dim: u8) -> egui::Modal {
    let now = ctx.input(|i| i.time);
    let frame = ctx.cumulative_frame_nr();
    let key = id.with("km_modal_open");
    // (opened at, last frame shown): a gap of more than one frame means it was closed in between
    let (since, last) = ctx.data(|d| d.get_temp::<(f64, u64)>(key)).unwrap_or((now, frame));
    let since = if frame > last + 1 { now } else { since };
    ctx.data_mut(|d| d.insert_temp(key, (since, frame)));
    let dur = (ctx.global_style().animation_time as f64).max(1e-3);
    let k = theme::expo_out(((now - since) / dur) as f32);
    if k < 1.0 {
        ctx.request_repaint();
    }
    ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, id.with("km_backdrop"))).rect_filled(ctx.content_rect(), 0.0, Color32::from_black_alpha((dim as f32 * k) as u8));
    egui::Modal::new(id).backdrop_color(Color32::TRANSPARENT)
}

/// In a menu or dropdown the hover highlight slides from item to item instead of jumping: egui's
/// own hover fill on the item under the pointer is moved to the eased place.
fn slide_hover(ctx: &egui::Context, l: egui::LayerId, fresh: bool) {
    let group = egui::Id::unique(("hover_slide", l));
    if fresh {
        for k in ["x0", "y0", "x1", "y1"] {
            ctx.data_mut(|d| d.remove_temp::<f32>(group.with(k)));
        }
    }
    let Some(p) = ctx.pointer_hover_pos() else { return };
    let item = ctx.viewport(|v| {
        v.this_pass.widgets.get_layer(l).filter(|w| w.enabled && w.sense.senses_click() && w.rect.contains(p)).map(|w| w.rect).min_by(|a, b| a.area().total_cmp(&b.area()))
    });
    let Some(item) = item else { return };
    let vis = ctx.global_style().visuals.widgets.hovered;
    let target = item.expand(vis.expansion);
    let slid = slide_rect(ctx, group, target);
    if slid == target {
        return;
    }
    let near = |a: Rect, b: Rect| (a.min - b.min).length() < 1.5 && (a.max - b.max).length() < 1.5;
    ctx.graphics_mut(|g| {
        if let Some(list) = g.get_mut(l) {
            for i in 0..list.next_idx().0 {
                list.mutate_shape(egui::layers::ShapeIdx(i), |cs| {
                    if let Shape::Rect(r) = &mut cs.shape
                        && r.fill == vis.weak_bg_fill
                        && near(r.rect, target)
                    {
                        r.rect = slid;
                    }
                });
            }
        }
    });
}

/// Menus, dropdowns, pickers and dialogs slide into place, no scaling and no bounce: a menu is
/// uncovered from the side it opened from (a dropdown rolls down out of its button, a menu above
/// its button rolls up) while its content slides along; a dialog rises a little into place.
/// Full-screen layers (a dialog's dim backdrop) never move. `opened` remembers when each layer
/// appeared and the point it opened from.
pub fn animate_popups(ctx: &egui::Context, opened: &mut std::collections::HashMap<egui::LayerId, (f64, Pos2)>, anim: km_core::settings::UiAnimation, speed: f32) {
    use km_core::settings::UiAnimation;
    let now = ctx.input(|i| i.time);
    let layers: Vec<egui::LayerId> = ctx.memory(|m| m.areas().visible_layer_ids()).into_iter().filter(|l| l.order == egui::Order::Foreground).collect();
    opened.retain(|l, _| layers.contains(l));
    if anim == UiAnimation::Off {
        return;
    }
    let screen = ctx.content_rect();
    let pointer = ctx.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()));
    let dur = 0.12 / speed.max(0.1);
    let mut moving = false;
    for l in layers {
        let Some(rect) = ctx.memory(|m| m.area_rect(l.id)) else { continue };
        // a dialog's layer covers the screen (its dim backdrop is drawn apart by `modal`)
        let dialog = rect.width() >= screen.width() * 0.9 && rect.height() >= screen.height() * 0.9;
        let fresh = !opened.contains_key(&l);
        let (since, from) = *opened.entry(l).or_insert_with(|| (now, if dialog { rect.center() } else { pointer.unwrap_or(rect.center()) }));
        if !dialog {
            slide_hover(ctx, l, fresh);
        }
        let age = (now - since) as f32;
        let part = if dialog { theme::Part::Dialogs } else { theme::Part::Menus };
        let p = if anim == UiAnimation::Reduced { theme::expo_out(age / dur) } else { theme::arrive(ctx, part, if dialog { theme::DIALOG } else { theme::MENU }, age) };
        if p >= 0.999 || (anim == UiAnimation::On && !theme::moves(ctx, part)) {
            continue;
        }
        moving = true;
        if dialog {
            ctx.transform_layer_shapes(l, egui::emath::TSTransform::from_translation(egui::vec2(0.0, (1.0 - p) * 18.0)));
            continue;
        }
        // which way it rolls out: away from where it was opened (its button or the click)
        let travel = |len: f32| (1.0 - p) * len.min(28.0);
        let (shift, reveal) = if from.y <= rect.min.y + 6.0 {
            (egui::vec2(0.0, -travel(rect.height())), rect.with_max_y(rect.min.y + rect.height() * p))
        } else if from.y >= rect.max.y - 6.0 {
            (egui::vec2(0.0, travel(rect.height())), rect.with_min_y(rect.max.y - rect.height() * p))
        } else if from.x <= rect.min.x + 6.0 {
            (egui::vec2(-travel(rect.width()), 0.0), rect.with_max_x(rect.min.x + rect.width() * p))
        } else if from.x >= rect.max.x - 6.0 {
            (egui::vec2(travel(rect.width()), 0.0), rect.with_min_x(rect.max.x - rect.width() * p))
        } else {
            (egui::vec2(0.0, -travel(rect.height())), rect.with_max_y(rect.min.y + rect.height() * p))
        };
        ctx.transform_layer_shapes(l, egui::emath::TSTransform::from_translation(shift));
        // uncover it: everything on the layer is clipped to the part rolled out so far
        let reveal = reveal.expand(1.0);
        ctx.graphics_mut(|g| {
            if let Some(list) = g.get_mut(l) {
                for i in 0..list.next_idx().0 {
                    list.mutate_shape(egui::layers::ShapeIdx(i), |cs| cs.clip_rect = cs.clip_rect.intersect(reveal));
                }
            }
        });
    }
    if moving {
        ctx.request_repaint();
    }
}
