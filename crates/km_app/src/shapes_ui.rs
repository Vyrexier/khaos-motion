//! Properties of a shape layer (Vault: 82 - Shape, Adjustment & Motion Paths): its shapes with
//! fill and stroke, and the layer-wide Wiggle / Offset / Trim Paths / Repeater. Numbers edit the
//! value at the playhead (a key there once the prop is animated; the stopwatches are the
//! timeline rows).
use crate::theme::{self, MUTED, TEXT2};
use crate::widgets::{self, hot_value};
use egui::RichText;
use km_core::anim::Prop;
use km_core::path::Mask;
use km_core::shape::{Cap, Fill, Geom, Item, Join, Repeater, Stroke, Trim, Vector, Wiggle};
use uuid::Uuid;

fn num(ui: &mut egui::Ui, salt: (&str, Uuid, usize), label: &str, p: &mut Prop, t: f64, speed: f64, decimals: usize, unit: &str) {
    ui.label(RichText::new(label).font(theme::body(12.0)).color(TEXT2));
    let mut v = p.value_at(t);
    if hot_value(ui, salt, &mut v, speed, decimals, unit) {
        p.set_at(t, v);
    }
}

/// The shape layer's panel. `masks` are offered as paths (drawn with the Pen on this layer).
pub fn panel(ui: &mut egui::Ui, v: &mut Vector, masks: &mut Vec<Mask>, id: Uuid, t: f64) {
    widgets::header(ui, "Shape layer");
    ui.horizontal_wrapped(|ui| {
        let n = v.items.len();
        let color = [0x1C, 0x4F, 0xFD];
        if ui.button("+ Rectangle").clicked() {
            v.items.push(Item::new(Item::rect(400.0, 300.0), color));
        }
        if ui.button("+ Ellipse").clicked() {
            v.items.push(Item::new(Item::ellipse(360.0, 360.0), color));
        }
        if ui.button("+ Star").clicked() {
            v.items.push(Item::new(Item::star(220.0), color));
        }
        if ui.button("+ Polygon").clicked() {
            v.items.push(Item::new(Item::polygon(200.0), color));
        }
        if !masks.is_empty() && ui.button("Masks → paths").on_hover_text("Turn this layer's Pen masks into shapes (stroke on, no fill for open paths)").clicked() {
            for m in masks.drain(..) {
                let mut it = Item::new(Geom::Path { path: m.path.clone() }, color);
                it.name = m.name;
                if !m.path.closed {
                    it.fill = None;
                }
                it.stroke = Some(Stroke { color: [255, 255, 255], width: Prop::new(8.0), opacity: Prop::new(100.0), cap: Cap::Round, join: Join::Round });
                v.items.push(it);
            }
        }
        if v.items.len() > n {
            let k = v.items.len();
            v.items[k - 1].name = format!("{} {k}", v.items[k - 1].geom.label());
        }
    });
    if v.items.is_empty() {
        ui.label(RichText::new("Add a shape, or draw with the Pen on this layer and turn the masks into paths").font(theme::body(11.0)).color(MUTED));
    }
    let mut remove = None;
    for (k, it) in v.items.iter_mut().enumerate() {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&it.name).font(theme::medium(12.0)));
            if ui.small_button("✕").on_hover_text("Remove this shape").clicked() {
                remove = Some(k);
            }
        });
        egui::Grid::new(("shape_item", id, k)).num_columns(4).spacing([8.0, 4.0]).show(ui, |ui| {
            match &mut it.geom {
                Geom::Rect { size, round } => {
                    let [w, h] = size;
                    num(ui, ("sw", id, k), "Width", w, t, 1.0, 0, " px");
                    num(ui, ("sh", id, k), "Height", h, t, 1.0, 0, " px");
                    ui.end_row();
                    num(ui, ("sr", id, k), "Round", round, t, 0.5, 0, " px");
                    ui.end_row();
                }
                Geom::Ellipse { size } => {
                    let [w, h] = size;
                    num(ui, ("ew", id, k), "Width", w, t, 1.0, 0, " px");
                    num(ui, ("eh", id, k), "Height", h, t, 1.0, 0, " px");
                    ui.end_row();
                }
                Geom::Star { points, outer, inner } => {
                    num(ui, ("sp", id, k), "Points", points, t, 0.05, 0, "");
                    num(ui, ("so", id, k), "Outer", outer, t, 1.0, 0, " px");
                    ui.end_row();
                    num(ui, ("si", id, k), "Inner", inner, t, 1.0, 0, " px");
                    ui.end_row();
                }
                Geom::Polygon { points, radius } => {
                    num(ui, ("pp", id, k), "Points", points, t, 0.05, 0, "");
                    num(ui, ("pr", id, k), "Radius", radius, t, 1.0, 0, " px");
                    ui.end_row();
                }
                Geom::Path { .. } => {}
            }
            let [ox, oy] = &mut it.offset;
            num(ui, ("ox", id, k), "X", ox, t, 1.0, 0, " px");
            num(ui, ("oy", id, k), "Y", oy, t, 1.0, 0, " px");
            ui.end_row();
            num(ui, ("or", id, k), "Rotation", &mut it.rotation, t, 0.5, 1, "°");
            ui.end_row();
        });
        // fill
        ui.horizontal(|ui| {
            let mut on = it.fill.is_some();
            if ui.checkbox(&mut on, RichText::new("Fill").font(theme::body(12.0))).changed() {
                it.fill = on.then(|| Fill { color: [0x1C, 0x4F, 0xFD], opacity: Prop::new(100.0) });
            }
            if let Some(f) = &mut it.fill {
                widgets::color_button(ui, ("fill_color", id, k), &mut f.color);
                num(ui, ("fo", id, k), "", &mut f.opacity, t, 0.5, 0, "%");
            }
        });
        // stroke
        ui.horizontal(|ui| {
            let mut on = it.stroke.is_some();
            if ui.checkbox(&mut on, RichText::new("Stroke").font(theme::body(12.0))).changed() {
                it.stroke = on.then(|| Stroke { color: [255, 255, 255], width: Prop::new(8.0), opacity: Prop::new(100.0), cap: Cap::Round, join: Join::Round });
            }
            if let Some(s) = &mut it.stroke {
                widgets::color_button(ui, ("stroke_color", id, k), &mut s.color);
                num(ui, ("sw2", id, k), "", &mut s.width, t, 0.2, 1, " px");
                num(ui, ("so2", id, k), "", &mut s.opacity, t, 0.5, 0, "%");
            }
        });
        if let Some(s) = &mut it.stroke {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Ends").font(theme::body(12.0)).color(TEXT2));
                egui::ComboBox::from_id_salt(("cap", id, k)).selected_text(format!("{:?}", s.cap)).width(70.0).show_ui(ui, |ui| {
                    for c in [Cap::Butt, Cap::Round, Cap::Square] {
                        ui.selectable_value(&mut s.cap, c, format!("{c:?}"));
                    }
                });
                ui.label(RichText::new("Corners").font(theme::body(12.0)).color(TEXT2));
                egui::ComboBox::from_id_salt(("join", id, k)).selected_text(format!("{:?}", s.join)).width(70.0).show_ui(ui, |ui| {
                    for j in [Join::Miter, Join::Round, Join::Bevel] {
                        ui.selectable_value(&mut s.join, j, format!("{j:?}"));
                    }
                });
            });
        }
    }
    if let Some(k) = remove {
        v.items.remove(k);
    }

    // layer-wide modifiers, in the order they apply
    ui.add_space(8.0);
    widgets::header(ui, "Modifiers");
    ui.horizontal_wrapped(|ui| {
        let mut w = v.wiggle.is_some();
        if ui.checkbox(&mut w, "Wiggle Paths").changed() {
            v.wiggle = w.then(Wiggle::new);
        }
        let mut o = v.offset.is_some();
        if ui.checkbox(&mut o, "Offset Paths").changed() {
            v.offset = o.then(|| Prop::new(10.0));
        }
        let mut tr = v.trim.is_some();
        if ui.checkbox(&mut tr, "Trim Paths").changed() {
            v.trim = tr.then(Trim::new);
        }
        let mut r = v.repeater.is_some();
        if ui.checkbox(&mut r, "Repeater").changed() {
            v.repeater = r.then(Repeater::new);
        }
    });
    egui::Grid::new(("shape_mods", id)).num_columns(4).spacing([8.0, 4.0]).show(ui, |ui| {
        if let Some(w) = &mut v.wiggle {
            num(ui, ("wsize", id, 0), "Wiggle", &mut w.size, t, 0.2, 1, " px");
            num(ui, ("wdet", id, 0), "Detail", &mut w.detail, t, 0.05, 1, "");
            ui.end_row();
            num(ui, ("wspd", id, 0), "Speed", &mut w.speed, t, 0.05, 2, " /s");
            ui.end_row();
        }
        if let Some(o) = &mut v.offset {
            num(ui, ("off", id, 0), "Offset", o, t, 0.2, 1, " px");
            ui.end_row();
        }
        if let Some(tr) = &mut v.trim {
            num(ui, ("ts", id, 0), "Start", &mut tr.start, t, 0.2, 1, "%");
            num(ui, ("te", id, 0), "End", &mut tr.end, t, 0.2, 1, "%");
            ui.end_row();
            num(ui, ("to", id, 0), "Offset", &mut tr.offset, t, 0.5, 1, "°");
            ui.end_row();
        }
        if let Some(r) = &mut v.repeater {
            num(ui, ("rc", id, 0), "Copies", &mut r.copies, t, 0.05, 0, "");
            num(ui, ("rr", id, 0), "Rotation", &mut r.rotation, t, 0.5, 1, "°");
            ui.end_row();
            num(ui, ("rx", id, 0), "Move X", &mut r.x, t, 1.0, 0, " px");
            num(ui, ("ry", id, 0), "Move Y", &mut r.y, t, 1.0, 0, " px");
            ui.end_row();
            num(ui, ("rs", id, 0), "Scale", &mut r.scale, t, 0.2, 1, "%");
            ui.end_row();
            num(ui, ("rso", id, 0), "Start op.", &mut r.start_opacity, t, 0.5, 0, "%");
            num(ui, ("reo", id, 0), "End op.", &mut r.end_opacity, t, 0.5, 0, "%");
            ui.end_row();
        }
    });
    if v.trim.is_some() {
        ui.label(RichText::new("Keyframe Trim Paths › End from 0 to 100 % for a line that draws itself").font(theme::body(11.0)).color(MUTED));
    }
}

/// A particle layer's panel: every number (keyframes in the timeline rows), colors, look, seed.
pub fn particles_panel(ui: &mut egui::Ui, ps: &mut km_core::particles::Particles, id: Uuid, t: f64) {
    use km_core::particles::Look;
    widgets::header(ui, "Particles");
    ui.horizontal(|ui| {
        ui.label(RichText::new("Color").font(theme::body(12.0)).color(TEXT2));
        widgets::color_button(ui, ("pc0", id), &mut ps.color);
        ui.label(RichText::new("→").font(theme::body(12.0)).color(TEXT2));
        widgets::color_button(ui, ("pc1", id), &mut ps.end_color);
        egui::ComboBox::from_id_salt(("plook", id)).selected_text(ps.look.label()).width(90.0).show_ui(ui, |ui| {
            for l in Look::ALL {
                ui.selectable_value(&mut ps.look, l, l.label());
            }
        });
        ui.label(RichText::new("Seed").font(theme::body(12.0)).color(TEXT2));
        let mut s = ps.seed as f64;
        if hot_value(ui, ("pseed", id), &mut s, 0.2, 0, "") {
            ps.seed = s.clamp(0.0, 1e9) as u32;
        }
    });
    let names: Vec<(String, &'static str)> = ps.props().into_iter().map(|(n, u, _)| (n, u)).collect();
    egui::Grid::new(("particles", id)).num_columns(4).spacing([8.0, 4.0]).show(ui, |ui| {
        for (k, (p, (name, unit))) in ps.props_mut().into_iter().zip(names).enumerate() {
            num(ui, ("pp", id, k), &name, p, t, 0.5, 1, unit);
            if k % 2 == 1 {
                ui.end_row();
            }
        }
    });
    ui.label(RichText::new("They fly from the layer's position: move or keyframe the layer to trail them. Velocity 0 + Gravity < 0 rises like smoke").font(theme::body(11.0)).color(MUTED));
}
