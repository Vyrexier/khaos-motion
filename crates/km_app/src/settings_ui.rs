//! Settings screen (Vault: 27 - Screen Settings). Every change applies at once and saves itself.
use crate::app::{Action, KhaosApp};
use crate::home::nav_item;
use crate::theme::{self, BG, DEEP, LINE, MUTED, TEXT, TEXT2};
use crate::widgets;
use egui::{Frame, Margin, RichText, Stroke};
use km_core::memory::{GB, frame_bytes, ram_budget};
use km_core::settings::{Settings, UiAnimation};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    General,
    Appearance,
    Timeline,
    Performance,
    Render,
    Shortcuts,
    Plugins,
    About,
}

const PAGES: [(Page, &str); 8] = [
    (Page::General, "General"),
    (Page::Appearance, "Appearance"),
    (Page::Timeline, "Timeline"),
    (Page::Performance, "Performance"),
    (Page::Render, "Render"),
    (Page::Shortcuts, "Shortcuts"),
    (Page::Plugins, "Plugins"),
    (Page::About, "About"),
];

pub fn show(ui: &mut egui::Ui, app: &mut KhaosApp) {
    let recording = crate::keys::recording(ui.ctx()).is_some();
    if !recording && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.actions.push(Action::CloseSettings);
    }
    egui::Panel::left("settings_nav")
        .exact_size(220.0)
        .resizable(false)
        .frame(Frame::new().fill(DEEP).inner_margin(Margin::symmetric(12, 16)).stroke(Stroke::new(1.0, LINE)))
        .show(ui, |ui| {
            if ui.button("Back").clicked() {
                app.actions.push(Action::CloseSettings);
            }
            ui.add_space(16.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            for (page, label) in PAGES {
                if nav_item(ui, label, app.settings_page == page).clicked() {
                    app.settings_page = page;
                }
            }
        });
    egui::CentralPanel::default()
        .frame(Frame::new().fill(BG).inner_margin(Margin { left: 40, right: 40, top: 28, bottom: 28 }))
        .show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(640.0);
                let title = PAGES.iter().find(|p| p.0 == app.settings_page).map(|p| p.1).unwrap_or("");
                ui.label(RichText::new(title).font(theme::medium(28.0)).color(TEXT));
                ui.add_space(20.0);
                let total_ram = app.total_ram;
                let s = &mut app.settings;
                match app.settings_page {
                    Page::General => general(ui, s),
                    Page::Appearance => appearance(ui, s),
                    Page::Timeline => timeline(ui, s),
                    Page::Performance => performance(ui, s, total_ram),
                    Page::Render => render(ui, s),
                    Page::Shortcuts => shortcuts(ui, s),
                    Page::Plugins => note(ui, "Luau plugins arrive in phase 4"),
                    Page::About => about(ui, &app.audio.device),
                }
                ui.add_space(24.0);
                if !matches!(app.settings_page, Page::About | Page::Shortcuts | Page::Plugins) && ui.button("Reset this page").clicked() {
                    let d = Settings::default();
                    let s = &mut app.settings;
                    match app.settings_page {
                        Page::General => s.general = km_core::settings::General { first_run_done: true, ..d.general },
                        Page::Appearance => s.appearance = d.appearance,
                        Page::Timeline => s.timeline = d.timeline,
                        Page::Performance => s.performance = d.performance,
                        // keep the user's presets: they're not a "setting" to reset by accident
                        Page::Render => s.render = km_core::settings::Render { presets: std::mem::take(&mut s.render.presets), ..d.render },
                        _ => {}
                    }
                }
            });
        });
}

fn setting(ui: &mut egui::Ui, label: &str, help: &str, control: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(320.0);
            ui.label(RichText::new(label).color(TEXT));
            if !help.is_empty() {
                ui.label(RichText::new(help).font(theme::body(12.0)).color(MUTED));
            }
        });
        control(ui);
    });
    ui.add_space(14.0);
}

fn render(ui: &mut egui::Ui, s: &mut Settings) {
    let r = &mut s.render;
    setting(ui, "Webhook URL", "Gets a JSON message when renders start, progress, finish or fail. Works with Discord and Slack webhooks, or your own server", |ui| {
        ui.vertical(|ui| {
            ui.add(egui::TextEdit::singleline(&mut r.webhook_url).hint_text("https://…").desired_width(280.0));
            ui.horizontal(|ui| {
                let ok = r.webhook_url.trim().starts_with("http");
                if ui.add_enabled(ok, egui::Button::new("Send test")).clicked() {
                    crate::queue::send_webhook(&r.webhook_url, "test", serde_json::json!({}), "Khaos Motion: webhook works");
                }
                if !r.webhook_url.trim().is_empty() && !ok {
                    ui.label(RichText::new("must start with http").font(theme::body(11.0)).color(theme::AMBER));
                }
            });
        });
    });
    setting(ui, "Progress messages", "Also send one every 10%", |ui| {
        ui.checkbox(&mut r.notify_progress, "");
    });
    setting(ui, "Save exports to", "Empty: next to the project file", |ui| {
        ui.horizontal(|ui| {
            let shown = r.output_dir.as_ref().map(|d| d.display().to_string()).unwrap_or_else(|| "Next to the project".into());
            ui.label(RichText::new(shown).font(theme::body(12.0)).color(TEXT2));
            if ui.button("Choose…").clicked()
                && let Some(d) = rfd::FileDialog::new().pick_folder()
            {
                r.output_dir = Some(d);
            }
            if r.output_dir.is_some() && ui.button("Clear").clicked() {
                r.output_dir = None;
            }
        });
    });
    if !r.presets.is_empty() {
        setting(ui, "Your presets", "Made with Save as preset in the Export dialog", |ui| {
            ui.vertical(|ui| {
                let mut remove = None;
                for (k, p) in r.presets.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&p.name).color(TEXT));
                        if ui.small_button("Delete").clicked() {
                            remove = Some(k);
                        }
                    });
                }
                if let Some(k) = remove {
                    r.presets.remove(k);
                }
            });
        });
    }
}

/// Every command with its keys: click a key to remove it, + to record another, Reset for the defaults.
fn shortcuts(ui: &mut egui::Ui, s: &mut Settings) {
    use crate::keys::{self, ALL, Cmd};
    let rec_id = keys::recording_id();
    let mut recording: Option<Cmd> = keys::recording(ui.ctx());
    if let Some(cmd) = recording {
        let got = ui.input(|i| i.events.iter().find_map(|e| match e {
            // a modifier on its own (Ctrl, Shift …) is part of a combination, not the key
            egui::Event::Key { key, pressed: true, modifiers, .. }
                if !matches!(
                    key,
                    egui::Key::ShiftLeft | egui::Key::ShiftRight | egui::Key::ControlLeft | egui::Key::ControlRight | egui::Key::AltLeft | egui::Key::AltRight | egui::Key::SuperLeft | egui::Key::SuperRight
                ) =>
            {
                Some((*key, *modifiers))
            }
            // the system turns these into clipboard events instead of keys
            egui::Event::Cut => Some((egui::Key::X, egui::Modifiers::COMMAND)),
            egui::Event::Copy => Some((egui::Key::C, egui::Modifiers::COMMAND)),
            egui::Event::Paste(_) => Some((egui::Key::V, egui::Modifiers::COMMAND)),
            _ => None,
        }));
        if let Some((k, m)) = got {
            if !(k == egui::Key::Escape && m.is_none()) {
                let mut b = keys::bindings(&s.shortcuts, cmd);
                let combo = keys::format(m, k);
                if !b.contains(&combo) {
                    b.push(combo);
                }
                s.shortcuts.insert(keys::info(cmd).id.into(), b);
            }
            recording = None;
            // the key that was recorded must not also close Settings (Esc) or reach the app
            ui.input_mut(|i| i.events.clear());
        }
    }
    note(ui, "Click + and press the keys (Esc cancels). Click a key to remove it. A command can have several keys");
    ui.add_space(8.0);
    let mut group = "";
    for info in ALL {
        if info.group != group {
            group = info.group;
            ui.add_space(10.0);
            ui.label(RichText::new(group).font(theme::medium(13.0)).color(TEXT2));
            ui.add_space(2.0);
        }
        let binds = keys::bindings(&s.shortcuts, info.cmd);
        ui.horizontal(|ui| {
            // fixed column so every command's keys line up
            let (r, _) = ui.allocate_exact_size(egui::vec2(230.0, 22.0), egui::Sense::hover());
            ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, info.label, theme::body(13.0), TEXT);
            let mut remove = None;
            for (k, b) in binds.iter().enumerate() {
                let clash = keys::conflicts(&s.shortcuts, info.cmd, b);
                let color = if clash.is_empty() { widgets::hot_color() } else { theme::AMBER };
                let tip = if clash.is_empty() { "Click to remove".to_string() } else { format!("Also used by {}. Click to remove", clash.join(", ")) };
                if ui.add(egui::Button::new(RichText::new(b.replace('+', " ")).font(theme::mono(11.0)).color(color))).on_hover_text(tip).clicked() {
                    remove = Some(k);
                }
            }
            if let Some(k) = remove {
                let mut b = binds.clone();
                b.remove(k);
                s.shortcuts.insert(info.id.into(), b);
            }
            if recording == Some(info.cmd) {
                ui.label(RichText::new("Press keys…").font(theme::body(12.0)).color(theme::AMBER));
            } else if ui.button("+").on_hover_text("Add a key").clicked() {
                recording = Some(info.cmd);
            }
            if s.shortcuts.contains_key(info.id) && ui.small_button("Reset").clicked() {
                s.shortcuts.remove(info.id);
            }
        });
    }
    ui.add_space(12.0);
    if !s.shortcuts.is_empty() && ui.button("Reset all shortcuts").clicked() {
        s.shortcuts.clear();
    }
    let frame = ui.ctx().cumulative_frame_nr();
    ui.data_mut(|d| d.insert_temp(rec_id, recording.map(|c| (c, frame))));
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(MUTED));
}

fn general(ui: &mut egui::Ui, s: &mut Settings) {
    let g = &mut s.general;
    setting(ui, "Autosave every", "Only when something changed. Autosaves survive clearing the cache", |ui| {
        let mut v = g.autosave_minutes as f64;
        if widgets::slider(ui, &mut v, 1.0..=30.0, 1.0, 0, " min") {
            g.autosave_minutes = v.round() as _;
        }
    });
    setting(ui, "Undo steps", "", |ui| {
        ui.add(egui::DragValue::new(&mut g.undo_steps).range(10..=5000));
    });
    setting(ui, "On launch", "", |ui| {
        if theme::segment(ui, !g.open_last_project, "Show Home").clicked() {
            g.open_last_project = false;
        }
        if theme::segment(ui, g.open_last_project, "Open last project").clicked() {
            g.open_last_project = true;
        }
    });
    setting(
        ui,
        "Auto update",
        "Before opening, the launcher checks GitHub for a new version and shows what changed. Off: opens at once, never checks",
        |ui| {
            ui.checkbox(&mut g.auto_update, "");
        },
    );
    setting(
        ui,
        "AI tools (MCP)",
        "Lets AI apps on this computer (Claude, Cursor …) build and edit projects in this window. Every change can be undone",
        |ui| {
            ui.vertical(|ui| {
            ui.checkbox(&mut g.ai_tools, "");
            if g.ai_tools {
                let exe = std::env::current_exe().map(|p| p.with_file_name("khaos-motion-mcp.exe")).unwrap_or_default();
                let path = exe.display().to_string();
                let desktop = serde_json::json!({ "mcpServers": { "khaos-motion": { "command": path } } });
                ui.horizontal(|ui| {
                    if ui.button("Copy for Claude Desktop").on_hover_text("Paste into claude_desktop_config.json").clicked() {
                        ui.ctx().copy_text(serde_json::to_string_pretty(&desktop).unwrap_or_default());
                    }
                    if ui.button("Copy for Claude Code").on_hover_text("Run in a terminal").clicked() {
                        ui.ctx().copy_text(format!("claude mcp add khaos-motion -- \"{path}\""));
                    }
                });
                if !exe.is_file() {
                    ui.label(RichText::new("khaos-motion-mcp.exe isn't next to the app").font(theme::body(11.0)).color(theme::AMBER));
                }
            }
        });
        },
    );
    if ui.button("Clear recent projects").clicked() {
        s.recent.clear();
    }
}

fn appearance(ui: &mut egui::Ui, s: &mut Settings) {
    let a = &mut s.appearance;
    setting(ui, "Interface size", "Larger sizes suit 2K and 4K screens", |ui| {
        for v in [1.0, 1.25, 1.5] {
            if theme::segment(ui, (a.ui_scale - v).abs() < 0.01, &format!("{}%", (v * 100.0) as u32)).clicked() {
                a.ui_scale = v;
            }
        }
    });
    setting(ui, "App animation", "Panels, dialogs and hovers. Never delays what you do", |ui| {
        for (v, label) in [(UiAnimation::On, "On"), (UiAnimation::Reduced, "Reduced"), (UiAnimation::Off, "Off")] {
            if theme::segment(ui, a.animation == v, label).clicked() {
                a.animation = v;
            }
        }
    });
    if a.animation == UiAnimation::On {
        use km_core::settings::{MotionBounce, MotionTempo};
        setting(ui, "Animation speed", "", |ui| {
            let mut v = a.animation_speed as f64;
            if widgets::slider(ui, &mut v, 0.5..=2.0, 0.25, 2, "×") {
                a.animation_speed = v as f32;
            }
        });
        setting(ui, "Tempo", "Quick plays the same motions in less time: menus open in about 250 ms", |ui| {
            for (v, label) in [(MotionTempo::Default, "Default"), (MotionTempo::Quick, "Quick")] {
                if theme::segment(ui, a.motion_tempo == v, label).clicked() {
                    a.motion_tempo = v;
                }
            }
        });
        setting(ui, "Pop", "Toggles (eye, lock…) and confirm buttons pop past their size and settle. Everything else eases in without going past", |ui| {
            for (v, label) in [(MotionBounce::None, "None"), (MotionBounce::Subtle, "Subtle"), (MotionBounce::Lively, "Lively")] {
                if theme::segment(ui, a.motion_bounce == v, label).clicked() {
                    a.motion_bounce = v;
                }
            }
        });
        for (on, name, about) in [
            (&mut a.motion_buttons, "Buttons", "Squash when pressed, swell like a drop when hovered"),
            (&mut a.motion_menus, "Menus and popups", "Grow out of the button that opened them"),
            (&mut a.motion_dialogs, "Dialogs", "Rise from a little under their size and settle"),
            (&mut a.motion_toasts, "Notifications", "Saved, Imported…: spring in from the side"),
            (&mut a.motion_rows, "Layer rows", "Unroll when a layer is twirled open, roll up when closed"),
            (&mut a.motion_tabs, "Tabs", "The open tab's line slides to the new tab, its page slides in from that side"),
            (&mut a.motion_sweep, "Page sweep", "A blue band crosses the screen at start-up and between Home and the editor"),
        ] {
            setting(ui, name, about, |ui| {
                ui.checkbox(on, "");
            });
        }
    }
}

fn timeline(ui: &mut egui::Ui, s: &mut Settings) {
    let t = &mut s.timeline;
    setting(ui, "Default frame rate", "Used by the size cards on Home", |ui| {
        for fps in [24.0, 25.0, 30.0, 60.0] {
            if theme::segment(ui, t.default_fps == fps, &format!("{fps}")).clicked() {
                t.default_fps = fps;
            }
        }
    });
    setting(ui, "Default length", "", |ui| {
        ui.add(egui::DragValue::new(&mut t.default_duration).range(0.1..=3600.0).speed(0.1).suffix(" s"));
    });
    setting(ui, "New keyframes", "How a keyframe eases when you first add it", |ui| {
        if theme::segment(ui, !t.new_keys_easy, "Linear").clicked() {
            t.new_keys_easy = false;
        }
        if theme::segment(ui, t.new_keys_easy, "Easy ease").clicked() {
            t.new_keys_easy = true;
        }
    });
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / GB as f64)
}

fn performance(ui: &mut egui::Ui, s: &mut Settings, total: u64) {
    let p = &mut s.performance;
    setting(ui, "RAM Khaos Motion may use", &format!("This computer has {}", gb(total)), |ui| {
        let mut v = p.ram_percent as f64;
        if widgets::slider(ui, &mut v, 25.0..=90.0, 1.0, 0, "%") {
            p.ram_percent = v.round() as _;
        }
    });
    setting(ui, "Always leave for other apps", "", |ui| {
        ui.add(egui::DragValue::new(&mut p.ram_reserve_gb).range(0..=64).suffix(" GB"));
    });
    let budget = ram_budget(total, p.ram_percent, p.ram_reserve_gb);
    let frames = budget.saturating_sub(GB) / frame_bytes(1080, 1920);
    Frame::new().fill(theme::PANEL).stroke(Stroke::new(1.0, LINE)).corner_radius(theme::R_CARD).inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(format!("Usable: {}", gb(budget))).font(theme::mono(13.0)).color(TEXT));
        ui.label(RichText::new(format!("About {frames} cached Shorts frames, {:.0} s at 30 fps", frames as f64 / 30.0)).color(TEXT2));
    });
    ui.add_space(18.0);
    setting(ui, "Graphics memory", "Share of the GPU's memory for textures and effects", |ui| {
        let mut v = p.vram_percent as f64;
        if widgets::slider(ui, &mut v, 25.0..=95.0, 1.0, 0, "%") {
            p.vram_percent = v.round() as _;
        }
    });
    setting(ui, "Cache frames when idle", "While you're not doing anything, the work area renders into the cache (green bar) so it plays smoothly", |ui| {
        ui.checkbox(&mut p.idle_cache, "");
    });
    setting(ui, "Disk cache size", "Frames that don't fit in RAM go to disk (blue bar); emptied when the app closes", |ui| {
        ui.add(egui::DragValue::new(&mut p.disk_cache_gb).range(1..=2000).suffix(" GB"));
    });
    let dir = p.cache_dir.clone().unwrap_or_else(|| km_core::file::data_dir().join("Cache"));
    setting(ui, "Cache folder", "An SSD is best", |ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(dir.display().to_string()).font(theme::mono(11.0)).color(TEXT2));
            ui.horizontal(|ui| {
                if ui.button("Choose…").clicked()
                    && let Some(d) = rfd::FileDialog::new().pick_folder()
                {
                    p.cache_dir = Some(d);
                }
                if p.cache_dir.is_some() && ui.button("Use default").clicked() {
                    p.cache_dir = None;
                }
            });
        });
    });
    ui.label(RichText::new("The renderer that uses these limits arrives in phase 2").font(theme::body(12.0)).color(MUTED));
}

fn about(ui: &mut egui::Ui, sound_device: &str) {
    ui.label(RichText::new(format!("Khaos Motion {}", km_core::APP_VERSION)).color(TEXT));
    ui.label(RichText::new("A free motion graphics editor by KHAOS CLIP").color(TEXT2));
    ui.add_space(6.0);
    // updates come through Khaos Motion Setup, installed next to the app; it shows the change log
    // and asks Update or Keep version (your open project is not touched: it waits until you close)
    let setup = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("khaos-motion-setup.exe"))).filter(|p| p.is_file());
    match setup {
        Some(p) => {
            if ui.button("Check for updates").clicked() {
                let _ = std::process::Command::new(p).arg("--update").spawn();
            }
        }
        None => {
            ui.label(RichText::new("Updates: this copy wasn't installed with Khaos Motion Setup. Get it from github.com/Vyrexier/khaos-motion/releases").font(theme::body(12.0)).color(MUTED));
        }
    }
    ui.add_space(8.0);
    ui.label(RichText::new("Free software under the GNU General Public License v3 or later, with additional terms (ADDITIONAL-TERMS.md). You can use, share and change it; changed versions you share must stay open under the same license and keep the credit below. The name and the K logo are not part of that license").font(theme::body(12.0)).color(TEXT2));
    ui.label(RichText::new("Based on Khaos Motion by KHAOS CLIP — https://github.com/Vyrexier/khaos-motion").font(theme::body(12.0)).color(TEXT));
    ui.label(RichText::new("Videos and projects you make with it are yours, commercial use included, no credit needed").font(theme::body(12.0)).color(MUTED));
    ui.label(RichText::new("Uses FFmpeg under the LGPL").font(theme::body(12.0)).color(MUTED));
    ui.label(RichText::new(format!("Sound output: {sound_device}")).font(theme::body(12.0)).color(MUTED));
    ui.add_space(12.0);
    ui.label(RichText::new("Fonts: Bricolage Grotesque, Geist Mono and Noto Sans Thai, under the SIL Open Font License").font(theme::body(12.0)).color(MUTED));
    ui.label(RichText::new(format!("Settings file: {}", Settings::path().display())).font(theme::mono(11.0)).color(MUTED));
}

/// One-time welcome (Vault: 23 - Screen First Run). Language is English only, so two choices remain.
pub fn first_run(ui: &mut egui::Ui, s: &mut Settings, done: &mut bool) {
    ui.set_width(440.0);
    ui.label(RichText::new("Welcome to Khaos Motion").font(theme::medium(20.0)).color(TEXT));
    ui.add_space(4.0);
    ui.label(RichText::new("Two quick choices. You can change both in Settings").color(TEXT2));
    ui.add_space(16.0);
    ui.label(RichText::new("Interface size").color(TEXT));
    ui.horizontal(|ui| {
        for v in [1.0, 1.25, 1.5] {
            if theme::segment(ui, (s.appearance.ui_scale - v).abs() < 0.01, &format!("{}%", (v * 100.0) as u32)).clicked() {
                s.appearance.ui_scale = v;
            }
        }
    });
    ui.add_space(12.0);
    ui.label(RichText::new("App animation").color(TEXT));
    ui.horizontal(|ui| {
        for (v, label) in [(UiAnimation::On, "On"), (UiAnimation::Reduced, "Reduced"), (UiAnimation::Off, "Off")] {
            if theme::segment(ui, s.appearance.animation == v, label).clicked() {
                s.appearance.animation = v;
            }
        }
    });
    ui.add_space(20.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if crate::widgets::dialog_button(ui, "Start", true).clicked() {
            *done = true;
        }
        if crate::widgets::dialog_button(ui, "Skip", false).clicked() {
            *done = true;
        }
    });
}
