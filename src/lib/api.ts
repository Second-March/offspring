import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type {
  FfmpegStatus,
  MediaInfo,
  ModifySpec,
  PendingJob,
  Preset,
  ProgressEvent,
  Settings,
  UpdateInfo,
} from "./types";

export const listPresets = () => invoke<Preset[]>("list_presets");
/** Full save: writes presets.json AND rewrites shell integration
 *  (registry right-click entries + SendTo shortcuts). Heavy — use on
 *  deliberate flush points (window close), not per-edit. */
export const savePresets = (presets: Preset[]) => invoke<void>("save_presets", { presetsIn: presets });
/** Cheap save: writes presets.json only. The auto-save path — pair with
 *  a debounced syncIntegrations() so shortcuts catch up afterwards. */
export const savePresetsJson = (presets: Preset[]) => invoke<void>("save_presets_json", { presetsIn: presets });
export const resetPresetsToDefaults = () => invoke<Preset[]>("reset_presets_to_defaults");

export const getSettings = () => invoke<Settings>("get_settings");
export const saveSettings = (settings: Settings) => invoke<void>("save_settings", { settings });

export const ffmpegStatus = () => invoke<FfmpegStatus>("ffmpeg_status");

/** Start the in-app FFmpeg download. Progress arrives on `ffmpeg-download`.
 * The Rust side returns as soon as the worker thread is spawned. */
export const downloadFfmpeg = () => invoke<void>("download_ffmpeg");

export type FfmpegDownloadEvent = {
  /** "downloading" | "extracting" | "done" | "error" */
  phase: string;
  percent: number | null;
  message: string | null;
};

export function onFfmpegDownload(
  fn: (ev: FfmpegDownloadEvent) => void,
): Promise<UnlistenFn> {
  return listen<FfmpegDownloadEvent>("ffmpeg-download", (e) => fn(e.payload));
}

export const getCustomLast = () => invoke<Preset>("get_custom_last");
export const saveCustomLast = (preset: Preset) => invoke<void>("save_custom_last", { preset });

export const syncIntegrations = () => invoke<void>("sync_integrations");
export const restartExplorer = () => invoke<void>("restart_explorer");
/** Manual setup path for the Win11 modern right-click menu. Registers
 *  the MSIX package(s) for the active split-layout setting. Surfaced via a Settings button so
 *  users who opted out at install time, or who are a second user on
 *  a shared PC, can opt in without re-running the installer. */
export const setupModernMenu = () => invoke<void>("setup_modern_menu");

/** Returns the build variant the Rust side was compiled as.
 *  "standard" → full app with FFmpeg downloader, in-app updater, and
 *  the Win11 modern-menu MSIX integration.
 *  "studio" → cert-free, no-outbound-network variant. The frontend
 *  hides the buttons that would call into compiled-out code paths
 *  (Download FFmpeg, Check for updates, Reinstall modern menu). */
export const getBuildVariant = () => invoke<"standard" | "studio">("get_build_variant");

/** Returns the OS the binary is running on. Lets the frontend
 *  conditionally hide platform-specific UI — e.g. NVIDIA NVENC
 *  toggle hidden on macOS, since Mac falls back to libx264 regardless. */
export const getPlatform = () => invoke<"windows" | "macos" | "linux">("get_platform");

/** macOS Services picker: run a chosen preset on the pasted files. */
export const pickRunPreset = (files: string[], preset_id: string) =>
  invoke<void>("pick_run_preset", { files, presetId: preset_id });

/** macOS Services picker: run the chosen tool on the pasted files.
 *
 *  "modify" opens a dialog window; "compare" opens the grid
 *  dialog for 3+ files and encodes directly for exactly 2; the rest
 *  encode directly and open the progress window. Must stay in sync
 *  with the `match tool.as_str()` arms in `commands.rs::pick_run_tool`
 *  — anything else comes back as an "unknown tool" error. */
export type PickTool =
  | "grayscale"
  | "overlay"
  | "merge"
  | "compare"
  | "invert"
  | "make_square"
  | "modify";

/** Open (or focus) the settings window. */
export const openMainWindow = () => invoke<void>("show_main_window");

export const pickRunTool = (files: string[], tool: PickTool) =>
  invoke<void>("pick_run_tool", { files, tool });
export const openDataFolder = () => invoke<void>("open_data_folder");
/** Open `%LOCALAPPDATA%\Offspring` in Explorer with `debug.log`
 *  selected (or just the directory when the log doesn't exist yet). */
export const openLogFolder = () => invoke<void>("open_log_folder");

/** Hand off an http(s) URL to the user's default browser (via the
 *  Windows shell). Replaces `@tauri-apps/plugin-opener`'s `openUrl`
 *  for our brand-link click — the JS path was failing silently in
 *  WebView2. The Rust side rejects non-http(s) schemes. */
export const openExternalUrl = (url: string) =>
  invoke<void>("open_external_url", { url });

/** Abort THIS window's encode. The next ~1s poll tick in
 *  `run_with_progress` kills the ffmpeg child + deletes the partial
 *  output file; encodes in other windows carry on. Safe to call when no
 *  encode is running. */
export const cancelEncode = () => invoke<void>("cancel_encode");

/** macOS-only: probe whether the user has ticked Offspring's entry in
 *  System Settings → Keyboard → Services. Returns `false` on every
 *  other platform. Used by the first-launch hint to keep the dialog
 *  open until the user has actually enabled the service, and by the
 *  Settings card to surface enable status. */
export const isMacosServiceEnabled = () =>
  invoke<boolean>("is_macos_service_enabled");


/** Open a native file picker filtered to alpha-capable image formats
 *  and return the chosen path. `null` means the user cancelled.
 *  Used by the Overlay tool's "Add watermark" toggle. */
export const pickWatermarkFile = () => invoke<string | null>("pick_watermark_file");

export const encode = (files: string[], preset: Preset) =>
  invoke<void>("encode", { files, preset });

/** Merge-mode encode: concatenate `files` (already in desired order)
 *  into a single output. Format + encode settings are derived from the
 *  first file by the Rust side — no preset arg. Progress events flow
 *  through the same `encode-progress` channel; file_index and
 *  total_files are both 1 since a merge is one logical encode. */
export const encodeMerge = (files: string[]) =>
  invoke<void>("encode_merge", { files });

/** Greyscale-mode encode: desaturates each file to its own
 *  format-matched greyscale copy. No preset arg — settings are derived
 *  per-file by the Rust side. */
export const encodeGrayscale = (files: string[]) =>
  invoke<void>("encode_grayscale", { files });

/** A/B Compare: stack N inputs horizontally into one output video for
 *  visual comparison. Output is named `<first-stem>_compare.<ext>`. */
export const encodeCompare = (files: string[]) =>
  invoke<void>("encode_compare", { files });

/** Compare-grid encode: arrange 3+ clips into a `cols`-wide grid.
 *  Layout = "grid" preserves each clip's aspect (pads with black);
 *  layout = "mosaic" scales + crops to fill cells completely. */
export const encodeCompareGrid = (files: string[], cols: number, layout: "grid" | "mosaic") =>
  invoke<void>("encode_compare_grid", { files, cols, layout });

/** Overlay encode: per-file burn-in of corner text + optional border
 *  + optional aspect guides. All config comes from settings.tools.overlay. */
export const encodeOverlay = (files: string[]) =>
  invoke<void>("encode_overlay", { files });

/** Invert tool: per-image color invert. Image-only — the backend
 *  refuses video inputs with a clear error. The clamp setting comes
 *  from `settings.tools.invert.clamp` server-side, no arg needed. */
export const encodeInvert = (files: string[]) =>
  invoke<void>("encode_invert", { files });

/** Make Square tool: pad shorter edge of each image to match the
 *  longer one. Image-only. Fill mode comes from
 *  `settings.tools.make_square.fill_mode` server-side. */
export const encodeMakeSquare = (files: string[]) =>
  invoke<void>("encode_make_square", { files });

/** Run the Modify tool on every file, with the changes last passed to
 *  `prepareModify` from this window. */
export const encodeModify = (files: string[]) => invoke<void>("encode_modify", { files });

/** Keep the Modify dialog's choices with this window, ahead of it turning
 *  into the progress toast. */
export const prepareModify = (spec: ModifySpec) => invoke<void>("prepare_modify", { spec });

/** Shrink this dialog into the progress toast. Call before going to
 *  /progress/. */
export const becomeToast = () => invoke<void>("become_toast");

/** Size, length and streams of a file; null when it can't be read. */
export const mediaInfo = (path: string) => invoke<MediaInfo | null>("media_info", { path });

/** One frame of a file as a JPEG, for formats the webview can't show.
 *  Returns its path. */
export const extractPreviewFrame = (path: string, timeSeconds: number) =>
  invoke<string>("extract_preview_frame", { path, timeSeconds });

/** A small copy of a video the webview can't play (ProRes, GIF, MKV…),
 *  frame for frame. Returns its path; progress arrives on
 *  `onPreviewProgress`. */
export const makePreviewClip = (path: string) => invoke<string>("make_preview_clip", { path });

export function onPreviewProgress(fn: (fraction: number) => void): Promise<UnlistenFn> {
  return getCurrentWebviewWindow().listen<number>("preview-progress", (e) => fn(e.payload));
}

/** Save one frame beside the video. Returns the new file's name. */
export const saveFrame = (path: string, frame: number, format: "png" | "jpeg") =>
  invoke<string>("save_frame", { path, frame, format });

/** The files and action this window was opened for. The backend keeps one
 *  job per window, and it survives the dialogs navigating themselves to
 *  /progress/. */
export const getPendingJob = () => invoke<PendingJob>("get_pending_job");

/** Attach the Custom dialog's settings to this window's job, ahead of
 *  navigating its own webview to /progress/. Does NOT open a second
 *  window. */
export const prepareCustomEncode = (preset: Preset) =>
  invoke<void>("prepare_custom_encode", { preset });

// Progress is addressed to the window running the job. The plain
// `listen` would also receive every other window's, so a second encode
// finishing first used to mark this one as done and close it.
export function onProgress(fn: (ev: ProgressEvent) => void): Promise<UnlistenFn> {
  return getCurrentWebviewWindow().listen<ProgressEvent>("encode-progress", (e) => fn(e.payload));
}

export function onFinished(fn: (total: number) => void): Promise<UnlistenFn> {
  return getCurrentWebviewWindow().listen<number>("encode-finished", (e) => fn(e.payload));
}

/** Hit the GitHub Releases API and report whether a newer version exists.
 * Never throws — network errors collapse to `update_available: false`. */
export const checkForUpdates = () => invoke<UpdateInfo>("check_for_updates");

/** The update the weekly check already found, if there is one. Reads a local
 *  file, never the network. Studio doesn't have it, hence the catch. */
export const getUpdateNotice = () =>
  invoke<UpdateInfo | null>("get_update_notice").catch(() => null);

/** The weekly check, running beside a conversion, found or withdrew one. */
export const onUpdateNotice = (fn: (info: UpdateInfo | null) => void): Promise<UnlistenFn> =>
  listen<UpdateInfo | null>("update-notice", (e) => fn(e.payload));

/** "Update available" was picked from the right-click menu while the main
 *  window was already open. */
export const onShowUpdate = (fn: () => void): Promise<UnlistenFn> =>
  listen("show-update", () => fn());

/** Return the installed Offspring version (`CARGO_PKG_VERSION`) WITHOUT
 *  making any network call. The Settings page uses this to fill the
 *  "Current version: …" line on launch. */
export const getAppVersion = () => invoke<string>("get_app_version");

/** Kick off a background download of the installer for `version` from
 * `installerUrl`. Progress arrives on `update-download`. Resolves as soon
 * as the worker thread is spawned — observe `onUpdateDownload` for
 * completion. */
export const downloadUpdate = (version: string, installerUrl: string) =>
  invoke<void>("download_update", { version, installerUrl });

/** Hand off to the previously-downloaded installer and exit the app so it
 *  can replace the running binary.
 *
 *  Windows: runs the Inno Setup installer silently; it re-launches
 *  Offspring automatically after the swap.
 *  macOS: mounts the .dmg and quits — a disk image has no silent install,
 *  and macOS won't let the copy overwrite a running Offspring.app, so the
 *  user drags it across themselves. Nothing re-launches afterwards.
 *
 *  Either way this call does not return on success: the process exits. */
export const installUpdate = (version: string) =>
  invoke<void>("install_update", { version });

export type UpdateDownloadEvent = {
  /** "downloading" | "done" | "error" */
  phase: string;
  percent: number | null;
  /** On "done": absolute path to the downloaded installer (.exe on
   * Windows, .dmg on macOS). On "error": the error message. On
   * "downloading": a human-readable byte count. */
  message: string | null;
};

export function onUpdateDownload(
  fn: (ev: UpdateDownloadEvent) => void,
): Promise<UnlistenFn> {
  return listen<UpdateDownloadEvent>("update-download", (e) => fn(e.payload));
}

/** Resolve after WebView2 has had a chance to commit the next paint.
 *
 *  We open the encode-related windows with `.visible(false)` on the
 *  Rust side and reveal them from the frontend so the user never sees
 *  a blank-frame flash. But Svelte's `onMount` fires the moment the
 *  DOM is built — Chromium-based WebView2 lags one or two frames
 *  behind that before the pixels are actually on screen. Calling
 *  `show()` straight from `onMount` therefore briefly reveals an
 *  empty white window.
 *
 *  Two `requestAnimationFrame`s are the standard browser idiom: the
 *  first lets style/layout settle, the second runs after the paint
 *  has committed. Equivalent to "wait until the next frame is on
 *  screen". 16-ish ms on a 60Hz display.
 */
export function afterFirstPaint(): Promise<void> {
  return new Promise((resolve) => {
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
    // WebKit doesn't paint a window that is hidden or on a locked screen, so
    // a page that only shows its window after this could wait for ever. On
    // Windows the paint does come; give a slow PC the time for it.
    setTimeout(resolve, navigator.userAgent.includes("Macintosh") ? 300 : 3000);
  });
}
