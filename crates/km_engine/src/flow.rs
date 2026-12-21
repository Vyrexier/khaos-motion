//! Optical-flow proxies for smooth slow motion (AE Pixel Motion, the idea behind Twixtor;
//! Vault: 70 - Effects). A copy of the clip with `factor`× the frames is made once by
//! motion-compensated interpolation (FFmpeg's `minterpolate` on the PC; on the phone its own
//! decoder and encoder with `interp`); the layer then plays that copy. Copies are
//! kept in the cache folder and named after the source file, its size and its date, so editing
//! the source makes a new one.
use km_core::project::{Layer, MediaInfo};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// 0..1
    Building(f32),
    Ready,
    Failed(String),
}

/// The whole seconds of a source a copy covers, `from..to`. Copies cover only the part a layer
/// plays slowly: making frames for the rest of a long clip took most of the wait.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Span {
    pub from: u32,
    pub to: u32,
}

impl Span {
    /// copies made before spans: the whole clip
    const WHOLE: Span = Span { from: 0, to: u32::MAX };

    fn covers(self, a: f64, b: f64) -> bool {
        self.from as f64 <= a && b <= self.to as f64
    }

    /// seconds of a `duration`-long source in it
    pub fn secs(self, duration: f64) -> f64 {
        ((self.to as f64).min(duration) - self.from as f64).max(0.0)
    }
}

/// The part of the source `layer` plays slower than real time (where more frames pay off; the
/// renderer uses a copy only there), widened to whole seconds so small speed edits keep the copy.
/// None: it never plays slowly.
pub fn slow_span(layer: &Layer, fps: f64, duration: f64) -> Option<Span> {
    let dt = 0.5 / fps.max(1.0);
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    let mut t = layer.start;
    while t < layer.end {
        let (a, b) = (layer.source_time(t), layer.source_time(t + dt));
        if (b - a).abs() / dt <= 0.95 {
            lo = lo.min(a.min(b));
            hi = hi.max(a.max(b));
        }
        t += dt;
    }
    if lo > hi {
        return None;
    }
    let from = lo.clamp(0.0, duration).floor() as u32;
    Some(Span { from, to: (hi.min(duration).ceil() as u32).max(from + 1) })
}

fn jobs() -> &'static Mutex<HashMap<PathBuf, State>> {
    static JOBS: OnceLock<Mutex<HashMap<PathBuf, State>>> = OnceLock::new();
    JOBS.get_or_init(Default::default)
}

type Made = HashMap<(&'static str, PathBuf, u32), Vec<(Span, PathBuf)>>;

/// The copies on disk per (folder, source, factor): looked for once, added to as jobs finish.
fn made() -> &'static Mutex<Made> {
    static MADE: OnceLock<Mutex<Made>> = OnceLock::new();
    MADE.get_or_init(Default::default)
}

/// "name-hash-4x": the source file's name, size and date, so editing the source makes new copies.
fn stem(src: &Path, factor: u32) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut h);
    if let Ok(m) = std::fs::metadata(src) {
        m.len().hash(&mut h);
        m.modified().ok().hash(&mut h);
    }
    let name = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    format!("{name}-{:016x}-{factor}x", h.finish())
}

/// Where the copy of `span` of `src` lives (folder "flow" or "rife" of the cache).
pub(crate) fn copy_path(folder: &str, src: &Path, factor: u32, span: Span) -> PathBuf {
    km_core::file::data_dir().join("cache").join(folder).join(format!("{}-{}-{}s.mp4", stem(src, factor), span.from, span.to))
}

/// A finished copy holding source seconds `a..b`, and the source second it starts at.
pub(crate) fn copy_covering(folder: &'static str, src: &Path, factor: u32, a: f64, b: f64) -> Option<(PathBuf, f64)> {
    let mut m = made().lock().ok()?;
    let list = m.entry((folder, src.to_path_buf(), factor)).or_insert_with(|| {
        let prefix = stem(src, factor);
        let dir = km_core::file::data_dir().join("cache").join(folder);
        let mut found = Vec::new();
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name == format!("{prefix}.mp4") {
                found.push((Span::WHOLE, e.path()));
            } else if let Some((f, t)) = name.strip_prefix(&format!("{prefix}-")).and_then(|r| r.strip_suffix("s.mp4")).and_then(|r| r.split_once('-'))
                && let (Ok(from), Ok(to)) = (f.parse(), t.parse())
            {
                found.push((Span { from, to }, e.path()));
            }
        }
        found
    });
    list.iter().find(|(s, _)| s.covers(a, b)).map(|(s, p)| (p.clone(), s.from as f64))
}

pub(crate) fn copy_made(folder: &'static str, src: &Path, factor: u32, span: Span, path: PathBuf) {
    if let Ok(mut m) = made().lock() {
        m.entry((folder, src.to_path_buf(), factor)).or_default().push((span, path));
    }
}

/// The finished copy showing source second `at`, and the source second the copy starts at.
pub fn ready(src: &Path, factor: u32, at: f64) -> Option<(PathBuf, f64)> {
    copy_covering("flow", src, factor, at, at)
}

pub fn state(src: &Path, factor: u32, span: Span) -> Option<State> {
    if copy_covering("flow", src, factor, span.from as f64, span.to as f64).is_some() {
        return Some(State::Ready);
    }
    jobs().lock().ok().and_then(|j| j.get(&copy_path("flow", src, factor, span)).cloned())
}

/// Start making the copy of `span` in the background unless one covers it or is being made.
pub fn ensure(src: &Path, info: MediaInfo, factor: u32, span: Span) {
    if copy_covering("flow", src, factor, span.from as f64, span.to as f64).is_some() {
        return;
    }
    let out = copy_path("flow", src, factor, span);
    {
        let Ok(mut j) = jobs().lock() else { return };
        if matches!(j.get(&out), Some(State::Building(_))) {
            return;
        }
        j.insert(out.clone(), State::Building(0.0));
    }
    let src = src.to_path_buf();
    let _ = std::thread::Builder::new().name("km-flow".into()).spawn(move || {
        let set = |s: State| {
            if let Ok(mut j) = jobs().lock() {
                j.insert(out.clone(), s);
            }
        };
        match build(&src, &out, info, factor, span, |k| set(State::Building(k))) {
            Ok(()) => {
                copy_made("flow", &src, factor, span, out.clone());
                set(State::Ready);
            }
            Err(e) => set(State::Failed(e)),
        }
    });
}

#[cfg(not(target_os = "android"))]
fn build(src: &Path, out: &Path, info: MediaInfo, factor: u32, span: Span, progress: impl Fn(f32)) -> Result<(), String> {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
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
        .args(["-hide_banner", "-loglevel", "error", "-y", "-ss", &span.from.to_string(), "-t", &format!("{:.3}", span.secs(info.duration)), "-i"])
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
                progress((us / 1e6 / span.secs(info.duration).max(0.001)).clamp(0.0, 1.0) as f32);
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

/// The phone: its own decoder gives the frames, `interp` makes `factor - 1` new ones between each
/// two, its own encoder writes them. At most 1920 px on the long side (the CPU does the work).
#[cfg(target_os = "android")]
fn build(src: &Path, out: &Path, info: MediaInfo, factor: u32, span: Span, progress: impl Fn(f32)) -> Result<(), String> {
    let dir = out.parent().ok_or("no cache folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = out.with_extension("part.mp4");
    let k = (1920.0 / info.width.max(info.height).max(1) as f64).min(1.0);
    let even = |v: u32| ((v as f64 * k).round() as u32).max(2) & !1;
    let (w, h) = (even(info.width), even(info.height));
    let fps = info.fps.max(1.0);
    let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(3);
    let path = src.to_path_buf();
    let decoder = std::thread::Builder::new().name("km-flow-dec".into()).spawn(move || crate::media_android::decode(&path, span.from as f64, [w, h], fps, tx)).map_err(|e| e.to_string())?;
    let result = (|| -> Result<(), String> {
        let mut mp4 = crate::encode_android::Mp4::create(&tmp, w, h, fps * factor as f64, None)?;
        let total = (span.secs(info.duration) * fps).round().max(1.0);
        let (wu, hu) = (w as usize, h as usize);
        let mut prev: Option<Vec<u8>> = None;
        let mut n = 0.0;
        // the decoder stops when this stops reading
        for frame in rx.into_iter().take(total as usize) {
            if frame.len() != wu * hu * 4 {
                return Err("the decoder gave a frame of the wrong size".into());
            }
            if let Some(a) = &prev {
                let motion = crate::interp::estimate(a, &frame, wu, hu);
                for i in 1..factor {
                    mp4.push(&crate::interp::between(a, &frame, wu, hu, &motion, i as f32 / factor as f32))?;
                }
            }
            mp4.push(&frame)?;
            prev = Some(frame);
            n += 1.0;
            progress((n / total).min(0.99) as f32);
        }
        // the last frame holds for its own frame time, as in the source
        if let Some(last) = &prev {
            for _ in 1..factor {
                mp4.push(last)?;
            }
        }
        mp4.finish()
    })();
    let decoded = decoder.join().map_err(|_| "the decoder crashed".to_owned())?;
    if let Err(e) = result.and(decoded) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, out).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_cover_only_the_slow_part() {
        let mut comp = km_core::project::Comp::new("t", 100, 100, 30.0, 10.0);
        let id = comp.add_layer(km_core::project::LayerKind::Null, "clip");
        let l = comp.layers.iter_mut().find(|l| l.id == id).unwrap();
        (l.start, l.end) = (0.0, 6.0);
        // real time for 2 s, then 25% speed
        let mut p = km_core::anim::Prop::new(0.0);
        p.set_key(0.0, 0.0);
        p.set_key(2.0, 2.0);
        p.set_key(6.0, 3.0);
        l.time_remap = Some(p);
        let s = slow_span(l, 30.0, 10.0).unwrap();
        assert!(s.from >= 1 && s.from <= 2 && s.to == 3, "{s:?}");
        assert_eq!(s.secs(10.0), (3 - s.from) as f64);
        l.time_remap = None;
        assert_eq!(slow_span(l, 30.0, 10.0), None);
    }
}
