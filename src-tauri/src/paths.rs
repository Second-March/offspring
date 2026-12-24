use anyhow::{Context, Result};
use std::path::PathBuf;

// Studio uses a distinct profile folder so the two variants can be
// installed side-by-side without sharing presets, FFmpeg paths, or
// logs. This matters because a studio user may have explicitly
// pointed at a separate ffmpeg.exe path and doesn't want the
// standard build clobbering it.
#[cfg(not(feature = "studio"))]
const PROFILE_DIR_NAME: &str = "Offspring";
#[cfg(feature = "studio")]
const PROFILE_DIR_NAME: &str = "Offspring Studio";

pub fn data_dir() -> Result<PathBuf> {
    let mut p = dirs::data_dir().context("no APPDATA directory")?;
    p.push(PROFILE_DIR_NAME);
    // Propagate rather than `.ok()`. Swallowing this made an unwritable
    // profile directory indistinguishable from a fresh install: every
    // `load_*` saw "no file here" and handed back defaults, and every
    // save then failed separately with a bare OS errno and no hint that
    // the directory itself was the problem.
    std::fs::create_dir_all(&p)
        .with_context(|| format!("creating profile directory {}", p.display()))?;
    Ok(p)
}

pub fn local_data_dir() -> Result<PathBuf> {
    let mut p = dirs::data_local_dir().context("no LOCALAPPDATA directory")?;
    p.push(PROFILE_DIR_NAME);
    std::fs::create_dir_all(&p)
        .with_context(|| format!("creating profile directory {}", p.display()))?;
    Ok(p)
}

pub fn presets_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("presets.json"))
}

pub fn custom_last_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("custom_last.json"))
}

pub fn settings_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("settings.json"))
}

/// What the last look for a new version found. The Windows 11 menu reads it
/// too, so it lives next to the presets.
#[cfg(not(feature = "studio"))]
pub fn update_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("update.json"))
}

pub fn ffmpeg_managed_path() -> Result<PathBuf> {
    // Windows: %LOCALAPPDATA%\Offspring\ffmpeg\bin\ffmpeg.exe
    //   (matches the upstream archive layout — top-level dir holds bin/)
    // macOS:   ~/Library/Application Support/Offspring/ffmpeg/bin/ffmpeg
    //   (we mirror the bin/ subdir for consistency even though the
    //   Mac archive is just a flat binary — bootstrap extracts it
    //   into bin/ for symmetry across platforms)
    let base = local_data_dir()?.join("ffmpeg").join("bin");
    #[cfg(windows)]
    let exe = base.join("ffmpeg.exe");
    #[cfg(not(windows))]
    let exe = base.join("ffmpeg");
    Ok(exe)
}

/// Scratch directory for encode intermediates — palette PNGs, concat
/// lists, anything we don't want living next to the user's source files.
/// Source folders on OneDrive/Dropbox/network shares are read-only or
/// racy on write; keeping temps under LOCALAPPDATA sidesteps that.
pub fn tmp_dir() -> Result<PathBuf> {
    let p = local_data_dir()?.join("tmp");
    std::fs::create_dir_all(&p).ok();
    Ok(p)
}

/// Delete scratch files left behind by earlier runs: preview stills (the
/// Modify dialog shows them until it closes, so nothing else can) and
/// whatever a crash or a killed process didn't get to clean up. A day's
/// grace keeps anything a running encode might still be reading.
pub fn clean_tmp_dir() {
    const MAX_AGE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
    let Ok(entries) = tmp_dir().and_then(|d| Ok(std::fs::read_dir(d)?)) else { return };
    for entry in entries.flatten() {
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > MAX_AGE);
        if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[allow(dead_code)]
pub fn icons_dir() -> Result<PathBuf> {
    let p = data_dir()?.join("icons");
    std::fs::create_dir_all(&p).ok();
    Ok(p)
}

/// Windows SendTo folder. macOS has no equivalent (the conceptual
/// analogue is the Services menu, populated via Info.plist instead
/// of by writing .lnk shortcuts to a folder). Gated to Windows so
/// the macOS build doesn't carry a dead helper.
#[cfg(windows)]
pub fn sendto_dir() -> Result<PathBuf> {
    let mut p = dirs::data_dir().context("no APPDATA directory")?;
    p.push("Microsoft");
    p.push("Windows");
    p.push("SendTo");
    Ok(p)
}

/// Where we record which SendTo shortcut filenames we've created. We used to
/// recognize our own shortcuts by a shared "Offspring - " filename prefix, but
/// the user asked for shorter names. Without a marker we can't tell our .lnks
/// apart from unrelated SendTo entries, so we track them ourselves.
#[cfg(windows)]
pub fn sendto_manifest_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("sendto-manifest.json"))
}
