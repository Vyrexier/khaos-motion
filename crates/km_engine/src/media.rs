//! FFmpeg as a sidecar (Vault: 52 - Media Loading): probing, streamed video decode, and the
//! encoder for export. FFmpeg runs as a child process with raw RGBA over pipes, so the app needs
//! no FFmpeg headers or bindgen, and a crash in a decoder can't take the editor down.
use km_core::project::{MediaInfo, MediaKind};
use std::io::Write;
#[cfg(not(target_os = "android"))]
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::time::Duration;

/// Where ffmpeg.exe lives: KHAOS_FFMPEG, next to the app, `ffmpeg/` next to the app,
/// the dev checkout's third_party folder, then PATH.
pub fn ffmpeg_dir() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::var_os("KHAOS_FFMPEG") {
        dirs.push(d.into());
    }
    if let Some(app) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        dirs.push(app.join("ffmpeg"));
        dirs.push(app);
    }
    dirs.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/ffmpeg/bin"));
    dirs.into_iter().find(|d| d.join(exe).is_file()).or_else(|| {
        // PATH: an empty dir means "let the OS find it"
        Command::new(exe).arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().ok().filter(|s| s.success()).map(|_| PathBuf::new())
    })
}

pub fn tool_cmd(name: &str) -> Option<Command> {
    tool(name)
}

fn tool(name: &str) -> Option<Command> {
    let dir = ffmpeg_dir()?;
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() };
    #[cfg_attr(not(windows), allow(unused_mut))] // only Windows hides the console window
    let mut cmd = Command::new(if dir.as_os_str().is_empty() { PathBuf::from(exe) } else { dir.join(exe) });
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flashing up
    }
    Some(cmd)
}

pub fn available() -> bool {
    ffmpeg_dir().is_some()
}

fn ratio(s: &str) -> Option<f64> {
    let (a, b) = s.split_once('/').unwrap_or((s, "1"));
    let (a, b): (f64, f64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (b != 0.0 && a > 0.0).then_some(a / b)
}

/// Size, frame rate and length of a file. Images are read from their header, video via ffprobe.
pub fn probe(path: &Path, kind: MediaKind) -> Result<MediaInfo, String> {
    match kind {
        MediaKind::Image => {
            let (w, h) = image::image_dimensions(path).map_err(|e| e.to_string())?;
            Ok(MediaInfo { width: w, height: h, fps: 0.0, duration: 0.0, has_audio: false })
        }
        #[cfg(target_os = "android")]
        MediaKind::Video | MediaKind::Audio => crate::media_android::probe(path),
        MediaKind::Video | MediaKind::Audio => {
            let out = tool("ffprobe")
                .ok_or("FFmpeg not found")?
                .args(["-v", "error", "-show_entries", "stream=codec_type,width,height,avg_frame_rate,r_frame_rate,duration:format=duration", "-of", "json"])
                .arg(path)
                .output()
                .map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
            }
            let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
            let streams = v["streams"].as_array().cloned().unwrap_or_default();
            let num = |x: &serde_json::Value| x.as_str().and_then(|t| t.parse::<f64>().ok());
            let has_audio = streams.iter().any(|s| s["codec_type"] == "audio");
            let video = streams.iter().find(|s| s["codec_type"] == "video");
            let format_dur = num(&v["format"]["duration"]);
            match (kind, video) {
                (MediaKind::Video, Some(s)) => Ok(MediaInfo {
                    width: s["width"].as_u64().ok_or("no width")? as u32,
                    height: s["height"].as_u64().ok_or("no height")? as u32,
                    fps: s["avg_frame_rate"].as_str().and_then(ratio).or_else(|| s["r_frame_rate"].as_str().and_then(ratio)).unwrap_or(30.0),
                    duration: num(&s["duration"]).or(format_dur).unwrap_or(0.0),
                    has_audio,
                }),
                (MediaKind::Video, None) => Err("no video stream".into()),
                _ if has_audio => Ok(MediaInfo { width: 0, height: 0, fps: 0.0, duration: format_dur.unwrap_or(0.0), has_audio }),
                _ => Err("no sound in this file".into()),
            }
        }
        // models are read when drawn (crate::model); no size or length to probe
        MediaKind::Model => Ok(MediaInfo { width: 0, height: 0, fps: 0.0, duration: 0.0, has_audio: false }),
        _ => Err("not a picture or video".into()),
    }
}

/// One running decoder: frames from `start` onward, scaled to `size`, in order.
pub struct VideoStream {
    /// the FFmpeg process (none on Android, where a thread decodes)
    child: Option<Child>,
    frames: Receiver<Vec<u8>>,
    fps: f64,
    start: f64,
    /// index of the next frame the pipe will deliver
    next: u64,
    /// the frame currently on screen and its time
    pub current: Option<(f64, std::sync::Arc<Vec<u8>>)>,
    /// the last frames decoded, oldest first: stepping back (reversed time remap, a loop) takes
    /// them from here instead of restarting the decoder
    history: std::collections::VecDeque<(f64, std::sync::Arc<Vec<u8>>)>,
    frame_len: usize,
}

/// Frames kept for stepping back: up to this many, and no more than `HISTORY_BYTES` of pixels.
const HISTORY_FRAMES: usize = 64;
const HISTORY_BYTES: usize = 192 << 20;

impl VideoStream {
    #[cfg(target_os = "android")]
    pub fn open(path: &Path, start: f64, size: [u32; 2], fps: f64) -> Result<Self, String> {
        let frame_len = (size[0] * size[1] * 4) as usize;
        let (tx, frames) = sync_channel::<Vec<u8>>(4);
        let path = path.to_owned();
        std::thread::Builder::new()
            .name("km-video".into())
            .spawn(move || {
                if let Err(e) = crate::media_android::decode(&path, start, size, fps, tx) {
                    log::warn!("video decode {}: {e}", path.display());
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(VideoStream { child: None, frames, fps, start, next: 0, current: None, history: Default::default(), frame_len })
    }

    #[cfg(not(target_os = "android"))]
    pub fn open(path: &Path, start: f64, size: [u32; 2], fps: f64) -> Result<Self, String> {
        let mut child = tool("ffmpeg")
            .ok_or("FFmpeg not found")?
            .args(["-hide_banner", "-loglevel", "error", "-ss"])
            .arg(format!("{start:.4}"))
            .arg("-i")
            .arg(path)
            .args(["-an", "-sn", "-vf"])
            .arg(format!("scale={}:{}:flags=bilinear", size[0], size[1]))
            .args(["-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut out = child.stdout.take().ok_or("no pipe")?;
        let frame_len = (size[0] * size[1] * 4) as usize;
        // a few frames of read-ahead; the decoder blocks when the editor is not asking for more
        let (tx, frames) = sync_channel::<Vec<u8>>(4);
        std::thread::Builder::new()
            .name("km-video".into())
            .spawn(move || {
                loop {
                    let mut buf = vec![0u8; frame_len];
                    if out.read_exact(&mut buf).is_err() || tx.send(buf).is_err() {
                        return;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(VideoStream { child: Some(child), frames, fps, start, next: 0, current: None, history: Default::default(), frame_len })
    }

    fn time_of(&self, n: u64) -> f64 {
        self.start + n as f64 / self.fps
    }

    /// Where to restart the decoder for `t`: a short step back (time running backwards) starts a
    /// little earlier, so the next steps back come from the kept frames instead of another restart.
    pub fn restart_at(&self, t: f64) -> f64 {
        let shown = self.current.as_ref().map_or(self.start, |(ct, _)| *ct);
        let keep = HISTORY_FRAMES.min((HISTORY_BYTES / self.frame_len.max(1)).max(2));
        if t < shown && shown - t < 2.0 { (t - (keep as f64 - 2.0) / self.fps).max(0.0) } else { t }
    }

    /// Advance to the frame for `t`, waiting for the decoder if it has not delivered it yet, so the
    /// picture always belongs to the playhead (AE never shows a playhead ahead of its picture).
    /// Returns true if a new frame became current.
    /// Returns None when `t` is outside what this stream can deliver (caller reopens it).
    pub fn seek_forward(&mut self, t: f64) -> Option<bool> {
        let frame = 1.0 / self.fps;
        // backwards means before the frame on screen, not just before where the stream began:
        // a loop back to the work-area start used to keep showing the last frame
        let shown = self.current.as_ref().map_or(self.start, |(ct, _)| *ct);
        // a frame already decoded (stepping back, or forward again after stepping back)
        let newest = self.history.back().map_or(f64::MIN, |h| h.0);
        if t + frame * 0.5 < shown || (t < newest + frame * 0.5 && t + frame * 0.5 >= shown + frame) {
            let hit = self.history.iter().rev().find(|(ht, _)| *ht <= t + frame * 0.5).filter(|(ht, _)| t - ht < frame * 1.5).cloned();
            return match hit {
                Some((ht, px)) => {
                    let changed = (ht - shown).abs() > 1e-9;
                    self.current = Some((ht, px));
                    Some(changed)
                }
                None => None, // further back than what is kept: the caller restarts the decoder
            };
        }
        if t > self.time_of(self.next) + 1.0 {
            return None; // too far ahead to decode through
        }
        let mut changed = false;
        while self.time_of(self.next) <= t + frame * 0.5 {
            match self.frames.recv_timeout(Duration::from_millis(400)) {
                Ok(buf) => {
                    let at = self.time_of(self.next);
                    let keep = HISTORY_FRAMES.min((HISTORY_BYTES / self.frame_len.max(1)).max(2));
                    while self.history.len() >= keep {
                        self.history.pop_front();
                    }
                    let buf = std::sync::Arc::new(buf);
                    self.history.push_back((at, buf.clone()));
                    self.current = Some((at, buf));
                    self.next += 1;
                    changed = true;
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => break, // end of file: keep the last frame
            }
        }
        Some(changed)
    }
}

impl Drop for VideoStream {
    fn drop(&mut self) {
        if let Some(c) = &mut self.child {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// Encoder process for export: raw RGBA frames in, the chosen format out.
pub struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
    pub codec: String,
}

/// Can this machine run `encoder`? (NVENC needs an NVIDIA GPU, Media Foundation a Windows codec.)
/// Checked once per encoder with a tiny test encode, then remembered.
pub fn encoder_works(encoder: &str) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static SEEN: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let seen = SEEN.get_or_init(Default::default);
    if let Some(ok) = seen.lock().ok().and_then(|m| m.get(encoder).copied()) {
        return ok;
    }
    let pix = if encoder == "png" { "rgb24" } else if encoder == "prores_ks" { "yuv422p10le" } else { "yuv420p" };
    let ok = tool("ffmpeg").is_some_and(|mut c| {
        c.args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "color=s=256x256:d=0.1", "-pix_fmt", pix, "-c:v", encoder, "-f", "null", "-"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    });
    if let Ok(mut m) = seen.lock() {
        m.insert(encoder.to_owned(), ok);
    }
    ok
}

impl Encoder {
    /// Start FFmpeg for `settings`: frames come in at `input` size (the comp), sound as a WAV.
    pub fn start(out: &Path, input: [u32; 2], fps: f64, sound: Option<&Path>, settings: &km_core::export::ExportSettings, out_size: [u32; 2]) -> Result<Self, String> {
        let encoders = settings.codec.encoders(settings.gpu_encode);
        let codec = encoders
            .iter()
            .find(|e| encoder_works(e))
            .ok_or_else(|| format!("no {} encoder works on this computer (tried {})", settings.codec.label(), encoders.join(", ")))?
            .to_string();
        if let Some(dir) = out.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let sound = sound.filter(|_| settings.audio && settings.container != km_core::export::Container::PngSequence);
        let mut child = tool("ffmpeg")
            .ok_or("FFmpeg not found")?
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s"])
            .arg(format!("{}x{}", input[0], input[1]))
            .arg("-r")
            .arg(format!("{fps}"))
            .args(["-i", "pipe:0"])
            .args(sound.map(|p| vec!["-i".into(), p.as_os_str().to_owned()]).unwrap_or_default())
            .args(settings.video_args(&codec, out_size))
            .args(if sound.is_some() { settings.audio_args() } else { vec!["-an".into()] })
            .args(if sound.is_some() { &["-shortest"][..] } else { &[][..] })
            .arg(out)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let stdin = child.stdin.take();
        Ok(Encoder { child, stdin, codec })
    }

    pub fn write(&mut self, rgba: &[u8]) -> Result<(), String> {
        self.stdin.as_mut().ok_or("encoder closed")?.write_all(rgba).map_err(|e| format!("encoder stopped: {e}"))
    }

    /// Close the pipe and wait for the file to be written.
    pub fn finish(self) -> Result<(), String> {
        let Encoder { child, stdin, .. } = self;
        drop(stdin);
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()) }
    }

    pub fn cancel(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::ratio;

    #[test]
    fn frame_rates() {
        assert_eq!(ratio("30000/1001").map(|f| (f * 1000.0).round()), Some(29970.0));
        assert_eq!(ratio("60/1"), Some(60.0));
        assert_eq!(ratio("0/0"), None);
        assert_eq!(ratio("25"), Some(25.0));
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    /// Decode speed under time-remap patterns: `KM_BENCH=clip.mp4 cargo test -p km_engine remap_patterns -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn remap_patterns() {
        let src = PathBuf::from(std::env::var("KM_BENCH").expect("KM_BENCH"));
        let info = probe(&src, km_core::project::MediaKind::Video).expect("probe");
        let fps = info.fps;
        let size: [u32; 2] = std::env::var("KM_BENCH_SIZE").ok().and_then(|v| v.split_once('x').map(|(a, b)| [a.parse().unwrap(), b.parse().unwrap()])).unwrap_or([1280, 720]);
        for (name, speed) in [("1x", 1.0), ("4x", 4.0), ("-1x (reverse)", -1.0), ("-0.5x (reverse)", -0.5)] {
            let mut t = if speed < 0.0 { info.duration - 1.0 } else { 1.0 };
            let mut s = VideoStream::open(&src, t, size, fps).expect("open");
            let (mut reopen, start) = (0, std::time::Instant::now());
            let n = 120;
            for _ in 0..n {
                if s.seek_forward(t).is_none() {
                    s = VideoStream::open(&src, s.restart_at(t), size, fps).expect("open");
                    s.seek_forward(t);
                    reopen += 1;
                }
                t += speed / 60.0;
            }
            let ms = start.elapsed().as_secs_f64() * 1000.0 / n as f64;
            eprintln!("{name:>14}: {ms:6.1} ms per frame ({:.0} fps), {reopen} reopens", 1000.0 / ms);
        }
    }
}
