//! MCP bridge (Vault: 74 - MCP (AI control)). A local socket takes tool calls from
//! `khaos-motion-mcp.exe`; they run on the UI thread between `begin_frame` and `end_frame`, like
//! the user's own edits, so they show at once and undo with Ctrl Z.
use crate::app::{Doc, KhaosApp, NewProjectForm};
use km_core::anim::Prop;
use km_core::fx::Effect;
use km_core::mcp::{self as proto, Endpoint};
use km_core::mcp_edit::*;
use km_core::project::{Layer, LayerKind, MediaKind};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use uuid::Uuid;

pub struct Request {
    name: String,
    args: Value,
    reply: Sender<Value>,
}

pub struct Bridge {
    rx: Receiver<Request>,
    /// Settings › General › AI tools; checked per call
    pub enabled: Arc<AtomicBool>,
}

impl Bridge {
    /// Listen on 127.0.0.1 (a free port) and say where in `mcp.json`.
    pub fn start(ctx: egui::Context, enabled: bool) -> Result<Bridge, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let token = Uuid::new_v4().simple().to_string();
        let path = proto::endpoint_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let ep = Endpoint {
            port,
            token: token.clone(),
            pid: std::process::id(),
        };
        km_core::file::write_atomic(
            &path,
            serde_json::to_string(&ep).unwrap_or_default().as_bytes(),
            false,
        )
        .map_err(|e| e.to_string())?;
        let (tx, rx) = channel();
        let enabled = Arc::new(AtomicBool::new(enabled));
        let on = Arc::clone(&enabled);
        std::thread::Builder::new()
            .name("km_mcp".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (tx, token, ctx, on) =
                        (tx.clone(), token.clone(), ctx.clone(), Arc::clone(&on));
                    std::thread::spawn(move || serve(stream, tx, &token, ctx, on));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Bridge { rx, enabled })
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        // only our own file: a newer window may have taken over
        let path = proto::endpoint_path();
        let ours = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<Endpoint>(&t).ok())
            .is_some_and(|e| e.pid == std::process::id());
        if ours {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn serve(
    stream: TcpStream,
    tx: Sender<Request>,
    token: &str,
    ctx: egui::Context,
    on: Arc<AtomicBool>,
) {
    let Ok(read) = stream.try_clone() else { return };
    let mut lines = BufReader::new(read).lines();
    let mut w = stream;
    // the first line proves the caller could read our mcp.json
    let first = lines
        .next()
        .and_then(|l| l.ok())
        .and_then(|l| serde_json::from_str::<Value>(&l).ok());
    if first.as_ref().and_then(|v| v["token"].as_str()) != Some(token) {
        return;
    }
    for line in lines {
        let Ok(line) = line else { break };
        let reply = match serde_json::from_str::<Value>(&line) {
            Err(e) => tool_error(format!("bad request: {e}")),
            Ok(_) if !on.load(Ordering::Relaxed) => tool_error(
                "AI tools are turned off in Khaos Motion (Settings › General › AI tools)",
            ),
            Ok(v) => {
                let (rtx, rrx) = channel();
                let name = v["name"].as_str().unwrap_or_default().to_owned();
                if tx
                    .send(Request {
                        name,
                        args: v["arguments"].clone(),
                        reply: rtx,
                    })
                    .is_err()
                {
                    break;
                }
                restore_if_minimized();
                ctx.request_repaint();
                rrx.recv_timeout(Duration::from_secs(60))
                    .unwrap_or_else(|_| tool_error("Khaos Motion didn't answer within 60 s"))
            }
        };
        if writeln!(w, "{reply}").is_err() {
            break;
        }
    }
}

/// A minimized window draws no frames, so calls would wait forever: show it again (without
/// taking focus) so the user also sees what the AI does.
#[cfg(windows)]
fn restore_if_minimized() {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsIconic, SW_SHOWNOACTIVATE, ShowWindow,
    };
    unsafe extern "system" fn each(h: HWND, _: LPARAM) -> i32 {
        let mut pid = 0u32;
        // SAFETY: h comes from EnumWindows; pid is a valid out pointer
        unsafe {
            GetWindowThreadProcessId(h, &mut pid);
            if pid == std::process::id() && IsIconic(h) != 0 {
                ShowWindow(h, SW_SHOWNOACTIVATE);
            }
        }
        1
    }
    // SAFETY: the callback only reads window state of this process
    unsafe {
        EnumWindows(Some(each), 0);
    }
}

#[cfg(not(windows))]
fn restore_if_minimized() {}

/// Run waiting tool calls. Called once per frame inside the undo frame.
pub fn pump(app: &mut KhaosApp, ctx: &egui::Context) {
    let Some(bridge) = &app.mcp else { return };
    bridge
        .enabled
        .store(app.settings.general.ai_tools, Ordering::Relaxed);
    let calls: Vec<Request> = bridge.rx.try_iter().collect();
    if calls.is_empty() {
        return;
    }
    for c in calls {
        let out = call(app, ctx, &c.name, &c.args).unwrap_or_else(tool_error);
        let _ = c.reply.send(out);
    }
    ctx.request_repaint();
}

type R = Result<Value, String>;

fn call(app: &mut KhaosApp, ctx: &egui::Context, name: &str, a: &Value) -> R {
    match name {
        "get_state" => get_state(app),
        "list_effects" => Ok(json_text(&list_effects())),
        "list_fonts" => {
            let q = a["query"].as_str().unwrap_or_default().to_lowercase();
            let names: Vec<&str> = crate::fonts::list_blocking()
                .iter()
                .filter(|f| f.name.to_lowercase().contains(&q))
                .map(|f| f.name.as_str())
                .take(300)
                .collect();
            Ok(json_text(&json!(names)))
        }
        "new_project" => new_project(app, a),
        "open_project" => open_project(app, a),
        "save_project" => save_project(app, ctx, a),
        "add_layer" => add_layer(app, ctx, a),
        "delete_layers" => {
            let doc = cur(app)?;
            let ids = ids(&doc.project, a)?;
            doc.project
                .comp_mut()
                .layers
                .retain(|l| !ids.contains(&l.id));
            if doc.selection().is_empty() {
                doc.select_only(None);
            }
            Ok(text(format!("deleted {} layer(s)", ids.len())))
        }
        "open_comp" => {
            let doc = cur(app)?;
            let want = a["comp"].as_str().ok_or("comp is a comp id or name")?;
            let id = doc.project.comps.iter().find(|c| c.id.to_string() == want || c.name == want).map(|c| c.id).ok_or_else(|| format!("no comp {want:?}"))?;
            crate::editor::open_comp_in(doc, id);
            Ok(text("opened"))
        }
        "precompose" => {
            let doc = cur(app)?;
            let ids = ids(&doc.project, a)?;
            doc.selected = ids.first().copied();
            doc.also = ids.into_iter().skip(1).collect();
            crate::editor::precompose(doc);
            Ok(json_text(&json!({ "comp_layer": doc.selected })))
        }
        "select_layers" => {
            let doc = cur(app)?;
            let ids = ids(&doc.project, a)?;
            doc.selected = ids.first().copied();
            doc.also = ids.into_iter().skip(1).collect();
            Ok(text("selected"))
        }
        "set_property" => set_property(app, a),
        "set_keyframes" => set_keyframes(app, a),
        "set_expression" => set_expression(app, a),
        "add_effect" => add_effect(app, a),
        "update_effect" => {
            let doc = cur(app)?;
            let li = layer(&doc.project, a)?;
            let fx = &mut doc.project.comp_mut().layers[li].effects;
            let i = index(a, "index", fx.len())?;
            if let Some(on) = a["enabled"].as_bool() {
                fx[i].enabled = on;
            }
            if let Some(to) = a["move_to"].as_u64() {
                let e = fx.remove(i);
                fx.insert((to as usize).min(fx.len()), e);
            }
            Ok(text("updated"))
        }
        "remove_effect" => {
            let doc = cur(app)?;
            let li = layer(&doc.project, a)?;
            let fx = &mut doc.project.comp_mut().layers[li].effects;
            let i = index(a, "index", fx.len())?;
            let e = fx.remove(i);
            Ok(text(format!("removed {}", e.kind.name())))
        }
        "get_layer_json" => {
            let doc = cur(app)?;
            let li = layer(&doc.project, a)?;
            Ok(json_text(
                &serde_json::to_value(&doc.project.comp().layers[li]).map_err(|e| e.to_string())?,
            ))
        }
        "patch_layer_json" => {
            let doc = cur(app)?;
            let li = layer(&doc.project, a)?;
            let l = &mut doc.project.comp_mut().layers[li];
            let mut v = serde_json::to_value(&*l).map_err(|e| e.to_string())?;
            proto::merge_patch(&mut v, &a["patch"]);
            let mut new: Layer =
                serde_json::from_value(v).map_err(|e| format!("that isn't a valid layer: {e}"))?;
            new.id = l.id;
            new.effects.iter_mut().for_each(Effect::normalize);
            *l = new;
            doc.project.validate();
            Ok(text("patched"))
        }
        "render_frame" => render_frame(app, a),
        "export_video" => export_video(app, a),
        "set_time" => {
            let doc = cur(app)?;
            let t = finite(&a["time"], "time")?;
            doc.time = t.clamp(0.0, doc.project.comp().duration);
            doc.playing = false;
            Ok(text(format!("playhead at {:.3}s", doc.time)))
        }
        // after the frame (like the menu), so the undo frame doesn't record the jump as an edit
        "undo" => {
            app.actions.push(crate::app::Action::Undo);
            Ok(text("undone"))
        }
        "redo" => {
            app.actions.push(crate::app::Action::Redo);
            Ok(text("redone"))
        }
        other => Err(format!("unknown tool {other}")),
    }
}

// ---------------------------------------------------------------- lookups and values

fn cur(app: &mut KhaosApp) -> Result<&mut Doc, String> {
    app.doc
        .as_mut()
        .ok_or_else(|| "no project is open: call new_project or open_project".to_string())
}

/// A font by file path, or by name among the installed fonts (exact, else the first that contains it).
fn font_path(s: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(s);
    if p.is_file() {
        return Ok(p);
    }
    let list = crate::fonts::list_blocking();
    let q = s.trim().to_lowercase();
    list.iter()
        .find(|f| f.name.to_lowercase() == q)
        .or_else(|| list.iter().find(|f| f.name.to_lowercase().contains(&q)))
        .map(|f| f.path.clone())
        .ok_or_else(|| format!("no installed font called {s:?}; see list_fonts"))
}

// ---------------------------------------------------------------- tools

fn get_state(app: &mut KhaosApp) -> R {
    let screen = match app.screen {
        crate::app::Screen::Home => "home",
        crate::app::Screen::Editor => "editor",
        crate::app::Screen::Settings => "settings",
    };
    let Some(doc) = &app.doc else {
        return Ok(json_text(
            &json!({ "screen": screen, "project": null, "recent": app.settings.recent }),
        ));
    };
    let c = doc.project.comp();
    let t = doc.time;
    let layers: Vec<Value> = c
        .layers
        .iter()
        .map(|l| {
            let tr = &l.transform;
            let mut animated = Vec::new();
            for (name, p) in [("x", &tr.x), ("y", &tr.y), ("scale", &tr.scale), ("rotation", &tr.rotation), ("opacity", &tr.opacity)] {
                if p.animated() {
                    animated.push(name);
                }
            }
            json!({
                "id": l.id, "name": l.name, "kind": kind_json(l, &doc.project.media, &crate::fonts::display_name),
                "start": l.start, "end": l.end, "visible": l.visible, "locked": l.locked, "parent": l.parent,
                // where it really is at the playhead (along its motion path)
                "transform": { "x": l.position_at(t)[0], "y": l.position_at(t)[1], "scale": tr.scale.value_at(t),
                    "scale_y": tr.scale_y.as_ref().map(|p| p.value_at(t)), "rotation": tr.rotation.value_at(t), "opacity": tr.opacity.value_at(t) },
                "animated": animated,
                "effects": l.effects.iter().enumerate().map(|(i, e)| json!({ "index": i, "effect": e.kind.name(), "enabled": e.enabled })).collect::<Vec<_>>(),
                "masks": l.masks.len(),
                "blend": l.blend.label(),
                "matte": l.matte.map(|m| json!({ "layer": m.layer, "mode": m.mode.label() })),
                "three_d": l.three.as_ref().map(|th| json!({ "z": th.z.value_at(t), "rot_x": th.rot_x.value_at(t), "rot_y": th.rot_y.value_at(t), "zoom": th.zoom.value_at(t), "focus": th.focus.value_at(t), "blur": th.blur.value_at(t), "thickness": th.depth, "look_at": th.look_at, "shadow": th.shadow })),
                "markers": l.markers.iter().map(|m| m.t).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json_text(&json!({
        "screen": screen,
        "project": { "name": doc.project.name, "path": doc.path, "unsaved_changes": doc.dirty },
        "comp": { "name": c.name, "width": c.width, "height": c.height, "fps": c.fps, "duration": c.duration, "background": hex(c.background),
            "work_area": c.work(), "markers": c.markers.iter().map(|m| m.t).collect::<Vec<_>>() },
        "playhead": t,
        "selected": doc.selection(),
        "layers_top_first": layers,
        "comps": doc.project.comps.iter().map(|c| json!({ "id": c.id, "name": c.name, "open": c.id == doc.project.active_comp })).collect::<Vec<_>>(),
    })))
}

fn guard_unsaved(app: &KhaosApp) -> Result<(), String> {
    match &app.doc {
        Some(d) if d.dirty => Err(format!(
            "{} has unsaved changes. Save it (save_project) or ask the user first",
            d.title()
        )),
        _ => Ok(()),
    }
}

fn new_project(app: &mut KhaosApp, a: &Value) -> R {
    guard_unsaved(app)?;
    let name = a["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("name is needed")?;
    let dim = |k: &str, d: u32| a[k].as_u64().map(|v| v.clamp(16, 8192) as u32).unwrap_or(d);
    let mut form: NewProjectForm = app.default_form(
        name,
        km_core::project::even(dim("width", 1080)),
        km_core::project::even(dim("height", 1920)),
    );
    if let Some(f) = a["fps"].as_f64() {
        form.fps = f.clamp(1.0, 240.0);
    }
    if let Some(d) = a["duration"].as_f64() {
        form.duration = d.clamp(0.1, 3600.0);
    }
    if !a["background"].is_null() {
        form.background = rgb(&a["background"])?;
    }
    app.new_doc(&form);
    if let Some(doc) = &mut app.doc {
        doc.project.comp_mut().layers.clear(); // the AI adds its own layers
        doc.select_only(None);
    }
    Ok(text(format!(
        "created {name} ({}x{}, {} fps, {} s)",
        form.width, form.height, form.fps, form.duration
    )))
}

fn open_project(app: &mut KhaosApp, a: &Value) -> R {
    guard_unsaved(app)?;
    let path = PathBuf::from(a["path"].as_str().ok_or("path is needed")?);
    if path.extension().is_none_or(|e| e != km_core::file::EXT) {
        return Err("open_project takes a .kmo file; use add_layer with type media for pictures, clips and sound".into());
    }
    let project =
        km_core::file::load(&path).map_err(|e| format!("couldn't open {}: {e}", path.display()))?;
    app.open_doc(project, Some(path));
    Ok(text("opened"))
}

fn save_project(app: &mut KhaosApp, ctx: &egui::Context, a: &Value) -> R {
    let current = app.doc.as_ref().ok_or("no project is open")?.path.clone();
    let path = match a["path"].as_str() {
        Some(p) => {
            let p = PathBuf::from(p);
            if p.extension().is_none_or(|e| e != km_core::file::EXT) {
                return Err(format!("the file name must end in .{}", km_core::file::EXT));
            }
            if p.parent()
                .is_some_and(|d| !d.as_os_str().is_empty() && !d.is_dir())
            {
                return Err(format!(
                    "folder {} doesn't exist",
                    p.parent().unwrap_or(&p).display()
                ));
            }
            p
        }
        None => current.ok_or("this project was never saved: give a path ending in .kmo")?,
    };
    app.save_to(ctx, path.clone())?;
    Ok(text(format!("saved {}", path.display())))
}

fn add_layer(app: &mut KhaosApp, ctx: &egui::Context, a: &Value) -> R {
    let ty = a["type"].as_str().ok_or("type is needed")?;
    let doc = cur(app)?;
    let (cw, ch) = (doc.project.comp().width, doc.project.comp().height);
    let id = match ty {
        "media" => {
            let path = PathBuf::from(
                a["path"]
                    .as_str()
                    .ok_or("path is needed for a media layer")?,
            );
            if !path.is_file() {
                return Err(format!("{} isn't a file", path.display()));
            }
            if MediaKind::from_path(&path) == MediaKind::Other {
                return Err(
                    "that file type isn't supported (pictures, video and sound are)".into(),
                );
            }
            let before = doc.project.comp().layers.len();
            app.import(ctx, vec![path]);
            let doc = cur(app)?;
            if doc.project.comp().layers.len() == before {
                return Err("couldn't import that file".into());
            }
            doc.project.comp().layers[0].id
        }
        _ => {
            let color = if a["color"].is_null() {
                [255, 255, 255]
            } else {
                rgb(&a["color"])?
            };
            let kind = match ty {
                "text" => LayerKind::Text {
                    text: a["text"].as_str().unwrap_or("Text").to_owned(),
                    size: a["size"]
                        .as_f64()
                        .map(|s| s.clamp(1.0, 4000.0) as f32)
                        .unwrap_or((ch as f32 / 10.0).clamp(24.0, 400.0)),
                    color,
                },
                "solid" => LayerKind::Solid {
                    color,
                    width: a["width"]
                        .as_u64()
                        .map(|v| v.clamp(1, 16384) as u32)
                        .unwrap_or(cw),
                    height: a["height"]
                        .as_u64()
                        .map(|v| v.clamp(1, 16384) as u32)
                        .unwrap_or(ch),
                },
                "null" => LayerKind::Null,
                "group" => LayerKind::Group,
                "camera" => LayerKind::Camera,
                "shape" => {
                    use km_core::project::{Material, Primitive};
                    let want = a["shape"].as_str().unwrap_or("cube").to_lowercase();
                    let shape = Primitive::ALL.into_iter().find(|p| p.label().to_lowercase() == want).ok_or("shape is cube, sphere, plane, cylinder or cone")?;
                    let s = (cw.min(ch) as f64 * 0.35).round();
                    let size = match a["size"].as_array() {
                        Some(v) if v.len() == 3 => [0, 1, 2].map(|i| v[i].as_f64().unwrap_or(s).clamp(1.0, 20000.0)),
                        _ => [s, s, if shape == Primitive::Plane { 1.0 } else { s }],
                    };
                    let mat = a["material"].as_str().unwrap_or("lit").to_lowercase();
                    let material = Material::ALL.into_iter().find(|m| m.label().to_lowercase() == mat).ok_or("material is lit, toon or unlit")?;
                    doc.project.comp_mut().enable_3d();
                    LayerKind::Shape { shape, size, color: if a["color"].is_null() { [0x1C, 0x4F, 0xFD] } else { color }, material }
                }
                "particles" => {
                    let mut p = km_core::particles::Particles::default();
                    if !a["color"].is_null() {
                        p.color = color;
                    }
                    LayerKind::Particles(p)
                }
                "shape_layer" | "vector" => {
                    use km_core::shape::{Cap, Item, Join, Stroke, Vector};
                    let s = (cw.min(ch) as f64 * 0.35).round();
                    let (w, h) = match a["size"].as_array() {
                        Some(v) if v.len() >= 2 => (v[0].as_f64().unwrap_or(s), v[1].as_f64().unwrap_or(s)),
                        _ => (s, s),
                    };
                    let geom = match a["shape"].as_str().unwrap_or("rectangle").to_lowercase().as_str() {
                        "rectangle" | "rect" => Item::rect(w, h),
                        "ellipse" | "circle" => Item::ellipse(w, h),
                        "star" => Item::star(w / 2.0),
                        "polygon" => Item::polygon(w / 2.0),
                        _ => return Err("shape_layer shape is rectangle, ellipse, star or polygon".into()),
                    };
                    let mut it = Item::new(geom, if a["color"].is_null() { [0x1C, 0x4F, 0xFD] } else { color });
                    if !a["stroke"].is_null() {
                        it.stroke = Some(Stroke { color: rgb(&a["stroke"])?, width: Prop::new(a["stroke_width"].as_f64().unwrap_or(8.0)), opacity: Prop::new(100.0), cap: Cap::Round, join: Join::Round });
                    }
                    if a["fill"].as_bool() == Some(false) {
                        it.fill = None;
                    }
                    LayerKind::Vector(Vector { items: vec![it], ..Default::default() })
                }
                "light" => {
                    use km_core::project::LightKind;
                    let want = a["light"].as_str().unwrap_or("point").to_lowercase();
                    let light = LightKind::ALL.into_iter().find(|k| k.label().to_lowercase() == want).ok_or("light is point, spot, directional or ambient")?;
                    doc.project.comp_mut().enable_3d();
                    LayerKind::Light { light, color, intensity: a["intensity"].as_f64().unwrap_or(100.0).clamp(0.0, 1000.0), cone: a["cone"].as_f64().unwrap_or(90.0).clamp(2.0, 178.0), feather: 50.0 }
                }
                _ => {
                    return Err(format!(
                        "unknown layer type {ty:?} (text, solid, media, null, group, camera, shape, light, shape_layer)"
                    ));
                }
            };
            let default_name = match &kind {
                LayerKind::Text { text, .. } => text.clone(),
                LayerKind::Solid { .. } => "Solid".into(),
                LayerKind::Null => "Null".into(),
                LayerKind::Camera => "Camera".into(),
                LayerKind::Shape { shape, .. } => shape.label().into(),
                LayerKind::Light { light, .. } => format!("{} Light", light.label()),
                LayerKind::Vector(v) => format!("{} Layer", v.items.first().map(|i| i.geom.label()).unwrap_or("Shape")),
                LayerKind::Particles(_) => "Particles".into(),
                _ => "Group".into(),
            };
            doc.project.comp_mut().add_layer(kind, &default_name)
        }
    };
    let doc = cur(app)?;
    let li = find(&doc.project, &id.to_string())?;
    let l = &mut doc.project.comp_mut().layers[li];
    if let Some(n) = a["name"].as_str() {
        l.name = n.to_owned();
    }
    for (k, p) in [("x", 0usize), ("y", 1)] {
        if let Some(v) = a[k].as_f64().filter(|v| v.is_finite()) {
            if let Some((_, _, prop)) = l.transform.props_mut().into_iter().nth(p) {
                prop.v = v;
            }
        }
    }
    let (s, e) = (
        a["start"].as_f64().unwrap_or(l.start),
        a["end"].as_f64().unwrap_or(l.end),
    );
    if s.is_finite() && e.is_finite() && s < e {
        l.start = s;
        l.end = e;
    }
    doc.select_only(Some(id));
    Ok(json_text(
        &json!({ "id": id, "name": doc.project.comp().layers[li].name }),
    ))
}

fn set_property(app: &mut KhaosApp, a: &Value) -> R {
    let easy = app.settings.timeline.new_keys_easy;
    let doc = cur(app)?;
    let li = layer(&doc.project, a)?;
    let prop = a["property"].as_str().ok_or("property is needed")?;
    let time = match &a["time"] {
        Value::Null => None,
        v => Some(finite(v, "time")?),
    };
    set_one(&mut doc.project, doc.time, li, prop, &a["value"], time, ease(a, easy)?, &font_path)?;
    Ok(text(match time {
        Some(t) => format!("{prop} keyed at {t:.3}s"),
        None => format!("{prop} set"),
    }))
}

fn set_expression(app: &mut KhaosApp, a: &Value) -> R {
    let doc = cur(app)?;
    let li = layer(&doc.project, a)?;
    let prop = a["property"].as_str().ok_or("property is needed")?;
    let src = a["expression"].as_str().ok_or("expression must be text")?;
    let on = a["enabled"].as_bool().unwrap_or(true);
    let t = doc.time;
    let l = &mut doc.project.comp_mut().layers[li];
    let tg = target(l, prop)?;
    let ps = props(l, &tg).ok_or_else(|| format!("{prop} can't take an expression"))?;
    let mut out = Vec::new();
    for p in ps {
        p.expr = (!src.trim().is_empty()).then(|| km_core::expr::Expr { on, ..km_core::expr::Expr::new(src) });
        if p.expr.is_some() {
            out.push(km_core::expr::check(p, t).map_err(|e| format!("{prop}: {e} (kept; it uses the keyed value until fixed)"))?);
        }
    }
    Ok(text(if out.is_empty() { format!("{prop}: expression removed") } else { format!("{prop} = {out:?} at {t:.3}s") }))
}

fn set_keyframes(app: &mut KhaosApp, a: &Value) -> R {
    let easy = app.settings.timeline.new_keys_easy;
    let doc = cur(app)?;
    km_core::mcp_edit::set_keyframes(&mut doc.project, doc.time, a, easy)
}

fn add_effect(app: &mut KhaosApp, a: &Value) -> R {
    let doc = cur(app)?;
    km_core::mcp_edit::add_effect(&mut doc.project, doc.time, a)
}

fn render_frame(app: &mut KhaosApp, a: &Value) -> R {
    let (Some(doc), Some(gpu), Some(rs)) = (
        app.doc.as_ref(),
        app.gpu.as_mut(),
        app.render_state.as_ref(),
    ) else {
        return Err("no project is open (or the GPU isn't ready yet)".into());
    };
    let comp = doc.project.comp();
    let t = match &a["time"] {
        Value::Null => doc.time,
        v => finite(v, "time")?.clamp(0.0, comp.duration),
    };
    let px = gpu.render_to_cpu(rs, comp, &doc.project.comps, &doc.project.media, t, false);
    let img = image::RgbaImage::from_raw(comp.width, comp.height, px).ok_or("render failed")?;
    let max = a["max_size"].as_u64().unwrap_or(768).clamp(64, 4096) as u32;
    let big = comp.width.max(comp.height);
    let img = if big > max {
        let k = max as f64 / big as f64;
        image::imageops::thumbnail(
            &img,
            ((comp.width as f64 * k).round() as u32).max(1),
            ((comp.height as f64 * k).round() as u32).max(1),
        )
    } else {
        img
    };
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(json!({ "content": [
        { "type": "image", "data": proto::base64(png.get_ref()), "mimeType": "image/png" },
        { "type": "text", "text": format!("{}x{} comp at {t:.3}s (shown at {}x{})", comp.width, comp.height, img.width(), img.height()) },
    ] }))
}

fn export_video(app: &mut KhaosApp, a: &Value) -> R {
    use km_core::export::{Container, builtin_presets};
    let out = PathBuf::from(a["path"].as_str().ok_or("path is needed")?);
    let container = match out
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("mp4") => Container::Mp4,
        Some("mov") => Container::Mov,
        Some("mkv") => Container::Mkv,
        _ => return Err("the output must end in .mp4, .mov or .mkv".into()),
    };
    if out
        .parent()
        .is_some_and(|d| !d.as_os_str().is_empty() && !d.is_dir())
    {
        return Err("the output folder doesn't exist".into());
    }
    let mut presets = builtin_presets();
    presets.extend(app.settings.render.presets.iter().cloned());
    let preset = match a["preset"].as_str() {
        Some(n) => presets
            .into_iter()
            .find(|p| p.name.eq_ignore_ascii_case(n))
            .ok_or_else(|| format!("no preset called {n:?}"))?,
        None => presets.remove(0),
    };
    let mut settings = preset.settings.clone();
    settings.container = container;
    settings.fix();
    let doc = app.doc.as_ref().ok_or("no project is open")?;
    let comp = doc.project.comp().clone();
    let name = format!("{} · {}", doc.project.name, comp.name);
    let mut item = km_core::queue::QueueItem::new(name, comp, doc.project.media.clone(), out.clone(), preset.name.clone(), settings);
    item.comps = doc.project.comps.clone();
    let mut q = app.queue.lock();
    q.add(item);
    q.start();
    Ok(text(format!(
        "rendering to {} with {:?}; it shows in the Render Queue",
        out.display(),
        preset.name
    )))
}
