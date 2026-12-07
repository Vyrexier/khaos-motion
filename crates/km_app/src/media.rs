//! FFmpeg as a sidecar (Vault: 52 - Media Loading): probing, streamed video decode, and the
//! encoder for export. FFmpeg runs as a child process with raw RGBA over pipes, so the app needs
//! no FFmpeg headers or bindgen, and a crash in a decoder can't take the editor down.
use km_core::project::{MediaInfo, MediaKind};
use std::io::{Read, Write};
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
        _ => Err("not a picture or video".into()),
    }
}

/// One running decoder: frames from `start` onward, scaled to `size`, in order.
pub struct VideoStream {
    child: Child,
    frames: Receiver<Vec<u8>>,
    fps: f64,
    start: f64,
    /// index of the next frame the pipe will deliver
    next: u64,
    /// the frame currently on screen and its time
    pub current: Option<(f64, Vec<u8>)>,
}

impl VideoStream {
    pub fn open(path: &Path, start: f64, size: [u32; 2], fps: f64) -> Result<Self, String> {
        let mut child = tool("ffmpeg")
            .ok_or("FFmpeg not found")?
            .args(["-hide_banner", "-loglevel", "error", "-hwaccel", "auto", "-ss"])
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
        Ok(VideoStream { child, frames, fps, start, next: 0, current: None })
    }

    fn time_of(&self, n: u64) -> f64 {
        self.start + n as f64 / self.fps
    }

    /// Advance to the frame for `t`. `wait` blocks briefly for it (scrubbing); during playback
    /// it takes whatever has arrived. Returns true if a new frame became current.
    /// Returns None when `t` is outside what this stream can deliver (caller reopens it).
    pub fn seek_forward(&mut self, t: f64, wait: bool) -> Option<bool> {
        let frame = 1.0 / self.fps;
        if t + frame * 0.5 < self.start || t > self.time_of(self.next) + 1.0 {
            return None; // backwards, or too far ahead to decode through
        }
        let mut changed = false;
        while self.time_of(self.next) <= t + frame * 0.5 {
            let timeout = if wait { Duration::from_millis(400) } else { Duration::from_millis(0) };
            match self.frames.recv_timeout(timeout) {
                Ok(buf) => {
                    self.current = Some((self.time_of(self.next), buf));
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
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Encoder process for export: raw RGBA frames in, MP4 out.
pub struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
    pub codec: &'static str,
}

/// NVENC when the GPU and driver support it, otherwise Windows Media Foundation, otherwise OpenH264.
fn pick_codec() -> &'static str {
    for codec in ["h264_nvenc", "h264_mf", "libopenh264"] {
        let ok = tool("ffmpeg").is_some_and(|mut c| {
            c.args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "color=s=256x256:d=0.1", "-c:v", codec, "-f", "null", "-"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        });
        if ok {
            return codec;
        }
    }
    "libopenh264"
}

impl Encoder {
    pub fn start(out: &Path, size: [u32; 2], fps: f64, sound: Option<&Path>) -> Result<Self, String> {
        let codec = pick_codec();
        let quality: &[&str] = match codec {
            "h264_nvenc" => &["-preset", "p5", "-rc", "vbr", "-cq", "19", "-b:v", "0"],
            "h264_mf" => &["-b:v", "16M"],
            _ => &["-b:v", "16M"],
        };
        let mut child = tool("ffmpeg")
            .ok_or("FFmpeg not found")?
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s"])
            .arg(format!("{}x{}", size[0], size[1]))
            .arg("-r")
            .arg(format!("{fps}"))
            .args(["-i", "pipe:0"])
            .args(sound.map(|p| vec!["-i".into(), p.as_os_str().to_owned()]).unwrap_or_default())
            .args(["-c:v", codec])
            .args(quality)
            .args(if sound.is_some() { &["-c:a", "aac", "-b:a", "192k", "-shortest"][..] } else { &[][..] })
            .args(["-pix_fmt", "yuv420p", "-movflags", "+faststart"])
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
