use super::{
    entry::{CUSTOM, Entry, INSET, What, shown},
    list::{Line, with_own},
    trial::Room,
    *,
};
use crate::browse::{HomeEdit, ProfileEdit};
use crate::preview::KASAFIN;
use crate::settings;
use jfc_core::themes::catalog;

/// The groups at the left side.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq)]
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
    Themes,
    Plugins,
    Keys,
    About,
}

impl Group {
    pub(super) const ALL: [Self; 12] = [
        Self::Profile,
        Self::Display,
        Self::Home,
        Self::Playback,
        Self::Sound,
        Self::Subtitles,
        Self::Screensaver,
        Self::Downloads,
        Self::Themes,
        Self::Plugins,
        Self::Keys,
        Self::About,
    ];

    fn look(self) -> (&'static str, IconName) {
        match self {
            Self::Profile => (t!("Profile"), IconName::Users),
            Self::Display => (t!("Display"), IconName::Tv),
            Self::Home => (t!("Home"), IconName::House),
            Self::Playback => (t!("Playback"), IconName::Play),
            Self::Sound => (t!("Sound"), IconName::AudioLines),
            Self::Subtitles => (t!("Subtitles"), IconName::Captions),
            Self::Screensaver => (t!("Screensaver"), IconName::Moon),
            Self::Downloads => (t!("Downloads"), IconName::Download),
            Self::Themes => (t!("Themes"), IconName::Palette),
            Self::Plugins => (t!("Plugins"), IconName::Puzzle),
            Self::Keys => (t(keys::KEYS), IconName::SlidersHorizontal),
            Self::About => (t!("About"), IconName::Info),
        }
    }
}

/// What is open in a group instead of its own lines.
#[derive(Clone, Debug, Default, Hash, PartialEq)]
pub(super) enum Opened {
    #[default]
    Nothing,
    Password,
    Css,
    /// The color with this name in the settings.
    Color(&'static str),
    Theme(String),
    Plugin(String),
    /// The setting of a plugin that is a list.
    Entries(String, String),
}

/// What stands at the left side of the page. The administration of the server has the same form as the settings.
pub(super) struct Side {
    pub(super) title: &'static str,
    pub(super) groups: Vec<(&'static str, IconName)>,
    /// The open group.
    pub(super) at: usize,
    /// A sentence below the groups.
    pub(super) note: Option<&'static str>,
}

/// From the top of the screen to the first line.
const TOP: f32 = 150.;
/// Where the lines at the right start.
const LINES: f32 = 668.;
/// A page that is not as wide as this shows the groups or the lines.
const NARROW: f32 = 1500.;
const GROUP: f32 = 76.;
/// The width of the groups, and how many letters of the sentence below them always fit into a line.
const SIDE: f32 = 460.;
const NOTE_LETTERS: usize = 28;
/// The group on a TV that has this setting of the desktop, or `None` if the setting cannot do anything there.
fn place(section: SettingsSection, title: Option<&str>, name: &str) -> Option<Group> {
    Some(match (name, section) {
        // They are for pages that look different on a TV, for more than one screen, and for Windows.
        ("Movie and show layout" | "Cards per row" | "Episode layout" | "Quick play", _)
        | ("Monitor for fullscreen" | "Match refresh rate in fullscreen", _) => return None,
        // It is the first line, so that a user who cannot read the others finds it.
        ("Language", _) => return None,
        ("Subtitles" | "Subtitle language" | "Remember subtitle track", _) => Group::Subtitles,
        (_, SettingsSection::Playback) => match title {
            Some("Player controls") => return None,
            Some("Subtitle style") => Group::Subtitles,
            Some("Audio") => Group::Sound,
            _ => Group::Playback,
        },
        (_, SettingsSection::Display) if title.is_none() => Group::Screensaver,
        (_, SettingsSection::Home) => Group::Home,
        (_, SettingsSection::Downloads) => Group::Downloads,
        _ => Group::Display,
    })
}

/// The numbers that a plugin allows, with the one that is set. If there are too many, only the ones that people use.
fn numbers(min: f64, max: f64, step: f64, current: f64) -> Vec<f64> {
    const MOST: usize = 30;
    const USUAL: [u32; 34] = [
        1, 2, 3, 4, 5, 10, 15, 20, 25, 30, 40, 45, 50, 60, 75, 90, 100, 120, 150, 180, 200, 240, 300, 360, 400, 480,
        500, 600, 750, 1000, 1500, 2000, 5000, 10000,
    ];
    let round = |n: f64| (n * 1e6).round() / 1e6;
    let count = ((max - min) / step).floor() as usize;
    let mut list: Vec<_> = if count <= MOST {
        (0..=count).map(|n| round(min + step * n as f64)).collect()
    } else {
        USUAL.map(f64::from).into()
    };
    list.extend([min, max, current]);
    list.retain(|n| (min..=max).contains(n) || *n == current);
    list.sort_by(f64::total_cmp);
    list.dedup();
    list
}

/// The colors that a remote can choose without typing.
pub(crate) const COLORS: [(&str, u32); 16] = [
    (texts!("White"), 0xffffff),
    (texts!("Light gray"), 0xc8c8c8),
    (texts!("Gray"), 0x808080),
    (texts!("Dark gray"), 0x202020),
    (texts!("Black"), 0x000000),
    (texts!("Red"), 0xe53935),
    (texts!("Orange"), 0xfb8c00),
    (texts!("Yellow"), 0xfdd835),
    (texts!("Green"), 0x43a047),
    (texts!("Teal"), 0x00897b),
    (texts!("Light blue"), 0x00a4dc),
    (texts!("Blue"), 0x1e60d5),
    (texts!("Dark blue"), 0x101a30),
    (texts!("Purple"), 0x8e24aa),
    (texts!("Pink"), 0xd81b60),
    (texts!("Brown"), 0x6d4c41),
];

pub(crate) fn color_name(color: Rgba) -> String {
    let known = COLORS.iter().find(|(_, known)| rgb(*known) == color);
    known.map_or_else(
        || {
            let channels = [color.r, color.g, color.b, color.a].map(|channel| (channel * 255.).round() as u8);
            let [r, g, b, a] = channels;
            let opacity = if a == 255 { String::new() } else { format!("{a:02X}") };
            format!("#{r:02X}{g:02X}{b:02X}{opacity}")
        },
        |(name, _)| t(name).to_owned(),
    )
}

/// A line that changes something and leaves the list open.
fn change_line(name: &str, is_checked: bool, edit: &ProfileEdit) -> Line {
    let edit = edit.clone();
    Line {
        is_checked,
        ..Line::new(name, move |app, _, cx| app.sync_home(Some(edit.clone()), cx))
    }
}

/// Both lines are always there. Otherwise a second press would do the opposite when the first one has reached the end.
fn move_lines(before: &Option<ProfileEdit>, after: &Option<ProfileEdit>) -> [Line; 2] {
    let line = |name, edit: &Option<ProfileEdit>, end: &'static str| match edit {
        Some(edit) => change_line(name, false, edit),
        None => Line {
            value: end.into(),
            ..Line::new(name, |_, _, _| {})
        },
    };
    let up = line(t!("Move up"), before, t!("It is the first"));
    let up = Line { is_apart: true, ..up };
    [up, line(t!("Move down"), after, t!("It is the last"))]
}

fn color_choices(key: &'static str, current: Option<Rgba>) -> Vec<Line> {
    let line = |name: &str, color: Option<Rgba>| {
        Line::choice(name, color == current, move |app, _, _| {
            app.styles.set_color(key, color)
        })
    };
    let known = COLORS.iter().any(|(_, known)| Some(rgb(*known)) == current);
    let own = current
        .filter(|_| !known)
        .map(|color| line(&color_name(color), Some(color)));
    let mut lines = vec![line(t!("Color of the theme"), None)];
    lines.extend(own);
    lines.extend(COLORS.iter().map(|(name, color)| line(t(name), Some(rgb(*color)))));
    lines.push(Line {
        is_apart: true,
        ..Line::new(t!("Type a color"), move |app, window, cx| {
            app.tv.list = None;
            app.tv_open_set(Opened::Color(key), window, cx);
        })
    });
    lines
}

impl Desktop {
    /// The group that a page starts with, and whether the user has asked for just this one.
    fn tv_first_group(&self) -> (Group, bool) {
        match (&self.page, self.section) {
            (Page::Admin(_), _) => (Group::Playback, false),
            (Page::Themes, _) => (Group::Themes, true),
            (Page::Plugins, _) => (Group::Plugins, true),
            (_, SettingsSection::Profile) => (Group::Profile, true),
            (_, SettingsSection::Details) => (Group::Display, true),
            _ => (Group::Playback, false),
        }
    }

    pub(super) fn tv_start_settings(&mut self) {
        let (group, is_named) = self.tv_first_group();
        self.tv.place.group = group;
        self.tv.place.spot = if is_named { Spot::Lines } else { Spot::Groups };
        self.tv.place.line = 0;
        self.tv.place.line_id.clear();
    }

    fn tv_side(&self) -> Side {
        self.tv_server_side().unwrap_or_else(|| Side {
            title: t!("Settings"),
            groups: Group::ALL.map(Group::look).into(),
            at: Group::ALL
                .iter()
                .position(|group| *group == self.tv.place.group)
                .unwrap_or(0),
            note: None,
        })
    }

    /// Makes the fields of the open group. A field belongs to a window, and the lines are made without one.
    fn tv_make_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        const FIELDS: [(&str, bool); 6] = [
            ("code", false),
            ("password", true),
            ("new password", true),
            ("same password", true),
            ("color", false),
            ("entry", false),
        ];
        if self.tv.fields.is_empty() {
            let field = |(name, is_secret): (&'static str, bool)| {
                (name, cx.new(|cx| InputState::new(window, cx).masked(is_secret)))
            };
            self.tv.fields = FIELDS.map(field).into();
        }
        if let Opened::Plugin(id) = self.tv.place.opened.clone() {
            self.plugins.make_fields(&id, window, cx);
        }
    }

    /// The lines at the right side.
    pub(super) fn tv_settings_lines(&self, cx: &App) -> Vec<Entry> {
        if let Page::Admin(section) = self.page {
            return self.tv_section_lines(section);
        }
        match &self.tv.place.opened {
            Opened::Nothing => {}
            Opened::Password => return self.tv_password_lines(),
            Opened::Css => return self.tv_css_lines(),
            Opened::Color(key) => return self.tv_color_lines(key),
            Opened::Theme(id) => return self.tv_theme_lines(id),
            Opened::Plugin(id) => return self.tv_plugin_lines(id),
            Opened::Entries(id, key) => return self.tv_entries_of(id, key, cx),
        }
        let group = self.tv.place.group;
        let mut lines = match group {
            Group::Profile => self.tv_profile_lines(cx),
            Group::Display => vec![
                Entry::from(settings::app_language(&self.store.get())),
                Entry::field(t!("Device name"), &self.device_name, |_, _, _| {})
                    .value(jfc_core::api::COMPUTER_NAME.as_str())
                    .about(t!("The server and your other devices show this name.")),
            ],
            Group::Home => self.tv_home_lines(),
            Group::Themes => self.tv_themes_lines(),
            Group::Plugins => self.tv_plugins_lines(),
            Group::Keys => self.tv_keys_lines(),
            Group::About => self.tv_facts_about_app(),
            _ => Vec::new(),
        };
        lines.extend(self.tv_shared_lines(group));
        lines
    }

    /// The settings that the desktop has, too.
    fn tv_shared_lines(&self, group: Group) -> Vec<Entry> {
        use SettingsSection::*;
        let mut lines: Vec<Entry> = Vec::new();
        let sections: &[_] = match group {
            Group::Display => &[Details, Media, Display],
            Group::Screensaver => &[Display],
            Group::Playback | Group::Sound | Group::Subtitles => &[Playback],
            Group::Home => &[SettingsSection::Home],
            Group::Downloads => &[SettingsSection::Downloads],
            _ => &[],
        };
        for &section in sections {
            for shared in self.settings_of(section, Vec::new()) {
                let settings = shared.settings.into_iter();
                let settings = settings.filter(|setting| place(section, shared.title, setting.name) == Some(group));
                let mut settings = settings.peekable();
                if settings.peek().is_some() && group != Group::Sound {
                    lines.extend(shared.title.map(|title| Entry::title(t(title))));
                }
                lines.extend(settings.map(|setting| {
                    let about = self.about_setting(&setting);
                    Entry::from(setting).about(about)
                }));
            }
            if (section, group) == (Media, Group::Display) {
                lines.extend(self.tv_episode_lines());
            }
        }
        lines
    }

    fn tv_episode_lines(&self) -> Vec<Entry> {
        let info = Entry::list(t!("Episode metadata"), |app| {
            let hidden = app.store.get().ui.hidden_episode_info.clone();
            // A TV has no page for the links.
            let shown = ui::EPISODE_INFO.into_iter().filter(|name| *name != "Provider links");
            let line = |name: &'static str| {
                let is_shown = !hidden.iter().any(|hidden| hidden == name);
                Line {
                    is_checked: is_shown,
                    ..Line::new(t(name), move |app, _, _| app.show_info(name, !is_shown))
                }
            };
            shown.map(line).collect()
        });
        let format = self.store.get().ui.episode_format.clone();
        let preset = browse::EPISODE_PRESETS.iter().position(|(_, lines)| match &format {
            Some(own) => own == lines,
            None => *lines == browse::EPISODE_PRESETS[0].1,
        });
        let presets = Entry::list(t!("Episode format"), move |_| {
            let line = |(n, (name, _)): (usize, &(&'static str, _))| {
                Line::choice(t(name), preset == Some(n), move |app, window, cx| {
                    app.set_episode_lines(n, window, cx);
                })
            };
            with_own(
                browse::EPISODE_PRESETS.iter().enumerate().map(line).collect(),
                t(CUSTOM),
            )
        });
        let words = t!("You can use {series}, {title}, {season}, {episode}, {season:02} and {episode:02}.");
        let own = format
            .clone()
            .unwrap_or(browse::EPISODE_PRESETS[0].1.map(str::to_owned));
        let field = |name, n: usize| {
            let (example, _) = browse::episode_label(&own[n], "Low Tide", "Harbor Street", 2, 4);
            let about = format!("{words} {}", t!("Now a card says: %{example}", example = example));
            Entry::field(name, &self.episode_lines[n], |_, _, _| {}).about(about)
        };
        let hidden = self.store.get().ui.hidden_episode_info.len();
        vec![
            info.about(t!("What stands on the page of an episode."))
                .value(if hidden == 0 { t!("All") } else { t!("Some") }),
            presets
                .about(t!("The two lines below the card of an episode."))
                .value(t(preset.map_or(CUSTOM, |n| browse::EPISODE_PRESETS[n].0))),
            field(t!("First line of an episode"), 0),
            field(t!("Second line of an episode"), 1),
        ]
    }

    fn tv_profile_lines(&self, cx: &App) -> Vec<Entry> {
        let mut lines = vec![Entry::new("", What::Face), Entry::title(t!("Sign in another device"))];
        if let Some(code) = self.tv.fields.get("code") {
            let approve = |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                if let Some(code) = app.tv.fields.get("code").cloned() {
                    app.approve_device(&code, window, cx);
                }
            };
            let about = t!("Enter the code that Quick Connect shows on your own device, never one that you were sent.");
            lines.push(Entry::field(t!("Quick Connect code"), code, approve).about(about));
            if !code.read(cx).value().is_empty() {
                lines.push(Entry::press(t!("Approve device"), approve));
            }
        }
        lines.extend([
            Entry::title(t!("This account")),
            Entry::press(t!("Change password"), |app, window, cx| {
                app.tv_open_set(Opened::Password, window, cx);
            }),
        ]);
        lines
    }

    fn tv_password_lines(&self) -> Vec<Entry> {
        const FIELDS: [&str; 3] = ["password", "new password", "same password"];
        let names = [t!("Current password"), t!("New password"), t!("New password again")];
        let change = |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let fields = FIELDS.map(|name| app.tv.fields[name].clone());
            app.change_password(&fields, window, cx);
        };
        let field = |n: usize| {
            let next = names.get(n + 1).copied().unwrap_or(t!("Update password"));
            let done = move |app: &mut Self, _: &mut Window, _: &mut Context<Self>| app.tv_select_set(next);
            Entry::secret(names[n], &self.tv.fields[FIELDS[n]], done)
        };
        let button = if self.saving_profile { t!("Saving...") } else { "" };
        let mut lines: Vec<_> = (0..names.len()).map(field).collect();
        lines.push(Entry::press(t!("Update password"), change).value(button));
        lines
    }

    fn tv_home_lines(&self) -> Vec<Entry> {
        let sections = &self.store.get().ui.home_sections;
        let place = |key: &str| sections.iter().position(|shown| shown == key);
        let mut all: Vec<_> = browse::HOME_SECTIONS.into();
        all.sort_by_key(|(key, _)| place(key).unwrap_or(sections.len()));
        let order: Vec<_> = all
            .iter()
            .map(|(key, _)| *key)
            .filter(|key| place(key).is_some())
            .collect();
        let mut lines = vec![Entry::title(t!("Rows on Home"))];
        lines.extend(all.into_iter().map(|(key, name)| {
            let at = order.iter().position(|other| *other == key);
            let swap =
                |other: Option<&&'static str>| other.map(|other| ProfileEdit::Section(HomeEdit::Swap(key, other)));
            let before = swap(at.and_then(|at| order.get(at.checked_sub(1)?)));
            let after = swap(at.and_then(|at| order.get(at + 1)));
            let shown = if at.is_some() { HomeEdit::Hide } else { HomeEdit::Show };
            let shown = ProfileEdit::Section(shown(key));
            let list = Entry::list(&browse::row_title(name), move |_| {
                let mut lines = vec![change_line(t!("Show on Home"), at.is_some(), &shown)];
                if at.is_some() {
                    lines.extend(move_lines(&before, &after));
                }
                lines
            });
            let about = if key == "views" {
                t!("Shows, hides or moves the row with your libraries. On a TV it is never the first row.")
            } else {
                t!("Shows, hides or moves this row.")
            };
            list.about(about).value(if at.is_some() { t!("On") } else { t!("Off") })
        }));
        if self.home.libraries.is_empty() {
            return lines;
        }
        lines.push(Entry::title(t!("Libraries")));
        let libraries = &self.home.libraries;
        lines.extend(libraries.iter().enumerate().map(|(n, library)| {
            let swap = |other: Option<&browse::Library>| {
                other.map(|other| ProfileEdit::SwapLibraries(library.id.clone(), other.id.clone()))
            };
            let before = swap(n.checked_sub(1).and_then(|n| libraries.get(n)));
            let after = swap(libraries.get(n + 1));
            let (is_shown, latest) = (library.my_media, library.latest);
            let id = library.id.clone();
            let list = Entry::list(&library.name, move |_| {
                let mut lines = vec![change_line(
                    t!("In the menu and in My Media"),
                    is_shown,
                    &ProfileEdit::MyMedia(id.clone(), !is_shown),
                )];
                if let Some(latest) = latest.filter(|_| is_shown) {
                    let edit = ProfileEdit::Latest(id.clone(), !latest);
                    lines.push(change_line(t!("Recently added on Home"), latest, &edit));
                }
                lines.extend(move_lines(&before, &after));
                lines
            });
            Entry {
                id: library.id.clone(),
                ..list
                    .about(t!(
                        "Shows, hides or moves this library in the menu, and its new titles on Home."
                    ))
                    .value(match (is_shown, latest) {
                        (false, _) => t!("Hidden"),
                        (true, Some(true)) => t!("Menu and Home"),
                        _ => t!("Menu"),
                    })
            }
        }));
        let hide = self.home.hide_watched;
        let edit = move |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            app.sync_home(Some(ProfileEdit::HideWatched(!hide)), cx);
        };
        lines.push(
            Entry::switch(t!("Hide watched items in Latest"), hide, edit).about(t!("For the rows with what is new.")),
        );
        lines
    }

    fn tv_themes_lines(&self) -> Vec<Entry> {
        let settings = self.store.get();
        let mut lines = self.tv_theme_notes();
        lines.push(Entry::title(t!("Appearance")));
        let scale = Some(settings.ui.scale.clamp(75, 200)).filter(|_| !settings.ui.auto_scale);
        let sizes = Entry::list(t!("Interface scale"), move |_| {
            let sizes = [75, 80, 90, 100, 110, 120, 130, 140, 150, 160, 170, 180, 190, 200];
            let own = scale.filter(|own| !sizes.contains(own));
            let mut sizes: Vec<_> = sizes.into_iter().chain(own).collect();
            sizes.sort_unstable();
            let auto = Line::choice(t!("Auto"), scale.is_none(), |app, window, cx| {
                app.store.update(|s| s.ui.auto_scale = true);
                apply_scale(&app.store.get().ui, window, cx);
            });
            let line = |size: u16| {
                Line::choice(&percent(size), scale == Some(size), move |app, window, cx| {
                    app.store.update(|s| (s.ui.scale, s.ui.auto_scale) = (size, false));
                    apply_scale(&app.store.get().ui, window, cx);
                })
            };
            [auto].into_iter().chain(sizes.into_iter().map(line)).collect()
        });
        let about = t!("The size of everything in the app. Auto fits it to the screen, 100% is made for a TV.");
        let value = scale.map_or(t!("Auto").to_owned(), percent);
        lines.push(sizes.about(about).value(value));
        // The header has a color of its own, but a TV shows no header.
        for (key, name) in [
            ("background", t!("Background")),
            ("accent", t!("Accent")),
            ("text", t!("Text")),
        ] {
            let color = self.styles.custom_color(key);
            let list = Entry::list(name, move |_| color_choices(key, color));
            let about = t!(
                "The colors belong to the theme %{theme}.",
                theme = self.styles.active_name()
            );
            lines.push(
                list.about(about)
                    .value(color.map_or(t!("Theme").to_owned(), color_name)),
            );
        }
        lines.push(
            Entry::press("QuickCSS", |app, window, cx| app.tv_open_set(Opened::Css, window, cx))
                .about(t!("Your own rules, on top of the theme.")),
        );
        lines.push(Entry::title(t!("Catalog")));
        let kasafin = Entry::press("Kasafin", |app, window, cx| {
            app.tv_open_set(Opened::Theme(KASAFIN.into()), window, cx);
        });
        let value = if self.styles.is_kasafin() { t!("On") } else { "" };
        lines.push(Entry {
            id: KASAFIN.into(),
            ..kasafin.about(t!("By %{author}", author = "Kasafin")).value(value)
        });
        let enabled = &settings.themes.enabled;
        let themes = catalog::themes().iter();
        let themes = themes.filter(|theme| !theme.variants.is_empty() || !theme.addons.is_empty());
        lines.extend(themes.map(|theme| {
            let on = enabled.iter().filter_map(|source| catalog::find(source));
            let on = on
                .filter(|(other, _)| other.id == theme.id)
                .map(|(_, variant)| variant.name.as_str());
            let on = on.collect::<Vec<_>>().join(", ");
            let id = theme.id.clone();
            let open = Entry::press(&theme.name, move |app, window, cx| {
                app.tv_open_set(Opened::Theme(id.clone()), window, cx);
            });
            Entry {
                id: theme.id.clone(),
                ..open.about(t!("By %{author}", author = theme.author)).value(on)
            }
        }));
        if !self.styles.local().is_empty() {
            lines.push(Entry::title(t!("Local themes")));
            lines.extend(self.styles.local().iter().map(|theme| {
                let source = theme.source.clone();
                let choose = move |app: &mut Self, _: &mut Window, _: &mut Context<Self>| app.styles.choose(&source);
                Entry {
                    id: theme.source.clone(),
                    ..Entry::switch(&theme.name, enabled.contains(&theme.source), choose)
                }
            }));
        }
        lines
    }

    fn tv_theme_notes(&self) -> Vec<Entry> {
        let problems = self.styles.problems();
        problems.iter().map(|problem| Entry::note(problem, true)).collect()
    }

    fn tv_theme_lines(&self, id: &str) -> Vec<Entry> {
        if id == KASAFIN {
            let choose = |app: &mut Self, _: &mut Window, _: &mut Context<Self>| app.styles.choose_none();
            let mut lines = vec![
                Entry::note(&t!("By %{author}", author = "Kasafin"), false),
                Entry::title(t!("Variants")),
                Entry::switch("Kasafin", self.styles.is_kasafin(), choose),
            ];
            if self.styles.has_quick_css() {
                let open = Entry::press("QuickCSS", |app, window, cx| app.tv_open_set(Opened::Css, window, cx));
                lines.push(open.about(t!("Your own rules are still on.")));
            }
            return lines;
        }
        let Some(theme) = catalog::themes().iter().find(|theme| theme.id == id) else {
            return Vec::new();
        };
        let enabled = &self.store.get().themes.enabled;
        let mut lines = Vec::new();
        lines.push(Entry::note(&t!("By %{author}", author = theme.author), false));
        lines.extend(self.tv_theme_notes());
        for (title, choices) in [
            (texts!("Variants"), &theme.variants),
            (texts!("Add-ons"), &theme.addons),
        ] {
            if choices.is_empty() {
                continue;
            }
            lines.push(Entry::title(t(title)));
            lines.extend(choices.iter().map(|choice| {
                let source = theme.source(choice);
                let is_on = enabled.contains(&source);
                let id = source.clone();
                let choose = move |app: &mut Self, _: &mut Window, _: &mut Context<Self>| {
                    app.styles.choose(&source);
                };
                Entry {
                    id,
                    ..Entry::switch(&choice.name, is_on, choose)
                }
            }));
        }
        lines.push(Entry::title(t!("Files")));
        let again = Entry::press(t!("Load the themes again"), |app, _, _| app.styles.refresh());
        let state = if self.styles.is_loading() { t!("Loading...") } else { "" };
        lines.push(again.about(t!("Asks the Internet for new versions.")).value(state));
        lines
    }

    fn tv_css_lines(&self) -> Vec<Entry> {
        let mut lines = vec![
            Entry::new("QuickCSS", What::Editor),
            Entry::press(t!("Apply"), |app, _, cx| app.styles.apply_css(cx)),
        ];
        lines.extend(self.tv_theme_notes());
        lines
    }

    fn tv_color_lines(&self, key: &'static str) -> Vec<Entry> {
        let set = move |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let text = app.tv.fields["color"]
                .read(cx)
                .value()
                .trim()
                .trim_start_matches('#')
                .to_owned();
            match Rgba::try_from(format!("#{text}").as_str()) {
                Ok(color) => {
                    app.styles.set_color(key, Some(color));
                    app.tv_close_set();
                }
                Err(_) => app.notice = t!("\"%{text}\" is not a color. White is FFFFFF.", text = text),
            }
        };
        let about = t!("Six letters and digits, two each for red, green and blue. Two more are the opacity.");
        vec![
            Entry::field(t!("Color"), &self.tv.fields["color"], set)
                .value("00A4DC")
                .about(about),
            Entry::press(t!("Use this color"), set),
        ]
    }

    fn tv_plugins_lines(&self) -> Vec<Entry> {
        let mut lines: Vec<_> = self
            .plugins
            .errors()
            .iter()
            .map(|error| Entry::note(error, true))
            .collect();
        lines.extend(self.plugins.installed().iter().map(|plugin| {
            let id = plugin.manifest.id.clone();
            let open = Opened::Plugin(id.clone());
            let line = Entry::press(&plugin.manifest.name, move |app, window, cx| {
                app.tv_open_set(open.clone(), window, cx);
            });
            Entry {
                id,
                ..line
                    .about(plugin.manifest.description.clone())
                    .value(if plugin.enabled { t!("On") } else { t!("Off") })
            }
        }));
        lines
    }

    fn tv_plugin_lines(&self, id: &str) -> Vec<Entry> {
        let Some(plugin) = self.plugins.installed().iter().find(|plugin| plugin.manifest.id == id) else {
            return Vec::new();
        };
        let (manifest, is_on) = (&plugin.manifest, plugin.enabled);
        let enable = {
            let id = id.to_owned();
            move |app: &mut Self, _: &mut Window, _: &mut Context<Self>| app.enable_plugin(&id, !is_on)
        };
        let mut lines = vec![Entry::note(&manifest.description, false)];
        let allowed = manifest.permissions.iter().cloned().map(String::from);
        let allowed = allowed.collect::<Vec<_>>().join(", ");
        if !allowed.is_empty() {
            lines.push(Entry::fact(t!("Uses"), allowed));
        }
        lines.push(Entry::switch(t!("Turned on"), is_on, enable));
        if !manifest.settings.is_empty() {
            lines.push(Entry::title(t!("Settings")));
        }
        let values = self.plugins.engine.settings(id).unwrap_or_default();
        let is_own = |setting: &jfc_plugins::Setting| {
            let value = values.get(&setting.key);
            value.is_some_and(|value| *value != setting.default)
        };
        let has_own = manifest.settings.iter().any(is_own);
        lines.extend(manifest.settings.iter().map(|setting| {
            let value = values.get(&setting.key).unwrap_or(&setting.default);
            let line = self.tv_plugin_line(id, setting, value);
            Entry {
                id: setting.key.clone(),
                ..line.about(setting.description.clone())
            }
        }));
        if has_own {
            let ask = |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                app.tv_open_list(Kind::Ask(list::Question::Plugin), cx);
            };
            let reset = Entry::press(t!("Reset settings"), ask);
            lines.push(reset.about(t!("Every setting of this plugin is as it was at first.")));
        }
        lines
    }

    fn tv_plugin_line(&self, id: &str, setting: &jfc_plugins::Setting, value: &serde_json::Value) -> Entry {
        use jfc_plugins::SettingKind;
        use serde_json::json;
        let name = setting.label.trim_end_matches(" (stored locally in plain text)");
        let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
        let place = (id.to_owned(), setting.key.clone());
        let set = move |app: &mut Self, value: serde_json::Value| {
            if let Err(e) = app.plugins.engine.set_setting(&place.0, &place.1, value) {
                app.notice = e.to_string();
            }
        };
        let list = |choices: Vec<(String, serde_json::Value)>, shown: String| {
            let (set, now, own) = (set.clone(), value.clone(), shown.clone());
            let default = setting.default.clone();
            let lines = move |_: &Self| {
                let line = |(name, value): &(String, serde_json::Value)| {
                    let (set, chosen) = (set.clone(), value.clone());
                    let is = |other: &serde_json::Value| {
                        value == other || (value.is_number() && value.as_f64() == other.as_f64())
                    };
                    Line {
                        value: if is(&default) { t!("Default").into() } else { "".into() },
                        ..Line::choice(name, is(&now), move |app, _, _| set(app, chosen.clone()))
                    }
                };
                with_own(choices.iter().map(line).collect(), &own)
            };
            Entry::list(name, lines).value(shown)
        };
        match setting.kind {
            SettingKind::Boolean => {
                let is_on = value.as_bool().unwrap_or(false);
                let set = set.clone();
                Entry::switch(name, is_on, move |app, _, _| set(app, json!(!is_on)))
            }
            SettingKind::Select => {
                let choices = setting.options.iter();
                let choices: Vec<_> = choices
                    .map(|choice| (choice.label.clone(), json!(choice.value)))
                    .collect();
                let shown = choices.iter().find(|(_, choice)| choice == value);
                let shown = shown.map_or(text, |(name, _)| name.clone());
                list(choices, shown)
            }
            SettingKind::Color => {
                let choices = COLORS.map(|(name, color)| (t(name).to_owned(), json!(format!("#{color:06x}"))));
                let shown = choices.iter().find(|(_, choice)| choice == value);
                let shown = shown.map_or(text, |(name, _)| name.clone());
                list(choices.into(), shown)
            }
            SettingKind::Number => {
                let current = value.as_f64().unwrap_or_default();
                let step = setting.step.filter(|step| *step > 0.).unwrap_or(1.);
                let min = setting.min.unwrap_or(current - 10. * step);
                let max = setting.max.unwrap_or(current + 10. * step);
                let choices = numbers(min, max.max(min), step, current).into_iter();
                list(
                    choices.map(|n| (n.to_string(), json!(n))).collect(),
                    current.to_string(),
                )
            }
            SettingKind::Text | SettingKind::Secret => match self.plugins.input(id, &setting.key) {
                Some(field) if setting.kind == SettingKind::Secret => Entry::secret(name, field, |_, _, _| {}),
                Some(field) => Entry::field(name, field, |_, _, _| {}),
                None => Entry::fact(name, String::new()),
            },
            SettingKind::List => {
                let items = value.as_array().into_iter().flatten().filter_map(|item| item.as_str());
                let open = Opened::Entries(id.to_owned(), setting.key.clone());
                let open = Entry::press(name, move |app, window, cx| app.tv_open_set(open.clone(), window, cx));
                open.value(items.collect::<Vec<_>>().join(", "))
            }
        }
    }

    fn tv_keys_lines(&self) -> Vec<Entry> {
        let keys = &self.store.get().ui.keys;
        let mut lines = vec![Entry::note(t!("Hold OK on a title to open its menu."), false)];
        lines.extend(keys::ACTIONS.iter().map(|(name, _)| {
            let shown = if self.binding == Some(*name) {
                t!("Press a button to add or remove it").to_owned()
            } else {
                keys::shown(keys, name)
            };
            let bind = |app: &mut Self, _: &mut Window, _: &mut Context<Self>| {
                app.binding = Some(*name);
                app.tv.bound_at = Some(Instant::now());
            };
            let about = t!("Press OK and then the button of your remote or gamepad.");
            Entry::press(t(name), bind).about(about).value(shown)
        }));
        if !keys.is_empty() {
            let ask = |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                app.tv_open_list(Kind::Ask(list::Question::Keys), cx);
            };
            lines.push(Entry::press(t!("Reset keys"), ask).about(t!("Every button does again what it did at first.")));
        }
        lines
    }

    fn tv_facts_about_app(&self) -> Vec<Entry> {
        let settings = self.store.get();
        let mut lines = vec![Entry::fact("Kasafin", env!("CARGO_PKG_VERSION").into())];
        if let Some(server) = settings.active() {
            lines.push(Entry::fact(t!("Server"), server.name.clone()));
            lines.push(Entry::fact(t!("Address"), server.address.clone()));
            lines.push(Entry::fact(t!("Account"), server.user_name.clone()));
        }
        lines
    }

    /// Opens other lines instead of those of the group. What was typed there before is gone.
    fn tv_open_set(&mut self, opened: Opened, window: &mut Window, cx: &mut Context<Self>) {
        for field in self.tv.fields.values() {
            field.update(cx, |field, cx| field.set_value("", window, cx));
        }
        self.tv.place.opened = opened;
        self.tv.place.line = 0;
        self.tv.place.line_id.clear();
    }

    /// Goes back to the lines of the group, to the one that has opened these.
    fn tv_close_set(&mut self) -> bool {
        let opened = std::mem::take(&mut self.tv.place.opened);
        let from = match opened {
            Opened::Nothing => return false,
            Opened::Password => t!("Change password").to_owned(),
            Opened::Css => "QuickCSS".to_owned(),
            Opened::Color("background") => t!("Background").to_owned(),
            Opened::Color("accent") => t!("Accent").to_owned(),
            Opened::Color(_) => t!("Text").to_owned(),
            // The lines of the catalog have the names that the app knows them by.
            Opened::Theme(id) | Opened::Plugin(id) => id,
            Opened::Entries(id, key) => {
                self.tv.place.opened = Opened::Plugin(id);
                key
            }
        };
        self.tv.place.line_id = from;
        true
    }

    /// The lines of the selected entry, and its name.
    pub(super) fn tv_choice(&self, cx: &App) -> Option<(String, Vec<Line>)> {
        let lines = self.tv_settings_lines(cx);
        let at = find(&lines, self.tv.place.line, |line| line.id == self.tv.place.line_id)?;
        match &lines[at].what {
            What::List(choices) => Some((lines[at].name.clone(), choices(self))),
            _ => None,
        }
    }

    pub(super) fn tv_settings_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.tv.place.spot == Spot::Groups && matches!(key, "up" | "down" | "left") {
            let side = self.tv_side();
            return match (key, side.at) {
                ("left", _) => self.tv_open_menu(),
                ("up", 0) => self.tv_leave(false, window, cx),
                ("up", group) => self.tv_select_group(group - 1, cx),
                (_, group) if group + 1 == side.groups.len() => self.tv_leave(true, window, cx),
                (_, group) => self.tv_select_group(group + 1, cx),
            };
        }
        self.tv_make_fields(window, cx);
        let lines = self.tv_settings_lines(cx);
        self.tv_keep_set(&lines);
        if self.tv.is_late(key) {
            return;
        }
        let at = self.tv.place.line;
        if self.tv.place.spot == Spot::Groups {
            if lines.iter().any(Entry::can_select) {
                self.tv.place.spot = Spot::Lines;
            }
            return;
        }
        let next = match key {
            "up" => (0..at).rev().find(|n| lines[*n].can_select()),
            "down" => (at + 1..lines.len()).find(|n| lines[*n].can_select()),
            "left" => {
                if !self.tv_close_set() {
                    self.tv.place.spot = Spot::Groups;
                }
                return;
            }
            "enter" => return self.tv_press_set(&lines[at], window, cx),
            _ => return,
        };
        match next {
            Some(next) => {
                self.tv.place.line = next;
                self.tv.place.line_id.clone_from(&lines[next].id);
            }
            None => self.tv_leave(key == "down", window, cx),
        }
    }

    /// Back leaves what is open in a group first.
    pub(super) fn tv_leaves_set(&mut self) -> bool {
        self.tv_form() == Some(Form::Settings) && self.tv_close_set()
    }

    fn tv_select_group(&mut self, group: usize, cx: &mut Context<Self>) {
        if matches!(self.page, Page::Admin(_)) {
            return self.tv_open_section(group, cx);
        }
        let place = &mut self.tv.place;
        place.group = Group::ALL[group];
        place.opened = Opened::Nothing;
        place.line = 0;
        place.line_id.clear();
        if place.group == Group::Sound && self.audio_devices.is_empty() {
            self.load_audio_devices(cx);
        }
    }

    pub(super) fn tv_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.tv_make_fields(window, cx);
        self.tv_follow_subject();
        let lines = self.tv_settings_lines(cx);
        self.tv_keep_set(&lines);
        let selected = self.tv_selects(Spot::Lines).then(|| self.tv.place.line_id.clone());
        let themes = self.tv_shown_themes(selected.as_deref());
        if themes.is_none() {
            self.tv_close_trial(cx);
        }
        let end = self.tv_end(window, cx);
        let (screen, bottom) = self.tv.screen;
        let place = &self.tv.place;
        let side = self.tv_side();
        let title = |text: String, left: f32, width: f32| {
            let title = div()
                .absolute()
                .left(u(left))
                .top(u(48.))
                .w(u(width))
                .truncate()
                .text_size(u(48.))
                .line_height(u(66.))
                .font_weight(FontWeight::BOLD);
            self.tv_headline(title, text)
        };
        let name = match &place.opened {
            Opened::Nothing => side.groups[side.at].0.to_owned(),
            Opened::Password => t!("Change password").into(),
            Opened::Css => "QuickCSS".into(),
            Opened::Color("background") => t!("Color of the background").into(),
            Opened::Color("accent") => t!("Accent color").into(),
            Opened::Color(_) => t!("Color of the text").into(),
            Opened::Theme(id) => {
                let theme = catalog::themes().iter().find(|theme| theme.id == *id);
                theme.map_or_else(|| "Kasafin".into(), |theme| theme.name.clone())
            }
            Opened::Plugin(id) => {
                let plugin = self.plugins.installed().iter().find(|plugin| plugin.manifest.id == *id);
                plugin.map(|plugin| plugin.manifest.name.clone()).unwrap_or_default()
            }
            Opened::Entries(id, key) => self
                .tv_setting_of(id, key)
                .map(|(setting, _)| setting.label.clone())
                .unwrap_or_default(),
        };
        let at = side.at;
        let height = bottom - TOP - 54.;
        let groups = shown(&vec![GROUP; side.groups.len()], at, height);
        let below = groups.len() as f32 * GROUP;
        let note = side.note.filter(|note| {
            let lines = letters(note).div_ceil(NOTE_LETTERS) as f32;
            below + 34. + lines * 37. <= height
        });
        let is_here = self.tv_selects(Spot::Groups);
        let groups: Vec<_> = groups
            .enumerate()
            .map(|(slot, n)| {
                let is_open = n == at;
                let state = key((n, is_open, is_open && is_here));
                self.tv_part(("group", slot), state, (SIDE, GROUP), cx, || {
                    move |app, _, cx| app.tv_draw_group(n, is_open, is_open && is_here, cx)
                })
            })
            .collect();
        // A large interface scale leaves no room for both sides.
        let is_narrow = screen < NARROW;
        let has_groups = !is_narrow || place.spot == Spot::Groups;
        let groups = has_groups.then(|| {
            let note = note.map(|note| {
                let note = div().px(u(INSET)).pt(u(34.)).child(note);
                let note = note.text_size(u(25.)).line_height(u(37.));
                note.text_color(self.tv.paint.dim(0.55))
            });
            let groups = div()
                .absolute()
                .left(u(LEFT - 16.))
                .top(u(TOP))
                .w(u(SIDE))
                .children(groups);
            [
                title(side.title.into(), LEFT, LINES - LEFT - 32.),
                groups.children(note),
            ]
        });
        let left = if is_narrow { LEFT - 16. } else { LINES };
        let area = (left, screen - left - self.tv_section_end().unwrap_or(RIGHT));
        let selected = self.tv_selects(Spot::Lines).then_some(place.line);
        let has_lines = !is_narrow || !has_groups;
        let title = has_lines.then(|| {
            let left = left + if is_narrow { 16. } else { INSET };
            title(name, left, screen - left - self.tv_head_end())
        });
        // The small pages of a theme stay in view while the lines move. The keyboard needs their place.
        let is_typing = self.tv_is_typing(window, cx);
        let room = themes.filter(|_| has_lines && !is_typing);
        let room = room.map(|themes| (themes, Room::of(area, (TOP, end), bottom / screen)));
        let area = room.as_ref().map_or(area, |(_, room)| (left, room.lines));
        let lines = has_lines.then(|| self.tv_draw_entries(&lines, selected, (area, (TOP, end)), window, cx));
        let trial = room.map(|(themes, room)| self.tv_trial(themes, &room, window, cx));
        div()
            .size_full()
            .children(groups.into_iter().flatten())
            .children(lines.into_iter().flatten())
            .children(title)
            .children(trial)
    }

    fn tv_draw_group(&self, n: usize, is_open: bool, is_selected: bool, cx: &mut Context<Self>) -> AnyElement {
        let paint = &self.tv.paint;
        let (name, icon) = self.tv_side().groups.swap_remove(n);
        let line = div()
            .size_full()
            .rounded(u(16.))
            .px(u(INSET))
            .gap(u(26.))
            .flex()
            .items_center()
            .text_size(u(30.))
            .line_height(u(41.))
            .text_color(paint.dim(if is_open { 1. } else { 0.75 }));
        let line = resting(Part::SettingLine.at(self.place()), line, paint).border_0();
        let press = cx.listener(move |app, _, _, cx| {
            app.tv_select_group(n, cx);
            app.tv.place.spot = Spot::Groups;
            cx.notify();
        });
        let line = button(line.when(is_open, |d| d.bg(paint.dim(0.12))), paint, is_selected)
            .font_weight(FontWeight::NORMAL)
            .on_mouse_down(MouseButton::Left, press)
            .child(Icon::new(icon).size(u(34.)))
            .child(name);
        let place = div().size_full().py(u(entry::line_gap()));
        place.child(line).into_any_element()
    }

    /// A click of a mouse on a line.
    pub(super) fn tv_click_entry(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.client.is_none() {
            return self.tv_click_sign_in(n, window, cx);
        }
        let lines = self.tv_settings_lines(cx);
        if let Some(line) = lines.get(n).filter(|line| line.can_select()) {
            self.tv.place.spot = Spot::Lines;
            self.tv.place.line = n;
            self.tv.place.line_id.clone_from(&line.id);
            self.tv_press_set(line, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{COLORS, Group, color_name, numbers, place};
    use crate::{
        SettingsSection,
        settings::{self, Known},
    };
    use gpui_kit::{rgb, rgba};
    use jfc_core::store::{APP_SETTINGS, JELLYFIN_SETTINGS, LOCAL_SETTINGS, Settings};
    use serde_json::Value;
    use std::collections::{BTreeMap, BTreeSet};

    /// These have lines of their own on a TV: in the settings, on the page to sign in, in a library, the guide, a book
    /// and the player.
    const OWN: [&str; 19] = [
        "language",
        "device_name",
        "home_sections",
        "episode_format",
        "hidden_episode_info",
        "themes",
        "theme_colors",
        "scale",
        "auto_scale",
        "plugins",
        "keys",
        "servers",
        "active_server",
        "library_views",
        "guide_categories",
        "reader_theme",
        "reader_font_size",
        "volume",
        "muted",
    ];
    /// The list has them on Android, and `video_output` on Linux if the desktop can show HDR.
    const ANDROID: [&str; 2] = ["keep_tv_on", "video_output"];
    /// A TV has no header, no window and one screen, and other forms of the pages that these belong to.
    const NOT_ON_A_TV: [&str; 21] = [
        "times_on_seek_bar",
        "player_controls",
        "end_time_on_top",
        "download_on_wifi_only",
        "downloads_stopped",
        "header",
        "pinned_libraries",
        "classic_details",
        "episode_list",
        "resume_quick_play",
        "media_columns",
        "window",
        "always_on_top",
        "close_to_tray",
        "fullscreen_monitor",
        "match_refresh_rate",
        "discord_presence",
        "device_id",
        "use_mpv_config",
        "audio_exclusive",
        "audio_passthrough",
    ];

    /// The names in `settings.json` with their values.
    fn stored(settings: &Settings) -> BTreeMap<String, Value> {
        let mut all = BTreeMap::new();
        for (name, value) in serde_json::to_value(settings).unwrap().as_object().unwrap() {
            match (name.as_str(), value) {
                ("playback" | "ui", Value::Object(part)) => all.extend(part.clone()),
                _ => _ = all.insert(name.clone(), value.clone()),
            }
        }
        all
    }

    #[test]
    fn every_setting_is_on_a_tv_or_has_a_reason() {
        let mut settings = Settings::default();
        settings.ui.theme_songs = true;
        let known = Known {
            settings: &settings,
            audio_devices: &[],
            monitors: ["", "One", "Two"].map(|name| (name.to_owned(), name.to_owned())).into(),
            libraries: &[],
            places: &[("/disk".to_owned(), "USB drive".to_owned())],
            is_moving: false,
        };
        let before = stored(&settings);
        let mut shown = BTreeSet::new();
        for section in [
            SettingsSection::Home,
            SettingsSection::Details,
            SettingsSection::Media,
            SettingsSection::Display,
            SettingsSection::Playback,
            SettingsSection::Downloads,
        ] {
            for group in settings::of(section, &known) {
                for setting in group.settings {
                    let is_shown = place(section, group.title, setting.name).is_some();
                    for choice in (setting.choices)() {
                        let mut settings = settings.clone();
                        (choice.change)(&mut settings);
                        let changed = stored(&settings).into_iter();
                        let changed = changed.filter(|(name, value)| before.get(name) != Some(value));
                        shown.extend(changed.map(|(name, _)| name).filter(|_| is_shown));
                    }
                    assert!(!is_shown || (setting.choices)().len() > 1 || setting.name == "Output device");
                    assert!(!setting.about.is_empty(), "{} has no sentence", setting.name);
                }
            }
        }
        // It has only one value without a device.
        shown.insert("audio_device".into());
        // Only the lists of the desktop have these.
        shown.remove("use_mpv_config");
        shown.remove("audio_exclusive");
        shown.remove("audio_passthrough");
        shown.extend(OWN.iter().chain(&ANDROID).map(|name| (*name).to_owned()));
        let hidden: BTreeSet<_> = NOT_ON_A_TV.iter().map(|name| (*name).to_owned()).collect();
        assert_eq!(shown.intersection(&hidden).next(), None);
        let jellyfin = JELLYFIN_SETTINGS.iter().map(|(name, _)| *name);
        let all = jellyfin.chain(APP_SETTINGS).chain(LOCAL_SETTINGS);
        let all: BTreeSet<_> = all.map(str::to_owned).collect();
        let known: BTreeSet<_> = shown.union(&hidden).cloned().collect();
        assert_eq!(
            all.symmetric_difference(&known).collect::<Vec<_>>(),
            Vec::<&String>::new()
        );
    }

    #[test]
    fn a_setting_is_where_the_user_looks_for_it() {
        use SettingsSection::*;
        assert_eq!(place(Playback, None, "Seek forward"), Some(Group::Playback));
        assert_eq!(place(Playback, None, "Subtitle language"), Some(Group::Subtitles));
        assert_eq!(place(Playback, Some("Audio"), "Speakers"), Some(Group::Sound));
        assert_eq!(place(Display, None, "Screensaver"), Some(Group::Screensaver));
        assert_eq!(
            place(Display, Some("Live TV"), "Order of channels"),
            Some(Group::Display)
        );
        assert_eq!(place(Media, None, "Something new"), Some(Group::Display));
        assert_eq!(place(Media, None, "Cards per row"), None);
    }

    #[test]
    fn a_plugin_offers_a_short_list_of_numbers() {
        assert_eq!(numbers(1., 5., 1., 3.), [1., 2., 3., 4., 5.]);
        assert_eq!(numbers(0.25, 1., 0.25, 0.5), [0.25, 0.5, 0.75, 1.]);
        assert_eq!(numbers(3., 3., 1., 3.), [3.]);
        let minutes = numbers(1., 720., 1., 37.);
        assert!(minutes.len() < 32 && minutes.ends_with(&[600., 720.]));
        assert!([1., 15., 30., 37., 90.].iter().all(|n| minutes.contains(n)));
    }

    #[test]
    fn colors_have_names() {
        assert_eq!(color_name(rgb(0x00a4dc)), "Light blue");
        assert_eq!(color_name(rgb(0x123456)), "#123456");
        assert_eq!(color_name(rgba(0x12345680)), "#12345680");
        let mut names: Vec<_> = COLORS.iter().map(|(name, _)| *name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), COLORS.len());
    }
}
