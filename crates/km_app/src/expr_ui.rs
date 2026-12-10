//! Expression editing for a property row: Alt+click the stopwatch to add or remove one (AE),
//! the `=` mark next to it opens the editor window.
use crate::theme::{self, MUTED, TEXT, TEXT2};
use crate::widgets::{self, ROW};
use egui::{RichText, Sense, vec2};
use km_core::anim::Prop;
use km_core::expr::{self, Expr};
use uuid::Uuid;

const HELP: &str = "Luau, one line or a script that ends with return.\n\
time, value (the keyed value)\n\
wiggle(freq, amp [, octaves, amp_mult, t])\n\
loopOut(\"cycle\" | \"pingpong\" | \"offset\"), loopIn(...)\n\
valueAtTime(t), random(), random(max), random(min, max), noise(x)\n\
linear / ease / easeIn / easeOut(t, tMin, tMax, a, b)\n\
clamp(x, lo, hi), math.sin, math.floor...";

fn open_id(layer: Uuid, g: usize) -> egui::Id {
    egui::Id::unique(("expr_open", layer, g))
}

/// Alt+click on the stopwatch: add an expression (`value`) to each prop, or remove them all.
pub fn toggle(ui: &egui::Ui, layer: Uuid, g: usize, props: &mut [&mut Prop]) {
    let had = props.iter().any(|p| p.expr.is_some());
    for p in props.iter_mut() {
        p.expr = (!had).then(|| Expr::new("value"));
    }
    ui.data_mut(|d| d.insert_temp(open_id(layer, g), !had));
}

/// The `=` mark (blue when on, grey when switched off, red when broken) and, when open, the editor.
pub fn mark(ui: &mut egui::Ui, layer: Uuid, g: usize, name: &str, props: &mut [&mut Prop], t: f64) {
    if props.iter().all(|p| p.expr.is_none()) {
        return;
    }
    let broken = props.iter().filter_map(|p| p.expr.as_ref()).any(|e| e.on && expr::error(&e.src).is_some());
    let on = props.iter().filter_map(|p| p.expr.as_ref()).any(|e| e.on);
    let (rect, resp) = ui.allocate_exact_size(vec2(14.0, ROW), Sense::click());
    let col = if broken { egui::Color32::from_rgb(0xE0, 0x5A, 0x4F) } else if on { widgets::hot_color() } else { MUTED };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "=", theme::medium(13.0), col);
    let id = open_id(layer, g);
    if resp.on_hover_text("Expression: click to edit").clicked() {
        // set, not toggle: a discarded egui pass replays the same click (close with the window's x)
        ui.data_mut(|d| d.insert_temp(id, true));
    }
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    // the same row can be drawn by two panels in one frame: show the window once
    let shown = egui::Id::unique(("expr_shown", layer, g));
    let frame = ui.ctx().cumulative_frame_nr();
    if !open || ui.data(|d| d.get_temp::<u64>(shown)) == Some(frame) {
        return;
    }
    ui.data_mut(|d| d.insert_temp(shown, frame));
    // shortcut: the window only lives while its row is drawn (scrolled out = hidden), fine for now
    egui::Window::new(format!("Expression: {name}"))
        .id(egui::Id::unique(("expr_win", layer, g)))
        .open(&mut open)
        .default_width(380.0)
        .resizable(true)
        .collapsible(false)
        .show(ui.ctx(), |ui| editor(ui, props, t));
    ui.data_mut(|d| d.insert_temp(id, open));
}

fn editor(ui: &mut egui::Ui, props: &mut [&mut Prop], t: f64) {
    const AXES: [&str; 4] = ["X", "Y", "Z", "W"];
    let n = props.len();
    for (i, p) in props.iter_mut().enumerate() {
        let Some(e) = p.expr.as_mut() else { continue };
        ui.horizontal(|ui| {
            if n > 1 {
                ui.label(RichText::new(AXES[i.min(3)]).font(theme::medium(12.0)).color(TEXT));
            }
            ui.checkbox(&mut e.on, "").on_hover_text("Use the expression (off: the keyed value, the text stays)");
        });
        ui.add(
            egui::TextEdit::multiline(&mut e.src)
                .code_editor()
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("wiggle(2, 30)"),
        );
        let result = if e.on { expr::check(p, t) } else { Ok(p.keyed_at(t)) };
        match result {
            Ok(v) => ui.label(RichText::new(format!("= {v:.3}")).font(theme::body(11.0)).color(TEXT2)),
            Err(msg) => ui.label(RichText::new(msg).font(theme::body(11.0)).color(egui::Color32::from_rgb(0xE0, 0x5A, 0x4F))),
        };
        ui.add_space(4.0);
    }
    ui.collapsing("Helpers", |ui| ui.label(RichText::new(HELP).font(theme::body(11.0)).color(TEXT2)));
}
