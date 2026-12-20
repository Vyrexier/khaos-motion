//! Khaos Motion core: data model, keyframes, project files and settings. No UI here.
#![recursion_limit = "256"]
pub mod anim;
pub mod beat;
pub mod dsp;
pub mod export;
pub mod expr;
pub mod file;
pub mod fx;
pub mod mcp;
pub mod mcp_edit;
pub mod memory;
pub mod mesh;
pub mod motion;
pub mod particles;
pub mod path;
pub mod project;
pub mod queue;
pub mod rig;
pub mod settings;
pub mod shape;
pub mod three;
pub mod track;
pub mod transition;

pub const APP_NAME: &str = "Khaos Motion";
pub const APP_DIR: &str = "KhaosMotion";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DONATE_URL: &str = "https://ezdn.app/kaicode";

/// `KHAOS_MOTION_HOME` keeps settings, autosaves and cache in one folder (portable use, and tests
/// that must not touch the real user's data).
pub fn home_override() -> Option<std::path::PathBuf> {
    std::env::var_os("KHAOS_MOTION_HOME").filter(|v| !v.is_empty()).map(std::path::PathBuf::from)
}
