//! End-to-end encoder tests against a real ffmpeg.
//!
//! The unit tests check the command lines we build; these check what comes
//! out the other end. Ignored by default because they need an ffmpeg (with
//! ffprobe beside it):
//!
//! ```text
//! OFFSPRING_TEST_FFMPEG=/path/to/ffmpeg cargo test e2e -- --ignored
//! ```

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::defaults::default_custom;
use crate::ffmpeg::*;
use crate::presets::*;
use crate::sequence;

struct Bench {
    ffmpeg: PathBuf,
    dir: PathBuf,
}

impl Bench {
    fn new(name: &str) -> Self {
        let ffmpeg = std::env::var_os("OFFSPRING_TEST_FFMPEG")
            .expect("set OFFSPRING_TEST_FFMPEG to an ffmpeg binary")
            .into();
        let dir = std::env::temp_dir().join(format!("offspring-e2e-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { ffmpeg, dir }
    }

    /// Generate a source file from ffmpeg arguments.
    fn make(&self, name: &str, args: &str) -> PathBuf {
        let out = self.dir.join(name);
        let ok = Command::new(&self.ffmpeg)
            .args(["-v", "error", "-y"])
            .args(args.split_whitespace())
            .arg(&out)
            .status()
            .unwrap()
            .success();
        assert!(ok, "could not generate {name}");
        out
    }

    fn encode(&self, input: EncodeInput, preset: &Preset) -> (PathBuf, Vec<ProgressEvent>) {
        let mut events = Vec::new();
        let duration = input.duration_hint(&self.ffmpeg);
        let out = encode_file(&self.ffmpeg, &input, preset, &Settings::default(), duration, 1, 1, |e| {
            events.push(e)
        })
        .unwrap();
        (out, events)
    }

    fn frames(&self, p: &Path) -> u64 {
        probe_total_frames(&self.ffmpeg, p).unwrap()
    }

    fn size(&self, p: &Path) -> (u32, u32) {
        probe_dimensions(&self.ffmpeg, p).unwrap()
    }

    /// RGB of one pixel of the first frame.
    fn pixel(&self, p: &Path, x: u32, y: u32) -> [u8; 3] {
        let out = Command::new(&self.ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(p)
            .args(["-vf", &format!("format=rgb24,crop=1:1:{x}:{y}")])
            .args(["-frames:v", "1", "-f", "rawvideo", "-"])
            .output()
            .unwrap();
        out.stdout[..3].try_into().unwrap()
    }

    /// Run the Modify tool on one file and return what it wrote.
    fn modify(&self, input: &Path, spec: ModifySpec) -> PathBuf {
        let mut out = None;
        encode_modify_files(&self.ffmpeg, &[input.to_path_buf()], spec, &Settings::default(), |e| {
            assert_ne!(e.stage, "error", "{:?}", e.message);
            if e.stage == "done" {
                out = e.message.map(PathBuf::from);
            }
        })
        .unwrap();
        out.expect("no output")
    }

    /// Brightness of every frame. Sources made with [`COUNTER`] encode
    /// their frame number in it, which tells exactly which frames survived.
    fn counters(&self, p: &Path) -> Vec<u8> {
        let out = Command::new(&self.ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(p)
            .args(["-vf", "scale=1:1:flags=area,format=gray", "-fps_mode", "passthrough"])
            .args(["-f", "rawvideo", "-"])
            .output()
            .unwrap();
        out.stdout.iter().map(|v| (f32::from(*v) / 8.0).round() as u8).collect()
    }

    fn sequence(&self, any_frame: PathBuf) -> EncodeInput {
        let (_, info) = sequence::collapse(vec![any_frame], 4).pop().unwrap();
        EncodeInput::sequence(info.expect("a sequence"), 24.0)
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn mp4() -> Preset {
    Preset {
        format: Format::Mp4,
        suffix: "_out".into(),
        width: None,
        fps: None,
        preset_speed: Some("veryfast".into()),
        ..default_custom()
    }
}

fn warnings(events: &[ProgressEvent]) -> Vec<&str> {
    events
        .iter()
        .filter(|e| e.stage == "warning")
        .filter_map(|e| e.message.as_deref())
        .collect()
}

fn ext(p: &Path) -> &str {
    p.extension().unwrap().to_str().unwrap()
}

/// 639×361 in 4:4:4, which H.264 can store but 4:2:0 output can't match.
const ODD: &str = "-f lavfi -i testsrc2=s=640x362:r=30:d=1 -vf format=yuv444p,crop=639:361:0:0 -c:v libx264";

#[test]
#[ignore = "needs ffmpeg"]
fn odd_sized_sources_survive_every_h264_tool() {
    let b = Bench::new("odd");
    let odd = b.make("odd.mp4", ODD);
    let other = b.make("other.mp4", "-f lavfi -i testsrc2=s=320x180:r=30:d=1 -pix_fmt yuv420p");
    let s = Settings::default();

    let trimmed = b.modify(&odd, ModifySpec { trim_start: 5, trim_end: 5, ..Default::default() });
    assert_eq!((b.size(&trimmed), b.frames(&trimmed)), ((638, 360), 20));

    let merged = b.dir.join("m.mp4");
    let files = [odd, other];
    encode_merge_filter(
        &b.ffmpeg, &files, &merged, 639, 361, 30, 23, "veryfast", "128k", "error", None, |_| {},
    )
    .unwrap();
    assert_eq!((b.size(&merged), b.frames(&merged)), ((638, 360), 60));

    let compared = encode_compare_files(&b.ffmpeg, &files, &s, |_| {}).unwrap();
    assert_eq!(b.size(&compared).1, 360);
}

#[test]
#[ignore = "needs ffmpeg"]
fn a_sequence_with_missing_frames_keeps_its_length_and_says_so() {
    // The `%` and `'` are part of the test: both are special to ffmpeg.
    let b = Bench::new("gap");
    let dir = b.dir.join("Bob's 50% scale");
    std::fs::create_dir_all(&dir).unwrap();
    for n in 1..=12 {
        let color = if n < 6 { "red" } else { "blue" };
        let out = dir.join(format!("r_{n:04}.png"));
        let ok = Command::new(&b.ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("color={color}:s=64x64")])
            .args(["-frames:v", "1", "-update", "1"])
            .arg(&out)
            .status()
            .unwrap()
            .success();
        assert!(ok);
    }

    let whole = b.sequence(dir.join("r_0004.png"));
    let (out, events) = b.encode(whole, &mp4());
    assert_eq!(b.frames(&out), 12);
    assert!(warnings(&events).is_empty());

    std::fs::remove_file(dir.join("r_0006.png")).unwrap();
    std::fs::remove_file(dir.join("r_0007.png")).unwrap();
    for preset in [mp4(), Preset { suffix: "_gif".into(), fps: Some(24), ..default_custom() }] {
        let (out, events) = b.encode(b.sequence(dir.join("r_0012.png")), &preset);
        assert_eq!(b.frames(&out), 12, "{}", out.display());
        assert!(warnings(&events)[0].contains("0006–0007"), "{events:?}");
    }
}

#[test]
#[ignore = "needs ffmpeg"]
fn exr_mid_grey_stays_mid_grey() {
    let b = Bench::new("exr");
    let grey = "-f lavfi -i color=black:s=64x64,format=gbrpf32le,geq=r=0.18:g=0.18:b=0.18 -frames:v 1 -update 1";
    b.make("g_0001.exr", grey);
    let frame = b.make("g_0002.exr", grey);

    let (movie, _) = b.encode(b.sequence(frame.clone()), &mp4());
    let png = Preset { format: Format::Image, image_codec: Some(ImageCodec::Png), ..mp4() };
    let (still, _) = b.encode(EncodeInput::File(frame), &png);
    for out in [movie, still] {
        let [r, ..] = b.pixel(&out, 30, 30);
        // 18% grey is 118 in sRGB; it came out as 46.
        assert!((114..=122).contains(&r), "{r} in {}", out.display());
    }
}

#[test]
#[ignore = "needs ffmpeg"]
fn a_size_target_is_a_ceiling_not_a_goal() {
    let b = Bench::new("size");
    let small = b.make("small.mp4", "-f lavfi -i testsrc2=s=640x360:r=30:d=2 -crf 23 -pix_fmt yuv420p");
    let source = std::fs::metadata(&small).unwrap().len();
    let ten_mb = Preset { target_max_mb: Some(10), crf: Some(23), ..mp4() };
    let (out, _) = b.encode(EncodeInput::File(small), &ten_mb);
    let actual = std::fs::metadata(&out).unwrap().len();
    assert!(actual < source * 3 / 2, "{source} bytes became {actual}");

    // Noise can't be compressed politely, and half speed doubles the
    // running time the budget has to cover.
    let noisy = b.make(
        "noisy.mp4",
        "-f lavfi -i testsrc2=s=640x360:r=30:d=6,noise=alls=60:allf=t -preset ultrafast -crf 12 -pix_fmt yuv420p",
    );
    let slow = Preset { target_max_mb: Some(2), speed: Some(0.5), fps: Some(30), ..mp4() };
    let (out, events) = b.encode(EncodeInput::File(noisy), &slow);
    let actual = std::fs::metadata(&out).unwrap().len();
    assert!(actual <= 2 * 1024 * 1024, "{actual} bytes");
    assert!(warnings(&events).is_empty());
    // Progress is measured against the output's length, so the bar
    // reaches the end at the end.
    let halfway = events.iter().filter_map(|e| e.percent).filter(|p| *p < 0.95).count();
    assert!(halfway > 0);
}

#[test]
#[ignore = "needs ffmpeg"]
fn prores_goes_in_and_prores_comes_out() {
    let b = Bench::new("prores");
    let src = b.make(
        "master.mov",
        "-f lavfi -i testsrc2=s=128x72:r=24:d=1,format=yuva444p10le -c:v prores_ks -profile:v 4 -pix_fmt yuva444p10le",
    );
    let spec = ModifySpec { crop_rect: Some((0, 0, 64, 64)), trim_start: 4, ..Default::default() };
    let copy = b.modify(&src, spec.clone());
    b.modify(&src, ModifySpec { overwrite: true, ..spec });
    for out in [copy, src] {
        let p = probe_video(&b.ffmpeg, &out);
        assert_eq!(p.prores, Some(ProResProfile::P4444), "{}", out.display());
        assert!(p.pix_fmt.unwrap().starts_with("yuva444p"), "alpha lost in {}", out.display());
        assert_eq!(b.frames(&out), 20);
    }
}

/// 30 frames whose brightness is eight times their number.
const COUNTER: &str = "-f lavfi -i color=black:s=64x64:r=30:d=1,format=gray,geq=lum=N*8";

#[test]
#[ignore = "needs ffmpeg"]
fn trimming_is_exact_to_the_frame() {
    let b = Bench::new("trim");
    let mp4 = b.make("c.mp4", &format!("{COUNTER} -crf 1 -pix_fmt yuv420p -color_range pc"));
    let gif = b.make(
        "c.gif",
        &format!("{COUNTER} -filter_complex [0:v]split[a][b];[a]palettegen[p];[b][p]paletteuse=dither=none"),
    );
    let webm = b.make("c.webm", &format!("{COUNTER} -c:v libvpx-vp9 -cpu-used 8 -crf 4 -b:v 0 -pix_fmt yuv420p -color_range pc"));

    let ends = ModifySpec { trim_start: 4, trim_end: 10, ..Default::default() };
    let hole = ModifySpec { trim_start: 2, trim_end: 2, cut: Some((10, 19)), ..Default::default() };
    for src in [&mp4, &gif, &webm] {
        let out = b.modify(src, ends.clone());
        assert_eq!(b.counters(&out), (4..20).collect::<Vec<u8>>(), "{}", out.display());
        let out = b.modify(src, hole.clone());
        assert_eq!(b.counters(&out), (2..10).chain(20..28).collect::<Vec<u8>>(), "{}", out.display());
    }
    // A WebM can't hold H.264, so it becomes an MP4.
    assert!(b.dir.join("c_modified_02.mp4").exists());

    let still = save_frame(&b.ffmpeg, &mp4, 13, ImageCodec::Png).unwrap();
    assert_eq!(b.counters(&still), [13]);
    assert!(still.ends_with("c_frame_0013.png"));
    let still = save_frame(&b.ffmpeg, &gif, 7, ImageCodec::Jpeg).unwrap();
    assert_eq!(b.counters(&still), [7]);
}

#[test]
#[ignore = "needs ffmpeg"]
fn cutting_the_middle_takes_the_sound_with_it() {
    let b = Bench::new("cut");
    // A second of silence, a second of tone, a second of silence.
    let src = b.make(
        "s.mp4",
        "-f lavfi -i testsrc2=s=64x64:r=30:d=3 -f lavfi -i sine=440:d=3 -af volume=0:enable='not(between(t,1,2))' -pix_fmt yuv420p -c:a aac",
    );
    let out = b.modify(&src, ModifySpec { cut: Some((30, 59)), ..Default::default() });
    assert_eq!(b.frames(&out), 60);
    let length = probe_duration(&b.ffmpeg, &out).unwrap();
    assert!((1.95..2.1).contains(&length), "{length}");
    let log = Command::new(&b.ffmpeg)
        .args(["-hide_banner", "-i"])
        .arg(&out)
        .args(["-af", "volumedetect", "-vn", "-f", "null", "-"])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&log.stderr).into_owned();
    let mean: f64 = log.split("mean_volume: ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
    assert!(mean < -35.0, "the tone should be gone: {mean} dB");
}

#[test]
#[ignore = "needs ffmpeg"]
fn one_bad_file_does_not_end_a_batch() {
    let b = Bench::new("batch");
    let bad = b.dir.join("bad.mp4");
    std::fs::write(&bad, b"not a movie").unwrap();
    let short = b.make("short.mp4", "-f lavfi -i testsrc2=s=64x64:r=30:d=0.2 -pix_fmt yuv420p");
    let good = b.make("good.mp4", "-f lavfi -i testsrc2=s=64x64:r=30:d=1 -pix_fmt yuv420p");
    let spec = ModifySpec { trim_start: 5, trim_end: 5, ..Default::default() };
    let mut log = Vec::new();
    encode_modify_files(&b.ffmpeg, &[bad, short, good], spec, &Settings::default(), |e| {
        if e.stage == "error" || e.stage == "done" {
            log.push((e.file_index, e.stage));
        }
    })
    .unwrap();
    let expected = [(1, "error"), (2, "error"), (3, "done")].map(|(i, s)| (i, s.to_string()));
    assert_eq!(log, expected);
}

#[test]
#[ignore = "needs ffmpeg"]
fn modify_recolours_and_squares_video_and_images() {
    let b = Bench::new("look");
    let clip = b.make("r.mp4", "-f lavfi -i color=red:s=200x100:r=10:d=0.5 -crf 1 -pix_fmt yuv420p");
    let png = b.make("r.png", "-f lavfi -i color=red:s=200x100 -frames:v 1 -update 1");

    let spec = ModifySpec { invert: true, square: Some(SquareFill::White), ..Default::default() };
    for src in [&clip, &png] {
        let out = b.modify(src, spec.clone());
        assert_eq!(b.size(&out), (200, 200));
        let [r, g, bl] = b.pixel(&out, 100, 100);
        assert!(r < 40 && g > 200 && bl > 200, "red should be cyan: {r},{g},{bl}");
        assert!(b.pixel(&out, 100, 10).iter().all(|v| *v > 225), "padding should be white");
    }

    let spec = ModifySpec { grayscale: true, square: Some(SquareFill::Transparent), ..Default::default() };
    let out = b.modify(&png, spec.clone());
    assert_eq!(probe_video(&b.ffmpeg, &out).pix_fmt.as_deref(), Some("rgba"));
    let [r, g, bl] = b.pixel(&out, 100, 100);
    assert!(r.abs_diff(g) < 4 && g.abs_diff(bl) < 4, "{r},{g},{bl}");
    // MP4 has no transparency to offer.
    let out = b.modify(&clip, spec);
    assert!(b.pixel(&out, 100, 10).iter().all(|v| *v < 25));
}

#[test]
#[ignore = "needs ffmpeg"]
fn preview_clips_keep_every_frame() {
    let b = Bench::new("proxy");
    for (name, codec) in [("p.mov", "-c:v prores_ks"), ("p.gif", "")] {
        let src = b.make(name, &format!("-f lavfi -i testsrc2=s=1920x1080:r=25:d=0.6 {codec}"));
        let out = b.dir.join(format!("{name}.mp4"));
        make_preview_clip(&b.ffmpeg, &src, &out, |_| {}).unwrap();
        assert_eq!((b.size(&out), b.frames(&out)), ((960, 540), 15), "{name}");
    }
}

/// The sample is a 2000×1500 photo in 12 tiles, tagged Display P3: left
/// half sRGB (200, 60, 40), right half (60, 160, 90).
#[test]
#[ignore = "needs ffmpeg"]
fn iphone_photos_come_out_whole_and_in_the_right_colours() {
    let b = Bench::new("heic");
    let photo = b.dir.join("IMG_0001.HEIC");
    std::fs::write(&photo, include_bytes!("../testdata/iphone-photo.heic")).unwrap();
    let info = media_info(&b.ffmpeg, &photo).unwrap();
    assert_eq!((info.width, info.height, info.is_image), (2000, 1500, true));

    let near = |got: [u8; 3], want: [u8; 3]| got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 6);
    let check = |out: &Path, size: (u32, u32)| {
        assert_eq!(b.size(out), size, "{}", out.display());
        let (l, r) = (b.pixel(out, size.0 / 4, 50), b.pixel(out, size.0 * 3 / 4, 50));
        assert!(near(l, [200, 60, 40]) && near(r, [60, 160, 90]), "{l:?} {r:?} in {}", out.display());
    };
    // Resizing matters: it is what broke ffmpeg's own stitching.
    let jpeg = Preset {
        format: Format::Image,
        image_codec: Some(ImageCodec::Jpeg),
        width: Some(500),
        ..mp4()
    };
    let (out, _) = b.encode(EncodeInput::File(photo.clone()), &jpeg);
    check(&out, (500, 376));
    let png = Preset { image_codec: Some(ImageCodec::Png), width: None, ..jpeg };
    let (out, _) = b.encode(EncodeInput::File(photo.clone()), &png);
    check(&out, (2000, 1500));
    // The tools can't write HEIC, so they hand back a JPEG.
    let out = b.modify(&photo, ModifySpec { flip_v: true, ..Default::default() });
    assert_eq!(ext(&out), "jpg");
    check(&out, (2000, 1500));
}

#[test]
#[ignore = "needs ffmpeg"]
fn compare_takes_its_format_from_a_video_not_a_still() {
    let b = Bench::new("mixed");
    let still = b.make("a.png", "-f lavfi -i color=red:s=64x64 -frames:v 1 -update 1");
    let clip = b.make("b.mp4", "-f lavfi -i testsrc2=s=200x200:r=30:d=1 -pix_fmt yuv420p");
    let out = encode_compare_files(&b.ffmpeg, &[still, clip], &Settings::default(), |_| {}).unwrap();
    assert_eq!((ext(&out), b.size(&out), b.frames(&out)), ("mp4", (400, 200), 30));
}

#[test]
#[ignore = "needs ffmpeg"]
fn merge_keeps_sound_when_only_some_clips_have_it() {
    let b = Bench::new("audio");
    let silent = b.make("1.mp4", "-f lavfi -i testsrc2=s=64x64:r=30:d=1 -pix_fmt yuv420p");
    let loud = b.make(
        "2.mp4",
        "-f lavfi -i testsrc2=s=64x64:r=30:d=1 -f lavfi -i sine=440:d=1 -pix_fmt yuv420p -c:a aac",
    );
    let out = b.dir.join("m.mp4");
    encode_merge_filter(
        &b.ffmpeg, &[silent, loud], &out, 64, 64, 30, 23, "veryfast", "128k", "error", None, |_| {},
    )
    .unwrap();
    assert_eq!(b.frames(&out), 60);
    // Silence for the first second, the tone in the second.
    let level = |from: &str| {
        let o = Command::new(&b.ffmpeg)
            .args(["-hide_banner", "-ss", from, "-t", "0.5", "-i"])
            .arg(&out)
            .args(["-af", "volumedetect", "-vn", "-f", "null", "-"])
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&o.stderr).into_owned();
        let v = log.split("mean_volume: ").nth(1).expect("an audio track");
        v.split(' ').next().unwrap().parse::<f64>().unwrap()
    };
    assert!(level("0.2") < -60.0, "{}", level("0.2"));
    assert!(level("1.3") > -40.0, "{}", level("1.3"));
}

#[test]
#[ignore = "needs ffmpeg"]
fn gifs_get_their_watermark_and_the_border_does_not_shift_it() {
    let b = Bench::new("wm");
    // Opaque green right half, transparent left half.
    let wm = b.make(
        "wm.png",
        "-f lavfi -i color=lime:s=100x100,format=rgba,geq=r=0:g=255:b=0:a=255*gte(X\\,50) -frames:v 1 -update 1",
    );
    let gif = b.make("clip.gif", "-f lavfi -i color=red:s=100x100:r=10:d=1");
    let cfg = OverlayConfig {
        top_left: OverlaySlotKind::None,
        top_right: OverlaySlotKind::None,
        bottom_left: OverlaySlotKind::None,
        bottom_right: OverlaySlotKind::None,
        custom_text: String::new(),
        custom_text_2: String::new(),
        filename: String::new(),
        opacity: 1.0,
        color: "white".into(),
        border: true,
        metadata: true,
        font_scale: 1.0,
        guides: GuidesConfig {
            show_16_9: false,
            show_9_16: false,
            show_4_5: false,
            color_16_9: String::new(),
            color_9_16: String::new(),
            color_4_5: String::new(),
            opacity: 1.0,
        },
        watermark_enabled: true,
        watermark_path: wm.to_string_lossy().into_owned(),
        watermark_opacity: 1.0,
    };
    let preset = derive_overlay_preset(&b.ffmpeg, &gif, cfg);
    let (out, _) = b.encode(EncodeInput::File(gif), &preset);
    // 100px plus a 10px border on every side.
    assert_eq!(b.size(&out), (120, 120));
    let [r, g, _] = b.pixel(&out, 40, 60);
    assert!(r > 200 && g < 60, "clip should show through: {r},{g}");
    let [r, g, _] = b.pixel(&out, 105, 60);
    assert!(g > 200 && r < 60, "watermark should cover the right half: {r},{g}");
    let [r, g, _] = b.pixel(&out, 115, 60);
    assert!(r < 40 && g < 40, "border should stay black: {r},{g}");
}

#[test]
#[ignore = "needs ffmpeg"]
fn short_clips_still_get_a_preview_frame() {
    let b = Bench::new("preview");
    let clip = b.make("short.mov", "-f lavfi -i testsrc2=s=64x64:r=24:d=1 -c:v prores_ks");
    let still = b.dir.join("p.jpg");
    extract_preview_frame(&b.ffmpeg, &clip, 2.0, &still).unwrap();
    assert_eq!(b.size(&still), (64, 64));
}
