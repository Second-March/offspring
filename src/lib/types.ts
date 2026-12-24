export type Format = "gif" | "mp4" | "webm" | "image" | "prores" | "audio";
export type Crop = "16:9" | "9:16" | "1:1" | "4:3";
export type Dither = "bayer" | "floydsteinberg" | "sierra2" | "sierra24a" | "none";

/** GIF playback behaviour. "forever" loops endlessly (the default and
 *  the only pre-existing behaviour), "once" plays a single time and
 *  holds the last frame, "pingpong" appends a reversed copy so the clip
 *  plays forward-then-backward forever (roughly doubles file size). */
export type GifLoopMode = "forever" | "once" | "pingpong";

/** Encoder for `format=image` presets. Each codec defines its own
 *  scale for `image_quality` — see the Rust side `ImageCodec` enum
 *  for ranges. The UI's quality field re-labels and re-bounds itself
 *  based on this value. */
export type ImageCodec = "png" | "jpeg" | "webp" | "avif";

/** ProRes quality tier for `format=prores`. Listed lowest → highest.
 *  Only the 4444 tiers carry an alpha channel; the backend picks
 *  `yuva444p10le` over `yuv444p10le` automatically when the source
 *  actually has one. */
export type ProResProfile = "proxy" | "lt" | "422" | "hq" | "4444" | "4444xq";

/** Video codec for `format=mp4`. WebM is always VP9. Each has its own CRF
 *  scale: 0-51 for H.264 and HEVC, 0-63 for AV1 and VP9. */
export type VideoCodec = "h264" | "hevc" | "av1";

/** Encoder for `format=audio`. The first two are lossy and use
 *  `audio_bitrate`. */
export type AudioCodec = "mp3" | "m4a" | "wav" | "flac";

export interface Preset {
  id: string;
  name: string;
  enabled: boolean;
  format: Format;
  suffix: string;
  width?: number | null;
  height?: number | null;
  fps?: number | null;
  crop?: Crop | null;
  /** Only matters with both width and height set. Null / true fits the
   *  picture in that box and fills the rest with black bars; false treats
   *  the box as a limit: no bars, no enlarging, and turned on its side for
   *  portrait sources. */
  pad?: boolean | null;
  palette_colors?: number | null;
  dither?: Dither | null;
  bayer_scale?: number | null;
  /** GIF-format only. Null is treated as "forever" by the encoder. */
  loop_mode?: GifLoopMode | null;
  /** MP4-format only. Null is treated as "h264". */
  video_codec?: VideoCodec | null;
  /** In the codec's own scale. Null is the codec's default. */
  crf?: number | null;
  preset_speed?: string | null;
  video_bitrate?: string | null;
  audio_bitrate?: string | null;
  use_cuda?: boolean | null;
  /** Audio-format only. Null is treated as "mp3". */
  audio_codec?: AudioCodec | null;
  target_max_mb?: number | null;
  /** Image-format only. PNG / JPEG / WebP / AVIF. */
  image_codec?: ImageCodec | null;
  /** Image-format only. Quality / compression level in the codec's
   *  native scale (PNG: 0-9, JPEG: 1-100, WebP: 0-100, AVIF: 0-63). */
  image_quality?: number | null;
  /** Image-format only. Strip EXIF / GPS / camera-serial metadata
   *  via ffmpeg's `-map_metadata -1`. On for shipped image presets. */
  strip_metadata?: boolean | null;
  /** ProRes-format only. Quality tier. Null is treated as "hq"
   *  (422 HQ) by the encoder. */
  prores_profile?: ProResProfile | null;
  /** Desaturate the output to greyscale. Independent of format — works
   *  on both GIF and MP4. Also reachable as a standalone Tool. */
  grayscale?: boolean | null;
  /** Burn in the current frame number in the top-left corner using
   *  Consolas. Independent of format. Also available as an Overlay
   *  feature when that tool lands. */
  timecode?: boolean | null;
  /** Persisted playback-speed multiplier (the preset editor's
   *  "Playback speed" dropdown). 2 plays the clip twice as fast by
   *  dropping frames; null/1 leaves timing alone. Clamped 0.1–10 by
   *  the encoder. */
  speed?: number | null;
  icon?: string | null;
  order: number;
}

export interface Settings {
  ffmpeg_path?: string | null;
  verbosity?: string | null;
  /** Mirror presets into the user's Windows SendTo folder. Off by default
   *  — the registry right-click menu covers the same use-case and is more
   *  discoverable on Windows 11. */
  sendto_enabled?: boolean | null;
  /** Surface Offspring in the Windows 11 _top-level_ right-click menu via
   *  an MSIX sparse package. Off by default. */
  modern_menu_enabled?: boolean | null;
  /** When `true`, the Win11 modern menu shows TWO top-level entries
   *  ("Offspring Presets" + "Offspring Tools") instead of the default
   *  single unified "Offspring" entry. Mirrors what the classic menu
   *  already does. Off by default. The shell-ext DLL reads this at
   *  flyout-open time; toggling takes effect immediately without an
   *  Explorer restart. */
  modern_menu_split_layout?: boolean | null;
  /** macOS only. Tracks whether the user has dismissed the one-time
   *  hint that explains how to enable the Offspring entry under
   *  System Settings → Keyboard → Services. macOS hides newly-
   *  discovered service providers by default, so without this nudge
   *  the right-click flow looks broken on first launch. */
  seen_macos_services_hint?: boolean | null;
  /** Look for a new version once a week, while converting. On unless this
   *  is `false`. Studio ignores it. */
  check_updates?: boolean | null;
  /** Extension tools: auto-sequence detection, merge, etc. Always present
   *  — Rust fills in defaults for missing fields when loading old settings. */
  tools?: ToolsSettings;
}

export interface ToolsSettings {
  sequence: SequenceTool;
  merge: MergeTool;
  grayscale: GrayscaleTool;
  compare: CompareTool;
  overlay: OverlayTool;
  invert: InvertTool;
  make_square: MakeSquareTool;
  modify: ModifyTool;
}

/** "Modify..." multi-purpose dialog: crop / flip / reverse /
 *  overwrite. UI lives in /modify; this tool entry just gates
 *  whether it appears in the right-click flyout. */
export interface ModifyTool {
  enabled: boolean;
}

/** Image color invert with optional 0/255 clamp on every channel
 *  (including alpha). Off-by-default clamp preserves gradients;
 *  on-clamp produces a strict 1-bit-per-channel output for
 *  cleaning up masks. */
export interface InvertTool {
  enabled: boolean;
  clamp: boolean;
}

export type MakeSquareFillMode = "transparent" | "edge_color";

/** Pad shorter edge of an image to match the longer one.
 *  `fill_mode=transparent` forces output to PNG when input is JPEG
 *  so the alpha channel survives. `edge_color` samples the top-left
 *  pixel and pads with that. */
export interface MakeSquareTool {
  enabled: boolean;
  fill_mode: MakeSquareFillMode;
}

export interface SequenceTool {
  /** On by default. When enabled, right-clicking a numbered image frame
   *  auto-expands to the full sequence before encoding. */
  enabled: boolean;
  /** Minimum zero-padded digit count that counts as a sequence. Default 4
   *  — matches VFX convention (render_0001.png) and filters out version
   *  tags like r01 / v02. */
  min_digits: number;
  /** Fallback framerate used when the preset doesn't specify one. VFX /
   *  broadcast rates (23.976, 29.97) are allowed. Preset.fps wins over
   *  this when set — only MP4 presets that leave fps unset fall back. */
  default_fps: number;
}

export interface MergeTool {
  /** On by default. Shows a "Merge" leaf entry in the Windows 11
   *  modern right-click menu for multi-file selections. */
  enabled: boolean;
}

export interface GrayscaleTool {
  /** On by default. Shows a "Greyscale" leaf entry that converts each
   *  selected file to a greyscale copy, preserving its format, size
   *  and fps. */
  enabled: boolean;
}

export type OverlaySlot = "none" | "filename" | "timecode" | "custom" | "custom2";

export interface CompareTool {
  /** On by default. Shows a "Compare" leaf entry that hstacks all
   *  selected files into a single side-by-side output for A/B review.
   *  Only appears when ≥2 files are selected. */
  enabled: boolean;
}

export interface OverlayTool {
  /** Off by default — niche workflow. Per-file encode that burns
   *  corner text + optional border + optional aspect-ratio guides. */
  enabled: boolean;
  top_left: OverlaySlot;
  top_right: OverlaySlot;
  bottom_left: OverlaySlot;
  bottom_right: OverlaySlot;
  /** Shared text used by any corner whose slot is "custom". */
  custom_text: string;
  /** Second independent text slot, paired with the "custom2" dropdown
   *  option so one overlay can carry two arbitrary labels at once. */
  custom_text_2: string;
  /** 0–100 UI opacity. Mapped to 0.0–1.0 inside the ffmpeg filter. */
  opacity: number;
  /** ffmpeg-parseable color (e.g. "white", "0xffcc00"). The UI sends
   *  hex-ish strings with a leading "0x". */
  color: string;
  /** Pad the clip with equal black bars on all four sides so corner
   *  text sits in the border instead of on top of the image. */
  border: boolean;
  /** "Add metadata" toggle: when false, corner text + border + the
   *  color/opacity controls they depend on do nothing — only the
   *  Guides half of the pane is emitted. */
  metadata: boolean;
  /** "Add guides" toggle. When true, draw the aspect-ratio guide
   *  boxes on top of the clip (the per-ratio show_* booleans pick
   *  which boxes). When false, no guide boxes are drawn regardless. */
  guides: boolean;
  show_16_9: boolean;
  show_9_16: boolean;
  show_4_5: boolean;
  color_16_9: string;
  color_9_16: string;
  color_4_5: string;
  /** 0–100 UI opacity applied to the guide boxes (separate from
   *  the corner-text opacity above). Defaults to 90. */
  guides_opacity: number;
  /** Font size as a percentage (50–200, default 100). Scales the
   *  corner text, its margin from the frame edge, and the box-border
   *  width together so layout stays balanced. */
  metadata_font_scale: number;
  /** "Add watermark" toggle. When on (and a path is set), the encode
   *  composites a PNG / WebP / TIFF over every frame, scaled to the
   *  clip's exact dimensions. Independent of the metadata + guides
   *  toggles — any combination is valid. */
  watermark_enabled: boolean;
  /** Absolute path to the watermark file. Empty string means no file
   *  picked; backend treats that the same as `enabled === false`. */
  watermark_path: string;
  /** 0–100 UI opacity. Multiplied into the watermark's alpha channel
   *  before the overlay composite step. */
  watermark_opacity: number;
}

export interface FfmpegStatus {
  found: boolean;
  path: string | null;
  /** Human-readable reason when `found` is false — typically the
   *  message from the failed `resolve_ffmpeg` call. The Settings
   *  pane shows this so users see exactly why their configured
   *  path was rejected ("isn't named ffmpeg.exe", "doesn't point
   *  at a file", etc.) instead of a generic "not found". */
  error?: string | null;
  /** True when the resolved binary is the copy Offspring downloaded and
   *  manages itself — the only case where "Update FFmpeg" changes what
   *  actually runs. A custom path or a PATH pickup keeps winning over
   *  anything we download, so the UI points those users at their own
   *  build instead. */
  managed?: boolean;
  /** False when the resolved build has no dav1d decoder — the gyan.dev
   *  build Offspring installed through 0.5.x. Those copies can't decode
   *  AV1 files carrying a reserved level. */
  has_dav1d?: boolean;
}

/** What a job window was opened to do. */
export interface PendingJob {
  files: string[];
  /** Set when a saved preset was picked from the menu. */
  preset_id: string | null;
  /** Set once the Custom dialog has been confirmed. */
  custom_preset: Preset | null;
  /** Set for tools that run straight away, without a dialog. */
  tool: "merge" | "greyscale" | "compare" | "overlay" | "invert" | "make-square" | "modify" | null;
}

/** What the Modify dialog needs to know about a file up front. */
export interface MediaInfo {
  width: number;
  height: number;
  is_image: boolean;
  has_audio: boolean;
  fps: number;
  /** 0 for images, and when the frames can't be counted. */
  frames: number;
}

/** How frames are made up when the speed changes: repeat or drop them,
 *  cross-fade neighbours, or synthesise new ones (slow). */
export type SpeedInterp = "drop" | "blend" | "motion";
export type SquareFill = "black" | "white" | "transparent";

/** Everything the Modify dialog can ask for. Mirrors `ModifySpec` in
 *  ffmpeg.rs. */
export interface ModifySpec {
  /** x, y, width, height in source pixels. */
  crop_rect: [number, number, number, number] | null;
  flip_h: boolean;
  flip_v: boolean;
  /** Clockwise degrees. */
  rotate: 0 | 90 | 180 | 270;
  grayscale: boolean;
  invert: boolean;
  square: SquareFill | null;
  /** Frames to take off the front and the back of every file. */
  trim_start: number;
  trim_end: number;
  /** Frames to cut out of the middle, both ends included. */
  cut: [number, number] | null;
  speed: number | null;
  interp: SpeedInterp;
  reverse: boolean;
  remove_audio: boolean;
  overwrite: boolean;
}

export interface ProgressEvent {
  file_index: number;
  total_files: number;
  input: string;
  /** "warning" is about an output that was still written, e.g. missing
   *  sequence frames or a size target that couldn't be met. */
  stage: "palette" | "encode" | "warning" | "done" | "error";
  percent: number | null;
  message: string | null;
}

export interface UpdateInfo {
  /** Running version, e.g. "0.2.0". */
  current: string;
  /** Latest published version, or "" if the check couldn't resolve one. */
  latest: string;
  /** True iff `latest` is strictly greater than `current`. */
  update_available: boolean;
  /** GitHub release page. Opened in the default browser on click. */
  html_url: string;
  /** Direct .exe download URL, or "" if no matching asset was found. */
  installer_url: string;
  /** GitHub release body — the markdown the maintainer pasted into
   *  `gh release create --notes`. Rendered as plain text with
   *  preserved newlines in the Settings pane under the "Check for
   *  updates" button so the user can read what's new before
   *  deciding to download. Empty when the check failed or the
   *  release has no body. */
  release_notes: string;
}
