//! Touch-friendly Luau expression editor for any keyframable property row:
//! one-tap presets (`wiggle`, `loopOut`, sine, spin) plus a code box with live preview.
use super::Ctx;
use crate::ui::{self, Icon};
use egui::{Align2, Color32, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use km_core::expr::{self, Expr};
use km_engine::theme::{self, BRAND_TEXT, MUTED, TEXT, TEXT2};
use crate::ui::{LINE, RAISED2};
use uuid::Uuid;

const ERR_COL: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x6B);

const PRESETS: [(&str, &str); 8] = [
    ("Wiggle", "wiggle(2, 30)"),
    ("Fast wiggle", "wiggle(8, 15)"),
    ("Loop cycle", "loopOut(\"cycle\")"),
    ("Ping-pong", "loopOut(\"pingpong\")"),
    ("Loop offset", "loopOut(\"offset\")"),
    ("Sine wave", "value + math.sin(time * 4) * 50"),
    ("Constant spin", "value + time * 90"),
    ("Bounce", "value + math.abs(math.sin(time * 5)) * 80"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExprEdit {
    pub layer: Uuid,
    pub row: String,
}

pub fn open(ctx: &egui::Context, st: &mut super::EditState, layer: Uuid, row: String) {
    st.expr_edit = Some(ExprEdit { layer, row });
    crate::motion::kick(ctx, egui::Id::unique("expr_sheet_k"), 0.0, 0.0);
}

pub fn show(ui: &mut Ui, area: Rect, c: &mut Ctx) {
    let Some(ed) = c.st.expr_edit.clone() else { return };
    if !c.project.comp().layers.iter().any(|l| l.id == ed.layer) {
        c.st.expr_edit = None;
        return;
    }
    let ctx = ui.ctx().clone();
    let k = crate::motion::spring(&ctx, egui::Id::unique("expr_sheet_k"), 1.0, crate::motion::SHEET);
    let a = k.clamp(0.0, 1.0);
    let mut close = false;
    let mut remove = false;

    egui::Area::new(egui::Id::unique("expr_catch")).order(egui::Order::Foreground).fixed_pos(ctx.content_rect().min).show(&ctx, |ui| {
        let sr = ctx.content_rect();
        let (cr, resp) = ui.allocate_exact_size(sr.size(), Sense::click());
        ui.painter().rect_filled(cr, 0.0, Color32::from_black_alpha((110.0 * a) as u8));
        if resp.clicked() {
            close = true;
        }
    });

    let w = (area.width() - 24.0).min(460.0);
    let h = (area.height() * 0.72).clamp(320.0, 540.0);
    let target = Rect::from_center_size(area.center(), vec2(w, h));
    let r = target.translate(vec2(0.0, (1.0 - k) * 90.0));
    let t = c.t;

    egui::Area::new(egui::Id::unique("expr_modal")).order(egui::Order::Tooltip).fixed_pos(r.min).show(&ctx, |ui| {
        ui.multiply_opacity(a);
        let p = ui.painter();
        ui::shadow(p, r, 16.0, 16.0, a);
        p.rect(r, 16.0, RAISED2, Stroke::new(1.0, LINE), StrokeKind::Inside);

        let mut mu = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(14.0, 12.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        mu.set_clip_rect(r);
        mu.spacing_mut().item_spacing.y = 8.0;

        // header
        let (hr, _) = mu.allocate_exact_size(vec2(mu.available_width(), 38.0), Sense::hover());
        mu.painter().text(pos2(hr.min.x, hr.center().y), Align2::LEFT_CENTER, format!("Expression · {}", ed.row), theme::medium(16.0), TEXT);
        let mut hu = mu.new_child(egui::UiBuilder::new().max_rect(hr).layout(egui::Layout::right_to_left(egui::Align::Center)));
        if ui::icon_button_sized(&mut hu, Icon::Close, TEXT2, vec2(36.0, 36.0), 18.0).clicked() {
            close = true;
        }
        if ui::icon_button_sized(&mut hu, Icon::Trash, ERR_COL, vec2(36.0, 36.0), 17.0).on_hover_text("Remove expression").clicked() {
            remove = true;
        }
        mu.painter().hline(hr.x_range(), hr.max.y, Stroke::new(1.0, LINE));

        // quick preset chips
        let mut pick_preset: Option<&'static str> = None;
        mu.label(RichText::new("Quick presets").font(theme::body(12.0)).color(MUTED));
        mu.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (name, code) in PRESETS {
                if ui::chip(ui, name, false).clicked() {
                    pick_preset = Some(code);
                }
            }
        });

        let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == ed.layer) else {
            close = true;
            return;
        };
        let mut rows = super::layer_rows_mut(l);
        let Some((_, props)) = rows.iter_mut().find(|(n, _)| *n == ed.row) else {
            close = true;
            return;
        };

        if remove {
            for pr in props.iter_mut() {
                pr.expr = None;
            }
            close = true;
            return;
        }
        // ensure every axis has an Expr once opened
        for pr in props.iter_mut() {
            let e = pr.expr.get_or_insert_with(|| Expr::new("value"));
            if let Some(code) = pick_preset {
                e.src = code.to_owned();
                e.on = true;
            }
        }

        const AXES: [&str; 4] = ["X", "Y", "Z", "W"];
        let multi = props.len() > 1;
        egui::ScrollArea::vertical().id_salt("expr_scroll").auto_shrink(false).show(&mut mu, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            for (i, pr) in props.iter_mut().enumerate() {
                let Some(e) = pr.expr.as_mut() else { continue };
                ui.horizontal(|ui| {
                    let title = if multi { format!("Axis {}", AXES[i.min(3)]) } else { "Enabled".into() };
                    ui.label(RichText::new(title).font(theme::medium(13.0)).color(TEXT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui::toggle(ui, &mut e.on);
                    });
                });
                ui.add(
                    egui::TextEdit::multiline(&mut e.src)
                        .code_editor()
                        .font(theme::mono(13.0))
                        .desired_rows(3)
                        .desired_width(ui.available_width())
                        .hint_text("wiggle(2, 30)"),
                );
                let res = if e.on { expr::check(pr, t) } else { Ok(pr.keyed_at(t)) };
                match res {
                    Ok(v) => ui.label(RichText::new(format!("= {v:.2}")).font(theme::mono(12.0)).color(BRAND_TEXT)),
                    Err(msg) => ui.add(egui::Label::new(RichText::new(msg).font(theme::body(12.0)).color(ERR_COL)).wrap()),
                };
            }
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new("Helpers: time, value, wiggle(freq, amp), loopOut(\"cycle\"|\"pingpong\"|\"offset\"), loopIn(...), valueAtTime(t), noise(x), linear(t, t0, t1, a, b), ease(...), math.sin")
                        .font(theme::body(11.0))
                        .color(MUTED),
                )
                .wrap(),
            );
        });
    });

    if close {
        c.st.expr_edit = None;
    }
}
