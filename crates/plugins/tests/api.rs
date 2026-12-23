mod common;

use std::{
    collections::BTreeMap,
    fs, thread,
    time::{Duration, Instant},
};

use common::Fixture;
use jfc_plugins::*;
use serde_json::{Value, json};

const TRY: &str = r#"
const attempt = async (name: string, fn: () => unknown) => {
    try { jf.log(name, "ok", await fn()); } catch (error) { jf.log(name, "failed", error.message); }
};
"#;

fn session() -> Session {
    Session {
        user: Some(User {
            id: "u1".into(),
            name: "Ann".into(),
            is_admin: false,
        }),
        server: Some(Server {
            id: "s1".into(),
            name: "Home".into(),
            version: "10.10.0".into(),
            url: "http://media.local:8096/jf/".into(),
        }),
    }
}

#[test]
fn library_api() {
    let f = Fixture::new();
    f.engine.set_session(session());
    f.start(
        "a",
        &["library", "library:write"],
        &format!(
            r#"{TRY}
            await attempt("get", async () => (await jf.api.get("/Users/{{userId}}/Items", {{ query: {{ Limit: 5, x: undefined, Ids: ["a", "b"] }} }})).path);
            await attempt("post", async () => (await jf.api.post("Items/1", {{ body: {{ a: 1 }} }})).path);
            await attempt("delete", async () => (await jf.api.delete("Items/1")).path);
            await attempt("missing", () => jf.api.get("missing"));
            await attempt("secret", async () => JSON.stringify(await jf.api.get("secret")));
            await attempt("image", () => jf.api.imageUrl("i 1", "Primary", {{ maxWidth: 300 }}));
            await attempt("user", () => `${{jf.user.name}} ${{jf.server.name}}`);
            for (const path of ["../x", "a/%2e%2e/b", "a/%2E./b", "a/%252e%252e/b", "//evil", "/\\evil", "https://evil.com/x", "a%2f..%2fb", "a/./b"])
                await attempt("path", () => jf.api.get(path));
            await attempt("key", () => jf.api.get("Items", {{ query: {{ api_key: "x" }} }}));
            "#
        ),
    );
    assert!(f.log("a").starts_with("get ok"));
    assert!(f.log("a").starts_with("post ok"));
    assert!(f.log("a").starts_with("delete ok"));
    assert_eq!(f.log("a"), "missing failed Not found");
    let secret = f.log("a");
    assert!(
        secret.starts_with("secret ok") && !secret.contains("hunter2"),
        "{secret}"
    );
    assert_eq!(
        f.log("a"),
        "image ok http://media.local:8096/jf/Items/i%201/Images/Primary?maxWidth=300"
    );
    assert_eq!(f.log("a"), "user ok Ann Home");
    for _ in 0..9 {
        let line = f.log("a");
        assert!(line.starts_with("path failed"), "{line}");
    }
    assert!(f.log("a").starts_with("key failed"));

    let requests = f.host.requests.lock().unwrap();
    assert_eq!(requests.len(), 5);
    let HostRequest::Api(get) = &requests[0] else { panic!() };
    assert!(get.path.contains("{userId}"));
    assert_eq!(get.query, [("Limit".into(), "5".into()), ("Ids".into(), "a,b".into())]);
    assert!(
        matches!(&requests[1], HostRequest::Api(post) if post.method == Method::Post && post.body == Some(json!({ "a": 1 })))
    );
}

#[test]
fn permissions_are_checked_before_the_host() {
    let f = Fixture::new();
    let calls = [
        ("library", r#"jf.api.get("Items")"#),
        ("library:write", r#"jf.api.post("Items")"#),
        ("library:write", r#"jf.api.delete("Items/1")"#),
        ("library", r#"jf.data.filter("home.resume", x => x)"#),
        ("library", r#"jf.on("item.view", () => {})"#),
        ("library", r#"jf.on("playback.start", () => {})"#),
        ("library", r#"jf.player.state"#),
        ("library", r#"jf.player.queue()"#),
        ("player", r#"jf.player.pause()"#),
        ("player", r#"jf.player.setSkipSegments([])"#),
        ("ui", r#"jf.ui.toast("x")"#),
        ("ui", r#"jf.ui.navigate("home")"#),
        ("ui", r#"jf.ui.dialog({ title: "x" })"#),
        ("ui", r#"jf.ui.insert("a", "before", { tag: "p" })"#),
        ("ui", r#"jf.ui.decorate("a", () => null)"#),
        ("ui", r#"jf.ui.hide("a")"#),
        ("ui", r#"jf.ui.overlay({ effect: "snow" })"#),
        ("ui", r#"jf.keys.bind("a", "A", () => {})"#),
        ("styles", r#"jf.styles.add("a{}")"#),
        ("notifications", r#"jf.notify("x")"#),
        ("discord", r#"jf.discord.setActivity(null, "123456789012345678")"#),
        ("net:", r#"jf.http.fetch("https://example.com/x")"#),
    ];
    let code: String = calls
        .iter()
        .map(|(_, call)| format!("await attempt('x', () => {call});\n"))
        .collect();
    f.start("none", &[], &format!("{TRY}{code}"));
    for (permission, call) in calls {
        let line = f.log("none");
        assert!(
            line.starts_with("x failed") && line.contains(&format!("\"{permission}")),
            "{call}: {line}"
        );
    }
    assert!(f.host.requests.lock().unwrap().is_empty());
    assert!(f.host.commands.lock().unwrap().is_empty());
}

#[test]
fn http_rules() {
    let f = Fixture::new();
    f.start(
        "net",
        &["net:api.example.com", "net:*.cdn.org", "net:http://127.0.0.1:9000"],
        &format!(
            r#"{TRY}
            await attempt("json", async () => {{
                const r = await jf.http.fetch("https://api.example.com/x", {{ method: "post", headers: {{ A: "b" }}, body: {{ q: 1 }} }});
                return [r.status, r.ok, r.headers.get("X-TEST"), (await r.json()).rating].join();
            }});
            await attempt("sub", async () => (await jf.http.fetch("https://a.b.cdn.org/x")).status);
            await attempt("local", async () => (await jf.http.fetch("http://127.0.0.1:9000/")).status);
            await attempt("large", () => jf.http.fetch("https://api.example.com/large"));
            for (const url of ["http://api.example.com/", "https://cdn.org/", "https://evilcdn.org/", "https://api.example.com.evil.com/",
                "https://api.example.com@evil.com/", "https://api.example.com:444/", "http://127.0.0.1/", "https://[::1]/", "https://2130706433/", "file:///c:/x"])
                await attempt("deny", () => jf.http.fetch(url));
            await attempt("header", () => jf.http.fetch("https://api.example.com/", {{ headers: {{ Host: "x" }} }}));
            await attempt("inject", () => jf.http.fetch("https://api.example.com/", {{ headers: {{ X: "a\r\nB: c" }} }}));
            "#
        ),
    );
    assert_eq!(f.log("net"), "json ok 201,true,yes,8.5");
    assert_eq!(f.log("net"), "sub ok 201");
    assert_eq!(f.log("net"), "local ok 201");
    assert_eq!(f.log("net"), "large failed The response is larger than 4 MiB");
    for _ in 0..10 {
        let line = f.log("net");
        assert!(line.starts_with("deny failed"), "{line}");
    }
    assert!(f.log("net").starts_with("header failed"));
    assert!(f.log("net").starts_with("inject failed"));
    let requests = f.host.requests.lock().unwrap();
    assert_eq!(requests.len(), 4);
    let HostRequest::Http(first) = &requests[0] else {
        panic!()
    };
    assert!(
        first
            .headers
            .contains(&("Content-Type".into(), "application/json".into()))
    );
    assert!(first.allows("https://api.example.com/redirected") && !first.allows("https://evil.com/"));
}

#[test]
fn player_and_events() {
    let f = Fixture::new();
    f.start(
        "p",
        &["player", "notifications", "discord"],
        r#"
        jf.on("playback.start", ({ item, mediaSource }) => jf.log("start", item.Name, mediaSource.Id, jf.player.state.playing));
        jf.on("playback.progress", e => jf.log("progress", e.positionMs, jf.player.state.positionMs));
        jf.on("playback.stop", e => jf.log("stop", e.completed));
        const off = jf.on("window.focus", () => { jf.log("focus"); off(); });
        jf.on("window.blur", () => jf.log("blur"));
        const p = jf.player;
        p.play("i1", { startMs: 1000.4, queue: ["i2"], audioTrack: 2 });
        p.pause(); p.resume(); p.toggle(); p.stop(); p.next(); p.previous(); p.seek(-5); p.seekBy(-1000);
        p.setVolume(50); p.setRate(1.5); p.setAudioTrack(1); p.setSubtitleTrack(null);
        p.setProperty("sub-scale", 1.2); p.setProperty("video-aspect", "16:9");
        p.setSkipSegments([{ startMs: 1, endMs: 5, type: "intro", label: "Skip", auto: true }]);
        jf.notify("Hi", "there");
        jf.discord.setActivity({ details: "Watching" }, "123456789012345678");
        for (const bad of [() => p.setProperty("vo", "null"), () => p.setVolume(500), () => p.seek(NaN), () => p.setSkipSegments([{ startMs: 5, endMs: 1 }])])
            try { bad(); jf.log("allowed"); } catch { jf.log("denied"); }
        jf.log("queue", (await p.queue())[0].Id);
        "#,
    );
    for _ in 0..4 {
        assert_eq!(f.log("p"), "denied");
    }
    assert_eq!(f.log("p"), "queue q1");
    let commands = f.host.commands.lock().unwrap().clone();
    assert_eq!(commands.len(), 18, "{commands:#?}");
    let HostCommand::Player {
        command:
            PlayerCommand::Play {
                item_id,
                start_ms,
                queue,
                ..
            },
    } = &commands[0]
    else {
        panic!()
    };
    assert_eq!((item_id.as_str(), *start_ms, queue.len()), ("i1", Some(1000), 1));
    assert!(commands.contains(&HostCommand::Player {
        command: PlayerCommand::Seek { ms: 0 }
    }));

    f.engine.post(Event::PlaybackStart {
        item: json!({ "Name": "Film" }),
        media_source: json!({ "Id": "m" }),
    });
    assert_eq!(f.log("p"), "start Film m true");
    let started = Instant::now();
    for position_ms in 1..=500 {
        f.engine.post(Event::PlaybackProgress {
            position_ms,
            duration_ms: 9000,
            paused: false,
        });
        thread::sleep(Duration::from_millis(1));
    }
    let mut updates = 1;
    while f.log("p") != "progress 500 500" {
        updates += 1;
    }
    assert!(updates <= started.elapsed().as_secs() + 1, "{updates} updates");
    f.engine.post(Event::PlaybackStop {
        item: Value::Null,
        position_ms: 500,
        completed: true,
    });
    assert_eq!(f.log("p"), "stop true");
    f.engine.post(Event::WindowFocus);
    f.engine.post(Event::WindowFocus);
    f.engine.post(Event::WindowBlur);
    assert_eq!(f.log("p"), "focus");
    assert_eq!(f.log("p"), "blur");

    f.host.commands.lock().unwrap().clear();
    f.engine.disable("p");
    assert_eq!(f.disabled("p"), None);
    let commands = f.host.commands.lock().unwrap();
    assert!(commands.iter().any(|c| matches!(c, HostCommand::Player { command: PlayerCommand::SetSkipSegments { segments } } if segments.is_empty())));
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, HostCommand::Discord { activity: None, .. }))
    );
}

#[test]
fn ready_waits_for_a_session_and_repeats_on_change() {
    let f = Fixture::new();
    f.start("r", &[], r#"jf.log("before", jf.user); jf.on("ready", ({ user }) => jf.log("ready", user.name, jf.appVersion, jf.plugin.version));"#);
    assert_eq!(f.log("r"), "before null");
    f.engine.set_session(session());
    assert_eq!(f.log("r"), "ready Ann 0.1.0 1.0.0");
    f.engine.set_session(session());
    assert_eq!(f.log("r"), "ready Ann 0.1.0 1.0.0");
    f.start(
        "late",
        &[],
        r#"jf.on("ready", ({ user }) => jf.log("ready", user.name));"#,
    );
    assert_eq!(f.log("late"), "ready Ann");
}

#[test]
fn ui_registrations_and_handlers() {
    let f = Fixture::new();
    f.start(
        "u",
        &["ui", "styles"],
        r##"
        const tree = (n: number) => h("div", { class: ["a", false, "b"], style: { fontSize: 12 }, onClick: e => { jf.log("click", n, e.x); } },
            "text", null, [1, h("img", { image: { itemId: "i", type: "Primary", width: 200 }, title: "t", onHover: () => {} })]);
        const handle = jf.ui.insert("#home", "prepend", tree(1));
        jf.on("window.focus", () => handle.update(tree(2)));
        jf.on("window.blur", () => handle.remove());
        "##,
    );
    let (
        id,
        Registration::Insert {
            selector,
            position,
            node,
        },
    ) = f.registered()
    else {
        panic!()
    };
    assert_eq!(
        (selector.as_str(), position, node.class.as_str()),
        ("#home", Position::Prepend, "a b")
    );
    assert_eq!(node.style["font-size"], "12");
    assert_eq!(node.children.len(), 3);
    assert_eq!(node.children[2].attrs["title"], "t");
    assert_eq!(
        node.children[2].image,
        Some(Image::Item {
            item_id: "i".into(),
            kind: "Primary".into(),
            width: Some(200)
        })
    );
    let first = node.on_click.unwrap();
    f.engine.invoke(first, json!({ "x": 7 }));
    assert_eq!(f.log("u"), "click 1 7");
    f.until("handlers", || f.engine.stats().plugins["u"].handlers == 2);

    f.engine.post(Event::WindowFocus);
    let second = f.wait(|message| match message {
        Message::Update {
            id: updated,
            view: View::Node(node),
            ..
        } if *updated == id => node.on_click,
        _ => None,
    });
    assert_ne!(first, second);
    f.engine.invoke(first, json!({}));
    f.engine.invoke(second, json!({ "x": 8 }));
    assert_eq!(f.log("u"), "click 2 8");
    assert_eq!(f.engine.stats().plugins["u"].handlers, 2);
    f.engine.post(Event::WindowBlur);
    f.wait(|message| matches!(message, Message::Remove { id: removed, .. } if *removed == id).then_some(()));
    f.until("handlers freed", || f.engine.stats().plugins["u"].handlers == 0);
}

#[test]
fn ui_callbacks() {
    let f = Fixture::new();
    f.start(
        "c",
        &["ui"],
        r#"
        jf.ui.decorate(".card", async el => el.itemId === "none" ? null : { text: el.itemId, onClick() {} }, { position: "append", key: "itemId" });
        jf.ui.homeSection({ id: "s", title: "S", position: 0, render: async () => [{ Id: "1", Name: "One" }] });
        jf.ui.page({ route: "stats", title: "Stats", render: () => { throw new Error("broken page"); } });
        jf.ui.menuItem({ where: "item", title: "M", when: item => item.Type === "Movie", onClick: item => { jf.log("menu", item.Id); } });
        jf.ui.navItem({ title: "N", icon: "star", route: "stats" });
        jf.keys.bind("ctrl+k", "K", () => { jf.log("key"); });
        jf.ui.overlay({ effect: "snow", density: 99 });
        jf.ui.hide(".x"); jf.ui.addClass(".y", "z");
        jf.ui.listen(".card", { onHover: e => { jf.log("hover", e.itemId); } });
        jf.ui.toast("T", { tone: "success" });
        jf.ui.navigate("item/1");
        jf.log("dialog", await jf.ui.dialog({ title: "D", body: h("p", null, "?"), buttons: [{ id: "yes", label: "Yes" }] }));
        "#,
    );
    let (decorate, Registration::Decorate { .. }) = f.registered() else {
        panic!()
    };
    let (section, Registration::HomeSection { render: true, .. }) = f.registered() else {
        panic!()
    };
    let (page, Registration::Page { .. }) = f.registered() else {
        panic!()
    };
    let (
        menu,
        Registration::MenuItem {
            conditional: true,
            on_click,
            ..
        },
    ) = f.registered()
    else {
        panic!()
    };
    let (_, Registration::NavItem { .. }) = f.registered() else {
        panic!()
    };
    let (_, Registration::Key { on_press, .. }) = f.registered() else {
        panic!()
    };
    let (_, Registration::Overlay { density: 10.0, .. }) = f.registered() else {
        panic!()
    };
    let (_, Registration::Hide { .. }) = f.registered() else {
        panic!()
    };
    let (_, Registration::Class { .. }) = f.registered() else {
        panic!()
    };
    let (
        _,
        Registration::Listen {
            on_click: None,
            on_hover: Some(hover),
            ..
        },
    ) = f.registered()
    else {
        panic!()
    };
    f.wait(|m| {
        matches!(
            m,
            Message::Toast {
                tone: Tone::Success,
                ..
            }
        )
        .then_some(())
    });
    f.wait(|m| matches!(m, Message::Navigate { route, .. } if route == "item/1").then_some(()));
    assert_eq!(f.log("c"), "dialog yes");

    for (item, shown) in [("i1", true), ("none", false)] {
        let element = Element {
            key: item.into(),
            item_id: Some(item.into()),
            ..Element::default()
        };
        f.engine.request_decoration(decorate, &element);
        let node = f.wait(|m| match m {
            Message::Decorated { id, key, node, .. } if *id == decorate && key == item => Some(node.clone()),
            _ => None,
        });
        assert_eq!(node.is_some(), shown);
    }
    f.until("decoration handler", || f.engine.stats().plugins["c"].handlers == 4);
    f.engine.release_decoration(decorate, "i1");
    f.until("decoration released", || f.engine.stats().plugins["c"].handlers == 3);

    f.engine.request_render(section, Value::Null);
    let items = f.wait(|m| match m {
        Message::Rendered {
            id,
            view: Some(View::Items(items)),
            ..
        } if *id == section => Some(items.len()),
        _ => None,
    });
    assert_eq!(items, 1);
    f.engine.request_render(page, Value::Null);
    assert!(f.log("c").contains("broken page"));
    f.wait(|m| matches!(m, Message::Rendered { id, view: None, .. } if *id == page).then_some(()));
    for (kind, expected) in [("Movie", true), ("Series", false)] {
        f.engine.request_menu(menu, json!({ "Id": "x", "Type": kind }));
        let shown = f.wait(|m| match m {
            Message::MenuVisible { visible, .. } => Some(*visible),
            _ => None,
        });
        assert_eq!(shown, expected);
    }
    f.engine.invoke(on_click, json!({ "Id": "m1" }));
    assert_eq!(f.log("c"), "menu m1");
    f.engine.invoke(on_press, Value::Null);
    assert_eq!(f.log("c"), "key");
    f.engine.invoke(hover, json!({ "itemId": "h1" }));
    assert_eq!(f.log("c"), "hover h1");
}

#[test]
fn trees_are_limited() {
    let f = Fixture::new();
    f.start(
        "t",
        &["ui", "net:img.org"],
        &format!(
            r#"{TRY}
            let deep = {{ tag: "a" }};
            for (let i = 0; i < 40; i++) deep = {{ tag: "a", children: [deep] }};
            const show = node => attempt("x", () => {{ jf.ui.insert("a", "after", {{ onClick() {{}}, ...node }}); }});
            await show(deep);
            await show({{ tag: "a", children: Array(3000).fill("x") }});
            await show({{ tag: "img", image: {{ url: "https://track.er/x.png" }} }});
            await show({{ tag: "a", style: {{ background: "url(https://track.er/x.png)" }} }});
            await show({{ tag: "img", image: {{ url: "https://img.org/x.png" }} }});
            "#
        ),
    );
    for _ in 0..4 {
        let line = f.log("t");
        assert!(line.starts_with("x failed"), "{line}");
    }
    assert!(f.log("t").starts_with("x ok"));
    f.until("failed trees free their handlers", || {
        f.engine.stats().plugins["t"].handlers == 1
    });
}

#[test]
fn filters_chain_and_survive_failures() {
    let f = Fixture::new();
    let add =
        |name: &str| format!(r#"jf.data.filter("library.views", async views => [...views, {{ Id: "{name}" }}]);"#);
    f.start("one", &["library"], &add("one"));
    f.start("two", &["library"], r#"jf.data.filter("library.views", () => { throw new Error("no"); }); jf.data.filter("library.views", () => "text");"#);
    f.start("zed", &["library"], &add("zed"));
    f.engine.request_filter("library.views", 42, json!([{ "Id": "base" }]));
    let ids = f.wait(|m| match m {
        Message::Filtered { token: 42, data, .. } => Some(
            data.as_array()?
                .iter()
                .map(|view| view["Id"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>(),
        ),
        _ => None,
    });
    assert_eq!(ids, ["base", "one", "zed"]);
    assert!(f.log("two").contains("no"));
    assert!(f.log("two").contains("same kind of value"));
}

#[test]
fn styles_and_theme() {
    let f = Fixture::new();
    f.engine.post(Event::ThemeChanged {
        tokens: BTreeMap::from([("--accent".into(), "#fff".into())]),
    });
    f.start(
        "s",
        &["styles"],
        &format!(
            r#"{TRY}
            const style = jf.styles.add(".a {{ color: red }}");
            style.update(".a {{ color: blue }}");
            jf.log(jf.styles.token("--accent"), jf.styles.token("--none"));
            await attempt("url", () => jf.styles.add("a {{ background: url(https://track.er/x) }}"));
            jf.on("theme.changed", e => jf.log("theme", e.tokens["--accent"]));
            "#
        ),
    );
    let (_, Registration::Style { css }) = f.registered() else {
        panic!()
    };
    assert!(css.contains("red"));
    f.wait(|m| matches!(m, Message::Update { view: View::Css(css), .. } if css.contains("blue")).then_some(()));
    assert_eq!(f.log("s"), "#fff null");
    assert!(f.log("s").starts_with("url failed"));
    f.engine.post(Event::ThemeChanged {
        tokens: BTreeMap::from([("--accent".into(), "#000".into())]),
    });
    assert_eq!(f.log("s"), "theme #000");
}

#[test]
fn settings_and_storage() {
    let f = Fixture::new();
    let settings = json!({ "settings": [
        { "key": "n", "type": "number", "label": "N", "min": 1, "max": 5, "default": 2 },
        { "key": "on", "type": "boolean", "label": "On" },
        { "key": "pick", "type": "select", "label": "P", "options": [{ "value": "a", "label": "A" }, { "value": "b", "label": "B" }] }
    ]});
    let code = format!(
        r#"{TRY}
        jf.log(JSON.stringify(jf.settings.all()));
        jf.settings.onChange("n", value => jf.log("n is", value));
        await attempt("bad", () => jf.settings.set("n", 9));
        await attempt("unknown", () => jf.settings.set("zzz", 9));
        jf.settings.set("pick", "b");
        jf.log("count", jf.storage.get("count", 0));
        jf.storage.set("count", jf.storage.get("count", 0) + 1);
        jf.storage.set("gone", 1); jf.storage.delete("gone");
        jf.log("keys", jf.storage.keys().join());
        await attempt("big", () => jf.storage.set("big", "x".repeat(1100000)));
        "#
    );
    f.write("s", settings, &[("index.ts", &code)]);
    f.enable("s");
    assert_eq!(f.log("s"), r#"{"n":2,"on":false,"pick":"a"}"#);
    assert_eq!(f.log("s"), "bad failed Setting \"n\" must be a number from 1 to 5");
    assert!(f.log("s").starts_with("unknown failed"));
    assert_eq!(f.log("s"), "count 0");
    assert_eq!(f.log("s"), "keys count");
    assert!(f.log("s").contains("1 MiB"));
    f.wait(|m| matches!(m, Message::SettingChanged { key, .. } if key == "pick").then_some(()));
    f.engine.set_setting("s", "n", json!(4)).unwrap();
    assert_eq!(f.log("s"), "n is 4");
    assert!(f.engine.set_setting("s", "n", json!("x")).is_err());
    let file = f.folder("s").join("data.json");
    f.until("debounced save", || file.exists());
    f.engine.disable("s");
    f.disabled("s");
    let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(
        saved,
        json!({ "settings": { "n": 4, "pick": "b" }, "storage": { "count": 1 } })
    );
    f.engine.set_storage("s", "count", Some(json!(10))).unwrap();
    assert_eq!(f.engine.settings("s").unwrap()["n"], 4);
    f.engine.enable("s").unwrap();
    assert!(f.log("s").contains("\"n\":4"));
    f.wait(|m| matches!(m, Message::Log { text, .. } if text == "count 10").then_some(()));
}

#[test]
fn globals() {
    let f = Fixture::new();
    f.start(
        "g",
        &[],
        r#"
        const u = new URL("../b?x=1#h", "https://user@example.com:8443/a/c");
        u.searchParams.append("y", "a b&");
        jf.log(u.href, u.port);
        jf.log(new URLSearchParams({ a: 1, b: "ü" }).toString(), new URLSearchParams("?q=a+b").get("q"));
        jf.log(new TextDecoder().decode(new TextEncoder().encode("héé")), new TextEncoder().encode("é").length);
        jf.log(btoa("hello"), atob("aGVsbG8="));
        const source = { d: new Date(5), m: new Map([[1, { a: 1 }]]) }; source.self = source;
        const copy = structuredClone(source);
        jf.log(copy.self === copy, copy !== source, copy.m.get(1).a, copy.d.getTime());
        jf.log(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(crypto.randomUUID()));
        jf.log(jf.crypto.md5("a"), jf.crypto.sha1("a"));
        jf.log(jf.crypto.hmac("sha256", "key", "The quick brown fox jumps over the lazy dog"));
        jf.log(jf.crypto.sha256(new Uint8Array([97]), { encoding: "base64" }));
        jf.log(typeof globalThis.__native, typeof globalThis.std, typeof globalThis.os, typeof globalThis.require, typeof globalThis.process);
        for (const name of ["std", "os", "fs", "node:fs"]) await import(name).then(() => jf.log("loaded"), () => jf.log("blocked"));
        let n = 0;
        const t = setInterval(() => { if (++n === 3) { clearInterval(t); console.warn("ticks", n); setTimeout((a, b) => jf.log("args", a, b), 5, 1, 2); } }, 10);
        const never = setTimeout(() => jf.log("never"), 5); clearTimeout(never);
        "#,
    );
    let expected = [
        "https://user@example.com:8443/b?x=1&y=a+b%26#h 8443",
        "a=1&b=%C3%BC a b",
        "héé 2",
        "aGVsbG8= hello",
        "true true 1 5",
        "true",
        "0cc175b9c0f1b6a831c399e269772661 86f7e437faa5a7fce15d1ddcb9eaeaea377667b8",
        "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8",
        "ypeBEsobvcr6wjGzmiPcTaeG7/gUfE5yuYB3ha/uSLs=",
        "undefined undefined undefined undefined undefined",
        "blocked",
        "blocked",
        "blocked",
        "blocked",
        "ticks 3",
        "args 1 2",
    ];
    for line in expected {
        assert_eq!(f.log("g"), line);
    }
}

#[test]
fn typescript_jsx_and_imports() {
    let f = Fixture::new();
    f.write(
        "ts",
        json!({ "main": "main.tsx", "permissions": ["ui"] }),
        &[
            (
                "main.tsx",
                r#"import { ui, log, on, timers, notify } from "jellyfin";
                import type { Item } from "jellyfin";
                import { name, Kind } from "./lib/util";
                import { twice } from "./plain.js";
                const Card = ({ title, children }: { title: string; children?: any }) => <b title={title}>{children}</b>;
                ui.insert("a", "before", <><Card title="t">{name}</Card><i /></>);
                log(name satisfies string, Kind.Two, twice(4), typeof on, typeof timers.sleep, typeof notify);"#,
            ),
            ("lib/util.ts", "import { base } from '../base'; export const name: string = `${base}!`; export enum Kind { One, Two = 5 }"),
            ("base.ts", "export const base = 'hey';"),
            ("plain.js", "export const twice = n => n * 2;"),
        ],
    );
    f.enable("ts");
    let (_, Registration::Insert { node, .. }) = f.registered() else {
        panic!()
    };
    assert_eq!(
        (node.children[0].tag.as_str(), node.children[1].tag.as_str()),
        ("b", "i")
    );
    assert_eq!(f.log("ts"), "hey! 5 8 function function function");
    assert!(fs::read_dir(f.dir.path().join("cache")).unwrap().count() >= 3);
    f.engine.reload("ts").unwrap();
    f.wait(|m| matches!(m, Message::Enabled { .. }).then_some(()));
    assert_eq!(f.disabled("ts"), None);
    assert_eq!(f.log("ts"), "hey! 5 8 function function function");
}

#[test]
fn imports_stay_inside_the_folder() {
    let f = Fixture::new();
    fs::write(f.dir.path().join("plugins/outside.ts"), "export default 1;").unwrap();
    let outside = f.dir.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("x.ts"), "export default 1;").unwrap();
    f.write("other", json!({}), &[("index.ts", "")]);
    f.write("i", json!({}), &[("index.ts", "")]);
    let link = f.folder("i").join("link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    #[cfg(windows)]
    {
        let linked = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .output();
        assert!(linked.unwrap().status.success());
    }
    assert!(link.join("x.ts").exists());
    let absolute = outside.join("x.ts").display().to_string().replace('\\', "/");
    let paths = [
        "../outside",
        "../other/index",
        "./link/x",
        "./a/../../outside",
        &absolute,
        "file:///x",
        "./..\\\\outside",
        "./missing",
    ];
    let list = json!(paths).to_string();
    f.write(
        "i",
        json!({}),
        &[(
            "index.ts",
            &format!(
                "for (const p of {list}) await import(p).then(() => jf.log('loaded', p), () => jf.log('blocked'));"
            ),
        )],
    );
    f.enable("i");
    for path in paths {
        assert_eq!(f.log("i"), "blocked", "{path}");
    }
    f.write("j", json!({ "main": "../outside.ts" }), &[]);
    f.enable("j");
    assert!(f.disabled("j").is_some());
}

#[test]
fn manifests_are_validated() {
    let f = Fixture::new();
    f.write("good", json!({ "minAppVersion": "99.0.0" }), &[]);
    f.write("Bad_id", json!({}), &[]);
    f.write("renamed", json!({ "id": "else" }), &[]);
    f.write("version", json!({ "version": "one" }), &[]);
    f.write("permission", json!({ "permissions": ["files"] }), &[]);
    f.write(
        "setting",
        json!({ "settings": [{ "key": "a", "type": "number", "label": "A", "default": "x" }] }),
        &[],
    );
    let results = f.scan();
    assert_eq!(results.len(), 6);
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert!(f.engine.enable("good").unwrap_err().to_string().contains("99.0.0"));
    assert!(matches!(f.engine.enable("nope"), Err(Error::Unknown(_))));
}

#[test]
fn starter_plugin_runs() {
    let f = Fixture::new();
    let plugins = f.dir.path().join("plugins");
    let folder = create_plugin(&plugins, "my-plugin", "My plugin").unwrap();
    for file in ["manifest.json", "index.ts", "jellyfin.d.ts", "tsconfig.json"] {
        assert!(folder.join(file).exists());
    }
    assert!(create_plugin(&plugins, "my-plugin", "x").is_err());
    assert!(create_plugin(&plugins, "../x", "x").is_err());
    f.enable("my-plugin");
    let (_, Registration::MenuItem { on_click, .. }) = f.registered() else {
        panic!()
    };
    f.engine.invoke(on_click, json!({ "Name": "Film" }));
    f.wait(|m| matches!(m, Message::Toast { text, .. } if text == "Hello, Film").then_some(()));
}
