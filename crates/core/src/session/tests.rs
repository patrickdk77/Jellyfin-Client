use serde_json::json;

use super::*;
use crate::api::tests::{TOKEN, fake_server, reply, signed_in};
use crate::api::{ItemsQuery, MediaStream, SocketEvent};
use crate::mpv::PlayerOptions;

#[derive(Default)]
struct FakePlayer {
    loads: Mutex<Vec<Load>>,
    state: Mutex<State>,
    listeners: Mutex<Vec<Sender<Event>>>,
    segments: Mutex<Vec<Segment>>,
    subtitles: Mutex<Vec<TrackChoice>>,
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

    fn stop(&self) {
        self.state.lock().unwrap().id += 1;
    }

    fn state(&self) -> Arc<State> {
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
        json!({ "Items": [
            { "Id": "e0" }, { "Id": "e1" }, { "Id": "gone", "LocationType": "Virtual" },
            { "Id": "e2", "Type": "Episode", "MediaType": "Video", "SeriesId": "show" }
        ] })
    } else {
        return reply("200 OK", "");
    };
    reply("200 OK", &body.to_string())
}

struct Setup {
    session: PlaybackSession,
    player: Arc<FakePlayer>,
    log: Arc<Mutex<Vec<String>>>,
    events: Receiver<SessionEvent>,
    store: Store,
    _dir: tempfile::TempDir,
}

fn setup() -> Setup {
    setup_with(answer)
}

fn setup_with(answer: impl Fn(&str, &str) -> String + Send + 'static) -> Setup {
    let (base, log) = fake_server(answer);
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_at(dir.path().to_owned()).unwrap();
    let player = Arc::new(FakePlayer::default());
    let session = PlaybackSession::new(signed_in(&base), store.clone(), player.clone());
    let events = session.events();
    Setup {
        session,
        player,
        log,
        events,
        store,
        _dir: dir,
    }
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
    let load = s.player.loads.lock().unwrap()[1].clone();
    assert!(load.start == 42.0 && load.paused);
    until("playing", || s.session.now_playing().is_some());
    assert!(!s.session.now_playing().unwrap().fell_back);
}

#[test]
fn reports_and_continues_with_the_next_episode() {
    let s = setup();
    s.session.play(vec![episode("e1")], 0, PlayOptions::default());
    until("next episode", || s.session.queue().entries().len() == 2);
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
fn tracks_follow_the_preferred_languages() {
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
    let choose = |audio: &str, subtitle: &str, mode| {
        let playback = Playback {
            audio_language: audio.into(),
            subtitle_language: subtitle.into(),
            subtitle_mode: mode,
            ..Default::default()
        };
        choose_tracks(&source, &playback, None, None)
    };
    assert_eq!(choose("", "", SubtitleMode::Default), (Some(1), 4));
    assert_eq!(choose("de", "de", SubtitleMode::Default), (Some(2), 5));
    assert_eq!(choose("ja", "ja", SubtitleMode::Default), (Some(1), 4));
    assert_eq!(choose("de", "de-DE", SubtitleMode::Smart), (Some(2), 3));
    assert_eq!(choose("en", "ger", SubtitleMode::Smart), (Some(1), 5));
    assert_eq!(choose("jpn", "ger", SubtitleMode::OnlyForced), (Some(1), 3));
    assert_eq!(choose("ger", "fre", SubtitleMode::Always), (Some(2), NO_SUBTITLE));
    assert_eq!(choose("ger", "ger", SubtitleMode::None), (Some(2), NO_SUBTITLE));
    assert_eq!(
        choose_tracks(&source, &Playback::default(), Some(2), Some(5)),
        (Some(2), 5)
    );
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
        check!("latest", client.latest(&view.id, 3), list);
    }
    check!("resume", client.resume("Video", 3), list);
    check!("next up", client.next_up(None, 3), list);
    check!("genres", client.genres(&some), page);
    check!("music genres", client.music_genres(&some), page);
    check!("studios", client.studios(&some), page);
    check!("people", client.people(&some), page);
    check!("collections", client.collections(&some), page);
    check!("playlists", client.playlists(), list);
    check!("artists", client.artists(&some), page);
    check!("albums", client.albums(None, &some), page);
    check!("channels", client.live_channels(&some), page);
    check!("programs", client.live_programs(&[], "", ""), list);
    check!("search", client.search_hints("a", &["Movie"], 3), Vec::len);
    check!(
        "preferences",
        client.display_preferences("usersettings", "emby"),
        |p: &api::DisplayPreferences| p.custom_prefs.len()
    );
    let movies = check!("movies", client.items(&query("Movie")), page).unwrap_or_default();
    if let Some(movie) = movies.items.first() {
        let movie = check!("item", client.item(&movie.id), |i: &Item| i.media_sources.len()).unwrap();
        check!("similar", client.similar(&movie.id, 3), list);
        check!("extras", client.special_features(&movie.id), list);
        check!("trailers", client.local_trailers(&movie.id), list);
        check!("intros", client.intros(&movie.id), list);
        check!("theme songs", client.theme_songs(&movie.id), list);
        check!("segments", client.segments(&movie.id), Vec::len);
        if let Some(person) = movie.people.first() {
            check!("items by person", client.items_by_person(&person.id), page);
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
        let seasons = check!("seasons", client.seasons(&show.id), list).unwrap_or_default();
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
    let session = PlaybackSession::new(client.clone(), store.clone(), Arc::new(player.clone()));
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
