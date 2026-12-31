//! The administration of the server: what happens there now, one line for each of its parts, and the parts that are
//! lists. The forms are in `server.rs`. Loading and orders are the ones of `src/admin.rs`.

use super::{
    PhonePage, Screen,
    dialog::device_icon,
    form::{Act, FormLine, Lines, Listed, Paper, Part, Right, Row, Typed, act, row_height},
    frame::Line,
    parts::{End, Entry, Kind, Look},
    schedule::near,
};
use crate::{
    Desktop, Item,
    admin::{editor_of, fields_of, row_actions},
    browse::Page,
    downloads, language, look,
    tv::{
        self, Question,
        admin::{device, id_of, last_run, plays, rows_of, text_of, way, when},
    },
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::api::{AdminEditor, Client, TICKS_PER_SECOND};
use jfc_text::{plural, t, texts};
use jiff::{Timestamp, tz::TimeZone};
use serde_json::{Value, json};
use std::rc::Rc;

/// The height of the lines, in dp.
const SERVER_LINE: f32 = 52.;
const SETTINGS_LINE: f32 = 48.;
/// The picture of what plays, and of a user, in dp.
const PICTURE: [f32; 2] = [80., 45.];
const FACE: f32 = 42.;
/// The colors behind the first letters of users.
const FACES: [u32; 5] = [0x3f5f80, 0x7a4b63, 0x4b7a5a, 0x80653f, 0x5a4b80];

/// A section of the administration with its name and its sign.
type Place = (&'static str, &'static str, IconName);

/// What the server has, and its settings. "Overview" has a line for each of them.
const SERVER: [Place; 6] = [
    ("Users", texts!("Users"), IconName::Users),
    ("Libraries", texts!("Libraries"), IconName::LibraryBig),
    ("Sessions", texts!("Devices and sessions"), IconName::MonitorSmartphone),
    ("Scheduled Tasks", texts!("Scheduled tasks"), IconName::CalendarClock),
    ("Server Plugins", texts!("Server plugins"), IconName::Puzzle),
    ("Activity", texts!("Activity and logs"), IconName::ScrollText),
];
const SETTINGS: [Place; 14] = [
    ("Server Themes", texts!("Server themes"), IconName::Palette),
    ("General", texts!("General"), IconName::Settings),
    ("Networking", texts!("Networking"), IconName::Network),
    ("Display", texts!("Display"), IconName::Monitor),
    ("Metadata", texts!("Metadata"), IconName::Tags),
    ("NFO", "NFO", IconName::FileText),
    ("Resume", texts!("Resume"), IconName::CirclePlay),
    ("Streaming", texts!("Streaming"), IconName::Wifi),
    ("Transcoding", texts!("Transcoding"), IconName::Cpu),
    ("Trickplay", texts!("Trickplay"), IconName::Images),
    (
        "Live TV settings",
        texts!("Live TV and recording"),
        IconName::RadioTower,
    ),
    ("Backups", texts!("Backups"), IconName::Archive),
    ("API Keys", texts!("API keys"), IconName::KeyRound),
    ("Repositories", texts!("Repositories"), IconName::Package),
];

/// The sections that are one page with small buttons at its top.
const TABS: [&[(&str, &str)]; 3] = [
    &[("Sessions", texts!("Sessions")), ("Devices", texts!("Devices"))],
    &[
        ("Server Plugins", texts!("Installed")),
        ("Plugin Catalog", texts!("Catalog")),
        ("Repositories", texts!("Repositories")),
    ],
    &[("Activity", texts!("Activity")), ("Logs", texts!("Logs"))],
];

/// The name of the page of a section.
pub(super) fn title_of(section: &str) -> &'static str {
    let first = TABS.iter().find(|tabs| tabs.iter().any(|(own, _)| *own == section));
    let first = first.map_or(section, |tabs| tabs[0].0);
    let mut places = SERVER.iter().chain(&SETTINGS);
    match places.find(|(own, ..)| *own == first) {
        Some((_, name, _)) => t(name),
        None if section == "Recording settings" => t!("Recording"),
        None => t!("Administration"),
    }
}

/// What the server does at the moment, so the page asks again and again.
pub(crate) fn shows_now(section: &str) -> bool {
    matches!(section, "Overview" | "Sessions" | "Scheduled Tasks")
}

/// When a user was here, like "12 minutes ago".
fn seen(time: &Value, now: i64) -> String {
    let Some(time) = time.as_str().and_then(|time| time.parse::<Timestamp>().ok()) else {
        return t!("Not signed in yet").into();
    };
    let minutes = (now - time.as_second()) / 60;
    let zone = TimeZone::system();
    let day = time.to_zoned(zone.clone()).date();
    let today = Timestamp::from_second(now).unwrap_or_default().to_zoned(zone).date();
    match minutes {
        ..2 => t!("now").into(),
        2..60 => plural!("%{count} minute ago", "%{count} minutes ago", count = minutes),
        _ if day == today => plural!("%{count} hour ago", "%{count} hours ago", count = minutes / 60),
        _ if today.yesterday().is_ok_and(|yesterday| day == yesterday) => t!("Yesterday").into(),
        _ if day.year() == today.year() => language::date(day, t!("%B %-d")),
        _ => language::date(day, t!("%B %-d, %Y")),
    }
}

/// The question before a row goes: what happens, the answer that changes nothing, and the other one.
fn question(action: &str, name: &str) -> [String; 4] {
    let (title, text, no, yes) = match action {
        "Delete user" => (
            t!("Delete the user %{name}?", name = name),
            t!("The marks and the settings of this user are lost."),
            t!("Keep the user"),
            t!("Delete user"),
        ),
        "Remove library" => (
            t!("Remove the library %{name}?", name = name),
            t!("The files stay on the server."),
            t!("Keep it"),
            t!("Remove library"),
        ),
        "Forget device" => (
            t!("Forget the device %{name}?", name = name),
            t!("Its user has to sign in there again."),
            t!("Keep it"),
            t!("Forget device"),
        ),
        "Uninstall" => (
            t!("Uninstall %{name}?", name = name),
            t!("It is gone after a restart of the server."),
            t!("Keep it"),
            t!("Uninstall"),
        ),
        "Revoke" => (
            t!("Revoke the key of %{name}?", name = name),
            t!("The application cannot use the server any more."),
            t!("Keep it"),
            t!("Revoke"),
        ),
        _ => (
            t!("Remove the repository %{name}?", name = name),
            t!("Its plugins are not in the catalog any more."),
            t!("Keep it"),
            t!("Remove"),
        ),
    };
    [title, text.into(), no.into(), yes.into()]
}

/// What to say when the server has done this.
fn done_of(action: &str) -> &'static str {
    match action {
        "Pause" => t!("Paused"),
        "Unpause" => t!("Plays now"),
        "Run" => t!("Running"),
        "Enable" => t!("The plugin works after a restart of the server."),
        "Disable" => t!("Disabled"),
        _ => t!("Stopped"),
    }
}

fn action_icon(action: &str) -> IconName {
    match action {
        "Run" | "Unpause" => IconName::Play,
        "Pause" => IconName::Pause,
        "Stop" | "Stop playback" => IconName::Square,
        "Enable" | "Disable" => IconName::Power,
        "Install" => IconName::Download,
        _ => IconName::Trash,
    }
}

/// How far something is that runs on the server.
fn percent(task: &Value) -> f32 {
    let percent = task["CurrentProgressPercentage"].as_f64().unwrap_or_default();
    percent.clamp(0., 100.) as f32
}

fn joined<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let parts = parts.into_iter().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(", ")
}

/// The heights of the lines of a long list, in dp. The other lists are short, and nobody knows how high their lines are.
fn heights_of(section: &str, rows: &[&Value], columns: usize) -> Vec<f32> {
    let has = |row: &Value, key: &str| !text_of(row, key).is_empty();
    let height = |row: &&Value| match section {
        "Devices" => row_height([
            has(row, "AppName") || has(row, "AppVersion") || has(row, "LastUserName"),
            has(row, "DateLastActivity"),
        ]),
        _ => row_height([true, false]),
    };
    if !matches!(section, "Users" | "Devices") {
        return Vec::new();
    }
    let lines = rows.chunks(columns);
    lines.map(|line| line.iter().map(height).fold(0., f32::max)).collect()
}

/// The name of a row in the lists.
fn name_of(row: &Value) -> &str {
    let names = ["Name", "FriendlyName", "name", "AppName", "Url", "Path", "Type"];
    let names = names.into_iter().map(|key| text_of(row, key));
    names.into_iter().find(|name| !name.is_empty()).unwrap_or_default()
}

fn order(
    name: &'static str,
    icon: IconName,
    run: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
) -> Part {
    Part::Do(Entry::new(icon, t(name), run))
}

impl Desktop {
    /// A page of the administration.
    pub(super) fn phone_admin(
        &mut self,
        section: &'static str,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        let look = &self.phone_look();
        // Without the server nobody is one until it is back.
        if !self.policy.is_administrator && !self.is_away() {
            let note = self.phone_form_note(t!("Administrator access required"), look, screen);
            return self.phone_lines_page(Line::new(title_of(section)), vec![note], look, screen);
        }
        match section {
            "Overview" => self.phone_overview(look, screen, cx),
            "Users" if self.content.admin_user.is_some() => self.phone_user(look, screen, window, cx),
            "Server Themes" => self.phone_branding(look, screen, window, cx),
            section if section != "Users" && !fields_of(section).is_empty() => {
                self.phone_settings_of(section, look, screen, window, cx)
            }
            _ => self.phone_section(section, look, screen, cx),
        }
    }

    /// Asks the server again. A form with changes asks the user before that.
    pub(super) fn phone_reload_button(&self, screen: &Screen, cx: &mut Context<Self>) -> AnyElement {
        let run = act(|app, _, cx| {
            let reload = act(|app, _, cx| app.refresh(cx));
            if !app.phone_asks_to_leave(reload, cx) {
                app.refresh(cx);
            }
        });
        self.phone_row_button("refresh", IconName::RefreshCw, t!("Refresh"), run, screen, cx)
    }

    /// The words in the place of what the server has not sent.
    pub(super) fn phone_not_here(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !self.tv.has_failed {
            return vec![self.phone_form_note(t!("Loading..."), look, screen)];
        }
        let again = self.phone_wide_button(screen, "again", t!("Try again"), None, Kind::Plain);
        let again = again.when(look::now().is_plain(), |d| {
            d.text_color(look.ink).bg(look.ink.opacity(0.12))
        });
        let again = again.on_click(cx.listener(|app, _, _, cx| app.refresh(cx)));
        let again = div().flex_none().px(screen.dp(16.)).flex().child(again);
        vec![
            self.phone_form_note(t!("This could not be loaded"), look, screen),
            again.into_any_element(),
        ]
    }

    fn phone_places_of(
        &self,
        places: &'static [Place],
        height: f32,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_columns = screen.has_columns();
        let lines = places.iter().map(|(section, name, icon)| {
            let page = Page::Admin(section);
            let entry = Entry::new(*icon, t(name), move |app: &mut Self, _, cx| app.go(page.clone(), cx));
            let entry = entry.end(if has_columns { End::Nothing } else { End::Arrow });
            self.phone_entry(screen, *section, entry, [height, 16.], cx)
        });
        let lines = div().when(has_columns, |d| d.grid().grid_cols(2)).children(lines);
        lines.into_any_element()
    }

    /// The scan of all libraries while it runs.
    fn phone_scan(&self, look: &Look, screen: &Screen) -> Option<AnyElement> {
        let side = |side: f32| screen.dp(side);
        if !self.scanning {
            return None;
        }
        let percent = self.scan_progress;
        let words = div().flex().items_center().text_size(side(15.)).line_height(side(20.));
        let words = words
            .child(div().flex_1().font_weight(FontWeight::MEDIUM).child(t!("Library scan")))
            .children(percent.map(|percent| {
                let percent = downloads::percent_of(percent);
                div().text_size(side(13.)).text_color(look.low()).child(percent)
            }));
        let full = div()
            .h_full()
            .w(relative(percent.unwrap_or_default() / 100.))
            .bg(look.accent);
        let bar = div().mt(side(10.)).h(side(3.)).rounded_full().overflow_hidden();
        let card = div()
            .mx(side(16.))
            .mt(side(4.))
            .mb(side(8.))
            .px(side(14.))
            .py(side(12.));
        let card = card.rounded(side(12.)).bg(look.ink.opacity(0.06)).child(words);
        let card = card.child(bar.bg(look.ink.opacity(0.35)).child(full));
        Some(card.into_any_element())
    }

    /// The devices that play something, in an order that does not change with every answer.
    fn phone_playing(&self) -> Vec<&Value> {
        let data = &self.content.server_data;
        let sessions = if matches!(self.page, Page::Admin("Overview")) {
            &data["Sessions"]
        } else {
            data
        };
        let mut playing: Vec<_> = rows_of(sessions).iter().filter(|session| plays(session)).collect();
        playing.sort_by_cached_key(|session| (device(session), id_of(session)));
        playing
    }

    fn phone_overview(&mut self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> PhonePage {
        let data = &self.content.server_data;
        let known = self.store.get().active().map(|server| server.name.clone());
        let name = data["ServerName"].as_str().map(str::to_owned).or(known);
        let name = name.unwrap_or_default();
        let dots = act(|app, _, cx| app.phone_open_server_menu(cx));
        let line = Line {
            second: joined([name.as_str(), text_of(data, "Version")]).into(),
            buttons: vec![
                self.phone_reload_button(screen, cx),
                self.phone_row_button("more", IconName::EllipsisVertical, t!("More"), dots, screen, cx),
            ],
            ..Line::new(t!("Administration"))
        };
        let mut parts: Vec<_> = self.phone_scan(look, screen).into_iter().collect();
        parts.push(self.phone_form_title(t!("Plays now"), None, look, screen));
        if data.is_null() {
            parts.extend(self.phone_not_here(look, screen, cx));
        } else {
            let playing = self.phone_playing();
            let is_empty = playing.is_empty();
            let rows = playing
                .into_iter()
                .map(|session| self.phone_session(session, look, screen, cx));
            parts.push(Self::phone_columns(rows.collect(), screen));
            if is_empty {
                parts.push(self.phone_form_note(t!("Nothing plays."), look, screen));
            }
        }
        parts.push(self.phone_form_title(t!("Server"), None, look, screen));
        parts.push(self.phone_places_of(&SERVER, SERVER_LINE, screen, cx));
        parts.push(self.phone_form_title(t!("Settings of the server"), None, look, screen));
        parts.push(self.phone_places_of(&SETTINGS, SETTINGS_LINE, screen, cx));
        self.phone_lines_page(line, parts, look, screen)
    }

    /// What can be done with the server itself.
    fn phone_open_server_menu(&mut self, cx: &mut Context<Self>) {
        let make = |app: &Self| {
            let about = Entry::new(IconName::Info, t!("About the server"), |app: &mut Self, _, cx| {
                app.phone_open_about(cx);
            });
            let ask = |name, icon, question: Question| {
                order(name, icon, move |app, _, cx| {
                    app.ask(question);
                    cx.notify();
                })
            };
            let scan = (!app.scanning).then(|| {
                order(texts!("Scan all libraries"), IconName::FolderSync, |app, _, cx| {
                    app.library_scan(true, cx);
                })
            });
            let parts = [Part::Do(about.end(End::Arrow))].into_iter().chain(scan);
            let power = [
                ask(tv::admin::RESTART, IconName::RotateCcw, Question::Restart),
                ask(tv::admin::SHUT_DOWN, IconName::Power, Question::ShutDown),
            ];
            Some(Listed {
                name: t!("Server").into(),
                parts: parts.chain(power).collect(),
            })
        };
        self.phone_open_lines(make, cx);
    }

    fn phone_open_about(&mut self, cx: &mut Context<Self>) {
        let make = |app: &Self| {
            let data = &app.content.server_data;
            let facts = [
                (t!("Name"), "ServerName"),
                (t!("Version"), "Version"),
                (t!("System"), "OperatingSystem"),
                (t!("Processor"), "SystemArchitecture"),
                (t!("Data"), "ProgramDataPath"),
                (t!("Cache"), "CachePath"),
                (t!("Logs"), "LogPath"),
                (t!("Converted video"), "TranscodingTempPath"),
            ];
            let facts = facts.into_iter().map(|(name, key)| (name, text_of(data, key)));
            let facts = facts.filter(|(_, value)| !value.is_empty());
            let facts = facts.map(|(name, value)| Part::Fact(name.into(), value.to_owned().into()));
            Some(Listed {
                name: t!("About the server").into(),
                parts: facts.collect(),
            })
        };
        self.phone_open_lines(make, cx);
    }

    /// A device that plays something, with the picture and how far it is.
    fn phone_session(&self, session: &Value, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> AnyElement {
        let item: Item = serde_json::from_value(session["NowPlayingItem"].clone()).unwrap_or_default();
        let position = session["PlayState"]["PositionTicks"].as_f64().unwrap_or_default();
        let length = item.run_time_ticks.filter(|length| *length > 0);
        let picture = self.phone_picture(&item, size(screen.dp(PICTURE[0]), screen.dp(PICTURE[1])), screen.dp(6.));
        let name = downloads::short_name(&item);
        let id = id_of(session);
        let open = {
            let id = id.clone();
            act(move |app, _, cx| app.phone_open_session(id.clone(), cx))
        };
        let row = Row {
            lead: Some(picture.into_any_element()),
            second: device(session).into(),
            percent: length.map(|length| (position / length as f64 * 100.).clamp(0., 100.) as f32),
            open: Some(open.clone()),
            end: vec![self.phone_row_dots(&name, open, screen, cx)],
            name: name.into(),
            ..Default::default()
        };
        self.phone_row(SharedString::from(id), row, look, screen, cx)
    }

    /// What a device plays, and what can be done about it. The sheet closes when it plays nothing any more.
    fn phone_open_session(&mut self, id: String, cx: &mut Context<Self>) {
        let make = move |app: &Self| {
            let session = app.phone_playing().into_iter().find(|session| id_of(session) == id)?;
            let item: Item = serde_json::from_value(session["NowPlayingItem"].clone()).unwrap_or_default();
            let position = session["PlayState"]["PositionTicks"].as_f64().unwrap_or_default();
            let position = crate::player::timestamp(position / TICKS_PER_SECOND);
            let time = item.duration().map(crate::player::timestamp);
            let time = time.map_or(position.clone(), |length| format!("{position} / {length}"));
            let client = [text_of(session, "Client"), text_of(session, "ApplicationVersion")].join(" ");
            let facts = [
                (t!("Title"), downloads::short_name(&item)),
                (t!("Position"), time),
                (t!("Playback"), way(session)),
                (t!("App"), client.trim().to_owned()),
            ];
            let facts = facts.into_iter().filter(|(_, value)| !value.is_empty());
            let facts = facts.map(|(name, value)| Part::Fact(name.into(), value.into()));
            Some(Listed {
                name: device(session).into(),
                parts: facts.chain(Self::phone_row_orders("Sessions", session)).collect(),
            })
        };
        self.phone_open_lines(make, cx);
    }

    /// What the server can do with a row at once.
    fn phone_row_orders(section: &'static str, row: &Value) -> Vec<Part> {
        let (id, version) = (id_of(row), text_of(row, "Version").to_owned());
        let actions = row_actions(section, row).iter().map(|&action| {
            let (id, version) = (id.clone(), version.clone());
            order(action, action_icon(action), move |app, _, cx| {
                let (id, version) = (id.clone(), version.clone());
                app.phone_order(done_of(action), cx, |app, cx| {
                    app.server_action(cx, move |client| client.admin_action(action, &id, &version));
                });
            })
        });
        actions.collect()
    }

    /// The line of a menu that takes a row away, after a question.
    pub(super) fn phone_row_end(&self, section: &'static str, row: &Value) -> Option<Part> {
        let action = self.removal(section, row)?;
        let row = row.clone();
        Some(order(action, action_icon(action), move |app, _, cx| {
            let (words, row) = (question(action, name_of(&row)), row.clone());
            let run = act(move |app, _, cx| app.remove_row(action, row.clone(), cx));
            app.phone_ask(words, run, cx);
        }))
    }

    /// Two columns where there is room for them.
    fn phone_columns(rows: Vec<AnyElement>, screen: &Screen) -> AnyElement {
        let rows = div()
            .when(screen.has_columns(), |d| d.grid().grid_cols(2))
            .children(rows);
        rows.into_any_element()
    }

    /// The small buttons above a page that has more than one section.
    fn phone_section_tabs(
        &self,
        section: &str,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tabs = TABS
            .into_iter()
            .find(|tabs| tabs.iter().any(|(own, _)| *own == section))?;
        let tabs = tabs.iter().map(|&(own, name)| {
            let run = act(move |app, _, cx| {
                app.page = Page::Admin(own);
                app.reload(cx);
            });
            (t(name).into(), own == section, run)
        });
        Some(self.phone_form_tabs(tabs, look, screen, cx))
    }

    /// A section that is a list.
    fn phone_section(
        &mut self,
        section: &'static str,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        if let Some(at) = self.phone.list_at.take().filter(|_| section == "Users") {
            // The rights of a user were open.
            self.scroll.set_offset(point(px(0.), at));
        }
        let data = &self.content.server_data;
        let is_here = !data.is_null();
        let mut parts: Vec<_> = self.phone_section_tabs(section, look, screen, cx).into_iter().collect();
        if section == "Libraries" {
            parts.extend(self.phone_scan(look, screen));
        }
        if !is_here {
            parts.extend(self.phone_not_here(look, screen, cx));
        } else if section == "Scheduled Tasks" {
            parts.extend(self.phone_tasks(look, screen, cx));
        } else if section == "Live TV settings" {
            parts.extend(self.phone_sources(look, screen, cx));
        } else {
            let mut rows: Vec<_> = rows_of(data).iter().collect();
            match section {
                // The server has the one that did something last at the top, so the lines would change places.
                "Sessions" => {
                    let place = |row: &&Value| (!plays(row), device(row), id_of(row));
                    rows.sort_by_cached_key(place);
                }
                // The server has them in no order.
                "Backups" => rows.sort_by_key(|row| std::cmp::Reverse(row["DateCreated"].as_str())),
                _ => {}
            }
            if rows.is_empty() {
                parts.push(self.phone_form_note(t!("No entries"), look, screen));
            }
            // A server can have hundreds of users and devices, so only the ones close to the screen are there.
            let columns = if screen.has_columns() { 2 } else { 1 };
            let heights = heights_of(section, &rows, columns);
            let (near, above, below) = if heights.is_empty() {
                (0..rows.len(), 0., 0.)
            } else {
                let scrolled = (-self.scroll.offset().y - screen.room()) / screen.dp(1.);
                near(&heights, scrolled, screen.page().size.height / screen.dp(1.))
            };
            let rows = rows.into_iter().enumerate().skip(near.start * columns);
            let rows: Vec<_> = rows
                .take(near.len() * columns)
                .map(|(n, row)| self.phone_section_row(section, n, row, look, screen, cx))
                .collect();
            let room = |height: f32| div().flex_none().h(screen.dp(height)).into_any_element();
            parts.extend([room(above), Self::phone_columns(rows, screen), room(below)]);
        }
        let line = Line {
            buttons: self.phone_section_buttons(section, is_here, screen, cx),
            ..Line::new(title_of(section))
        };
        self.phone_lines_page(line, parts, look, screen)
    }

    /// What the line at the top of a list has: something new comes with the plus.
    fn phone_section_buttons(
        &self,
        section: &'static str,
        is_here: bool,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let form = |editor: AdminEditor, name: &'static str| {
            act(move |app, _, cx| app.go(Page::Editor(editor.clone(), name.into()), cx))
        };
        let new: Option<(&'static str, Act)> = match section {
            "Users" => Some((t!("Add user"), form(AdminEditor::NewUser, t!("New user")))),
            "Libraries" => Some((t!("Add library"), form(AdminEditor::NewLibrary, t!("New library")))),
            "Repositories" => Some((
                t!("Add repository"),
                act(|app, window, cx| app.phone_open_repository(window, cx)),
            )),
            "API Keys" => Some((t!("Create key"), act(|app, window, cx| app.phone_open_key(window, cx)))),
            "Backups" => Some((t!("Create backup"), act(|app, _, cx| app.phone_open_backup(cx)))),
            "Live TV settings" => Some((t!("Add source"), act(|app, _, cx| app.phone_open_source(cx)))),
            _ => None,
        };
        let mut buttons = Vec::new();
        if section == "Libraries" && is_here && !self.scanning {
            let scan = act(|app, _, cx| app.library_scan(true, cx));
            let name = t!("Scan all libraries");
            buttons.push(self.phone_row_button("scan", IconName::FolderSync, name, scan, screen, cx));
        } else if section != "Users" {
            buttons.push(self.phone_reload_button(screen, cx));
        }
        if let Some((name, run)) = new.filter(|_| is_here) {
            buttons.push(self.phone_row_button("new", IconName::Plus, name, run, screen, cx));
        }
        buttons
    }

    /// The menu of a row: its form, what can be done with it at once, and how it goes away.
    fn phone_row_menu(&self, section: &'static str, row: &Value, is_tuner: bool) -> Act {
        let row = row.clone();
        act(move |app, _, cx| {
            let row = row.clone();
            let make = move |app: &Self| {
                let mut parts = Vec::new();
                if section == "Users" {
                    parts.extend(app.phone_user_orders(&row));
                }
                if let Some(editor) = editor_of(section, &row, is_tuner) {
                    let (name, icon) = match editor {
                        AdminEditor::Device(_) => (texts!("Rename"), IconName::Pencil),
                        AdminEditor::Library(_) => (texts!("Options"), IconName::Settings),
                        _ => (texts!("Settings"), IconName::Settings),
                    };
                    let title = name_of(&row).to_owned();
                    parts.push(order(name, icon, move |app, _, cx| {
                        app.go(Page::Editor(editor.clone(), title.clone()), cx);
                    }));
                }
                if section == "Libraries" {
                    let editor = AdminEditor::RenameLibrary(text_of(&row, "Name").to_owned());
                    parts.push(order(texts!("Rename"), IconName::Pencil, move |app, _, cx| {
                        app.go(Page::Editor(editor.clone(), t!("Rename library").into()), cx);
                    }));
                }
                if section == "API Keys" {
                    let key = text_of(&row, "AccessToken").to_owned();
                    parts.push(order(texts!("Copy key"), IconName::Copy, move |app, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(key.clone()));
                        app.tell(t!("Copied"));
                    }));
                }
                if section == "Repositories"
                    && let Some(is_on) = row["Enabled"].as_bool()
                {
                    let name = if is_on { texts!("Disable") } else { texts!("Enable") };
                    let row = row.clone();
                    parts.push(order(name, IconName::Power, move |app, _, cx| {
                        app.phone_turn_repository(&row, !is_on, cx);
                    }));
                }
                parts.extend(Self::phone_row_orders(section, &row));
                parts.extend(app.phone_row_end(section, &row));
                Some(Listed {
                    name: name_of(&row).to_owned().into(),
                    parts,
                })
            };
            app.phone_open_lines(make, cx);
        })
    }

    fn phone_turn_repository(&mut self, row: &Value, is_on: bool, cx: &mut Context<Self>) {
        let original = self.content.server_data.clone();
        let mut rows = original.as_array().cloned().unwrap_or_default();
        if let Some(own) = rows.iter_mut().find(|own| *own == row) {
            own["Enabled"] = is_on.into();
            self.server_action(cx, move |client| client.save_repositories(&original, &rows));
        }
    }

    fn phone_section_row(
        &self,
        section: &'static str,
        n: usize,
        row: &Value,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = |key: &str| text_of(row, key);
        let sign = |icon: IconName| {
            let sign = Icon::new(icon).size(screen.dp(24.));
            Some(div().flex_none().opacity(0.8).child(sign).into_any_element())
        };
        let name = name_of(row).to_owned();
        let menu = || self.phone_row_menu(section, row, false);
        let form = |editor: AdminEditor| {
            let title = name.clone();
            act(move |app, _, cx| app.go(Page::Editor(editor.clone(), title.clone()), cx))
        };
        let date = |key: &str| when(&row[key]).unwrap_or_default();
        let is_off = matches!(text("Status"), "Disabled") || row["Enabled"] == false;
        let mut has_menu = true;
        let line = match section {
            "Users" => {
                let is_off = row["Policy"]["IsDisabled"] == true;
                let kind = if row["Policy"]["IsAdministrator"] == true {
                    t!("Administrator")
                } else {
                    ""
                };
                let second = if is_off {
                    t!("Disabled").into()
                } else {
                    joined([kind, &seen(&row["LastActivityDate"], tv_now())])
                };
                Row {
                    lead: Some(self.phone_user_face(n, row, screen).into_any_element()),
                    second: second.into(),
                    is_dim: is_off,
                    open: Some(act(move |app, _, cx| app.phone_open_user(n, cx))),
                    ..Default::default()
                }
            }
            "Libraries" => {
                let folders = row["Locations"].as_array().into_iter().flatten();
                let folders = folders.filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
                Row {
                    lead: sign(tv::library_icon(text("CollectionType"))),
                    third: folders.into(),
                    open: editor_of(section, row, false).map(form),
                    ..Default::default()
                }
            }
            "Sessions" if plays(row) => return self.phone_session(row, look, screen, cx),
            "Sessions" => {
                has_menu = false;
                let client = [text("Client"), text("ApplicationVersion")].join(" ");
                Row {
                    lead: sign(device_icon(row)),
                    second: client.into(),
                    ..Default::default()
                }
            }
            "Devices" => {
                let app = [text("AppName"), text("AppVersion")].join(" ");
                Row {
                    lead: sign(device_icon(&json!({"DeviceName": name, "Client": text("AppName")}))),
                    second: joined([app.trim(), text("LastUserName")]).into(),
                    third: date("DateLastActivity").into(),
                    open: Some(menu()),
                    ..Default::default()
                }
            }
            "Server Plugins" => {
                let state = text("Status");
                let state = if state == "Active" {
                    String::new()
                } else {
                    language::server_word(state)
                };
                Row {
                    lead: sign(IconName::Puzzle),
                    second: joined([text("Version"), &state]).into(),
                    third: text("Description").trim().to_owned().into(),
                    is_dim: is_off,
                    open: Some(editor_of(section, row, false).map_or_else(menu, form)),
                    ..Default::default()
                }
            }
            "Plugin Catalog" => {
                has_menu = false;
                // It has all versions with their changes, too much to copy for every frame.
                let open = act(move |app, _, cx| {
                    if let Some(row) = rows_of(&app.content.server_data).get(n).cloned() {
                        app.phone_open_package(row, cx);
                    }
                });
                Row {
                    lead: sign(IconName::Package),
                    second: joined([text("category"), text("owner")]).into(),
                    third: text("overview").trim().to_owned().into(),
                    open: Some(open),
                    ..Default::default()
                }
            }
            "Repositories" => Row {
                lead: sign(IconName::Package),
                second: if is_off { t!("Disabled") } else { "" }.into(),
                third: text("Url").to_owned().into(),
                is_dim: is_off,
                open: Some(menu()),
                ..Default::default()
            },
            "Activity" => {
                has_menu = false;
                let about = ["Overview", "ShortOverview"].map(text);
                let row = row.clone();
                Row {
                    second: date("Date").into(),
                    third: about
                        .into_iter()
                        .find(|text| !text.is_empty())
                        .unwrap_or_default()
                        .to_owned()
                        .into(),
                    open: Some(act(move |app, _, cx| app.phone_open_activity(row.clone(), cx))),
                    ..Default::default()
                }
            }
            "Logs" => {
                has_menu = false;
                let size = row["Size"].as_u64().map(downloads::size).unwrap_or_default();
                Row {
                    lead: sign(IconName::FileText),
                    second: joined([date("DateModified").as_str(), &size]).into(),
                    open: editor_of(section, row, false).map(form),
                    ..Default::default()
                }
            }
            "Backups" => {
                has_menu = false;
                Row {
                    lead: sign(IconName::Archive),
                    name: date("DateCreated").into(),
                    third: text("Path").to_owned().into(),
                    open: editor_of(section, row, false).map(form),
                    ..Default::default()
                }
            }
            _ => Row {
                lead: sign(IconName::KeyRound),
                second: date("DateCreated").into(),
                open: Some(menu()),
                ..Default::default()
            },
        };
        let end = has_menu.then(|| self.phone_row_dots(&name, menu(), screen, cx));
        let name = if section == "Sessions" {
            device(row).into()
        } else if line.name.is_empty() {
            name.into()
        } else {
            line.name.clone()
        };
        let line = Row {
            name,
            end: end.into_iter().collect(),
            ..line
        };
        self.phone_row(("row", n), line, look, screen, cx)
    }

    /// The picture of a user, or the first letter of the name.
    fn phone_user_face(&self, n: usize, user: &Value, screen: &Screen) -> Div {
        let side = screen.dp(FACE);
        let face = div().flex_none().size(side).rounded_full().overflow_hidden();
        let known = serde_json::from_value(user.clone()).ok();
        let url = known.and_then(|user| self.client.as_ref()?.user_image_url(&user));
        if let Some(picture) = url.and_then(|url| self.artwork(url)) {
            return face.child(img(picture).size_full().rounded_full().object_fit(ObjectFit::Cover));
        }
        let letter = text_of(user, "Name").chars().next().unwrap_or('?');
        face.bg(rgb(FACES[n % FACES.len()]))
            .text_color(white())
            .text_size(side * 0.5)
            .line_height(side)
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .justify_center()
            .child(letter.to_uppercase().to_string())
    }

    fn phone_open_user(&mut self, n: usize, cx: &mut Context<Self>) {
        self.content.admin_user = Some(n);
        self.content.admin_edits.clear();
        self.phone.list_at = Some(self.scroll.offset().y);
        self.scroll.set_offset(Point::default());
        self.phone_ask_devices(cx);
        cx.notify();
    }

    /// The new password of a user. The server asks the ones for their own password, so they change it in the profile.
    pub(super) fn phone_user_orders(&self, user: &Value) -> Vec<Part> {
        let id = text_of(user, "Id").to_owned();
        let is_own = self
            .client
            .as_ref()
            .and_then(|client| client.user_id().ok())
            .is_some_and(|own| own == id);
        if is_own {
            return Vec::new();
        }
        let name = text_of(user, "Name").to_owned();
        vec![order(texts!("New password"), IconName::Lock, move |app, window, cx| {
            app.phone_open_password(id.clone(), &name, window, cx);
        })]
    }

    fn phone_open_password(&mut self, id: String, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let field = Self::phone_line_field(String::new(), SharedString::default(), true, window, cx);
        let typed = Typed {
            name: name.to_owned().into(),
            fields: vec![(t!("New password").into(), field)],
            make: None,
            button: t!("Save").into(),
            take: Box::new(move |app, texts, window, cx| {
                let (id, password) = (id.clone(), texts.concat());
                if password.is_empty() {
                    app.notice = t!("Enter a new password").into();
                    return;
                }
                app.phone_close_typed(window, cx);
                app.run_task(
                    cx,
                    move |client: Client| client.set_password(&id, &password),
                    |app, (), _| app.tell(t!("The password is changed.")),
                );
            }),
        };
        self.phone_open_typed(typed, window, cx);
    }

    /// The tasks below their categories.
    fn phone_tasks(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut tasks: Vec<_> = rows_of(&self.content.server_data).iter().collect();
        tasks.sort_by_key(|task| ["Category", "Name"].map(|key| text_of(task, key)));
        let mut parts = Vec::new();
        for group in tasks.chunk_by(|a, b| a["Category"] == b["Category"]) {
            let title = text_of(group[0], "Category").to_owned();
            parts.push(self.phone_form_title(title, None, look, screen));
            let rows = group.iter().map(|task| {
                let id = id_of(task);
                let state = text_of(task, "State");
                let runs = matches!(state, "Running" | "Cancelling");
                let open = {
                    let id = id.clone();
                    act(move |app, _, cx| app.phone_open_task(id.clone(), cx))
                };
                let name = text_of(task, "Name").to_owned();
                let second = if runs {
                    joined([
                        language::server_word(state).as_str(),
                        &downloads::percent_of(percent(task)),
                    ])
                } else {
                    last_run(task)
                };
                let row = Row {
                    second: second.into(),
                    percent: runs.then(|| percent(task)),
                    open: Some(open.clone()),
                    end: vec![self.phone_row_dots(&name, open, screen, cx)],
                    name: name.into(),
                    ..Default::default()
                };
                self.phone_row(SharedString::from(id), row, look, screen, cx)
            });
            let rows = rows.collect();
            parts.push(Self::phone_columns(rows, screen));
        }
        parts
    }

    fn phone_open_task(&mut self, id: String, cx: &mut Context<Self>) {
        let make = move |app: &Self| {
            let task = rows_of(&app.content.server_data)
                .iter()
                .find(|task| id_of(task) == id)?;
            let name = text_of(task, "Name").to_owned();
            let mut parts = Vec::new();
            if !text_of(task, "Description").is_empty() {
                parts.push(Part::Note(text_of(task, "Description").to_owned().into()));
            }
            if let Some(last) = when(&task["LastExecutionResult"]["EndTimeUtc"]) {
                parts.push(Part::Fact(t!("Last run").into(), last.into()));
            }
            parts.extend(Self::phone_row_orders("Scheduled Tasks", task));
            let (editor, title) = (AdminEditor::Task(id.clone()), name.clone());
            let times = Entry::new(
                IconName::CalendarClock,
                t!("When it runs"),
                move |app: &mut Self, _, cx| {
                    app.go(Page::Editor(editor.clone(), title.clone()), cx);
                },
            );
            parts.push(Part::Do(times.end(End::Arrow)));
            Some(Listed {
                name: name.into(),
                parts,
            })
        };
        self.phone_open_lines(make, cx);
    }

    /// Tuners, guide providers, and the way to the settings of recordings.
    fn phone_sources(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let data = &self.content.server_data;
        let mut parts = Vec::new();
        for (title, key, icon) in [
            (t!("Tuners"), "TunerHosts", IconName::SatelliteDish),
            (t!("Guide providers"), "ListingProviders", IconName::CalendarClock),
        ] {
            parts.push(self.phone_form_title(title, None, look, screen));
            let rows = data[key].as_array().into_iter().flatten().enumerate();
            let rows: Vec<_> = rows
                .map(|(n, row)| {
                    let is_tuner = key == "TunerHosts";
                    let title = ["FriendlyName", "Path", "Url", "Type"].map(|key| text_of(row, key));
                    let title = title
                        .into_iter()
                        .find(|text| !text.is_empty())
                        .unwrap_or_default()
                        .to_owned();
                    let editor = editor_of("Live TV settings", row, is_tuner);
                    let sign = Icon::new(icon).size(screen.dp(24.));
                    let line = Row {
                        lead: Some(div().flex_none().opacity(0.8).child(sign).into_any_element()),
                        name: title.clone().into(),
                        second: joined([text_of(row, "Type"), text_of(row, "Url")]).into(),
                        open: editor.map(|editor| {
                            act(move |app, _, cx| app.go(Page::Editor(editor.clone(), title.clone()), cx))
                        }),
                        ..Default::default()
                    };
                    self.phone_row((key, n), line, look, screen, cx)
                })
                .collect();
            if rows.is_empty() {
                parts.push(self.phone_form_note(t!("No entries"), look, screen));
            }
            parts.push(Self::phone_columns(rows, screen));
        }
        parts.push(self.phone_form_title(t!("Recording"), None, look, screen));
        let guide = act(|app, _, cx| {
            app.phone_order(t!("The server gets the guide."), cx, |app, cx| {
                app.server_action(cx, |client| client.admin_action("Refresh guide", "", ""));
            });
        });
        let recording = act(|app, _, cx| app.go(Page::Admin("Recording settings"), cx));
        for (id, line) in [
            (
                "recording",
                FormLine::new(t!("Settings of the recordings"), Right::Arrow, Some(recording)),
            ),
            (
                "guide",
                FormLine::new(t!("Refresh the guide now"), Right::Nothing, Some(guide)),
            ),
        ] {
            parts.push(self.phone_form_line(id, line, look, screen, cx));
        }
        parts
    }

    fn phone_open_source(&mut self, cx: &mut Context<Self>) {
        let make = |_: &Self| {
            let new = |name, icon, editor: AdminEditor, title: &'static str| {
                order(name, icon, move |app, _, cx| {
                    app.go(Page::Editor(editor.clone(), title.into()), cx);
                })
            };
            Some(Listed {
                name: t!("Add source").into(),
                parts: vec![
                    new(
                        texts!("Tuner"),
                        IconName::SatelliteDish,
                        AdminEditor::Tuner(String::new()),
                        t!("New tuner"),
                    ),
                    new(
                        texts!("Guide provider"),
                        IconName::CalendarClock,
                        AdminEditor::Provider(String::new()),
                        t!("New guide provider"),
                    ),
                ],
            })
        };
        self.phone_open_lines(make, cx);
    }

    fn phone_open_activity(&mut self, row: Value, cx: &mut Context<Self>) {
        let make = move |_: &Self| {
            let mut texts = vec![text_of(&row, "ShortOverview"), text_of(&row, "Overview")];
            texts.retain(|text| !text.is_empty());
            let time = when(&row["Date"]).unwrap_or_default();
            let time = Part::Fact(t!("Time").into(), time.into());
            let texts = texts.into_iter().map(|text| Part::Note(text.to_owned().into()));
            Some(Listed {
                name: text_of(&row, "Name").to_owned().into(),
                parts: [time].into_iter().chain(texts).collect(),
            })
        };
        self.phone_open_lines(make, cx);
    }

    /// What the catalog says about a plugin, with the button that installs it.
    fn phone_open_package(&mut self, row: Value, cx: &mut Context<Self>) {
        let action = self.removal("Plugin Catalog", &row);
        let shown = row.clone();
        let make = move |_: &Self| {
            let row = &shown;
            let version = text_of(&row["versions"][0], "version");
            let facts = [
                (t!("Version"), version),
                (t!("Category"), text_of(row, "category")),
                (t!("Author"), text_of(row, "owner")),
            ];
            let facts = facts.into_iter().filter(|(_, value)| !value.is_empty());
            let facts = facts.map(|(name, value)| Part::Fact(name.into(), value.to_owned().into()));
            let about = ["description", "overview"].map(|key| text_of(row, key).trim());
            let about = about.into_iter().find(|text| !text.is_empty()).unwrap_or_default();
            let notes = [about, t!("The plugin works after a restart of the server.")];
            let notes = notes.into_iter().filter(|text| !text.is_empty());
            let notes = notes.map(|text| Part::Note(text.to_owned().into()));
            Some(Listed {
                name: text_of(row, "name").to_owned().into(),
                parts: facts.chain(notes).collect(),
            })
        };
        let lines = Lines {
            back: None,
            make: Box::new(make),
            foot: action.map(|action| {
                let install = act(move |app, _, cx| {
                    app.phone_order(
                        t!("The server installs it. It works after a restart."),
                        cx,
                        |app, cx| {
                            app.remove_row(action, row.clone(), cx);
                        },
                    );
                });
                (t!("Install").into(), install)
            }),
        };
        self.phone_open_paper(Paper::Lines(Rc::new(lines)), cx);
    }

    fn phone_open_repository(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut field = || Self::phone_line_field(String::new(), SharedString::default(), false, window, cx);
        let fields = vec![(t!("Name").into(), field()), (t!("Manifest URL").into(), field())];
        let typed = Typed {
            name: t!("Add repository").into(),
            fields,
            make: None,
            button: t!("Add").into(),
            take: Box::new(|app, texts, window, cx| {
                if app.add_repository(texts[0].trim(), texts[1].trim(), cx) {
                    app.phone_close_typed(window, cx);
                }
            }),
        };
        self.phone_open_typed(typed, window, cx);
    }

    fn phone_open_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = Self::phone_line_field(String::new(), SharedString::default(), false, window, cx);
        let typed = Typed {
            name: t!("Create key").into(),
            fields: vec![(t!("Application name").into(), field)],
            make: None,
            button: t!("Create key").into(),
            take: Box::new(|app, texts, window, cx| {
                let name = texts.concat().trim().to_owned();
                if name.is_empty() {
                    app.notice = t!("Enter a name").into();
                    return;
                }
                app.phone_close_typed(window, cx);
                app.server_action(cx, move |client| client.admin_action("Create key", &name, ""));
            }),
        };
        self.phone_open_typed(typed, window, cx);
    }

    /// What a new backup has besides the database.
    fn phone_open_backup(&mut self, cx: &mut Context<Self>) {
        let make = |app: &Self| {
            let edits = &app.content.admin_edits;
            let switches = [texts!("Metadata"), texts!("Subtitles"), texts!("Trickplay")].map(|key| {
                let is_on = edits.get(key) == Some(&Value::Bool(true));
                let turn = act(move |app, _, _| {
                    app.content.admin_edits.insert(key.to_owned(), (!is_on).into());
                });
                Part::Switch(t(key).into(), is_on, turn)
            });
            let note = Part::Note(t!("The database is always a part of it.").into());
            Some(Listed {
                name: t!("Create backup").into(),
                parts: [note].into_iter().chain(switches).collect(),
            })
        };
        let create = act(|app, _, cx| {
            let flags = Value::Object(std::mem::take(&mut app.content.admin_edits));
            app.server_action(cx, move |client| client.create_backup(&flags));
            app.tell(t!("The server makes the backup."));
        });
        let lines = Lines {
            back: None,
            make: Box::new(make),
            foot: Some((t!("Create backup").into(), create)),
        };
        self.phone_open_paper(Paper::Lines(Rc::new(lines)), cx);
    }
}

fn tv_now() -> i64 {
    Timestamp::now().as_second()
}

#[cfg(test)]
mod tests {
    use super::{SERVER, SETTINGS, TABS, done_of, heights_of, name_of, near, question, row_actions, seen, title_of};
    use crate::{AssetSource, ClientAssets, admin::SECTIONS};
    use gpui_kit::assets::IconName;
    use serde_json::json;

    #[test]
    fn every_section_of_the_desktop_has_a_place_on_a_phone() {
        let lines = SERVER.iter().chain(&SETTINGS).map(|(section, ..)| *section);
        let tabs = TABS.iter().flat_map(|tabs| tabs.iter().map(|(section, _)| *section));
        // The first page, and a line of "Live TV and recording".
        let places: Vec<_> = lines.chain(tabs).chain(["Overview", "Recording settings"]).collect();
        for section in SECTIONS {
            assert!(places.contains(section), "{section}");
        }
        for section in places {
            assert!(SECTIONS.contains(&section), "{section}");
        }
        let signs = SERVER.iter().chain(&SETTINGS).map(|(.., icon)| *icon);
        let others = [
            IconName::FileUp,
            IconName::FolderSync,
            IconName::Lock,
            IconName::Monitor,
            IconName::SatelliteDish,
        ];
        for icon in signs.chain(others) {
            assert!(ClientAssets.load(&icon.path()).unwrap().is_some(), "{}", icon.path());
        }
        assert_eq!(
            ["Devices", "Repositories", "Logs", "NFO"].map(title_of),
            ["Devices and sessions", "Server plugins", "Activity and logs", "NFO"]
        );
    }

    #[test]
    fn the_answer_that_changes_nothing_comes_first() {
        let actions = [
            "Delete user",
            "Remove library",
            "Forget device",
            "Uninstall",
            "Revoke",
            "Remove",
        ];
        for action in actions {
            let [title, text, no, yes] = question(action, "Ada");
            assert!(
                title.contains("Ada") && title.ends_with('?') && !text.is_empty(),
                "{action}"
            );
            assert!(no.starts_with("Keep"), "{action}");
            assert_eq!(yes, action);
        }
    }

    #[test]
    fn every_order_says_what_it_has_done() {
        let session = |is_paused: bool| {
            let state = json!({"IsPaused": is_paused});
            json!({"SupportsRemoteControl": true, "NowPlayingItem": {}, "PlayState": state})
        };
        let says = |row: serde_json::Value| -> Vec<_> {
            let actions = row_actions("Sessions", &row).iter();
            actions.map(|action| done_of(action)).collect()
        };
        assert_eq!(says(session(false)), ["Paused", "Stopped"]);
        assert_eq!(says(session(true)), ["Plays now", "Stopped"]);
        assert_eq!(
            ["Run", "Stop", "Disable"].map(done_of),
            ["Running", "Stopped", "Disabled"]
        );
        assert!(done_of("Enable").contains("restart"));
    }

    #[test]
    fn a_long_list_has_only_the_lines_near_the_screen() {
        let row = json!({"Name": "Phone", "AppName": "Web", "DateLastActivity": "2026-12-28T12:00:00Z"});
        let rows = vec![&row; 501];
        // Three lines need more than the least height.
        assert!(
            heights_of("Devices", &rows, 1)
                .iter()
                .all(|height| (*height - 72.8).abs() < 0.01)
        );
        assert_eq!(heights_of("Users", &rows, 1), [68.; 501]);
        let columns = heights_of("Users", &rows, 2);
        assert_eq!(columns.len(), 251);
        let (range, above, below) = near(&columns, 6800., 700.);
        assert!(range.contains(&100) && range.len() < 25);
        assert_eq!(above + below + range.len() as f32 * 68., 251. * 68.);
        assert!(heights_of("Activity", &rows, 1).is_empty());
    }

    #[test]
    fn a_user_was_here_some_time_ago() {
        const NOW: i64 = 1_798_459_200; // 2026-12-28 12:00 UTC
        let ago = |seconds: i64| {
            let time = jiff::Timestamp::from_second(NOW - seconds).unwrap().to_string();
            seen(&json!(time), NOW)
        };
        assert_eq!([ago(0), ago(90), ago(720)], ["now", "now", "12 minutes ago"]);
        assert_eq!(ago(4 * 86_400), "December 24");
        assert_eq!(ago(400 * 86_400), "November 23, 2025");
        assert_eq!(seen(&json!(null), NOW), "Not signed in yet");
    }

    #[test]
    fn every_row_has_a_name() {
        for (row, name) in [
            (json!({"Name": "TMDb", "Url": "x"}), "TMDb"),
            (
                json!({"Id": "1", "FriendlyName": "", "Url": "list.m3u", "Type": "m3u"}),
                "list.m3u",
            ),
            (json!({"FriendlyName": "Roof", "Url": "list.m3u"}), "Roof"),
            (json!({"name": "Bookshelf", "guid": "1"}), "Bookshelf"),
            (json!({"AppName": "Script", "AccessToken": "x"}), "Script"),
        ] {
            assert_eq!(name_of(&row), name);
        }
    }
}
