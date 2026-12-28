use super::*;
use crate::api::{ImageKind, ImageOptions};

/// Writes a title into the store as if it had been loaded.
fn put(root: &TempDir, id: &str, title: Value) {
    let dir = root.path().join("downloads/server/ann").join(id);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("file.mkv"), "whole").unwrap();
    let mut whole = json!({"state": "Done", "file": "file.mkv", "length": 5});
    let fields = title.as_object().unwrap().clone();
    whole.as_object_mut().unwrap().extend(fields);
    fs::write(dir.join("title.json"), whole.to_string()).unwrap();
}

#[test]
fn a_conversion_has_one_sound_track_and_its_subtitles_as_files() {
    let source = json!({
        "Id": "v", "Container": "mkv", "DefaultAudioStreamIndex": 1, "DefaultSubtitleStreamIndex": 4,
        "MediaStreams": [
            {"Type": "Video", "Index": 0, "Codec": "hevc", "Width": 3840, "Height": 2160, "VideoRange": "HDR"},
            {"Type": "Audio", "Index": 1}, {"Type": "Audio", "Index": 2},
            {"Type": "Subtitle", "Index": 3, "Codec": "subrip"}, {"Type": "Subtitle", "Index": 4, "Codec": "dvdsub"}
        ]
    });
    let title = |more: Value| {
        let mut title = json!({"source": source, "subtitles": [{"index": 3, "file": "subtitles-0.srt"}]});
        let more = more.as_object().unwrap().clone();
        title.as_object_mut().unwrap().extend(more);
        serde_json::from_value::<Title>(title).unwrap().version()
    };
    let tracks = |source: &MediaSource| {
        let streams = source.media_streams.iter();
        streams.map(|s| (s.index, s.is_external)).collect::<Vec<_>>()
    };
    let converted = title(json!({"quality": 8, "audio": 2}));
    assert_eq!(tracks(&converted), [(0, false), (2, false), (3, true)]);
    let video = converted.video().unwrap();
    assert_eq!((video.codec.as_str(), video.width), ("h264", None));
    let chosen = (
        converted.default_audio_stream_index,
        converted.default_subtitle_stream_index,
    );
    assert_eq!((chosen, converted.is_direct()), ((Some(2), None), true));
    let original = title(json!({}));
    assert_eq!((original.media_streams.len(), original.is_direct()), (5, true));
}

#[test]
fn pictures_come_from_the_disk_when_the_server_does_not_answer() {
    let root = TempDir::new().unwrap();
    let (base, log) = film_server(|request, _| file(request, FILM, DATE, usize::MAX));
    let client = signed_in(&base);
    let offline = open(&root, "ann");
    offline.connect(Some(&client));
    offline.add(vec![wish("film")]).unwrap();
    wait_for(&offline, "done", |o| is_done(o, "film"));
    offline.show_pictures(&client);
    let options = ImageOptions {
        max_width: Some(360),
        ..Default::default()
    };
    let poster = client.image_url("film", ImageKind::Primary, &options).unwrap();
    let title = offline.title("film").unwrap();
    let sheet = |width| {
        let info = crate::api::TrickplayInfo {
            width,
            ..title.seek.clone().unwrap()
        };
        client.trickplay_tile("film", "film", &info, 1000.).unwrap().url
    };
    client.set_away(true);
    log.lock().unwrap().clear();
    let text = |url: &str| client.fetch(url);
    assert_eq!(
        text(&poster).ok(),
        fs::read(offline.file("film", "Primary").unwrap()).ok()
    );
    assert_eq!(
        text(&sheet(320)).ok(),
        fs::read(offline.file("film", "seek-0.jpg").unwrap()).ok()
    );
    assert!(text(&sheet(640)).is_err());
    let other = client.image_url("other", ImageKind::Primary, &options).unwrap();
    assert!(matches!(text(&other), Err(crate::api::Error::Unreachable { .. })));
    // Nobody was asked, and only a probe is.
    assert!(log.lock().unwrap().is_empty());
    assert!(client.probe().fetch(&other).is_ok());
    drop(offline);
    assert!(text(&poster).is_err());
}

/// The server is off, and the proxy in front of it is not.
#[test]
fn pictures_come_from_the_disk_when_only_a_proxy_answers() {
    let root = TempDir::new().unwrap();
    put(&root, "film", json!({"item": {"Id": "film"}}));
    let offline = open(&root, "ann");
    fs::write(offline.media("film").unwrap().file.with_file_name("Primary"), "picture").unwrap();
    let (base, _) = fake_server(|_, _| reply("502 Bad Gateway", "<html>"));
    let client = signed_in(&base);
    offline.show_pictures(&client);
    let poster = |id: &str| {
        client
            .image_url(id, ImageKind::Primary, &ImageOptions::default())
            .unwrap()
    };
    assert_eq!(client.fetch(&poster("film")).unwrap(), b"picture");
    assert!(client.fetch(&poster("other")).unwrap_err().is_away());
}

#[test]
fn a_mark_that_waits_is_newer_than_what_the_server_says() {
    let root = TempDir::new().unwrap();
    for id in ["film", "other"] {
        put(
            &root,
            id,
            json!({"item": {"Id": id, "Type": "Movie", "MediaType": "Video", "RunTimeTicks": 6_000_000_000u64}}),
        );
    }
    let offline = open(&root, "ann");
    offline.watched_to(&film("film"), 300.).unwrap();
    let said = |id: &str| UserData {
        item_id: id.into(),
        playback_position_ticks: 7,
        ..Default::default()
    };
    offline.heard(&[said("film"), said("other"), said("gone")]);
    let position = |offline: &Offline, id: &str| offline.title(id).unwrap().item.user_data.playback_position_ticks;
    assert_eq!((position(&offline, "film"), position(&offline, "other")), (0, 7));
    let closing = offline.close();
    closing.wait(Duration::from_secs(5));
    let offline = open(&root, "ann");
    assert_eq!(position(&offline, "other"), 7);
    // It is the first window again.
    offline.set_favorite(&film("other"), true).unwrap();
    assert!(offline.with_marks(&film("other")).user_data.is_favorite);
    offline.remove(&["film".to_owned()]).unwrap();
}

/// The disk is pulled out, or the server refuses a mark. It is there all the same.
#[test]
fn the_server_is_back_although_something_fails() {
    let root = TempDir::new().unwrap();
    put(&root, "film", json!({"item": {"Id": "film", "Type": "Movie"}}));
    let offline = open(&root, "ann");
    offline.set_played(&film("film"), true).unwrap();
    offline.set_played(&film("other"), true).unwrap();
    let (base, _) = fake_server(|line, _| {
        let is_right = !line.contains("/UserItems/film/");
        let body = if line.contains("/Users/Me") {
            r#"{"Id":"ann"}"#
        } else {
            "{}"
        };
        reply(if is_right { "200 OK" } else { "500 Broken" }, body)
    });
    fs::rename(root.path().join("downloads"), root.path().join("gone")).unwrap();
    let client = signed_in(&base);
    assert_eq!(offline.meet(&client).unwrap().id, "ann");
    let left: Vec<_> = offline.marks().into_iter().map(|(id, _)| id).collect();
    assert_eq!(left, ["film"]);
    assert!(!root.path().join("downloads").exists());
}

/// The app starts without the disk, and something that was watched from it has to go to the server.
#[test]
fn a_folder_that_is_not_there_does_not_come_back_empty() {
    let root = TempDir::new().unwrap();
    let offline = open(&root, "ann");
    offline.set_played(&film("film"), true).unwrap();
    let (base, _) = fake_server(|_, _| reply("200 OK", r#"{"Id":"ann"}"#));
    offline.meet(&signed_in(&base)).unwrap();
    assert!(offline.marks().is_empty() && !root.path().join("downloads").exists());
}

/// The phone is in another network, where a router has the address of the server.
#[test]
fn only_the_server_itself_can_end_the_session() {
    let root = TempDir::new().unwrap();
    let offline = open(&root, "ann");
    let answer = |id: &'static str| {
        let (base, _) = fake_server(move |line, _| {
            if line.contains("/System/") {
                reply("200 OK", &json!({ "Id": id }).to_string())
            } else {
                reply("401 Unauthorized", "")
            }
        });
        offline.meet(&signed_in(&base)).unwrap_err()
    };
    assert_eq!(answer("server"), Error::Unauthorized);
    assert!(matches!(answer("router"), Error::Unreachable { .. }));
}

#[test]
fn episodes_are_in_the_order_of_the_server() {
    let root = TempDir::new().unwrap();
    for (id, season, number) in [("c", 2, 1), ("b", 1, 10), ("a", 1, 9), ("s", 0, 1)] {
        let item = json!({"Id": id, "Type": "Episode", "SeriesId": "show", "ParentIndexNumber": season, "IndexNumber": number});
        put(&root, id, json!({"item": item}));
    }
    put(
        &root,
        "x",
        json!({"item": {"Id": "x", "Type": "Episode", "SeriesId": "show"}, "state": "Waiting"}),
    );
    let ids: Vec<_> = open(&root, "ann")
        .episodes("show")
        .iter()
        .map(|item| item.id.clone())
        .collect();
    assert_eq!(ids, ["s", "a", "b", "c"]);
}

#[test]
fn the_episode_that_plays_stays() {
    let root = TempDir::new().unwrap();
    let episode = |id: &str, number: i32| {
        let data = json!({"Played": number < 3, "LastPlayedDate": "2026-12-26T10:00:00Z"});
        json!({"Id": id, "Type": "Episode", "SeriesId": "show", "ParentIndexNumber": 1, "IndexNumber": number, "UserData": data})
    };
    let list = json!({"Items": [episode("a", 1), episode("b", 2)]}).to_string();
    let (base, _) = fake_server(move |_, _| reply("200 OK", &list));
    for (id, number) in [("a", 1), ("b", 2)] {
        let mut item = episode(id, number);
        item["UserData"] = json!({});
        put(&root, id, json!({"item": item}));
    }
    let offline = open(&root, "ann");
    offline
        .keep(&item(json!({"Id": "show", "Type": "Series"})), Some(3), None)
        .unwrap();
    offline.set_playing(Some("b"));
    let client = signed_in(&base);
    offline.refill(&client).unwrap();
    let ids = || {
        offline
            .titles()
            .iter()
            .map(|title| title.item.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(), ["b"]);
    offline.set_playing(None);
    offline.refill(&client).unwrap();
    assert!(ids().is_empty());
}
