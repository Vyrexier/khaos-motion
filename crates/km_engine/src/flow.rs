//! Optical-flow proxies for smooth slow motion (AE Pixel Motion, the idea behind Twixtor;
//! Vault: 70 - Effects). FFmpeg's `minterpolate` makes, once, a copy of the clip with `factor`×
//! the frames by motion-compensated interpolation; the layer then plays that copy. Copies are
//! kept in the cache folder and named after the source file, its size and its date, so editing
//! the source makes a new one.
use km_core::project::MediaInfo;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// 0..1
    Building(f32),
    Ready,
    Failed(String),
}

type Key = (PathBuf, u32);

fn jobs() -> &'static Mutex<HashMap<Key, State>> {
    static JOBS: OnceLock<Mutex<HashMap<Key, State>>> = OnceLock::new();
    JOBS.get_or_init(Default::default)
}

pub fn proxy_path(src: &Path, factor: u32) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut h);
    if let Ok(m) = std::fs::metadata(src) {
        m.len().hash(&mut h);
        m.modified().ok().hash(&mut h);
    }
    let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    km_core::file::data_dir().join("cache").join("flow").join(format!("{stem}-{:016x}-{factor}x.mp4", h.finish()))
}

/// The finished proxy, if it is there.
pub fn ready(src: &Path, factor: u32) -> Option<PathBuf> {
    let key = (src.to_path_buf(), factor);
    if let Some(State::Ready) = jobs().lock().ok().and_then(|j| j.get(&key).cloned()) {
        return Some(proxy_path(src, factor));
    }
    let p = proxy_path(src, factor);
    p.is_file().then(|| {
        if let Ok(mut j) = jobs().lock() {
            j.insert(key, State::Ready);
        }
        p
    })
}

pub fn state(src: &Path, factor: u32) -> Option<State> {
    if ready(src, factor).is_some() {
        return Some(State::Ready);
    }
    jobs().lock().ok().and_then(|j| j.get(&(src.to_path_buf(), factor)).cloned())
}

/// Start building the proxy in the background unless it exists or is being built.
pub fn ensure(src: &Path, info: MediaInfo, factor: u32) {
    if ready(src, factor).is_some() {
        return;
    }
    let key = (src.to_path_buf(), factor);
    {
        let Ok(mut j) = jobs().lock() else { return };
        if matches!(j.get(&key), Some(State::Building(_))) {
            return;
        }
        j.insert(key.clone(), State::Building(0.0));
    }
    let out = proxy_path(src, factor);
    let _ = std::thread::Builder::new().name("km-flow".into()).spawn(move || {
        let result = build(&key.0, &out, info, factor, |k| {
            if let Ok(mut j) = jobs().lock() {
                j.insert(key.clone(), State::Building(k));
            }
        });
        if let Ok(mut j) = jobs().lock() {
            j.insert(key.clone(), match result {
                Ok(()) => State::Ready,
                Err(e) => State::Failed(e),
            });
        }
    });
}

fn build(src: &Path, out: &Path, info: MediaInfo, factor: u32, progress: impl Fn(f32)) -> Result<(), String> {
    let dir = out.parent().ok_or("no cache folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = out.with_extension("part.mp4");
    let fps = info.fps.max(1.0) * factor as f64;
    let encoder = ["h264_nvenc", "h264_mf", "libopenh264"].into_iter().find(|e| crate::media::encoder_works(e)).ok_or("no H.264 encoder")?;
    let quality: &[&str] = if encoder == "h264_nvenc" { &["-preset", "p5", "-rc", "vbr", "-cq", "16", "-b:v", "0"] } else { &["-b:v", "40M"] };
    // motion-compensated interpolation with overlapped blocks and bidirectional search
    let filter = format!("minterpolate=fps={fps}:mi_mode=mci:mc_mode=aobmc:me_mode=bidir:vsbmc=1");
    let mut child = crate::media::tool_cmd("ffmpeg")
        .ok_or("FFmpeg not found")?
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(src)
        .args(["-an", "-vf", &filter, "-c:v", encoder])
        .args(quality)
        .args(["-pix_fmt", "yuv420p", "-progress", "pipe:1", "-nostats"])
        .arg(&tmp)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) {
                progress((us / 1e6 / info.duration.max(0.001)).clamp(0.0, 1.0) as f32);
            }
        }
    }
    let status = child.wait_with_output().map_err(|e| e.to_string())?;
    if !status.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(String::from_utf8_lossy(&status.stderr).trim().to_owned());
    }
    std::fs::rename(&tmp, out).map_err(|e| e.to_string())
}
