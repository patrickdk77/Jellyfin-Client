use super::*;
use gpui_kit::DeferredScrollToItem;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Account,
    Sort,
    Filter,
    /// The values of one of `browse::FACETS`.
    Facet(usize),
    /// What can be chosen on the page of a title before it starts, and what is behind its three dots.
    Version,
    Audio,
    Subtitles,
    More,
    /// The whole text about a title.
    About,
    /// The menu of the selected card.
    Card,
    /// What only some users can do with a title.
    Edit,
    /// These have what is a dialog on the desktop.
    Delete,
    Refresh,
    Info,
    /// The playlists or the collections, to add something to one of them.
    AddTo(&'static str),
    /// Asks for the name of a new playlist, collection or group.
    Name(&'static str),
    /// What can be done with the titles that are selected.
    Selection,
    /// The groups of SyncPlay.
    Groups,
    /// The message that was shown last.
    Message,
    /// The menus of the player.
    Player(player::Menu),
    /// The values of the selected setting.
    Choice,
    Ask(Question),
    /// The devices that can play instead of this one.
    Devices,
    /// What the other device plays, and how loud it is.
    Remote,
    Volume,
    /// The dialog of a plugin.
    Dialog,
    /// What opens over a photo.
    Photo(photos::Menu),
    /// What can be done with a program of the guide and with a channel.
    Program,
    /// The time of the guide, and the other pages of Live TV.
    Day,
    Live,
    /// What to take along of a title.
    Wanted,
    /// What can be done with a download.
    Mark,
    /// How many of the next episodes of a show stay here.
    Keep,
    /// What can be done with a device or a task of the server, and all about something that has happened there.
    Server,
    /// What the pages that change a title ask.
    Page(edit::Ask),
    /// The chapters of the open book.
    Contents,
}

impl Kind {
    /// Whether Back leads to the list that has opened this one.
    fn is_step(self) -> bool {
        matches!(
            self,
            Self::Edit
                | Self::Delete
                | Self::Refresh
                | Self::Info
                | Self::AddTo(_)
                | Self::Name(_)
                | Self::Page(edit::Ask::Delete)
        )
    }

    /// Whether it is a menu without texts, fields and sliders, see `look::in_menu`.
    fn has_only_lines(self) -> bool {
        matches!(
            self,
            Self::Account
                | Self::Sort
                | Self::Filter
                | Self::Facet(_)
                | Self::Version
                | Self::Audio
                | Self::Subtitles
                | Self::More
                | Self::Card
                | Self::Edit
                | Self::AddTo(_)
                | Self::Selection
                | Self::Groups
                | Self::Player(_)
                | Self::Choice
                | Self::Devices
                | Self::Program
                | Self::Day
                | Self::Live
                | Self::Mark
                | Self::Keep
                | Self::Contents
        )
    }

    /// Whether it asks for something that has to be typed.
    pub(super) fn has_field(self) -> bool {
        matches!(self, Self::Name(_) | Self::Page(edit::Ask::Field(_)))
    }

    /// Whether it is a text without lines to select.
    fn is_text(self) -> bool {
        matches!(self, Self::About | Self::Info)
    }
}

/// What the app asks before it does something that takes work to undo.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Question {
    SignOut,
    /// There are downloads, which can stay or go.
    SignOutWith,
    /// All downloads go.
    Downloads,
    Keys,
    /// The settings of the plugin that is open.
    Plugin,
    /// The recording in `Guide::timer`.
    Recording {
        is_series: bool,
    },
    Restart,
    ShutDown,
}

impl Question {
    /// The question, the answer that changes nothing, and the other one.
    pub(crate) fn words(self) -> [&'static str; 3] {
        match self {
            Self::SignOut => [t!("Sign out?"), t!("Stay signed in"), t!("Sign out")],
            Self::SignOutWith => [t!("Sign out?"), t!("Stay signed in"), t(downloads::KEEP)],
            Self::Downloads => [t!("Remove all downloads?"), t!("Keep them"), t!("Remove everything")],
            Self::Keys => [t!("Reset keys?"), t!("Keep my keys"), t!("Reset keys")],
            Self::Plugin => [t!("Reset settings?"), t!("Keep my settings"), t!("Reset settings")],
            Self::Recording { is_series: false } => [
                t!("Cancel recording?"),
                t!("Keep the recording"),
                t!("Cancel recording"),
            ],
            Self::Recording { is_series: true } => [t!("Cancel series?"), t!("Keep the series"), t!("Cancel series")],
            Self::Restart => [t!("Restart the server?"), t!("Keep it running"), t(admin::RESTART)],
            Self::ShutDown => [t!("Shut down the server?"), t!("Keep it running"), t(admin::SHUT_DOWN)],
        }
    }

    pub(crate) fn agree(self, app: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>) {
        match self {
            Self::SignOut => app.shortcut("Sign Out", window, cx),
            Self::SignOutWith => app.sign_out(false, window, cx),
            Self::Downloads => app.remove_all_downloads(),
            Self::Keys => app.store.update(|s| s.ui.keys.clear()),
            Self::Plugin => app.tv_reset_plugin(window, cx),
            Self::Recording { is_series } => app.tv_cancel_timer(is_series, cx),
            Self::Restart => app.server_action(cx, |client| client.admin_action("Restart server", "", "")),
            Self::ShutDown => app.server_action(cx, |client| client.admin_action("Shut down server", "", "")),
        }
    }
}

/// A list at the right side, over the page.
pub(super) struct List {
    pub(super) kind: Kind,
    at: usize,
    /// The name of the selected line. The list can get more lines while it is open.
    name: SharedString,
    /// The name of the setting whose values are here.
    setting: String,
    /// The lists that Back leads to, each with the name of its line.
    steps: Vec<(Kind, SharedString)>,
    scroll: UniformListScrollHandle,
    text: ScrollHandle,
}

pub(super) type Action = dyn Fn(&mut Desktop, &mut Window, &mut Context<Desktop>);

/// The names are shared, because a queue can have hundreds of lines.
pub(super) struct Line {
    pub(super) name: SharedString,
    pub(super) value: SharedString,
    /// Shows a switch instead of the value.
    pub(super) switch: Option<bool>,
    /// A second line in small letters.
    pub(super) about: SharedString,
    pub(super) is_checked: bool,
    pub(super) icon: Option<IconName>,
    /// A line above it.
    pub(super) is_apart: bool,
    /// How far its name is moved in, because it belongs to a line above it.
    pub(super) depth: usize,
    pub(super) run: Rc<Action>,
}

impl Line {
    pub(super) fn new(name: &str, run: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static) -> Self {
        Self {
            name: name.to_owned().into(),
            value: SharedString::default(),
            switch: None,
            about: SharedString::default(),
            is_checked: false,
            icon: None,
            is_apart: false,
            depth: 0,
            run: Rc::new(run),
        }
    }

    /// One of the values that a setting can have. Choosing the one that is set only closes the list.
    pub(super) fn choice(
        name: &str,
        is_set: bool,
        set: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
    ) -> Self {
        let run = move |app: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
            app.tv.list = None;
            if !is_set {
                set(app, window, cx);
            }
        };
        Self {
            is_checked: is_set,
            ..Self::new(name, run)
        }
    }
}

/// Puts a line above the first of these.
pub(super) fn apart(lines: impl IntoIterator<Item = Line>) -> Vec<Line> {
    let lines = lines.into_iter().enumerate();
    let line = |(n, line)| Line {
        is_apart: n == 0,
        ..line
    };
    lines.map(line).collect()
}

/// How many lines a text takes, by the usual width of a letter.
fn text_lines(text: &str) -> usize {
    let lines = text.lines().map(|line| letters(line).div_ceil(LETTERS).max(1));
    lines.sum()
}

/// How many lines of a text there is room for, on a screen of this height and with so many lines to select.
fn text_room(screen: f32, count: usize) -> usize {
    let room = (screen - ABOVE - BELOW - TEXT_END - count as f32 * HEIGHT) / TEXT_LINE;
    (room.max(0.) as usize).clamp(LEAST_LINES, MOST_LINES)
}

/// Whether the text above so many lines ends before it is complete.
pub(super) fn is_cut(text: &str, screen: f32, count: usize) -> bool {
    text_lines(text) > text_room(screen, count)
}

/// Adds the value that is set, if the list of the app does not have it.
pub(super) fn with_own(mut lines: Vec<Line>, name: &str) -> Vec<Line> {
    if !lines.iter().any(|line| line.is_checked) {
        lines.insert(0, Line::choice(name, true, |_, _, _| {}));
    }
    lines
}

/// In the middle of an even number of `rows` a line would cut the first and the last one.
fn whole_lines(to: DeferredScrollToItem, rows: usize) -> DeferredScrollToItem {
    match to.strategy {
        ScrollStrategy::Center => DeferredScrollToItem {
            strategy: ScrollStrategy::Top,
            offset: rows / 2,
            ..to
        },
        _ => to,
    }
}

const HEIGHT: f32 = 88.;
/// The space above the first line, with the title, and below the last one.
const ABOVE: f32 = 132.;
const BELOW: f32 = 40.;
/// How many letters of a text fit into one line, the height of that and the space below the text.
const LETTERS: usize = 36;
const TEXT_LINE: f32 = 42.;
const TEXT_END: f32 = 40.;
/// How many lines a text has at most. It has fewer when the lines to select need the room, but never fewer than this.
const MOST_LINES: usize = 14;
const LEAST_LINES: usize = 3;
/// A longer name does not fit into two lines.
const TWO_LINES: usize = 56;
/// A name and a value with fewer letters always fit next to each other.
const ONE_LINE: usize = 28;
/// How far a key moves the text about a title.
const STEP: f32 = 200.;

/// A line that is not selected, with its name at the left and its value at the right.
#[derive(Hash)]
pub(super) struct Painted {
    pub(super) name: SharedString,
    pub(super) value: SharedString,
    /// The value is only an example for an empty field.
    pub(super) is_hint: bool,
}

/// Paints lines without an element for each of them, because a page has many and all of them move when it scrolls.
/// Every line comes with its place from above and its height, and `frame` is what the theme draws around it.
pub(super) fn painted(
    lines: std::rc::Rc<[(f32, f32, Painted)]>,
    inset: f32,
    frame: Style,
    paint: Paint,
) -> impl IntoElement {
    let draw = move |page: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
        let (base, rem) = (window.text_style(), window.rem_size());
        let p = |pixels: f32| u(pixels).to_pixels(rem);
        for (top, height, line) in &*lines {
            let place = Bounds::new(page.origin + point(px(0.), p(*top)), size(page.size.width, p(*height)));
            frame.paint(place, window, cx, |window, cx| {
                let mut style = base.clone();
                style.refine(&frame.text);
                let (left, right) = (place.left() + p(inset), place.right() - p(inset));
                let value = (!line.value.is_empty()).then(|| {
                    let color = paint.dim(if line.is_hint { 0.4 } else { 0.62 });
                    let style = TextStyle { color, ..style.clone() };
                    card::text_line(&line.value, &style, p(28.), Some((right - left) * 0.55), window)
                });
                let taken = value.as_ref().map_or(px(0.), |value| value.width() + p(32.));
                let name = card::text_line(&line.name, &style, p(30.), Some(right - left - taken), window);
                let top = place.center().y - p(20.5);
                let _ = name.paint(point(left, top), p(41.), TextAlign::Left, None, window, cx);
                if let Some(value) = value {
                    let left = right - value.width();
                    let _ = value.paint(point(left, top), p(41.), TextAlign::Left, None, window, cx);
                }
            });
        }
    };
    canvas(|_, _, _| (), draw).size_full()
}

impl Desktop {
    pub(super) fn tv_open_list(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.tv.menu = None;
        if kind == Kind::More {
            // "Edit" is about the title of the page now, and not about a card.
            self.tv.chosen = None;
        }
        if kind == Kind::Filter && self.tv.facets.is_none() {
            self.load_filters(cx, |app, facets| app.tv.facets = Some(facets));
        }
        self.tv.list = Some(List {
            kind,
            at: 0,
            name: SharedString::default(),
            setting: String::new(),
            steps: Vec::new(),
            scroll: UniformListScrollHandle::new(),
            text: ScrollHandle::new(),
        });
        let choice = (kind == Kind::Choice).then(|| self.tv_choice(cx)).flatten();
        let lines = match (choice, &mut self.tv.list) {
            (Some((name, lines)), Some(list)) => {
                list.setting = name;
                lines
            }
            _ => self.tv_lines(cx),
        };
        let at = match kind {
            Kind::Account | Kind::More | Kind::About | Kind::Card | Kind::Message | Kind::Ask(_) | Kind::Mark => 0,
            Kind::Program | Kind::Live | Kind::Photo(_) | Kind::Remote | Kind::Server => 0,
            // The dialog can open while the user presses OK for something else.
            Kind::Dialog => lines.len().saturating_sub(1),
            // Below the switch.
            Kind::Page(edit::Ask::Result) => 1,
            // The other device does not always say how loud it is.
            Kind::Volume => {
                let now = lines.iter().position(|line| line.is_checked);
                now.unwrap_or(lines.len() / 2)
            }
            _ => lines.iter().position(|line| line.is_checked).unwrap_or(0),
        };
        self.tv_select_line(at, &lines);
        let is_new = matches!(
            kind,
            Kind::Choice
                | Kind::Card
                | Kind::Edit
                | Kind::Delete
                | Kind::Refresh
                | Kind::AddTo(_)
                | Kind::Name(_)
                | Kind::Selection
                | Kind::Groups
                | Kind::Ask(_)
                | Kind::Devices
                | Kind::Remote
                | Kind::Volume
                | Kind::Dialog
                | Kind::Program
                | Kind::Photo(_)
                | Kind::Wanted
                | Kind::Mark
                | Kind::Keep
                | Kind::Server
                | Kind::Page(_)
                | Kind::Contents
        );
        self.tv.moved_at = is_new.then(Instant::now);
        if let Some(list) = &self.tv.list {
            if kind == Kind::Contents {
                list.scroll.scroll_to_item_strict(at, ScrollStrategy::Center);
            } else {
                list.scroll.scroll_to_item(at, ScrollStrategy::Center);
            }
        }
    }

    /// Opens a list on the line with this name.
    pub(super) fn tv_open_list_on(&mut self, kind: Kind, name: &str, cx: &mut Context<Self>) {
        self.tv_open_list(kind, cx);
        let lines = self.tv_lines(cx);
        let at = lines.iter().position(|line| line.name == name);
        self.tv_select_line(at.unwrap_or(0), &lines);
    }

    fn tv_select_line(&mut self, at: usize, lines: &[Line]) {
        let name = lines.get(at).map(|line| line.name.clone());
        if let Some(list) = &mut self.tv.list {
            list.at = at;
            list.name = name.unwrap_or_default();
            list.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        }
    }

    /// The lines of the list. The selection stays on its line when there are others now.
    pub(super) fn tv_keep_line(&mut self, cx: &App) -> Vec<Line> {
        let lines = self.tv_lines(cx);
        let Some(list) = &self.tv.list else { return lines };
        let at = list.at;
        let now = find(&lines, at, |line| line.name == list.name);
        if now != Some(at) && !lines.is_empty() {
            // The next title has other tracks and chapters, and a device for the sound gets its name late.
            let is_player = matches!(list.kind, Kind::Player(_));
            // "Pause" becomes "Play" when it is pressed. With nothing on the device only one line is left.
            let is_same = list.kind == Kind::Remote && lines.len() > 1;
            let has_chosen = is_player || list.kind == Kind::Choice;
            let chosen = lines.iter().position(|line| line.is_checked).filter(|_| has_chosen);
            if now.is_none() && !is_player && !is_same {
                self.tv.moved_at = Some(Instant::now());
            }
            let now = now.or(chosen).unwrap_or(at.min(lines.len() - 1));
            self.tv_select_line(now, &lines);
        }
        lines
    }

    pub(super) fn tv_lines(&self, cx: &App) -> Vec<Line> {
        let Some(kind) = self.tv.list.as_ref().map(|list| list.kind) else {
            return Vec::new();
        };
        let options = match &self.page {
            Page::Library(_, _, options) => options.clone(),
            _ => Default::default(),
        };
        match kind {
            Kind::Account => {
                let policy = &self.policy;
                let is_there = !self.is_away();
                let group = self.group.as_ref().map(|group| group.name.clone().into());
                [
                    (texts!("Profile"), IconName::CircleUser, true),
                    (texts!("Look for the server"), IconName::RefreshCw, !is_there),
                    (texts!("Playlists"), IconName::ListMusic, is_there),
                    ("SyncPlay", IconName::Users, policy.sync_play_access != "None"),
                    (texts!("Play on"), IconName::Cast, is_there),
                    (texts!("Themes"), IconName::Palette, true),
                    (texts!("Plugins"), IconName::Puzzle, true),
                    (
                        texts!("Admin Panel"),
                        IconName::Server,
                        policy.is_administrator && is_there,
                    ),
                    (texts!("Last message"), IconName::Info, !self.tv.message.is_empty()),
                    (texts!("Select Server"), IconName::ArrowLeftRight, true),
                    (texts!("Sign Out"), IconName::LogOut, true),
                    (texts!("Exit Application"), IconName::Power, true),
                ]
                .into_iter()
                .filter(|(.., is_shown)| *is_shown)
                .map(|(name, icon, _)| Line {
                    icon: Some(icon),
                    value: group.clone().filter(|_| name == "SyncPlay").unwrap_or_default(),
                    is_apart: name == "Select Server",
                    ..Line::new(t(name), move |app, window, cx| {
                        app.tv.list = None;
                        match name {
                            "Sign Out" => app.tv_open_list(Kind::Ask(app.sign_out_question()), cx),
                            "Look for the server" => app.ask_server(cx),
                            "Last message" => app.tv_open_list(Kind::Message, cx),
                            _ => app.shortcut(name, window, cx),
                        }
                    })
                })
                .collect()
            }
            Kind::Sort => {
                let sorts = browse::SORTS.iter().enumerate().map(|(n, _)| Line {
                    is_checked: options.sort == n,
                    ..Line::new(library::sort_name(n), move |app, _, cx| {
                        app.tv.list = None;
                        app.tv_change(cx, |options| options.sort = n);
                    })
                });
                let directions =
                    [(texts!("Ascending"), false), (texts!("Descending"), true)].map(|(name, descending)| Line {
                        is_checked: options.descending == descending,
                        is_apart: !descending,
                        ..Line::new(t(name), move |app, _, cx| {
                            app.tv.list = None;
                            app.tv_change(cx, |options| options.descending = descending);
                        })
                    });
                // The usual form of songs is one line for each. They have no descriptions.
                let are_songs = options.tab() == "Songs";
                let list = if are_songs {
                    t!("Show as a list")
                } else {
                    t!("Show as a list with descriptions")
                };
                let is_list = if are_songs { !options.covers } else { options.list };
                let views = [(t!("Show as a grid"), false), (list, true)];
                let views = views.map(|(name, list)| Line {
                    is_checked: is_list == list,
                    is_apart: !list,
                    ..Line::new(name, move |app, _, cx| {
                        app.tv.list = None;
                        app.tv_change(cx, |options| {
                            if are_songs {
                                options.covers = !list;
                            } else {
                                options.list = list;
                            }
                        });
                    })
                });
                // Suggestions and the like have rows of their own.
                let views = views.into_iter().filter(|_| self.tv_form() == Some(Form::Grid));
                sorts.chain(directions).chain(views).collect()
            }
            Kind::Filter => {
                let clear = library::is_filtered(&options).then(|| {
                    Line::new(t!("Clear filters"), |app, _, cx| {
                        app.tv.list = None;
                        app.tv_change(cx, library::clear_filters);
                    })
                });
                let filters = browse::FILTERS.iter().enumerate().map(|(n, (name, _))| Line {
                    is_checked: options.filter == n,
                    is_apart: n == 0 && clear.is_some(),
                    ..Line::new(t(name), move |app, _, cx| {
                        app.tv_change(cx, |options| options.filter = n)
                    })
                });
                let facets = browse::FACETS.iter().enumerate().filter_map(|(n, (name, _))| {
                    let choices = media::filter_choices(n, self.tv.facets.as_deref()?, options.item_kind());
                    let value = choices.iter().find(|(value, _)| *value == options.facets[n]);
                    (choices.len() > 1).then(|| Line {
                        value: value.map_or(&options.facets[n], |(_, name)| name).clone().into(),
                        ..Line::new(t(name), move |app, _, cx| app.tv_open_list(Kind::Facet(n), cx))
                    })
                });
                let facets = facets.enumerate().map(|(n, line)| Line {
                    is_apart: n == 0,
                    ..line
                });
                let filters: Vec<_> = filters.chain(facets).collect();
                clear.into_iter().chain(filters).collect()
            }
            Kind::Facet(facet) => {
                let choices = self.tv.facets.as_deref();
                let choices = choices.map(|facets| media::filter_choices(facet, facets, options.item_kind()));
                let line = |(value, name): (String, String)| Line {
                    is_checked: options.facets[facet] == value,
                    ..Line::new(&name, move |app, _, cx| {
                        let value = value.clone();
                        app.tv_change(cx, |options| options.facets[facet] = value);
                        app.tv_open_list_on(Kind::Filter, t(browse::FACETS[facet].0), cx);
                    })
                };
                choices.into_iter().flatten().map(line).collect()
            }
            Kind::Version | Kind::Audio | Kind::Subtitles => self.tv_track_lines(kind),
            Kind::More => self.tv_more_lines(),
            Kind::About => Vec::new(),
            Kind::Card => self.tv_card_lines(),
            Kind::Edit => self.tv_edit_lines(),
            Kind::Selection => self.tv_selection_lines(),
            Kind::Delete | Kind::Refresh | Kind::Info | Kind::AddTo(_) | Kind::Name(_) | Kind::Groups => {
                self.tv_asked_lines(kind)
            }
            Kind::Message => vec![Line::new(t!("Close"), |app, _, _| app.tv.list = None)],
            Kind::Player(menu) => self.tv_player_lines(menu),
            Kind::Choice => self.tv_choice(cx).map(|(_, lines)| lines).unwrap_or_default(),
            Kind::Ask(Question::SignOutWith) => self.tv_sign_out_lines(),
            Kind::Ask(question) => self.tv_answers(question),
            Kind::Wanted => self.tv_wanted_lines(),
            Kind::Mark => self.tv_mark_lines(),
            Kind::Keep => self.tv_keep_lines(),
            Kind::Server => self.tv_server_lines(),
            Kind::Contents => self.tv_contents_lines(),
            Kind::Devices => self.tv_device_lines(),
            Kind::Remote => self.tv_remote_lines(),
            Kind::Volume => self.tv_volume_lines(),
            Kind::Dialog => self.tv_dialog_lines(),
            Kind::Photo(menu) => self.tv_photo_lines(menu),
            Kind::Program => self.tv_program_lines(),
            Kind::Day => self.tv_day_lines(),
            Kind::Live => self.tv_live_lines(),
            Kind::Page(ask) => self.tv_ask_lines(ask),
        }
    }

    /// Does what a line does. A list that opens as the next step comes back to this line.
    fn tv_run_line(&mut self, run: &Action, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.tv.list.as_ref();
        let before = before.map(|list| (list.kind, list.name.clone(), list.steps.clone()));
        run(self, window, cx);
        if let (Some((kind, name, mut steps)), Some(list)) = (before, &mut self.tv.list)
            && list.kind.is_step()
            && list.kind != kind
        {
            steps.push((kind, name));
            list.steps = steps;
        }
    }

    /// Goes back to the list that has opened this one. False if there is none.
    fn tv_step_back(&mut self, cx: &mut Context<Self>) -> bool {
        let steps = self.tv.list.as_mut().map(|list| std::mem::take(&mut list.steps));
        let mut steps = steps.unwrap_or_default();
        let Some((kind, name)) = steps.pop() else {
            return false;
        };
        self.tv_open_list_on(kind, &name, cx);
        if let Some(list) = &mut self.tv.list {
            list.steps = steps;
        }
        true
    }

    /// The first line changes nothing, because a second press can arrive before the user has read the question.
    fn tv_answers(&self, question: Question) -> Vec<Line> {
        let close = |app: &mut Self, _: &mut Window, _: &mut Context<Self>| app.tv.list = None;
        let [_, no, yes] = question.words();
        let answer = Line::new(yes, move |app, window, cx| {
            app.tv.list = None;
            question.agree(app, window, cx);
        });
        vec![Line::new(no, close), answer]
    }

    fn tv_device_lines(&self) -> Vec<Line> {
        let current = self.target.as_ref().map(|target| target.id.clone());
        let own = current.as_ref().map(|_| {
            Line::new(t!("This device"), |app, _, _| {
                app.tv.list = None;
                app.target = None;
            })
        });
        let devices = self.tv.devices.iter().flatten().map(|device| {
            let text = |key: &str| device[key].as_str().unwrap_or_default().to_owned();
            let session = device.clone();
            Line {
                value: text("UserName").into(),
                is_checked: device["Id"].as_str() == current.as_deref(),
                ..Line::new(
                    &format!("{}, {}", text("DeviceName"), text("Client")),
                    move |app, _, cx| {
                        app.tv.list = None;
                        app.play_on(&session, cx);
                    },
                )
            }
        });
        own.into_iter().chain(devices).collect()
    }

    /// Asks for the other devices. The list is open at once, and an answer after it was closed changes nothing.
    pub(crate) fn tv_show_devices(&mut self, cx: &mut Context<Self>) {
        self.tv.devices = None;
        self.tv_open_list(Kind::Devices, cx);
        self.run_task(
            cx,
            |client| Ok(remote::devices(&client)),
            |app, devices, _| {
                let is_open = app.tv.list.as_ref().is_some_and(|list| list.kind == Kind::Devices);
                match devices {
                    Ok(devices) => app.tv.devices = Some(devices),
                    Err(e) if is_open => {
                        app.tv.list = None;
                        app.notice = e.to_string();
                    }
                    Err(_) => {}
                }
            },
        );
    }

    fn tv_dialog_lines(&self) -> Vec<Line> {
        let parts = self.plugins.dialog_parts();
        let pressed = parts.into_iter().flat_map(|parts| parts.pressed);
        let lines =
            pressed.map(|(name, pressed)| Line::new(&name, move |app, _, cx| app.press_in_dialog(&pressed, cx)));
        lines
            .chain([Line::new(t!("Close"), |app, _, _| app.plugins.close_dialog(None))])
            .collect()
    }

    /// Opens the dialog of a plugin when nothing else is open at the side, and closes it when it is gone.
    pub(super) fn tv_follow_dialog(&mut self, cx: &mut Context<Self>) {
        let is_shown = self.tv.list.as_ref().is_some_and(|list| list.kind == Kind::Dialog);
        if self.plugins.has_dialog() && !self.tv_is_covered() {
            if self.tv.list.is_none() && self.tv.menu.is_none() {
                self.tv_open_list(Kind::Dialog, cx);
            }
        } else if is_shown {
            self.tv.list = None;
        }
    }

    /// What a list says above its lines.
    fn tv_list_text(&self) -> String {
        match self.tv.list.as_ref().map(|list| list.kind) {
            Some(Kind::Devices) if self.tv.devices.is_none() => t!("Looking for devices").into(),
            Some(Kind::Devices) if self.tv.devices.as_ref().is_some_and(Vec::is_empty) => {
                t!("No other device can play now").into()
            }
            Some(Kind::Remote) => self.tv_remote_text(),
            Some(Kind::Dialog) => self.plugins.dialog_parts().map(|parts| parts.text).unwrap_or_default(),
            Some(Kind::Message) => self.tv.message.clone(),
            Some(Kind::Program) => self.tv_program_text(),
            Some(Kind::Ask(Question::Recording { .. })) => self.tv_timer_text(),
            Some(Kind::Ask(Question::SignOutWith)) => self.sign_out_words().join("\n\n"),
            Some(Kind::Mark) => self.tv_mark_text(),
            Some(Kind::Server) => self.tv_server_words()[1].clone(),
            _ => String::new(),
        }
    }

    pub(super) fn tv_list_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.tv_keep_line(cx);
        let Some((kind, at)) = self.tv.list.as_ref().map(|list| (list.kind, list.at)) else {
            return;
        };
        if self.tv.is_late(key) {
            return;
        }
        if (kind.is_text() || kind == Kind::Photo(photos::Menu::Facts)) && matches!(key, "up" | "down") {
            if let Some(list) = &self.tv.list {
                let step = u(STEP).to_pixels(window.rem_size());
                let y = list.text.offset().y + if key == "up" { step } else { -step };
                let y = y.clamp(-list.text.max_offset().y, px(0.));
                list.text.set_offset(point(px(0.), y));
            }
            return;
        }
        let last = lines.len().saturating_sub(1);
        match key {
            "up" => self.tv_select_line(at.saturating_sub(1), &lines),
            "down" => self.tv_select_line((at + 1).min(last), &lines),
            "enter" => {
                if let Some(line) = lines.get(at) {
                    self.tv_run_line(&*line.run, window, cx);
                }
            }
            "left" | "escape" => match kind {
                // Goes back to the line that has opened it.
                Kind::Facet(facet) => self.tv_open_list_on(Kind::Filter, t(browse::FACETS[facet].0), cx),
                Kind::About if self.tv_opened().is_none() => self.tv_open_list_on(Kind::Program, t(timers::ABOUT), cx),
                Kind::About if self.tv.place.spot != Spot::Words => {
                    self.tv_open_list_on(Kind::More, t(title::ABOUT), cx)
                }
                Kind::Photo(photos::Menu::Edit) => {
                    self.tv_open_list_on(Kind::Photo(photos::Menu::More), t!("Edit"), cx);
                }
                Kind::Volume => self.tv_open_list_on(Kind::Remote, t!("Volume"), cx),
                Kind::Player(menu) => self.tv_leave_player_list(menu, cx),
                Kind::Dialog => {
                    self.plugins.close_dialog(None);
                    self.tv.list = None;
                }
                _ if self.tv_step_back(cx) => {}
                _ => self.tv.list = None,
            },
            _ => {}
        }
    }

    pub(super) fn tv_list(&self, lines: Vec<Line>, cx: &mut Context<Self>) -> AnyElement {
        let Some(list) = &self.tv.list else {
            return div().into_any_element();
        };
        let title = match list.kind {
            Kind::Account => {
                let settings = self.store.get();
                settings
                    .active()
                    .map(|server| server.user_name.clone())
                    .unwrap_or_default()
            }
            Kind::Sort => t!("Sort by").into(),
            Kind::Filter => t!("Filter").into(),
            Kind::Facet(n) => t(browse::FACETS[n].0).into(),
            Kind::Version => t!("Version").into(),
            Kind::Audio => t!("Audio").into(),
            Kind::Subtitles => t!("Subtitles").into(),
            Kind::About if self.tv_opened().is_none() => self.tv_program_name(),
            Kind::More | Kind::About => self.tv_opened().map(|item| item.name.clone()).unwrap_or_default(),
            Kind::Card => self.tv_card_name(),
            Kind::Edit
            | Kind::Delete
            | Kind::Refresh
            | Kind::Info
            | Kind::AddTo(_)
            | Kind::Name(_)
            | Kind::Selection
            | Kind::Groups => self.tv_dialog_title(list.kind),
            Kind::Player(menu) => self.tv_player_title(menu),
            Kind::Choice => list.setting.clone(),
            Kind::Ask(question) => question.words()[0].into(),
            Kind::Message => t!("Last message").into(),
            Kind::Photo(menu) => self.tv_photo_title(menu),
            Kind::Program => self.tv_program_name(),
            Kind::Day => t!("Go to").into(),
            Kind::Live => t!("Live TV").into(),
            Kind::Devices => t!("Play on").into(),
            Kind::Remote => {
                let target = self.target.as_ref();
                target.map(|target| target.name().to_owned()).unwrap_or_default()
            }
            Kind::Volume => t!("Volume").into(),
            Kind::Dialog => self.plugins.dialog_parts().map(|parts| parts.title).unwrap_or_default(),
            Kind::Wanted => match &self.tv.wanted {
                // The title is on the page behind the list.
                Some(wanted) if !wanted.is_single() => wanted.name(),
                _ => t!("Download").into(),
            },
            Kind::Mark => self
                .tv
                .marked
                .as_ref()
                .map(|item| item.name.clone())
                .unwrap_or_default(),
            Kind::Keep => t!("Keep the next here").into(),
            Kind::Server => self.tv_server_words()[0].clone(),
            Kind::Page(ask) => self.tv_ask_title(ask),
            Kind::Contents => t!("Contents").into(),
        };
        let is_menu_of_lines = list.kind.has_only_lines();
        let _menu = look::in_menu(is_menu_of_lines);
        let paint = Paint::of_theme().on_panel(Part::Menu);
        let is_text = list.kind.is_text();
        let are_facts = list.kind == Kind::Photo(photos::Menu::Facts);
        let is_player = matches!(list.kind, Kind::Player(_));
        let text = is_text.then(|| match list.kind {
            Kind::Info => self.tv_draw_info(&list.text),
            _ => self.tv_about(&list.text),
        });
        let text = text.or_else(|| are_facts.then(|| self.tv_photo_facts(&list.text)));
        let (strong, note) = match self.tv_dialog_text(list.kind) {
            (strong, text) if strong.is_empty() && text.is_empty() => (strong, self.tv_list_text()),
            texts => texts,
        };
        let end = match list.kind {
            kind if kind.has_field() => 14.,
            Kind::Delete | Kind::Groups | Kind::Page(_) => 28.,
            _ => TEXT_END,
        };
        let note = Some(note).filter(|text| !text.is_empty());
        let year = match list.kind {
            Kind::Page(ask) => self.tv_ask_year(ask),
            _ => None,
        };
        let name = strong.len();
        let strong = Some(strong + &year.unwrap_or_default()).filter(|text| !text.is_empty());
        let room = text_room(self.tv.screen.1, lines.len());
        let strong_lines = strong.as_deref().map_or(0, text_lines).min(room - 1);
        let note_lines = note.as_deref().map_or(0, text_lines).min(room - strong_lines);
        let note_height = if note_lines + strong_lines == 0 {
            0.
        } else {
            (note_lines + strong_lines) as f32 * TEXT_LINE + end
        };
        let part = |text: StyledText, lines: usize| div().line_clamp(lines).text_ellipsis().child(text);
        let strong = strong.map(|text| {
            let bold = HighlightStyle {
                // One that lets the ground shine through would mix with the color of the text after it.
                color: Some(paint.paper.blend(paint.ink)),
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            };
            part(StyledText::new(text).with_highlights([(0..name, bold)]), strong_lines)
        });
        let note = note.map(|text| part(StyledText::new(text), note_lines));
        let note = (note_height > 0.).then(|| {
            let block = if end < TEXT_END {
                // The lines start right below a short text.
                div().max_h(u(note_height))
            } else {
                div().h(u(note_height))
            };
            let block = block
                .flex_none()
                .px(u(32.))
                .pb(u(end))
                .text_size(u(28.))
                .line_height(u(TEXT_LINE));
            block.text_color(paint.dim(0.72)).children(strong).children(note)
        });
        let wanted = (list.kind == Kind::Wanted).then(|| (self.tv_wanted_text(), false));
        let below = self
            .tv_text_below(list.kind)
            .map(|(text, has_line)| (text.to_owned(), has_line));
        let below = wanted.or(below);
        let below_height = below
            .as_ref()
            .map_or(0., |(text, _)| letters(text).div_ceil(LETTERS) as f32 * 42. + 28.);
        let below = below.map(|(text, has_line)| {
            let is_small = list.kind == Kind::Wanted;
            let line = div().absolute().left(u(32.)).right(u(32.)).top_0().h(u(2.));
            let line = has_line.then(|| line.bg(paint.dim(0.12)));
            let text = div()
                .relative()
                .px(u(32.))
                .pt(u(28.))
                .text_size(u(if is_small { 26. } else { 28. }))
                .line_height(u(if is_small { 38. } else { 42. }))
                .children(line)
                .child(text);
            text.text_color(paint.dim(0.72))
        });
        let name = match list.kind {
            kind if kind.has_field() => Some(self.tv_draw_name(list.at, &lines, cx)),
            _ => None,
        };
        let rows = ((self.tv.screen.1 - ABOVE - BELOW - note_height - below_height) / HEIGHT).floor();
        let rows = if below.is_some() {
            rows.min(lines.len() as f32)
        } else {
            rows
        };
        let is_more = lines.len() > rows as usize && list.at + 1 < lines.len();
        if let Some(to) = &mut list.scroll.0.borrow_mut().deferred_scroll_to_item {
            *to = whole_lines(*to, rows as usize);
        }
        let lines = uniform_list(
            "tv-lines",
            lines.len(),
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                let _menu = look::in_menu(is_menu_of_lines);
                let at = app.tv.list.as_ref().map_or(0, |list| list.at);
                let shown = lines.iter().enumerate().skip(range.start).take(range.len());
                shown
                    .map(|(n, line)| app.tv_line(n, line, n == at, &paint, cx))
                    .collect::<Vec<_>>()
            }),
        )
        // The last line on the screen is a whole one.
        .h(u(rows * HEIGHT))
        .flex_none()
        .track_scroll(&list.scroll);
        let panel = div().size_full().px(u(48.)).pt(u(54.)).pb(u(BELOW)).flex().flex_col();
        let panel = over(Part::Menu, panel);
        // The name of a list is whole in every language. The name of a title can be cut.
        let is_menu = is_player && list.kind != Kind::Player(player::Menu::More);
        let size = match letters(&title) {
            letters if letters > 28 && list.kind.is_step() => 28.,
            letters if letters > 35 && list.kind == Kind::Choice => 28.,
            letters if letters > 27 && list.kind == Kind::Choice => 32.,
            letters if letters > 22 && (is_menu || list.kind.is_step()) => 34.,
            _ => 40.,
        };
        let title = div()
            .flex_none()
            .mx(u(32.))
            .mb(u(24.))
            .text_size(u(size))
            .line_height(u(54.))
            .font_weight(FontWeight::BOLD)
            .when(!is_text, |d| d.truncate())
            .child(Part::MenuHeading.words(title));
        let title = Part::MenuHeading.on(title);
        div()
            .absolute()
            .right_0()
            .top_0()
            .w(u(if list.kind == Kind::About { 960. } else { 680. }))
            .h_full()
            .occlude()
            .bg(self.tv.paint.panel.opacity(if is_player { 0.96 } else { 1. }))
            .shadow(vec![BoxShadow {
                offset: point(px(0.), px(0.)),
                blur_radius: px(32.),
                spread_radius: px(0.),
                color: black().opacity(0.8),
                inset: false,
            }])
            .child(panel.child(title).children(note).map(|d| match (text, name) {
                (Some(text), _) => d.child(text),
                (_, Some(name)) => d.child(name),
                _ => d.child(lines).children(below).when(is_more, |d| {
                    let more = Icon::new(IconName::ChevronDown).size(u(34.));
                    d.child(div().flex().justify_center().text_color(paint.dim(0.45)).child(more))
                }),
            }))
            .into_any_element()
    }

    pub(super) fn tv_line(
        &self,
        n: usize,
        line: &Line,
        is_selected: bool,
        paint: &Paint,
        cx: &mut Context<Self>,
    ) -> Div {
        let run = line.run.clone();
        let are_chapters = self.tv.list.as_ref().is_some_and(|list| list.kind == Kind::Contents);
        let row = div()
            .size_full()
            .rounded(u(16.))
            .px(u(32.))
            .pl(u(32. + 36. * line.depth as f32))
            .gap(u(26.))
            .flex()
            .items_center()
            .text_size(u(30.))
            .line_height(u(41.));
        let row = resting(Part::MenuLine.at(self.place()), row, paint);
        let value = div()
            .max_w(relative(0.55))
            .flex_none()
            .line_clamp(2)
            .text_ellipsis()
            .text_right()
            .text_size(u(28.))
            .text_color(if is_selected { paint.soft(0.8) } else { paint.dim(0.62) })
            .child(line.value.clone());
        div()
            .relative()
            .w_full()
            .h(u(HEIGHT))
            .when(line.is_apart, |d| {
                let line = div().absolute().left(u(32.)).right(u(32.)).top_0().h(u(2.));
                d.child(line.bg(paint.dim(0.12)))
            })
            .child(
                button(row, paint, is_selected)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |app, _, window, cx| {
                            app.tv_select_line(n, &app.tv_lines(cx));
                            app.tv_run_line(&*run, window, cx);
                            cx.notify();
                        }),
                    )
                    .children(line.icon.map(|icon| Icon::new(icon).size(u(34.))))
                    .map(|d| {
                        let room = letters(&line.name) + letters(&line.value);
                        if !is_selected && line.about.is_empty() && line.switch.is_none() && room <= ONE_LINE {
                            let text = Painted {
                                name: line.name.clone(),
                                value: line.value.clone(),
                                is_hint: false,
                            };
                            let text = painted([(0., HEIGHT, text)].into(), 0., Style::default(), *paint);
                            return d.child(div().flex_1().h_full().child(text));
                        }
                        let name = div()
                            .flex_1()
                            .min_w_0()
                            .line_clamp(2)
                            .text_ellipsis()
                            // The names of tracks often differ at the end only.
                            .when(letters(&line.name) > TWO_LINES && !are_chapters, |d| {
                                d.text_ellipsis_middle()
                            })
                            .child(line.name.clone());
                        let about = (!line.about.is_empty()).then(|| {
                            let about = div().truncate().text_size(u(24.)).line_height(u(32.));
                            let about = about.font_weight(FontWeight::NORMAL).child(line.about.clone());
                            about.text_color(if is_selected { paint.soft(0.7) } else { paint.dim(0.6) })
                        });
                        let name = match about {
                            Some(about) => div().flex_1().min_w_0().child(name).child(about),
                            None => name,
                        };
                        d.child(name).when(!line.value.is_empty(), |d| d.child(value))
                    })
                    .children(line.switch.map(|is_on| {
                        let knob = div().size(u(28.)).rounded_full();
                        let mark = paint.mark(is_selected);
                        let knob = knob.bg(match is_on {
                            true if mark == paint.on_fill => paint.fill,
                            true => paint.on_accent,
                            false => white(),
                        });
                        div()
                            .flex_none()
                            .w(u(64.))
                            .h(u(36.))
                            .p(u(4.))
                            .rounded(u(18.))
                            .flex()
                            .when(is_on, |d| d.justify_end())
                            .bg(if is_on { mark } else { look::veil(0x80808073) })
                            .child(knob)
                    }))
                    .when(line.is_checked, |d| d.child(Icon::new(IconName::Check).size(u(34.)))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ABOVE, BELOW, DeferredScrollToItem, HEIGHT, Line, ScrollStrategy, TEXT_END, TEXT_LINE, is_cut, text_lines,
        text_room, whole_lines, with_own,
    };

    #[test]
    fn what_can_be_selected_stays_below_a_long_text() {
        let long = "word ".repeat(180);
        assert_eq!((text_lines("a\n\nb"), text_lines(&long)), (3, 25));
        // The height of the screen for a scale of 100, 130, 150, 170 and 200 percent.
        let rows = |count: usize| {
            [1080., 831., 720., 635., 540.].map(|screen| {
                let text = text_room(screen, count).min(text_lines(&long)) as f32 * TEXT_LINE + TEXT_END;
                (((screen - ABOVE - BELOW - text) / HEIGHT).floor() as usize).min(count)
            })
        };
        assert_eq!(rows(1), [1; 5]);
        assert_eq!(rows(2), [2; 5]);
        assert_eq!(rows(5), [5, 5, 4, 3, 2]);
        // A short text needs less, and an interface of the usual size shows as much of it as before.
        assert_eq!((text_room(1080., 1), text_room(1080., 3)), (14, 14));

        // Only a text that ends too soon gets a line that opens all of it.
        assert!(is_cut(&long, 1080., 5) && !is_cut("A short one.", 540., 5));
        assert!(is_cut(&"a".repeat(6 * 36), 635., 4) && !is_cut(&"a".repeat(6 * 36), 1080., 4));
    }

    #[test]
    fn a_long_list_opens_with_whole_lines() {
        let open = |strategy, rows| {
            let to = DeferredScrollToItem {
                item_index: 40,
                strategy,
                offset: 0,
                scroll_strict: false,
            };
            let to = whole_lines(to, rows);
            (to.item_index, to.strategy, to.offset)
        };
        assert_eq!(open(ScrollStrategy::Center, 10), (40, ScrollStrategy::Top, 5));
        assert_eq!(open(ScrollStrategy::Center, 9), (40, ScrollStrategy::Top, 4));
        assert_eq!(open(ScrollStrategy::Nearest, 10), (40, ScrollStrategy::Nearest, 0));
    }

    #[test]
    fn the_value_that_is_set_is_always_in_the_list() {
        let lines = |set: &str| {
            let lines = ["White", "Black"].map(|name| Line::choice(name, name == set, |_, _, _| {}));
            let lines = with_own(lines.into(), "#123456");
            let names = lines.iter().map(|line| (line.name.to_string(), line.is_checked));
            names.collect::<Vec<_>>()
        };
        let line = |name: &str, is_checked: bool| (name.to_owned(), is_checked);
        assert_eq!(lines("Black"), [line("White", false), line("Black", true)]);
        let expected = [line("#123456", true), line("White", false), line("Black", false)];
        assert_eq!(lines("#123456"), expected);
    }
}
