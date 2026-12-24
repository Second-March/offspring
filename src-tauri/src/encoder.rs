//! The video encoders behind MP4 and WebM presets, and how each of our
//! settings is spelled for them. No two agree on how to say "this good,
//! this fast, and never bigger than that".

use std::path::Path;
use std::process::Command;

use crate::ffmpeg::has_encoder;
use crate::presets::{Format, Preset, VideoCodec};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Encoder {
    X264,
    X265,
    SvtAv1,
    /// Much slower than SVT-AV1. Only used by builds that lack it, which
    /// includes the one Offspring downloads on macOS.
    Aom,
    Vp9,
    H264Nvenc,
    HevcNvenc,
    Av1Nvenc,
}

/// How good, and how big, the picture may be.
pub struct Rate<'a> {
    /// In the codec's own scale; `None` for its default.
    pub crf: Option<u32>,
    /// Ceiling worked out from a size target. Beats `bitrate`.
    pub cap_kbps: Option<u32>,
    /// Average bitrate typed into the preset. Beats `crf`.
    pub bitrate: Option<&'a str>,
}

impl Encoder {
    /// The CPU encoder for a preset's format and codec.
    pub fn software(ffmpeg: &Path, preset: &Preset) -> Self {
        if preset.format == Format::Webm {
            return Self::Vp9;
        }
        match preset.video_codec.unwrap_or(VideoCodec::H264) {
            VideoCodec::H264 => Self::X264,
            VideoCodec::Hevc => Self::X265,
            VideoCodec::Av1 if has_encoder(ffmpeg, "libsvtav1") => Self::SvtAv1,
            VideoCodec::Av1 => Self::Aom,
        }
    }

    /// The GPU encoder for the same codec, where there is one.
    ///
    /// NVIDIA only. The macOS equivalent would be VideoToolbox, but that
    /// takes a different parameter set (no `-preset` / `-crf`, `-q:v`
    /// 0-100 instead) that isn't mapped yet, so Macs always encode on the
    /// CPU. The preset field is called `use_cuda` for historical reasons.
    pub fn hardware(self) -> Option<Self> {
        if !cfg!(windows) {
            return None;
        }
        match self {
            Self::X264 => Some(Self::H264Nvenc),
            Self::X265 => Some(Self::HevcNvenc),
            Self::SvtAv1 | Self::Aom => Some(Self::Av1Nvenc),
            _ => None,
        }
    }

    /// ffmpeg's name for it.
    pub fn name(self) -> &'static str {
        match self {
            Self::X264 => "libx264",
            Self::X265 => "libx265",
            Self::SvtAv1 => "libsvtav1",
            Self::Aom => "libaom-av1",
            Self::Vp9 => "libvpx-vp9",
            Self::H264Nvenc => "h264_nvenc",
            Self::HevcNvenc => "hevc_nvenc",
            Self::Av1Nvenc => "av1_nvenc",
        }
    }

    pub fn is_hevc(self) -> bool {
        matches!(self, Self::X265 | Self::HevcNvenc)
    }

    /// Whether to look at the clip once before encoding it to a size.
    /// In a single pass these two only notice they are overspending after
    /// the fact, and land 10-20% over on ordinary footage. The first pass
    /// is far cheaper than encoding the clip again.
    pub fn wants_first_pass(self) -> bool {
        matches!(self, Self::Vp9 | Self::Aom)
    }

    /// Default and highest CRF. The defaults are meant to look alike.
    /// FormatFields.svelte keeps a copy of this table for the UI.
    fn crf_scale(self) -> (u32, u32) {
        match self {
            Self::X264 | Self::H264Nvenc => (23, 51),
            Self::X265 | Self::HevcNvenc => (26, 51),
            Self::SvtAv1 | Self::Aom | Self::Av1Nvenc => (35, 63),
            Self::Vp9 => (31, 63),
        }
    }

    /// Append the encoder with its speed and rate flags. `speed` is one of
    /// x264's names, whatever the encoder.
    pub fn append_args(self, cmd: &mut Command, speed: &str, rate: &Rate) {
        cmd.args(["-c:v", self.name()]);
        self.append_speed(cmd, speed, rate.cap_kbps.is_some());

        let (default, max) = self.crf_scale();
        let crf = rate.crf.unwrap_or(default).min(max);
        match (rate.cap_kbps, rate.bitrate) {
            (None, Some(br)) => {
                cmd.args(["-b:v", br]);
            }
            _ if matches!(self, Self::H264Nvenc | Self::HevcNvenc | Self::Av1Nvenc) => {
                // NVENC has no `-crf` — passing one makes ffmpeg print
                // "Codec AVOption crf ... has not been used for any
                // stream" and silently encode at the driver's default
                // rate control, so the preset's quality setting did
                // nothing on the CUDA path. `-rc vbr` + `-cq` is the
                // constant-quality equivalent, on the same scale as the
                // codec's CRF except that 0 means "you decide"; `-b:v 0`
                // removes the bitrate target that would otherwise
                // override the quality one.
                cmd.args(["-rc", "vbr", "-cq", &crf.max(1).to_string(), "-b:v", "0"]);
            }
            (cap, _) if matches!(self, Self::Vp9 | Self::Aom) => {
                // Here the bitrate IS the ceiling once a CRF is set, and
                // `-maxrate` is ignored.
                let ceiling = cap.map_or("0".into(), |c| format!("{c}k"));
                cmd.args(["-crf", &crf.to_string(), "-b:v", &ceiling]);
                return;
            }
            _ => {
                // ffmpeg reads 0 as "not set" for SVT-AV1.
                let crf = if self == Self::SvtAv1 { crf.max(1) } else { crf };
                cmd.args(["-crf", &crf.to_string()]);
            }
        }
        // The budget caps a quality-based encode instead of being the
        // average bitrate to hit. "Max size" used to be aimed AT: a
        // 2 MB clip through a 10 MB preset was padded out to 8 MB.
        // Clips that do need squeezing sit on the cap throughout and
        // come out the same size either way.
        if let Some(cap) = rate.cap_kbps {
            cmd.args(["-maxrate", &format!("{cap}k"), "-bufsize", &format!("{}k", cap * 2)]);
        }
    }

    fn append_speed(self, cmd: &mut Command, speed: &str, capped: bool) {
        // How many steps slower (+) or faster (-) than "medium".
        let steps = match speed {
            "ultrafast" => -5,
            "superfast" => -4,
            "veryfast" => -3,
            "faster" => -2,
            "fast" => -1,
            "slow" => 1,
            "slower" => 2,
            "veryslow" => 3,
            _ => 0,
        };
        match self {
            Self::X264 => {
                cmd.args(["-preset", speed]);
            }
            Self::X265 => {
                // x265 prints a page of settings whatever `-v` says, which
                // would crowd the real error out of a failure message.
                cmd.args(["-preset", speed, "-x265-params", "log-level=error"]);
            }
            Self::SvtAv1 => {
                // 0 (slowest) to 13. Quiet for the same reason.
                let preset = if steps > 0 { 8 - 2 * steps } else { 8 - steps };
                cmd.args(["-preset", &preset.to_string()]).env("SVT_LOG", "1");
            }
            Self::Aom => {
                let cpu = if steps < 0 { 8 } else { 6 - steps };
                cmd.args(["-cpu-used", &cpu.to_string(), "-row-mt", "1"]);
            }
            Self::Vp9 => {
                // The real-time mode is several times faster, but writes no
                // first-pass notes, so a size limit rules it out. The
                // normal mode stops getting faster at 5.
                let (deadline, cpu) = match steps {
                    ..=-3 if !capped => ("realtime", 3 - steps),
                    _ => ("good", (3 - steps).min(5)),
                };
                cmd.args(["-deadline", deadline, "-cpu-used", &cpu.to_string(), "-row-mt", "1"]);
            }
            Self::H264Nvenc | Self::HevcNvenc | Self::Av1Nvenc => {
                // p1 (fastest) to p7. Most of x264's names mean nothing to
                // NVENC, which used to send every preset that wasn't fast,
                // medium or slow back to the CPU.
                cmd.args(["-preset", &format!("p{}", (4 + steps).clamp(1, 7))]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEEDS: [&str; 9] = [
        "ultrafast", "superfast", "veryfast", "faster", "fast", "medium", "slow", "slower", "veryslow",
    ];

    fn args(encoder: Encoder, speed: &str, rate: Rate) -> String {
        let mut cmd = Command::new("ffmpeg");
        encoder.append_args(&mut cmd, speed, &rate);
        let args: Vec<_> = cmd.get_args().map(|a| a.to_string_lossy()).collect();
        args.join(" ")
    }

    fn quality(crf: Option<u32>) -> Rate<'static> {
        Rate { crf, cap_kbps: None, bitrate: None }
    }

    /// Presets from before there was a codec to pick have to keep encoding
    /// exactly as they did.
    #[test]
    fn h264_arguments_have_not_moved() {
        assert_eq!(
            args(Encoder::X264, "slow", quality(Some(20))),
            "-c:v libx264 -preset slow -crf 20"
        );
        let capped = Rate { crf: None, cap_kbps: Some(900), bitrate: Some("2M") };
        assert_eq!(
            args(Encoder::X264, "medium", capped),
            "-c:v libx264 -preset medium -crf 23 -maxrate 900k -bufsize 1800k"
        );
    }

    #[test]
    fn every_speed_name_lands_inside_the_encoder_range() {
        let value = |encoder, flag: &str, speed| {
            let args = args(encoder, speed, quality(None));
            let v = args.split(&format!("{flag} ")).nth(1).unwrap().split(' ').next().unwrap();
            v.trim_start_matches('p').parse::<i32>().unwrap()
        };
        for (encoder, flag, range) in [
            (Encoder::SvtAv1, "-preset", 0..=13),
            (Encoder::Aom, "-cpu-used", 0..=8),
            (Encoder::Vp9, "-cpu-used", 0..=8),
            (Encoder::Av1Nvenc, "-preset", 1..=7),
        ] {
            let got = SPEEDS.map(|s| value(encoder, flag, s));
            assert!(got.iter().all(|v| range.contains(v)), "{encoder:?}: {got:?}");
            let slower: Vec<_> = got.windows(2).map(|w| (w[1] - w[0]).signum()).collect();
            let direction = if encoder == Encoder::Av1Nvenc { -1 } else { 1 };
            assert!(!slower.contains(&direction), "{encoder:?} is out of order: {got:?}");
        }
    }

    /// Switching codec can leave a number from another scale behind.
    #[test]
    fn quality_stays_inside_the_codec_scale() {
        assert!(args(Encoder::X265, "medium", quality(Some(63))).contains("-crf 51"));
        assert!(args(Encoder::SvtAv1, "medium", quality(Some(0))).contains("-crf 1"));
        assert!(args(Encoder::H264Nvenc, "medium", quality(Some(0))).contains("-cq 1 "));
        assert!(args(Encoder::Vp9, "medium", quality(None)).contains("-crf 31 -b:v 0"));
    }
}
