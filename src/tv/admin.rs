//! The administration of the server on a TV. Four of its sections are groups, like those of the settings. The others
//! need a keyboard and stay on a computer or a phone.
use super::{
    entry::{Entry, INSET, LINE_LOOK, Own, What},
    guide::{day_name, now},
    list::{Action, Line},
    settings::Side,
    *,
};
use jfc_core::api::TICKS_PER_SECOND;
use jiff::{Timestamp, tz::TimeZone};
use serde_json::Value;
use std::rc::Rc;

/// The section of the administration, and the name and the sign of its group.
const GROUPS: [(&str, &str, IconName); 4] = [
    ("Sessions", texts!("Plays now"), IconName::CirclePlay),
    ("Overview", texts!("Server"), IconName::Server),
    ("Scheduled Tasks", texts!("Tasks"), IconName::CalendarClock),
    ("Activity", texts!("Activity"), IconName::Activity),
];
pub(crate) const RESTART: &str = texts!("Restart the server");
pub(crate) const SHUT_DOWN: &str = texts!("Shut down the server");
/// The space to the right of the lines.
const END: f32 = 122.;
/// The height of a line with a picture, and of one with only a name and a bar.
const PICTURE: f32 = 136.;
const BAR: f32 = 124.;
/// A line that is not as wide as this has no picture.
const ROOM: f32 = 1000.;

/// The group of a section, if a TV has it.
pub(super) fn place(section: &str) -> Option<usize> {
    GROUPS.iter().position(|(known, ..)| *known == section)
}

/// The id of a device, a task or an entry of the activity, which has a number.
pub(crate) fn id_of(row: &Value) -> String {
    row["Id"].as_str().map_or_else(|| row["Id"].to_string(), str::to_owned)
}

pub(crate) fn rows_of(data: &Value) -> &[Value] {
    let rows = data.as_array().or_else(|| data["Items"].as_array());
    rows.map_or(&[], Vec::as_slice)
}

pub(crate) fn text_of<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or_default()
}

pub(crate) fn plays(session: &Value) -> bool {
    session["NowPlayingItem"].is_object()
}

/// "Demo, Living Room"
pub(crate) fn device(session: &Value) -> String {
    let names = ["UserName", "DeviceName"].map(|key| text_of(session, key));
    let names = names.into_iter().filter(|name| !name.is_empty());
    names.collect::<Vec<_>>().join(", ")
}

/// How the server sends what plays on a device.
pub(crate) fn way(session: &Value) -> String {
    if session["PlayState"]["IsPaused"] == true {
        return t!("Paused").into();
    }
    let info = &session["TranscodingInfo"];
    let format = |key| text_of(info, key).to_uppercase();
    let (video, audio) = (format("VideoCodec"), format("AudioCodec"));
    if session["PlayState"]["PlayMethod"] == "DirectPlay" {
        t!("Direct").into()
    } else if info["IsVideoDirect"] == false && !video.is_empty() {
        match info["Bitrate"].as_f64().filter(|rate| *rate > 0.) {
            Some(rate) => {
                // "8" and "0.6"
                let digits = usize::from(rate < 1e6);
                let rate = number(rate / 1e6, digits);
                t!("Converts to %{format}, %{rate} Mbps", format = video, rate = rate)
            }
            None => t!("Converts to %{format}", format = video),
        }
    } else if info["IsAudioDirect"] == false && !audio.is_empty() {
        t!("Converts the sound to %{format}", format = audio)
    } else if info.is_null() && session["PlayState"]["PlayMethod"] == "Transcode" {
        t!("Converts").into()
    } else {
        t!("Direct").into()
    }
}

/// "Today, 20:30"
pub(crate) fn when(time: &Value) -> Option<String> {
    let time: Timestamp = time.as_str()?.parse().ok()?;
    let clock = time.to_zoned(TimeZone::system()).strftime(clock_format()).to_string();
    let day = day_name(time.as_second(), now());
    Some(t!("%{day}, %{time}", day = day, time = clock))
}

/// When a task has run, or that it has failed.
pub(crate) fn last_run(task: &Value) -> String {
    let last = &task["LastExecutionResult"];
    match last["Status"].as_str() {
        Some("Completed") => when(&last["EndTimeUtc"]).unwrap_or_default(),
        Some(status) => language::server_word(status),
        None => language::server_word(text_of(task, "State")),
    }
}

/// What can be done with a device or a task, by the names of `Client::admin_action`.
fn actions(section: &str, row: &Value) -> &'static [(&'static str, IconName)] {
    const PLAYING: [(&str, IconName); 2] = [
        (texts!("Pause"), IconName::Pause),
        (texts!("Stop playback"), IconName::Square),
    ];
    const PAUSED: [(&str, IconName); 2] = [
        (texts!("Unpause"), IconName::Play),
        (texts!("Stop playback"), IconName::Square),
    ];
    match (section, text_of(row, "State")) {
        ("Sessions", _) if row["SupportsRemoteControl"] != true => &[],
        ("Sessions", _) if row["PlayState"]["IsPaused"] == true => &PAUSED,
        ("Sessions", _) => &PLAYING,
        ("Scheduled Tasks", "Idle") => &[(texts!("Run"), IconName::Play)],
        ("Scheduled Tasks", "Running") => &[(texts!("Stop"), IconName::Square)],
        _ => &[],
    }
}

/// A line with a bar, and with a picture for what plays.
struct Row {
    picture: Option<(Option<Arc<Image>>, IconName)>,
    name: String,
    below: String,
    percent: Option<f32>,
    right: String,
}

impl Row {
    fn entry(self, id: String, run: Rc<Action>) -> Entry {
        let picture = self
            .picture
            .as_ref()
            .map(|(picture, _)| picture.as_ref().map(Arc::as_ptr));
        let percent = self.percent.map(f32::to_bits);
        let (name, right) = (self.name.clone(), self.right.clone());
        let own = Own {
            height: if self.picture.is_some() { PICTURE } else { BAR },
            key: key((picture, &self.name, &self.below, percent, &self.right)),
            run: Some(run),
            draw: Rc::new(move |app, is_selected, width| self.draw(app, is_selected, width)),
        };
        Entry {
            id,
            ..Entry::new(&name, What::Own(own)).value(right)
        }
    }

    fn draw(&self, app: &Desktop, is_selected: bool, width: f32) -> Div {
        let paint = &app.tv.paint;
        let soft = |selected: f32, other: f32| {
            if is_selected {
                paint.on_fill.opacity(selected)
            } else {
                paint.dim(other)
            }
        };
        // A large interface has more use for the words.
        let picture = self.picture.as_ref().filter(|_| width >= ROOM);
        let picture = picture.map(|(picture, icon)| {
            let frame = div().w(u(170.)).h(u(96.)).flex_none().rounded(u(10.)).overflow_hidden();
            let frame = frame.bg(soft(0.1, 0.1)).flex().items_center().justify_center();
            match picture.clone() {
                Some(picture) => frame.child(img(picture).size_full().rounded(u(10.)).object_fit(ObjectFit::Cover)),
                None => {
                    let icon = Icon::new(*icon).size(u(44.));
                    frame.text_color(soft(0.4, 0.25)).child(icon)
                }
            }
        });
        let below = (!self.below.is_empty()).then(|| {
            let below = div().truncate().text_size(u(25.)).line_height(u(34.));
            let below = below.font_weight(FontWeight::NORMAL).text_color(soft(0.75, 0.55));
            below.child(self.below.clone())
        });
        let bar = self.percent.map(|percent| {
            // Some themes have a white accent, and the selected line is white.
            let is_visible = !is_selected || (paint.accent.l - paint.fill.l).abs() > 0.3;
            let color = if is_visible { paint.accent } else { paint.on_fill };
            let full = div().h_full().w(relative(percent / 100.)).bg(color);
            let bar = div().mt(u(if self.picture.is_some() { 10. } else { 14. })).h(u(7.));
            let bar = bar.w(u(620.)).max_w_full().rounded_full().overflow_hidden();
            bar.bg(soft(0.22, 0.22)).child(full)
        });
        let name = div().truncate().line_height(u(40.)).child(self.name.clone());
        let words = div().flex_1().min_w_0().child(name).children(below).children(bar);
        let right = div().flex_none().max_w(relative(0.5)).truncate().text_size(u(27.));
        let right = right.font_weight(FontWeight::NORMAL).text_color(soft(0.75, 0.6));
        let row = div()
            .rounded(u(16.))
            .px(u(INSET))
            .gap(u(30.))
            .flex()
            .items_center()
            .text_size(u(30.));
        let row = calm(app.styles.look(row, LINE_LOOK).rounded(u(16.)), paint);
        button(row, paint, is_selected)
            .children(picture)
            .child(words)
            .child(right.child(self.right.clone()))
    }
}

/// A sentence between the lines, with this space above it.
fn sentence(text: String, height: f32, above: f32, strength: f32) -> Entry {
    let own = Own {
        height,
        key: key(&text),
        run: None,
        draw: Rc::new(move |app, _, _| {
            let words = div().px(u(INSET)).pt(u(above)).text_size(u(28.)).line_height(u(38.));
            let words = words.text_color(app.tv.paint.dim(strength));
            words.child(div().truncate().child(text.clone()))
        }),
    };
    Entry::new("", What::Own(own))
}

impl Desktop {
    /// The left side of the page, if it is the one about the server.
    pub(super) fn tv_server_side(&self) -> Option<Side> {
        let Page::Admin(section) = self.page else { return None };
        Some(Side {
            title: t!("Administration"),
            groups: GROUPS.map(|(_, name, icon)| (t(name), icon)).into(),
            at: place(section)?,
            note: Some(t!(
                "Users, libraries, plugins and the settings of the server are on a computer or a phone."
            )),
        })
    }

    pub(super) fn tv_section_end(&self) -> Option<f32> {
        matches!(self.page, Page::Admin(_)).then_some(END)
    }

    pub(super) fn tv_open_section(&mut self, group: usize, cx: &mut Context<Self>) {
        self.page = Page::Admin(GROUPS[group].0);
        self.reload(cx);
    }

    /// The lines at the right side.
    pub(super) fn tv_section_lines(&self, section: &'static str) -> Vec<Entry> {
        let data = &self.content.server_data;
        // Without the server nobody is one until it is back.
        if !self.policy.is_administrator && !self.is_away() {
            return vec![Entry::note(t!("Administrator access required"), true)];
        }
        match section {
            // These orders do not need the answer of the server.
            "Overview" => self.tv_power_lines(),
            _ if data.is_null() && self.tv.has_failed => vec![Entry::note(t(NOT_LOADED), true)],
            _ if data.is_null() => vec![Entry::note(t!("Loading..."), false)],
            "Sessions" => self.tv_playing_lines(rows_of(data)),
            "Scheduled Tasks" => self.tv_task_lines(rows_of(data)),
            _ => {
                let line = |entry: &Value| {
                    let texts = ["Overview", "ShortOverview"].map(|key| text_of(entry, key));
                    let about = texts.into_iter().find(|text| !text.is_empty());
                    let (id, open) = Self::tv_open_subject(entry);
                    Entry {
                        id,
                        ..Entry::press(text_of(entry, "Name"), move |app, _, cx| open(app, cx))
                            .about(about.unwrap_or_default())
                            .value(when(&entry["Date"]).unwrap_or_default())
                    }
                };
                rows_of(data).iter().map(line).collect()
            }
        }
    }

    /// The id of a row, and what opens its list.
    fn tv_open_subject(row: &Value) -> (String, impl Fn(&mut Self, &mut Context<Self>) + 'static) {
        let id = id_of(row);
        let subject = id.clone();
        let open = move |app: &mut Self, cx: &mut Context<Self>| {
            app.tv.subject.clone_from(&subject);
            app.tv_open_list(Kind::Server, cx);
        };
        (id, open)
    }

    fn tv_playing_lines(&self, sessions: &[Value]) -> Vec<Entry> {
        let (mut playing, idle): (Vec<_>, Vec<_>) = sessions.iter().partition(|session| plays(session));
        // The server sends the one first that was active last, which changes all the time.
        playing.sort_by_cached_key(|session| (device(session), id_of(session)));
        let line = |session: &&Value| {
            let item: Item = serde_json::from_value(session["NowPlayingItem"].clone()).unwrap_or_default();
            let picture = self.picture_url(&item, true).and_then(|url| self.artwork(url));
            let position = session["PlayState"]["PositionTicks"].as_f64().unwrap_or_default();
            let length = item.run_time_ticks.filter(|length| *length > 0);
            let row = Row {
                picture: Some((picture, card::icon(&item))),
                name: downloads::short_name(&item),
                below: device(session),
                percent: length.map(|length| (position / length as f64 * 100.).clamp(0., 100.) as f32),
                right: way(session),
            };
            let (id, open) = Self::tv_open_subject(session);
            row.entry(id, Rc::new(move |app, _, cx| open(app, cx)))
        };
        let mut lines: Vec<_> = playing.iter().map(line).collect();
        let count = idle.len();
        let others = match (count, lines.is_empty()) {
            (0, true) => t!("Nothing plays.").into(),
            (0, false) => return lines,
            (_, true) => plural!(
                "%{count} device is signed in and plays nothing.",
                "%{count} devices are signed in and play nothing.",
                count = count
            ),
            _ => plural!(
                "%{count} more device is signed in and plays nothing.",
                "%{count} more devices are signed in and play nothing.",
                count = count
            ),
        };
        lines.push(sentence(others, 98., 30., 0.55));
        lines
    }

    fn tv_power_lines(&self) -> Vec<Entry> {
        let data = &self.content.server_data;
        let known = self.store.get().active().map(|server| server.name.clone());
        let name = data["ServerName"].as_str().map(str::to_owned).or(known);
        let name = name.unwrap_or_default();
        let server = match data["Version"].as_str() {
            Some(version) => t!("%{name}, Jellyfin %{version}", name = name, version = version),
            None => name,
        };
        const SCAN: &str = texts!("Scan all libraries");
        let scan = |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| app.library_scan(true, cx);
        let scan = if self.scanning {
            let row = Row {
                picture: None,
                name: t(SCAN).into(),
                below: String::new(),
                percent: Some(self.scan_progress.unwrap_or_default()),
                right: match self.scan_progress {
                    Some(percent) => downloads::percent_of(percent),
                    None => language::server_word("Running"),
                },
            };
            row.entry(t(SCAN).into(), Rc::new(scan))
        } else {
            Entry::press(t(SCAN), scan)
        };
        let ask = |name, question| {
            Entry::press(t(name), move |app, _, cx| {
                app.tv_open_list(Kind::Ask(question), cx);
            })
        };
        vec![
            sentence(server, 68., 6., 0.72),
            scan,
            ask(RESTART, Question::Restart),
            ask(SHUT_DOWN, Question::ShutDown),
        ]
    }

    fn tv_task_lines(&self, tasks: &[Value]) -> Vec<Entry> {
        let mut tasks: Vec<_> = tasks.iter().collect();
        tasks.sort_by_key(|task| ["Category", "Name"].map(|key| text_of(task, key)));
        let mut lines = Vec::new();
        let mut category = "";
        for task in tasks {
            let name = text_of(task, "Name");
            if text_of(task, "Category") != category {
                category = text_of(task, "Category");
                lines.push(Entry::title(category));
            }
            let (id, open) = Self::tv_open_subject(task);
            let open = move |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| open(app, cx);
            let state = text_of(task, "State");
            lines.push(if matches!(state, "Running" | "Cancelling") {
                let percent = task["CurrentProgressPercentage"].as_f64();
                let percent = percent.map(|percent| percent.clamp(0., 100.) as f32);
                let row = Row {
                    picture: None,
                    name: name.into(),
                    below: String::new(),
                    percent: Some(percent.unwrap_or_default()),
                    right: match percent.filter(|_| state == "Running") {
                        Some(percent) => downloads::percent_of(percent),
                        None => language::server_word(state),
                    },
                };
                row.entry(id, Rc::new(open))
            } else {
                Entry {
                    id,
                    ..Entry::press(name, open)
                        .about(text_of(task, "Description"))
                        .value(last_run(task))
                }
            });
        }
        lines
    }

    /// The row whose list is open. A device is gone when it plays nothing any more.
    fn tv_admin_line(&self) -> Option<(&'static str, &Value)> {
        let Page::Admin(section) = self.page else { return None };
        let rows = rows_of(&self.content.server_data);
        let row = rows.iter().find(|row| id_of(row) == self.tv.subject);
        let row = row.filter(|row| section != "Sessions" || plays(row))?;
        Some((section, row))
    }

    /// Closes the list of a row that is gone.
    pub(super) fn tv_follow_subject(&mut self) {
        let is_open = self.tv.list.as_ref().is_some_and(|list| list.kind == Kind::Server);
        if is_open && self.tv_admin_line().is_none() {
            self.tv.list = None;
            self.tv_note_move();
        }
    }

    /// The name of the open list, and what it says above its lines.
    pub(super) fn tv_server_words(&self) -> [String; 2] {
        let Some((section, row)) = self.tv_admin_line() else {
            return Default::default();
        };
        match section {
            "Sessions" => {
                let item: Item = serde_json::from_value(row["NowPlayingItem"].clone()).unwrap_or_default();
                let position = row["PlayState"]["PositionTicks"].as_f64().unwrap_or_default();
                let position = crate::player::timestamp(position / TICKS_PER_SECOND);
                let time = item.duration().map(crate::player::timestamp);
                let time = time.map_or(position.clone(), |length| format!("{position} / {length}"));
                [device(row), format!("{}\n{time}", downloads::short_name(&item))]
            }
            "Scheduled Tasks" => {
                let last = when(&row["LastExecutionResult"]["EndTimeUtc"]);
                let last = last.map(|time| t!("Last run: %{time}", time = time));
                let texts = [text_of(row, "Description").to_owned(), last.unwrap_or_default()];
                let texts = texts.into_iter().filter(|text| !text.is_empty());
                [text_of(row, "Name").into(), texts.collect::<Vec<_>>().join("\n")]
            }
            _ => {
                let time = when(&row["Date"]).unwrap_or_default();
                let texts = ["Name", "ShortOverview", "Overview"].map(|key| text_of(row, key));
                let texts = [texts[0], &time, texts[1], texts[2]].into_iter();
                let texts = texts.filter(|text| !text.is_empty());
                [t!("Activity").into(), texts.collect::<Vec<_>>().join("\n")]
            }
        }
    }

    pub(super) fn tv_server_lines(&self) -> Vec<Line> {
        let Some((section, row)) = self.tv_admin_line() else {
            return Vec::new();
        };
        let id = id_of(row);
        let line = |(name, icon): &(&'static str, IconName)| {
            let (name, id) = (*name, id.clone());
            Line {
                icon: Some(*icon),
                ..Line::new(t(name), move |app, _, cx| {
                    let id = id.clone();
                    app.tv.list = None;
                    app.server_action(cx, move |client| client.admin_action(name, &id, ""));
                })
            }
        };
        let actions = actions(section, row);
        if actions.is_empty() {
            return vec![Line::new(t!("Close"), |app, _, _| app.tv.list = None)];
        }
        actions.iter().map(line).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{GROUPS, actions, device, id_of, last_run, place, plays, rows_of, way};
    use crate::{AssetSource, ClientAssets};
    use serde_json::{Value, json};

    fn names(section: &str, row: &Value) -> Vec<&'static str> {
        actions(section, row).iter().map(|(name, _)| *name).collect()
    }

    #[test]
    fn a_line_says_how_a_video_reaches_its_device() {
        let session = |state: Value, info: Value| json!({"PlayState": state, "TranscodingInfo": info});
        let direct = json!({"PlayMethod": "DirectPlay"});
        assert_eq!(way(&session(direct, Value::Null)), "Direct");
        let paused = json!({"PlayMethod": "Transcode", "IsPaused": true});
        assert_eq!(way(&session(paused, Value::Null)), "Paused");
        let converts = |video: bool, audio: bool, rate: Value| {
            let info = json!({"VideoCodec": "h264", "AudioCodec": "aac", "IsVideoDirect": video, "IsAudioDirect": audio, "Bitrate": rate});
            way(&session(json!({"PlayMethod": "Transcode"}), info))
        };
        assert_eq!(converts(false, false, 8_000_000.into()), "Converts to H264, 8 Mbps");
        assert_eq!(converts(false, true, 640_000.into()), "Converts to H264, 0.6 Mbps");
        assert_eq!(converts(false, true, Value::Null), "Converts to H264");
        assert_eq!(converts(true, false, 8_000_000.into()), "Converts the sound to AAC");
        // Only the container is another one.
        assert_eq!(converts(true, true, 8_000_000.into()), "Direct");
        // The server has not said yet into what.
        let converts = json!({"PlayMethod": "Transcode"});
        assert_eq!(way(&session(converts, Value::Null)), "Converts");
        assert_eq!(
            way(&session(json!({"PlayMethod": "DirectStream"}), Value::Null)),
            "Direct"
        );
    }

    #[test]
    fn a_list_only_has_what_the_server_can_do() {
        let session = |is_paused: bool, can: bool| {
            json!({
                "UserName": "Demo",
                "DeviceName": "Living Room",
                "SupportsRemoteControl": can,
                "PlayState": {"IsPaused": is_paused},
                "NowPlayingItem": {"Name": "The Quiet Lighthouse"},
            })
        };
        assert_eq!(names("Sessions", &session(false, true)), ["Pause", "Stop playback"]);
        assert_eq!(names("Sessions", &session(true, true)), ["Unpause", "Stop playback"]);
        assert!(names("Sessions", &session(false, false)).is_empty());
        assert_eq!(device(&session(false, true)), "Demo, Living Room");
        assert!(plays(&session(false, true)) && !plays(&json!({"UserName": "Demo"})));
        assert_eq!(device(&json!({"DeviceName": "Phone"})), "Phone");

        let task = |state: &str| names("Scheduled Tasks", &json!({"State": state}));
        assert_eq!(task("Idle"), ["Run"]);
        assert_eq!(task("Running"), ["Stop"]);
        assert!(task("Cancelling").is_empty());
        assert!(names("Activity", &json!({"Id": 7})).is_empty());
    }

    #[test]
    fn a_task_says_when_it_has_run_or_why_not() {
        let last = |status: &str| {
            let result = json!({"Status": status, "EndTimeUtc": "2020-01-15T12:00:00.1234567Z"});
            last_run(&json!({"State": "Idle", "LastExecutionResult": result}))
        };
        assert!(last("Completed").starts_with("Wed, Jan 15, "), "{}", last("Completed"));
        assert_eq!((last("Failed"), last("Aborted")), ("Failed".into(), "Aborted".into()));
        assert_eq!(last_run(&json!({"State": "Idle"})), "Idle");
    }

    #[test]
    fn four_sections_have_a_group_and_every_row_an_id() {
        let sections = ["Sessions", "Overview", "Scheduled Tasks", "Activity"];
        assert_eq!(sections.map(place), [Some(0), Some(1), Some(2), Some(3)]);
        assert_eq!((place("Users"), place("Server Plugins")), (None, None));
        for (_, name, icon) in GROUPS {
            assert!(ClientAssets.load(&icon.path()).unwrap().is_some(), "{name}");
        }
        assert_eq!(
            (id_of(&json!({"Id": 10304})), id_of(&json!({"Id": "a1"}))),
            ("10304".into(), "a1".into())
        );
        assert_eq!(rows_of(&json!([1, 2])).len(), 2);
        assert_eq!(rows_of(&json!({"Items": [1], "TotalRecordCount": 9})).len(), 1);
        assert!(rows_of(&Value::Null).is_empty());
    }
}
