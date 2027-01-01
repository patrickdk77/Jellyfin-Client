use super::{
    media_keys::{self, MediaKeys},
    *,
};
use gpui_kit::{
    assets::IconName,
    component::{
        Icon,
        slider::{Slider, SliderEvent, SliderState},
        tooltip::Tooltip,
    },
};
use jfc_core::api::{ItemsQuery, Socket, SocketEvent, TICKS_PER_SECOND};
use jfc_core::{queue::Repeat, store::Playback};
use serde_json::{Value, json};
use souvlaki::{MediaControlEvent, MediaPosition, SeekDirection};
use std::time::Instant;

const MAX_SENT: usize = 200;

type Command = (&'static str, Vec<(String, String)>, Option<Value>);

/// What a key does on the other device.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Order {
    Press(&'static str),
    /// Moves so many seconds.
    Move(f64),
}

impl Order {
    fn of(event: &MediaControlEvent, is_paused: bool, position: f64, playback: &Playback) -> Option<Self> {
        match event {
            MediaControlEvent::SetPosition(MediaPosition(to)) => Some(Self::Move(to.as_secs_f64() - position)),
            MediaControlEvent::SeekBy(SeekDirection::Forward, by) => Some(Self::Move(by.as_secs_f64())),
            MediaControlEvent::SeekBy(SeekDirection::Backward, by) => Some(Self::Move(-by.as_secs_f64())),
            event => keys::order_for(media_keys::key_of(event, is_paused)?, playback),
        }
    }
}

pub(super) struct Target {
    pub id: String,
    pub name: String,
    commands: flume::Sender<Command>,
    updates: flume::Receiver<Result<Value, String>>,
    pub state: Value,
    pub item: Option<Item>,
    changed: Instant,
    pub position: f64,
    pub seek: Entity<SliderState>,
    pub volume: Entity<SliderState>,
    adjusting: bool,
    /// The key that is down.
    held: Option<player::Held>,
    /// The controls of the system for it, with the id of the title that they show.
    pub media_keys: Option<(MediaKeys, String)>,
}

pub(super) fn devices(client: &Client) -> jfc_core::api::Result<Vec<Value>> {
    let query = [("controllableByUserId".to_owned(), "{userId}".to_owned())];
    let mut sessions = client.request("GET", "Sessions", &query, None)?;
    let mut sessions = sessions.as_array_mut().map(std::mem::take).unwrap_or_default();
    sessions.retain(|s| s["SupportsRemoteControl"] == true && s["DeviceId"] != client.device_id());
    Ok(sessions)
}

fn follow(client: Client, id: &str, commands: flume::Receiver<Command>, updates: flume::Sender<Result<Value, String>>) {
    let mut missing = 0;
    while missing < 5 {
        match commands.recv_timeout(Duration::from_secs(1)) {
            Ok((path, query, body)) => {
                if let Err(e) = client.request("POST", &format!("Sessions/{id}/{path}"), &query, body.as_ref()) {
                    let _ = updates.send(Err(e.to_string()));
                }
                continue;
            }
            Err(flume::RecvTimeoutError::Timeout) => {}
            Err(flume::RecvTimeoutError::Disconnected) => return,
        }
        let Ok(sessions) = devices(&client) else { continue };
        missing += 1;
        if let Some(session) = sessions.into_iter().find(|s| s["Id"] == id) {
            missing = 0;
            let _ = updates.send(Ok(session));
        }
    }
}

impl Target {
    /// What plays on the device.
    pub(super) fn item(&self) -> Option<&Item> {
        self.item.as_ref()
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn position(&self) -> f64 {
        self.position
    }

    /// Whether the device says that about itself, like "IsPaused".
    pub(super) fn is_on(&self, key: &str) -> bool {
        self.state[key] == true
    }

    pub(super) fn volume(&self) -> Option<f64> {
        self.state["VolumeLevel"].as_f64()
    }

    /// Sends a command. What it changes shows at once, because the device needs a second to report it.
    pub(super) fn press(&mut self, command: &'static str) {
        let changed = match command {
            "Playing/PlayPause" => Some("IsPaused"),
            "Command/ToggleMute" => Some("IsMuted"),
            _ => None,
        };
        if let Some(key) = changed {
            self.state[key] = (!self.is_on(key)).into();
            self.changed = Instant::now();
        }
        let _ = self.commands.send((command, vec![], None));
    }

    pub(super) fn run(&mut self, order: Order) {
        match order {
            Order::Press(command) => self.press(command),
            Order::Move(way) if self.is_on("CanSeek") => {
                let total = self.item.as_ref().and_then(|item| item.duration());
                self.seek(player::moved(self.position, way, total.unwrap_or(f64::MAX)));
            }
            Order::Move(_) => {}
        }
    }

    /// Whether a key was pressed, and does not only come again while it is down.
    pub(super) fn is_new_press(&mut self, key: &str) -> bool {
        player::Held::follow(&mut self.held, key, player::LET_GO)
    }

    /// A key was let go.
    pub(super) fn release(&mut self) {
        self.held = None;
    }

    pub(super) fn seek(&mut self, position: f64) {
        let total = self.item.as_ref().and_then(|item| item.duration());
        self.position = position.clamp(0., total.unwrap_or(f64::MAX));
        let ticks = (self.position * TICKS_PER_SECOND) as i64;
        self.state["PositionTicks"] = ticks.into();
        self.changed = Instant::now();
        let query = vec![("seekPositionTicks".to_owned(), ticks.to_string())];
        let _ = self.commands.send(("Playing/Seek", query, None));
    }

    pub(super) fn set_volume(&mut self, volume: f64) {
        self.state["VolumeLevel"] = volume.into();
        let body = json!({ "Name": "SetVolume", "Arguments": { "Volume": volume.round().to_string() } });
        let _ = self.commands.send(("Command", vec![], Some(body)));
    }

    /// Sends a command that needs nothing else.
    pub(super) fn send(&self, command: &'static str) {
        let _ = self.commands.send((command, vec![], None));
    }

    pub(super) fn play(&self, items: &[Item], options: PlayOptions) -> Option<String> {
        let ids = items.iter().take(MAX_SENT).map(|i| i.id.as_str()).collect::<Vec<_>>();
        let mut query = vec![
            ("playCommand".to_owned(), "PlayNow".to_owned()),
            ("itemIds".to_owned(), ids.join(",")),
            (
                "startPositionTicks".to_owned(),
                ((options.start * TICKS_PER_SECOND) as i64).to_string(),
            ),
        ];
        query.extend(
            [
                ("mediaSourceId", options.media_source_id),
                ("audioStreamIndex", options.audio_stream_index.map(|i| i.to_string())),
                (
                    "subtitleStreamIndex",
                    options.subtitle_stream_index.map(|i| i.to_string()),
                ),
            ]
            .into_iter()
            .filter_map(|(key, value)| Some((key.to_owned(), value?))),
        );
        let _ = self.commands.send(("Playing", query, None));
        (items.len() > MAX_SENT).then(|| {
            t!(
                "Only the first %{count} items were sent to %{device}",
                count = MAX_SENT,
                device = self.name
            )
        })
    }
}

/// What another device has sent to be played here.
enum Sent {
    /// They open in the viewer, with this one first.
    Photos(Vec<Item>, String),
    Book(Box<Item>),
    Queue(Vec<Item>, usize),
}

impl Sent {
    fn new(mut items: Vec<Item>, index: usize) -> Self {
        let first = &items[index];
        match first.kind.as_str() {
            "Photo" => {
                let id = first.id.clone();
                Self::Photos(items, id)
            }
            "Book" => Self::Book(Box::new(items.swap_remove(index))),
            _ => {
                let is_played = |item: &Item| !matches!(item.kind.as_str(), "Photo" | "Book");
                let index = items[..index].iter().filter(|item| is_played(item)).count();
                items.retain(is_played);
                Self::Queue(items, index)
            }
        }
    }
}

pub(super) struct Remote {
    /// Whether other devices may start and stop videos here.
    is_controlled: bool,
    _connection: Socket,
    events: flume::Receiver<(SocketEvent, jfc_core::api::Result<Vec<Item>>)>,
}

impl Remote {
    fn new(client: Client, is_controlled: bool) -> Self {
        let socket = client.event_socket(is_controlled);
        let incoming = socket.events.clone();
        let (tx, events) = flume::bounded(100);
        std::thread::spawn(move || {
            while let Ok(event) = incoming.recv() {
                if tx.is_disconnected() {
                    break;
                }
                match &event {
                    _ if is_controlled => {}
                    SocketEvent::Connected => {
                        let _ = client.clear_capabilities();
                    }
                    SocketEvent::Play(_) | SocketEvent::Playstate(_) | SocketEvent::Command(_) => continue,
                    _ => {}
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
            is_controlled,
            _connection: socket,
            events,
        }
    }
}

impl Desktop {
    pub(super) fn play_on(&mut self, session: &Value, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let id = session["Id"].as_str().unwrap_or_default().to_owned();
        let (commands, requests) = flume::unbounded();
        let (tx, updates) = flume::unbounded();
        let _ = tx.send(Ok(session.clone()));
        let session_id = id.clone();
        std::thread::spawn(move || follow(client, &session_id, requests, tx));
        let seek = cx.new(|_| SliderState::new().min(0.).max(1.).step(0.0001));
        let volume = cx.new(|_| SliderState::new().min(0.).max(100.).step(1.));
        cx.subscribe(&seek, |app, _, event: &SliderEvent, cx| {
            let Some(target) = &mut app.target else { return };
            target.adjusting = matches!(event, SliderEvent::Change(_));
            if let SliderEvent::Release(value) = event
                && let Some(total) = target.item.as_ref().and_then(|i| i.duration())
            {
                target.seek(f64::from(value.start()) * total);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&volume, |app, _, event: &SliderEvent, _| {
            let Some(target) = &mut app.target else { return };
            target.adjusting = matches!(event, SliderEvent::Change(_));
            if let SliderEvent::Release(value) = event {
                target.set_volume(f64::from(value.start()));
            }
        })
        .detach();
        self.stop_theme(cx);
        self.target = Some(Target {
            id,
            name: session["DeviceName"].as_str().unwrap_or(t!("Unknown")).to_owned(),
            commands,
            updates,
            state: Value::Null,
            item: None,
            changed: Instant::now(),
            position: 0.,
            seek,
            volume,
            adjusting: false,
            held: None,
            media_keys: None,
        });
        cx.notify();
    }

    pub(super) fn target_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = &mut self.target else { return };
        let gone = target.updates.is_disconnected();
        let mut updated = false;
        for update in target.updates.try_iter() {
            updated = true;
            match update {
                Ok(mut session) => {
                    let state = session["PlayState"].take();
                    let item = serde_json::from_value::<Item>(session["NowPlayingItem"].take()).ok();
                    if state != target.state || item.as_ref().map(|i| &i.id) != target.item.as_ref().map(|i| &i.id) {
                        target.changed = Instant::now();
                    }
                    target.state = state;
                    target.item = item;
                }
                Err(e) => self.notice = e,
            }
        }
        if gone {
            self.notice = t!("%{device} disconnected", device = target.name);
            self.target = None;
            return cx.notify();
        }
        if !updated {
            return;
        }
        let total = target.item.as_ref().and_then(|i| i.duration()).unwrap_or_default();
        target.position = target.state["PositionTicks"].as_f64().unwrap_or_default() / TICKS_PER_SECOND;
        if target.state["IsPaused"] != true {
            target.position += target.changed.elapsed().as_secs_f64();
        }
        if total > 0. {
            target.position = target.position.min(total);
        }
        if !target.adjusting {
            let ratio = if total > 0. { target.position / total } else { 0. };
            target
                .seek
                .update(cx, |slider, cx| slider.set_value(ratio as f32, window, cx));
            let volume = target.state["VolumeLevel"].as_f64().unwrap_or_default();
            target
                .volume
                .update(cx, |slider, cx| slider.set_value(volume as f32, window, cx));
        }
        cx.notify();
    }

    /// Shows the system what the other device plays, and hands on its media keys. The player here comes first.
    pub(super) fn target_media_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = &mut self.target else { return };
        let is_free = self.video.is_none() && !cfg!(mobile);
        let Some(item) = target.item.as_ref().filter(|_| is_free) else {
            target.media_keys = None;
            return;
        };
        let (keys, shown) = target
            .media_keys
            .get_or_insert_with(|| (MediaKeys::new(window), String::new()));
        if *shown != item.id
            && let Some(client) = self.client.clone()
        {
            shown.clone_from(&item.id);
            // Its picture can take a while.
            keys.show_title(item, &media_keys::icon(&self.cache_dir));
            let (item, cache) = (item.clone(), self.cache_dir.clone());
            let task = cx.background_spawn(async move {
                let url = browse::artwork(&client, &item, false, jfc_core::store::EpisodeArtwork::Still);
                let (_, picture) = media_keys::picture(&cache, &client, url);
                (item, picture)
            });
            cx.spawn(async move |this, cx| {
                let (item, picture) = task.await;
                let _ = this.update(cx, |app, _| {
                    let target = app.target.as_mut();
                    if let Some((keys, shown)) = target.and_then(|target| target.media_keys.as_mut())
                        && *shown == item.id
                    {
                        keys.show_title(&item, &picture);
                    }
                });
            })
            .detach();
        }
        let volume = target.state["VolumeLevel"].as_f64().unwrap_or(100.);
        keys.show_position(target.position, target.state["IsPaused"] == true, volume);
        for event in keys.events.try_iter().collect::<Vec<_>>() {
            let is_paused = target.is_on("IsPaused");
            match event {
                MediaControlEvent::SetVolume(volume) => target.set_volume((volume * 100.).clamp(0., 100.)),
                MediaControlEvent::Raise => {
                    #[cfg(not(mobile))]
                    cx.defer_in(window, |app, window, cx| app.show_from_tray(window, cx));
                }
                MediaControlEvent::Quit => window.remove_window(),
                event => {
                    let playback = &self.settings.playback;
                    if let Some(order) = Order::of(&event, is_paused, target.position, playback) {
                        target.run(order);
                    }
                }
            }
            cx.notify();
        }
    }

    pub(super) fn target_bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let target = self.target.as_ref()?;
        let narrow = window.viewport_size().width / window.rem_size() < 36.;
        let button = |command: &'static str, icon: IconName, label: &'static str| {
            div()
                // "Play on" in the header has its name as the id. With the same one here this button gets no click.
                .id(SharedString::from(format!("target-{command}")))
                .size_10()
                .flex_shrink_0()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .map(|d| Part::BarButton.on(d).rounded_full())
                .hover(|s| s.bg(veil(0xffffff30)))
                .child(Icon::new(icon).size_5())
                .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
                .on_click(cx.listener(move |app, _, window, cx| match &app.target {
                    Some(target) if command != "Play on" => target.send(command),
                    _ => app.shortcut(command, window, cx),
                }))
        };
        let mut row = div()
            .flex()
            .items_center()
            .gap_1()
            .px_3()
            .py_2()
            .map(clear_bottom)
            .child(button("Play on", IconName::Cast, t!("Play on")));
        let Some(item) = &target.item else {
            return Some(
                Part::Bar
                    .dress(div().bg(panel(0x101319)))
                    .flex_shrink_0()
                    .text_sm()
                    .child(row.child(div().flex_1().min_w_0().truncate().child(target.name.clone()))),
            );
        };
        let cover = self
            .client
            .as_ref()
            .and_then(|client| browse::artwork(client, item, false, self.store.get().ui.episode_artwork))
            .and_then(|url| self.artwork(url));
        let title = match &item.series_name {
            Some(series) => format!("{series} · {}", item.name),
            None => item.name.clone(),
        };
        let paused = target.state["IsPaused"] == true;
        let muted = target.state["IsMuted"] == true;
        row = row
            .when_some(cover, |d, cover| {
                d.child(
                    img(cover)
                        .size_10()
                        .flex_shrink_0()
                        .object_fit(ObjectFit::Cover)
                        .rounded_md(),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_2()
                    .child(div().truncate().child(title))
                    .child(div().truncate().opacity(faint(0.7)).child(target.name.clone())),
            )
            .child(button("Playing/PreviousTrack", IconName::SkipBack, t!("Previous")))
            .child(button(
                "Playing/PlayPause",
                if paused { IconName::Play } else { IconName::Pause },
                if paused { t!("Play") } else { t!("Pause") },
            ))
            .child(button("Playing/NextTrack", IconName::SkipForward, t!("Next")))
            .when(!narrow, |d| {
                d.child(div().px_2().child(format!(
                    "{} / {}",
                    player::timestamp(target.position),
                    player::timestamp(item.duration().unwrap_or_default())
                )))
            })
            .child(button(
                "Command/ToggleMute",
                if muted { IconName::VolumeX } else { IconName::Volume2 },
                if muted { t!("Unmute") } else { t!("Mute") },
            ))
            .when(!narrow, |d| {
                d.child(
                    div()
                        .w_24()
                        .child(Slider::new(&target.volume).accessibility_label(t!("Volume"))),
                )
            })
            .child(button("Playing/Stop", IconName::Close, t!("Stop")));
        Some(
            Part::Bar
                .dress(div().bg(panel(0x101319)))
                .flex_shrink_0()
                .text_sm()
                .child(
                    div().px_5().pt_2().child(
                        Slider::new(&target.seek)
                            .disabled(target.state["CanSeek"] != true)
                            .accessibility_label(t!("Position")),
                    ),
                )
                .child(row),
        )
    }

    /// Keeps one connection to the server. A message only goes to one connection of a device, so there is none while the
    /// one of SyncPlay is open, which hands on what concerns the pages.
    pub(super) fn follow_connection(&mut self) {
        let is_controlled = self.store.get().playback.remote_control;
        let is_here = is_controlled || !self.live.is_away;
        let is_wanted = is_here && self.group.is_none() && self.rename.is_none();
        let Some(client) = self.client.clone().filter(|_| is_wanted) else {
            self.remote = None;
            return;
        };
        let is_same = |remote: &Remote| remote.is_controlled == is_controlled;
        if self.remote.as_ref().is_some_and(is_same) {
            return;
        }
        if self.remote.is_some() {
            self.live.reconnect();
        }
        self.remote = Some(Remote::new(client, is_controlled));
    }

    pub(super) fn remote_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_connection();
        let Some(remote) = &self.remote else { return };
        let events = remote.events.clone();
        for (event, result) in events.try_iter().take(32) {
            if let SocketEvent::Command(command) = &event
                && matches!(
                    command.name.as_str(),
                    "ToggleFullscreen"
                        | "DisplayMessage"
                        | "Back"
                        | "GoHome"
                        | "GoToSettings"
                        | "GoToSearch"
                        | "DisplayContent"
                )
            {
                self.close_screensaver(window, cx);
            }
            match event {
                SocketEvent::SignedOut if self.doubts_server(cx) => break,
                SocketEvent::SignedOut => {
                    self.shortcut("Select Server", window, cx);
                    self.notice = t!("Session expired").into();
                    break;
                }
                event @ (SocketEvent::Connected
                | SocketEvent::LibraryChanged(_)
                | SocketEvent::UserDataChanged(_)
                | SocketEvent::Other { .. }) => self.live_event(event),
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
                    let sent = Sent::new(items, index);
                    let next = play.play_command == "PlayNext";
                    if (next || play.play_command == "PlayLast")
                        && let Some(session) = self.video.as_ref().and_then(|v| v.session.as_ref())
                    {
                        // Photos and books have no place in the queue.
                        if let Sent::Queue(items, _) = sent {
                            session.edit_queue(|q| if next { q.play_next(items) } else { q.append(items) });
                        }
                    } else if matches!(play.play_command.as_str(), "PlayNow" | "PlayNext" | "PlayLast" | "") {
                        self.play_sent(
                            sent,
                            PlayOptions {
                                start: play.start_position_ticks.unwrap_or_default().max(0) as f64 / 10_000_000.,
                                media_source_id: play.media_source_id,
                                audio_stream_index: play.audio_stream_index,
                                subtitle_stream_index: play.subtitle_stream_index,
                                sync_entry: None,
                                paused: false,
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
                        "Pause" => video.pause(),
                        "Unpause" => video.player.set_paused(false),
                        "PlayPause" => video.key("space", window),
                        "Seek" => {
                            if let Some(t) = request.seek_position_ticks {
                                video.seek(t.max(0) as f64 / 10_000_000.)
                            }
                        }
                        "NextTrack" => video.key("next", window),
                        "PreviousTrack" => video.key("previous", window),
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
                        "Back" if !self.watching() => {
                            if !self.close_dialog() && !self.phone_back(cx) {
                                self.back(cx);
                            }
                        }
                        "GoHome" | "GoToSettings" | "GoToSearch" if !self.watching() => self.shortcut(
                            match cmd.name.as_str() {
                                "GoHome" => "Home",
                                "GoToSearch" => "Search",
                                _ => "Settings",
                            },
                            window,
                            cx,
                        ),
                        "DisplayContent" if !self.watching() && !arg("ItemId").is_empty() => {
                            self.open_shown(arg("ItemId").into(), cx)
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

    /// Plays a queue, shows photos as a slideshow if there are more than one, and opens a book.
    fn play_sent(&mut self, sent: Sent, options: PlayOptions, window: &mut Window, cx: &mut Context<Self>) {
        if let Sent::Queue(items, index) = sent {
            return self.play_from(items, index, options, window, cx);
        }
        // A song goes on.
        if let Some(video) = self.video.as_mut().filter(|video| !video.minimized) {
            video.key("stop", window);
        }
        self.close_screensaver(window, cx);
        self.close_photos(cx);
        self.close_reader(cx);
        match sent {
            Sent::Photos(photos, first) => self.open_photos(photos, &first, true, window, cx),
            Sent::Book(book) => self.open_reader(*book, false, window, cx),
            Sent::Queue(..) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Item, Order, Playback, Sent};
    use serde_json::json;
    use souvlaki::{MediaControlEvent as Event, MediaPosition, SeekDirection::*};
    use std::time::Duration;

    #[test]
    fn the_media_keys_of_a_desktop_reach_the_other_device() {
        let playback = Playback {
            seek_back: 10.,
            seek_forward: 45.,
            ..Default::default()
        };
        let paused = |event, is_paused| Order::of(&event, is_paused, 60., &playback);
        let order = |event| paused(event, false);
        let pause = Some(Order::Press("Playing/PlayPause"));
        assert_eq!([order(Event::Toggle), order(Event::Pause)], [pause, pause]);
        assert_eq!(paused(Event::Play, true), pause);
        // One order goes out for both, so here it would do the opposite.
        assert_eq!([order(Event::Play), paused(Event::Pause, true)], [None, None]);
        assert_eq!(order(Event::Next), Some(Order::Press("Playing/NextTrack")));
        assert_eq!(order(Event::Previous), Some(Order::Press("Playing/PreviousTrack")));
        assert_eq!(order(Event::Stop), Some(Order::Press("Playing/Stop")));
        assert_eq!(order(Event::Seek(Forward)), Some(Order::Move(45.)));
        assert_eq!(order(Event::Seek(Backward)), Some(Order::Move(-10.)));
        let time = Duration::from_secs;
        assert_eq!(order(Event::SeekBy(Backward, time(5))), Some(Order::Move(-5.)));
        assert_eq!(
            order(Event::SetPosition(MediaPosition(time(90)))),
            Some(Order::Move(30.))
        );
        assert_eq!(order(Event::OpenUri("https://example.com".into())), None);
    }

    #[test]
    fn photos_and_books_from_another_device_are_not_played() {
        let item = |text: &str| -> Item {
            let (kind, id) = text.split_once(' ').unwrap();
            serde_json::from_value(json!({"Id": id, "Type": kind})).unwrap()
        };
        let sent = |texts: &[&str], index| {
            let ids = |items: Vec<Item>| items.into_iter().map(|item| item.id.clone()).collect::<String>();
            match Sent::new(texts.iter().copied().map(item).collect(), index) {
                Sent::Photos(items, first) => format!("photos {} from {first}", ids(items)),
                Sent::Book(book) => format!("book {}", book.id),
                Sent::Queue(items, index) => format!("queue {} from {index}", ids(items)),
            }
        };
        let album = ["Video a", "Photo b", "Photo c", "Video d"];
        assert_eq!(sent(&album, 2), "photos abcd from c");
        assert_eq!(sent(&album, 0), "queue ad from 0");
        assert_eq!(sent(&album, 3), "queue ad from 1");
        assert_eq!(sent(&["Book a", "Book b"], 1), "book b");
        assert_eq!(sent(&["Audio a", "AudioBook b"], 1), "queue ab from 1");
    }
}
