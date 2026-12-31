use super::*;
use gpui_kit::component::input::Input;
use jfc_core::api::SocketEvent;
use jiff::Timestamp;
use serde_json::{Value, json};
use ui::button;

#[derive(Clone)]
pub(super) struct Control {
    tx: flume::Sender<(&'static str, Value)>,
    pub entry: String,
}

impl Control {
    pub fn send(&self, action: &'static str, data: Value) {
        let _ = self.tx.send((action, data));
    }
    pub fn seek(&self, position: f64) {
        self.send("Seek", json!({"PositionTicks":(position.max(0.)*10_000_000.) as i64}));
    }
}

enum Update {
    Joined(Value),
    Clock(i64),
    Queue(Box<Item>, String, f64),
    Command(Value),
    Live(SocketEvent),
    Left(String),
}

pub(super) struct Group {
    pub name: String,
    pub joined: bool,
    pub participants: String,
    pub control: Control,
    updates: flume::Receiver<Update>,
    clock: i64,
    buffering: Option<bool>,
    pending: Option<Value>,
    latest: i64,
    anchor: Option<(i64, f64)>,
    check_at: i64,
    seek_until: i64,
}

impl Drop for Group {
    fn drop(&mut self) {
        self.control.send("Leave", Value::Null);
    }
}

/// The names of the people in a group.
fn participants(group: &Value) -> String {
    let names = group["Participants"].as_array().into_iter().flatten();
    names.filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
}

/// The groups that the server knows, each with its id, its name and the people in it.
pub(super) fn groups(list: &Value) -> impl Iterator<Item = (String, String, String)> {
    list.as_array().into_iter().flatten().filter_map(|group| {
        let id = group["GroupId"].as_str()?.to_owned();
        let name = group["GroupName"].as_str().unwrap_or(t!("Group")).to_owned();
        Some((id, name, participants(group)))
    })
}

fn millis(v: &Value) -> Option<i64> {
    Some(v.as_str()?.parse::<Timestamp>().ok()?.as_millisecond())
}

impl Group {
    /// The others in the group.
    pub fn people(&self, me: &str) -> String {
        let people = self.participants.split(", ").filter(|name| *name != me);
        people.collect::<Vec<_>>().join(", ")
    }

    pub(super) fn connect(client: Client, name: String, id: Option<String>) -> Self {
        let (tx, rx) = flume::unbounded::<(&'static str, Value)>();
        let (send, updates) = flume::unbounded();
        let control = Control {
            tx,
            entry: String::new(),
        };
        let request = if let Some(id) = id {
            ("Join", json!({"GroupId":id}))
        } else {
            ("New", json!({"GroupName":name}))
        };
        std::thread::spawn(move || {
            let socket = client.event_socket(false);
            let mut membership = false;
            let mut run = || -> Result<(), String> {
                if !matches!(
                    socket.events.recv_timeout(Duration::from_secs(12)),
                    Ok(SocketEvent::Connected)
                ) {
                    return Err(t!("Could not connect to SyncPlay").into());
                }
                if send.is_disconnected() {
                    return Ok(());
                }
                let call = |action: &str, data: &Value| {
                    client
                        .request(
                            "POST",
                            &format!("SyncPlay/{action}"),
                            &[],
                            (!data.is_null()).then_some(data),
                        )
                        .map_err(|e| e.to_string())
                };
                call(request.0, &request.1)?;
                membership = true;
                let mut ping = std::time::Instant::now();
                let mut joined = false;
                let mut group_id = String::new();
                let mut last_entry = String::new();
                let mut last_update = None;
                loop {
                    if !joined && ping.elapsed() > Duration::from_secs(12) {
                        return Err(t!("SyncPlay did not confirm the group").into());
                    }
                    while let Ok((action, data)) = rx.try_recv() {
                        if action == "Leave" {
                            return Ok(());
                        }
                        call(action, &data)?;
                    }
                    if send.is_disconnected() {
                        return Ok(());
                    }
                    let event = match socket.events.recv_timeout(Duration::from_millis(25)) {
                        Ok(SocketEvent::Disconnected | SocketEvent::SignedOut)
                        | Err(flume::RecvTimeoutError::Disconnected) => return Err(t!("SyncPlay disconnected").into()),
                        Ok(SocketEvent::Other { kind, data }) => Some((kind, data)),
                        Ok(event) => {
                            let _ = send.send(Update::Live(event));
                            None
                        }
                        Err(_) => None,
                    };
                    if let Some((kind, data)) = event {
                        if joined && data["GroupId"].as_str().is_some_and(|id| id != group_id) {
                            continue;
                        }
                        let payload = &data["Data"];
                        match (kind.as_str(), data["Type"].as_str().unwrap_or_default()) {
                            ("SyncPlayGroupUpdate", "GroupJoined" | "GroupUpdate") => {
                                group_id = payload["GroupId"].as_str().unwrap_or_default().to_string();
                                let _ = send.send(Update::Joined(payload.clone()));
                            }
                            ("SyncPlayGroupUpdate", "GroupLeft" | "NotInGroup") => {
                                membership = false;
                                return Ok(());
                            }
                            (
                                "SyncPlayGroupUpdate",
                                "GroupDoesNotExist"
                                | "LibraryAccessDenied"
                                | "SyncPlayIsDisabled"
                                | "GroupAccessDenied",
                            ) => return Err(t!("Unable to join this SyncPlay group").into()),
                            ("SyncPlayGroupUpdate", "PlayQueue") => {
                                let updated = payload["LastUpdate"].as_str().and_then(|d| d.parse::<Timestamp>().ok());
                                if updated.is_some() && updated <= last_update {
                                    continue;
                                }
                                last_update = updated;
                                let Some(index) = payload["PlayingItemIndex"].as_u64() else {
                                    continue;
                                };
                                let entry = &payload["Playlist"][index as usize];
                                let Some(key) = entry["PlaylistItemId"].as_str() else {
                                    continue;
                                };
                                if key == last_entry {
                                    continue;
                                }
                                let Some(id) = entry["ItemId"].as_str() else { continue };
                                let item = client.item(id).map_err(|e| e.to_string())?;
                                last_entry = key.to_string();
                                let start = payload["StartPositionTicks"].as_f64().unwrap_or_default() / 10_000_000.;
                                let _ = send.send(Update::Queue(Box::new(item), last_entry.clone(), start));
                            }
                            ("SyncPlayCommand", _) => {
                                if data["Command"] == "Stop" {
                                    last_entry.clear();
                                }
                                let _ = send.send(Update::Command(data));
                            }
                            _ => {}
                        }
                    }
                    if (!joined && !group_id.is_empty()) || (joined && ping.elapsed() > Duration::from_secs(30)) {
                        joined = true;
                        ping = std::time::Instant::now();
                        let before = Timestamp::now().as_millisecond();
                        if let Ok(time) = client.request("GET", "TimeSync/GetUtcTime", &[], None)
                            && let (Some(received), Some(sent)) = (
                                millis(&time["RequestReceptionTime"]),
                                millis(&time["ResponseTransmissionTime"]),
                            )
                        {
                            let after = Timestamp::now().as_millisecond();
                            let _ = send.send(Update::Clock(((received - before) + (sent - after)) / 2));
                            let _ = call("Ping", &json!({"Ping":(after-before-(sent-received)).max(0)}));
                        }
                    }
                }
            };
            let result = run();
            if membership {
                let _ = client.request("POST", "SyncPlay/Leave", &[], None);
            }
            let _ = send.send(Update::Left(result.err().unwrap_or_default()));
        });
        Self {
            name,
            joined: false,
            participants: String::new(),
            control,
            updates,
            clock: 0,
            buffering: None,
            pending: None,
            latest: 0,
            anchor: None,
            check_at: 0,
            seek_until: 0,
        }
    }
}

impl Desktop {
    /// Joins a group. Without an id a new one gets this name.
    pub(super) fn enter_group(&mut self, name: String, id: Option<String>) {
        if let Some(client) = self.client.clone() {
            self.group = Some(Group::connect(client, name, id));
        }
    }

    pub(super) fn sync_picker(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut view = div().id("syncplay").size_full().overflow_y_scroll().p_8().child(headed(
            Part::FormHeading,
            div().text_2xl().mb_4(),
            "SyncPlay",
        ));
        if let Some(group) = &self.group {
            return view
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(group.name.clone())
                        .child(group.participants.clone())
                        .child(if group.joined {
                            t!("Connected")
                        } else {
                            t!("Connecting...")
                        })
                        .child(
                            button("leave", t!("Leave group")).on_click(cx.listener(|app, _, _, cx| {
                                app.group = None;
                                app.reload(cx);
                            })),
                        ),
                )
                .into_any_element();
        }
        let mut tools = div().flex().items_center().gap_3().flex_wrap();
        if self.policy.sync_play_access == "CreateAndJoinGroups" {
            let input = window.use_keyed_state("group-name", cx, |window, cx| {
                InputState::new(window, cx).placeholder(t!("Group name"))
            });
            tools = tools
                .child(div().w(rems(18.)).child(Part::Field.on(Input::new(&input))))
                .child(
                    button("new-group", t!("Create group")).on_click(cx.listener(move |app, _, _, cx| {
                        let name = input.read(cx).value().trim().to_owned();
                        if name.is_empty() {
                            app.notice = t!("Enter a group name").into();
                        } else {
                            app.notice.clear();
                            app.enter_group(name, None);
                        }
                        cx.notify();
                    })),
                );
        }
        view = view
            .child(tools.child(button("refresh", t!("Refresh")).on_click(cx.listener(|app, _, _, cx| app.reload(cx)))));
        if let Some(list) = self.content.server_data.as_array() {
            if list.is_empty() {
                view = view.child(div().mt_4().child(t!("No groups")));
            }
            for (i, (id, name, participants)) in groups(&self.content.server_data).enumerate() {
                view = view.child(
                    div()
                        .mt_3()
                        .rounded_md()
                        .p_4()
                        .flex()
                        .items_center()
                        .gap_4()
                        .bg(veil(0x80808018))
                        .child(name.clone())
                        .child(div().flex_1().opacity(faint(0.7)).child(participants))
                        .child(
                            button(("join", i), t!("Join")).on_click(cx.listener(move |app, _, _, cx| {
                                app.enter_group(name.clone(), Some(id.clone()));
                                cx.notify();
                            })),
                        ),
                );
            }
        }
        view.into_any_element()
    }

    pub(super) fn sync_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut group) = self.group.take() else { return };
        for update in group.updates.try_iter() {
            match update {
                Update::Joined(info) => {
                    group.joined = true;
                    group.participants = participants(&info);
                    if let Some(name) = info["GroupName"].as_str() {
                        group.name = name.to_owned();
                    }
                }
                Update::Clock(offset) => group.clock = offset,
                Update::Queue(item, entry, start) => {
                    group.control.entry = entry;
                    group.buffering = None;
                    group.anchor = None;
                    group.seek_until = 0;
                    group.pending = None;
                    self.play_from(
                        vec![*item],
                        0,
                        PlayOptions {
                            sync_entry: Some(group.control.entry.clone()),
                            start,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    if let Some(video) = &mut self.video {
                        video.sync = Some(group.control.clone());
                    } else {
                        return;
                    }
                }
                Update::Command(cmd) => {
                    let emitted = millis(&cmd["EmittedAt"]).unwrap_or_default();
                    if emitted < group.latest
                        || (cmd["Command"] != "Stop" && cmd["PlaylistItemId"] != group.control.entry)
                    {
                        continue;
                    }
                    group.latest = emitted;
                    group.pending = Some(cmd);
                }
                Update::Live(event) => self.live_event(event),
                Update::Left(reason) => {
                    if let Some(video) = &mut self.video {
                        video.sync = None;
                        if let Some(session) = &video.session {
                            session.leave_group();
                        }
                    }
                    self.notice = reason;
                    self.tv_follow_group(cx);
                    cx.notify();
                    return;
                }
            }
            cx.notify();
        }
        if let Some(video) = &mut self.video
            && video.sync.is_some()
        {
            let state = video.player.state();
            let now = Timestamp::now().as_millisecond() + group.clock;
            let current = video
                .session
                .as_ref()
                .and_then(|s| s.now_playing())
                .is_some_and(|n| n.sync_entry.as_ref() == Some(&group.control.entry));
            let loaded = current && state.loaded && !state.ended;
            if loaded && group.seek_until != 0 && now >= group.seek_until && !state.seeking {
                group.seek_until = 0;
                group.buffering = Some(true);
            }
            if loaded && group.buffering != Some(state.buffering) {
                let starting = group.buffering.is_none();
                if starting {
                    video.player.set_paused(true);
                }
                group.buffering = Some(state.buffering);
                group.control.send(
                    if state.buffering { "Buffering" } else { "Ready" },
                    json!({
                        "When":Timestamp::from_millisecond(now).unwrap_or_else(|_|Timestamp::now()).to_string(),
                        "PositionTicks":(state.position*10_000_000.) as i64,
                        "IsPlaying":!starting && !state.paused,
                        "PlaylistItemId":group.control.entry
                    }),
                );
            }
            if let Some(cmd) = &group.pending {
                let when = millis(&cmd["When"]).unwrap_or(now);
                if now >= when && (loaded || cmd["Command"] == "Stop") {
                    let position = cmd["PositionTicks"].as_f64().map(|t| t / 10_000_000.);
                    match cmd["Command"].as_str() {
                        Some("Unpause") => {
                            if let Some(p) = position
                                && (p + (now - when) as f64 / 1000. - state.position).abs() > 0.15
                            {
                                video.player.seek(p + (now - when) as f64 / 1000.);
                            }
                            group.anchor = position.map(|p| (when, p));
                            group.check_at = now + 2500;
                            // Nobody watches after leaving the app or during a call. "Play" gets the group's place from
                            // the server then.
                            let is_there = !cfg!(mobile) || video.track.is_some() || window.is_visible();
                            if is_there && !video.is_silenced() {
                                video.player.set_paused(false);
                            }
                        }
                        Some("Pause" | "Seek") => {
                            group.anchor = None;
                            if cmd["Command"] == "Seek" {
                                group.seek_until = now + 200;
                            }
                            video.player.set_paused(true);
                            if let Some(p) = position {
                                video.player.seek(p);
                            }
                        }
                        Some("Stop") => {
                            video.sync = None;
                            video.key("stop", window);
                        }
                        _ => {}
                    }
                    group.pending = None;
                }
            } else if let Some((when, position)) = group.anchor
                && loaded
                && !state.seeking
                && !state.buffering
                && !state.paused
                && now >= group.check_at
            {
                let target = position + (now - when) as f64 / 1000.;
                if (target - state.position).abs() > 0.45 {
                    video.player.seek(target);
                }
                group.check_at = now + 2500;
            }
        }
        self.group = Some(group);
    }
}
