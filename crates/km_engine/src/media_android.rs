//! Video on Android (Vault: 75 - Mobile): the phone's own decoder through the NDK
//! (AMediaExtractor + AMediaCodec), since there is no FFmpeg there. The decoder writes into its
//! own memory buffers, read here: through a surface and an AImageReader some phones (a Redmi
//! Note 13) give pictures whose pixels the CPU can't get at.
//! Same shape as the desktop sidecar: probe, and a thread that sends RGBA frames on the
//! fps grid from `start`, scaled to `size`.
use km_core::project::MediaInfo;
use ndk::media::media_codec::{DequeuedInputBufferResult, DequeuedOutputBufferInfoResult, MediaCodec, MediaCodecDirection};
use ndk::media::media_format::MediaFormat;
use ndk_sys as ffi;
use std::path::Path;
use std::ptr::NonNull;
use std::sync::mpsc::SyncSender;
use crate::yuv::{COLOR_FLEXIBLE, COLOR_I420, COLOR_I420_PACKED, COLOR_NV12, COLOR_NV12_PACKED, Planes};
use std::time::Duration;

/// The extractor and the open file it reads (a path given straight to AMediaExtractor fails with
/// -10002 for app files on some phones; an open file handle always works).
struct Extractor(NonNull<ffi::AMediaExtractor>, std::fs::File);

// the extractor is only ever used by the one thread that owns it
unsafe impl Send for Extractor {}

impl Drop for Extractor {
    fn drop(&mut self) {
        unsafe { ffi::AMediaExtractor_delete(self.0.as_ptr()) };
    }
}

impl Extractor {
    fn open(path: &Path) -> Result<Self, String> {
        use std::os::fd::AsRawFd;
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let len = file.metadata().map_err(|e| e.to_string())?.len() as i64;
        let ex = NonNull::new(unsafe { ffi::AMediaExtractor_new() }).ok_or("no extractor")?;
        let fd = file.as_raw_fd();
        let ex = Extractor(ex, file);
        let st = unsafe { ffi::AMediaExtractor_setDataSourceFd(ex.0.as_ptr(), fd, 0, len) };
        if st.0 != 0 {
            return Err(format!("can't read this file ({})", st.0));
        }
        Ok(ex)
    }

    fn tracks(&self) -> Vec<MediaFormat> {
        let n = unsafe { ffi::AMediaExtractor_getTrackCount(self.0.as_ptr()) };
        (0..n).filter_map(|i| NonNull::new(unsafe { ffi::AMediaExtractor_getTrackFormat(self.0.as_ptr(), i) }).map(|p| unsafe { MediaFormat::from_ptr(p) })).collect()
    }

    /// index and format of the first video track
    fn video(&self) -> Option<(usize, MediaFormat)> {
        self.first("video/")
    }

    /// index and format of the first track whose type starts with `kind` ("video/", "audio/")
    fn first(&self, kind: &str) -> Option<(usize, MediaFormat)> {
        self.tracks().into_iter().enumerate().find_map(|(i, mut f)| f.str("mime").is_some_and(|m| m.starts_with(kind)).then_some((i, f)))
    }

    /// Hand the decoder the next compressed sample, or the end once there are none.
    fn feed(&self, codec: &MediaCodec, done: &mut bool, wait: Duration) {
        if *done {
            return;
        }
        let Ok(DequeuedInputBufferResult::Buffer(mut buf)) = codec.dequeue_input_buffer(wait) else { return };
        let dst = buf.buffer_mut();
        let len = unsafe { ffi::AMediaExtractor_readSampleData(self.0.as_ptr(), dst.as_mut_ptr() as *mut u8, dst.len()) };
        if len < 0 {
            *done = true;
            let _ = codec.queue_input_buffer(buf, 0, 0, 0, ffi::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM as u32);
        } else {
            let pts = unsafe { ffi::AMediaExtractor_getSampleTime(self.0.as_ptr()) }.max(0) as u64;
            let _ = codec.queue_input_buffer(buf, 0, len as usize, pts, 0);
            unsafe { ffi::AMediaExtractor_advance(self.0.as_ptr()) };
        }
    }
}

fn rotation(f: &MediaFormat) -> i32 {
    f.i32("rotation-degrees").unwrap_or(0).rem_euclid(360)
}

pub fn probe(path: &Path) -> Result<MediaInfo, String> {
    let ex = Extractor::open(path)?;
    let has_audio = ex.tracks().into_iter().any(|mut f| f.str("mime").is_some_and(|m| m.starts_with("audio/")));
    let Some((_, f)) = ex.video() else {
        // a sound file (music, voice): only its length
        let (_, a) = ex.first("audio/").ok_or("no picture or sound in this file")?;
        let duration = a.i64("durationUs").unwrap_or(0) as f64 / 1e6;
        return Ok(MediaInfo { width: 0, height: 0, fps: 0.0, duration, has_audio: true });
    };
    let (w, h) = (f.i32("width").ok_or("no width")?, f.i32("height").ok_or("no height")?);
    // phones film portrait as landscape + a rotation flag: report the size as it is seen
    let (w, h) = if rotation(&f) % 180 == 90 { (h, w) } else { (w, h) };
    let fps = f.i32("frame-rate").map(|v| v as f64).or_else(|| f.f32("frame-rate").map(|v| v as f64)).filter(|v| *v > 0.0).unwrap_or(30.0);
    let duration = f.i64("durationUs").unwrap_or(0) as f64 / 1e6;
    Ok(MediaInfo { width: w as u32, height: h as u32, fps, duration, has_audio })
}

/// Decode from `start` and send one RGBA frame of `size` per grid step (start + n / fps) until
/// the receiver goes away or the file ends.
pub fn decode(path: &Path, start: f64, size: [u32; 2], fps: f64, tx: SyncSender<Vec<u8>>) -> Result<(), String> {
    let ex = Extractor::open(path)?;
    let (track, mut format) = ex.video().ok_or("no video stream")?;
    let mime = format.str("mime").ok_or("no mime")?.to_owned();
    let rot = rotation(&format);
    let (w, h) = (format.i32("width").ok_or("no width")?, format.i32("height").ok_or("no height")?);
    unsafe {
        ffi::AMediaExtractor_selectTrack(ex.0.as_ptr(), track);
        ffi::AMediaExtractor_seekTo(ex.0.as_ptr(), (start * 1e6) as i64, ffi::SeekMode::AMEDIAEXTRACTOR_SEEK_PREVIOUS_SYNC);
    }
    let codec = MediaCodec::from_decoder_type(&mime).ok_or_else(|| format!("no decoder for {mime}"))?;
    codec.configure(&format, None, MediaCodecDirection::Decoder).map_err(|e| format!("{e:?}"))?;
    codec.start().map_err(|e| format!("{e:?}"))?;
    let mut layout = Layout::of(&codec.output_format(), w, h);
    let half = 0.5 / fps;
    let mut n = 0u64;
    let mut input_done = false;
    let wait = Duration::from_millis(5);
    loop {
        ex.feed(&codec, &mut input_done, wait);
        match codec.dequeue_output_buffer(wait) {
            Ok(DequeuedOutputBufferInfoResult::Buffer(out)) => {
                let info = *out.info();
                let eos = info.flags() & ffi::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM as u32 != 0;
                let pts = info.presentation_time_us() as f64 / 1e6;
                // frames from the key frame up to just before `start` are only decoded, not shown
                let wanted = info.size() > 0 && pts + half >= start + n as f64 / fps;
                let rgba = if wanted {
                    let off = info.offset().max(0) as usize;
                    let bytes = out.buffer().get(off..off + info.size() as usize).unwrap_or_default();
                    Some(layout.to_rgba(bytes, rot, size))
                } else {
                    None
                };
                let _ = codec.release_output_buffer(out, false);
                if let Some(rgba) = rgba {
                    let rgba = rgba?;
                    // one frame per grid step up to this picture (a variable-rate clip repeats it)
                    while start + n as f64 / fps <= pts + half {
                        if tx.send(rgba.clone()).is_err() {
                            return Ok(());
                        }
                        n += 1;
                    }
                }
                if eos {
                    return Ok(());
                }
            }
            Ok(DequeuedOutputBufferInfoResult::OutputFormatChanged) => layout = Layout::of(&codec.output_format(), w, h),
            Ok(_) => {}
            Err(e) => return Err(format!("{e:?}")),
        }
    }
}

/// A file's whole sound track as interleaved stereo f32 at `rate` Hz (the phone's decoder;
/// mono is copied to both sides, more than two channels keep the front left and right).
pub fn decode_audio(path: &Path, rate: u32) -> Result<Vec<f32>, String> {
    let ex = Extractor::open(path)?;
    let (track, mut format) = ex.first("audio/").ok_or("no sound in this file")?;
    let mime = format.str("mime").ok_or("no mime")?.to_owned();
    unsafe { ffi::AMediaExtractor_selectTrack(ex.0.as_ptr(), track) };
    let codec = MediaCodec::from_decoder_type(&mime).ok_or_else(|| format!("no decoder for {mime}"))?;
    codec.configure(&format, None, MediaCodecDirection::Decoder).map_err(|e| format!("{e:?}"))?;
    codec.start().map_err(|e| format!("{e:?}"))?;
    let mut pcm = Pcm::of(&format);
    let mut stereo: Vec<f32> = Vec::new();
    let mut input_done = false;
    let wait = Duration::from_millis(5);
    loop {
        ex.feed(&codec, &mut input_done, wait);
        match codec.dequeue_output_buffer(wait) {
            Ok(DequeuedOutputBufferInfoResult::Buffer(out)) => {
                let info = *out.info();
                let off = info.offset().max(0) as usize;
                let bytes = out.buffer().get(off..off + info.size().max(0) as usize).unwrap_or_default();
                let r = pcm.push(bytes, &mut stereo);
                let _ = codec.release_output_buffer(out, false);
                r?;
                if info.flags() & ffi::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM as u32 != 0 {
                    break;
                }
            }
            Ok(DequeuedOutputBufferInfoResult::OutputFormatChanged) => pcm = Pcm::of(&codec.output_format()),
            Ok(_) => {}
            Err(e) => return Err(format!("{e:?}")),
        }
    }
    Ok(crate::audio::resample(&stereo, pcm.rate, rate))
}

/// What the sound decoder puts out: its rate, channels and sample type.
struct Pcm {
    rate: u32,
    channels: usize,
    /// 2 = 16-bit (the default), 4 = float (AudioFormat encodings)
    encoding: i32,
}

impl Pcm {
    fn of(f: &MediaFormat) -> Pcm {
        Pcm {
            rate: f.i32("sample-rate").filter(|v| *v > 0).unwrap_or(48_000) as u32,
            channels: f.i32("channel-count").filter(|v| *v > 0).unwrap_or(2) as usize,
            encoding: f.i32("pcm-encoding").unwrap_or(2),
        }
    }

    /// Append `bytes` to `out` as stereo frames.
    fn push(&self, bytes: &[u8], out: &mut Vec<f32>) -> Result<(), String> {
        let samples: Vec<f32> = match self.encoding {
            2 => bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect(),
            4 => bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect(),
            e => return Err(format!("the sound decoder gives samples this app can't read yet (encoding {e})")),
        };
        for f in samples.chunks_exact(self.channels) {
            out.extend_from_slice(&[f[0], f[if self.channels > 1 { 1 } else { 0 }]]);
        }
        Ok(())
    }
}

/// How a decoded picture sits in the decoder's buffer (from its output format).
#[derive(Debug)]
struct Layout {
    color: i32,
    stride: usize,
    slice: usize,
    /// left, top, width, height of the visible part
    crop: [usize; 4],
}

impl Layout {
    fn of(f: &MediaFormat, w: i32, h: i32) -> Layout {
        let (w, h) = (f.i32("width").filter(|v| *v > 0).unwrap_or(w), f.i32("height").filter(|v| *v > 0).unwrap_or(h));
        let get = |k: &str, or: i32| f.i32(k).filter(|v| *v >= 0).unwrap_or(or);
        let (l, t) = (get("crop-left", 0), get("crop-top", 0));
        let (r, b) = (get("crop-right", w - 1).max(l), get("crop-bottom", h - 1).max(t));
        Layout {
            color: f.i32("color-format").unwrap_or(COLOR_I420),
            stride: f.i32("stride").filter(|v| *v >= w).unwrap_or(w) as usize,
            slice: f.i32("slice-height").filter(|v| *v >= h).unwrap_or(h) as usize,
            crop: [l as usize, t as usize, (r - l + 1) as usize, (b - t + 1) as usize],
        }
    }

    /// The buffer's YUV 4:2:0 as RGBA at `size`, turned upright.
    fn to_rgba(&self, buf: &[u8], rot: i32, size: [u32; 2]) -> Result<Vec<u8>, String> {
        let (s, uv) = (self.stride, self.stride * self.slice);
        let at = |i: usize| buf.get(i..).unwrap_or_default();
        let planes = match self.color {
            // Y, then U, then V (each a quarter)
            COLOR_I420 | COLOR_I420_PACKED | COLOR_FLEXIBLE => Planes { y: buf, ys: s, u: at(uv), us: s / 2, up: 1, v: at(uv + (s / 2) * (self.slice / 2)), vs: s / 2, vp: 1 },
            // Y, then U and V side by side
            COLOR_NV12 | COLOR_NV12_PACKED => Planes { y: buf, ys: s, u: at(uv), us: s, up: 2, v: at(uv + 1), vs: s, vp: 2 },
            c => return Err(format!("the decoder's colour format {c:#x} isn't known yet ({self:?})")),
        };
        Ok(planes.to_rgba(self.crop, rot, size))
    }
}
