//! The forms of the administration: the settings of the server, the rights of a user, and what the server has a form
//! for, like a library, a tuner or a plugin. What changes is collected and sent by the functions of `src/admin.rs`.

use super::{
    PhonePage, Screen,
    form::{Act, FormLine, Lines, Listed, Paper, Part, Right, Row, Save, Start, act},
    frame::Line,
    names::{self, EACH, Group, Named},
    parts::{Entry, Kind, Look},
};
use crate::{
    Desktop,
    admin::{days, editor_changes, editor_keys, is_secret, section_changes, sync_play_choices, time_of_day, unrated},
    browse::{Content, Page},
    clock_format,
    tv::admin::{rows_of, text_of, when},
};
use gpui_kit::{assets::IconName, prelude::*, *};
use jfc_core::api::{AdminEditor, TICKS_PER_SECOND};
use jfc_text::{plural, t, texts};
use serde_json::{Map, Value, json};
use std::{ops::Range, rc::Rc};

/// How many lines of a log are on the page.
const LOG: usize = 500;
/// The steps of a time of day, and how often a task can run, in minutes.
const STEP: i64 = 30;
const OFTEN: [i64; 14] = [15, 30, 45, 60, 120, 180, 240, 360, 480, 720, 1440, 2880, 4320, 10080];
/// How long a task may run at most, in hours.
const LONGEST: [i64; 9] = [1, 2, 3, 4, 5, 6, 8, 10, 12];
const MINUTE: f64 = 60. * TICKS_PER_SECOND;

/// What a field for text has: a text of the server, a number, or a list with one entry in each line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Shape {
    Text,
    Number,
    Entries,
    Numbers,
    /// The folders of a library, which the server has as objects.
    Folders,
    /// Anything else.
    Json,
}

impl Shape {
    pub(super) fn of(key: &str, value: &Value) -> Self {
        // The text of an entry has to be the same after it was a line.
        let is_line = |entry: &Value| entry.as_str().is_some_and(|text| text.lines().eq([text.trim()]));
        match value {
            Value::Number(_) => Self::Number,
            Value::Array(_) if key == "PathInfos" => Self::Folders,
            Value::Array(_) if key == "WidthResolutions" => Self::Numbers,
            Value::Array(entries) if names::has_texts(key) && entries.iter().all(Value::is_string) => Self::Entries,
            // Nobody can see what an empty list of a plugin is made for.
            Value::Array(entries) if entries.is_empty() => Self::Json,
            Value::Array(entries) if entries.iter().all(is_line) => Self::Entries,
            Value::Array(entries) if entries.iter().all(Value::is_number) => Self::Numbers,
            Value::Array(_) | Value::Object(_) => Self::Json,
            _ => Self::Text,
        }
    }

    fn is_long(self) -> bool {
        !matches!(self, Self::Text | Self::Number)
    }

    /// Whether nobody may see the value. A list with such a name is shown, or its first new entry would delete the
    /// others.
    fn is_hidden(self, key: &str) -> bool {
        is_secret(key) && !self.is_long()
    }

    fn text(self, value: &Value) -> String {
        let entries = value.as_array().into_iter().flatten();
        let lines = |entries: Vec<String>| entries.join("\n");
        match self {
            Self::Entries => lines(entries.filter_map(|entry| Some(entry.as_str()?.to_owned())).collect()),
            Self::Numbers => lines(entries.map(Value::to_string).collect()),
            Self::Folders => lines(entries.map(|folder| text_of(folder, "Path").to_owned()).collect()),
            Self::Json => serde_json::to_string_pretty(value).unwrap_or_default(),
            Self::Text | Self::Number => match value {
                Value::Null => String::new(),
                Value::String(text) => text.clone(),
                other => other.to_string(),
            },
        }
    }

    /// The value for this text. `None` if it is no number or no JSON of the same kind.
    fn value(self, text: &str, before: &Value) -> Option<Value> {
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        Some(match self {
            Self::Text => text.into(),
            Self::Number => Value::Number(text.trim().parse().ok()?),
            Self::Entries => lines.collect(),
            Self::Numbers => {
                let numbers = lines.map(|line| line.parse::<serde_json::Number>().ok().map(Value::Number));
                numbers.collect::<Option<Vec<_>>>()?.into()
            }
            Self::Folders => {
                let known = |path: &str| {
                    let mut folders = before.as_array().into_iter().flatten();
                    folders.find(|folder| folder["Path"] == path).cloned()
                };
                let folder = |path: &str| known(path).unwrap_or_else(|| json!({"Path": path}));
                lines.map(folder).collect()
            }
            Self::Json => {
                let value: Value = serde_json::from_str(text).ok()?;
                let is_same = value.is_array() == before.is_array() && value.is_object() == before.is_object();
                is_same.then_some(value)?
            }
        })
    }
}

/// How long something takes, in hours if it has no minutes.
fn hours_of(minutes: i64) -> String {
    if minutes % 60 == 0 {
        plural!("%{count} hour", "%{count} hours", count = minutes / 60)
    } else {
        plural!("%{count} minute", "%{count} minutes", count = minutes)
    }
}

/// What stands behind a line with several values.
fn count_of(count: usize) -> String {
    match count {
        0 => t!("None").into(),
        count => t!("%{count} selected", count = count),
    }
}

/// "Every 12 hours"
fn often(minutes: i64) -> String {
    match minutes {
        60 => t!("Every hour").into(),
        1440 => t!("Every day").into(),
        minutes if minutes > 0 && minutes % 1440 == 0 => {
            plural!("Every %{count} day", "Every %{count} days", count = minutes / 1440)
        }
        minutes if minutes > 0 && minutes % 60 == 0 => {
            plural!("Every %{count} hour", "Every %{count} hours", count = minutes / 60)
        }
        minutes => plural!("Every %{count} minute", "Every %{count} minutes", count = minutes),
    }
}

fn minutes_of(trigger: &Value, key: &str) -> i64 {
    (trigger[key].as_f64().unwrap_or_default() / MINUTE).round() as i64
}

fn ticks_of(minutes: i64) -> Value {
    json!((minutes as f64 * MINUTE) as i64)
}

fn day_name(day: &str) -> &'static str {
    let mut days = days().into_iter();
    days.find(|(own, _)| *own == day).map_or("", |(_, name)| name)
}

/// When a task runs, in words.
fn trigger_name(trigger: &Value, clock: &str) -> String {
    let time = time_of_day(minutes_of(trigger, "TimeOfDayTicks"), clock);
    match text_of(trigger, "Type") {
        "DailyTrigger" => t!("Every day at %{time}", time = time),
        "WeeklyTrigger" => {
            let day = day_name(text_of(trigger, "DayOfWeek"));
            t!("%{day} at %{time}", day = day, time = time)
        }
        "IntervalTrigger" => often(minutes_of(trigger, "IntervalTicks")),
        "StartupTrigger" => t!("When the server starts").into(),
        other => other.to_owned(),
    }
}

/// The same trigger as another kind, with what this kind needs.
fn trigger_as(kind: &str, trigger: &Value) -> Value {
    let time = trigger["TimeOfDayTicks"]
        .as_i64()
        .map_or_else(|| ticks_of(120), Value::from);
    let mut next = match kind {
        "DailyTrigger" => json!({"Type": kind, "TimeOfDayTicks": time}),
        "WeeklyTrigger" => {
            let day = trigger["DayOfWeek"].as_str().unwrap_or("Sunday");
            json!({"Type": kind, "TimeOfDayTicks": time, "DayOfWeek": day})
        }
        "IntervalTrigger" => {
            let interval = trigger["IntervalTicks"]
                .as_i64()
                .map_or_else(|| ticks_of(1440), Value::from);
            json!({"Type": kind, "IntervalTicks": interval})
        }
        _ => json!({"Type": kind}),
    };
    if !trigger["MaxRuntimeTicks"].is_null() {
        next["MaxRuntimeTicks"] = trigger["MaxRuntimeTicks"].clone();
    }
    next
}

/// Where the lines of a text start.
fn starts_of(text: &str) -> Vec<usize> {
    let ends = text.match_indices('\n').map(|(at, _)| at + 1);
    // Nothing comes after the end of the last line.
    let starts = [0].into_iter().chain(ends).filter(|at| *at < text.len());
    starts.collect()
}

/// Some lines of a text whose lines start at `starts`.
fn lines_of(text: &str, starts: &[usize], lines: Range<usize>) -> String {
    let at = |line: usize| starts.get(line).copied().unwrap_or(text.len());
    let text = &text[at(lines.start)..at(lines.end)];
    text.lines().collect::<Vec<_>>().join("\n")
}

/// The times of a day in half hours between two of them, with the one that is chosen.
fn times(from: i64, to: i64, current: i64) -> impl Iterator<Item = i64> {
    let times = (0..=48)
        .map(|n| n * STEP)
        .filter(move |time| (from..=to).contains(time));
    let times: std::collections::BTreeSet<i64> = times.chain([current]).collect();
    times.into_iter()
}

/// What the server has for the form of a page.
pub(super) fn values_of<'a>(page: &Page, content: &'a Content) -> &'a Value {
    let data = &content.server_data;
    match (page, content.admin_user) {
        (Page::Admin("Users"), Some(n)) => &data[n]["Policy"],
        (Page::Admin("Trickplay"), _) => &data["TrickplayOptions"],
        (Page::Metadata(_), _) => &data["Item"],
        _ => data,
    }
}

impl Desktop {
    /// What the server has for the open form.
    pub(super) fn phone_values(&self) -> &Value {
        values_of(&self.page, &self.content)
    }

    /// The value of a field, which can be changed already.
    pub(super) fn phone_value_of(&self, key: &str) -> &Value {
        let edits = &self.content.admin_edits;
        edits.get(key).unwrap_or(&self.phone_values()[key])
    }

    pub(super) fn phone_set_value(&mut self, key: &str, value: Value) {
        if self.phone_values()[key] == value && !self.phone_began_with(key) {
            self.content.admin_edits.remove(key);
        } else {
            self.content.admin_edits.insert(key.to_owned(), value);
        }
    }

    /// Opens the values of a field.
    pub(super) fn phone_pick(
        &mut self,
        key: &str,
        name: SharedString,
        choices: impl Fn(&Self) -> Vec<(Value, String)> + 'static,
        cx: &mut Context<Self>,
    ) {
        let key = Rc::<str>::from(key);
        let make = move |app: &Self| {
            let current = app.phone_value_of(&key);
            let pick = |(value, name): (Value, String)| {
                let (is_on, key) = (value == *current, key.clone());
                let choose = act(move |app, _, _| app.phone_set_value(&key, value.clone()));
                Part::Pick(name.into(), is_on, choose)
            };
            Some(Listed {
                name: name.clone(),
                parts: choices(app).into_iter().map(pick).collect(),
            })
        };
        self.phone_open_lines(make, cx);
    }

    /// Opens a list of which every entry is on or off. `all` is the switch for all of them, and `choices` has the words
    /// for a list that is not here.
    fn phone_pick_several(
        &mut self,
        key: &str,
        name: SharedString,
        all: Option<(&'static str, &'static str)>,
        choices: impl Fn(&Self) -> Result<Vec<(String, String)>, &'static str> + 'static,
        cx: &mut Context<Self>,
    ) {
        let list = Rc::<str>::from(key);
        let make = move |app: &Self| {
            let mut parts = Vec::new();
            let has_all = all.is_some_and(|(key, _)| *app.phone_value_of(key) == true);
            if let Some((key, name)) = all {
                let turn = act(move |app, _, _| app.phone_set_value(key, (!has_all).into()));
                parts.push(Part::Switch(t(name).into(), has_all, turn));
            }
            let chosen = app.phone_value_of(&list).as_array().cloned().unwrap_or_default();
            match choices(app) {
                _ if has_all => {}
                Err(words) => parts.push(Part::Note(words.into())),
                Ok(mut known) => {
                    for id in chosen.iter().filter_map(Value::as_str) {
                        if !known.iter().any(|(own, _)| own == id) {
                            known.push((id.to_owned(), t!("Unavailable (%{id})", id = id)));
                        }
                    }
                    parts.extend(known.into_iter().map(|(id, name)| {
                        let (is_on, list) = (chosen.iter().any(|own| *own == id.as_str()), list.clone());
                        let turn = act(move |app, _, _| app.phone_turn_entry(&list, &id, !is_on));
                        Part::Switch(name.into(), is_on, turn)
                    }));
                }
            }
            Some(Listed {
                name: name.clone(),
                parts,
            })
        };
        self.phone_open_lines(make, cx);
    }

    /// Puts an entry into a list, or takes it out. The order of the others stays.
    pub(super) fn phone_turn_entry(&mut self, key: &str, entry: &str, is_on: bool) {
        let mut entries = self.phone_value_of(key).as_array().cloned().unwrap_or_default();
        entries.retain(|own| own != entry);
        if is_on {
            entries.push(entry.into());
        }
        let before = self.phone_values()[key].as_array();
        let is_same =
            |before: &Vec<Value>| before.len() == entries.len() && before.iter().all(|own| entries.contains(own));
        if before.is_some_and(is_same) && !self.phone_began_with(key) {
            self.content.admin_edits.remove(key);
        } else {
            self.content.admin_edits.insert(key.to_owned(), entries.into());
        }
    }

    /// The devices of the server, for the list of the ones that a user may have.
    pub(super) fn phone_ask_devices(&mut self, cx: &mut Context<Self>) {
        self.phone.known_devices = None;
        self.run_task(
            cx,
            |client| Ok(client.admin_section("Devices")),
            |app, devices, _| {
                let devices = devices.map(|devices| {
                    let devices = rows_of(&devices).iter().map(|device| {
                        let name = [text_of(device, "Name"), text_of(device, "AppName")].join(", ");
                        (text_of(device, "Id").to_owned(), name)
                    });
                    devices.collect()
                });
                app.phone.known_devices = Some(devices.map_err(|_| t!("This could not be loaded")));
            },
        );
    }

    /// The line or the field for a setting. `None` if this server does not have it.
    fn phone_setting(
        &mut self,
        (key, name, about): Named,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Vec<AnyElement>> {
        let name: SharedString = t(name).into();
        let about: SharedString = if about.is_empty() { "" } else { t(about) }.into();
        let value = self.phone_values()[key].clone();
        let shown = self.phone_value_of(key).clone();
        let line = |line: FormLine| line.about(about.clone());
        let line = match key {
            // They are a part of the line with the list.
            "EnableAllFolders" | "EnableAllDevices" => return None,
            "MaxParentalRating" => {
                let (choices, current) = self.phone_ratings();
                let now = choices
                    .iter()
                    .find(|(score, _)| *score == current)
                    .map(|(_, name)| name.clone());
                let open = act(|app, _, cx| app.phone_open_ratings(cx));
                line(FormLine::value(name, now.unwrap_or_default(), open))
            }
            _ if value.is_null() => return None,
            "AccessSchedules" => {
                // The server lets an administrator in at any time.
                let is_empty = shown.as_array().is_none_or(Vec::is_empty);
                if is_empty && self.phone_values()["IsAdministrator"] == true {
                    return None;
                }
                return Some(self.phone_schedules(name, look, screen, cx));
            }
            "SyncPlayAccess" => {
                let choices = sync_play_choices();
                let now = choices
                    .iter()
                    .find(|(own, _)| *own == shown)
                    .map(|(_, name)| name.clone());
                let title = name.clone();
                let open = act(move |app, _, cx| app.phone_pick(key, title.clone(), |_| sync_play_choices(), cx));
                line(FormLine::value(name, now.unwrap_or_else(|| t!("Unknown").into()), open))
            }
            "EnabledFolders" | "EnabledDevices" | "BlockUnratedItems" => {
                let count = shown.as_array().map_or(0, Vec::len);
                let all = match key {
                    "EnabledFolders" => Some(("EnableAllFolders", texts!("All libraries"))),
                    "EnabledDevices" => Some(("EnableAllDevices", texts!("All devices"))),
                    _ => None,
                };
                let has_all = all.is_some_and(|(key, _)| *self.phone_value_of(key) == true);
                let now = if has_all { t!("All").into() } else { count_of(count) };
                let title = name.clone();
                let open = act(move |app, _, cx| {
                    let known = move |app: &Self| match key {
                        "EnabledFolders" => {
                            let folders = app.content.admin_folders.clone();
                            folders.ok_or(t!("Libraries unavailable"))
                        }
                        "EnabledDevices" => {
                            let devices = app.phone.known_devices.clone();
                            devices.unwrap_or_else(|| Err(t!("Loading...")))
                        }
                        _ => Ok(unrated().map(|(id, name)| (id.to_owned(), name.to_owned())).to_vec()),
                    };
                    app.phone_pick_several(key, title.clone(), all, known, cx);
                });
                line(FormLine::value(name, now, open))
            }
            _ => {
                let field =
                    self.phone_plain_field((key, &value), [name.clone(), about.clone()], look, screen, window, cx);
                return Some(vec![field]);
            }
        };
        Some(vec![self.phone_form_line(key, line, look, screen, cx)])
    }

    /// The line for a switch or for a field with a few values, or a field for text.
    fn phone_plain_field(
        &mut self,
        (key, value): (&str, &Value),
        [name, about]: [SharedString; 2],
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown = self.phone_value_of(key).clone();
        let id = SharedString::from(key.to_owned());
        if let Some(is_on) = shown.as_bool() {
            let key = key.to_owned();
            let turn = act(move |app, _, _| app.phone_set_value(&key, (!is_on).into()));
            let line = FormLine::switch(name, is_on, turn).about(about);
            return self.phone_form_line(id, line, look, screen, cx);
        }
        let known = names::values(key);
        if !known.is_empty() && (value.is_array() || value.is_string()) {
            let (title, field) = (name.clone(), Rc::<str>::from(key));
            let (now, open) = if value.is_array() {
                let open = act(move |app, _, cx| {
                    let known = known.iter().map(|(id, name)| ((*id).to_owned(), t(name).to_owned()));
                    let known: Vec<_> = known.collect();
                    app.phone_pick_several(&field, title.clone(), None, move |_| Ok(known.clone()), cx);
                });
                (count_of(shown.as_array().map_or(0, Vec::len)), open)
            } else {
                let now = known
                    .iter()
                    .find(|(own, _)| shown == *own)
                    .map(|(_, name)| t(name).to_owned());
                let now = now.unwrap_or_else(|| shown.as_str().unwrap_or_default().to_owned());
                let open = act(move |app, _, cx| {
                    let own = field.clone();
                    let known = move |app: &Self| {
                        let mut choices: Vec<_> = known
                            .iter()
                            .map(|(id, name)| (Value::from(*id), t(name).to_owned()))
                            .collect();
                        let own = &app.phone_values()[&*own];
                        if !choices.iter().any(|(id, _)| id == own) {
                            choices.push((own.clone(), own.as_str().unwrap_or_default().to_owned()));
                        }
                        choices
                    };
                    app.phone_pick(&field, title.clone(), known, cx);
                });
                (now, open)
            };
            let line = FormLine::value(name, now, open).about(about);
            return self.phone_form_line(id, line, look, screen, cx);
        }
        let start = || {
            let shape = Shape::of(key, value);
            let is_hidden = shape.is_hidden(key);
            let has_text = value.as_str().is_some_and(|text| !text.is_empty());
            let text = if is_hidden { String::new() } else { shape.text(value) };
            Start {
                is_long: shape.is_long() || text.contains('\n'),
                text,
                hint: if is_hidden && has_text { t!("Unchanged") } else { "" }.into(),
                is_secret: is_hidden,
                shape: Some(shape),
            }
        };
        let field = self.phone_field_of(key, start, window, cx);
        self.phone_form_field([name, about], &field, look, screen, window, cx)
    }

    fn phone_ratings(&self) -> (Vec<([Value; 2], String)>, [Value; 2]) {
        self.rating_choices(self.phone_values())
    }

    fn phone_open_ratings(&mut self, cx: &mut Context<Self>) {
        let make = |app: &Self| {
            let (choices, current) = app.phone_ratings();
            let pick = |(score, name): ([Value; 2], String)| {
                let is_on = score == current;
                let choose = act(move |app, _, _| {
                    let [score, below] = score.clone();
                    app.phone_set_value("MaxParentalRating", score);
                    app.phone_set_value("MaxParentalSubRating", below);
                });
                Part::Pick(name.into(), is_on, choose)
            };
            Some(Listed {
                name: t!("Highest age rating").into(),
                parts: choices.into_iter().map(pick).collect(),
            })
        };
        self.phone_open_lines(make, cx);
    }

    /// The times when a user may be here. Without one it is always.
    fn phone_schedules(
        &self,
        name: SharedString,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        const KEY: &str = "AccessSchedules";
        let add = act(|app, _, cx| {
            let mut rows = app.phone_value_of(KEY).as_array().cloned().unwrap_or_default();
            rows.push(json!({"DayOfWeek": "Everyday", "StartHour": 0, "EndHour": 24}));
            let n = rows.len() - 1;
            app.phone_set_value(KEY, rows.into());
            app.phone_open_schedule(n, cx);
        });
        let add = self.phone_row_button("add", IconName::Plus, t!("Add a time"), add, screen, cx);
        let rows = self.phone_value_of(KEY).as_array().cloned().unwrap_or_default();
        let mut parts = vec![self.phone_form_title(name, Some(add), look, screen)];
        if rows.is_empty() {
            parts.push(self.phone_form_note(t!("At any time"), look, screen));
        }
        for (n, row) in rows.iter().enumerate() {
            let open = act(move |app, _, cx| app.phone_open_schedule(n, cx));
            let [start, end] = ["StartHour", "EndHour"].map(|key| {
                let minutes = (row[key].as_f64().unwrap_or_default() * 60.).round() as i64;
                time_of_day(minutes, clock_format())
            });
            let hours = t!("%{start} to %{end}", start = start, end = end);
            let line = FormLine::value(day_name(text_of(row, "DayOfWeek")), hours, open);
            parts.push(self.phone_form_line(("schedule", n), line, look, screen, cx));
        }
        parts
    }

    fn phone_open_schedule(&mut self, n: usize, cx: &mut Context<Self>) {
        let make = move |app: &Self| {
            let row = &app.phone_value_of("AccessSchedules")[n];
            let day = text_of(row, "DayOfWeek").to_owned();
            if day.is_empty() {
                return None;
            }
            let [start, end] =
                ["StartHour", "EndHour"].map(|key| (row[key].as_f64().unwrap_or_default() * 60.).round() as i64);
            let time = |name: &'static str, key: &'static str, current: i64, from: i64, to: i64| {
                let open = act(move |app, _, cx| {
                    let picks = times(from, to, current).map(|time| {
                        let choose = act(move |app: &mut Self, _, _| {
                            let Some(row) = app.content.schedule(n) else { return };
                            row[key] = (time as f64 / 60.).into();
                            if key == "StartHour" && time >= end {
                                row["EndHour"] = 24.into();
                            }
                        });
                        (time_of_day(time, clock_format()), time == current, choose)
                    });
                    app.phone_open_picks(name, picks.collect(), cx);
                });
                Part::Open(name.into(), time_of_day(current, clock_format()).into(), open)
            };
            let days = act(move |app, _, cx| {
                let picks = days().into_iter().map(|(own, name)| {
                    let choose = act(move |app: &mut Self, _, _| {
                        if let Some(row) = app.content.schedule(n) {
                            row["DayOfWeek"] = own.into();
                        }
                    });
                    (name.to_owned(), own == day, choose)
                });
                app.phone_open_picks(t!("Day"), picks.collect(), cx);
            });
            let remove = Entry::new(IconName::Trash, t!("Remove"), move |app: &mut Self, _, _| {
                let mut rows = app
                    .phone_value_of("AccessSchedules")
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                if n < rows.len() {
                    rows.remove(n);
                    app.phone_set_value("AccessSchedules", rows.into());
                }
            });
            let name = day_name(text_of(row, "DayOfWeek"));
            Some(Listed {
                name: t!("Allowed time").into(),
                parts: vec![
                    Part::Open(t!("Day").into(), name.into(), days),
                    time(t!("From"), "StartHour", start, 0, 23 * 60 + 30),
                    time(t!("Until"), "EndHour", end, start + 1, 24 * 60),
                    Part::Do(remove),
                ],
            })
        };
        self.phone_open_lines(make, cx);
    }

    /// Opens a list over the open sheet, which comes back with the choice.
    pub(super) fn phone_open_picks(
        &mut self,
        name: &'static str,
        picks: Vec<(String, bool, Act)>,
        cx: &mut Context<Self>,
    ) {
        let back = match &self.phone.sheet {
            Some(super::frame::Sheet::Paper(paper)) => Some(paper.clone()),
            _ => None,
        };
        let make = move |_: &Self| {
            let picks = picks
                .iter()
                .map(|(name, is_on, run)| Part::Pick(name.clone().into(), *is_on, run.clone()));
            Some(Listed {
                name: name.into(),
                parts: picks.collect(),
            })
        };
        let lines = Lines {
            back,
            make: Box::new(make),
            foot: None,
        };
        self.phone_open_paper(Paper::Lines(Rc::new(lines)), cx);
    }

    fn phone_groups_of(
        &mut self,
        groups: &'static [Group],
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut parts = Vec::new();
        for (title, fields) in groups {
            let mut own = Vec::new();
            for field in *fields {
                own.extend(
                    self.phone_setting(*field, look, screen, window, cx)
                        .into_iter()
                        .flatten(),
                );
            }
            if !own.is_empty() && !title.is_empty() {
                parts.push(self.phone_form_title(t(title), None, look, screen));
            }
            parts.extend(own);
        }
        parts
    }

    /// Everything that has changed in a form with these groups, ready to be sent. Without it the message says what is
    /// wrong.
    fn phone_section_edits(&mut self, groups: &'static [Group], cx: &mut Context<Self>) -> Option<Map<String, Value>> {
        let values = self.phone_values().clone();
        let fields: Vec<&Named> = groups.iter().flat_map(|(_, fields)| fields.iter()).collect();
        let (mut texts, mut lists) = (Vec::new(), Vec::new());
        for (key, ..) in &fields {
            let Some((initial, text)) = self.phone_text_of(key, cx).filter(|(initial, text)| initial != text) else {
                continue;
            };
            let value = &values[*key];
            match self.phone_shape_of(key, value) {
                Shape::Text => texts.push((*key, initial, text, true)),
                Shape::Entries => lists.push((*key, value, text)),
                shape => {
                    // What is no number is not JSON either.
                    let text = shape.value(&text, value).map(|value| value.to_string());
                    texts.push((*key, value.to_string(), text.unwrap_or_default(), false));
                }
            }
        }
        let texts = texts
            .iter()
            .map(|(key, initial, text, is_text)| (*key, initial.as_str(), text.clone(), *is_text));
        match section_changes(self.content.admin_edits.clone(), texts, lists) {
            Ok(edits) => Some(edits),
            Err(key) => {
                let name = fields
                    .iter()
                    .find(|(own, ..)| *own == key)
                    .map_or(key, |(_, name, _)| t(name));
                self.notice = t!("Invalid value for %{name}", name = name);
                cx.notify();
                None
            }
        }
    }

    pub(super) fn phone_settings_of(
        &mut self,
        section: &'static str,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        let line = Line {
            buttons: vec![self.phone_reload_button(screen, cx)],
            ..Line::new(super::admin::title_of(section))
        };
        if self.phone_values().is_null() {
            let parts = self.phone_not_here(look, screen, cx);
            return self.phone_lines_page(line, parts, look, screen);
        }
        self.phone_start_form(true);
        let groups = names::groups(section);
        let parts = self.phone_groups_of(groups, look, screen, window, cx);
        let save = Save {
            name: t!("Save to server").into(),
            kind: Kind::Main,
            run: act(move |app, _, cx| {
                if !app.phone_has_changes(cx) {
                    return;
                }
                if let Some(edits) = app.phone_section_edits(groups, cx) {
                    app.phone_order(t!("Saved"), cx, |app, cx| app.save_section(section, edits, cx));
                }
            }),
        };
        self.phone_form_page(line, parts, Some(save), look, screen, cx)
    }

    /// The name and the rights of a user.
    pub(super) fn phone_user(
        &mut self,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        let n = self.content.admin_user.unwrap_or_default();
        let user = self.content.server_data[n].clone();
        let name = text_of(&user, "Name").to_owned();
        let menu = {
            let user = user.clone();
            act(move |app, _, cx| app.phone_open_user_menu(user.clone(), cx))
        };
        let line = Line {
            buttons: vec![self.phone_row_button("more", IconName::EllipsisVertical, t!("More"), menu, screen, cx)],
            ..Line::new(name.clone())
        };
        self.phone_start_form(true);
        let start = || Start {
            text: name,
            ..Default::default()
        };
        let field = self.phone_field_of("Name", start, window, cx);
        let names_of = [t!("Name").into(), SharedString::default()];
        let mut parts = vec![self.phone_form_field(names_of, &field, look, screen, window, cx)];
        let groups = names::groups("Users");
        parts.extend(self.phone_groups_of(groups, look, screen, window, cx));
        let save = Save {
            name: t!("Save to server").into(),
            kind: Kind::Main,
            run: act(move |app, _, cx| {
                if !app.phone_has_changes(cx) {
                    return;
                }
                let name = app.phone_text_of("Name", cx).map(|(_, name)| name.trim().to_owned());
                let name = name.unwrap_or_default();
                if name.is_empty() {
                    app.notice = t!("Enter a name").into();
                    return;
                }
                if let Some(edits) = app.phone_section_edits(groups, cx) {
                    let (user, edits) = (user.clone(), Value::Object(edits));
                    app.phone_order(t!("Saved"), cx, |app, cx| {
                        app.server_action(cx, move |client| client.save_user(&user, &name, &edits));
                    });
                }
            }),
        };
        self.phone_form_page(line, parts, Some(save), look, screen, cx)
    }

    fn phone_open_user_menu(&mut self, user: Value, cx: &mut Context<Self>) {
        let make = move |app: &Self| {
            let mut parts = app.phone_user_orders(&user);
            parts.extend(app.phone_row_end("Users", &user));
            if parts.is_empty() {
                parts.push(Part::Note(t!("Your own password is in your profile.").into()));
            }
            Some(Listed {
                name: text_of(&user, "Name").to_owned().into(),
                parts,
            })
        };
        self.phone_open_lines(make, cx);
    }

    /// The text on the page to sign in, and the CSS of the server.
    pub(super) fn phone_branding(
        &mut self,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        let line = Line {
            buttons: vec![self.phone_reload_button(screen, cx)],
            ..Line::new(super::admin::title_of("Server Themes"))
        };
        if !self.content.server_data.is_object() {
            let parts = self.phone_not_here(look, screen, cx);
            return self.phone_lines_page(line, parts, look, screen);
        }
        self.phone_start_form(true);
        let mut parts = Vec::new();
        for (key, name) in [
            ("LoginDisclaimer", t!("Text on the page to sign in")),
            ("CustomCss", t!("Server CSS")),
        ] {
            let text = text_of(&self.content.server_data, key).to_owned();
            let start = || Start {
                text,
                is_long: true,
                ..Default::default()
            };
            let field = self.phone_field_of(key, start, window, cx);
            let names = [name.into(), SharedString::default()];
            parts.push(self.phone_form_field(names, &field, look, screen, window, cx));
        }
        let save = Save {
            name: t!("Save to server").into(),
            kind: Kind::Main,
            run: act(|app, _, cx| {
                if !app.phone_has_changes(cx) {
                    return;
                }
                let original = app.content.server_data.clone();
                let text = |key: &str| app.phone_text_of(key, cx).map(|(_, text)| text).unwrap_or_default();
                let (css, disclaimer) = (text("CustomCss"), text("LoginDisclaimer"));
                app.phone_order(t!("Saved"), cx, |app, cx| {
                    app.server_action(cx, move |client| client.update_branding(&original, &css, &disclaimer));
                });
            }),
        };
        self.phone_form_page(line, parts, Some(save), look, screen, cx)
    }

    /// A form of the server for one thing: something new, a library, a plugin, a source of Live TV, a task, a backup.
    pub(super) fn phone_editor(
        &mut self,
        editor: AdminEditor,
        name: String,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        use AdminEditor::*;
        let look = &self.phone_look();
        let mut line = Line::new(name);
        if !self.policy.is_administrator && !self.is_away() {
            let note = self.phone_form_note(t!("Administrator access required"), look, screen);
            return self.phone_lines_page(line, vec![note], look, screen);
        }
        if self.content.server_data.is_null() {
            let parts = self.phone_not_here(look, screen, cx);
            return self.phone_lines_page(line, parts, look, screen);
        }
        if let Log(_) = editor {
            return self.phone_log(line, look, screen, cx);
        }
        let data = self.content.server_data.clone();
        let Some(fields) = data.as_object() else {
            let note = self.phone_form_note(t!("No configuration available"), look, screen);
            return self.phone_lines_page(line, vec![note], look, screen);
        };
        if let Backup(_) = editor {
            return self.phone_backup(editor, line, look, screen, cx);
        }
        self.phone_start_form(true);
        if let Tuner(id) | Provider(id) = &editor
            && !id.is_empty()
        {
            let remove = {
                let (editor, name) = (editor.clone(), line.title.to_string());
                act(move |app, _, cx| app.phone_ask_source(editor.clone(), &name, cx))
            };
            let remove = self.phone_row_button("remove", IconName::Trash, t!("Remove source"), remove, screen, cx);
            line.buttons.push(remove);
        }
        let mut parts = Vec::new();
        if let Task(_) = editor {
            parts = self.phone_triggers(look, screen, cx);
        } else {
            let known = match editor {
                Library(_) => names::groups("Library"),
                Tuner(_) | Provider(_) => names::groups("Source"),
                Plugin(_) => &[],
                _ => names::groups("New"),
            };
            for (title, group) in known {
                let own = group.iter().filter(|(key, ..)| fields.contains_key(*key));
                let own: Vec<_> = own.collect();
                if !own.is_empty() && !title.is_empty() {
                    parts.push(self.phone_form_title(t(title), None, look, screen));
                }
                for (key, name, about) in own {
                    let about = if about.is_empty() { "" } else { t(about) };
                    let names = [t(name).into(), about.into()];
                    parts.push(self.phone_editor_field((&editor, key, &fields[*key]), names, look, screen, window, cx));
                }
            }
            let is_known = |key: &str| known.iter().any(|(_, group)| group.iter().any(|(own, ..)| *own == key));
            // Nobody can do anything with the number of a source.
            let others = editor_keys(fields)
                .into_iter()
                // The server does nothing with the other one any more.
                .filter(|key| !is_known(key) && *key != "Id" && *key != "EnableInternetProviders");
            let others: Vec<_> = others.cloned().collect();
            if !others.is_empty() && !known.is_empty() {
                parts.push(self.phone_form_title(t!("More"), None, look, screen));
            }
            for key in &others {
                let value = &fields[key];
                let about = match Shape::of(key, value) {
                    Shape::Entries | Shape::Numbers | Shape::Folders => t(EACH),
                    Shape::Json => "JSON",
                    _ => "",
                };
                let names = [names::plain(key).into(), about.into()];
                parts.push(self.phone_editor_field((&editor, key, value), names, look, screen, window, cx));
            }
            if fields.is_empty() {
                parts.push(self.phone_form_note(t!("It has no settings."), look, screen));
            }
        }
        // Something new can be right the way it is, and otherwise the server says what is missing.
        let is_new = match &editor {
            NewUser | NewLibrary => true,
            Tuner(id) | Provider(id) => id.is_empty(),
            _ => false,
        };
        let name = match editor {
            NewUser => t!("Create user"),
            NewLibrary => t!("Create library"),
            _ => t!("Save to server"),
        };
        let save = Save {
            name: name.into(),
            kind: Kind::Main,
            run: act(move |app, window, cx| {
                if !is_new && !app.phone_has_changes(cx) {
                    return;
                }
                let Some(edited) = app.phone_edited(cx) else { return };
                let gone = editor.folders_gone(&app.content.server_data, &edited);
                let keep = if gone.len() > 1 { t!("Keep them") } else { t!("Keep it") };
                let editor = editor.clone();
                let run = act(move |app, _, cx| {
                    let (editor, edited) = (editor.clone(), edited.clone());
                    app.phone_order(t!("Saved"), cx, |app, cx| app.save_editor(editor, edited, false, cx));
                });
                if gone.is_empty() {
                    return run(app, window, cx);
                }
                // The one before can still say what was wrong.
                app.notice.clear();
                let words = [
                    t!("Remove %{name}?", name = gone.join(", ")),
                    t!("The files stay on the server.").to_owned(),
                    keep.to_owned(),
                    t!("Remove").to_owned(),
                ];
                app.phone_ask(words, run, cx);
            }),
        };
        self.phone_form_page(line, parts, Some(save), look, screen, cx)
    }

    fn phone_editor_field(
        &mut self,
        (editor, key, value): (&AdminEditor, &str, &Value),
        [name, about]: [SharedString; 2],
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use AdminEditor::*;
        if key != "Type" || !matches!(editor, NewLibrary | Tuner(_) | Provider(_)) {
            return self.phone_plain_field((key, value), [name, about], look, screen, window, cx);
        }
        let current = self.phone_value_of(key).as_str().unwrap_or_default().to_owned();
        let choices = self.source_types(editor, &current);
        let now = choices
            .iter()
            .find(|(own, _)| *own == current)
            .map(|(_, name)| name.clone());
        let (editor, title) = (editor.clone(), name.clone());
        let open = act(move |app, _, cx| {
            let editor = editor.clone();
            let choices = move |app: &Self| {
                let current = app.phone_value_of("Type").as_str().unwrap_or_default();
                let choices = app.source_types(&editor, current).into_iter();
                choices.map(|(id, name)| (id.into(), name)).collect()
            };
            app.phone_pick("Type", title.clone(), choices, cx);
        });
        let line = FormLine::value(name, now.unwrap_or_default(), open);
        self.phone_form_line("Type", line, look, screen, cx)
    }

    /// The form of the server with everything that has changed. Without it the message says what is wrong.
    fn phone_edited(&mut self, cx: &mut Context<Self>) -> Option<Value> {
        let original = self.content.server_data.clone();
        let mut edits = self.content.admin_edits.clone();
        let mut texts = Vec::new();
        let keys: Vec<_> = original.as_object()?.keys().cloned().collect();
        let mut wrong = None;
        for key in &keys {
            let Some((initial, text)) = self.phone_text_of(key, cx).filter(|(initial, text)| initial != text) else {
                continue;
            };
            let (value, shape) = (&original[key], self.phone_shape_of(key, &original[key]));
            if !shape.is_long() {
                texts.push((key.as_str(), initial, text));
            } else if let Some(value) = shape.value(&text, value) {
                edits.insert(key.clone(), value);
            } else {
                wrong = Some(key.as_str());
            }
        }
        let texts = texts
            .iter()
            .map(|(key, initial, text)| (*key, initial.as_str(), text.clone()));
        let edited = editor_changes(&original, &edits, texts, []);
        let wrong = wrong.or(edited.as_ref().err().copied());
        if let Some(key) = wrong {
            self.notice = t!("Invalid value for %{name}", name = names::plain(key));
            cx.notify();
            return None;
        }
        edited.ok()
    }

    fn phone_ask_source(&mut self, editor: AdminEditor, name: &str, cx: &mut Context<Self>) {
        let words = [
            t!("Remove %{name}?", name = name),
            t!("Its channels or its programs are not there any more.").to_owned(),
            t!("Keep it").to_owned(),
            t!("Remove source").to_owned(),
        ];
        let run = act(move |app, _, cx| {
            let edited = app.content.server_data.clone();
            app.phone.form = Default::default();
            app.save_editor(editor.clone(), edited, true, cx);
        });
        self.phone_ask(words, run, cx);
    }

    /// When a task runs. Every line opens what can be changed about it.
    fn phone_triggers(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let add = act(|app, _, cx| {
            let mut rows = app.phone_value_of("Triggers").as_array().cloned().unwrap_or_default();
            rows.push(trigger_as("DailyTrigger", &Value::Null));
            let n = rows.len() - 1;
            app.phone_set_value("Triggers", rows.into());
            app.phone_open_trigger(n, cx);
        });
        let add = self.phone_row_button("add", IconName::Plus, t!("Add a time"), add, screen, cx);
        let mut parts = vec![self.phone_form_title(t!("When it runs"), Some(add), look, screen)];
        let rows = self.phone_value_of("Triggers").as_array().cloned().unwrap_or_default();
        if rows.is_empty() {
            parts.push(self.phone_form_note(t!("Only when somebody starts it"), look, screen));
        }
        for (n, row) in rows.iter().enumerate() {
            let open = act(move |app, _, cx| app.phone_open_trigger(n, cx));
            let longest = minutes_of(row, "MaxRuntimeTicks");
            let line = FormLine::new(trigger_name(row, clock_format()), Right::Arrow, Some(open));
            let line = match longest {
                ..=0 => line,
                _ if longest % 60 == 0 => line.about(plural!(
                    "At most %{count} hour",
                    "At most %{count} hours",
                    count = longest / 60
                )),
                _ => line.about(plural!(
                    "At most %{count} minute",
                    "At most %{count} minutes",
                    count = longest
                )),
            };
            parts.push(self.phone_form_line(("trigger", n), line, look, screen, cx));
        }
        parts
    }

    /// Changes a trigger of the open task.
    fn phone_set_trigger(&mut self, n: usize, change: impl FnOnce(&mut Value)) {
        let mut rows = self.phone_value_of("Triggers").as_array().cloned().unwrap_or_default();
        if let Some(row) = rows.get_mut(n) {
            change(row);
            self.phone_set_value("Triggers", rows.into());
        }
    }

    fn phone_open_trigger(&mut self, n: usize, cx: &mut Context<Self>) {
        const KINDS: [(&str, &str); 4] = [
            ("DailyTrigger", texts!("Every day")),
            ("WeeklyTrigger", texts!("Every week")),
            ("IntervalTrigger", texts!("Again and again")),
            ("StartupTrigger", texts!("When the server starts")),
        ];
        let make = move |app: &Self| {
            let row = app.phone_value_of("Triggers").as_array()?.get(n)?.clone();
            let kind = text_of(&row, "Type").to_owned();
            // One of the values, and the change that belongs to it.
            let open = |name: &'static str, now: String, picks: Vec<(String, bool, Value)>, key: &'static str| {
                let run = act(move |app, _, cx| {
                    let picks = picks.iter().cloned().map(|(name, is_on, value)| {
                        let choose = act(move |app: &mut Self, _, _| {
                            app.phone_set_trigger(n, |row| match key {
                                "Type" => *row = trigger_as(value.as_str().unwrap_or_default(), row),
                                _ if value.is_null() => {
                                    row.as_object_mut().map(|row| row.remove(key));
                                }
                                _ => row[key] = value.clone(),
                            });
                        });
                        (name, is_on, choose)
                    });
                    app.phone_open_picks(name, picks.collect(), cx);
                });
                Part::Open(name.into(), now.into(), run)
            };
            let kinds = KINDS.map(|(own, name)| (t(name).to_owned(), own == kind, own.into()));
            let now = KINDS
                .iter()
                .find(|(own, _)| *own == kind)
                .map_or("", |(_, name)| t(name));
            let mut parts = vec![open(t!("Type"), now.into(), kinds.into(), "Type")];
            if kind == "WeeklyTrigger" {
                let day = text_of(&row, "DayOfWeek");
                let days = days().into_iter().skip(3);
                let days = days.map(|(own, name)| (name.to_owned(), own == day, own.into()));
                parts.push(open(t!("Day"), day_name(day).into(), days.collect(), "DayOfWeek"));
            }
            if matches!(kind.as_str(), "DailyTrigger" | "WeeklyTrigger") {
                let current = minutes_of(&row, "TimeOfDayTicks");
                let name = |time| time_of_day(time, clock_format());
                let times = times(0, 23 * 60 + 30, current);
                let times = times.map(|time| (name(time), time == current, ticks_of(time)));
                parts.push(open(t!("Time"), name(current), times.collect(), "TimeOfDayTicks"));
            }
            if kind == "IntervalTrigger" {
                let current = minutes_of(&row, "IntervalTicks");
                let all: std::collections::BTreeSet<_> = OFTEN.into_iter().chain([current]).collect();
                let all = all
                    .into_iter()
                    .map(|time| (often(time), time == current, ticks_of(time)));
                parts.push(open(t!("How often"), often(current), all.collect(), "IntervalTicks"));
            }
            let longest = minutes_of(&row, "MaxRuntimeTicks");
            let none = (t!("No limit").to_owned(), longest == 0, Value::Null);
            let limits = LONGEST.map(|own| (hours_of(own * 60), own * 60 == longest, ticks_of(own * 60)));
            let limits = [none].into_iter().chain(limits).collect();
            let now = if longest == 0 {
                t!("No limit").into()
            } else {
                hours_of(longest)
            };
            parts.push(open(t!("At most"), now, limits, "MaxRuntimeTicks"));
            let remove = Entry::new(IconName::Trash, t!("Remove"), move |app: &mut Self, _, _| {
                let mut rows = app.phone_value_of("Triggers").as_array().cloned().unwrap_or_default();
                if n < rows.len() {
                    rows.remove(n);
                    app.phone_set_value("Triggers", rows.into());
                }
            });
            parts.push(Part::Do(remove));
            Some(Listed {
                name: trigger_name(&row, clock_format()).into(),
                parts,
            })
        };
        self.phone_open_lines(make, cx);
    }

    /// What a backup has, and the button that puts it back, with a question before it.
    fn phone_backup(
        &mut self,
        editor: AdminEditor,
        mut line: Line,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        line.title = t!("Backup").into();
        let data = &self.content.server_data;
        let path = text_of(data, "Path");
        let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let has = |key: &str| {
            if data["Options"][key] == true {
                t!("Yes")
            } else {
                t!("No")
            }
        };
        let facts = [
            (t!("Date"), when(&data["DateCreated"]).unwrap_or_default()),
            (t!("Version of the server"), text_of(data, "ServerVersion").to_owned()),
            (t!("File"), file.to_owned()),
            (t!("Metadata"), has("Metadata").to_owned()),
            (t!("Subtitles"), has("Subtitles").to_owned()),
            (t!("Trickplay"), has("Trickplay").to_owned()),
        ];
        let facts = facts.into_iter().filter(|(_, value)| !value.is_empty()).enumerate();
        let facts = facts.map(|(n, (name, value))| {
            let row = Row {
                name: value.into(),
                second: name.into(),
                ..Default::default()
            };
            self.phone_row(("fact", n), row, look, screen, cx)
        });
        let mut parts: Vec<_> = facts.collect();
        let note = t!("Restoring replaces server data and restarts Jellyfin.");
        parts.push(self.phone_form_note(note, look, screen));
        let save = Save {
            name: t!("Restore backup").into(),
            kind: Kind::Danger,
            run: act(move |app, _, cx| {
                let words = [
                    t!("Restore this backup?"),
                    t!("Everything that has changed on the server since then is lost, and the server restarts."),
                    t!("Do not restore"),
                    t!("Restore backup"),
                ];
                let editor = editor.clone();
                let run = act(move |app, _, cx| {
                    let edited = app.content.server_data.clone();
                    app.save_editor(editor.clone(), edited, false, cx);
                });
                app.phone_ask(words.map(str::to_owned), run, cx);
            }),
        };
        self.phone_form_page(line, parts, Some(save), look, screen, cx)
    }

    /// The last lines of a log, and the ones before them.
    fn phone_log(&mut self, mut line: Line, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> PhonePage {
        if self.content.log_lines.is_empty() {
            // A log can have 10 MB, too much to look through for every frame.
            self.content.log_lines = starts_of(self.content.server_data.as_str().unwrap_or_default());
        }
        let text = self.content.server_data.as_str().unwrap_or_default();
        let lines = &self.content.log_lines;
        let offset = self.content.log_offset;
        let end = lines.len().saturating_sub(offset);
        let start = end.saturating_sub(LOG);
        if end > 0 {
            let range = t!(
                "Lines %{first} - %{last} of %{total}",
                first = start + 1,
                last = end,
                total = lines.len()
            );
            line.second = range.into();
        }
        for (id, name, icon, is_there, to) in [
            ("older", t!("Older"), IconName::ChevronLeft, start > 0, offset + LOG),
            (
                "newer",
                t!("Newer"),
                IconName::ChevronRight,
                offset > 0,
                offset.saturating_sub(LOG),
            ),
        ] {
            if is_there {
                let run = act(move |app, _, _| {
                    app.content.log_offset = to;
                    app.scroll.set_offset(Point::default());
                });
                line.buttons
                    .push(self.phone_row_button(id, icon, name, run, screen, cx));
            }
        }
        let text = lines_of(text, lines, start..end);
        let side = |side: f32| screen.dp(side);
        let words = div().px(side(16.)).text_size(side(12.)).line_height(side(17.));
        let words = words.text_color(look.ink.opacity(0.85)).child(text);
        self.phone_lines_page(line, vec![words.into_any_element()], look, screen)
    }
}

#[cfg(test)]
mod tests {
    use super::{Shape, hours_of, lines_of, often, starts_of, ticks_of, times, trigger_as, trigger_name};
    use serde_json::{Value, json};

    #[test]
    fn a_text_becomes_what_the_server_had() {
        for (key, value, text) in [
            ("ServerName", json!("Home"), "Home"),
            ("Interval", json!(10000), "10000"),
            (
                "KnownProxies",
                json!(["192.0.2.1", "192.0.2.2"]),
                "192.0.2.1\n192.0.2.2",
            ),
            ("WidthResolutions", json!([320, 640]), "320\n640"),
            (
                "PathInfos",
                json!([{"Path": "/media/a", "NetworkPath": "x"}]),
                "/media/a",
            ),
            (
                "TypeOptions",
                json!([{"Type": "Movie"}]),
                "[\n  {\n    \"Type\": \"Movie\"\n  }\n]",
            ),
        ] {
            let shape = Shape::of(key, &value);
            assert_eq!(shape.text(&value), text, "{key}");
            assert_eq!(shape.value(text, &value), Some(value), "{key}");
        }
        assert_eq!(Shape::Number.value("many", &json!(1)), None);
        assert_eq!(Shape::Numbers.value("320\nwide", &json!([320])), None);
        // It has to stay a list.
        assert_eq!(Shape::Json.value("{}", &json!([])), None);
    }

    #[test]
    fn a_list_gets_entries_of_its_own_kind() {
        let after = |key: &str, text: &str| Shape::of(key, &json!([])).value(text, &json!([]));
        assert_eq!(after("EnabledTuners", "a\nb"), Some(json!(["a", "b"])));
        assert_eq!(after("WidthResolutions", "320"), Some(json!([320])));
        // A guide provider and a library have these with objects.
        for key in ["ChannelMappings", "TypeOptions", "Rules"] {
            let text = r#"[{"Name": "1", "Value": "one"}]"#;
            assert_eq!(after(key, text), Some(json!([{"Name": "1", "Value": "one"}])), "{key}");
            assert_eq!(after(key, "one"), None, "{key}");
        }
        // A line cannot have such an entry.
        for entry in ["Hello,\n%name%", " - ", ""] {
            let value = json!(["a", entry]);
            let shape = Shape::of("Templates", &value);
            let text = shape.text(&value).replace("\"a\"", "\"b\"");
            assert_eq!(shape.value(&text, &value), Some(json!(["b", entry])), "{entry}");
        }
    }

    #[test]
    fn a_list_of_keys_can_be_seen() {
        let is_hidden = |key: &str, value: Value| Shape::of(key, &value).is_hidden(key);
        assert!(is_hidden("ApiKey", json!("a")) && is_hidden("Password", Value::Null));
        assert!(!is_hidden("ApiKeys", json!(["a", "b"])));
        assert!(!is_hidden("PasswordRules", json!({"Length": 8})));
        assert!(!is_hidden("ServerName", json!("Home")));
    }

    #[test]
    fn a_log_has_the_same_lines_when_they_are_counted_once() {
        for text in ["", "a", "a\n", "a\r\nb\n\nc", "\n", "a\u{e4}\nb\n"] {
            let (all, starts): (Vec<_>, _) = (text.lines().collect(), starts_of(text));
            assert_eq!(starts.len(), all.len(), "{text:?}");
            for start in 0..=all.len() {
                for end in start..=all.len() {
                    assert_eq!(
                        lines_of(text, &starts, start..end),
                        all[start..end].join("\n"),
                        "{text:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_limit_of_half_an_hour_is_no_hour() {
        assert_eq!(
            [30, 60, 90, 120].map(hours_of),
            ["30 minutes", "1 hour", "90 minutes", "2 hours"]
        );
    }

    #[test]
    fn a_folder_keeps_what_the_server_knows_about_it() {
        let before = json!([{"Path": "/media/a", "NetworkPath": "x"}, {"Path": "/media/b"}]);
        let after = Shape::Folders.value(" /media/a \n\n/media/new", &before);
        assert_eq!(
            after,
            Some(json!([{"Path": "/media/a", "NetworkPath": "x"}, {"Path": "/media/new"}]))
        );
    }

    #[test]
    fn a_trigger_says_when_it_runs() {
        let name = |trigger: Value| trigger_name(&trigger, "%H:%M");
        assert_eq!(
            name(json!({"Type": "DailyTrigger", "TimeOfDayTicks": 72_000_000_000_i64})),
            "Every day at 02:00"
        );
        let weekly = json!({"Type": "WeeklyTrigger", "TimeOfDayTicks": 0, "DayOfWeek": "Monday"});
        assert_eq!(name(weekly), "Monday at 00:00");
        assert_eq!(
            name(json!({"Type": "IntervalTrigger", "IntervalTicks": 432_000_000_000_i64})),
            "Every 12 hours"
        );
        assert_eq!(name(json!({"Type": "StartupTrigger"})), "When the server starts");
        assert_eq!(
            [often(15), often(60), often(10080)],
            ["Every 15 minutes", "Every hour", "Every 7 days"]
        );
    }

    #[test]
    fn another_kind_of_trigger_has_what_it_needs() {
        let daily = trigger_as("DailyTrigger", &Value::Null);
        assert_eq!(daily, json!({"Type": "DailyTrigger", "TimeOfDayTicks": ticks_of(120)}));
        let limited = json!({"Type": "DailyTrigger", "TimeOfDayTicks": 5, "MaxRuntimeTicks": 7});
        let weekly = json!({"Type": "WeeklyTrigger", "TimeOfDayTicks": 5, "DayOfWeek": "Sunday", "MaxRuntimeTicks": 7});
        assert_eq!(trigger_as("WeeklyTrigger", &limited), weekly);
        // The server refuses a time of day for a start of the server.
        assert_eq!(trigger_as("StartupTrigger", &daily), json!({"Type": "StartupTrigger"}));
    }

    #[test]
    fn the_times_of_a_day_have_the_one_that_is_chosen() {
        let all: Vec<_> = times(0, 23 * 60 + 30, 125).collect();
        assert_eq!((all.len(), all[5], all[4], all[6]), (49, 125, 120, 150));
        assert_eq!(times(1381, 1440, 1440).collect::<Vec<_>>(), [1410, 1440]);
    }
}
