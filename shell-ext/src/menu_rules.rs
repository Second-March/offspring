//! Which right-click entries can do anything for a given selection.
//!
//! Both Windows menus go by these rules. The shell extension asks
//! [`Selection::allows`] directly; the app compiles this same file (see
//! `src-tauri/src/integration/mod.rs`) and turns the answers into the
//! registry filters of the classic menu. It has to stay free of anything
//! beyond `std` for that to work. The macOS picker has its own copy of
//! the rules in `src/routes/pick/+page.svelte`.
//!
//! The rules mirror what the encoder refuses to do, so an entry is hidden
//! only when picking it could do nothing but report an error. Anything we
//! don't recognise gets the full menu.

use std::path::Path;

/// Stills, as far as the encoder is concerned: `ffmpeg::is_image_path`.
pub const IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "avif", "bmp", "tif", "tiff", "exr", "heic", "heif",
];

/// Stills that can be frames of a numbered sequence:
/// `sequence::IMAGE_EXTS`.
pub const SEQUENCE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "exr", "tif", "tiff", "bmp", "webp",
];

pub const VIDEO_EXTS: &[&str] = &[
    "mp4", "m4v", "mov", "qt", "avi", "divx", "mkv", "webm", "wmv", "asf", "flv", "f4v",
    "mpg", "mpeg", "mpe", "m1v", "m2v", "mpv", "ts", "mts", "m2ts", "m2t", "tod", "mod",
    "mxf", "vob", "ogv", "ogm", "3gp", "3g2", "dv", "rm", "rmvb", "wtv", "insv", "lrv",
    "mjpg", "mjpeg", "nut", "y4m", "ivf", "h264", "264", "h265", "265", "hevc",
];

/// Moving pictures that never have sound.
pub const GIF_EXTS: &[&str] = &["gif", "apng"];

pub const AUDIO_EXTS: &[&str] = &[
    "mp3", "m4a", "aac", "wav", "flac", "ogg", "opus", "wma", "aif", "aiff",
];

/// Files Offspring has no business appearing on. Only list a type here if
/// ffmpeg certainly can't use it: everything missing from all the lists
/// keeps the full menu.
pub const NON_MEDIA_EXTS: &[&str] = &[
    // Documents
    "doc", "docx", "docm", "dot", "dotx", "rtf", "odt", "pdf", "txt", "md", "log", "tex",
    "csv", "tsv", "xls", "xlsx", "xlsm", "xlsb", "ods", "ppt", "pptx", "pptm", "odp",
    "epub", "mobi", "pages", "numbers", "key", "one", "pub", "vsdx", "eml", "msg", "ics", "vcf",
    // Archives and disk images
    "zip", "rar", "7z", "tar", "gz", "tgz", "bz2", "xz", "zst", "cab", "iso", "dmg", "vhd", "vhdx",
    // Shortcuts. The menu passes on the shortcut itself, not its target.
    "lnk", "url", "pif", "website", "appref-ms",
    // Programs and system files
    "exe", "msi", "msix", "msixbundle", "appx", "appxbundle", "apk", "dll", "sys", "ocx", "scr",
    "bat", "cmd", "ps1", "psm1", "sh", "wsh", "reg", "ttf", "otf", "ttc", "woff", "woff2",
    // Code and data
    "json", "xml", "yaml", "yml", "toml", "ini", "cfg", "conf", "html", "htm", "css", "scss",
    "js", "mjs", "cjs", "jsx", "tsx", "svelte", "vue", "py", "ipynb", "rb", "rs", "go", "java",
    "jar", "kt", "swift", "c", "h", "cpp", "hpp", "cs", "php", "lua", "sql", "db", "sqlite",
    // Project files and assets of creative apps
    "blend", "c4d", "ma", "mb", "max", "hip", "hiplc", "hipnc", "fbx", "obj", "mtl", "gltf", "glb",
    "stl", "abc", "usd", "usda", "usdc", "usdz", "vdb", "aep", "aepx", "aet", "prproj", "drp",
    "comp", "nk", "ai", "indd", "eps", "fig", "sketch", "xd", "cube", "srt", "vtt", "ass",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Video,
    Gif,
    Audio,
    /// A still on its own.
    Still,
    /// A still whose name ends in enough digits to be part of a sequence.
    /// Only the name is looked at: listing the folder to check for
    /// siblings would stall the menu on a slow network drive.
    Frame,
    /// Known, and nothing we can work on.
    NonMedia,
    /// Not on any list, or Explorer couldn't tell us its name.
    Unknown,
}

impl FileKind {
    /// Classify a file name or path. `sequence_digits` is the Sequence
    /// tool's `min_digits`, or `None` while that tool is switched off.
    pub fn of(name: &str, sequence_digits: Option<u32>) -> FileKind {
        let path = Path::new(name);
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return FileKind::Unknown;
        };
        let ext = ext.to_ascii_lowercase();
        let on = |list: &[&str]| list.contains(&ext.as_str());
        if on(IMAGE_EXTS) {
            let digits = path
                .file_stem()
                .and_then(|s| s.to_str())
                .map_or(0, |s| s.bytes().rev().take_while(u8::is_ascii_digit).count());
            match sequence_digits {
                Some(min) if on(SEQUENCE_EXTS) && digits >= min.max(1) as usize => FileKind::Frame,
                _ => FileKind::Still,
            }
        } else if on(VIDEO_EXTS) {
            FileKind::Video
        } else if on(GIF_EXTS) {
            FileKind::Gif
        } else if on(AUDIO_EXTS) {
            FileKind::Audio
        } else if on(NON_MEDIA_EXTS) {
            FileKind::NonMedia
        } else {
            FileKind::Unknown
        }
    }
}

/// What a menu entry does, in as much detail as its visibility needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// Works on anything with a picture: Custom, Greyscale, Overlay and
    /// Modify.
    Visual,
    /// Writes a moving picture: a GIF, MP4, WebM or ProRes preset.
    Timeline,
    /// Only takes stills: image presets, Invert and Make Square.
    Stills,
    /// Writes sound: an audio preset.
    Audio,
    Merge,
    Compare,
}

impl Entry {
    /// `format` is `Preset.format` as spelled in presets.json. One we
    /// don't know (a file written by a newer version) shows on anything
    /// with a picture.
    pub fn for_preset(format: &str) -> Entry {
        match format {
            "gif" | "mp4" | "webm" | "prores" => Entry::Timeline,
            "image" => Entry::Stills,
            "audio" => Entry::Audio,
            _ => Entry::Visual,
        }
    }
}

/// How many files of each kind are selected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    video: usize,
    gif: usize,
    audio: usize,
    still: usize,
    frame: usize,
    unknown: usize,
}

impl FromIterator<FileKind> for Selection {
    fn from_iter<I: IntoIterator<Item = FileKind>>(kinds: I) -> Self {
        let mut s = Selection::default();
        for kind in kinds {
            match kind {
                FileKind::Video => s.video += 1,
                FileKind::Gif => s.gif += 1,
                FileKind::Audio => s.audio += 1,
                FileKind::Still => s.still += 1,
                FileKind::Frame => s.frame += 1,
                FileKind::NonMedia => {}
                FileKind::Unknown => s.unknown += 1,
            }
        }
        s
    }
}

impl Selection {
    /// Can `entry` work on at least one of the selected files?
    ///
    /// Merge needs something that moves and, like Compare, a second file
    /// to go with it.
    pub fn allows(&self, entry: Entry) -> bool {
        let moving = self.video + self.gif + self.unknown;
        let stills = self.still + self.frame;
        match entry {
            Entry::Visual => moving + stills > 0,
            Entry::Timeline => moving + self.frame > 0,
            Entry::Stills => stills + self.unknown > 0,
            Entry::Audio => self.audio + self.video + self.unknown > 0,
            Entry::Merge => moving > 0 && moving + stills >= 2,
            Entry::Compare => moving + stills >= 2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Entry; 6] = [
        Entry::Visual,
        Entry::Timeline,
        Entry::Stills,
        Entry::Audio,
        Entry::Merge,
        Entry::Compare,
    ];

    /// The entries shown for `files`, with sequences on at 4 digits.
    fn shown(files: &[&str]) -> Vec<Entry> {
        let s: Selection = files.iter().map(|f| FileKind::of(f, Some(4))).collect();
        ALL.into_iter().filter(|e| s.allows(*e)).collect()
    }

    #[test]
    fn single_files_get_what_works_on_them() {
        use Entry::*;
        for f in ["clip.mp4", "CLIP.MOV"] {
            assert_eq!(shown(&[f]), [Visual, Timeline, Audio], "{f}");
        }
        assert_eq!(shown(&["anim.gif"]), [Visual, Timeline]);
        for f in ["photo.png", "IMG_0001.HEIC"] {
            assert_eq!(shown(&[f]), [Visual, Stills], "{f}");
        }
        assert_eq!(shown(&["shot_0001.png"]), [Visual, Timeline, Stills]);
        assert_eq!(shown(&["song.mp3"]), [Audio]);
        for f in ["notes.docx", "data.zip", "setup.EXE", r"C:\a.b\notes.pdf"] {
            assert!(shown(&[f]).is_empty(), "{f}");
        }
    }

    #[test]
    fn unrecognised_files_keep_everything_one_file_can_use() {
        use Entry::*;
        for f in ["odd.xyz", "no_extension", r"C:\a.png\file"] {
            assert_eq!(shown(&[f]), [Visual, Timeline, Stills, Audio], "{f}");
        }
        assert_eq!(shown(&["odd.xyz", "odd.xyz"]), ALL);
    }

    #[test]
    fn several_files_of_one_kind() {
        use Entry::*;
        assert_eq!(shown(&["a.mp4", "b.mov"]), [Visual, Timeline, Audio, Merge, Compare]);
        assert_eq!(shown(&["a.gif", "b.gif"]), [Visual, Timeline, Merge, Compare]);
        assert_eq!(shown(&["a.png", "b.jpg"]), [Visual, Stills, Compare]);
        assert_eq!(shown(&["a.mp3", "b.wav"]), [Audio]);
        assert!(shown(&["a.docx", "b.zip"]).is_empty());
    }

    #[test]
    fn mixed_selections_show_what_works_on_at_least_one_file() {
        assert_eq!(shown(&["a.mp4", "b.png"]), ALL);
        assert_eq!(shown(&["b.png", "a.mp4"]), ALL);
        // Neither a document nor a song is a second file to merge or
        // compare with.
        assert_eq!(shown(&["a.mp3", "b.mp4"]), shown(&["b.mp4"]));
        assert_eq!(shown(&["a.docx", "b.mp4"]), shown(&["b.mp4"]));
        assert_eq!(shown(&["a.docx", "b.png"]), shown(&["b.png"]));
    }

    #[test]
    fn an_empty_selection_shows_nothing() {
        assert!(shown(&[]).is_empty());
    }

    #[test]
    fn frames_need_enough_trailing_digits() {
        let kind = |f, d| FileKind::of(f, d);
        for f in ["shot_0001.png", "shot.0001.exr", "0001.jpeg", "r_12345.TIFF"] {
            assert_eq!(kind(f, Some(4)), FileKind::Frame, "{f}");
        }
        for f in ["shot_v02.png", "shot_001.png", "0001_final.png", "shot.png"] {
            assert_eq!(kind(f, Some(4)), FileKind::Still, "{f}");
        }
        assert_eq!(kind("shot_v02.png", Some(2)), FileKind::Frame);
        // Zero would otherwise make every still a frame.
        assert_eq!(kind("shot.png", Some(0)), FileKind::Still);
        assert_eq!(kind("shot_0001.png", None), FileKind::Still);
        // The sequence reader takes neither AVIF nor iPhone photos.
        assert_eq!(kind("shot_0001.avif", Some(4)), FileKind::Still);
        assert_eq!(kind("IMG_0001.HEIC", Some(4)), FileKind::Still);
    }

    #[test]
    fn presets_are_told_apart_by_format() {
        for (format, entry) in [
            ("gif", Entry::Timeline),
            ("mp4", Entry::Timeline),
            ("webm", Entry::Timeline),
            ("prores", Entry::Timeline),
            ("image", Entry::Stills),
            ("audio", Entry::Audio),
            ("", Entry::Visual),
        ] {
            assert_eq!(Entry::for_preset(format), entry, "{format}");
        }
    }

    #[test]
    fn no_extension_is_on_two_lists_or_misspelled() {
        let mut all: Vec<&str> =
            [IMAGE_EXTS, VIDEO_EXTS, GIF_EXTS, AUDIO_EXTS, NON_MEDIA_EXTS].concat();
        assert!(all
            .iter()
            .all(|e| e.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))));
        assert!(SEQUENCE_EXTS.iter().all(|e| IMAGE_EXTS.contains(e)));
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
    }
}
