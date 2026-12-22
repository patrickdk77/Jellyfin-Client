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
