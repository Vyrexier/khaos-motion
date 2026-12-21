//! Effects & presets panel: search, one-tap presets (keyframes at the playhead) and every
//! effect by category; + adds it to the picked layer.
use super::{Ctx, Out, Panel};
use crate::ui::{self, Icon};
use egui::{Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use km_core::anim::Ease;
use km_core::fx::{Effect, EffectKind};
use km_core::project::Layer;
use km_engine::theme::{self, BRAND_TEXT, MUTED, TEXT, TEXT2};
use crate::ui::LINE;

pub(super) const PRESETS: [&str; 12] = [
    "Zoom punch",
    "Spin out",
    "Whip pan",
    "Halftone flash",
    "Pop in",
    "Slide up",
    "Bounce drop",
    "Glitch hit",
    "Blur reveal",
    "Glow pulse",
    "Floating",
    "3D Flip",
];

/// Keys from the playhead on; earlier keys of the same property stay.
fn keys_at(p: &mut km_core::anim::Prop, pairs: &[(f64, f64)], ease: Ease) {
    for (t, v) in pairs {
        p.set_key(*t, *v);
        if let Some(k) = p.keys.iter_mut().find(|k| (k.t - *t).abs() < 1e-4) {
            ease.apply(k);
        }
    }
}

/// Ready-made motion presets applied from the playhead `t`.
pub(super) fn apply_preset(l: &mut Layer, k: usize, t: f64) {
    let tf = &mut l.transform;
    match k {
        0 => {
            let s = tf.scale.value_at(t);
            keys_at(&mut tf.scale, &[(t, s * 1.3), (t + 0.25, s)], Ease::EaseOut);
        }
        1 => {
            let (r, s) = (tf.rotation.value_at(t), tf.scale.value_at(t));
            keys_at(&mut tf.rotation, &[(t, r), (t + 0.35, r - 360.0)], Ease::EaseIn);
            keys_at(&mut tf.scale, &[(t, s), (t + 0.35, 0.0)], Ease::EaseIn);
        }
        2 => {
            let x = tf.x.value_at(t);
            keys_at(&mut tf.x, &[(t, x), (t + 0.2, x + 1600.0)], Ease::EaseIn);
            let mut blur = Effect::new(EffectKind::DirectionalBlur);
            if let Some(amount) = blur.params.get_mut(1) {
                keys_at(amount, &[(t, 0.0), (t + 0.2, 120.0)], Ease::EaseIn);
            }
            l.effects.push(blur);
        }
        3 => {
            let fx = Effect::new(EffectKind::Halftone);
            l.effects.push(fx);
            let o = l.transform.opacity.value_at(t);
            keys_at(&mut l.transform.opacity, &[(t, o), (t + 0.08, o * 0.4), (t + 0.16, o)], Ease::Linear);
        }
        4 => {
            // Pop in: overshoot scale + quick fade
            let (s, o) = (tf.scale.value_at(t), tf.opacity.value_at(t));
            keys_at(&mut tf.scale, &[(t, 0.0), (t + 0.2, s * 1.14), (t + 0.32, s)], Ease::EaseOut);
            keys_at(&mut tf.opacity, &[(t, 0.0), (t + 0.12, o)], Ease::EaseOut);
        }
        5 => {
            // Slide up: rise into place + fade
            let (y, o) = (tf.y.value_at(t), tf.opacity.value_at(t));
            keys_at(&mut tf.y, &[(t, y + 220.0), (t + 0.38, y)], Ease::EaseOut);
            keys_at(&mut tf.opacity, &[(t, 0.0), (t + 0.22, o)], Ease::EaseOut);
        }
        6 => {
            // Bounce drop: drop from above with two rebounds
            let y = tf.y.value_at(t);
            keys_at(&mut tf.y, &[(t, y - 420.0), (t + 0.26, y)], Ease::EaseIn);
            keys_at(&mut tf.y, &[(t + 0.38, y - 95.0), (t + 0.5, y), (t + 0.58, y - 28.0), (t + 0.66, y)], Ease::Easy);
        }
        7 => {
            // Glitch hit: burst of glitch + shake that quickly decays
            let mut g = Effect::new(EffectKind::Glitch);
            if let Some(a) = g.params.first_mut() {
                keys_at(a, &[(t, 90.0), (t + 0.25, 0.0)], Ease::EaseOut);
            }
            let mut sh = Effect::new(EffectKind::Shake);
            if let Some(a) = sh.params.first_mut() {
                keys_at(a, &[(t, 45.0), (t + 0.25, 0.0)], Ease::EaseOut);
            }
            l.effects.push(g);
            l.effects.push(sh);
        }
        8 => {
            // Blur reveal: focus in from heavy blur + opacity
            let o = tf.opacity.value_at(t);
            keys_at(&mut tf.opacity, &[(t, 0.0), (t + 0.35, o)], Ease::EaseOut);
            let mut b = Effect::new(EffectKind::Blur);
            if let Some(r) = b.params.first_mut() {
                keys_at(r, &[(t, 80.0), (t + 0.4, 0.0)], Ease::EaseOut);
            }
            l.effects.push(b);
        }
        9 => {
            // Glow pulse: soft luminous hit
            let mut g = Effect::new(EffectKind::Glow);
            if let Some(intensity) = g.params.get_mut(2) {
                keys_at(intensity, &[(t, 0.0), (t + 0.14, 3.2), (t + 0.45, 0.4)], Ease::Easy);
            }
            l.effects.push(g);
        }
        10 => {
            // Floating: smooth organic Luau wiggle expressions
            tf.x.expr = Some(km_core::expr::Expr::new("wiggle(1.2, 24)"));
            tf.y.expr = Some(km_core::expr::Expr::new("wiggle(1.5, 30)"));
            tf.rotation.expr = Some(km_core::expr::Expr::new("wiggle(0.9, 4)"));
        }
        _ => {
            // 3D Flip: turn layer 3D and flip in around Y
            let o = tf.opacity.value_at(t);
            keys_at(&mut tf.opacity, &[(t, 0.0), (t + 0.16, o)], Ease::EaseOut);
            let th = l.three.get_or_insert_with(km_core::project::Three::new);
            let ry = th.rot_y.value_at(t);
            keys_at(&mut th.rot_y, &[(t, ry - 90.0), (t + 0.42, ry)], Ease::EaseOut);
        }
    }
}

/// The first words of an effect's description, cut to `n` characters.
fn short_about(s: &str, n: usize) -> String {
    let first = s.split(['.', '(']).next().unwrap_or(s).trim();
    if first.chars().count() <= n { first.to_owned() } else { format!("{}…", first.chars().take(n - 1).collect::<String>().trim_end()) }
}

/// Categories in the order they first appear in the effect list.
fn categories() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    for k in EffectKind::ALL {
        if !v.contains(&k.category()) {
            v.push(k.category());
        }
    }
    v
}

pub fn show(ui: &mut Ui, r: Rect, c: &mut Ctx) {
    ui.painter().rect_filled(r, 0.0, crate::ui::BG);
    let sel_name = c.st.selected.and_then(|id| c.project.comp().layers.iter().find(|l| l.id == id)).map(|l| l.name.clone());
    let mut add: Option<EffectKind> = None;
    let mut preset: Option<usize> = None;
    egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 14, top: 10, bottom: 6 }).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui::search_field(ui, &mut c.st.fx_search, "Search effects", 40.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new("Presets").font(theme::body(12.0)).color(MUTED));
            egui::ScrollArea::horizontal().id_salt("presets").show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (k, name) in PRESETS.iter().enumerate() {
                        let resp = ui::chip(ui, name, false);
                        if super::held(ui, &resp) && c.st.dnd.is_none() {
                            super::start_drag(c.st, super::DragItem::Preset(k), name, ui.ctx());
                        } else if resp.clicked() {
                            preset = Some(k);
                        }
                    }
                });
            });
        });
        let hint = match &sel_name {
            Some(n) => format!("Hold & drag any effect onto a layer, or tap to add to {n}"),
            None => "Hold & drag any effect directly onto a layer in the Timeline or Preview".into(),
        };
        ui.add(egui::Label::new(RichText::new(hint).font(theme::body(11.5)).color(MUTED)).wrap());
    });
    let q = c.st.fx_search.trim().to_lowercase();
    egui::ScrollArea::vertical().id_salt("fx_list").auto_shrink(false).scroll([false, c.st.dnd.is_none()]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        for cat in categories() {
            let kinds: Vec<EffectKind> = EffectKind::ALL.into_iter().filter(|k| k.category() == cat && (q.is_empty() || k.name().to_lowercase().contains(&q))).collect();
            if kinds.is_empty() {
                continue;
            }
            let open = !q.is_empty() || c.st.is_open(cat);
            let (hr, hresp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
            ui::icon(ui.painter(), Rect::from_center_size(pos2(hr.min.x + 20.0, hr.center().y), vec2(14.0, 14.0)), if open { Icon::Chevron } else { Icon::ChevronRight }, TEXT2);
            ui.painter().text(pos2(hr.min.x + 34.0, hr.center().y), egui::Align2::LEFT_CENTER, cat, theme::body(13.0), TEXT2);
            if hresp.clicked() {
                c.st.flip(cat);
            }
            if !open {
                continue;
            }
            let thumbs = ui.ctx().data(|d| d.get_temp::<std::sync::Arc<std::collections::HashMap<&'static str, egui::TextureHandle>>>(egui::Id::unique(super::FX_THUMBS)));
            for k in kinds {
                let (row, resp) = ui.allocate_exact_size(vec2(w, 60.0), Sense::click());
                let grip_r = Rect::from_min_size(pos2(row.min.x + 8.0, row.min.y), vec2(30.0, row.height()));
                let gresp = ui.interact(grip_r, ui.scope_id().with(("fx_grip", k.name())), Sense::drag());
                let p = ui.painter();
                if resp.is_pointer_button_down_on() || gresp.is_pointer_button_down_on() {
                    p.rect_filled(row, 0.0, crate::ui::SELECTED);
                }
                ui::icon(p, Rect::from_center_size(grip_r.center(), vec2(15.0, 15.0)), Icon::Grip, MUTED);
                // what it does, on our sample scene (sound effects: a speaker)
                let pic = Rect::from_min_size(pos2(row.min.x + 40.0, row.center().y - 24.0), vec2(64.0, 48.0));
                match thumbs.as_ref().and_then(|m| m.get(k.name())) {
                    Some(tex) => {
                        p.image(tex.id(), pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
                    }
                    None => {
                        p.rect_filled(pic, 4.0, crate::ui::RAISED);
                        if k.is_audio() {
                            ui::icon(p, Rect::from_center_size(pic.center(), vec2(22.0, 22.0)), Icon::Speaker, TEXT2);
                        }
                    }
                }
                p.rect_stroke(pic, 4.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
                p.text(pos2(pic.max.x + 12.0, row.center().y - 8.0), egui::Align2::LEFT_CENTER, k.name(), theme::body(14.0), TEXT);
                p.text(pos2(pic.max.x + 12.0, row.center().y + 10.0), egui::Align2::LEFT_CENTER, short_about(k.about(), 34), theme::body(11.0), MUTED);
                ui::icon(p, Rect::from_center_size(pos2(row.max.x - 26.0, row.center().y), vec2(18.0, 18.0)), Icon::Plus, if sel_name.is_some() { BRAND_TEXT } else { MUTED });
                // drag from the left grip immediately OR hold briefly anywhere on the row to lift & drop onto any layer
                if (gresp.drag_started() || super::held(ui, &resp)) && c.st.dnd.is_none() {
                    super::start_drag(c.st, super::DragItem::Effect(k), k.name(), ui.ctx());
                } else if resp.clicked() {
                    add = Some(k);
                }
                resp.on_hover_text(k.about());
            }
        }
        ui.add_space(20.0);
    });
    let t = c.t;
    let target = c.st.selected.and_then(|id| c.project.comp_mut().layers.iter_mut().find(|l| l.id == id));
    match (target, add, preset) {
        (Some(l), Some(k), _) => {
            l.effects.push(Effect::new(k));
            let eid = l.effects.last().map(|e| e.id).unwrap_or_default();
            let key = format!("fx.{eid}");
            if !c.st.is_open(&key) {
                c.st.flip(&key);
            }
            c.st.scroll_to_fx = Some(eid);
            *c.out = Out::Toast(format!("{} added to {}", k.name(), l.name));
            if !c.st.expanded.contains(&l.id) {
                c.st.expanded.push(l.id);
            }
            super::open_panel(c.st, Panel::Properties);
        }
        (Some(l), None, Some(k)) => {
            apply_preset(l, k, t);
            *c.out = Out::Toast(format!("{} at {}", PRESETS[k], crate::timecode(t, c.project.comp().fps)));
        }
        (None, Some(_), _) | (None, None, Some(_)) => *c.out = Out::Toast("Pick a layer first: tap it in the viewer".into()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use km_core::project::{Comp, LayerKind};

    #[test]
    fn presets_add_keys_from_the_playhead() {
        for (k, name) in PRESETS.iter().enumerate() {
            let mut c = Comp::new("c", 1080, 1920, 30.0, 4.0);
            let id = c.add_layer(LayerKind::Solid { color: [1, 2, 3], width: 10, height: 10 }, "s");
            let l = c.layers.iter_mut().find(|l| l.id == id).expect("layer");
            apply_preset(l, k, 1.0);
            let changed = super::super::layer_rows(l).iter().any(|(_, ps)| ps.iter().any(|p| p.animated() || p.expr.is_some())) || !l.effects.is_empty();
            assert!(changed, "preset {k} ({name}) had no effect");
        }
        assert!(!categories().is_empty());
    }
}
