use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use tauri::{Emitter, EventTarget, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::bootstrap;
use crate::defaults;
use crate::ffmpeg::{self, EncodeInput, ProgressEvent};
use crate::integration;
use crate::jobs;
use crate::natural;
use crate::paths;
use crate::pending::{Action, PendingJob, PendingJobInfo, PendingState};
use crate::presets::{
    self, Format, GuidesConfig, OverlayConfig, OverlayTool, Preset, SequenceTool, Settings,
};
use crate::sequence;

#[derive(Serialize)]
pub struct FfmpegStatus {
    pub found: bool,
    pub path: Option<String>,
    /// Human-readable reason when `found` is false. Populated from the
    /// `resolve_ffmpeg` error so the Settings pane can show *why* the
    /// resolution failed (e.g. "you set a path that isn't ffmpeg.exe")
    /// instead of a generic "not found" — important when the user has
    /// an explicit override that turns out to be invalid.
    pub error: Option<String>,
    /// True when the resolved binary is the copy Offspring downloaded
    /// and manages itself. Only then can "Update FFmpeg" actually
    /// change what runs — with a custom path or a PATH pickup, a
    /// re-download would land somewhere that resolution never reaches,
    /// so the UI has to tell the user to update their own build instead.
    pub managed: bool,
    /// False when the resolved build has no dav1d decoder — i.e. the
    /// gyan.dev build Offspring installed through 0.5.x, which can't
    /// decode AV1 files that carry a reserved level. Drives the
    /// "your FFmpeg is out of date" prompt in Settings.
    pub has_dav1d: bool,
}

#[tauri::command]
pub fn list_presets() -> Result<Vec<Preset>, String> {
    presets::load_presets().map_err(|e| e.to_string())
}

/// Load the settings that a sync must run against, refusing to invent
/// them.
///
/// `sync_all` REMOVES whatever the settings say is disabled — the
/// Windows 11 modern menu registration, the SendTo shortcuts, the tool
/// verbs. Substituting `Settings::default()` when the real file can't be
/// read therefore doesn't degrade gracefully, it tears down integrations
/// the user had switched on, and it does it silently in the middle of an
/// unrelated "save my preset" action. A read failure here means we do
/// not know the user's intent, so the only safe move is to say so.
fn settings_for_sync() -> Result<Settings, String> {
    presets::load_settings().map_err(|e| {
        format!(
            "Saved, but couldn't re-read settings to update the right-click menu: {e}. \
             Your menu has been left exactly as it was."
        )
    })
}

/// Same contract as [`settings_for_sync`] for the preset list.
///
/// This one was the sharper edge: `unwrap_or_default()` on a
/// `Vec<Preset>` yields an EMPTY list, so a settings toggle that
/// happened to hit an unreadable presets.json rebuilt the right-click
/// menu with no presets in it at all.
fn presets_for_sync() -> Result<Vec<Preset>, String> {
    presets::load_presets().map_err(|e| {
        format!(
            "Saved, but couldn't re-read presets to update the right-click menu: {e}. \
             Your menu has been left exactly as it was."
        )
    })
}

#[tauri::command]
pub fn save_presets(presets_in: Vec<Preset>) -> Result<(), String> {
    presets::save_presets(&presets_in).map_err(|e| e.to_string())?;
    let settings = settings_for_sync()?;
    integration::sync_all(&presets_in, &settings).map_err(|e| e.to_string())?;
    Ok(())
}

/// Persist presets to disk WITHOUT rewriting shell integration.
///
/// The frontend auto-saves on a short debounce while the user types, and
/// running `integration::sync_all` (registry entries + SendTo shortcut
/// rewrites) after every typing pause made the editor feel broken. The
/// cheap JSON write happens here; the heavy sync runs separately via
/// `sync_integrations` on a longer debounce and on window close.
#[tauri::command]
pub fn save_presets_json(presets_in: Vec<Preset>) -> Result<(), String> {
    presets::save_presets(&presets_in).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn reset_presets_to_defaults() -> Result<Vec<Preset>, String> {
    let d = defaults::default_presets();
    presets::save_presets(&d).map_err(|e| e.to_string())?;
    let settings = settings_for_sync()?;
    integration::sync_all(&d, &settings).map_err(|e| e.to_string())?;
    Ok(d)
}

#[tauri::command]
pub fn get_settings() -> Result<Settings, String> {
    presets::load_settings().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_settings(settings: Settings) -> Result<(), String> {
    presets::save_settings(&settings).map_err(|e| e.to_string())?;
    // Toggling sendto / modern-menu should take effect immediately rather
    // than at next first-run, so re-sync integrations against the new
    // settings now.
    let ps = presets_for_sync()?;
    integration::sync_all(&ps, &settings).map_err(|e| e.to_string())?;
    Ok(())
}

/// Kick off an FFmpeg download in the background. Progress arrives on the
/// `ffmpeg-download` event with phase "downloading" | "extracting" | "done"
/// | "error". Returns immediately once the worker thread is spawned.
///
/// Studio build: this still routes through bootstrap.rs, but the
/// studio version of `spawn_download` emits an error event and bails.
/// The frontend hides the "Download FFmpeg" button in studio anyway
/// (see `get_build_variant`), so users shouldn't see this fire.
#[tauri::command]
pub fn download_ffmpeg(app: tauri::AppHandle) -> Result<(), String> {
    bootstrap::spawn_download(app);
    Ok(())
}

/// Returns the build variant — "standard" or "studio" — so the UI
/// can hide capabilities that aren't present in the running binary.
/// This is the runtime signal that pairs with the Cargo `studio`
/// feature flag: standard binaries return "standard"; binaries
/// compiled with `--features studio` return "studio".
#[tauri::command]
pub fn get_build_variant() -> &'static str {
    if cfg!(feature = "studio") { "studio" } else { "standard" }
}

/// Reports the OS the binary is running on. Lets the frontend
/// conditionally hide platform-specific UI — e.g. the NVIDIA NVENC
/// checkbox makes no sense on macOS where we fall back to libx264
/// regardless of the toggle's value.
#[tauri::command]
pub fn get_platform() -> &'static str {
    #[cfg(windows)]
    { "windows" }
    #[cfg(target_os = "macos")]
    { "macos" }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    { "linux" }
}

#[tauri::command]
pub fn ffmpeg_status() -> FfmpegStatus {
    let s = presets::load_settings().unwrap_or_default();
    match ffmpeg::resolve_ffmpeg(&s) {
        Ok(p) => {
            let managed = paths::ffmpeg_managed_path()
                .map(|m| m == p)
                .unwrap_or(false);
            FfmpegStatus {
                found: true,
                has_dav1d: ffmpeg::supports_dav1d(&p),
                path: Some(p.display().to_string()),
                error: None,
                managed,
            }
        }
        Err(e) => FfmpegStatus {
            found: false,
            path: None,
            error: Some(e.to_string()),
            managed: false,
            // Meaningless when nothing resolved; `true` keeps the
            // "out of date" prompt from firing alongside the
            // "not found" one.
            has_dav1d: true,
        },
    }
}

#[tauri::command]
pub fn get_custom_last() -> Result<Preset, String> {
    presets::load_custom_last().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_custom_last(preset: Preset) -> Result<(), String> {
    presets::save_custom_last(&preset).map_err(|e| e.to_string())
}

/// Re-apply every shell integration (context menu, SendTo, modern menu)
/// from current on-disk state. Exposed so Settings UI can offer a
/// "Re-sync right-click menus" button when things drift — e.g. the user
/// deleted a shortcut manually and wants it back.
#[tauri::command]
pub fn sync_integrations() -> Result<(), String> {
    let ps = presets_for_sync()?;
    let settings = settings_for_sync()?;
    integration::sync_all(&ps, &settings).map_err(|e| e.to_string())
}

/// Kill + relaunch Explorer so it picks up a freshly-registered shell
/// extension. The frontend only calls this after the user confirms via
/// a dialog — `modern_menu::sync` never invokes it silently.
#[cfg(windows)]
#[tauri::command]
pub fn restart_explorer() -> Result<(), String> {
    integration::modern_menu::restart_explorer().map_err(|e| e.to_string())
}

/// macOS stub for restart_explorer. The modern right-click menu
/// concept doesn't exist on macOS (no MSIX, no Explorer handler
/// cache to invalidate), so the frontend should never call this —
/// the studio-style get_build_variant + UI gating handles that.
/// Stub returns Ok so a stray call doesn't surface as an error.
#[cfg(not(windows))]
#[tauri::command]
pub fn restart_explorer() -> Result<(), String> {
    Ok(())
}

/// In-app "Set up Windows 11 modern menu" — for users who unchecked
/// the optional modern-menu component at install time, or who are a
/// second user on a shared PC.
///
/// Imports the shipped cert into `Cert:\CurrentUser\TrustedPeople`,
/// then registers whichever MSIX package(s) the current split-layout
/// setting calls for. No admin rights — everything is user-scope.
/// The frontend should call `restart_explorer` afterwards (gated on
/// the usual confirm dialog) so the entries appear immediately.
///
/// ORDER MATTERS: register first, persist second. `modern_menu_enabled`
/// used to be written to disk *before* the Add-AppxPackage attempt, so a
/// machine where registration fails (sideloading disabled by policy,
/// AppXSvc broken, non-default install location) was left with the flag
/// stuck on. The next `sync_all` — triggered by something as ordinary as
/// saving a preset — would then take the modern branch, run
/// `context_menu::cleanup()`, fail again on the MSIX, and leave the user
/// with NO right-click menu at all instead of the working classic one.
/// Persisting only after `sync` returns Ok makes a failed setup a no-op:
/// the classic menu the user already has keeps working.
#[cfg(windows)]
#[tauri::command]
pub fn setup_modern_menu() -> Result<(), String> {
    integration::modern_menu::trust_cert_user_scope().map_err(|e| e.to_string())?;
    let presets_list = presets::load_presets().map_err(|e| e.to_string())?;
    // Not `unwrap_or_default`: these settings are written back below, so
    // a file we couldn't read would be replaced by the defaults.
    let mut settings = presets::load_settings()
        .map_err(|e| format!("Couldn't read your settings, so nothing was changed: {e}"))?;
    // Register against a modern-menu-enabled *view* of the settings
    // without committing it. `sync` only reads the split-layout field
    // today, but setting the flag here keeps the value we register
    // against identical to the one we're about to persist.
    settings.modern_menu_enabled = Some(true);
    integration::modern_menu::sync(&presets_list, &settings).map_err(|e| e.to_string())?;
    // Registration succeeded. Now it's safe to commit the flag, and to
    // drop the classic submenu that would otherwise sit under "Show more
    // options" duplicating the new top-level entry — the same invariant
    // `integration::sync_all` maintains.
    presets::save_settings(&settings).map_err(|e| e.to_string())?;
    let _ = integration::context_menu::cleanup();
    Ok(())
}

/// macOS stub for setup_modern_menu. Same reasoning as
/// restart_explorer — no Windows-style MSIX modern menu exists on
/// Mac. The Mac-side equivalent (NSServices) is registered via
/// Info.plist at install time, not at runtime through this API.
#[cfg(not(windows))]
#[tauri::command]
pub fn setup_modern_menu() -> Result<(), String> {
    Err("The Windows 11 modern menu is Windows-only. On macOS, Offspring registers a Services entry via Info.plist at install time.".into())
}

/// Resolve `%SystemRoot%\explorer.exe`, falling back to the bare
/// name on systems where `SystemRoot` is scrubbed. Used by the
/// folder-opening commands; pulled out so we don't repeat the
/// path-planting defense logic for each new entry.
#[cfg(windows)]
fn explorer_path() -> std::path::PathBuf {
    match std::env::var_os("SystemRoot") {
        Some(root) => {
            let candidate = std::path::PathBuf::from(root).join("explorer.exe");
            if candidate.exists() {
                candidate
            } else {
                std::path::PathBuf::from("explorer.exe")
            }
        }
        None => std::path::PathBuf::from("explorer.exe"),
    }
}

/// Open the user's Offspring data folder in the OS's native file
/// browser. Windows: spawn Explorer. macOS: spawn `open` (which uses
/// Finder by default). Same UX outcome — a window appears showing
/// the contents of `%APPDATA%\Offspring` / `~/Library/Application Support/Offspring`.
#[tauri::command]
pub fn open_data_folder() -> Result<(), String> {
    let p = paths::data_dir().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        std::process::Command::new(explorer_path())
            .arg(&p)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/open")
            .arg(&p)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Open the folder containing the debug log (`%LOCALAPPDATA%\Offspring`)
/// in Explorer with `debug.log` selected. The `/select,<path>` switch
/// asks Explorer to open the parent and highlight the file rather
/// than just navigating to the directory — gives the user a
/// one-click path to "show me the log so I can copy or delete it".
///
/// If the log file doesn't exist yet (no encode has logged anything)
/// we fall back to opening the parent directory, otherwise Explorer
/// shows an empty/default view.
/// Open the folder containing the debug log
/// (`%LOCALAPPDATA%\Offspring` on Windows, `~/Library/Application Support/Offspring`
/// on macOS) in the native file browser with `debug.log` selected
/// when it exists. Windows uses Explorer's `/select,<path>` switch;
/// macOS uses `open -R <path>` (Reveal in Finder) for the same UX.
#[tauri::command]
pub fn open_log_folder() -> Result<(), String> {
    let log_path = crate::debug_log::log_path()
        .ok_or_else(|| "Could not resolve debug log path.".to_string())?;
    let parent_dir = log_path
        .parent()
        .ok_or_else(|| "Log path has no parent directory.".to_string())?;
    // Make sure the parent exists before asking the OS to open it -
    // `local_data_dir()` already creates Offspring/ but the folder
    // could still be missing if the user wiped it manually.
    let _ = std::fs::create_dir_all(parent_dir);

    #[cfg(windows)]
    {
        let exe = explorer_path();
        if log_path.exists() {
            // /select,<path> highlights the file in its parent folder.
            // The leading comma is required and there's no space after
            // it - that's how Explorer parses the switch.
            std::process::Command::new(exe)
                .arg(format!("/select,{}", log_path.display()))
                .spawn()
                .map_err(|e| e.to_string())?;
        } else {
            std::process::Command::new(exe)
                .arg(parent_dir)
                .spawn()
                .map_err(|e| e.to_string())?;
        }
    }
    #[cfg(target_os = "macos")]
    {
        // `open -R` reveals a file in Finder (highlights it in its
        // parent). Bare `open` on a directory opens the dir itself.
        if log_path.exists() {
            std::process::Command::new("/usr/bin/open")
                .args(["-R", &log_path.display().to_string()])
                .spawn()
                .map_err(|e| e.to_string())?;
        } else {
            std::process::Command::new("/usr/bin/open")
                .arg(parent_dir)
                .spawn()
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Hand off an https/http URL to the user's default browser via the
/// OS's URL association. Used for the "Second March" credit link in
/// the topbar — the `tauri-plugin-opener` JS API was silently failing
/// in WebView2 even with `opener:allow-open-url` granted, and
/// debugging that turned out to be a worse use of time than just
/// doing the dispatch ourselves.
///
/// Implementation:
///   - Windows: `cmd /c start "" <url>`. The empty `""` is the window
///     title arg that `start` expects when the second token is quoted;
///     without it `start "https://…"` interprets the URL as the title
///     and opens nothing.
///   - macOS: `/usr/bin/open <url>`. macOS's URL dispatcher routes to
///     the user's default browser.
///
/// We refuse anything that isn't `http://` or `https://` so this can't
/// be coerced into running a local file or a wacky URI scheme.
#[tauri::command]
pub fn open_external_url(url: String) -> Result<(), String> {
    let lower = url.to_ascii_lowercase();
    let is_http = lower.starts_with("http://") || lower.starts_with("https://");
    // macOS-only: System Settings deep links use the
    // `x-apple.systempreferences:` scheme. We allow them so the
    // first-launch Services hint can jump the user straight to the
    // right pane. Still narrow — anything else non-http is rejected.
    let is_mac_settings = cfg!(target_os = "macos")
        && lower.starts_with("x-apple.systempreferences:");
    if !(is_http || is_mac_settings) {
        return Err(format!("refusing non-http(s) URL: {url}"));
    }
    #[cfg(windows)]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &url])
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/open")
            .arg(&url)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Abort the calling window's encode ASAP. The next poll tick in
/// `run_with_progress` (≤1s) kills the child process and bails, and the
/// encode function then removes the partial output so the user isn't
/// left with a truncated .mp4 / .gif / etc.
///
/// Called by the progress window when the user clicks ✕ during an
/// active encode. The window closes straight away; `lib.rs` keeps the
/// process alive until the job has actually wound down. Encodes shown in
/// other windows are untouched, and it is safe to call with none running.
#[tauri::command]
pub fn cancel_encode(window: WebviewWindow) {
    jobs::cancel(window.label());
}

/// macOS: probe whether the user has ticked the "Offspring…" entry in
/// System Settings → Keyboard → Services. Returns `true` when enabled,
/// `false` when disabled OR when the entry has never been touched (its
/// default state is "off" — a fresh install with no toggle ever made
/// looks the same as an explicit untick).
///
/// Source of truth: `~/Library/Preferences/pbs.plist` under
/// `NSServicesStatus`. We shell out to `defaults read` rather than
/// parse the plist directly to avoid pulling in a plist crate for
/// what is a single-call, single-string check. Output looks like:
///
///   {
///       "xyz.secondmarch.offspring - Offspring\U2026 - openOffspringPicker" = {
///           "enabled_context_menu" = 1;
///           "enabled_services_menu" = 1;
///           ...
///       };
///   }
///
/// We locate our bundle-id substring, scope to the `};`-terminated
/// dict that follows it, and check for either of the two enable
/// flags. The presence-of-bundle-id check guards against false hits
/// from other apps that happen to be in the same plist.
///
/// Called by the macOS first-launch hint to keep the dialog open
/// until the user has actually enabled the service, and by the
/// Settings → Finder integration card to show "Enabled ✓" / "Not
/// enabled" status.
#[tauri::command]
#[allow(unused_variables)]
pub fn is_macos_service_enabled() -> bool {
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("defaults")
            .args(["read", "pbs", "NSServicesStatus"])
            .output();
        let stdout = match output {
            Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
            _ => return false,
        };
        let bundle_id = "xyz.secondmarch.offspring";
        let Some(idx) = stdout.find(bundle_id) else {
            return false;
        };
        // Clamp to our entry's value-dict so a downstream app's
        // "enabled_*" flag can't be mistaken for ours.
        let tail = &stdout[idx..];
        let scope_end = tail.find("};").map(|e| e + 2).unwrap_or(tail.len());
        let scope = &tail[..scope_end];
        scope.contains("\"enabled_context_menu\" = 1")
            || scope.contains("\"enabled_services_menu\" = 1")
            || scope.contains("enabled_context_menu = 1")
            || scope.contains("enabled_services_menu = 1")
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Open a native file picker filtered to image formats and return the
/// chosen path (or `None` if the user cancelled). Used by the Overlay
/// tool's "Add watermark" toggle so users get a real Explorer file
/// browser instead of having to paste a path.
///
/// Filter set covers the formats `encode_file`'s watermark step can
/// actually decode with alpha: PNG, WebP, TIFF, AVIF. JPEG is omitted
/// on purpose — it has no alpha channel, so picking one would produce
/// a solid-rectangle watermark instead of a logo cutout.
#[tauri::command]
pub async fn pick_watermark_file(app: tauri::AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = std::sync::mpsc::channel();
    app.dialog()
        .file()
        .add_filter("Watermark (with alpha)", &["png", "webp", "tif", "tiff", "avif"])
        .pick_file(move |path| {
            let _ = tx.send(path);
        });
    let picked = rx.recv().map_err(|e| e.to_string())?;
    Ok(picked.and_then(|p| p.into_path().ok().map(|pb| pb.to_string_lossy().into_owned())))
}

/// Sends a job's progress to the window that shows it, and only there.
struct Report {
    app: tauri::AppHandle,
    window: String,
}

impl Report {
    fn emit<T: Serialize + Clone>(&self, event: &str, payload: T) {
        let _ = self
            .app
            .emit_to(EventTarget::webview_window(&self.window), event, payload);
    }

    fn progress(&self, ev: ProgressEvent) {
        self.emit("encode-progress", ev);
    }

    /// Surface a failure so the UI can show an error state rather than
    /// silently skipping the file and reporting "Done".
    fn error(&self, file_index: usize, total_files: usize, input: String, e: anyhow::Error) {
        self.progress(ProgressEvent {
            file_index,
            total_files,
            input,
            stage: "error".into(),
            percent: None,
            message: Some(e.to_string()),
        });
    }
}

/// Run `body` as an encode job belonging to `window`. `body` returns the
/// number of files it handled.
///
/// Everything slow belongs INSIDE `body`, probing included: plain
/// (non-async) Tauri commands run on the main thread, so an ffprobe per
/// file ahead of the spawn froze every window until the last one was done.
fn spawn_job(window: &WebviewWindow, body: impl FnOnce(&Report) -> usize + Send + 'static) {
    let report = Report {
        app: window.app_handle().clone(),
        window: window.label().to_string(),
    };
    let job = jobs::register(&report.window);
    std::thread::spawn(move || {
        let total = job.run(|| body(&report));
        report.emit("encode-finished", total);
        exit_if_idle(&report.app);
    });
}

/// Quit once there is nothing left to show or do. The process outlives
/// its last window while a cancelled job winds down (see the exit handler
/// in `lib.rs`), so whoever finishes last has to turn off the lights.
pub fn exit_if_idle(app: &tauri::AppHandle) {
    let waiting = app
        .try_state::<PendingState>()
        .is_some_and(|s| s.has_incoming());
    if jobs::active() == 0 && !waiting && app.webview_windows().is_empty() {
        app.exit(0);
    }
}

/// Settings plus the ffmpeg to run them with, or the reason there's none.
fn encode_env() -> Result<(Settings, PathBuf), String> {
    let settings = presets::load_settings().unwrap_or_default();
    let ffmpeg_path = ffmpeg::resolve_ffmpeg(&settings).map_err(|e| e.to_string())?;
    Ok((settings, ffmpeg_path))
}

fn to_paths(files: Vec<String>) -> Vec<PathBuf> {
    files.into_iter().map(PathBuf::from).collect()
}

/// Encode `items` one after another, each through the preset `plan`
/// gives it. A failure is reported against its own file and the batch
/// carries on; a cancel stops it.
fn encode_batch<T>(
    report: &Report,
    ffmpeg_path: &Path,
    settings: &Settings,
    items: Vec<T>,
    plan: impl Fn(T) -> (EncodeInput, Preset),
) -> usize {
    let total = items.len();
    for (i, item) in items.into_iter().enumerate() {
        if jobs::is_cancelled() {
            break;
        }
        let (input, preset) = plan(item);
        let duration = input.duration_hint(ffmpeg_path);
        let result = ffmpeg::encode_file(
            ffmpeg_path,
            &input,
            &preset,
            settings,
            duration,
            i + 1,
            total,
            |ev| report.progress(ev),
        );
        if let Err(e) = result {
            report.error(i + 1, total, input.display(), e);
        }
    }
    total
}

/// Turn a selection into encoder inputs, expanding numbered frames into
/// whole sequences where that makes sense.
///
/// It only does for formats that have a timeline. An image preset gives
/// one image per file, so its inputs are always taken as selected —
/// expanding them collapsed a selection of `IMG_0001…0050.jpg` into a
/// single output, and made a click on `IMG_0003.jpg` convert whichever
/// photo in the folder came first.
fn resolve_inputs(files: Vec<PathBuf>, preset: &Preset, tool: &SequenceTool) -> Vec<EncodeInput> {
    if !tool.enabled || preset.format == Format::Image {
        return files.into_iter().map(EncodeInput::File).collect();
    }
    // Preset-fps wins over the sequence tool's default. The preset
    // field is integer (Option<u32>); the tool default is float so
    // VFX rates like 23.976 / 29.97 are expressible for MP4 presets
    // that leave `fps` unset.
    let fps = preset.fps.map_or(tool.default_fps, |f| f as f32);
    sequence::collapse(files, tool.min_digits)
        .into_iter()
        .map(|(file, info)| match info {
            Some(info) => EncodeInput::sequence(info, fps),
            None => EncodeInput::File(file),
        })
        .collect()
}

#[tauri::command]
pub fn encode(window: WebviewWindow, files: Vec<String>, preset: Preset) -> Result<(), String> {
    let (settings, ffmpeg_path) = encode_env()?;
    spawn_job(&window, move |report| {
        let inputs = resolve_inputs(to_paths(files), &preset, &settings.tools.sequence);
        encode_batch(report, &ffmpeg_path, &settings, inputs, |input| {
            (input, preset.clone())
        })
    });
    Ok(())
}

/// Merge N inputs into one. For MP4 output we use ffmpeg's **concat
/// filter** (`-filter_complex concat=n=N:v=1:a=?`) with per-input
/// scale/pad/setsar/fps/format normalization, so mismatched inputs
/// (different resolutions, framerates, pixel formats, or codecs)
/// still produce a valid merged file. For GIF output we still use the
/// concat demuxer path via `encode_file` — GIF inputs come from the
/// same pipeline so they're usually consistent, and the demuxer path
/// preserves palette behavior.
///
/// Format (gif vs mp4) is inferred from the first file's extension
/// and dimensions/fps are probed from its first video stream. Inputs
/// are sorted by filename so order matches what the user sees in
/// Explorer. Output lives next to the first sorted file, named
/// `<first-stem>_merged.<ext>` (with `_NN` suffix if that exists).
#[tauri::command]
pub fn encode_merge(window: WebviewWindow, files: Vec<String>) -> Result<(), String> {
    if files.len() < 2 {
        return Err("Merge needs at least two files".into());
    }
    let mut files = to_paths(files);
    // Refuse image-only selections. Concatenating stills isn't well-
    // defined (strip? grid? animation?) and is best left to the
    // Compare tool (horizontal stack) or future dedicated tools. If
    // the selection mixes images and videos we let it through — the
    // video path can handle stills as one-frame inputs.
    if files.iter().all(|f| ffmpeg::is_image_path(f)) {
        return Err(
            "Merge concatenates videos in time, which doesn't apply to \
             still images. Try the Compare tool to stack images side-by-\
             side instead."
                .into(),
        );
    }
    let (settings, ffmpeg_path) = encode_env()?;

    // Merge order is the order the files appear in the folder, whatever
    // order Explorer happened to pass the selection in.
    natural::sort_paths(&mut files);

    spawn_job(&window, move |report| {
        let label = format!("merge: {} files", files.len());
        if let Err(e) = run_merge(report, &ffmpeg_path, &settings, &files) {
            report.error(1, 1, label, e);
        }
        1
    });
    Ok(())
}

fn run_merge(
    report: &Report,
    ffmpeg_path: &Path,
    settings: &Settings,
    files: &[PathBuf],
) -> anyhow::Result<()> {
    let first = &files[0];
    let output_dir = first.parent().unwrap_or(Path::new(".")).to_path_buf();
    let stem = first.file_stem().and_then(|s| s.to_str()).unwrap_or("merged");
    let output_stem = format!("{stem}_merged");

    // Best-effort: sum ffprobe durations so the progress bar has a
    // denominator. If any probe fails we just pass None.
    let total_dur: Option<f64> = files
        .iter()
        .map(|p| ffmpeg::probe_duration(ffmpeg_path, p))
        .sum();

    let is_gif = first
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gif"));
    if is_gif {
        // GIF path: keep the concat-demuxer flow. Works for matching
        // inputs (the common case when GIFs come from the same source
        // pipeline) and preserves palette behavior.
        let preset = ffmpeg::derive_merge_preset(ffmpeg_path, first);
        let list = ffmpeg::TempFile::new("merge", "list.txt");
        let body: String = files.iter().map(|p| sequence::concat_entry(p)).collect();
        std::fs::write(&list.0, body)?;
        let input = EncodeInput::Concat {
            list_path: list.0.clone(),
            output_dir,
            output_stem,
            total_duration_s: total_dur,
        };
        ffmpeg::encode_file(ffmpeg_path, &input, &preset, settings, total_dur, 1, 1, |ev| {
            report.progress(ev)
        })?;
        return Ok(());
    }

    // MP4 path: concat filter with per-input normalization.
    let probe = ffmpeg::probe_video(ffmpeg_path, first);
    ffmpeg::encode_merge_filter(
        ffmpeg_path,
        files,
        &ffmpeg::unique_output_path(&output_dir.join(format!("{output_stem}.mp4"))),
        probe.width.unwrap_or(1280),
        probe.height.unwrap_or(720),
        probe.fps.unwrap_or(30),
        23,
        "medium",
        "128k",
        settings.verbosity.as_deref().unwrap_or("warning"),
        total_dur,
        |ev| report.progress(ev),
    )
}

/// Encode each input to a greyscale copy, inheriting format, dimensions
/// and fps from the source. Per-file — no concat, and numbered images
/// stay separate images. Runs through the same `encode_file` pipeline as
/// preset encodes.
#[tauri::command]
pub fn encode_grayscale(window: WebviewWindow, files: Vec<String>) -> Result<(), String> {
    if files.is_empty() {
        return Err("Greyscale needs at least one file".into());
    }
    let (settings, ffmpeg_path) = encode_env()?;
    spawn_job(&window, move |report| {
        encode_batch(report, &ffmpeg_path, &settings, to_paths(files), |p| {
            let preset = ffmpeg::derive_grayscale_preset(&ffmpeg_path, &p);
            (EncodeInput::File(p), preset)
        })
    });
    Ok(())
}

/// Tools that turn the whole selection into ONE output: run `body` over
/// the sorted files and report a failure against the first of them.
fn spawn_single_output(
    window: &WebviewWindow,
    files: Vec<String>,
    body: impl FnOnce(&Path, &[PathBuf], &Settings, &Report) -> anyhow::Result<PathBuf> + Send + 'static,
) -> Result<(), String> {
    let (settings, ffmpeg_path) = encode_env()?;
    let mut paths = to_paths(files);
    // Sort by filename so output order is predictable regardless of
    // Explorer's click-order. Users naturally expect v01 → v02 → v03
    // to stack left-to-right in that order, not whatever sequence
    // Explorer happened to enumerate them in.
    natural::sort_paths(&mut paths);
    spawn_job(window, move |report| {
        if let Err(e) = body(&ffmpeg_path, &paths, &settings, report) {
            let first = paths.first().map(|p| p.display().to_string());
            report.error(1, 1, first.unwrap_or_default(), e);
        }
        1
    });
    Ok(())
}

/// A/B Compare tool: stack N inputs horizontally into one output video
/// for visual comparison. Single-output, independent ffmpeg pipeline —
/// does not go through `encode_file`. Output is named
/// `<first-stem>_compare.<ext>` in the first file's directory.
#[tauri::command]
pub fn encode_compare(window: WebviewWindow, files: Vec<String>) -> Result<(), String> {
    if files.len() < 2 {
        return Err("Compare needs at least two files".into());
    }
    spawn_single_output(&window, files, |ffmpeg_path, paths, settings, report| {
        ffmpeg::encode_compare_files(ffmpeg_path, paths, settings, |ev| report.progress(ev))
    })
}

/// Compare-grid tool: arrange N>=3 clips into a `cols`-wide grid
/// using either Grid (preserve aspect, pad cells) or Mosaic (scale +
/// crop to fill cells) layout. Routed to from the right-click Compare
/// entry when the selection is 3+ files — the grid dialog window
/// opens, the user picks `cols` + `layout`, and the dialog navigates
/// to /progress/ with those params baked into the URL.
///
/// The 2-file case still goes through `encode_compare` (no dialog) so
/// the historical side-by-side behavior is unchanged.
#[tauri::command]
pub fn encode_compare_grid(
    window: WebviewWindow,
    files: Vec<String>,
    cols: u32,
    layout: String,
) -> Result<(), String> {
    if files.len() < 2 {
        return Err("Compare grid needs at least two files".into());
    }
    let cols = cols.max(1).min(files.len() as u32);
    let layout = match layout.as_str() {
        "mosaic" => ffmpeg::GridLayout::Mosaic,
        _ => ffmpeg::GridLayout::Grid,
    };
    spawn_single_output(&window, files, move |ffmpeg_path, paths, settings, report| {
        ffmpeg::encode_compare_grid_files(ffmpeg_path, paths, cols, layout, settings, |ev| {
            report.progress(ev)
        })
    })
}

/// Overlay tool: per-file encode that burns corner text (filename /
/// timecode / custom) and optional border + aspect guides into the clip.
/// Goes through the regular `encode_file` path with a derived preset
/// whose `overlay` field carries the resolved config.
#[tauri::command]
pub fn encode_overlay(window: WebviewWindow, files: Vec<String>) -> Result<(), String> {
    if files.is_empty() {
        return Err("Overlay needs at least one file".into());
    }
    let (settings, ffmpeg_path) = encode_env()?;
    let tool = settings.tools.overlay.clone();
    // Say so instead of delivering a clip without the watermark that was
    // asked for. An empty path is different: nothing has been picked yet.
    let watermark = tool.watermark_path.trim();
    if tool.watermark_enabled && !watermark.is_empty() && !Path::new(watermark).is_file() {
        return Err(format!(
            "The watermark file is missing: {watermark}. Pick it again under Tools → Overlay, or turn the watermark off."
        ));
    }
    spawn_job(&window, move |report| {
        encode_batch(report, &ffmpeg_path, &settings, to_paths(files), |p| {
            let preset = ffmpeg::derive_overlay_preset(&ffmpeg_path, &p, overlay_config(&tool, &p));
            (EncodeInput::File(p), preset)
        })
    });
    Ok(())
}

/// Resolve the Overlay tool's settings against one input file.
fn overlay_config(ot: &OverlayTool, input: &Path) -> OverlayConfig {
    let percent = |v: u32| (v.min(100) as f32) / 100.0;
    OverlayConfig {
        top_left: ot.top_left.to_kind(),
        top_right: ot.top_right.to_kind(),
        bottom_left: ot.bottom_left.to_kind(),
        bottom_right: ot.bottom_right.to_kind(),
        custom_text: ot.custom_text.clone(),
        custom_text_2: ot.custom_text_2.clone(),
        filename: input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string(),
        opacity: percent(ot.opacity),
        color: ot.color.clone(),
        border: ot.border,
        metadata: ot.metadata,
        font_scale: (ot.metadata_font_scale.clamp(30, 400) as f32) / 100.0,
        guides: GuidesConfig {
            show_16_9: ot.guides && ot.show_16_9,
            show_9_16: ot.guides && ot.show_9_16,
            show_4_5: ot.guides && ot.show_4_5,
            color_16_9: ot.color_16_9.clone(),
            color_9_16: ot.color_9_16.clone(),
            color_4_5: ot.color_4_5.clone(),
            opacity: percent(ot.guides_opacity),
        },
        watermark_enabled: ot.watermark_enabled,
        watermark_path: ot.watermark_path.clone(),
        watermark_opacity: percent(ot.watermark_opacity),
    }
}

/// Tools whose encoder walks the selection itself and reports each file's
/// own outcome. `body` only fails when the whole run can't start, which
/// is shown against the first file so the UI doesn't sit on "Preparing…".
fn spawn_file_loop(
    window: &WebviewWindow,
    files: Vec<String>,
    body: impl FnOnce(&Path, &[PathBuf], &Settings, &Report) -> anyhow::Result<()> + Send + 'static,
) -> Result<(), String> {
    let (settings, ffmpeg_path) = encode_env()?;
    let paths = to_paths(files);
    spawn_job(window, move |report| {
        if let Err(e) = body(&ffmpeg_path, &paths, &settings, report) {
            let first = paths.first().map(|p| p.display().to_string());
            report.error(1, paths.len(), first.unwrap_or_default(), e);
        }
        paths.len()
    });
    Ok(())
}

/// Invert tool: per-image color invert with optional binary clamp.
/// Image-only — refuses video inputs. The `clamp` setting comes from
/// `settings.tools.invert.clamp` so the right-click flow doesn't need
/// to ferry it through the CLI / IPC layer.
#[tauri::command]
pub fn encode_invert(window: WebviewWindow, files: Vec<String>) -> Result<(), String> {
    if files.is_empty() {
        return Err("Invert needs at least one file".into());
    }
    spawn_file_loop(&window, files, |ffmpeg_path, paths, settings, report| {
        let clamp = settings.tools.invert.clamp;
        ffmpeg::encode_invert_files(ffmpeg_path, paths, clamp, settings, |ev| report.progress(ev))
    })
}

/// Make-Square tool: pad shorter edge of each image to match the
/// longer one. Image-only. Fill mode (transparent vs. edge-color)
/// comes from `settings.tools.make_square.fill_mode`.
#[tauri::command]
pub fn encode_make_square(window: WebviewWindow, files: Vec<String>) -> Result<(), String> {
    if files.is_empty() {
        return Err("Make Square needs at least one file".into());
    }
    spawn_file_loop(&window, files, |ffmpeg_path, paths, settings, report| {
        let fill = settings.tools.make_square.fill_mode.clone();
        ffmpeg::encode_make_square_files(ffmpeg_path, paths, fill, settings, |ev| {
            report.progress(ev)
        })
    })
}

/// Modify tool: per-file rectangular crop + optional flip /
/// reverse / overwrite. Same set of transforms is applied to every
/// file (crop rect clamped per-file at encode time so mixed-size
/// selections don't fail).
///
/// `crop_w == 0` or `crop_h == 0` means "no crop" — encoder skips
/// the crop filter and applies only the other transforms.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn encode_modify(
    window: WebviewWindow,
    files: Vec<String>,
    crop_x: u32,
    crop_y: u32,
    crop_w: u32,
    crop_h: u32,
    flip_h: bool,
    flip_v: bool,
    reverse: bool,
    remove_audio: bool,
    rotate: u32,
    trim_start_sec: f32,
    trim_end_sec: f32,
    speed: f32,
    interp: String,
    overwrite: bool,
) -> Result<(), String> {
    if files.is_empty() {
        return Err("Modify needs at least one file".into());
    }
    let crop_rect = if crop_w > 0 && crop_h > 0 {
        Some((crop_x, crop_y, crop_w, crop_h))
    } else {
        None
    };
    // Normalise rotate to one of 0/90/180/270 so the filter chain
    // never has to defend against bogus values from the frontend.
    let rotate = match rotate {
        90 | 180 | 270 => rotate,
        _ => 0,
    };
    let rotated = rotate != 0;
    // Trim is "active" iff start > 0 or end < clip duration. The
    // frontend can't know the clip duration without a probe, so it
    // sends BOTH start and end and the backend treats start == 0 +
    // end == 0 as "no trim". Negative values are nonsense → treated
    // the same. We only forward Some when the value is meaningful.
    let trim_start_opt = if trim_start_sec > 0.0 {
        Some(trim_start_sec)
    } else {
        None
    };
    let trim_end_opt = if trim_end_sec > 0.0 {
        Some(trim_end_sec)
    } else {
        None
    };
    let trimmed = trim_start_opt.is_some() || trim_end_opt.is_some();
    // Speed: clamp into the range the dialog offers, then decide
    // whether it counts as a transform. A non-finite value (the
    // frontend sending NaN through the URL) falls back to 1.0 rather
    // than reaching `setpts` and producing a broken filter graph.
    let speed = if speed.is_finite() {
        speed.clamp(ffmpeg::MIN_SPEED, ffmpeg::MAX_SPEED)
    } else {
        1.0
    };
    let interp = presets::SpeedInterp::from_wire(&interp);
    let retimed = (speed - 1.0).abs() > 0.001;
    // At least one transform must be active or we'd be doing a
    // pointless re-encode of the source. "Remove audio", any
    // non-zero rotation, and a real trim each count on their own —
    // every one is a meaningful change the user explicitly asked
    // for. Frontend disables the button in this case but
    // defense-in-depth.
    if crop_rect.is_none()
        && !flip_h
        && !flip_v
        && !reverse
        && !remove_audio
        && !rotated
        && !trimmed
        && !retimed
    {
        return Err(
            "Nothing to modify — pick at least one transform (crop / rotate / flip / reverse / trim / speed / remove audio).".into(),
        );
    }
    let spec = ffmpeg::ModifySpec {
        crop_rect,
        flip_h,
        flip_v,
        reverse,
        rotate,
        remove_audio,
        trim_start_sec: trim_start_opt,
        trim_end_sec: trim_end_opt,
        speed,
        interp,
        overwrite,
    };
    spawn_file_loop(&window, files, move |ffmpeg_path, paths, settings, report| {
        ffmpeg::encode_modify_files(ffmpeg_path, paths, spec, settings, |ev| report.progress(ev))
    })
}

/// Probe (width, height) of a single file. Used by the Crop dialog
/// to set up display ↔ source pixel coordinate mapping. Returns
/// `None` when the file can't be probed; the dialog treats that as
/// an unsupported-input error.
#[tauri::command]
pub fn probe_dimensions(path: String) -> Result<Option<(u32, u32)>, String> {
    let (_, ffmpeg_path) = encode_env()?;
    Ok(ffmpeg::probe_dimensions(&ffmpeg_path, Path::new(&path)))
}

/// Extract a preview frame at `time_seconds` to a JPEG in the app's
/// temp dir, returning the path. The Crop dialog calls this when its
/// `<video>` element fails to decode the source natively (ProRes,
/// DNxHD, weird MKVs) — falls back to displaying the still.
///
/// The dialog keeps showing the file after this returns, so it can't be
/// deleted here; `paths::clean_tmp_dir` sweeps old ones up at launch.
#[tauri::command]
pub fn extract_preview_frame(path: String, time_seconds: f64) -> Result<String, String> {
    let (_, ffmpeg_path) = encode_env()?;
    let tmp_dir = paths::tmp_dir().map_err(|e| e.to_string())?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let out = tmp_dir.join(format!("preview-{}-{nonce}.jpg", std::process::id()));
    ffmpeg::extract_preview_frame(&ffmpeg_path, Path::new(&path), time_seconds, &out)
        .map_err(|e| e.to_string())?;
    Ok(out.to_string_lossy().into_owned())
}

/// Trim tool: per-file frame-accurate trim. Strips `start_frames` from
/// the front and `end_frames` from the back of each input, and
/// optionally cuts the inclusive range `[remove_from, remove_to]` out
/// of the middle. Writes `<stem>_trimmed.<ext>` next to each source.
/// Format inherited per file; settings re-encoded at near-lossless
/// baseline (CRF 17 / preset slow / 256k AAC for MP4, 255-color
/// sierra2_4a-dithered palette for GIF). Audio, when present in MP4
/// inputs, is trimmed in sync at frame-derived second boundaries.
#[tauri::command]
pub fn encode_trim(
    window: WebviewWindow,
    files: Vec<String>,
    start_frames: u32,
    end_frames: u32,
    remove_from: Option<u32>,
    remove_to: Option<u32>,
) -> Result<(), String> {
    if files.is_empty() {
        return Err("Trim needs at least one file".into());
    }
    // Accept the middle range only when both endpoints are present and
    // form a non-inverted span; the dialog should never send a partial
    // range, but defaulting bad input to "no middle cut" is friendlier
    // than erroring.
    let remove_range: Option<(u32, u32)> = match (remove_from, remove_to) {
        (Some(a), Some(b)) if b >= a => Some((a, b)),
        _ => None,
    };
    if start_frames == 0 && end_frames == 0 && remove_range.is_none() {
        return Err("Nothing to trim — set start/end frames or a middle range.".into());
    }
    spawn_file_loop(&window, files, move |ffmpeg_path, paths, settings, report| {
        ffmpeg::encode_trim_files(
            ffmpeg_path,
            paths,
            start_frames,
            end_frames,
            remove_range,
            settings,
            |ev| report.progress(ev),
        )
    })
}

/// Compute a logical (x, y) that centers a `w × h` window on the cursor,
/// clamped to the monitor the cursor is on. Returns `None` if cursor or
/// monitor lookups fail — caller should then let Tauri choose (typically
/// Bring the app to the foreground without changing its activation
/// policy. Only meaningful on macOS. Currently UNUSED — we used to
/// call this from every transient `open_*_window` to defeat
/// focus-stealing protection, but the `activateIgnoringOtherApps:`
/// call inside it briefly promoted Offspring out of Accessory mode
/// and showed a Dock icon flash that the user found objectionable.
///
/// We've found `visible(true) + set_focus()` enough in practice for
/// Service-triggered windows: the Service callback already activates
/// the app, the picker is built visible (so it claims focus from
/// Finder), and downstream windows opened from the picker inherit
/// that activation. Kept as an emergency hook in case a regression
/// surfaces where transient windows open behind other apps.
///
/// Dispatches via `run_on_main_thread` because every NSApp call must
/// happen on the main thread; Tauri command handlers run on a worker
/// pool. No-op on Windows / Linux — `_app` is unused.
#[cfg(target_os = "macos")]
#[allow(dead_code)]
fn activate_app_macos(app: &tauri::AppHandle) {
    let _ = app.run_on_main_thread(|| {
        integration::dock_mac::activate_without_dock();
    });
}

/// upper-left of primary monitor). Handles per-monitor DPI correctly by
/// scaling cursor physical → monitor-local logical coords.
fn position_near_cursor(app: &tauri::AppHandle, w: f64, h: f64) -> Option<(f64, f64)> {
    let cursor = app.cursor_position().ok()?;
    let mon = app
        .monitor_from_point(cursor.x, cursor.y)
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten())?;
    let scale = mon.scale_factor();
    let cx = cursor.x / scale;
    let cy = cursor.y / scale;
    let mut lx = cx - w / 2.0;
    let mut ly = cy - h / 2.0;
    let mon_pos = mon.position();
    let mon_size = mon.size();
    let mon_lx = mon_pos.x as f64 / scale;
    let mon_ly = mon_pos.y as f64 / scale;
    let mon_lw = mon_size.width as f64 / scale;
    let mon_lh = mon_size.height as f64 / scale;
    let margin = 8.0;
    // `f64::clamp` PANICS when min > max, and that is reachable: the
    // window doesn't fit the monitor whenever `w + 2*margin > mon_lw`.
    // The 920x760 Modify window on a 1920x1080 screen at 150% scaling —
    // Windows' own default for most 1080p laptops — gives a logical
    // 1280x720, so `mon_ly + 720 - 760 - 8 < mon_ly + 8` and the app
    // aborted (release builds are `panic = "abort"`) the moment the
    // user opened the dialog.
    //
    // Flooring each maximum at its own minimum degrades gracefully
    // instead: an oversized window pins to the monitor's top-left
    // margin rather than taking the process down.
    let max_x = (mon_lx + mon_lw - w - margin).max(mon_lx + margin);
    let max_y = (mon_ly + mon_lh - h - margin).max(mon_ly + margin);
    lx = lx.clamp(mon_lx + margin, max_x);
    ly = ly.clamp(mon_ly + margin, max_y);
    Some((lx, ly))
}

/// Start building the window for `job` and hand the job to it.
///
/// Every job gets a window — and a label — of its own. Labels must be
/// unique, and these windows used to share one per kind with the previous
/// holder destroyed first. But `destroy()` only queues the teardown, so
/// the label was still taken when `build()` ran a line later: starting a
/// second job closed the first one's window, opened nothing in its place,
/// and (being the last window) took the whole app down with it.
fn job_window<'a>(
    app: &'a tauri::AppHandle,
    kind: &str,
    job: PendingJob,
) -> WebviewWindowBuilder<'a, tauri::Wry, tauri::AppHandle> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let label = format!("{kind}-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    // Before the webview exists, so it can't ask for the job too early.
    app.state::<PendingState>().assign(&label, job);
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(format!("{kind}/").into()))
}

/// Open whichever window `job` starts in: a dialog for the tools that
/// need parameters, the progress toast for everything else.
pub fn open_window_for(app: &tauri::AppHandle, job: PendingJob) -> anyhow::Result<()> {
    match job.action {
        Action::Modify => open_modify_window(app, job),
        Action::Trim => open_trim_window(app, job),
        Action::Custom => open_custom_window(app, job),
        Action::Pick => open_pick_window(app, job),
        // Compare: 2 files stack side by side with nothing to ask; 3+
        // open the dialog for column count and Grid/Mosaic layout.
        Action::Compare if job.files.len() >= 3 => open_compare_grid_window(app, job),
        _ => open_progress_window(app, job),
    }
}

fn open_progress_window(app: &tauri::AppHandle, job: PendingJob) -> anyhow::Result<()> {
    let (pw, ph) = (380.0, 140.0);
    // Trailing slash is important: svelte.config uses
    // `trailingSlash: 'always'` so each route is prerendered to
    // `build/<route>/index.html`, and the URL that SvelteKit's client
    // router normalises against its registered routes is `/progress/`
    // — NOT `/progress.html`, which 404s on the router even though
    // the file is present on disk.
    //
    // `.visible(true)` is deliberate on macOS: when this window is
    // opened in response to a Services-flow pick (picker → preset →
    // here), the picker JS calls `getCurrentWindow().close()` the
    // instant `pick_run_preset` resolves, before the progress route's
    // onMount can run a show()/setFocus() dance. macOS revokes our
    // activation as soon as the picker disappears, and a deferred
    // setFocus from a deactivated app is silently rate-limited — the
    // window exists but never comes to the front. Building visible
    // makes the OS window grant activation at creation time, so it
    // stays in front when the picker closes a tick later.
    //
    // Cost: a brief blank window before the webview paints. Tradeoff
    // is acceptable; an invisible "encoding now" window is the worst
    // possible UX.
    let mut b = job_window(app, "progress", job)
        .title("Offspring — Encoding")
        .inner_size(pw, ph)
        .resizable(false)
        .always_on_top(true)
        .decorations(true)
        .visible(true);
    if let Some((x, y)) = position_near_cursor(app, pw, ph) {
        b = b.position(x, y);
    }
    let w = b.build()?;
    let _ = w.set_focus();
    Ok(())
}

fn open_custom_window(app: &tauri::AppHandle, job: PendingJob) -> anyhow::Result<()> {
    let (pw, ph) = (500.0, 520.0);
    let mut b = job_window(app, "custom", job)
        .title("Offspring — Custom")
        .inner_size(pw, ph)
        .min_inner_size(460.0, 440.0)
        .resizable(true)
        // See `open_progress_window` for why this is hidden-by-default.
        // The Custom route reveals itself in `onMount` after first paint.
        .visible(false);
    if let Some((x, y)) = position_near_cursor(app, pw, ph) {
        b = b.position(x, y);
    }
    b.build()?;
    Ok(())
}

/// Open the Trim mini dialog. Compact — just two number fields + the
/// file list. The window itself navigates to /progress/ once the user
/// clicks Trim, so we don't need a separate progress-window open here.
///
/// The window is built invisible so the Svelte route mounts before the
/// OS window appears (avoids a blank-frame flash). The frontend's
/// `onMount` shows it AND performs the always-on-top → set_focus →
/// always-on-top-off focus dance — when the shell-extension spawns
/// offspring.exe from Explorer, Explorer keeps the foreground by
/// default and the new dialog ends up behind it. Briefly toggling
/// `always_on_top` bypasses Windows' focus-stealing prevention long
/// enough for `set_focus` to actually move the foreground to us; we
/// drop always-on-top right away so the user can later put another
/// window over the dialog if they want to.
/// Open the Modify mini dialog. Bigger than Trim/Custom because it
/// has to fit a media preview plus the crop overlay UI plus the
/// numeric inputs plus the transform toggles. Resizable so users
/// with high-DPI displays or large source media can scale up. The
/// window is built invisible so the Svelte route mounts before the
/// OS window appears (avoids a blank-frame flash); the frontend
/// reveals it after first paint.
fn open_modify_window(app: &tauri::AppHandle, job: PendingJob) -> anyhow::Result<()> {
    let (pw, ph) = (920.0, 760.0);
    // visible(true): see comment on open_progress_window — when this
    // is opened from the macOS Services picker, the picker closes
    // itself the moment we return, and a deferred show() from the
    // frontend can no longer activate the app once the picker is
    // gone. Building visible avoids the race entirely.
    let mut b = job_window(app, "modify", job)
        .title("Offspring — Modify")
        .inner_size(pw, ph)
        .min_inner_size(640.0, 520.0)
        .resizable(true)
        .focused(true)
        .visible(true);
    if let Some((x, y)) = position_near_cursor(app, pw, ph) {
        b = b.position(x, y);
    }
    let w = b.build()?;
    let _ = w.unminimize();
    let _ = w.set_focus();
    Ok(())
}

/// Picker → run a preset on the supplied files. Opens the progress
/// window; the route's `onMount` reads the job, looks up the preset, and
/// calls `encode(files, preset)`. We do NOT call `encode` here —
/// doing so used to cause double-dispatch (once from this fn, once
/// from the route) where the encoder ran twice in parallel: one
/// would succeed, the other would clobber its output mid-write.
/// The single-source-of-dispatch is the route.
#[tauri::command]
pub fn pick_run_preset(
    app: tauri::AppHandle,
    files: Vec<String>,
    preset_id: String,
) -> Result<(), String> {
    // Validate the preset exists so we can fail fast in the picker
    // instead of silently opening an empty progress window if the
    // preset list has drifted (e.g. user just deleted the preset).
    let presets = presets::load_presets().map_err(|e| e.to_string())?;
    if !presets.iter().any(|p| p.id == preset_id) {
        return Err(format!("preset '{preset_id}' not found"));
    }
    open_window_for(&app, PendingJob::new(Action::Preset(preset_id), files))
        .map_err(|e| e.to_string())
}

/// Picker → run a tool on the supplied files, through the same routing a
/// Windows right-click takes. The names mirror the Windows context_menu.rs
/// entries so the macOS Services picker offers every tool the Windows
/// shell-extension does.
#[tauri::command]
pub fn pick_run_tool(
    app: tauri::AppHandle,
    files: Vec<String>,
    tool: String,
) -> Result<(), String> {
    let action = match tool.as_str() {
        "modify" => Action::Modify,
        "trim" => Action::Trim,
        "compare" => Action::Compare,
        "grayscale" => Action::Grayscale,
        "overlay" => Action::Overlay,
        "merge" => Action::Merge,
        "invert" => Action::Invert,
        "make_square" => Action::MakeSquare,
        other => return Err(format!("unknown tool: {other}")),
    };
    open_window_for(&app, PendingJob::new(action, files)).map_err(|e| e.to_string())
}

/// macOS Services picker. Opens a small window listing every enabled
/// preset + tool so the user can pick what to run on the files that
/// were selected in Finder. Called from the NSServices provider
/// (integration/services_mac.rs) after it reads file URLs out of the
/// pasteboard.
///
/// Sibling of `open_modify_window` etc. — same focus dance, same
/// pending-files handoff pattern. We hide-on-build so the OS window
/// doesn't flash with a blank frame; the frontend reveals it after
/// first paint.
fn open_pick_window(app: &tauri::AppHandle, job: PendingJob) -> anyhow::Result<()> {
    // Two-column layout (Presets | Tools) wants more horizontal room
    // than the original single-column 520. 760 fits comfortably with
    // 8 tools on the right and a healthy preset list on the left
    // without either column getting cramped. Height bumped to 620 so
    // the default preset count fits without triggering a per-column
    // scrollbar; columns still scroll independently when overflowed.
    let (pw, ph) = (760.0, 620.0);
    let mut b = job_window(app, "pick", job)
        .title("Offspring")
        .inner_size(pw, ph)
        .min_inner_size(620.0, 360.0)
        .resizable(true)
        .focused(true)
        .visible(false);
    if let Some((x, y)) = position_near_cursor(app, pw, ph) {
        b = b.position(x, y);
    }
    let w = b.build()?;
    let _ = w.unminimize();
    let _ = w.set_always_on_top(true);
    let _ = w.set_focus();
    let _ = w.set_always_on_top(false);
    Ok(())
}

fn open_trim_window(app: &tauri::AppHandle, job: PendingJob) -> anyhow::Result<()> {
    let (pw, ph) = (440.0, 420.0);
    // visible(true): see comment on open_progress_window for why we
    // can't rely on a frontend-deferred show() in the Services-picker
    // flow.
    let mut b = job_window(app, "trim", job)
        .title("Offspring — Trim")
        .inner_size(pw, ph)
        .min_inner_size(380.0, 320.0)
        .resizable(true)
        .focused(true)
        .visible(true);
    if let Some((x, y)) = position_near_cursor(app, pw, ph) {
        b = b.position(x, y);
    }
    let w = b.build()?;
    let _ = w.set_focus();
    Ok(())
}

/// Compare-grid dialog window. Opened when the user invokes Compare on
/// 3+ files (the 2-file case skips the dialog and goes straight to
/// progress — see `open_window_for`). Lives
/// at /compare-grid/ in the SPA; the user picks `cols` + `layout`
/// there, the dialog calls `prepare_compare_grid_encode` to stash the
/// files in app state, then navigates this same webview to /progress/
/// with the params baked into the URL.
fn open_compare_grid_window(app: &tauri::AppHandle, job: PendingJob) -> anyhow::Result<()> {
    let (pw, ph) = (440.0, 400.0);
    // visible(true): see comment on open_progress_window for why we
    // can't rely on a frontend-deferred show() in the Services-picker
    // flow.
    let mut b = job_window(app, "compare-grid", job)
        .title("Offspring — Compare Grid")
        .inner_size(pw, ph)
        .min_inner_size(380.0, 280.0)
        .resizable(true)
        .focused(true)
        .visible(true);
    if let Some((x, y)) = position_near_cursor(app, pw, ph) {
        b = b.position(x, y);
    }
    let w = b.build()?;
    let _ = w.set_focus();
    Ok(())
}

pub fn open_main_window(app: &tauri::AppHandle) -> anyhow::Result<()> {
    // If the main window already exists (user re-clicked the menu bar
    // "Open settings" while it's still around), bring it to the
    // foreground instead of erroring on label conflict. On macOS this
    // also re-asserts the Regular activation policy in case it was
    // somehow demoted while the window was hidden behind another app.
    if let Some(existing) = app.get_webview_window("main") {
        let _ = existing.unminimize();
        let _ = existing.set_focus();
        #[cfg(target_os = "macos")]
        {
            let app_cl = app.clone();
            let _ = app.run_on_main_thread(move || {
                integration::dock_mac::set_regular();
                let _ = app_cl;
            });
        }
        return Ok(());
    }

    let (pw, ph) = (880.0, 820.0);
    let mut b = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("".into()))
        .title("Offspring")
        .inner_size(pw, ph)
        .min_inner_size(720.0, 460.0)
        .resizable(true)
        // Tauri intercepts drag events at the native layer by default to
        // power file-drop. That swallows dragover/drop inside the webview,
        // which is what caused the "forbidden" cursor on preset reorder.
        // We don't use native file-drop in the main window — the settings
        // UI is pure HTML5 DnD — so disable the interception here.
        .disable_drag_drop_handler();
    // Frameless on Windows: the frontend topbar doubles as the titlebar
    // (manual drag + custom min/max/close controls), matching toqe and
    // plaza. DWM keeps the native Win11 rounded corners + shadow since
    // we don't touch `transparent`/`shadow`. macOS keeps its native
    // titlebar + traffic lights — the frontend hides its window
    // controls there.
    #[cfg(windows)]
    {
        b = b.decorations(false);
    }
    if let Some((x, y)) = position_near_cursor(app, pw, ph) {
        b = b.position(x, y);
    }
    let w = b.build()?;

    // Switch to a Regular activation policy for the lifetime of this
    // window: Dock icon + cmd-tab + global menu bar return to normal
    // app behavior. On window destroy we drop back to Accessory so the
    // app keeps running for the menu bar tray + Services without
    // polluting the Dock. macOS only — Windows/Linux are no-ops.
    #[cfg(target_os = "macos")]
    {
        let app_open = app.clone();
        let _ = app.run_on_main_thread(move || {
            integration::dock_mac::set_regular();
            let _ = app_open;
        });
        let app_close = app.clone();
        w.on_window_event(move |event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                let _ = app_close.run_on_main_thread(|| {
                    integration::dock_mac::set_accessory();
                });
            }
        });
    }

    Ok(())
}

/// The job this window was opened for.
#[tauri::command]
pub fn get_pending_job(window: WebviewWindow) -> PendingJobInfo {
    window
        .state::<PendingState>()
        .for_window(window.label())
        .map(PendingJobInfo::from)
        .unwrap_or_default()
}

/// Hand the Custom dialog's settings to the progress page it is about to
/// turn into. Does NOT open a new window — the dialog reuses its own
/// webview for the progress UI because opening a second webview in the
/// same Tauri instance is unreliable on Windows WebView2 (blank second
/// window).
#[tauri::command]
pub fn prepare_custom_encode(window: WebviewWindow, preset: Preset) {
    window
        .state::<PendingState>()
        .update(window.label(), |job| job.custom_preset = Some(preset));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four numbered photos through an image preset are four conversions,
    /// each of the file that was picked. The same selection through a
    /// video preset is one clip.
    #[test]
    fn numbered_images_only_become_a_sequence_for_formats_with_a_timeline() {
        let dir = std::env::temp_dir().join(format!("offspring-inputs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let photos: Vec<PathBuf> = (1..=4).map(|n| dir.join(format!("IMG_{n:04}.jpg"))).collect();
        for p in &photos {
            std::fs::write(p, b"").unwrap();
        }
        let tool = SequenceTool::default();
        let mut preset = defaults::default_custom();

        preset.format = Format::Image;
        let inputs = resolve_inputs(photos[1..3].to_vec(), &preset, &tool);
        let picked: Vec<String> = inputs.iter().map(|i| i.display()).collect();
        assert_eq!(picked, [photos[1].display().to_string(), photos[2].display().to_string()]);

        preset.format = Format::Mp4;
        let inputs = resolve_inputs(photos.clone(), &preset, &tool);
        assert!(matches!(&inputs[..], [EncodeInput::Sequence { info, .. }] if info.frame_count == 4));

        std::fs::remove_dir_all(dir).unwrap();
    }
}
