//! MCP on the phone (Vault: 74 - MCP, 75 - Mobile): an AI on a PC edits the open project, and can
//! look at the screen and touch it. The app listens on port 47820. Over USB the PC's relay
//! (`khaos-motion-mcp --phone`) forwards that port with adb and reads the code from mcp.json in the
//! app's folder; over Wi-Fi (Settings › AI tools) it connects to the phone's address with the code
//! shown there. Calls run on the UI thread between frames, like a tap.
use crate::{MobileApp, Screen, editor};
use km_core::mcp_edit::*;
use km_core::project::{LayerKind, Project};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

pub const PORT: u16 = 47820;

pub struct Request {
    name: String,
    args: Value,
    reply: Sender<Value>,
}

pub struct Bridge {
    rx: Receiver<Request>,
    /// Settings › AI tools: over USB (and apps on this phone), and over Wi-Fi
    pub usb: Arc<AtomicBool>,
    pub wifi: Arc<AtomicBool>,
    /// typed on the PC for Wi-Fi; the USB relay reads it from mcp.json
    pub code: String,
}

/// 8 letters and digits people can read out (no 0/O, 1/I).
fn new_code() -> String {
    const A: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let u = uuid::Uuid::new_v4();
    u.as_bytes()[..8].iter().map(|b| A[(*b as usize) % A.len()] as char).collect()
}

impl Bridge {
    pub fn start(ctx: egui::Context, dir: &Path) -> Result<Bridge, String> {
        let listener = TcpListener::bind(("0.0.0.0", PORT)).map_err(|e| format!("port {PORT}: {e}"))?;
        let code = new_code();
        let _ = std::fs::create_dir_all(dir);
        let ep = json!({ "port": PORT, "token": code, "pid": std::process::id() });
        std::fs::write(dir.join("mcp.json"), ep.to_string()).map_err(|e| e.to_string())?;
        let (tx, rx) = channel();
        let usb = Arc::new(AtomicBool::new(true));
        let wifi = Arc::new(AtomicBool::new(false));
        let (u, w, c) = (Arc::clone(&usb), Arc::clone(&wifi), code.clone());
        std::thread::Builder::new()
            .name("km_mcp".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let local = stream.peer_addr().is_ok_and(|a| a.ip().is_loopback());
                    let allowed = if local { u.load(Ordering::Relaxed) } else { w.load(Ordering::Relaxed) };
                    if !allowed {
                        continue;
                    }
                    let (tx, c, ctx) = (tx.clone(), c.clone(), ctx.clone());
                    std::thread::spawn(move || serve(stream, tx, &c, ctx));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Bridge { rx, usb, wifi, code })
    }
}

fn serve(stream: TcpStream, tx: Sender<Request>, code: &str, ctx: egui::Context) {
    let Ok(read) = stream.try_clone() else { return };
    let mut lines = BufReader::new(read).lines();
    let mut w = stream;
    let first = lines.next().and_then(|l| l.ok()).and_then(|l| serde_json::from_str::<Value>(&l).ok());
    if first.as_ref().and_then(|v| v["token"].as_str()).map(|t| t.trim().to_uppercase().replace('-', "")) != Some(code.to_owned()) {
        // slows guessing over Wi-Fi
        std::thread::sleep(Duration::from_secs(1));
        return;
    }
    for line in lines {
        let Ok(line) = line else { break };
        let reply = match serde_json::from_str::<Value>(&line) {
            Err(e) => tool_error(format!("bad request: {e}")),
            Ok(v) => {
                let (rtx, rrx) = channel();
                let req = Request { name: v["name"].as_str().unwrap_or_default().to_owned(), args: v["arguments"].clone(), reply: rtx };
                if tx.send(req).is_err() {
                    break;
                }
                ctx.request_repaint();
                rrx.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| tool_error("the phone didn't answer within 60 s (is the app in front?)"))
            }
        };
        if writeln!(w, "{reply}").is_err() {
            break;
        }
    }
}

/// The phone's address on the Wi-Fi (no packet is sent: a UDP "connect" only picks the route).
pub fn lan_ip() -> Option<std::net::IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?;
    s.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
}

/// A touch made by the AI, played over a few frames.
#[derive(Clone, Debug)]
pub struct Touch {
    /// (seconds from the start, where in points, finger down)
    pub steps: Vec<(f64, egui::Pos2, bool)>,
    pub start: Option<f64>,
    pub reply: Option<Sender<Value>>,
}

/// What waits for later frames: a touch being played.
#[derive(Default)]
pub struct Pending {
    pub touch: Option<Touch>,
    /// a screenshot asked for (taken by the first picture that comes back) and when it was last asked
    pub shot: Option<(Shot, f64)>,
    /// when the last request came: the screen stays on while an AI tool is at work
    pub last: Option<f64>,
    /// press the phone's Back on the next frame
    pub back: bool,
}

type Shot = Arc<std::sync::Mutex<Option<Sender<Value>>>>;

/// Ask the GPU for a picture of the next frame; the first one back answers.
fn ask_shot(ctx: &egui::Context, slot: Shot) {
    let ppp = ctx.pixels_per_point();
    ctx.request_screenshot(move |img| {
        let Some(tx) = slot.lock().ok().and_then(|mut s| s.take()) else { return };
        // sent at the app's own size in points, so its pixels are what tap / drag take
        let pts = (img.width().max(img.height()) as f32 / ppp).round() as u32;
        let _ = tx.send(png_reply(img.width() as u32, img.height() as u32, img.as_raw(), pts, "the app's screen; tap / hold / drag take this picture's pixel coordinates"));
    });
    ctx.request_repaint();
}

type R = Result<Value, String>;

impl MobileApp {
    /// Run waiting tool calls (once per frame, before drawing).
    pub(crate) fn mcp_pump(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let Some(b) = &self.mcp else { return };
        // a frame that never reached the screen drops its screenshot: ask again until one comes
        if let Some((slot, asked)) = &mut self.mcp_pending.shot {
            let now = ctx.input(|i| i.time);
            if slot.lock().map(|s| s.is_none()).unwrap_or(true) {
                self.mcp_pending.shot = None;
            } else {
                if now - *asked > 1.5 {
                    *asked = now;
                    ask_shot(ctx, slot.clone());
                }
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
        let calls: Vec<Request> = b.rx.try_iter().collect();
        if !calls.is_empty() {
            self.mcp_pending.last = Some(ctx.input(|i| i.time));
        }
        for c in calls {
            match c.name.as_str() {
                "screenshot" => {
                    let slot: Shot = Arc::new(std::sync::Mutex::new(Some(c.reply)));
                    ask_shot(ctx, slot.clone());
                    self.mcp_pending.shot = Some((slot, ctx.input(|i| i.time)));
                }
                "tap" | "hold" | "drag" => match touch(&c.name, &c.args) {
                    Ok(mut t) => {
                        t.reply = Some(c.reply);
                        self.mcp_pending.touch = Some(t);
                    }
                    Err(e) => {
                        let _ = c.reply.send(tool_error(e));
                    }
                },
                "back" => {
                    self.mcp_pending.back = true;
                    let _ = c.reply.send(text("pressed Back"));
                }
                name => {
                    let out = self.mcp_call(ctx, frame, name, &c.args).unwrap_or_else(tool_error);
                    let _ = c.reply.send(out);
                }
            }
        }
    }

    fn project_index(&self) -> Option<usize> {
        match self.screen {
            Screen::Editor(i) | Screen::Export(i) => Some(i),
            _ => None,
        }
    }

    fn cur(&mut self) -> Result<(&mut Project, &mut editor::EditState, f64), String> {
        let i = self.project_index().ok_or("no project is open: call open_project or new_project")?;
        let t = self.time;
        Ok((&mut self.projects[i], &mut self.edit, t))
    }

    fn mcp_call(&mut self, ctx: &egui::Context, frame: &eframe::Frame, name: &str, a: &Value) -> R {
        let now = ctx.input(|i| i.time);
        // edits are one undo step each, like a tap
        let edits = ["add_layer", "delete_layers", "set_property", "set_keyframes", "add_effect", "update_effect", "remove_effect", "patch_layer_json"];
        if edits.contains(&name)
            && let Ok((p, st, _)) = self.cur()
        {
            editor::remember(st, p);
        }
        match name {
            "get_state" => Ok(json_text(&self.state())),
            "list_effects" => Ok(json_text(&list_effects())),
            "open_project" => {
                let want = a["project"].as_str().map(str::to_owned).or_else(|| a["path"].as_str().map(str::to_owned)).ok_or("project is a project name or number from get_state")?;
                let i = want.parse::<usize>().ok().filter(|i| *i < self.projects.len()).or_else(|| self.projects.iter().position(|p| p.name == want)).ok_or_else(|| format!("no project {want:?}"))?;
                self.open_project(i, now);
                Ok(text(format!("opened {}", self.projects[i].name)))
            }
            "new_project" => {
                let name = a["name"].as_str().unwrap_or("Untitled").to_owned();
                let (w, h) = (a["width"].as_u64().unwrap_or(1080).clamp(16, 8192) as u32, a["height"].as_u64().unwrap_or(1920).clamp(16, 8192) as u32);
                let mut comp = km_core::project::Comp::new("Main", w, h, a["fps"].as_f64().unwrap_or(30.0).clamp(1.0, 240.0), a["duration"].as_f64().unwrap_or(10.0).clamp(0.1, 3600.0));
                if !a["background"].is_null() {
                    comp.background = rgb(&a["background"])?;
                }
                let i = self.add_project(Project::new(&name, comp));
                self.open_project(i, now);
                Ok(text(format!("created and opened {name}")))
            }
            "add_layer" if a["type"].as_str() == Some("media") => {
                // a video, picture or sound file already on the phone (testing; people use the gallery)
                let (p, st, _) = self.cur()?;
                let path = std::path::PathBuf::from(a["path"].as_str().ok_or("path is needed for a media layer")?);
                let info = km_engine::media::probe(&path, km_core::project::MediaKind::from_path(&path))?;
                let id = p.import(path.clone());
                if let Some(m) = p.media.iter_mut().find(|m| m.id == id) {
                    m.info = Some(info);
                }
                let name = a["name"].as_str().map(str::to_owned).unwrap_or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Media".into()));
                let c = p.comp_mut();
                let end = if info.duration > 0.0 { info.duration } else { c.duration };
                let lid = c.add_layer(LayerKind::Media { media: id }, &name);
                if let Some(l) = c.layers.iter_mut().find(|l| l.id == lid) {
                    (l.start, l.end) = (0.0, end);
                }
                st.selected = Some(lid);
                Ok(text(format!("added {name} ({}x{}, {:.2}s, {} fps)", info.width, info.height, info.duration, info.fps)))
            }
            "add_layer" => {
                let (p, st, t) = self.cur()?;
                let c = p.comp_mut();
                let color = if a["color"].is_null() { [255, 255, 255] } else { rgb(&a["color"])? };
                let (kind, label) = match a["type"].as_str().unwrap_or_default() {
                    "text" => (LayerKind::Text { text: a["text"].as_str().unwrap_or("Text").to_owned(), size: a["size"].as_f64().unwrap_or(120.0) as f32, color }, "Text"),
                    "solid" => (LayerKind::Solid { color, width: a["width"].as_u64().map_or(c.width, |v| v as u32), height: a["height"].as_u64().map_or(c.height, |v| v as u32) }, "Solid"),
                    "null" => (LayerKind::Null, "Null"),
                    other => return Err(format!("the phone adds text, solid and null layers (not {other:?}) for now")),
                };
                let id = c.add_layer(kind, a["name"].as_str().unwrap_or(label));
                let l = c.layers.iter_mut().find(|l| l.id == id).expect("just added");
                for (k, prop) in [("x", "x"), ("y", "y")] {
                    if let Some(v) = a[k].as_f64() {
                        let pr = if prop == "x" { &mut l.transform.x } else { &mut l.transform.y };
                        pr.set_at(t, v);
                    }
                }
                if let Some(s) = a["start"].as_f64() {
                    l.start = s;
                }
                if let Some(e) = a["end"].as_f64() {
                    l.end = e.max(l.start + 0.01);
                }
                st.selected = Some(id);
                Ok(json_text(&json!({ "id": id })))
            }
            "delete_layers" => {
                let (p, st, _) = self.cur()?;
                let ids = ids(p, a)?;
                p.comp_mut().layers.retain(|l| !ids.contains(&l.id));
                if st.selected.is_some_and(|s| ids.contains(&s)) {
                    st.selected = None;
                }
                Ok(text(format!("deleted {} layer(s)", ids.len())))
            }
            "select_layers" => {
                let (p, st, _) = self.cur()?;
                st.selected = ids(p, a)?.first().copied();
                Ok(text("selected"))
            }
            "set_property" => {
                let (p, _, t) = self.cur()?;
                let li = layer(p, a)?;
                let prop = a["property"].as_str().ok_or("property is needed")?;
                let time = match &a["time"] {
                    Value::Null => None,
                    v => Some(finite(v, "time")?),
                };
                set_one(p, t, li, prop, &a["value"], time, ease(a, false)?, &|_| Err("fonts aren't on the phone yet".into()))?;
                Ok(text("set"))
            }
            "set_keyframes" => {
                let (p, _, t) = self.cur()?;
                set_keyframes(p, t, a, false)
            }
            "add_effect" => {
                let (p, _, t) = self.cur()?;
                add_effect(p, t, a)
            }
            "update_effect" | "remove_effect" => {
                let (p, _, _) = self.cur()?;
                let li = layer(p, a)?;
                let fx = &mut p.comp_mut().layers[li].effects;
                let i = index(a, "index", fx.len())?;
                if name == "remove_effect" {
                    return Ok(text(format!("removed {}", fx.remove(i).kind.name())));
                }
                if let Some(on) = a["enabled"].as_bool() {
                    fx[i].enabled = on;
                }
                if let Some(to) = a["move_to"].as_u64() {
                    let e = fx.remove(i);
                    fx.insert((to as usize).min(fx.len()), e);
                }
                Ok(text("updated"))
            }
            "get_layer_json" => {
                let (p, _, _) = self.cur()?;
                let li = layer(p, a)?;
                Ok(json_text(&serde_json::to_value(&p.comp().layers[li]).map_err(|e| e.to_string())?))
            }
            "patch_layer_json" => {
                let (p, _, _) = self.cur()?;
                let li = layer(p, a)?;
                let l = &mut p.comp_mut().layers[li];
                let mut v = serde_json::to_value(&*l).map_err(|e| e.to_string())?;
                km_core::mcp::merge_patch(&mut v, &a["patch"]);
                let mut new: km_core::project::Layer = serde_json::from_value(v).map_err(|e| format!("that isn't a valid layer: {e}"))?;
                new.id = l.id;
                new.effects.iter_mut().for_each(km_core::fx::Effect::normalize);
                *l = new;
                p.validate();
                Ok(text("patched"))
            }
            "set_time" => {
                let (p, _, _) = self.cur()?;
                let d = p.comp().duration;
                self.time = finite(&a["time"], "time")?.clamp(0.0, d);
                self.playing = false;
                Ok(text(format!("playhead at {:.3}s", self.time)))
            }
            "render_frame" => {
                let i = self.project_index().ok_or("no project is open")?;
                let (Some(r), Some(rs)) = (self.renderer.as_mut(), frame.wgpu_render_state()) else { return Err("the GPU isn't ready".into()) };
                let p = &self.projects[i];
                let comp = p.comp();
                let t = match &a["time"] {
                    Value::Null => self.time,
                    v => finite(v, "time")?.clamp(0.0, comp.duration),
                };
                let px = r.render_to_cpu(rs, comp, &p.comps, &p.media, t, false);
                let max = a["max_size"].as_u64().unwrap_or(768).clamp(64, 4096) as u32;
                Ok(png_reply(comp.width, comp.height, &px, max, &format!("{}x{} comp at {t:.3}s", comp.width, comp.height)))
            }
            "undo" | "redo" => {
                let (p, st, _) = self.cur()?;
                Ok(text(editor::step(p, st, name == "redo").map_or_else(|| format!("nothing to {name}"), |what| format!("{name}: {what}"))))
            }
            other => Err(format!("{other} isn't on the phone yet")),
        }
    }

    fn state(&self) -> Value {
        let screen = match self.screen {
            Screen::Intro => "intro",
            Screen::Tabs(_) => "home",
            Screen::Editor(_) => "editor",
            Screen::Export(_) => "export",
            Screen::Gallery => "gallery",
        };
        let projects: Vec<Value> = self.projects.iter().enumerate().map(|(i, p)| json!({ "number": i, "name": p.name })).collect();
        let Some(i) = self.project_index() else { return json!({ "screen": screen, "project": null, "projects": projects }) };
        let p = &self.projects[i];
        let c = p.comp();
        let t = self.time;
        // a media layer's sound: none in the file, still being read, ready to play, or why not
        let sound = |l: &km_core::project::Layer| -> Value {
            if matches!(l.kind, LayerKind::Comp { .. }) {
                return json!(match (p.has_sound(l), l.audio_on) {
                    (false, _) => "none",
                    (true, true) => "from the layers inside",
                    (true, false) => "muted",
                });
            }
            let LayerKind::Media { media } = l.kind else { return Value::Null };
            let Some(m) = p.media.iter().find(|m| m.id == media) else { return Value::Null };
            if !m.info.is_some_and(|i| i.has_audio) {
                return json!("none");
            }
            match &self.audio {
                Some(a) if a.cache.contains_key(&m.path) => json!(match (l.audio_on, km_core::dsp::has_audio(&l.effects), a.fx.has(l.id)) {
                    (false, ..) => "ready, muted",
                    (true, false, _) => "ready",
                    (true, true, true) => "ready, with its sound effects",
                    (true, true, false) => "ready, sound effects still being made (plays dry)",
                }),
                Some(a) if a.errors.contains_key(&m.path) => json!(format!("error: {}", a.errors[&m.path])),
                _ if !m.path.exists() => json!("the file is gone"),
                _ => json!("loading"),
            }
        };
        let layers: Vec<Value> = c.layers.iter().map(|l| {
            let tr = &l.transform;
            json!({ "id": l.id, "name": l.name, "kind": kind_json(l, &p.media, &|f| f.display().to_string()),
                "start": l.start, "end": l.end, "visible": l.visible, "locked": l.locked, "parent": l.parent,
                "transform": { "x": l.position_at(t)[0], "y": l.position_at(t)[1], "scale": tr.scale.value_at(t), "scale_y": tr.scale_y.as_ref().map(|p| p.value_at(t)), "rotation": tr.rotation.value_at(t), "opacity": tr.opacity.value_at(t) },
                "effects": l.effects.iter().enumerate().map(|(i, e)| json!({ "index": i, "effect": e.kind.name(), "enabled": e.enabled })).collect::<Vec<_>>(),
                "three_d": l.three.is_some(), "sound": sound(l) })
        }).collect();
        json!({ "screen": screen, "device": "phone", "project": { "name": p.name, "number": i }, "projects": projects,
            "comp": { "width": c.width, "height": c.height, "fps": c.fps, "duration": c.duration, "background": hex(c.background) },
            "playhead": t, "playing": self.playing, "selected": self.edit.selected, "layers_top_first": layers })
    }

    /// Feed the AI's touch into this frame's input (called from `raw_input_hook`).
    pub(crate) fn mcp_touch(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if std::mem::take(&mut self.mcp_pending.back) {
            for pressed in [true, false] {
                raw.events.push(egui::Event::Key { key: egui::Key::BrowserBack, physical_key: None, pressed, repeat: false, modifiers: Default::default() });
            }
        }
        let Some(t) = &mut self.mcp_pending.touch else { return };
        let now = raw.time.unwrap_or(0.0);
        let start = *t.start.get_or_insert(now);
        let el = now - start;
        // the last step not after now
        let (_, pos, down) = t.steps.iter().rev().find(|s| s.0 <= el).copied().unwrap_or(t.steps[0]);
        let was = ctx.input(|i| i.pointer.any_down());
        raw.events.push(egui::Event::PointerMoved(pos));
        if down != was {
            raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: down, modifiers: Default::default() });
        }
        // and as a finger, so the app treats it as a touch screen (drag-to-scroll needs that)
        let phase = match (was, down) {
            (false, true) => Some(egui::TouchPhase::Start),
            (true, false) => Some(egui::TouchPhase::End),
            (true, true) => Some(egui::TouchPhase::Move),
            (false, false) => None,
        };
        if let Some(phase) = phase {
            raw.events.push(egui::Event::Touch { device_id: egui::TouchDeviceId(7), id: egui::TouchId(0), phase, pos, force: None });
        }
        if el > t.steps.last().map_or(0.0, |s| s.0) && !down {
            if let Some(tx) = t.reply.take() {
                let _ = tx.send(text("done: take a screenshot to see the result"));
            }
            self.mcp_pending.touch = None;
        }
        ctx.request_repaint();
    }
}

/// tap {x, y} · hold {x, y, ms} · drag {from: [x, y], to: [x, y], hold_ms, ms}: in the
/// screenshot's pixels, which are the app's points.
fn touch(kind: &str, a: &Value) -> Result<Touch, String> {
    let at = |v: &Value, xs: &str, ys: &str| -> Result<egui::Pos2, String> {
        let (x, y) = match v.as_array() {
            Some(arr) if arr.len() == 2 => (arr[0].as_f64(), arr[1].as_f64()),
            _ => (v[xs].as_f64(), v[ys].as_f64()),
        };
        Ok(egui::pos2(x.ok_or("x is needed")? as f32, y.ok_or("y is needed")? as f32))
    };
    let steps = match kind {
        "tap" => {
            let p = at(a, "x", "y")?;
            vec![(0.0, p, false), (0.03, p, true), (0.1, p, false), (0.15, p, false)]
        }
        "hold" => {
            let p = at(a, "x", "y")?;
            let ms = a["ms"].as_f64().unwrap_or(700.0) / 1000.0;
            vec![(0.0, p, false), (0.03, p, true), (0.03 + ms, p, false), (0.08 + ms, p, false)]
        }
        _ => {
            let (f, to) = (at(&a["from"], "x", "y")?, at(&a["to"], "x", "y")?);
            let hold = a["hold_ms"].as_f64().unwrap_or(0.0) / 1000.0;
            let ms = a["ms"].as_f64().unwrap_or(400.0).max(50.0) / 1000.0;
            let mut s = vec![(0.0, f, false), (0.03, f, true)];
            let t0 = 0.03 + hold;
            s.push((t0, f, true));
            for k in 1..=20 {
                let x = k as f32 / 20.0;
                s.push((t0 + ms * x as f64, f + (to - f) * x, true));
            }
            let end = t0 + ms;
            s.push((end + 0.15, to, true));
            s.push((end + 0.2, to, false));
            s.push((end + 0.25, to, false));
            s
        }
    };
    Ok(Touch { steps, start: None, reply: None })
}

fn png_reply(w: u32, h: u32, rgba: &[u8], max: u32, note: &str) -> Value {
    let Some(img) = image::RgbaImage::from_raw(w, h, rgba.to_vec()) else { return tool_error("the picture came out wrong") };
    let big = w.max(h);
    let img = if big > max {
        let k = max as f64 / big as f64;
        image::imageops::thumbnail(&img, ((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1))
    } else {
        img
    };
    let mut png = std::io::Cursor::new(Vec::new());
    if let Err(e) = img.write_to(&mut png, image::ImageFormat::Png) {
        return tool_error(e.to_string());
    }
    json!({ "content": [
        { "type": "image", "data": km_core::mcp::base64(png.get_ref()), "mimeType": "image/png" },
        { "type": "text", "text": format!("{note} (sent at {}x{} of {w}x{h})", img.width(), img.height()) },
    ] })
}
