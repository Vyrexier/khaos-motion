//! Export settings, presets and the FFmpeg arguments they turn into (Vault: 71 - Export &
//! Render Queue). Pure data: the app picks which encoder this machine has and runs FFmpeg.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Container {
    Mp4,
    Mov,
    Mkv,
    PngSequence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Codec {
    H264,
    H265,
    Av1,
    ProRes422Hq,
    ProRes4444,
    Png,
}

/// Quality = constant quality (smallest file for the look), VBR = average bitrate, CBR = fixed bitrate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rate {
    Quality,
    Vbr,
    Cbr,
}

impl Container {
    pub const ALL: [Container; 4] = [Container::Mp4, Container::Mov, Container::Mkv, Container::PngSequence];

    pub fn label(self) -> &'static str {
        match self {
            Container::Mp4 => "MP4",
            Container::Mov => "MOV",
            Container::Mkv => "MKV",
            Container::PngSequence => "PNG sequence",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Container::Mp4 => "mp4",
            Container::Mov => "mov",
            Container::Mkv => "mkv",
            Container::PngSequence => "png",
        }
    }

    pub fn codecs(self) -> &'static [Codec] {
        match self {
            Container::Mp4 => &[Codec::H264, Codec::H265, Codec::Av1],
            Container::Mov => &[Codec::H264, Codec::H265, Codec::ProRes422Hq, Codec::ProRes4444],
            Container::Mkv => &[Codec::H264, Codec::H265, Codec::Av1, Codec::ProRes422Hq, Codec::ProRes4444],
            Container::PngSequence => &[Codec::Png],
        }
    }
}

impl Codec {
    pub fn label(self) -> &'static str {
        match self {
            Codec::H264 => "H.264",
            Codec::H265 => "H.265 (HEVC)",
            Codec::Av1 => "AV1",
            Codec::ProRes422Hq => "ProRes 422 HQ",
            Codec::ProRes4444 => "ProRes 4444",
            Codec::Png => "PNG",
        }
    }

    /// FFmpeg encoders to try, best first. `gpu` puts NVIDIA's hardware encoder first.
    pub fn encoders(self, gpu: bool) -> Vec<&'static str> {
        let (hw, sw): (&[&str], &[&str]) = match self {
            Codec::H264 => (&["h264_nvenc"], &["h264_mf", "libopenh264"]),
            Codec::H265 => (&["hevc_nvenc"], &["hevc_mf"]),
            Codec::Av1 => (&["av1_nvenc"], &["libsvtav1"]),
            Codec::ProRes422Hq | Codec::ProRes4444 => (&[], &["prores_ks"]),
            Codec::Png => (&[], &["png"]),
        };
        if gpu { hw.iter().chain(sw).copied().collect() } else { sw.iter().chain(hw).copied().collect() }
    }

    /// ProRes and PNG are fixed quality: no bitrate to set.
    pub fn has_rate(self) -> bool {
        matches!(self, Codec::H264 | Codec::H265 | Codec::Av1)
    }

    /// Can carry transparency.
    pub fn has_alpha(self) -> bool {
        matches!(self, Codec::ProRes4444 | Codec::Png)
    }
}

impl Rate {
    pub const ALL: [Rate; 3] = [Rate::Quality, Rate::Vbr, Rate::Cbr];

    pub fn label(self) -> &'static str {
        match self {
            Rate::Quality => "Quality",
            Rate::Vbr => "VBR",
            Rate::Cbr => "CBR",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportSettings {
    pub container: Container,
    pub codec: Codec,
    pub rate: Rate,
    /// 1..100, higher is better (Rate::Quality)
    pub quality: u8,
    /// average (VBR) or fixed (CBR) bitrate
    pub bitrate_mbps: f64,
    /// output size; `None` = the comp's size times `scale_percent`
    pub size: Option<[u32; 2]>,
    pub scale_percent: f64,
    /// output frame rate; `None` = the comp's
    pub fps: Option<f64>,
    /// prefer the GPU encoder (NVENC) when the machine has one
    pub gpu_encode: bool,
    pub audio: bool,
    /// transparent background (ProRes 4444, PNG)
    pub alpha: bool,
}

impl Default for ExportSettings {
    fn default() -> Self {
        ExportSettings {
            container: Container::Mp4,
            codec: Codec::H264,
            rate: Rate::Quality,
            quality: 80,
            bitrate_mbps: 16.0,
            size: None,
            scale_percent: 100.0,
            fps: None,
            gpu_encode: true,
            audio: true,
            alpha: false,
        }
    }
}

fn even(n: u32) -> u32 {
    (n.max(2) + 1) & !1
}

impl ExportSettings {
    /// Keep the codec valid for the container (switching container may change it).
    pub fn fix(&mut self) {
        if !self.container.codecs().contains(&self.codec) {
            self.codec = self.container.codecs()[0];
        }
        if !self.codec.has_alpha() {
            self.alpha = false;
        }
        self.quality = self.quality.clamp(1, 100);
        self.bitrate_mbps = self.bitrate_mbps.clamp(0.1, 500.0);
        self.scale_percent = self.scale_percent.clamp(1.0, 400.0);
    }

    /// Output frame size (even numbers, which 4:2:0 video needs).
    pub fn output_size(&self, comp_w: u32, comp_h: u32) -> [u32; 2] {
        let [w, h] = self.size.unwrap_or_else(|| [comp_w, comp_h].map(|v| (v as f64 * self.scale_percent / 100.0).round() as u32));
        if self.codec == Codec::Png { [w.max(1), h.max(1)] } else { [even(w), even(h)] }
    }

    pub fn output_fps(&self, comp_fps: f64) -> f64 {
        self.fps.unwrap_or(comp_fps).clamp(1.0, 240.0)
    }

    fn pix_fmt(&self) -> &'static str {
        match (self.codec, self.alpha) {
            (Codec::ProRes422Hq, _) => "yuv422p10le",
            (Codec::ProRes4444, true) => "yuva444p10le",
            (Codec::ProRes4444, false) => "yuv444p10le",
            (Codec::Png, true) => "rgba",
            (Codec::Png, false) => "rgb24",
            _ => "yuv420p",
        }
    }

    /// Video arguments after the input: scaling, pixel format, encoder and rate control.
    pub fn video_args(&self, encoder: &str, size: [u32; 2]) -> Vec<String> {
        let mut a: Vec<String> = Vec::new();
        let yuv = self.codec != Codec::Png;
        // BT.709 matrix + tags: untagged HD is read as 709 by players, so a 601 conversion shifts colours
        let scale = if yuv {
            format!("scale={}:{}:flags=lanczos:out_color_matrix=bt709:out_range=tv,format={}", size[0], size[1], self.pix_fmt())
        } else {
            format!("scale={}:{}:flags=lanczos,format={}", size[0], size[1], self.pix_fmt())
        };
        a.extend(["-vf".into(), scale, "-c:v".into(), encoder.into()]);
        let mbps = self.bitrate_mbps;
        let q = self.quality as f64;
        let rate: Vec<String> = match (encoder, self.rate) {
            (e, Rate::Quality) if e.ends_with("_nvenc") => vec!["-preset".into(), "p5".into(), "-rc".into(), "vbr".into(), "-cq".into(), format!("{:.0}", 40.0 - q * 0.26), "-b:v".into(), "0".into()],
            (e, Rate::Vbr) if e.ends_with("_nvenc") => vec!["-preset".into(), "p5".into(), "-rc".into(), "vbr".into(), "-b:v".into(), format!("{mbps}M"), "-maxrate".into(), format!("{}M", mbps * 1.5), "-bufsize".into(), format!("{}M", mbps * 2.0)],
            (e, Rate::Cbr) if e.ends_with("_nvenc") => vec!["-preset".into(), "p5".into(), "-rc".into(), "cbr".into(), "-b:v".into(), format!("{mbps}M"), "-maxrate".into(), format!("{mbps}M"), "-bufsize".into(), format!("{mbps}M")],
            (e, Rate::Quality) if e.ends_with("_mf") => vec!["-rate_control".into(), "quality".into(), "-quality".into(), format!("{q:.0}")],
            (e, Rate::Vbr) if e.ends_with("_mf") => vec!["-rate_control".into(), "u_vbr".into(), "-b:v".into(), format!("{mbps}M")],
            (e, Rate::Cbr) if e.ends_with("_mf") => vec!["-rate_control".into(), "cbr".into(), "-b:v".into(), format!("{mbps}M")],
            ("libsvtav1", Rate::Quality) => vec!["-preset".into(), "8".into(), "-crf".into(), format!("{:.0}", 55.0 - q * 0.37)],
            // SVT-AV1 has no strict CBR outside low-delay mode: both use an average bitrate
            ("libsvtav1", _) => vec!["-preset".into(), "8".into(), "-b:v".into(), format!("{mbps}M")],
            ("prores_ks", _) => vec!["-profile:v".into(), if self.codec == Codec::ProRes4444 { "4" } else { "3" }.into(), "-vendor".into(), "apl0".into()],
            ("png", _) => vec![],
            // OpenH264 and anything else: a plain bitrate
            (_, _) => vec!["-b:v".into(), format!("{mbps}M")],
        };
        a.extend(rate);
        if yuv {
            a.extend(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"].map(String::from));
        }
        match self.container {
            Container::Mp4 | Container::Mov => a.extend(["-movflags".into(), "+faststart".into()]),
            Container::PngSequence => a.extend(["-start_number".into(), "0".into()]),
            Container::Mkv => {}
        }
        a
    }

    /// Sound arguments (the sound comes in as a second input). ProRes MOV gets PCM like editors expect.
    pub fn audio_args(&self) -> Vec<String> {
        match (self.container, self.codec) {
            (Container::PngSequence, _) => vec!["-an".into()],
            (Container::Mov, Codec::ProRes422Hq | Codec::ProRes4444) => ["-c:a", "pcm_s16le"].map(String::from).to_vec(),
            _ => ["-c:a", "aac", "-b:a", "192k"].map(String::from).to_vec(),
        }
    }

    /// One line for lists: "MP4 · H.264 · Quality 80 · 1080×1920 · 30 fps".
    pub fn summary(&self, comp_w: u32, comp_h: u32, comp_fps: f64) -> String {
        let [w, h] = self.output_size(comp_w, comp_h);
        let rate = if !self.codec.has_rate() {
            String::new()
        } else {
            match self.rate {
                Rate::Quality => format!(" · Quality {}", self.quality),
                r => format!(" · {} {} Mbps", r.label(), self.bitrate_mbps),
            }
        };
        let fps = self.output_fps(comp_fps);
        let fps = if fps.fract() == 0.0 { format!("{fps:.0}") } else { format!("{fps:.2}") };
        format!("{} · {}{rate} · {w}×{h} · {fps} fps{}", self.container.label(), self.codec.label(), if self.alpha { " · alpha" } else { "" })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub settings: ExportSettings,
}

/// Presets that ship with the app (user presets live in settings.toml).
pub fn builtin_presets() -> Vec<Preset> {
    let s = ExportSettings::default;
    let p = |name: &str, settings: ExportSettings| Preset { name: name.into(), settings };
    vec![
        p("Shorts / TikTok / Reels (H.264)", s()),
        p("YouTube 1080p (H.264, 16 Mbps)", ExportSettings { rate: Rate::Vbr, bitrate_mbps: 16.0, ..s() }),
        p("High quality (H.265)", ExportSettings { codec: Codec::H265, quality: 90, ..s() }),
        p("Small file (AV1)", ExportSettings { codec: Codec::Av1, quality: 70, ..s() }),
        p("Half size preview (H.264)", ExportSettings { scale_percent: 50.0, quality: 60, ..s() }),
        p("ProRes 422 HQ (for editing)", ExportSettings { container: Container::Mov, codec: Codec::ProRes422Hq, ..s() }),
        p("ProRes 4444 with alpha", ExportSettings { container: Container::Mov, codec: Codec::ProRes4444, alpha: true, ..s() }),
        p("PNG sequence", ExportSettings { container: Container::PngSequence, codec: Codec::Png, audio: false, ..s() }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_rates_and_args() {
        let mut s = ExportSettings { scale_percent: 50.0, ..Default::default() };
        assert_eq!(s.output_size(1080, 1920), [540, 960]);
        s.scale_percent = 33.0;
        assert_eq!(s.output_size(1080, 1920), [356, 634]); // 356.4 and 633.6, kept even
        let a = ExportSettings::default().video_args("h264_nvenc", [1080, 1920]).join(" ");
        assert!(a.contains("-c:v h264_nvenc") && a.contains("-cq 19") && a.contains("format=yuv420p"), "{a}");
        let cbr = ExportSettings { rate: Rate::Cbr, bitrate_mbps: 8.0, ..Default::default() }.video_args("h264_nvenc", [8, 8]).join(" ");
        assert!(cbr.contains("-rc cbr -b:v 8M -maxrate 8M"), "{cbr}");
        let pr = ExportSettings { container: Container::Mov, codec: Codec::ProRes4444, alpha: true, ..Default::default() };
        assert!(pr.video_args("prores_ks", [8, 8]).join(" ").contains("yuva444p10le"));
        assert_eq!(pr.audio_args()[1], "pcm_s16le");
    }

    #[test]
    fn fix_keeps_codec_valid() {
        let mut s = ExportSettings { container: Container::PngSequence, alpha: true, ..Default::default() };
        s.fix();
        assert_eq!(s.codec, Codec::Png);
        assert!(s.alpha); // PNG keeps alpha
        s.container = Container::Mp4;
        s.fix();
        assert_eq!((s.codec, s.alpha), (Codec::H264, false));
        assert_eq!(Codec::H265.encoders(true)[0], "hevc_nvenc");
        assert_eq!(Codec::H264.encoders(false)[0], "h264_mf");
        assert!(builtin_presets().iter().all(|p| p.settings.container.codecs().contains(&p.settings.codec)));
    }
}
