//! On-device AI (Vault: 81 - AI Depth & Frame Interpolation). Video Depth Anything Small turns a
//! clip into a depth clip (near = white) once, in the background; the Depth Map effect then plays
//! that copy next to the layer like any video. RIFE 4.25 makes a copy of a clip with 2, 4 or 8×
//! the frames for smooth slow motion (Frame blending › AI), the same way optical flow does. ONNX Runtime runs it on the graphics card through
//! DirectML (any make on Windows), else on the CPU. The model files are fetched on first use,
//! after the user agreed, into the data folder; they are not part of the install.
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

/// Fetch the model files with Windows' curl (no HTTP code in the app, like updates and webhooks).
/// `progress` gets 0..1. Files land under a temporary name and are checked by size.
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
        let mut child = curl().args(["-sSfL", "--retry", "2", "-o"]).arg(&part).arg(f.url).stderr(Stdio::piped()).spawn().map_err(|e| format!("couldn't run curl ({e})"))?;
        loop {
            let got = std::fs::metadata(&part).map(|x| x.len()).unwrap_or(0);
            progress(((done + got) as f64 / total as f64) as f32);
            if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
                if !st.success() {
                    let mut err = String::new();
                    if let Some(mut e) = child.stderr.take() {
                        let _ = e.read_to_string(&mut err);
                    }
                    let _ = std::fs::remove_file(&part);
                    return Err(format!("download failed: {}", err.trim()));
                }
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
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

/// A model on the graphics card (DirectML, `gpu`) or the CPU.
fn session(path: &Path, gpu: bool) -> Result<Session, String> {
    let env = environment()?;
    let eps = if gpu { vec![ort::ep::DirectML::default().build(), ort::ep::CPU::default().build()] } else { vec![ort::ep::CPU::default().build()] };
    let build = || -> ort::Result<Session> {
        Session::builder(&env)?
            .with_execution_providers(&eps)
            .map_err(|e| -> ort::Error { e.into() })?
            // DirectML needs these two off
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

/// The copy of `src` with `factor`× the frames (cached like the optical-flow copies).
pub fn rife_path(src: &Path, factor: u32) -> PathBuf {
    let p = depth_path(src);
    let name = p.file_name().map(|n| n.to_string_lossy().replace("-depth.mp4", &format!("-{factor}x.mp4"))).unwrap_or_default();
    km_core::file::data_dir().join("cache").join("rife").join(name)
}

pub fn rife_ready(src: &Path, factor: u32) -> Option<PathBuf> {
    let p = rife_path(src, factor);
    p.is_file().then_some(p)
}

pub fn rife_state(src: &Path, factor: u32) -> Option<State> {
    if rife_ready(src, factor).is_some() {
        return Some(State::Ready);
    }
    jobs().lock().ok().and_then(|j| j.get(&rife_path(src, factor)).cloned())
}

/// Start making the `factor`× copy in the background unless it exists or is being made (the
/// RIFE model must be downloaded first).
pub fn ensure_rife(src: &Path, info: MediaInfo, factor: u32) {
    let out = rife_path(src, factor);
    if out.is_file() {
        return;
    }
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
        let result = build_rife(&src, &out, info, factor, |k| set(State::Building(k)));
        set(match result {
            Ok(()) => State::Ready,
            Err(e) => State::Failed(e),
        });
    });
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

fn build_rife(src: &Path, out: &Path, info: MediaInfo, factor: u32, progress: impl Fn(f32)) -> Result<(), String> {
    let dir = out.parent().ok_or("no cache folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (w, h) = ((info.width as usize).max(2) & !1, (info.height as usize).max(2) & !1);
    // the model wants sides in multiples of 128
    let (pw, ph) = (w.div_ceil(128) * 128, h.div_ceil(128) * 128);
    let fps = info.fps.max(1.0);
    let total = (info.duration * fps).round().max(1.0);
    let mut model = session(&model_dir(&RIFE).join(RIFE.files[0].name), true)?;
    let mut decoder = crate::media::tool_cmd("ffmpeg")
        .ok_or("FFmpeg not found")?
        .args(["-hide_banner", "-loglevel", "error", "-i"])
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
                let frame = (|| -> Result<Vec<u8>, String> {
                    let i0 = ort::value::Tensor::from_array(([1usize, 3, ph, pw], pa.clone())).map_err(|e| e.to_string())?;
                    let i1 = ort::value::Tensor::from_array(([1usize, 3, ph, pw], pb.clone())).map_err(|e| e.to_string())?;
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
                })();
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
        build_rife(&src, &out, info, 4, |k| eprint!("\r{:.0}%  ", k * 100.0)).expect("rife");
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
