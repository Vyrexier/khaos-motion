//! On-device AI (Vault: 81 - AI Depth & Frame Interpolation). Video Depth Anything Small turns a
//! clip into a depth clip (near = white) once, in the background; the Depth Map effect then plays
//! that copy next to the layer like any video. RIFE 4.25 makes a copy of a clip with 2, 4 or 8×
//! the frames for smooth slow motion (Frame blending › AI), the same way optical flow does. ONNX Runtime runs it on the graphics card through
//! DirectML (any make on Windows), on the phone through NNAPI (its AI chip), else on the CPU.
//! The model files are fetched on first use, after the user agreed, into the data folder; they
//! are not part of the install. The phone makes RIFE copies only (no depth: that needs FFmpeg).
use crate::flow::Span;
use km_core::project::MediaInfo;
use ort::session::Session;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};

/// The size the model sees (multiples of its 14 px patches); the depth clip keeps it.
pub const DEPTH_W: usize = 910;
pub const DEPTH_H: usize = 518;
/// frames the model looks at together (what keeps the depth steady from frame to frame)
const WINDOW: usize = 32;
/// frames two windows share, to line their depth up
const OVERLAP: usize = 8;
/// ViT tokens per frame and their width (37 × 65 patches of the 518 × 910 picture)
const TOKENS: usize = 37 * 65;
const DIM: usize = 384;

/// Where a `w × h` clip sits inside the model's fixed 910 × 518 picture without stretching
/// (tall Shorts get bars at the sides): `[x, y, width, height]`, even sizes. The depth clip is
/// that inner part.
pub fn depth_box(w: u32, h: u32) -> [usize; 4] {
    let k = (DEPTH_W as f64 / w.max(1) as f64).min(DEPTH_H as f64 / h.max(1) as f64);
    let even = |v: f64| ((v.round() as usize).max(2) & !1).min(DEPTH_W);
    let (cw, ch) = (even(w as f64 * k).min(DEPTH_W), even(h as f64 * k).min(DEPTH_H));
    [(DEPTH_W - cw) / 2, (DEPTH_H - ch) / 2, cw, ch]
}

pub struct ModelFile {
    pub name: &'static str,
    pub url: &'static str,
    pub bytes: u64,
}

/// A model the app can fetch: its folder, files, where they come from and whose they are.
pub struct Model {
    pub dir: &'static str,
    pub title: &'static str,
    pub why: &'static str,
    pub files: &'static [ModelFile],
    pub source: &'static str,
    pub credit: &'static str,
}

/// Video Depth Anything Small (ByteDance, Apache-2.0), as ONNX (fp16) for ONNX Runtime.
pub const DEPTH: Model = Model {
    dir: "video-depth-anything-small",
    title: "AI depth model",
    why: "Depth Map needs Video Depth Anything Small.",
    files: &[
        ModelFile { name: "vda_vits_encoder_518x910_fp16.onnx", url: "https://huggingface.co/TheoreticallyTim/theoreticallypose-vda/resolve/main/vda_vits_encoder_518x910_fp16.onnx", bytes: 45_264_674 },
        ModelFile { name: "vda_vits_head_T32_37x65_fp16.onnx", url: "https://huggingface.co/TheoreticallyTim/theoreticallypose-vda/resolve/main/vda_vits_head_T32_37x65_fp16.onnx", bytes: 14_160_330 },
    ],
    source: "huggingface.co/TheoreticallyTim/theoreticallypose-vda",
    credit: "Video Depth Anything Small by ByteDance (Apache-2.0), ONNX conversion by TheoreticallyTim",
};

/// RIFE 4.25 from Practical-RIFE (hzwer, MIT), exported to ONNX by us (`scripts/export_rife.py`).
pub const RIFE: Model = Model {
    dir: "rife-4.25",
    title: "AI frame model",
    why: "Frame blending › AI needs RIFE 4.25.",
    files: &[ModelFile { name: "rife_v4.25.onnx", url: "https://github.com/Vyrexier/khaos-motion/releases/download/ai-models-1/rife_v4.25.onnx", bytes: 22_786_574 }],
    source: "github.com/Vyrexier/khaos-motion (release ai-models-1)",
    credit: "RIFE 4.25 from Practical-RIFE by hzwer (MIT)",
};

pub fn models_dir() -> PathBuf {
    km_core::file::data_dir().join("models")
}

pub fn model_dir(m: &Model) -> PathBuf {
    models_dir().join(m.dir)
}

pub fn model_ready(m: &Model) -> bool {
    m.files.iter().all(|f| std::fs::metadata(model_dir(m).join(f.name)).is_ok_and(|x| x.len() == f.bytes))
}

pub fn download_mb(m: &Model) -> u64 {
    m.files.iter().map(|f| f.bytes).sum::<u64>() / 1_000_000
}

/// How the phone fetches a file: `url` into `to`, `progress` with the bytes so far. The app sets
/// it (Android's own HTTP through JNI); the PC uses curl.
pub type Fetch = fn(url: &str, to: &Path, progress: &dyn Fn(u64)) -> Result<(), String>;
static FETCH: OnceLock<Fetch> = OnceLock::new();

pub fn set_fetch(f: Fetch) {
    let _ = FETCH.set(f);
}

/// Fetch one file to `part` (the phone: the app's fetcher).
#[cfg(target_os = "android")]
fn fetch_file(url: &str, part: &Path, progress: impl Fn(u64)) -> Result<(), String> {
    let f = FETCH.get().ok_or("this app can't download yet")?;
    f(url, part, &progress)
}

/// Fetch one file to `part` with Windows' curl (no HTTP code in the app, like updates and webhooks).
#[cfg(not(target_os = "android"))]
fn fetch_file(url: &str, part: &Path, progress: impl Fn(u64)) -> Result<(), String> {
    let mut child = curl().args(["-sSfL", "--retry", "2", "-o"]).arg(part).arg(url).stderr(Stdio::piped()).spawn().map_err(|e| format!("couldn't run curl ({e})"))?;
    loop {
        progress(std::fs::metadata(part).map(|x| x.len()).unwrap_or(0));
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            if !st.success() {
                let mut err = String::new();
                if let Some(mut e) = child.stderr.take() {
                    let _ = e.read_to_string(&mut err);
                }
                return Err(format!("download failed: {}", err.trim()));
            }
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// Fetch the model files. `progress` gets 0..1. Files land under a temporary name and are
/// checked by size.
pub fn download_model(m: &Model, progress: impl Fn(f32)) -> Result<(), String> {
    let dir = model_dir(m);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let total: u64 = m.files.iter().map(|f| f.bytes).sum();
    let mut done = 0;
    for f in m.files {
        let out = dir.join(f.name);
        if std::fs::metadata(&out).is_ok_and(|x| x.len() == f.bytes) {
            done += f.bytes;
            continue;
        }
        let part = dir.join(format!("{}.part", f.name));
        if let Err(e) = fetch_file(f.url, &part, |got| progress(((done + got) as f64 / total as f64) as f32)) {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        if std::fs::metadata(&part).map(|x| x.len()).unwrap_or(0) != f.bytes {
            let _ = std::fs::remove_file(&part);
            return Err(format!("{} came down the wrong size", f.name));
        }
        std::fs::rename(&part, &out).map_err(|e| e.to_string())?;
        done += f.bytes;
    }
    progress(1.0);
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn curl() -> std::process::Command {
    let mut c = std::process::Command::new("curl.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    c.stdin(Stdio::null()).stdout(Stdio::null());
    c
}

fn environment() -> Result<ort::environment::Environment, String> {
    static ENV: OnceLock<Result<ort::environment::Environment, String>> = OnceLock::new();
    ENV.get_or_init(|| ort::init().with_name("khaos-motion").build().map_err(|e| e.to_string())).clone()
}

/// A model on the graphics card (DirectML, `gpu`; NNAPI on the phone) or the CPU.
fn session(path: &Path, gpu: bool) -> Result<Session, String> {
    let env = environment()?;
    #[cfg(not(target_os = "android"))]
    let fast = ort::ep::DirectML::default().build();
    // the phone's AI chip in half floats (what it is built for); parts it can't run go to the CPU
    #[cfg(target_os = "android")]
    let fast = ort::ep::NNAPI::default().with_fp16(true).build();
    let eps = if gpu { vec![fast, ort::ep::CPU::default().build()] } else { vec![ort::ep::CPU::default().build()] };
    let build = || -> ort::Result<Session> {
        Session::builder(&env)?
            .with_execution_providers(&eps)
            .map_err(|e| -> ort::Error { e.into() })?
            // DirectML needs these two off (NNAPI doesn't mind)
            .with_memory_pattern(false)
            .map_err(|e| -> ort::Error { e.into() })?
            .with_parallel_execution(false)
            .map_err(|e| -> ort::Error { e.into() })?
            .commit_from_file(path)
    };
    build().map_err(|e| format!("{}: {e}", path.display()))
}

pub struct DepthModel {
    encoder: Session,
    head: Session,
}

/// One frame's encoder output: 4 layers of `TOKENS × DIM`.
type Features = [Vec<f32>; 4];

impl DepthModel {
    pub fn load() -> Result<Self, String> {
        let dir = model_dir(&DEPTH);
        // the head looks at 32 frames at once: more memory than many cards have, so it runs on the
        // CPU unless KM_DEPTH_HEAD_GPU is set
        let head_gpu = std::env::var_os("KM_DEPTH_HEAD_GPU").is_some();
        Ok(DepthModel { encoder: session(&dir.join(DEPTH.files[0].name), true)?, head: session(&dir.join(DEPTH.files[1].name), head_gpu)? })
    }

    /// `rgb`: `DEPTH_W × DEPTH_H` RGB bytes.
    fn encode(&mut self, rgb: &[u8]) -> Result<Features, String> {
        const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
        const STD: [f32; 3] = [0.229, 0.224, 0.225];
        let n = DEPTH_W * DEPTH_H;
        let mut x = vec![0f32; 3 * n];
        for (i, px) in rgb.chunks_exact(3).enumerate() {
            for c in 0..3 {
                x[c * n + i] = (px[c] as f32 / 255.0 - MEAN[c]) / STD[c];
            }
        }
        let input = ort::value::Tensor::from_array(([1usize, 3, DEPTH_H, DEPTH_W], x)).map_err(|e| e.to_string())?;
        let out = self.encoder.run(ort::inputs![input]).map_err(|e| e.to_string())?;
        let take = |i: usize| -> Result<Vec<f32>, String> { Ok(out[i].try_extract_tensor::<f32>().map_err(|e| e.to_string())?.1.to_vec()) };
        Ok([take(0)?, take(1)?, take(2)?, take(3)?])
    }

    /// Depth (bigger = nearer) of `WINDOW` frames from their features.
    fn depth(&mut self, frames: &[&Features]) -> Result<Vec<Vec<f32>>, String> {
        let per = TOKENS * DIM;
        let mut inputs = Vec::with_capacity(4);
        for layer in 0..4 {
            let mut v = Vec::with_capacity(WINDOW * per);
            for f in frames {
                v.extend_from_slice(&f[layer]);
            }
            inputs.push(ort::value::Tensor::from_array(([WINDOW, TOKENS, DIM], v)).map_err(|e| e.to_string())?);
        }
        let [a, b, c, d]: [_; 4] = inputs.try_into().map_err(|_| "inputs")?;
        let out = self.head.run(ort::inputs![a, b, c, d]).map_err(|e| e.to_string())?;
        let (_, data) = out[0].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
        Ok(data.chunks_exact(DEPTH_W * DEPTH_H).map(|c| c.to_vec()).collect())
    }
}

/// Scale and shift that put `new` onto `old` (least squares over a sparse grid of pixels).
fn fit(new: &[f32], old: &[f32]) -> (f32, f32) {
    let (mut sx, mut sy, mut sxx, mut sxy, mut n) = (0f64, 0f64, 0f64, 0f64, 0f64);
    for i in (0..new.len()).step_by(37) {
        let (x, y) = (new[i] as f64, old[i] as f64);
        sx += x;
        sy += y;
        sxx += x * x;
        sxy += x * y;
        n += 1.0;
    }
    let den = n * sxx - sx * sx;
    if n < 2.0 || den.abs() < 1e-12 {
        return (1.0, 0.0);
    }
    let a = (n * sxy - sx * sy) / den;
    (a as f32, ((sy - a * sx) / n) as f32)
}

/// Depth of a whole clip, frame by frame in order: windows of 32 frames, each one lined up with
/// the last on the frames they share and cross-faded there, so the depth never jumps.
/// `frames` yields RGB at `DEPTH_W × DEPTH_H`; `emit` gets each finished depth frame.
fn depth_clip(model: &mut DepthModel, mut frames: impl FnMut() -> Option<Vec<u8>>, mut emit: impl FnMut(Vec<f32>) -> Result<(), String>) -> Result<(), String> {
    // the shared frames of the previous window: (features, depth already lined up)
    let mut carry: Vec<(Features, Vec<f32>)> = Vec::new();
    let mut ended = false;
    while !ended {
        let mut feats: Vec<Features> = carry.iter().map(|(f, _)| f.clone()).collect();
        let fresh_from = feats.len();
        while feats.len() < WINDOW {
            match frames() {
                Some(rgb) => feats.push(model.encode(&rgb)?),
                None => {
                    ended = true;
                    break;
                }
            }
        }
        let real = feats.len();
        if real == fresh_from {
            // nothing new: the carried frames were already finished
            for (_, d) in carry.drain(..) {
                emit(d)?;
            }
            break;
        }
        // a short last window is padded with its last frame
        let last = feats[real - 1].clone();
        while feats.len() < WINDOW {
            feats.push(last.clone());
        }
        let refs: Vec<&Features> = feats.iter().collect();
        let mut depth = model.depth(&refs)?;
        depth.truncate(real);
        if !carry.is_empty() {
            // line this window up with the last one on the shared frames, then cross-fade them
            let (mut a, mut b) = (0.0, 0.0);
            for (k, (_, old)) in carry.iter().enumerate() {
                let (ka, kb) = fit(&depth[k], old);
                a += ka;
                b += kb;
            }
            let (a, b) = (a / carry.len() as f32, b / carry.len() as f32);
            for d in depth.iter_mut() {
                d.iter_mut().for_each(|v| *v = *v * a + b);
            }
            let n = carry.len();
            for (k, (_, old)) in carry.iter().enumerate() {
                let w = (k + 1) as f32 / (n + 1) as f32;
                for (v, o) in depth[k].iter_mut().zip(old) {
                    *v = o * (1.0 - w) + *v * w;
                }
            }
        }
        // everything but the frames the next window shares is final
        let keep = if ended { 0 } else { OVERLAP.min(real) };
        let finished = real - keep;
        let mut tail_feats = feats.split_off(finished);
        tail_feats.truncate(keep);
        let tail_depth = depth.split_off(finished);
        for d in depth {
            emit(d)?;
        }
        carry = tail_feats.into_iter().zip(tail_depth).collect();
        if ended {
            for (_, d) in carry.drain(..) {
                emit(d)?;
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- depth clips (cache)

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// 0..1
    Building(f32),
    Ready,
    Failed(String),
}

fn jobs() -> &'static Mutex<HashMap<PathBuf, State>> {
    static JOBS: OnceLock<Mutex<HashMap<PathBuf, State>>> = OnceLock::new();
    JOBS.get_or_init(Default::default)
}

/// Where the depth clip of `src` goes: named after the file, its size and its date, so editing
/// the source makes a new one (like the optical-flow copies).
pub fn depth_path(src: &Path) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut h);
    if let Ok(m) = std::fs::metadata(src) {
        m.len().hash(&mut h);
        m.modified().ok().hash(&mut h);
    }
    let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    km_core::file::data_dir().join("cache").join("depth").join(format!("{stem}-{:016x}-depth.mp4", h.finish()))
}

pub fn depth_ready(src: &Path) -> Option<PathBuf> {
    let p = depth_path(src);
    p.is_file().then_some(p)
}

pub fn depth_state(src: &Path) -> Option<State> {
    if depth_ready(src).is_some() {
        return Some(State::Ready);
    }
    jobs().lock().ok().and_then(|j| j.get(src).cloned())
}

/// The model download (keyed by its folder in the same job list), if one ran this session.
pub fn model_state(m: &Model) -> Option<State> {
    if model_ready(m) {
        return Some(State::Ready);
    }
    jobs().lock().ok().and_then(|j| j.get(&model_dir(m)).cloned())
}

/// Fetch a model in the background (only after the user agreed), then run `then`.
pub fn start_model_download(m: &'static Model, then: impl FnOnce() + Send + 'static) {
    let key = model_dir(m);
    {
        let Ok(mut j) = jobs().lock() else { return };
        if matches!(j.get(&key), Some(State::Building(_))) {
            return;
        }
        j.insert(key.clone(), State::Building(0.0));
    }
    let _ = std::thread::Builder::new().name("km-model".into()).spawn(move || {
        let set = |s: State| {
            if let Ok(mut j) = jobs().lock() {
                j.insert(key.clone(), s);
            }
        };
        match download_model(m, |k| set(State::Building(k))) {
            Ok(()) => {
                set(State::Ready);
                then();
            }
            Err(e) => set(State::Failed(e)),
        }
    });
}

/// Start making the depth clip in the background unless it exists or is being made. The model
/// must be downloaded first (`model_ready(&DEPTH)`).
pub fn ensure_depth(src: &Path, info: MediaInfo) {
    if depth_ready(src).is_some() {
        return;
    }
    {
        let Ok(mut j) = jobs().lock() else { return };
        if matches!(j.get(src), Some(State::Building(_))) {
            return;
        }
        j.insert(src.to_path_buf(), State::Building(0.0));
    }
    let src = src.to_path_buf();
    let _ = std::thread::Builder::new().name("km-depth".into()).spawn(move || {
        let set = |s: State| {
            if let Ok(mut j) = jobs().lock() {
                j.insert(src.clone(), s);
            }
        };
        let result = build_depth(&src, &depth_path(&src), info, |k| set(State::Building(k)));
        set(match result {
            Ok(()) => State::Ready,
            Err(e) => State::Failed(e),
        });
    });
}

fn build_depth(src: &Path, out: &Path, info: MediaInfo, progress: impl Fn(f32)) -> Result<(), String> {
    let dir = out.parent().ok_or("no cache folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let fps = info.fps.max(1.0);
    let total = (info.duration * fps).round().max(1.0);
    let mut model = DepthModel::load()?;
    let [bx, by, cw, ch] = depth_box(info.width, info.height);
    // the clip's own part of a model-sized frame
    let crop = move |d: &[f32]| -> Vec<f32> { (by..by + ch).flat_map(|y| d[y * DEPTH_W + bx..y * DEPTH_W + bx + cw].iter().copied()).collect() };
    // pass 1: depth of every frame, kept raw on disk; also how deep the whole clip goes
    let raw_path = out.with_extension("raw");
    let mut raw = std::io::BufWriter::new(std::fs::File::create(&raw_path).map_err(|e| e.to_string())?);
    let mut decoder = crate::media::tool_cmd("ffmpeg")
        .ok_or("FFmpeg not found")?
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(src)
        .args(["-an", "-sn", "-vf", &format!("scale={cw}:{ch}:flags=bicubic,pad={DEPTH_W}:{DEPTH_H}:{bx}:{by}:color=black"), "-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut pipe = decoder.stdout.take().ok_or("no pipe")?;
    let mut read = 0.0;
    let mut samples: Vec<f32> = Vec::new();
    let mut count = 0usize;
    let result = depth_clip(
        &mut model,
        || {
            let mut buf = vec![0u8; DEPTH_W * DEPTH_H * 3];
            pipe.read_exact(&mut buf).ok()?;
            read += 1.0;
            progress((read / total * 0.9).min(0.9) as f32);
            Some(buf)
        },
        |d| {
            let d = crop(&d);
            samples.extend(d.iter().step_by(101).copied());
            count += 1;
            raw.write_all(bytemuck::cast_slice(&d)).map_err(|e| e.to_string())
        },
    );
    let _ = decoder.kill();
    let _ = decoder.wait();
    drop(raw);
    if let Err(e) = result {
        let _ = std::fs::remove_file(&raw_path);
        return Err(e);
    }
    // pass 2: 8-bit depth clip, nearest 1 % white, farthest 1 % black
    samples.sort_by(f32::total_cmp);
    let lo = samples.get(samples.len() / 100).copied().unwrap_or(0.0);
    let hi = samples.get(samples.len() * 99 / 100).copied().unwrap_or(1.0);
    let span = (hi - lo).max(1e-6);
    let tmp = out.with_extension("part.mp4");
    let encoder = ["h264_nvenc", "h264_mf", "libopenh264"].into_iter().find(|e| crate::media::encoder_works(e)).ok_or("no H.264 encoder")?;
    let quality: &[&str] = if encoder == "h264_nvenc" { &["-preset", "p5", "-rc", "vbr", "-cq", "14", "-b:v", "0"] } else { &["-b:v", "20M"] };
    let mut enc = crate::media::tool_cmd("ffmpeg")
        .ok_or("FFmpeg not found")?
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "gray", "-s", &format!("{cw}x{ch}"), "-r", &format!("{fps}"), "-i", "pipe:0", "-c:v", encoder])
        .args(quality)
        .args(["-pix_fmt", "yuv420p"])
        .arg(&tmp)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    {
        let mut stdin = enc.stdin.take().ok_or("no pipe")?;
        let mut r = std::io::BufReader::new(std::fs::File::open(&raw_path).map_err(|e| e.to_string())?);
        let mut frame = vec![0f32; cw * ch];
        for k in 0..count {
            r.read_exact(bytemuck::cast_slice_mut(&mut frame)).map_err(|e| e.to_string())?;
            let gray: Vec<u8> = frame.iter().map(|v| (((v - lo) / span).clamp(0.0, 1.0) * 255.0).round() as u8).collect();
            if stdin.write_all(&gray).is_err() {
                break;
            }
            progress(0.9 + 0.1 * (k + 1) as f32 / count as f32);
        }
    }
    let _ = std::fs::remove_file(&raw_path);
    let status = enc.wait_with_output().map_err(|e| e.to_string())?;
    if !status.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(String::from_utf8_lossy(&status.stderr).trim().to_owned());
    }
    std::fs::rename(&tmp, out).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- RIFE slow-motion copies

/// The finished copy showing source second `at` (`factor`× the frames, cached like the
/// optical-flow copies), and the source second it starts at.
pub fn rife_ready(src: &Path, factor: u32, at: f64) -> Option<(PathBuf, f64)> {
    crate::flow::copy_covering("rife", src, factor, at, at)
}

pub fn rife_state(src: &Path, factor: u32, span: Span) -> Option<State> {
    if crate::flow::copy_covering("rife", src, factor, span.from as f64, span.to as f64).is_some() {
        return Some(State::Ready);
    }
    jobs().lock().ok().and_then(|j| j.get(&crate::flow::copy_path("rife", src, factor, span)).cloned())
}

/// Start making the `factor`× copy of `span` in the background unless one covers it or is being
/// made (the RIFE model must be downloaded first).
pub fn ensure_rife(src: &Path, info: MediaInfo, factor: u32, span: Span) {
    if crate::flow::copy_covering("rife", src, factor, span.from as f64, span.to as f64).is_some() {
        return;
    }
    let out = crate::flow::copy_path("rife", src, factor, span);
    {
        let Ok(mut j) = jobs().lock() else { return };
        if matches!(j.get(&out), Some(State::Building(_))) {
            return;
        }
        j.insert(out.clone(), State::Building(0.0));
    }
    let src = src.to_path_buf();
    let _ = std::thread::Builder::new().name("km-rife".into()).spawn(move || {
        let set = |s: State| {
            if let Ok(mut j) = jobs().lock() {
                j.insert(out.clone(), s);
            }
        };
        match build_rife(&src, &out, info, factor, span, |k| set(State::Building(k))) {
            Ok(()) => {
                crate::flow::copy_made("rife", &src, factor, span, out.clone());
                set(State::Ready);
            }
            Err(e) => set(State::Failed(e)),
        }
    });
}

/// Seconds for one in-between frame at 720×1280 with each way this device can run RIFE's fast
/// mode: `(npu, seconds or why not)`; the CPU first, then NNAPI on the phone. The model must be
/// downloaded. Takes a while (a session and two frames each): run it off the UI thread.
/// One way to run RIFE: on the NPU (NNAPI) or the CPU, with how many threads (0 = every core;
/// phones with a few fast and many slow cores can be quicker on fewer).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct RifeWay {
    pub npu: bool,
    pub threads: usize,
}

/// What `rife_benchmark` found: seconds a frame (or why not) for each way.
pub type RifeSpeeds = Vec<(RifeWay, Result<f64, String>)>;

pub fn rife_benchmark() -> RifeSpeeds {
    let (w, h) = (720usize, 1280usize);
    let (pw, ph) = (w.div_ceil(128) * 128, h.div_ceil(128) * 128);
    // a gradient with a square that moves 60 px between the two frames
    let frame = |sq: usize| -> Vec<u8> {
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let inside = (sq..sq + 160).contains(&x) && (500..660).contains(&y);
                let px = if inside { [250, 170, 40] } else { [(x * 255 / w) as u8, (y * 255 / h) as u8, 200] };
                rgb[(y * w + x) * 3..][..3].copy_from_slice(&px);
            }
        }
        rgb
    };
    let (pa, pb) = (rife_planes(&frame(200), w, h, pw, ph), rife_planes(&frame(260), w, h, pw, ph));
    let cores = std::thread::available_parallelism().map_or(4, |k| k.get());
    let mut ways = vec![RifeWay::default()];
    if cfg!(target_os = "android") {
        ways.extend([4, 2].into_iter().filter(|&n| n < cores).map(|threads| RifeWay { npu: false, threads }));
        ways.push(RifeWay { npu: true, threads: 0 });
    }
    ways.into_iter()
        .map(|way| {
            let run = || -> Result<f64, String> {
                let mut s = rife_session(true, way, [pw, ph])?;
                rife_frame(&mut s, &pa, &pb, 0.5, (w, h, pw, ph))?;
                let t0 = std::time::Instant::now();
                rife_frame(&mut s, &pa, &pb, 0.5, (w, h, pw, ph))?;
                Ok(t0.elapsed().as_secs_f64())
            };
            (way, run())
        })
        .collect()
}

static RIFE_FAST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static RIFE_NPU: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static RIFE_THREADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How the phone runs RIFE (its "Tune for this phone" picks it): RIFE's fast mode, and the way
/// (NNAPI, the phone's AI chip, for the parts it can run; or the CPU on some threads).
pub fn set_rife_mode(fast: bool, way: RifeWay) {
    use std::sync::atomic::Ordering::Relaxed;
    RIFE_FAST.store(fast, Relaxed);
    RIFE_NPU.store(way.npu, Relaxed);
    RIFE_THREADS.store(way.threads, Relaxed);
}

/// The RIFE model as the CPU runs it best: its warps on all cores (`Warp`), and with `fast`
/// RIFE's own fast mode (Practical-RIFE `scale = 0.5`, what it uses for 4K: every refinement
/// block at half its size; the full-size frames are still warped, so edges stay sharp). Rewritten
/// in memory from the downloaded file, which stays as it is.
fn rife_bytes(fast: bool) -> Result<Vec<u8>, String> {
    let mut b = std::fs::read(model_dir(&RIFE).join(RIFE.files[0].name)).map_err(|e| e.to_string())?;
    if fast {
        fast_rife_patch(&mut b)?;
    }
    warp_on_all_cores(&b)
}

/// RIFE on the CPU with our warp; on the phone with `npu`, NNAPI takes the parts it can run (it
/// needs fixed sizes: the padded `[w, h]`).
fn rife_session(fast: bool, RifeWay { npu, threads }: RifeWay, [pw, ph]: [usize; 2]) -> Result<Session, String> {
    let bytes = rife_bytes(fast)?;
    let env = environment()?;
    #[cfg(target_os = "android")]
    let eps = if npu { vec![ort::ep::NNAPI::default().with_fp16(true).build(), ort::ep::CPU::default().build()] } else { vec![ort::ep::CPU::default().build()] };
    #[cfg(not(target_os = "android"))]
    let eps = {
        let _ = npu;
        vec![ort::ep::CPU::default().build()]
    };
    let domain = ort::operator::OperatorDomain::new("km").and_then(|d| d.add(Warp { threads })).map_err(|e| e.to_string())?;
    let build = || -> ort::Result<Session> {
        let mut b = Session::builder(&env)?
            .with_execution_providers(&eps)
            .map_err(|e| -> ort::Error { e.into() })?
            .with_operators(domain)
            .map_err(|e| -> ort::Error { e.into() })?;
        if threads > 0 {
            b = b.with_intra_threads(threads)?;
        }
        if npu {
            b = b.with_dimension_override("h", ph as i64).map_err(|e| -> ort::Error { e.into() })?.with_dimension_override("w", pw as i64).map_err(|e| -> ort::Error { e.into() })?;
        }
        b.commit_from_memory(&bytes)
    };
    build().map_err(|e| format!("RIFE: {e}"))
}

/// RIFE's warp (ONNX GridSample with bilinear, border, align_corners), split over rows on every
/// core. ONNX Runtime's CPU one splits only over the 3 or 4 channels and took over half of each
/// frame (18 warps a frame at full size).
/// `threads`: how many to split over (0 = every core).
struct Warp {
    threads: usize,
}

impl ort::operator::Operator for Warp {
    type Kernel<'a> = ort::operator::BoxedKernel<'a>;

    fn name(&self) -> &str {
        "GridSample"
    }

    fn inputs(&self) -> impl IntoIterator<Item = ort::operator::OperatorInput> {
        [ort::value::TensorElementType::Float32; 2].map(ort::operator::OperatorInput::required)
    }

    fn outputs(&self) -> impl IntoIterator<Item = ort::operator::OperatorOutput> {
        [ort::operator::OperatorOutput::required(ort::value::TensorElementType::Float32)]
    }

    fn create_kernel<'a>(&self, _: &ort::operator::KernelContext<'a>) -> ort::Result<Self::Kernel<'a>> {
        let threads = self.threads;
        Ok(Box::new(move |ctx: &ort::operator::ComputeContext| {
            let missing = || ort::Error::new("warp: missing input");
            let (x, g) = (ctx.input(0)?.ok_or_else(missing)?, ctx.input(1)?.ok_or_else(missing)?);
            let (xs, x) = x.try_extract_tensor::<f32>()?;
            let (gs, g) = g.try_extract_tensor::<f32>()?;
            let d = |v: i64| v.max(0) as usize;
            let (dx, dg) = ([d(xs[0]), d(xs[1]), d(xs[2]), d(xs[3])], [d(gs[1]), d(gs[2])]);
            let mut out = ctx.output(0, vec![xs[0], xs[1], gs[1], gs[2]])?.ok_or_else(|| ort::Error::new("warp: no output"))?;
            let (_, o) = out.try_extract_tensor_mut::<f32>()?;
            warp_border(x, g, o, dx, dg, threads);
            Ok(())
        }))
    }
}

/// `o[n, c, y, x]` = `x` sampled bilinearly at grid `g[n, y, x]` (-1..1 spans the corner pixels'
/// centres; past them, the edge pixel).
fn warp_border(x: &[f32], g: &[f32], o: &mut [f32], [n, c, h, w]: [usize; 4], [ho, wo]: [usize; 2], threads: usize) {
    if n * c * h * w == 0 || ho * wo == 0 {
        return;
    }
    let threads = if threads > 0 { threads } else { std::thread::available_parallelism().map_or(4, |k| k.get()) };
    let rows = ho.div_ceil(threads);
    let (mw, mh) = ((w - 1) as f32, (h - 1) as f32);
    for b in 0..n {
        let xb = &x[b * c * h * w..(b + 1) * c * h * w];
        let gb = &g[b * ho * wo * 2..(b + 1) * ho * wo * 2];
        // each thread does the same rows of every channel
        let mut bands: Vec<Vec<&mut [f32]>> = (0..ho.div_ceil(rows)).map(|_| Vec::with_capacity(c)).collect();
        for plane in o[b * c * ho * wo..(b + 1) * c * ho * wo].chunks_mut(ho * wo) {
            for (k, band) in plane.chunks_mut(rows * wo).enumerate() {
                bands[k].push(band);
            }
        }
        std::thread::scope(|s| {
            for (k, mut band) in bands.into_iter().enumerate() {
                s.spawn(move || {
                    let first = k * rows * wo;
                    for i in 0..band[0].len() {
                        let gi = (first + i) * 2;
                        let sx = ((gb[gi] + 1.0) * 0.5 * mw).clamp(0.0, mw);
                        let sy = ((gb[gi + 1] + 1.0) * 0.5 * mh).clamp(0.0, mh);
                        let (x0, y0) = (sx as usize, sy as usize);
                        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
                        let (fx, fy) = (sx - x0 as f32, sy - y0 as f32);
                        let (r0, r1) = (y0 * w, y1 * w);
                        for (ch, out) in band.iter_mut().enumerate() {
                            let p = &xb[ch * h * w..(ch + 1) * h * w];
                            let top = p[r0 + x0] + (p[r0 + x1] - p[r0 + x0]) * fx;
                            let bot = p[r1 + x0] + (p[r1 + x1] - p[r1 + x0]) * fx;
                            out[i] = top + (bot - top) * fy;
                        }
                    }
                });
            }
        });
    }
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn put_field(out: &mut Vec<u8>, field: u64, payload: &[u8]) {
    put_varint(out, field << 3 | 2);
    put_varint(out, payload.len() as u64);
    out.extend_from_slice(payload);
}

/// The model with its GridSample nodes moved to our domain "km" (run by `Warp`). Only warps like
/// RIFE's (bilinear, border, align_corners) are taken.
fn warp_on_all_cores(b: &[u8]) -> Result<Vec<u8>, String> {
    let bad = |what: &str| format!("the RIFE model has an unexpected warp ({what})");
    let mut out = Vec::with_capacity(b.len() + 256);
    let mut warps = 0;
    for (f, wire, full, pay) in pb_all(b, 0..b.len()).ok_or_else(|| bad("model"))? {
        if f != 7 || wire != 2 {
            out.extend_from_slice(&b[full]);
            continue;
        }
        let mut graph = Vec::with_capacity(pay.len() + 256);
        for (gf, gw, gfull, gpay) in pb_all(b, pay).ok_or_else(|| bad("graph"))? {
            let node = if gf == 1 && gw == 2 { pb_all(b, gpay.clone()) } else { None };
            let is_warp = node.as_ref().is_some_and(|n| n.iter().any(|(k, w, _, r)| *k == 4 && *w == 2 && &b[r.clone()] == b"GridSample"));
            if !is_warp {
                graph.extend_from_slice(&b[gfull]);
                continue;
            }
            for (k, w, _, attr) in node.unwrap_or_default() {
                if k != 5 || w != 2 {
                    continue;
                }
                let a = pb_all(b, attr).ok_or_else(|| bad("attribute"))?;
                let get = |n: u64| a.iter().find(|f| f.0 == n).map(|f| f.3.clone());
                let name = get(1).map(|r| &b[r]).unwrap_or_default();
                let ok = match name {
                    b"align_corners" => get(3).and_then(|r| varint(b, &mut r.start.clone())) == Some(1),
                    b"mode" => get(4).is_some_and(|r| &b[r] == b"bilinear"),
                    b"padding_mode" => get(4).is_some_and(|r| &b[r] == b"border"),
                    _ => false,
                };
                if !ok {
                    return Err(bad(&String::from_utf8_lossy(name)));
                }
            }
            let mut nb = b[gpay].to_vec();
            put_field(&mut nb, 7, b"km"); // domain (the last one counts)
            put_field(&mut graph, 1, &nb);
            warps += 1;
        }
        put_field(&mut out, 7, &graph);
    }
    if warps == 0 {
        return Err(bad("none found"));
    }
    // opset_import { domain: "km", version: 1 }
    let mut op = Vec::new();
    put_field(&mut op, 1, b"km");
    put_varint(&mut op, 2 << 3);
    put_varint(&mut op, 1);
    put_field(&mut out, 8, &op);
    Ok(out)
}

fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let c = *b.get(*i)?;
        *i += 1;
        v |= ((c & 0x7F) as u64) << shift;
        if c < 0x80 {
            return Some(v);
        }
    }
    None
}

/// Every field of the protobuf message in `b[r]`: (field number, wire type, the whole field,
/// its value: the payload of a length-delimited field, else the value's bytes).
#[allow(clippy::type_complexity)]
fn pb_all(b: &[u8], r: std::ops::Range<usize>) -> Option<Vec<(u64, u8, std::ops::Range<usize>, std::ops::Range<usize>)>> {
    let (mut i, mut out) = (r.start, Vec::new());
    while i < r.end {
        let start = i;
        let key = varint(b, &mut i)?;
        let mut v = i..i;
        match key & 7 {
            0 => {
                varint(b, &mut i)?;
            }
            1 => i += 8,
            5 => i += 4,
            2 => {
                let n = varint(b, &mut i)? as usize;
                v.start = i;
                i += n;
            }
            _ => return None,
        }
        if i > r.end {
            return None;
        }
        v.end = i;
        out.push((key >> 3, (key & 7) as u8, start..i, v));
    }
    Some(out)
}

/// The length-delimited fields of the protobuf message in `b[r]`: (field number, payload).
fn pb_fields(b: &[u8], r: std::ops::Range<usize>) -> Option<Vec<(u64, std::ops::Range<usize>)>> {
    Some(pb_all(b, r)?.into_iter().filter(|f| f.1 == 2).map(|f| (f.0, f.3)).collect())
}

/// Rewrite the 4.25 model into RIFE's fast mode in place (same byte length): every block's scale
/// doubled. Block 4's `× scale` was dropped in the export (it was × 1), so its flow outputs are
/// doubled in its last layer's weights instead. Every value is checked before it is changed.
fn fast_rife_patch(b: &mut [u8]) -> Result<(), String> {
    let bad = |what: &str| format!("the RIFE model isn't the one fast mode knows ({what})");
    let text = |b: &[u8], r: &std::ops::Range<usize>| String::from_utf8_lossy(&b[r.clone()]).into_owned();
    // a tensor's float bytes: raw_data (9) or packed float_data (4)
    let floats = |b: &[u8], t: std::ops::Range<usize>| -> Option<std::ops::Range<usize>> {
        let f = pb_fields(b, t)?;
        f.iter().find(|(n, _)| *n == 9).or_else(|| f.iter().find(|(n, _)| *n == 4)).map(|(_, r)| r.clone())
    };
    let graph = pb_fields(b, 0..b.len()).and_then(|f| f.into_iter().find(|(n, _)| *n == 7)).ok_or_else(|| bad("graph"))?.1;
    let (mut consts, mut inits) = (HashMap::new(), HashMap::new());
    for (n, r) in pb_fields(b, graph).ok_or_else(|| bad("nodes"))? {
        if n != 1 && n != 5 {
            continue;
        }
        let f = pb_fields(b, r.clone()).ok_or_else(|| bad("node"))?;
        if n == 1 {
            // a Constant node of a block: its output name → its value
            let Some(name) = f.iter().find(|(k, _)| *k == 2).map(|(_, r)| text(b, r)) else { continue };
            if !name.starts_with("/block") {
                continue;
            }
            for (_, attr) in f.iter().filter(|(k, _)| *k == 5) {
                for (_, t) in pb_fields(b, attr.clone()).unwrap_or_default().into_iter().filter(|(k, _)| *k == 5) {
                    if let Some(v) = floats(b, t) {
                        consts.insert(name.clone(), v);
                    }
                }
            }
        } else if n == 5
            && let Some(name) = f.iter().find(|(k, _)| *k == 8).map(|(_, r)| text(b, r))
            && name.starts_with("net.block4.lastconv.0.")
            && let Some(v) = floats(b, r)
        {
            inits.insert(name, v);
        }
    }
    let get = |b: &[u8], r: &std::ops::Range<usize>| -> Vec<f32> { b[r.clone()].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect() };
    let mut set = |b: &mut [u8], name: &str, was: &[f32], now: &[f32]| -> Result<(), String> {
        let r = consts.remove(name).ok_or_else(|| bad(name))?;
        if get(b, &r) != was {
            return Err(bad(name));
        }
        for (c, v) in b[r].as_chunks_mut::<4>().0.iter_mut().zip(now) {
            *c = v.to_le_bytes();
        }
        Ok(())
    };
    for i in 0..5 {
        let (s, n) = ((16 >> i) as f32, (32 >> i) as f32);
        let c = |k: &str| format!("/block{i}/Constant{k}_output_0");
        // the block's input (and flow) shrunk by 1/scale, its output grown by scale, the flow × scale
        set(b, &c(""), &[1.0, 1.0, 1.0 / s, 1.0 / s], &[1.0, 1.0, 1.0 / n, 1.0 / n])?;
        if i == 0 {
            set(b, &c("_1"), &[1.0, 1.0, s, s], &[1.0, 1.0, n, n])?;
            set(b, &c("_6"), &[s], &[n])?;
        } else {
            set(b, &c("_1"), &[1.0, 1.0, 1.0 / s, 1.0 / s], &[1.0, 1.0, 1.0 / n, 1.0 / n])?;
            set(b, &c("_3"), &[s], &[n])?;
            set(b, &c("_4"), &[1.0, 1.0, s, s], &[1.0, 1.0, n, n])?;
            if i < 4 {
                set(b, &c("_9"), &[s], &[n])?;
            }
        }
    }
    // block 4's ConvTranspose [32 in, 52 out, 4, 4] then pixel shuffle (CRD, 2): flow = out 0..16
    let (Some(w), Some(bias)) = (inits.get("net.block4.lastconv.0.weight"), inits.get("net.block4.lastconv.0.bias")) else { return Err(bad("block4 weights")) };
    if w.len() != 32 * 52 * 16 * 4 || bias.len() != 52 * 4 {
        return Err(bad("block4 sizes"));
    }
    let twice = |c: &mut [u8; 4]| *c = (f32::from_le_bytes(*c) * 2.0).to_le_bytes();
    let wc = b[w.clone()].as_chunks_mut::<4>().0;
    for cin in 0..32 {
        wc[cin * 52 * 16..cin * 52 * 16 + 16 * 16].iter_mut().for_each(twice);
    }
    b[bias.clone()].as_chunks_mut::<4>().0[..16].iter_mut().for_each(twice);
    Ok(())
}

/// RGB bytes → the model's padded planes (0..1, zeros past the picture).
fn rife_planes(rgb: &[u8], w: usize, h: usize, pw: usize, ph: usize) -> Vec<f32> {
    let mut x = vec![0f32; 3 * pw * ph];
    for y in 0..h {
        for xx in 0..w {
            let i = (y * w + xx) * 3;
            for c in 0..3 {
                x[c * pw * ph + y * pw + xx] = rgb[i + c] as f32 / 255.0;
            }
        }
    }
    x
}

/// One in-between frame from RIFE at `t` (0..1) of two frames' padded planes: RGB bytes, `w` × `h`.
fn rife_frame(model: &mut Session, pa: &[f32], pb: &[f32], t: f32, (w, h, pw, ph): (usize, usize, usize, usize)) -> Result<Vec<u8>, String> {
    let i0 = ort::value::Tensor::from_array(([1usize, 3, ph, pw], pa.to_vec())).map_err(|e| e.to_string())?;
    let i1 = ort::value::Tensor::from_array(([1usize, 3, ph, pw], pb.to_vec())).map_err(|e| e.to_string())?;
    let tt = ort::value::Tensor::from_array(([1usize, 1, 1, 1], vec![t])).map_err(|e| e.to_string())?;
    let res = model.run(ort::inputs!["img0" => i0, "img1" => i1, "t" => tt]).map_err(|e| e.to_string())?;
    let (_, d) = res[0].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
    let mut rgb = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            for c in 0..3 {
                rgb[(y * w + x) * 3 + c] = (d[c * pw * ph + y * pw + x].clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
    Ok(rgb)
}

/// The phone: its own decoder and encoder around RIFE, at most 1280 px on the long side (each
/// in-between frame is a full run of the model on the phone's chip).
#[cfg(target_os = "android")]
fn build_rife(src: &Path, out: &Path, info: MediaInfo, factor: u32, span: Span, progress: impl Fn(f32)) -> Result<(), String> {
    let dir = out.parent().ok_or("no cache folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let k = (1280.0 / info.width.max(info.height).max(1) as f64).min(1.0);
    let even = |v: u32| ((v as f64 * k).round() as usize).max(2) & !1;
    let (w, h) = (even(info.width), even(info.height));
    let (pw, ph) = (w.div_ceil(128) * 128, h.div_ceil(128) * 128);
    let fps = info.fps.max(1.0);
    let total = (span.secs(info.duration) * fps).round().max(1.0);
    use std::sync::atomic::Ordering::Relaxed;
    let way = RifeWay { npu: RIFE_NPU.load(Relaxed), threads: RIFE_THREADS.load(Relaxed) };
    let mut model = rife_session(RIFE_FAST.load(Relaxed), way, [pw, ph])?;
    let tmp = out.with_extension("part.mp4");
    let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(3);
    let path = src.to_path_buf();
    let decoder = std::thread::Builder::new().name("km-rife-dec".into()).spawn(move || crate::media_android::decode(&path, span.from as f64, [w as u32, h as u32], fps, tx)).map_err(|e| e.to_string())?;
    let rgb_of = |rgba: &[u8]| -> Vec<u8> { rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect() };
    let rgba_of = |rgb: &[u8]| -> Vec<u8> { rgb.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect() };
    let result = (|| -> Result<(), String> {
        let mut mp4 = crate::encode_android::Mp4::create(&tmp, w as u32, h as u32, fps * factor as f64, None)?;
        let mut prev: Option<(Vec<u8>, Vec<f32>)> = None;
        let mut n = 0.0;
        let (start, mut lap) = (std::time::Instant::now(), std::time::Instant::now());
        // the decoder stops when this stops reading
        for frame in rx.into_iter().take(total as usize) {
            if n > 0.0 && n % 10.0 == 0.0 {
                log::info!("RIFE {way:?}: {n}/{total} frames, {:.2} s per new frame lately", lap.elapsed().as_secs_f64() / (10.0 * (factor - 1) as f64));
                lap = std::time::Instant::now();
            }
            if frame.len() != w * h * 4 {
                return Err("the decoder gave a frame of the wrong size".into());
            }
            let planes = rife_planes(&rgb_of(&frame), w, h, pw, ph);
            if let Some((_, pa)) = &prev {
                for i in 1..factor {
                    let rgb = rife_frame(&mut model, pa, &planes, i as f32 / factor as f32, (w, h, pw, ph))?;
                    mp4.push(&rgba_of(&rgb))?;
                }
            }
            mp4.push(&frame)?;
            prev = Some((frame, planes));
            n += 1.0;
            progress((n / total).min(0.99) as f32);
        }
        if let Some((last, _)) = &prev {
            for _ in 1..factor {
                mp4.push(last)?;
            }
        }
        log::info!("RIFE {way:?}: {n} frames ×{factor} in {:.1} s", start.elapsed().as_secs_f64());
        mp4.finish()
    })();
    let decoded = decoder.join().map_err(|_| "the decoder crashed".to_owned())?;
    if let Err(e) = result.and(decoded) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, out).map_err(|e| e.to_string())
}

#[cfg(not(target_os = "android"))]
fn build_rife(src: &Path, out: &Path, info: MediaInfo, factor: u32, span: Span, progress: impl Fn(f32)) -> Result<(), String> {
    let dir = out.parent().ok_or("no cache folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (w, h) = ((info.width as usize).max(2) & !1, (info.height as usize).max(2) & !1);
    // the model wants sides in multiples of 128
    let (pw, ph) = (w.div_ceil(128) * 128, h.div_ceil(128) * 128);
    let fps = info.fps.max(1.0);
    let total = (span.secs(info.duration) * fps).round().max(1.0);
    let mut model = session(&model_dir(&RIFE).join(RIFE.files[0].name), true)?;
    let mut decoder = crate::media::tool_cmd("ffmpeg")
        .ok_or("FFmpeg not found")?
        .args(["-hide_banner", "-loglevel", "error", "-ss", &span.from.to_string(), "-t", &format!("{:.3}", span.secs(info.duration)), "-i"])
        .arg(src)
        .args(["-an", "-sn", "-vf", &format!("scale={w}:{h}"), "-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut pipe = decoder.stdout.take().ok_or("no pipe")?;
    let tmp = out.with_extension("part.mp4");
    let encoder = ["h264_nvenc", "h264_mf", "libopenh264"].into_iter().find(|e| crate::media::encoder_works(e)).ok_or("no H.264 encoder")?;
    let quality: &[&str] = if encoder == "h264_nvenc" { &["-preset", "p5", "-rc", "vbr", "-cq", "16", "-b:v", "0"] } else { &["-b:v", "40M"] };
    let mut enc = crate::media::tool_cmd("ffmpeg")
        .ok_or("FFmpeg not found")?
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &format!("{w}x{h}"), "-r", &format!("{}", fps * factor as f64), "-i", "pipe:0", "-c:v", encoder])
        .args(quality)
        .args(["-pix_fmt", "yuv420p"])
        .arg(&tmp)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdin = enc.stdin.take().ok_or("no pipe")?;
    let read = |pipe: &mut std::process::ChildStdout| -> Option<Vec<u8>> {
        let mut buf = vec![0u8; w * h * 3];
        pipe.read_exact(&mut buf).ok().map(|_| buf)
    };
    let mut result = Ok(());
    if let Some(mut a) = read(&mut pipe) {
        let mut n = 0.0;
        loop {
            if stdin.write_all(&a).is_err() {
                break;
            }
            let Some(b) = read(&mut pipe) else { break };
            let (pa, pb) = (rife_planes(&a, w, h, pw, ph), rife_planes(&b, w, h, pw, ph));
            for k in 1..factor {
                let t = k as f32 / factor as f32;
                let frame = rife_frame(&mut model, &pa, &pb, t, (w, h, pw, ph));
                match frame {
                    Ok(f) => {
                        if stdin.write_all(&f).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
            }
            if result.is_err() {
                break;
            }
            n += 1.0;
            progress((n / total).min(0.99) as f32);
            a = b;
        }
    }
    drop(stdin);
    let _ = decoder.kill();
    let _ = decoder.wait();
    let status = enc.wait_with_output().map_err(|e| e.to_string())?;
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if !status.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(String::from_utf8_lossy(&status.stderr).trim().to_owned());
    }
    std::fs::rename(&tmp, out).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    /// Full and fast RIFE on the CPU for two frames (KM_RIFE_MODEL, KM_INTERP_A/B) → timings and
    /// both middle frames in KM_INTERP_DUMP.
    #[test]
    #[ignore]
    fn fast_rife_on_two_files() {
        let vars = ["KM_RIFE_MODEL", "KM_INTERP_A", "KM_INTERP_B", "KM_INTERP_DUMP"].map(std::env::var_os);
        let [Some(model), Some(fa), Some(fb), Some(dir)] = vars else { return };
        let dir = PathBuf::from(dir);
        let raw = std::fs::read(&model).unwrap();
        let mut fast = raw.clone();
        fast_rife_patch(&mut fast).unwrap();
        let (a, b) = (image::open(fa).unwrap().to_rgb8(), image::open(fb).unwrap().to_rgb8());
        let (w, h) = (a.width() as usize, a.height() as usize);
        let (pw, ph) = (w.div_ceil(128) * 128, h.div_ceil(128) * 128);
        let (pa, pb) = (rife_planes(a.as_raw(), w, h, pw, ph), rife_planes(b.as_raw(), w, h, pw, ph));
        let env = environment().unwrap();
        for (name, bytes, ours) in [("onnx", raw.clone(), false), ("warp", warp_on_all_cores(&raw).unwrap(), true), ("fast", warp_on_all_cores(&fast).unwrap(), true)] {
            let mut sb = Session::builder(&env).unwrap();
            if ours {
                sb = sb.with_operators(ort::operator::OperatorDomain::new("km").unwrap().add(Warp { threads: 0 }).unwrap()).unwrap();
            }
            let mut s = sb.commit_from_memory(&bytes).unwrap();
            rife_frame(&mut s, &pa, &pb, 0.5, (w, h, pw, ph)).unwrap();
            let t0 = std::time::Instant::now();
            let rgb = rife_frame(&mut s, &pa, &pb, 0.5, (w, h, pw, ph)).unwrap();
            eprintln!("{name}: {:?}", t0.elapsed());
            image::save_buffer(dir.join(format!("rife_{name}.png")), &rgb, w as u32, h as u32, image::ColorType::Rgb8).unwrap();
        }
    }

    use super::*;

    #[test]
    fn fit_finds_scale_and_shift() {
        let old: Vec<f32> = (0..1000).map(|i| i as f32 * 0.01).collect();
        let new: Vec<f32> = old.iter().map(|v| (v - 3.0) / 2.0).collect();
        let (a, b) = fit(&new, &old);
        assert!((a - 2.0).abs() < 1e-3 && (b - 3.0).abs() < 1e-3, "{a} {b}");
    }

    #[test]
    fn tall_clips_keep_their_shape() {
        assert_eq!(depth_box(1920, 1080), [0, 3, 910, 512]);
        let [x, y, w, h] = depth_box(1080, 1920);
        assert_eq!((y, h), (0, 518));
        assert_eq!(w, 290);
        assert_eq!(x, (910 - 290) / 2);
    }

    /// Runs the real model on a clip: `KM_DEPTH_TEST=clip.mp4 cargo test -p km_engine depth_on_a_clip -- --ignored --nocapture`
    /// `KM_RIFE_TEST=clip.mp4 cargo test -p km_engine rife_on_a_clip -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn rife_on_a_clip() {
        let src = PathBuf::from(std::env::var("KM_RIFE_TEST").expect("KM_RIFE_TEST"));
        let info = crate::media::probe(&src, km_core::project::MediaKind::Video).expect("probe");
        let t = std::time::Instant::now();
        let out = std::env::temp_dir().join("km_rife_test.mp4");
        let whole = Span { from: 0, to: info.duration.ceil() as u32 };
        build_rife(&src, &out, info, 4, whole, |k| eprint!("\r{:.0}%  ", k * 100.0)).expect("rife");
        eprintln!("\n{} source frames ×4 in {:.1}s -> {}", (info.duration * info.fps).round(), t.elapsed().as_secs_f64(), out.display());
    }

    #[test]
    #[ignore]
    fn depth_on_a_clip() {
        let src = PathBuf::from(std::env::var("KM_DEPTH_TEST").expect("KM_DEPTH_TEST"));
        let info = crate::media::probe(&src, km_core::project::MediaKind::Video).expect("probe");
        let t = std::time::Instant::now();
        let out = std::env::temp_dir().join("km_depth_test.mp4");
        build_depth(&src, &out, info, |k| eprint!("\r{:.0}%  ", k * 100.0)).expect("depth");
        eprintln!("\n{} frames in {:.1}s -> {}", (info.duration * info.fps).round(), t.elapsed().as_secs_f64(), out.display());
    }
}
