use super::{
    Item, Mark, Offline, Overview, Progress, Quality, Shown, WaitsFor, Wanted, Which, about, describe, left, loaded,
    remove_all_of, remove_title, size,
};
use serde_json::{Value, json};

pub(crate) fn item(value: Value) -> Item {
    serde_json::from_value(value).unwrap()
}

/// Titles on the disk as another start of the app finds them.
pub(crate) fn store(dir: &std::path::Path, titles: Vec<Value>, parents: Vec<Value>) -> Offline {
    let account = dir.join("downloads/server/user");
    for (name, notes) in titles
        .iter()
        .map(|title| ("title.json", title))
        .chain(parents.iter().map(|parent| ("parent.json", parent)))
    {
        let folder = account.join(notes["item"]["Id"].as_str().unwrap());
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(name), notes.to_string()).unwrap();
        if notes["state"] == "Done" {
            std::fs::write(folder.join("file.mkv"), "whole").unwrap();
        }
    }
    Offline::open(&dir.join("downloads"), dir, "server", "user").unwrap()
}

pub(crate) fn episode(id: &str, number: i32, state: &str) -> Value {
    let item = json!({
        "Id": id, "Name": format!("Name {id}"), "Type": "Episode", "MediaType": "Video", "SeriesId": "show",
        "SeriesName": "Harbor Street", "SeasonId": "season", "SeasonName": "Season 2", "ParentIndexNumber": 2,
        "IndexNumber": number, "RunTimeTicks": 28_200_000_000u64
    });
    json!({"item": item, "source": {"Id": id, "Size": 2_800_000_000u64}, "state": state, "file": "file.mkv",
        "length": if state == "Done" { 5u64 } else { 2_800_000_000 }, "order": number, "problem": "Gone."})
}

#[test]
fn a_collection_gives_only_what_can_play() {
    let client = crate::browse::tests::serve(|request, _| {
        let film = r#"{"Id":"film","Type":"Movie","MediaType":"Video"}"#;
        let book = r#"{"Id":"book","Type":"Book","MediaType":"Book"}"#;
        let items = match request {
            request if request.contains("parentId=mixed") => format!("{film},{book}"),
            request if request.contains("parentId=books") => book.to_owned(),
            _ => String::new(),
        };
        ("200 OK", format!(r#"{{"Items":[{items}]}}"#))
    });
    let load = |id: &str| Wanted::load(&client, vec![item(json!({"Id": id, "Type": "BoxSet"}))], None);
    let (titles, _) = load("mixed").unwrap();
    assert_eq!(
        titles.iter().map(|title| title.id.as_str()).collect::<Vec<_>>(),
        ["film"]
    );
    assert_eq!(load("books").unwrap_err(), "No playable items");
}

#[test]
fn sizes_and_times_are_short() {
    let sizes = [312_400_000_000, 10_100_000_000, 820_000_000, 5].map(size);
    assert_eq!(sizes, ["312 GB", "10.1 GB", "820 MB", "1 MB"]);
    assert_eq!(
        [73_300_000_000, 6_720_000_000].map(about),
        ["about 73 GB", "about 6.7 GB"]
    );
    let progress = Progress {
        loaded: 1_200_000_000,
        total: Some(2_800_000_000),
        ..Default::default()
    };
    assert_eq!(loaded(&progress, true), "1.2 of about 2.8 GB");
    assert_eq!(loaded(&progress, false), "1.2 of 2.8 GB");
    assert_eq!(
        [540, 30, 7800].map(left),
        ["about 9 min left", "less than 1 min left", "about 2 h 10 min left"]
    );
}

#[test]
fn the_page_groups_what_is_here() {
    let dir = tempfile::tempdir().unwrap();
    let film = json!({
        "item": {"Id": "film", "Name": "The Quiet Lighthouse", "Type": "Movie", "MediaType": "Video", "ProductionYear": 2019,
            "RunTimeTicks": 67_200_000_000u64, "UserData": {"PlaybackPositionTicks": 38_400_000_000u64}},
        "source": {"Id": "film"}, "state": "Done", "file": "file.mkv", "length": 5
    });
    let titles = vec![
        film,
        episode("a", 3, "Done"),
        episode("b", 4, "Waiting"),
        episode("c", 5, "Failed"),
    ];
    let show =
        json!({"item": {"Id": "show", "Name": "Harbor Street", "Type": "Series", "RecursiveItemCount": 26}, "keep": 3});
    let season =
        json!({"item": {"Id": "season", "Name": "Season 2", "Type": "Season", "SeriesId": "show", "ChildCount": 8}});
    let store = store(dir.path(), titles, vec![show, season]);
    let mut overview = Overview::of(&store, dir.path());
    assert_eq!(overview.marks["film"], Mark::Here);
    assert_eq!(overview.marks["b"], Mark::Waiting);
    assert_eq!(overview.marks["season"], Mark::Some(1, 8, 12.5));
    assert!(matches!(overview.marks["show"], Mark::Some(1, 26, _)));

    let shown = Shown::of(&store, &overview, None);
    let lines = |shown: &Shown| {
        let lines = shown.parts.iter().map(|part| {
            let lines = part.lines.iter().map(|line| (line.name.clone(), line.facts.clone()));
            (part.name.clone(), lines.collect::<Vec<_>>())
        });
        lines.collect::<Vec<_>>()
    };
    let text = |(name, facts): (&str, &str)| (name.to_owned(), facts.to_owned());
    let expected = [
        ("Waiting", vec![("Harbor Street, S2 E4, Name b", "Original, 2.8 GB")]),
        ("Failed", vec![("Harbor Street, S2 E5, Name c", "Gone.")]),
        (
            "On this computer",
            vec![
                ("Harbor Street", "1 of 3 episodes, the next 3 stay here"),
                ("The Quiet Lighthouse", "2019, 1 h 52 min, original, 48 min left"),
            ],
        ),
    ];
    let expected = expected.map(|(name, lines)| (name.to_owned(), lines.into_iter().map(text).collect::<Vec<_>>()));
    assert_eq!(lines(&shown), expected);

    // It has loaded until the Wi-Fi was gone.
    let part = std::fs::File::create(dir.path().join("downloads/server/user/b/file.mkv.part")).unwrap();
    part.set_len(1_200_000_000).unwrap();
    overview = Overview::of(&store, dir.path());
    overview.waits_for = WaitsFor::Network;
    let shown = Shown::of(&store, &overview, None);
    let facts = "Original, 1.2 of 2.8 GB";
    let expected = (
        "Waiting for Wi-Fi".to_owned(),
        vec![text(("Harbor Street, S2 E4, Name b", facts))],
    );
    assert_eq!(lines(&shown)[0], expected);
    let line = &shown.parts[0].lines[0];
    assert_eq!(
        (line.short.1.as_str(), line.percent().map(f32::round)),
        ("1.2 of 2.8 GB", Some(43.))
    );

    let open = Shown::of(&store, &overview, Some("show".into()));
    let names: Vec<_> = open.parts[0].lines.iter().map(|line| line.name.as_str()).collect();
    assert_eq!(
        (open.parts[0].name.as_str(), names),
        ("Season 2", vec!["3. Name a", "4. Name b", "5. Name c"])
    );
    assert_eq!(
        open.head.map(|(_, facts, keep)| (facts, keep)),
        Some(("1 of 3 episodes, 1 MB".into(), Some(3)))
    );
}

pub(crate) fn wanted(kind: &str, titles: Vec<Item>) -> Wanted {
    Wanted {
        item: Some(item(json!({"Id": "x", "Name": "Harbor Street", "Type": kind}))),
        titles,
        source: String::new(),
        quality: None,
        audio: None,
        subtitle: None,
        which: Which::Next,
        count: 3,
        keep: true,
        free: None,
        may_convert: true,
    }
}

#[test]
fn a_show_can_come_as_a_whole_or_only_its_next_episodes() {
    let episode = |season: i32, number: i32, played: bool| {
        item(json!({
            "Id": format!("{season}-{number}"), "Type": "Episode", "MediaType": "Video", "RunTimeTicks": 10_000_000_000u64,
            "ParentIndexNumber": season, "IndexNumber": number, "UserData": {"Played": played},
            "MediaSources": [{"Id": "s", "Size": 1_000_000_000, "Bitrate": 9_000_000, "MediaStreams": [{"Type": "Video"}]}]
        }))
    };
    let mut titles = vec![episode(0, 1, false)];
    titles.extend((1..=8).map(|number| episode(1, number, number <= 3 && number != 2)));
    let wanted = wanted("Series", titles);
    let ids = |which| {
        wanted
            .chosen(which)
            .iter()
            .map(|item| item.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(Which::All).len(), 9);
    assert_eq!(ids(Which::NotWatched).len(), 7);
    // The one that was left out before the last watched one does not come back.
    assert_eq!(ids(Which::Next), ["1-4", "1-5", "1-6"]);
    assert_eq!(wanted.which_name(Which::NotWatched), "The 7 not watched");
    assert_eq!(wanted.size(&wanted.chosen(Which::Next), None), "about 3.0 GB");
    let quality = wanted.qualities().into_iter().flatten().next();
    assert_eq!(quality.map(Quality::label).as_deref(), Some("8 Mbps"));
    assert_eq!(wanted.size(&wanted.chosen(Which::Next), quality), "about 3.0 GB");
}

#[test]
fn a_conversion_asks_for_the_sound_and_the_subtitles_of_a_disc() {
    let film = item(json!({
        "Id": "x", "Name": "Film", "Type": "Movie", "MediaType": "Video", "RunTimeTicks": 10_000_000_000u64,
        "MediaSources": [{"Id": "s", "Size": 1_000_000_000, "Bitrate": 9_000_000, "MediaStreams": [
            {"Type": "Video", "Index": 0}, {"Type": "Audio", "Index": 1, "DisplayTitle": "English"},
            {"Type": "Audio", "Index": 2, "DisplayTitle": "German"},
            {"Type": "Subtitle", "Index": 3, "Codec": "subrip"}, {"Type": "Subtitle", "Index": 4, "Codec": "dvdsub"}
        ]}]
    }));
    let mut wanted = Wanted {
        item: Some(film.clone()),
        ..wanted("Movie", vec![film])
    };
    assert!(wanted.is_single() && wanted.sounds().is_empty() && wanted.note().is_none());
    wanted.quality = wanted.qualities()[1];
    let indexes = |lines: Vec<(Option<i32>, String)>| lines.iter().map(|line| line.0).collect::<Vec<_>>();
    assert_eq!(indexes(wanted.sounds()), [Some(1), Some(2)]);
    assert_eq!(indexes(wanted.drawn_subtitles()), [None, Some(4)]);
    wanted.may_convert = false;
    assert_eq!(wanted.qualities(), [None]);
}

#[test]
fn a_speed_that_needs_more_than_the_original_is_not_offered() {
    let film = |size: u64| {
        item(json!({
            "Id": "x", "Name": "Film", "Type": "Movie", "MediaType": "Video", "RunTimeTicks": 10_000_000_000u64,
            "MediaSources": [{"Id": "s", "Size": size, "Bitrate": 9_000_000, "MediaStreams": [
                {"Type": "Video", "Index": 0}
            ]}]
        }))
    };
    let labels = |size| {
        let qualities = wanted("Movie", vec![film(size)]).qualities();
        qualities.into_iter().flatten().map(Quality::label).collect::<Vec<_>>()
    };
    assert_eq!(labels(1_100_000_000)[0], "8 Mbps");
    assert_eq!(labels(300_000_000), ["1 Mbps"]);
    assert!(labels(50_000_000).is_empty());
}

/// The next episodes would come again after the next film, and nobody could stop them.
#[test]
fn an_episode_that_the_user_removes_stays_away() {
    let dir = tempfile::tempdir().unwrap();
    let mut watched = episode("a", 3, "Done");
    watched["item"]["UserData"] = json!({"Played": true});
    let titles = vec![watched, episode("b", 4, "Waiting"), episode("c", 5, "Waiting")];
    let show = json!({"item": {"Id": "show", "Name": "Harbor Street", "Type": "Series"}, "keep": 3});
    let store = store(dir.path(), titles, vec![show]);
    let keep = || store.parent("show").and_then(|show| show.keep);
    // This one would have gone by itself.
    assert_eq!((remove_title(&store, "a").unwrap(), keep()), (None, Some(3)));
    let said = remove_title(&store, "b").unwrap();
    assert!(said.unwrap().contains("Harbor Street") && keep().is_none());
    assert_eq!(remove_title(&store, "c").unwrap(), None);
    assert!(store.titles().is_empty() && store.parents().is_empty());
}

#[test]
fn a_season_that_the_user_removes_stays_away() {
    let dir = tempfile::tempdir().unwrap();
    let mut watched = episode("a", 3, "Done");
    watched["item"]["UserData"] = json!({"Played": true});
    let show = json!({"item": {"Id": "show", "Name": "Harbor Street", "Type": "Series"}, "keep": 3});
    let season = json!({"item": {"Id": "season", "Name": "Season 2", "Type": "Season", "SeriesId": "show"}});
    let store = store(dir.path(), vec![watched], vec![show, season]);
    let season = store.parent("season").unwrap().item.clone();
    assert!(remove_all_of(&store, &season).unwrap().is_some());
    assert!(store.titles().is_empty() && store.parents().is_empty());
}

/// All episodes are watched, or the first ones still wait. The switch has to be somewhere.
#[test]
fn a_show_that_keeps_its_episodes_is_always_on_the_page() {
    let dir = tempfile::tempdir().unwrap();
    let show = json!({"item": {"Id": "show", "Name": "Harbor Street", "Type": "Series"}, "keep": 3});
    let store = store(dir.path(), Vec::new(), vec![show]);
    let overview = Overview::of(&store, dir.path());
    assert!(overview.has_any() && overview.marks.is_empty());
    let shown = Shown::of(&store, &overview, None);
    let line = &shown.parts[0].lines[0];
    assert_eq!(
        (line.name.as_str(), line.facts.as_str()),
        ("Harbor Street", "0 episodes, the next 3 stay here")
    );
    assert_eq!((line.right.len(), line.short.1.as_str()), (0, "0 episodes"));
    assert_eq!(describe(&store, &overview, &line.item), line.facts);
    let open = Shown::of(&store, &overview, Some("show".to_owned()));
    let (_, facts, keep) = open.head.unwrap();
    assert_eq!((facts.as_str(), keep, open.parts.len()), ("0 episodes", Some(3), 0));
    store.keep(&line.item, None, None).unwrap();
    assert!(!Overview::of(&store, dir.path()).has_any());
}
