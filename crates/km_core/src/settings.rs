//! App settings in `%APPDATA%\KhaosMotion\settings.toml`, readable and editable by hand.
//! A broken file never stops the app: it is moved aside and defaults are used.
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub general: General,
    pub appearance: Appearance,
    pub timeline: Timeline,
    pub performance: Performance,
    pub render: Render,
    pub recent: Vec<PathBuf>,
    /// the user's own keys: command id → keys like "Ctrl+Shift+D" (missing = the defaults)
    pub shortcuts: std::collections::BTreeMap<String, Vec<String>>,
    /// the microphone's effects in the Voice Over panel
    pub voice_fx: Vec<crate::fx::Effect>,
}

/// Export and Render Queue (Vault: 71 - Export & Render Queue).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Render {
    /// POSTed a JSON event when a render starts, progresses, finishes or fails (Discord, Slack, …)
    pub webhook_url: String,
    /// also send progress every 10%
    pub notify_progress: bool,
    /// where new exports go; `None` = next to the project
    pub output_dir: Option<PathBuf>,
    /// the settings and preset name last used, for the next export
    pub last: crate::export::ExportSettings,
    pub last_preset: String,
    /// the user's own presets
    pub presets: Vec<crate::export::Preset>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub autosave_minutes: u32,
    pub undo_steps: u32,
    pub open_last_project: bool,
    pub first_run_done: bool,
    /// let outside AI tools drive the app over MCP (Vault: 74 - MCP (AI control))
    pub ai_tools: bool,
    /// the launcher checks GitHub for a new version before opening the app (Vault: 73 - Setup & Updates)
    pub auto_update: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiAnimation {
    On,
    Reduced,
    Off,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub ui_scale: f32,
    pub animation: UiAnimation,
    pub animation_speed: f32,
    /// Quick: the same motions in less time (menus in ~250 ms)
    pub motion_tempo: MotionTempo,
    pub motion_bounce: MotionBounce,
    /// which parts move (Vault: 84 - Motion)
    pub motion_buttons: bool,
    pub motion_menus: bool,
    pub motion_dialogs: bool,
    pub motion_toasts: bool,
    pub motion_rows: bool,
    pub motion_sweep: bool,
    pub motion_tabs: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MotionTempo {
    Default,
    #[default]
    Quick,
}

/// How far a switched toggle or a confirm button pops past its size (everything else eases on expo).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MotionBounce {
    None,
    #[default]
    Subtle,
    Lively,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timeline {
    pub default_fps: f64,
    pub default_duration: f64,
    pub new_keys_easy: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Performance {
    pub ram_percent: u8,
    pub ram_reserve_gb: u32,
    pub vram_percent: u8,
    pub disk_cache_gb: u32,
    pub cache_dir: Option<PathBuf>,
    /// render the work area into the cache while nothing happens (AE: Cache Frames When Idle)
    pub idle_cache: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            general: General::default(),
            appearance: Appearance::default(),
            timeline: Timeline::default(),
            performance: Performance::default(),
            render: Render::default(),
            recent: Vec::new(),
            shortcuts: Default::default(),
            voice_fx: Vec::new(),
        }
    }
}

impl Default for General {
    fn default() -> Self {
        General {
            autosave_minutes: 2,
            undo_steps: 500,
            open_last_project: false,
            first_run_done: false,
            ai_tools: true,
            auto_update: true,
        }
    }
}

impl Default for Appearance {
    fn default() -> Self {
        Appearance {
            ui_scale: 1.0,
            animation: UiAnimation::On,
            animation_speed: 1.0,
            motion_tempo: MotionTempo::Quick,
            motion_bounce: MotionBounce::Subtle,
            motion_buttons: true,
            motion_menus: true,
            motion_dialogs: true,
            motion_toasts: true,
            motion_rows: true,
            motion_sweep: true,
            motion_tabs: true,
        }
    }
}

impl Default for Timeline {
    fn default() -> Self {
        Timeline { default_fps: 30.0, default_duration: 15.0, new_keys_easy: false }
    }
}

impl Default for Performance {
    fn default() -> Self {
        Performance { ram_percent: 60, ram_reserve_gb: 4, vram_percent: 75, disk_cache_gb: 20, cache_dir: None, idle_cache: true }
    }
}

pub const RECENT_MAX: usize = 12;

impl Settings {
    pub fn path() -> PathBuf {
        let dir = crate::home_override().unwrap_or_else(|| dirs::config_dir().unwrap_or_else(std::env::temp_dir).join(crate::APP_DIR));
        dir.join("settings.toml")
    }

    /// Returns the settings and a warning if the file was broken and moved aside.
    pub fn load_from(path: &Path) -> (Settings, Option<String>) {
        let Ok(text) = fs::read_to_string(path) else { return (Settings::default(), None) };
        match toml::from_str::<Settings>(&text) {
            Ok(mut s) => {
                s.clamp();
                (s, None)
            }
            Err(e) => {
                let broken = path.with_file_name("settings.broken.toml");
                let _ = fs::rename(path, &broken);
                (Settings::default(), Some(format!("Settings file was damaged and reset ({}); old copy: {}", e.message(), broken.display())))
            }
        }
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::file::write_atomic(path, text.as_bytes(), false)
    }

    /// Hand-edited files may hold any number; keep everything in its allowed range.
    pub fn clamp(&mut self) {
        let g = &mut self.general;
        g.autosave_minutes = g.autosave_minutes.clamp(1, 60);
        g.undo_steps = g.undo_steps.clamp(10, 5000);
        let a = &mut self.appearance;
        a.ui_scale = a.ui_scale.clamp(0.75, 2.0);
        a.animation_speed = a.animation_speed.clamp(0.5, 2.0);
        let t = &mut self.timeline;
        t.default_fps = t.default_fps.clamp(1.0, 240.0);
        t.default_duration = t.default_duration.clamp(0.1, 3600.0);
        let p = &mut self.performance;
        p.ram_percent = p.ram_percent.clamp(25, 90);
        p.ram_reserve_gb = p.ram_reserve_gb.min(64);
        p.vram_percent = p.vram_percent.clamp(25, 95);
        p.disk_cache_gb = p.disk_cache_gb.clamp(1, 2000);
        self.recent.truncate(RECENT_MAX);
    }

    pub fn push_recent(&mut self, path: PathBuf) {
        self.recent.retain(|p| p != &path);
        self.recent.insert(0, path);
        self.recent.truncate(RECENT_MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_partial_and_broken() {
        let dir = std::env::temp_dir().join(format!("km_set_{}", uuid::Uuid::new_v4()));
        let path = dir.join("settings.toml");
        let mut s = Settings::default();
        s.performance.ram_percent = 70;
        s.push_recent("a.kmo".into());
        s.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path).0, s);

        fs::write(&path, "[performance]\nram_percent = 99\n").unwrap(); // partial + out of range
        let (s2, warn) = Settings::load_from(&path);
        assert!(warn.is_none());
        assert_eq!(s2.performance.ram_percent, 90);
        assert_eq!(s2.general.autosave_minutes, 2);

        fs::write(&path, "this is = = not toml").unwrap();
        let (s3, warn) = Settings::load_from(&path);
        assert!(warn.is_some());
        assert_eq!(s3, Settings::default());
        assert!(dir.join("settings.broken.toml").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
