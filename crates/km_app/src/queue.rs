//! Render Queue runtime (Vault: 71 - Export & Render Queue). Items render one after another on a
//! worker thread with its own GPU renderer, and a driver thread starts the next item, fires the
//! schedule and sends webhooks: none of it waits for the window, which gets no frames while
//! minimized (a scheduled render must start with the window minimized overnight). Webhook events go out through curl (built into Windows 10+),
//! the same sidecar idea as FFmpeg: no HTTP or TLS code in the app.
use crate::audio;
use crate::media::Encoder;
use crate::render::Renderer;
use eframe::egui_wgpu::RenderState;
use km_core::export::Container;
use km_core::queue::{QueueItem, Status};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use uuid::Uuid;

enum Msg {
    Progress(u64),
    Finished(Result<String, String>),
}

/// The item being rendered.
pub struct Running {
    pub id: Uuid,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Msg>,
    pub frame: u64,
    pub total: u64,
    pub started: Instant,
    /// last 10% step sent to the webhook
    tenth: u64,
}

impl Running {
    pub fn seconds_left(&self) -> Option<f64> {
        (self.frame > 0).then(|| self.started.elapsed().as_secs_f64() / self.frame as f64 * (self.total - self.frame) as f64)
    }
}

/// What the app shows as a toast.
pub enum Event {
    Finished { name: String, output: PathBuf, secs: f64, encoder: String },
    Failed { name: String, error: String },
    QueueDone(usize),
}

/// Handle the UI keeps; the state lives behind a lock the driver thread shares.
pub struct RenderQueue {
    shared: Arc<Mutex<Shared>>,
}

pub struct Shared {
    pub items: Vec<QueueItem>,
    pub running: Option<Running>,
    /// Render was pressed: keep taking the next queued item
    pub active: bool,
    /// a scheduled start, and the clock time it was set for
    pub start_at: Option<(Instant, String)>,
    /// items finished since Render was pressed (for the "queue done" event)
    done_this_run: usize,
    path: PathBuf,
    saved: Vec<QueueItem>,
    /// set by the UI; the worker renders with the app's GPU device
    rs: Option<RenderState>,
    webhook: String,
    notify_progress: bool,
    /// for toasts, taken by the UI
    events: Vec<Event>,
}

impl RenderQueue {
    pub fn load() -> Self {
        let path = km_core::queue::queue_path();
        let items = km_core::queue::load(&path);
        let shared = Arc::new(Mutex::new(Shared {
            saved: items.clone(),
            items,
            running: None,
            active: false,
            start_at: None,
            done_this_run: 0,
            path,
            rs: None,
            webhook: String::new(),
            notify_progress: false,
            events: Vec::new(),
        }));
        let driver = Arc::clone(&shared);
        let _ = std::thread::Builder::new().name("km-queue".into()).spawn(move || {
            // ends with the app (when the UI's handle is gone)
            while Arc::strong_count(&driver) > 1 {
                if let Ok(mut s) = driver.lock() {
                    s.tick();
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        });
        RenderQueue { shared }
    }

    pub fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Each UI frame: hand over the GPU and webhook settings, take what happened for toasts.
    pub fn sync(&self, rs: Option<&RenderState>, webhook: &str, notify_progress: bool) -> Vec<Event> {
        let mut s = self.lock();
        if s.rs.is_none() {
            s.rs = rs.cloned();
        }
        if s.webhook != webhook {
            s.webhook = webhook.to_owned();
        }
        s.notify_progress = notify_progress;
        std::mem::take(&mut s.events)
    }
}

impl Shared {
    pub fn add(&mut self, item: QueueItem) {
        self.items.push(item);
    }

    pub fn start(&mut self) {
        self.active = true;
        self.start_at = None;
        self.done_this_run = 0;
    }

    /// Stop after cancelling the current render (it goes back to Queued only if asked to again).
    pub fn stop(&mut self) {
        self.active = false;
        if let Some(r) = &self.running {
            r.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Queued plus rendering, for the tab title.
    pub fn waiting(&self) -> usize {
        self.pending() + self.running.is_some() as usize
    }

    pub fn pending(&self) -> usize {
        self.items.iter().filter(|i| i.enabled && i.status == Status::Queued).count()
    }

    /// Scheduled start, progress, finishing, starting the next item (driver thread, every 200 ms).
    fn tick(&mut self) {
        let (webhook, notify_progress) = (self.webhook.clone(), self.notify_progress);
        let webhook = webhook.as_str();
        let mut events = Vec::new();
        if let Some((at, label)) = &self.start_at
            && Instant::now() >= *at
        {
            let label = label.clone();
            self.start();
            send_webhook(webhook, "schedule_started", serde_json::json!({ "scheduled_for": label, "queued": self.pending() }), &format!("Scheduled render started ({label}), {} in the queue", self.pending()));
        }
        if let Some(run) = &mut self.running {
            let mut finished = None;
            while let Ok(m) = run.rx.try_recv() {
                match m {
                    Msg::Progress(f) => run.frame = f,
                    Msg::Finished(r) => finished = Some(r),
                }
            }
            let name = self.items.iter().find(|i| i.id == run.id).map(|i| i.name.clone()).unwrap_or_default();
            let tenth = run.frame * 10 / run.total.max(1);
            if notify_progress && tenth > run.tenth && tenth < 10 {
                run.tenth = tenth;
                let left = run.seconds_left().unwrap_or(0.0);
                send_webhook(webhook, "progress", serde_json::json!({ "item": name, "progress": tenth as f64 / 10.0, "frame": run.frame, "total": run.total, "seconds_left": left.round() }), &format!("Rendering {name}: {}% ({:.0} s left)", tenth * 10, left));
            }
            if let Some(result) = finished {
                let secs = run.started.elapsed().as_secs_f64();
                let cancelled = run.cancel.load(Ordering::Relaxed);
                let id = run.id;
                self.running = None;
                if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
                    item.status = match (&result, cancelled) {
                        (_, true) => Status::Cancelled,
                        (Ok(encoder), _) => Status::Done { secs, encoder: encoder.clone() },
                        (Err(e), _) => Status::Failed(e.clone()),
                    };
                    let out = item.output.display().to_string();
                    match &item.status {
                        Status::Done { encoder, .. } => {
                            self.done_this_run += 1;
                            send_webhook(webhook, "finished", serde_json::json!({ "item": item.name, "output": out, "seconds": secs.round(), "encoder": encoder }), &format!("Rendered {} in {secs:.0} s → {out}", item.name));
                            events.push(Event::Finished { name: item.name.clone(), output: item.output.clone(), secs, encoder: encoder.clone() });
                        }
                        Status::Failed(e) => {
                            send_webhook(webhook, "failed", serde_json::json!({ "item": item.name, "error": e }), &format!("Render failed: {}: {e}", item.name));
                            events.push(Event::Failed { name: item.name.clone(), error: e.clone() });
                        }
                        _ => send_webhook(webhook, "cancelled", serde_json::json!({ "item": item.name }), &format!("Render cancelled: {}", item.name)),
                    }
                }
            }
        }
        if self.running.is_none() && self.active {
            let next = self.items.iter_mut().find(|i| i.enabled && i.status == Status::Queued);
            match (next, &self.rs) {
                (Some(item), Some(rs)) => {
                    item.status = Status::Rendering;
                    send_webhook(webhook, "started", serde_json::json!({ "item": item.name, "output": item.output.display().to_string(), "total_frames": item.frames(), "settings": item.settings.summary(item.comp.width, item.comp.height, item.comp.fps) }), &format!("Rendering {} ({})", item.name, item.settings.summary(item.comp.width, item.comp.height, item.comp.fps)));
                    self.running = Some(spawn(rs.clone(), item.clone()));
                }
                (None, _) => {
                    self.active = false;
                    if self.done_this_run > 0 {
                        send_webhook(webhook, "queue_finished", serde_json::json!({ "rendered": self.done_this_run }), &format!("Render queue finished: {} done", self.done_this_run));
                        events.push(Event::QueueDone(self.done_this_run));
                    }
                }
                (Some(_), None) => {}
            }
        }
        if self.items != self.saved {
            let _ = km_core::queue::save(&self.path, &self.items);
            self.saved = self.items.clone();
        }
        self.events.extend(events);
    }
}

fn spawn(rs: RenderState, item: QueueItem) -> Running {
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = channel();
    let flag = Arc::clone(&cancel);
    let total = item.frames();
    let id = item.id;
    let _ = std::thread::Builder::new().name("km-render".into()).spawn(move || {
        let result = render_item(&rs, &item, &flag, &tx);
        let _ = tx.send(Msg::Finished(result));
    });
    Running { id, cancel, rx, frame: 0, total, started: Instant::now(), tenth: 0 }
}

/// Render one item start to finish. Returns the encoder used.
fn render_item(rs: &RenderState, item: &QueueItem, cancel: &AtomicBool, tx: &Sender<Msg>) -> Result<String, String> {
    let (comp, s) = (&item.comp, &item.settings);
    let (ws, we) = comp.work();
    let fps = s.output_fps(comp.fps);
    let total = item.frames();
    // sound: decode every file this comp hears and mix the work area into a temporary WAV
    let wav = if s.audio && s.container != Container::PngSequence {
        let mut cache = HashMap::new();
        for m in item.media.iter().filter(|m| m.info.is_some_and(|i| i.has_audio)) {
            if let Ok(d) = audio::decode(&m.path) {
                cache.insert(m.path.clone(), d);
            }
        }
        let clips = audio::clips(comp, &item.comps, &item.media, &cache, &mut audio::fx_now);
        if clips.is_empty() {
            None
        } else {
            let w = std::env::temp_dir().join(format!("khaos-motion-mix-{}.wav", item.id));
            audio::write_wav(&w, &clips, ws, we).map_err(|e| format!("couldn't mix the sound: {e}"))?;
            Some(w)
        }
    } else {
        None
    };
    let out = item.ffmpeg_output();
    let size = s.output_size(comp.width, comp.height);
    let result = (|| {
        let mut enc = Encoder::start(&out, [comp.width, comp.height], fps, wav.as_deref(), s, size)?;
        let mut renderer = Renderer::new(rs, crate::theme::DISPLAY_FONT);
        for i in 0..total {
            if cancel.load(Ordering::Relaxed) {
                enc.cancel();
                if s.container != Container::PngSequence {
                    let _ = std::fs::remove_file(&out);
                }
                return Err("cancelled".to_owned());
            }
            let mut px = renderer.render_to_cpu(rs, comp, &item.comps, &item.media, ws + i as f64 / fps, s.alpha);
            if s.alpha {
                unpremultiply(&mut px);
            }
            if let Err(e) = enc.write(&px) {
                enc.cancel();
                return Err(e);
            }
            if i % 4 == 0 {
                let _ = tx.send(Msg::Progress(i + 1));
            }
        }
        let codec = enc.codec.clone();
        enc.finish().map(|_| codec)
    })();
    if let Some(w) = wav {
        let _ = std::fs::remove_file(w);
    }
    result
}

/// The renderer keeps colors premultiplied by alpha; files with alpha store them straight.
/// Undone in linear light, since the stored bytes are sRGB.
fn unpremultiply(px: &mut [u8]) {
    let lin: Vec<f32> = (0..256).map(|c| { let c = c as f32 / 255.0; if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } }).collect();
    let srgb = |l: f32| {
        let l = l.clamp(0.0, 1.0);
        let c = if l <= 0.0031308 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
        (c * 255.0).round() as u8
    };
    for p in px.chunks_exact_mut(4) {
        let a = p[3];
        if a == 0 || a == 255 {
            continue;
        }
        let k = 255.0 / a as f32;
        for c in &mut p[..3] {
            *c = srgb(lin[*c as usize] * k);
        }
    }
}

/// POST one event as JSON. `text` is a readable line, sent as `content` (Discord) and `text`
/// (Slack) next to the structured fields. Runs in the background; failures are ignored.
pub fn send_webhook(url: &str, event: &str, mut fields: serde_json::Value, text: &str) {
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    if let Some(o) = fields.as_object_mut() {
        o.insert("event".into(), event.into());
        o.insert("app".into(), km_core::APP_NAME.into());
        o.insert("content".into(), text.into());
        o.insert("text".into(), text.into());
    }
    let (url, body) = (url.to_owned(), fields.to_string());
    let _ = std::thread::Builder::new().name("km-webhook".into()).spawn(move || {
        use std::io::Write;
        let mut cmd = std::process::Command::new(curl_path());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let child = cmd
            .args(["-s", "-m", "15", "-X", "POST", "-H", "Content-Type: application/json", "--data-binary", "@-"])
            .arg(&url)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        if let Ok(mut c) = child {
            if let Some(mut stdin) = c.stdin.take() {
                let _ = stdin.write_all(body.as_bytes());
            }
            let _ = c.wait();
        }
    });
}

fn curl_path() -> PathBuf {
    // the copy Windows ships, not whatever else is on PATH
    std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32").join("curl.exe")).filter(|p| p.is_file()).unwrap_or_else(|| PathBuf::from("curl"))
}

/// Time until the next `hh:mm` on the local clock.
pub fn until_clock(hh: u32, mm: u32) -> Duration {
    let (h, m, s) = local_hms();
    let now = h * 3600 + m * 60 + s;
    let target = hh * 3600 + mm * 60;
    let secs = if target > now { target - now } else { target + 86_400 - now };
    Duration::from_secs(secs as u64)
}

#[cfg(windows)]
fn local_hms() -> (u32, u32, u32) {
    let mut t = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>() };
    // SAFETY: GetLocalTime only writes the SYSTEMTIME it is given
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    (t.wHour as u32, t.wMinute as u32, t.wSecond as u32)
}

#[cfg(not(windows))]
fn local_hms() -> (u32, u32, u32) {
    // shortcut: UTC off Windows; use the OS local time when the app ships for macOS/Linux
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) % 86_400;
    ((s / 3600) as u32, (s / 60 % 60) as u32, (s % 60) as u32)
}

/// "02:30" or "2:30" → (2, 30).
pub fn parse_clock(s: &str) -> Option<(u32, u32)> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_and_alpha() {
        assert_eq!(parse_clock(" 2:30 "), Some((2, 30)));
        assert_eq!(parse_clock("24:00"), None);
        assert!(until_clock(0, 0) <= Duration::from_secs(86_400));
        let mut px = vec![188, 0, 0, 128, 255, 255, 255, 255];
        unpremultiply(&mut px);
        assert_eq!(&px[4..], &[255, 255, 255, 255]); // opaque untouched
        assert!(px[0] == 255 && px[3] == 128, "{px:?}"); // half-covered full red back to full red
    }
}
