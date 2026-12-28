use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;
use crate::api::tests::{TOKEN, fake_server, reply, signed_in};
use crate::api::{Speed, UserData};

mod place;
mod play;

const FILM: &str = "0123456789abcdefghijklmnopqrstuvwxyz";
const DATE: &str = "Fri, 25 Dec 2026 05:54:36 GMT";
/// So small that a film has a few of them.
const STRIDE: u64 = 8;

fn item(value: Value) -> Item {
    serde_json::from_value(value).unwrap()
}

fn film(id: &str) -> Item {
    item(json!({"Id": id, "Name": id, "Type": "Movie", "MediaType": "Video"}))
}

fn wish(id: &str) -> Wish {
    Wish {
        item: film(id),
        ..Default::default()
    }
}

fn open(root: &TempDir, user: &str) -> Offline {
    open_with_room(root, user, || u64::MAX / 2)
}

fn open_with_room(root: &TempDir, user: &str, free: impl Fn() -> u64 + Send + Sync + 'static) -> Offline {
    let setup = Setup {
        free: Box::new(move |_| Some(free())),
        stride: STRIDE,
        ..Default::default()
    };
    open_with(root, user, setup)
}

fn open_with(root: &TempDir, user: &str, setup: Setup) -> Offline {
    Offline::open_with(&root.path().join("downloads"), root.path(), "server", user, setup).unwrap()
}

/// Lets the queue try again at once.
fn wake(offline: &Offline) {
    thread::sleep(Duration::from_millis(10));
    offline.set_limit(None);
}

fn state(offline: &Offline, id: &str) -> State {
    offline.title(id).unwrap().state
}

fn problem(offline: &Offline, id: &str) -> String {
    offline.title(id).unwrap().problem.clone()
}

fn wait_for(offline: &Offline, what: &str, is_so: impl Fn(&Offline) -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !is_so(offline) {
        assert!(
            Instant::now() < end,
            "{what}: {:?} {:?}",
            offline.titles(),
            offline.waits_for()
        );
        let _ = offline.changes().recv_timeout(Duration::from_millis(50));
    }
}

fn is_done(offline: &Offline, id: &str) -> bool {
    offline.title(id).is_some_and(|title| title.state == State::Done)
}

fn content(offline: &Offline, id: &str) -> String {
    fs::read_to_string(offline.media(id).expect("the title is whole").file).unwrap()
}

fn range_of(request: &str) -> Option<usize> {
    let lines = request.lines().filter_map(|line| line.split_once(": "));
    let (_, range) = lines.into_iter().find(|(name, _)| name.eq_ignore_ascii_case("range"))?;
    range.strip_prefix("bytes=")?.strip_suffix('-')?.parse().ok()
}

/// Sends `sent` bytes of the file from the start that the request names, and says that all of the rest comes.
fn file(request: &str, data: &str, date: &str, sent: usize) -> String {
    let range = range_of(request);
    let from = range.unwrap_or(0);
    let head = format!("Last-Modified: {date}\r\nConnection: close");
    if from >= data.len() && from > 0 {
        let total = data.len();
        return format!("HTTP/1.1 416 No\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\n{head}\r\n\r\n");
    }
    let rest = &data[from..];
    let part = &rest[..sent.min(rest.len())];
    let length = rest.len();
    if range.is_none() {
        return format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n{head}\r\n\r\n{part}");
    }
    let (last, total) = (data.len() - 1, data.len());
    format!(
        "HTTP/1.1 206 Part\r\nContent-Range: bytes {from}-{last}/{total}\r\nContent-Length: {length}\r\n{head}\r\n\r\n{part}"
    )
}

/// What a server says about a film with one version, one subtitle file and two sheets of seek pictures.
fn facts(line: &str) -> String {
    let id = line.split('/').nth(3).unwrap_or_default();
    let id = id.split(['?', ' ']).next().unwrap_or_default();
    if line.contains("/System/Info/Public") {
        return reply("200 OK", r#"{"Id":"server"}"#);
    }
    if line.contains("/MediaSegments/") {
        return reply(
            "200 OK",
            r#"{"Items":[{"Id":"s","Type":"Intro","StartTicks":10,"EndTicks":20}]}"#,
        );
    }
    if line.contains("/Images/Logo") {
        return reply("500 Broken", "");
    }
    if line.contains("/Images/") || line.contains("/Trickplay/") || line.contains("/Subtitles/") {
        return reply("200 OK", line.split('/').next_back().unwrap_or_default());
    }
    let sheet = r#""Width":320,"Height":180,"TileWidth":10,"TileHeight":10,"ThumbnailCount":150,"Interval":10000"#;
    let subtitle = r#"{"Index":2,"Type":"Subtitle","Codec":"subrip","IsExternal":true,"Language":"eng"}"#;
    let body = format!(
        r#"{{"Id":"{id}","Name":"{id}","Type":"Movie","MediaType":"Video","CanDownload":true,"RunTimeTicks":10000000000,
        "ImageTags":{{"Primary":"p","Logo":"l"}},"Trickplay":{{"{id}":{{"320":{{{sheet}}}}}}},
        "MediaSources":[{{"Id":"{id}","Container":"mkv","Size":{},"MediaStreams":[{subtitle}]}}]}}"#,
        FILM.len()
    );
    reply("200 OK", &body)
}

fn film_server(answer: impl Fn(&str, usize) -> String + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    let asked = AtomicU64::new(0);
    fake_server(move |line, request| {
        if line.contains("/Download ") {
            answer(request, asked.fetch_add(1, Ordering::Relaxed) as usize)
        } else {
            facts(line)
        }
    })
}

fn downloads(log: &Arc<Mutex<Vec<String>>>) -> Vec<Option<usize>> {
    let log = log.lock().unwrap();
    let asked = log.iter().filter(|request| request.contains("/Download "));
    asked.map(|request| range_of(request)).collect()
}

#[test]
fn a_film_with_everything_that_belongs_to_it() {
    let root = TempDir::new().unwrap();
    let (base, _) = film_server(|request, _| file(request, FILM, DATE, usize::MAX));
    let offline = open(&root, "ann");
    offline.add(vec![wish("film")]).unwrap();
    assert!(offline.media("film").is_none());
    wait_for(&offline, "no server yet", |o| o.waits_for() == WaitsFor::Server);
    offline.connect(Some(&signed_in(&base)));
    wait_for(&offline, "done", |o| is_done(o, "film"));
    drop(offline);

    // Another start, without a server.
    let offline = open(&root, "ann");
    assert_eq!(content(&offline, "film"), FILM);
    let title = offline.title("film").unwrap();
    assert_eq!(
        (title.length, title.segments[0].end_ticks),
        (Some(FILM.len() as u64), 20)
    );
    // The server could not make the logo, and the film is here all the same.
    assert_eq!(title.pictures.keys().collect::<Vec<_>>(), ["Primary"]);
    assert!(offline.file("film", "Primary").is_some() && offline.file("film", "../film/Primary").is_none());
    let sheets = [0, 1, 2].map(|n| offline.file("film", &format!("seek-{n}.jpg")).is_some());
    assert_eq!((sheets, title.seek.as_ref().unwrap().width), ([true, true, false], 320));
    let media = offline.media("film").unwrap();
    assert_eq!(
        (media.subtitles[0].0.index, media.subtitles[0].0.language.as_str()),
        (2, "eng")
    );
    assert!(media.subtitles[0].1.is_file());
    assert!(offline.used() > FILM.len() as u64);
    let notes = fs::read_to_string(offline.shared.dir.join("film/title.json")).unwrap();
    assert!(!notes.contains(TOKEN));
}

#[test]
fn a_broken_connection_goes_on_where_it_was() {
    let root = TempDir::new().unwrap();
    let (base, log) = film_server(|request, n| match n {
        0 => file(request, FILM, DATE, 10),
        // Something on the way sends less than it was asked for.
        1 => file(request, FILM, DATE, 10).replace("Content-Length: 26", "Content-Length: 10"),
        _ => file(request, FILM, DATE, usize::MAX),
    });
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![wish("film")]).unwrap();
    wait_for(&offline, "done", |o| is_done(o, "film"));
    assert_eq!(content(&offline, "film"), FILM);
    assert_eq!(downloads(&log), [Some(0), Some(10), Some(20)]);
}

#[test]
fn a_download_shows_how_fast_the_connection_is() {
    let root = TempDir::new().unwrap();
    let data = "x".repeat(3_000_000);
    let whole = file("", &data, DATE, usize::MAX).replacen("\r\n", "\r\nRate: 16000000\r\n", 1);
    let (base, _) = film_server(move |_, _| whole.clone());
    let (offline, client) = (open_with(&root, "ann", Setup::default()), signed_in(&base));
    offline.connect(Some(&client));
    offline.add(vec![wish("film")]).unwrap();
    wait_for(&offline, "a speed", |_| client.line().speed() != Speed::Unknown);
    let speed = client.line().speed();
    assert!(
        matches!(speed, Speed::AtLeast(speed) if (1_000_000..100_000_000).contains(&speed)),
        "{speed:?}"
    );
    let (received, _, downloaded) = client.line().totals();
    assert!(received < 100_000 && downloaded > 100_000, "{received} {downloaded}");
}

/// A file with another date or another length. Its tracks can be others too, so the server is asked for them again.
#[test]
fn a_file_that_has_changed_starts_again() {
    let newer = format!("{}!", FILM.to_uppercase());
    let longer = format!("{FILM}!");
    for (first, second, content, date) in [
        (DATE, "Sat, 26 Dec 2026 05:54:36 GMT", newer.clone(), true),
        (DATE, DATE, longer, true),
        // Something on the way leaves the date out.
        (DATE, DATE, newer, false),
    ] {
        let root = TempDir::new().unwrap();
        let (expected, asked) = (content.clone(), AtomicU64::new(0));
        let (base, log) = fake_server(move |line, request| {
            let n = asked.load(Ordering::Relaxed);
            let answer = if line.contains("/Download ") {
                asked.fetch_add(1, Ordering::Relaxed);
                match n {
                    0 => file(request, FILM, first, 10),
                    _ => file(request, &content, second, usize::MAX),
                }
            } else if n > 0 {
                facts(line).replace("mkv", "mp4").replace("subrip", "webvtt")
            } else {
                facts(line)
            };
            if date {
                answer
            } else {
                answer.replace("Last-Modified", "X-Nothing")
            }
        });
        let offline = open(&root, "ann");
        offline.connect(Some(&signed_in(&base)));
        offline.add(vec![wish("film")]).unwrap();
        wait_for(&offline, "done", |o| is_done(o, "film"));
        assert_eq!(self::content(&offline, "film"), expected);
        // An answer that nobody has expected is asked for twice.
        assert_eq!(downloads(&log), [Some(0), Some(10), Some(10), Some(0)]);
        let media = offline.media("film").unwrap();
        assert!(media.file.ends_with("file.mp4") && media.subtitles[0].1.ends_with("subtitles-0.vtt"));
        assert!(!media.file.with_file_name("file.mkv.part").exists());
    }
}

/// The network of a hotel, or something in front of the server that wants a sign-in first.
#[test]
fn a_page_in_place_of_the_server_is_not_a_film() {
    let page = |kind: &str| {
        let body = "<!DOCTYPE html><html>Sign in</html>";
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    };
    let (hotel, _) = fake_server(move |_, _| page("text/html; charset=utf-8"));
    let to_hotel = format!("HTTP/1.1 302 Found\r\nLocation: {hotel}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    for answer in [page("text/html"), page("application/octet-stream"), to_hotel] {
        let root = TempDir::new().unwrap();
        let is_away = Arc::new(AtomicBool::new(false));
        let away = is_away.clone();
        let (base, log) = fake_server(move |line, request| {
            if away.load(Ordering::Relaxed) {
                answer.clone()
            } else if line.contains("/Download ") {
                // The first film loses its connection right before that, and the others have not started.
                away.store(range_of(request) == Some(0), Ordering::Relaxed);
                file(
                    request,
                    FILM,
                    DATE,
                    if range_of(request) == Some(0) { 10 } else { usize::MAX },
                )
            } else {
                facts(line)
            }
        });
        let offline = open(&root, "ann");
        offline.connect(Some(&signed_in(&base)));
        offline.add(vec![wish("film"), wish("second")]).unwrap();
        let tries = |count| downloads(&log).len() >= count;
        wait_for(&offline, "the page", |o| {
            wake(o);
            tries(8)
        });
        assert_eq!(
            [state(&offline, "film"), state(&offline, "second")],
            [State::Waiting; 2]
        );
        let part = offline.shared.dir.join("film/file.mkv.part");
        assert_eq!(fs::read_to_string(part).unwrap(), FILM[..10]);
        is_away.store(false, Ordering::Relaxed);
        wait_for(&offline, "done", |o| {
            wake(o);
            is_done(o, "film")
        });
        assert_eq!(content(&offline, "film"), FILM);
        // Nothing of the first ten bytes was asked for again.
        let log = log.lock().unwrap();
        let of_film = log.iter().filter(|request| request.contains("/film/Download "));
        assert_eq!(of_film.filter(|request| range_of(request) == Some(0)).count(), 1);
    }
}

/// The app can end after every step. Each case is what it leaves on the disk then.
#[test]
fn an_end_at_any_point_leaves_nothing_broken() {
    let whole = FILM.len();
    for (part, is_renamed) in (0..=whole)
        .map(|part| (Some(part), false))
        .chain([(None, false), (None, true)])
    {
        let root = TempDir::new().unwrap();
        let (base, log) = film_server(|request, _| file(request, FILM, DATE, usize::MAX));
        let offline = open(&root, "ann");
        offline.connect(Some(&signed_in(&base)));
        offline.add(vec![wish("film")]).unwrap();
        wait_for(&offline, "done", |o| is_done(o, "film"));
        let dir = offline.shared.dir.join("film");
        drop(offline);
        let mut title: Title = read(&dir.join("title.json")).unwrap();
        title.state = State::Waiting;
        write(&dir.join("title.json"), &title).unwrap();
        if !is_renamed {
            fs::remove_file(dir.join("file.mkv")).unwrap();
        }
        if let Some(part) = part {
            fs::write(dir.join("file.mkv.part"), &FILM[..part]).unwrap();
        }
        // The app has ended while it took a title away.
        let removed = dir.with_file_name("removed");
        fs::create_dir_all(&removed).unwrap();
        fs::write(removed.join("removed.json"), r#"{"file":"file.mkv"}"#).unwrap();
        fs::write(removed.join("file.mkv"), "x").unwrap();
        // And while it began with one.
        let begun = dir.with_file_name("begun");
        fs::create_dir_all(&begun).unwrap();
        let unfinished = [
            dir.join("title.json.7.0.tmp"),
            dir.join("subtitles-0.srt.7.2.tmp"),
            dir.with_file_name("account.json.7.1.tmp"),
            begun.join("title.json.7.3.tmp"),
        ];
        for file in &unfinished {
            fs::write(file, "{").unwrap();
        }
        log.lock().unwrap().clear();

        let offline = open(&root, "ann");
        assert!(!removed.exists() && !begun.exists());
        assert!(!unfinished.iter().any(|file| file.exists()));
        offline.connect(Some(&signed_in(&base)));
        wait_for(&offline, "done again", |o| is_done(o, "film"));
        assert_eq!(content(&offline, "film"), FILM, "{part:?}");
        let expected = match part {
            _ if is_renamed => vec![],
            // The end of it can be garbage after a power cut.
            Some(part) => vec![Some(part.saturating_sub(STRIDE as usize))],
            None => vec![Some(0)],
        };
        assert_eq!(downloads(&log), expected, "{part:?}");
    }
}

/// The end of an unfinished file is not trusted after a start, and it goes only when the server has something in its place.
#[test]
fn a_start_without_the_server_takes_nothing_away() {
    let root = TempDir::new().unwrap();
    let (base, log) = film_server(|request, n| match n {
        0 => file(request, FILM, DATE, 20),
        _ => reply("503 Away", ""),
    });
    let part = root.path().join("downloads/server/ann/film/file.mkv.part");
    for tries in [2, 4, 6] {
        let offline = open(&root, "ann");
        offline.connect(Some(&signed_in(&base)));
        offline.add(vec![wish("film")]).unwrap();
        wait_for(&offline, "a few tries", |o| {
            wake(o);
            downloads(&log).len() >= tries && o.progress().is_none()
        });
        assert_eq!(fs::read_to_string(&part).unwrap(), FILM[..20]);
    }
    assert_eq!(downloads(&log).last(), Some(&Some(20 - STRIDE as usize)));
}

#[test]
fn a_film_without_its_file_says_so() {
    let root = TempDir::new().unwrap();
    let (base, _) = film_server(|request, _| file(request, FILM, DATE, usize::MAX));
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![wish("film")]).unwrap();
    wait_for(&offline, "done", |o| is_done(o, "film"));
    let path = offline.media("film").unwrap().file;
    drop(offline);
    for left in [None, Some("half")] {
        match left {
            None => {
                fs::remove_file(&path).unwrap();
                fs::remove_file(path.with_file_name("subtitles-0.srt")).unwrap();
            }
            Some(text) => fs::write(&path, text).unwrap(),
        }
        let offline = open(&root, "ann");
        let title = offline.title("film").unwrap();
        assert_eq!(title.state, State::Failed);
        assert!(offline.media("film").is_none() && !title.problem.is_empty());
        offline.connect(Some(&signed_in(&base)));
        offline.go_on("film").unwrap();
        wait_for(&offline, "loaded again", |o| is_done(o, "film"));
        assert_eq!(content(&offline, "film"), FILM);
        assert!(offline.media("film").unwrap().subtitles[0].1.is_file());
    }
}

#[test]
fn a_full_disk_stops_the_queue_until_there_is_room() {
    let root = TempDir::new().unwrap();
    let (base, log) = film_server(|request, _| file(request, FILM, DATE, usize::MAX));
    let room = Arc::new(AtomicU64::new(RESERVE + FILM.len() as u64 - 1));
    let free = room.clone();
    let offline = open_with_room(&root, "ann", move || free.load(Ordering::Relaxed));
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![wish("film")]).unwrap();
    wait_for(&offline, "no room", |o| o.waits_for() == WaitsFor::Room);
    assert_eq!(offline.title("film").unwrap().state, State::Waiting);
    assert_eq!(downloads(&log), []);
    room.fetch_add(1, Ordering::Relaxed);
    offline.go_on("film").unwrap();
    wait_for(&offline, "done", |o| is_done(o, "film"));

    offline.set_limit(Some(offline.used() + 10));
    offline.add(vec![wish("second")]).unwrap();
    wait_for(&offline, "the limit", |o| o.waits_for() == WaitsFor::Limit);
    assert!(downloads(&log).len() == 1 && !is_done(&offline, "second"));
    offline.set_limit(None);
    wait_for(&offline, "without a limit", |o| is_done(o, "second"));
}

/// The system can refuse to write although it has said that there is room.
#[cfg(target_os = "linux")]
#[test]
fn a_disk_that_is_full_while_the_film_loads() {
    let root = TempDir::new().unwrap();
    let (base, _) = film_server(|request, _| file(request, FILM, DATE, usize::MAX));
    let offline = open(&root, "ann");
    offline.add(vec![wish("film")]).unwrap();
    let part = offline.shared.dir.join("film/file.mkv.part");
    std::os::unix::fs::symlink("/dev/full", &part).unwrap();
    offline.connect(Some(&signed_in(&base)));
    wait_for(&offline, "no room", |o| o.waits_for() == WaitsFor::Room);
    fs::remove_file(&part).unwrap();
    offline.go_on("film").unwrap();
    wait_for(&offline, "done", |o| is_done(o, "film"));
    assert_eq!(content(&offline, "film"), FILM);
}

#[test]
fn a_title_that_the_server_does_not_have_fails_and_the_next_one_loads() {
    let root = TempDir::new().unwrap();
    let is_gone = Arc::new(AtomicBool::new(true));
    let gone = is_gone.clone();
    let (base, _) = fake_server(move |line, request| {
        if line.contains("/first") && gone.load(Ordering::Relaxed) {
            reply("404 Not Found", "")
        } else if line.contains("/Download ") {
            file(request, FILM, DATE, usize::MAX)
        } else {
            facts(line)
        }
    });
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![wish("first"), wish("second")]).unwrap();
    wait_for(&offline, "the second", |o| is_done(o, "second"));
    let first = offline.title("first").unwrap();
    assert_eq!(
        (first.state, first.problem.as_str()),
        (State::Failed, "The server could not find this item.")
    );
    is_gone.store(false, Ordering::Relaxed);
    offline.go_on("first").unwrap();
    wait_for(&offline, "the first", |o| is_done(o, "first"));
    assert!(offline.title("first").unwrap().problem.is_empty());
}

#[test]
fn every_account_has_its_own_titles() {
    let root = TempDir::new().unwrap();
    let (base, _) = film_server(|request, _| file(request, FILM, DATE, usize::MAX));
    let (ann, bob) = (open(&root, "ann"), open(&root, "bob"));
    ann.connect(Some(&signed_in(&base)));
    bob.connect(Some(&signed_in(&base)));
    ann.add(vec![wish("film")]).unwrap();
    bob.add(vec![wish("film"), wish("other")]).unwrap();
    wait_for(&ann, "done", |o| is_done(o, "film"));
    wait_for(&bob, "done", |o| is_done(o, "film") && is_done(o, "other"));
    ann.set_favorite(&film("film"), true).unwrap();
    assert!(ann.title("other").is_none() && !bob.title("film").unwrap().item.user_data.is_favorite);

    ann.clear().unwrap();
    assert!(!root.path().join("downloads/server/ann").exists());
    let ann = open(&root, "ann");
    assert!(ann.titles().is_empty() && ann.marks().is_empty());
    assert_eq!(content(&bob, "film"), FILM);
    for id in ["", "..", "a/b", "a\\b", "C:", "con", "NUL", "com1", "Lpt9"] {
        assert!(ann.add(vec![wish(id)]).is_err(), "{id}");
    }
    assert!(Offline::open(root.path(), root.path(), "..", "ann").is_err());
}

/// Answers the first request for a file with half of it and then nothing, until the app closes the connection.
/// A conversion has only one sound track, so another one is another file.
#[test]
fn another_sound_track_of_a_conversion_loads_again() {
    let root = TempDir::new().unwrap();
    let offline = open(&root, "ann");
    let quality: Option<Quality> = serde_json::from_value(json!(3)).unwrap();
    let take = |audio, subtitle| {
        let wish = Wish {
            quality,
            audio,
            subtitle,
            ..wish("film")
        };
        offline.add(vec![wish]).unwrap();
        let title = offline.title("film").unwrap();
        (title.audio, title.subtitle)
    };
    assert_eq!(take(Some(1), None), (Some(1), None));
    assert_eq!(take(Some(2), None), (Some(2), None));
    assert_eq!(take(Some(2), Some(4)), (Some(2), Some(4)));
    // Somebody takes the whole show, which has no question for tracks.
    assert_eq!(take(None, None), (Some(2), Some(4)));
}

#[test]
fn a_title_that_loads_can_be_stopped_removed_and_overtaken() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/stable", listener.local_addr().unwrap());
    let (closed, ends) = flume::unbounded();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = [0; 4096];
            let read = stream.read(&mut request).unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..read]).into_owned();
            let line = request.lines().next().unwrap_or_default();
            if line.contains("/slow/Download ") {
                let _ = stream.write_all(file(&request, FILM, DATE, 5).as_bytes());
                let closed = closed.clone();
                thread::spawn(move || {
                    while !matches!(stream.read(&mut [0; 16]), Ok(0) | Err(_)) {}
                    let _ = closed.send(());
                });
            } else if line.contains("/Download ") {
                let _ = stream.write_all(file(&request, FILM, DATE, usize::MAX).as_bytes());
            } else {
                let _ = stream.write_all(facts(line).as_bytes());
            }
        }
    });
    let is_loading = |offline: &Offline| offline.progress().is_some_and(|p| p.id == "slow" && p.loaded >= 5);
    let has_ended = || {
        ends.recv_timeout(Duration::from_secs(20))
            .expect("the connection is closed")
    };
    let root = TempDir::new().unwrap();
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![wish("slow"), wish("a")]).unwrap();
    wait_for(&offline, "loading", is_loading);
    assert_eq!(
        offline.progress().unwrap().percent().map(|p| p as u32),
        Some(500 / FILM.len() as u32)
    );

    offline.stop("slow").unwrap();
    has_ended();
    wait_for(&offline, "the next one", |o| is_done(o, "a"));
    assert_eq!(offline.title("slow").unwrap().state, State::Stopped);

    offline.go_on("slow").unwrap();
    wait_for(&offline, "loading again", is_loading);
    offline.add(vec![wish("b")]).unwrap();
    offline.load_first("b").unwrap();
    has_ended();
    wait_for(&offline, "the one in front", |o| is_done(o, "b"));

    for (allow, reason) in [(true, WaitsFor::Network), (false, WaitsFor::User)] {
        wait_for(&offline, "loading", is_loading);
        let set = |on: bool| {
            if allow {
                offline.allow_network(!on)
            } else {
                offline.stop_all(on)
            }
        };
        set(true);
        has_ended();
        wait_for(&offline, "a reason", |o| {
            o.waits_for() == reason && o.progress().is_none()
        });
        set(false);
    }

    wait_for(&offline, "loading", is_loading);
    offline.remove(&["slow".to_owned()]).unwrap();
    has_ended();
    assert!(offline.title("slow").is_none() && !offline.shared.dir.join("slow/title.json").exists());
    assert_eq!(content(&offline, "b"), FILM);
}

fn converted(id: &str) -> Wish {
    Wish {
        quality: serde_json::from_value(json!(3)).unwrap(),
        audio: Some(1),
        ..wish(id)
    }
}

/// What a server says about a conversion that consists of `count` pieces.
fn conversion(line: &str, run: u64, count: usize) -> String {
    if line.contains("/PlaybackInfo") {
        let source = format!(
            r#"{{"Id":"film","Size":1,"SupportsTranscoding":true,"TranscodingUrl":"/stable/videos/film/master.m3u8?r={run}&api_key={TOKEN}"}}"#
        );
        return reply(
            "200 OK",
            &format!(r#"{{"PlaySessionId":"run{run}","MediaSources":[{source}]}}"#),
        );
    }
    if line.contains("/master.m3u8") {
        return reply("200 OK", "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nmain.m3u8?x=1\n");
    }
    if line.contains("/main.m3u8") {
        let pieces: String = (0..count).map(|n| format!("#EXTINF:3.0,\nhls/{n}.ts?x=1\n")).collect();
        return reply("200 OK", &format!("#EXTM3U\n{pieces}#EXT-X-ENDLIST\n"));
    }
    facts(line)
}

/// The text of a piece, with the size of a part of a transport stream.
fn text_piece(text: &str) -> String {
    format!("{text:.<188}")
}

/// Every piece has the number of the run that has made it.
#[test]
fn a_conversion_goes_on_with_the_piece_that_is_missing() {
    for change in ["nothing", "the lengths", "the size"] {
        let is_other = change != "nothing";
        let root = TempDir::new().unwrap();
        let runs = AtomicU64::new(0);
        let (base, log) = fake_server(move |line, _| {
            if line.contains("/PlaybackInfo") {
                runs.fetch_add(1, Ordering::Relaxed);
            }
            let run = runs.load(Ordering::Relaxed);
            if line.contains("/main.m3u8") {
                let last = if change == "the lengths" && run > 2 {
                    "2.0"
                } else {
                    "1.0"
                };
                let pieces = [0, 1, 2, 3].map(|n| format!("#EXTINF:3.0,\nhls/{n}.ts?x=1\n")).concat();
                return reply(
                    "200 OK",
                    &format!("#EXTM3U\n{pieces}#EXTINF:{last},\nhls/4.ts\n#EXT-X-ENDLIST\n"),
                );
            }
            if let Some((_, name)) = line.split_once("/hls/") {
                let piece = text_piece(&format!("[{} of run {run}]", &name[..1]));
                // The server stops in the middle of the third piece.
                let sent = if run == 2 && name.starts_with('2') {
                    &piece[..6]
                } else {
                    &piece[..]
                };
                let length = sent.len();
                return format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{sent}");
            }
            let answer = conversion(line, run, 5);
            if change == "the size" && run > 2 {
                answer.replace(r#""Size":1"#, r#""Size":2"#)
            } else {
                answer
            }
        });
        let offline = open(&root, "ann");
        offline.connect(Some(&signed_in(&base)));
        offline.add(vec![converted("film")]).unwrap();
        wait_for(&offline, "done", |o| is_done(o, "film"));
        // The first run was for the subtitles. Another list means another file, and then the third one is for them.
        let (before, last) = if is_other { (5, 5) } else { (2, 3) };
        let expected =
            [0, 1, 2, 3, 4].map(|n| text_piece(&format!("[{n} of run {}]", if n < 2 { before } else { last })));
        assert_eq!(content(&offline, "film"), expected.concat());
        let log = log.lock().unwrap();
        let pieces = log
            .iter()
            .filter_map(|request| request.split_once("/hls/")?.1.chars().next());
        let expected = if is_other { "01201234" } else { "0121234" };
        assert_eq!(pieces.collect::<String>(), expected);
        assert!(
            log.iter()
                .any(|request| request.contains("ActiveEncodings") && request.contains(&format!("run{last}")))
        );
        assert!(log.iter().any(|request| request.contains(r#""AudioStreamIndex":1,"#)));
        let notes = fs::read_to_string(offline.shared.dir.join("film/title.json")).unwrap();
        assert!(!notes.contains(TOKEN));
    }
}

/// Two packets of a transport stream, the first one with the time of a picture.
fn piece(time: u64, letter: u8) -> Vec<u8> {
    let [a, b, c, d, e] = [30, 22, 15, 7, 0].map(|bits| (time >> bits) as u8);
    let time = [0x21 | (a & 7) << 1, b, 1 | c << 1, d, 1 | e << 1];
    let mut piece = vec![0x47, 0x41, 0, 0x30, 1, 0, 0, 0, 1, 0xe0, 0, 0, 0x80, 0x80, 5];
    piece.extend(time);
    piece.resize(188, letter);
    piece.extend([0x47, 1, 0, 0x10]);
    piece.resize(376, letter);
    piece
}

#[test]
fn only_pieces_after_the_end_may_repeat_the_video() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/stable", listener.local_addr().unwrap());
    // The times have 33 bits, so the second one is later than the first. The sound is longer than the pictures, and for the
    // fourth piece the server starts again with something from before.
    let pieces = [((1 << 33) - 90_000, b'a'), (100, b'b'), (270_000, b'c'), (90_000, b'd')];
    let pieces = pieces.map(|(time, letter)| piece(time, letter));
    let expected = pieces[..3].concat();
    let has_hole = Arc::new(AtomicBool::new(true));
    let hole = has_hole.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = [0; 8192];
            let read = stream.read(&mut request).unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..read]).into_owned();
            let line = request.lines().next().unwrap_or_default();
            let answer = if let Some((_, name)) = line.split_once("/hls/") {
                let n: usize = name[..1].parse().unwrap();
                // The second one from before, and the third one is right.
                let piece = &pieces[if n == 1 && hole.load(Ordering::Relaxed) { 0 } else { n }];
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    piece.len()
                );
                [head.as_bytes(), piece].concat()
            } else {
                conversion(line, 1, 4).into_bytes()
            };
            let _ = stream.write_all(&answer);
        }
    });
    let root = TempDir::new().unwrap();
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![converted("film")]).unwrap();
    wait_for(&offline, "the hole", |o| {
        o.title("film").unwrap().problem.contains("left out")
    });
    has_hole.store(false, Ordering::Relaxed);
    wake(&offline);
    wait_for(&offline, "done", |o| is_done(o, "film"));
    let content = fs::read(offline.media("film").unwrap().file).unwrap();
    assert_eq!(content.len(), expected.len());
    assert!(content == expected);
}

#[test]
fn a_server_that_always_fails_ends_the_title() {
    let root = TempDir::new().unwrap();
    let status = Arc::new(Mutex::new("400 Bad Request"));
    let said = status.clone();
    let (base, log) = fake_server(move |line, _| {
        if line.contains("/System/") {
            return facts(line);
        }
        reply(*said.lock().unwrap(), "no")
    });
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![wish("film")]).unwrap();
    wait_for(&offline, "failed", |o| state(o, "film") == State::Failed);
    let tries = || {
        let log = log.lock().unwrap();
        log.iter().filter(|request| request.contains("/Items/film?")).count()
    };
    assert_eq!(tries(), 2);
    // Asking for it again starts it again. This error can be over soon.
    *status.lock().unwrap() = "500 Broken";
    offline.add(vec![wish("film")]).unwrap();
    wait_for(&offline, "failed again", |o| {
        wake(o);
        state(o, "film") == State::Failed
    });
    assert_eq!(tries(), 2 + 5);
}

/// A server that starts again, or something in front of it that does not find it.
#[test]
fn no_title_fails_while_the_server_is_away() {
    for status in [
        "404 Not Found",
        "500 Broken",
        "401 Unauthorized",
        "403 Forbidden",
        "301 Moved",
        "522 Timed Out",
    ] {
        let root = TempDir::new().unwrap();
        let is_away = Arc::new(AtomicBool::new(true));
        let away = is_away.clone();
        let (base, log) = fake_server(move |line, request| {
            if away.load(Ordering::Relaxed) {
                reply(status, "").replace("Connection", "Location: http://other.invalid/\r\nConnection")
            } else if line.contains("/Download ") {
                file(request, FILM, DATE, usize::MAX)
            } else {
                facts(line)
            }
        });
        let offline = open(&root, "ann");
        offline.connect(Some(&signed_in(&base)));
        offline.add(vec![wish("first"), wish("second")]).unwrap();
        wait_for(&offline, "many tries", |o| {
            wake(o);
            log.lock().unwrap().len() > 20
        });
        assert_eq!(
            [state(&offline, "first"), state(&offline, "second")],
            [State::Waiting; 2],
            "{status}"
        );
        is_away.store(false, Ordering::Relaxed);
        wait_for(&offline, "done", |o| {
            wake(o);
            is_done(o, "first") && is_done(o, "second")
        });
    }
}

/// The server itself answers, and something in front of it has pages of its own in place of what is missing.
#[test]
fn a_page_from_the_right_server_is_not_a_film_either() {
    let page =
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 14\r\nConnection: close\r\n\r\n<html></html>\n";
    let root = TempDir::new().unwrap();
    let (base, log) = fake_server(move |line, _| {
        if line.contains("/Images/") || line.contains("/Download ") {
            page.to_owned()
        } else {
            facts(line)
        }
    });
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![wish("film")]).unwrap();
    wait_for(&offline, "failed", |o| {
        wake(o);
        state(o, "film") == State::Failed
    });
    assert!(problem(&offline, "film").contains("web page"));
    assert_eq!(downloads(&log).len(), 5);
    assert!(offline.title("film").unwrap().pictures.is_empty());
}

/// The disk with the films is not there on the server, but its list of titles is.
#[test]
fn a_file_that_the_server_cannot_read_gets_a_few_tries() {
    let root = TempDir::new().unwrap();
    let (base, log) = film_server(|_, _| reply("404 Not Found", ""));
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![wish("film")]).unwrap();
    wait_for(&offline, "failed", |o| {
        wake(o);
        state(o, "film") == State::Failed
    });
    assert_eq!(downloads(&log).len(), 5);
    assert_eq!(
        problem(&offline, "film"),
        "The server cannot read the file of this title."
    );
}

/// The tries of one title do not count for another one.
#[test]
fn every_title_has_its_own_tries() {
    let root = TempDir::new().unwrap();
    let asked = AtomicU64::new(0);
    let (base, log) = fake_server(move |line, request| {
        if line.contains("/Items/a?") || line.contains("/Items/b?") && asked.fetch_add(1, Ordering::Relaxed) < 3 {
            reply("500 Broken", "")
        } else if line.contains("/Download ") {
            file(request, FILM, DATE, usize::MAX)
        } else {
            facts(line)
        }
    });
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![wish("a"), wish("b")]).unwrap();
    let tries = || {
        let log = log.lock().unwrap();
        log.iter().filter(|request| request.contains("/Items/a?")).count()
    };
    for n in 1..=4 {
        wait_for(&offline, "a try", |o| tries() >= n && o.progress().is_none());
        if n < 4 {
            wake(&offline);
        }
    }
    offline.load_first("b").unwrap();
    wait_for(&offline, "the other one", |o| {
        wake(o);
        is_done(o, "b")
    });
}

/// A session that has ended is not asked for again and again.
#[test]
fn without_a_valid_session_the_queue_waits_for_another_one() {
    let root = TempDir::new().unwrap();
    let is_valid = Arc::new(AtomicBool::new(false));
    let valid = is_valid.clone();
    let (base, log) = fake_server(move |line, request| {
        if !valid.load(Ordering::Relaxed) && !line.contains("/System/") {
            reply("401 Unauthorized", "")
        } else if line.contains("/Download ") {
            file(request, FILM, DATE, usize::MAX)
        } else {
            facts(line)
        }
    });
    let offline = open(&root, "ann");
    let client = signed_in(&base);
    offline.connect(Some(&client));
    offline.add(vec![wish("film")]).unwrap();
    // Once more after the server itself has answered.
    wait_for(&offline, "refused", |o| o.shared.lock().client.is_none());
    assert!(!problem(&offline, "film").is_empty());
    let asked = log.lock().unwrap().len();
    offline.add(vec![wish("second")]).unwrap();
    offline.shared.lock().waits_for = WaitsFor::Nothing;
    wait_for(&offline, "another look", |o| {
        wake(o);
        o.waits_for() == WaitsFor::Server
    });
    assert_eq!(log.lock().unwrap().len(), asked);
    assert_eq!(
        [state(&offline, "film"), state(&offline, "second")],
        [State::Waiting; 2]
    );
    is_valid.store(true, Ordering::Relaxed);
    offline.connect(Some(&client));
    wait_for(&offline, "done", |o| is_done(o, "film") && is_done(o, "second"));
}

/// The right can go away while a show keeps its next episodes here.
#[test]
fn a_title_that_must_not_be_downloaded_fails() {
    let root = TempDir::new().unwrap();
    let (base, log) =
        fake_server(|line, _| conversion(line, 1, 4).replace(r#""CanDownload":true"#, r#""CanDownload":null"#));
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![wish("film"), converted("other")]).unwrap();
    wait_for(&offline, "failed", |o| {
        state(o, "film") == State::Failed && state(o, "other") == State::Failed
    });
    assert_eq!(problem(&offline, "other"), "Your account may not download this title.");
    assert!(
        !log.lock()
            .unwrap()
            .iter()
            .any(|request| request.contains("PlaybackInfo"))
    );
}

/// A stick that is pulled out.
#[test]
fn without_its_folder_the_queue_stops_and_nothing_fails() {
    let root = TempDir::new().unwrap();
    let (base, log) = film_server(|request, _| file(request, FILM, DATE, usize::MAX));
    let offline = open(&root, "ann");
    offline.add(vec![wish("first"), wish("second")]).unwrap();
    let (folder, away) = (root.path().join("downloads"), root.path().join("away"));
    fs::rename(&folder, &away).unwrap();
    offline.connect(Some(&signed_in(&base)));
    wait_for(&offline, "no folder", |o| o.waits_for() == WaitsFor::Folder);
    // It does not come up again in another place.
    assert!(offline.add(vec![wish("third")]).is_err() && offline.remember(Account::default()).is_err());
    wait_for(&offline, "still no folder", |o| o.waits_for() == WaitsFor::Folder);
    assert!(!folder.exists() && log.lock().unwrap().is_empty());
    assert_eq!(
        [state(&offline, "first"), state(&offline, "second")],
        [State::Waiting; 2]
    );
    fs::rename(&away, &folder).unwrap();
    wake(&offline);
    wait_for(&offline, "done", |o| is_done(o, "first") && is_done(o, "second"));

    // Somebody has deleted the folder of one title, and it is asked for again.
    offline.stop_all(true);
    offline.add(vec![wish("third")]).unwrap();
    fs::remove_dir_all(offline.shared.dir.join("third")).unwrap();
    offline.stop_all(false);
    wait_for(&offline, "the third", |o| is_done(o, "third"));
}

#[test]
fn a_disk_with_a_largest_size_for_files_is_not_full() {
    let gb = |n: u64| n << 30;
    let error = |kind| io::Error::from(kind);
    for (kind, size, free, expected) in [
        (ErrorKind::FileTooLarge, gb(4) - 1, gb(20), true),
        // What Windows says in the same place.
        (ErrorKind::StorageFull, gb(4) - 1, gb(20), true),
        (ErrorKind::StorageFull, gb(4) - 1, gb(1), false),
        // Without room for another name in the folder, for example.
        (ErrorKind::StorageFull, 100, gb(20), false),
        (ErrorKind::PermissionDenied, gb(4), gb(20), false),
    ] {
        assert_eq!(
            transfer::is_too_large(&error(kind), size, Some(free)),
            expected,
            "{kind:?} {size}"
        );
    }
}

/// What a file of the server cannot be, and a server that needs too long for a piece.
#[test]
fn a_conversion_that_the_server_cannot_do_ends() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/stable", listener.local_addr().unwrap());
    let is_slow = Arc::new(AtomicBool::new(false));
    let slow = is_slow.clone();
    let asked = Arc::new(AtomicU64::new(0));
    let pieces = asked.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = [0; 8192];
            let read = stream.read(&mut request).unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..read]).into_owned();
            let line = request.lines().next().unwrap_or_default();
            if !line.contains("/hls/") {
                let _ = stream.write_all(conversion(line, 1, 1).as_bytes());
                continue;
            }
            pieces.fetch_add(1, Ordering::Relaxed);
            if slow.load(Ordering::Relaxed) {
                // Until the app does not wait any more.
                thread::spawn(move || while !matches!(stream.read(&mut [0; 16]), Ok(0) | Err(_)) {});
            } else {
                // ffmpeg has died there. The length is right, but it is not a whole piece.
                let _ = stream.write_all(reply("200 OK", "half a piece").as_bytes());
            }
        }
    });
    let root = TempDir::new().unwrap();
    let setup = Setup {
        free: Box::new(|_| Some(u64::MAX / 2)),
        silence: Duration::from_secs(1),
        stride: STRIDE,
    };
    let offline = open_with(&root, "ann", setup);
    offline.connect(Some(&signed_in(&base)));
    for (kind, text) in [
        (false, "The server has stopped in the middle of the conversion."),
        (true, "The server is too slow for this conversion."),
    ] {
        is_slow.store(kind, Ordering::Relaxed);
        asked.store(0, Ordering::Relaxed);
        offline.add(vec![converted("film")]).unwrap();
        wait_for(&offline, text, |o| {
            if o.progress().is_none() {
                wake(o);
            }
            state(o, "film") == State::Failed
        });
        assert_eq!(problem(&offline, "film"), text);
        assert!(asked.load(Ordering::Relaxed) >= 5);
    }
}

/// Everything in the folder that the store has not made belongs to the user.
#[test]
fn files_of_the_user_stay() {
    let root = TempDir::new().unwrap();
    let (base, _) = film_server(|request, _| file(request, FILM, DATE, usize::MAX));
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![wish("film"), wish("other")]).unwrap();
    wait_for(&offline, "done", |o| is_done(o, "film") && is_done(o, "other"));
    let dir = offline.shared.dir.clone();
    drop(offline);
    let outside = root.path().join("outside");
    let files = [
        dir.join("Backup/holiday.mkv"),
        dir.join("Backup/file.mkv"),
        dir.join("Backup/notes.tmp"),
        dir.join("Backup/a.1.2.tmp"),
        dir.join("film/file.srt"),
        dir.join("film/file.en.srt"),
        dir.join("film/folder.jpg"),
        dir.join("film/seek-x.jpg"),
        dir.join("film/Logo/mine.png"),
        dir.join("other/.DS_Store"),
        dir.join("list.txt"),
        outside.join("title.json"),
        outside.join("title.json.1.2.tmp"),
        outside.join("file.mkv"),
        outside.join("Primary"),
    ];
    for file in &files {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "mine").unwrap();
    }
    fs::create_dir_all(dir.join("Empty")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, dir.join("Films")).unwrap();
    let check = |when: &str| {
        for file in &files {
            assert_eq!(
                fs::read_to_string(file).unwrap_or_default(),
                "mine",
                "{when}: {}",
                file.display()
            );
        }
        assert!(dir.join("Empty").exists(), "{when}");
        #[cfg(unix)]
        assert!(dir.join("Films").is_symlink(), "{when}");
    };

    let offline = open(&root, "ann");
    check("at the start");
    let titles = offline
        .titles()
        .iter()
        .map(|title| title.item.id.clone())
        .collect::<Vec<_>>();
    assert_eq!(titles, ["film", "other"]);
    #[cfg(unix)]
    assert!(offline.add(vec![wish("Films")]).is_err());
    offline.remove(&["film".to_owned()]).unwrap();
    check("after a removal");
    let mut left: Vec<_> = fs::read_dir(dir.join("film"))
        .unwrap()
        .map(|file| file.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(left, ["Logo", "file.en.srt", "file.srt", "folder.jpg", "seek-x.jpg"]);
    // The same title comes again, into the same folder.
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![wish("film")]).unwrap();
    wait_for(&offline, "loaded again", |o| is_done(o, "film"));
    offline.set_favorite(&film("film"), true).unwrap();
    offline.remember(Account::default()).unwrap();
    offline.clear().unwrap();
    check("after signing out");
    assert!(!dir.join("film/file.mkv").exists() && !dir.join("other/file.mkv").exists());
    assert!(!dir.join("account.json").exists() && !dir.join("other/title.json").exists());
}

/// Notes that are broken, and marks that are broken or cannot be read.
#[test]
fn what_cannot_be_read_is_not_lost() {
    let root = TempDir::new().unwrap();
    let (base, _) = film_server(|request, _| file(request, FILM, DATE, usize::MAX));
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![wish("film"), wish("other")]).unwrap();
    wait_for(&offline, "done", |o| is_done(o, "film") && is_done(o, "other"));
    let (dir, marks) = (offline.shared.dir.clone(), offline.shared.marks_file.clone());
    drop(offline);
    for id in ["film", "other"] {
        fs::write(dir.join(id).join("title.json"), "{").unwrap();
        fs::write(dir.join(id).join("file.srt"), "mine").unwrap();
    }
    fs::write(&marks, "{").unwrap();

    let offline = open(&root, "ann");
    assert_eq!([state(&offline, "film"), state(&offline, "other")], [State::Failed; 2]);
    assert!(offline.used() >= 2 * FILM.len() as u64);
    offline.remove(&["film".to_owned()]).unwrap();
    assert!(dir.join("film/file.srt").exists() && !dir.join("film/file.mkv").exists());
    offline.connect(Some(&signed_in(&base)));
    offline.go_on("other").unwrap();
    wait_for(&offline, "loaded again", |o| is_done(o, "other"));
    assert_eq!(content(&offline, "other"), FILM);

    let backup = marks.with_file_name("marks.json.bak");
    assert_eq!(fs::read_to_string(&backup).unwrap(), "{");
    offline.set_favorite(&film("a"), true).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let set = |mode| fs::set_permissions(&marks, fs::Permissions::from_mode(mode)).unwrap();
        let saved = fs::read(&marks).unwrap();
        set(0);
        // Root can read it all the same.
        let is_closed = fs::read(&marks).is_err();
        assert_eq!(offline.set_favorite(&film("b"), true).is_err(), is_closed);
        assert_eq!(offline.marks().len(), 2);
        set(0o600);
        assert!(!is_closed || fs::read(&marks).unwrap() == saved);
        // The one that was not written goes with the next one.
        offline.set_favorite(&film("c"), true).unwrap();
        drop(offline);
        let marks = open(&root, "ann").marks();
        assert_eq!(marks.iter().map(|(id, _)| id.as_str()).collect::<String>(), "abc");
    }
}

#[test]
fn one_title_that_does_not_work_does_not_hold_up_the_others() {
    let root = TempDir::new().unwrap();
    let (base, _) = film_server(|request, _| file(request, FILM, DATE, usize::MAX));
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    assert!(offline.add(vec![wish("a"), wish("b"), wish("..")]).is_err());
    wait_for(&offline, "done", |o| is_done(o, "a") && is_done(o, "b"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = offline.shared.dir.join("a");
        let set = |mode| fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
        set(0o500);
        let result = offline.remove(&["a".to_owned(), "b".to_owned()]);
        set(0o700);
        // Root may do it all the same.
        assert!(result.is_err() || !dir.exists());
        assert!(offline.titles().is_empty() && !offline.shared.dir.join("b").exists());
    }
}

/// While the files of a title change, the pages can still ask for everything.
#[test]
fn nobody_waits_for_the_disk_to_read() {
    let root = TempDir::new().unwrap();
    let offline = open(&root, "ann");
    offline.add(vec![wish("film"), wish("other")]).unwrap();
    let busy = offline.shared.reserve("film");
    let (told, stopped) = flume::bounded(1);
    let other = offline.clone();
    let thread = thread::spawn(move || {
        other.stop("film").unwrap();
        told.send(()).unwrap();
        other.remove(&["film".to_owned()]).unwrap();
    });
    wait_for(&offline, "stopped", |o| state(o, "film") == State::Stopped);
    assert!(stopped.is_empty() && offline.titles().len() == 2 && offline.progress().is_none());
    offline.stop("other").unwrap();
    drop(busy);
    thread.join().unwrap();
    assert!(offline.title("film").is_none() && !offline.shared.dir.join("film").exists());
}

#[test]
fn a_second_window_only_shows_and_plays() {
    let root = TempDir::new().unwrap();
    let (base, log) = film_server(|request, _| file(request, FILM, DATE, usize::MAX));
    let first = open(&root, "ann");
    first.connect(Some(&signed_in(&base)));
    first.add(vec![wish("film")]).unwrap();
    wait_for(&first, "done", |o| is_done(o, "film"));
    first.stop_all(true);
    first.add(vec![wish("next")]).unwrap();
    let unfinished = first.shared.dir.join("film/title.json.7.0.tmp");
    fs::write(&unfinished, "{").unwrap();

    let second = open(&root, "ann");
    second.connect(Some(&signed_in(&base)));
    assert_eq!(second.waits_for(), WaitsFor::OtherWindow);
    assert!(unfinished.exists());
    assert_eq!(content(&second, "film"), FILM);
    let ids = || vec!["film".to_owned()];
    assert!(second.add(vec![wish("third")]).is_err() && second.remove(&ids()).is_err());
    assert!(second.remove_show("show").is_err() && second.go_on("next").is_err());
    assert!(second.clone().clear().is_err());
    let before = fs::read(first.shared.dir.join("film/title.json")).unwrap();
    second
        .shared
        .change("film", |title| title.state = State::Stopped)
        .unwrap();
    assert_eq!(fs::read(first.shared.dir.join("film/title.json")).unwrap(), before);

    // Both keep marks, and none gets lost.
    first.set_favorite(&film("a"), true).unwrap();
    second.set_favorite(&film("b"), true).unwrap();
    first.set_favorite(&film("c"), true).unwrap();
    assert_eq!(first.marks().len(), 3);
    wake(&second);
    assert_eq!(downloads(&log).len(), 1);

    drop(first);
    wait_for(&second, "the place of the first", |o| {
        wake(o);
        is_done(o, "next")
    });
    assert!(is_done(&second, "film") && !unfinished.exists());
    second.add(vec![wish("third")]).unwrap();
    wait_for(&second, "the third", |o| is_done(o, "third"));

    // Another computer that uses the same folder has settings of its own.
    let hold = lock_file(&second.shared.dir.join(LOCK)).unwrap();
    hold.lock().unwrap();
    second.add(vec![wish("fourth")]).unwrap();
    wait_for(&second, "the other computer", |o| {
        o.waits_for() == WaitsFor::OtherWindow
    });
    assert_eq!(downloads(&log).len(), 3);
    drop(hold);
    wait_for(&second, "the fourth", |o| {
        wake(o);
        is_done(o, "fourth")
    });
}

#[test]
fn an_episode_brings_its_show_and_takes_it_away() {
    let root = TempDir::new().unwrap();
    let (base, _) = fake_server(|line, request| {
        let episode = |id: &str| {
            facts(line).replace(
                r#""Type":"Movie""#,
                &format!(r#""Type":"Episode","SeriesId":"show","SeasonId":"{id}""#),
            )
        };
        if line.contains("/Download ") {
            file(request, FILM, DATE, usize::MAX)
        } else if line.contains("/Items/e1?") {
            let answer = episode("s1");
            let body = answer.split_once("\r\n\r\n").unwrap().1;
            reply("200 OK", body)
        } else if line.contains("/Items/e2?") {
            let answer = episode("s2");
            let body = answer.split_once("\r\n\r\n").unwrap().1;
            reply("200 OK", body)
        } else {
            facts(line)
        }
    });
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    offline
        .add_parent(film("list"), vec!["e2".into(), "e1".into()])
        .unwrap();
    offline.add(vec![wish("e1"), wish("e2")]).unwrap();
    wait_for(&offline, "done", |o| is_done(o, "e1") && is_done(o, "e2"));
    let parents = |offline: &Offline| offline.parents().iter().map(|p| p.item.id.clone()).collect::<Vec<_>>();
    assert_eq!(parents(&offline), ["list", "s1", "s2", "show"]);
    assert_eq!(offline.parent("list").unwrap().order, ["e2", "e1"]);
    for id in ["list", "s1", "show"] {
        assert!(offline.file(id, "Primary").is_some(), "{id}");
    }
    offline.remove(&["e1".to_owned()]).unwrap();
    assert_eq!(parents(&offline), ["list", "s2", "show"]);
    offline.remove(&["e2".to_owned()]).unwrap();
    assert!(parents(&offline).is_empty());
}

/// Episodes 1 to 6 of every show. The server says that those in `watched` are, or that one is begun if it ends in "~". A
/// show with "gone" in its name is not there any more.
fn show_server(watched: &Arc<Mutex<Vec<&'static str>>>) -> (String, Arc<Mutex<Vec<String>>>) {
    let watched = watched.clone();
    fake_server(move |line, request| {
        let episode = |show: &str, n: usize| {
            let id = format!("{show}{n}");
            let watched = watched.lock().unwrap();
            let data = if watched.contains(&id.as_str()) {
                r#"{"Played":true,"LastPlayedDate":"2026-12-26T10:00:00.0000000Z"}"#
            } else if watched.contains(&format!("{id}~").as_str()) {
                r#"{"PlaybackPositionTicks":5}"#
            } else {
                "{}"
            };
            format!(
                r#"{{"Id":"{id}","Type":"Episode","SeriesId":"{show}","CanDownload":true,"ParentIndexNumber":1,"UserData":{data},
                "MediaSources":[{{"Id":"{id}","Container":"mkv","Size":{}}}]}}"#,
                FILM.len()
            )
        };
        let id = line.split('/').nth(3).unwrap_or_default();
        let id = id.split(['?', ' ']).next().unwrap_or_default();
        if line.contains("/Download ") {
            file(request, FILM, DATE, usize::MAX)
        } else if id.contains("gone") {
            reply("404 Not Found", "")
        } else if line.contains("/Episodes?") {
            let episodes = [1, 2, 3, 4, 5, 6].map(|n| episode(id, n));
            reply("200 OK", &format!(r#"{{"Items":[{}]}}"#, episodes.join(",")))
        } else if let Some(n) = id.strip_prefix(['x', 'y']).and_then(|n| n.parse().ok()) {
            reply("200 OK", &episode(&id[..1], n))
        } else {
            facts(line)
        }
    })
}

fn ids(offline: &Offline) -> Vec<String> {
    let mut ids: Vec<_> = offline.titles().iter().map(|title| title.item.id.clone()).collect();
    ids.sort();
    ids
}

#[test]
fn a_show_goes_on_after_what_was_watched_anywhere() {
    let root = TempDir::new().unwrap();
    let watched = Arc::new(Mutex::new(vec!["x1"]));
    let (base, _) = show_server(&watched);
    let client = signed_in(&base);
    let offline = open(&root, "ann");
    let show = |id: &str| item(json!({"Id": id, "Type": "Series"}));
    offline.keep(&show("gone"), Some(3), None).unwrap();
    offline.keep(&show("x"), Some(3), None).unwrap();
    offline.refill(&client).unwrap();
    assert_eq!(ids(&offline), ["x2", "x3", "x4"]);
    offline.connect(Some(&client));
    wait_for(&offline, "done", |o| ["x2", "x3", "x4"].iter().all(|id| is_done(o, id)));

    // On the TV.
    watched.lock().unwrap().extend(["x2", "x3", "x4~"]);
    offline.refill(&client).unwrap();
    assert_eq!(ids(&offline), ["x4", "x5", "x6"]);
    let place = |id: &str| offline.title(id).unwrap().item.user_data.playback_position_ticks;
    assert_eq!(place("x4"), 5);
    // Here, and the server does not know it yet. It must not come again.
    offline.set_played(&offline.title("x4").unwrap().item, true).unwrap();
    for _ in 0..3 {
        offline.refill(&client).unwrap();
        assert_eq!(ids(&offline), ["x5", "x6"]);
    }
}

#[test]
fn a_show_that_the_user_removes_does_not_come_back() {
    let root = TempDir::new().unwrap();
    let watched = Arc::new(Mutex::new(vec!["x1"]));
    let (base, _) = show_server(&watched);
    let client = signed_in(&base);
    let offline = open(&root, "ann");
    let show = item(json!({"Id": "x", "Type": "Series"}));
    let all = || client.episodes("x", None).unwrap();
    let chosen = |n: usize| Wish {
        item: all().swap_remove(n - 1),
        ..Default::default()
    };
    offline.keep(&show, Some(2), None).unwrap();
    // The user takes one that he knows already, and the last one.
    offline.add(vec![chosen(1), chosen(6)]).unwrap();
    offline.refill(&client).unwrap();
    assert_eq!(ids(&offline), ["x1", "x2", "x3", "x6"]);
    watched.lock().unwrap().push("x6");
    offline.refill(&client).unwrap();
    assert_eq!(ids(&offline), ["x1", "x2", "x3"]);
    // He sees it again.
    offline.set_played(&offline.title("x1").unwrap().item, true).unwrap();
    offline.refill(&client).unwrap();
    assert_eq!(ids(&offline), ["x2", "x3"]);

    // The last one goes, and the show goes on with the next ones.
    watched.lock().unwrap().clear();
    offline.remove(&ids(&offline)).unwrap();
    assert!(offline.parent("x").is_some());
    offline.refill(&client).unwrap();
    assert_eq!(ids(&offline), ["x2", "x3"]);
    offline.remove_show("x").unwrap();
    offline.refill(&client).unwrap();
    assert!(offline.titles().is_empty() && offline.parents().is_empty());
    assert!(!offline.shared.dir.join("x").exists());
    // An answer of the server that comes after that.
    offline.add_titles(vec![chosen(2)], Some("x")).unwrap();
    assert!(offline.titles().is_empty());

    offline.keep(&show, Some(2), None).unwrap();
    offline.keep(&show, None, None).unwrap();
    assert!(offline.parents().is_empty() && !offline.shared.dir.join("x").exists());
}

#[test]
fn an_episode_comes_without_a_show_that_the_server_does_not_have() {
    let root = TempDir::new().unwrap();
    let (base, _) = fake_server(|line, request| {
        if line.contains("/Items/show?") {
            reply("404 Not Found", "")
        } else if line.contains("/Download ") {
            file(request, FILM, DATE, usize::MAX)
        } else {
            let episode = r#""Type":"Episode","SeriesId":"show""#;
            let answer = facts(line);
            let body = answer.split_once("\r\n\r\n").unwrap().1;
            reply("200 OK", &body.replace(r#""Type":"Movie""#, episode))
        }
    });
    let offline = open(&root, "ann");
    offline.connect(Some(&signed_in(&base)));
    offline.add(vec![wish("e1")]).unwrap();
    wait_for(&offline, "done", |o| is_done(o, "e1"));
    assert!(offline.parents().is_empty());
}

#[test]
fn a_show_keeps_the_next_episodes_here() {
    let episode = |n: i32, season: i32, played: bool| {
        item(json!({"Id": format!("e{n}"), "ParentIndexNumber": season, "UserData": {"Played": played}}))
    };
    let here = |item: &Item| {
        let title = Title {
            item: item.clone(),
            ..Default::default()
        };
        (item.id.clone(), Arc::new(title))
    };
    let ids = |items: &[Item]| items.iter().map(|item| item.id.clone()).collect::<Vec<_>>();
    // A special, then 1 to 6. The second one was watched and the first one never.
    let mut all = vec![episode(0, 0, false)];
    all.extend((1..=6).map(|n| episode(n, 1 + n / 4, n == 2)));
    all[4].location_type = Some("Virtual".into());
    let (add, remove) = refill(&all, &BTreeMap::new(), &BTreeMap::new(), 2);
    assert_eq!((ids(&add), remove), (vec!["e3".into(), "e5".into()], vec![]));

    // The third one is watched on this device, and the server does not know it yet. The second one is here too.
    let marks = [(
        "e3".to_owned(),
        marks::Mark::test(&UserData::default(), 0, true, "2026-12-27T10:00:00Z"),
    )];
    let titles = [here(&all[3]), here(&all[5]), here(&all[2])];
    let (add, remove) = refill(&all, &titles.into(), &marks.into(), 2);
    assert_eq!((ids(&add), remove), (vec!["e6".into()], vec!["e2".into(), "e3".into()]));
}

#[test]
fn marks_from_two_devices() {
    let time = |minute: i64| format!("2026-12-27T10:{minute:02}:00Z");
    let data = |position: i64, played: bool, minute: Option<i64>| UserData {
        playback_position_ticks: position,
        played,
        play_count: 1,
        last_played_date: minute.map(time),
        ..Default::default()
    };
    // The server had position 100 at 10:10. Here the user has watched to 500 at 10:30, by a clock that is 5 minutes slow.
    let mark = |position, played| marks::Mark::test(&data(100, false, Some(10)), position, played, &time(25));
    let ahead = jiff::SignedDuration::from_mins(5);
    let latest = time(59).parse().unwrap();
    let ours = json!({"PlaybackPositionTicks": 500, "Played": false, "PlayCount": 2, "LastPlayedDate": time(30)});
    for (server, expected) in [
        // Nothing has happened there.
        (data(100, false, Some(10)), Some(ours.clone())),
        // Another device was there before us, and after us.
        (data(300, false, Some(29)), Some(ours.clone())),
        (data(300, false, Some(31)), None),
        (data(0, true, Some(31)), None),
        // Somebody has marked it as watched, which leaves no time.
        (data(0, true, Some(10)), None),
        // Watched to the end on another device, before us.
        (data(0, true, Some(20)), Some(ours.clone())),
        // Marked as not watched.
        (data(0, false, None), Some(ours.clone())),
        // Ours has arrived, and its answer was lost.
        (data(500, false, Some(30)), None),
    ] {
        assert_eq!(mark(500, false).settle(&server, ahead, latest), expected, "{server:?}");
    }
    // The title has played from the disk with the server there, which keeps the time of the start.
    let mark_after = marks::Mark::test(&data(100, false, Some(20)), 500, false, &time(25));
    assert_eq!(mark_after.settle(&data(0, true, Some(10)), ahead, latest), None);
    assert_eq!(
        mark_after.settle(&data(100, false, Some(10)), ahead, latest),
        Some(ours.clone())
    );
    let watched = mark(0, true).settle(&data(0, true, Some(10)), ahead, latest).unwrap();
    assert_eq!(
        (&watched["Played"], &watched["LastPlayedDate"]),
        (&json!(true), &json!(time(30)))
    );

    // The clock was years behind or before while the title played, and it is right now.
    let none = jiff::SignedDuration::ZERO;
    for (year, expected) in [("2020", "2026-12-27T10:10:01Z".to_owned()), ("2031", time(59))] {
        let at = time(25).replace("2026", year);
        let mark = marks::Mark::test(&data(100, false, Some(10)), 500, false, &at);
        let change = mark.settle(&data(100, false, Some(10)), none, latest).unwrap();
        assert_eq!(change["LastPlayedDate"], expected, "{year}");
        assert_eq!(
            mark.settle(&data(300, false, Some(59)), none, latest).is_none(),
            year == "2020"
        );
    }
}

#[test]
fn what_was_watched_without_the_server_arrives_there() {
    let root = TempDir::new().unwrap();
    let is_there = Arc::new(AtomicBool::new(false));
    let there = is_there.clone();
    let (base, log) = fake_server(move |line, _| {
        if !there.load(Ordering::Relaxed) {
            return reply("503 Starting", "");
        }
        if line.contains("/System/Info/Public") {
            let now = jiff::Timestamp::now() + jiff::SignedDuration::from_hours(1);
            let date = jiff::fmt::rfc2822::DateTimePrinter::new()
                .timestamp_to_rfc9110_string(&now)
                .unwrap();
            return reply("200 OK", r#"{"Id":"server"}"#).replace("Connection", &format!("Date: {date}\r\nConnection"));
        }
        if line.contains("/UserItems/gone/") {
            return reply("404 Not Found", "");
        }
        let position = if line.starts_with("POST") { 77 } else { 0 };
        reply(
            "200 OK",
            &format!(r#"{{"PlaybackPositionTicks":{position},"PlayCount":3}}"#),
        )
    });
    let client = signed_in(&base);
    let long = |id: &str| {
        let mut item = film(id);
        item.run_time_ticks = Some(10_000_000_000);
        item
    };
    let offline = open(&root, "ann");
    offline
        .add(vec![Wish {
            item: long("film"),
            ..Default::default()
        }])
        .unwrap();
    offline.started(&long("film")).unwrap();
    offline.watched_to(&long("film"), 500.).unwrap();
    offline.set_played(&long("gone"), true).unwrap();
    offline.set_favorite(&long("liked"), true).unwrap();
    assert_eq!(offline.title("film").unwrap().item.resume_position(), 500.);
    assert!(offline.send_marks(&client).is_err());
    drop(offline);

    // The marks are still there after another start, also if the download is not.
    let offline = open(&root, "ann");
    offline.remove(&["film".to_owned()]).unwrap();
    assert_eq!(offline.marks().len(), 3);
    is_there.store(true, Ordering::Relaxed);
    log.lock().unwrap().clear();
    assert_eq!(offline.send_marks(&client), Ok(2));
    assert!(offline.marks().is_empty() && open(&root, "ann").marks().is_empty());
    let log = log.lock().unwrap();
    let sent = |id: &str| {
        let is_it =
            |request: &&String| request.starts_with(&format!("POST /stable/UserItems/{id}/UserData?userId=u1 "));
        let request = log.iter().find(is_it).unwrap_or_else(|| panic!("{id} in {log:?}"));
        serde_json::from_str::<Value>(request.split_once("\r\n\r\n").unwrap().1).unwrap()
    };
    let film = sent("film");
    assert_eq!(
        (&film["PlaybackPositionTicks"], &film["PlayCount"]),
        (&json!(5_000_000_000_i64), &json!(4))
    );
    // By the clock of the server.
    let at: jiff::Timestamp = film["LastPlayedDate"].as_str().unwrap().parse().unwrap();
    let ahead = at.duration_since(jiff::Timestamp::now()).as_secs();
    assert!((3500..3700).contains(&ahead), "{ahead}");
    assert_eq!(sent("liked"), json!({"IsFavorite": true}));
    assert_eq!(offline.send_marks(&client), Ok(0));
}

/// What the server or something in front of it refuses for one title does not hold up the others.
#[test]
fn a_mark_that_is_refused_stays_and_the_others_go() {
    let root = TempDir::new().unwrap();
    let is_there = Arc::new(AtomicBool::new(false));
    let there = is_there.clone();
    let (base, _) = fake_server(move |line, _| {
        let there = there.load(Ordering::Relaxed);
        if line.contains("/System/") {
            // Without the time.
            return facts(line).replace("server", if there { "server" } else { "others" });
        }
        if !there {
            return reply("404 Not Found", "");
        }
        if line.contains("/UserItems/a/") {
            return reply("500 Broken", "");
        }
        reply("200 OK", "{}")
    });
    let client = signed_in(&base);
    let offline = open(&root, "ann");
    for id in ["a", "b", "c"] {
        offline.set_played(&film(id), true).unwrap();
    }
    // Something else says that it does not have them.
    assert!(offline.send_marks(&client).is_err());
    assert_eq!(offline.marks().len(), 3);
    is_there.store(true, Ordering::Relaxed);
    assert!(offline.send_marks(&client).is_err());
    let left = offline.marks();
    assert_eq!(left.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["a"]);
}

/// A proxy whose server is gone says the same about every title.
#[test]
fn a_proxy_without_its_server_is_asked_only_once_for_marks() {
    let root = TempDir::new().unwrap();
    let (base, log) = fake_server(|line, _| {
        if line.contains("/System/") {
            facts(line)
        } else {
            reply("502 Bad Gateway", "")
        }
    });
    let offline = open(&root, "ann");
    for id in ["a", "b", "c"] {
        offline.set_played(&film(id), true).unwrap();
    }
    let error = offline.send_marks(&signed_in(&base)).unwrap_err();
    assert!(error.is_away());
    let log = log.lock().unwrap();
    let asked = log.iter().filter(|request| request.contains("/UserItems/")).count();
    assert_eq!((asked, offline.marks().len()), (1, 3));
}

/// An account that may not change its settings has no right to the usual call.
#[test]
fn a_restricted_account_sends_its_marks_too() {
    let root = TempDir::new().unwrap();
    let (base, log) = fake_server(move |line, _| {
        if line.contains("/UserData?") {
            return reply("403 Forbidden", "");
        }
        if line.contains("/UserPlayedItems/") || line.contains("/UserFavoriteItems/") {
            return reply("200 OK", "{}");
        }
        facts(line)
    });
    let client = signed_in(&base);
    let offline = open(&root, "ann");
    let mut long = film("half");
    long.run_time_ticks = Some(10_000_000_000);
    offline.started(&long).unwrap();
    offline.watched_to(&long, 500.).unwrap();
    offline.set_played(&film("seen"), true).unwrap();
    offline.set_favorite(&film("liked"), true).unwrap();
    assert_eq!(offline.send_marks(&client), Ok(3));
    assert!(offline.marks().is_empty());
    let log = log.lock().unwrap();
    let sent = |start: &str| log.iter().any(|request| request.starts_with(start));
    assert!(sent("POST /stable/UserPlayedItems/seen?") && sent("POST /stable/UserFavoriteItems/liked?"));
    let stopped = log
        .iter()
        .find(|request| request.contains("/Sessions/Playing/Stopped"))
        .unwrap();
    assert!(stopped.contains(r#""ItemId":"half""#) && stopped.contains(r#""PositionTicks":5000000000"#));
    // The server takes no empty one.
    assert!(stopped.contains(r#""RepeatMode":"RepeatNone""#));
}

/// The user goes on while a mark is on its way, and two callers send it at once.
#[test]
fn a_newer_mark_keeps_only_what_is_new() {
    let root = TempDir::new().unwrap();
    let offline = open(&root, "ann");
    offline.started(&film("film")).unwrap();
    let old = offline.marks().remove(0).1;
    offline.started(&film("film")).unwrap();
    let now = UserData {
        play_count: 1,
        last_played_date: Some("2026-12-27T10:00:00Z".into()),
        ..Default::default()
    };
    for _ in 0..2 {
        offline.shared.settled("film", &old, Some(now.clone())).unwrap();
    }
    let newer = offline.marks().remove(0).1;
    let change = newer
        .settle(&now, jiff::SignedDuration::ZERO, jiff::Timestamp::now())
        .unwrap();
    assert_eq!(change["PlayCount"], 2);
}

#[test]
fn a_position_counts_by_the_rules_of_the_server() {
    let root = TempDir::new().unwrap();
    let offline = open(&root, "ann");
    let timed = |kind: &str, media: &str, seconds: i64| {
        let ticks = seconds * 10_000_000;
        item(json!({"Id": "x", "Type": kind, "MediaType": media, "RunTimeTicks": ticks}))
    };
    let film = timed("Movie", "Video", 1000);
    let mut rules = ResumeRules::default();
    let cases = [
        (&film, 40., (0, false)),
        (&film, 60., (60, false)),
        (&film, 890., (890, false)),
        (&film, 910., (0, true)),
        (&timed("Movie", "Video", 200), 100., (0, true)),
        (&timed("AudioBook", "Audio", 3600), 200., (0, false)),
        (&timed("AudioBook", "Audio", 3600), 2000., (2000, false)),
        (&timed("AudioBook", "Audio", 3600), 3400., (0, true)),
        (&timed("Audio", "Audio", 200), 3., (0, true)),
    ];
    let result = |item: &Item, seconds| {
        offline.watched_to(item, seconds).unwrap();
        let mark = offline.marks().remove(0).1;
        (mark.position.unwrap() / 10_000_000, mark.played.unwrap())
    };
    for (item, seconds, expected) in cases {
        assert_eq!(result(item, seconds), expected, "{} at {seconds}", item.kind);
    }
    rules.to = 95.;
    let account = Account {
        rules,
        ..Default::default()
    };
    offline.remember(account).unwrap();
    assert_eq!(result(&film, 910.), (910, false));
    assert_eq!(open(&root, "ann").account().rules, rules);
}
