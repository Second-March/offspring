//! Image-sequence detection + ffmpeg-input helpers.
//!
//! When the user right-clicks a single image file, we want to recognize
//! things like `render_0001.png` as one frame of a numbered sequence and
//! hand ffmpeg the whole run via its `image2` demuxer, instead of
//! converting the single frame. Detection is conservative:
//!
//!   * Input must be an image extension we know the demuxer handles.
//!   * The filename stem must end in N or more zero-padded digits, where
//!     N = `SequenceTool::min_digits`. A single `r01` (2 digits) version
//!     tag doesn't trigger detection at the default (4); a four-digit
//!     `_0001` does.
//!   * At least one sibling file must share the exact same stem prefix,
//!     same digit count, and same extension. One lone frame isn't a
//!     sequence.
//!
//! The stem comparison is exact-match by design — `file1_0001.png` and
//! `file2_0002.png` are different stems (`file1_` vs `file2_`), so they
//! are never collapsed into one sequence.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Image extensions ffmpeg's `image2` demuxer reliably reads via a
/// `%04d` pattern. Kept narrow — exotic formats (heic, avif) can be
/// added as demand appears, but silently auto-sequencing a .tga a user
/// didn't mean to batch is worse than not sequencing at all.
pub const IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "exr", "tif", "tiff", "bmp", "webp",
];

/// Everything ffmpeg needs to read the sequence back, plus enough
/// metadata for callers to name the output and log what was detected.
#[derive(Debug, Clone)]
pub struct SequenceInfo {
    /// Directory the frames live in (absolute).
    pub dir: PathBuf,
    /// Leading portion of the filename before the digit run, including
    /// any separator char like `_` or `.`. Empty is legal (pure digit
    /// filenames like `0001.png`).
    pub stem_prefix: String,
    /// Number of zero-padded digits in the frame number (e.g. 4 for
    /// `_0001`). ffmpeg needs this to build the `%04d` pattern.
    pub digits: u32,
    /// Lowercase extension without leading dot (`png`, `exr`).
    pub ext: String,
    /// First frame of the run — ffmpeg's `-start_number`.
    pub start_number: u32,
    /// Length of the run in frames, counting the ones in `missing`.
    pub frame_count: u32,
    /// Frame numbers inside the run that aren't on disk. ffmpeg's
    /// `image2` demuxer stops dead at the first of these and reports
    /// success, so a render with one dropped frame used to come out
    /// silently cut short. The encoder reads such runs through
    /// [`Self::concat_list`] instead.
    pub missing: Vec<u32>,
}

/// How many consecutive frames may be missing before the frames on
/// either side count as separate sequences. Wide enough to cover a few
/// dropped frames or a render stepped by 10; narrow enough that frames
/// 1–100 and 1001–1100 sharing a folder and a name stay apart.
const MAX_GAP: u32 = 10;

impl SequenceInfo {
    /// Path pattern ffmpeg expects after `-i`, e.g.
    /// `C:\work\render\render_%04d.png`. We stringify via `Path::join`
    /// so the separator matches the platform.
    ///
    /// The demuxer expands the WHOLE path as a pattern, not just the
    /// filename, so a literal `%` anywhere in it (a folder called
    /// `50% scale`) has to be doubled or ffmpeg can't find any frames.
    pub fn ffmpeg_input_pattern(&self) -> PathBuf {
        let escape = |s: &str| s.replace('%', "%%");
        let fname = format!(
            "{prefix}%0{digits}d.{ext}",
            prefix = escape(&self.stem_prefix),
            digits = self.digits,
            ext = self.ext,
        );
        PathBuf::from(escape(&self.dir.to_string_lossy())).join(fname)
    }

    /// The pattern as shown to the user, without ffmpeg's escaping.
    pub fn display_pattern(&self) -> String {
        self.dir
            .join(format!("{}%0{}d.{}", self.stem_prefix, self.digits, self.ext))
            .display()
            .to_string()
    }

    fn frame_path(&self, n: u32) -> PathBuf {
        self.dir.join(format!(
            "{prefix}{n:0width$}.{ext}",
            prefix = self.stem_prefix,
            width = self.digits as usize,
            ext = self.ext,
        ))
    }

    /// Listing for ffmpeg's concat demuxer with one entry per frame of
    /// the run, repeating the previous frame wherever one is missing so
    /// the clip keeps its length and timing.
    pub fn concat_list(&self) -> String {
        let mut out = String::from("ffconcat version 1.0\n");
        let mut on_disk = self.start_number;
        for n in self.start_number..self.start_number + self.frame_count {
            if self.missing.binary_search(&n).is_err() {
                on_disk = n;
            }
            out.push_str(&concat_entry(&self.frame_path(on_disk)));
        }
        out
    }

    /// Missing frames as compact ranges: `0011, 0015–0017`.
    pub fn missing_summary(&self) -> String {
        const MAX_SHOWN: usize = 6;
        let mut ranges: Vec<(u32, u32)> = Vec::new();
        for &n in &self.missing {
            match ranges.last_mut() {
                Some((_, end)) if *end + 1 == n => *end = n,
                _ => ranges.push((n, n)),
            }
        }
        let width = self.digits as usize;
        let mut out = ranges
            .iter()
            .take(MAX_SHOWN)
            .map(|&(a, b)| match a == b {
                true => format!("{a:0width$}"),
                false => format!("{a:0width$}–{b:0width$}"),
            })
            .collect::<Vec<_>>()
            .join(", ");
        if ranges.len() > MAX_SHOWN {
            out.push_str(", …");
        }
        out
    }

    /// Concrete path of the first frame, i.e. the pattern with
    /// `start_number` substituted in. ffprobe can't read a `%04d`
    /// pattern the way ffmpeg can, so anything that needs to inspect a
    /// sequence's actual pixels (the ProRes branch asking whether the
    /// source has alpha) probes this file instead.
    pub fn first_frame_path(&self) -> PathBuf {
        self.frame_path(self.start_number)
    }

    /// Stem to use when naming the output file — `render_0001.png`
    /// becomes `render` (trailing separator + digits stripped). Falls
    /// back to the prefix verbatim if it's empty or all-separator.
    pub fn output_stem(&self) -> String {
        let trimmed = self.stem_prefix.trim_end_matches(['_', '-', '.', ' ']);
        if trimmed.is_empty() {
            // Sequence like `0001.png` with no prefix — best we can do
            // is a generic name rather than silently writing to `.gif`.
            "sequence".to_string()
        } else {
            trimmed.to_string()
        }
    }
}

/// One `file '…'` line for ffmpeg's concat demuxer.
///
/// Everything inside single quotes is literal to that parser, backslashes
/// included, so the only character needing care is the quote itself:
/// close the quoted section, add an escaped quote, reopen it. Control
/// characters are dropped because a newline would start a new directive.
pub fn concat_entry(path: &Path) -> String {
    let quoted: String = path
        .to_string_lossy()
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('\'', r"'\''");
    format!("file '{quoted}'\n")
}

/// The run of frames around `n` in a sorted list, split wherever more
/// than [`MAX_GAP`] frames in a row are missing.
fn run_containing(frames: &[u32], n: u32) -> &[u32] {
    let Ok(at) = frames.binary_search(&n) else { return &[] };
    let splits_before = |i: &usize| frames[*i] - frames[*i - 1] > MAX_GAP + 1;
    let start = (1..=at).rev().find(splits_before).unwrap_or(0);
    let end = (at + 1..frames.len()).find(splits_before).unwrap_or(frames.len());
    &frames[start..end]
}

/// Cached `read_dir` listings, keyed by directory: `(file_stem, extension)`
/// for every regular file found.
///
/// Sequence detection has to look at a file's siblings, and both
/// [`collapse`] calls `detect_cached` once per selected path. Each call used to run its own
/// `read_dir` plus an `is_file()` stat per entry, so selecting 500
/// frames out of a 5,000-file render directory did 2.5 million
/// filesystem operations — on the thread handling the Tauri command,
/// which froze every window until it finished. One listing per
/// directory serves every file in it.
pub type DirCache = std::collections::HashMap<PathBuf, Vec<(String, String)>>;

fn dir_listing<'a>(cache: &'a mut DirCache, dir: &Path) -> &'a [(String, String)] {
    cache.entry(dir.to_path_buf()).or_insert_with(|| {
        let mut out: Vec<(String, String)> = Vec::new();
        let Ok(entries) = std::fs::read_dir(dir) else { return out };
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let Some(stem) = p.file_stem().and_then(OsStr::to_str) else { continue };
            let Some(ext) = p.extension().and_then(OsStr::to_str) else { continue };
            out.push((stem.to_string(), ext.to_string()));
        }
        out
    })
}

/// [`detect`] against a shared directory-listing cache. Prefer this when
/// detecting over more than one path.
pub fn detect_cached(
    path: &Path,
    min_digits: u32,
    cache: &mut DirCache,
) -> Option<SequenceInfo> {
    let ext = path.extension().and_then(OsStr::to_str)?.to_ascii_lowercase();
    if !IMAGE_EXTS.iter().any(|e| *e == ext) {
        return None;
    }
    let file_stem = path.file_stem().and_then(OsStr::to_str)?;
    let (prefix, digit_run) = split_trailing_digits(file_stem)?;
    if (digit_run.len() as u32) < min_digits {
        return None;
    }
    let dir = path.parent()?.to_path_buf();
    let digits = digit_run.len() as u32;

    // Scan siblings. We require an exact match on:
    //   prefix + <exactly `digits` ASCII digits> + "." + ext
    // Other digit counts (e.g. 5-digit frames in the same dir) are
    // treated as separate sequences and ignored — lets users keep
    // multiple render passes side-by-side without them getting merged.
    let mut frames: Vec<u32> = Vec::new();
    for (sib_stem, sib_ext) in dir_listing(cache, &dir) {
        if !sib_ext.eq_ignore_ascii_case(&ext) {
            continue;
        }
        let Some((sib_prefix, sib_digits)) = split_trailing_digits(sib_stem) else { continue };
        if sib_prefix != prefix || sib_digits.len() != digits as usize {
            continue;
        }
        if let Ok(n) = sib_digits.parse::<u32>() {
            frames.push(n);
        }
    }
    frames.sort_unstable();
    frames.dedup();
    let run = run_containing(&frames, digit_run.parse().ok()?);
    // Sequence requires ≥2 total frames (the triggering file plus at
    // least one sibling). A single-frame "sequence" is just a file.
    if run.len() < 2 {
        return None;
    }
    let (start_number, last) = (run[0], run[run.len() - 1]);
    let frame_count = last - start_number + 1;
    let missing = (start_number..=last)
        .filter(|n| run.binary_search(n).is_err())
        .collect();

    Some(SequenceInfo {
        dir,
        stem_prefix: prefix.to_string(),
        digits,
        ext,
        start_number,
        frame_count,
        missing,
    })
}

/// Split `"render_0042"` into `("render_", "0042")`. Returns None for
/// names that don't end in at least one ASCII digit. The digit run is
/// greedy — `v002_0042` splits into `("v002_", "0042")`, not `("v", "0020042")`.
fn split_trailing_digits(stem: &str) -> Option<(&str, &str)> {
    let bytes = stem.as_bytes();
    let mut i = bytes.len();
    while i > 0 && bytes[i - 1].is_ascii_digit() {
        i -= 1;
    }
    if i == bytes.len() {
        return None;
    }
    Some((&stem[..i], &stem[i..]))
}

/// Fold frames of the same sequence into one entry, so right-clicking a
/// selection of frames encodes the run once. Files that aren't part of a
/// sequence pass through with `None`.
pub fn collapse(files: Vec<PathBuf>, min_digits: u32) -> Vec<(PathBuf, Option<SequenceInfo>)> {
    let mut seen = std::collections::HashSet::new();
    // One directory listing shared across the whole selection. Without
    // it this loop re-scanned the containing directory once per selected
    // file, which is quadratic in a render folder.
    let mut cache = DirCache::new();
    files
        .into_iter()
        .filter_map(|f| match detect_cached(&f, min_digits, &mut cache) {
            Some(info) => seen.insert(info.first_frame_path()).then_some((f, Some(info))),
            None => Some((f, None)),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_trailing_digits() {
        assert_eq!(split_trailing_digits("render_0042"), Some(("render_", "0042")));
        assert_eq!(split_trailing_digits("0001"), Some(("", "0001")));
        assert_eq!(split_trailing_digits("v002_0042"), Some(("v002_", "0042")));
        assert_eq!(split_trailing_digits("render"), None);
        assert_eq!(split_trailing_digits("render_"), None);
    }

    #[test]
    fn output_stem_strips_separator() {
        let info = SequenceInfo {
            dir: PathBuf::from("/tmp"),
            stem_prefix: "render_".into(),
            digits: 4,
            ext: "png".into(),
            start_number: 1,
            frame_count: 10,
            missing: vec![],
        };
        assert_eq!(info.output_stem(), "render");
    }

    /// ffprobe can't read a `%04d` pattern, so anything inspecting a
    /// sequence's pixels needs the concrete first frame — zero-padded
    /// to the same width the pattern uses.
    #[test]
    fn first_frame_path_reinstates_the_padding() {
        let info = SequenceInfo {
            dir: PathBuf::from("/tmp"),
            stem_prefix: "shot_010.".into(),
            digits: 4,
            ext: "png".into(),
            start_number: 173,
            frame_count: 58,
            missing: vec![],
        };
        assert_eq!(
            info.first_frame_path(),
            PathBuf::from("/tmp").join("shot_010.0173.png")
        );
        assert_eq!(
            info.ffmpeg_input_pattern(),
            PathBuf::from("/tmp").join("shot_010.%04d.png")
        );
    }

    /// Empty files are enough: detection only looks at names.
    fn frames_on_disk(name: &str, numbers: &[u32]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("offspring-seq-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in numbers {
            std::fs::write(dir.join(format!("r_{n:04}.png")), b"").unwrap();
        }
        dir
    }

    fn detect(path: PathBuf) -> Option<SequenceInfo> {
        detect_cached(&path, 4, &mut DirCache::new())
    }

    #[test]
    fn missing_frames_are_reported_and_held() {
        let dir = frames_on_disk("gap", &[1, 2, 5]);
        let info = detect(dir.join("r_0002.png")).expect("a sequence");
        assert_eq!((info.start_number, info.frame_count), (1, 5));
        assert_eq!(info.missing, [3, 4]);
        assert_eq!(info.missing_summary(), "0003–0004");
        let expected: String = [1, 2, 2, 2, 5]
            .iter()
            .map(|n| concat_entry(&dir.join(format!("r_{n:04}.png"))))
            .collect();
        assert_eq!(info.concat_list(), format!("ffconcat version 1.0\n{expected}"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Two frame ranges under one name: clicking a frame in the second
    /// used to encode the first.
    #[test]
    fn a_far_away_range_is_a_separate_sequence() {
        let dir = frames_on_disk("ranges", &[1, 2, 3, 1001, 1002]);
        let info = detect(dir.join("r_1002.png")).expect("a sequence");
        assert_eq!((info.start_number, info.frame_count), (1001, 2));
        assert!(info.missing.is_empty());

        let picked = ["r_0001.png", "r_0003.png", "r_1001.png"].map(|n| dir.join(n));
        let starts: Vec<_> = collapse(picked.to_vec(), 4)
            .into_iter()
            .map(|(_, info)| info.unwrap().start_number)
            .collect();
        assert_eq!(starts, [1, 1001]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn percent_signs_are_escaped_for_the_demuxer_only() {
        let info = SequenceInfo {
            dir: PathBuf::from("/50% off"),
            stem_prefix: "a%b_".into(),
            digits: 4,
            ext: "png".into(),
            start_number: 1,
            frame_count: 2,
            missing: vec![],
        };
        assert_eq!(
            info.ffmpeg_input_pattern(),
            PathBuf::from("/50%% off").join("a%%b_%04d.png")
        );
        assert_eq!(info.first_frame_path(), PathBuf::from("/50% off").join("a%b_0001.png"));
    }

    #[test]
    fn concat_entries_only_escape_apostrophes() {
        assert_eq!(
            concat_entry(Path::new(r"\\nas\Bob's\a.gif")),
            r"file '\\nas\Bob'\''s\a.gif'".to_string() + "\n"
        );
    }

    #[test]
    fn output_stem_handles_bare_digits() {
        let info = SequenceInfo {
            dir: PathBuf::from("/tmp"),
            stem_prefix: "".into(),
            digits: 4,
            ext: "png".into(),
            start_number: 1,
            frame_count: 10,
            missing: vec![],
        };
        assert_eq!(info.output_stem(), "sequence");
    }
}
