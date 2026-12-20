//! Effects & presets panel: search, one-tap presets (keyframes at the playhead) and every
//! effect by category; + adds it to the picked layer.
use super::{Ctx, Out, Panel};
use crate::ui::{self, Icon};
use egui::{Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use km_core::anim::Ease;
use km_core::fx::{Effect, EffectKind};
use km_core::project::Layer;
use km_engine::theme::{self, BRAND_TEXT, LINE, MUTED, TEXT, TEXT2};

pub(super) const PRESETS: [&str; 4] = ["Zoom punch", "Spin out", "Whip pan", "Halftone flash"];

/// Keys from the playhead on; earlier keys of the same property stay.
fn keys_at(p: &mut km_core::anim::Prop, pairs: &[(f64, f64)], ease: Ease) {
    for (t, v) in pairs {
        p.set_key(*t, *v);
        if let Some(k) = p.keys.iter_mut().find(|k| (k.t - *t).abs() < 1e-4) {
            ease.apply(k);
        }
    }
}

/// The skill's snap curves in miniature: a hit that settles, a spin away, a fast pan.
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
        _ => {
            let fx = Effect::new(EffectKind::Halftone);
            l.effects.push(fx);
            let o = l.transform.opacity.value_at(t);
            keys_at(&mut l.transform.opacity, &[(t, o), (t + 0.08, o * 0.4), (t + 0.16, o)], Ease::Linear);
        }
    }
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
    ui.painter().rect_filled(r, 0.0, theme::BG);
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
            Some(n) => format!("Tap + to add to {n}"),
            None => "Hold an effect and drag it onto a layer, or pick a layer and tap +".into(),
        };
        ui.add(egui::Label::new(RichText::new(hint).font(theme::body(12.0)).color(MUTED)).wrap());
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
            for k in kinds {
                let (row, resp) = ui.allocate_exact_size(vec2(w, 42.0), Sense::click());
                let p = ui.painter();
                if resp.is_pointer_button_down_on() {
                    p.rect_filled(row, 0.0, theme::SELECTED);
                }
                let badge = Rect::from_center_size(pos2(row.min.x + 46.0, row.center().y), vec2(22.0, 16.0));
                p.rect_stroke(badge, 4.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
                p.text(badge.center(), egui::Align2::CENTER_CENTER, "fx", theme::mono(10.0), TEXT2);
                p.text(pos2(row.min.x + 66.0, row.center().y), egui::Align2::LEFT_CENTER, k.name(), theme::body(14.0), TEXT);
                ui::icon(p, Rect::from_center_size(pos2(row.max.x - 26.0, row.center().y), vec2(18.0, 18.0)), Icon::Plus, if sel_name.is_some() { BRAND_TEXT } else { MUTED });
                // hold it: it lifts out of the list and follows the finger to a layer
                if super::held(ui, &resp) && c.st.dnd.is_none() {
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
            let key = format!("fx.{}", l.effects.last().map(|e| e.id).unwrap_or_default());
            if !c.st.is_open(&key) {
                c.st.flip(&key);
            }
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
        let mut c = Comp::new("c", 1080, 1920, 30.0, 4.0);
        let id = c.add_layer(LayerKind::Solid { color: [1, 2, 3], width: 10, height: 10 }, "s");
        let l = c.layers.iter_mut().find(|l| l.id == id).expect("layer");
        apply_preset(l, 0, 1.0);
        assert_eq!(l.transform.scale.keys.len(), 2);
        assert!((l.transform.scale.value_at(1.25) - 100.0).abs() < 1e-6);
        apply_preset(l, 2, 2.0);
        assert_eq!(l.effects.len(), 1);
        assert!(!categories().is_empty());
    }
}
