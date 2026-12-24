//! Legacy ("Show more options") right-click submenu via the user-hive
//! registry.
//!
//! Writes each of the two entries ("Offspring Presets", "Offspring
//! Tools") twice, under the same verb name:
//!
//! ```text
//! HKCU\Software\Classes\*\shell\OffspringTools                      one file
//!   MUIVerb                = "Offspring Tools"
//!   Icon                   = "<exe>,0"
//!   MultiSelectModel       = "Single"
//!   AppliesTo              = <not a document, archive, program, ...>
//!   ExtendedSubCommandsKey = "Offspring.Menu.Tools"
//!
//! HKCU\Software\Classes\AllFilesystemObjects\shell\OffspringTools   several files
//!   (same, except)
//!   MultiSelectModel       = "Player"
//!   ExtendedSubCommandsKey = "Offspring.Menu.Tools.Several"
//!
//! HKCU\Software\Classes\<ExtendedSubCommandsKey>\shell\NN_<verb>
//!   MUIVerb          = "<label>"
//!   MultiSelectModel = "Player"
//!   Icon             = "<icon>" (preset verbs only, if set)
//!   AppliesTo        = <files the entry works on>
//!   \command
//!     (Default) = "\"<exe>\" <subcommand> [--id <preset.id>] \"%1\""
//! ```
//!
//! ## Showing only what works on the clicked file
//!
//! Which entries work on what is decided in `menu_rules`, shared with the
//! shell extension. A static registry verb can only express part of it.
//! What Explorer does with these keys isn't documented in one place, so
//! this is what building its real menu showed (Windows 11, 26300):
//!
//!   * `AppliesTo` is checked against the clicked file only, never the
//!     rest of the selection. Keys under `SystemFileAssociations\.ext`
//!     behave the same. Either way a mixed selection can't be recognised.
//!   * One file and several can be told apart: when two association levels
//!     hold a verb of the same name, the upper one (`*`) wins if it
//!     applies, and `Single` doesn't apply to several files. That is why
//!     Merge and Compare only exist in the second flyout, and why the two
//!     verb names have to match.
//!   * Inside a flyout `AppliesTo` works, but `MultiSelectModel` doesn't
//!     hide anything.
//!
//! So the one-file flyouts are filtered exactly. The ones for several files
//! list everything, because the files we can't see might need it, unless a
//! song or a document was clicked (see `presumed_selection`).
//!
//! Every action verb (presets, merge, compare, grayscale, overlay,
//! custom) carries `MultiSelectModel=Player` so Explorer batches all
//! selected files into a single invocation — argv gets the right-clicked
//! file via `%1` plus every other selected path appended by the shell.
//! Offspring's CLI already accepts `files: Vec<PathBuf>` for each
//! subcommand and the progress window iterates them sequentially, so
//! multi-select "just works" end-to-end once the shell cooperates.
//!
//! The one verb that does NOT need `Player` is `Offspring settings` —
//! it takes no file argument.
//!
//! HKCU means no elevation, per-user install. `*` matches every file
//! type; `AllFilesystemObjects` also matches folders, which its filter
//! takes out again.
//!
//! This is NOT the Windows 11 modern (top-level) right-click menu. That
//! requires a COM shell extension packaged in an MSIX, which is a
//! separate opt-in behind its own Settings toggle.

use anyhow::{Context, Result};
use winreg::enums::*;
use winreg::RegKey;

use super::menu_rules::{
    Entry, FileKind, Selection, AUDIO_EXTS, GIF_EXTS, IMAGE_EXTS, NON_MEDIA_EXTS, SEQUENCE_EXTS,
    VIDEO_EXTS,
};
use crate::presets::{Format, Preset, Settings};

/// Two top-level verbs instead of one. The classic shell flyout cap
/// is much tighter than the documented 16 — empirically around 9-10
/// items on some Windows builds — and even one level of nesting
/// (the previous "Tools ►" sub-flyout) didn't reliably keep both
/// flyouts under the cap. Splitting the surface across two
/// top-level entries gives each its own item budget.
///
/// Layout in Explorer's right-click menu:
///
///   Offspring Presets ►       ← user-defined preset list + "Custom..."
///     GIF 420px LQ 20fps
///     ...
///     Custom...
///   Offspring Tools ►         ← built-in tool verbs + Settings
///     Greyscale
///     ...
///     Modify...
///     Offspring settings
// User-facing brand for menu labels — different between Studio and
// standard so a user with both installed can tell which build's
// menu they're invoking. Display strings only; the registry-level
// verb identifiers are namespaced separately below.
#[cfg(not(feature = "studio"))]
const BRAND: &str = "Offspring";
#[cfg(feature = "studio")]
const BRAND: &str = "Offspring Studio";

// Studio gets distinct verb + subkey identifiers so its registry
// entries don't collide with a standard install on the same user
// account. Rare scenario but technically possible (user trying both
// variants A/B), and the cost to handle is one cfg-gate each.
#[cfg(not(feature = "studio"))]
const ROOT_VERB_PRESETS: &str = "OffspringPresets";
#[cfg(not(feature = "studio"))]
const ROOT_VERB_TOOLS: &str = "OffspringTools";
#[cfg(feature = "studio")]
const ROOT_VERB_PRESETS: &str = "OffspringStudioPresets";
#[cfg(feature = "studio")]
const ROOT_VERB_TOOLS: &str = "OffspringStudioTools";

// Not `Offspring.SubCommands.*`, which is what Standard used up to 0.5.5:
// every Studio up to 0.5.5 deletes `Offspring.SubCommands.Tools` whenever it
// syncs. Someone with both who updates only Standard would keep losing the
// Tools flyout, so it has to live where an old Studio doesn't look.
#[cfg(not(feature = "studio"))]
const SUB_KEY_NAME_PRESETS: &str = "Offspring.Menu.Presets";
#[cfg(not(feature = "studio"))]
const SUB_KEY_NAME_TOOLS: &str = "Offspring.Menu.Tools";
#[cfg(feature = "studio")]
const SUB_KEY_NAME_PRESETS: &str = "OffspringStudio.SubCommands.Presets";
#[cfg(feature = "studio")]
const SUB_KEY_NAME_TOOLS: &str = "OffspringStudio.SubCommands.Tools";

/// Suffix of the flyouts used while several files are selected.
const SEVERAL: &str = ".Several";

/// Legacy keys from earlier versions when there was a single
/// "Offspring" top-level. We delete these on every sync so users
/// upgrading from the old layout don't end up with both menus
/// stacked on top of each other.
#[cfg(not(feature = "studio"))]
const LEGACY_ROOT_VERB: &str = "Offspring";
#[cfg(not(feature = "studio"))]
const LEGACY_SUB_KEY_NAME: &str = "Offspring.SubCommands";

fn current_exe_string() -> Result<String> {
    let exe = std::env::current_exe().context("getting current exe path")?;
    Ok(exe.to_string_lossy().into_owned())
}

/// Registry root holding the shared `ExePath` value.
///
/// Standard keeps the historical `Software\Offspring` spelling because
/// the shipped MSIX shell-extension DLL has that path compiled in — the
/// value is the contract between the two, and renaming it would break
/// every already-installed package.
///
/// Studio gets its own root. Both builds used to write here, so a
/// side-by-side install had Studio's `sync` overwrite `ExePath` with the
/// Studio binary — pointing Standard's shell extension at the wrong
/// app — and a Studio UNINSTALL then ran `delete_subkey_all` on the
/// shared key, leaving the Standard install's menu inert. Studio ships
/// no shell extension of its own, so it has nothing to lose by moving.
/// This mirrors how the verb and subkey identifiers below are already
/// namespaced per variant.
#[cfg(not(feature = "studio"))]
pub const APP_ROOT_KEY: &str = r"Software\Offspring";
#[cfg(feature = "studio")]
pub const APP_ROOT_KEY: &str = r"Software\Offspring Studio";

/// Publish the install path so the MSIX shell-extension DLL can resolve
/// offspring.exe without hard-coding a program-files path. The DLL runs
/// inside Explorer.exe, has no relation to our install directory, and
/// the MSIX package location isn't ours either — this registry value is
/// the contract between the two.
///
/// Deliberately NOT part of `sync()`, which is where it used to live.
/// `sync()` only runs when the CLASSIC menu is the active surface, so
/// with the modern menu enabled the value was never refreshed. Uninstall
/// removes the whole `Software\Offspring` key, so an uninstall/reinstall
/// cycle (or a reinstall to a different directory) with the modern menu
/// switched on left the shell extension pointing at a path that no
/// longer existed — every modern menu entry silently did nothing.
/// `sync_all` now calls this on every sync, whichever surface is active.
pub fn publish_exe_path() -> Result<()> {
    let exe = current_exe_string()?;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (root_key, _) = hkcu
        .create_subkey(APP_ROOT_KEY)
        .with_context(|| format!(r"creating HKCU\{APP_ROOT_KEY}"))?;
    root_key
        .set_value("ExePath", &exe)
        .context("writing ExePath")?;
    Ok(())
}

/// One row of a flyout.
struct Row {
    key: String,
    label: String,
    icon: Option<String>,
    /// Command line after the exe path.
    args: String,
    entry: Entry,
}

/// Write two top-level verbs ("Offspring Presets" + "Offspring Tools")
/// each with their own ExtendedSubCommandsKey flyout. Each flyout
/// stays well under the empirical ~10-item per-flyout cap that
/// trips up the classic shell.
pub fn sync(presets: &[Preset], settings: &Settings) -> Result<()> {
    // Start clean — easiest way to handle renames/removed presets is to
    // nuke the whole subtree and rebuild. These keys are entirely ours.
    let _ = cleanup();

    publish_exe_path()?;
    let (classes, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(CLASSES)
        .context("opening the user's file associations")?;
    let exe = current_exe_string()?;
    write_menus(&classes, &exe, presets, settings)?;
    #[cfg(not(feature = "studio"))]
    if let Some(update) = crate::update_notice::current(settings) {
        set_update(&classes, &exe, Some(&update.latest));
    }
    Ok(())
}

/// Add, change or remove the line about a new version, leaving the rest of
/// the menu alone: this runs in the middle of somebody's conversion. Does
/// nothing while the Windows 11 menu is used instead, which has its own.
#[cfg(not(feature = "studio"))]
pub fn show_update(version: Option<&str>) {
    if let (Ok(classes), Ok(exe)) = (
        RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(CLASSES, KEY_ALL_ACCESS),
        current_exe_string(),
    ) {
        set_update(&classes, &exe, version);
    }
}

#[cfg(not(feature = "studio"))]
fn set_update(classes: &RegKey, exe: &str, version: Option<&str>) {
    // Both flyouts, last in each: many people only ever open the presets.
    // Explorer shows 16 rows at most, so a long list of presets hides it
    // there. Better that than hiding one of the presets; Tools has room.
    for (sub_key, key) in [(SUB_KEY_NAME_PRESETS, "99_update"), (SUB_KEY_NAME_TOOLS, "zz_update")] {
        for sub_key in [sub_key.to_string(), format!("{sub_key}{SEVERAL}")] {
            if classes.open_subkey(&sub_key).is_err() {
                continue;
            }
            let Some(version) = version else {
                let _ = classes.delete_subkey_all(format!(r"{sub_key}\shell\{key}"));
                continue;
            };
            let row = Row {
                key: key.into(),
                // Same words as the Windows 11 menu (shell-ext/src/update.rs).
                label: format!("Update available ({version})"),
                icon: Some(format!("{exe},0")),
                args: "update".into(),
                entry: Entry::Visual,
            };
            // No filter: it belongs wherever the flyout itself shows.
            let _ = write_row(classes, &sub_key, &row, None, exe);
        }
    }
}

const CLASSES: &str = r"Software\Classes";

fn write_menus(classes: &RegKey, exe: &str, presets: &[Preset], settings: &Settings) -> Result<()> {
    let sequence = &settings.tools.sequence;
    let digits = sequence.enabled.then_some(sequence.min_digits);
    write_entry(
        classes, exe, ROOT_VERB_PRESETS, "Presets", SUB_KEY_NAME_PRESETS, &preset_rows(presets), digits,
    )?;
    write_entry(
        classes, exe, ROOT_VERB_TOOLS, "Tools", SUB_KEY_NAME_TOOLS, &tool_rows(settings), digits,
    )
}

fn preset_rows(presets: &[Preset]) -> Vec<Row> {
    // Preset verbs, zero-padded so Explorer's alphanumeric sort
    // preserves the user's preset order from the app.
    let mut rows: Vec<Row> = presets
        .iter()
        .filter(|p| p.enabled)
        .enumerate()
        .map(|(idx, preset)| Row {
            key: format!("{:02}_{}", idx + 1, sanitize_id(&preset.id)),
            label: preset.name.clone(),
            icon: preset.icon.clone().filter(|s| !s.is_empty()),
            args: format!("preset --id {} \"%1\"", preset.id),
            entry: entry_for(&preset.format),
        })
        .collect();
    // Trailing "Custom..." inside the Presets flyout. 99_ keeps it at
    // the bottom even with many user presets.
    rows.push(Row {
        key: "99_custom".into(),
        label: "Custom...".into(),
        icon: None,
        args: "custom \"%1\"".into(),
        entry: Entry::Visual,
    });
    rows
}

/// Goes by the format's spelling in presets.json, like the shell
/// extension, so there is one list of formats to keep up to date.
fn entry_for(format: &Format) -> Entry {
    let spelling = serde_json::to_value(format).unwrap_or_default();
    Entry::for_preset(spelling.as_str().unwrap_or_default())
}

fn tool_rows(settings: &Settings) -> Vec<Row> {
    // Tool entries. Order here = order in the flyout. The boolean is
    // the per-tool enabled flag; disabled tools are skipped (not
    // hidden via ECS_HIDDEN — that's a modern-menu concept; classic
    // menu just doesn't write them).
    let tools = &settings.tools;
    let mut rows: Vec<Row> = [
        (tools.grayscale.enabled,   "Greyscale",   "grayscale",   Entry::Visual),
        (tools.overlay.enabled,     "Overlay",     "overlay",     Entry::Visual),
        (tools.merge.enabled,       "Merge",       "merge",       Entry::Merge),
        (tools.compare.enabled,     "Compare",     "compare",     Entry::Compare),
        (tools.invert.enabled,      "Invert",      "invert",      Entry::Stills),
        (tools.make_square.enabled, "Make Square", "make-square", Entry::Stills),
        (tools.modify.enabled,      "Modify...",   "modify",      Entry::Visual),
    ]
    .into_iter()
    .filter(|(enabled, ..)| *enabled)
    .enumerate()
    .map(|(idx, (_, label, verb, entry))| Row {
        key: format!("{:02}_{}", idx + 1, sanitize_id(verb)),
        label: label.into(),
        icon: None,
        args: format!("{verb} \"%1\""),
        entry,
    })
    .collect();
    // "Offspring settings" anchored at the end of the Tools flyout.
    // `zz_` sorts after `01_..09_` numeric keys. No `%1` arg because
    // the Settings command opens the main UI regardless of selection.
    rows.push(Row {
        key: "zz_settings".into(),
        label: format!("{BRAND} settings"),
        icon: None,
        args: "settings".into(),
        entry: Entry::Visual,
    });
    rows
}

/// Write a top-level entry and its flyout, once for one file and once for
/// several.
fn write_entry(
    classes: &RegKey,
    exe: &str,
    verb: &str,
    label: &str,
    sub_key: &str,
    rows: &[Row],
    sequence_digits: Option<u32>,
) -> Result<()> {
    for several in [false, true] {
        let level = if several { "AllFilesystemObjects" } else { "*" };
        let sub_key = format!("{sub_key}{}", if several { SEVERAL } else { "" });

        // The entry shows wherever one of its rows does.
        let row_shows = |row: &Row, clicked| presumed_selection(clicked, several).allows(row.entry);
        let entry_shows = |clicked| rows.iter().any(|row| row_shows(row, clicked));
        let mut filter = vec![r#"System.ItemType:<>"Directory""#.to_string()];
        filter.extend(filter_out(|clicked| !entry_shows(clicked), sequence_digits));

        let path = format!(r"{level}\shell\{verb}");
        let (root, _) = classes
            .create_subkey(&path)
            .with_context(|| format!("creating {path}"))?;
        root.set_value("MUIVerb", &format!("{BRAND} {label}"))?;
        root.set_value("Icon", &format!("{exe},0"))?;
        root.set_value("MultiSelectModel", &if several { "Player" } else { "Single" })?;
        root.set_value("AppliesTo", &filter.join(" AND "))?;
        root.set_value("ExtendedSubCommandsKey", &sub_key)?;

        // Unrecognised files have no extension to filter by, but they get
        // whatever their number permits. A row that isn't even for them
        // (Merge and Compare, given one file) is left out altogether.
        for row in rows.iter().filter(|row| row_shows(row, FileKind::Unknown)) {
            let hidden = |clicked| entry_shows(clicked) && !row_shows(row, clicked);
            write_row(classes, &sub_key, row, filter_out(hidden, sequence_digits), exe)?;
        }
    }
    Ok(())
}

/// What to assume is selected when all we get to see is the clicked file.
/// The others could be anything, so they count as unrecognised. Songs and
/// documents are the exception: they are mostly selected among their own,
/// and assuming otherwise would list every tool for a whole album.
fn presumed_selection(clicked: FileKind, several: bool) -> Selection {
    let other = match clicked {
        FileKind::Audio | FileKind::NonMedia => clicked,
        _ => FileKind::Unknown,
    };
    std::iter::once(clicked).chain(several.then_some(other)).collect()
}

/// Write a leaf verb into a flyout. MultiSelectModel=Player tells
/// Explorer to batch all selected files into one invocation; `%1` gets
/// the right-clicked file and the shell appends the rest of the selection
/// as additional argv entries — clap's `files: Vec<PathBuf>` captures
/// them all.
fn write_row(
    classes: &RegKey,
    sub_key: &str,
    row: &Row,
    filter: Option<String>,
    exe: &str,
) -> Result<()> {
    let path = format!(r"{sub_key}\shell\{}", row.key);
    let (verb, _) = classes
        .create_subkey(&path)
        .with_context(|| format!("creating {path}"))?;
    verb.set_value("MUIVerb", &row.label)?;
    if row.args.contains("%1") {
        verb.set_value("MultiSelectModel", &"Player")?;
    }
    if let Some(icon) = &row.icon {
        verb.set_value("Icon", icon)?;
    }
    if let Some(filter) = filter {
        verb.set_value("AppliesTo", &filter)?;
    }
    let (cmd, _) = verb
        .create_subkey("command")
        .context("creating command subkey")?;
    cmd.set_value("", &format!("\"{exe}\" {}", row.args))?;
    Ok(())
}

/// `AppliesTo` that turns away the kinds of files `hidden` says yes to, or
/// `None` if there are none.
fn filter_out(hidden: impl Fn(FileKind) -> bool, sequence_digits: Option<u32>) -> Option<String> {
    let mut exts: Vec<&str> = [
        (FileKind::Video, VIDEO_EXTS),
        (FileKind::Gif, GIF_EXTS),
        (FileKind::Audio, AUDIO_EXTS),
        (FileKind::NonMedia, NON_MEDIA_EXTS),
    ]
    .into_iter()
    .filter(|(kind, _)| hidden(*kind))
    .flat_map(|(_, exts)| exts)
    .copied()
    .collect();
    let mut conditions = Vec::new();
    if hidden(FileKind::Still) {
        match sequence_digits {
            Some(digits) if !hidden(FileKind::Frame) => conditions.push(format!(
                "((NOT {}) OR ({}))",
                extension_is(IMAGE_EXTS),
                is_frame(digits)
            )),
            _ => exts.extend(IMAGE_EXTS),
        }
    }
    if !exts.is_empty() {
        conditions.push(format!("NOT {}", extension_is(&exts)));
    }
    (!conditions.is_empty()).then(|| conditions.join(" AND "))
}

fn extension_is(exts: &[&str]) -> String {
    any(exts.iter().map(|e| format!("System.FileExtension:=.{e}")))
}

/// The filter version of [`FileKind::Frame`]: an image whose name ends in
/// `digits` digits, tested one position at a time because wildcards have
/// no character classes.
///
/// `.????` stands for the extension. A `?` at the very end of a pattern
/// also matches nothing, so this covers extensions of three and four
/// letters. That same quirk is why the name can't be tested without its
/// extension: `*1?` matches `r1`, and every count comes out one too high.
fn is_frame(digits: u32) -> String {
    let digit_at = |from_end: usize| {
        let gap = "?".repeat(from_end);
        any((0..10).map(|d| format!(r#"System.FileName:~"*{d}{gap}.????""#)))
    };
    std::iter::once(extension_is(SEQUENCE_EXTS))
        .chain((0..digits.max(1) as usize).map(digit_at))
        .collect::<Vec<_>>()
        .join(" AND ")
}

fn any(conditions: impl Iterator<Item = String>) -> String {
    format!("({})", conditions.collect::<Vec<_>>().join(" OR "))
}

/// Remove our entire registry subtree from both the current layout
/// (two entries, each for one file and for several) and any earlier
/// layout we might be upgrading from (single "Offspring" entry, single
/// sub-flyout, etc).
/// Safe to call when nothing is installed — missing keys are ignored.
/// Does NOT remove `HKCU\Software\Offspring` (the shared ExePath key
/// read by the shell-ext DLL) because the MSIX integration may still
/// need it; `integration::cleanup_all` is what fully removes it at
/// uninstall time.
pub fn cleanup() -> Result<()> {
    if let Ok(classes) =
        RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(CLASSES, KEY_ALL_ACCESS)
    {
        remove_menus(&classes);
    }
    Ok(())
}

fn remove_menus(classes: &RegKey) {
    let remove = |path: String| {
        let _ = classes.delete_subkey_all(path);
    };
    // Current layout.
    for verb in [ROOT_VERB_PRESETS, ROOT_VERB_TOOLS] {
        remove(format!(r"*\shell\{verb}"));
        remove(format!(r"AllFilesystemObjects\shell\{verb}"));
    }
    for sub_key in [SUB_KEY_NAME_PRESETS, SUB_KEY_NAME_TOOLS] {
        remove(sub_key.to_string());
        remove(format!("{sub_key}{SEVERAL}"));
    }
    // Earlier layouts. Standard only: they are all Standard's, and Studio
    // removing them as well is what emptied the Tools flyout of a Standard
    // install next to it.
    #[cfg(not(feature = "studio"))]
    {
        // Two entries, up to 0.5.5
        remove("Offspring.SubCommands.Presets".to_string());
        remove("Offspring.SubCommands.Tools".to_string());
        // Single top-level layout (everything under one Offspring entry)
        remove(format!(r"*\shell\{LEGACY_ROOT_VERB}"));
        remove(LEGACY_SUB_KEY_NAME.to_string());
        // Even older top-level multi-file verbs (0.3.27)
        remove(r"*\shell\OffspringMerge".to_string());
        remove(r"*\shell\OffspringCompare".to_string());
    }
}

/// Registry key names can't contain `\`, so scrub anything dangerous from
/// the preset id before using it as part of a key name. Preset ids are
/// normally already safe (ascii + underscores) but this is a cheap hedge.
fn sanitize_id(id: &str) -> String {
    id.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for `HKCU\Software\Classes`, so that tests never touch
    /// the menu of whoever runs them.
    struct Classes(RegKey, String);

    impl Classes {
        fn new(test: &str) -> Self {
            let path = format!(r"Software\Offspring-test-{test}-{}", std::process::id());
            let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&path).unwrap();
            Self(key, path)
        }

        fn value(&self, path: &str, name: &str) -> Option<String> {
            self.0.open_subkey(path).ok()?.get_value(name).ok()
        }

        fn rows(&self, sub_key: &str) -> Vec<String> {
            let shell = self.0.open_subkey(format!(r"{sub_key}\shell")).unwrap();
            shell.enum_keys().map(Result::unwrap).collect()
        }
    }

    impl Drop for Classes {
        fn drop(&mut self) {
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.1);
        }
    }

    fn written(test: &str) -> Classes {
        let classes = Classes::new(test);
        let presets = crate::defaults::default_presets();
        write_menus(&classes.0, r"C:\o\offspring.exe", &presets, &Settings::default()).unwrap();
        classes
    }

    #[test]
    fn one_file_and_several_get_their_own_flyouts() {
        let c = written("layout");
        for (verb, sub_key) in [
            (ROOT_VERB_PRESETS, SUB_KEY_NAME_PRESETS),
            (ROOT_VERB_TOOLS, SUB_KEY_NAME_TOOLS),
        ] {
            let one = format!(r"*\shell\{verb}");
            let several = format!(r"AllFilesystemObjects\shell\{verb}");
            assert_eq!(c.value(&one, "MultiSelectModel").unwrap(), "Single");
            assert_eq!(c.value(&several, "MultiSelectModel").unwrap(), "Player");
            assert_eq!(c.value(&one, "ExtendedSubCommandsKey").unwrap(), sub_key);
            assert_eq!(
                c.value(&several, "ExtendedSubCommandsKey").unwrap(),
                format!("{sub_key}{SEVERAL}")
            );
            assert!(c.value(&one, "AppliesTo").unwrap().contains(":=.docx"));
        }

        // Same rows in the same order, except the two that need a second
        // file.
        assert_eq!(c.rows(SUB_KEY_NAME_PRESETS), c.rows(&format!("{SUB_KEY_NAME_PRESETS}{SEVERAL}")));
        let mut tools = c.rows(&format!("{SUB_KEY_NAME_TOOLS}{SEVERAL}"));
        assert!(tools.iter().any(|t| t.ends_with("_merge")));
        tools.retain(|t| !t.ends_with("_merge") && !t.ends_with("_compare"));
        assert_eq!(c.rows(SUB_KEY_NAME_TOOLS), tools);
    }

    #[test]
    fn rows_run_the_same_commands_as_ever() {
        let c = written("commands");
        let command = |key: &str| {
            c.value(&format!(r"{SUB_KEY_NAME_TOOLS}\shell\{key}\command"), "").unwrap()
        };
        assert_eq!(command("01_grayscale"), r#""C:\o\offspring.exe" grayscale "%1""#);
        assert_eq!(command("zz_settings"), r#""C:\o\offspring.exe" settings"#);
        let first = &c.rows(SUB_KEY_NAME_PRESETS)[0];
        let command = c.value(&format!(r"{SUB_KEY_NAME_PRESETS}\shell\{first}\command"), "").unwrap();
        assert_eq!(
            command,
            format!(r#""C:\o\offspring.exe" preset --id {} "%1""#, &first[3..])
        );
    }

    #[test]
    #[cfg(not(feature = "studio"))]
    fn the_update_line_comes_and_goes_by_itself() {
        let c = written("update");
        let flyouts = [
            (SUB_KEY_NAME_PRESETS.to_string(), "99_update"),
            (format!("{SUB_KEY_NAME_PRESETS}{SEVERAL}"), "99_update"),
            (SUB_KEY_NAME_TOOLS.to_string(), "zz_update"),
            (format!("{SUB_KEY_NAME_TOOLS}{SEVERAL}"), "zz_update"),
        ];
        let before: Vec<_> = flyouts.iter().map(|(f, _)| c.rows(f)).collect();
        for version in ["0.7.0", "0.8.0"] {
            set_update(&c.0, r"C:\o\offspring.exe", Some(version));
            for ((flyout, key), before) in flyouts.iter().zip(&before) {
                let rows = c.rows(flyout);
                assert_eq!(rows.last().unwrap(), key);
                assert_eq!(&rows[..rows.len() - 1], before);
                let row = format!(r"{flyout}\shell\{key}");
                assert_eq!(c.value(&row, "MUIVerb").unwrap(), format!("Update available ({version})"));
                assert_eq!(c.value(&row, "AppliesTo"), None);
                assert_eq!(c.value(&format!(r"{row}\command"), "").unwrap(), r#""C:\o\offspring.exe" update"#);
            }
        }
        set_update(&c.0, "o.exe", None);
        assert_eq!(flyouts.iter().map(|(f, _)| c.rows(f)).collect::<Vec<_>>(), before);

        // With the Windows 11 menu on there is nothing here to add it to.
        remove_menus(&c.0);
        set_update(&c.0, "o.exe", Some("0.7.0"));
        assert!(c.0.open_subkey(SUB_KEY_NAME_PRESETS).is_err());
    }

    #[test]
    fn cleanup_leaves_nothing_behind() {
        let c = written("cleanup");
        for old in [
            r"*\shell\Offspring\x",
            r"Offspring.SubCommands\shell\01_x",
            r"Offspring.SubCommands.Presets\shell\01_x",
            r"Offspring.SubCommands.Tools\shell\01_x",
            r"*\shell\OffspringMerge\command",
            r"*\shell\OffspringCompare\command",
        ] {
            c.0.create_subkey(old).unwrap();
        }
        // Someone else's entry has to survive.
        c.0.create_subkey(r"*\shell\Anchorpoint\command").unwrap();
        remove_menus(&c.0);

        let left = |path: &str| -> Vec<String> {
            c.0.open_subkey(path).unwrap().enum_keys().map(Result::unwrap).collect()
        };
        // Studio must not touch the keys of a Standard install.
        let studio = cfg!(feature = "studio");
        assert_eq!(left("").len(), if studio { 5 } else { 2 }, "{:?}", left(""));
        assert_eq!(left(r"*\shell").len(), if studio { 4 } else { 1 });
        assert!(left(r"*\shell").contains(&"Anchorpoint".to_string()));
        assert!(left(r"AllFilesystemObjects\shell").is_empty());
    }

    #[test]
    fn studio_and_standard_keep_out_of_each_others_keys() {
        let c = Classes::new("variants");
        let (verb, menus): (_, &[&str]) = if cfg!(feature = "studio") {
            ("Offspring", &["Offspring.Menu", "Offspring.SubCommands"])
        } else {
            ("OffspringStudio", &["OffspringStudio.SubCommands"])
        };
        for key in ["Presets", "Tools"] {
            c.0.create_subkey(format!(r"*\shell\{verb}{key}")).unwrap();
            for menu in menus {
                c.0.create_subkey(format!(r"{menu}.{key}\shell")).unwrap();
            }
        }
        remove_menus(&c.0);
        assert_eq!(c.rows("*").len(), 2);
        for key in ["Presets", "Tools"] {
            for menu in menus {
                assert!(c.0.open_subkey(format!("{menu}.{key}")).is_ok(), "{menu}.{key}");
            }
        }
    }

    /// What Studio 0.5.5 deletes each time it syncs. That one is out there
    /// and can't be fixed, so a Standard install has to survive it.
    #[test]
    #[cfg(not(feature = "studio"))]
    fn a_0_5_5_studio_cannot_break_this_menu() {
        let c = written("old-studio");
        let (presets, tools) = (c.rows(SUB_KEY_NAME_PRESETS), c.rows(SUB_KEY_NAME_TOOLS));
        for path in [
            r"*\shell\OffspringStudioPresets",
            r"*\shell\OffspringStudioTools",
            "OffspringStudio.SubCommands.Presets",
            "OffspringStudio.SubCommands.Tools",
            r"*\shell\Offspring",
            "Offspring.SubCommands",
            "Offspring.SubCommands.Tools",
            r"*\shell\OffspringMerge",
            r"*\shell\OffspringCompare",
        ] {
            let _ = c.0.delete_subkey_all(path);
        }
        for verb in [ROOT_VERB_PRESETS, ROOT_VERB_TOOLS] {
            for level in ["*", "AllFilesystemObjects"] {
                let sub_key = c.value(&format!(r"{level}\shell\{verb}"), "ExtendedSubCommandsKey").unwrap();
                assert!(!c.rows(&sub_key).is_empty(), "{sub_key}");
            }
        }
        assert_eq!(c.rows(SUB_KEY_NAME_PRESETS), presets);
        assert_eq!(c.rows(SUB_KEY_NAME_TOOLS), tools);
    }

    #[test]
    fn rows_are_filtered_by_what_they_work_on() {
        let c = written("filters");
        let filter = |sub_key: &str, key: &str| {
            assert!(c.rows(sub_key).iter().any(|r| r == key), "{key}");
            c.value(&format!(r"{sub_key}\shell\{key}"), "AppliesTo")
        };
        // Nothing to filter for a tool that takes whatever gets this far.
        assert_eq!(filter(SUB_KEY_NAME_TOOLS, "01_grayscale"), None);
        let invert = c.rows(SUB_KEY_NAME_TOOLS).into_iter().find(|r| r.ends_with("_invert")).unwrap();
        let invert = filter(SUB_KEY_NAME_TOOLS, &invert).unwrap();
        assert!(invert.starts_with("NOT ("));
        assert!(invert.contains(":=.mp4") && invert.contains(":=.gif") && !invert.contains(":=.png"));

        // Stills are let through to a GIF preset if they look like frames.
        let hidden = |kind| kind == FileKind::Still;
        let frames = filter_out(hidden, Some(2)).unwrap();
        assert!(frames.contains(r#"System.FileName:~"*7.????""#));
        assert!(frames.contains(r#"System.FileName:~"*7?.????""#));
        assert!(!frames.contains(r#""*7??.????""#));
        // With sequences off there are no frames to let through.
        assert_eq!(filter_out(hidden, None), Some(format!("NOT {}", extension_is(IMAGE_EXTS))));
        assert_eq!(filter_out(|_| false, Some(4)), None);
    }

    #[test]
    fn songs_only_get_an_entry_with_an_audio_preset_in_it() {
        let c = written("audio");
        let shows_on_songs = |c: &Classes, level: &str, verb: &str| {
            let filter = c.value(&format!(r"{level}\shell\{verb}"), "AppliesTo").unwrap();
            assert!(filter.contains(":=.docx"));
            !filter.contains(":=.mp3")
        };
        for level in ["*", "AllFilesystemObjects"] {
            assert!(!shows_on_songs(&c, level, ROOT_VERB_TOOLS));
        }

        let row = |key: &str, entry| Row {
            key: key.into(),
            label: key.into(),
            icon: None,
            args: "x \"%1\"".into(),
            entry,
        };
        let rows = [row("01_mp3", Entry::Audio), row("02_mp4", Entry::Timeline)];
        for (n, expected) in [(1, true), (0, false)] {
            let c = Classes::new(&format!("audio{n}"));
            let rows = &rows[1 - n..];
            write_entry(&c.0, "o.exe", "V", "Presets", "Sub", rows, Some(4)).unwrap();
            for (level, sub_key) in [("*", "Sub".to_string()), ("AllFilesystemObjects", format!("Sub{SEVERAL}"))] {
                assert_eq!(shows_on_songs(&c, level, "V"), expected);
                // The video preset has to be hidden on songs by itself once
                // the entry above it isn't.
                let video = c.value(&format!(r"{sub_key}\shell\02_mp4"), "AppliesTo");
                assert_eq!(video.is_some_and(|f| f.contains(":=.mp3")), expected);
            }
        }
    }

    #[test]
    fn every_preset_format_is_known_to_the_rules() {
        assert_eq!(entry_for(&Format::Gif), Entry::Timeline);
        assert_eq!(entry_for(&Format::Mp4), Entry::Timeline);
        assert_eq!(entry_for(&Format::ProRes), Entry::Timeline);
        assert_eq!(entry_for(&Format::Image), Entry::Stills);
    }

    /// The rules only hold as long as they describe what the encoder does.
    #[test]
    fn the_rules_know_the_same_image_types_as_the_encoder() {
        let is_image = |ext: &str| {
            crate::ffmpeg::is_image_path(std::path::Path::new(&format!("a.{ext}")))
        };
        for ext in IMAGE_EXTS {
            assert!(is_image(ext), "{ext}");
        }
        for ext in [VIDEO_EXTS, GIF_EXTS, AUDIO_EXTS, NON_MEDIA_EXTS].concat() {
            assert!(!is_image(ext), "{ext}");
        }
        assert_eq!(SEQUENCE_EXTS, crate::sequence::IMAGE_EXTS);
    }
}
