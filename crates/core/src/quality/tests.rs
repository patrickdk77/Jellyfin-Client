use super::*;

fn version(name: &str, size: (i32, i32), codec: &str, range: &str, bitrate: i64) -> MediaSource {
    MediaSource {
        name: name.into(),
        bitrate: Some(bitrate),
        media_streams: vec![MediaStream {
            kind: "Video".into(),
            codec: codec.into(),
            width: Some(size.0),
            height: Some(size.1),
            video_range_type: Some(range.into()),
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn a_label_tells_size_range_codec_and_bitrate() {
    for (size, codec, range, bitrate, label) in [
        ((3840, 2160), "hevc", "HDR10", 24_000_000, "4K HDR10 HEVC, 24 Mbps"),
        (
            (3840, 1600),
            "hevc",
            "DOVIWithHDR10",
            80_000_000,
            "4K Dolby Vision HEVC, 80 Mbps",
        ),
        ((3840, 2160), "av1", "HDR10Plus", 9_500_000, "4K HDR10+ AV1, 9.5 Mbps"),
        ((2560, 1440), "vp9", "HLG", 12_000_000, "1440p HLG VP9, 12 Mbps"),
        ((1920, 800), "h264", "SDR", 8_000_000, "1080p H264, 8.0 Mbps"),
        ((1920, 696), "hevc", "SDR", 6_000_000, "1080p HEVC, 6.0 Mbps"),
        ((1440, 1080), "h264", "Unknown", 8_000_000, "1080p H264, 8.0 Mbps"),
        ((960, 720), "h264", "SDR", 3_000_000, "720p H264, 3.0 Mbps"),
        ((720, 576), "mpeg2video", "SDR", 5_000_000, "576p MPEG2VIDEO, 5.0 Mbps"),
        ((720, 480), "mpeg4", "SDR", 900_000, "480p MPEG4, 900 kbps"),
        ((720, 1280), "h264", "SDR", 2_000_000, "720p H264, 2.0 Mbps"),
    ] {
        assert_eq!(version_labels(&[version("a", size, codec, range, bitrate)]), [label]);
    }
    let unknown = MediaSource {
        name: "Example".into(),
        ..Default::default()
    };
    assert_eq!(version_labels(&[unknown]), ["Example"]);
}

#[test]
fn only_equal_labels_get_the_name() {
    let sources = [
        version("Theatrical", (1920, 1080), "h264", "SDR", 8_000_000),
        version("Extended", (1920, 1080), "h264", "SDR", 8_000_000),
        version("Extended", (1280, 720), "h264", "SDR", 8_000_000),
    ];
    let labels = [
        "1080p H264, 8.0 Mbps, Theatrical",
        "1080p H264, 8.0 Mbps, Extended",
        "720p H264, 8.0 Mbps",
    ];
    assert_eq!(version_labels(&sources), labels);
    let copy = |name: &str| version(name, (1920, 1080), "h264", "SDR", 8_000_000);
    let labels = [
        "1080p H264, 8.0 Mbps, version 1",
        "1080p H264, 8.0 Mbps, version 2",
        "1080p H264, 8.0 Mbps, Copy, version 3",
        "1080p H264, 8.0 Mbps, Copy, version 4",
    ];
    assert_eq!(version_labels(&["", "", "Copy", "Copy"].map(copy)), labels);
}

#[test]
fn only_speeds_below_the_source_and_the_limit_are_offered() {
    let names = |bitrate: Option<i64>, limit: Option<u64>, chosen: Option<Quality>| {
        let source = MediaSource {
            bitrate,
            ..version("a", (1920, 1080), "h264", "SDR", 1)
        };
        let steps = steps(&source, limit, chosen);
        let names = steps.into_iter().map(|step| step.0.to_string());
        names.collect::<Vec<_>>().join(" ")
    };
    assert_eq!(names(Some(80_000_000), None, None), "60 40 24 16 8 3 1");
    assert_eq!(names(Some(24_000_000), None, None), "16 8 3 1");
    assert_eq!(names(Some(2_500_000), None, None), "1");
    assert_eq!(names(Some(900_000), None, None), "");
    // The server does not know the bitrate of every video.
    assert_eq!(names(None, None, None), "60 40 24 16 8 3 1");
    assert_eq!(names(None, Some(10_000_000), None), "8 3 1");
    assert_eq!(names(Some(24_000_000), Some(8_000_000), Some(Quality(16))), "16 3 1");
    assert!(steps(&MediaSource::default(), None, None).is_empty());
}

#[test]
fn the_bitrate_setting_limits_every_step() {
    assert_eq!(Quality(8).label(), "8 Mbps");
    assert_eq!(Quality(8).max_bitrate(None), 8_000_000);
    assert_eq!(Quality(8).max_bitrate(Some(4_000_000)), 4_000_000);
    assert_eq!(Quality(3).max_bitrate(Some(4_000_000)), 3_000_000);
}

#[test]
fn original_names_the_limit_when_the_server_converts() {
    let mut source = version("4k", (3840, 2160), "hevc", "HDR10", 24_000_000);
    source.transcoding_url = Some("/Videos/e1/master.m3u8".into());
    assert_eq!(original_label(&source, None), "Original");
    assert_eq!(original_label(&source, Some(24_000_000)), "Original");
    assert_eq!(original_label(&source, Some(10_000_000)), "Up to 10 Mbps");
    let automatic = [
        (None, None),
        (Some(10_000_000), None),
        (Some(10_000_000), Some(Quality(8))),
    ]
    .map(|(limit, chosen)| automatic_label(&source, limit, chosen));
    let names = [
        "Automatic (original)",
        "Automatic (up to 10 Mbps)",
        "Automatic (8 Mbps)",
    ];
    assert_eq!(automatic, names);
    source.bitrate = None;
    assert_eq!(original_label(&source, Some(10_000_000)), "Up to 10 Mbps");
    source.supports_direct_play = true;
    assert_eq!(original_label(&source, Some(10_000_000)), "Original");
}

#[test]
fn the_same_version_has_the_name_then_the_size_and_the_range() {
    let old = version("Extended", (3840, 2160), "hevc", "HDR10", 1);
    let find = |new: &[MediaSource]| same_version(&old, new);
    let sdr = version("a", (3840, 1600), "hevc", "SDR", 1);
    let hdr = version("b", (3840, 1600), "av1", "HDR10", 1);
    let small = version("c", (1920, 1080), "hevc", "HDR10", 1);
    let named = version("Extended", (1920, 1080), "h264", "SDR", 1);
    assert_eq!(find(&[small.clone(), sdr.clone(), hdr.clone(), named]), Some(3));
    assert_eq!(find(&[small.clone(), sdr.clone(), hdr]), Some(2));
    assert_eq!(find(&[small.clone(), sdr]), Some(1));
    assert_eq!(find(&[small]), None);
}
