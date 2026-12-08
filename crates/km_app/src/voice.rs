//! Voice Over (Vault: 76 - Audio FX & Voice Over): record from a microphone while the timeline
//! plays, hearing yourself through the mic's effects (auto-tune, EQ, reverb …). The take is saved
//! dry as a WAV next to the project and lands on a new layer that carries the same effects, so
//! they stay editable.
use crate::app::{Action, Doc};
use crate::theme::{self, MUTED, TEXT, TEXT2};
use crate::widgets;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use egui::{RichText, vec2};
use km_core::fx::{Effect, EffectKind, ParamUi};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const RATE: f32 = km_core::dsp::RATE;

#[derive(Default)]
struct Shared {
    /// the mic's effects (a copy of Settings › voice_fx, refreshed every frame)
    effects: Vec<Effect>,
    chain: km_core::dsp::Chain,
    /// mic time in seconds, for keyframes and the chain
    t: f64,
    monitor: bool,
    recording: bool,
    /// dry take, mono 48 kHz
    take: Vec<f32>,
    level: f32,
    /// fractional read position for resampling the device rate to 48 kHz
    frac: f64,
    last: f32,
}

pub struct Voice {
    stream: Option<cpal::Stream>,
    pub device: Option<String>,
    pub error: Option<String>,
    shared: Arc<Mutex<Shared>>,
    /// where the take started on the timeline, and whether the timeline plays along
    start_time: f64,
    pub play_along: bool,
    /// opened (or tried to) once, when the panel first showed
    tried: bool,
}

impl Default for Voice {
    fn default() -> Self {
        Voice { stream: None, device: None, error: None, shared: Arc::default(), start_time: 0.0, play_along: true, tried: false }
    }
}

pub fn input_names() -> Vec<String> {
    let host = cpal::default_host();
    host.input_devices().map(|ds| ds.filter_map(|d| d.description().ok().map(|x| x.name().to_owned())).collect()).unwrap_or_default()
}

impl Voice {
    pub fn is_open(&self) -> bool {
        self.stream.is_some()
    }

    pub fn recording(&self) -> bool {
        self.shared.lock().is_ok_and(|s| s.recording)
    }

    /// Open a microphone (`None` = the system's default) and send its sound through the chain.
    pub fn open(&mut self, name: Option<&str>, monitor: Arc<Mutex<VecDeque<f32>>>) {
        self.stream = None;
        self.tried = true;
        let host = cpal::default_host();
        let device = match name {
            Some(n) => host.input_devices().ok().and_then(|mut ds| ds.find(|d| d.description().is_ok_and(|x| x.name() == n))),
            None => host.default_input_device(),
        };
        let Some(device) = device else {
            self.error = Some("No microphone found. Plug one in, or allow apps to use it in Windows' sound and privacy settings".into());
            self.device = None;
            return;
        };
        self.device = device.description().ok().map(|d| d.name().to_owned());
        let cfg = match device.default_input_config() {
            Ok(c) => c.config(),
            Err(e) => {
                self.error = Some(format!("The microphone can't be opened: {e}"));
                return;
            }
        };
        let (channels, dev_rate) = (cfg.channels as usize, cfg.sample_rate as f64);
        let shared = Arc::clone(&self.shared);
        let step = dev_rate / RATE as f64;
        let mut block: Vec<f32> = Vec::new();
        let stream = device.build_input_stream::<f32, _, _>(
            cfg,
            move |data: &[f32], _| {
                let Ok(mut s) = shared.try_lock() else { return };
                // mono at the device rate → 48 kHz (linear), as stereo for the effects
                let mono: Vec<f32> = data.chunks(channels.max(1)).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
                block.clear();
                let mut pos = s.frac;
                let mut prev = s.last;
                let mut dry = Vec::new();
                while pos < mono.len() as f64 {
                    let i = pos.floor() as usize;
                    let a = if i == 0 { prev } else { mono[i - 1] };
                    let b = mono[i];
                    let v = a + (b - a) * pos.fract() as f32;
                    dry.push(v);
                    block.extend([v, v]);
                    pos += step;
                }
                s.frac = pos - mono.len() as f64;
                prev = mono.last().copied().unwrap_or(prev);
                s.last = prev;
                let peak = dry.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                s.level = s.level.max(peak);
                if s.recording {
                    s.take.extend_from_slice(&dry);
                }
                let t = s.t;
                s.t += dry.len() as f64 / RATE as f64;
                if s.monitor {
                    let fx = std::mem::take(&mut s.effects);
                    s.chain.run(&fx, t, &mut block);
                    s.effects = fx;
                    if let Ok(mut m) = monitor.try_lock() {
                        m.extend(block.iter().copied());
                    }
                }
            },
            |e| eprintln!("microphone error: {e}"),
            None,
        );
        let started = stream.map_err(|e| e.to_string()).and_then(|st| st.play().map(|_| st).map_err(|e| e.to_string()));
        match started {
            Ok(st) => {
                self.stream = Some(st);
                self.error = None;
            }
            Err(e) => self.error = Some(format!("The microphone can't be opened: {e}")),
        }
    }


    /// Loudest input since the last call (0..1).
    pub fn take_level(&self) -> f32 {
        self.shared.lock().map(|mut s| std::mem::take(&mut s.level)).unwrap_or(0.0)
    }

    pub fn sync(&self, effects: &[Effect], monitor: bool) {
        if let Ok(mut s) = self.shared.lock() {
            s.effects = effects.to_vec();
            s.monitor = monitor;
        }
    }

    pub fn start(&mut self, at: f64) {
        self.start_time = at;
        if let Ok(mut s) = self.shared.lock() {
            s.take.clear();
            s.recording = true;
        }
    }

    /// Stop and return the dry take (mono) and where it starts on the timeline.
    pub fn stop(&mut self) -> (Vec<f32>, f64) {
        let take = self.shared.lock().map(|mut s| {
            s.recording = false;
            std::mem::take(&mut s.take)
        });
        (take.unwrap_or_default(), self.start_time)
    }

    pub fn seconds(&self) -> f64 {
        self.shared.lock().map(|s| s.take.len() as f64 / RATE as f64).unwrap_or(0.0)
    }
}

/// Ready-made mic chains.
fn presets() -> Vec<(&'static str, Vec<Effect>)> {
    let set = |kind: EffectKind, vals: &[(&str, f64)]| {
        let mut e = Effect::new(kind);
        for (name, v) in vals {
            if let Some(i) = kind.params().iter().position(|d| d.name == *name) {
                e.params[km_core::fx::slots(kind, i).start] = km_core::anim::Prop::new(*v);
            }
        }
        e
    };
    vec![
        ("Clean voice", vec![set(EffectKind::NoiseReduction, &[]), set(EffectKind::Equalizer, &[("Low cut", 90.0), ("High gain", 3.0)]), set(EffectKind::Compressor, &[]), set(EffectKind::Limiter, &[])]),
        ("Auto-Tune", vec![set(EffectKind::AutoTune, &[("Retune speed", 0.0)]), set(EffectKind::Reverb, &[("Mix", 15.0)])]),
        ("Radio", vec![set(EffectKind::Equalizer, &[("Low cut", 400.0), ("High cut", 3200.0), ("Mid gain", 6.0)]), set(EffectKind::Distortion, &[("Drive", 6.0), ("Mix", 40.0)])]),
        ("Deep", vec![set(EffectKind::PitchShift, &[("Semitones", -5.0)])]),
        ("Chipmunk", vec![set(EffectKind::PitchShift, &[("Semitones", 7.0)])]),
        ("Hall", vec![set(EffectKind::Reverb, &[("Room size", 90.0), ("Mix", 40.0)])]),
    ]
}

/// The effects list with editable values (no keyframes: the mic is live).
fn chain_ui(ui: &mut egui::Ui, fx: &mut Vec<Effect>) {
    let mut remove = None;
    for (n, e) in fx.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let color = if e.enabled { TEXT } else { MUTED };
            ui.checkbox(&mut e.enabled, RichText::new(e.kind.name()).font(theme::medium(12.0)).color(color));
            if ui.small_button("Remove").clicked() {
                remove = Some(n);
            }
        });
        let kind = e.kind;
        for (i, d) in kind.params().iter().enumerate() {
            let slot = km_core::fx::slots(kind, i).start;
            ui.horizontal(|ui| {
                ui.add_space(22.0);
                ui.allocate_ui_with_layout(vec2(110.0, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(RichText::new(d.name).font(theme::body(12.0)).color(TEXT2));
                });
                let mut v = e.params[slot].v;
                match d.ui {
                    ParamUi::Choice(opts) => {
                        let cur = opts.get(v.round() as usize).copied().unwrap_or("");
                        egui::ComboBox::from_id_salt(("vfx", e.id, i)).selected_text(cur).show_ui(ui, |ui| {
                            for (k, o) in opts.iter().enumerate() {
                                if ui.selectable_label(k == v.round() as usize, *o).clicked() {
                                    v = k as f64;
                                }
                            }
                        });
                    }
                    _ => {
                        widgets::hot_value(ui, ("vfx", e.id, i), &mut v, d.speed, d.decimals, d.unit);
                    }
                }
                e.params[slot].v = v.clamp(d.min, d.max);
            });
        }
        ui.add_space(4.0);
    }
    if let Some(n) = remove {
        fx.remove(n);
    }
}

/// The Voice Over panel.
pub fn panel(ui: &mut egui::Ui, voice: &mut Voice, fx: &mut Vec<Effect>, monitor_buf: &Arc<Mutex<VecDeque<f32>>>, doc: &mut Doc, actions: &mut Vec<Action>) {
    let mon_id = egui::Id::unique("voice_monitor");
    let mut monitor: bool = ui.data(|d| d.get_temp(mon_id)).unwrap_or(false); // off: speakers would feed back into the mic
    if !voice.tried {
        voice.open(None, Arc::clone(monitor_buf));
    }
    widgets::header(ui, "Microphone");
    ui.horizontal(|ui| {
        let shown = voice.device.clone().unwrap_or_else(|| "Default microphone".into());
        egui::ComboBox::from_id_salt("voice_device").selected_text(shown).width(220.0).show_ui(ui, |ui| {
            if ui.selectable_label(false, "Default microphone").clicked() {
                voice.open(None, Arc::clone(monitor_buf));
            }
            for n in input_names() {
                if ui.selectable_label(voice.device.as_deref() == Some(n.as_str()), &n).clicked() {
                    voice.open(Some(&n), Arc::clone(monitor_buf));
                }
            }
        });
        if !voice.is_open() && ui.button("Turn on").clicked() {
            voice.open(None, Arc::clone(monitor_buf));
        }
    });
    if let Some(e) = &voice.error {
        ui.label(RichText::new(e).font(theme::body(12.0)).color(theme::AMBER));
        ui.horizontal(|ui| {
            // Windows' own pages for plugging in a mic and letting apps use it
            if ui.button("Sound settings").clicked() {
                let _ = std::process::Command::new("cmd").args(["/C", "start", "ms-settings:sound"]).spawn();
            }
            if ui.button("Microphone privacy").clicked() {
                let _ = std::process::Command::new("cmd").args(["/C", "start", "ms-settings:privacy-microphone"]).spawn();
            }
            if ui.button("Try again").clicked() {
                voice.open(None, Arc::clone(monitor_buf));
            }
        });
    }
    // input meter
    let level = voice.take_level();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(300.0), 8.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 2.0, theme::DEEP);
    let w = (level.max(1e-4).log10() * 20.0 + 60.0).clamp(0.0, 60.0) / 60.0;
    let color = if level > 0.9 { egui::Color32::from_rgb(0xD9, 0x5B, 0x5B) } else { egui::Color32::from_rgb(0x3C, 0xC8, 0x6E) };
    ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(r.width() * w, r.height())), 2.0, color);
    if voice.is_open() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
    }
    ui.add_space(6.0);
    ui.checkbox(&mut monitor, "Hear myself (use headphones)");
    ui.checkbox(&mut voice.play_along, "Play the timeline while recording");
    ui.add_space(8.0);

    let rec = voice.recording();
    ui.horizontal(|ui| {
        let label = if rec { format!("Stop  {:.1} s", voice.seconds()) } else { "Record".into() };
        let b = egui::Button::new(RichText::new(label).font(theme::medium(13.0)).color(egui::Color32::WHITE)).fill(egui::Color32::from_rgb(0xD9, 0x3B, 0x3B)).min_size(vec2(110.0, 28.0));
        if ui.add_enabled(voice.is_open() || rec, b).on_hover_text(crate::keys::label(crate::keys::Cmd::VoiceOver)).clicked() {
            if rec {
                let (take, at) = voice.stop();
                doc.playing = false;
                actions.push(Action::FinishVoice { take, at, effects: fx.clone() });
            } else {
                voice.start(doc.time);
                if voice.play_along {
                    doc.playing = true;
                }
            }
        }
        if rec {
            ui.ctx().request_repaint();
        } else {
            ui.label(RichText::new(format!("starts at {:.2} s", doc.time)).font(theme::body(12.0)).color(MUTED));
        }
    });
    ui.add_space(12.0);

    widgets::header(ui, "Effects on the microphone");
    ui.horizontal_wrapped(|ui| {
        for (name, chain) in presets() {
            if ui.button(name).on_hover_text("Use this chain").clicked() {
                *fx = chain;
            }
        }
    });
    ui.add_space(4.0);
    chain_ui(ui, fx);
    ui.menu_button(RichText::new("Add effect").font(theme::body(12.0)).color(widgets::hot_color()), |ui| {
        for k in EffectKind::ALL.into_iter().filter(|k| k.is_audio()) {
            if ui.button(k.name()).on_hover_text(k.about()).clicked() {
                fx.push(Effect::new(k));
                ui.close();
            }
        }
    });
    ui.label(RichText::new("The take is saved without effects; the new layer gets these effects, so you can still change them").font(theme::body(11.0)).color(MUTED));
    ui.data_mut(|d| d.insert_temp(mon_id, monitor));
    voice.sync(fx, monitor);
}

/// Where takes are saved: a "Voice over" folder next to the project (or in the app's folder).
pub fn take_path(project: Option<&std::path::Path>) -> PathBuf {
    let dir = match project.and_then(|p| p.parent()) {
        Some(d) => d.join("Voice over"),
        None => km_core::settings::Settings::path().with_file_name("Voice over"),
    };
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    dir.join(format!("take-{secs}.wav"))
}
