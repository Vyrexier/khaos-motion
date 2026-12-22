//! Sound (Vault: 52 - Media Loading): FFmpeg decodes every sound to 48 kHz stereo float once,
//! a cpal (WASAPI on Windows) stream mixes the layers live, and the playhead follows the audio
//! clock while playing so picture and sound stay in sync. Export mixes the same clips offline.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use km_core::fx::Effect;
use km_core::project::{Comp, Layer, LayerKind, Media, NEST_MAX};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

pub const RATE: u32 = 48_000;
/// stereo frames per waveform bucket (~5 ms)
pub const PEAK_FRAMES: usize = 256;

pub struct Decoded {
    /// interleaved stereo f32 at `RATE`
    pub samples: Arc<Vec<f32>>,
    /// max |sample| per `PEAK_FRAMES` frames, for drawing waveforms
    pub peaks: Arc<Vec<f32>>,
}

/// Decode any file's sound track to 48 kHz stereo float (FFmpeg; on Android the phone's decoder).
pub fn decode(path: &Path) -> Result<Decoded, String> {
    let samples = decode_samples(path)?;
    let peaks = samples.chunks(PEAK_FRAMES * 2).map(|c| c.iter().fold(0.0f32, |m, v| m.max(v.abs()))).collect();
    Ok(Decoded { samples: Arc::new(samples), peaks: Arc::new(peaks) })
}

#[cfg(target_os = "android")]
fn decode_samples(path: &Path) -> Result<Vec<f32>, String> {
    crate::media_android::decode_audio(path, RATE)
}

#[cfg(not(target_os = "android"))]
fn decode_samples(path: &Path) -> Result<Vec<f32>, String> {
    let mut cmd = crate::media::tool_cmd("ffmpeg").ok_or("FFmpeg not found")?;
    let out = cmd
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-vn", "-ac", "2", "-ar", "48000", "-f", "f32le", "pipe:1"])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() && out.stdout.is_empty() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    Ok(out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
}

/// Interleaved stereo from rate `from` to rate `to` (straight lines between samples).
pub fn resample(src: &[f32], from: u32, to: u32) -> Vec<f32> {
    let n = src.len() / 2;
    if from == to || from == 0 || n < 2 {
        return src.to_vec();
    }
    let out_n = (n as u64 * to as u64 / from as u64) as usize;
    let step = from as f64 / to as f64;
    let mut out = Vec::with_capacity(out_n * 2);
    for i in 0..out_n {
        let pos = i as f64 * step;
        let (i0, k) = (pos as usize, pos.fract() as f32);
        let i1 = (i0 + 1).min(n - 1);
        for ch in 0..2 {
            let (a, b) = (src[i0 * 2 + ch], src[i1 * 2 + ch]);
            out.push(a + (b - a) * k);
        }
    }
    out
}

/// A layer's place in time and its level: where its own clock runs in the comp it lies in.
#[derive(Clone)]
pub struct Span {
    pub start: f64,
    pub end: f64,
    /// comp time of the layer's second 0 (moves after a Split)
    pub origin: f64,
    /// the layer's Audio Levels (left, right dB, comp time)
    pub levels: [km_core::anim::Prop; 2],
    /// the layer's Time Remap (comp time -> its own seconds), if on
    pub remap: Option<km_core::anim::Prop>,
}

impl Span {
    fn of(l: &Layer) -> Span {
        Span { start: l.start, end: l.end, origin: l.source_origin.unwrap_or(l.start), levels: l.audio_levels.clone(), remap: l.time_remap.clone() }
    }

    fn clock(&self, t: f64) -> f64 {
        self.remap.as_ref().map_or(t - self.origin, |p| p.value_at(t))
    }
}

/// One sound on the timeline: `samples` heard through `spans`, the pre-comps it lies in first
/// (outermost in front) and its own layer last.
#[derive(Clone)]
pub struct Clip {
    pub samples: Arc<Vec<f32>>,
    pub spans: Vec<Span>,
}

/// A layer's sound through its audio effects: `fx(layer, file, raw samples)`.
pub type FxFn<'a> = dyn FnMut(&Layer, &Path, &Arc<Vec<f32>>) -> Arc<Vec<f32>> + 'a;

/// Audio effects rendered at once (export).
pub fn fx_now(l: &Layer, _path: &Path, raw: &Arc<Vec<f32>>) -> Arc<Vec<f32>> {
    Arc::new(km_core::dsp::process(raw, &l.effects, l.source_origin.unwrap_or(l.start)))
}

/// Every audible layer of a comp and of the pre-comps in it, with decoded sound ready. Layers
/// still decoding are skipped.
pub fn clips(comp: &Comp, comps: &[Comp], media: &[Media], cache: &HashMap<PathBuf, Decoded>, fx: &mut FxFn) -> Vec<Clip> {
    let mut out = Vec::new();
    gather(comp, comps, media, cache, fx, &Outer::default(), &mut out);
    out
}

/// What the pre-comps around a comp do to the sounds in it.
#[derive(Default)]
struct Outer {
    spans: Vec<Span>,
    /// their audio effects, keyframes in the inner comp's time
    effects: Vec<Effect>,
    ids: u128,
}

fn gather(comp: &Comp, comps: &[Comp], media: &[Media], cache: &HashMap<PathBuf, Decoded>, fx: &mut FxFn, outer: &Outer, out: &mut Vec<Clip>) {
    for l in comp.layers.iter().filter(|l| l.audio_on && l.visible) {
        let mut spans = outer.spans.clone();
        spans.push(Span::of(l));
        match l.kind {
            LayerKind::Media { media: mid } => {
                let Some(m) = media.iter().find(|m| m.id == mid && m.info.is_some_and(|i| i.has_audio)) else { continue };
                let Some(d) = cache.get(&m.path) else { continue };
                let samples = if !outer.effects.is_empty() {
                    let mut l = l.clone();
                    l.effects.extend_from_slice(&outer.effects);
                    // one layer can sound through two pre-comps: each is its own render
                    l.id = uuid::Uuid::from_u128(l.id.as_u128() ^ outer.ids);
                    fx(&l, &m.path, &d.samples)
                } else if km_core::dsp::has_audio(&l.effects) {
                    fx(l, &m.path, &d.samples)
                } else {
                    Arc::clone(&d.samples)
                };
                out.push(Clip { samples, spans });
            }
            LayerKind::Comp { comp: id } if outer.spans.len() < NEST_MAX => {
                let Some(inner) = comps.iter().find(|c| c.id == id && c.id != comp.id) else { continue };
                // shortcut: a pre-comp's effects run on each sound inside, not on their mix (the same
                // for EQ, echo and reverb, not for level-dependent ones); mix the comp first if that matters
                let mut effects: Vec<Effect> = l.effects.iter().filter(|e| e.enabled && e.kind.is_audio()).cloned().chain(outer.effects.iter().cloned()).collect();
                let origin = l.source_origin.unwrap_or(l.start);
                for k in effects.iter_mut().flat_map(|e| &mut e.params).flat_map(|p| &mut p.keys) {
                    k.t -= origin;
                }
                gather(inner, comps, media, cache, fx, &Outer { spans, effects, ids: outer.ids ^ l.id.as_u128() }, out);
            }
            _ => {}
        }
    }
}

/// Mix clips into interleaved stereo for comp time `t0` onward (used by export and the live stream).
pub fn mix_into(out: &mut [f32], clips: &[Clip], t0: f64) {
    const BLOCK: usize = 32;
    out.fill(0.0);
    let frames = out.len() / 2;
    let rate = RATE as f64;
    for c in clips {
        // the remap and level curves are read once a block and blended between (a bezier solve per sample is too slow)
        let mut f = 0;
        while f < frames {
            let n = BLOCK.min(frames - f);
            // the block's first and last time, handed from each pre-comp's clock to the next one in
            let (mut a, mut b) = (t0 + f as f64 / rate, t0 + (f + n) as f64 / rate);
            let at = |a: f64, b: f64, k: usize| a + (b - a) * k as f64 / n as f64;
            let mut on = [true; BLOCK];
            let mut gain = [1.0f32; 2];
            for s in &c.spans {
                for (k, on) in on[..n].iter_mut().enumerate() {
                    let t = at(a, b, k);
                    *on &= t >= s.start && t < s.end;
                }
                for (g, p) in gain.iter_mut().zip(&s.levels) {
                    *g *= km_core::project::db_to_gain(p.value_at(a));
                }
                (a, b) = (s.clock(a), s.clock(b));
            }
            for k in 0..n {
                let s = at(a, b, k);
                if !on[k] || s < 0.0 {
                    continue;
                }
                let i = (s * rate) as usize * 2;
                if i + 1 >= c.samples.len() {
                    continue;
                }
                out[(f + k) * 2] += c.samples[i] * gain[0];
                out[(f + k) * 2 + 1] += c.samples[i + 1] * gain[1];
            }
            f += n;
        }
    }
    for s in out.iter_mut() {
        *s = s.clamp(-1.0, 1.0);
    }
}

/// Offline mixdown of the work area to a 16-bit WAV, for the encoder.
pub fn write_wav(path: &Path, clips: &[Clip], from: f64, to: f64) -> std::io::Result<()> {
    let frames = ((to - from) * RATE as f64).round().max(0.0) as usize;
    let mut buf = vec![0.0f32; frames * 2];
    mix_into(&mut buf, clips, from);
    write_samples(path, &buf)
}

/// Interleaved stereo 48 kHz as a 16-bit WAV file.
pub fn write_samples(path: &Path, buf: &[f32]) -> std::io::Result<()> {
    use std::io::Write;
    let data_len = (buf.len() * 2) as u32;
    let mut w = std::io::BufWriter::new(std::fs::File::create(path)?);
    w.write_all(b"RIFF")?;
    w.write_all(&(36 + data_len).to_le_bytes())?;
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?; // PCM
    w.write_all(&2u16.to_le_bytes())?;
    w.write_all(&RATE.to_le_bytes())?;
    w.write_all(&(RATE * 4).to_le_bytes())?;
    w.write_all(&4u16.to_le_bytes())?;
    w.write_all(&16u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_len.to_le_bytes())?;
    for s in buf {
        w.write_all(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())?;
    }
    w.flush()
}

struct Live {
    playing: bool,
    /// playhead in comp seconds, advanced by the audio callback
    time: f64,
    loop_range: (f64, f64),
    clips: Vec<Clip>,
    /// loudest left/right sample since the UI last read the meter
    peak: [f32; 2],
}

/// Layers' sound with their audio effects, rendered on a worker so dragging a value never stalls
/// the UI; until a render is ready the layer plays its newest earlier one (or the dry sound).
pub struct FxCache {
    ready: HashMap<u64, Arc<Vec<f32>>>,
    /// newest render per layer, to play while a newer one is being made
    last: HashMap<uuid::Uuid, Arc<Vec<f32>>>,
    pending: std::collections::HashSet<u64>,
    used: std::collections::HashSet<u64>,
    jobs: Sender<(u64, uuid::Uuid, Arc<Vec<f32>>, Vec<km_core::fx::Effect>, f64)>,
    done: Receiver<(u64, uuid::Uuid, Arc<Vec<f32>>)>,
}

impl FxCache {
    fn new() -> Self {
        let (jobs, rx) = channel::<(u64, uuid::Uuid, Arc<Vec<f32>>, Vec<km_core::fx::Effect>, f64)>();
        let (tx, done) = channel();
        let _ = std::thread::Builder::new().name("km-audio-fx".into()).spawn(move || {
            while let Ok(first) = rx.recv() {
                // only the newest job per layer matters (a value being dragged sends many)
                let mut latest = HashMap::new();
                for j in std::iter::once(first).chain(rx.try_iter()) {
                    latest.insert(j.1, j);
                }
                for (key, layer, raw, fx, origin) in latest.into_values() {
                    let out = Arc::new(km_core::dsp::process(&raw, &fx, origin));
                    if tx.send((key, layer, out)).is_err() {
                        return;
                    }
                }
            }
        });
        FxCache { ready: HashMap::new(), last: HashMap::new(), pending: Default::default(), used: Default::default(), jobs, done }
    }

    /// The layer's processed sound, or what to play until it's ready.
    pub fn get(&mut self, l: &Layer, path: &Path, raw: &Arc<Vec<f32>>) -> Arc<Vec<f32>> {
        use std::hash::{Hash, Hasher};
        let fx: Vec<km_core::fx::Effect> = l.effects.iter().filter(|e| e.enabled && e.kind.is_audio()).cloned().collect();
        let origin = l.source_origin.unwrap_or(l.start);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (path, origin.to_bits(), serde_json::to_string(&fx).unwrap_or_default()).hash(&mut h);
        let key = h.finish();
        self.used.insert(key);
        if let Some(s) = self.ready.get(&key) {
            return Arc::clone(s);
        }
        if self.pending.insert(key) {
            let _ = self.jobs.send((key, l.id, Arc::clone(raw), fx, origin));
        }
        self.last.get(&l.id).cloned().unwrap_or_else(|| Arc::clone(raw))
    }

    /// The layer's sound with its effects has arrived at least once (it plays that one).
    pub fn has(&self, layer: uuid::Uuid) -> bool {
        self.last.contains_key(&layer)
    }

    /// Take finished renders; forget the ones no layer asked for this time. True if any arrived.
    pub fn collect(&mut self) -> bool {
        let mut any = false;
        while let Ok((key, layer, out)) = self.done.try_recv() {
            self.pending.remove(&key);
            self.last.insert(layer, Arc::clone(&out));
            self.ready.insert(key, out);
            any = true;
        }
        let used = std::mem::take(&mut self.used);
        self.ready.retain(|k, _| used.contains(k));
        self.pending.retain(|k| used.contains(k));
        any
    }
}

/// Live playback. Owns the device stream and the decode cache.
pub struct Audio {
    live: Arc<Mutex<Live>>,
    _stream: Option<cpal::Stream>,
    pub device: String,
    pub cache: HashMap<PathBuf, Decoded>,
    pending: std::collections::HashSet<PathBuf>,
    jobs: Sender<PathBuf>,
    done: Receiver<(PathBuf, Result<Decoded, String>)>,
    pub errors: HashMap<PathBuf, String>,
    pub fx: FxCache,
    /// the microphone's sound to hear while recording (Voice Over), interleaved stereo 48 kHz
    pub monitor: Arc<Mutex<VecDeque<f32>>>,
}

impl Audio {
    pub fn new() -> Self {
        let live = Arc::new(Mutex::new(Live { playing: false, time: 0.0, loop_range: (0.0, f64::MAX), clips: Vec::new(), peak: [0.0; 2] }));
        let monitor = Arc::new(Mutex::new(VecDeque::new()));
        let (stream, device) = match open_stream(Arc::clone(&live), Arc::clone(&monitor)) {
            Ok((s, name)) => (Some(s), name),
            Err(e) => (None, format!("no audio output ({e})")),
        };
        // decoding runs on its own thread so a long song never stalls the UI
        let (jobs, rx) = channel::<PathBuf>();
        let (tx, done) = channel();
        let _ = std::thread::Builder::new().name("km-audio-decode".into()).spawn(move || {
            while let Ok(p) = rx.recv() {
                let r = decode(&p);
                if tx.send((p, r)).is_err() {
                    return;
                }
            }
        });
        Audio { live, _stream: stream, device, cache: HashMap::new(), pending: Default::default(), jobs, done, errors: HashMap::new(), fx: FxCache::new(), monitor }
    }

    /// Ask for a file's sound; it decodes in the background (as soon as the file is there).
    pub fn want(&mut self, path: &Path) {
        if !self.cache.contains_key(path) && !self.pending.contains(path) && !self.errors.contains_key(path) && path.exists() {
            self.pending.insert(path.to_path_buf());
            let _ = self.jobs.send(path.to_path_buf());
        }
    }

    pub fn collect(&mut self) -> bool {
        let mut any = false;
        while let Ok((p, r)) = self.done.try_recv() {
            self.pending.remove(&p);
            match r {
                Ok(d) => {
                    self.cache.insert(p, d);
                }
                Err(e) => {
                    self.errors.insert(p, e);
                }
            }
            any = true;
        }
        any
    }

    /// Block until these files are decoded (export needs every sound).
    pub fn ensure(&mut self, paths: &[PathBuf]) {
        for p in paths {
            if !self.cache.contains_key(p)
                && let Ok(d) = decode(p)
            {
                self.cache.insert(p.clone(), d);
                self.pending.remove(p);
            }
        }
    }

    /// Called every UI frame: hand the current clips to the mixer and read back the clock.
    pub fn sync(&mut self, playing: bool, time: f64, loop_range: (f64, f64), clips: Vec<Clip>) -> Option<f64> {
        let mut live = self.live.lock().ok()?;
        live.clips = clips;
        live.loop_range = loop_range;
        if playing && !live.playing {
            live.time = time;
        }
        if !playing {
            live.time = time;
        }
        live.playing = playing && self._stream.is_some();
        live.playing.then_some(live.time)
    }

    /// Peak left/right output level since the last call (0..1), for the Audio panel's meter.
    pub fn take_peak(&self) -> [f32; 2] {
        self.live.lock().map(|mut l| std::mem::take(&mut l.peak)).unwrap_or_default()
    }
}

fn open_stream(live: Arc<Mutex<Live>>, monitor: Arc<Mutex<VecDeque<f32>>>) -> Result<(cpal::Stream, String), String> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("no output device")?;
    let name = device.description().map(|d| d.name().to_owned()).unwrap_or_else(|_| "speakers".into());
    let cfg = device.default_output_config().map_err(|e| e.to_string())?.config();
    let channels = cfg.channels as usize;
    let dev_rate = cfg.sample_rate as f64;
    let mut scratch: Vec<f32> = Vec::new();
    let stream = device
        .build_output_stream::<f32, _, _>(
            cfg,
            move |out: &mut [f32], _| {
                let frames = out.len() / channels.max(1);
                let Ok(mut l) = live.try_lock() else {
                    out.fill(0.0);
                    return;
                };
                // mix at 48 kHz for the span this callback covers, then step through it at the device rate
                let span = frames as f64 / dev_rate;
                let src_frames = (span * RATE as f64).ceil() as usize + 2;
                scratch.resize(src_frames * 2, 0.0);
                let t0 = l.time;
                if l.playing {
                    mix_into(&mut scratch, &l.clips, t0);
                } else {
                    scratch.fill(0.0);
                }
                // the microphone, when someone listens to themselves recording
                if let Ok(mut m) = monitor.try_lock() {
                    let take = (src_frames - 2) * 2;
                    // keep the delay short: drop what piled up beyond ~60 ms
                    let extra = m.len().saturating_sub(take + (RATE as usize / 16) * 2);
                    m.drain(..extra - extra % 2);
                    let n = take.min(m.len());
                    for (s, v) in scratch.iter_mut().zip(m.drain(..n)) {
                        *s = (*s + v).clamp(-1.0, 1.0);
                    }
                }
                for f in 0..frames {
                    let i = ((f as f64 / dev_rate) * RATE as f64) as usize * 2;
                    let (a, b) = (scratch.get(i).copied().unwrap_or(0.0), scratch.get(i + 1).copied().unwrap_or(0.0));
                    l.peak = [l.peak[0].max(a.abs()), l.peak[1].max(b.abs())];
                    for ch in 0..channels {
                        out[f * channels + ch] = if ch % 2 == 0 { a } else { b };
                    }
                }
                if !l.playing {
                    return;
                }
                l.time += span;
                let (ws, we) = l.loop_range;
                if l.time >= we {
                    l.time = ws;
                }
            },
            |e| eprintln!("audio stream error: {e}"),
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resamples_44k_to_48k() {
        // 1 s of a ramp at 44.1 kHz, left rising, right falling
        let src: Vec<f32> = (0..44_100).flat_map(|f| [f as f32 / 44_100.0, 1.0 - f as f32 / 44_100.0]).collect();
        let out = resample(&src, 44_100, RATE);
        assert_eq!(out.len(), RATE as usize * 2);
        let mid = (RATE as usize / 2) * 2;
        assert!((out[mid] - 0.5).abs() < 1e-3 && (out[mid + 1] - 0.5).abs() < 1e-3, "{} {}", out[mid], out[mid + 1]);
        assert_eq!(resample(&src, RATE, RATE).len(), src.len());
    }

    #[test]
    fn mixes_clips_in_time() {
        let tone = Arc::new(vec![0.5f32; RATE as usize * 2]); // 1 s of stereo 0.5
        let clips = vec![
            Clip { samples: Arc::clone(&tone), spans: vec![Span { start: 0.0, end: 1.0, origin: 0.0, levels: Default::default(), remap: None }] },
            Clip { samples: tone, spans: vec![Span { start: 0.5, end: 1.0, origin: 0.5, levels: Default::default(), remap: None }] },
        ];
        let mut out = vec![0.0f32; 2];
        mix_into(&mut out, &clips, 0.25);
        assert_eq!(out, [0.5, 0.5]);
        mix_into(&mut out, &clips, 0.75);
        assert_eq!(out, [1.0, 1.0]); // both, clamped at 1
        mix_into(&mut out, &clips, 1.5);
        assert_eq!(out, [0.0, 0.0]);
    }

    #[test]
    fn remap_plays_at_half_speed() {
        use km_core::anim::{Key, Prop};
        // a ramp: the sample value is its own time in seconds
        let ramp: Vec<f32> = (0..RATE as usize).flat_map(|f| [f as f32 / RATE as f32; 2]).collect();
        let remap = Prop { v: 0.0, keys: vec![Key::new(0.0, 0.0), Key::new(2.0, 1.0)], expr: None };
        let clips = vec![Clip { samples: Arc::new(ramp), spans: vec![Span { start: 0.0, end: 2.0, origin: 0.0, levels: Default::default(), remap: Some(remap) }] }];
        let mut out = vec![0.0f32; 2];
        mix_into(&mut out, &clips, 1.0);
        assert!((out[0] - 0.5).abs() < 1e-3, "{out:?}");
    }

    #[test]
    fn audio_levels_per_channel() {
        use km_core::anim::{Key, Prop};
        let tone = Arc::new(vec![0.5f32; RATE as usize * 4]); // 2 s
        // left -6 dB fixed, right fades from 0 dB to silence over 2 s
        let levels = [Prop { v: -6.0, keys: vec![], expr: None }, Prop { v: 0.0, keys: vec![Key::new(0.0, 0.0), Key::new(2.0, -96.0)], expr: None }];
        let clips = vec![Clip { samples: tone, spans: vec![Span { start: 0.0, end: 2.0, origin: 0.0, levels, remap: None }] }];
        let mut out = vec![0.0f32; 2];
        mix_into(&mut out, &clips, 0.0);
        assert!((out[0] - 0.25).abs() < 0.01 && (out[1] - 0.5).abs() < 1e-3, "{out:?}");
        mix_into(&mut out, &clips, 1.999);
        assert!(out[1] < 0.01, "{out:?}");
    }

    #[test]
    fn a_precomp_is_heard_through_its_own_layer() {
        use km_core::anim::Prop;
        use km_core::project::{MediaInfo, Project};
        let mut p = Project::new("p", Comp::new("Main", 100, 100, 30.0, 10.0));
        let mid = p.import("tone.wav".into());
        assert!(!p.media[0].info.is_some_and(|i| i.has_audio));
        p.media[0].info = Some(MediaInfo { width: 0, height: 0, fps: 0.0, duration: 4.0, has_audio: true });
        let tone = Decoded { samples: Arc::new(vec![0.5f32; RATE as usize * 8]), peaks: Arc::default() };
        let cache = HashMap::from([(PathBuf::from("tone.wav"), tone)]);
        let id = p.comp_mut().add_layer(LayerKind::Media { media: mid }, "tone");
        let l = &mut p.comp_mut().layers[0];
        (l.start, l.end, l.source_origin) = (1.0, 4.0, Some(1.0));
        let outer = p.precompose(&[id]).unwrap();
        // the pre-comp plays from 2 s to 5 s, 6 dB down
        let l = p.comp_mut().layers.iter_mut().find(|l| l.id == outer).unwrap();
        (l.start, l.end, l.source_origin) = (2.0, 5.0, Some(2.0));
        l.audio_levels = [Prop::new(-6.0), Prop::new(0.0)];
        assert!(p.has_sound(&p.comp().layers[0]));
        let mut seen = Vec::new();
        let heard = |p: &Project, t: f64, fx: &mut FxFn| {
            let mut o = [0.0f32; 2];
            mix_into(&mut o, &clips(p.comp(), &p.comps, &p.media, &cache, fx), t);
            o
        };
        assert_eq!(heard(&p, 2.5, &mut fx_now), [0.0, 0.0]); // the layer inside starts a second in
        let o = heard(&p, 3.5, &mut fx_now);
        assert!((o[0] - 0.25).abs() < 0.01 && (o[1] - 0.5).abs() < 1e-3, "{o:?}");
        assert_eq!(heard(&p, 5.5, &mut fx_now), [0.0, 0.0]); // cut with the pre-comp's bar

        // an effect on the pre-comp's layer reaches the sound inside, its keyframes in time with it
        let mut e = Effect::new(km_core::fx::EffectKind::Reverb);
        e.params[0].toggle_key(3.5);
        p.comp_mut().layers[0].effects.push(e);
        heard(&p, 3.5, &mut |l, _, raw| {
            seen.push(l.effects[0].params[0].keys[0].t);
            Arc::clone(raw)
        });
        assert_eq!(seen, [1.5]);
        // and its speaker switch silences all of it
        p.comp_mut().layers[0].audio_on = false;
        assert_eq!(heard(&p, 3.5, &mut fx_now), [0.0, 0.0]);
    }
}
