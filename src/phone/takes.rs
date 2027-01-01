//! The sheets of the downloads: what can be done with one, what to take along, and what happens to them when somebody
//! signs out.

use super::{
    Screen,
    dialog::Parts,
    frame::Sheet,
    parts::{Entry, Kind, Look, sheet_ink, words},
    sheet::{End, phone_handle, phone_head},
};
use crate::{
    Desktop, Item,
    downloads::{self, Act, COUNTS, DELETE, KEEP, Mark, Wanted, Which},
    look,
    media::Dialog,
    tv::{self, Question, Shape},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_text::{plural, t, texts};

/// The height of a line, in dp.
const LINE: f32 = 52.;

/// A list of the dialog that asks what to take along.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum List {
    Count,
    Version,
    Quality,
    Sound,
    Subtitle,
}

impl List {
    /// Its name in English.
    fn name(self) -> &'static str {
        match self {
            Self::Count => texts!("How many episodes"),
            Self::Version => texts!("Version"),
            Self::Quality => texts!("Quality"),
            Self::Sound => texts!("Sound"),
            Self::Subtitle => texts!("Subtitles in the picture"),
        }
    }

    /// Its lines, each with whether it is on and what it changes.
    fn choices(self, wanted: &Wanted) -> Vec<(String, bool, Change)> {
        fn line<T: PartialEq + 'static>(
            (value, name): (T, String),
            current: &T,
            change: impl Fn(&mut Wanted, &T) + 'static,
        ) -> (String, bool, Change) {
            let is_on = value == *current;
            (name, is_on, Box::new(move |wanted| change(wanted, &value)))
        }
        match self {
            Self::Count => {
                let counts = COUNTS.map(|count| (count, count.to_string())).into_iter();
                let lines = counts.map(|choice| {
                    line(choice, &wanted.count, |wanted, count| {
                        (wanted.count, wanted.which) = (*count, Which::Next)
                    })
                });
                lines.collect()
            }
            Self::Version => {
                let versions = wanted.titles.first().map_or(&[][..], |title| &title.media_sources);
                let names = jfc_core::quality::version_labels(versions).into_iter();
                let versions = versions.iter().map(|version| version.id.clone()).zip(names);
                let lines =
                    versions.map(|choice| line(choice, &wanted.source, |wanted, id| wanted.choose_version(id.clone())));
                lines.collect()
            }
            Self::Quality => {
                let qualities = wanted.qualities().into_iter();
                let qualities = qualities.map(|quality| (quality, downloads::quality_label(quality)));
                let lines =
                    qualities.map(|choice| line(choice, &wanted.quality, |wanted, quality| wanted.quality = *quality));
                lines.collect()
            }
            Self::Sound => {
                let tracks = wanted.sounds().into_iter();
                let lines = tracks.map(|choice| line(choice, &wanted.audio, |wanted, index| wanted.audio = *index));
                lines.collect()
            }
            Self::Subtitle => {
                let tracks = wanted.drawn_subtitles().into_iter();
                let lines =
                    tracks.map(|choice| line(choice, &wanted.subtitle, |wanted, index| wanted.subtitle = *index));
                lines.collect()
            }
        }
    }

    /// Whether the dialog has a line for this list. The number of episodes stands in a sentence, and the qualities of a
    /// single video are in the dialog itself.
    fn is_shown(self, wanted: &Wanted) -> bool {
        match self {
            Self::Count => false,
            Self::Version => is_video(wanted) && self.choices(wanted).len() > 1,
            Self::Quality => !is_video(wanted) && self.choices(wanted).len() > 1,
            Self::Sound | Self::Subtitle => self.choices(wanted).len() > 1,
        }
    }
}

type Change = Box<dyn Fn(&mut Wanted)>;

/// Whether the dialog is about one title with pictures, which has its qualities one below the other.
fn is_video(wanted: &Wanted) -> bool {
    wanted.is_single() && wanted.opened().is_some_and(|source| source.video().is_some())
}

/// What the menu of a download has. `is_open` says that the page of it is open already.
fn offered(mut acts: Vec<Act>, kind: &str, is_away: bool, is_open: bool) -> Vec<Act> {
    if kind == "Playlist" {
        acts.insert(1.min(acts.len()), Act::Update);
    }
    acts.retain(|act| match act {
        Act::Quality | Act::Update => !is_away,
        Act::Open => !is_open,
        _ => true,
    });
    acts
}

impl Desktop {
    /// Opens the menu of a title that is here or on its way, or of a show, an album or a playlist with such titles.
    pub(crate) fn phone_open_download(&mut self, item: &Item, cx: &mut Context<Self>) {
        self.phone_open_sheet(Sheet::Download(Box::new(item.clone())), cx);
    }

    /// Closes a sheet of the downloads when there is nothing any more that it could be about.
    pub(super) fn phone_follow_download(&mut self) {
        let is_over = match &self.phone.sheet {
            Some(Sheet::Download(item)) => {
                let store = self.downloads.store.as_ref();
                !store.is_some_and(|store| store.title(&item.id).is_some() || store.parent(&item.id).is_some())
            }
            Some(Sheet::Wanted(_)) => !matches!(self.media_dialog, Some(Dialog::Download(_))),
            _ => false,
        };
        if is_over {
            self.phone.sheet = None;
        }
        if !matches!(self.media_dialog, Some(Dialog::Download(_))) {
            self.phone.asked_at = px(0.);
        }
    }

    /// How a title is marked, and in words how far it is. `None` if nothing of it is here or on its way.
    pub(super) fn phone_state_of(&self, item: &Item) -> Option<(Option<Mark>, String)> {
        let (store, overview) = (self.downloads.store.as_ref()?, &self.downloads.overview);
        let mark = self.mark_of(&item.id);
        if mark.is_none() && store.parent(&item.id).is_none_or(|parent| parent.keep.is_none()) {
            return None;
        }
        let far = overview.progress.as_ref().filter(|progress| progress.id == item.id);
        let words = match far.map(super::downloads::far).filter(|far| !far.is_empty()) {
            Some(far) => far,
            None => downloads::describe(store, overview, item),
        };
        Some((mark, words))
    }

    /// The line in the menu of a title that leads to its download.
    pub(super) fn phone_download_entry(&self, item: &Item) -> Option<Entry> {
        let (mark, words) = self.phone_state_of(item)?;
        let icon = mark.map_or(IconName::Download, |mark| mark.icon().0);
        let title = item.clone();
        let entry = Entry::new(icon, t!("Downloads"), move |app: &mut Self, _, cx| {
            app.phone_open_download(&title, cx);
        });
        Some(entry.second(words).end(super::parts::End::Arrow))
    }

    /// Whether the download of a title has a menu of its own that takes the place of "Download". Of a show there can
    /// always be more to take along.
    pub(super) fn phone_is_taken(&self, item: &Item) -> bool {
        let store = self.downloads.store.as_ref();
        store.is_some_and(|store| store.title(&item.id).is_some())
    }

    /// The button on the page of a title that says how far its download is.
    pub(crate) fn phone_mark_button(&self, item: &Item, mark: Mark, cx: &mut Context<Self>) -> Div {
        let title = item.clone();
        let words = self.phone_state_of(item).map(|(_, words)| words).unwrap_or_default();
        let button = div()
            .id("download-mark")
            .role(Role::Button)
            .aria_label(format!("{}, {words}", t!("Downloads")))
            .size(rems(3.))
            // It stands in a row of smaller buttons.
            .m(rems(-0.25))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(downloads::large(mark, rems(2.)))
            .on_click(cx.listener(move |app, _, _, cx| app.phone_open_download(&title, cx)));
        div()
            .bg(look::raise_veil(0x0c1017aa))
            .rounded_full()
            .size(rems(2.5))
            .child(button)
    }

    fn phone_acts(&self, screen: &Screen, item: &Item, acts: Vec<Act>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lines = acts.into_iter().enumerate().map(|(n, act)| {
            let item = item.clone();
            let entry = Entry::new(act.icon(), act.name(), move |app: &mut Self, window, cx| {
                app.phone.sheet = None;
                app.act(act, &item, window, cx);
            });
            self.phone_entry(screen, ("act", n), entry, [LINE, 15.], cx)
                .into_any_element()
        });
        lines.collect()
    }

    /// The menu of a download: what it is, how far it is, and what can be done with it.
    pub(super) fn phone_download_menu(
        &self,
        item: &Item,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Parts> {
        let side = |side: f32| screen.dp(side);
        let (mark, state) = self.phone_state_of(item)?;
        let shape = Shape::of(std::slice::from_ref(item), item.kind == "Episode");
        let (shape, area) = match shape {
            Shape::Wide => (shape, [64., 36.]),
            _ => (Shape::Square, [40., 40.]),
        };
        let area = area.map(side);
        let image = self.phone_art(item, shape, area[0], 0., window);
        let picture = self.phone_frame_of(image, tv::icon(item), area, look, screen);
        let title = words(side(16.), 1.35)
            .font_weight(FontWeight::SEMIBOLD)
            .child(downloads::short_name(item));
        let state = self
            .phone_look()
            .weaken(div(), 0.72)
            .text_size(side(13.))
            .line_height(side(18.))
            .child(downloads::sentence(&state));
        let is_busy = mark.is_some_and(|mark| !matches!(mark, Mark::Here));
        let ring = mark.filter(|_| is_busy).map(|mark| downloads::large(mark, rems(2.5)));
        let headline = div()
            .px(side(16.))
            .pt(side(4.))
            .pb(side(10.))
            .flex()
            .items_center()
            .gap(side(12.))
            .child(picture)
            .child(div().flex_1().min_w_0().child(title).child(state))
            .children(ring.map(|ring| div().flex_none().child(ring)));
        let head = div()
            .flex_none()
            .child(phone_handle(screen))
            .child(headline)
            .child(self.phone_rule(screen, sheet_ink().opacity(0.1)));
        let store = self.downloads.store.as_ref()?;
        let acts = downloads::acts(store, mark.unwrap_or(Mark::Waiting), item);
        let is_open = self.page == crate::browse::Page::Downloads(Some(item.id.clone()));
        let acts = offered(acts, &item.kind, self.is_away(), is_open);
        Some((head, self.phone_acts(screen, item, acts, cx)))
    }

    /// What is behind the dots of the page with the downloads.
    pub(super) fn phone_downloads_menu(&self, screen: &Screen, cx: &mut Context<Self>) -> Parts {
        let entries = [
            Entry::new(IconName::Check, t!("Remove what is watched"), |app: &mut Self, _, _| {
                app.phone.sheet = None;
                app.remove_watched_downloads();
            }),
            Entry::new(IconName::Trash, t!("Remove everything"), |app: &mut Self, _, _| {
                app.phone.sheet = None;
                app.ask(Question::Downloads);
            }),
            Entry::new(IconName::Settings, t!("Settings"), |app: &mut Self, _, cx| {
                app.phone.sheet = None;
                app.section = crate::SettingsSection::Downloads;
                app.go(crate::browse::Page::Settings, cx);
            }),
        ];
        let lines = entries.into_iter().enumerate().map(|(n, entry)| {
            self.phone_entry(screen, ("downloads", n), entry, [LINE, 15.], cx)
                .into_any_element()
        });
        (
            phone_head(screen, t!("Downloads").into(), None, Vec::new()),
            lines.collect(),
        )
    }

    /// How many of the next episodes of a show stay here.
    pub(super) fn phone_keep_list(&self, show: &Item, screen: &Screen, cx: &mut Context<Self>) -> Parts {
        let store = self.downloads.store.as_ref();
        let current = store.and_then(|store| store.parent(&show.id)?.keep);
        let lines = downloads::keep_choices().into_iter().enumerate();
        let lines = lines.map(|(n, (count, name))| {
            let end = if count == current { End::Check } else { End::Nothing };
            let line = self.phone_named_line(("keep", n), [name, String::new()], end, screen);
            let show = show.clone();
            line.on_click(cx.listener(move |app, _, _, cx| {
                app.phone.sheet = None;
                app.keep_episodes(show.clone(), count);
                cx.notify();
            }))
            .into_any_element()
        });
        let about = t!("An episode that you have watched goes away and the next one comes.");
        let lines = lines.collect::<Vec<_>>().into_iter();
        let lines = lines.chain([self.phone_small_note(about, screen)]).collect();
        (
            phone_head(screen, t!("Keep the next here").into(), None, Vec::new()),
            lines,
        )
    }

    /// A line of a list with its name for a screen reader.
    fn phone_named_line(
        &self,
        id: (&'static str, usize),
        [name, value]: [String; 2],
        end: End,
        screen: &Screen,
    ) -> Stateful<Div> {
        let is_on = matches!(end, End::Check);
        let label = if value.is_empty() {
            name.clone()
        } else {
            format!("{name}, {value}")
        };
        let line = self.phone_line(screen, id, None, [name.into(), value.into()], end);
        line.role(Role::Button).aria_label(label).aria_selected(is_on)
    }

    /// Words below the lines of a sheet.
    fn phone_small_note(&self, text: impl Into<SharedString>, screen: &Screen) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let note = div().flex_none().px(side(16.)).py(side(6.)).text_size(side(13.));
        self.phone_look()
            .weaken(note.line_height(side(18.)), 0.65)
            .child(text.into())
            .into_any_element()
    }

    /// Changes what the open dialog asks for.
    fn phone_change_wanted(&mut self, change: impl FnOnce(&mut Wanted), cx: &mut Context<Self>) {
        if let Some(Dialog::Download(wanted)) = &mut self.media_dialog {
            change(wanted);
        }
        cx.notify();
    }

    /// A choice of the dialog, with the circle of a radio button.
    fn phone_option(
        &self,
        id: (&'static str, usize),
        is_on: bool,
        label: String,
        name: impl IntoElement,
        right: String,
        screen: &Screen,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let circle = div().size(side(20.)).flex_none().rounded_full();
        let circle = if is_on {
            let [ground, dot] = match look::now().is_plain() {
                true => [self.phone_accent(), white()],
                false => self.phone_look().switched(),
            };
            let dot = div().size(side(8.)).rounded_full().bg(dot);
            circle.bg(ground).flex().items_center().justify_center().child(dot)
        } else {
            circle.border(side(1.5)).border_color(sheet_ink().opacity(0.55))
        };
        div()
            .id(id)
            .role(Role::RadioButton)
            .aria_label(if right.is_empty() {
                label
            } else {
                format!("{label}, {right}")
            })
            .aria_selected(is_on)
            .flex_none()
            .min_h(side(LINE))
            .mx(side(8.))
            .px(side(8.))
            .py(side(4.))
            .rounded(side(10.))
            .flex()
            .items_center()
            .gap(side(14.))
            .text_size(side(15.))
            .line_height(side(20.))
            .cursor_pointer()
            .when(is_on, |d| d.bg(sheet_ink().opacity(0.08)))
            .child(circle)
            .child(div().flex_1().min_w_0().child(name))
            .child(
                self.phone_look()
                    .weaken(div(), 0.72)
                    .flex_none()
                    .text_size(side(14.))
                    .child(right),
            )
    }

    /// The names of the episodes that can come along, with the number for "The next 3 not watched" as a button.
    fn phone_which(&self, wanted: &Wanted, which: Which, screen: &Screen, cx: &mut Context<Self>) -> Div {
        let side = |side: f32| screen.dp(side);
        if which != Which::Next {
            return div().child(wanted.which_name(which));
        }
        let number = div()
            .h(side(34.))
            .pl(side(12.))
            .pr(side(8.))
            .rounded(side(8.))
            .bg(sheet_ink().opacity(0.12))
            .flex()
            .items_center()
            .gap(side(6.))
            .child(wanted.count.to_string())
            .child(Icon::new(IconName::ChevronDown).size(side(16.)));
        let number = div()
            .id("next-episodes")
            .role(Role::Button)
            .aria_label(t(List::Count.name()))
            .flex_none()
            .h(side(48.))
            .min_w(side(48.))
            .flex()
            .items_center()
            .child(number)
            .on_click(cx.listener(|app, _, _, cx| {
                cx.stop_propagation();
                app.phone_open_list(List::Count, cx);
            }));
        // The button stands where the sentence has the number.
        let sentence = t!("The next %{count} not watched", count = '\n');
        let (before, after) = sentence.split_once('\n').unwrap_or((&sentence, ""));
        let part = |text: &str| (!text.trim().is_empty()).then(|| div().child(text.trim().to_owned()));
        let line = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(side(9.))
            .whitespace_nowrap();
        line.children(part(before)).child(number).children(part(after))
    }

    /// What to take along, and in which quality. The buttons are below the lines, see `phone_sheet_foot`.
    pub(super) fn phone_wanted(&self, wanted: &Wanted, screen: &Screen, cx: &mut Context<Self>) -> Parts {
        let side = |side: f32| screen.dp(side);
        let title = div()
            .px(side(16.))
            .pt(side(6.))
            .pb(side(10.))
            .text_size(side(19.))
            .line_height(side(25.))
            .line_clamp(2)
            .text_ellipsis()
            .font_weight(FontWeight::SEMIBOLD)
            .child(wanted.name());
        let head = div().flex_none().child(phone_handle(screen)).child(title);
        let titles = wanted.chosen(wanted.which);
        let mut lines = Vec::new();
        if wanted.is_show() {
            for (n, which) in [Which::All, Which::NotWatched, Which::Next].into_iter().enumerate() {
                let titles = wanted.chosen(which);
                if titles.is_empty() {
                    continue;
                }
                // The size of these stands below.
                let right = if which == Which::Next {
                    String::new()
                } else {
                    wanted.size(&titles, wanted.quality)
                };
                let name = self.phone_which(wanted, which, screen, cx);
                let is_on = wanted.which == which;
                let line = self.phone_option(("episodes", n), is_on, wanted.which_name(which), name, right, screen);
                let line = line.on_click(cx.listener(move |app, _, _, cx| {
                    app.phone_change_wanted(|wanted| wanted.which = which, cx);
                }));
                lines.push(line.into_any_element());
            }
        }
        if wanted.may_keep() {
            lines.push(self.phone_keep_switch(wanted, screen, cx));
        }
        lines.extend(self.phone_wanted_line(List::Version, wanted, screen, cx));
        if is_video(wanted) {
            for (n, quality) in wanted.qualities().into_iter().enumerate() {
                let original = wanted.opened().filter(|_| quality.is_none());
                let facts = original.map(|source| {
                    let facts = jfc_core::quality::version_labels(std::slice::from_ref(source)).remove(0);
                    let facts = t!("%{facts}, every sound track and all subtitles", facts = facts);
                    let line = div().text_size(side(13.)).line_height(side(18.));
                    let line = self.phone_look().weaken(line, 0.6);
                    line.child(facts)
                });
                let label = downloads::quality_label(quality);
                let name = div().child(label.clone()).children(facts);
                let (is_on, right) = (wanted.quality == quality, wanted.size(&titles, quality));
                let line = self.phone_option(("quality", n), is_on, label, name, right, screen);
                let line = line.on_click(cx.listener(move |app, _, _, cx| {
                    app.phone_change_wanted(|wanted| wanted.quality = quality, cx);
                }));
                lines.push(line.into_any_element());
            }
        }
        lines.extend(self.phone_wanted_line(List::Quality, wanted, screen, cx));
        lines.extend(wanted.note().map(|note| self.phone_small_note(note, screen)));
        lines.extend(self.phone_wanted_line(List::Sound, wanted, screen, cx));
        lines.extend(self.phone_wanted_line(List::Subtitle, wanted, screen, cx));
        let free = wanted.free.map(downloads::free_text);
        let text = if is_video(wanted) {
            free.unwrap_or_default()
        } else {
            let count = plural!("%{count} title", "%{count} titles", count = titles.len());
            let size = wanted.size(&titles, wanted.quality);
            let what = match (wanted.is_show(), size.is_empty()) {
                (_, true) => count,
                (true, false) => downloads::sentence(&size),
                (false, false) => format!("{count}, {size}"),
            };
            format!("{what}. {}", free.unwrap_or_default())
        };
        lines.push(self.phone_small_note(text, screen));
        (head, lines)
    }

    /// A line of the dialog that opens a list, with what is chosen.
    fn phone_wanted_line(
        &self,
        list: List,
        wanted: &Wanted,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !list.is_shown(wanted) {
            return None;
        }
        let choices = list.choices(wanted).into_iter();
        let value = choices.filter(|(_, is_on, _)| *is_on).map(|(name, ..)| name).next();
        let words = [t(list.name()).to_owned(), value.unwrap_or_default()];
        let line = self.phone_named_line(("list", list as usize), words, End::Arrow, screen);
        let line = line.on_click(cx.listener(move |app, _, _, cx| app.phone_open_list(list, cx)));
        Some(line.into_any_element())
    }

    /// Whether the app looks after the next episodes.
    fn phone_keep_switch(&self, wanted: &Wanted, screen: &Screen, cx: &mut Context<Self>) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let is_on = wanted.keep;
        let about = self
            .phone_look()
            .weaken(div(), 0.6)
            .text_size(side(13.))
            .line_height(side(18.))
            .child(t!("An episode that you have watched goes away and the next one comes."));
        let name = wanted.keep_name();
        let words = div().flex_1().min_w_0().child(name.clone()).child(about);
        div()
            .id("keep-next")
            .role(Role::Switch)
            .aria_label(name)
            .aria_toggled(if is_on { Toggled::True } else { Toggled::False })
            .flex_none()
            .min_h(side(LINE))
            .px(side(16.))
            .py(side(6.))
            .flex()
            .items_center()
            .gap(side(16.))
            .text_size(side(15.))
            .line_height(side(20.))
            .cursor_pointer()
            .child(words)
            .child(self.phone_switch(is_on, screen))
            .on_click(cx.listener(move |app, _, _, cx| {
                app.phone_change_wanted(|wanted| wanted.keep = !is_on, cx);
            }))
            .into_any_element()
    }

    /// The buttons of the open sheet that are always in view, below its lines.
    pub(super) fn phone_sheet_foot(&self, screen: &Screen, cx: &mut Context<Self>) -> Option<Div> {
        match (&self.phone.sheet, &self.media_dialog) {
            _ if self.plugins.has_dialog() => return None,
            (Some(Sheet::Paper(paper)), _) => return self.phone_paper_foot(paper, screen, cx),
            (None, Some(Dialog::Refresh(_))) => return Some(self.phone_refresh_foot(screen, cx)),
            _ => {}
        }
        let Some(Dialog::Download(wanted)) = &self.media_dialog else {
            return None;
        };
        if self.phone.sheet.is_some() || self.plugins.has_dialog() {
            return None;
        }
        let side = |side: f32| screen.dp(side);
        // Next to each other they have less room for their words.
        let is_beside = !screen.is_upright() && !screen.is_tablet();
        let is_empty = wanted.chosen(wanted.which).is_empty();
        let download = self.phone_wide_button(screen, "start-download", t!("Download"), None, Kind::Main);
        let download = download
            .when(is_empty, |d| d.opacity(0.45))
            .on_click(cx.listener(move |app, _, _, cx| {
                if !is_empty {
                    app.download_wanted(cx);
                }
            }));
        let save = crate::can_download().then(|| {
            let name = if wanted.is_single() {
                t!("Save as a file")
            } else {
                t!("Save as files")
            };
            let save = self.phone_wide_button(screen, "save-files", name, None, Kind::Plain);
            save.on_click(cx.listener(|app, _, window, cx| {
                if let Some(Dialog::Download(wanted)) = app.media_dialog.take() {
                    let titles = wanted.titles;
                    let items = wanted.item.map_or(titles, |item| vec![item]);
                    app.media_action(texts!("Save as files"), items, false, window, cx);
                }
                cx.notify();
            }))
        });
        let buttons = [Some(download), save].into_iter().flatten();
        let buttons = buttons.map(|button| button.px(side(8.)).when(is_beside, |d| d.flex_1().min_w_0()));
        let foot = div().flex_none().px(side(16.)).pt(side(10.)).pb(side(4.)).flex();
        let foot = if is_beside { foot } else { foot.flex_col() };
        Some(foot.gap(side(10.)).children(buttons))
    }

    /// A list of the dialog. It goes back to it when something is chosen.
    pub(super) fn phone_wanted_list(&self, list: List, screen: &Screen, cx: &mut Context<Self>) -> Option<Parts> {
        let Some(Dialog::Download(wanted)) = &self.media_dialog else {
            return None;
        };
        let back = self.phone_sheet_button("sheet-back", t!("Back"), IconName::ArrowLeft, screen);
        let back = back.on_click(cx.listener(|app, _, _, cx| {
            app.phone_close_sheet();
            cx.notify();
        }));
        let head = phone_head(screen, t(list.name()).into(), Some(back), Vec::new());
        let lines = list.choices(wanted).into_iter().enumerate();
        let lines = lines.map(|(n, (name, is_on, change))| {
            let end = if is_on { End::Check } else { End::Nothing };
            let line = self.phone_named_line(("choice", n), [name, String::new()], end, screen);
            line.on_click(cx.listener(move |app, _, _, cx| {
                app.phone.sheet = None;
                app.phone_change_wanted(&change, cx);
            }))
            .into_any_element()
        });
        Some((head, lines.collect()))
    }

    /// Opens a list of the dialog, which comes back the way it is now.
    fn phone_open_list(&mut self, list: List, cx: &mut Context<Self>) {
        self.phone.asked_at = self.phone.list.offset().y;
        self.phone_open_sheet(Sheet::Wanted(list), cx);
    }

    /// Lets a list of the dialog begin at the line that is on, and the dialog where it was before. The programs of a
    /// channel are where they were too, when the user comes back from one of them.
    pub(super) fn phone_place_list(&mut self) {
        if let (Some(Sheet::Day), Some(day)) = (&self.phone.sheet, &self.phone.live.day) {
            return self.phone.list.set_offset(point(px(0.), day.at));
        }
        self.phone_place_paper();
        let Some(Dialog::Download(wanted)) = &self.media_dialog else {
            return;
        };
        match &self.phone.sheet {
            Some(Sheet::Wanted(list)) => {
                if let Some(at) = list.choices(wanted).iter().position(|(_, is_on, _)| *is_on) {
                    self.phone.list.scroll_to_top_of_item(at.saturating_sub(2));
                }
            }
            _ => self.phone.list.set_offset(point(px(0.), self.phone.asked_at)),
        }
    }

    /// Asks what happens to the downloads when the user signs out.
    pub(super) fn phone_sign_out(&self, screen: &Screen, cx: &mut Context<Self>) -> Parts {
        let side = |side: f32| screen.dp(side);
        let [title, stay, _] = Question::SignOutWith.words();
        let title = div()
            .text_size(side(19.))
            .line_height(side(25.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title);
        let texts = self.sign_out_words().into_iter().map(|text| {
            let text = div()
                .mt(side(6.))
                .text_size(side(15.))
                .line_height(side(21.))
                .child(text);
            self.phone_look().weaken(text, 0.72)
        });
        let answer = |id: &'static str, name: &'static str, deletes: bool| {
            let kind = if deletes { Kind::Danger } else { Kind::Plain };
            let button = self.phone_wide_button(screen, id, name, None, kind).px(side(8.));
            button.on_click(cx.listener(move |app, _, window, cx| {
                app.media_dialog = None;
                app.sign_out(deletes, window, cx);
                cx.notify();
            }))
        };
        let [keep, delete] = [("keep-downloads", KEEP, false), ("delete-downloads", DELETE, true)]
            .map(|(id, name, deletes)| answer(id, t(name), deletes));
        let stay = self
            .phone_wide_button(screen, "close-media", stay, None, Kind::Plain)
            .on_click(cx.listener(|app, _, _, cx| {
                app.close_dialog();
                cx.notify();
            }));
        let buttons = div().mt(side(20.)).flex().flex_col().gap(side(10.));
        let question = div()
            .flex_none()
            .px(side(16.))
            .pt(side(10.))
            .child(title)
            .children(texts)
            .child(buttons.child(keep).child(delete).child(stay));
        let head = div().flex_none().child(phone_handle(screen));
        (head, vec![question.into_any_element()])
    }
}

#[cfg(test)]
mod tests {
    use super::{Act, List, Mark, Which, is_video, offered};
    use crate::{
        downloads::{
            Overview, Shown, Wanted, acts,
            tests::{episode, item, store, wanted},
        },
        phone::downloads::buttons,
    };
    use serde_json::json;

    const ALL: [List; 5] = [List::Count, List::Version, List::Quality, List::Sound, List::Subtitle];

    /// Everything that a line of `src/downloads.rs` can do is a button of the line or in the menu behind its dots.
    #[test]
    fn nothing_that_a_download_can_do_is_lost() {
        let dir = tempfile::tempdir().unwrap();
        let film = json!({
            "item": {"Id": "film", "Name": "The Quiet Lighthouse", "Type": "Movie", "MediaType": "Video"},
            "source": {"Id": "film"}, "state": "Done", "file": "file.mkv", "length": 5
        });
        let states = ["Done", "Waiting", "Waiting", "Stopped", "Failed"];
        let episodes = (1..).zip(states).map(|(n, state)| episode(&format!("e{n}"), n, state));
        let show = json!({"item": {"Id": "show", "Name": "Harbor Street", "Type": "Series"}, "keep": 3});
        let list = json!({"item": {"Id": "list", "Name": "Evening", "Type": "Playlist"}, "order": ["film"]});
        let store = store(dir.path(), episodes.chain([film]).collect(), vec![show, list]);
        let mut overview = Overview::of(&store, dir.path());
        overview.marks.insert("e2".into(), Mark::Loading(43.));
        let mut seen = Vec::new();
        for open in [None, Some("show".to_owned()), Some("list".to_owned())] {
            for line in Shown::of(&store, &overview, open)
                .parts
                .iter()
                .flat_map(|part| &part.lines)
            {
                let menu = offered(acts(&store, line.mark, &line.item), &line.item.kind, false, false);
                let (shown, has_menu) = buttons(&line.acts);
                for act in &line.acts {
                    let is_there = shown.contains(act) || (has_menu && menu.contains(act));
                    assert!(is_there, "{act:?} of {}: {shown:?} {menu:?}", line.name);
                }
                seen.extend(line.acts.iter().copied());
            }
        }
        use Act::*;
        let all = [
            Play,
            Open,
            First,
            Stop,
            GoOn,
            Again,
            Remove,
            Quality,
            RemoveDownload,
            RemoveDownloads,
            Update,
        ];
        assert!(all.iter().all(|act| seen.contains(act)), "{seen:?}");
    }

    #[test]
    fn the_menu_has_only_what_works() {
        use Act::*;
        let film = || vec![Quality, RemoveDownload];
        assert_eq!(offered(film(), "Movie", false, false), film());
        assert_eq!(offered(film(), "Movie", true, false), [RemoveDownload]);
        let group = || vec![Open, RemoveDownloads];
        assert_eq!(offered(group(), "Series", true, false), group());
        assert_eq!(
            offered(group(), "Playlist", false, false),
            [Open, Update, RemoveDownloads]
        );
        assert_eq!(offered(group(), "Playlist", false, true), [Update, RemoveDownloads]);
        assert_eq!(offered(group(), "Playlist", true, true), [RemoveDownloads]);
    }

    fn film() -> Wanted {
        let source = |id: &str, height: i32| {
            json!({"Id": id, "Size": 1_000_000_000, "Bitrate": 9_000_000, "MediaStreams": [
                {"Type": "Video", "Index": 0, "Height": height, "Width": height * 16 / 9},
                {"Type": "Audio", "Index": 1, "DisplayTitle": "English"},
                {"Type": "Audio", "Index": 2, "DisplayTitle": "German"},
                {"Type": "Subtitle", "Index": 3, "Codec": "dvdsub"}
            ]})
        };
        let film = item(json!({
            "Id": "x", "Name": "Film", "Type": "Movie", "MediaType": "Video", "RunTimeTicks": 10_000_000_000u64,
            "MediaSources": [source("a", 2160), source("b", 1080)]
        }));
        let mut film = wanted("Movie", vec![film]);
        film.item = film.titles.first().cloned();
        film.choose_version("a".into());
        film
    }

    fn shown(wanted: &Wanted) -> Vec<List> {
        ALL.into_iter().filter(|list| list.is_shown(wanted)).collect()
    }

    #[test]
    fn the_dialog_has_a_line_for_every_list_with_a_choice() {
        let mut film = film();
        assert!(is_video(&film));
        assert_eq!(shown(&film), [List::Version]);
        film.quality = film.qualities()[1];
        assert_eq!(shown(&film), [List::Version, List::Sound, List::Subtitle]);
        let episodes = (1..=5).map(|n| {
            item(json!({
                "Id": n.to_string(), "Type": "Episode", "MediaType": "Video", "RunTimeTicks": 10_000_000_000u64,
                "ParentIndexNumber": 1, "IndexNumber": n,
                "MediaSources": [{"Id": "s", "Size": 1_000_000_000, "Bitrate": 9_000_000,
                    "MediaStreams": [{"Type": "Video"}]}]
            }))
        });
        let show = wanted("Series", episodes.collect());
        assert_eq!(shown(&show), [List::Quality]);
        let songs = vec![item(json!({"Id": "a", "Type": "Audio", "MediaType": "Audio"}))];
        assert!(shown(&wanted("MusicAlbum", songs)).is_empty());
    }

    #[test]
    fn a_list_changes_what_it_says() {
        for list in ALL {
            let mut film = film();
            film.quality = film.qualities()[1];
            film.audio = Some(1);
            film.which = Which::All;
            let choices = list.choices(&film);
            let on = |wanted: &Wanted| list.choices(wanted).iter().position(|(_, is_on, _)| *is_on);
            assert!(choices.len() > 1 && on(&film).is_some(), "{list:?}");
            for (n, (_, _, change)) in choices.iter().enumerate() {
                change(&mut film);
                assert_eq!(on(&film), Some(n), "{list:?}");
            }
            // Who chooses a number wants the next episodes.
            assert_eq!(film.which == Which::Next, list == List::Count);
        }
    }
}
