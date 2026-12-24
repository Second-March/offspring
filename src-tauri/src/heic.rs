//! iPhone photos.
//!
//! A `.heic` isn't one picture but a grid of 512-pixel tiles (48 of them
//! for a 12 MP photo), often with a depth map and an HDR gain map stored
//! alongside. ffmpeg stitches the grid together on its own, but only when
//! nothing else is asked of it: add a `-vf` and it refuses, use a
//! `-filter_complex` and it hands over a single tile. So the photo is
//! decoded once to a scratch PNG and every tool works from that.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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

/// Path of a PNG holding the full photo, decoding it on first use.
pub fn decoded(ffmpeg: &Path, photo: &Path) -> Result<PathBuf> {
    if let Some(done) = DECODED.with(|d| d.borrow().get(photo).map(|t| t.0.clone())) {
        return Ok(done);
    }
    let png = TempFile::new("photo", "png");
    // Speed over size: this file lives for seconds.
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-v", "error", "-y", "-i"])
        .arg(photo)
        .args(["-frames:v", "1", "-compression_level", "1", "-update", "1"])
        .arg(&png.0);
    run(cmd).context("This photo couldn't be read")?;

    if let (Some((w, h)), Some((pw, ph))) = (grid_size(ffmpeg, photo), png_size(&png.0)) {
        // Either way round: the photo's rotation is applied on decode.
        if (w, h) != (pw, ph) && (w, h) != (ph, pw) {
            bail!(
                "This version of FFmpeg is too old to read iPhone photos. \
                 Update it under Settings → FFmpeg."
            );
        }
    }

    let result = if is_display_p3(photo) {
        // iPhones record in Display P3, and none of our outputs carry a
        // colour profile, so the wider colours would be read as sRGB and
        // look dull. Convert them for real. (A build without zscale keeps
        // the photo as it is: slightly dull beats not at all.)
        let srgb = TempFile::new("photo", "srgb.png");
        let mut cmd = Command::new(ffmpeg);
        cmd.args(["-v", "error", "-y", "-i"])
            .arg(&png.0)
            .args([
                "-vf",
                "format=gbrp,zscale=pin=smpte432:tin=iec61966-2-1:min=gbr:p=bt709:t=iec61966-2-1:m=gbr,format=rgb24",
            ])
            .args(["-compression_level", "1", "-update", "1"])
            .arg(&srgb.0);
        if run(cmd).is_ok() { srgb } else { png }
    } else {
        png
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

fn run(mut cmd: Command) -> Result<()> {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    hide_console(&mut cmd);
    let out = cmd.output().context("starting ffmpeg")?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

/// Size of the main picture's tile grid. `None` for a photo stored whole,
/// or when ffprobe is too old to know about grids.
fn grid_size(ffmpeg: &Path, photo: &Path) -> Option<(u32, u32)> {
    let mut cmd = Command::new(ffmpeg.with_file_name(FFPROBE_FILENAME));
    cmd.args(["-v", "error", "-show_entries", "stream_group_component=width,height"])
        .args(["-of", "default=nw=1"])
        .arg(photo)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    hide_console(&mut cmd);
    let text = String::from_utf8_lossy(&cmd.output().ok()?.stdout).into_owned();
    let first = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.trim().parse().ok());
    Some((first("width=")?, first("height=")?))
}

/// Width and height from a PNG's fixed-position header.
fn png_size(png: &Path) -> Option<(u32, u32)> {
    let mut head = [0u8; 24];
    std::fs::File::open(png).ok()?.read_exact(&mut head).ok()?;
    let at = |i: usize| u32::from_be_bytes(head[i..i + 4].try_into().unwrap());
    Some((at(16), at(20)))
}

/// Does the photo's embedded profile say Display P3? ffmpeg doesn't pass
/// the profile on, but its name is stored as UTF-16 near the file's start.
fn is_display_p3(photo: &Path) -> bool {
    let mut head = Vec::new();
    let read = std::fs::File::open(photo).and_then(|f| f.take(256 * 1024).read_to_end(&mut head));
    let name: Vec<u8> = "Display P3".bytes().flat_map(|b| [0, b]).collect();
    read.is_ok() && head.windows(name.len()).any(|w| w == name)
}
