#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
// the engine shared with the mobile app; re-exported so `crate::render::…` paths stay as they were
pub use km_engine::{ai, audio, flow, fonts, fxgpu, media, model, render, theme};
mod editor;
mod export_ui;
mod expr_ui;
mod home;
mod keys;
mod motionpath;
mod mcp;
mod queue;
mod settings_ui;
mod shapes_ui;
mod tracker;
mod view3d;
mod voice;
mod widgets;

pub const LOGO_PNG: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/khaos-k.png"));

fn main() -> eframe::Result {
    // Prefer Direct3D 12 on the discrete GPU unless the user overrides it (WGPU_BACKEND / WGPU_POWER_PREF).
    // FXC is the shader compiler every Windows has: left to choose, wgpu takes DXC where a Vulkan SDK
    // brought it, and a shader FXC refuses then crashes only on everyone else's PC
    for (k, v) in [("WGPU_BACKEND", if cfg!(windows) { "dx12" } else { "primary" }), ("WGPU_POWER_PREF", "high"), ("WGPU_DX12_COMPILER", "fxc")] {
        if std::env::var_os(k).is_none() {
            // SAFETY: set once at startup, before any other thread exists
            unsafe { std::env::set_var(k, v) };
        }
    }
    let icon = image::load_from_memory(LOGO_PNG).expect("logo png").to_rgba8();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Khaos Motion")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([1024.0, 640.0])
            .with_drag_and_drop(true)
            .with_maximized(true)
            .with_decorations(false) // one title bar, drawn by the app (app::title_bar)
            .with_icon(egui::IconData { width: icon.width(), height: icon.height(), rgba: icon.into_raw() }),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native("Khaos Motion", options, Box::new(|cc| Ok(Box::new(app::KhaosApp::new(cc)))))
}
