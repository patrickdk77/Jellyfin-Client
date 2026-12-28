use std::fs;
use std::process::Command;

use super::*;
use crate::api::tests::{fake_server, reply};

pub(crate) fn clip(dir: &Path) -> PathBuf {
    let subtitles = dir.join("in.srt");
    fs::write(&subtitles, "1\n00:00:00,000 --> 00:00:20,000\nHello\n").unwrap();
    let clip = dir.join("clip.mkv");
    let done = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=320x180:rate=24:duration=20",
        ])
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=440:duration=20",
            "-f",
            "lavfi",
            "-i",
            "sine=880:duration=20",
            "-i",
        ])
        .arg(&subtitles)
        .args([
            "-map", "0", "-map", "1", "-map", "2", "-map", "3", "-c:v", "mpeg4", "-g", "48", "-c:a", "aac",
        ])
        .args(["-c:s", "srt", "-metadata:s:a:1", "language=ger"])
        .arg(&clip)
        .status()
        .unwrap();
    assert!(done.success());
    clip
}

pub(crate) fn quiet_player() -> Player {
    let options = PlayerOptions {
        audio_output: "null".into(),
        hwdec: "no".into(),
        ..Default::default()
    };
    Player::new(None, options).unwrap()
}

fn wait(events: &Receiver<Event>, matches: impl Fn(&Event) -> bool) -> Event {
    let end = Instant::now() + Duration::from_secs(15);
    let mut seen = Vec::new();
    while let Ok(event) = events.recv_deadline(end) {
        if matches(&event) {
            return event;
        }
        if !matches!(event, Event::Position { .. }) {
            seen.push(event);
        }
    }
    panic!("not seen, only {seen:?}");
}

fn until(player: &Player, matches: impl Fn(&State) -> bool) -> Arc<State> {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end && !matches(&player.state()) {
        thread::sleep(Duration::from_millis(10));
    }
    let state = player.state();
    assert!(matches(&state), "{state:?}");
    state
}

#[test]
fn only_hdr_videos_have_light() {
    let film = json!({
        "gamma": "pq", "min-luma": 0.005, "max-luma": 1000.0, "max-cll": 900.0, "max-fall": 400.0,
        "prim-red-x": 0.68, "prim-red-y": 0.32, "prim-green-x": 0.265, "prim-green-y": 0.69,
        "prim-blue-x": 0.15, "prim-blue-y": 0.06, "prim-white-x": 0.3127, "prim-white-y": 0.329,
    });
    let light = Light::read(&film).unwrap();
    assert_eq!(
        (light.min, light.max, light.peak, light.average),
        (0.005, 1000., 900., 400.)
    );
    assert_eq!(
        light.primaries,
        Some([0.68, 0.32, 0.265, 0.69, 0.15, 0.06, 0.3127, 0.329])
    );
    // mpv 0.37 does not say the primaries.
    assert_eq!(
        Light::read(&json!({"gamma": "hlg", "max-luma": 1000.0})),
        Some(Light {
            max: 1000.,
            ..Default::default()
        })
    );
    assert_eq!(Light::read(&json!({"gamma": "bt.1886", "max-luma": 203.0})), None);
    assert_eq!(Light::read(&Value::Null), None);
}

#[test]
fn plugin_properties_are_limited() {
    for name in [
        "glsl-shaders",
        "vf",
        "af",
        "http-header-fields",
        "path",
        "stream-open-filename",
        "log-file",
        "options",
    ] {
        assert!(!PLUGIN_WRITABLE.contains(&name) && !PLUGIN_READABLE.contains(&name));
    }
}

#[test]
#[ignore = "needs libmpv"]
fn every_subtitle_has_its_own_size() {
    let player = quiet_player();
    let size = |name| player.get(name).ok().and_then(|size| size.as_f64());
    // Older versions of mpv have no size for the second one.
    let sizes = || [size("sub-scale"), size("secondary-sub-scale").or(Some(0.75))];
    let drawn = || ["sub-visibility", "secondary-sub-visibility"].map(|name| player.get(name).unwrap());
    player.set_subtitles_drawn([true, false], [0.5, 0.75]);
    assert_eq!((sizes(), drawn()), ([0.5, 0.75].map(Some), [json!(true), json!(false)]));
    // The app and a plugin do not undo what the other one has set.
    player.plugin_set("sub-scale", &json!("3")).unwrap();
    assert_eq!((sizes(), player.chosen_subtitle_scale()), ([1.5, 0.75].map(Some), 3.));
    player.set_subtitles_drawn([true; 2], [1., 0.75]);
    assert_eq!(sizes(), [3., 0.75].map(Some));
}

#[test]
#[ignore = "needs libmpv and ffmpeg"]
fn plays_a_clip() {
    let dir = tempfile::tempdir().unwrap();
    let clip = clip(dir.path());
    let external = dir.path().join("extern.srt");
    fs::write(&external, "1\n00:00:00,000 --> 00:00:20,000\nOutside\n").unwrap();
    let external = external.to_string_lossy().into_owned();
    let player = quiet_player();
    let events = player.events();
    let load = Load {
        url: clip.to_string_lossy().into_owned(),
        headers: vec![("Authorization".into(), "secret, with \"comma\"".into())],
        start: 5.0,
        audio: TrackChoice::Id(2),
        subtitle: TrackChoice::Off,
        subtitle_files: vec![SubtitleFile {
            url: external.clone(),
            title: "Mine".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let id = player.load(load.clone());
    assert_eq!(player.state().position, 5.0);
    wait(&events, |event| *event == Event::Loaded { id });
    wait(&events, |event| *event == Event::Started { id });
    let state = until(&player, |state| state.tracks.len() == 5 && state.position > 5.2);
    assert!(state.position < 9.0 && (state.duration.unwrap() - 20.0).abs() < 0.5);
    assert_eq!((state.width, state.height), (320, 180));
    assert!(state.pixel_format.is_some());
    assert!(state.audio_layout.is_some());
    assert_eq!(state.sample_rate, Some(44100));
    let selected: Vec<_> = state
        .tracks
        .iter()
        .filter(|t| t.selected)
        .map(|t| (t.kind.as_str(), t.id))
        .collect();
    assert_eq!(selected, [("video", 1), ("audio", 2)]);
    let added = state.tracks.iter().find(|track| track.external).unwrap();
    assert_eq!(
        (added.external_filename.as_str(), added.title.as_str()),
        (external.as_str(), "Mine")
    );

    player.select_subtitle(TrackChoice::Id(added.id));
    until(&player, |state| {
        state.tracks.iter().any(|track| track.external && track.selected)
    });
    assert_eq!(player.plugin_get("sub-text").unwrap(), "Outside");
    player.set_paused(true);
    wait(&events, |event| *event == Event::Paused(true));
    player.plugin_set("speed", &json!(2)).unwrap();
    player.set_volume(40.0);
    until(&player, |state| state.rate == 2.0 && state.volume == 40.0);
    player.set_audio_delay(-0.25);
    player.set_subtitle_delay(0.5);
    until(&player, |state| {
        state.audio_delay == -0.25 && state.subtitle_delay == 0.5
    });
    for (stretch, crop) in [(true, false), (false, true), (false, false)] {
        player.set_fit(stretch, crop);
        assert_eq!(player.plugin_get("keepaspect").unwrap(), !stretch);
        assert_eq!(player.plugin_get("panscan").unwrap(), if crop { 1.0 } else { 0.0 });
    }
    assert!(matches!(player.plugin_get("path"), Err(Error::NotAllowed(_))));
    player.seek(12.0);
    wait(&events, |event| *event == Event::Seeked { id });
    until(&player, |state| (state.position - 12.0).abs() < 0.1);
    let shot = dir.path().join("shot.png");
    player.screenshot(&shot, false);
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end && !fs::metadata(&shot).is_ok_and(|data| data.len() > 100) {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(fs::metadata(&shot).unwrap().len() > 100);

    player.seek(19.5);
    player.set_paused(false);
    wait(&events, |event| *event == Event::Ended { id });
    assert!(player.state().ended);

    let stale = player.load(load.clone());
    let next = player.load(Load { start: 1.0, ..load });
    wait(&events, |event| *event == Event::Started { id: next });
    assert!(!player.state().paused && player.state().id == next && stale != next);
    let broken = player.load(Load {
        url: "C:/does/not/exist.mkv".into(),
        ..Default::default()
    });
    let Event::Failed { id, message } = wait(&events, |event| matches!(event, Event::Failed { .. })) else {
        panic!()
    };
    println!("{message}");
    assert_eq!(id, broken);
    player.stop();
    drop(events);
    assert!(player.shutdown(Duration::from_secs(5)));
}

#[test]
#[ignore = "needs libmpv and ffmpeg"]
fn skips_segments_once() {
    let dir = tempfile::tempdir().unwrap();
    let clip = clip(dir.path());
    let player = quiet_player();
    let events = player.events();
    let segment = |start, end, auto| Segment {
        start,
        end,
        auto,
        kind: "Intro".into(),
        label: String::new(),
    };
    player.load(Load {
        url: clip.to_string_lossy().into_owned(),
        segments: vec![segment(1.0, 8.0, true), segment(9.0, 14.0, false)],
        ..Default::default()
    });
    wait(&events, |event| matches!(event, Event::Skipped(_)));
    until(&player, |state| state.position >= 7.9);
    player.seek(3.0);
    until(&player, |state| state.position < 5.0);
    thread::sleep(Duration::from_millis(700));
    assert!(player.state().position < 6.0);
    player.seek(8.8);
    wait(&events, |event| matches!(event, Event::SkipOffered(_)));
    assert!(player.accept_skip() && !player.accept_skip());
    until(&player, |state| state.position >= 13.9);
    assert!(player.shutdown(Duration::from_secs(5)));
}

#[test]
#[ignore = "needs libmpv and ffmpeg"]
fn chosen_tracks_do_not_depend_on_the_file_before() {
    let dir = tempfile::tempdir().unwrap();
    let clip = clip(dir.path());
    let small = dir.path().join("small.mkv");
    let done = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&clip)
        .args(["-map", "0:v", "-map", "0:a:0", "-c", "copy"])
        .arg(&small)
        .status();
    assert!(done.unwrap().success());
    let player = quiet_player();
    let selected = |state: &State, kind: &str| {
        let mut tracks = state.tracks.iter().filter(|t| t.kind == kind && t.selected);
        tracks.next().map(|t| t.id)
    };
    player.load(Load {
        url: small.to_string_lossy().into_owned(),
        subtitle_files: vec![SubtitleFile {
            url: dir.path().join("in.srt").to_string_lossy().into_owned(),
            selected: true,
            ..Default::default()
        }],
        ..Default::default()
    });
    until(&player, |state| selected(state, "sub") == Some(1));
    player.load(Load {
        url: clip.to_string_lossy().into_owned(),
        audio: TrackChoice::Id(2),
        subtitle: TrackChoice::Id(1),
        ..Default::default()
    });
    let state = until(&player, |state| state.loaded && state.position > 0.3);
    assert_eq!((selected(&state, "audio"), selected(&state, "sub")), (Some(2), Some(1)));
    assert!(player.shutdown(Duration::from_secs(5)));
}

#[test]
#[ignore = "needs libmpv and ffmpeg"]
fn a_segmented_stream_starts_at_the_wanted_time() {
    let dir = tempfile::tempdir().unwrap();
    let playlist = dir.path().join("clip.m3u8");
    let done = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(clip(dir.path()))
        .args(["-map", "0:v", "-r", "24000/1001", "-c:v", "mpeg2video", "-bf", "2"])
        .args(["-g", "1000", "-sc_threshold", "1000000000"])
        .args(["-force_key_frames", "expr:gte(t,n_forced*3)"])
        .args(["-hls_time", "3", "-hls_list_size", "0"])
        .arg(&playlist)
        .status();
    assert!(done.unwrap().success());
    let player = quiet_player();
    let events = player.events();
    for start in [4.0, 8.9] {
        let id = player.load(Load {
            url: playlist.to_string_lossy().into_owned(),
            start,
            paused: true,
            ..Default::default()
        });
        wait(&events, |event| *event == Event::Started { id });
        let position = player.plugin_get("time-pos").unwrap().as_f64().unwrap();
        assert!((position - start).abs() < 0.1, "{position} instead of {start}");
    }
    assert!(player.shutdown(Duration::from_secs(5)));
}

#[test]
#[ignore = "needs libmpv and ffmpeg"]
fn a_second_file_of_the_same_size_keeps_the_size() {
    let dir = tempfile::tempdir().unwrap();
    let clip = clip(dir.path());
    let sound = dir.path().join("sound.mka");
    let mut ffmpeg = Command::new("ffmpeg");
    let done = ffmpeg
        .args(["-v", "error", "-i"])
        .arg(&clip)
        .args(["-vn", "-sn"])
        .arg(&sound);
    assert!(done.status().unwrap().success());
    let load = |path: &Path| Load {
        url: path.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let player = quiet_player();
    player.load(load(&clip));
    let first = until(&player, |state| state.width > 0 && state.position > 0.3);
    player.load(load(&clip));
    let second = until(&player, |state| state.loaded && state.position > 1.0);
    assert_eq!((second.width, second.height), (first.width, first.height));
    player.load(load(&sound));
    until(&player, |state| {
        state.loaded && state.position > 0.3 && state.width == 0
    });
    assert!(player.shutdown(Duration::from_secs(5)));
}

#[test]
#[ignore = "network and libmpv"]
fn tls_certificates_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let options = PlayerOptions {
        audio_output: "null".into(),
        ..PlayerOptions::from_settings(&Playback::default(), dir.path())
    };
    let player = Player::new(None, options).unwrap();
    let events = player.events();
    let (server, _) = fake_server(|line, _| {
        let host = if line.contains("/bad") {
            "self-signed.badssl.com"
        } else {
            "badssl.com"
        };
        let playlist = format!("#EXTM3U\n#EXT-X-TARGETDURATION:5\n#EXTINF:5,\nhttps://{host}/a.ts\n#EXT-X-ENDLIST\n");
        reply("200 OK", &playlist)
    });
    for (url, trusted) in [
        ("https://badssl.com/", true),
        ("https://self-signed.badssl.com/", false),
        (&format!("{server}/good.m3u8"), true),
        (&format!("{server}/bad.m3u8"), false),
    ] {
        let id = player.load(Load {
            url: url.into(),
            ..Default::default()
        });
        let mut lines = Vec::new();
        for event in events.iter() {
            match event {
                Event::Log(line) => lines.push(line),
                Event::Failed { id: failed, .. } if failed == id => break,
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(500));
        lines.extend(
            events
                .try_iter()
                .filter_map(|event| if let Event::Log(line) = event { Some(line) } else { None }),
        );
        assert_eq!(
            lines.iter().any(|line| line.contains("tls: error")),
            !trusted,
            "{url} {lines:?}"
        );
    }
}

#[test]
#[ignore = "needs libmpv and ffmpeg"]
fn night_mode_goes_on_and_off() {
    let dir = tempfile::tempdir().unwrap();
    let player = quiet_player();
    let events = player.events();
    let id = player.load(Load {
        url: clip(dir.path()).to_string_lossy().into_owned(),
        ..Default::default()
    });
    wait(&events, |event| *event == Event::Started { id });
    for on in [true, false, true] {
        let playback = Playback {
            audio_night_mode: on,
            audio_passthrough: "ac3".into(),
            ..Default::default()
        };
        player.set_night_mode(&playback);
        let position = player.state().position;
        until(&player, |state| state.position > position + 0.3);
        let filters = player.get("af").unwrap().to_string();
        assert_eq!(filters.contains("acompressor"), on, "{filters}");
    }
    assert!(!events.try_iter().any(|event| matches!(event, Event::Log(_))));
}

#[test]
#[ignore = "needs libmpv and ffmpeg"]
fn two_songs_join_without_a_gap() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
    let ffmpeg = |arguments: &[&str]| {
        let arguments = ["-v", "error", "-y"].iter().chain(arguments);
        assert!(Command::new("ffmpeg").args(arguments).status().unwrap().success());
    };
    let whole = "aevalsrc=sin(2*PI*441*t):s=44100:d=6";
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        whole,
        "-af",
        "atrim=end_sample=132325",
        &path("a.flac"),
    ]);
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        whole,
        "-af",
        "atrim=start_sample=132325",
        &path("b.flac"),
    ]);
    let options = PlayerOptions {
        audio_output: "pcm".into(),
        extra: [
            ("ao-pcm-file", path("out.wav")),
            ("ao-pcm-waveheader", "no".into()),
            ("audio-format", "s16".into()),
            ("audio-channels", "mono".into()),
        ]
        .map(|(name, value)| (name.to_owned(), value))
        .into(),
        ..Default::default()
    };
    let player = Player::new(None, options).unwrap();
    let events = player.events();
    let song = |name: &str| Load {
        url: path(name),
        ..Default::default()
    };
    let first = player.load(song("a.flac"));
    let second = player.load_next(song("b.flac"));
    wait(&events, |event| *event == Event::Started { id: first });
    wait(&events, |event| *event == Event::Ended { id: first });
    wait(&events, |event| *event == Event::Started { id: second });
    let state = until(&player, |state| state.position > 0.);
    assert_eq!((state.id, state.duration.map(f64::round)), (second, Some(3.)));
    wait(&events, |event| *event == Event::Ended { id: second });
    assert!(player.shutdown(Duration::from_secs(5)));
    let bytes = fs::read(path("out.wav")).unwrap();
    let samples: Vec<_> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|two| f64::from(i16::from_le_bytes(*two)))
        .collect();
    assert_eq!(samples.len(), 6 * 44100);
    let jump = samples.windows(2).map(|two| (two[1] - two[0]).abs()).fold(0., f64::max);
    assert!(jump < 2100., "{jump}");
}

#[test]
#[ignore = "needs libmpv and ffmpeg"]
fn video_moves_between_windows() {
    let dir = tempfile::tempdir().unwrap();
    let clip = clip(dir.path());
    let silent = dir.path().join("silent.mkv");
    let done = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&clip)
        .args(["-map", "0:v", "-c", "copy"])
        .arg(&silent)
        .status();
    assert!(done.unwrap().success());
    let shown = |state: &State| state.tracks.iter().any(|t| t.kind == "video" && t.selected);

    for (file, has_sound) in [(&clip, true), (&silent, false)] {
        let play = |player: &Player| {
            player.load(Load {
                url: file.to_str().unwrap().into(),
                ..Default::default()
            })
        };
        let player = quiet_player();
        let events = player.events();
        let id = play(&player);
        wait(&events, |e| *e == Event::Started { id });
        for _ in 0..3 {
            player.set_window(Some((0, "null")));
            until(&player, |s| s.loaded && shown(s));
            player.set_window(None);
            let position = until(&player, |s| shown(s) != has_sound).position;
            until(&player, |s| s.position > position);
        }
        let is_bad = |e: Event| matches!(e, Event::WindowFailed | Event::Failed { .. } | Event::Ended { .. });
        assert!(!events.drain().any(is_bad));

        // This output needs a render context and there is none, so it cannot start.
        let output = Some((0, "libmpv"));
        player.set_window(output);
        wait(&events, |e| *e == Event::WindowFailed);
        let player = quiet_player();
        let events = player.events();
        player.set_window(output);
        play(&player);
        let failed = wait(&events, |e| matches!(e, Event::WindowFailed | Event::Failed { .. }));
        assert_eq!(failed, Event::WindowFailed);
    }
}

#[test]
fn a_converted_video_ends_when_it_starts_again() {
    let end = Some(120.);
    // As Jellyfin 10.11 does it when the sound is longer than the pictures.
    assert!(starts_again(119.9, 112., end));
    // Pictures out of order, a jump back in the middle, and a video without an end.
    assert!(!starts_again(119.9, 119.5, end) && !starts_again(60., 52., end) && !starts_again(119.9, 112., None));
}
