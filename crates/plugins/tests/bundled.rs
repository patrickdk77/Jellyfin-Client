mod common;

use common::Fixture;
use jfc_plugins::*;
use serde_json::json;
use std::{fs, path::Path};

#[test]
fn bundled_plugins_load_and_receive_playback() {
    let f = Fixture::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    let mut count = 0;
    for dir in fs::read_dir(root).unwrap().flatten() {
        let src = dir.path();
        if !src.is_dir() {
            continue;
        }
        let manifest = Manifest::load(&src).unwrap();
        let script = fs::read_to_string(src.join(&manifest.main)).unwrap();
        f.write(
            &manifest.id,
            serde_json::to_value(&manifest).unwrap(),
            &[(&manifest.main, &script)],
        );
        count += 1;
    }
    assert!(count >= 8);
    for info in f.scan() {
        f.engine.enable(&info.unwrap().manifest.id).unwrap();
    }
    let mut enabled = 0;
    let mut check = || {
        for msg in f.engine.drain() {
            match msg {
                Message::Error { .. } | Message::Disabled { .. } => panic!("{msg:?}"),
                Message::Enabled { .. } => enabled += 1,
                _ => {}
            }
        }
        enabled == count
    };
    f.until("bundled plugins enabled", &mut check);
    f.engine.post(Event::PlaybackStart {
        item: json!({"Id":"movie","Name":"Movie","Type":"Movie"}),
        media_source: json!({}),
    });
    f.until("playback preferences applied", || {
        check();
        f.host.commands.lock().unwrap().iter().any(|command| {
            matches!(
                command,
                HostCommand::Player {
                    command: PlayerCommand::SetRate { rate: 1.0 }
                }
            )
        })
    });
}

#[cfg(windows)]
#[test]
fn secret_settings_survive_restart_without_plaintext() {
    let f = Fixture::new();
    f.write(
        "private",
        json!({"settings":[{"key":"token","type":"secret","label":"Token"}]}),
        &[("index.ts", "")],
    );
    let file = f.folder("private").join("data.json");
    fs::write(&file, r#"{"settings":{"token":"old-token"}}"#).unwrap();
    f.scan().pop().unwrap().unwrap();
    assert_eq!(f.engine.settings("private").unwrap()["token"], "old-token");
    assert!(!fs::read_to_string(&file).unwrap().contains("old-token"));
    f.engine.set_setting("private", "token", json!("new-token")).unwrap();
    assert!(!fs::read_to_string(&file).unwrap().contains("new-token"));
    let other = Fixture::new();
    other.engine.scan(&f.dir.path().join("plugins")).pop().unwrap().unwrap();
    assert_eq!(other.engine.settings("private").unwrap()["token"], "new-token");
}
