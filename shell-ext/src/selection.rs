//! `GetState` for every entry: is it switched on in Settings, and can it
//! do anything for the selected files?

use windows::core::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;

use crate::menu_rules::{Entry, FileKind, Selection};
use crate::presets::{load_settings, Settings, ToolsSettings};

/// State of the top-level entries, the presets and Custom, which have no
/// switch of their own.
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
    let shown = enabled(&settings.tools) && allows(items, entry, &settings);
    Ok(if shown { ECS_ENABLED.0 } else { ECS_HIDDEN.0 } as u32)
}

/// When `items` is `None` we treat that as "Explorer didn't tell us the
/// selection" rather than "the selection is empty". Inside a nested
/// sub-flyout (Tools ▶ Greyscale) Win11 sometimes skips passing the
/// `IShellItemArray` down to leaf `GetState` calls; treating that as an
/// empty selection rendered the entire Tools flyout empty. Invoke still
/// gets a real array, so the worst case is an entry that answers with an
/// error message.
fn allows(items: Option<&IShellItemArray>, entry: Entry, settings: &Settings) -> bool {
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
    selection.allows(entry)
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
        let (gif, png) = (preset("gif"), preset("image"));
        for (names, gif_shown, png_shown) in [
            (&["clip.mp4"][..], true, false),
            (&["photo.png"], false, true),
            (&["odd.xyz"], true, true),
            (&["photo.png", "clip.mp4"], true, true),
            (&["photo.png", "photo.jpg"], false, true),
            (&["notes.docx"], false, false),
        ] {
            let items = folder.select(names);
            assert_eq!(is_shown(&gif, Some(&items)), gif_shown, "gif, {names:?}");
            assert_eq!(is_shown(&png, Some(&items)), png_shown, "png, {names:?}");
        }
        assert!(is_shown(&gif, None) && is_shown(&png, None));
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

    /// Settings are passed in here, so the outcome doesn't depend on what
    /// the person running the tests has switched on.
    #[test]
    fn the_sequence_setting_decides_what_a_frame_is() {
        let folder = Folder::new("frames");
        let items = folder.select(&["shot.0001.png"]);
        let mut settings = Settings::default();
        assert!(allows(Some(&items), Entry::Timeline, &settings));
        settings.tools.sequence.min_digits = 5;
        assert!(!allows(Some(&items), Entry::Timeline, &settings));
        settings.tools.sequence.min_digits = 4;
        settings.tools.sequence.enabled = false;
        assert!(!allows(Some(&items), Entry::Timeline, &settings));
    }

    #[test]
    fn a_tool_switched_off_stays_hidden() {
        let folder = Folder::new("off");
        let items = folder.select(&["clip.mp4"]);
        let state = |on: bool| tool_state(Some(&items), Entry::Trim, |_| on).unwrap();
        assert_eq!(state(true), ECS_ENABLED.0 as u32);
        assert_eq!(state(false), ECS_HIDDEN.0 as u32);
        assert_eq!(tool_state(None, Entry::Trim, |_| false).unwrap(), ECS_HIDDEN.0 as u32);
    }
}
