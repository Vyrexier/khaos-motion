//! Point tracking jobs (AE Tracker; Vault: 70 - Effects). FFmpeg decodes the clip as grey frames
//! from the playhead on; `km_core::track` follows the feature frame by frame on a worker thread.
use km_core::track::{Gray, find, patch};
use std::io::Read;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::Arc;
use uuid::Uuid;

/// What to track: a point in source pixels, from source second `from` for `frames` frames.
pub struct Request {
    pub layer: Uuid,
    pub track: Uuid,
    pub media: PathBuf,
    pub size: [u32; 2],
    pub from: f64,
    pub frames: u64,
    pub start: (f64, f64),
    pub feature: f64,
    pub search: f64,
}

pub struct Job {
    pub layer: Uuid,
    pub track: Uuid,
    pub done_frames: Arc<AtomicU32>,
    pub frames: u64,
    pub cancel: Arc<AtomicBool>,
    /// positions in source pixels, one per frame after the first
    pub result: Receiver<Result<Vec<(f64, f64)>, String>>,
}

pub fn start(req: Request) -> Job {
    let (tx, result) = channel();
    let done_frames = Arc::new(AtomicU32::new(0));
    let cancel = Arc::new(AtomicBool::new(false));
    let (d, c) = (Arc::clone(&done_frames), Arc::clone(&cancel));
    let (layer, track, frames) = (req.layer, req.track, req.frames);
    let _ = std::thread::Builder::new().name("km-track".into()).spawn(move || {
        let _ = tx.send(run(&req, &d, &c));
    });
    Job { layer, track, done_frames, frames, cancel, result }
}

fn run(req: &Request, done: &AtomicU32, cancel: &AtomicBool) -> Result<Vec<(f64, f64)>, String> {
    let [w, h] = req.size.map(|v| v as usize);
    let mut child = crate::media::tool_cmd("ffmpeg")
        .ok_or("FFmpeg not found")?
        .args(["-hide_banner", "-loglevel", "error", "-ss"])
        .arg(format!("{:.4}", req.from))
        .arg("-i")
        .arg(&req.media)
        .args(["-an", "-frames:v"])
        .arg(format!("{}", req.frames + 1))
        .args(["-pix_fmt", "gray", "-f", "rawvideo", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut out = child.stdout.take().ok_or("no pipe")?;
    let mut frame = vec![0u8; w * h];
    out.read_exact(&mut frame).map_err(|_| "couldn't read the first frame".to_owned())?;
    let r = req.feature.round().max(4.0) as usize;
    let tpl = patch(&Gray { w, h, px: &frame }, req.start.0, req.start.1, r);
    let mut at = req.start;
    let mut path = Vec::with_capacity(req.frames as usize);
    for _ in 0..req.frames {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            return Err("cancelled".into());
        }
        if out.read_exact(&mut frame).is_err() {
            break; // end of the clip
        }
        at = find(&Gray { w, h, px: &frame }, &tpl, r, at, req.search.round().max(4.0) as usize);
        // a point pushed against the frame edge has lost its feature: stop instead of sliding along
        if at.0 < 1.0 || at.1 < 1.0 || at.0 > w as f64 - 2.0 || at.1 > h as f64 - 2.0 {
            break;
        }
        path.push(at);
        done.fetch_add(1, Ordering::Relaxed);
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(path)
}
