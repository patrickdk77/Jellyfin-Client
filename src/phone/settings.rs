//! The settings on a phone: a list of groups, and the lines of the one that is open. On a wide screen both stand next to
//! each other.

use super::{
    PhonePage, Screen,
    choices::{Ask, Line, Pick, PickKind, with_custom},
    frame::{Lead, Line as Top},
    parts::{End, Entry, Look, words},
};
use crate::{
    Desktop, SettingsSection, browse,
    browse::Page,
    keys,
    tv::{CUSTOM, Question},
    ui::EPISODE_INFO,
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_text::{t, texts};
use std::sync::atomic::Ordering;

/// A line of the groups, in the list of a narrow screen and at the left side of a wide one, in dp.
const GROUP: f32 = 62.;
const BESIDE: f32 = 48.;
/// The left side, and how wide the lines beside it are at most.
const LEFT: f32 = 210.;
const WIDEST: f32 = 720.;

/// A group of the settings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Group {
    Profile,
    Display,
    Home,
    #[default]
    Playback,
    Sound,
    Subtitles,
    Screensaver,
    Downloads,
    Advanced,
    About,
}

impl Group {
    const ALL: [Self; 10] = [
        Self::Profile,
        Self::Display,
        Self::Home,
        Self::Playback,
        Self::Sound,
        Self::Subtitles,
        Self::Screensaver,
        Self::Downloads,
        Self::Advanced,
        Self::About,
    ];

    /// Its name and what is in it.
    fn face(self) -> (&'static str, &'static str, IconName) {
        match self {
            Self::Profile => (t!("Profile"), t!("Password, picture, another device"), IconName::Users),
            Self::Display => (
                t!("Display"),
                t!("Language, titles, dates, device name"),
                IconName::Smartphone,
            ),
            Self::Home => (t!("Home"), t!("Rows, libraries, Next Up"), IconName::House),
            Self::Playback => (t!("Playback"), t!("Skipping, next episode, video"), IconName::Play),
            Self::Sound => (t!("Sound"), t!("Language, night mode, speakers"), IconName::AudioLines),
            Self::Subtitles => (t!("Subtitles"), t!("Language, size, colors"), IconName::Captions),
            Self::Screensaver => (
                t!("Screensaver"),
                t!("When it starts and what it shows"),
                IconName::Moon,
            ),
            Self::Downloads => (t!("Downloads"), t!("Quality, space, Wi-Fi"), IconName::Download),
            Self::Advanced => (
                t!("Advanced"),
                t!("Decoder, cache, transcoding"),
                IconName::SlidersHorizontal,
            ),
            Self::About => (t!("About"), t!("Version and server"), IconName::Info),
        }
    }

    /// Where the desktop has its settings.
    fn sections(self) -> &'static [SettingsSection] {
        use SettingsSection::*;
        match self {
            Self::Profile | Self::About => &[],
            Self::Display => &[Display, Details, Media],
            Self::Home => &[Home],
            Self::Playback | Self::Sound | Self::Subtitles | Self::Advanced => &[Playback],
            Self::Screensaver => &[Display],
            Self::Downloads => &[Downloads],
        }
    }
}

/// The settings of the desktop in the groups of a phone: the title above them and their names, in the order of the page.
const PLACES: [(Group, &str, &[&str]); 17] = [
    (
        Group::Display,
        "",
        &[
            "Language",
            "Date format",
            "Backdrops",
            "Theme songs",
            "Theme videos",
            "Theme volume",
            "Original title",
        ],
    ),
    (
        Group::Display,
        texts!("Cards"),
        &["Quick play", "Episode artwork", "Latest shows", "Year alignment"],
    ),
    (
        Group::Display,
        texts!("Live TV"),
        &["Favorite channels first", "Order of channels"],
    ),
    (
        Group::Home,
        texts!("Next Up"),
        &["Keep shows you stopped watching", "Include shows you watch again"],
    ),
    (
        Group::Playback,
        "",
        &["Seek backward", "Seek forward", "Resume earlier"],
    ),
    (
        Group::Playback,
        texts!("Next episode"),
        &["Autoplay next episode", "Next episode popup", "Ask if still watching"],
    ),
    (Group::Playback, texts!("Skip segments"), &["Intro", "Recap", "Outro"]),
    (
        Group::Playback,
        texts!("Video"),
        &["Video quality", "Video output", "Cinema mode"],
    ),
    (
        Group::Playback,
        texts!("Other devices"),
        &["Allow remote playback control"],
    ),
    (
        Group::Sound,
        "",
        &[
            "Audio language",
            "Play default audio track regardless of language",
            "Remember audio track",
            "Night mode, quieter effects and louder speech",
            "Volume normalization",
            "Output device",
            "Speakers",
            "Exclusive mode",
            "Passthrough",
        ],
    ),
    (
        Group::Subtitles,
        "",
        &["Subtitles", "Subtitle language", "Remember subtitle track"],
    ),
    (
        Group::Subtitles,
        texts!("Subtitle style"),
        &[
            "Subtitle size",
            "Subtitle font",
            "Subtitle color",
            "Bold",
            "Outline color",
            "Outline size",
            "Background",
            "Vertical position",
            "Override styled subtitles",
        ],
    ),
    (
        Group::Screensaver,
        "",
        &[
            "Screensaver",
            "Start screensaver after",
            "Change picture every",
            "Artwork from",
            "Highest age rating",
        ],
    ),
    (
        Group::Downloads,
        "",
        &["Place", "Use at most", "New downloads", "Only over Wi-Fi"],
    ),
    (
        Group::Advanced,
        "",
        &["Video decoding", "Deinterlacing", "Cache size", "Use mpv.conf"],
    ),
    (
        Group::Advanced,
        texts!("Always transcode"),
        &["HEVC", "AV1", "10-bit H.264", "HDR", "Dolby Vision", "Above 1080p"],
    ),
    // A setting that nobody has put into this list yet comes here.
    (Group::Advanced, texts!("Others"), &[]),
];

/// The place of a setting in `PLACES`, and in the list there.
fn place(name: &str) -> (usize, usize) {
    let find = |(n, (_, _, names)): (usize, &(Group, &str, &[&str]))| {
        let at = names.iter().position(|known| *known == name)?;
        Some((n, at))
    };
    PLACES
        .iter()
        .enumerate()
        .find_map(find)
        .unwrap_or((PLACES.len() - 1, 0))
}

/// What is open on one of the pages with settings.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Part {
    Group(Group),
    /// What stands on the page of an episode.
    Info,
    Password,
    Keys,
    Css,
    Theme(String),
    Plugin(String),
    /// The entries of a setting of a plugin that is a list.
    Entries(String, String),
}

/// What the user has opened on such a page, one after the other, each with how far the one before was scrolled.
#[derive(Default)]
pub(crate) struct Opened {
    parts: Vec<(Part, Pixels)>,
    /// The page has started with this many of them, so Back leaves it there.
    first: usize,
    /// Whether Android knows a keyboard or a gamepad. It looks through all its devices, so the app asks only once for
    /// what is open.
    has_keys: Option<bool>,
}

impl Opened {
    fn starting(part: Option<Part>) -> Self {
        let parts: Vec<_> = part.into_iter().map(|part| (part, px(0.))).collect();
        Self {
            first: parts.len(),
            parts,
            has_keys: None,
        }
    }

    pub(super) fn last(&self) -> Option<&Part> {
        self.parts.last().map(|(part, _)| part)
    }

    /// The group that is open. A wide screen always shows one.
    fn group(&self) -> Option<Group> {
        self.parts.iter().find_map(|(part, _)| match part {
            Part::Group(group) => Some(*group),
            _ => None,
        })
    }

    fn open(&mut self, part: Part, scrolled: Pixels) {
        self.parts.push((part, scrolled));
        self.has_keys = None;
    }

    /// Goes one step back, and says how far the part before was scrolled. On a wide screen the groups are there all the
    /// time, so nobody goes back to them.
    fn close(&mut self, is_wide: bool) -> Option<Pixels> {
        let has_group = is_wide && matches!(self.parts.first(), Some((Part::Group(_), _)));
        let least = self.first.max(usize::from(has_group));
        self.has_keys = None;
        (self.parts.len() > least).then(|| self.parts.pop().map(|(_, scrolled)| scrolled))?
    }

    /// Opens another group from the ones at the left side.
    fn change(&mut self, group: Group) {
        self.parts = vec![(Part::Group(group), px(0.))];
        self.has_keys = None;
    }
}

impl Desktop {
    /// Starts a page with settings. `opened` is what was open there before.
    pub(crate) fn phone_start_settings(&mut self, opened: Option<Opened>) {
        if !super::is_phone() {
            return;
        }
        let first = || {
            let group = match self.section {
                _ if self.page != Page::Settings => return Opened::default(),
                SettingsSection::Profile => Group::Profile,
                SettingsSection::Downloads => Group::Downloads,
                SettingsSection::Details => Group::Display,
                _ => return Opened::default(),
            };
            Opened::starting(Some(Part::Group(group)))
        };
        self.phone.opened = opened.unwrap_or_else(first);
        self.phone.opened.has_keys = None;
        if let Some(n) = Group::ALL
            .iter()
            .position(|group| Some(*group) == self.phone.opened.group())
        {
            self.phone.groups_list.scroll_to_item(n);
        }
    }

    pub(super) fn phone_open_part(&mut self, part: Part, cx: &mut Context<Self>) {
        if part == Part::Group(Group::Sound) && self.audio_devices.is_empty() {
            self.load_audio_devices(cx);
        }
        // The message belongs to what was open before.
        self.notice.clear();
        self.phone.opened.open(part, self.scroll.offset().y);
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    /// Goes back to what was open before on a page with settings. Says whether there was something.
    pub(super) fn phone_close_part(&mut self) -> bool {
        self.binding = None;
        let scrolled = self.phone.opened.close(self.phone.is_wide);
        if let Some(scrolled) = scrolled {
            self.scroll.set_offset(point(px(0.), scrolled));
        }
        scrolled.is_some()
    }

    /// The password is changed, so the page for it has nothing more to do.
    pub(crate) fn phone_leave_password(&mut self) {
        if self.phone.opened.last() == Some(&Part::Password) {
            self.phone_close_part();
        }
    }

    /// The settings of the desktop that a group has, with their titles.
    fn phone_shared_lines(&self, group: Group) -> Vec<(&'static str, Vec<Line>)> {
        let sections = group.sections().iter();
        let groups = sections.flat_map(|section| self.settings_of(*section, Vec::new()));
        let mut found: Vec<_> = groups
            .flat_map(|group| group.settings)
            .map(|setting| (place(setting.name), setting))
            .filter(|((n, _), _)| PLACES[*n].0 == group)
            .collect();
        found.sort_by_key(|(place, _)| *place);
        let mut blocks: Vec<(usize, Vec<Line>)> = Vec::new();
        for ((n, _), setting) in found {
            let about = self.about_setting(&setting);
            let line = Line::from(setting).about(about);
            match blocks.last_mut().filter(|(last, _)| *last == n) {
                Some((_, lines)) => lines.push(line),
                None => blocks.push((n, vec![line])),
            }
        }
        blocks.into_iter().map(|(n, lines)| (PLACES[n].1, lines)).collect()
    }

    fn phone_device_line(&self) -> Line {
        let name = self.store.get().device_name.clone();
        Line::text(Ask {
            name: t!("Device name").into(),
            about: t!("The server and your other devices show this name.").into(),
            text: name,
            example: jfc_core::api::COMPUTER_NAME.as_str().into(),
            is_secret: false,
            take: Box::new(|app, name, window, cx| {
                app.device_name
                    .update(cx, |field, cx| field.set_value(name.clone(), window, cx));
                app.rename_device(name, cx);
            }),
        })
    }

    /// What the cards and the pages of episodes say.
    fn phone_episode_lines(&self) -> Vec<Line> {
        let ui = &self.store.get().ui;
        let shown = EPISODE_INFO.len() - ui.hidden_episode_info.len().min(EPISODE_INFO.len());
        let info = Line::open(t!("Episode metadata"), |app, _, cx| app.phone_open_part(Part::Info, cx));
        let info = info
            .about(t!("What stands on the page of an episode."))
            .value(if shown == EPISODE_INFO.len() {
                t!("All")
            } else {
                t!("Some")
            });
        let own = ui.episode_format.clone();
        let own = own.unwrap_or(browse::EPISODE_PRESETS[0].1.map(str::to_owned));
        let preset = browse::EPISODE_PRESETS.iter().position(|(_, lines)| own == *lines);
        let about = t!("The two lines below the card of an episode.");
        let presets = Line::list(t!("Episode format"), about, move |_| {
            let presets = browse::EPISODE_PRESETS.iter().enumerate();
            let presets = presets.map(|(n, (name, _))| {
                Pick::value(jfc_text::t(name), preset == Some(n), move |app, window, cx| {
                    app.set_episode_lines(n, window, cx);
                })
            });
            with_custom(presets.collect())
        });
        let name = preset.map_or(CUSTOM, |n| browse::EPISODE_PRESETS[n].0);
        let words = t!("You can use {series}, {title}, {season}, {episode}, {season:02} and {episode:02}.");
        let line = |name: &'static str, n: usize| {
            let (example, _) = browse::episode_label(&own[n], "Low Tide", "Harbor Street", 2, 4);
            let line = Line::text(Ask {
                name: name.into(),
                about: words.into(),
                text: own[n].clone(),
                example: SharedString::default(),
                is_secret: false,
                take: Box::new(move |app, text, window, cx| app.phone_take_episode_line(n, text, window, cx)),
            });
            line.about(t!("Now a card says: %{example}", example = example))
        };
        vec![
            info,
            presets.value(jfc_text::t(name)),
            line(t!("First line of an episode"), 0),
            line(t!("Second line of an episode"), 1),
        ]
    }

    fn phone_take_episode_line(&mut self, n: usize, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.episode_lines[n].update(cx, |field, cx| field.set_value(text, window, cx));
        self.keep_episode_lines(cx);
    }

    fn phone_info_lines(&self) -> Vec<Line> {
        let hidden = &self.store.get().ui.hidden_episode_info;
        let lines = EPISODE_INFO.into_iter().map(|name| {
            let is_shown = !hidden.iter().any(|hidden| hidden == name);
            Line::switch(jfc_text::t(name), is_shown, move |app, _, _| {
                app.show_info(name, !is_shown)
            })
        });
        lines.collect()
    }

    fn phone_keys_lines(&self) -> Vec<Line> {
        let keys = &self.store.get().ui.keys;
        let lines = keys::ACTIONS.iter().map(|(name, _)| {
            let shown = if self.binding == Some(*name) {
                t!("Press a button to add or remove it").to_owned()
            } else {
                keys::shown(keys, name)
            };
            let bind = super::choices::What::Press(std::rc::Rc::new(
                |app: &mut Self, _: &mut Window, _: &mut Context<Self>| {
                    app.binding = Some(*name);
                },
            ));
            Line::new(jfc_text::t(name), bind).about(shown)
        });
        let mut lines: Vec<_> = lines.collect();
        if !keys.is_empty() {
            let reset = |app: &mut Self, _: &mut Window, _: &mut Context<Self>| app.ask(Question::Keys);
            let reset = Line::new(t!("Reset keys"), super::choices::What::Press(std::rc::Rc::new(reset)));
            lines.push(reset.about(t!("Every button does again what it did at first.")));
        }
        lines
    }

    fn phone_version_lines(&self) -> Vec<Line> {
        let settings = self.store.get();
        let fact = |name: &'static str, value: String| Line::new(name, super::choices::What::Fact).value(value);
        let mut lines = vec![fact("Kasafin", env!("CARGO_PKG_VERSION").into())];
        if let Some(server) = settings.active() {
            lines.push(fact(t!("Server"), server.name.clone()));
            lines.push(fact(t!("Address"), server.address.clone()));
            lines.push(fact(t!("Account"), server.user_name.clone()));
        }
        lines
    }

    /// The lines of a group below each other.
    pub(super) fn phone_draw_lines(
        &self,
        id: &'static str,
        lines: Vec<Line>,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let lines = lines.into_iter().enumerate();
        lines
            .map(|(n, line)| {
                let place: SharedString = format!("{id} {} {n}", line.name).into();
                self.phone_set_line(place, line, look, screen, cx)
            })
            .collect()
    }

    fn phone_group(
        &mut self,
        group: Group,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut parts = Vec::new();
        match group {
            Group::Profile => return self.phone_profile_parts(look, screen, window, cx),
            Group::Home => parts.extend(self.phone_home_parts(look, screen, cx)),
            Group::About => return self.phone_draw_lines("about", self.phone_version_lines(), look, screen, cx),
            _ => {}
        }
        for (title, mut lines) in self.phone_shared_lines(group) {
            if (group, title) == (Group::Display, "") {
                // Who cannot read the others finds the language above them.
                lines.insert(1.min(lines.len()), self.phone_device_line());
            }
            if (group, title) == (Group::Display, "Cards") {
                lines.extend(self.phone_episode_lines());
            }
            if !title.is_empty() {
                parts.push(
                    self.phone_group_title(jfc_text::t(title), look, screen)
                        .into_any_element(),
                );
            }
            parts.extend(self.phone_draw_lines(
                if title.is_empty() { "first" } else { title },
                lines,
                look,
                screen,
                cx,
            ));
        }
        if group == Group::Advanced && self.phone_has_keys() {
            let title = t!("Keyboard and gamepad");
            let keys = Line::open(title, |app, _, cx| app.phone_open_part(Part::Keys, cx));
            let keys = keys.about(t!("What each button does."));
            parts.push(self.phone_rule(screen, look.rule()).into_any_element());
            parts.extend(self.phone_draw_lines("keys", vec![keys], look, screen, cx));
        }
        parts
    }

    /// Whether somebody has a keyboard or a gamepad here, or had one.
    fn phone_has_keys(&mut self) -> bool {
        let has_keys = &mut self.phone.opened.has_keys;
        self.steer || !self.store.get().ui.keys.is_empty() || *has_keys.get_or_insert_with(super::device::has_keys)
    }

    /// The name of what is open, and its lines.
    fn phone_part(
        &mut self,
        part: Part,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (SharedString, Vec<AnyElement>) {
        match part {
            Part::Group(group) => (group.face().0.into(), self.phone_group(group, look, screen, window, cx)),
            Part::Info => {
                let lines = self.phone_draw_lines("info", self.phone_info_lines(), look, screen, cx);
                (t!("Page of an episode").into(), lines)
            }
            Part::Password => (
                t!("Change password").into(),
                self.phone_password_parts(look, screen, window, cx),
            ),
            Part::Keys => {
                let lines = self.phone_draw_lines("key", self.phone_keys_lines(), look, screen, cx);
                (t!("Keyboard and gamepad").into(), lines)
            }
            // They are on pages of their own.
            Part::Css | Part::Theme(_) | Part::Plugin(_) | Part::Entries(..) => (SharedString::default(), Vec::new()),
        }
    }

    /// A page that scrolls, with the line of the frame above it.
    pub(super) fn phone_list_page(&self, line: Top, parts: Vec<AnyElement>, screen: &Screen) -> PhonePage {
        let side = |side: f32| screen.dp(side);
        let view = div()
            .id(("settings", self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(screen.room() + side(4.))
            .pb(screen.end())
            .child(
                div()
                    .w_full()
                    .max_w(side(WIDEST))
                    .mx_auto()
                    .px(side(screen.margin() - 16.))
                    .children(parts),
            );
        PhonePage {
            line: Some(line),
            content: view.into_any_element(),
        }
    }

    pub(super) fn phone_settings(&mut self, screen: &Screen, window: &mut Window, cx: &mut Context<Self>) -> PhonePage {
        let look = self.phone_look();
        if screen.has_rail() {
            return self.phone_wide_settings(&look, screen, window, cx);
        }
        let Some(part) = self.phone.opened.last().cloned() else {
            let groups = Group::ALL.into_iter().enumerate().map(|(n, group)| {
                let (name, about, icon) = group.face();
                let entry = Entry::new(icon, name, move |app, _, cx| {
                    app.phone_open_part(Part::Group(group), cx)
                });
                let entry = entry.second(about).end(End::Arrow);
                self.phone_entry(screen, ("group", n), entry, [GROUP, 16.], cx)
                    .into_any_element()
            });
            let groups = groups.collect();
            return self.phone_list_page(Top::new(t!("Settings")), groups, screen);
        };
        let (name, parts) = self.phone_part(part, &look, screen, window, cx);
        self.phone_list_page(Top::new(name), parts, screen)
    }

    /// The groups at the left side, and the open one beside them.
    fn phone_wide_settings(
        &mut self,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        let side = |side: f32| screen.dp(side);
        let open = self.phone.opened.group().unwrap_or_default();
        let part = self.phone.opened.last().cloned().unwrap_or(Part::Group(open));
        let back = |app: &Self, id: &'static str, cx: &mut Context<Self>| {
            let back = app.phone_button(screen, id, Icon::new(IconName::ArrowLeft), 24.);
            let back = back.role(Role::Button).aria_label(t!("Back"));
            back.on_click(cx.listener(|app, _, _, cx| {
                app.phone_back(cx);
            }))
        };
        let title = |name: SharedString| {
            let name = words(side(20.), 1.35).font_weight(FontWeight::SEMIBOLD).child(name);
            div()
                .flex_none()
                .h(screen.line_height())
                .flex()
                .items_center()
                .pr(side(12.))
                .child(name)
        };
        let is_group = matches!(part, Part::Group(_));
        let head = title(t!("Settings").into());
        let head = if is_group {
            div()
                .flex()
                .child(back(self, "back", cx))
                .child(head.flex_1().min_w_0())
        } else {
            div().pl(side(16.)).child(head)
        };
        let groups = Group::ALL.into_iter().enumerate().map(|(n, group)| {
            let (name, _, icon) = group.face();
            let is_open = group == open;
            div()
                .id(("group", n))
                .role(Role::Tab)
                .aria_label(name)
                .aria_selected(is_open)
                .flex_none()
                .h(side(BESIDE))
                .mx(side(8.))
                .px(side(12.))
                .flex()
                .items_center()
                .gap(side(14.))
                .rounded(side(12.))
                .text_size(side(15.))
                .line_height(side(20.))
                .cursor_pointer()
                .when(is_open, |d| {
                    d.bg(look.ink.opacity(0.12)).font_weight(FontWeight::SEMIBOLD)
                })
                .child(div().flex_none().child(Icon::new(icon).size(side(21.))))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .on_click(cx.listener(move |app, _, window, cx| {
                    // The keyboard belongs to a field of the group before.
                    app.focus.focus(window, cx);
                    app.phone.opened.change(group);
                    if group == Group::Sound && app.audio_devices.is_empty() {
                        app.load_audio_devices(cx);
                    }
                    app.binding = None;
                    app.scroll.set_offset(Point::default());
                    cx.notify();
                }))
        });
        let list = div()
            .id("groups")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.phone.groups_list)
            .flex()
            .flex_col()
            .pb(screen.end())
            .children(groups);
        let left = div()
            .flex_none()
            .w(screen.pick(LEFT, 280.))
            .h_full()
            .pt(screen.safe.top)
            .border_r(px(1.))
            .border_color(look.ink.opacity(0.08))
            .flex()
            .flex_col()
            .child(head)
            .child(list);
        let (name, parts) = self.phone_part(part, look, screen, window, cx);
        let head = (!is_group).then(|| {
            div()
                .flex()
                .child(back(self, "part-back", cx))
                .child(title(name).flex_1().min_w_0())
        });
        let right = div()
            .id(("settings", self.generation.load(Ordering::Relaxed)))
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(screen.safe.top + side(4.))
            .pb(screen.end())
            .child(
                div()
                    .w_full()
                    .max_w(side(WIDEST))
                    .px(side(screen.margin() - 16.))
                    .children(head)
                    .children(parts),
            );
        PhonePage {
            line: None,
            content: div().size_full().flex().child(left).child(right).into_any_element(),
        }
    }

    /// The first line of a page, with its button at the right end.
    pub(super) fn phone_top_of(
        &self,
        title: impl Into<SharedString>,
        button: Option<(&'static str, &'static str, IconName)>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Top {
        let button = button.map(|(id, name, icon)| {
            let button = self.phone_button(screen, id, Icon::new(icon), 21.);
            let button = button.role(Role::Button).aria_label(name);
            button
                .on_click(cx.listener(move |app, _, window, cx| {
                    run(app, window, cx);
                    cx.notify();
                }))
                .into_any_element()
        });
        Top {
            lead: Lead::Back,
            buttons: button.into_iter().collect(),
            ..Top::new(title)
        }
    }
}

/// The lines of the sheet of a library on Home.
pub(super) fn library_picks(library: &browse::Library, around: [Option<String>; 2]) -> Vec<Pick> {
    use browse::ProfileEdit;
    let edit = |name: &'static str, kind: PickKind, is_on: bool, edit: ProfileEdit| {
        Pick::new(name, kind, is_on, move |app, _, cx| {
            app.sync_home(Some(edit.clone()), cx)
        })
    };
    let (id, is_shown) = (library.id.clone(), library.my_media);
    let mut picks = vec![edit(
        t!("My Media"),
        PickKind::Switch,
        is_shown,
        ProfileEdit::MyMedia(id.clone(), !is_shown),
    )];
    if let Some(latest) = library.latest.filter(|_| is_shown) {
        let change = ProfileEdit::Latest(id.clone(), !latest);
        picks.push(edit(t!("Latest"), PickKind::Switch, latest, change));
    }
    let names = [t!("Move up"), t!("Move down")];
    let moves = names.into_iter().zip(around).filter_map(|(name, other)| {
        let swap = ProfileEdit::SwapLibraries(id.clone(), other?);
        Some(edit(name, PickKind::Act, false, swap))
    });
    picks.extend(moves);
    picks
}

#[cfg(test)]
mod tests {
    use super::{Group, Opened, PLACES, Part, library_picks, place};
    use crate::{
        SettingsSection, browse,
        settings::{self, Known, NOT_ON_PHONES},
    };
    use gpui_kit::px;
    use jfc_core::store::{Screensaver, Settings};
    use std::collections::BTreeSet;

    /// The desktop has these for its monitors.
    const NOT_HERE: [&str; 2] = ["Monitor for fullscreen", "Match refresh rate in fullscreen"];
    /// Only some systems have these.
    const SOMETIMES: [&str; 4] = ["Video output", "Exclusive mode", "Passthrough", "Only over Wi-Fi"];

    #[test]
    fn every_setting_of_the_desktop_is_in_a_group() {
        let mut settings = Settings::default();
        settings.ui.theme_songs = true;
        settings.ui.screensaver = Screensaver::Backdrops;
        let known = Known {
            settings: &settings,
            audio_devices: &[],
            monitors: ["", "One", "Two"].map(|name| (name.to_owned(), name.to_owned())).into(),
            libraries: &[],
            places: &[("/card".to_owned(), "SD card".to_owned())],
            is_moving: false,
        };
        let sections: BTreeSet<usize> = Group::ALL
            .iter()
            .flat_map(|group| group.sections())
            .map(|section| *section as usize)
            .collect();
        let mut shown = BTreeSet::new();
        for section in [
            SettingsSection::Home,
            SettingsSection::Details,
            SettingsSection::Media,
            SettingsSection::Display,
            SettingsSection::Playback,
            SettingsSection::Downloads,
        ] {
            assert!(sections.contains(&(section as usize)));
            for setting in settings::of(section, &known)
                .into_iter()
                .flat_map(|group| group.settings)
            {
                let name = setting.name;
                if NOT_ON_PHONES.contains(&name) || NOT_HERE.contains(&name) {
                    continue;
                }
                let (n, _) = place(name);
                assert!(n + 1 < PLACES.len(), "{name} is in no group");
                // The group has to look into the section where the setting is.
                let sections = PLACES[n].0.sections().iter();
                assert!(sections.clone().any(|own| *own as usize == section as usize), "{name}");
                assert!(shown.insert(name), "{name} is there twice");
            }
        }
        // No name in the list is a wrong one.
        let named = PLACES.iter().flat_map(|(_, _, names)| *names);
        let wrong: Vec<_> = named
            .filter(|name| !shown.contains(*name) && !SOMETIMES.contains(name))
            .collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn the_app_brings_the_signs_of_the_groups() {
        use gpui_kit::AssetSource;
        for group in Group::ALL {
            let (name, _, icon) = group.face();
            let sign = crate::ClientAssets.load(&icon.path());
            assert!(sign.is_ok_and(|sign| sign.is_some()), "{name}");
        }
    }

    #[test]
    fn back_leaves_what_is_open_one_by_one() {
        let mut opened = Opened::starting(None);
        opened.open(Part::Group(Group::Display), px(-40.));
        opened.open(Part::Info, px(-300.));
        assert_eq!(opened.close(false), Some(px(-300.)));
        assert_eq!(opened.close(false), Some(px(-40.)));
        assert_eq!(opened.close(false), None);
    }

    #[test]
    fn android_says_again_whether_there_are_keys_when_something_opens() {
        let steps: [fn(&mut Opened); 3] = [
            |opened| opened.open(Part::Group(Group::Advanced), px(0.)),
            |opened| {
                opened.close(false);
            },
            |opened| opened.change(Group::Advanced),
        ];
        for step in steps {
            let mut opened = Opened {
                has_keys: Some(false),
                ..Opened::starting(None)
            };
            step(&mut opened);
            assert_eq!(opened.has_keys, None);
        }
    }

    #[test]
    fn the_profile_of_the_account_leads_back_to_the_account() {
        let mut opened = Opened::starting(Some(Part::Group(Group::Profile)));
        assert_eq!(opened.close(false), None);
        opened.open(Part::Password, px(-10.));
        assert_eq!(opened.close(false), Some(px(-10.)));
        assert_eq!((opened.close(false), opened.group()), (None, Some(Group::Profile)));
    }

    #[test]
    fn a_wide_screen_does_not_go_back_to_the_groups() {
        let mut opened = Opened::default();
        opened.change(Group::Sound);
        assert_eq!(opened.close(true), None);
        opened.change(Group::Display);
        opened.open(Part::Info, px(0.));
        assert_eq!(opened.close(true), Some(px(0.)));
        // Upright the groups are a page of their own.
        assert_eq!((opened.close(true), opened.close(false)), (None, Some(px(0.))));
        assert_eq!(opened.group(), None);
    }

    #[test]
    fn a_library_can_be_hidden_and_moved() {
        let library = |my_media: bool, latest: Option<bool>| browse::Library {
            id: "films".into(),
            name: "Films".into(),
            kind: "movies".into(),
            my_media,
            latest,
        };
        let names = |library: &browse::Library, around: [Option<String>; 2]| {
            let picks = library_picks(library, around).into_iter();
            picks
                .map(|pick| (pick.name.to_string(), pick.is_on))
                .collect::<Vec<_>>()
        };
        let own = |name: &str, is_on: bool| (name.to_owned(), is_on);
        let shows = || Some("shows".to_owned());
        assert_eq!(
            names(&library(true, Some(false)), [None, shows()]),
            [own("My Media", true), own("Latest", false), own("Move down", false)]
        );
        // Without a place in My Media it has no new titles either.
        assert_eq!(
            names(&library(false, Some(true)), [shows(), None]),
            [own("My Media", false), own("Move up", false)]
        );
        assert_eq!(names(&library(true, None), [None, None]), [own("My Media", true)]);
    }
}
