//! MP4 on Android (Vault: 75 - Mobile): the phone's H.264 and AAC encoders (AMediaCodec) into its
//! MP4 muxer (AMediaMuxer), since there is no FFmpeg there. Pictures come in one RGBA frame at a
//! time; the sound comes whole (48 kHz stereo) and is fed alongside the pictures.
use ndk::media::media_codec::{DequeuedInputBufferResult, DequeuedOutputBufferInfoResult, MediaCodec, MediaCodecDirection};
use ndk::media::media_format::MediaFormat;
use ndk_sys as ffi;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::ptr::NonNull;
use crate::yuv::{COLOR_I420, COLOR_NV12, to_yuv};
use std::time::{Duration, Instant};

const RATE: usize = crate::audio::RATE as usize;
const VIDEO: usize = 0;
const AUDIO: usize = 1;
/// How late Android's AAC encoder gives the sound back: two packets of 1024 samples. The muxer
/// writes no edit list for it on every Android, so those two are left out and the rest moved up.
/// shortcut: measured on Android's own encoder, read "encoder-delay" if a phone brings another
const AAC_LATE_US: i64 = 2048 * 1_000_000 / RATE as i64;

/// The muxer and the file it writes (closed after the muxer is gone).
struct Muxer(NonNull<ffi::AMediaMuxer>, File);

impl Drop for Muxer {
    fn drop(&mut self) {
        unsafe { ffi::AMediaMuxer_delete(self.0.as_ptr()) };
    }
}

/// Where encoded samples go: held back until every track's format is known (the muxer needs
/// all of them before it starts), then written in the order they came.
struct Mux {
    muxer: Muxer,
    tracks: [Option<usize>; 2],
    wanted: [bool; 2],
    started: bool,
    waiting: Vec<(usize, Vec<u8>, ffi::AMediaCodecBufferInfo)>,
    ended: [bool; 2],
}

impl Mux {
    fn write(&mut self, which: usize, data: &[u8], info: ffi::AMediaCodecBufferInfo) -> Result<(), String> {
        if !self.started {
            self.waiting.push((which, data.to_vec(), info));
            return Ok(());
        }
        let track = self.tracks[which].ok_or("a track without a format")?;
        let st = unsafe { ffi::AMediaMuxer_writeSampleData(self.muxer.0.as_ptr(), track, data.as_ptr(), &info) };
        if st != ffi::media_status_t::AMEDIA_OK {
            return Err(format!("writing the MP4 failed ({})", st.0));
        }
        Ok(())
    }

    fn start_if_ready(&mut self) -> Result<(), String> {
        if self.started || (0..2).any(|k| self.wanted[k] && self.tracks[k].is_none()) {
            return Ok(());
        }
        let st = unsafe { ffi::AMediaMuxer_start(self.muxer.0.as_ptr()) };
        if st != ffi::media_status_t::AMEDIA_OK {
            return Err(format!("the MP4 muxer didn't start ({})", st.0));
        }
        self.started = true;
        for (which, data, info) in std::mem::take(&mut self.waiting) {
            self.write(which, &data, info)?;
        }
        Ok(())
    }

    /// Take everything an encoder has ready (waiting up to `wait` for the first).
    fn drain(&mut self, codec: &MediaCodec, which: usize, wait: Duration) -> Result<(), String> {
        let mut wait = wait;
        loop {
            match codec.dequeue_output_buffer(wait) {
                Ok(DequeuedOutputBufferInfoResult::Buffer(out)) => {
                    let i = *out.info();
                    let flags = i.flags();
                    let config = flags & ffi::AMEDIACODEC_BUFFER_FLAG_CODEC_CONFIG as u32 != 0;
                    let at = i.presentation_time_us() - if which == AUDIO { AAC_LATE_US } else { 0 };
                    let r = if !config && i.size() > 0 && at > -1000 {
                        let off = i.offset().max(0) as usize;
                        let data = out.buffer().get(off..off + i.size() as usize).unwrap_or_default();
                        let info = ffi::AMediaCodecBufferInfo { offset: 0, size: data.len() as i32, presentationTimeUs: at.max(0), flags };
                        self.write(which, data, info)
                    } else {
                        Ok(())
                    };
                    let _ = codec.release_output_buffer(out, false);
                    r?;
                    if flags & ffi::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM as u32 != 0 {
                        self.ended[which] = true;
                        return Ok(());
                    }
                }
                Ok(DequeuedOutputBufferInfoResult::OutputFormatChanged) => {
                    let f = codec.output_format();
                    let t = unsafe { ffi::AMediaMuxer_addTrack(self.muxer.0.as_ptr(), f.as_ptr()) };
                    if t < 0 {
                        return Err(format!("the MP4 muxer refused a track ({t})"));
                    }
                    self.tracks[which] = Some(t as usize);
                    self.start_if_ready()?;
                }
                Ok(DequeuedOutputBufferInfoResult::TryAgainLater) => return Ok(()),
                Ok(_) => {}
                Err(e) => return Err(format!("encoder: {e:?}")),
            }
            wait = Duration::ZERO;
        }
    }
}

/// An MP4 being written: push frames in order, then `finish`.
pub struct Mp4 {
    mux: Mux,
    video: MediaCodec,
    audio: Option<MediaCodec>,
    size: [usize; 2],
    /// how the encoder wants its input laid out: colour format, row stride, rows per plane
    color: i32,
    stride: usize,
    slice: usize,
    fps: f64,
    frame: u64,
    /// the whole sound as 16-bit stereo, and how much of it the encoder has
    pcm: Vec<i16>,
    pcm_at: usize,
    audio_closed: bool,
}

fn video_encoder(w: i32, h: i32, fps: f64) -> Result<(MediaCodec, i32), String> {
    let bitrate = (w as f64 * h as f64 * fps * 0.12).clamp(2e6, 40e6) as i32;
    for color in [COLOR_NV12, COLOR_I420] {
        let codec = MediaCodec::from_encoder_type("video/avc").ok_or("this phone has no H.264 encoder")?;
        let mut f = MediaFormat::new();
        f.set_str("mime", "video/avc");
        f.set_i32("width", w);
        f.set_i32("height", h);
        f.set_i32("color-format", color);
        f.set_i32("bitrate", bitrate);
        // some encoders refuse 120+ fps at this size; the frames' own times carry the real rate
        f.set_i32("frame-rate", fps.round().clamp(1.0, 60.0) as i32);
        f.set_i32("i-frame-interval", 1);
        if codec.configure(&f, None, MediaCodecDirection::Encoder).is_ok() {
            codec.start().map_err(|e| format!("{e:?}"))?;
            return Ok((codec, color));
        }
    }
    Err(format!("the H.264 encoder won't take {w} × {h}"))
}

fn audio_encoder() -> Result<MediaCodec, String> {
    let codec = MediaCodec::from_encoder_type("audio/mp4a-latm").ok_or("this phone has no AAC encoder")?;
    let mut f = MediaFormat::new();
    f.set_str("mime", "audio/mp4a-latm");
    f.set_i32("sample-rate", RATE as i32);
    f.set_i32("channel-count", 2);
    f.set_i32("bitrate", 192_000);
    f.set_i32("aac-profile", 2); // AAC LC
    codec.configure(&f, None, MediaCodecDirection::Encoder).map_err(|e| format!("AAC encoder: {e:?}"))?;
    codec.start().map_err(|e| format!("{e:?}"))?;
    Ok(codec)
}

/// Copy `src` into a codec's input buffer; how many bytes went in.
fn fill(dst: &mut [std::mem::MaybeUninit<u8>], src: &[u8]) -> usize {
    let n = src.len().min(dst.len());
    unsafe { std::ptr::copy_nonoverlapping(src.as_ptr(), dst.as_mut_ptr() as *mut u8, n) };
    n
}

impl Mp4 {
    /// Start writing `path` at `w` × `h` (even numbers) and `fps`; `sound` is the whole track as
    /// interleaved stereo at 48 kHz, or None for a silent video.
    pub fn create(path: &Path, w: u32, h: u32, fps: f64, sound: Option<&[f32]>) -> Result<Mp4, String> {
        let file = File::create(path).map_err(|e| e.to_string())?;
        let ptr = unsafe { ffi::AMediaMuxer_new(file.as_raw_fd(), ffi::OutputFormat::AMEDIAMUXER_OUTPUT_FORMAT_MPEG_4) };
        let muxer = Muxer(NonNull::new(ptr).ok_or("no MP4 muxer")?, file);
        let (video, color) = video_encoder(w as i32, h as i32, fps)?;
        // tightly packed rows: the encoder's own input format can only be read from Android 9 up
        // (AMediaCodec_getInputFormat), and the app runs from 8
        let (stride, slice) = (w as usize, h as usize);
        let audio = match sound {
            Some(_) => Some(audio_encoder()?),
            None => None,
        };
        let pcm = sound.map(|s| s.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16).collect()).unwrap_or_default();
        let mux = Mux { muxer, tracks: [None, None], wanted: [true, audio.is_some()], started: false, waiting: Vec::new(), ended: [false, audio.is_none()] };
        Ok(Mp4 { mux, video, audio, size: [w as usize, h as usize], color, stride, slice, fps, frame: 0, pcm, pcm_at: 0, audio_closed: false })
    }

    /// Give the sound encoder what it takes, up to `until` seconds (all of it with `all`).
    fn feed_audio(&mut self, until: f64, all: bool) -> Result<(), String> {
        let Some(codec) = &self.audio else { return Ok(()) };
        let target = if all { self.pcm.len() } else { ((until * RATE as f64) as usize * 2).min(self.pcm.len()) };
        let t0 = Instant::now();
        while self.pcm_at < target || (all && !self.audio_closed) {
            let wait = if all { Duration::from_millis(10) } else { Duration::ZERO };
            match codec.dequeue_input_buffer(wait) {
                Ok(DequeuedInputBufferResult::Buffer(mut buf)) => {
                    let pts = (self.pcm_at / 2) as u64 * 1_000_000 / RATE as u64;
                    if self.pcm_at >= self.pcm.len() {
                        let _ = codec.queue_input_buffer(buf, 0, 0, pts, ffi::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM as u32);
                        self.audio_closed = true;
                        break;
                    }
                    let room = buf.buffer_mut().len() / 4 * 2; // whole stereo frames, as i16
                    let n = room.min(target.max(self.pcm_at + 2) - self.pcm_at).min(self.pcm.len() - self.pcm_at);
                    let bytes: Vec<u8> = self.pcm[self.pcm_at..self.pcm_at + n].iter().flat_map(|s| s.to_le_bytes()).collect();
                    let len = fill(buf.buffer_mut(), &bytes);
                    codec.queue_input_buffer(buf, 0, len, pts, 0).map_err(|e| format!("{e:?}"))?;
                    self.pcm_at += n;
                }
                _ if !all => break,
                _ if t0.elapsed() > Duration::from_secs(10) => return Err("the AAC encoder stopped taking sound".into()),
                _ => {}
            }
            self.mux.drain(codec, AUDIO, Duration::ZERO)?;
        }
        self.mux.drain(codec, AUDIO, Duration::ZERO)
    }

    /// The next frame, RGBA at the size given to `create`.
    pub fn push(&mut self, rgba: &[u8]) -> Result<(), String> {
        self.feed_audio((self.frame + 1) as f64 / self.fps, false)?;
        let yuv = to_yuv(rgba, self.size, self.color, self.stride, self.slice);
        let pts = (self.frame as f64 * 1e6 / self.fps) as u64;
        let t0 = Instant::now();
        loop {
            match self.video.dequeue_input_buffer(Duration::from_millis(10)) {
                Ok(DequeuedInputBufferResult::Buffer(mut buf)) => {
                    let len = fill(buf.buffer_mut(), &yuv);
                    self.video.queue_input_buffer(buf, 0, len, pts, 0).map_err(|e| format!("{e:?}"))?;
                    break;
                }
                _ if t0.elapsed() > Duration::from_secs(5) => return Err("the H.264 encoder stopped taking frames".into()),
                _ => self.mux.drain(&self.video, VIDEO, Duration::ZERO)?,
            }
        }
        self.frame += 1;
        self.mux.drain(&self.video, VIDEO, Duration::ZERO)
    }

    /// Close both streams, write what is left and finish the file.
    pub fn finish(mut self) -> Result<(), String> {
        let t0 = Instant::now();
        loop {
            if let Ok(DequeuedInputBufferResult::Buffer(buf)) = self.video.dequeue_input_buffer(Duration::from_millis(10)) {
                let pts = (self.frame as f64 * 1e6 / self.fps) as u64;
                self.video.queue_input_buffer(buf, 0, 0, pts, ffi::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM as u32).map_err(|e| format!("{e:?}"))?;
                break;
            }
            self.mux.drain(&self.video, VIDEO, Duration::ZERO)?;
            if t0.elapsed() > Duration::from_secs(5) {
                return Err("the H.264 encoder didn't finish".into());
            }
        }
        self.feed_audio(0.0, true)?;
        while !(self.mux.ended[VIDEO] && self.mux.ended[AUDIO]) {
            if !self.mux.ended[VIDEO] {
                self.mux.drain(&self.video, VIDEO, Duration::from_millis(10))?;
            }
            if let Some(a) = &self.audio
                && !self.mux.ended[AUDIO]
            {
                self.mux.drain(a, AUDIO, Duration::from_millis(10))?;
            }
            if t0.elapsed() > Duration::from_secs(20) {
                return Err("the encoders didn't finish".into());
            }
        }
        if !self.mux.started {
            return Err("nothing was encoded".into());
        }
        let st = unsafe { ffi::AMediaMuxer_stop(self.mux.muxer.0.as_ptr()) };
        if st != ffi::media_status_t::AMEDIA_OK {
            return Err(format!("finishing the MP4 failed ({})", st.0));
        }
        Ok(())
    }
}
