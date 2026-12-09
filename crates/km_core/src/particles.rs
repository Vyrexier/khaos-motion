//! Particles layer (AE CC Particle World in spirit, Vault: 83 - Everyday Effects, Particles &
//! Transitions). No saved state: particle i is born when the running total of Birth rate passes
//! i, starts where the emitter was at that moment, and flies on with its own velocity under
//! gravity and wind, so any time can be drawn directly (scrub back and forth freely).
use crate::anim::Prop;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Look {
    /// a soft round glow
    #[default]
    Soft,
    /// a hard round dot
    Dot,
    Square,
}

impl Look {
    pub const ALL: [Look; 3] = [Look::Soft, Look::Dot, Look::Square];
    pub fn label(self) -> &'static str {
        match self {
            Look::Soft => "Soft dot",
            Look::Dot => "Dot",
            Look::Square => "Square",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Particles {
    /// particles per second
    pub birth_rate: Prop,
    /// seconds
    pub lifetime: Prop,
    /// px per second
    pub velocity: Prop,
    /// AE angle: 0° up, clockwise
    pub direction: Prop,
    /// degrees around Direction (360 = every way)
    pub spread: Prop,
    /// px per second², down
    pub gravity: Prop,
    /// px per second², right
    pub wind: Prop,
    /// px
    pub size: Prop,
    /// percent each particle's size may differ
    pub size_variation: Prop,
    pub start_opacity: Prop,
    pub end_opacity: Prop,
    /// emitter area (0 = a point), px
    pub emitter_width: Prop,
    pub emitter_height: Prop,
    pub color: [u8; 3],
    pub end_color: [u8; 3],
    #[serde(default)]
    pub look: Look,
    pub seed: u32,
}

impl Default for Particles {
    fn default() -> Self {
        let p = Prop::new;
        Particles {
            birth_rate: p(40.0),
            lifetime: p(2.0),
            velocity: p(300.0),
            direction: p(0.0),
            spread: p(60.0),
            gravity: p(200.0),
            wind: p(0.0),
            size: p(18.0),
            size_variation: p(50.0),
            start_opacity: p(100.0),
            end_opacity: p(0.0),
            emitter_width: p(0.0),
            emitter_height: p(0.0),
            color: [255, 220, 120],
            end_color: [255, 90, 40],
            look: Look::Soft,
            seed: 1,
        }
    }
}

/// One live particle: comp px, size px, linear color and opacity (straight alpha).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub pos: [f64; 2],
    pub size: f64,
    pub rgba: [f32; 4],
}

fn rnd(seed: u32, i: u64, k: u64) -> f64 {
    let mut x = (seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ i.wrapping_mul(0xBF58_476D_1CE4_E5B9) ^ k.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

fn lin(c: u8) -> f32 {
    let v = c as f32 / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// Most particles alive at once (keeps a runaway Birth rate × Lifetime drawable).
pub const MAX_ALIVE: usize = 6000;

impl Particles {
    /// The live particles at layer time `t` (seconds from the layer's start). `emitter(τ)` is
    /// where the emitter was (comp px) at layer time τ.
    pub fn at(&self, t: f64, emitter: impl Fn(f64) -> [f64; 2]) -> Vec<Particle> {
        const STEP: f64 = 1.0 / 120.0;
        let mut out = Vec::new();
        if t <= 0.0 {
            return out;
        }
        // births: walk the running total of Birth rate from the start
        let mut total = 0.0;
        let mut born: u64 = 0;
        let mut tau = 0.0;
        let mut births: Vec<(u64, f64)> = Vec::new();
        while tau < t {
            let dt = STEP.min(t - tau);
            let rate = self.birth_rate.value_at(tau).max(0.0);
            let next = total + rate * dt;
            while (born as f64) < next.floor() {
                // when inside this step the count reached born + 1
                let f = ((born + 1) as f64 - total) / (next - total).max(1e-12);
                births.push((born, tau + dt * f));
                born += 1;
            }
            total = next;
            tau += dt;
        }
        for &(i, b) in births.iter().rev() {
            if out.len() >= MAX_ALIVE {
                break;
            }
            let life = (self.lifetime.value_at(b) * (0.85 + 0.3 * rnd(self.seed, i, 1))).max(1e-3);
            let age = t - b;
            if age > life {
                continue;
            }
            let k = age / life;
            let angle = (self.direction.value_at(b) + (rnd(self.seed, i, 2) - 0.5) * self.spread.value_at(b)).to_radians();
            let speed = self.velocity.value_at(b) * (0.8 + 0.4 * rnd(self.seed, i, 3));
            let v = [angle.sin() * speed, -angle.cos() * speed];
            let e = emitter(b);
            let start = [e[0] + (rnd(self.seed, i, 4) - 0.5) * self.emitter_width.value_at(b), e[1] + (rnd(self.seed, i, 5) - 0.5) * self.emitter_height.value_at(b)];
            let (g, w) = (self.gravity.value_at(b), self.wind.value_at(b));
            let pos = [start[0] + v[0] * age + 0.5 * w * age * age, start[1] + v[1] * age + 0.5 * g * age * age];
            let var = (self.size_variation.value_at(b) / 100.0).clamp(0.0, 1.0);
            let size = self.size.value_at(b).max(0.0) * (1.0 + var * (rnd(self.seed, i, 6) * 2.0 - 1.0));
            let (o0, o1) = (self.start_opacity.value_at(t) / 100.0, self.end_opacity.value_at(t) / 100.0);
            let op = (o0 + (o1 - o0) * k).clamp(0.0, 1.0) as f32;
            let kf = k as f32;
            let c = [0, 1, 2].map(|j| lin(self.color[j]) * (1.0 - kf) + lin(self.end_color[j]) * kf);
            out.push(Particle { pos, size, rgba: [c[0], c[1], c[2], op] });
        }
        out.reverse(); // oldest drawn first, newest on top
        out
    }

    /// Every keyframable number (row name, unit, prop), in the order of `props_mut`.
    pub fn props(&self) -> Vec<(String, &'static str, &Prop)> {
        let names: [(&str, &'static str); 13] = [
            ("Birth rate", " /s"),
            ("Lifetime", " s"),
            ("Velocity", " px/s"),
            ("Direction", "°"),
            ("Spread", "°"),
            ("Gravity", " px/s²"),
            ("Wind", " px/s²"),
            ("Size", " px"),
            ("Size variation", "%"),
            ("Start opacity", "%"),
            ("End opacity", "%"),
            ("Emitter width", " px"),
            ("Emitter height", " px"),
        ];
        let ps = [
            &self.birth_rate,
            &self.lifetime,
            &self.velocity,
            &self.direction,
            &self.spread,
            &self.gravity,
            &self.wind,
            &self.size,
            &self.size_variation,
            &self.start_opacity,
            &self.end_opacity,
            &self.emitter_width,
            &self.emitter_height,
        ];
        names.iter().zip(ps).map(|((n, u), p)| (n.to_string(), *u, p)).collect()
    }

    pub fn props_mut(&mut self) -> Vec<&mut Prop> {
        vec![
            &mut self.birth_rate,
            &mut self.lifetime,
            &mut self.velocity,
            &mut self.direction,
            &mut self.spread,
            &mut self.gravity,
            &mut self.wind,
            &mut self.size,
            &mut self.size_variation,
            &mut self.start_opacity,
            &mut self.end_opacity,
            &mut self.emitter_width,
            &mut self.emitter_height,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn births_age_and_scrub_the_same() {
        let p = Particles { birth_rate: Prop::new(10.0), lifetime: Prop::new(1.0), gravity: Prop::new(0.0), ..Default::default() };
        // after 0.5 s about 5 are out; after 3 s only the last ~second's worth is alive
        let a = p.at(0.5, |_| [0.0, 0.0]);
        assert!((4..=6).contains(&a.len()), "{}", a.len());
        let b = p.at(3.0, |_| [0.0, 0.0]);
        assert!((8..=12).contains(&b.len()), "{}", b.len());
        // drawing the same time twice gives the same picture (no state)
        assert_eq!(p.at(1.7, |_| [0.0, 0.0]), p.at(1.7, |_| [0.0, 0.0]));
        // straight up with no spread: every particle is above the emitter
        let up = Particles { spread: Prop::new(0.0), gravity: Prop::new(0.0), ..Default::default() };
        assert!(up.at(1.0, |_| [0.0, 0.0]).iter().all(|q| q.pos[1] < 0.0 && q.pos[0].abs() < 1e-6));
        // a moving emitter leaves particles where it was when they were born
        let trail = p.at(1.0, |tau| [tau * 1000.0, 0.0]);
        let xs: Vec<f64> = trail.iter().map(|q| q.pos[0]).collect();
        assert!(xs.iter().cloned().fold(f64::MAX, f64::min) < 300.0 && xs.iter().cloned().fold(f64::MIN, f64::max) > 700.0);
        assert_eq!(p.props().len(), Particles::default().props_mut().len());
    }
}
