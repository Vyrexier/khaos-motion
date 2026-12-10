//! Expressions (AE-style) written in Luau: `wiggle(2, 30)`, `value + time * 90`, `loopOut("cycle")`.
//! One sandboxed Luau VM per thread; each expression compiles once and gets its own environment.
//! A broken or runaway expression never stops a render: the property falls back to its keyed value
//! and `error()` reports why.
use crate::anim::Prop;
use mlua::{Function, Lua, Table, Value, VmState};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Expr {
    pub src: String,
    /// makes `wiggle`/`random` differ between properties that share the same text (X and Y)
    pub seed: u32,
    /// AE's `=` switch: keep the text but use the keyed value
    #[serde(default = "yes")]
    pub on: bool,
}

fn yes() -> bool {
    true
}

impl Expr {
    pub fn new(src: impl Into<String>) -> Self {
        Expr { src: src.into(), seed: rand_seed(), on: true }
    }
}

fn rand_seed() -> u32 {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    hash32(n as u32 ^ (n >> 32) as u32)
}

/// What the helpers see while one expression runs.
struct Ctx {
    time: f64,
    seed: u32,
    prop: Prop, // the keys, for loopOut/loopIn/valueAtTime (expression stripped)
}

const BUDGET: Duration = Duration::from_millis(50);

struct Vm {
    lua: Lua,
    base: Table,
    compiled: HashMap<String, Result<(Function, Table), String>>,
}

thread_local! {
    static VM: RefCell<Option<Vm>> = const { RefCell::new(None) };
    static CTX: RefCell<Option<Ctx>> = const { RefCell::new(None) };
    static STARTED: Cell<Option<Instant>> = const { Cell::new(None) };
    static ERRORS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

fn with_ctx<R>(f: impl FnOnce(&Ctx) -> R) -> mlua::Result<R> {
    CTX.with_borrow(|c| c.as_ref().map(f)).ok_or_else(|| mlua::Error::runtime("no expression is running"))
}

fn hash32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

/// -1..1, same input gives the same number
fn rnd(seed: u32, i: i64) -> f64 {
    hash32(seed ^ hash32(i as u32 ^ ((i >> 32) as u32).wrapping_mul(0x9e37_79b9))) as f64 / u32::MAX as f64 * 2.0 - 1.0
}

/// smooth 1D value noise, -1..1
fn noise(seed: u32, x: f64) -> f64 {
    let i = x.floor();
    let f = x - i;
    let s = f * f * (3.0 - 2.0 * f);
    let (a, b) = (rnd(seed, i as i64), rnd(seed, i as i64 + 1));
    a + (b - a) * s
}

/// AE wiggle: octaves of noise, each twice as fast and `amp_mult` as strong.
pub fn wiggle(seed: u32, t: f64, freq: f64, amp: f64, octaves: u32, amp_mult: f64) -> f64 {
    let (mut sum, mut a, mut f, mut norm) = (0.0, 1.0, freq, 0.0);
    for o in 0..octaves.clamp(1, 10) {
        sum += noise(seed.wrapping_add(o * 7919), t * f) * a;
        norm += a;
        a *= amp_mult;
        f *= 2.0;
    }
    sum / norm * amp
}

fn loop_time(p: &Prop, t: f64, out: bool, kind: &str) -> (f64, f64) {
    let (Some(first), Some(last)) = (p.keys.first(), p.keys.last()) else { return (t, 0.0) };
    let (a, b) = (first.t, last.t);
    let d = b - a;
    if d <= 0.0 || (out && t <= b) || (!out && t >= a) {
        return (t, 0.0);
    }
    let n = if out { ((t - a) / d).floor() } else { ((b - t) / d).floor() };
    let local = if out { a + (t - a).rem_euclid(d) } else { b - (b - t).rem_euclid(d) };
    match kind {
        "pingpong" if n as i64 % 2 == 1 => (a + b - local, 0.0),
        // continue the change of each cycle (AE "offset")
        "offset" => (local, if out { n } else { -n } * (last.v - first.v)),
        _ => (local, 0.0),
    }
}

fn new_vm() -> mlua::Result<Vm> {
    let lua = Lua::new();
    lua.set_memory_limit(32 << 20)?;
    lua.set_interrupt(|_| {
        let late = STARTED.get().is_some_and(|s| s.elapsed() > BUDGET);
        if late { Err(mlua::Error::runtime("expression took too long (endless loop?)")) } else { Ok(VmState::Continue) }
    });
    let g = lua.globals();
    g.set("wiggle", lua.create_function(|_, (freq, amp, oct, mult, at): (f64, f64, Option<u32>, Option<f64>, Option<f64>)| {
        with_ctx(|c| wiggle(c.seed, at.unwrap_or(c.time), freq, amp, oct.unwrap_or(1), mult.unwrap_or(0.5)) + c.prop.value_at(at.unwrap_or(c.time)))
    })?)?;
    // random(), random(max), random(min, max): new number each frame, same number on re-render
    g.set("random", lua.create_function(|_, (a, b): (Option<f64>, Option<f64>)| {
        with_ctx(|c| {
            let u = (rnd(c.seed, (c.time * 1000.0).round() as i64) + 1.0) / 2.0;
            match (a, b) {
                (Some(lo), Some(hi)) => lo + u * (hi - lo),
                (Some(hi), None) => u * hi,
                _ => u,
            }
        })
    })?)?;
    g.set("noise", lua.create_function(|_, x: f64| with_ctx(|c| noise(c.seed, x)))?)?;
    g.set("valueAtTime", lua.create_function(|_, t: f64| with_ctx(|c| c.prop.value_at(t)))?)?;
    for (name, out) in [("loopOut", true), ("loopIn", false)] {
        g.set(name, lua.create_function(move |_, kind: Option<String>| {
            with_ctx(|c| {
                let (t, add) = loop_time(&c.prop, c.time, out, kind.as_deref().unwrap_or("cycle"));
                c.prop.value_at(t) + add
            })
        })?)?;
    }
    lua.load(include_str!("expr_helpers.luau")).set_name("helpers").exec()?;
    lua.sandbox(true)?;
    let base = lua.globals();
    Ok(Vm { lua, base, compiled: HashMap::new() })
}

fn compile(vm: &Vm, src: &str) -> Result<(Function, Table), String> {
    let env = vm.lua.create_table().map_err(|e| e.to_string())?;
    let meta = vm.lua.create_table().map_err(|e| e.to_string())?;
    meta.set("__index", vm.base.clone()).map_err(|e| e.to_string())?;
    env.set_metatable(Some(meta)).map_err(|e| e.to_string())?;
    // AE style one-liners need no `return`; longer scripts end with their own
    let f = vm.lua.load(format!("return {src}")).set_name("expression").into_function()
        .or_else(|_| vm.lua.load(src).set_name("expression").into_function())
        .map_err(|e| tidy(&e))?;
    f.set_environment(env.clone()).map_err(|e| e.to_string())?;
    Ok((f, env))
}

fn tidy(e: &mlua::Error) -> String {
    let s = e.to_string();
    let s = s.lines().next().unwrap_or("").trim();
    s.trim_start_matches("runtime error: ").trim_start_matches("syntax error: ").replace("[string \"expression\"]:", "line ").to_string()
}

fn run(expr: &Expr, t: f64, keyed: f64, prop: &Prop) -> Result<f64, String> {
    VM.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = Some(new_vm().map_err(|e| format!("Luau failed to start: {e}"))?);
        }
        let vm = slot.as_mut().unwrap();
        if !vm.compiled.contains_key(&expr.src) {
            let c = compile(vm, &expr.src);
            vm.compiled.insert(expr.src.clone(), c);
        }
        let (f, env) = vm.compiled[&expr.src].clone()?;
        for (k, v) in [("time", t), ("value", keyed)] {
            env.raw_set(k, v).map_err(|e| e.to_string())?;
        }
        CTX.set(Some(Ctx { time: t, seed: expr.seed, prop: Prop { expr: None, ..prop.clone() } }));
        STARTED.set(Some(Instant::now()));
        let r = f.call::<Value>(());
        STARTED.set(None);
        CTX.set(None);
        match r {
            Ok(Value::Number(n)) if n.is_finite() => Ok(n),
            Ok(Value::Integer(n)) => Ok(n as f64),
            Ok(Value::Boolean(b)) => Ok(b as u8 as f64),
            Ok(Value::Number(_)) => Err("the result is not a number (divided by 0?)".into()),
            Ok(Value::Nil) => Err("the expression gave nothing back: end it with `return ...`".into()),
            Ok(v) => Err(format!("the result is a {}, not a number", v.type_name())),
            Err(e) => Err(tidy(&e)),
        }
    })
}

/// The property's value at `t` after its expression; the keyed value when there is none or it fails.
pub fn eval(prop: &Prop, t: f64, keyed: f64) -> f64 {
    let Some(expr) = prop.expr.as_ref().filter(|e| e.on && !e.src.trim().is_empty()) else { return keyed };
    let r = run(expr, t, keyed, prop);
    ERRORS.with_borrow_mut(|m| match &r {
        Ok(_) => {
            m.remove(&expr.src);
        }
        Err(e) => {
            m.insert(expr.src.clone(), e.clone());
        }
    });
    r.unwrap_or(keyed)
}

/// Why this expression failed the last time this thread ran it (for the UI under the text box).
pub fn error(src: &str) -> Option<String> {
    ERRORS.with_borrow(|m| m.get(src).cloned())
}

/// Compile and run once at `t` to check it, for the editor and MCP.
pub fn check(prop: &Prop, t: f64) -> Result<f64, String> {
    let Some(expr) = &prop.expr else { return Ok(prop.value_at(t)) };
    let keyed = Prop { expr: None, ..prop.clone() }.value_at(t);
    run(expr, t, keyed, prop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::Key;

    fn with(src: &str) -> Prop {
        let mut p = Prop::new(10.0);
        p.expr = Some(Expr { src: src.into(), seed: 1, on: true });
        p
    }

    #[test]
    fn basics() {
        assert_eq!(with("value + time * 2").value_at(3.0), 16.0);
        assert_eq!(with("math.sin(0) + 5").value_at(0.0), 5.0);
        assert_eq!(with("local a = 4\nreturn a * value").value_at(0.0), 40.0);
        assert_eq!(with("clamp(time, 0, 1)").value_at(7.0), 1.0);
        assert!((with("linear(time, 0, 2, 0, 100)").value_at(0.5) - 25.0).abs() < 1e-9);
        let mut off = with("999");
        off.expr.as_mut().unwrap().on = false;
        assert_eq!(off.value_at(0.0), 10.0);
    }

    #[test]
    fn wiggle_is_smooth_bounded_and_repeatable() {
        let p = with("wiggle(2, 30)");
        let vals: Vec<f64> = (0..200).map(|i| p.value_at(i as f64 / 50.0)).collect();
        assert!(vals.iter().all(|v| (v - 10.0).abs() <= 30.0 + 1e-9));
        assert!(vals.iter().any(|v| (v - 10.0).abs() > 5.0), "it moves");
        assert!(vals.windows(2).all(|w| (w[0] - w[1]).abs() < 10.0), "no jumps");
        assert_eq!(p.value_at(1.234), p.value_at(1.234));
        let mut q = p.clone();
        q.expr.as_mut().unwrap().seed = 2;
        assert_ne!(p.value_at(1.234), q.value_at(1.234), "X and Y wiggle apart");
    }

    #[test]
    fn loops() {
        let mut p = with("loopOut('cycle')");
        p.keys = vec![Key::new(0.0, 0.0), Key::new(1.0, 100.0)];
        assert!((p.value_at(1.5) - p.value_at(0.5)).abs() < 1e-9);
        p.expr.as_mut().unwrap().src = "loopOut('pingpong')".into();
        assert!((p.value_at(1.25) - p.value_at(0.75)).abs() < 1e-9);
        p.expr.as_mut().unwrap().src = "loopOut('offset')".into();
        assert!((p.value_at(1.5) - 150.0).abs() < 1e-9);
        p.expr.as_mut().unwrap().src = "loopIn('cycle')".into();
        assert!((p.value_at(-0.5) - 50.0).abs() < 1e-9);
    }

    #[test]
    fn failures_fall_back() {
        let p = with("value +");
        assert_eq!(p.value_at(0.0), 10.0);
        assert!(error("value +").is_some());
        assert_eq!(with("while true do end return 1").value_at(0.0), 10.0);
        assert!(error("while true do end return 1").unwrap().contains("too long"));
        assert_eq!(with("os.execute('x')").value_at(0.0), 10.0);
        assert_eq!(with("'text'").value_at(0.0), 10.0);
        // a script cannot change the shared helpers for others
        with("wiggle = nil return 1").value_at(0.0);
        assert!((with("wiggle(1, 0)").value_at(0.0) - 10.0).abs() < 1e-9);
        assert!(check(&with("nope("), 0.0).is_err());
    }
}
