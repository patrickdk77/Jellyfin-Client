use std::collections::BTreeSet;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::sync::Mutex;
use std::thread;

use serde_json::json;

use super::*;

pub(crate) const TOKEN: &str = "0123secret";
type Log = Arc<Mutex<Vec<String>>>;

pub(crate) fn fake_server(answer: impl Fn(&str, &str) -> String + Send + 'static) -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/stable", listener.local_addr().unwrap());
    let log = Log::default();
    let seen = log.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut data = Vec::new();
            let mut chunk = [0; 4096];
            loop {
                let n = stream.read(&mut chunk).unwrap_or(0);
                data.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&data);
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    if n == 0 { break } else { continue }
                };
                let length = head
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length: ")?
                            .parse::<usize>()
                            .ok()
                    })
                    .unwrap_or(0);
                if n == 0 || body.len() >= length {
                    break;
                }
            }
            let text = String::from_utf8_lossy(&data).into_owned();
            let line = text.lines().next().unwrap_or_default().to_owned();
            seen.lock().unwrap().push(text.clone());
            let answer = answer(&line, &text);
            // The others do not wait for a slow one.
            if answer.contains("\nRate: ") {
                thread::spawn(move || send(&mut stream, &answer));
            } else {
                let _ = send(&mut stream, &answer);
            }
        }
    });
    (base, log)
}

/// "Rate" says how many bits come in a second, "Gap" how many milliseconds nothing comes after "At" percent.
fn send(stream: &mut impl Write, answer: &str) -> std::io::Result<()> {
    let header = |name| {
        let mut lines = answer.lines().take_while(|line| !line.is_empty());
        lines.find_map(|line| line.strip_prefix(name)?.parse::<u64>().ok())
    };
    let (start, mut left) = (std::time::Instant::now(), answer.as_bytes());
    if let Some(gap) = header("Gap: ") {
        let (before, rest) = left.split_at(left.len() / 100 * header("At: ").unwrap_or(90) as usize);
        stream.write_all(before)?;
        thread::sleep(Duration::from_millis(gap));
        left = rest;
    }
    if let Some(rate) = header("Rate: ") {
        while !left.is_empty() {
            thread::sleep(Duration::from_millis(5));
            let due = (rate as f64 / 8. * start.elapsed().as_secs_f64()) as usize;
            let sent = answer.len() - left.len();
            let (now, rest) = left.split_at(due.saturating_sub(sent).min(left.len()));
            stream.write_all(now)?;
            left = rest;
        }
    }
    stream.write_all(left)
}

/// Test data for "Automatic", with one of the headers of `send`.
pub(crate) fn test_data(header: &str) -> String {
    let size = 2 << 20;
    format!(
        "HTTP/1.1 200 OK\r\n{header}\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n{}",
        "x".repeat(size)
    )
}

pub(crate) fn reply(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn redirect(to: &str) -> String {
    format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
}

pub(crate) fn signed_in(base: &str) -> Client {
    let client = Client::new(base, "device").unwrap();
    client.set_session(Some(Session {
        user_id: "u1".into(),
        user_name: "demo".into(),
        token: TOKEN.into(),
    }));
    client
}

#[test]
fn item_collections_use_the_signed_in_user_and_cache_legacy_membership() {
    for legacy in [false, true] {
        let (base, log) = fake_server(move |line, _| {
            assert!(line.contains("userId=u1"));
            if line.contains("/Items/movie/Collections?") && legacy {
                return reply("404 Not Found", "");
            }
            if line.contains("parentId=box") {
                return reply("200 OK", r#"{"Items":[{"Id":"movie"}]}"#);
            }
            assert!(line.contains("/Items/movie/Collections?") || line.contains("includeItemTypes=BoxSet"));
            reply("200 OK", r#"{"Items":[{"Id":"box","Type":"BoxSet"}]}"#)
        });
        let client = signed_in(&base);
        assert_eq!(client.item_collections("movie").unwrap()[0].id, "box");
        if legacy {
            assert!(client.item_collections("other").unwrap().is_empty());
        }
        assert_eq!(log.lock().unwrap().len(), if legacy { 3 } else { 1 });
    }
}

#[test]
fn a_page_goes_on_with_the_collections_that_another_one_has_begun() {
    let stops = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let is_first = stops.clone();
    let (base, base_log) = fake_server(move |line, _| {
        if line.contains("/Collections?") {
            return reply("404 Not Found", "");
        }
        if line.contains("parentId=b&") && is_first.swap(false, std::sync::atomic::Ordering::Relaxed) {
            return reply("500 Internal Server Error", "");
        }
        if line.contains("parentId=") {
            return reply("200 OK", r#"{"Items":[{"Id":"movie"}]}"#);
        }
        reply("200 OK", r#"{"Items":[{"Id":"a"},{"Id":"b"},{"Id":"c"}]}"#)
    });
    let client = signed_in(&base);
    assert!(client.item_collections("movie").is_err());
    let names = client
        .item_collections("movie")
        .unwrap()
        .into_iter()
        .map(|item| item.data.id);
    assert_eq!(names.collect::<Vec<_>>(), ["a", "b", "c"]);
    let log = base_log.lock().unwrap();
    let asked = |text: &str| log.iter().filter(|line| line.contains(text)).count();
    assert_eq!(
        [asked("parentId=a&"), asked("parentId=b&"), asked("parentId=c&")],
        [1, 2, 1]
    );
    assert_eq!(asked("includeItemTypes=BoxSet"), 1);
    drop(log);

    // Somebody changes a collection meanwhile, so what is known about them is wrong.
    stops.store(true, std::sync::atomic::Ordering::Relaxed);
    client.change_collection("a", &["movie".into()], false).unwrap();
    assert!(client.item_collections("movie").is_err());
    client.change_collection("a", &["movie".into()], true).unwrap();
    assert_eq!(client.item_collections("movie").unwrap().len(), 3);
    let log = base_log.lock().unwrap();
    assert_eq!(
        log.iter()
            .filter(|line| line.contains("includeItemTypes=BoxSet"))
            .count(),
        3
    );
}

#[test]
fn filters_and_playlist_edits_use_library_and_entry_ids() {
    let (base, log) = fake_server(|line, _| {
        if line.contains("/Items/Filters?") {
            return reply(
                "200 OK",
                r#"{"Genres":["Drama"],"Years":[2024],"OfficialRatings":["PG"],"Tags":["Anime"]}"#,
            );
        }
        if line.contains("/Items/Filters2?") {
            return reply(
                "200 OK",
                r#"{"AudioLanguages":[{"Name":"Japanese (jpn)","Value":"jpn"}]}"#,
            );
        }
        if line.contains("/Studios?") {
            return reply("200 OK", r#"{"Items":[{"Name":"Toei","Id":"s1"}]}"#);
        }
        if line.contains("/Items?") {
            return reply("200 OK", r#"{"Items":[{"Name":"Rain","ChildCount":31}]}"#);
        }
        reply("204 No Content", "")
    });
    let client = signed_in(&base);
    let filters = client.library_filters("shows", Some("Series")).unwrap();
    let values = filters.each_ref().map(|list| list.first().map_or("", |v| v.0.as_str()));
    assert_eq!(values, ["Drama", "2024", "PG", "Anime", "Toei", "jpn", ""]);
    assert_eq!(filters[5][0].1, "Japanese (jpn)");
    client.move_playlist_entry("list", "entry", 2).unwrap();
    client.remove_from_playlist("list", &["entry".into()]).unwrap();
    assert_eq!(client.playlists().unwrap()[0].child_count, Some(31));
    let requests = log.lock().unwrap();
    assert!(requests[0].contains("parentId=shows"));
    assert!(requests[2].contains("includeItemTypes=Series"));
    assert!(requests[3].starts_with("POST /stable/Playlists/list/Items/entry/Move/2 "));
    assert!(requests[4].starts_with("DELETE /stable/Playlists/list/Items?entryIds=entry "));
    // A server with 1000 playlists needs 20 seconds for the other count.
    assert!(requests[5].contains("ChildCount") && !requests[5].contains("RecursiveItemCount"));
}

#[test]
fn an_empty_playlist_is_no_list_of_songs() {
    let (base, log) = fake_server(|_, _| reply("200 OK", r#"{"Id":"list"}"#));
    let client = signed_in(&base);
    for ids in [vec![], vec!["song".to_owned()]] {
        assert_eq!(client.create_playlist("Rainy", &ids).unwrap(), "list");
    }
    let log = log.lock().unwrap();
    let kinds = log.iter().map(|request| {
        let body = request.split_once("\r\n\r\n").unwrap().1;
        serde_json::from_str::<serde_json::Value>(body).unwrap()["MediaType"].clone()
    });
    // With titles in it the server knows better.
    assert_eq!(kinds.collect::<Vec<_>>(), [json!("Video"), json!(null)]);
}

/// Whether the other end has closed the connection. macOS and Windows can report that as a reset.
pub(crate) fn has_ended(mut stream: impl Read) -> bool {
    match stream.read(&mut [0; 16]) {
        Ok(length) => length == 0,
        Err(e) => matches!(e.kind(), ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted),
    }
}

#[test]
fn closing_a_client_ends_only_its_own_requests() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = signed_in(&format!("http://{}", listener.local_addr().unwrap()));
    let ahead = client.apart();
    assert_eq!(ahead.session(), client.session());
    let ask = |client: &Client| {
        let (client, url) = (client.clone(), format!("{}picture", client.base_url()));
        thread::spawn(move || client.fetch(&url))
    };
    // Without a length only the end of the connection tells where the picture ends.
    let answer = || {
        let mut stream = listener.accept().unwrap().0;
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert!(stream.read(&mut [0; 4096]).unwrap() > 0);
        let head = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nhalf";
        stream.write_all(head).unwrap();
        stream
    };
    let kept = ask(&client);
    let mut kept_stream = answer();
    let closed = ask(&ahead);
    let mut closed_stream = answer();

    ahead.close();
    assert!(has_ended(&mut closed_stream));
    drop(closed_stream);
    assert!(closed.join().unwrap().is_err());
    assert!(ahead.is_closed() && !client.is_closed());
    assert!(ask(&ahead).join().unwrap().is_err());

    kept_stream.write_all(b" and half").unwrap();
    drop(kept_stream);
    assert_eq!(kept.join().unwrap().unwrap(), b"half and half");
}

#[test]
fn collection_edits_and_deletion_send_every_id() {
    let (base, log) = fake_server(|_, _| reply("204 No Content", ""));
    let client = signed_in(&base);
    let ids = ["a".to_owned(), "b".to_owned()];
    client.create_collection("Best of", &ids).unwrap();
    client.change_collection("box", &ids, true).unwrap();
    client.change_collection("box", &ids[..1], false).unwrap();
    client.delete_items(&ids).unwrap();
    let requests = log.lock().unwrap();
    assert!(requests[0].starts_with("POST /stable/Collections?name=Best+of&ids=a%2Cb "));
    assert!(requests[1].starts_with("POST /stable/Collections/box/Items?ids=a%2Cb "));
    assert!(requests[2].starts_with("DELETE /stable/Collections/box/Items?ids=a "));
    assert!(requests[3].starts_with("DELETE /stable/Items?ids=a%2Cb "));
}

#[test]
fn identify_and_refresh_requests() {
    let (base, log) = fake_server(|line, _| {
        if line.contains("/ExternalIdInfos") {
            reply("200 OK", r#"[{"Name":"IMDb","Key":"Imdb","Type":null}]"#)
        } else if line.contains("/RemoteSearch/Movie ") {
            reply("200 OK", r#"[{"Name":"Found","Extra":1}]"#)
        } else {
            reply("204 No Content", "")
        }
    });
    let client = signed_in(&base);
    assert_eq!(client.external_ids("film").unwrap()[0].key, "Imdb");
    let found = client.identify("film", "Movie", json!({"Name": "Fou"})).unwrap();
    client.apply_identity("film", &found[0], true).unwrap();
    client.refresh_item("film", "FullRefresh", false, true, false).unwrap();
    let requests = log.lock().unwrap();
    assert!(requests[1].contains(r#""SearchInfo":{"Name":"Fou"}"#));
    assert!(requests[1].contains(r#""ItemId":"film""#));
    assert!(requests[2].starts_with("POST /stable/Items/RemoteSearch/Apply/film?replaceAllImages=true "));
    assert!(requests[2].contains(r#""Extra":1"#));
    assert!(requests[3].starts_with(
        "POST /stable/Items/film/Refresh?metadataRefreshMode=FullRefresh&imageRefreshMode=FullRefresh&replaceAllMetadata=false&replaceAllImages=true&regenerateTrickplay=false "
    ));
}

#[test]
fn servers_on_the_network() {
    let server = UdpSocket::bind("127.0.0.1:0").unwrap();
    let target = server.local_addr().unwrap().to_string();
    let answers = thread::spawn(move || {
        let mut data = [0; 64];
        let (length, from) = server.recv_from(&mut data).unwrap();
        for answer in [
            r#"{"Address":"http://10.0.0.2:8096","Id":"a","Name":"Attic","EndpointAddress":null}"#,
            r#"{"Address":"http://10.0.0.2:8096","Id":"a","Name":"Attic"}"#,
            r#"{"Address":"","Id":"b","Name":"No address"}"#,
            "not json",
            r#"{"Address":"https://media.lan/jf","Id":"c","Name":"Cellar"}"#,
        ] {
            server.send_to(answer.as_bytes(), from).unwrap();
        }
        data[..length].to_vec()
    });
    let found = find_servers(&target, Duration::from_millis(500)).unwrap();
    assert_eq!(answers.join().unwrap(), b"who is JellyfinServer?");
    let names: Vec<_> = found.iter().map(|server| server.name.as_str()).collect();
    assert_eq!(names, ["Attic", "Cellar"]);
    assert_eq!(found[1].address, "https://media.lan/jf");
}

#[test]
fn forgotten_password() {
    let (base, _) = fake_server(|line, request| {
        if line.contains("/Users/ForgotPassword/Pin") {
            if request.contains(r#"{"Pin":"12-34"}"#) {
                reply("200 OK", r#"{"Success":true,"UsersReset":["demo"]}"#)
            } else {
                reply("404 Not Found", "")
            }
        } else {
            assert!(line.contains("/Users/ForgotPassword"));
            assert!(request.contains(r#"{"EnteredUsername":"demo"}"#));
            reply("200 OK", r#"{"Action":"PinCode","PinFile":"/config/reset.json"}"#)
        }
    });
    let client = Client::new(&base, "device").unwrap();
    let answer = client.forgot_password("demo").unwrap();
    assert_eq!(
        (answer.action.as_str(), answer.pin_file.as_str()),
        ("PinCode", "/config/reset.json")
    );
    assert!(matches!(client.redeem_password_pin("99-99"), Err(Error::NotFound)));
    client.redeem_password_pin("12-34").unwrap();
}

#[test]
fn quick_connect_and_channel_listing() {
    let (base, _) = fake_server(|line, request| {
        let body = if line.contains("/QuickConnect/Initiate") {
            r#"{"Code":"123456","Secret":"pending"}"#
        } else if line.contains("/QuickConnect/Connect?secret=pending") {
            r#"{"Authenticated":true}"#
        } else if line.contains("/Users/AuthenticateWithQuickConnect") {
            assert!(request.contains("pending"));
            r#"{"AccessToken":"mock","User":{"Id":"viewer","Policy":{"EnableLiveTvAccess":true,"SyncPlayAccess":"JoinGroups"}}}"#
        } else if line.contains("/LiveTv/Channels?") {
            assert!(line.contains("userId=viewer"));
            r#"{"Items":[{"Id":"channel","CurrentProgram":{"Name":"News"}}]}"#
        } else {
            assert!(line.contains("/QuickConnect/Authorize?code=123456&userId=viewer"));
            "true"
        };
        reply("200 OK", body)
    });
    let client = Client::new(&base, "device").unwrap();
    let pending = client.quick_connect_start().unwrap();
    assert_eq!(
        client.quick_connect_url(&pending.code),
        format!("{base}/web/#/quickconnect?code=123456")
    );
    assert!(client.quick_connect_poll(&pending.secret).unwrap().authenticated);
    let user = client.quick_connect_login(&pending.secret).unwrap();
    assert!(user.policy.enable_live_tv_access);
    assert_eq!(user.policy.sync_play_access, "JoinGroups");
    assert!(client.quick_connect_approve(&pending.code).unwrap());
    let page = client.live_channels(&ItemsQuery::default()).unwrap();
    assert_eq!(page.items[0].current_program.as_ref().unwrap().name, "News");
}

#[test]
fn profile_changes_use_the_signed_in_user() {
    let (base, log) = fake_server(|_, _| reply("204 No Content", ""));
    let client = signed_in(&base);
    assert!(client.change_password("old", "").is_err());
    assert!(client.set_avatar(b"text").is_err());
    client.change_password("old", "new").unwrap();
    client.set_avatar(b"\x89PNG\r\n\x1a\n").unwrap();
    client.set_item_image("film", "Backdrop", b"\xff\xd8\xff").unwrap();
    let requests = log.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert!(requests[0].starts_with("POST /stable/Users/Password?userId=u1 HTTP"));
    let body: serde_json::Value = serde_json::from_str(requests[0].split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(body, json!({"CurrentPw":"old","NewPw":"new","ResetPassword":false}));
    assert!(requests[1].starts_with("POST /stable/UserImage?userId=u1 HTTP"));
    assert!(requests[1].to_lowercase().contains("content-type: image/png"));
    assert!(requests[1].ends_with("iVBORw0KGgo="));
    assert!(requests[2].starts_with("POST /stable/Items/film/Images/Backdrop HTTP"));
    assert!(requests[2].to_lowercase().contains("content-type: image/jpeg"));
    assert!(requests[2].ends_with("/9j/"));
}

#[test]
fn lyrics_are_uploaded_as_text() {
    let (base, log) = fake_server(|_, _| reply("200 OK", r#"{"Lyrics":[{"Text":"One","Start":10000000}]}"#));
    let lyrics = signed_in(&base)
        .save_lyrics("song", "a b.lrc", b"[00:01.00]One")
        .unwrap();
    assert_eq!(lyrics.lyrics[0].start, Some(10_000_000));
    let requests = log.lock().unwrap();
    assert!(requests[0].starts_with("POST /stable/Audio/song/Lyrics?fileName=a+b.lrc HTTP"));
    assert!(requests[0].to_lowercase().contains("content-type: text/plain"));
    assert!(requests[0].ends_with("[00:01.00]One"));
}

#[test]
fn watched_changes_target_the_selected_item() {
    let (base, log) = fake_server(|line, _| reply("200 OK", &json!({"Played": line.starts_with("POST ")}).to_string()));
    let client = signed_in(&base);
    for id in ["series", "season", "episode"] {
        for (method, played) in [("POST", true), ("DELETE", false)] {
            assert_eq!(client.set_played(id, played).unwrap().played, played);
            assert!(
                log.lock()
                    .unwrap()
                    .last()
                    .unwrap()
                    .starts_with(&format!("{method} /stable/UserPlayedItems/{id}?userId=u1 "))
            );
        }
    }
}

#[test]
fn addresses_are_normalized() {
    let list = |address: &str| {
        address_candidates(address)
            .unwrap()
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        list(" media.example "),
        [
            "https://media.example/",
            "http://media.example:8096/",
            "http://media.example/"
        ]
    );
    assert_eq!(
        list("media.example:8096"),
        ["https://media.example:8096/", "http://media.example:8096/"]
    );
    assert_eq!(list("https://media.example/stable/"), ["https://media.example/stable/"]);
    assert_eq!(
        list("https://media.example/stable/web/index.html#/home"),
        ["https://media.example/stable/"]
    );
    assert_eq!(list("HTTP://media.example:80/jf?x=1"), ["http://media.example/jf/"]);
    assert_eq!(list("[::1]:8096"), ["https://[::1]:8096/", "http://[::1]:8096/"]);
    for bad in [
        "",
        "ftp://media.example",
        "https://",
        "https://user:pw@media.example",
        "not a host",
    ] {
        assert!(
            matches!(address_candidates(bad), Err(Error::InvalidAddress(_))),
            "{bad}"
        );
    }
}

#[test]
fn paths_stay_inside_the_server() {
    let client = signed_in("https://media.example/stable");
    for good in ["Items", "/Items/1?x=../..", "Items/a:b", "Items/%C3%A9"] {
        assert!(
            client
                .resolve(good)
                .unwrap()
                .as_str()
                .starts_with("https://media.example/stable/Items"),
            "{good}"
        );
    }
    for bad in [
        "../admin",
        "Items/../../admin",
        "Items/%2e%2e/%2E%2e/admin",
        "%252e%252e/admin",
        "..%2fadmin",
        "//evil.example/x",
        "/\\evil.example",
        "Items\\..\\x",
        "Items/\n../x",
    ] {
        assert!(matches!(client.resolve(bad), Err(Error::Refused(_))), "{bad}");
    }
    assert_eq!(
        client.resolve("https://evil.example/x").unwrap().as_str(),
        "https://media.example/stable/https://evil.example/x"
    );
}

#[test]
fn owned_urls_need_the_same_origin_and_base() {
    let client = signed_in("https://media.example/stable");
    for (url, owned) in [
        ("https://media.example/stable/x", true),
        ("https://media.example/stablex", false),
        ("https://media.example/other", false),
        ("http://media.example/stable/x", false),
        ("https://media.example:444/stable/x", false),
        ("https://media.example.evil.example/stable/x", false),
        ("https://a@media.example/stable/x", false),
    ] {
        assert_eq!(client.owns(&Url::parse(url).unwrap()), owned, "{url}");
    }
}

#[test]
fn token_is_not_printed() {
    let client = signed_in("https://media.example");
    assert!(!format!("{client:?} {:?}", client.session()).contains(TOKEN));
}

#[test]
fn token_never_follows_a_redirect_to_another_host() {
    let (other, other_log) = fake_server(|_, _| reply("200 OK", "{}"));
    let target = other.clone();
    let (base, log) = fake_server(move |_, _| redirect(&format!("{target}/steal")));
    let client = signed_in(&base);

    assert!(matches!(client.me(), Err(Error::Redirected(_))));
    assert!(matches!(
        client.request("POST", "Items", &[], Some(&json!({}))),
        Err(Error::Redirected(_))
    ));
    assert!(other_log.lock().unwrap().is_empty());

    client.fetch(&format!("{base}/image")).unwrap();
    let stream = client.stream(&format!("{base}/Videos/1/stream")).unwrap();
    assert!(stream.headers.is_empty() && stream.url.starts_with(&other));
    let seen = other_log.lock().unwrap();
    assert!(seen.len() == 2 && seen.iter().all(|r| !r.contains(TOKEN)), "{seen:?}");
    assert!(log.lock().unwrap().iter().all(|r| r.contains(TOKEN)));
}

#[test]
fn redirects_inside_the_server_are_followed_with_the_token() {
    let (base, log) = fake_server(|line, _| {
        if line.contains("/moved") {
            reply("200 OK", r#"{"Id":"u1","Name":null}"#)
        } else {
            redirect("/stable/moved")
        }
    });
    assert_eq!(signed_in(&base).me().unwrap().id, "u1");
    assert_eq!(log.lock().unwrap().iter().filter(|r| r.contains(TOKEN)).count(), 2);
}

#[test]
fn header_names_the_device() {
    let (base, log) = fake_server(|_, _| reply("200 OK", "[]"));
    let client = signed_in(&base);
    let version = env!("CARGO_PKG_VERSION");
    let computer = header_safe(&COMPUTER_NAME);
    for (name, sent) in [
        ("", computer.as_str()),
        (" Büro \"PC\" ", "B%C3%BCro%20%22PC%22"),
        ("  ", &computer),
    ] {
        client.set_device_name(name);
        client.public_users().unwrap();
        let request = log.lock().unwrap().pop().unwrap();
        assert!(request.contains(&format!(
            r#"MediaBrowser Client="Kasafin", Device="{sent}", DeviceId="device", Version="{version}", Token="{TOKEN}""#
        )));
        assert!(request.to_ascii_lowercase().contains("user-agent: kasafin"));
    }
}

#[test]
fn a_download_gives_the_token_only_to_the_own_server() {
    let item = serde_json::from_value(json!({"Id": "film"})).unwrap();
    let (other, other_log) = fake_server(|_, _| reply("200 OK", "x"));
    let (base, _) = fake_server(move |line, _| match line {
        "GET /stable/Items/film/Download HTTP/1.1" => redirect("/stable/moved"),
        "GET /stable/moved HTTP/1.1" => reply("200 OK", "x"),
        _ => redirect(&format!("{other}/bucket")),
    });
    let client = signed_in(&base);
    let (url, ..) = client.download(&item).unwrap();
    assert_eq!(url.as_str(), format!("{base}/moved"));
    let header = client.header_for(&url).unwrap();
    assert!(header.ends_with(&format!("Token=\"{TOKEN}\"")));

    let item = serde_json::from_value(json!({"Id": "elsewhere"})).unwrap();
    let (url, ..) = client.download(&item).unwrap();
    assert!(url.path().ends_with("/bucket") && !url.as_str().contains(TOKEN));
    assert_eq!(client.header_for(&url), None);
    let asked = other_log.lock().unwrap();
    assert!(asked.len() == 1 && !asked[0].contains(TOKEN));
}

#[test]
fn folders_stay_first_and_a_file_says_its_size() {
    let (base, log) = fake_server(|line, _| match line {
        "GET /stable/Items/photo/File HTTP/1.1" => reply("200 OK", &"x".repeat(300)),
        _ => reply("200 OK", "{}"),
    });
    let client = signed_in(&base);
    for (sort, descending) in [("SortName", true), ("IsFolder", false), ("IsFolder", true)] {
        let query = ItemsQuery {
            sort_by: vec![sort.into(), "DateCreated".into()],
            descending,
            ..Default::default()
        };
        client.page("Items", &query).unwrap();
    }
    let orders = [
        "sortOrder=Descending",
        "Ascending%2CAscending",
        "Ascending%2CDescending",
    ];
    for (line, order) in log.lock().unwrap().iter().zip(orders) {
        let line = line.lines().next().unwrap();
        assert!(line.contains(order), "{line}");
    }
    assert_eq!(client.file_size("photo").unwrap(), Some(300));
    assert!(client.file_size("../photo").is_err());
}

#[test]
fn errors_are_told_apart() {
    let (base, _) = fake_server(|line, _| {
        let status = ["401 Unauthorized", "403 Forbidden", "404 Not Found", "500 Broken"]
            .into_iter()
            .find(|status| line.contains(&format!("/{}", &status[..3])))
            .unwrap_or("200 OK");
        reply(status, "went wrong")
    });
    let client = signed_in(&base);
    let error = |path: &str| client.request("GET", path, &[], None).unwrap_err();
    assert_eq!(error("401"), Error::Unauthorized);
    assert_eq!(error("403"), Error::Forbidden);
    assert_eq!(error("404"), Error::NotFound);
    assert_eq!(
        error("500"),
        Error::Server {
            status: 500,
            message: "went wrong".into()
        }
    );
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    assert!(matches!(
        signed_in(&format!("http://{closed}")).me(),
        Err(Error::Unreachable { .. })
    ));
}

/// A proxy, a network that wants a sign-in first and the router of another network all answer in place of the server.
#[test]
fn an_answer_that_is_not_from_the_server_means_that_it_is_away() {
    let page = |line: &str| line.contains("/System/").then(|| reply("200 OK", "<html>"));
    let own = |line: &str| line.contains("/System/").then(|| reply("200 OK", r#"{"Id":"s"}"#));
    let has_lost = |status: &'static str, info: fn(&str) -> Option<String>| {
        let (base, _) = fake_server(move |line, _| info(line).unwrap_or_else(|| reply(status, "<html>")));
        let client = signed_in(&base);
        let error = client.me().unwrap_err();
        // The app can have taken the server for away already.
        client.set_away(true);
        client.has_lost(&error, "s")
    };
    for status in ["502 Bad Gateway", "503 Starting", "504 Timeout", "522 Timed Out"] {
        assert!(has_lost(status, own) && has_lost(status, page), "{status}");
    }
    for status in [
        "200 OK",
        "401 Unauthorized",
        "403 Forbidden",
        "404 Not Found",
        "511 Sign In",
    ] {
        assert!(!has_lost(status, own) && has_lost(status, page), "{status}");
    }
    // One answer took too long, and the server is there.
    let (base, _) = fake_server(move |line, _| own(line).unwrap());
    let late = Error::Unreachable {
        host: "h".into(),
        reason: t(TOO_LATE).into(),
    };
    let client = signed_in(&base);
    assert!(!client.has_lost(&late, "s") && client.has_lost(&late, "other"));
}

#[test]
fn connect_checks_that_it_is_jellyfin() {
    let (base, _) = fake_server(|_, _| reply("200 OK", "<html>"));
    assert!(matches!(Client::connect(&base, "d"), Err(Error::NotJellyfin(_))));
    let (base, log) = fake_server(|_, _| reply("200 OK", r#"{"Id":"s","ServerName":"S","Version":"10.11.0"}"#));
    let (client, info) = Client::connect(&base, "d").unwrap();
    assert_eq!((info.server_name.as_str(), client.base_url().path()), ("S", "/stable/"));
    assert!(!log.lock().unwrap()[0].to_ascii_lowercase().contains("authorization"));
}

#[test]
fn plugin_requests_are_fenced() {
    let (base, log) = fake_server(|_, text| reply("200 OK", &json!({ "Echo": text }).to_string()));
    let client = signed_in(&base);
    let query = [("userId".to_owned(), "{userId}".to_owned())];
    let answer = client
        .request(
            "post",
            "Users/{userId}/Items",
            &query,
            Some(&json!({ "U": "{userId}" })),
        )
        .unwrap();
    assert!(!answer.to_string().contains(TOKEN));
    let request = log.lock().unwrap()[0].clone();
    assert!(request.starts_with("POST /stable/Users/u1/Items?userId=u1 ") && request.ends_with(r#"{"U":"u1"}"#));
    for path in [
        "../x",
        "Auth/Keys",
        "/auth/keys",
        "%41uth/Keys",
        "QuickConnect/Authorize",
        "Users/AuthenticateByName",
        "Users/u1/Password",
        "Users/ForgotPassword",
        "Devices",
    ] {
        assert!(
            matches!(client.request("GET", path, &[], None), Err(Error::Refused(_))),
            "{path}"
        );
    }
    assert!(matches!(
        client.request("TRACE", "Items", &[], None),
        Err(Error::Refused(_))
    ));
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[test]
fn odd_fields_do_not_fail_a_page() {
    let page: ItemsPage = serde_json::from_value(json!({
        "Items": [
            { "Id": "a", "Name": null, "Type": "Movie", "RunTimeTicks": 600000000, "Genres": null, "UserData": null,
              "ProductionYear": "soon", "ImageTags": { "Primary": "t" }, "NewThing": { "x": 1 },
              "CurrentProgram": { "Name": "News" } },
            { "Id": "b", "MediaSources": [{ "Id": "s", "MediaStreams": [{ "Type": "Audio", "Index": 1 }] }] }
        ],
        "TotalRecordCount": null
    }))
    .unwrap();
    let item = &page.items[0];
    assert_eq!(
        (item.duration(), item.production_year, item.name.as_str()),
        (Some(60.0), None, "")
    );
    assert_eq!(item.raw["NewThing"]["x"], 1);
    assert_eq!(item.current_program.as_ref().unwrap().name, "News");
    assert_eq!(page.items[1].media_sources[0].media_streams[0].kind, "Audio");
}

#[test]
fn stream_urls_carry_no_token() {
    let client = signed_in("https://media.example/stable");
    let data = ItemData {
        id: "i".into(),
        ..Default::default()
    };
    let item = Item {
        data,
        ..Default::default()
    };
    let mut source = MediaSource {
        id: "s".into(),
        supports_direct_play: true,
        transcoding_url: Some(format!(
            "/videos/i/master.m3u8?MediaSourceId=s&ApiKey={TOKEN}&api_key={TOKEN}"
        )),
        ..Default::default()
    };
    let direct = client.stream_url(&item, &source, "p").unwrap();
    assert!(
        direct
            .url
            .starts_with("https://media.example/stable/Videos/i/stream?static=true&mediaSourceId=s")
    );
    assert_eq!(direct.method, PlayMethod::DirectPlay);
    source.supports_direct_play = false;
    let transcode = client.stream_url(&item, &source, "p").unwrap();
    assert_eq!(
        transcode.url,
        "https://media.example/stable/videos/i/master.m3u8?MediaSourceId=s"
    );
    assert_eq!(transcode.method, PlayMethod::Transcode);
    source.transcoding_url = None;
    assert!(client.stream_url(&item, &source, "p").is_err());
}

#[test]
fn subtitle_urls_stay_on_the_server() {
    let client = signed_in("https://media.example/stable");
    let stream = |index, url: Option<&str>, external_url| MediaStream {
        index,
        kind: "Subtitle".into(),
        codec: "subrip".into(),
        is_external: true,
        is_external_url: external_url,
        delivery_url: url.map(str::to_owned),
        ..Default::default()
    };
    let source = MediaSource {
        id: "s".into(),
        media_streams: vec![
            stream(1, Some("/Videos/i/s/Subtitles/1/0/Stream.srt?api_key=x"), false),
            stream(2, Some("https://evil.example/a.srt"), true),
            stream(3, None, false),
            MediaStream {
                delivery_method: Some("Encode".into()),
                ..stream(4, None, false)
            },
        ],
        ..Default::default()
    };
    let urls: Vec<_> = client
        .external_subtitles("i", &source)
        .into_iter()
        .map(|s| s.url)
        .collect();
    let expected = [1, 2, 3].map(|n| format!("https://media.example/stable/Videos/i/s/Subtitles/{n}/0/Stream.srt"));
    assert_eq!(urls, expected);
}

#[test]
fn the_player_can_read_every_webvtt_subtitle() {
    let client = signed_in("https://media.example/stable");
    let stream = |index, is_external, has_url: bool| MediaStream {
        index,
        kind: "Subtitle".into(),
        codec: "webvtt".into(),
        is_external,
        delivery_method: Some("External".into()),
        delivery_url: has_url.then(|| format!("/Videos/i/s/Subtitles/{index}/0/Stream.webvtt")),
        ..Default::default()
    };
    let of = |path: &str| MediaStream {
        path: Some(path.into()),
        ..stream(5, true, true)
    };
    let source = MediaSource {
        id: "s".into(),
        media_streams: vec![
            stream(0, true, true),
            stream(1, true, false),
            stream(4, false, true),
            of("/films/a.en.vtt"),
            of("/films/a.mks"),
        ],
        ..Default::default()
    };
    let urls: Vec<_> = client
        .external_subtitles("i", &source)
        .into_iter()
        .map(|s| s.url)
        .collect();
    let expected = [
        "0/0/Stream.vtt",
        "1/0/Stream.vtt",
        "4/0/Stream.srt",
        "5/0/Stream.vtt",
        "5/0/Stream.srt",
    ]
    .map(|end| format!("https://media.example/stable/Videos/i/s/Subtitles/{end}"));
    assert_eq!(urls, expected);
}

#[test]
fn trickplay_tiles_are_cut_from_the_right_sheet() {
    let client = signed_in("https://media.example");
    let info = TrickplayInfo {
        width: 320,
        height: 180,
        tile_width: 10,
        tile_height: 10,
        thumbnail_count: 150,
        interval: 10_000,
        ..Default::default()
    };
    let tile = client.trickplay_tile("i", "s", &info, 1125.0).unwrap();
    assert_eq!((tile.x, tile.y), (640, 180));
    assert_eq!(
        tile.url,
        "https://media.example/Videos/i/Trickplay/320/1.jpg?mediaSourceId=s"
    );
    assert_eq!(client.trickplay_tile("i", "s", &info, 9e9).unwrap().x, 9 * 320);
    assert!(
        client
            .trickplay_tile("i", "s", &TrickplayInfo::default(), 1.0)
            .is_none()
    );
}

#[test]
fn image_urls_have_all_options() {
    let client = signed_in("https://media.example/stable");
    let options = ImageOptions {
        tag: Some("a b".into()),
        index: Some(2),
        fill_width: Some(300),
        quality: Some(90),
        ..Default::default()
    };
    assert_eq!(
        client.image_url("i", ImageKind::Backdrop, &options).unwrap(),
        "https://media.example/stable/Items/i/Images/Backdrop/2?fillWidth=300&quality=90&tag=a+b"
    );
}

#[test]
fn the_relay_adds_the_token_only_for_the_server() {
    let (other, other_log) = fake_server(|_, _| reply("200 OK", "elsewhere"));
    let (base, log) = fake_server(move |line, _| {
        if line.contains("/moved") {
            redirect(&format!("{other}/x"))
        } else {
            reply("206 Partial Content", "bytes")
        }
    });
    let client = signed_in(&base);
    let relay = client.open_relay().unwrap();
    let url = relay.url(&format!("{base}/Videos/1/stream?static=true")).unwrap();
    assert!(!url.contains(TOKEN) && relay.url("https://evil.example/x").is_none());
    let get = |url: &str| {
        let answer = ureq::get(url)
            .header("Range", "bytes=5-")
            .config()
            .http_status_as_error(false)
            .build();
        let mut answer = answer.call().unwrap();
        (answer.status().as_u16(), answer.body_mut().read_to_string().unwrap())
    };
    assert_eq!(get(&url), (206, "bytes".to_owned()));
    let request = log.lock().unwrap()[0].to_ascii_lowercase();
    assert!(request.starts_with("get /stable/videos/1/stream?static=true ") && request.contains("range: bytes=5-"));
    assert!(request.contains(TOKEN));
    assert_eq!(get(&relay.url(&format!("{base}/moved")).unwrap()).1, "elsewhere");
    assert!(!other_log.lock().unwrap()[0].contains(TOKEN));

    let root = &url[..url.find("Videos").unwrap()];
    for bad in [format!("{root}%2e%2e/admin"), url.replacen("/Videos", "x/Videos", 1)] {
        assert_eq!(get(&bad).0, 404, "{bad}");
    }
    assert_eq!(log.lock().unwrap().len(), 2);
    drop(relay);
    assert!(ureq::get(&url).call().is_err());
}

#[test]
#[ignore = "network"]
fn certificates_must_match_the_host() {
    for host in ["wrong.host", "self-signed", "expired"] {
        let client = signed_in(&format!("https://{host}.badssl.com"));
        assert!(matches!(client.public_info(), Err(Error::Unreachable { .. })), "{host}");
    }
}

#[test]
fn guide_and_recording_requests_preserve_server_defaults() {
    let (base, log) = fake_server(|line, _| {
        if line.contains("/Timers/Defaults") {
            return reply("200 OK", r#"{"ProgramId":"p","PrePaddingSeconds":20}"#);
        }
        if line.starts_with("GET /stable/Items/") {
            let planned = match line.split(['/', '?']).nth(3).unwrap() {
                "once" => r#","TimerId":"t","SeriesTimerId":null"#,
                // The server records the series without this one.
                "series" => r#","TimerId":"","SeriesTimerId":"s""#,
                _ => "",
            };
            return reply("200 OK", &format!(r#"{{"Id":"p"{planned}}}"#));
        }
        if line.starts_with("GET") {
            return reply("200 OK", r#"{"Items":[{"Id":"p","ChannelId":"c","TimerId":"t"}]}"#);
        }
        reply("204 No Content", "")
    });
    let client = signed_in(&base);
    // What is planned already is not planned twice.
    client.record_program("once", false).unwrap();
    client.record_program("series", true).unwrap();
    let calls = std::mem::take(&mut *log.lock().unwrap());
    assert_eq!(calls.len(), 2, "{calls:?}");
    for (id, series) in [("once", true), ("series", false)] {
        client.record_program(id, series).unwrap();
        let calls = std::mem::take(&mut *log.lock().unwrap());
        assert!(calls.len() == 3 && calls[2].starts_with("POST "), "{calls:?}");
    }
    let programs = client.live_programs(&["c".into()], "start", "end", "").unwrap();
    assert_eq!(programs[0].raw["TimerId"], "t");
    client.record_program("p", false).unwrap();
    client.record_program("p", true).unwrap();
    client.cancel_recording("t", false).unwrap();
    assert!(client.cancel_recording("../bad", true).is_err());
    client.recordings(60).unwrap();
    assert_eq!(client.recording_schedule(false).unwrap()[0].id, "p");
    assert_eq!(client.recording_schedule(true).unwrap()[0].id, "p");
    client.cancel_recording("series", true).unwrap();
    let mut calls = std::mem::take(&mut *log.lock().unwrap());
    calls.retain(|call| !call.starts_with("GET /stable/Items/"));
    assert!(
        calls[0].contains("channelIds=c")
            && calls[0].contains("minEndDate=start")
            && calls[0].contains("maxStartDate=end")
    );
    assert!(calls[1].contains("Defaults?programId=p"));
    assert!(calls[2].starts_with("POST /stable/LiveTv/Timers ") && calls[2].contains(r#""PrePaddingSeconds":20"#));
    assert!(calls[4].starts_with("POST /stable/LiveTv/SeriesTimers "));
    assert!(calls[5].starts_with("DELETE /stable/LiveTv/Timers/t "));
    assert!(calls[6].contains("startIndex=60"));
    assert!(calls[7].starts_with("GET /stable/LiveTv/Timers "));
    assert!(calls[8].starts_with("GET /stable/LiveTv/SeriesTimers "));
    assert!(calls[9].starts_with("DELETE /stable/LiveTv/SeriesTimers/series "));
}

#[test]
fn admin_actions_recheck_permissions_and_preserve_branding() {
    let (base, log) = fake_server(|line, _| {
        if line.contains("/Users/Me") {
            return reply("200 OK", r#"{"Policy":{"IsAdministrator":true}}"#);
        }
        if line.starts_with("GET /stable/System/Configuration/branding") {
            return reply("200 OK", r#"{"CustomCss":"old","SplashscreenEnabled":true}"#);
        }
        reply("204 No Content", "")
    });
    let client = signed_in(&base);
    let original = client.admin_section("Server Themes").unwrap();
    assert!(client.update_branding(&json!({}), "replaced", "").is_err());
    client.update_branding(&original, "new", "hello").unwrap();
    client.admin_action("Run", "abc", "").unwrap();
    client.admin_action("Stop", "abc", "").unwrap();
    client.admin_action("Disable", "abc", "1.2.3.4").unwrap();
    assert!(client.admin_action("Enable", "abc", "../").is_err());
    let calls = log.lock().unwrap();
    let posts: Vec<_> = calls.iter().filter(|c| !c.starts_with("GET")).collect();
    assert_eq!(posts.len(), 4);
    assert!(posts[0].contains(r#""CustomCss":"new""#) && posts[0].contains(r#""SplashscreenEnabled":true"#));
    assert!(posts[1].starts_with("POST /stable/ScheduledTasks/Running/abc "));
    assert!(posts[2].starts_with("DELETE /stable/ScheduledTasks/Running/abc "));
    assert!(posts[3].starts_with("POST /stable/Plugins/abc/1.2.3.4/Disable "));
    let (base, log) = fake_server(|_, _| reply("200 OK", r#"{"Policy":{"IsAdministrator":false}}"#));
    let client = signed_in(&base);
    assert!(client.admin_section("Sessions").is_err());
    assert!(client.admin_action("Scan libraries", "", "").is_err());
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .all(|line| line.starts_with("GET /stable/Users/Me "))
    );
}

#[test]
fn server_settings_merge_only_edited_fields_and_preserve_other_user_policies() {
    let (base, log) = fake_server(|line, _| {
        if line.starts_with("GET /stable/Users/Me") {
            return reply("200 OK", r#"{"Policy":{"IsAdministrator":true}}"#);
        }
        if line.starts_with("GET /stable/Users ") {
            return reply(
                "200 OK",
                r#"[{"Id":"u2","Policy":{"EnableMediaPlayback":true,"MaxActiveSessions":2}},{"Id":"u3","Policy":{"EnableMediaPlayback":true,"MaxActiveSessions":5}}]"#,
            );
        }
        if line.starts_with("GET /stable/System/Configuration") {
            return reply(
                "200 OK",
                r#"{"ServerName":"Name","Unrelated":42,"TrickplayOptions":{"Interval":10000}}"#,
            );
        }
        reply("204 No Content", "")
    });
    let client = signed_in(&base);
    let original = json!({"ServerName":"Name","Unrelated":0,"TrickplayOptions":{"Interval":10000}});
    client
        .save_admin_settings("General", &original, &json!({"ServerName":"New"}))
        .unwrap();
    client
        .save_admin_settings("Trickplay", &original, &json!({"Interval":15000}))
        .unwrap();
    assert!(
        client
            .save_admin_settings("General", &json!({"ServerName":"Edited"}), &json!({"ServerName":"New"}))
            .is_err()
    );
    assert!(
        client
            .save_admin_settings("Trickplay", &original, &json!({"Interval":"bad"}))
            .is_err()
    );
    let users = client.admin_section("Users").unwrap();
    client
        .save_admin_settings("Users", &users[1], &json!({"EnableMediaPlayback":false}))
        .unwrap();
    client
        .save_admin_settings(
            "Users",
            &users[0],
            &json!({"MaxParentalRating":10,"MaxParentalSubRating":null}),
        )
        .unwrap();
    assert!(
        client
            .save_admin_settings("Users", &users[0], &json!({"MaxParentalRating":"PG"}))
            .is_err()
    );
    let calls = log.lock().unwrap();
    let posts: Vec<_> = calls.iter().filter(|c| c.starts_with("POST")).collect();
    assert_eq!(posts.len(), 4);
    assert!(posts[0].contains(r#""ServerName":"New""#) && posts[0].contains(r#""Unrelated":42"#));
    assert!(posts[1].contains(r#""TrickplayOptions":{"Interval":15000}"#));
    assert!(posts[2].starts_with("POST /stable/Users/u3/Policy ") && posts[2].contains(r#""MaxActiveSessions":5"#));
    assert!(posts[3].starts_with("POST /stable/Users/u2/Policy ") && posts[3].contains(r#""MaxParentalRating":10"#));
}

#[test]
fn manage_server_extensions_backups_and_keys() {
    let (base, log) = fake_server(|line, _| {
        if line.starts_with("GET /stable/Users/Me") {
            return reply("200 OK", r#"{"Policy":{"IsAdministrator":true}}"#);
        }
        if line.starts_with("GET /stable/Repositories") {
            return reply("200 OK", "[]");
        }
        if line.starts_with("GET /stable/Packages") {
            return reply("200 OK", r#"[{"name":"Example Plugin","guid":"abc"}]"#);
        }
        if line.starts_with("GET /stable/ScheduledTasks") {
            return reply("200 OK", r#"[{"Key":"RefreshGuide","Id":"guide"}]"#);
        }
        reply("204 No Content", "")
    });
    let client = signed_in(&base);
    let packages = client.admin_section("Plugin Catalog").unwrap();
    client
        .admin_action(
            "Install",
            packages[0]["guid"].as_str().unwrap(),
            packages[0]["name"].as_str().unwrap(),
        )
        .unwrap();
    assert!(client.admin_action("Install", "abc", "%2E%2E").is_err());
    client
        .save_repositories(
            &json!([]),
            &[json!({"Name":"Example","Url":"https://example.invalid/repo.json","Enabled":true})],
        )
        .unwrap();
    assert!(client.save_repositories(&json!([{}]), &[]).is_err());
    client.create_backup(&json!({"Metadata":true})).unwrap();
    client.admin_action("Create key", "Test client", "").unwrap();
    client.admin_action("Revoke", "test-key", "").unwrap();
    client.admin_action("Refresh guide", "", "").unwrap();
    let calls = log.lock().unwrap();
    let writes: Vec<_> = calls.iter().filter(|c| !c.starts_with("GET")).collect();
    assert_eq!(writes.len(), 6);
    assert!(writes[0].starts_with("POST /stable/Packages/Installed/Example%20Plugin?assemblyGuid=abc "));
    assert!(writes[1].starts_with("POST /stable/Repositories ") && writes[1].contains("repo.json"));
    assert!(writes[2].starts_with("POST /stable/Backup/Create ") && writes[2].contains(r#""Metadata":true"#));
    assert!(writes[3].starts_with("POST /stable/Auth/Keys?app=Test+client "));
    assert!(writes[4].starts_with("DELETE /stable/Auth/Keys/test-key "));
    assert!(writes[5].starts_with("POST /stable/ScheduledTasks/Running/guide "));
}

#[test]
fn server_editors_check_current_values_and_send_typed_bodies() {
    use AdminEditor::*;
    let (base, log) = fake_server(|line, _| {
        if !line.starts_with("GET ") {
            return reply("204 No Content", "");
        }
        let body = match line.split_whitespace().nth(1).unwrap().split('?').next().unwrap() {
            "/stable/Users/Me" => r#"{"Policy":{"IsAdministrator":true}}"#,
            "/stable/Plugins/abc/Configuration" => r#"{"Port":12,"Options":{"Enabled":false}}"#,
            "/stable/Backup" => r#"[{"Path":"archive.zip"}]"#,
            "/stable/Backup/Manifest" => r#"{"Version":"10.11","Path":"archive.zip"}"#,
            "/stable/Devices/Options" => r#"{"CustomName":null}"#,
            "/stable/ScheduledTasks/job" => r#"{"Triggers":[]}"#,
            "/stable/Library/VirtualFolders" => r#"[{"ItemId":"movies","LibraryOptions":{"PathInfos":[]}}]"#,
            "/stable/LiveTv/ListingProviders/Default" => r#"{"EnableAllTuners":true}"#,
            "/stable/System/Configuration/livetv" => {
                r#"{"TunerHosts":[{"Id":"a","Type":"m3u","Url":"http://example.invalid"}],"ListingProviders":[{"Id":"b","Type":"xmltv","Path":"guide.xml"}]}"#
            }
            "/stable/System/Logs/Log" => "entry",
            _ => return reply("404 Not Found", ""),
        };
        reply("200 OK", body)
    });
    let c = signed_in(&base);
    assert_eq!(c.editor_data(&Log("server.log".into())).unwrap(), "entry");
    assert!(c.editor_data(&Backup("unknown.zip".into())).is_err());
    assert!(c.editor_data(&Plugin("../bad".into())).is_err());
    let plugin = Plugin("abc".into());
    let original = c.editor_data(&plugin).unwrap();
    assert!(c.apply_editor(&plugin, &json!({"Port":0}), &original, false).is_err());
    for (editor, key, value) in [
        (plugin, "Port", json!(42)),
        (Backup("archive.zip".into()), "", Value::Null),
        (Device("pc".into()), "CustomName", json!("Office")),
        (Task("job".into()), "Triggers", json!([{"Type":"StartupTrigger"}])),
        (Library("movies".into()), "EnableRealtimeMonitor", json!(true)),
        (Tuner(String::new()), "Url", json!("channels.m3u")),
        (Provider(String::new()), "Path", json!("guide.xml")),
        (Tuner("a".into()), "", Value::Null),
        (Provider("b".into()), "", Value::Null),
    ] {
        let old = c.editor_data(&editor).unwrap();
        let mut new = old.clone();
        if !key.is_empty() {
            new[key] = value;
        }
        c.apply_editor(&editor, &old, &new, key.is_empty() && !matches!(editor, Backup(_)))
            .unwrap();
    }
    let calls = log.lock().unwrap();
    let writes: Vec<_> = calls.iter().filter(|c| !c.starts_with("GET")).collect();
    assert_eq!(writes.len(), 9);
    assert!(writes[0].contains(r#""Options":{"Enabled":false}"#) && writes[0].contains(r#""Port":42"#));
    assert!(
        writes[1].starts_with("POST /stable/Backup/Restore ")
            && writes[1].contains(r#""ArchiveFileName":"archive.zip""#)
    );
    assert!(writes[2].starts_with("POST /stable/Devices/Options?id=pc "));
    assert!(
        writes[3].starts_with("POST /stable/ScheduledTasks/job/Triggers ")
            && writes[3].ends_with(r#"[{"Type":"StartupTrigger"}]"#)
    );
    let library: Value = serde_json::from_str(writes[4].split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(
        library,
        json!({"Id":"movies","LibraryOptions":{"EnableRealtimeMonitor":true,"PathInfos":[]}})
    );
    assert!(writes[5].starts_with("POST /stable/LiveTv/TunerHosts ") && writes[5].contains("channels.m3u"));
    assert!(writes[6].starts_with("POST /stable/LiveTv/ListingProviders ") && writes[6].contains("guide.xml"));
    assert!(writes[7].starts_with("DELETE /stable/LiveTv/TunerHosts?id=a "));
    assert!(writes[8].starts_with("DELETE /stable/LiveTv/ListingProviders?id=b "));
}

#[test]
fn a_folder_that_leaves_the_options_leaves_the_library() {
    let (base, log) = fake_server(|line, _| {
        if !line.starts_with("GET ") {
            return reply("204 No Content", "");
        }
        let body = if line.starts_with("GET /stable/Users/Me ") {
            r#"{"Policy":{"IsAdministrator":true}}"#
        } else {
            r#"[{"Name":"Films","ItemId":"a","LibraryOptions":{"PathInfos":[{"Path":"/one"},{"Path":"/two, b"}]}}]"#
        };
        reply("200 OK", body)
    });
    let c = signed_in(&base);
    let editor = AdminEditor::Library("a".into());
    let original = c.editor_data(&editor).unwrap();
    let edited = json!({"PathInfos":[{"Path":"/one"},{"Path":"/new"}]});
    assert_eq!(editor.folders_gone(&original, &edited), ["/two, b"]);
    c.apply_editor(&editor, &original, &edited, false).unwrap();
    let calls = log.lock().unwrap();
    let writes: Vec<_> = calls.iter().filter(|c| !c.starts_with("GET")).collect();
    assert_eq!(writes.len(), 3);
    assert!(writes[0].starts_with("POST /stable/Environment/ValidatePath ") && writes[0].contains("/new"));
    // The folder is still in the options, so nothing is lost if the last request does not reach the server.
    assert!(writes[1].starts_with("POST /stable/Library/VirtualFolders/LibraryOptions "));
    assert!(writes[1].contains("/new") && writes[1].contains("/two, b"));
    assert!(writes[2].starts_with("DELETE /stable/Library/VirtualFolders/Paths?name=Films&path=%2Ftwo%2C+b "));
}

#[test]
fn a_folder_that_the_server_does_not_have_changes_nothing() {
    let (base, log) = fake_server(|line, _| {
        if line.starts_with("POST /stable/Environment/ValidatePath ") {
            return reply("404 Not Found", "");
        }
        if !line.starts_with("GET ") {
            return reply("204 No Content", "");
        }
        let body = if line.starts_with("GET /stable/Users/Me ") {
            r#"{"Policy":{"IsAdministrator":true}}"#
        } else {
            r#"[{"Name":"Films","ItemId":"a","LibraryOptions":{"PathInfos":[{"Path":"/media/films"}]}}]"#
        };
        reply("200 OK", body)
    });
    let c = signed_in(&base);
    let editor = AdminEditor::Library("a".into());
    let original = c.editor_data(&editor).unwrap();
    let edited = json!({"PathInfos":[{"Path":"/media/film"}]});
    let error = c.apply_editor(&editor, &original, &edited, false).unwrap_err();
    assert_eq!(error, Error::Refused("The server has no folder /media/film".into()));
    let calls = log.lock().unwrap();
    assert_eq!(calls.iter().filter(|c| !c.starts_with("GET")).count(), 1);
}

#[test]
fn an_administrator_renames_a_user_and_sets_the_password() {
    let (base, log) = fake_server(|line, _| {
        if !line.starts_with("GET ") {
            return reply("204 No Content", "");
        }
        let body = match line.split_whitespace().nth(1).unwrap() {
            "/stable/Users/Me" => r#"{"Policy":{"IsAdministrator":true}}"#,
            "/stable/Users/u2" => r#"{"Id":"u2","Name":"Ada","Configuration":{"PlayDefaultAudioTrack":true}}"#,
            _ => r#"[{"Id":"u2","Name":"Ada","Policy":{"IsHidden":false}}]"#,
        };
        reply("200 OK", body)
    });
    let c = signed_in(&base);
    let user = json!({"Id":"u2","Name":"Ada","Policy":{"IsHidden":false}});
    c.save_user(&user, "Lee", &json!({})).unwrap();
    c.save_user(&user, "Ada", &json!({"IsHidden":true})).unwrap();
    // Nothing has changed.
    assert!(c.save_user(&user, "Ada", &json!({})).is_err());
    c.set_password("u2", "new").unwrap();
    assert!(c.set_password("u2", "").is_err());
    let calls = log.lock().unwrap();
    let writes: Vec<_> = calls.iter().filter(|c| !c.starts_with("GET")).collect();
    assert_eq!(writes.len(), 3);
    assert!(writes[0].starts_with("POST /stable/Users?userId=u2 ") && writes[0].contains(r#""Name":"Lee""#));
    // The server takes the settings of the user from the same body.
    assert!(writes[0].contains(r#""PlayDefaultAudioTrack":true"#));
    assert!(writes[1].starts_with("POST /stable/Users/u2/Policy ") && writes[1].contains(r#""IsHidden":true"#));
    assert!(writes[2].starts_with("POST /stable/Users/Password?userId=u2 ") && writes[2].contains(r#""NewPw":"new""#));
}

#[test]
fn restore_fails_after_admin_access_is_revoked() {
    let (base, log) = fake_server(|_, _| reply("200 OK", r#"{"Policy":{"IsAdministrator":false}}"#));
    let c = signed_in(&base);
    assert!(matches!(
        c.apply_editor(&AdminEditor::Backup("a.zip".into()), &json!({}), &json!({}), false),
        Err(Error::Unauthorized)
    ));
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[test]
fn native_account_library_and_server_actions_use_admin_routes() {
    use AdminEditor::*;
    let (base, log) = fake_server(|line, _| {
        if line.starts_with("GET /stable/Users/Me ") {
            return reply("200 OK", r#"{"Policy":{"IsAdministrator":true}}"#);
        }
        reply("204 No Content", "")
    });
    let c = signed_in(&base);
    for (editor, body) in [
        (NewUser, json!({"Name":"guest","Password":"fixture"})),
        (NewLibrary, json!({"Name":"Movies","Type":"movies","Path":"/media/a,b"})),
        (RenameLibrary("Movies".into()), json!({"Name":"Films"})),
    ] {
        let original = c.editor_data(&editor).unwrap();
        c.apply_editor(&editor, &original, &body, false).unwrap();
    }
    assert!(c.admin_action("Delete user", "u1", "").is_err());
    for (action, id, version) in [
        ("Delete user", "u2", ""),
        ("Uninstall", "abc", "1.0.0"),
        ("Remove library", "Films", ""),
        ("Forget device", "pc", ""),
        ("Restart server", "", ""),
        ("Shut down server", "", ""),
    ] {
        c.admin_action(action, id, version).unwrap();
    }
    let calls = log.lock().unwrap();
    let writes: Vec<_> = calls.iter().filter(|c| !c.starts_with("GET")).collect();
    assert_eq!(writes.len(), 9);
    assert!(writes[0].starts_with("POST /stable/Users/New ") && writes[0].contains(r#""Name":"guest""#));
    assert!(
        writes[1].starts_with("POST /stable/Library/VirtualFolders?name=Movies") && writes[1].contains("/media/a,b")
    );
    assert!(writes[2].starts_with("POST /stable/Library/VirtualFolders/Name?name=Movies&newName=Films "));
    assert!(writes[3].starts_with("DELETE /stable/Users/u2 "));
    assert!(writes[4].starts_with("DELETE /stable/Plugins/abc/1.0.0 "));
    assert!(writes[5].starts_with("DELETE /stable/Library/VirtualFolders?name=Films "));
    assert!(writes[6].starts_with("DELETE /stable/Devices?id=pc "));
    assert!(writes[7].starts_with("POST /stable/System/Restart "));
    assert!(writes[8].starts_with("POST /stable/System/Shutdown "));
}

#[test]
fn asks_for_the_sessions_of_this_device() {
    let (base, log) = fake_server(|_, _| {
        reply(
            "200 OK",
            &json!([{ "PlayState": { "MediaSourceId": "s" }, "TranscodingInfo": null }]).to_string(),
        )
    });
    let sessions = signed_in(&base).sessions().unwrap();
    assert_eq!(sessions[0].play_state.media_source_id.as_deref(), Some("s"));
    assert!(sessions[0].transcoding_info.is_none());
    assert!(log.lock().unwrap()[0].starts_with("GET /stable/Sessions?deviceId=device "));
}

#[test]
fn only_a_step_removes_subtitle_files() {
    let subtitles = |max_bitrate, is_converted| {
        device_profile(max_bitrate, is_converted, &BTreeSet::new())["SubtitleProfiles"].clone()
    };
    assert_eq!(subtitles(Some(10_000_000), false), subtitles(None, false));
    assert_ne!(subtitles(Some(10_000_000), true), subtitles(None, false));
}
