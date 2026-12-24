//! Spawn `offspring.exe` with the right CLI args when the user picks a
//! preset from the flyout.
//!
//! Explorer hands us an `IShellItemArray` of the selected items; we
//! convert those to filesystem paths, build the command-line, and
//! launch. Fire-and-forget — the child runs independently and we
//! return quickly so the menu animation doesn't hitch.

use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Command;

use windows::core::PCWSTR;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

use crate::presets::read_exe_path;

/// Pull every filesystem path out of an `IShellItemArray`. Items that
/// don't have a filesystem path — entries inside a .zip, an MTP camera,
/// an FTP site, a search-results view — can't be handed to ffmpeg and
/// are skipped.
///
/// Skipping used to be silent, and that quietly changed what the user
/// asked for: every tool gates its menu visibility on the RAW
/// `GetCount()` but then acts on this filtered list, so a five-item
/// selection with one unresolvable entry converted four files and said
/// nothing, and a two-item Merge could arrive at the app with one path
/// and fail with a message that doesn't match what the user selected.
/// One notice per invocation is cheap and only appears in a case that
/// genuinely can't be serviced.
pub fn items_to_paths(items: Option<&IShellItemArray>) -> Vec<PathBuf> {
    let Some(arr) = items else { return Vec::new() };
    let count = unsafe { arr.GetCount().unwrap_or(0) };
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        unsafe {
            if let Ok(item) = arr.GetItemAt(i) {
                if let Ok(pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                    if !pwstr.is_null() {
                        let s = pwstr.to_string().unwrap_or_default();
                        if !s.is_empty() {
                            out.push(PathBuf::from(s));
                        }
                        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as _));
                    }
                }
            }
        }
    }

    let skipped = count as usize - out.len();
    if skipped > 0 {
        let text = if out.is_empty() {
            format!(
                "Offspring can't work on {} of the selected item{}.\n\n\
                 They have no location on disk — items inside a .zip, on a \
                 camera or phone, or in a search-results view have to be \
                 copied to a folder first.",
                skipped,
                if skipped == 1 { "" } else { "s" }
            )
        } else {
            format!(
                "Skipping {} of the selected item{} — {} ha{} no location on \
                 disk (inside a .zip, on a camera or phone, or in a \
                 search-results view).\n\n\
                 Continuing with the other {}.",
                skipped,
                if skipped == 1 { "" } else { "s" },
                if skipped == 1 { "it" } else { "they" },
                if skipped == 1 { "s" } else { "ve" },
                out.len()
            )
        };
        message_box(&text);
    }
    out
}

/// Show a modal notice. The only channel available from inside
/// Explorer's process.
fn message_box(text: &str) {
    let mut text_w: Vec<u16> = text.encode_utf16().collect();
    text_w.push(0);
    let mut caption_w: Vec<u16> = "Offspring".encode_utf16().collect();
    caption_w.push(0);
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text_w.as_ptr()),
            PCWSTR(caption_w.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// Surface a failed `CreateProcess` instead of swallowing it.
///
/// Every launcher below used to end in `let _ = cmd.spawn();`. When the
/// spawn failed — offspring.exe uninstalled or moved while the stale
/// `ExePath` registry value still pointed at it, or blocked by policy —
/// the menu entry simply did nothing, forever, with no way for the user
/// to tell that anything was wrong.
///
/// A message box is the only channel available from inside Explorer's
/// process, and this only fires on a genuinely broken install, not on
/// any normal path.
fn report_spawn_failure(result: std::io::Result<std::process::Child>, exe: &str) {
    let Err(e) = result else { return };
    let text = format!(
        "Offspring couldn't start.\n\n{}\n\nTried to run:\n{}\n\n\
         Reinstalling Offspring will repair this.",
        e, exe
    );
    message_box(&text);
}

/// Longest file list handed to one process, in UTF-16 units. Windows caps
/// a whole command line at 32,767; the difference leaves room for the exe
/// path, the verb and a preset id.
const MAX_FILE_ARGS: usize = 30_000;

/// Split a selection into groups that each fit on one command line.
///
/// A few hundred frames of a render are enough to go over, and
/// CreateProcess then fails outright — which used to surface as a message
/// telling the user to reinstall. The app folds instances that start
/// together into one job, so the groups still arrive as one selection.
fn command_line_groups(files: &[PathBuf]) -> Vec<&[PathBuf]> {
    let mut groups = Vec::new();
    let (mut start, mut used) = (0, 0);
    for (i, f) in files.iter().enumerate() {
        // Two quotes and a separating space.
        let cost = f.as_os_str().encode_wide().count() + 3;
        if used + cost > MAX_FILE_ARGS && i > start {
            groups.push(&files[start..i]);
            (start, used) = (i, 0);
        }
        used += cost;
    }
    if start < files.len() {
        groups.push(&files[start..]);
    }
    groups
}

fn spawn(verb: &[&str], files: &[PathBuf]) {
    let Some(exe) = read_exe_path() else { return };
    for group in command_line_groups(files) {
        let result = Command::new(&exe).args(verb).args(group).spawn();
        let failed = result.is_err();
        report_spawn_failure(result, &exe);
        if failed {
            return;
        }
    }
}

pub fn spawn_preset(preset_id: &str, files: &[PathBuf]) {
    spawn(&["preset", "--id", preset_id], files);
}

pub fn spawn_custom(files: &[PathBuf]) {
    spawn(&["custom"], files);
}

pub fn spawn_merge(files: &[PathBuf]) {
    spawn(&["merge"], files);
}

pub fn spawn_grayscale(files: &[PathBuf]) {
    spawn(&["grayscale"], files);
}

pub fn spawn_compare(files: &[PathBuf]) {
    spawn(&["compare"], files);
}

pub fn spawn_overlay(files: &[PathBuf]) {
    spawn(&["overlay"], files);
}

pub fn spawn_invert(files: &[PathBuf]) {
    spawn(&["invert"], files);
}

pub fn spawn_make_square(files: &[PathBuf]) {
    spawn(&["make-square"], files);
}

pub fn spawn_modify(files: &[PathBuf]) {
    spawn(&["modify"], files);
}

/// Launch the main Offspring UI (the Settings window). No file args —
/// the CLI `settings` verb ignores any selection and always shows the
/// configuration surface.
pub fn spawn_settings() {
    let Some(exe) = read_exe_path() else { return };
    let mut cmd = Command::new(&exe);
    cmd.arg("settings");
    report_spawn_failure(cmd.spawn(), &exe);
}

/// Open the app on the update it found.
pub fn spawn_update() {
    let Some(exe) = read_exe_path() else { return };
    let mut cmd = Command::new(&exe);
    cmd.arg("update");
    report_spawn_failure(cmd.spawn(), &exe);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_selections_are_split_without_losing_or_reordering_files() {
        let files: Vec<PathBuf> = (0..1000)
            .map(|n| PathBuf::from(format!(r"D:\renders\project\shot_010\beauty\shot_010_beauty.{n:04}.png")))
            .collect();
        let groups = command_line_groups(&files);
        assert!(groups.len() > 1);
        for g in &groups {
            let len: usize = g.iter().map(|f| f.as_os_str().len() + 3).sum();
            assert!(len <= MAX_FILE_ARGS, "{len}");
        }
        assert_eq!(groups.concat(), files);
    }

    #[test]
    fn a_normal_selection_stays_in_one_process() {
        assert_eq!(command_line_groups(&[PathBuf::from("a.mp4"), PathBuf::from("b.mp4")]).len(), 1);
        assert!(command_line_groups(&[]).is_empty());
    }
}
