//! `GetState` for every entry: is it switched on in Settings, and can it
//! do anything for the selected files?

use windows::core::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;

use crate::menu_rules::{Entry, FileKind, Selection};
use crate::presets::{load_presets, load_settings, Settings, ToolsSettings};

/// State of a preset or Custom, which have no switch of their own.
pub fn state(items: Option<&IShellItemArray>, entry: Entry) -> Result<u32> {
    tool_state(items, entry, |_| true)
}

/// State of a tool: hidden while `enabled` says it's off in Settings.
pub fn tool_state(
    items: Option<&IShellItemArray>,
    entry: Entry,
    enabled: impl Fn(&ToolsSettings) -> bool,
) -> Result<u32> {
    let settings = load_settings();
    shown_if(enabled(&settings.tools) && allows(items, &[entry], &settings))
}

/// State of a top-level entry that lists the presets: hidden when none of
/// them has any use for the files. On a song that depends on there being
/// an audio preset.
pub fn presets_root_state(items: Option<&IShellItemArray>) -> Result<u32> {
    let mut entries = vec![Entry::Visual]; // Custom
    entries.extend(
        load_presets()
            .iter()
            .filter(|p| p.enabled)
            .map(|p| Entry::for_preset(&p.format)),
    );
    shown_if(allows(items, &entries, &load_settings()))
}

fn shown_if(shown: bool) -> Result<u32> {
    Ok(if shown { ECS_ENABLED.0 } else { ECS_HIDDEN.0 } as u32)
}

/// Is any of `entries` of use for the selection?
///
/// When `items` is `None` we treat that as "Explorer didn't tell us the
/// selection" rather than "the selection is empty". Inside a nested
/// sub-flyout (Tools ▶ Greyscale) Win11 sometimes skips passing the
/// `IShellItemArray` down to leaf `GetState` calls; treating that as an
/// empty selection rendered the entire Tools flyout empty. Invoke still
/// gets a real array, so the worst case is an entry that answers with an
/// error message.
fn allows(items: Option<&IShellItemArray>, entries: &[Entry], settings: &Settings) -> bool {
    let Some(items) = items else { return true };
    let Ok(count) = (unsafe { items.GetCount() }) else { return true };
    let sequence = &settings.tools.sequence;
    let digits = sequence.enabled.then_some(sequence.min_digits);
    let selection: Selection = (0..count)
        .map(|i| match item_name(items, i) {
            Some(name) => FileKind::of(&name, digits),
            None => FileKind::Unknown,
        })
        .collect();
    entries.iter().any(|e| selection.allows(*e))
}

/// The item's name within its folder. Unlike the display name this always
/// has the extension, whatever Explorer is set to show, and unlike the
/// filesystem path it also exists for items inside a .zip or on a phone.
fn item_name(items: &IShellItemArray, index: u32) -> Option<String> {
    unsafe {
        let item = items.GetItemAt(index).ok()?;
        let raw = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok()?;
        let name = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as _));
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::child::ChildCommand;
    use crate::presets::Preset;
    use crate::{presets_root::PresetsRootCommand, root::RootCommand, tools_root::ToolsRootCommand};
    use std::path::{Path, PathBuf};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

    /// Empty files are enough: only names are looked at.
    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Self {
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
            let dir = std::env::temp_dir().join(format!("offspring-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        /// The array Explorer would hand us for these files.
        fn select(&self, names: &[&str]) -> IShellItemArray {
            let pidls: Vec<_> = names
                .iter()
                .map(|n| {
                    let path: &Path = &self.0.join(n);
                    std::fs::write(path, b"").unwrap();
                    let pidl = unsafe { ILCreateFromPathW(&HSTRING::from(path.as_os_str())) };
                    assert!(!pidl.is_null(), "{n}");
                    pidl.cast_const()
                })
                .collect();
            let items = unsafe { SHCreateShellItemArrayFromIDLists(&pidls).unwrap() };
            pidls.iter().for_each(|p| unsafe { ILFree(Some(*p)) });
            assert_eq!(unsafe { items.GetCount() }.unwrap() as usize, names.len());
            items
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn is_shown(command: &IExplorerCommand, items: Option<&IShellItemArray>) -> bool {
        unsafe { command.GetState(items, false) }.unwrap() == ECS_ENABLED.0 as u32
    }

    fn preset(format: &str) -> IExplorerCommand {
        ChildCommand::new_preset(Preset {
            id: "p".into(),
            name: "p".into(),
            enabled: true,
            icon: None,
            format: format.into(),
        })
        .into()
    }

    #[test]
    fn presets_follow_the_selected_files() {
        let folder = Folder::new("presets");
        let presets = ["webm", "image", "audio"].map(|f| (f, preset(f)));
        for (names, expected) in [
            (&["clip.mp4"][..], &["webm", "audio"][..]),
            (&["anim.gif"], &["webm"]),
            (&["photo.heic"], &["image"]),
            (&["song.mp3"], &["audio"]),
            (&["odd.xyz"], &["webm", "image", "audio"]),
            (&["photo.png", "clip.mp4"], &["webm", "image", "audio"]),
            (&["photo.png", "photo.jpg"], &["image"]),
            (&["notes.docx"], &[]),
        ] {
            let items = folder.select(names);
            let shown: Vec<_> = presets
                .iter()
                .filter(|(_, p)| is_shown(p, Some(&items)))
                .map(|(format, _)| *format)
                .collect();
            assert_eq!(shown, expected, "{names:?}");
        }
        assert!(presets.iter().all(|(_, p)| is_shown(p, None)));
    }

    #[test]
    fn top_level_entries_stay_off_other_peoples_files() {
        let folder = Folder::new("roots");
        let roots: [IExplorerCommand; 3] = [
            RootCommand::new().into(),
            PresetsRootCommand::new().into(),
            ToolsRootCommand::new().into(),
        ];
        let documents = folder.select(&["notes.docx", "data.zip"]);
        let with_clip = folder.select(&["notes.docx", "clip.mp4"]);
        for root in &roots {
            assert!(!is_shown(root, Some(&documents)));
            assert!(is_shown(root, Some(&with_clip)));
            assert!(is_shown(root, None));
        }
    }

    #[test]
    fn a_top_level_entry_needs_one_row_of_use() {
        let folder = Folder::new("rows");
        let song = folder.select(&["song.mp3"]);
        let shown = |entries: &[Entry]| allows(Some(&song), entries, &Settings::default());
        assert!(!shown(&[Entry::Visual, Entry::Timeline]));
        assert!(shown(&[Entry::Visual, Entry::Audio]));
        // No tool takes sound, whatever presets there are.
        assert!(!is_shown(&ToolsRootCommand::new().into(), Some(&song)));
    }

    /// Settings are passed in here, so the outcome doesn't depend on what
    /// the person running the tests has switched on.
    #[test]
    fn the_sequence_setting_decides_what_a_frame_is() {
        let folder = Folder::new("frames");
        let items = folder.select(&["shot.0001.png"]);
        let mut settings = Settings::default();
        let shown = |s: &Settings| allows(Some(&items), &[Entry::Timeline], s);
        assert!(shown(&settings));
        settings.tools.sequence.min_digits = 5;
        assert!(!shown(&settings));
        settings.tools.sequence.min_digits = 4;
        settings.tools.sequence.enabled = false;
        assert!(!shown(&settings));
    }

    #[test]
    fn a_tool_switched_off_stays_hidden() {
        let folder = Folder::new("off");
        let items = folder.select(&["clip.mp4"]);
        let state = |on: bool| tool_state(Some(&items), Entry::Visual, |_| on).unwrap();
        assert_eq!(state(true), ECS_ENABLED.0 as u32);
        assert_eq!(state(false), ECS_HIDDEN.0 as u32);
        assert_eq!(tool_state(None, Entry::Visual, |_| false).unwrap(), ECS_HIDDEN.0 as u32);
    }
}
