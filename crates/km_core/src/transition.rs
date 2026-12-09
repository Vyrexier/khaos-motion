//! Ready-made transitions (Effects & Presets › Transitions, Vault: 83): a few keyframes of the
//! transform and effects at the start (In) or end (Out) of a layer. Plain keys and effects, so
//! every value stays editable afterwards.
use crate::anim::{Ease, Prop};
use crate::fx::{Effect, EffectKind, slots};
use crate::project::Layer;

pub const STYLES: [&str; 8] = ["Zoom punch", "Whip", "Spin", "Blur", "Flash", "Glitch", "Swirl", "Pixel"];

/// Keys `strong` → `calm` over a → b (In), or `calm` → `strong` (Out); fast at the cut.
fn keys(p: &mut Prop, a: f64, b: f64, strong: f64, calm: f64, out: bool) {
    let (va, vb) = if out { (calm, strong) } else { (strong, calm) };
    p.set_key(a, va);
    p.set_key(b, vb);
    for k in p.keys.iter_mut().filter(|k| (k.t - a).abs() < 1e-4 || (k.t - b).abs() < 1e-4) {
        // In settles (eases out of the cut); Out speeds up into it
        if out { Ease::EaseIn } else { Ease::EaseOut }.apply(k);
    }
}

fn effect(layer: &mut Layer, kind: EffectKind, set: &[(usize, f64)]) -> usize {
    let mut e = Effect::new(kind);
    for &(i, v) in set {
        e.params[slots(kind, i).start] = Prop::new(v);
    }
    layer.effects.push(e);
    layer.effects.len() - 1
}

fn effect_keys(layer: &mut Layer, fx: usize, param: usize, a: f64, b: f64, strong: f64, calm: f64, out: bool) {
    let kind = layer.effects[fx].kind;
    let p = &mut layer.effects[fx].params[slots(kind, param).start];
    keys(p, a, b, strong, calm, out);
}

/// Put transition `style` (index into `STYLES`) on the layer's start (`out` = false) or end.
/// `width` / `height`: the comp's size (for slides and swirls).
pub fn apply(layer: &mut Layer, style: usize, out: bool, fps: f64, width: f64, height: f64) {
    let d = if style == 4 { 0.2 } else { 0.3 };
    let last = layer.end - 1.0 / fps.max(1.0);
    let (a, b) = if out { ((last - d).max(layer.start), last) } else { (layer.start, (layer.start + d).min(last)) };
    let tr = &mut layer.transform;
    match style {
        0 => {
            let s = tr.scale.value_at(if out { a } else { b });
            keys(&mut tr.scale, a, b, s * 1.35, s, out);
            let fx = effect(layer, EffectKind::ZoomBlur, &[(0, 0.0)]);
            effect_keys(layer, fx, 0, a, b, 45.0, 0.0, out);
        }
        1 => {
            let x = tr.x.value_at(if out { a } else { b });
            keys(&mut tr.x, a, b, if out { x + width } else { x - width }, x, out);
            let fx = effect(layer, EffectKind::DirectionalBlur, &[(0, 90.0), (1, 0.0)]);
            effect_keys(layer, fx, 1, a, b, 260.0, 0.0, out);
        }
        2 => {
            let r = tr.rotation.value_at(if out { a } else { b });
            keys(&mut tr.rotation, a, b, if out { r + 180.0 } else { r - 180.0 }, r, out);
            let fx = effect(layer, EffectKind::RadialBlur, &[(0, 0.0)]);
            effect_keys(layer, fx, 0, a, b, 50.0, 0.0, out);
        }
        3 => {
            let o = tr.opacity.value_at(if out { a } else { b });
            keys(&mut tr.opacity, a, b, 0.0, o, out);
            let fx = effect(layer, EffectKind::Blur, &[(0, 0.0)]);
            effect_keys(layer, fx, 0, a, b, 60.0, 0.0, out);
        }
        4 => {
            let fx = effect(layer, EffectKind::Color, &[(0, 0.0)]);
            effect_keys(layer, fx, 0, a, b, 4.0, 0.0, out);
        }
        5 => {
            let fx = effect(layer, EffectKind::Glitch, &[(0, 0.0), (3, 0.0)]);
            effect_keys(layer, fx, 0, a, b, 320.0, 0.0, out);
            effect_keys(layer, fx, 3, a, b, 60.0, 0.0, out);
        }
        6 => {
            let fx = effect(layer, EffectKind::Swirl, &[(0, 0.0), (1, (width * width + height * height).sqrt() / 2.0)]);
            effect_keys(layer, fx, 0, a, b, 360.0, 0.0, out);
        }
        _ => {
            let fx = effect(layer, EffectKind::Pixelate, &[(0, 1.0)]);
            effect_keys(layer, fx, 0, a, b, 90.0, 1.0, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Comp, LayerKind};

    #[test]
    fn in_and_out_key_the_ends() {
        let mut c = Comp::new("c", 1080, 1920, 30.0, 4.0);
        let id = c.add_layer(LayerKind::Null, "n");
        let l = c.layers.iter_mut().find(|l| l.id == id).unwrap();
        apply(l, 0, false, 30.0, 1080.0, 1920.0);
        apply(l, 1, true, 30.0, 1080.0, 1920.0);
        // Zoom punch In: big at the start, normal 0.3 s later; Whip Out: slides away by the end
        assert!((l.transform.scale.value_at(0.0) - 135.0).abs() < 1e-6 && (l.transform.scale.value_at(0.3) - 100.0).abs() < 1e-6);
        let last = 4.0 - 1.0 / 30.0;
        assert!((l.transform.x.value_at(last) - (540.0 + 1080.0)).abs() < 1e-6 && (l.transform.x.value_at(last - 0.3) - 540.0).abs() < 1e-6);
        assert_eq!(l.effects.len(), 2);
        assert_eq!(l.effects[0].value(0, 0.0), 45.0);
        assert_eq!(l.effects[0].value(0, 1.0), 0.0);
    }
}
