//! The two small panels: Project (comps and media of the file, like the desktop's Project
//! panel) and Audio (layers with sound, separate audio, beat analysis, and audio-to-keyframes).
use super::{Ctx, Out};
use crate::ui::{self, Icon};
use egui::{Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use km_core::project::{LayerKind, Marker, Project, Slider};
use km_engine::theme::{self, BRAND_TEXT, MUTED, TEXT, TEXT2};
use crate::ui::LINE;
use std::collections::HashMap;
use std::path::PathBuf;
use uuid::Uuid;

fn list_row(ui: &mut Ui, ic: Icon, name: &str, meta: &str, on: bool) -> egui::Response {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(r, 0.0, crate::ui::SELECTED);
    }
    ui::icon(p, Rect::from_center_size(pos2(r.min.x + 24.0, r.center().y), vec2(16.0, 16.0)), ic, TEXT2);
    ui::text_fit(p, pos2(r.min.x + 42.0, r.center().y), name, theme::body(13.0), TEXT, w - 150.0);
    p.text(pos2(r.max.x - 12.0, r.center().y), egui::Align2::RIGHT_CENTER, meta, theme::mono(11.0), MUTED);
    p.hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0, LINE));
    resp
}

/// Separate a media layer's sound into its own audio-only layer right underneath, muting the video.
pub fn separate_audio(project: &mut Project, id: Uuid) -> Result<Uuid, String> {
    let cp = project.comp_mut();
    let pos = cp.layers.iter().position(|l| l.id == id).ok_or("Layer not found")?;
    let src = &cp.layers[pos];
    if src.audio_only {
        return Err("This layer is already audio-only".into());
    }
    if !matches!(src.kind, LayerKind::Media { .. }) {
        return Err("Only video/media layers have sound to separate".into());
    }
    let mut audio_layer = src.clone();
    audio_layer.id = Uuid::new_v4();
    audio_layer.name = format!("{} (Audio)", src.name);
    audio_layer.audio_only = true;
    audio_layer.audio_on = true;
    audio_layer.effects.retain(|e| e.kind.is_audio());
    audio_layer.masks.clear();
    let aid = audio_layer.id;
    cp.layers[pos].audio_on = false;
    cp.layers.insert((pos + 1).min(cp.layers.len()), audio_layer);
    Ok(aid)
}

struct AudioSpan {
    samples: std::sync::Arc<Vec<f32>>,
    origin: f64,
    start: f64,
    end: f64,
}

fn decoded_audio(project: &Project, cache: Option<&HashMap<PathBuf, km_engine::audio::Decoded>>, id: Uuid) -> Result<AudioSpan, String> {
    let l = project.comp().layers.iter().find(|l| l.id == id).ok_or("Layer not found")?;
    let LayerKind::Media { media: mid } = l.kind else {
        return Err("Pick a video or audio layer first".into());
    };
    let m = project.media.iter().find(|m| m.id == mid).ok_or("Media file not found")?;
    let samples = if let Some(d) = cache.and_then(|c| c.get(&m.path)) {
        std::sync::Arc::clone(&d.samples)
    } else {
        km_engine::audio::decode(&m.path).map_err(|e| format!("Audio decode failed: {e}"))?.samples
    };
    if samples.is_empty() {
        return Err("This clip has no audio track".into());
    }
    let origin = l.source_origin.unwrap_or(l.start);
    Ok(AudioSpan { samples, origin, start: l.start, end: l.end })
}

/// Detect beats in a media/audio layer and place amber beat markers onto that layer.
pub fn analyze_beats(project: &mut Project, cache: Option<&HashMap<PathBuf, km_engine::audio::Decoded>>, id: Uuid, sensitivity: f32) -> Result<usize, String> {
    let sp = decoded_audio(project, cache, id)?;
    let hits = km_core::beat::beats(&sp.samples, km_engine::audio::RATE, sensitivity);
    let Some(l) = project.comp_mut().layers.iter_mut().find(|l| l.id == id) else {
        return Err("Layer not found".into());
    };
    l.markers.retain(|m| m.label != "Beat");
    let mut added = 0usize;
    for bt in hits {
        let ct = sp.origin + bt;
        if ct >= sp.start - 1e-4 && ct <= sp.end + 1e-4 {
            l.markers.push(Marker { t: ct, label: "Beat".into() });
            added += 1;
        }
    }
    l.markers.sort_by(|a, b| a.t.total_cmp(&b.t));
    Ok(added)
}

/// Convert a layer's audio amplitude into an "Audio Amplitude" Null layer with Left/Right/Both sliders.
pub fn audio_to_keyframes(project: &mut Project, cache: Option<&HashMap<PathBuf, km_engine::audio::Decoded>>, id: Uuid) -> Result<(Uuid, usize), String> {
    let sp = decoded_audio(project, cache, id)?;
    let fps = project.comp().fps;
    let lv = km_core::beat::levels(&sp.samples, km_engine::audio::RATE, fps);
    let n = lv.len();
    if n == 0 {
        return Err("Audio is too short".into());
    }
    let left = km_core::beat::keyed(lv.iter().map(|v| (v[0] * 100.0) as f64), sp.origin, fps);
    let right = km_core::beat::keyed(lv.iter().map(|v| (v[1] * 100.0) as f64), sp.origin, fps);
    let both = km_core::beat::keyed(lv.iter().map(|v| (v[2] * 100.0) as f64), sp.origin, fps);
    let cp = project.comp_mut();
    let nid = cp.add_layer(LayerKind::Null, "Audio Amplitude");
    if let Some(l) = cp.layers.iter_mut().find(|l| l.id == nid) {
        l.start = sp.start;
        l.end = sp.end;
        l.sliders = vec![
            Slider { name: "Left Channel".into(), prop: left },
            Slider { name: "Right Channel".into(), prop: right },
            Slider { name: "Both Channels".into(), prop: both },
        ];
    }
    Ok((nid, n))
}

pub fn project(ui: &mut Ui, r: Rect, c: &mut Ctx) {
    ui.painter().rect_filled(r, 0.0, crate::ui::BG);
    let mut pick_comp: Option<Uuid> = None;
    let mut add_comp = false;
    egui::ScrollArea::vertical().id_salt("project_panel").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let main = c.project.comp().id;
        for comp in &c.project.comps {
            if list_row(ui, Icon::Projects, &comp.name, &format!("{}×{} · {}", comp.width, comp.height, crate::timecode(comp.duration, comp.fps)), comp.id == main).clicked() {
                pick_comp = Some(comp.id);
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            if ui::chip(ui, "+ New comp", false).clicked() {
                add_comp = true;
            }
        });
        ui.add_space(6.0);
        for m in &c.project.media {
            let name = m.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "media".into());
            list_row(ui, Icon::Image, &name, "", false);
        }
        if c.project.media.is_empty() {
            ui.add_space(12.0);
            egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 0)).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new("Tap Media in the toolbar to add photos or videos from your phone").font(theme::body(12.0)).color(MUTED)).wrap());
            });
        }
    });
    if let Some(cid) = pick_comp {
        super::enter_comp(c.project, c.st, cid);
    }
    if add_comp {
        let cur = c.project.comp();
        let n = c.project.comps.len() + 1;
        let nc = km_core::project::Comp::new(&format!("Comp {n}"), cur.width, cur.height, cur.fps, cur.duration);
        let nid = nc.id;
        c.project.comps.push(nc);
        super::enter_comp(c.project, c.st, nid);
    }
}

pub fn audio(ui: &mut Ui, r: Rect, c: &mut Ctx) {
    ui.painter().rect_filled(r, 0.0, crate::ui::BG);
    let t = c.t;
    let mut act: Option<(Uuid, u8)> = None;
    egui::ScrollArea::vertical().id_salt("audio_panel").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        // preview sound for the whole comp
        let (hr, _) = ui.allocate_exact_size(vec2(w, 46.0), Sense::hover());
        ui.painter().text(pos2(hr.min.x + 16.0, hr.center().y), egui::Align2::LEFT_CENTER, "Preview sound", theme::body(14.0), TEXT);
        let mut on = !c.st.muted;
        let mut tu = ui.new_child(egui::UiBuilder::new().max_rect(hr.shrink2(vec2(10.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        if ui::toggle(&mut tu, &mut on) {
            c.st.muted = !on;
        }
        ui.painter().hline(hr.x_range(), hr.max.y - 0.5, Stroke::new(1.0, LINE));
        // beat detection sensitivity
        let (sr, _) = ui.allocate_exact_size(vec2(w, 42.0), Sense::hover());
        ui.painter().text(pos2(sr.min.x + 16.0, sr.center().y), egui::Align2::LEFT_CENTER, "Beat sensitivity", theme::body(13.0), TEXT2);
        let mut su = ui.new_child(egui::UiBuilder::new().max_rect(sr.shrink2(vec2(12.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        let mut sens_pct = (c.st.beat_sens * 100.0) as f64;
        if ui::drag_number(&mut su, &mut sens_pct, 0.5, 0, "%", Some((5.0, 100.0))).changed() {
            c.st.beat_sens = (sens_pct as f32 / 100.0).clamp(0.05, 1.0);
        }
        ui.painter().hline(sr.x_range(), sr.max.y - 0.5, Stroke::new(1.0, LINE));

        let mut any = false;
        let sounding: Vec<Uuid> = c.project.comp().layers.iter().filter(|l| c.project.has_sound(l)).map(|l| l.id).collect();
        for l in c.project.comp_mut().layers.iter_mut().filter(|l| sounding.contains(&l.id)) {
            any = true;
            let lid = l.id;
            let audio_only = l.audio_only;
            let beats_n = l.markers.iter().filter(|m| m.label == "Beat").count();
            let (row, _) = ui.allocate_exact_size(vec2(w, 46.0), Sense::hover());
            let mut ru = ui.new_child(egui::UiBuilder::new().max_rect(row.shrink2(vec2(8.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
            if ui::icon_button_sized(&mut ru, if l.audio_on { Icon::Speaker } else { Icon::Mute }, if l.audio_on { TEXT2 } else { MUTED }, vec2(40.0, 44.0), 18.0).clicked() {
                l.audio_on = !l.audio_on;
            }
            ru.label(RichText::new(&l.name).font(theme::body(13.0)).color(TEXT));
            if beats_n > 0 {
                ru.label(RichText::new(format!("{beats_n} beats")).font(theme::mono(10.5)).color(BRAND_TEXT));
            }
            ru.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut db = l.audio_levels[0].value_at(t);
                if ui::drag_number(ui, &mut db, 0.1, 1, " dB", Some((-60.0, 12.0))).changed() {
                    for ch in l.audio_levels.iter_mut() {
                        ch.set_at(t, db);
                    }
                }
            });
            if matches!(l.kind, LayerKind::Comp { .. }) {
                continue; // the tools read one file's sound
            }
            // desktop audio tools right under each clip
            egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 12, top: 0, bottom: 10 }).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    if !audio_only && ui::chip(ui, "Separate audio", false).clicked() {
                        act = Some((lid, 0));
                    }
                    if ui::chip(ui, "Analyze beats", beats_n > 0).clicked() {
                        act = Some((lid, 1));
                    }
                    if ui::chip(ui, "Audio → Keys", false).clicked() {
                        act = Some((lid, 2));
                    }
                    if beats_n > 0 && ui::chip(ui, "Clear beats", false).clicked() {
                        act = Some((lid, 3));
                    }
                });
            });
            ui.painter().hline(row.x_range(), ui.cursor().top(), Stroke::new(1.0, LINE));
        }
        if !any {
            ui.add_space(12.0);
            egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 0)).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new("Add a video or audio clip with the Media tool to separate audio, detect beats, or convert audio to keyframes").font(theme::body(12.0)).color(MUTED)).wrap());
            });
        }
    });
    if let Some((lid, what)) = act {
        match what {
            0 => match separate_audio(c.project, lid) {
                Ok(aid) => {
                    c.st.selected = Some(aid);
                    *c.out = Out::Toast("Audio separated into its own layer".into());
                }
                Err(e) => *c.out = Out::Toast(e),
            },
            1 => match analyze_beats(c.project, c.audio_cache, lid, c.st.beat_sens) {
                Ok(n) => {
                    *c.out = Out::Toast(format!("Found {n} beats — markers added on timeline"));
                }
                Err(e) => *c.out = Out::Toast(e),
            },
            2 => match audio_to_keyframes(c.project, c.audio_cache, lid) {
                Ok((nid, n)) => {
                    c.st.selected = Some(nid);
                    *c.out = Out::Toast(format!("Audio Amplitude layer created ({n} keyframes)"));
                }
                Err(e) => *c.out = Out::Toast(e),
            },
            _ => {
                if let Some(l) = c.project.comp_mut().layers.iter_mut().find(|l| l.id == lid) {
                    l.markers.retain(|m| m.label != "Beat");
                }
                *c.out = Out::Toast("Beat markers cleared".into());
            }
        }
    }
}
