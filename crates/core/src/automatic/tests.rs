use super::*;

const MBPS: u64 = 1_000_000;

fn steps() -> Vec<Quality> {
    let source = serde_json::from_value(serde_json::json!({
        "Bitrate": 24 * MBPS, "MediaStreams": [{ "Type": "Video", "Index": 0 }]
    }));
    crate::quality::steps(&source.unwrap(), None, None)
}

fn begins(speed: Speed, needed: u64) -> String {
    match start(speed, Some(needed * MBPS), &steps()) {
        Start::Original => "original".into(),
        Start::Step(step) => step.label(),
        Start::Test => "test".into(),
    }
}

#[test]
fn the_original_plays_if_the_connection_carries_it() {
    for speed in [Speed::AtLeast(200 * MBPS), Speed::About(27 * MBPS)] {
        assert_eq!(begins(speed, 24), "original");
    }
    assert_eq!(begins(Speed::About(25 * MBPS), 24), "16 Mbps", "without room");
}

#[test]
fn a_slow_connection_gets_the_highest_speed_that_it_carries() {
    let about = |speed: f64| begins(Speed::About((speed * MBPS as f64) as u64), 24);
    assert_eq!(
        [20., 17., 9., 8., 1.2, 0.3].map(about),
        ["16 Mbps", "8 Mbps", "8 Mbps", "3 Mbps", "1 Mbps", "1 Mbps"]
    );
}

#[test]
fn a_test_is_needed_only_if_too_little_is_known() {
    assert_eq!(begins(Speed::Unknown, 24), "test");
    assert_eq!(begins(Speed::AtLeast(20 * MBPS), 24), "test");
    assert_eq!(begins(Speed::AtLeast(20 * MBPS), 6), "original");
    let nothing_to_choose = start(Speed::About(MBPS), Some(24 * MBPS), &[]);
    let unknown_bitrate = start(Speed::About(MBPS), None, &steps());
    assert_eq!([nothing_to_choose, unknown_bitrate], [Start::Original; 2]);
}

/// Four seconds in which `loaded` seconds of the video came, with 1 Mbps.
fn part(loaded: f64) -> Part {
    Part {
        time: 4.,
        loaded,
        bytes: 500_000,
        waited: 4.,
        downloaded: 0,
    }
}

#[test]
fn a_lower_speed_comes_when_the_video_is_about_to_stop() {
    let slow = [2.; 3].map(part);
    assert_eq!(too_slow(&slow, 1.9, 1.), Some(MBPS));
    assert_eq!(too_slow(&slow, 2.1, 1.), None, "enough is loaded");
    // It loses a tenth, so the end of what is loaded is far away until mpv waits.
    assert_eq!(too_slow(&[3.6; 3].map(part), 0.9, 1.), Some(MBPS));
    assert_eq!(too_slow(&[3.6; 3].map(part), 1.1, 1.), None);
    // It keeps up at the normal speed only.
    assert_eq!(too_slow(&[6.; 3].map(part), 0.9, 1.), None);
    assert_eq!(too_slow(&[6.; 3].map(part), 0.9, 2.), Some(MBPS));
}

#[test]
fn a_moment_of_bad_network_changes_nothing() {
    for times in [[0., 0., 5.], [0., 5., 0.], [5., 0., 0.]] {
        assert_eq!(too_slow(&times.map(part), 0., 1.), None);
    }
    let nothing = Part { bytes: 0, ..part(0.) };
    for gone in 0..3 {
        let mut parts = [1.; 3].map(part);
        parts[gone] = nothing;
        assert_eq!(too_slow(&parts, 0., 1.), None);
    }
}

#[test]
fn a_slow_server_is_not_a_slow_connection() {
    let converted = Part { waited: 1., ..part(2.) };
    assert_eq!(too_slow(&[converted; 3], 0., 1.), None);
}

#[test]
fn a_download_counts_for_the_speed_of_the_connection() {
    let shared = Part {
        downloaded: 1_500_000,
        ..part(2.)
    };
    assert_eq!(too_slow(&[shared; 3], 0., 1.), Some(4 * MBPS));
    // It does not count as data for the video.
    let nothing = Part { bytes: 0, ..shared };
    assert_eq!(too_slow(&[shared, nothing, shared], 0., 1.), None);
}

/// Plays with `filled` seconds of video a second for as long as three parts take, and says what the watch has found.
fn watch(watch: &mut Watch, line: &Line, state: &mut State, now: &mut Instant, filled: f64) -> Option<u64> {
    let step = Watch::INTERVAL.as_secs_f64();
    let mut found = None;
    for _ in 0..PARTS * 4 {
        *now += Watch::INTERVAL;
        state.cached_until = state.cached_until.map(|loaded| loaded + filled * step);
        line.receive((filled * step * 3e6) as u64, Watch::INTERVAL);
        found = found.or(watch.look(*now, state, line, false));
    }
    found
}

#[test]
fn the_watch_begins_again_after_a_seek_and_a_pause() {
    let playing = || State {
        loaded: true,
        rate: 1.,
        cached_until: Some(0.),
        ..Default::default()
    };
    let (line, mut now) = (Line::default(), Instant::now());
    let (mut state, mut watched) = (playing(), Watch::default());
    assert_eq!(
        watch(&mut watched, &line, &mut state, &mut now, 0.5),
        None,
        "one is missing"
    );
    let found = watch(&mut watched, &line, &mut state, &mut now, 0.5).unwrap();
    assert!((11_900_000..12_100_000).contains(&found), "{found}");
    assert_eq!(line.speed(), Speed::About(found));

    for interruption in ["seek", "pause", "load"] {
        let (mut state, mut watched) = (playing(), Watch::default());
        watch(&mut watched, &line, &mut state, &mut now, 0.5);
        let mut shown = state.clone();
        (shown.paused, shown.loaded) = (interruption == "pause", interruption != "load");
        if interruption == "seek" {
            watched.restart();
        } else {
            now += Watch::INTERVAL;
            assert_eq!(watched.look(now, &shown, &line, false), None);
        }
        assert_eq!(
            watch(&mut watched, &line, &mut state, &mut now, 0.5),
            None,
            "{interruption}"
        );
    }
}

#[test]
fn a_player_that_waits_has_nothing_left() {
    for buffering in [false, true] {
        let mut state = State {
            loaded: true,
            rate: 1.,
            cached_until: Some(30.),
            buffering,
            ..Default::default()
        };
        let (line, mut now, mut watched) = (Line::default(), Instant::now(), Watch::default());
        watch(&mut watched, &line, &mut state, &mut now, 0.5);
        let found = watch(&mut watched, &line, &mut state, &mut now, 0.5);
        assert_eq!(found.is_some(), buffering);
    }
}

/// What the watch finds in a video that loses half a second each second.
fn found(change: impl Fn(&mut State), is_original: bool) -> bool {
    let mut state = State {
        loaded: true,
        rate: 1.,
        cached_until: Some(0.),
        ..Default::default()
    };
    change(&mut state);
    let (line, mut now, mut watched) = (Line::default(), Instant::now(), Watch::default());
    (0..PARTS * 10).any(|_| {
        now += Watch::INTERVAL;
        state.cached_until = state
            .cached_until
            .map(|loaded| loaded + 0.5 * Watch::INTERVAL.as_secs_f64());
        line.receive(1000, Watch::INTERVAL);
        watched.look(now, &state, &line, is_original).is_some()
    })
}

#[test]
fn an_original_has_to_stand_still_before_the_server_is_asked() {
    assert!(found(|_| (), false));
    assert!(!found(|_| (), true));
    assert!(found(|state| state.buffering = true, true));
}

#[test]
fn a_switch_near_the_end_does_not_help() {
    assert!(found(|state| state.duration = Some(70.), false));
    assert!(!found(|state| state.duration = Some(50.), false));
}

#[test]
fn a_part_that_the_user_goes_through_fast_changes_nothing() {
    // It loads one and a half seconds in a second, which is enough at the normal speed.
    for rate in [1., 3.] {
        let mut state = State {
            loaded: true,
            rate,
            cached_until: Some(0.),
            buffering: true,
            ..Default::default()
        };
        let (line, mut now, mut watched) = (Line::default(), Instant::now(), Watch::default());
        for _ in 0..3 {
            assert_eq!(watch(&mut watched, &line, &mut state, &mut now, 1.5), None, "{rate}");
        }
    }
}

#[test]
fn the_watch_learns_how_fast_the_connection_is() {
    let mut state = State {
        loaded: true,
        rate: 1.,
        cached_until: Some(0.),
        ..Default::default()
    };
    let (line, mut now) = (Line::default(), Instant::now());
    assert_eq!(watch(&mut Watch::default(), &line, &mut state, &mut now, 4.), None);
    let Speed::AtLeast(speed) = line.speed() else {
        panic!("{:?}", line.speed());
    };
    assert!((95_000_000..97_000_000).contains(&speed), "{speed}");
}
