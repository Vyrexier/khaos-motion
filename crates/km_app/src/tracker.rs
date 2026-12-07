//! Point tracking jobs (AE Tracker; Vault: 70 - Effects). FFmpeg decodes the clip as grey frames
//! from the playhead on; `km_core::track` follows the feature frame by frame on a worker thread.
use km_core::track::{Gray, confidence, find, patch};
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
    /// stop when the match is less sure than this (0..1)
    pub min_confidence: f64,
}

/// Tracked points (source pixels, one per frame after the first) and why it stopped early, if it did.
pub type Tracked = (Vec<(f64, f64)>, Option<String>);

pub struct Job {
    pub layer: Uuid,
    pub track: Uuid,
    pub done_frames: Arc<AtomicU32>,
    pub frames: u64,
    pub cancel: Arc<AtomicBool>,
    /// positions in source pixels, one per frame after the first
    pub result: Receiver<Result<Tracked, String>>,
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

fn run(req: &Request, done: &AtomicU32, cancel: &AtomicBool) -> Result<Tracked, String> {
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
    let mut tpl = patch(&Gray { w, h, px: &frame }, req.start.0, req.start.1, r);
    let first = tpl.clone();
    let mut at = req.start;
    let mut vel = (0.0, 0.0);
    let mut path = Vec::with_capacity(req.frames as usize);
    let mut stop = None;
    for k in 0..req.frames {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            return Err("cancelled".into());
        }
        if out.read_exact(&mut frame).is_err() {
            break; // end of the clip
        }
        let img = Gray { w, h, px: &frame };
        // look where it was heading (fast moves stay inside the search box)
        let guess = (at.0 + vel.0, at.1 + vel.1);
        let next = find(&img, &tpl, r, guess, req.search.round().max(4.0) as usize);
        let conf = confidence(&img, &tpl, r, next.0, next.1);
        // like AE: stop when it is unsure (covered, out of focus, gone) instead of jumping to a look-alike
        if (conf as f64) < req.min_confidence {
            stop = Some(format!("Stopped after {k} frames: the point was lost (match {:.0}%, needs {:.0}%)", conf * 100.0, req.min_confidence * 100.0));
            break;
        }
        // a point pushed against the frame edge has lost its feature: stop instead of sliding along
        if next.0 < 1.0 || next.1 < 1.0 || next.0 > w as f64 - 2.0 || next.1 > h as f64 - 2.0 {
            stop = Some(format!("Stopped after {k} frames: the point left the picture"));
            break;
        }
        vel = (next.0 - at.0, next.1 - at.1);
        at = next;
        // adapt slowly to changes in look while the match is sure, but never drift far from the first look
        if conf > 0.9 {
            let cur = patch(&img, at.0, at.1, r);
            for ((t, c), f) in tpl.iter_mut().zip(&cur).zip(&first) {
                *t = *t * 0.8 + *c * 0.15 + *f * 0.05;
            }
        }
        path.push(at);
        done.fetch_add(1, Ordering::Relaxed);
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok((path, stop))
}
