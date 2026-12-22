mod common;

use std::{
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};

use common::Fixture;
use jfc_plugins::*;
use serde_json::{Value, json};

const ECHO: &str = r#"jf.on("window.focus", () => jf.log("alive"));"#;

fn three_strikes(code: &str) {
    let f = Fixture::new();
    f.start("good", &[], ECHO);
    f.start("bad", &[], code);
    f.until("bad loaded", || {
        f.engine.stats().plugins.get("bad").is_some_and(|bad| bad.calls > 0)
    });
    for _ in 0..3 {
        f.engine.post(Event::WindowBlur);
    }
    let reason = f.disabled("bad").expect("a reason");
    assert!(reason.contains("3 times"), "{reason}");
    f.engine.post(Event::WindowFocus);
    assert_eq!(f.log("good"), "alive");
    assert!(!f.engine.stats().plugins.contains_key("bad"));
}

#[test]
fn endless_loop_is_stopped() {
    three_strikes(r#"jf.on("window.blur", () => { while (true) {} });"#);
}

#[test]
fn endless_loop_cannot_catch_the_stop() {
    three_strikes(r#"jf.on("window.blur", () => { for (;;) try { for (;;) {} } catch {} finally { for (;;) {} } });"#);
}

#[test]
fn endless_microtasks_are_stopped() {
    three_strikes(r#"jf.on("window.blur", () => { const again = () => Promise.resolve().then(again); again(); });"#);
}

#[test]
fn slow_regex_is_stopped() {
    three_strikes(r#"jf.on("window.blur", () => { /^(a+)+$/.test("a".repeat(40) + "b"); });"#);
}

#[test]
fn memory_bomb_is_contained() {
    three_strikes(
        r#"jf.on("window.blur", () => { const all = []; for (;;) all.push(new Array(1000).fill(all.length)); });"#,
    );
}

#[test]
fn string_bomb_is_contained() {
    three_strikes(r#"jf.on("window.blur", () => { let s = "x"; for (;;) s = (s + s).split("").join("y"); });"#);
}

#[test]
fn endless_load_is_stopped() {
    let f = Fixture::with(|config| config.load_budget = Duration::from_millis(200));
    f.start("good", &[], ECHO);
    f.start("bad", &[], "while (true) {}");
    assert!(f.disabled("bad").unwrap().contains("200 ms"));
    f.engine.post(Event::WindowFocus);
    assert_eq!(f.log("good"), "alive");
}

#[test]
fn deep_recursion_is_an_error() {
    let f = Fixture::new();
    f.start(
        "deep",
        &[],
        &format!("{ECHO} jf.on('window.blur', () => {{ const go = () => go() + 1; go(); }});"),
    );
    f.engine.post(Event::WindowBlur);
    f.engine.post(Event::WindowFocus);
    assert!(f.log("deep").starts_with("ERROR"));
    assert_eq!(f.log("deep"), "alive");
}

#[test]
fn exceptions_stay_in_their_plugin() {
    let f = Fixture::new();
    f.start("good", &[], ECHO);
    f.start(
        "bad",
        &[],
        r#"jf.on("window.focus", () => { throw new Error("sync"); });
        jf.on("window.focus", async () => { throw new Error("async"); });
        jf.on("window.focus", () => { Promise.reject(new Error("loose")); });
        Array.prototype.map = null; Object.prototype.oops = 1; globalThis.jf = null;"#,
    );
    f.start("broken", &[], "const x: = 1;");
    f.start("throws", &[], "throw new Error('at load');");
    assert!(f.disabled("broken").unwrap().contains("index.ts:1"));
    assert!(f.disabled("throws").unwrap().contains("at load"));
    f.engine.post(Event::WindowFocus);
    assert_eq!(f.log("good"), "alive");
    let mut errors = [f.log("bad"), f.log("bad"), f.log("bad")];
    errors.sort();
    for (error, name) in errors.iter().zip(["async", "loose", "sync"]) {
        assert!(error.contains(name), "{errors:?}");
    }
    assert_eq!(f.engine.stats().plugins["bad"].violations, 0);
}

#[test]
fn posting_never_waits_for_a_spinning_plugin() {
    let f = Fixture::with(|config| {
        config.event_budget = Duration::from_secs(60);
        config.max_violations = 100;
    });
    f.start("spin", &[], r#"jf.on("window.focus", () => { while (true) {} });"#);
    f.until("loaded", || f.engine.stats().plugins["spin"].calls > 0);
    f.engine.post(Event::WindowFocus);
    f.until("spinning", || f.engine.stats().busy_ms > 0);
    let mut times = Vec::with_capacity(100_000);
    for _ in 0..100_000 {
        let started = Instant::now();
        f.engine.post(Event::WindowFocus);
        times.push(started.elapsed());
    }
    let stats = f.engine.stats();
    assert!(stats.busy_ms > 0, "The plugin must still be spinning");
    assert_eq!(stats.dropped_events, 100_000 - 1024);
    assert_eq!(stats.plugins["spin"].dropped_events, 100_000 - 1024);
    times.sort();
    let (worst, middle, high) = (times[99_999], times[50_000], times[99_900]);
    println!("100000 posts: median {middle:?}, 99.9% {high:?}, worst {worst:?}");
    assert!(worst < Duration::from_millis(500), "{worst:?}");
    let started = Instant::now();
    f.engine.disable("spin");
    assert!(started.elapsed() < Duration::from_millis(50));
    f.disabled("spin");
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "Disabling interrupts the running call"
    );
}

#[test]
fn disable_stops_timers_and_drops_requests() {
    let f = Fixture::new();
    *f.host.hold.lock().unwrap() = true;
    f.start(
        "d",
        &["library"],
        r#"setInterval(() => jf.log("tick"), 10); jf.api.get("x").then(() => jf.log("answer"), () => jf.log("answer"));"#,
    );
    assert_eq!(f.log("d"), "tick");
    let stats = f.engine.stats().plugins["d"].clone();
    assert_eq!((stats.timers, stats.requests), (1, 1));
    f.engine.disable("d");
    f.disabled("d");
    f.seen.lock().unwrap().clear();
    for done in f.host.held.lock().unwrap().drain(..) {
        done.resolve(Content::Json("1".into()));
    }
    thread::sleep(Duration::from_millis(100));
    assert!(f.engine.drain().is_empty());
    let stats = f.engine.stats();
    assert!(!stats.running && stats.plugins.is_empty());

    f.engine.enable("d").unwrap();
    assert_eq!(f.log("d"), "tick");
    f.host.held.lock().unwrap().clear();
    f.wait(|m| matches!(m, Message::Log { text, .. } if text == "answer").then_some(()));
}

#[test]
fn a_flood_of_messages_is_bounded() {
    let f = Fixture::with(|config| {
        config.message_limit = 100;
        config.event_budget = Duration::from_secs(2);
    });
    f.start(
        "flood",
        &["ui"],
        r#"jf.on("window.focus", () => {
            let failed = 0;
            for (let i = 0; i < 1000; i++) try { jf.ui.toast("x"); } catch { failed++; }
            jf.on("window.blur", () => jf.log("failed", failed));
        });"#,
    );
    f.until("loaded", || f.engine.stats().plugins["flood"].calls > 0);
    f.engine.drain();
    f.engine.post(Event::WindowFocus);
    f.until("flooded", || f.engine.stats().plugins["flood"].calls > 1);
    f.engine.drain();
    f.engine.post(Event::WindowBlur);
    assert_eq!(f.log("flood"), "failed 900");
}

#[test]
fn memory_is_returned() {
    let f = Fixture::new();
    f.start("keep", &[], "");
    f.until("loaded", || f.engine.stats().plugins["keep"].calls > 0);
    let before = f.engine.stats().heap_bytes;
    f.start(
        "big",
        &[],
        "globalThis.big = new Array(100000).fill(1).map((_, i) => ({ i }));",
    );
    f.until("big loaded", || f.engine.stats().plugins["big"].heap_bytes > 5 << 20);
    f.engine.disable("big");
    f.disabled("big");
    let after = f.engine.stats().heap_bytes;
    assert!(after < before + 100_000, "{before} to {after}");
}

#[test]
fn restarting_quickly_keeps_order() {
    let f = Fixture::new();
    f.start("r", &[], "jf.log('up');");
    for _ in 0..20 {
        f.engine.disable("r");
        f.engine.enable("r").unwrap();
    }
    f.engine.invoke(u64::MAX, Value::Null);
    f.engine.invoke(3, json!({}));
    f.until("running", || {
        f.engine.stats().plugins.get("r").is_some_and(|r| r.calls > 0)
    });
    assert_eq!(
        f.log("r")
            .split(' ')
            .next()
            .map(|word| word == "up" || word == "DISABLED"),
        Some(true)
    );
}

#[test]
#[cfg(windows)]
fn a_busy_computer_is_not_a_violation() {
    let f = Fixture::with(|config| config.event_budget = Duration::from_millis(150));
    f.start(
        "w",
        &[],
        r#"jf.on("window.focus", () => { let n = 0; for (let i = 0; i < 100000; i++) n += i; jf.log("done"); });"#,
    );
    f.until("loaded", || f.engine.stats().plugins["w"].calls > 0);
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().unwrap().get() * 2 {
            scope.spawn(|| {
                while !stop.load(Relaxed) {
                    std::hint::spin_loop()
                }
            });
        }
        for _ in 0..10 {
            f.engine.post(Event::WindowFocus);
        }
        let lines: Vec<_> = (0..10).map(|_| f.log("w")).collect();
        stop.store(true, Relaxed);
        assert!(lines.iter().all(|line| line == "done"), "{lines:?}");
    });
    assert_eq!(f.engine.stats().plugins["w"].violations, 0);
}
