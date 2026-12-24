//! Turning HDR clips into ordinary BT.709 video.
//!
//! Everything Offspring writes except ProRes is 8-bit SDR. Handed an HDR
//! clip (most phone footage now), ffmpeg would squeeze the pixels into 8
//! bits and keep the HDR label, or drop it, and either way the result
//! looks grey and washed out.

use std::path::{Path, PathBuf};

use crate::ffmpeg::{display_light_for, has_zscale, probe_video, ProgressEvent, VideoProbe};

const LABEL_BT709: &str = ",setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709";

const NO_ZSCALE: &str =
    "This clip is HDR and this FFmpeg can't convert it, so colours may look washed out.";

impl VideoProbe {
    /// PQ or HLG, the two curves HDR video uses.
    pub fn is_hdr(&self) -> bool {
        matches!(self.transfer.as_deref(), Some("smpte2084" | "arib-std-b67"))
    }
}

/// Filters that take `source` from HDR to SDR, or `None` if it isn't HDR.
/// Everything reaches this through `ffmpeg::to_display_light`.
///
/// Light is measured against 203 nits, the level HDR standards give to
/// plain white. That keeps faces and mid-greys at the brightness an SDR
/// camera would have given them; `mobius` then leaves those alone and only
/// folds down the highlights above, up to the 1000 nits phones and most
/// masters stop at. The better-known `npl=100` + `hable` recipe comes out
/// visibly darker.
pub fn tone_map(source: &VideoProbe) -> Option<String> {
    let transfer = source.transfer.as_deref().filter(|_| source.is_hdr())?;
    // Some files name the curve and nothing else, and zscale won't guess.
    let primaries = if source.primaries.is_none() { ":pin=bt2020" } else { "" };
    let matrix = if source.matrix.is_none() { ":min=bt2020nc" } else { "" };
    let a = if source.has_alpha { "a" } else { "" };
    // `sidedata` drops the mastering-display metadata: it would survive
    // into the output and tell players the file is still HDR.
    Some(format!(
        "zscale=tin={transfer}{primaries}{matrix}:t=linear:p=bt709:npl=203,\
         format=gbr{a}pf32le,tonemap=mobius:param=0.3:desat=0:peak=4.926,\
         zscale=t=bt709:m=bt709:r=tv,format=yuv{a}444p,sidedata=delete,"
    ))
}

/// Say so when an HDR source is about to go through unconverted, because
/// this ffmpeg was built without the filter that would do it.
pub fn warn_if_stuck(
    ffmpeg: &Path,
    source: &VideoProbe,
    file_index: usize,
    total_files: usize,
    input_display: &str,
    on_progress: &mut impl FnMut(ProgressEvent),
) {
    if source.is_hdr() && !has_zscale(ffmpeg) {
        on_progress(ProgressEvent::warning(file_index, total_files, input_display, NO_ZSCALE.into()));
    }
}

/// Filters for the tools that put several clips in one picture.
pub struct Mix {
    /// Goes in front of each input's own filters.
    before: Vec<String>,
    /// Goes on the end of the combined picture, and of generated filler.
    pub after: &'static str,
}

impl Mix {
    pub fn before(&self, input: usize) -> &str {
        &self.before[input]
    }
}

/// Work out what each of `files` needs so they agree on colour.
///
/// Once one clip is tone-mapped to BT.709 the others have to say what they
/// are too. ffmpeg settles a mix of labelled and unlabelled clips by
/// converting to whichever came first, and can end up shifting the
/// colours of either and losing the label altogether. With no HDR in the
/// selection there's nothing to settle, and each input only gets its own
/// `to_display_light`.
pub fn mix(
    ffmpeg: &Path,
    files: &[PathBuf],
    input_display: &str,
    on_progress: &mut impl FnMut(ProgressEvent),
) -> Mix {
    let probes: Vec<VideoProbe> = files.iter().map(|f| probe_video(ffmpeg, f)).collect();
    let hdr = probes.iter().find(|p| p.is_hdr());
    if let Some(hdr) = hdr {
        warn_if_stuck(ffmpeg, hdr, 1, 1, input_display, on_progress);
    }
    let settle = hdr.is_some() && has_zscale(ffmpeg);
    let before = files
        .iter()
        .zip(&probes)
        .map(|(file, probe)| {
            let mut fix = display_light_for(ffmpeg, file, probe);
            if settle && !probe.is_hdr() {
                fix += &label_sdr(probe);
            }
            fix
        })
        .collect();
    Mix { before, after: if settle { LABEL_BT709 } else { "" } }
}

/// Bring an SDR clip to the same labelled BT.709 a tone-mapped one is in.
fn label_sdr(source: &VideoProbe) -> String {
    // Without a label players go by size: HD is BT.709, SD is BT.601.
    let unlabelled_yuv =
        source.matrix.is_none() && source.pix_fmt.as_deref().is_some_and(|f| f.starts_with("yuv"));
    let assume = match source.width.max(source.height) {
        _ if !unlabelled_yuv => "",
        Some(long_edge) if long_edge >= 1280 => "setparams=colorspace=bt709,",
        _ => "setparams=colorspace=smpte170m,",
    };
    format!("{assume}scale=out_color_matrix=bt709:out_range=tv,format=yuv444p{LABEL_BT709},")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(transfer: &str) -> VideoProbe {
        VideoProbe { transfer: Some(transfer.into()), ..VideoProbe::default() }
    }

    #[test]
    fn only_hdr_curves_are_tone_mapped() {
        assert!(tone_map(&source("smpte2084")).is_some());
        assert!(tone_map(&source("arib-std-b67")).is_some());
        for sdr in ["bt709", "smpte170m", "iec61966-2-1", "linear"] {
            assert_eq!(tone_map(&source(sdr)), None, "{sdr}");
        }
        assert_eq!(tone_map(&VideoProbe::default()), None);
    }

    #[test]
    fn missing_labels_are_filled_in_but_present_ones_are_trusted() {
        assert!(tone_map(&source("smpte2084")).unwrap().contains(":pin=bt2020:min=bt2020nc:"));
        let p3 = VideoProbe {
            primaries: Some("smpte432".into()),
            matrix: Some("bt2020nc".into()),
            ..source("smpte2084")
        };
        let chain = tone_map(&p3).unwrap();
        assert!(!chain.contains("pin=") && !chain.contains("min="), "{chain}");
    }
}
