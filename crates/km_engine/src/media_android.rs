//! Video on Android (Vault: 75 - Mobile): the phone's own decoder through the NDK
//! (AMediaExtractor + AMediaCodec into an AImageReader), since there is no FFmpeg there.
//! Same shape as the desktop sidecar: probe, and a thread that sends RGBA frames on the
//! fps grid from `start`, scaled to `size`.
use km_core::project::MediaInfo;
use ndk::media::image_reader::{AcquireResult, Image, ImageFormat, ImageReader};
use ndk::media::media_codec::{DequeuedInputBufferResult, DequeuedOutputBufferInfoResult, MediaCodec, MediaCodecDirection};
use ndk::media::media_format::MediaFormat;
use ndk_sys as ffi;
use std::path::Path;
use std::ptr::NonNull;
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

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
        self.tracks().into_iter().enumerate().find_map(|(i, mut f)| f.str("mime").is_some_and(|m| m.starts_with("video/")).then_some((i, f)))
    }
}

fn rotation(f: &MediaFormat) -> i32 {
    f.i32("rotation-degrees").unwrap_or(0).rem_euclid(360)
}

pub fn probe(path: &Path) -> Result<MediaInfo, String> {
    let ex = Extractor::open(path)?;
    let has_audio = ex.tracks().into_iter().any(|mut f| f.str("mime").is_some_and(|m| m.starts_with("audio/")));
    let (_, f) = ex.video().ok_or("no video stream")?;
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
    let reader = ImageReader::new(w, h, ImageFormat::YUV_420_888, 4).map_err(|e| format!("{e:?}"))?;
    let window = reader.window().map_err(|e| format!("{e:?}"))?;
    let codec = MediaCodec::from_decoder_type(&mime).ok_or_else(|| format!("no decoder for {mime}"))?;
    codec.configure(&format, Some(&window), MediaCodecDirection::Decoder).map_err(|e| format!("{e:?}"))?;
    codec.start().map_err(|e| format!("{e:?}"))?;
    let half = 0.5 / fps;
    let mut n = 0u64;
    let mut input_done = false;
    let wait = Duration::from_millis(5);
    loop {
        if !input_done && let Ok(DequeuedInputBufferResult::Buffer(mut buf)) = codec.dequeue_input_buffer(wait) {
            let dst = buf.buffer_mut();
            let len = unsafe { ffi::AMediaExtractor_readSampleData(ex.0.as_ptr(), dst.as_mut_ptr() as *mut u8, dst.len()) };
            if len < 0 {
                input_done = true;
                let _ = codec.queue_input_buffer(buf, 0, 0, 0, ffi::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM as u32);
            } else {
                let pts = unsafe { ffi::AMediaExtractor_getSampleTime(ex.0.as_ptr()) }.max(0) as u64;
                let _ = codec.queue_input_buffer(buf, 0, len as usize, pts, 0);
                unsafe { ffi::AMediaExtractor_advance(ex.0.as_ptr()) };
            }
        }
        match codec.dequeue_output_buffer(wait) {
            Ok(DequeuedOutputBufferInfoResult::Buffer(out)) => {
                let info = *out.info();
                let eos = info.flags() & ffi::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM as u32 != 0;
                let pts = info.presentation_time_us() as f64 / 1e6;
                // frames from the key frame up to just before `start` are only decoded, not shown
                let wanted = info.size() > 0 && pts + half >= start + n as f64 / fps;
                let _ = codec.release_output_buffer(out, wanted);
                if wanted {
                    let Some(img) = next_image(&reader) else { continue };
                    let rgba = to_rgba(&img, rot, size);
                    drop(img);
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
            Ok(_) => {}
            Err(e) => return Err(format!("{e:?}")),
        }
    }
}

/// The picture a rendered output buffer becomes, once the reader has it.
fn next_image(reader: &ImageReader) -> Option<Image> {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(200) {
        if let Ok(AcquireResult::Image(img)) = reader.acquire_next_image() {
            return Some(img);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    None
}

/// YUV 4:2:0 (any plane layout) to RGBA at `size`, turned upright, nearest sample (BT.601).
fn to_rgba(img: &Image, rot: i32, size: [u32; 2]) -> Vec<u8> {
    let (ow, oh) = (size[0] as usize, size[1] as usize);
    let mut px = vec![255u8; ow * oh * 4];
    let (Ok(y), Ok(u), Ok(v)) = (img.plane_data(0), img.plane_data(1), img.plane_data(2)) else { return px };
    let ys = img.plane_row_stride(0).unwrap_or(0) as usize;
    let (us, up) = (img.plane_row_stride(1).unwrap_or(0) as usize, img.plane_pixel_stride(1).unwrap_or(1) as usize);
    let (vs, vp) = (img.plane_row_stride(2).unwrap_or(0) as usize, img.plane_pixel_stride(2).unwrap_or(1) as usize);
    let crop = img.crop_rect().ok();
    let (sw, sh) = match crop {
        Some(c) => ((c.right - c.left) as usize, (c.bottom - c.top) as usize),
        None => (img.width().unwrap_or(1) as usize, img.height().unwrap_or(1) as usize),
    };
    let (cx, cy) = crop.map_or((0, 0), |c| (c.left as usize, c.top as usize));
    // size of the upright picture, in source pixels
    let (uw, uh) = if rot % 180 == 90 { (sh, sw) } else { (sw, sh) };
    for oy in 0..oh {
        let ry = (oy * uh / oh).min(uh - 1);
        for ox in 0..ow {
            let rx = (ox * uw / ow).min(uw - 1);
            // upright (rx, ry) back to the stored picture
            let (sx, sy) = match rot {
                90 => (ry, sh - 1 - rx),
                180 => (sw - 1 - rx, sh - 1 - ry),
                270 => (sw - 1 - ry, rx),
                _ => (rx, ry),
            };
            let (sx, sy) = (sx + cx, sy + cy);
            let yy = *y.get(sy * ys + sx).unwrap_or(&0) as f32 - 16.0;
            let ui = (sy / 2) * us + (sx / 2) * up;
            let vi = (sy / 2) * vs + (sx / 2) * vp;
            let uu = *u.get(ui).unwrap_or(&128) as f32 - 128.0;
            let vv = *v.get(vi).unwrap_or(&128) as f32 - 128.0;
            let c = 1.164 * yy;
            let o = (oy * ow + ox) * 4;
            px[o] = (c + 1.596 * vv).clamp(0.0, 255.0) as u8;
            px[o + 1] = (c - 0.392 * uu - 0.813 * vv).clamp(0.0, 255.0) as u8;
            px[o + 2] = (c + 2.017 * uu).clamp(0.0, 255.0) as u8;
        }
    }
    px
}
