use std::cell::Cell;
use std::sync::atomic::AtomicUsize;

use serde_json::json;

use super::*;
use crate::api::tests::{TOKEN, fake_server, reply, signed_in, test_data};
use crate::api::{ItemsQuery, MediaStream, SocketEvent};
use crate::mpv::PlayerOptions;
use crate::mpv::Track;

#[derive(Default)]
struct FakePlayer {
    loads: Mutex<Vec<Load>>,
    state: Mutex<State>,
    listeners: Mutex<Vec<Sender<Event>>>,
    segments: Mutex<Vec<Segment>>,
    subtitles: Mutex<Vec<TrackChoice>>,
    second_subtitles: Mutex<Vec<TrackChoice>>,
    next: Mutex<Vec<Option<Load>>>,
    /// How often the session has asked for the state.
    looks: AtomicUsize,
}

impl FakePlayer {
    fn emit(&self, event: Event) {
        for listener in self.listeners.lock().unwrap().iter() {
            let _ = listener.send(event.clone());
        }
    }
}

impl Backend for FakePlayer {
    fn load(&self, load: Load) -> u64 {
        let mut state = self.state.lock().unwrap();
        *state = State {
            id: state.id + 1,
            position: load.start,
            duration: Some(100.0),
            ..Default::default()
        };
        self.loads.lock().unwrap().push(load);
        state.id
    }

    fn load_next(&self, load: Load) -> u64 {
        self.next.lock().unwrap().push(Some(load));
        self.state.lock().unwrap().id + 1
    }

    fn forget_next(&self) {
        self.next.lock().unwrap().push(None);
    }

    fn stop(&self) {
        self.state.lock().unwrap().id += 1;
    }

    fn state(&self) -> Arc<State> {
        self.looks.fetch_add(1, Ordering::Relaxed);
        Arc::new(self.state.lock().unwrap().clone())
    }

    fn events(&self) -> Receiver<Event> {
        let (sender, receiver) = flume::unbounded();
        self.listeners.lock().unwrap().push(sender);
        receiver
    }

    fn select_audio(&self, _: TrackChoice) {}

    fn select_subtitle(&self, track: TrackChoice) {
        self.subtitles.lock().unwrap().push(track);
    }

    fn select_second_subtitle(&self, track: TrackChoice) {
        self.second_subtitles.lock().unwrap().push(track);
    }

    fn set_segments(&self, segments: Vec<Segment>) {
        *self.segments.lock().unwrap() = segments;
    }
}

fn answer(line: &str, text: &str) -> String {
    let forced = text.contains(r#""EnableDirectPlay":false"#);
    let body = if line.contains("/PlaybackInfo") {
        json!({
            "PlaySessionId": if forced { "forced" } else { "direct" },
            "MediaSources": [{
                "Id": "s", "SupportsDirectPlay": !forced, "DefaultAudioStreamIndex": 1,
                "TranscodingUrl": forced.then_some("/Videos/e1/master.m3u8?ApiKey=x"),
                "MediaStreams": [
                    { "Type": "Video", "Index": 0 }, { "Type": "Audio", "Index": 1 },
                    { "Type": "Subtitle", "Index": 2, "Codec": "ass" },
                    { "Type": "Subtitle", "Index": 3, "Codec": "subrip", "IsExternal": true }
                ]
            }, { "Id": "alternate", "SupportsDirectPlay": true }]
        })
    } else if line.contains("/MediaSegments/") {
        json!({ "Items": [{ "Type": "Intro", "StartTicks": 0, "EndTicks": 300_000_000 }] })
    } else if line.contains("/Episodes") {
        let here = |id| json!({ "Id": id, "Type": "Episode", "MediaType": "Video", "SeriesId": "show" });
        let gone = json!({ "Id": "gone", "LocationType": "Virtual" });
        json!({ "Items": [here("e0"), here("e1"), gone, here("e2")] })
    } else {
        return reply("200 OK", "");
    };
    reply("200 OK", &body.to_string())
}

struct Setup {
    session: PlaybackSession,
    client: Client,
    player: Arc<FakePlayer>,
    log: Arc<Mutex<Vec<String>>>,
    events: Receiver<SessionEvent>,
    changes: Receiver<SessionEvent>,
    loading: Cell<bool>,
    store: Store,
    _dir: tempfile::TempDir,
}

fn setup() -> Setup {
    setup_with(answer)
}

fn setup_with(answer: impl Fn(&str, &str) -> String + Send + 'static) -> Setup {
    setup_after(Default::default(), answer)
}

fn setup_after(last: Arc<LastPlayed>, answer: impl Fn(&str, &str) -> String + Send + 'static) -> Setup {
    setup_here(last, &[], answer).0
}

/// The last ones of the show are on the disk. The server has made "e8" smaller for that.
fn setup_here(
    last: Arc<LastPlayed>,
    here: &[&str],
    answer: impl Fn(&str, &str) -> String + Send + 'static,
) -> (Setup, Client, Offline) {
    let (base, log) = fake_server(answer);
    let dir = tempfile::tempdir().unwrap();
    for (n, id) in here.iter().enumerate() {
        let title = dir.path().join("downloads/server/u1").join(id);
        std::fs::create_dir_all(&title).unwrap();
        std::fs::write(title.join("file.mkv"), "whole").unwrap();
        let item = json!({
            "Id": id, "Type": "Episode", "MediaType": "Video", "SeriesId": "show", "IndexNumber": n, "RunTimeTicks": 6_000_000_000u64
        });
        let streams = json!([
            { "Type": "Video", "Index": 0 }, { "Type": "Audio", "Index": 1 },
            { "Type": "Subtitle", "Index": 3, "Codec": "subrip", "IsExternal": true }
        ]);
        let notes = json!({
            "item": item, "source": { "Id": "s", "Bitrate": 25_000_000, "MediaStreams": streams }, "state": "Done",
            "file": "file.mkv", "length": 5, "quality": (*id == "e8").then_some(8),
            "subtitles": [{ "index": 3, "file": "subtitles-0.srt" }],
            "segments": [{ "Type": "Intro", "StartTicks": 0, "EndTicks": 200_000_000 }]
        });
        std::fs::write(title.join("title.json"), notes.to_string()).unwrap();
    }
    let offline = Offline::open(&dir.path().join("downloads"), dir.path(), "server", "u1").unwrap();
    let client = signed_in(&base);
    let store = Store::open_at(dir.path().to_owned()).unwrap();
    let player = Arc::new(FakePlayer::default());
    let session = PlaybackSession::new(client.clone(), store.clone(), player.clone(), last);
    session.use_downloads((!here.is_empty()).then(|| offline.watch()));
    let (events, changes) = (session.events(), session.events());
    let setup = Setup {
        session,
        client: client.clone(),
        player,
        log,
        events,
        changes,
        loading: Cell::new(false),
        store,
        _dir: dir,
    };
    (setup, client, offline)
}

fn episode(id: &str) -> Item {
    serde_json::from_value(json!({ "Id": id, "Type": "Episode", "MediaType": "Video", "SeriesId": "show" })).unwrap()
}

fn until(what: &str, check: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !check() {
        assert!(Instant::now() < end, "{what}");
        thread::sleep(Duration::from_millis(5));
    }
}

impl Setup {
    fn sent(&self, path: &str) -> Vec<String> {
        self.log
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.lines().next().unwrap().contains(path))
            .cloned()
            .collect()
    }

    fn loads(&self) -> usize {
        self.player.loads.lock().unwrap().len()
    }
}

#[test]
fn resume_uses_selected_version() {
    let s = setup();
    s.session.play(
        vec![episode("e1")],
        0,
        PlayOptions {
            start: 20.0,
            media_source_id: Some("alternate".into()),
            ..Default::default()
        },
    );
    until("alternate version", || s.loads() == 1);
    let loads = s.player.loads.lock().unwrap();
    assert!(loads[0].url.contains("mediaSourceId=alternate"));
    assert_eq!(loads[0].start, 20.0);
}

#[test]
fn falls_back_to_transcoding_once() {
    let s = setup();
    s.session.play(
        vec![episode("e1")],
        0,
        PlayOptions {
            start: 20.0,
            ..Default::default()
        },
    );
    until("direct", || s.loads() == 1);
    s.player.emit(Event::Started { id: 1 });
    until("start report", || s.sent("Sessions/Playing ").len() == 1);
    s.player.state.lock().unwrap().position = 42.0;
    s.player.emit(Event::Failed {
        id: 1,
        message: "broken".into(),
    });
    until("transcode", || s.loads() == 2);
    {
        let loads = s.player.loads.lock().unwrap();
        assert!(loads[0].url.contains("/Videos/e1/stream?static=true") && loads[0].start == 20.0);
        assert!(loads[1].url.ends_with("/Videos/e1/master.m3u8?") || loads[1].url.ends_with("/master.m3u8"));
        assert_eq!(loads[1].start, 42.0);
        assert!(!format!("{loads:?}").contains(TOKEN));
    }
    until("playing", || s.session.now_playing().is_some_and(|now| now.fell_back));
    assert_eq!(s.session.now_playing().unwrap().method, PlayMethod::Transcode);

    s.player.emit(Event::Failed {
        id: 1,
        message: "late".into(),
    });
    s.player.emit(Event::Failed {
        id: 2,
        message: "broken again".into(),
    });
    let failed = s.events.iter().find_map(|event| match event {
        SessionEvent::Failed { message, .. } => Some(message),
        _ => None,
    });
    assert_eq!(failed.unwrap(), "The player could not play this: broken again.");
    until("cleanup", || !s.sent("ActiveEncodings").is_empty());
    assert!(s.loads() == 2 && s.session.now_playing().is_none());
    assert!(s.sent("ActiveEncodings")[0].contains("playSessionId=forced"));
}

#[test]
fn transcoding_rules_reach_the_server() {
    let s = setup();
    s.store
        .update(|settings| settings.playback.transcode = ["hevc", "1080p"].map(String::from).into());
    s.session.play(vec![episode("e1")], 0, PlayOptions::default());
    until("load", || s.loads() == 1);
    let request = &s.sent("PlaybackInfo")[0];
    let body: serde_json::Value = serde_json::from_str(&request[request.find('{').unwrap()..]).unwrap();
    let profile = &body["DeviceProfile"];
    assert_eq!(profile["DirectPlayProfiles"][0]["VideoCodec"], "-hevc");
    assert_eq!(profile["TranscodingProfiles"][0]["VideoCodec"], "h264,mpeg4,mpeg2video");
    let limits = profile["CodecProfiles"].as_array().unwrap();
    assert!(limits.len() == 1 && limits[0]["Conditions"][0]["Property"] == "Width");
}

#[test]
fn group_playback_keeps_the_server_queue_and_playlist_id() {
    let s = setup();
    s.store.update(|settings| settings.playback.cinema_mode = true);
    s.session.play(
        vec![episode("e1")],
        0,
        PlayOptions {
            sync_entry: Some("group-entry".into()),
            ..Default::default()
        },
    );
    until("group item", || s.loads() == 1);
    s.player.emit(Event::Started { id: 1 });
    until("group report", || !s.sent("Sessions/Playing ").is_empty());
    assert!(s.sent("Sessions/Playing ")[0].contains(r#""PlaylistItemId":"group-entry""#));
    assert!(s.sent("/Intros").is_empty());
    assert!(s.sent("/Episodes").is_empty());
    assert!(s.sent("/MediaSegments").is_empty());
    s.player.emit(Event::Ended { id: 1 });
    until("group playback stopped", || s.session.now_playing().is_none());
    assert_eq!(s.loads(), 1);
}

#[test]
fn the_rest_of_a_list_follows_only_its_own_start() {
    let s = setup();
    let song = |id: &str| -> Item {
        serde_json::from_value(json!({ "Id": id, "Type": "Audio", "MediaType": "Audio" })).unwrap()
    };
    let ids = || -> Vec<String> {
        let queue = s.session.queue();
        queue.entries().iter().map(|entry| entry.item.id.clone()).collect()
    };
    // The queue is not there yet when the rest comes, because the player has to stop something else first.
    s.session.play(vec![song("a"), song("b")], 0, PlayOptions::default());
    s.session.extend("b".into(), vec![song("c")]);
    s.session.extend("c".into(), vec![song("d")]);
    until("the whole list", || ids() == ["a", "b", "c", "d"]);
    // Something else plays now.
    s.session.play(vec![song("x")], 0, PlayOptions::default());
    s.session.extend("d".into(), vec![song("e")]);
    s.session.extend("x".into(), vec![song("y")]);
    until("the other list", || ids() == ["x", "y"]);
}

#[test]
fn restart_keeps_the_position_the_pause_and_the_source() {
    let s = setup();
    s.session.restart();
    s.session.play(vec![episode("e1")], 0, PlayOptions::default());
    until("first load", || s.loads() == 1);
    s.player.emit(Event::Started { id: 1 });
    s.player.emit(Event::Position { id: 1, position: 42.0 });
    until("start report", || s.sent("Sessions/Playing ").len() == 1);
    s.player.state.lock().unwrap().paused = true;
    s.player.stop();
    s.player.emit(Event::Failed {
        id: 2,
        message: "stopped".into(),
    });
    s.session.restart();
    until("second load", || s.loads() == 2);
    s.player.emit(Event::Started { id: 3 });
    until("progress report", || s.sent("Sessions/Playing/Progress").len() == 1);
    assert_eq!(s.reported(), ["start"]);
    let load = s.player.loads.lock().unwrap()[1].clone();
    assert!(load.start == 42.0 && load.paused);
    until("playing", || s.session.now_playing().is_some());
    assert!(!s.session.now_playing().unwrap().fell_back);
}

#[test]
fn reports_and_continues_with_the_next_episode() {
    let s = setup();
    s.session.play(vec![episode("e1")], 0, PlayOptions::default());
    until("both neighbors", || s.session.queue().entries().len() == 3);
    until("segments", || s.player.segments.lock().unwrap().len() == 1);
    let extra = Segment {
        start: 50.0,
        end: 60.0,
        ..Default::default()
    };
    s.session.set_plugin_segments("p", "other", vec![extra.clone()]);
    s.session.set_plugin_segments("p", "e1", vec![extra]);
    until("plugin segments", || s.player.segments.lock().unwrap().len() == 2);

    s.player.emit(Event::Started { id: 1 });
    s.player.emit(Event::Paused(true));
    until("progress", || !s.sent("Sessions/Playing/Progress").is_empty());
    let reports = s.sent("Sessions/Playing/Progress").len();
    s.player.emit(Event::VolumeChanged);
    until("volume", || s.sent("Sessions/Playing/Progress").len() > reports);
    s.player.state.lock().unwrap().ended = true;
    s.player.emit(Event::Ended { id: 1 });
    until("next", || s.loads() == 2);
    until("stopped", || s.sent("Sessions/Playing/Stopped").len() == 1);
    let stopped = &s.sent("Sessions/Playing/Stopped")[0];
    assert!(stopped.contains(r#""PositionTicks":1000000000"#) && stopped.contains(r#""ItemId":"e1""#));
    assert_eq!(s.session.queue().current().unwrap().item.id, "e2");

    s.store.update(|settings| settings.playback.auto_play_next = false);
    s.session.edit_queue(|queue| queue.append(vec![episode("e3")]));
    s.player.emit(Event::Ended { id: 2 });
    assert!(s.events.iter().any(|event| matches!(event, SessionEvent::Stopped)));
    assert_eq!(s.loads(), 2);
    assert!(s.session.shutdown(Duration::from_secs(5)));
}

#[test]
fn the_player_knows_when_the_colors_change() {
    let ranges = ["SDR", "HDR10", "HLG", "HLG", "SDR", "SDR"];
    let s = setup_with(move |line, text| {
        let Some(id) = line
            .split_once("/Items/")
            .and_then(|(_, rest)| rest.split_once("/PlaybackInfo"))
        else {
            return answer(line, text);
        };
        let range = ranges[id.0.parse::<usize>().unwrap()];
        let video = json!({ "Type": "Video", "Index": 0, "VideoRangeType": range });
        let source = json!({ "Id": "s", "SupportsDirectPlay": true, "MediaStreams": [video] });
        reply("200 OK", &json!({ "MediaSources": [source] }).to_string())
    });
    let items = (0..ranges.len()).map(|id| episode(&id.to_string())).collect();
    s.session.play(items, 0, PlayOptions::default());
    for (at, transfer) in ["bt.1886", "pq", "hlg", "hlg", "bt.1886"].into_iter().enumerate() {
        until("load", || s.loads() == at + 1);
        s.player.state.lock().unwrap().transfer = Some(transfer.to_owned());
        s.session.next();
    }
    until("the last one", || s.loads() == ranges.len());
    let loads = s.player.loads.lock().unwrap();
    let changes: Vec<_> = loads.iter().map(|load| load.has_other_colors).collect();
    assert_eq!(changes, [false, true, true, false, true, false]);
}

#[test]
fn colors_of_a_converted_video_are_unknown() {
    let source = |range: &str, is_direct: bool| {
        let video = json!({ "Type": "Video", "Index": 0, "VideoRangeType": range });
        let source = json!({ "SupportsDirectPlay": is_direct, "TranscodingUrl": "/x.m3u8", "MediaStreams": [video] });
        serde_json::from_value::<MediaSource>(source).unwrap()
    };
    assert!(!has_other_colors("pq", &source("DOVIWithHDR10", true)));
    assert!(has_other_colors("pq", &source("DOVIWithHLG", true)));
    assert!(has_other_colors("pq", &source("HDR10", false)));
    assert!(has_other_colors("bt.1886", &source("HDR10", false)));
    assert!(!has_other_colors("bt.1886", &source("SDR", false)));
    assert!(!has_other_colors("pq", &MediaSource::default()));
}

#[test]
fn an_episode_has_the_one_before_and_after() {
    let s = setup();
    let names = || {
        let queue = s.session.queue();
        let entries = queue.entries();
        let names: Vec<_> = entries.iter().map(|entry| entry.item.id.as_str()).collect();
        names.join(" ")
    };
    s.session.play(vec![episode("e2")], 0, PlayOptions::default());
    until("the one before the last", || names() == "e1 e2");
    s.session.previous();
    until("previous", || s.loads() == 2);
    assert_eq!(s.session.queue().current().unwrap().item.id, "e1");
    until("one more", || names() == "e0 e1 e2");
    s.session.next();
    until("next", || s.loads() == 3);
    assert_eq!(s.session.queue().current().unwrap().item.id, "e2");

    // The one before is in the queue already, but later.
    s.session.play(
        vec![episode("e1"), episode("e2"), episode("e0")],
        0,
        PlayOptions::default(),
    );
    thread::sleep(Duration::from_millis(200));
    assert_eq!(names(), "e1 e2 e0");

    // A list that goes on with something else keeps its beginning.
    let asked = s.sent("/Episodes").len();
    s.session
        .play(vec![episode("e1"), episode("other")], 0, PlayOptions::default());
    until("asked", || s.sent("/Episodes").len() > asked);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(names(), "e1 other");
}

#[test]
fn specials_do_not_come_before_the_first_season() {
    let episode = |id: &str, season: i32, here: bool| -> Item {
        let place = if here { "FileSystem" } else { "Virtual" };
        serde_json::from_value(json!({ "Id": id, "ParentIndexNumber": season, "LocationType": place })).unwrap()
    };
    // The server can also put a special between the episodes of a season.
    let all = [
        ("s1", 0, true),
        ("s2", 0, true),
        ("a", 1, true),
        ("gone", 1, false),
        ("x", 0, true),
        ("b", 1, true),
    ];
    let around = |id: &str| {
        let list = all.map(|(id, season, here)| episode(id, season, here)).into();
        let (previous, next) = neighbors(list, id);
        [previous, next]
            .map(|item| item.map_or("-".to_owned(), |item| item.id.clone()))
            .join(" ")
    };
    assert_eq!(around("a"), "- x");
    assert_eq!(around("x"), "a b");
    assert_eq!(around("b"), "x -");
    assert_eq!(around("s2"), "s1 a");
    assert_eq!(around("s1"), "- s2");
    assert_eq!(around("nobody"), "- -");
}

#[test]
fn a_background_shutdown_ends_when_the_server_has_the_position() {
    let saved = Arc::new(Mutex::new(String::new()));
    let server = saved.clone();
    let s = setup_with(move |line, text| {
        if line.contains("Sessions/Playing/Stopped") {
            thread::sleep(Duration::from_millis(300));
            *server.lock().unwrap() = text.to_owned();
        }
        answer(line, text)
    });
    s.session.play(vec![episode("e1")], 0, PlayOptions::default());
    until("load", || s.loads() == 1);
    s.player.emit(Event::Started { id: 1 });
    until("start report", || s.sent("Sessions/Playing ").len() == 1);
    s.player.state.lock().unwrap().position = 42.0;
    let ended = s.session.shutdown_in_background(Duration::from_secs(5));
    assert!(ended.recv().is_err());
    assert!(saved.lock().unwrap().contains(r#""PositionTicks":420000000"#));
}

#[test]
fn the_sleep_timer_stops_after_the_current_entry() {
    let s = setup();
    let items = ["a", "b", "c"].map(episode).to_vec();
    s.session.play(items, 0, PlayOptions::default());
    until("first", || s.loads() == 1);
    s.session.stop_after_current(true);
    s.session.stop_after_current(false);
    s.player.emit(Event::Ended { id: 1 });
    until("second", || s.loads() == 2);
    s.session.stop_after_current(true);
    s.player.emit(Event::Ended { id: 2 });
    assert!(s.events.iter().any(|event| matches!(event, SessionEvent::Stopped)));
    assert_eq!(s.loads(), 2);
}

#[test]
fn a_second_subtitle_stays_for_the_next_episode() {
    let last = Arc::new(LastPlayed::default());
    let s = setup_after(last, |line, text| {
        let answered = answer(line, text);
        let text_stream = |index: i32| format!(r#""Index":{index},"IsTextSubtitleStream":true,"#);
        if line.contains("/PlaybackInfo") {
            let (_, body) = answered.split_once("\r\n\r\n").unwrap();
            let body = body
                .replace(r#""Index":2,"#, &format!(r#"{}"Language":"ger","#, text_stream(2)))
                .replace(r#""Index":3,"#, &format!(r#"{}"Language":"eng","#, text_stream(3)));
            return reply("200 OK", &body);
        }
        answered
    });
    s.session
        .play(vec![episode("e1"), episode("e2")], 0, PlayOptions::default());
    until("first", || s.loads() == 1);
    let second = || s.player.second_subtitles.lock().unwrap().clone();
    let load = |id, url: Option<String>| {
        let mut state = s.player.state.lock().unwrap();
        state.loaded = true;
        state.tracks = Arc::new(Vec::from_iter(url.map(|url| Track {
            id: 7,
            kind: "sub".into(),
            external_filename: url,
            ..Default::default()
        })));
        drop(state);
        s.player.emit(Event::Loaded { id });
    };
    load(1, None);
    s.session.select_subtitle(2);
    until("one", || {
        s.session
            .now_playing()
            .is_some_and(|now| now.subtitle_stream_index == 2)
    });
    let offered: Vec<_> = s
        .session
        .now_playing()
        .unwrap()
        .second_subtitles()
        .map(|s| s.index)
        .collect();
    assert_eq!(offered, [3]);
    s.session.select_second_subtitle(3);
    until("chosen", || second() == [TrackChoice::Off]);
    let file = |at: usize| s.player.loads.lock().unwrap()[at].subtitle_files[0].url.clone();
    load(1, Some(file(0)));
    until("shown", || second().last() == Some(&TrackChoice::Id(7)));
    s.player.emit(Event::TracksChanged);

    s.player.emit(Event::Ended { id: 1 });
    until("next", || s.loads() == 2);
    assert_eq!(second(), [TrackChoice::Off, TrackChoice::Id(7), TrackChoice::Off]);
    until("kept", || {
        s.session
            .now_playing()
            .is_some_and(|now| now.second_subtitle_index == 3)
    });
    load(2, Some(file(1)));
    until("shown again", || {
        second().len() == 4 && second()[3] == TrackChoice::Id(7)
    });

    s.session.select_subtitle(3);
    until("moved", || second().len() == 5 && second()[4] == TrackChoice::Off);
    let now = s.session.now_playing().unwrap();
    assert_eq!((now.subtitle_stream_index, now.second_subtitle_index), (3, NO_SUBTITLE));
}

#[test]
fn the_next_song_is_ready_before_the_end() {
    let s = setup();
    let song = |id: &str| -> Item {
        serde_json::from_value(
            json!({ "Id": id, "Type": "Audio", "MediaType": "Audio", "RunTimeTicks": 1_000_000_000_i64 }),
        )
        .unwrap()
    };
    let next = || s.player.next.lock().unwrap().clone();
    let position = |id: u64, position: f64| {
        s.player.state.lock().unwrap().position = position;
        s.player.emit(Event::Position { id, position });
    };
    let goes_on = || s.player.state.lock().unwrap().id += 1;
    s.session
        .play(["a", "b", "c"].map(song).to_vec(), 0, PlayOptions::default());
    until("first", || s.loads() == 1);
    s.player.emit(Event::Started { id: 1 });
    position(1, 70.);
    position(1, 85.);
    position(1, 86.);
    until("prepared", || next().len() == 1);
    assert!(next()[0].as_ref().unwrap().url.contains("/Audio/b/"));
    goes_on();
    s.player.emit(Event::Ended { id: 1 });
    until("second", || {
        s.session.now_playing().is_some_and(|now| now.item.id == "b")
    });
    assert_eq!(s.loads(), 1);
    until("reported", || s.sent("Sessions/Playing/Stopped").len() == 1);
    assert!(s.sent("Sessions/Playing/Stopped")[0].contains(r#""PositionTicks":1000000000"#));

    position(2, 90.);
    until("third prepared", || next().len() == 2);
    s.session.edit_queue(|queue| queue.repeat = Repeat::One);
    until("dropped", || next().len() == 3 && next()[2].is_none());
    position(2, 91.);
    until("again", || next().len() == 4);
    assert!(next()[3].as_ref().unwrap().url.contains("/Audio/b/"));
    s.session.stop_after_current(true);
    until("sleep timer", || next().len() == 5 && next()[4].is_none());
    s.player.emit(Event::Ended { id: 2 });
    assert!(s.events.iter().any(|event| matches!(event, SessionEvent::Stopped)));
    assert_eq!(s.loads(), 1);
}

#[test]
fn a_song_that_comes_too_late_does_not_start_paused() {
    let (gate, wait) = flume::bounded::<()>(0);
    let s = setup_with(move |line, text| {
        if line.contains("/Items/b/PlaybackInfo") && !wait.is_disconnected() {
            let _ = wait.recv();
        }
        answer(line, text)
    });
    let song = |id: &str| -> Item {
        serde_json::from_value(
            json!({ "Id": id, "Type": "Audio", "MediaType": "Audio", "RunTimeTicks": 1_000_000_000_i64 }),
        )
        .unwrap()
    };
    s.session.play(["a", "b"].map(song).to_vec(), 0, PlayOptions::default());
    until("first", || s.loads() == 1);
    s.player.emit(Event::Started { id: 1 });
    s.player.state.lock().unwrap().position = 86.;
    s.player.emit(Event::Position { id: 1, position: 86. });
    until("asked", || !s.sent("/Items/b/PlaybackInfo").is_empty());
    // The song is over, and mpv has paused itself.
    let state = |state: &mut State| (state.ended, state.paused) = (true, true);
    state(&mut s.player.state.lock().unwrap());
    s.player.emit(Event::Ended { id: 1 });
    drop(gate);
    until("second", || s.loads() == 2);
    assert!(s.player.next.lock().unwrap().is_empty());
    let loads = s.player.loads.lock().unwrap();
    assert!(loads[1].url.contains("/Audio/b/") && !loads[1].paused);
}

#[test]
fn the_last_channel_is_the_one_before() {
    let last = Arc::new(LastPlayed::default());
    let channel = |id: &str| -> Item {
        serde_json::from_value(json!({ "Id": id, "Type": "TvChannel", "MediaType": "Video" })).unwrap()
    };
    let before = |s: &Setup| s.session.last_channel().map(|channel| channel.id.clone());
    let play = |s: &Setup, item: Item| {
        let id = item.id.clone();
        s.session.play(vec![item], 0, PlayOptions::default());
        until("playing", || {
            s.session.now_playing().is_some_and(|now| now.item.id == id)
        });
    };
    let s = setup_after(last.clone(), answer);
    play(&s, channel("a"));
    assert_eq!(before(&s), None);
    play(&s, channel("b"));
    assert_eq!(before(&s).as_deref(), Some("a"));
    play(&s, episode("e1"));
    assert_eq!(before(&s), None);
    assert!(s.session.shutdown(Duration::from_secs(5)));

    let s = setup_after(last, answer);
    play(&s, channel("a"));
    assert_eq!(before(&s).as_deref(), Some("b"));
    s.session.select_subtitle(NO_SUBTITLE);
    until("still", || !s.player.subtitles.lock().unwrap().is_empty());
    assert_eq!(before(&s).as_deref(), Some("b"));
}

#[test]
fn removing_the_current_entry_plays_the_next_one() {
    let s = setup();
    s.session
        .play(vec![episode("a"), episode("b")], 0, PlayOptions::default());
    until("first", || s.loads() == 1);
    let id = s.session.queue().current().unwrap().id;
    s.session.edit_queue(|queue| queue.remove(id));
    until("second", || s.loads() == 2);
    assert!(s.player.loads.lock().unwrap()[1].url.contains("/Videos/b/"));
    s.session.select_subtitle(2);
    s.session.select_subtitle(NO_SUBTITLE);
    until("subtitles", || s.player.subtitles.lock().unwrap().len() == 2);
    assert_eq!(
        *s.player.subtitles.lock().unwrap(),
        [TrackChoice::Id(1), TrackChoice::Off]
    );
}

#[test]
fn tracks_follow_the_choice_of_the_server() {
    let stream = |index, kind: &str, language: &str, forced| MediaStream {
        index,
        kind: kind.into(),
        language: Some(language.into()),
        is_forced: forced,
        ..Default::default()
    };
    let source = MediaSource {
        default_audio_stream_index: Some(1),
        default_subtitle_stream_index: Some(4),
        media_streams: vec![
            stream(1, "Audio", "eng", false),
            stream(2, "Audio", "deu", false),
            stream(3, "Subtitle", "ger", true),
            stream(4, "Subtitle", "eng", false),
            stream(5, "Subtitle", "ger", false),
        ],
        ..Default::default()
    };
    let choose = |audio, subtitle: &str, mode| {
        let playback = Playback {
            audio_language: "de".into(),
            subtitle_language: subtitle.into(),
            subtitle_mode: mode,
            ..Default::default()
        };
        choose_tracks(&source, &playback, audio, None)
    };
    for mode in [
        SubtitleMode::Default,
        SubtitleMode::Always,
        SubtitleMode::OnlyForced,
        SubtitleMode::Smart,
    ] {
        assert_eq!(choose(None, "de", mode), (Some(1), 4));
    }
    assert_eq!(choose(Some(2), "de", SubtitleMode::Always), (Some(2), 4));
    assert_eq!(choose(Some(2), "de-DE", SubtitleMode::Smart), (Some(2), 3));
    assert_eq!(choose(Some(2), "eng", SubtitleMode::Smart), (Some(2), 4));
    assert_eq!(choose(Some(2), "fre", SubtitleMode::Smart), (Some(2), NO_SUBTITLE));
    assert_eq!(
        choose_tracks(&source, &Playback::default(), Some(2), Some(5)),
        (Some(2), 5)
    );
}

fn two_versions(line: &str, text: &str) -> String {
    if line.contains("/Users/Me") {
        return reply("200 OK", r#"{"Policy":{"EnableVideoPlaybackTranscoding":true}}"#);
    }
    if line.contains("/Intros") {
        return reply(
            "200 OK",
            r#"{"Items":[{"Id":"intro","MediaSources":[{"Id":"intro-4k"}]}]}"#,
        );
    }
    if !line.contains("/PlaybackInfo") {
        return answer(line, text);
    }
    let asked = body(text);
    let item = line.split('/').nth(3).unwrap();
    let id = |name: &str| format!("{item}-{name}");
    let stream = |kind: &str, index: i32, codec: &str, language: &str| json!({ "Type": kind, "Index": index, "Codec": codec, "Language": language });
    let sources = [
        json!({ "Id": id("4k"), "Bitrate": 25_000_000, "MediaStreams": [
            { "Type": "Video", "Index": 0, "Codec": "hevc", "Width": 3840, "Height": 2160 },
            stream("Audio", 1, "truehd", "eng"), stream("Audio", 2, "ac3", "ger"),
            stream("Subtitle", 3, "subrip", "eng"), stream("Subtitle", 4, "PGSSUB", "eng")
        ] }),
        json!({ "Id": id("hd"), "Bitrate": 8_000_000, "DefaultSubtitleStreamIndex": 4, "MediaStreams": [
            { "Type": "Video", "Index": 0, "Codec": "h264", "Width": 1920, "Height": 1080 },
            stream("Audio", 1, "aac", "ger"), stream("Audio", 2, "aac", "eng"),
            stream("Subtitle", 3, "subrip", "ger"), stream("Subtitle", 4, "subrip", "eng"),
            stream("Subtitle", 5, "PGSSUB", "eng")
        ] }),
    ];
    let limit = asked["MaxStreamingBitrate"].as_i64().unwrap();
    let mut sources: Vec<_> = sources
        .into_iter()
        .filter(|source| asked["MediaSourceId"].is_null() || asked["MediaSourceId"] == source["Id"])
        .map(|mut source| {
            let direct = source["Bitrate"].as_i64().unwrap() <= limit && asked["EnableDirectPlay"] == true;
            source["SupportsDirectPlay"] = json!(direct);
            source["DefaultAudioStreamIndex"] = json!(if direct { 1 } else { 2 });
            if !direct {
                source["TranscodingUrl"] = json!(format!("/Videos/{item}/master.m3u8"));
            }
            source
        })
        .collect();
    sources.sort_by_key(|source| source["SupportsDirectPlay"] == false);
    let code = sources.is_empty().then_some("NoCompatibleStream");
    let info = json!({ "PlaySessionId": "x", "MediaSources": sources, "ErrorCode": code });
    reply("200 OK", &info.to_string())
}

fn body(request: &str) -> serde_json::Value {
    serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap()
}

fn play_first(s: &Setup, items: Vec<Item>) {
    s.session.play(items, 0, PlayOptions::default());
    until("first load", || s.loads() == 1);
    s.player.emit(Event::Started { id: 1 });
    until("start report", || s.sent("Sessions/Playing ").len() == 1);
}

impl Setup {
    fn step(&self, name: &str) -> Option<Quality> {
        self.session
            .qualities(self.store.get().playback.max_bitrate)
            .into_iter()
            .find(|step| step.label() == name)
    }

    fn reported(&self) -> Vec<&str> {
        let log = self.log.lock().unwrap();
        let lines = log.iter().map(|request| request.lines().next().unwrap());
        lines
            .filter_map(|line| match line.split(' ').nth(1).unwrap() {
                path if path.ends_with("Sessions/Playing") => Some("start"),
                path if path.ends_with("Sessions/Playing/Stopped") => Some("stop"),
                _ => None,
            })
            .collect()
    }

    fn asked(&self) -> Vec<serde_json::Value> {
        self.sent("/PlaybackInfo").iter().map(|request| body(request)).collect()
    }

    fn now(&self) -> Arc<NowPlaying> {
        // The player gets a file before `now_playing` changes.
        until("playing", || {
            for event in self.changes.try_iter() {
                match event {
                    SessionEvent::Loading(_) => self.loading.set(true),
                    SessionEvent::Playing(_) | SessionEvent::Failed { .. } | SessionEvent::Stopped => {
                        self.loading.set(false)
                    }
                    _ => {}
                }
            }
            !self.loading.get() && self.session.now_playing().is_some()
        });
        self.session.now_playing().unwrap()
    }

    fn notice(&self) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match self.events.recv_deadline(deadline).expect("a notice") {
                SessionEvent::Notice(message) => return message,
                SessionEvent::Failed { message, .. } => panic!("{message}"),
                _ => {}
            }
        }
    }
}

#[test]
fn each_quality_sends_its_bitrate() {
    let s = setup_with(two_versions);
    play_first(&s, vec![episode("e1")]);
    let first = &s.asked()[0];
    assert!(first["MediaSourceId"].is_null() && first["MaxStreamingBitrate"] == 1_000_000_000);
    assert_eq!(first["DeviceProfile"]["CodecProfiles"], json!([]));

    for (at, (name, bitrate)) in [("24 Mbps", 24_000_000), ("8 Mbps", 8_000_000), ("1 Mbps", 1_000_000)]
        .into_iter()
        .enumerate()
    {
        s.session.select_quality(s.step(name));
        until(name, || s.loads() == at + 2);
        let asked = s.asked();
        assert_eq!(asked.len(), at + 2, "one request for {name}");
        let asked = asked.last().unwrap();
        assert_eq!(asked["MediaSourceId"], "e1-4k");
        assert_eq!(
            (&asked["AudioStreamIndex"], &asked["SubtitleStreamIndex"]),
            (&json!(1), &json!(-1))
        );
        assert_eq!(asked["MaxStreamingBitrate"], bitrate);
        let profile = &asked["DeviceProfile"];
        assert!(profile["MaxStreamingBitrate"] == bitrate && profile["MaxStaticBitrate"] == bitrate);
        assert_eq!(profile["CodecProfiles"], json!([]));
        assert_eq!(s.now().quality.unwrap().label(), name);
    }

    let step = s.step("8 Mbps");
    s.store
        .update(|settings| settings.playback.max_bitrate = Some(4_000_000));
    assert_eq!(s.step("8 Mbps"), None);
    s.session.select_quality(step);
    until("limited", || s.loads() == 5);
    assert_eq!(s.asked()[4]["MaxStreamingBitrate"], 4_000_000);
    s.store.update(|settings| settings.playback.max_bitrate = None);
    s.session.select_quality(None);
    until("original", || s.loads() == 6);
    let original = &s.asked()[5];
    assert!(original["MediaSourceId"] == "e1-4k" && original["MaxStreamingBitrate"] == 1_000_000_000);
    assert_eq!(original["DeviceProfile"]["CodecProfiles"], json!([]));
    assert_eq!(s.now().method, PlayMethod::DirectPlay);
}

const MBPS: u64 = 1_000_000;

impl Setup {
    /// The speed that is on, with a star if the app has chosen it.
    fn speed(&self) -> String {
        let now = self.now();
        let name = now.quality.map_or("original".into(), Quality::label);
        if now.is_automatic { name + " *" } else { name }
    }

    /// Lets the video run out of data until `check` is true.
    fn starve(&self, speed: u64, what: &str, check: impl Fn() -> bool) {
        {
            let mut state = self.player.state.lock().unwrap();
            (state.loaded, state.rate, state.cached_until) = (true, 1., Some(state.position));
            state.buffering = true;
        }
        let last = Cell::new(Instant::now());
        until(what, || {
            let waited = last.replace(Instant::now()).elapsed();
            let bytes = speed as f64 / 8. * waited.as_secs_f64();
            self.client.line().receive(bytes as u64, waited);
            check()
        });
    }

    /// Lets the video run out of data for a while.
    fn starve_long(&self, speed: u64) {
        let end = Instant::now() + automatic::Watch::INTERVAL * 40;
        self.starve(speed, "nothing", || Instant::now() > end);
    }

    fn fail(&self, id: u64) {
        let message = "broken".into();
        self.player.emit(Event::Failed { id, message });
    }
}

/// A server with test data that comes in this way.
fn with_test(data: &'static str) -> impl Fn(&str, &str) -> String + Send + 'static {
    move |line, text| match line.contains("/BitrateTest") {
        true => test_data(data),
        false => two_versions(line, text),
    }
}

const FAST: &str = "X: y";
/// The video that comes at the same time makes the difference to `starve`.
const SLOW: &str = "Rate: 1000000";

#[test]
fn a_fast_connection_gets_the_original_without_another_request() {
    let s = setup_with(two_versions);
    s.client.line().note(Speed::AtLeast(200 * MBPS));
    play_first(&s, vec![episode("e1")]);
    assert_eq!(s.speed(), "original *");
    assert_eq!(s.asked().len(), 1);
    assert!(s.sent("BitrateTest").is_empty());
}

#[test]
fn an_unknown_connection_is_tested_once_and_gets_the_original() {
    let s = setup_with(two_versions);
    play_first(&s, vec![episode("e1")]);
    assert_eq!((s.speed().as_str(), s.sent("BitrateTest").len()), ("original *", 1));
    until("next episode", || s.session.up_next().is_some());
    s.session.next();
    until("next", || s.loads() == 2);
    assert_eq!((s.speed().as_str(), s.sent("BitrateTest").len()), ("original *", 1));
}

#[test]
fn each_title_starts_with_what_the_connection_carries_then() {
    let s = setup_with(two_versions);
    s.client.line().note(Speed::About(9 * MBPS));
    play_first(&s, vec![episode("e1")]);
    assert_eq!(s.speed(), "8 Mbps *");
    let asked = s.asked();
    let limits: Vec<_> = asked.iter().map(|asked| &asked["MaxStreamingBitrate"]).collect();
    assert_eq!(limits, [&json!(1_000_000_000), &json!(8_000_000)]);
    assert_eq!(asked[1]["MediaSourceId"], "e1-4k");
    // Another track or version does not change what the app has chosen, as long as it needs that much.
    s.session.select_audio(1);
    until("audio", || s.loads() == 2);
    assert_eq!(s.speed(), "8 Mbps *");
    s.session.select_version("e1-hd".into());
    until("version", || s.loads() == 3);
    assert_eq!(s.speed(), "original *");
    let is_notice = |event| matches!(event, SessionEvent::Notice(_));
    assert!(!s.events.try_iter().any(is_notice));

    s.client.line().note(Speed::AtLeast(100 * MBPS));
    until("next episode", || s.session.up_next().is_some());
    s.session.next();
    until("next", || s.loads() == 4);
    assert_eq!(s.speed(), "original *");
    assert!(s.sent("BitrateTest").is_empty());
}

#[test]
fn what_the_user_chooses_stays() {
    let s = setup_with(two_versions);
    s.client.line().note(Speed::About(9 * MBPS));
    play_first(&s, vec![episode("e1")]);
    s.session.select_quality(None);
    until("original", || s.loads() == 2);
    assert_eq!(s.speed(), "original");
    until("next episode", || s.session.up_next().is_some());
    s.session.next();
    until("next", || s.loads() == 3);
    assert_eq!(s.speed(), "original");
    s.player.emit(Event::Started { id: 3 });
    s.starve_long(MBPS);
    assert_eq!((s.loads(), s.speed().as_str()), (3, "original"));

    s.session.select_automatic_quality();
    until("automatic", || s.loads() == 4);
    assert_eq!(s.speed(), "8 Mbps *");
    // It is on already, so nothing loads again.
    s.session.select_quality(s.step("8 Mbps"));
    until("8 Mbps", || s.speed() == "8 Mbps");
    s.session.select_automatic_quality();
    until("automatic again", || s.speed() == "8 Mbps *");
    assert_eq!(s.loads(), 4);
}

#[test]
fn the_limit_in_the_settings_is_a_choice_and_the_upper_end() {
    let s = setup_with(two_versions);
    s.store
        .update(|settings| settings.playback.max_bitrate = Some(6 * MBPS));
    s.client.line().note(Speed::About(4 * MBPS));
    play_first(&s, vec![episode("e1")]);
    assert_eq!(s.speed(), "original");
    s.session.select_automatic_quality();
    until("automatic", || s.loads() == 2);
    assert_eq!(s.speed(), "3 Mbps *");
    s.client.line().note(Speed::AtLeast(100 * MBPS));
    until("next episode", || s.session.up_next().is_some());
    s.session.next();
    until("next", || s.loads() == 3);
    assert_eq!(s.speed(), "original *");
    assert_eq!(s.asked().last().unwrap()["MaxStreamingBitrate"], 6_000_000);
}

#[test]
fn a_video_that_runs_out_of_data_gets_a_lower_speed() {
    let s = setup_with(with_test(SLOW));
    s.client.line().note(Speed::AtLeast(100 * MBPS));
    play_first(&s, vec![episode("e1")]);
    s.player.state.lock().unwrap().position = 32.;
    s.starve(9 * MBPS, "lower speed", || s.loads() == 2);
    assert_eq!(s.notice(), "The connection is slow, now 8 Mbps.");
    assert_eq!(s.speed(), "8 Mbps *");
    assert_eq!(s.player.loads.lock().unwrap()[1].start, 32.);
    // Nothing more until the new one plays, and then again only if it does not hold.
    s.player.emit(Event::Started { id: 2 });
    s.starve(9 * MBPS, "again", || s.loads() == 3);
    assert_eq!(s.notice(), "The connection is slow, now 3 Mbps.");
    assert_eq!(s.reported(), ["start"]);
    // The server begins each piece of a conversion anew, so that shows itself what is slow.
    assert_eq!(s.sent("BitrateTest").len(), 1);
}

#[test]
fn a_video_that_jumps_keeps_its_speed() {
    let s = setup_with(with_test(SLOW));
    s.client.line().note(Speed::AtLeast(100 * MBPS));
    play_first(&s, vec![episode("e1")]);
    let end = Instant::now() + automatic::Watch::INTERVAL * 40;
    s.starve(9 * MBPS, "nothing", || {
        s.player.emit(Event::Seeked { id: 1 });
        Instant::now() > end
    });
    assert_eq!(s.loads(), 1);
    s.starve(9 * MBPS, "lower speed", || s.loads() == 2);
}

#[test]
fn a_lower_speed_that_does_not_start_is_not_tried_again() {
    let s = setup_with(with_test(SLOW));
    s.client.line().note(Speed::AtLeast(100 * MBPS));
    play_first(&s, vec![episode("e1")]);
    // The user has picked this one, so it says nothing about "Automatic".
    s.session.select_quality(s.step("3 Mbps"));
    until("3 Mbps", || s.loads() == 2);
    s.fail(2);
    until("old playback", || s.loads() == 3);
    assert_eq!(s.speed(), "original *");
    s.player.emit(Event::Started { id: 3 });
    s.starve(9 * MBPS, "lower speed", || s.loads() == 4);
    assert_eq!(s.speed(), "8 Mbps *");
    s.fail(4);
    until("old playback", || s.loads() == 5);
    assert_eq!(s.speed(), "original *");
    s.player.emit(Event::Started { id: 5 });
    s.starve_long(9 * MBPS);
    assert_eq!(s.loads(), 5);
}

#[test]
fn a_slow_server_is_no_reason_for_a_lower_speed() {
    for (data, known) in [(FAST, true), ("Rate: 1", false)] {
        let s = setup_with(with_test(data));
        s.client.line().note(Speed::AtLeast(100 * MBPS));
        play_first(&s, vec![episode("e1")]);
        // Its disk gives 1 Mbps, or the server does not answer.
        s.starve(MBPS / 100, "the question", || !s.sent("BitrateTest").is_empty());
        s.starve_long(MBPS / 100);
        assert_eq!((s.loads(), s.speed().as_str()), (1, "original *"));
        let asked = s.sent("BitrateTest").len();
        s.starve_long(MBPS / 100);
        assert_eq!(s.sent("BitrateTest").len(), asked, "once is enough");
        let speed = s.client.line().speed();
        assert_eq!(
            matches!(speed, Speed::AtLeast(speed) if speed > 28 * MBPS),
            known,
            "{speed:?}"
        );
    }
}

#[test]
fn a_test_that_shows_too_little_is_repeated_while_the_video_stands_still() {
    let asked = AtomicUsize::new(0);
    let s = setup_with(move |line, text| {
        if line.contains("/BitrateTest") && asked.fetch_add(1, Ordering::Relaxed) == 0 {
            // It gets faster until the end.
            return reply("200 OK", &"x".repeat(200_000)).replacen("\r\n", "\r\nGap: 300\r\nAt: 10\r\n", 1);
        }
        with_test(SLOW)(line, text)
    });
    s.client.line().note(Speed::AtLeast(100 * MBPS));
    play_first(&s, vec![episode("e1")]);
    s.starve(9 * MBPS, "lower speed", || s.loads() == 2);
    assert_eq!(s.sent("BitrateTest").len(), 2);
}

#[test]
fn a_server_that_cannot_convert_gives_the_original() {
    // It says so at once.
    let s = setup_with(|line, text| match body_limit(line, text) {
        Some(limit) if limit < 1_000_000_000 => reply("500 Broken", ""),
        _ => with_test(SLOW)(line, text),
    });
    s.client.line().note(Speed::About(9 * MBPS));
    play_first(&s, vec![episode("e1")]);
    assert_eq!((s.speed().as_str(), s.now().fell_back), ("original *", false));
    let asked = s.asked().len();
    s.starve(9 * MBPS, "another try", || s.asked().len() > asked);
    s.starve_long(9 * MBPS);
    let now = (s.asked().len(), s.loads(), s.sent("BitrateTest").len());
    assert_eq!(now, (asked + 1, 1, 1));

    // Or its conversion does not play.
    let s = setup_with(with_test(SLOW));
    s.client.line().note(Speed::About(4 * MBPS));
    s.session.play(vec![episode("e1")], 0, PlayOptions::default());
    until("first load", || s.loads() == 1);
    assert_eq!(s.speed(), "3 Mbps *");
    s.fail(1);
    until("the original", || s.loads() == 2);
    assert_eq!((s.speed().as_str(), s.now().fell_back), ("original *", false));
    s.player.emit(Event::Started { id: 2 });
    s.starve_long(4 * MBPS);
    assert_eq!(s.loads(), 2);
    // Another version is another question.
    s.session.select_version("e1-hd".into());
    until("version", || s.loads() == 3);
    assert_eq!(s.speed(), "3 Mbps *");
    // It has worked, so this can be the connection.
    s.player.emit(Event::Started { id: 3 });
    s.fail(3);
    until("the original again", || s.loads() == 4);
    assert_eq!(s.speed(), "original *");
    s.player.emit(Event::Started { id: 4 });
    s.starve(4 * MBPS, "lower speed", || s.loads() == 5);
}

fn body_limit(line: &str, text: &str) -> Option<i64> {
    let is_asked = line.contains("/PlaybackInfo");
    is_asked.then(|| body(text)["MaxStreamingBitrate"].as_i64())?
}

#[test]
fn a_start_waits_a_second_at_most() {
    let asked = Arc::new(Mutex::new(None));
    let start = asked.clone();
    let s = setup_with(move |line, text| {
        if line.contains("/Users/Me") {
            return reply("200 OK", &"x".repeat(9000)).replacen("\r\n", "\r\nRate: 9000\r\n", 1);
        }
        if line.contains("/BitrateTest") {
            start.lock().unwrap().get_or_insert_with(Instant::now);
            return test_data("Rate: 9000000");
        }
        two_versions(line, text)
    });
    s.session.play(vec![episode("e1")], 0, PlayOptions::default());
    until("first load", || s.loads() == 1);
    let waited = asked.lock().unwrap().unwrap().elapsed();
    assert!(waited < Duration::from_millis(1700), "{waited:?}");
    assert_eq!(s.speed(), "8 Mbps *");
}

#[test]
fn nobody_looks_at_a_video_that_is_paused() {
    let s = setup_with(two_versions);
    s.client.line().note(Speed::AtLeast(100 * MBPS));
    play_first(&s, vec![episode("e1")]);
    until("neighbors", || s.session.up_next().is_some());
    s.player.state.lock().unwrap().paused = true;
    s.player.emit(Event::Paused(true));
    let looks = || s.player.looks.load(Ordering::Relaxed);
    let before = looks();
    thread::sleep(automatic::Watch::INTERVAL * 40);
    assert!(looks() - before < 20, "{}", looks() - before);
}

#[test]
fn a_video_goes_on_without_its_group() {
    let s = setup_with(with_test(SLOW));
    let options = PlayOptions {
        sync_entry: Some("group".into()),
        ..Default::default()
    };
    s.session.play(vec![episode("e1")], 0, options);
    until("first load", || s.loads() == 1);
    s.player.emit(Event::Started { id: 1 });
    s.starve_long(9 * MBPS);
    assert_eq!(s.loads(), 1);
    s.session.leave_group();
    s.starve(9 * MBPS, "lower speed", || s.loads() == 2);
    assert_eq!(s.now().sync_entry, None);
}

#[test]
fn a_title_on_the_disk_does_not_need_the_connection() {
    let (s, _, _offline) = setup_here(Default::default(), &["e1"], with_test(SLOW));
    s.client.line().note(Speed::About(9 * MBPS));
    play_first_here(&s, episode("e1"));
    assert_eq!(s.speed(), "original *");
    s.starve_long(MBPS);
    s.session.select_quality(None);
    until("original", || s.speed() == "original");
    s.session.select_automatic_quality();
    until("automatic", || s.speed() == "original *");
    s.starve_long(MBPS);
    assert!(s.now().is_on_disk && s.loads() == 1 && s.sent("BitrateTest").is_empty());
}

fn play_first_here(s: &Setup, item: Item) {
    s.session.play(vec![item], 0, PlayOptions::default());
    until("the file is open", || s.loads() == 1 && s.now().is_on_disk);
    s.player.emit(Event::Started { id: 1 });
}

/// A server whose first version has the name of the one on the disk.
fn with_version_here(line: &str, text: &str) -> String {
    let [asked, id] =
        ["MediaSourceId", "Id"].map(|name| format!(r#""{name}":"{}-4k""#, line.split('/').nth(3).unwrap_or("")));
    let text = text.replace(r#""MediaSourceId":"s""#, &asked);
    with_test(SLOW)(line, &text).replace(&id, r#""Id":"s"    "#)
}

/// The user wants the original from the server and not the smaller one on the disk.
#[test]
fn a_lower_speed_that_fails_does_not_go_back_to_the_disk() {
    let (s, _, _offline) = setup_here(Default::default(), &["e8"], with_version_here);
    s.client.line().note(Speed::AtLeast(100 * MBPS));
    play_first_here(&s, episode("e8"));
    assert_eq!(s.speed(), "8 Mbps *");
    s.session.select_quality(None);
    until("the stream", || s.loads() == 2);
    s.session.select_automatic_quality();
    until("automatic", || s.speed() == "original *");
    assert!(!s.now().is_on_disk);
    s.player.emit(Event::Started { id: 2 });
    s.starve(9 * MBPS, "lower speed", || s.loads() == 3);
    assert_eq!((s.speed().as_str(), s.now().is_on_disk), ("8 Mbps *", false));
    s.fail(3);
    until("the stream again", || s.loads() == 4);
    assert_eq!((s.speed().as_str(), s.now().is_on_disk), ("original *", false));
}

#[test]
fn a_title_that_has_come_to_the_disk_plays_from_there_when_the_connection_is_slow() {
    let (s, _, offline) = setup_here(Default::default(), &["e1"], with_version_here);
    s.session.use_downloads(None);
    s.client.line().note(Speed::AtLeast(100 * MBPS));
    play_first(&s, vec![episode("e1")]);
    assert_eq!((s.now().source.id.as_str(), s.now().is_on_disk), ("s", false));
    s.session.use_downloads(Some(offline.watch()));
    s.starve(9 * MBPS, "the file", || s.loads() == 2);
    assert!(s.now().is_on_disk);
    let is_notice = |event| matches!(event, SessionEvent::Notice(_));
    assert!(!s.events.try_iter().any(is_notice));
}

#[test]
fn a_group_and_a_channel_keep_their_speed() {
    let channel = json!({ "Id": "e1", "Type": "TvChannel", "MediaType": "Video" });
    let channel: Item = serde_json::from_value(channel).unwrap();
    for (item, sync_entry) in [(episode("e1"), Some("group".to_owned())), (channel, None)] {
        let s = setup_with(two_versions);
        let options = PlayOptions {
            sync_entry,
            ..Default::default()
        };
        s.session.play(vec![item], 0, options);
        until("first load", || s.loads() == 1);
        s.player.emit(Event::Started { id: 1 });
        s.starve_long(MBPS);
        assert_eq!((s.loads(), s.speed().as_str()), (1, "original *"));
        assert!(s.sent("BitrateTest").is_empty());
        assert_eq!(s.client.line().speed(), Speed::Unknown);
    }
}

#[test]
fn a_switch_keeps_the_position_the_pause_and_the_tracks() {
    let s = setup_with(two_versions);
    play_first(&s, vec![episode("e1")]);
    s.session.select_subtitle(4);
    until("subtitle", || s.now().subtitle_stream_index == 4);
    let skip = Segment {
        start: 50.0,
        end: 60.0,
        kind: "Plugin".into(),
        ..Default::default()
    };
    s.session.set_plugin_segments("p", "e1", vec![skip]);
    until("plugin segment", || {
        s.player.segments.lock().unwrap().iter().any(|s| s.kind == "Plugin")
    });
    {
        let mut state = s.player.state.lock().unwrap();
        (state.position, state.paused) = (42.0, true);
    }

    s.session.select_version("e1-hd".into());
    until("other version", || s.loads() == 2);
    let load = s.player.loads.lock().unwrap()[1].clone();
    assert!(load.url.contains("mediaSourceId=e1-hd") && load.start == 42.0 && load.paused);
    assert_eq!((load.audio, load.subtitle), (TrackChoice::Id(2), TrackChoice::Id(3)));
    let now = s.now();
    assert_eq!((now.source.id.as_str(), now.item.media_sources.len()), ("e1-hd", 2));
    assert_eq!((now.audio_stream_index, now.subtitle_stream_index), (Some(2), 5));
    until("segments", || {
        s.player.segments.lock().unwrap().iter().any(|s| s.kind == "Plugin")
    });

    s.player.state.lock().unwrap().paused = true;
    s.session.select_quality(s.step("3 Mbps"));
    until("quality", || s.loads() == 3);
    let load = s.player.loads.lock().unwrap()[2].clone();
    assert!(load.url.contains("master.m3u8") && load.start == 42.0 && load.paused);
    let asked = s.asked().pop().unwrap();
    assert_eq!(
        (&asked["AudioStreamIndex"], &asked["SubtitleStreamIndex"]),
        (&json!(2), &json!(5))
    );

    assert_eq!(s.reported(), ["start"]);
    s.session.select_version("e1-hd".into());
    s.session.select_version("other".into());
    s.session.select_quality(s.now().quality);
    until("next episode", || s.session.up_next().is_some());
    s.session.next();
    until("next", || s.session.queue().current().unwrap().item.id == "e2");
    until("next load", || s.loads() == 4);
}

#[test]
fn a_switch_is_the_same_play_for_the_server() {
    let s = setup_with(two_versions);
    play_first(&s, vec![episode("e1")]);
    s.player.state.lock().unwrap().position = 42.0;
    let progress = |count: usize| {
        let asked = Instant::now();
        until("progress report", || s.sent("Sessions/Playing/Progress").len() == count);
        assert!(asked.elapsed() < REPORT_INTERVAL / 2);
        let report = body(&s.sent("Sessions/Playing/Progress")[count - 1]);
        assert_eq!(report["PositionTicks"], 420_000_000);
        report
    };

    s.session.select_quality(s.step("3 Mbps"));
    until("quality", || s.loads() == 2);
    assert!(s.sent("ActiveEncodings").is_empty());
    s.player.emit(Event::Started { id: 2 });
    assert_eq!(progress(1)["PlayMethod"], "Transcode");

    s.session.select_audio(2);
    until("audio", || s.loads() == 3);
    until("end of the first transcode", || s.sent("ActiveEncodings").len() == 1);
    s.player.emit(Event::Failed {
        id: 3,
        message: "broken".into(),
    });
    until("first audio", || s.loads() == 4);
    s.player.emit(Event::Started { id: 4 });
    assert_eq!(progress(2)["AudioStreamIndex"], 1);

    s.session.select_version("e1-hd".into());
    until("version", || s.loads() == 5);
    s.session.stop();
    until("stop report", || !s.sent("Sessions/Playing/Stopped").is_empty());
    let stopped = body(&s.sent("Sessions/Playing/Stopped")[0]);
    assert!(stopped["PositionTicks"] == 420_000_000 && stopped["MediaSourceId"] == "e1-hd");
    assert_eq!(s.reported(), ["start", "stop"]);
}

#[test]
fn only_a_converted_stream_burns_subtitles_in() {
    let s = setup_with(two_versions);
    play_first(&s, vec![episode("e1")]);
    s.session.select_quality(s.step("3 Mbps"));
    until("quality", || s.loads() == 2);
    let files: Vec<Vec<_>> = s
        .asked()
        .iter()
        .map(|asked| {
            let formats = asked["DeviceProfile"]["SubtitleProfiles"].as_array().unwrap();
            let methods = |name: &str| formats.iter().filter(|f| f["Format"] == name).count();
            ["srt", "pgssub", "mov_text", "dvdsub", "dvbsub"].map(methods).to_vec()
        })
        .collect();
    assert_eq!(files, [[2, 2, 2, 2, 2], [2, 2, 1, 1, 1]]);
}

#[test]
fn tracks_are_matched_by_language_then_codec_then_index() {
    let stream = |index, codec: &str, language: Option<&str>, forced| MediaStream {
        index,
        kind: "Audio".into(),
        codec: codec.into(),
        language: language.map(str::to_owned),
        is_forced: forced,
        ..Default::default()
    };
    let source = |media_streams| MediaSource {
        media_streams,
        ..Default::default()
    };
    let old = source(vec![
        stream(1, "aac", Some("eng"), false),
        stream(2, "ac3", Some("ger"), false),
        stream(3, "aac", None, false),
        stream(4, "srt", Some("eng"), false),
    ]);
    let new = source(vec![
        stream(1, "aac", Some("deu"), false),
        stream(2, "ac3", Some("de"), false),
        stream(3, "dts", Some("en"), false),
        stream(4, "srt", Some("eng"), true),
        stream(5, "ac3", Some("eng"), false),
    ]);
    let same = |old: &MediaSource, new: &MediaSource, index| same_track(old, new, "Audio", Some(index));
    assert_eq!(same(&old, &new, 1), Some(3));
    assert_eq!(same(&old, &new, 2), Some(2));
    assert_eq!(same(&old, &new, 3), None);
    assert_eq!(same(&old, &new, 4), Some(3));
    assert_eq!(same(&new, &new, 5), Some(5));
    assert_eq!(same(&old, &old, 3), Some(3));
    let twins = source(vec![
        stream(7, "aac", Some("eng"), false),
        stream(1, "aac", Some("eng"), false),
    ]);
    assert_eq!(same(&old, &twins, 1), Some(1));
    assert_eq!(same(&old, &source(Vec::new()), 1), None);
    assert_eq!(same_track(&old, &new, "Audio", None), None);
}

#[test]
fn a_refused_switch_keeps_the_old_playback() {
    let s = setup_with(|line, text| {
        if text.contains("MaxStreamingBitrate\":3000000") {
            return reply("200 OK", r#"{"ErrorCode":"NoCompatibleStream"}"#);
        }
        two_versions(line, text)
    });
    play_first(&s, vec![episode("e1")]);
    let before = s.now();
    s.session.select_quality(s.step("3 Mbps"));
    let notice = s.notice();
    assert!(
        notice.starts_with("Could not switch.") && notice.contains("NoCompatibleStream"),
        "{notice}"
    );
    assert!(Arc::ptr_eq(&before, &s.now()) && s.loads() == 1);
    assert!(s.sent("Sessions/Playing/Stopped").is_empty());

    s.session.select_version("e1-hd".into());
    until("still able to switch", || s.loads() == 2);
    assert_eq!((s.now().quality, s.now().subtitle_stream_index), (None, NO_SUBTITLE));
}

#[test]
fn a_speed_that_the_server_ignores_is_not_shown() {
    let s = setup_with(|line, text| {
        let limit = |bits: u32| format!("\"MaxStreamingBitrate\":{bits}");
        two_versions(line, &text.replace(&limit(3_000_000), &limit(1_000_000_000)))
    });
    play_first(&s, vec![episode("e1")]);
    s.session.select_quality(s.step("3 Mbps"));
    assert_eq!(s.notice(), "The server sent the original video instead of 3 Mbps.");
    until("the video", || s.loads() == 2);
    assert_eq!(s.now().quality, None);
}

#[test]
fn a_switch_that_does_not_start_goes_back() {
    let s = setup_with(two_versions);
    play_first(&s, vec![episode("e1")]);
    s.player.state.lock().unwrap().position = 42.0;
    s.session.select_quality(s.step("3 Mbps"));
    until("first switch", || s.loads() == 2);
    s.session.select_version("e1-hd".into());
    until("second switch", || s.loads() == 3);
    s.player.emit(Event::Failed {
        id: 3,
        message: "broken".into(),
    });
    assert_eq!(s.notice(), "Could not switch. The player could not play this: broken.");
    until("old playback", || s.loads() == 4);
    let now = s.now();
    assert_eq!(
        (now.source.id.as_str(), now.quality, now.fell_back),
        ("e1-4k", None, false)
    );
    assert_eq!(s.player.loads.lock().unwrap()[3].start, 42.0);
    assert_eq!(s.reported(), ["start"]);
}

#[test]
fn the_position_is_saved_when_the_way_back_fails() {
    let gone = Arc::new(AtomicBool::new(false));
    let refuse = gone.clone();
    let s = setup_with(move |line, text| {
        if refuse.load(Ordering::Relaxed) && line.contains("/PlaybackInfo") {
            return reply("200 OK", r#"{"ErrorCode":"NoCompatibleStream"}"#);
        }
        two_versions(line, text)
    });
    play_first(&s, vec![episode("e1")]);
    s.player.state.lock().unwrap().position = 42.0;
    s.session.select_quality(s.step("3 Mbps"));
    until("switch", || s.loads() == 2);
    gone.store(true, Ordering::Relaxed);
    s.player.emit(Event::Failed {
        id: 2,
        message: "broken".into(),
    });
    let failed = |event| matches!(event, SessionEvent::Failed { .. });
    assert!(s.events.iter().any(failed));
    until("stop report", || s.reported() == ["start", "stop"]);
    let stopped = body(&s.sent("Sessions/Playing/Stopped")[0]);
    assert!(stopped["PositionTicks"] == 420_000_000 && stopped["Failed"] == false);
}

#[test]
fn an_account_that_may_not_transcode_has_only_the_original() {
    let s = setup_with(|line, text| {
        if line.contains("/Users/Me") {
            return reply("200 OK", r#"{"Policy":{"EnableVideoPlaybackTranscoding":false}}"#);
        }
        two_versions(line, text)
    });
    // The app does not choose a speed either, although the account is asked at the same time.
    s.client.line().note(Speed::About(9 * MBPS));
    play_first(&s, vec![episode("e1")]);
    assert_eq!((s.speed().as_str(), s.asked().len()), ("original *", 1));
    until("account", || s.session.qualities(None).is_empty());
    assert!(!quality::steps(&s.now().source, None, None).is_empty());
}

#[test]
fn a_picked_version_belongs_to_its_item() {
    let s = setup_with(two_versions);
    s.store.update(|settings| settings.playback.cinema_mode = true);
    let options = PlayOptions {
        media_source_id: Some("e1-hd".into()),
        ..Default::default()
    };
    let movie = |id| serde_json::from_value(json!({ "Id": id, "Type": "Movie", "MediaType": "Video" })).unwrap();
    s.session.play(vec![movie("e1"), movie("e2")], 0, options);
    until("intro", || s.loads() == 1);
    assert_eq!(s.now().source.id, "intro-4k");
    s.session.next();
    until("episode", || s.loads() == 2);
    assert_eq!(s.now().source.id, "e1-hd");
    s.session.next();
    until("next movie", || s.loads() == 3);
    assert_eq!(s.now().source.id, "e2-4k");
    s.session.previous();
    until("back", || s.loads() == 4);
    assert_eq!(s.now().source.id, "e1-hd");
}

#[test]
fn the_next_item_keeps_the_quality_and_lists_its_versions() {
    let s = setup_with(two_versions);
    play_first(&s, vec![episode("e1"), episode("e2")]);
    s.session.select_quality(s.step("16 Mbps"));
    until("quality", || s.loads() == 2);
    s.session.next();
    until("next", || s.loads() == 3);
    let now = s.now();
    assert_eq!(
        (now.source.id.as_str(), now.quality.unwrap().label()),
        ("e2-4k", "16 Mbps".into())
    );
    assert_eq!((now.audio_stream_index, now.item.media_sources.len()), (Some(1), 2));
    let asked = s.asked().pop().unwrap();
    assert_eq!(
        (&asked["MediaSourceId"], &asked["AudioStreamIndex"]),
        (&json!("e2-4k"), &json!(1))
    );
    assert_eq!(asked["MaxStreamingBitrate"], 16_000_000);

    let before = s.asked().len();
    s.session.restart();
    until("restart", || s.loads() == 4);
    let asked = s.asked();
    assert_eq!(
        (asked.len(), &asked[before]["MediaSourceId"]),
        (before + 1, &json!("e2-4k"))
    );
}

fn episode_sources(item: &str) -> serde_json::Value {
    let versions: &[(&str, i32, &str, &str)] = match item {
        "e1" => &[
            ("4k", 3840, "eng ger", "eng ger"),
            ("hd", 1920, "ger eng", "ger! ger eng"),
        ],
        "e2" => &[
            ("4k", 3840, "eng ger", "eng ger ger!"),
            ("hd", 1920, "eng ger", "eng ger! ger"),
        ],
        _ => &[("sd", 640, "eng", "eng ger!")],
    };
    let source = |(name, width, audio, subtitles): &(&str, i32, &str, &str)| {
        let mut streams = vec![json!({ "Type": "Video", "Index": 0, "Width": width, "Height": width * 9 / 16 })];
        for (kind, languages) in [("Audio", audio), ("Subtitle", subtitles)] {
            for language in languages.split(' ') {
                streams.push(json!({
                    "Type": kind, "Index": streams.len(),
                    "Language": language.trim_end_matches('!'), "IsForced": language.ends_with('!')
                }));
            }
        }
        json!({
            "Id": format!("{item}-{name}"), "Name": format!("{item} {name}"), "SupportsDirectPlay": true,
            "DefaultAudioStreamIndex": 1, "DefaultSubtitleStreamIndex": 1 + audio.split(' ').count(),
            "MediaStreams": streams
        })
    };
    versions.iter().map(source).collect()
}

fn episodes(line: &str, text: &str) -> String {
    if !line.contains("/PlaybackInfo") {
        return answer(line, text);
    }
    let mut sources = episode_sources(line.split('/').nth(3).unwrap());
    let asked = &body(text)["MediaSourceId"];
    let sources = sources.as_array_mut().unwrap();
    sources.retain(|source| asked.is_null() || *asked == source["Id"]);
    let info = json!({ "PlaySessionId": "x", "MediaSources": sources });
    reply("200 OK", &info.to_string())
}

impl Setup {
    fn playing(&self, load: usize) -> (String, Option<i32>, i32) {
        until("load", || self.loads() == load);
        let now = self.now();
        (now.source.id.clone(), now.audio_stream_index, now.subtitle_stream_index)
    }

    fn choose(&self, audio: i32, subtitle: i32) {
        self.session.select_audio(audio);
        self.session.select_subtitle(subtitle);
        until("tracks", || {
            let now = self.now();
            (now.audio_stream_index, now.subtitle_stream_index) == (Some(audio), subtitle)
        });
    }
}

fn tracks(source: &str, audio: i32, subtitle: i32) -> (String, Option<i32>, i32) {
    (source.into(), Some(audio), subtitle)
}

#[test]
fn the_next_episode_keeps_the_languages_and_the_version() {
    for way in ["automatic", "button", "group", "by hand"] {
        let last = Arc::<LastPlayed>::default();
        let mut s = setup_after(last.clone(), episodes);
        play_first(&s, vec![episode("e1"), episode("e2")]);
        assert_eq!(s.playing(1), tracks("e1-4k", 1, 3));
        s.session.select_version("e1-hd".into());
        assert_eq!(s.playing(2), tracks("e1-hd", 2, 5));
        s.choose(1, 4);
        let mut loads = 3;
        match way {
            "automatic" => s.player.emit(Event::Ended { id: 2 }),
            "button" => s.session.next(),
            "group" => {
                let options = PlayOptions {
                    sync_entry: Some("entry".into()),
                    ..Default::default()
                };
                s.session.play(vec![episode("e2")], 0, options);
            }
            _ => {
                assert!(s.session.shutdown(Duration::from_secs(5)));
                let mut item = episode("e2");
                item.media_sources = serde_json::from_value(episode_sources("e2")).unwrap();
                assert_eq!(last.version(&item).unwrap(), "e2-hd");
                let source = item.media_sources.iter().find(|source| source.id == "e2-hd").unwrap();
                let playback = Playback::default();
                assert_eq!(last.tracks(&item, source, &playback, None, None), (Some(2), 5));
                assert_eq!(last.tracks(&item, source, &playback, Some(1), None).0, Some(1));
                item.media_sources.pop();
                assert_eq!(last.version(&item), None);
                (s, loads) = (setup_after(last, episodes), 1);
                s.session.play(vec![episode("e2")], 0, PlayOptions::default());
            }
        }
        assert_eq!(s.playing(loads), tracks("e2-hd", 2, 5), "{way}");
        let load = s.player.loads.lock().unwrap().pop().unwrap();
        assert_eq!((load.audio, load.subtitle), (TrackChoice::Id(2), TrackChoice::Id(3)));
    }
}

#[test]
fn a_version_follows_in_both_directions() {
    let s = setup_with(episodes);
    play_first(&s, vec![episode("e1"), episode("e2")]);
    s.session.next();
    assert_eq!(s.playing(2).0, "e2-4k");
    s.session.select_version("e2-hd".into());
    assert_eq!(s.playing(3).0, "e2-hd");
    s.session.previous();
    assert_eq!(s.playing(4).0, "e1-hd");
}

#[test]
fn what_the_next_episode_lacks_is_the_default() {
    let s = setup_with(episodes);
    play_first(&s, vec![episode("e1"), episode("e3")]);
    s.choose(2, 4);
    s.session.next();
    assert_eq!(s.playing(2), tracks("e3-sd", 1, 2));
}

#[test]
fn subtitles_stay_off_when_the_user_turned_them_off() {
    let s = setup_with(episodes);
    play_first(&s, vec![episode("e1"), episode("e3"), episode("e2")]);
    s.choose(1, NO_SUBTITLE);
    s.session.next();
    assert_eq!(s.playing(2), tracks("e3-sd", 1, NO_SUBTITLE));
    s.session.next();
    assert_eq!(s.playing(3), tracks("e2-4k", 1, NO_SUBTITLE));

    let s = setup_with(|line, text| {
        let answer = episodes(line, text);
        let body = answer.split("\r\n\r\n").nth(1).unwrap_or_default();
        match line.contains("/e1/PlaybackInfo") {
            true => reply("200 OK", &body.replace(r#""DefaultSubtitleStreamIndex":3,"#, "")),
            false => answer,
        }
    });
    play_first(&s, vec![episode("e1"), episode("e2")]);
    assert_eq!(s.playing(1), tracks("e1-4k", 1, NO_SUBTITLE));
    s.session.next();
    assert_eq!(s.playing(2), tracks("e2-4k", 1, 3));
}

#[test]
fn tracks_are_only_remembered_when_the_profile_says_so() {
    for (audio, subtitles, choice, expected) in [
        (true, true, (2, 4), (2, 4)),
        (false, true, (2, 4), (1, 4)),
        (true, false, (2, 4), (2, 3)),
        (false, false, (2, NO_SUBTITLE), (1, 3)),
    ] {
        let s = setup_with(episodes);
        s.store.update(|settings| {
            settings.playback.remember_audio = audio;
            settings.playback.remember_subtitles = subtitles;
        });
        play_first(&s, vec![episode("e1"), episode("e2")]);
        s.choose(choice.0, choice.1);
        s.session.next();
        assert_eq!(s.playing(2), tracks("e2-4k", expected.0, expected.1));
    }
}

#[test]
fn another_series_and_a_choice_before_play_take_nothing_over() {
    let s = setup_with(episodes);
    let mut other = episode("e2");
    other.series_id = Some("other".into());
    play_first(&s, vec![episode("e1"), other]);
    s.session.select_version("e1-hd".into());
    assert_eq!(s.playing(2).0, "e1-hd");
    s.choose(1, 4);
    s.session.next();
    assert_eq!(s.playing(3), tracks("e2-4k", 1, 3));

    let s = setup_with(episodes);
    play_first(&s, vec![episode("e1")]);
    s.choose(2, 4);
    let chosen = PlayOptions {
        media_source_id: Some("e2-hd".into()),
        audio_stream_index: Some(1),
        subtitle_stream_index: Some(NO_SUBTITLE),
        ..Default::default()
    };
    s.session.play(vec![episode("e2"), episode("e1")], 0, chosen);
    assert_eq!(s.playing(2), tracks("e2-hd", 1, NO_SUBTITLE));
    s.session.next();
    assert_eq!(s.playing(3), tracks("e1-hd", 2, NO_SUBTITLE));
    let only_audio = PlayOptions {
        audio_stream_index: Some(2),
        ..Default::default()
    };
    s.session.play(vec![episode("e2")], 0, only_audio);
    assert_eq!(s.playing(4), tracks("e2-4k", 2, NO_SUBTITLE));
}

fn demo() -> Client {
    let (client, info) = Client::connect("https://demo.jellyfin.org/stable", "jfc-core-test").unwrap();
    println!("server {}", info.version);
    client.login("demo", "").unwrap();
    client
}

#[test]
#[ignore = "network"]
fn demo_server_answers_every_read() {
    let client = demo();
    let mut failed = Vec::new();
    macro_rules! check {
        ($name:literal, $call:expr, $count:expr) => {
            match $call {
                Ok(value) => {
                    println!("{} {}", $name, $count(&value));
                    Some(value)
                }
                Err(error) => {
                    failed.push(format!("{}: {error}", $name));
                    None
                }
            }
        };
    }
    let page = |page: &api::ItemsPage| page.items.len();
    let list = |items: &Vec<Item>| items.len();
    let query = |kind: &str| ItemsQuery {
        types: vec![kind.into()],
        sort_by: vec!["SortName".into()],
        recursive: true,
        limit: Some(5),
        ..Default::default()
    };
    let some = ItemsQuery {
        limit: Some(5),
        ..Default::default()
    };
    check!("public users", client.public_users(), Vec::len);
    check!("quick connect", client.quick_connect_enabled(), |on: &bool| *on);
    let views = check!("views", client.views(), list).unwrap_or_default();
    for view in &views {
        check!("latest", client.latest(&view.id, 3, false), list);
    }
    check!("resume", client.resume("Video", 3), list);
    check!("next up", client.next_up(None, 3, &[]), list);
    check!("genres", client.genres(&some), page);
    check!("music genres", client.music_genres(&some), page);
    check!("studios", client.studios(&some), page);
    check!("people", client.people(&some), page);
    check!("collections", client.collections(&some), page);
    check!("playlists", client.playlists(), list);
    check!("artists", client.artists(&some), page);
    check!("albums", client.albums(None, &some), page);
    check!("channels", client.live_channels(&some), page);
    check!("programs", client.live_programs(&[], "", "", ""), list);
    check!("search", client.search_hints("a", &["Movie"], 3), Vec::len);
    check!(
        "preferences",
        client.display_preferences("usersettings", "emby"),
        |p: &api::DisplayPreferences| p.custom_prefs.len()
    );
    let movies = check!("movies", client.items(&query("Movie")), page).unwrap_or_default();
    if let Some(movie) = movies.items.first() {
        let movie = check!("item", client.item(&movie.id), |i: &Item| i.media_sources.len()).unwrap();
        check!("similar", client.similar(&movie.id, 3, false), list);
        check!("extras", client.special_features(&movie.id), list);
        check!("trailers", client.local_trailers(&movie.id), list);
        check!("intros", client.intros(&movie.id), list);
        check!("theme songs", client.theme_songs(&movie.id), list);
        check!("segments", client.segments(&movie.id), Vec::len);
        if let Some(person) = movie.people.first() {
            check!("items by person", client.items_by_person(&person.id, false), page);
        }
        if let Some(tag) = movie.image_tags.get("Primary") {
            let options = api::ImageOptions {
                tag: Some(tag.clone()),
                max_width: Some(100),
                ..Default::default()
            };
            let url = client.image_url(&movie.id, api::ImageKind::Primary, &options).unwrap();
            check!("image bytes", client.fetch(&url), Vec::len);
        }
        for (source, sizes) in &movie.trickplay {
            if let Some(tile) = sizes
                .values()
                .next()
                .and_then(|t| client.trickplay_tile(&movie.id, source, t, 60.0))
            {
                check!("trickplay bytes", client.fetch(&tile.url), Vec::len);
            }
        }
        let raw = client.request("GET", &format!("Users/{{userId}}/Items/{}", movie.id), &[], None);
        check!("plugin request", raw, |v: &serde_json::Value| v["Id"]
            == movie.id.as_str());
    }
    let shows = check!("series", client.items(&query("Series")), page).unwrap_or_default();
    if let Some(show) = shows.items.first() {
        let seasons = check!("seasons", client.seasons(&show.id, false), list).unwrap_or_default();
        check!(
            "episodes",
            client.episodes(&show.id, seasons.first().map(|s| s.id.as_str())),
            list
        );
    }
    let songs = check!("songs", client.items(&query("Audio")), page).unwrap_or_default();
    if let Some(song) = songs.items.first() {
        check!("lyrics", client.lyrics(&song.id), |l: &api::Lyrics| l.lyrics.len());
        check!("instant mix", client.instant_mix(&song.id, 3), list);
    }
    let socket = client.open_socket();
    let connected = socket.events.recv_timeout(Duration::from_secs(20));
    println!("socket {connected:?}");
    if !matches!(connected, Ok(SocketEvent::Connected)) {
        failed.push("socket".into());
    }
    drop(socket);
    client.logout().unwrap();
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
#[ignore = "network and libmpv"]
fn demo_server_plays() {
    let client = demo();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_at(dir.path().to_owned()).unwrap();
    let options = PlayerOptions {
        audio_output: "null".into(),
        hwdec: "no".into(),
        ..PlayerOptions::from_settings(&Playback::default(), dir.path())
    };
    let player = Player::new(None, options).unwrap();
    let log = player.events();
    let query = ItemsQuery {
        types: vec!["Movie".into()],
        recursive: true,
        limit: Some(1),
        ..Default::default()
    };
    let movie = client.items(&query).unwrap().items.remove(0);
    let session = PlaybackSession::new(
        client.clone(),
        store.clone(),
        Arc::new(player.clone()),
        Default::default(),
    );
    let start = (movie.duration().unwrap() * 0.3).floor();
    let mut positions = Vec::new();
    for max_bitrate in [None, Some(300_000)] {
        store.update(|settings| settings.playback.max_bitrate = max_bitrate);
        session.play(
            vec![movie.clone()],
            0,
            PlayOptions {
                start,
                ..Default::default()
            },
        );
        let end = Instant::now() + Duration::from_secs(60);
        while Instant::now() < end && !(player.state().loaded && player.state().position > start + 2.0) {
            thread::sleep(Duration::from_millis(50));
        }
        let state = player.state();
        let now = session.now_playing();
        let method = now.as_ref().map(|now| (now.method, now.fell_back));
        println!(
            "{method:?} at {:.1}, {}x{}, {} tracks",
            state.position,
            state.width,
            state.height,
            state.tracks.len()
        );
        positions.push(state.position);
        session.stop();
        until("stopped", || session.now_playing().is_none());
    }
    assert!(session.shutdown(Duration::from_secs(15)));
    for event in log.try_iter() {
        if let Event::Log(line) = event {
            println!("{line}");
        }
    }
    let saved = client.item(&movie.id).unwrap().resume_position();
    println!("saved position {saved:.1}, started at {start}");
    client.logout().unwrap();
    assert!(player.shutdown(Duration::from_secs(5)));
    assert!(
        positions
            .iter()
            .all(|position| (start + 2.0..start + 30.0).contains(position)),
        "{positions:?}"
    );
}

#[test]
fn normalization_uses_the_chosen_gain() {
    let s = setup();
    let song: Item = serde_json::from_value(json!({
        "Id": "a1", "Type": "Audio", "MediaType": "Audio",
        "NormalizationGain": -4.5, "AlbumNormalizationGain": -2.0
    }))
    .unwrap();
    for (mode, gain) in [
        (Normalization::Off, 0.0),
        (Normalization::Track, -4.5),
        (Normalization::Album, -2.0),
    ] {
        s.store.update(|settings| settings.playback.normalization = mode);
        let before = s.loads();
        s.session.play(vec![song.clone()], 0, PlayOptions::default());
        until("song", || s.loads() > before);
        assert_eq!(s.player.loads.lock().unwrap().last().unwrap().gain, gain);
    }
}

#[test]
fn a_title_that_is_here_plays_from_the_disk() {
    let (s, client, offline) = setup_here(Default::default(), &["e1"], answer);
    client.set_away(false);
    let options = PlayOptions {
        subtitle_stream_index: Some(3),
        ..Default::default()
    };
    s.session.play(vec![episode("e1")], 0, options);
    until("the file is open", || s.loads() == 1);
    let load = s.player.loads.lock().unwrap()[0].clone();
    assert!(
        load.url.ends_with("file.mkv") && std::path::Path::new(&load.url).is_file(),
        "{}",
        load.url
    );
    assert!(load.subtitle_files[0].selected && load.subtitle_files[0].url.ends_with("subtitles-0.srt"));
    until("the skip times of the disk", || {
        s.player
            .segments
            .lock()
            .unwrap()
            .first()
            .is_some_and(|segment| segment.end == 20.)
    });
    s.player.emit(Event::Started { id: 1 });
    // The server is there, so it knows what plays and has the position.
    until("start", || s.sent("/Sessions/Playing ").len() == 1);
    s.player.state.lock().unwrap().position = 300.;
    s.session.stop();
    until("stop", || s.sent("/Sessions/Playing/Stopped").len() == 1);
    until("no mark is left", || offline.marks().is_empty());
    assert_eq!(offline.title("e1").unwrap().item.resume_position(), 300.);
    assert!(s.sent("/PlaybackInfo").is_empty());
}

/// The stick is pulled out in the middle. mpv plays what it has in memory and says that the file is over.
#[test]
fn a_file_that_is_gone_is_not_watched_to_its_end() {
    let (s, _, offline) = setup_here(Default::default(), &["e0", "e1"], answer);
    let play = || {
        let loads = s.loads();
        s.session
            .play(vec![episode("e0"), episode("e1")], 0, PlayOptions::default());
        until("the file is open", || s.loads() > loads);
        let id = s.player.state.lock().unwrap().id;
        s.player.emit(Event::Started { id });
        s.player.state.lock().unwrap().position = 40.;
        s.player.emit(Event::Paused(false));
        id
    };
    let id = play();
    until("the position", || {
        offline.title("e0").unwrap().item.resume_position() == 40.
    });
    let file = offline.media("e0").unwrap().file;
    let away = file.with_extension("away");
    std::fs::rename(&file, &away).unwrap();
    s.player.emit(Event::Ended { id });
    until("the message", || {
        s.events
            .try_iter()
            .any(|event| matches!(event, SessionEvent::Failed { message, .. } if message.contains("drive")))
    });
    until("it has ended", || s.session.now_playing().is_none());
    let data = offline.title("e0").unwrap().item.user_data.clone();
    assert_eq!((data.played, s.loads()), (false, 1));
    assert_eq!(offline.title("e0").unwrap().item.resume_position(), 40.);
    // The length of a file can be wrong. When it can be read, its end is its end.
    std::fs::rename(&away, &file).unwrap();
    let id = play();
    s.player.emit(Event::Ended { id });
    until("the next episode", || {
        s.session.now_playing().is_some_and(|now| now.item.id == "e1")
    });
}

/// Somebody changes the folder of the downloads while something from the server plays.
#[test]
fn only_a_title_that_plays_from_the_disk_holds_the_downloads() {
    let (s, _, offline) = setup_here(Default::default(), &["e1"], answer);
    s.session.play(vec![episode("e0")], 0, PlayOptions::default());
    until("the stream is open", || s.loads() == 1 && !s.now().is_on_disk);
    let dir = s.store.dir().to_owned();
    let open = || Offline::open(&dir.join("downloads"), &dir, "server", "u1").unwrap();
    let closing = offline.close();
    closing.wait(Duration::from_secs(5));
    let offline = open();
    // It is not a second window.
    offline.set_limit(None);
    offline.remove(&["other".to_owned()]).unwrap();
    // The session goes on with the new ones, and holds them until the server has the last position.
    s.session.use_downloads(Some(offline.watch()));
    s.session.play(vec![episode("e1")], 0, PlayOptions::default());
    until("the file is open", || s.loads() == 2 && s.now().is_on_disk);
    let watch = offline.watch();
    drop(offline);
    assert!(watch.store().is_some());
    s.session.stop();
    until("it lets go", || watch.store().is_none());
}

#[test]
fn a_file_after_an_hdr_stream_tells_the_player_about_its_colors() {
    let (s, _, _offline) = setup_here(Default::default(), &["e0", "e1"], answer);
    for (n, transfer) in [None, Some("pq"), Some("bt.1886")].into_iter().enumerate() {
        s.player.state.lock().unwrap().transfer = transfer.map(str::to_owned);
        s.session.play(vec![episode("e1")], 0, PlayOptions::default());
        until("the file is open", || s.loads() == n + 1);
        let load = s.player.loads.lock().unwrap()[n].clone();
        assert_eq!(load.has_other_colors, transfer == Some("pq"), "{transfer:?}");
    }
}

#[test]
fn what_is_watched_without_the_server_reaches_it_later() {
    let with_marks = |line: &str, text: &str| {
        if line.contains("/System/Info/Public") {
            return reply("200 OK", "{}").replacen("\r\n", "\r\nDate: Fri, 25 Dec 2026 05:54:36 GMT\r\n", 1);
        }
        if line.contains("/UserItems/") {
            return reply("200 OK", r#"{"ItemId":"e1"}"#);
        }
        answer(line, text)
    };
    let (s, client, offline) = setup_here(Default::default(), &["e0", "e1", "e2"], with_marks);
    client.set_away(true);
    s.session.play(vec![episode("e1")], 0, PlayOptions::default());
    until("the file is open", || s.loads() == 1);
    // Its neighbors are the ones on the disk.
    until("the next episode", || {
        s.session.up_next().is_some_and(|item| item.id == "e2")
    });
    assert_eq!(s.session.queue().entries().len(), 3);
    s.player.emit(Event::Started { id: 1 });
    s.player.state.lock().unwrap().position = 200.;
    s.player.emit(Event::Paused(true));
    until("the position", || {
        offline.title("e1").unwrap().item.resume_position() == 200.
    });
    // The server is back in the middle of the episode, and nothing stops.
    client.set_away(false);
    s.player.state.lock().unwrap().position = 300.;
    s.player.emit(Event::Paused(false));
    until("the mark is sent", || !s.sent("/UserItems/e1/UserData").is_empty());
    until("the position goes on", || {
        !s.sent("/Sessions/Playing/Progress").is_empty()
    });
    assert_eq!(s.loads(), 1);
}

#[test]
fn another_quality_comes_from_the_server() {
    let (s, _, _offline) = setup_here(Default::default(), &["e1"], answer);
    s.session.play(vec![episode("e1")], 0, PlayOptions::default());
    until("the file is open", || s.loads() == 1);
    s.player.emit(Event::Started { id: 1 });
    let step = s.step("3 Mbps");
    assert!(step.is_some());
    s.session.select_quality(step);
    until("the stream", || s.loads() == 2);
    assert!(s.player.loads.lock().unwrap()[1].url.starts_with("http://"));
    assert!(!s.now().is_on_disk);
    // The way back needs no server.
    s.session.select_quality(None);
    until("the file again", || s.loads() == 3);
    assert!(s.now().is_on_disk);
}

/// Another version is only on the server, at the speed that the user has chosen.
#[test]
fn the_version_on_the_disk_does_not_break_the_chosen_quality() {
    let (s, _, _offline) = setup_here(Default::default(), &["e1"], answer);
    let mut item = episode("e1");
    item.media_sources = ["s", "alternate"]
        .map(|id| MediaSource {
            id: id.into(),
            ..Default::default()
        })
        .into();
    s.session.play(vec![item], 0, PlayOptions::default());
    until("the file is open", || s.loads() == 1);
    s.player.emit(Event::Started { id: 1 });
    s.session.select_quality(s.step("3 Mbps"));
    until("the stream", || s.loads() == 2);
    s.session.select_version("alternate".into());
    until("another version", || s.loads() == 3);
    s.session.select_version("s".into());
    until("the file again", || s.loads() == 4 && s.now().is_on_disk);
    let said = s
        .events
        .try_iter()
        .find(|event| matches!(event, SessionEvent::Notice(_)));
    assert!(said.is_none(), "{said:?}");
}

/// The server goes away while a title that is also here plays from there, because the user has chosen another quality.
#[test]
fn a_stream_without_its_server_goes_on_from_the_disk() {
    for is_known in [false, true] {
        let is_gone = Arc::new(AtomicBool::new(false));
        let gone = is_gone.clone();
        let (s, client, _offline) = setup_here(Default::default(), &["e1"], move |line, text| {
            if gone.load(Ordering::Relaxed) {
                reply("502 Bad Gateway", "")
            } else {
                answer(line, text)
            }
        });
        s.session.play(vec![episode("e1")], 0, PlayOptions::default());
        until("the file is open", || s.loads() == 1);
        s.player.emit(Event::Started { id: 1 });
        s.session.select_quality(s.step("3 Mbps"));
        until("the stream", || s.loads() == 2);
        s.player.emit(Event::Started { id: 2 });
        s.player.state.lock().unwrap().position = 30.;
        is_gone.store(true, Ordering::Relaxed);
        client.set_away(is_known);
        s.player.emit(Event::Failed {
            id: 2,
            message: "gone".into(),
        });
        until("the file", || s.loads() == 3);
        let load = s.player.loads.lock().unwrap()[2].clone();
        assert!(s.now().is_on_disk && load.start == 30., "{is_known}: {}", load.url);
        // A file that does not play either is not tried for ever.
        s.player.emit(Event::Failed {
            id: 3,
            message: "broken".into(),
        });
        until("the end", || {
            s.events
                .try_iter()
                .any(|event| matches!(event, SessionEvent::Failed { .. }))
        });
        assert_eq!(s.loads(), 3);
    }
}
