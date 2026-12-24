//! Letting people know that there is a new version.
//!
//! Most people only ever use the right-click menu, so a notice inside the
//! app never reaches them. Once a week, while a conversion is running
//! anyway, this asks GitHub for the latest version. If that is newer, the
//! menus get one more line that opens the app, and it stays there until the
//! update is installed. Nothing is downloaded and nothing pops up.
//!
//! THIS IS THE ONLY REQUEST THE APP MAKES WITHOUT A CLICK. SECURITY.md, the
//! README and the website say exactly when it happens, so keep them in step.
//! It can be switched off in Settings, and Studio doesn't have it at all.
//!
//! The Windows 11 menu runs in Explorer and reads `found.latest` straight
//! from `update.json` (shell-ext/src/update.rs).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::presets::{self, Settings};
use crate::updates::{self, UpdateInfo};
use crate::{commands, jobs, paths};

const HOUR: u64 = 60 * 60;
const AFTER_AN_ANSWER: u64 = 7 * 24 * HOUR;
/// Offline, or GitHub had a bad moment.
const AFTER_A_FAILURE: u64 = 6 * HOUR;

#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq)]
struct Memory {
    /// Seconds since 1970.
    #[serde(default)]
    next_check: u64,
    /// The newer version that was found, if any.
    #[serde(default)]
    found: Option<UpdateInfo>,
}

impl Memory {
    /// A convenience, so a missing or damaged file just means starting over.
    fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    fn save(&self, path: &Path) -> Result<()> {
        presets::write_json_atomic(path, &serde_json::to_string_pretty(self)?)
    }

    /// A date further off than we ever set means the clock was wrong then
    /// or is now. Without this, one bad clock could end the checks for years.
    fn is_due(&self, now: u64) -> bool {
        now >= self.next_check || self.next_check > now + AFTER_AN_ANSWER
    }

    fn answered(&mut self, info: UpdateInfo, now: u64) {
        self.next_check = now + AFTER_AN_ANSWER;
        self.found = info.update_available.then_some(info);
    }

    /// What was found, as long as it is still news to this version.
    fn news(self, running: &str) -> Option<UpdateInfo> {
        let mut info = self.found.filter(|i| updates::is_newer(&i.latest, running))?;
        info.current = running.to_string();
        Some(info)
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// On unless switched off.
fn wanted(settings: &Settings) -> bool {
    settings.check_updates.unwrap_or(true)
}

/// The update to tell people about, if there is one.
pub fn current(settings: &Settings) -> Option<UpdateInfo> {
    if !wanted(settings) {
        return None;
    }
    Memory::load(&paths::update_path().ok()?).news(env!("CARGO_PKG_VERSION"))
}

/// Forget an update that has been installed since, or that nobody wants to
/// hear about any more. The Windows 11 menu can't tell by itself.
pub fn tidy(settings: &Settings) {
    let Ok(path) = paths::update_path() else { return };
    let mut memory = Memory::load(&path);
    if memory.found.is_some() && current(settings).is_none() {
        memory.found = None;
        if !wanted(settings) {
            // Look again soon after it is switched back on.
            memory.next_check = 0;
        }
        let _ = memory.save(&path);
    }
}

/// Take note of an answer from GitHub, whoever asked, and bring the menus
/// in line with it.
pub fn remember(app: &AppHandle, info: &UpdateInfo) {
    let (Ok(settings), Ok(path)) = (presets::load_settings(), paths::update_path()) else { return };
    if !wanted(&settings) {
        return;
    }
    let mut memory = Memory::load(&path);
    memory.answered(info.clone(), now());
    // The conversion may be over and the app about to quit. Hold it for the
    // few milliseconds this takes, not for the request before it.
    let hold = jobs::register("update-notice");
    if let Err(e) = memory.save(&path) {
        crate::dlog!("update notice: {e:#}");
    }
    let news = current(&settings);
    #[cfg(windows)]
    crate::integration::context_menu::show_update(news.as_ref().map(|i| i.latest.as_str()));
    let _ = app.emit("update-notice", news);
    drop(hold);
    commands::exit_if_idle(app);
}

/// Called when a conversion starts. Returns at once.
pub fn check_if_due(app: &AppHandle) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    // Settings that can't be read could say no, so that counts as no.
    let due = presets::load_settings().is_ok_and(|s| wanted(&s))
        && paths::update_path().is_ok_and(|p| Memory::load(&p).is_due(now()));
    if !due || BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        match updates::ask_github() {
            Ok(info) => {
                crate::dlog!("update notice: latest is {}", info.latest);
                remember(&app, &info);
            }
            Err(e) => {
                crate::dlog!("update notice: {e:#}");
                if let Ok(path) = paths::update_path() {
                    let mut memory = Memory::load(&path);
                    memory.next_check = now() + AFTER_A_FAILURE;
                    let _ = memory.save(&path);
                }
            }
        }
        BUSY.store(false, Ordering::SeqCst);
    });
}

/// For the windows that mention it.
#[tauri::command]
pub fn get_update_notice() -> Option<UpdateInfo> {
    current(&presets::load_settings().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(latest: &str, newer: bool) -> UpdateInfo {
        UpdateInfo { latest: latest.into(), update_available: newer, ..Default::default() }
    }

    #[test]
    fn asks_once_a_week() {
        let mut m = Memory::default();
        let day = 24 * HOUR;
        assert!(m.is_due(1_000 * day));
        m.answered(info("9.0.0", true), 1_000 * day);
        assert!(!m.is_due(1_000 * day + 1));
        assert!(!m.is_due(1_007 * day - 1));
        assert!(m.is_due(1_007 * day));
        // The clock was years ahead when it last asked.
        assert!(m.is_due(500 * day));
    }

    #[test]
    fn the_notice_ends_with_the_update() {
        let mut m = Memory::default();
        m.answered(info("9.0.0", true), 0);
        let news = m.clone().news("8.1.0").unwrap();
        assert_eq!((news.latest.as_str(), news.current.as_str()), ("9.0.0", "8.1.0"));
        assert_eq!(m.clone().news("9.0.0"), None);
        assert_eq!(m.clone().news("9.1.0"), None);
        // A release that was taken back.
        m.answered(info("8.1.0", false), 0);
        assert_eq!(m.found, None);
    }

    #[test]
    fn a_damaged_file_means_starting_over() {
        let path = std::env::temp_dir().join(format!("offspring-update-{}.json", std::process::id()));
        assert_eq!(Memory::load(&path), Memory::default());
        std::fs::write(&path, "{\"next_check\": 5, \"fou").unwrap();
        assert_eq!(Memory::load(&path), Memory::default());
        let mut m = Memory::default();
        m.answered(info("9.0.0", true), 7);
        m.save(&path).unwrap();
        assert_eq!(Memory::load(&path), m);
        // What the Windows 11 menu looks for.
        let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["found"]["latest"], "9.0.0");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn on_unless_switched_off() {
        assert!(wanted(&Settings::default()));
        assert!(!wanted(&Settings { check_updates: Some(false), ..Default::default() }));
        assert_eq!(current(&Settings { check_updates: Some(false), ..Default::default() }), None);
    }
}
