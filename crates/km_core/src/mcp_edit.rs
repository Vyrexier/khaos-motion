//! The project side of the MCP tools (Vault: 74 - MCP (AI control)): finding layers, reading
//! values, setting a property by name. Shared by the desktop app and the phone app, which each
//! run the tools on their own open project.
use crate::anim::{Ease, Key, Prop};
use crate::fx::{self, Effect, EffectKind, ParamDef, ParamUi};
use crate::project::{Layer, LayerKind, Project};
use serde_json::{Value, json};
use std::path::PathBuf;
use uuid::Uuid;

pub fn tool_error(text: impl Into<String>) -> Value {
    json!({ "content": [{ "type": "text", "text": text.into() }], "isError": true })
}

pub fn text(v: impl Into<String>) -> Value {
    json!({ "content": [{ "type": "text", "text": v.into() }] })
}

pub fn json_text(v: &Value) -> Value {
    text(serde_json::to_string_pretty(v).unwrap_or_default())
}

pub fn finite(v: &Value, what: &str) -> Result<f64, String> {
    v.as_f64()
        .filter(|x| x.is_finite())
        .ok_or_else(|| format!("{what} must be a number"))
}

pub fn index(a: &Value, key: &str, len: usize) -> Result<usize, String> {
    let i = a[key]
        .as_u64()
        .ok_or_else(|| format!("{key} must be a whole number"))? as usize;
    if i < len {
        Ok(i)
    } else {
        Err(format!("{key} {i} is out of range (the layer has {len})"))
    }
}

/// A layer by id, or by its exact name when that's unique.
pub fn find(project: &Project, s: &str) -> Result<usize, String> {
    let layers = &project.comp().layers;
    if let Ok(id) = Uuid::parse_str(s.trim()) {
        return layers
            .iter()
            .position(|l| l.id == id)
            .ok_or_else(|| format!("no layer with id {s}"));
    }
    let hits: Vec<usize> = layers
        .iter()
        .enumerate()
        .filter(|(_, l)| l.name == s)
        .map(|(i, _)| i)
        .collect();
    match hits.as_slice() {
        [i] => Ok(*i),
        [] => Err(format!("no layer called {s:?} (use the id from get_state)")),
        _ => Err(format!("several layers are called {s:?}; use the id")),
    }
}

pub fn layer(project: &Project, a: &Value) -> Result<usize, String> {
    find(project, a["layer"].as_str().ok_or("layer must be a layer id")?)
}

pub fn ids(project: &Project, a: &Value) -> Result<Vec<Uuid>, String> {
    let list = a["ids"]
        .as_array()
        .ok_or("ids must be a list of layer ids")?;
    list.iter()
        .map(|v| find(project, v.as_str().unwrap_or_default()).map(|i| project.comp().layers[i].id))
        .collect()
}

pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub fn rgb(v: &Value) -> Result<[u8; 3], String> {
    let bad = || format!("a color is [r,g,b] (0-255) or \"#rrggbb\", not {v}");
    if let Some(s) = v.as_str() {
        let s = s.trim().trim_start_matches('#');
        let n = u32::from_str_radix(s, 16)
            .ok()
            .filter(|_| s.len() == 6)
            .ok_or_else(bad)?;
        return Ok([(n >> 16) as u8, (n >> 8) as u8, n as u8]);
    }
    let arr = v.as_array().filter(|a| a.len() == 3).ok_or_else(bad)?;
    let mut out = [0u8; 3];
    for (o, c) in out.iter_mut().zip(arr) {
        *o = c
            .as_f64()
            .filter(|x| x.is_finite())
            .ok_or_else(bad)?
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    Ok(out)
}

/// A number for a property: numbers, true/false, or a choice's name.
pub fn number(v: &Value, def: Option<&ParamDef>) -> Result<f64, String> {
    if let Some(b) = v.as_bool() {
        return Ok(if b { 1.0 } else { 0.0 });
    }
    if let (
        Some(s),
        Some(ParamDef {
            ui: ParamUi::Choice(opts),
            ..
        }),
    ) = (v.as_str(), def)
    {
        return opts
            .iter()
            .position(|o| o.eq_ignore_ascii_case(s.trim()))
            .map(|i| i as f64)
            .ok_or_else(|| format!("{s:?} isn't one of {opts:?}"));
    }
    let n = v
        .as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        .filter(|x: &f64| x.is_finite());
    n.ok_or_else(|| format!("expected a number, got {v}"))
}

pub fn ease(a: &Value, easy_default: bool) -> Result<Ease, String> {
    Ok(match a["ease"].as_str() {
        None => {
            if easy_default {
                Ease::Easy
            } else {
                Ease::Linear
            }
        }
        Some("linear") => Ease::Linear,
        Some("easy") | Some("easy_ease") => Ease::Easy,
        Some("ease_in") => Ease::EaseIn,
        Some("ease_out") => Ease::EaseOut,
        Some("hold") => Ease::Hold,
        Some(e) => return Err(format!("unknown ease {e:?}")),
    })
}

pub fn effect_kind(name: &str) -> Option<EffectKind> {
    let n = name.trim();
    EffectKind::ALL
        .into_iter()
        .find(|k| k.name().eq_ignore_ascii_case(n) || format!("{k:?}").eq_ignore_ascii_case(n))
}

/// What a property name points at.
pub enum Target {
    /// a transform value: index into `Transform::props_mut` order, 5 = Scale Y
    Transform(usize),
    /// effect, param
    Fx(usize, usize),
    FxEnabled(usize),
    Name,
    Text,
    Size,
    Color,
    Visible,
    Font,
    Start,
    End,
    Parent,
    Blend,
    Matte,
    ThreeD,
    Adjustment,
    MotionPath,
    Orient,
    /// a ready-made transition on the start (false) or end (true)
    Transition(bool),
    /// a shape layer's number (index into shape::Vector::props)
    Shape(usize),
    /// 0 z, 1 rot_x, 2 rot_y, 3 zoom, 4 focus, 5 blur
    Three(usize),
    Thickness,
    LookAt,
    Shadow,
}

pub fn target(l: &Layer, prop: &str) -> Result<Target, String> {
    let p = prop.trim();
    if let Some(rest) = p.strip_prefix("shape.").or_else(|| p.strip_prefix("particles.")) {
        // a shape or particle layer row by its name, e.g. "shape.Trim Paths › End" ("›", ">" or "/" between)
        let norm = |s: &str| s.to_lowercase().replace(['›', '>', '/'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
        let names: Vec<String> = l.kind.props().into_iter().map(|(n, _, _)| n).collect();
        if names.is_empty() {
            return Err("only shape and particle layers have shape.* / particles.* values".into());
        }
        return names
            .iter()
            .position(|n| norm(n) == norm(rest))
            .map(Target::Shape)
            .ok_or_else(|| format!("this shape layer has no {rest:?}; its values: {names:?}"));
    }
    if let Some(rest) = p.strip_prefix("fx.") {
        let (i, param) = rest
            .split_once('.')
            .ok_or("effect values are fx.<index>.<param name>")?;
        let i: usize = i.parse().map_err(|_| format!("bad effect index in {p}"))?;
        let e = l
            .effects
            .get(i)
            .ok_or_else(|| format!("layer has no effect {i} (it has {})", l.effects.len()))?;
        if param.eq_ignore_ascii_case("enabled") {
            return Ok(Target::FxEnabled(i));
        }
        let k = e
            .kind
            .params()
            .iter()
            .position(|d| d.name.eq_ignore_ascii_case(param.trim()));
        let names: Vec<&str> = e.kind.params().iter().map(|d| d.name).collect();
        return k
            .map(|k| Target::Fx(i, k))
            .ok_or_else(|| format!("{} has no {param:?}; its params: {names:?}", e.kind.name()));
    }
    Ok(match p.to_ascii_lowercase().replace(' ', "_").as_str() {
        "x" | "position_x" => Target::Transform(0),
        "y" | "position_y" => Target::Transform(1),
        "scale" => Target::Transform(2),
        "rotation" => Target::Transform(3),
        "opacity" => Target::Transform(4),
        "scale_y" => Target::Transform(5),
        "blend" | "mode" | "blend_mode" => Target::Blend,
        "matte" | "track_matte" => Target::Matte,
        "three_d" | "3d" => Target::ThreeD,
        "adjustment" | "adjustment_layer" => Target::Adjustment,
        "motion_path" | "path" => Target::MotionPath,
        "orient" | "auto_orient" => Target::Orient,
        "transition_in" => Target::Transition(false),
        "transition_out" => Target::Transition(true),
        "z" | "position_z" => Target::Three(0),
        "rot_x" | "x_rotation" | "rotation_x" => Target::Three(1),
        "rot_y" | "y_rotation" | "rotation_y" => Target::Three(2),
        "zoom" => Target::Three(3),
        "focus" | "focus_distance" => Target::Three(4),
        "blur" | "blur_level" | "dof" => Target::Three(5),
        "thickness" | "depth" | "extrude" => Target::Thickness,
        "look_at" | "point_of_interest" => Target::LookAt,
        "shadow" | "shadows" => Target::Shadow,
        "name" => Target::Name,
        "text" => Target::Text,
        "size" | "font_size" => Target::Size,
        "color" => Target::Color,
        "visible" => Target::Visible,
        "font" => Target::Font,
        "start" | "in" => Target::Start,
        "end" | "out" => Target::End,
        "parent" => Target::Parent,
        _ => return Err(format!("unknown property {p:?}. {}", proto_doc())),
    })
}

pub fn proto_doc() -> &'static str {
    "Properties: x, y, scale, scale_y, rotation, opacity, start, end, name, text, size, color, font, visible, parent, fx.<index>.<param>, fx.<index>.enabled"
}

/// The animatable props behind a target (a color param has three).
pub fn props<'a>(l: &'a mut Layer, t: &Target) -> Option<Vec<&'a mut Prop>> {
    match *t {
        Target::Shape(i) => Some(vec![l.kind.props_mut().into_iter().nth(i)?]),
        Target::Three(k) => {
            // setting a 3D value turns the layer 3D
            let th = l.three.get_or_insert_with(crate::project::Three::new);
            Some(vec![[&mut th.z, &mut th.rot_x, &mut th.rot_y, &mut th.zoom, &mut th.focus, &mut th.blur].into_iter().nth(k)?])
        }
        Target::Transform(5) => {
            let tr = &mut l.transform;
            if tr.scale_y.is_none() {
                tr.scale_y = Some(tr.scale.clone());
            }
            Some(vec![tr.scale_y.as_mut().expect("just set")])
        }
        Target::Transform(i) => l
            .transform
            .props_mut()
            .into_iter()
            .nth(i)
            .map(|(_, _, p)| vec![p]),
        Target::Fx(e, k) => {
            let eff = &mut l.effects[e];
            let r = fx::slots(eff.kind, k);
            Some(eff.params[r].iter_mut().collect())
        }
        _ => None,
    }
}

pub fn param_def(l: &Layer, t: &Target) -> Option<&'static ParamDef> {
    match *t {
        Target::Fx(e, k) => l.effects.get(e).map(|eff| &eff.kind.params()[k]),
        _ => None,
    }
}

/// The value(s) for `props`: one number, or three for a color param.
pub fn values(v: &Value, def: Option<&ParamDef>) -> Result<Vec<f64>, String> {
    if def.is_some_and(|d| d.ui == ParamUi::Color) {
        return Ok(rgb(v)?.map(|c| c as f64).to_vec());
    }
    Ok(vec![number(v, def)?])
}

/// Set one property: a keyframe at `time`, else the static value (or the key at the playhead).
/// `font` turns a font name or file into a font file (the app knows the installed fonts).
#[allow(clippy::too_many_arguments)]
pub fn set_one(
    project: &mut Project,
    playhead: f64,
    li: usize,
    prop: &str,
    v: &Value,
    time: Option<f64>,
    ease: Ease,
    font: &dyn Fn(&str) -> Result<PathBuf, String>,
) -> Result<(), String> {
    let t = target(&project.comp().layers[li], prop)?;
    let comp_id_parent = match (&t, v) {
        (Target::Parent, Value::Null) => Some(None),
        (Target::Parent, Value::String(s)) => {
            Some(Some(project.comp().layers[find(project, s)?].id))
        }
        (Target::Parent, _) => return Err("parent is a layer id or null".into()),
        _ => None,
    };
    if let Some(parent) = comp_id_parent {
        let id = project.comp().layers[li].id;
        let comp = project.comp_mut();
        if crate::rig::set_parent(comp, &[id], parent, playhead) == 0 {
            return Err("can't link those (it would make a loop)".into());
        }
        return Ok(());
    }
    let (fps, cw, ch) = { let c = project.comp(); (c.fps, c.width as f64, c.height as f64) };
    let l = &mut project.comp_mut().layers[li];
    let def = param_def(l, &t);
    if let Some(ps) = props(l, &t) {
        let vals = values(v, def)?;
        for (p, val) in ps.into_iter().zip(vals) {
            match time {
                Some(at) => {
                    p.set_key(at, val);
                    if let Some(k) = p.keys.iter_mut().find(|k| (k.t - at).abs() < 1e-4) {
                        ease.apply(k);
                    }
                }
                None => p.set_at(playhead, val),
            }
        }
        return Ok(());
    }
    if time.is_some() {
        return Err(format!("{prop} can't be animated"));
    }
    let s = |v: &Value| {
        v.as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("{prop} must be text"))
    };
    match t {
        Target::FxEnabled(e) => {
            l.effects[e].enabled = v.as_bool().ok_or("enabled must be true or false")?
        }
        Target::Name => l.name = s(v)?,
        Target::Text => match &mut l.kind {
            LayerKind::Text { text, .. } => *text = s(v)?,
            _ => return Err("only text layers have text".into()),
        },
        Target::Size => match &mut l.kind {
            LayerKind::Text { size, .. } => *size = number(v, None)?.clamp(1.0, 4000.0) as f32,
            _ => return Err("only text layers have a size".into()),
        },
        Target::Color => match &mut l.kind {
            LayerKind::Text { color, .. } | LayerKind::Solid { color, .. } => *color = rgb(v)?,
            _ => return Err("only text and solid layers have a color".into()),
        },
        Target::Visible => l.visible = v.as_bool().ok_or("visible must be true or false")?,
        Target::Font => {
            if !matches!(l.kind, LayerKind::Text { .. }) {
                return Err("only text layers have a font".into());
            }
            l.font = match v {
                Value::Null => None,
                Value::String(s) => Some(font(s)?),
                _ => return Err(
                    "font is a font name (list_fonts), a font file path, or null for the app font"
                        .into(),
                ),
            };
        }
        Target::Start => {
            let x = number(v, None)?;
            if x >= l.end {
                return Err(format!("start must be before end ({})", l.end));
            }
            l.start = x;
        }
        Target::End => {
            let x = number(v, None)?;
            if x <= l.start {
                return Err(format!("end must be after start ({})", l.start));
            }
            l.end = x;
        }
        Target::Blend => {
            let want = s(v)?.to_lowercase().replace(['_', ' '], "");
            l.blend = crate::project::BlendMode::ALL
                .into_iter()
                .find(|m| m.label().to_lowercase().replace(' ', "") == want)
                .ok_or_else(|| format!("blend is one of {:?}", crate::project::BlendMode::ALL.map(|m| m.label())))?;
        }
        Target::Matte => {
            use crate::project::{Matte, MatteMode};
            l.matte = match v {
                Value::Null => None,
                Value::Object(o) => {
                    let layer = o.get("layer").and_then(|x| x.as_str()).and_then(|x| Uuid::parse_str(x).ok()).ok_or("matte.layer must be a layer id")?;
                    let mode = match o.get("mode").and_then(|x| x.as_str()).unwrap_or("alpha") {
                        "alpha" => MatteMode::Alpha,
                        "alpha_inverted" => MatteMode::AlphaInverted,
                        "luma" => MatteMode::Luma,
                        "luma_inverted" => MatteMode::LumaInverted,
                        m => return Err(format!("unknown matte mode {m:?} (alpha, alpha_inverted, luma, luma_inverted)")),
                    };
                    Some(Matte { layer, mode })
                }
                _ => return Err("matte is null or {\"layer\": id, \"mode\": \"alpha\"}".into()),
            };
        }
        Target::Adjustment => l.adjustment = v.as_bool().ok_or("adjustment must be true or false")?,
        Target::Orient => l.transform.orient = v.as_bool().ok_or("orient must be true or false")?,
        Target::Transition(out) => {
            let names = crate::transition::STYLES;
            let want = v.as_str().unwrap_or("").to_lowercase();
            let style = names.iter().position(|n| n.to_lowercase() == want).ok_or_else(|| format!("transition is one of {names:?}"))?;
            crate::transition::apply(l, style, out, fps, cw, ch);
        }
        Target::MotionPath => match v.as_str() {
            Some("smooth") => {
                let p = l.position_props();
                l.transform.spatial = crate::motion::smooth([&p[0], &p[1], &p[2]]);
            }
            Some("straight") => l.transform.spatial.clear(),
            _ => return Err("motion_path is \"smooth\" (curve through the position keys) or \"straight\"; exact tangents: patch_layer_json transform.spatial [{t, i:[x,y,z], o:[x,y,z]}]".into()),
        },
        Target::ThreeD => {
            let on = v.as_bool().ok_or("three_d must be true or false")?;
            l.three = on.then(crate::project::Three::new);
        }
        Target::Thickness => l.three.get_or_insert_with(crate::project::Three::new).depth = number(v, None)?.clamp(0.0, 2000.0),
        Target::Shadow => l.three.get_or_insert_with(crate::project::Three::new).shadow = number(v, None)?.clamp(0.0, 100.0),
        Target::LookAt => {
            let to = match v {
                Value::Null => None,
                _ => Some(v.as_str().and_then(|x| Uuid::parse_str(x).ok()).ok_or("look_at is a layer id or null")?),
            };
            if to == Some(l.id) {
                return Err("a layer can't look at itself".into());
            }
            l.three.get_or_insert_with(crate::project::Three::new).look_at = to;
        }
        Target::Transform(_) | Target::Fx(..) | Target::Parent | Target::Three(_) | Target::Shape(_) => unreachable!("handled above"),
    }
    Ok(())
}


/// `font_name`: how the app names a font file.
pub fn kind_json(l: &Layer, media: &[crate::project::Media], font_name: &dyn Fn(&std::path::Path) -> String) -> Value {
    match &l.kind {
        LayerKind::Text { text, size, color } => {
            json!({ "type": "text", "text": text, "size": size, "color": hex(*color),
            "font": l.font.as_deref().map(font_name).unwrap_or_else(|| "app font".into()) })
        }
        LayerKind::Solid {
            color,
            width,
            height,
        } => json!({ "type": "solid", "color": hex(*color), "width": width, "height": height }),
        LayerKind::Media { media: id } => {
            let m = media.iter().find(|m| m.id == *id);
            json!({ "type": if l.audio_only { "audio" } else { "media" }, "path": m.map(|m| m.path.display().to_string()),
                "size": m.and_then(|m| m.info).map(|i| [i.width, i.height]), "duration": m.and_then(|m| m.info).map(|i| i.duration) })
        }
        LayerKind::Vector(v) => json!({ "type": "shape_layer", "shapes": v.items.iter().map(|it| json!({ "name": it.name, "kind": it.geom.label(), "fill": it.fill.as_ref().map(|f| hex(f.color)), "stroke": it.stroke.as_ref().map(|s| hex(s.color)) })).collect::<Vec<_>>(),
            "trim": v.trim.is_some(), "repeater": v.repeater.is_some(), "wiggle": v.wiggle.is_some(), "offset": v.offset.is_some(), "values": v.props().into_iter().map(|(n, _, _)| format!("shape.{n}")).collect::<Vec<_>>() }),
        LayerKind::Particles(_) => json!({ "type": "particles", "values": l.kind.props().into_iter().map(|(n, _, _)| format!("particles.{n}")).collect::<Vec<_>>(), "edit": "colors, look (Soft/Dot/Square), seed: patch_layer_json kind.Particles" }),
        LayerKind::Null => json!({ "type": "null" }),
        LayerKind::Group => json!({ "type": "group" }),
        LayerKind::Comp { comp } => json!({ "type": "comp", "comp": comp }),
        LayerKind::Camera => json!({ "type": "camera" }),
        LayerKind::Shape { shape, size, color, material } => json!({ "type": "shape", "shape": shape.label(), "size": size, "color": hex(*color), "material": material.label() }),
        LayerKind::Model { media: mid, material, size, animate } => {
            let m = media.iter().find(|m| m.id == *mid);
            json!({ "type": "model", "path": m.map(|m| m.path.display().to_string()), "material": material.label(), "size": size, "animate": animate })
        }
        LayerKind::Light { light, color, intensity, cone, feather } => json!({ "type": "light", "light": light.label(), "color": hex(*color), "intensity": intensity, "cone": cone, "feather": feather }),
    }
}

pub fn list_effects() -> Value {
    let list: Vec<Value> = EffectKind::ALL
        .iter()
        .map(|k| {
            let params: Vec<Value> = k
                .params()
                .iter()
                .map(|d| match d.ui {
                    ParamUi::Color => json!({ "name": d.name, "type": "color", "default": hex({ let c = d.default as u32; [(c >> 16) as u8, (c >> 8) as u8, c as u8] }) }),
                    ParamUi::Choice(opts) => json!({ "name": d.name, "type": "choice", "choices": opts, "default": opts[d.default as usize] }),
                    ParamUi::Number => json!({ "name": d.name, "type": "number", "default": d.default, "min": d.min, "max": d.max, "unit": d.unit.trim() }),
                })
                .collect();
            json!({ "name": k.name(), "category": k.category(), "about": k.about(), "params": params })
        })
        .collect();
    json!(list)
}

/// Replace all keyframes of a property (`a`: layer, property, keys [{time, value, ease}]).
pub fn set_keyframes(project: &mut Project, playhead: f64, a: &Value, easy: bool) -> Result<Value, String> {
    let li = layer(project, a)?;
    let prop = a["property"].as_str().ok_or("property is needed")?;
    let keys = a["keys"].as_array().ok_or("keys must be a list")?;
    let l = &mut project.comp_mut().layers[li];
    let t = target(l, prop)?;
    let def = param_def(l, &t);
    let mut parsed = Vec::new();
    for k in keys {
        parsed.push((
            finite(&k["time"], "time")?,
            values(&k["value"], def)?,
            ease(k, easy)?,
        ));
    }
    let ps = props(l, &t).ok_or_else(|| format!("{prop} can't be animated"))?;
    for (n, p) in ps.into_iter().enumerate() {
        if parsed.is_empty() {
            p.v = p.value_at(playhead);
            p.keys.clear();
            continue;
        }
        p.keys = parsed
            .iter()
            .map(|(at, vals, e)| {
                let mut k = Key::new(*at, vals[n]);
                e.apply(&mut k);
                k
            })
            .collect();
        p.sort_keys();
        p.keys.dedup_by(|b, a| (a.t - b.t).abs() < 1e-4);
        p.v = p.keys[0].v;
    }
    Ok(text(format!("{prop}: {} keyframe(s)", parsed.len())))
}

/// Add an effect (`a`: layer, effect, params {name: value}); its index comes back.
pub fn add_effect(project: &mut Project, playhead: f64, a: &Value) -> Result<Value, String> {
    let li = layer(project, a)?;
    let name = a["effect"].as_str().ok_or("effect is needed")?;
    let kind =
        effect_kind(name).ok_or_else(|| format!("no effect called {name:?}; see list_effects"))?;
    let fx = &mut project.comp_mut().layers[li].effects;
    fx.push(Effect::new(kind));
    let i = fx.len() - 1;
    if let Some(params) = a["params"].as_object() {
        for (k, v) in params {
            if let Err(e) = set_one(project, playhead, li, &format!("fx.{i}.{k}"), v, None, Ease::Linear, &|_| Err("no fonts here".into())) {
                project.comp_mut().layers[li].effects.pop();
                return Err(e);
            }
        }
    }
    Ok(json_text(&json!({ "index": i, "effect": kind.name() })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fx::Effect;

    #[test]
    fn values_and_targets() {
        assert_eq!(rgb(&json!("#ff8000")).unwrap(), [255, 128, 0]);
        assert_eq!(rgb(&json!([1, 2, 300])).unwrap(), [1, 2, 255]);
        assert!(rgb(&json!("#ff80")).is_err());
        let blur = &EffectKind::Blur.params()[1];
        assert_eq!(number(&json!("vertical"), Some(blur)).unwrap(), 2.0);
        assert_eq!(number(&json!(true), None).unwrap(), 1.0);
        assert!(number(&json!(f64::NAN), None).is_err());
        assert_eq!(effect_kind("gaussian blur"), Some(EffectKind::Blur));
        assert_eq!(effect_kind("ZoomBlur"), Some(EffectKind::ZoomBlur));

        let mut comp = crate::project::Comp::new("c", 100, 100, 30.0, 5.0);
        let id = comp.add_layer(LayerKind::Null, "n");
        let l = comp.layers.iter_mut().find(|l| l.id == id).unwrap();
        l.effects.push(Effect::new(EffectKind::Glow));
        assert!(matches!(target(l, "fx.0.color").unwrap(), Target::Fx(0, 3)));
        assert!(target(l, "fx.1.color").is_err());
        assert!(matches!(
            target(l, "Position X").unwrap(),
            Target::Transform(0)
        ));
        let t = target(l, "fx.0.Color").unwrap();
        assert_eq!(props(l, &t).unwrap().len(), 3);
        let t = target(l, "scale_y").unwrap();
        assert_eq!(props(l, &t).unwrap()[0].v, 100.0);
    }
}
