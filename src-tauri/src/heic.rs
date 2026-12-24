//! iPhone photos.
//!
//! A `.heic` isn't one picture but a grid of 512-pixel tiles (48 of them
//! for a 12 MP photo), often with a depth map and an HDR gain map stored
//! alongside. ffmpeg stitches the grid together on its own, but only when
//! nothing else is asked of it: add a `-vf` and it refuses, use a
//! `-filter_complex` and it hands over a single tile. So the photo is
//! decoded once to a scratch bitmap and every tool works from that.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use anyhow::{bail, Context, Result};

use crate::ffmpeg::{hide_console, TempFile, FFPROBE_FILENAME};

pub fn is_heic(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("heic") || e.eq_ignore_ascii_case("heif"))
}

thread_local! {
    /// Decoded photos, by original path. Each encode job runs on a thread
    /// of its own, so its files go when the job does.
    static DECODED: RefCell<HashMap<PathBuf, TempFile>> = RefCell::new(HashMap::new());
}

/// The photo last opened in a Modify window. Its commands (size, preview,
/// then the encode) each run on a thread of their own and would otherwise
/// all decode the same file again.
static SHARED: Mutex<Option<(PathBuf, TempFile)>> = Mutex::new(None);

/// Path of a bitmap holding the full photo, decoding it on first use.
pub fn decoded(ffmpeg: &Path, photo: &Path) -> Result<PathBuf> {
    if let Some(done) = DECODED.with(|d| d.borrow().get(photo).map(|t| t.0.clone())) {
        return Ok(done);
    }
    if let Some((path, file)) = &*SHARED.lock().unwrap_or_else(|e| e.into_inner()) {
        if path == photo {
            return Ok(file.0.clone());
        }
    }
    // BMP rather than PNG: it is only read once or twice, and packing 24
    // million pixels takes longer than decoding them.
    let bitmap = TempFile::new("photo", "bmp");
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-v", "error", "-y", "-i"])
        .arg(photo)
        .args(["-frames:v", "1", "-update", "1"])
        .arg(&bitmap.0);
    run(cmd).context("This photo couldn't be read")?;

    // An FFmpeg that can't put the tiles together hands back one of them,
    // without a word.
    let whole = match (grid_size(ffmpeg, photo), bitmap_size(&bitmap.0)) {
        (Grid::Unknown, _) => false,
        // Either way round: the photo's rotation is applied on decode.
        (Grid::Tiles(w, h), Some(got)) => got == (w, h) || got == (h, w),
        _ => true,
    };
    if !whole {
        bail!(
            "This version of FFmpeg is too old to read iPhone photos. \
             Update it under Settings → FFmpeg."
        );
    }

    let result = if is_display_p3(photo) {
        // iPhones record in Display P3, and none of our outputs carry a
        // colour profile, so the wider colours would be read as sRGB and
        // look dull. Convert them for real. (A build without zscale keeps
        // the photo as it is: slightly dull beats not at all.)
        let srgb = TempFile::new("photo", "srgb.bmp");
        let mut cmd = Command::new(ffmpeg);
        cmd.args(["-v", "error", "-y", "-i"])
            .arg(&bitmap.0)
            .args([
                "-vf",
                "format=gbrp,zscale=pin=smpte432:tin=iec61966-2-1:min=gbr:p=bt709:t=iec61966-2-1:m=gbr,format=bgr24",
            ])
            .args(["-update", "1"])
            .arg(&srgb.0);
        if run(cmd).is_ok() { srgb } else { bitmap }
    } else {
        bitmap
    };
    let path = result.0.clone();
    DECODED.with(|d| d.borrow_mut().insert(photo.to_path_buf(), result));
    Ok(path)
}

/// Drop this thread's decoded photos. A batch calls it between files: a
/// 48 MP photo takes tens of megabytes, and a few hundred add up.
pub fn forget_decoded() {
    DECODED.with(|d| d.borrow_mut().clear());
}

/// Hand this thread's decoded photo on to whichever thread wants it next,
/// in place of the one shared before.
pub fn share_decoded() {
    if let Some(entry) = DECODED.with(|d| d.borrow_mut().drain().next()) {
        *SHARED.lock().unwrap_or_else(|e| e.into_inner()) = Some(entry);
    }
}

/// Delete the shared photo; statics aren't dropped when the app quits.
pub fn forget_shared() {
    SHARED.lock().unwrap_or_else(|e| e.into_inner()).take();
}

fn run(mut cmd: Command) -> Result<()> {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    hide_console(&mut cmd);
    let out = cmd.output().context("starting ffmpeg")?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

enum Grid {
    /// Size of the picture the tiles make up.
    Tiles(u32, u32),
    /// Stored whole, or there is no ffprobe to ask.
    None,
    /// ffprobe is from before FFmpeg knew about grids.
    Unknown,
}

fn grid_size(ffmpeg: &Path, photo: &Path) -> Grid {
    let mut cmd = Command::new(ffmpeg.with_file_name(FFPROBE_FILENAME));
    // `stream_group` is asked for only because ffprobe 7 leaves the
    // components out without it.
    cmd.args(["-v", "error", "-show_entries", "stream_group=index:stream_group_component=width,height"])
        .args(["-of", "default=nw=1"])
        .arg(photo)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    hide_console(&mut cmd);
    let Ok(out) = cmd.output() else { return Grid::None };
    if !out.status.success() {
        return Grid::Unknown;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let first = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.trim().parse().ok());
    match (first("width="), first("height=")) {
        (Some(w), Some(h)) => Grid::Tiles(w, h),
        _ => Grid::None,
    }
}

/// Width and height from a BMP's fixed-position header.
fn bitmap_size(bitmap: &Path) -> Option<(u32, u32)> {
    let mut head = [0u8; 26];
    std::fs::File::open(bitmap).ok()?.read_exact(&mut head).ok()?;
    let at = |i: usize| i32::from_le_bytes(head[i..i + 4].try_into().unwrap()).unsigned_abs();
    Some((at(18), at(22)))
}

/// Does the photo's embedded profile say Display P3? ffmpeg doesn't pass
/// the profile on, but its name is stored as UTF-16 near the file's start.
fn is_display_p3(photo: &Path) -> bool {
    let mut head = Vec::new();
    let read = std::fs::File::open(photo).and_then(|f| f.take(256 * 1024).read_to_end(&mut head));
    let name: Vec<u8> = "Display P3".bytes().flat_map(|b| [0, b]).collect();
    read.is_ok() && head.windows(name.len()).any(|w| w == name)
}
