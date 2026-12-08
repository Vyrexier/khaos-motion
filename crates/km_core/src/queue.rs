//! Render Queue items (Vault: 71 - Export & Render Queue). Each item carries a snapshot of the
//! comp it renders (taken when it was added), so it renders the same even if the project is
//! edited or closed, and projects that aren't open can be batch-rendered. Kept in
//! `render_queue.json` next to the settings so a queue survives closing the app.
use crate::export::ExportSettings;
use crate::project::{Comp, Media};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Status {
    Queued,
    Rendering,
    Done { secs: f64, encoder: String },
    Failed(String),
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QueueItem {
    pub id: Uuid,
    /// "project · comp", for lists and notifications
    pub name: String,
    pub comp: Comp,
    pub media: Vec<Media>,
    /// a file, or for an image sequence the first frame's path (`name_00000.png`)
    pub output: PathBuf,
    pub preset: String,
    pub settings: ExportSettings,
    pub status: Status,
    /// whether the render queue's Render button picks it up
    #[serde(default = "yes")]
    pub enabled: bool,
    /// the project's other comps, for comp layers (precomps) in `comp`
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comps: Vec<Comp>,
}

fn yes() -> bool {
    true
}

impl QueueItem {
    pub fn new(name: String, comp: Comp, media: Vec<Media>, output: PathBuf, preset: String, settings: ExportSettings) -> Self {
        QueueItem { id: Uuid::new_v4(), name, comp, media, output, preset, settings, status: Status::Queued, enabled: true, comps: Vec::new() }
    }

    /// Frames this item writes: the work area at the output frame rate.
    pub fn frames(&self) -> u64 {
        let (ws, we) = self.comp.work();
        ((we - ws) * self.settings.output_fps(self.comp.fps)).round().max(1.0) as u64
    }

    /// What FFmpeg writes to: an image sequence becomes `name_%05d.png`.
    pub fn ffmpeg_output(&self) -> PathBuf {
        if self.settings.container == crate::export::Container::PngSequence {
            let stem = self.output.file_stem().map(|s| s.to_string_lossy().trim_end_matches("_00000").to_owned()).unwrap_or_else(|| "frame".into());
            self.output.with_file_name(format!("{stem}_%05d.png"))
        } else {
            self.output.clone()
        }
    }
}

pub fn queue_path() -> PathBuf {
    crate::file::data_dir().join("render_queue.json")
}

/// Load the saved queue; an item that was rendering when the app closed goes back to Queued.
pub fn load(path: &Path) -> Vec<QueueItem> {
    let mut items: Vec<QueueItem> = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    for i in &mut items {
        if i.status == Status::Rendering {
            i.status = Status::Queued;
        }
    }
    items
}

pub fn save(path: &Path, items: &[QueueItem]) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(items).map_err(std::io::Error::other)?;
    crate::file::write_atomic(path, &bytes, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{Codec, Container};

    #[test]
    fn frames_outputs_and_roundtrip() {
        let mut comp = Comp::new("Main", 1080, 1920, 30.0, 10.0);
        comp.set_work(2.0, 4.0);
        let s = ExportSettings { fps: Some(60.0), ..Default::default() };
        let mut item = QueueItem::new("p · Main".into(), comp, Vec::new(), PathBuf::from("C:/out/clip.mp4"), "x".into(), s);
        assert_eq!(item.frames(), 120);
        item.settings.container = Container::PngSequence;
        item.settings.codec = Codec::Png;
        item.output = PathBuf::from("C:/out/clip_00000.png");
        assert_eq!(item.ffmpeg_output(), PathBuf::from("C:/out/clip_%05d.png"));
        item.status = Status::Rendering;
        let dir = std::env::temp_dir().join(format!("km-queue-{}", Uuid::new_v4()));
        let path = dir.join("q.json");
        save(&path, std::slice::from_ref(&item)).unwrap();
        let back = load(&path);
        assert_eq!(back[0].status, Status::Queued); // a render cut off by closing starts over
        assert_eq!(back[0].comp, item.comp);
        let _ = std::fs::remove_dir_all(dir);
    }
}
