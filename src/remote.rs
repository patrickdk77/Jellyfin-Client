use super::*;
use jfc_core::api::{ItemsQuery, Socket, SocketEvent};
use jfc_core::queue::Repeat;

pub(super) struct Remote {
    _connection: Socket,
    events: flume::Receiver<(SocketEvent, jfc_core::api::Result<Vec<Item>>)>,
}

impl Remote {
    pub(super) fn new(client: Client) -> Self {
        let socket = client.open_socket();
        let incoming = socket.events.clone();
        let (tx, events) = flume::bounded(100);
        std::thread::spawn(move || {
            while let Ok(event) = incoming.recv() {
                if tx.is_disconnected() {
                    break;
                }
                let items = if let SocketEvent::Play(play) = &event {
                    let mut found = HashMap::new();
                    play.item_ids
                        .chunks(50)
                        .try_for_each(|chunk| {
                            let page = client.items(&ItemsQuery {
                                ids: chunk.to_vec(),
                                recursive: true,
                                ..Default::default()
                            })?;
                            found.extend(page.items.into_iter().map(|i| (i.id.clone(), i)));
                            Ok(())
                        })
                        .and_then(|()| {
                            play.item_ids
                                .iter()
                                .map(|id| found.get(id).cloned().ok_or(jfc_core::api::Error::NotFound))
                                .collect()
                        })
                } else {
                    Ok(vec![])
                };
                if tx.send((event, items)).is_err() {
                    break;
                }
            }
        });
        Self {
            _connection: socket,
            events,
        }
    }
}

impl Desktop {
    pub(super) fn remote_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(remote) = &self.remote else { return };
        let events = remote.events.clone();
        for (event, result) in events.try_iter().take(32) {
            match event {
                SocketEvent::SignedOut => {
                    self.video = None;
                    self.shortcut("Select Server", window, cx);
                    self.notice = "Session expired".into();
                    break;
                }
                SocketEvent::UserDataChanged(changes) => {
                    for item in self
                        .content
                        .item
                        .iter_mut()
                        .chain(self.content.rows.iter_mut().flat_map(|r| &mut r.1))
                    {
                        if let Some(data) = changes.iter().find(|d| d.item_id == item.id) {
                            item.user_data = data.clone();
                        }
                    }
                }
                _ if self.group.is_some() => continue,
                SocketEvent::Play(play) => {
                    let items = match result {
                        Ok(v) => v,
                        Err(e) => {
                            self.notice = e.to_string();
                            cx.notify();
                            continue;
                        }
                    };
                    let index = play.start_index.unwrap_or_default();
                    if index >= items.len() {
                        continue;
                    }
                    let next = play.play_command == "PlayNext";
                    if (next || play.play_command == "PlayLast")
                        && let Some(session) = self.video.as_ref().and_then(|v| v.session.as_ref())
                    {
                        session.edit_queue(|q| if next { q.play_next(items) } else { q.append(items) });
                    } else if matches!(play.play_command.as_str(), "PlayNow" | "PlayNext" | "PlayLast" | "") {
                        self.play_from(
                            items,
                            index,
                            PlayOptions {
                                start: play.start_position_ticks.unwrap_or_default().max(0) as f64 / 10_000_000.,
                                media_source_id: play.media_source_id,
                                audio_stream_index: play.audio_stream_index,
                                subtitle_stream_index: play.subtitle_stream_index,
                                sync_entry: None,
                            },
                            window,
                            cx,
                        );
                    }
                }
                SocketEvent::Playstate(request) => {
                    let Some(video) = &mut self.video else { continue };
                    match request.command.as_str() {
                        "Stop" => video.key("stop", window),
                        "Pause" => video.player.set_paused(true),
                        "Unpause" => video.player.set_paused(false),
                        "PlayPause" => video.key("space", window),
                        "Seek" => {
                            if let Some(t) = request.seek_position_ticks {
                                video.player.seek(t.max(0) as f64 / 10_000_000.)
                            }
                        }
                        "NextTrack" => video.key("next", window),
                        "PreviousTrack" => {
                            if let Some(session) = &video.session {
                                session.previous()
                            }
                        }
                        "Rewind" => video.key("left", window),
                        "FastForward" => video.key("right", window),
                        _ => continue,
                    }
                }
                SocketEvent::Command(cmd) => {
                    let arg = |key: &str| cmd.arguments.get(key).map(String::as_str).unwrap_or_default();
                    match cmd.name.as_str() {
                        "ToggleFullscreen" => window.toggle_fullscreen(),
                        "DisplayMessage" => self.notice = arg("Text").to_string(),
                        "Back" if self.video.is_none() => self.back(cx),
                        "GoHome" | "GoToSettings" | "GoToSearch" if self.video.is_none() => self.shortcut(
                            match cmd.name.as_str() {
                                "GoHome" => "Home",
                                "GoToSearch" => "Search",
                                _ => "Settings",
                            },
                            window,
                            cx,
                        ),
                        "DisplayContent" if self.video.is_none() && !arg("ItemId").is_empty() => {
                            self.open(arg("ItemId").into(), cx)
                        }
                        name => {
                            let Some(video) = &mut self.video else { continue };
                            let Some(session) = &video.session else { continue };
                            match name {
                                "VolumeUp" => video.key("up", window),
                                "VolumeDown" => video.key("down", window),
                                "ToggleMute" => video.key("m", window),
                                "Mute" | "Unmute" => video.player.set_muted(name == "Mute"),
                                "SetVolume" => {
                                    if let Ok(v) = arg("Volume").parse::<u8>() {
                                        video.player.set_volume(v.min(100) as f64)
                                    }
                                }
                                "SetAudioStreamIndex" => {
                                    if let Ok(i) = arg("Index").parse() {
                                        session.select_audio(i)
                                    }
                                }
                                "SetSubtitleStreamIndex" => {
                                    if let Ok(i) = arg("Index").parse() {
                                        session.select_subtitle(i)
                                    }
                                }
                                "SetRepeatMode" => session.edit_queue(|q| {
                                    q.repeat = match arg("RepeatMode") {
                                        "RepeatAll" => Repeat::All,
                                        "RepeatOne" => Repeat::One,
                                        _ => Repeat::Off,
                                    }
                                }),
                                "SetShuffleQueue" => {
                                    session.edit_queue(|q| q.shuffle(arg("Shuffle").eq_ignore_ascii_case("true")))
                                }
                                _ => continue,
                            }
                        }
                    }
                }
                _ => continue,
            }
            cx.notify();
        }
    }
}
