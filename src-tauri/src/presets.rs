use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::paths;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Gif,
    Mp4,
    /// Single still-image output. The actual encoder + extension is
    /// driven by `Preset.image_codec` (PNG / JPEG / WebP / AVIF).
    /// Width/height/crop/greyscale all apply; fps + audio fields are
    /// ignored.
    Image,
    /// Apple ProRes in a QuickTime (.mov) container, written by
    /// ffmpeg's `prores_ks`. An intermediate / mastering format: the
    /// quality knob is `Preset.prores_profile`, not CRF, and there is
    /// no meaningful target-size mode — a ProRes file's size is a
    /// function of its profile and resolution, not a dial.
    ///
    /// The reason it exists here is alpha: the MP4 path forces
    /// `yuv420p`, which discards the alpha channel of an RGBA render.
    /// The 4444 profiles keep it.
    ProRes,
    /// VP9 + Opus in a WebM container. The web's answer to ProRes 4444:
    /// a small file that keeps the alpha channel when the source has one.
    Webm,
    /// Sound only, from an audio file or from a video's soundtrack. The
    /// encoder and extension come from `Preset.audio_codec`; of the video
    /// fields only `speed` applies.
    Audio,
}

/// Video codec for `Format::Mp4`. Each has its own CRF scale, so the UI
/// re-ranges the quality field to match.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum VideoCodec {
    H264,
    /// H.265. About a third smaller than H.264 for the same picture.
    Hevc,
    /// Smaller again, but slow to encode and only recent players open it.
    Av1,
}

/// Encoder for `Format::Audio`. `audio_bitrate` applies to the lossy two.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AudioCodec {
    Mp3,
    /// AAC.
    M4a,
    Wav,
    Flac,
}

impl AudioCodec {
    /// Filename extension for the encoded output.
    pub fn ext(&self) -> &'static str {
        match self {
            AudioCodec::Mp3 => "mp3",
            AudioCodec::M4a => "m4a",
            AudioCodec::Wav => "wav",
            AudioCodec::Flac => "flac",
        }
    }
}

/// ProRes quality tier. The wire values are the familiar Apple names;
/// the numbers are what `prores_ks` wants after `-profile:v`.
///
/// Ordering here is lowest → highest quality, which is also the order
/// the UI lists them in.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ProResProfile {
    Proxy,
    Lt,
    /// Plain "422" — the baseline 4:2:2 tier.
    #[serde(rename = "422")]
    Standard,
    /// 422 HQ. The usual house intermediate.
    Hq,
    /// 4:4:4:4 — full chroma plus an alpha channel.
    #[serde(rename = "4444")]
    P4444,
    /// 4444 XQ. Same channels as 4444 at a much higher bitrate.
    #[serde(rename = "4444xq")]
    P4444Xq,
}

impl ProResProfile {
    /// Value for `prores_ks`'s `-profile:v`.
    pub fn profile_num(&self) -> u32 {
        match self {
            ProResProfile::Proxy => 0,
            ProResProfile::Lt => 1,
            ProResProfile::Standard => 2,
            ProResProfile::Hq => 3,
            ProResProfile::P4444 => 4,
            ProResProfile::P4444Xq => 5,
        }
    }

    /// Whether this tier can carry an alpha channel. Only the 4444
    /// profiles can; everything else is 4:2:2 with no alpha plane, so
    /// asking for one silently produces an opaque file.
    pub fn supports_alpha(&self) -> bool {
        matches!(self, ProResProfile::P4444 | ProResProfile::P4444Xq)
    }

    /// Pixel format to hand the encoder. The 4:2:2 tiers have exactly
    /// one legal choice; the 4444 tiers pick between the alpha and
    /// no-alpha variants based on what the source actually has, so a
    /// source without alpha doesn't pay for an empty alpha plane.
    pub fn pix_fmt(&self, source_has_alpha: bool) -> &'static str {
        if !self.supports_alpha() {
            "yuv422p10le"
        } else if source_has_alpha {
            "yuva444p10le"
        } else {
            "yuv444p10le"
        }
    }
}

/// Image codec selector for `Format::Image`. Each codec has its own
/// quality knob with its own native scale — the UI shows different
/// labels and ranges per codec, and `Preset.image_quality` stores the
/// raw native value so changing codec doesn't silently re-interpret
/// the number under a different scale.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ImageCodec {
    /// Lossless. `image_quality` 0-9 = libpng compression level
    /// (0 fastest/largest, 9 slowest/smallest).
    Png,
    /// Lossy. `image_quality` 1-100 maps to ffmpeg's `-q:v` 31-2
    /// internally (lower q:v = better quality).
    Jpeg,
    /// Lossy by default. `image_quality` 0-100 passes directly to
    /// libwebp's `-quality`.
    Webp,
    /// Lossy via AV1 still-image. `image_quality` 0-63 = `-crf`
    /// (lower = better quality / larger file).
    Avif,
}

impl ImageCodec {
    /// Filename extension for the encoded output.
    pub fn ext(&self) -> &'static str {
        match self {
            ImageCodec::Png => "png",
            ImageCodec::Jpeg => "jpg",
            ImageCodec::Webp => "webp",
            ImageCodec::Avif => "avif",
        }
    }

    /// A reasonable starting quality value for fresh user-created
    /// presets when the field is left blank.
    pub fn default_quality(&self) -> u32 {
        match self {
            ImageCodec::Png => 6,
            ImageCodec::Jpeg => 85,
            ImageCodec::Webp => 80,
            ImageCodec::Avif => 24,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Crop {
    #[serde(rename = "16:9")]
    H16x9,
    #[serde(rename = "9:16")]
    V9x16,
    #[serde(rename = "1:1")]
    S1x1,
    #[serde(rename = "4:3")]
    H4x3,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Dither {
    Bayer,
    FloydSteinberg,
    Sierra2,
    Sierra24a,
    None,
}

/// GIF playback behaviour, written into the file's Netscape loop
/// extension (and, for `PingPong`, baked into the frames themselves).
///
/// * `Forever` — loop endlessly. What every GIF viewer expects and the
///   behaviour all presets had before this field existed.
/// * `Once` — play through a single time and hold on the last frame
///   (`-loop -1`: no Netscape extension is written at all).
/// * `PingPong` — append a reversed copy of the clip so playback runs
///   forward then backward, and loop that forever. Doubles the frame
///   count (not the palette work), so the output is roughly twice the
///   size of `Forever` for the same clip.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GifLoopMode {
    Forever,
    Once,
    PingPong,
}

/// How the Modify tool fills in (or throws away) frames after a speed
/// change. Never serialized — the Modify dialog picks one per encode.
///
/// * `Drop` — plain frame drop / duplication via the `fps` filter.
///   Fast, and what every NLE does by default.
/// * `Blend` — cross-fade neighbouring frames (`minterpolate` in
///   `blend` mode). Cheap smoothing; reads as motion blur.
/// * `Motion` — motion-compensated interpolation (`minterpolate` in
///   `mci` mode). Genuinely synthesises in-between frames, which is
///   what makes a slow-motion clip look smooth instead of stuttery.
///   Very slow, and can smear on fast cuts.
#[derive(Deserialize, Default, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SpeedInterp {
    #[default]
    Drop,
    Blend,
    Motion,
}

/// What the Modify tool pads the short side with to make a square.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SquareFill {
    Black,
    White,
    /// Images only, and only the formats that can store it; the encoder
    /// treats it as black anywhere else.
    Transparent,
}

/// The parts of a clip the Modify tool keeps, as half-open frame ranges.
/// The exact source rate comes along so the sound can be cut at the same
/// points as the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct KeepFrames {
    pub ranges: Vec<(u64, u64)>,
    pub fps: f64,
}

impl KeepFrames {
    pub fn seconds(&self) -> f64 {
        self.ranges.iter().map(|(a, b)| b - a).sum::<u64>() as f64 / self.fps
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub format: Format,
    pub suffix: String,

    // video sizing / cropping
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub fps: Option<u32>,
    #[serde(default)]
    pub crop: Option<Crop>,
    /// What to do when `width` AND `height` are set but the source has a
    /// different shape. `None` / `true` fits it in the box and fills the
    /// rest with black bars. `false` treats the box as a limit instead: no
    /// bars, no enlarging, and the box turns on its side for portrait
    /// sources. Means nothing with only one size set.
    #[serde(default)]
    pub pad: Option<bool>,

    // gif-specific
    #[serde(default)]
    pub palette_colors: Option<u32>,
    #[serde(default)]
    pub dither: Option<Dither>,
    #[serde(default)]
    pub bayer_scale: Option<u32>,
    /// Loop behaviour of the output GIF. `None` means `Forever` — the
    /// only behaviour that existed before this field, so presets.json
    /// files written by older versions keep encoding identically.
    #[serde(default)]
    pub loop_mode: Option<GifLoopMode>,

    // mp4 / webm
    /// MP4 only. `None` means H.264, which is what every preset written
    /// before this field existed encodes to.
    #[serde(default)]
    pub video_codec: Option<VideoCodec>,
    /// Quality in the codec's own scale (H.264 / HEVC 0-51, AV1 and VP9
    /// 0-63, lower is better). `None` is the codec's usual default.
    #[serde(default)]
    pub crf: Option<u32>,
    #[serde(default)]
    pub preset_speed: Option<String>, // ultrafast..veryslow
    #[serde(default)]
    pub video_bitrate: Option<String>, // e.g. "2M"
    #[serde(default)]
    pub audio_bitrate: Option<String>, // e.g. "96k"
    #[serde(default)]
    pub use_cuda: Option<bool>,

    /// Audio-format only. `None` is treated as MP3.
    #[serde(default)]
    pub audio_codec: Option<AudioCodec>,

    // target maximum output size in MB (auto-adjusts quality/width)
    #[serde(default)]
    pub target_max_mb: Option<u32>,

    // ---- Image-format fields (only meaningful when format == Image) ----
    /// Which image encoder to use. Determines output extension and
    /// the meaning of `image_quality`. `None` is treated as PNG by the
    /// encoder, which keeps deserialisation tolerant of older
    /// presets.json files written before this field existed.
    #[serde(default)]
    pub image_codec: Option<ImageCodec>,
    /// Quality / compression level for the chosen image codec, in the
    /// codec's NATIVE scale (see `ImageCodec` doc for ranges). Storing
    /// in native form avoids silent re-interpretation if the user
    /// changes codec — the value either still makes sense in the new
    /// codec's range or gets clamped at encode time.
    #[serde(default)]
    pub image_quality: Option<u32>,
    /// Strip EXIF / GPS / camera-serial metadata from the output.
    /// On by default for shipped image presets — most "send this
    /// image" workflows want privacy-preserving output. Implemented
    /// via ffmpeg's `-map_metadata -1`.
    #[serde(default)]
    pub strip_metadata: Option<bool>,

    // ---- ProRes-format fields (only meaningful when format == ProRes) ----
    /// Quality tier. `None` is treated as 422 HQ by the encoder — the
    /// safe house default, and what a preset written before this field
    /// existed should behave as.
    #[serde(default)]
    pub prores_profile: Option<ProResProfile>,

    /// Desaturate to greyscale. Independent of format — works on both
    /// GIF and MP4 outputs. When true, adds `format=gray` to the filter
    /// chain (MP4 keeps `yuv420p` as pix_fmt, GIF palette is generated
    /// from the already-greyscale frames). Also reachable as a Tool
    /// (right-click → Greyscale) via `derive_grayscale_preset`.
    #[serde(default)]
    pub grayscale: Option<bool>,

    /// Burn in the current frame number in the top-left corner.
    /// Uses Windows' bundled Consolas font. Independent of format —
    /// runs on both GIF (pre-palettegen) and MP4 outputs. Will also
    /// be reachable via the planned Overlay tool's timecode option.
    #[serde(default)]
    pub timecode: Option<bool>,

    /// Aspect-ratio overlay boxes. Populated only by the Guides tool
    /// via `derive_guides_preset` — no user preset ever writes this,
    /// so it's `skip`-d on serialize to keep presets.json clean.
    #[serde(skip)]
    pub guides: Option<GuidesConfig>,

    /// Rich-overlay config (per-corner text, border, opacity, color,
    /// guides). Populated only by the Overlay tool via
    /// `derive_overlay_preset`. Skip on serialize — this is tool-only
    /// state that never belongs in presets.json.
    #[serde(skip)]
    pub overlay: Option<OverlayConfig>,

    /// Free-form crop rectangle in source pixels: (x, y, w, h).
    /// Populated only by the Modify tool via `derive_modify_preset`.
    /// `#[serde(skip)]` because no user preset ever stores one — the
    /// rect comes from the Modify dialog and lives only for the
    /// duration of an encode invocation.
    #[serde(skip)]
    pub crop_rect: Option<(u32, u32, u32, u32)>,
    /// Append `hflip` to the filter chain. Populated only by the
    /// Modify dialog. Skip-serialize for the same reason as crop_rect.
    #[serde(skip)]
    pub modify_flip_h: Option<bool>,
    /// Append `vflip` to the filter chain. Modify-dialog only.
    #[serde(skip)]
    pub modify_flip_v: Option<bool>,
    /// Append `reverse` to the video filter chain (and `areverse` to
    /// the audio side when the input has audio). Memory-hungry on
    /// long videos because ffmpeg buffers every frame; we let it run
    /// regardless and surface "this is taking a while" via the
    /// regular progress events. Modify-dialog only.
    #[serde(skip)]
    pub modify_reverse: Option<bool>,
    /// Drop the audio track from the output (`-an` in the MP4 branch,
    /// no-op for GIF/image which already have no audio). Modify-
    /// dialog only — surfaced as a "Remove audio" checkbox in the UI
    /// and hidden for image inputs.
    #[serde(skip)]
    pub modify_remove_audio: Option<bool>,
    /// Clockwise rotation in degrees. Only 0 / 90 / 180 / 270 are
    /// meaningful — anything else is ignored. Translates to one or
    /// two `transpose=` filters appended AFTER crop/scale but BEFORE
    /// flips/reverse, so flip toggles apply to the visually rotated
    /// frame (matches the user's mental model of "flip what I see").
    /// Modify-dialog only.
    #[serde(skip)]
    pub modify_rotate: Option<u32>,

    /// Keep only these frames, before anything else runs. The Modify
    /// dialog's trim and "cut out the middle" both end up here.
    #[serde(skip)]
    pub modify_keep: Option<KeepFrames>,
    /// Flip every colour to its opposite. Modify-dialog only.
    #[serde(skip)]
    pub modify_invert: Option<bool>,
    /// Pad the short side until the frame is square. Modify-dialog only.
    #[serde(skip)]
    pub modify_square: Option<SquareFill>,

    /// Trim the input to the half-open range [start, end) seconds
    /// before any other filters run. The fast path for a Modify trim
    /// that is one continuous range (see `apply_trim`). Translates to `-ss <start>` and
    /// `-to <end>` placed BEFORE `-i <input>` so ffmpeg input-seeks
    /// and stops decoding at `end` — much cheaper than filter-based
    /// `trim=` which would decode the whole clip and discard.
    ///
    /// Either field can be `None` independently: `None` start means
    /// "from clip beginning"; `None` end means "to clip end". When
    /// both are `None`, no trim args are emitted at all.
    ///
    /// Image inputs ignore these — there's nothing to trim on a
    /// single frame.
    #[serde(skip)]
    pub modify_trim_start_sec: Option<f64>,
    #[serde(skip)]
    pub modify_trim_end_sec: Option<f64>,

    /// Playback-speed multiplier. 1.0 (or `None`) leaves the clip
    /// alone, 2.0 makes it play twice as fast (half the duration),
    /// 0.5 halves the speed. Emitted as `setpts=(1/speed)*PTS` on the
    /// video side plus an `atempo` chain on the audio side, so audio
    /// keeps its pitch. Modify-dialog only.
    #[serde(skip)]
    pub modify_speed: Option<f32>,
    /// PERSISTED playback-speed multiplier — the preset editor's
    /// "Playback speed" dropdown (2× drops every other frame, etc.).
    /// Unlike `modify_speed` above (transient, Modify-dialog only,
    /// serde(skip)), this one saves with the preset. Feeds the same
    /// `setpts` + `fps` machinery in `build_filter_chain`; None or 1.0
    /// means "leave the clip's timing alone".
    #[serde(default)]
    pub speed: Option<f32>,
    /// What to do with the frames themselves once `modify_speed` has
    /// retimed them. Ignored when the speed is absent or 1.0.
    /// Modify-dialog only.
    #[serde(skip)]
    pub modify_interp: Option<SpeedInterp>,

    /// PNG / WebP / TIFF watermark to composite on top of the encoded
    /// video at full-clip resolution. Populated only by the Overlay
    /// tool when the user enables the "Add watermark" toggle and
    /// picks a file. When `Some`, the encode command switches from
    /// `-vf <chain>` to `-filter_complex <chain + overlay>` and pulls
    /// in the PNG as a second input. The opacity field is 0.0–1.0
    /// and is applied via `colorchannelmixer=aa=<op>` before the
    /// `overlay` composite.
    #[serde(skip)]
    pub watermark: Option<WatermarkSpec>,

    // icon (absolute path or empty to use default)
    #[serde(default)]
    pub icon: Option<String>,

    // order in SendTo / UI
    #[serde(default)]
    pub order: u32,
}

/// Every knob off, so the built-in and per-tool presets only have to spell
/// out what they set.
impl Default for Preset {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            format: Format::Mp4,
            suffix: String::new(),
            width: None,
            height: None,
            fps: None,
            crop: None,
            pad: None,
            palette_colors: None,
            dither: None,
            bayer_scale: None,
            loop_mode: None,
            video_codec: None,
            crf: None,
            preset_speed: None,
            video_bitrate: None,
            audio_bitrate: None,
            use_cuda: None,
            audio_codec: None,
            target_max_mb: None,
            image_codec: None,
            image_quality: None,
            strip_metadata: None,
            prores_profile: None,
            grayscale: None,
            timecode: None,
            guides: None,
            overlay: None,
            crop_rect: None,
            modify_flip_h: None,
            modify_flip_v: None,
            modify_reverse: None,
            modify_remove_audio: None,
            modify_rotate: None,
            modify_keep: None,
            modify_invert: None,
            modify_square: None,
            modify_trim_start_sec: None,
            modify_trim_end_sec: None,
            modify_speed: None,
            speed: None,
            modify_interp: None,
            watermark: None,
            icon: None,
            order: 0,
        }
    }
}

/// Watermark composition spec carried by `Preset.watermark`. Populated
/// by `derive_overlay_preset` when the Overlay tool's "Add watermark"
/// toggle is on and the user has selected a PNG. The encode dispatcher
/// reads `path` + `opacity` + the probed `clip_w`/`clip_h` to build a
/// `-filter_complex` chain that scales the PNG to the clip's exact
/// dimensions, applies the alpha multiplier, and composites at (0, 0).
///
/// Probing the clip dimensions up-front (rather than using ffmpeg's
/// `scale2ref` filter) means the filter graph is fully static — no
/// deprecation churn between ffmpeg releases, no surprises if the
/// user's bundled build doesn't include scale2ref.
#[derive(Clone, Debug)]
pub struct WatermarkSpec {
    pub path: String,
    /// 0.0–1.0. Multiplied into the watermark's alpha channel.
    pub opacity: f32,
    pub clip_w: u32,
    pub clip_h: u32,
}

/// In-memory config for the guides block inside Overlay — which
/// aspect-ratio boxes to draw and what opacity to use. Never serialized
/// into Preset (see `#[serde(skip)]` on `Preset.guides`); the on-disk
/// shape lives on the Overlay tool settings instead, which also fills
/// this struct at encode time.
#[derive(Clone, Debug)]
pub struct GuidesConfig {
    pub show_16_9: bool,
    pub show_9_16: bool,
    pub show_4_5: bool,
    /// ffmpeg-parseable color strings (e.g. "red", "0xff0000").
    /// `@alpha` is appended by the filter code from [`Self::opacity`].
    pub color_16_9: String,
    pub color_9_16: String,
    pub color_4_5: String,
    /// 0.0–1.0 alpha for both the drawbox outline and the ratio label.
    /// User-facing slider is 0–100; commands.rs divides by 100 before
    /// populating this.
    pub opacity: f32,
}

/// Per-corner overlay content. `None` means the corner stays blank.
/// `Custom` and `Custom2` are independent free-text slots so a user can
/// place, e.g., a shot code in one corner and a version tag in another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverlaySlotKind {
    None,
    Filename,
    Timecode,
    Custom,
    Custom2,
}

/// Runtime config for the Overlay tool. Built from `OverlayTool` settings
/// plus the current input file (filename resolves per-file). Never
/// serialized; reachable only through `derive_overlay_preset`.
#[derive(Clone, Debug)]
pub struct OverlayConfig {
    pub top_left: OverlaySlotKind,
    pub top_right: OverlaySlotKind,
    pub bottom_left: OverlaySlotKind,
    pub bottom_right: OverlaySlotKind,
    /// User-entered string used when any slot resolves to `Custom`.
    pub custom_text: String,
    /// Second independent custom-text slot for `Custom2`.
    pub custom_text_2: String,
    /// Filename (no extension) of the current input. Filled by the
    /// encode-time helper before the filter chain is built.
    pub filename: String,
    /// 0.0–1.0. Applied to drawtext `fontcolor@opacity`.
    pub opacity: f32,
    /// ffmpeg-compatible color string (e.g. `white`, `0xffffff`).
    pub color: String,
    /// When true, pad the frame with black bars top + bottom and draw
    /// corner text inside those bars instead of on top of the image.
    pub border: bool,
    /// When true, emit the corner drawtext + optional border. Gates the
    /// "metadata" half of the Overlay pane in the UI. When false, the
    /// overlay encode only draws the aspect-ratio guide boxes (if those
    /// are enabled inside [`Self::guides`]).
    pub metadata: bool,
    /// Font scale multiplier for corner text. 1.0 = the legacy default
    /// (fontsize=h/25). Margins and box border scale in lockstep so the
    /// overall layout stays visually balanced at any size.
    pub font_scale: f32,
    /// When true, include the Guides aspect-ratio boxes in the output.
    pub guides: GuidesConfig,
    /// "Add watermark" toggle from the Overlay tool settings.
    pub watermark_enabled: bool,
    /// Absolute path to the watermark PNG / WebP / TIFF. Empty when
    /// the user hasn't picked a file yet.
    pub watermark_path: String,
    /// 0.0–1.0. Applied to the watermark's alpha channel before
    /// the overlay composite step.
    pub watermark_opacity: f32,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Settings {
    #[serde(default)]
    pub ffmpeg_path: Option<String>,
    #[serde(default)]
    pub verbosity: Option<String>, // warning | info
    /// Whether to mirror the preset list into the user's SendTo folder.
    /// Off by default — the right-click "Offspring ►" submenu from the
    /// registry-based integration replaces the SendTo surface. Flip this
    /// on to get entries under "Send to" on top of that.
    #[serde(default)]
    pub sendto_enabled: Option<bool>,
    /// Whether the Windows 11 modern (top-level) right-click menu should
    /// carry Offspring. Registers an MSIX sparse package; handled by
    /// `integration::modern_menu`. Off by default.
    #[serde(default)]
    pub modern_menu_enabled: Option<bool>,
    /// When `true`, the modern menu shows TWO top-level entries
    /// ("Offspring Presets" + "Offspring Tools") instead of the
    /// default single "Offspring" entry that flat-lists everything.
    /// Mirrors what the classic-menu layout does (and uses the same
    /// labels). The shell-ext DLL reads this directly out of
    /// settings.json; flipping the toggle takes effect on the next
    /// flyout open without restarting Explorer. Off by default — the
    /// flat single-entry layout is what most users expect.
    #[serde(default)]
    pub modern_menu_split_layout: Option<bool>,
    /// macOS only. Tracks whether the user has seen the one-time
    /// onboarding hint that explains how to enable the Offspring
    /// entry under System Settings → Keyboard → Services. macOS
    /// hides newly-discovered service providers by default, so
    /// without this nudge the right-click flow looks broken on
    /// first launch. `None` / `Some(false)` triggers the hint;
    /// dismissing it (either button) flips this to `Some(true)`.
    #[serde(default)]
    pub seen_macos_services_hint: Option<bool>,
    /// Look for a new version once a week (see `update_notice`). On unless
    /// this is `Some(false)`. Studio ignores it.
    #[serde(default)]
    pub check_updates: Option<bool>,
    /// Extension tools (auto-detect sequences, merge multi-select, …).
    /// See `ToolsSettings` for the per-tool knobs. Absent / partial JSON
    /// falls back to `ToolsSettings::default()` so old settings files
    /// keep parsing.
    #[serde(default)]
    pub tools: ToolsSettings,
}

/// Aggregate of every per-tool config block. Keeping tools in their own
/// sub-object (rather than flat fields on `Settings`) means we can add or
/// remove tools without churning top-level field names, and the UI can
/// mirror the shape one-to-one.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ToolsSettings {
    #[serde(default = "SequenceTool::default")]
    pub sequence: SequenceTool,
    #[serde(default = "MergeTool::default")]
    pub merge: MergeTool,
    #[serde(default = "GrayscaleTool::default")]
    pub grayscale: GrayscaleTool,
    #[serde(default = "CompareTool::default")]
    pub compare: CompareTool,
    #[serde(default = "OverlayTool::default")]
    pub overlay: OverlayTool,
    #[serde(default = "TrimTool::default")]
    pub trim: TrimTool,
    #[serde(default = "InvertTool::default")]
    pub invert: InvertTool,
    #[serde(default = "MakeSquareTool::default")]
    pub make_square: MakeSquareTool,
    #[serde(default = "ModifyTool::default")]
    pub modify: ModifyTool,
}

impl Default for ToolsSettings {
    fn default() -> Self {
        Self {
            sequence: SequenceTool::default(),
            merge: MergeTool::default(),
            grayscale: GrayscaleTool::default(),
            compare: CompareTool::default(),
            overlay: OverlayTool::default(),
            trim: TrimTool::default(),
            invert: InvertTool::default(),
            make_square: MakeSquareTool::default(),
            modify: ModifyTool::default(),
        }
    }
}

/// Auto-detect image sequences on single-file right-click and encode the
/// whole sequence with the preset's FPS instead of a one-frame clip.
/// Enabled by default — the detection is conservative (images only, stem
/// must end in N+ zero-padded digits, and at least one sibling must match).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SequenceTool {
    pub enabled: bool,
    /// Minimum trailing zero-padded digit count that counts as a sequence.
    /// Four is the VFX/render-farm convention (`render_0001.png`) and
    /// filters out accidental matches like version tags (`r01`, `v02`).
    pub min_digits: u32,
    /// Fallback framerate used when the preset doesn't specify one.
    /// Float because VFX/broadcast rates (23.976, 29.97) are common; the
    /// image2 demuxer accepts them directly via `-framerate`. Presets
    /// that DO set `fps` win over this — it only kicks in for MP4
    /// presets that leave fps unset.
    #[serde(default = "default_sequence_fps")]
    pub default_fps: f32,
}

fn default_sequence_fps() -> f32 {
    24.0
}

impl Default for SequenceTool {
    fn default() -> Self {
        Self {
            enabled: true,
            min_digits: 4,
            default_fps: default_sequence_fps(),
        }
    }
}

/// Merge multiple selected videos into a single output via ffmpeg's
/// concat demuxer. Exposed as a single "Merge" entry inside the Offspring
/// modern-menu flyout (hidden on single-file selection). Output format +
/// settings are inherited from the first selected file — no preset
/// picker. On by default because a single toggle-able verb has a much
/// lower "where'd that come from?" cost than the per-preset sub-flyout
/// it replaces.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MergeTool {
    pub enabled: bool,
}

impl Default for MergeTool {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// One-shot greyscale conversion that inherits format + dimensions + fps
/// from the input. Appears as a single leaf entry in the modern menu and
/// as "Offspring Greyscale.lnk" in SendTo when the toggle is on. Users
/// who want a specific quality knob combined with greyscale should
/// instead set the per-preset `grayscale` field on a saved preset.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct GrayscaleTool {
    pub enabled: bool,
}

impl Default for GrayscaleTool {
    fn default() -> Self {
        Self { enabled: true }
    }
}

fn default_guides_16_9() -> bool { true }
fn default_guides_9_16() -> bool { true }
fn default_guides_4_5() -> bool { false }

fn default_color_16_9() -> String { "0xe5484d".into() }
fn default_color_9_16() -> String { "0x00c2d7".into() }
fn default_color_4_5() -> String { "0xf5d90a".into() }

/// Frame-accurate trim: strip N frames from the start and/or end of each
/// input. Exposed as a "Trim..." entry that opens a mini dialog asking
/// for two frame counts; per-file independent (each input gets the same
/// pair of values applied to ITS own timeline). Output keeps the source
/// format and inherits the same MP4/GIF baseline used by Greyscale and
/// Merge (CRF 23 / medium for MP4, 128-color bayer for GIF) — frame
/// boundaries forbid stream-copy, so we re-encode at a known-good
/// quality. Suffix `_trimmed`. On by default.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TrimTool {
    pub enabled: bool,
}

impl Default for TrimTool {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// "Modify..." multi-purpose dialog. Opens a mini window with a
/// preview of the selected file (scrubbable for native-codec videos,
/// single-frame fallback for exotic codecs, direct display for
/// images) and lets the user drag a crop rectangle, toggle flips,
/// reverse video, and optionally overwrite the source.
///
/// Same set of transforms is applied to every selected file. Output
/// keeps the source format and codec; the difference from the base
/// encode pipeline is only the filter chain (crop / hflip / vflip /
/// reverse / areverse).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ModifyTool {
    pub enabled: bool,
}

impl Default for ModifyTool {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// Color/alpha invert tool. Image-only — refuses video inputs with a
/// clear error. Uses ffmpeg's `negate` filter for the RGB invert; the
/// alpha channel is preserved untouched so a transparent PNG with
/// black opaque content comes out as the same shape rendered white.
///
/// `clamp` makes the output a strict 1-bit-per-channel result —
/// every channel (including alpha if present) gets thresholded to
/// either 0 or 255. Useful for cleaning up masks where the source
/// has anti-aliased edges or compression artifacts.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct InvertTool {
    pub enabled: bool,
    /// Threshold every channel to {0, 255} after inverting. Off by
    /// default — most users invert photos / soft masks where they
    /// want to preserve gradients. On is what you want for binary
    /// masks (alpha-channel masks, B/W layer masks).
    #[serde(default)]
    pub clamp: bool,
}

impl Default for InvertTool {
    fn default() -> Self {
        Self {
            enabled: true,
            clamp: false,
        }
    }
}

/// Make-Square tool. Pads the shorter edge of an image to match the
/// longer one, producing a square output. Image-only — refuses video
/// inputs.
///
/// `fill_mode` chooses what fills the new pixels:
///   * `Transparent` — `pad` with `black@0`. Forces the output codec
///     to one that supports alpha (PNG / WebP / AVIF). When the input
///     is JPEG (no alpha), we emit PNG instead.
///   * `EdgeColor` — sample the top-left pixel of the input via a
///     short ffmpeg probe and use that as the pad color. Output keeps
///     the input codec.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MakeSquareTool {
    pub enabled: bool,
    #[serde(default)]
    pub fill_mode: MakeSquareFillMode,
}

impl Default for MakeSquareTool {
    fn default() -> Self {
        Self {
            enabled: true,
            fill_mode: MakeSquareFillMode::Transparent,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MakeSquareFillMode {
    Transparent,
    EdgeColor,
}

impl Default for MakeSquareFillMode {
    fn default() -> Self {
        Self::Transparent
    }
}

/// Side-by-side A/B compare: stack N selected files horizontally into
/// one output. Heights are normalized to the first file so hstack
/// accepts them; framerate is normalized to the first file's too so
/// the streams stay in sync. Output format matches the first file.
/// Enabled by default — single-click review workflow, no config.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CompareTool {
    pub enabled: bool,
}

impl Default for CompareTool {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// Overlay tool: burns per-corner text (filename, timecode, or user
/// string), optional aspect-ratio guide boxes, and an optional solid
/// border onto each input. All four corners share the same color,
/// opacity, and custom-text fields so the UI stays compact.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct OverlayTool {
    pub enabled: bool,
    #[serde(default = "OverlaySlot::none")]
    pub top_left: OverlaySlot,
    #[serde(default = "OverlaySlot::none")]
    pub top_right: OverlaySlot,
    #[serde(default = "OverlaySlot::none")]
    pub bottom_left: OverlaySlot,
    #[serde(default = "OverlaySlot::none")]
    pub bottom_right: OverlaySlot,
    /// Shared text used by any corner whose slot is `Custom`.
    #[serde(default)]
    pub custom_text: String,
    /// Second independent text slot, wired to the `Custom 2…` dropdown
    /// option so one overlay can carry two arbitrary labels at once.
    #[serde(default)]
    pub custom_text_2: String,
    /// 0–100, UI scale. Converted to 0.0–1.0 before being baked into
    /// the `fontcolor@opacity` string.
    #[serde(default = "default_overlay_opacity")]
    pub opacity: u32,
    /// Overlay text color. Stored in ffmpeg-parseable form — the UI
    /// sends hex with the `#` stripped and an `0x` prefix applied.
    #[serde(default = "default_overlay_color")]
    pub color: String,
    /// Pad the clip on all four sides so corner text sits outside the
    /// image. The left/right strips are left blank by design — the user
    /// asked for equal borders for a clean frame.
    #[serde(default)]
    pub border: bool,
    /// Gate for the "metadata" half of the Overlay pane (corner text,
    /// text color/opacity, border). When off, the overlay encode only
    /// draws the aspect-ratio guides (if those are enabled). Defaults to
    /// true so existing installs keep showing corner text after upgrade.
    #[serde(default = "default_overlay_metadata")]
    pub metadata: bool,
    /// When true, also draw the Guides aspect-ratio boxes (see below).
    #[serde(default)]
    pub guides: bool,
    #[serde(default = "default_guides_16_9")]
    pub show_16_9: bool,
    #[serde(default = "default_guides_9_16")]
    pub show_9_16: bool,
    #[serde(default = "default_guides_4_5")]
    pub show_4_5: bool,
    #[serde(default = "default_color_16_9")]
    pub color_16_9: String,
    #[serde(default = "default_color_9_16")]
    pub color_9_16: String,
    #[serde(default = "default_color_4_5")]
    pub color_4_5: String,
    /// 0–100, UI scale. Applied only to the guide boxes (independent of
    /// the metadata opacity field, which controls corner text). Defaults
    /// to 90 — matches the old hard-coded `@0.9` behavior.
    #[serde(default = "default_overlay_opacity")]
    pub guides_opacity: u32,
    /// Font size as a percentage (50–200). 100 = legacy default.
    /// Margins + box border scale with it so proportions stay balanced.
    #[serde(default = "default_overlay_font_scale")]
    pub metadata_font_scale: u32,

    /// Gate for the third Overlay section: composite a user-provided
    /// PNG / WebP / TIFF over every frame, scaled to the clip's exact
    /// dimensions. Off by default; enabling it without picking a
    /// `watermark_path` is treated as still-off.
    #[serde(default)]
    pub watermark_enabled: bool,
    /// Absolute path to the watermark file. Empty / missing means
    /// "user hasn't chosen one"; the encode falls back to a no-op
    /// watermark step.
    #[serde(default)]
    pub watermark_path: String,
    /// 0–100 UI scale. Converted to 0.0–1.0 before being fed to
    /// `colorchannelmixer=aa=<f>` in the ffmpeg filter graph. Defaults
    /// to 100 (fully opaque) since users usually pick a PNG that has
    /// its own alpha baked in.
    #[serde(default = "default_watermark_opacity")]
    pub watermark_opacity: u32,
}

/// Settings-level shape of a single overlay slot. Parallel to
/// `OverlaySlotKind` but serde-friendly; the runtime `OverlayConfig`
/// dereferences this into a `OverlaySlotKind` before filter-building.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "lowercase")]
pub enum OverlaySlot {
    None,
    Filename,
    Timecode,
    Custom,
    Custom2,
}

impl OverlaySlot {
    fn none() -> Self {
        OverlaySlot::None
    }
    pub fn to_kind(&self) -> OverlaySlotKind {
        match self {
            OverlaySlot::None => OverlaySlotKind::None,
            OverlaySlot::Filename => OverlaySlotKind::Filename,
            OverlaySlot::Timecode => OverlaySlotKind::Timecode,
            OverlaySlot::Custom => OverlaySlotKind::Custom,
            OverlaySlot::Custom2 => OverlaySlotKind::Custom2,
        }
    }
}

fn default_overlay_opacity() -> u32 {
    90
}

fn default_overlay_color() -> String {
    "white".into()
}

fn default_overlay_metadata() -> bool {
    true
}

fn default_overlay_font_scale() -> u32 {
    100
}

fn default_watermark_opacity() -> u32 {
    100
}

impl Default for OverlayTool {
    fn default() -> Self {
        Self {
            enabled: false,
            top_left: OverlaySlot::Filename,
            top_right: OverlaySlot::None,
            bottom_left: OverlaySlot::None,
            bottom_right: OverlaySlot::Timecode,
            custom_text: String::new(),
            custom_text_2: String::new(),
            opacity: default_overlay_opacity(),
            color: default_overlay_color(),
            border: false,
            metadata: default_overlay_metadata(),
            guides: false,
            show_16_9: default_guides_16_9(),
            show_9_16: default_guides_9_16(),
            show_4_5: default_guides_4_5(),
            color_16_9: default_color_16_9(),
            color_9_16: default_color_9_16(),
            color_4_5: default_color_4_5(),
            guides_opacity: default_overlay_opacity(),
            metadata_font_scale: default_overlay_font_scale(),
            watermark_enabled: false,
            watermark_path: String::new(),
            watermark_opacity: default_watermark_opacity(),
        }
    }
}

/// Move a file we failed to parse out of the way, returning where it
/// went. Used before seeding defaults over a config file that exists
/// but doesn't deserialize: the user's data may be recoverable by hand
/// (one bad character, a truncated tail), and silently replacing it
/// with defaults destroys the only copy.
///
/// Best-effort by design — if the rename fails there is nothing useful
/// to do about it, and the caller still needs to carry on with defaults.
pub fn quarantine_unreadable(path: &std::path::Path) -> Option<std::path::PathBuf> {
    if !path.exists() {
        return None;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("json")
        .to_string();
    let backup = path.with_extension(format!("corrupt-{stamp}.{ext}"));
    match std::fs::rename(path, &backup) {
        Ok(()) => Some(backup),
        Err(_) => None,
    }
}

pub fn load_presets() -> Result<Vec<Preset>> {
    let path = paths::presets_path()?;
    if !path.exists() {
        return Ok(crate::defaults::default_presets());
    }
    let raw = std::fs::read_to_string(&path)
        .with_context(|| format!("reading {}", path.display()))?;
    let presets: Vec<Preset> = serde_json::from_str(&raw)
        .with_context(|| format!("parsing {}", path.display()))?;
    Ok(presets)
}

/// Write `json` to `path` without ever leaving a truncated file behind.
///
/// `std::fs::write` opens with `O_TRUNC`: the old contents are gone the
/// instant the call starts, and anything that interrupts the write —
/// a crash, a power cut, a full disk — leaves an empty or half-written
/// file where the user's entire preset list used to be. There is no
/// backup to fall back on.
///
/// Writing a sibling temp file and renaming over the target instead
/// makes the swap atomic from every observer's point of view. That
/// matters twice over here: the shell-extension DLL reads these same
/// files from inside Explorer while the app is running, and with a
/// truncating write it could sample a partial file and render an empty
/// Offspring flyout.
///
/// The temp file is a sibling (not `%TEMP%`) so the rename stays within
/// one filesystem, which is what keeps it atomic.
pub fn write_json_atomic(path: &std::path::Path, json: &str) -> Result<()> {
    use std::io::Write as _;

    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("creating {}", dir.display()))?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));

    // Scoped so the handle is closed before the rename — Windows
    // refuses to rename a file that still has an open handle.
    {
        let mut f = std::fs::File::create(&tmp)
            .with_context(|| format!("creating {}", tmp.display()))?;
        f.write_all(json.as_bytes())
            .with_context(|| format!("writing {}", tmp.display()))?;
        // Force the bytes out before the rename publishes the file, so a
        // crash can't leave the directory entry pointing at empty data.
        f.sync_all()
            .with_context(|| format!("flushing {}", tmp.display()))?;
    }

    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("replacing {}", path.display()));
    }
    Ok(())
}

pub fn save_presets(presets: &[Preset]) -> Result<()> {
    let path = paths::presets_path()?;
    let json = serde_json::to_string_pretty(presets)?;
    write_json_atomic(&path, &json)
}

pub fn load_settings() -> Result<Settings> {
    let path = paths::settings_path()?;
    if !path.exists() {
        return Ok(Settings::default());
    }
    let raw = std::fs::read_to_string(&path)?;
    let s: Settings = serde_json::from_str(&raw)?;
    Ok(s)
}

pub fn save_settings(s: &Settings) -> Result<()> {
    let path = paths::settings_path()?;
    let json = serde_json::to_string_pretty(s)?;
    write_json_atomic(&path, &json)
}

pub fn load_custom_last() -> Result<Preset> {
    let path = paths::custom_last_path()?;
    if !path.exists() {
        return Ok(crate::defaults::default_custom());
    }
    let raw = std::fs::read_to_string(&path)?;
    // Only a convenience, so a damaged file means starting from the
    // defaults. As an error it left the Custom dialog on "Loading…".
    Ok(serde_json::from_str(&raw).unwrap_or_else(|_| crate::defaults::default_custom()))
}

pub fn save_custom_last(p: &Preset) -> Result<()> {
    let path = paths::custom_last_path()?;
    let json = serde_json::to_string_pretty(p)?;
    write_json_atomic(&path, &json)
}

/// Someone updating from 0.5.5 brings the files it wrote. The fixtures are
/// what a fresh 0.5.5 install saves.
#[cfg(test)]
mod upgrade_tests {
    use super::*;
    use serde_json::Value;

    const PRESETS: &str = include_str!("../testdata/presets-0.5.5.json");
    const SETTINGS: &str = include_str!("../testdata/settings-0.5.5.json");

    /// Everything in `old` that `new` lost or changed, as paths.
    fn lost(old: &Value, new: &Value, at: &str, out: &mut Vec<String>) {
        match (old, new) {
            (Value::Object(old), Value::Object(new)) => {
                for (key, value) in old {
                    let at = format!("{at}/{key}");
                    match new.get(key) {
                        Some(now) => lost(value, now, &at, out),
                        // Nothing was set, so nothing is lost.
                        None if value.is_null() => {}
                        None => out.push(at),
                    }
                }
            }
            (Value::Array(old), Value::Array(new)) if old.len() == new.len() => {
                for (i, (old, new)) in old.iter().zip(new).enumerate() {
                    lost(old, new, &format!("{at}/{i}"), out);
                }
            }
            _ if old == new => {}
            _ => out.push(at.to_string()),
        }
    }

    fn check(presets: &str, settings: &str) {
        let loaded: Vec<Preset> = serde_json::from_str(presets).expect("presets still load");
        let (old, new) = (serde_json::from_str(presets).unwrap(), serde_json::to_value(&loaded).unwrap());
        let mut out = Vec::new();
        lost(&old, &new, "", &mut out);
        assert!(out.is_empty(), "presets changed: {out:?}");

        let loaded: Settings = serde_json::from_str(settings).expect("settings still load");
        let (old, new) = (serde_json::from_str(settings).unwrap(), serde_json::to_value(&loaded).unwrap());
        lost(&old, &new, "", &mut out);
        // Trim is part of Modify now, and colours are always managed.
        out.retain(|p| p != "/tools/trim" && p != "/color_management");
        assert!(out.is_empty(), "settings changed: {out:?}");
    }

    #[test]
    fn a_0_5_5_profile_survives_the_update() {
        check(PRESETS, SETTINGS);
    }

    #[test]
    fn so_does_a_customised_one() {
        let presets = PRESETS.replacen("\"enabled\": true", "\"enabled\": false", 2);
        let settings = SETTINGS
            .replace("\"enabled\": true", "\"enabled\": false")
            .replace("\"modern_menu_enabled\": null", "\"modern_menu_enabled\": true")
            .replace("\"color_management\": null", "\"color_management\": true")
            .replace("\"min_digits\": 4", "\"min_digits\": 3");
        assert_ne!(settings, SETTINGS);
        check(&presets, &settings);
    }
}
