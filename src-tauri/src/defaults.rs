use crate::presets::{AudioCodec, Crop, Dither, Format, ImageCodec, Preset, ProResProfile};

pub fn default_presets() -> Vec<Preset> {
    vec![
        // GIF presets — mirror existing SendTo_FFmpeg scripts
        Preset {
            id: "gif_420_lq_20".into(),
            name: "GIF 420px LQ 20fps".into(),
            format: Format::Gif,
            suffix: "_420px_LQ_20fps".into(),
            width: Some(420),
            fps: Some(20),
            palette_colors: Some(96),
            dither: Some(Dither::Bayer),
            bayer_scale: Some(3),
            ..Preset::default()
        },
        Preset {
            id: "gif_500_mq_25".into(),
            name: "GIF 500px MQ 25fps".into(),
            format: Format::Gif,
            suffix: "_500px_MQ_25fps".into(),
            width: Some(500),
            fps: Some(25),
            palette_colors: Some(128),
            dither: Some(Dither::Bayer),
            bayer_scale: Some(3),
            order: 1,
            ..Preset::default()
        },
        Preset {
            id: "gif_800_hq_30".into(),
            name: "GIF 800px HQ 30fps".into(),
            format: Format::Gif,
            suffix: "_800px_HQ_30fps".into(),
            width: Some(800),
            fps: Some(30),
            palette_colors: Some(192),
            dither: Some(Dither::Sierra24a),
            order: 3,
            ..Preset::default()
        },
        // MP4 presets — sizing
        Preset {
            id: "mp4_720p".into(),
            name: "MP4 720p".into(),
            format: Format::Mp4,
            suffix: "_720p".into(),
            width: Some(1280),
            height: Some(720),
            pad: Some(false),
            crf: Some(23),
            preset_speed: Some("medium".into()),
            audio_bitrate: Some("128k".into()),
            use_cuda: Some(false),
            order: 4,
            ..Preset::default()
        },
        Preset {
            id: "mp4_720p_10mb".into(),
            name: "MP4 720p · 10 MB".into(),
            format: Format::Mp4,
            suffix: "_720p_10mb".into(),
            width: Some(1280),
            height: Some(720),
            pad: Some(false),
            // Quality for clips that fit the budget anyway; longer ones
            // are held to a bitrate worked out from target_max_mb.
            crf: Some(22),
            preset_speed: Some("medium".into()),
            audio_bitrate: Some("128k".into()),
            use_cuda: Some(false),
            target_max_mb: Some(10),
            order: 5,
            ..Preset::default()
        },
        // MP4 presets — cropping
        Preset {
            id: "mp4_crop_9x16".into(),
            name: "MP4 → 9:16 (crop)".into(),
            format: Format::Mp4,
            suffix: "_9x16".into(),
            crop: Some(Crop::V9x16),
            crf: Some(22),
            preset_speed: Some("medium".into()),
            audio_bitrate: Some("128k".into()),
            use_cuda: Some(false),
            order: 8,
            ..Preset::default()
        },

        // ---- ProRes presets ----
        // Two tiers ship because they answer different questions:
        // 422 HQ is "give me an editable intermediate", 4444 is "keep
        // my alpha". Everything else (Proxy / LT / 422 / 4444 XQ) is a
        // dropdown away on a copy of either one.
        //
        // No width / height / fps: a mastering format that silently
        // resized its input would be worse than useless.
        Preset {
            id: "prores_422_hq".into(),
            name: "ProRes 422 HQ".into(),
            format: Format::ProRes,
            suffix: "_prores_hq".into(),
            prores_profile: Some(ProResProfile::Hq),
            order: 9,
            ..Preset::default()
        },
        Preset {
            id: "prores_4444_alpha".into(),
            name: "ProRes 4444 (alpha)".into(),
            format: Format::ProRes,
            suffix: "_prores_4444".into(),
            prores_profile: Some(ProResProfile::P4444),
            order: 10,
            ..Preset::default()
        },

        // ---- Image presets ----
        // Order 20+ keeps them grouped below the video presets in the
        // sidebar but doesn't fight with user-added presets at order 0.
        Preset {
            id: "img_reduce_size".into(),
            name: "Reduce Size".into(),
            format: Format::Image,
            suffix: "_reduced".into(),
            image_codec: Some(ImageCodec::Png),
            image_quality: Some(6),
            strip_metadata: Some(true),
            order: 19,
            ..Preset::default()
        },
        Preset {
            id: "img_jpeg_85".into(),
            name: "JPEG 85% (web, strip EXIF)".into(),
            format: Format::Image,
            suffix: "_q85".into(),
            image_codec: Some(ImageCodec::Jpeg),
            image_quality: Some(85),
            strip_metadata: Some(true),
            order: 20,
            ..Preset::default()
        },
        Preset {
            id: "img_thumb_512".into(),
            name: "Thumbnail 512px PNG".into(),
            format: Format::Image,
            suffix: "_thumb".into(),
            width: Some(512),
            image_codec: Some(ImageCodec::Png),
            image_quality: Some(6),
            strip_metadata: Some(true),
            order: 23,
            ..Preset::default()
        },

        // ---- Audio presets ----
        // From an audio file, or the soundtrack of a video.
        Preset {
            id: "audio_mp3_192".into(),
            name: "MP3 192k".into(),
            format: Format::Audio,
            suffix: "_192k".into(),
            audio_codec: Some(AudioCodec::Mp3),
            audio_bitrate: Some("192k".into()),
            order: 30,
            ..Preset::default()
        },
        Preset {
            id: "audio_wav".into(),
            name: "WAV".into(),
            format: Format::Audio,
            suffix: "_audio".into(),
            audio_codec: Some(AudioCodec::Wav),
            order: 31,
            ..Preset::default()
        },
    ]
}

pub fn default_custom() -> Preset {
    Preset {
        id: "custom".into(),
        name: "Custom".into(),
        enabled: false,
        format: Format::Gif,
        suffix: "_custom".into(),
        width: Some(500),
        fps: Some(24),
        palette_colors: Some(128),
        dither: Some(Dither::Bayer),
        bayer_scale: Some(3),
        crf: Some(23),
        preset_speed: Some("medium".into()),
        audio_bitrate: Some("128k".into()),
        use_cuda: Some(false),
        ..Preset::default()
    }
}
