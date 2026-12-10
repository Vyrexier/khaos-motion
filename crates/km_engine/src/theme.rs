//! Design tokens (Vault: 40 - UI Kit). Every panel takes colors and fonts from here, never its own.
use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle};
use km_core::settings::{Settings, UiAnimation};
use std::sync::Arc;

pub const DEEP: Color32 = Color32::from_rgb(0x0F, 0x0F, 0x10);
pub const BG: Color32 = Color32::from_rgb(0x14, 0x14, 0x15);
pub const PANEL: Color32 = Color32::from_rgb(0x19, 0x19, 0x1B);
pub const RAISED: Color32 = Color32::from_rgb(0x23, 0x23, 0x25);
pub const RAISED2: Color32 = Color32::from_rgb(0x2A, 0x2A, 0x2D);
pub const LINE: Color32 = Color32::from_rgba_premultiplied(19, 19, 19, 20); // #EDEDED at 8%
pub const TEXT: Color32 = Color32::from_rgb(0xED, 0xED, 0xED);
pub const TEXT2: Color32 = Color32::from_rgb(0xA1, 0xA1, 0xA6);
pub const MUTED: Color32 = Color32::from_rgb(0x85, 0x85, 0x8B);
/// KHAOS CLIP channel blue: fills with white text
pub const BRAND: Color32 = Color32::from_rgb(0x1C, 0x4F, 0xFD);
/// lines, curves, keyframes on dark
pub const BRAND_LINE: Color32 = Color32::from_rgb(0x5B, 0x7B, 0xFF);
/// text on dark
pub const BRAND_TEXT: Color32 = Color32::from_rgb(0x9D, 0xB0, 0xFF);
pub const SELECTED: Color32 = Color32::from_rgb(0x1A, 0x21, 0x40);
pub const AMBER: Color32 = Color32::from_rgb(0xE8, 0xC4, 0x7A);
pub const AMBER_BG: Color32 = Color32::from_rgb(0x21, 0x1D, 0x14);
pub const RED: Color32 = Color32::from_rgb(0xE5, 0x48, 0x4D);

pub const R_CONTROL: u8 = 3;
pub const R_CARD: u8 = 4;

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}
pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Display face used for text layers on the GPU (same as the caption style).
pub const DISPLAY_FONT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/BricolageGrotesque-ExtraBold.ttf"));

macro_rules! font {
    ($file:literal) => {
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/", $file))
    };
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
    };
    add("bricolage", font!("BricolageGrotesque-Regular.ttf"));
    add("bricolage-medium", font!("BricolageGrotesque-Medium.ttf"));
    add("bricolage-xbold", font!("BricolageGrotesque-ExtraBold.ttf"));
    add("geist-mono", font!("GeistMono-Regular.ttf"));
    add("noto-thai", font!("NotoSansThai-Regular.ttf"));

    // Thai is a fallback so user-named things (project names) render; the UI itself is English.
    let chain = |first: &str| -> Vec<String> { vec![first.into(), "noto-thai".into()] };
    let builtin_prop = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut prop = chain("bricolage");
    prop.extend(builtin_prop); // keeps egui's emoji/symbol fallbacks for ▶ ◆ etc.
    let fallbacks = prop[1..].to_vec();
    let with = |mut v: Vec<String>| {
        v.extend(fallbacks.clone());
        v
    };
    fonts.families.insert(FontFamily::Proportional, prop.clone());
    fonts.families.insert(FontFamily::Name("medium".into()), with(vec!["bricolage-medium".into()]));
    fonts.families.insert(FontFamily::Name("display".into()), with(vec!["bricolage-xbold".into()]));
    fonts.families.insert(FontFamily::Monospace, with(vec!["geist-mono".into()]));
    ctx.set_fonts(fonts);
}

pub fn animation_time(settings: &Settings) -> f32 {
    match settings.appearance.animation {
        UiAnimation::On => 0.28 / settings.appearance.animation_speed,
        UiAnimation::Reduced => 0.08,
        UiAnimation::Off => 0.0,
    }
}

pub fn apply(ctx: &egui::Context, settings: &Settings) {
    let anim = animation_time(settings);
    ctx.all_styles_mut(|s| {
        s.animation_time = anim;
        s.interaction.selectable_labels = false; // an app, not a document: labels are not selectable text
        s.text_styles = [
            (TextStyle::Small, body(11.0)),
            (TextStyle::Body, body(13.0)),
            (TextStyle::Button, body(13.0)),
            (TextStyle::Heading, medium(22.0)),
            (TextStyle::Monospace, mono(12.0)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 4.0);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
        s.spacing.interact_size.y = 28.0;
        s.spacing.slider_rail_height = 3.0;
        s.spacing.slider_width = 180.0;

        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = DEEP;
        v.faint_bg_color = RAISED;
        v.hyperlink_color = BRAND_TEXT;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.window_corner_radius = CornerRadius::same(R_CARD);
        v.menu_corner_radius = CornerRadius::same(R_CARD);
        v.window_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(90) };
        v.popup_shadow = egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(80) };
        v.selection.bg_fill = SELECTED;
        v.selection.stroke = Stroke::new(1.0, BRAND_TEXT);
        v.override_text_color = None;
        v.handle_shape = egui::style::HandleShape::Circle;

        let w = &mut v.widgets;
        let r = CornerRadius::same(R_CONTROL);
        w.noninteractive.bg_fill = PANEL;
        w.noninteractive.weak_bg_fill = PANEL;
        w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT2);
        w.inactive.bg_fill = RAISED;
        w.inactive.weak_bg_fill = RAISED;
        w.inactive.bg_stroke = Stroke::new(1.0, LINE);
        w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        w.hovered.bg_fill = RAISED2;
        w.hovered.weak_bg_fill = RAISED2;
        w.hovered.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(28));
        w.hovered.fg_stroke = Stroke::new(1.0, TEXT);
        w.active.bg_fill = Color32::from_rgb(0x31, 0x31, 0x35);
        w.active.weak_bg_fill = Color32::from_rgb(0x31, 0x31, 0x35);
        w.active.bg_stroke = Stroke::new(1.0, BRAND_LINE);
        w.active.fg_stroke = Stroke::new(1.0, TEXT);
        w.open = w.hovered;
        for wv in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            wv.corner_radius = r;
            wv.expansion = 0.0;
        }
    });
    let motion = if settings.appearance.animation == UiAnimation::On { settings.appearance.animation_speed } else { 0.0 };
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with("km_motion"), motion));
    let a = &settings.appearance;
    let cfg = MotionCfg {
        quick: a.motion_tempo == km_core::settings::MotionTempo::Quick,
        bounce: a.motion_bounce,
        off: [!a.motion_buttons, !a.motion_menus, !a.motion_dialogs, !a.motion_toasts, !a.motion_rows, !a.motion_sweep, !a.motion_tabs],
    };
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with("km_motion_cfg"), cfg));
    ctx.set_zoom_factor(settings.appearance.ui_scale);
}

/// Primary action: brand fill, white text.
pub fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.to_owned()).color(Color32::WHITE).font(medium(13.0)))
        .fill(BRAND)
        .stroke(Stroke::NONE)
        .corner_radius(R_CONTROL)
}

/// Quiet segmented-control button.
pub fn segment(ui: &mut egui::Ui, on: bool, text: &str) -> egui::Response {
    let (fill, color) = if on { (RAISED2, TEXT) } else { (Color32::TRANSPARENT, MUTED) };
    ui.add(
        egui::Button::new(egui::RichText::new(text).color(color))
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(R_CONTROL)
            .min_size(egui::vec2(0.0, 26.0)),
    )
}

/// Small keycap like `Ctrl K`.
pub fn keycap(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .stroke(Stroke::new(1.0, Color32::from_white_alpha(30)))
        .corner_radius(R_CONTROL)
        .inner_margin(egui::Margin::symmetric(4, 1))
        .show(ui, |ui| ui.label(egui::RichText::new(text).font(mono(11.0)).color(TEXT2)));
}

// ---------------------------------------------------------------- motion (desktop and mobile)

/// Motion speed from Settings › App animation (0 = no glides: Reduced or Off).
pub fn motion(ctx: &egui::Context) -> f32 {
    ctx.data(|d| d.get_temp::<f32>(egui::Id::NULL.with("km_motion"))).unwrap_or(1.0)
}

/// Glides toward `target` on an expo ease-out: quick at first, then settles without bouncing (the
/// one motion curve of the app). Interruptible every frame; with motion off it jumps to the target.
pub fn glide(ctx: &egui::Context, id: egui::Id, target: f32) -> f32 {
    let m = motion(ctx);
    if m == 0.0 {
        return target;
    }
    let dt = ctx.input(|i| i.stable_dt).min(1.0 / 30.0) * m;
    let mut x = ctx.data(|d| d.get_temp::<f32>(id)).unwrap_or(target);
    // the same curve as `expo_out` over ~0.3 s: 1 - 2^(-10 t/0.3) per step
    x += (target - x) * (1.0 - (-dt * 23.0).exp());
    if (x - target).abs() < 1e-3 {
        x = target;
    } else {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, x));
    x
}

/// Expo ease-out for 0..1: fast start, long soft landing, no overshoot.
pub fn expo_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 { 1.0 } else { 1.0 - 2f32.powf(-10.0 * t) }
}

// ---------------------------------------------------------------- springs (Vault: 84 - Motion)
// Ported from Liquid Glass UI (MIT): every arrival moves on a damped spring, stepped exactly
// (not by Euler) so it stays smooth when frames drop, and it stops repainting once settled.

/// `omega`: speed (rad/s); `zeta`: damping (1 = lands without passing, lower = goes past and back).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub omega: f32,
    pub zeta: f32,
}

/// A press (button squash, slider knob): Liquid Glass PRESS.
pub const PRESS: Spring = Spring { omega: 16.0, zeta: 0.6 };
/// Hover swell: X and Y on different springs, so they wobble out of phase like a drop.
pub const HOVER_X: Spring = Spring { omega: 17.0, zeta: 0.42 };
pub const HOVER_Y: Spring = Spring { omega: 12.0, zeta: 0.34 };
/// A highlight sliding to a new choice (tabs, segments).
pub const SLIDE: Spring = Spring { omega: 14.0, zeta: 0.75 };
/// A dialog rising into place, and a toast arriving (Liquid Glass: stiffness 256, damping 19.2).
pub const DIALOG: Spring = Spring { omega: 16.0, zeta: 0.6 };
pub const TOAST: Spring = DIALOG;
/// Rows opening like the accordion tiles: stiffness 300, damping 20 (~10% past, then settles).
pub const ROWS: Spring = Spring { omega: 17.32, zeta: 0.577 };
/// A menu rolling out of its button: quicker than Liquid Glass' period 0.94 s, in place by ~0.25 s.
pub const MENU: Spring = Spring { omega: 24.0, zeta: 0.82 };

/// Which kinds of motion Settings › Appearance has turned on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Buttons,
    Menus,
    Dialogs,
    Toasts,
    Rows,
    Sweep,
    Tabs,
}

#[derive(Clone, Copy, Debug, Default)]
struct MotionCfg {
    quick: bool,
    bounce: km_core::settings::MotionBounce,
    off: [bool; 7],
}

fn cfg(ctx: &egui::Context) -> MotionCfg {
    ctx.data(|d| d.get_temp::<MotionCfg>(egui::Id::NULL.with("km_motion_cfg"))).unwrap_or_default()
}

/// That part moves (animation on, and its own switch on).
pub fn moves(ctx: &egui::Context, part: Part) -> bool {
    motion(ctx) > 0.0 && !cfg(ctx).off[part as usize]
}

/// The spring as Settings want it: Speed and Tempo scale its pace, Bounce its damping.
pub fn tuned(ctx: &egui::Context, s: Spring) -> Spring {
    use km_core::settings::MotionBounce;
    let c = cfg(ctx);
    let omega = s.omega * motion(ctx).max(0.1) * if c.quick { 1.6 } else { 1.0 };
    let zeta = match c.bounce {
        MotionBounce::None => 1.0,
        MotionBounce::Subtle => s.zeta,
        MotionBounce::Lively => (s.zeta * 0.62).max(0.22),
    };
    Spring { omega, zeta }
}

/// The spring's way from 0 to 1 after `t` seconds (overshoots above 1 when zeta < 1).
pub fn spring_at(t: f32, s: Spring) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    let (w, z) = (s.omega, s.zeta);
    if z >= 0.9995 {
        return 1.0 - (-w * t).exp() * (1.0 + w * t);
    }
    let wd = w * (1.0 - z * z).sqrt();
    1.0 - (-z * w * t).exp() * ((wd * t).cos() + z * w / wd * (wd * t).sin())
}


/// How long a motion on `s` takes, from its speed (and Settings' Speed and Tempo).
fn span(ctx: &egui::Context, s: Spring) -> f32 {
    6.0 / tuned(ctx, s).omega.max(0.1)
}

/// A value easing toward `target` on the expo curve (fast at first, then a long soft landing, never
/// past it), from wherever it is, so it can be turned round at any time. `s` sets how long it takes.
/// Jumps when the part does not move.
pub fn spring_to(ctx: &egui::Context, part: Part, id: egui::Id, target: f32, s: Spring) -> f32 {
    if !moves(ctx, part) {
        ctx.data_mut(|d| d.remove_temp::<f32>(id));
        return target;
    }
    let dt = ctx.input(|i| i.stable_dt).min(1.0 / 20.0);
    let mut x = ctx.data(|d| d.get_temp::<f32>(id)).unwrap_or(target);
    // expo_out covers 1 - 2^-10 of the way in `span` seconds: the same share every step
    x += (target - x) * (1.0 - 2f32.powf(-10.0 * dt / span(ctx, s)));
    if (x - target).abs() < 1e-3 * target.abs().max(1.0) {
        x = target;
    } else {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, x));
    x
}

/// 0..1 on the expo curve for something that appeared `age` seconds ago; 1 when that part does not move.
pub fn arrive(ctx: &egui::Context, part: Part, s: Spring, age: f32) -> f32 {
    if !moves(ctx, part) { 1.0 } else { expo_out(age / span(ctx, s)) }
}

/// The one place things go past their size: a toggle that was just switched (an eye, a lock) or a
/// button asking to confirm pops a little larger and settles (not on hover). Returns its scale;
/// `on` is the toggle's state, a change starts the pop.
pub fn pop(ctx: &egui::Context, id: egui::Id, on: bool) -> f32 {
    let now = ctx.input(|i| i.time);
    let key = id.with("km_pop");
    let (last, since) = ctx.data(|d| d.get_temp::<(bool, f64)>(key)).unwrap_or((on, f64::NEG_INFINITY));
    let since = if last != on { now } else { since };
    ctx.data_mut(|d| d.insert_temp(key, (on, since)));
    use km_core::settings::MotionBounce;
    let zeta = match cfg(ctx).bounce {
        MotionBounce::None => return 1.0,
        MotionBounce::Subtle => 0.5,
        MotionBounce::Lively => 0.3,
    };
    if motion(ctx) == 0.0 || cfg(ctx).off[Part::Buttons as usize] {
        return 1.0;
    }
    let age = (now - since) as f32 * motion(ctx);
    if age > 0.6 {
        return 1.0;
    }
    ctx.request_repaint();
    0.7 + 0.3 * spring_at(age, Spring { omega: 22.0, zeta })
}
/// Rect scaled about its center (press squash, pop-in).
pub fn scaled(r: egui::Rect, k: f32) -> egui::Rect {
    egui::Rect::from_center_size(r.center(), r.size() * k)
}

