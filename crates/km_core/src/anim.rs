//! Keyframes and bezier easing (the value graph).
//! Handles are normalized 0..1 inside their segment (like CSS cubic-bezier), so changing a key's
//! value keeps the curve shape. `y` may leave 0..1 for overshoot.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Handle {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub t: f64,
    pub v: f64,
    /// out-handle, used by the segment that leaves this key
    pub o: Handle,
    /// in-handle, used by the segment that arrives at this key
    pub i: Handle,
    #[serde(default)]
    pub hold: bool,
    /// being dragged in the timeline right now (a dropped key replaces any key where it lands)
    #[serde(skip)]
    pub moving: bool,
}

impl Key {
    pub fn new(t: f64, v: f64) -> Self {
        let mut k = Key { t, v, o: Handle { x: 0.0, y: 0.0 }, i: Handle { x: 0.0, y: 0.0 }, hold: false, moving: false };
        Ease::Linear.apply(&mut k);
        k
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ease {
    Linear,
    Easy,
    EaseIn,
    EaseOut,
    Hold,
}

impl Ease {
    pub fn apply(self, k: &mut Key) {
        k.hold = self == Ease::Hold;
        match self {
            Ease::Linear => {
                k.o = Handle { x: 1.0 / 3.0, y: 1.0 / 3.0 };
                k.i = Handle { x: 2.0 / 3.0, y: 2.0 / 3.0 };
            }
            Ease::Easy => {
                k.o = Handle { x: 0.33, y: 0.0 };
                k.i = Handle { x: 0.67, y: 1.0 };
            }
            Ease::EaseIn => k.i = Handle { x: 0.67, y: 1.0 },
            Ease::EaseOut => k.o = Handle { x: 0.33, y: 0.0 },
            Ease::Hold => {}
        }
    }
}

/// An animatable number: a static value until it has keys (AE stopwatch rule).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Prop {
    pub v: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<Key>,
    /// AE expression (Luau) run on top of the keyed value
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expr: Option<crate::expr::Expr>,
}

fn bez(a: f64, b: f64, t: f64) -> f64 {
    let u = 1.0 - t;
    3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
}

/// The time axis must stay monotonic, so x handles are clamped to 0..1; bisection is then exact.
fn solve_t(x: f64, x1: f64, x2: f64) -> f64 {
    let (x1, x2) = (x1.clamp(0.0, 1.0), x2.clamp(0.0, 1.0));
    let (mut lo, mut hi, mut t) = (0.0, 1.0, x);
    for _ in 0..40 {
        let cx = bez(x1, x2, t);
        if (cx - x).abs() < 1e-7 {
            break;
        }
        if cx < x { lo = t } else { hi = t }
        t = (lo + hi) / 2.0;
    }
    t
}

/// Eased 0..1 progress of segment a -> b at normalized time x.
pub fn seg_ease(a: &Key, b: &Key, x: f64) -> f64 {
    if a.hold { 0.0 } else { bez(a.o.y, b.i.y, solve_t(x, a.o.x, b.i.x)) }
}

const SAME_TIME: f64 = 1e-4;

impl Prop {
    pub fn new(v: f64) -> Self {
        Prop { v, keys: Vec::new(), expr: None }
    }

    /// Changes over time: keyframed, or driven by an expression.
    pub fn animated(&self) -> bool {
        !self.keys.is_empty() || self.expr.as_ref().is_some_and(|e| e.on)
    }

    pub fn value_at(&self, t: f64) -> f64 {
        let keyed = self.keyed_at(t);
        if self.expr.is_some() { crate::expr::eval(self, t, keyed) } else { keyed }
    }

    /// The value from the keyframes alone (what `value` is inside an expression).
    pub fn keyed_at(&self, t: f64) -> f64 {
        let k = &self.keys;
        let (Some(first), Some(last)) = (k.first(), k.last()) else { return self.v };
        if t <= first.t {
            return first.v;
        }
        if t >= last.t {
            return last.v;
        }
        let j = k.iter().position(|key| key.t >= t).unwrap_or(k.len() - 1);
        let (a, b) = (&k[j - 1], &k[j]);
        a.v + (b.v - a.v) * seg_ease(a, b, (t - a.t) / (b.t - a.t))
    }

    /// No keys: edit the static value. Keys exist: add or update a key at t.
    pub fn set_at(&mut self, t: f64, v: f64) {
        if self.keys.is_empty() {
            self.v = v;
        } else if let Some(k) = self.keys.iter_mut().find(|k| (k.t - t).abs() < SAME_TIME) {
            k.v = v;
        } else {
            self.keys.push(Key::new(t, v));
            self.sort_keys();
        }
    }

    /// Put a keyframe at `t` (updating one already there), even on a static value.
    pub fn set_key(&mut self, t: f64, v: f64) {
        if self.keys.is_empty() {
            self.v = v;
        }
        match self.keys.iter_mut().find(|k| (k.t - t).abs() < SAME_TIME) {
            Some(k) => k.v = v,
            None => {
                self.keys.push(Key::new(t, v));
                self.sort_keys();
            }
        }
    }

    pub fn has_key_at(&self, t: f64) -> bool {
        self.keys.iter().any(|k| (k.t - t).abs() < SAME_TIME)
    }

    pub fn toggle_key(&mut self, t: f64) {
        let v = self.keyed_at(t);
        if let Some(i) = self.keys.iter().position(|k| (k.t - t).abs() < SAME_TIME) {
            self.keys.remove(i);
            if self.keys.is_empty() {
                self.v = v; // removing the last key keeps the value it showed
            }
        } else {
            self.keys.push(Key::new(t, v));
            self.sort_keys();
        }
    }

    pub fn sort_keys(&mut self) {
        self.keys.sort_by(|a, b| a.t.total_cmp(&b.t));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-3, "{a} != {b}");
    }

    #[test]
    fn static_and_linear() {
        let mut p = Prop::new(5.0);
        assert_eq!(p.value_at(3.0), 5.0);
        p.set_at(1.0, 7.0);
        assert_eq!(p.v, 7.0);
        p.keys = vec![Key::new(0.0, 0.0), Key::new(1.0, 100.0)];
        close(p.value_at(0.5), 50.0);
        close(p.value_at(-1.0), 0.0);
        close(p.value_at(9.0), 100.0);
    }

    #[test]
    fn easing_overshoot_hold() {
        let mut p = Prop::new(0.0);
        p.keys = vec![Key::new(0.0, 0.0), Key::new(1.0, 100.0)];
        Ease::Easy.apply(&mut p.keys[0]);
        Ease::Easy.apply(&mut p.keys[1]);
        close(p.value_at(0.5), 50.0);
        assert!(p.value_at(0.1) < 10.0 && p.value_at(0.9) > 90.0);
        p.keys[0].o = Handle { x: 0.3, y: 1.6 };
        assert!([0.3, 0.4, 0.5, 0.6].iter().any(|&t| p.value_at(t) > 100.0));
        Ease::Hold.apply(&mut p.keys[0]);
        close(p.value_at(0.99), 0.0);
    }

    #[test]
    fn auto_key_and_toggle() {
        let mut p = Prop::new(0.0);
        p.keys = vec![Key::new(0.0, 0.0), Key::new(1.0, 100.0)];
        p.set_at(0.5, 42.0);
        assert_eq!(p.keys.len(), 3);
        assert_eq!(p.keys[1].t, 0.5);
        p.toggle_key(0.5);
        assert_eq!(p.keys.len(), 2);
        let mut q = Prop::new(0.0);
        q.keys = vec![Key::new(2.0, 9.0)];
        q.toggle_key(2.0);
        assert_eq!(q.v, 9.0);
    }
}
