//! Sound (Vault: 52 - Media Loading): FFmpeg decodes every sound to 48 kHz stereo float once,
//! a cpal (WASAPI on Windows) stream mixes the layers live, and the playhead follows the audio
//! clock while playing so picture and sound stay in sync. Export mixes the same clips offline.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use km_core::project::{Comp, LayerKind, Media};
use std::collections::HashMap;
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

/// Decode any file's sound track to 48 kHz stereo float with FFmpeg.
pub fn decode(path: &Path) -> Result<Decoded, String> {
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
    let samples: Vec<f32> = out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let peaks = samples.chunks(PEAK_FRAMES * 2).map(|c| c.iter().fold(0.0f32, |m, v| m.max(v.abs()))).collect();
    Ok(Decoded { samples: Arc::new(samples), peaks: Arc::new(peaks) })
}

/// One sound on the timeline: `samples` start playing at comp time `start`, cut at `end`.
#[derive(Clone)]
pub struct Clip {
    pub samples: Arc<Vec<f32>>,
    pub start: f64,
    pub end: f64,
    /// comp time of the source's second 0 (moves after a Split)
    pub origin: f64,
    /// the layer's Audio Levels (left, right dB, comp time)
    pub levels: [km_core::anim::Prop; 2],
    /// the layer's Time Remap (comp time -> source seconds), if on
    pub remap: Option<km_core::anim::Prop>,
}

/// Every audible layer of a comp, with decoded sound ready. Layers still decoding are skipped.
pub fn clips(comp: &Comp, media: &[Media], cache: &HashMap<PathBuf, Decoded>) -> Vec<Clip> {
    comp.layers
        .iter()
        .filter(|l| l.audio_on && l.visible)
        .filter_map(|l| match l.kind {
            LayerKind::Media { media: mid } => {
                let m = media.iter().find(|m| m.id == mid)?;
                let has_sound = m.info.is_some_and(|i| i.has_audio);
                if !has_sound {
                    return None;
                }
                let d = cache.get(&m.path)?;
                Some(Clip { samples: Arc::clone(&d.samples), start: l.start, end: l.end, origin: l.source_origin.unwrap_or(l.start), levels: l.audio_levels.clone(), remap: l.time_remap.clone() })
            }
            _ => None,
        })
        .collect()
}

/// Mix clips into interleaved stereo for comp time `t0` onward (used by export and the live stream).
pub fn mix_into(out: &mut [f32], clips: &[Clip], t0: f64) {
    out.fill(0.0);
    let frames = out.len() / 2;
    let rate = RATE as f64;
    for c in clips {
        let src = |t: f64| match &c.remap {
            Some(p) => p.value_at(t),
            None => t - c.origin,
        };
        let flat = c.levels.iter().all(|p| p.keys.is_empty());
        let gains = |t: f64| [0, 1].map(|ch| km_core::project::db_to_gain(c.levels[ch].value_at(t)));
        let mut gain = gains(t0);
        // the remap and level curves are read every 32 samples and blended between (a bezier solve per sample is too slow)
        let mut f = 0;
        while f < frames {
            let n = 32.min(frames - f);
            let ta = t0 + f as f64 / rate;
            let (sa, sb) = (src(ta), src(t0 + (f + n) as f64 / rate));
            if !flat {
                gain = gains(ta);
            }
            for k in 0..n {
                let t = ta + k as f64 / rate;
                let s = sa + (sb - sa) * k as f64 / n as f64;
                if t < c.start || t >= c.end || s < 0.0 {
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
    use std::io::Write;
    let frames = ((to - from) * RATE as f64).round().max(0.0) as usize;
    let mut buf = vec![0.0f32; frames * 2];
    mix_into(&mut buf, clips, from);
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
        w.write_all(&((s * 32767.0) as i16).to_le_bytes())?;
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
}

impl Audio {
    pub fn new() -> Self {
        let live = Arc::new(Mutex::new(Live { playing: false, time: 0.0, loop_range: (0.0, f64::MAX), clips: Vec::new(), peak: [0.0; 2] }));
        let (stream, device) = match open_stream(Arc::clone(&live)) {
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
        Audio { live, _stream: stream, device, cache: HashMap::new(), pending: Default::default(), jobs, done, errors: HashMap::new() }
    }

    /// Ask for a file's sound; it decodes in the background.
    pub fn want(&mut self, path: &Path) {
        if !self.cache.contains_key(path) && !self.pending.contains(path) && !self.errors.contains_key(path) {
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

fn open_stream(live: Arc<Mutex<Live>>) -> Result<(cpal::Stream, String), String> {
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
                if !l.playing {
                    out.fill(0.0);
                    return;
                }
                // mix at 48 kHz for the span this callback covers, then step through it at the device rate
                let span = frames as f64 / dev_rate;
                let src_frames = (span * RATE as f64).ceil() as usize + 2;
                scratch.resize(src_frames * 2, 0.0);
                let t0 = l.time;
                mix_into(&mut scratch, &l.clips, t0);
                for f in 0..frames {
                    let i = ((f as f64 / dev_rate) * RATE as f64) as usize * 2;
                    let (a, b) = (scratch.get(i).copied().unwrap_or(0.0), scratch.get(i + 1).copied().unwrap_or(0.0));
                    l.peak = [l.peak[0].max(a.abs()), l.peak[1].max(b.abs())];
                    for ch in 0..channels {
                        out[f * channels + ch] = if ch % 2 == 0 { a } else { b };
                    }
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
    fn mixes_clips_in_time() {
        let tone = Arc::new(vec![0.5f32; RATE as usize * 2]); // 1 s of stereo 0.5
        let clips = vec![
            Clip { samples: Arc::clone(&tone), start: 0.0, end: 1.0, origin: 0.0, levels: Default::default(), remap: None },
            Clip { samples: tone, start: 0.5, end: 1.0, origin: 0.5, levels: Default::default(), remap: None },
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
        let remap = Prop { v: 0.0, keys: vec![Key::new(0.0, 0.0), Key::new(2.0, 1.0)] };
        let clips = vec![Clip { samples: Arc::new(ramp), start: 0.0, end: 2.0, origin: 0.0, levels: Default::default(), remap: Some(remap) }];
        let mut out = vec![0.0f32; 2];
        mix_into(&mut out, &clips, 1.0);
        assert!((out[0] - 0.5).abs() < 1e-3, "{out:?}");
    }

    #[test]
    fn audio_levels_per_channel() {
        use km_core::anim::{Key, Prop};
        let tone = Arc::new(vec![0.5f32; RATE as usize * 4]); // 2 s
        // left -6 dB fixed, right fades from 0 dB to silence over 2 s
        let levels = [Prop { v: -6.0, keys: vec![] }, Prop { v: 0.0, keys: vec![Key::new(0.0, 0.0), Key::new(2.0, -96.0)] }];
        let clips = vec![Clip { samples: tone, start: 0.0, end: 2.0, origin: 0.0, levels, remap: None }];
        let mut out = vec![0.0f32; 2];
        mix_into(&mut out, &clips, 0.0);
        assert!((out[0] - 0.25).abs() < 0.01 && (out[1] - 0.5).abs() < 1e-3, "{out:?}");
        mix_into(&mut out, &clips, 1.999);
        assert!(out[1] < 0.01, "{out:?}");
    }
}
