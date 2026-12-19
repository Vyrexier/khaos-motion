//! Motion that feels like a phone (Vault: 75 - Mobile): springs that carry their speed (iOS style,
//! response + damping), momentum scrolling that coasts and slows like iOS (0.998 per ms), and a
//! rubber band past the ends that springs back. Everything turns off with Settings › App animation.
use egui::{Context, Id, Vec2};
use km_engine::theme;

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    /// seconds for one swing (iOS `response`)
    pub response: f32,
    /// 1 = no overshoot, below 1 = a little past and back (iOS `dampingFraction`)
    pub damping: f32,
}

/// buttons, toggles, small things
pub const SNAPPY: Spring = Spring { response: 0.28, damping: 0.82 };
/// panels, screens, the selection box
pub const SMOOTH: Spring = Spring { response: 0.4, damping: 0.9 };
/// things that pop: menus, a lifted card, a drop
pub const POP: Spring = Spring { response: 0.38, damping: 0.68 };
/// sheets from the bottom
pub const SHEET: Spring = Spring { response: 0.45, damping: 0.86 };

fn on(ctx: &Context) -> bool {
    theme::motion(ctx) > 0.0
}

fn dt(ctx: &Context) -> f32 {
    ctx.input(|i| i.stable_dt).clamp(1.0 / 240.0, 1.0 / 20.0) * theme::motion(ctx).max(0.1)
}

/// One step of a damped spring toward `target`, in small steps for stability.
fn step(x: &mut f32, v: &mut f32, target: f32, s: Spring, dt: f32) {
    let w = std::f32::consts::TAU / s.response.max(0.05);
    let (k, c) = (w * w, 2.0 * s.damping * w);
    let n = (dt / (1.0 / 240.0)).ceil().max(1.0) as usize;
    let h = dt / n as f32;
    for _ in 0..n {
        let a = -k * (*x - target) - c * *v;
        *v += a * h;
        *x += *v * h;
    }
}

/// A value springing to `target`; starts at `target` the first time it is asked.
pub fn spring(ctx: &Context, id: Id, target: f32, s: Spring) -> f32 {
    if !on(ctx) {
        ctx.data_mut(|d| d.remove_temp::<(f32, f32)>(id));
        return target;
    }
    let (mut x, mut v) = ctx.data(|d| d.get_temp::<(f32, f32)>(id)).unwrap_or((target, 0.0));
    step(&mut x, &mut v, target, s, dt(ctx));
    let scale = target.abs().max(1.0);
    if (x - target).abs() < 1e-3 * scale && v.abs() < 1e-2 * scale {
        x = target;
        v = 0.0;
    } else {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, (x, v)));
    x
}

/// The same for a point (a box corner, an offset).
pub fn spring2(ctx: &Context, id: Id, target: Vec2, s: Spring) -> Vec2 {
    Vec2::new(spring(ctx, id.with("x"), target.x, s), spring(ctx, id.with("y"), target.y, s))
}

/// Start a spring somewhere else (and moving), e.g. a card from where the finger let go.
pub fn kick(ctx: &Context, id: Id, x: f32, v: f32) {
    ctx.data_mut(|d| d.insert_temp(id, (x, v)));
}

/// Press feedback: shrinks to 0.95 while held, springs back a little past 1 when let go.
pub fn press(ctx: &Context, id: Id, down: bool) -> f32 {
    spring(ctx, id.with("press"), if down { 0.95 } else { 1.0 }, SNAPPY)
}

#[derive(Clone, Copy, Default)]
struct Kin {
    /// where the finger has taken it, before the rubber band
    raw: f32,
    vel: f32,
    held: bool,
}

/// How far a value shows past an end when pulled `over` past it (iOS rubber band).
fn band(over: f32, dim: f32) -> f32 {
    let dim = dim.max(1.0);
    (1.0 - 1.0 / (over.abs() * 0.55 / dim + 1.0)) * dim * over.signum()
}

/// A scroll offset with momentum. `drag` is how far the finger moved it this frame (in the
/// value's units) while `held`; let go, it coasts and slows; past `lo`/`hi` it stretches and
/// springs back. `dim` is the visible size, for the stretch. Returns the new value.
#[allow(clippy::too_many_arguments)]
pub fn kinetic(ctx: &Context, id: Id, value: f32, drag: f32, held: bool, lo: f32, hi: f32, dim: f32) -> f32 {
    let hi = hi.max(lo);
    let mut k = ctx.data(|d| d.get_temp::<Kin>(id)).unwrap_or_default();
    let dt = ctx.input(|i| i.stable_dt).clamp(1.0 / 240.0, 1.0 / 20.0);
    let out = if held {
        if !k.held {
            k.raw = value.clamp(lo, hi) + (value - value.clamp(lo, hi)) * 2.0;
            k.vel = 0.0;
        }
        k.held = true;
        k.raw += drag;
        // finger speed, smoothed over a few frames
        k.vel = k.vel * 0.6 + (drag / dt) * 0.4;
        let c = k.raw.clamp(lo, hi);
        c + band(k.raw - c, dim)
    } else {
        k.held = false;
        if !on(ctx) {
            k.vel = 0.0;
            value.clamp(lo, hi)
        } else {
            let mut x = value;
            if x < lo || x > hi {
                // past an end: spring back, keeping what speed is left
                let target = x.clamp(lo, hi);
                step(&mut x, &mut k.vel, target, Spring { response: 0.42, damping: 1.0 }, dt);
                if (x - target).abs() < 0.3 {
                    x = target;
                    k.vel = 0.0;
                }
            } else if k.vel.abs() > 5.0 {
                x += k.vel * dt;
                k.vel *= 0.998f32.powf(dt * 1000.0);
                // coasting past an end slows hard (then the spring brings it back)
                if x < lo || x > hi {
                    k.vel *= 0.6;
                }
            } else {
                k.vel = 0.0;
            }
            if k.vel != 0.0 || x < lo || x > hi {
                ctx.request_repaint();
            }
            x
        }
    };
    ctx.data_mut(|d| d.insert_temp(id, k));
    out
}

/// Stop a coasting scroll (e.g. the playhead took over while playing).
pub fn stop(ctx: &Context, id: Id) {
    ctx.data_mut(|d| d.remove_temp::<Kin>(id));
}

/// A bottom sheet's motion: rises on a spring when opened (at `opened`), sinks when `closing`,
/// and follows a finger pulling it down. Returns (how far up 0..1, extra drop in points).
pub fn sheet(ctx: &Context, id: Id, opened: f64, closing: bool) -> (f32, f32) {
    let kid = id.with("k");
    if ctx.data(|d| d.get_temp::<f64>(id.with("opened"))) != Some(opened) {
        ctx.data_mut(|d| d.insert_temp(id.with("opened"), opened));
        kick(ctx, kid, 0.0, 0.0);
        ctx.data_mut(|d| d.insert_temp(id.with("drag"), 0.0f32));
    }
    let k = spring(ctx, kid, if closing { 0.0 } else { 1.0 }, SHEET);
    let held = ctx.data(|d| d.get_temp::<bool>(id.with("held"))).unwrap_or(false);
    let off = if held { ctx.data(|d| d.get_temp::<f32>(id.with("drag"))).unwrap_or(0.0) } else { spring(ctx, id.with("back"), 0.0, SHEET) };
    (k, off)
}

/// Pull the sheet down by `grab` (its top strip); let go far or fast enough and it should close
/// (returns true). Otherwise it springs back up.
pub fn sheet_grab(ui: &egui::Ui, id: Id, grab: egui::Rect, h: f32) -> bool {
    let ctx = ui.ctx();
    let resp = ui.interact(grab, id.with("grab"), egui::Sense::drag());
    let mut off = ctx.data(|d| d.get_temp::<f32>(id.with("drag"))).unwrap_or(0.0);
    let mut close = false;
    if resp.dragged() {
        let d = resp.drag_delta().y;
        // down freely, up only a little (it is already all the way up)
        off = if off + d < 0.0 { band(off + d, 60.0) } else { off + d };
        ctx.data_mut(|dd| {
            dd.insert_temp(id.with("drag"), off);
            dd.insert_temp(id.with("held"), true);
        });
    }
    if resp.drag_stopped() {
        let vy = ctx.input(|i| i.pointer.velocity().y);
        close = off > h * 0.28 || vy > 900.0;
        if close {
            // sink from where it was let go
            kick(ctx, id.with("k"), (1.0 - off / h.max(1.0)).clamp(0.0, 1.0), -vy / h.max(1.0));
            kick(ctx, id.with("back"), 0.0, 0.0);
        } else {
            kick(ctx, id.with("back"), off, vy);
        }
        ctx.data_mut(|dd| {
            dd.insert_temp(id.with("drag"), 0.0f32);
            dd.insert_temp(id.with("held"), false);
        });
    }
    close
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_settles_on_target() {
        let (mut x, mut v) = (0.0f32, 0.0f32);
        for _ in 0..240 {
            step(&mut x, &mut v, 1.0, SMOOTH, 1.0 / 60.0);
        }
        assert!((x - 1.0).abs() < 1e-3, "{x}");
        // a popping spring goes past once
        let (mut x, mut v, mut peak) = (0.0f32, 0.0f32, 0.0f32);
        for _ in 0..120 {
            step(&mut x, &mut v, 1.0, POP, 1.0 / 60.0);
            peak = peak.max(x);
        }
        assert!(peak > 1.02 && peak < 1.3, "{peak}");
    }

    #[test]
    fn rubber_band_never_reaches_the_size() {
        assert_eq!(band(0.0, 300.0), 0.0);
        assert!(band(1000.0, 300.0) < 300.0);
        assert!(band(-50.0, 300.0) < 0.0);
    }
}
