//! The menu of a title: on a card with a long press, and behind the dots of a row and "More" on its page.

use super::{
    Screen,
    frame::Sheet,
    parts::{End, Entry, Look, sheet_ink, words},
    sheet::phone_handle,
};
use crate::{
    Desktop, Item, UserData,
    tv::{self, Chosen, Shape},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_text::{t, texts};

/// How high the lines of the menu and of its second step are, in dp.
const LINE: f32 = 50.;
const STEP: f32 = 52.;
/// What only somebody needs who takes care of the server. It is one step deeper.
const EDIT: [&str; 6] = [
    "Edit metadata",
    "Edit images",
    "Edit subtitles",
    "Edit lyrics",
    "Identify",
    "Refresh metadata",
];

/// The title that a menu belongs to. The server can send another order while the menu is open.
#[derive(Clone)]
pub(super) struct Subject {
    id: String,
    /// The card, or `None` for the title of the page.
    card: Option<Chosen>,
}

/// How the menu calls an action of `media_actions` or `manage_actions`.
fn name(action: &'static str) -> &'static str {
    match action {
        "Download All" => texts!("Download"),
        "Copy Stream URL" => texts!("Copy stream address"),
        "Media Info" => texts!("Media info"),
        "Instant Mix" => texts!("Instant mix"),
        "Edit metadata" => texts!("Metadata"),
        "Edit images" => texts!("Images"),
        "Edit subtitles" => texts!("Subtitles"),
        "Edit lyrics" => texts!("Lyrics"),
        "Play All" => texts!("Play all"),
        _ => action,
    }
}

/// Whether an action opens another list or another page.
fn opens(action: &str) -> bool {
    EDIT.contains(&action) || matches!(action, "Add to playlist" | "Add to collection" | "Media Info")
}

/// Where the menu has an action.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Place {
    /// One of the buttons in the first line.
    Button,
    Line,
    Edit,
}

pub(super) fn place(action: &str) -> Place {
    match action {
        "Play" | "Play All" | "Download" | "Download All" => Place::Button,
        _ if EDIT.contains(&action) => Place::Edit,
        _ => Place::Line,
    }
}

impl Subject {
    pub(super) fn card(item: &Item, card: Chosen) -> Self {
        Self {
            id: item.id.clone(),
            card: Some(card),
        }
    }
}

/// Whether a title has a page and nothing in a list that could be played or selected.
fn is_plain(item: &Item) -> bool {
    matches!(
        item.kind.as_str(),
        "Photo" | "PhotoAlbum" | "MusicArtist" | "Book" | "Folder"
    )
}

impl Desktop {
    /// Where the title of a menu is now. `None` if it is gone.
    fn phone_place_of(&self, subject: &Subject) -> Option<Option<(usize, usize)>> {
        match &subject.card {
            Some(card) => card.find(&self.content.rows).map(Some),
            None => self.place_of(&subject.id, None),
        }
    }

    /// Opens the menu of a card, or of the title of the page.
    pub(super) fn phone_open_menu(&mut self, at: Option<(usize, usize)>, cx: &mut Context<Self>) {
        let Some(item) = self.media_item(at) else { return };
        let subject = Subject {
            id: item.id.clone(),
            card: at.map(|at| Chosen::new(item, at)),
        };
        self.phone_open_sheet(Sheet::Menu(subject), cx);
    }

    /// Closes the menu when its title is gone, and the lists of a title when another page is open.
    pub(super) fn phone_follow_title(&mut self) {
        let is_over = match &self.phone.sheet {
            Some(Sheet::Menu(subject) | Sheet::Edit(subject)) => self.phone_place_of(subject).is_none(),
            Some(Sheet::Tracks(_, id) | Sheet::Facts(_, id)) => self.tv_opened().is_none_or(|item| item.id != *id),
            _ => false,
        };
        if is_over {
            self.phone.sheet = None;
        }
    }

    /// An action of the menu. The sheet closes, unless the action opens the next one.
    fn phone_action(&self, subject: &Subject, action: &'static str, icon: IconName) -> Entry {
        let subject = subject.clone();
        let entry = Entry::new(icon, t(name(action)), move |app: &mut Self, window, cx| {
            let at = app.phone_place_of(&subject);
            app.phone.sheet = None;
            if let Some(at) = at {
                app.run_action(action, at, window, cx);
            }
        });
        entry.end(if opens(action) { End::Arrow } else { End::Nothing })
    }

    /// Everything that the menu of this title has, each with its place.
    pub(super) fn phone_menu_actions(&self, item: &Item, is_page: bool) -> Vec<(&'static str, IconName)> {
        let is_chosen = self.selected_items.iter().any(|chosen| chosen.id == item.id);
        let mut actions = Self::media_actions(item, is_chosen, is_page || is_plain(item));
        if item.kind == "Audio" {
            // A tap on the song does it.
            actions.retain(|(action, _)| *action != "Play all from here");
        }
        if item.media_type == "Audio" || item.kind == "MusicAlbum" {
            // Only films, shows, seasons and episodes can be selected.
            actions.retain(|(action, _)| !matches!(*action, "Select" | "Deselect"));
        }
        if matches!(item.kind.as_str(), "MusicAlbum" | "MusicArtist" | "Audio") {
            actions.push(("Instant Mix", IconName::ListMusic));
        }
        let mut actions = self.available(item, actions);
        actions.retain(|(action, _)| *action != "Download" || !self.phone_is_taken(item));
        actions.extend(self.manage_actions(std::slice::from_ref(item), !is_page));
        // "Collection" comes after "Playlist", and what is gone afterwards comes last.
        let order = |action: &str| match action {
            "Play all from here" | "Instant Mix" => 0,
            "Add to playlist" => 1,
            "Add to collection" => 2,
            "Select" | "Deselect" => 3,
            "Media Info" => 4,
            "Copy Stream URL" => 5,
            "Remove from collection" => 7,
            "Delete" => 8,
            _ => 6,
        };
        actions.sort_by_key(|(action, _)| order(action));
        actions
    }

    /// The buttons of the first line: play, the two marks and the download.
    fn phone_menu_buttons(&self, subject: &Subject, item: &Item, screen: &Screen, cx: &mut Context<Self>) -> Div {
        let side = |side: f32| screen.dp(side);
        let is_page = subject.card.is_none();
        let actions = self.phone_menu_actions(item, is_page).into_iter();
        let actions = actions.filter(|(action, _)| place(action) == Place::Button);
        let (play, others): (Vec<_>, Vec<_>) = actions.partition(|(action, _)| action.starts_with("Play"));
        let action = |(action, icon)| (self.phone_action(subject, action, icon), false);
        let mark = |is_favorite: bool, is_on: bool, icon: IconName, name: &'static str| {
            let id = item.id.clone();
            let entry = Entry::new(icon, name, move |app: &mut Self, _, cx| {
                app.phone.sheet = None;
                app.change_flag(id.clone(), is_favorite, !is_on, cx);
            });
            (entry, is_on)
        };
        let UserData { is_favorite, .. } = item.user_data;
        let name = if item.media_type == "Audio" {
            t!("Played")
        } else {
            t!("Watched")
        };
        let watched = tv::has_mark(item).then(|| mark(false, tv::is_played(item), IconName::Check, name));
        let marks = watched
            .into_iter()
            .chain([mark(true, is_favorite, IconName::Heart, t!("Favorite"))]);
        let buttons = play.into_iter().map(action).chain(marks);
        let buttons: Vec<_> = buttons.chain(others.into_iter().map(action)).collect();
        let bright = self.phone_bright();
        let buttons = buttons.into_iter().enumerate().map(|(n, (entry, is_on))| {
            let run = entry.run;
            let icon = Icon::new(entry.icon).size(side(24.));
            let state = if is_on { Toggled::True } else { Toggled::False };
            div()
                .id(("quick", n))
                .role(Role::Button)
                .aria_label(entry.name.clone())
                .aria_toggled(state)
                .flex_1()
                .h(side(64.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(side(6.))
                .cursor_pointer()
                .when(is_on, |d| d.text_color(bright))
                .child(icon)
                .child(
                    words(side(12.), 1.35)
                        .when(!is_on, |d| self.phone_look().weaken(d, 0.72))
                        .child(entry.name),
                )
                .on_click(cx.listener(move |app, _, window, cx| {
                    run(app, window, cx);
                    cx.notify();
                }))
        });
        div().flex().px(side(4.)).pb(side(4.)).children(buttons)
    }

    /// The lines of the menu.
    pub(super) fn phone_menu_lines(&self, subject: &Subject, item: &Item) -> Vec<Entry> {
        let is_page = subject.card.is_none();
        let actions = self.phone_menu_actions(item, is_page).into_iter();
        let (edit, lines): (Vec<_>, Vec<_>) = actions
            .filter(|(action, _)| place(action) != Place::Button)
            .partition(|(action, _)| place(action) == Place::Edit);
        let mut entries: Vec<_> = self.phone_download_entry(item).into_iter().collect();
        let show = item.series_id.clone().filter(|id| !id.is_empty() && *id != item.id);
        let is_open = |id: &String| matches!(&self.page, crate::browse::Page::Details(open) if open == id);
        if let Some(show) = show.filter(|id| !is_open(id)) {
            entries.push(Entry::new(
                IconName::Tv,
                t!("Go to the show"),
                move |app: &mut Self, _, cx| {
                    app.phone.sheet = None;
                    app.open(show.clone(), cx);
                },
            ));
        }
        if item.kind == "Season" && !is_page {
            let id = item.id.clone();
            entries.push(Entry::new(
                IconName::Layers,
                t!("Open season"),
                move |app: &mut Self, _, cx| {
                    app.phone.sheet = None;
                    app.open(id.clone(), cx);
                },
            ));
        }
        if item.kind == "Audio" {
            let links = self
                .music_links(item)
                .into_iter()
                .filter(|(_, id, _)| self.can_open(id));
            entries.extend(links.map(|(icon, id, name)| {
                Entry::new(icon, t!("Go to %{name}", name = name), move |app: &mut Self, _, cx| {
                    app.phone.sheet = None;
                    app.open(id.clone(), cx);
                })
            }));
        }
        entries.extend(self.phone_playlist_lines(subject, item));
        let mut edit = (!edit.is_empty()).then(|| {
            let subject = subject.clone();
            let entry = Entry::new(IconName::Pencil, t!("Edit"), move |app: &mut Self, _, cx| {
                app.phone_open_sheet(Sheet::Edit(subject.clone()), cx);
            });
            entry.end(End::Arrow)
        });
        for (action, icon) in lines {
            if matches!(action, "Remove from collection" | "Delete") {
                entries.extend(edit.take());
            }
            entries.push(self.phone_action(subject, action, icon));
        }
        entries.extend(edit);
        if is_page {
            entries.extend(self.phone_page_lines(item));
        }
        entries
    }

    /// What only the page of a title has in its menu: the buttons of plugins, and the settings of the page.
    fn phone_page_lines(&self, item: &Item) -> Vec<Entry> {
        // A plugin gets the whole title, which a list does not have.
        let item = self.content.item.as_ref().filter(|open| open.id == item.id);
        let plugins = item.into_iter().flat_map(|item| self.plugins.buttons("details", item));
        let plugins = plugins.map(|(id, name)| {
            Entry::new(IconName::Puzzle, name.to_owned(), move |app: &mut Self, _, _| {
                app.phone.sheet = None;
                if let Some(item) = &app.content.item {
                    app.plugins.press_button(id, item);
                }
            })
        });
        let settings = Entry::new(IconName::Settings, t!("Settings"), |app: &mut Self, _, cx| {
            app.phone.sheet = None;
            app.section = crate::SettingsSection::Details;
            app.go(crate::browse::Page::Settings, cx);
        });
        plugins.chain([settings]).collect()
    }

    /// What can be done with an entry of the open playlist.
    fn phone_playlist_lines(&self, subject: &Subject, item: &Item) -> Vec<Entry> {
        let playlist = self.content.item.as_ref();
        let playlist = playlist.filter(|open| open.kind == "Playlist" && !self.is_away());
        let at = self.phone_place_of(subject).flatten();
        let Some((entry, at)) = playlist.and(item.playlist_item_id.as_ref()).zip(at) else {
            return Vec::new();
        };
        let last = self.content.rows[at.0].1.len() - 1;
        let moves = [
            (t!("Move up"), -1, IconName::ArrowUp, at.1 > 0),
            (t!("Move down"), 1, IconName::ArrowDown, at.1 < last),
            (t!("Remove from playlist"), 0, IconName::Close, true),
        ];
        let moves = moves.into_iter().filter(|(.., is_possible)| *is_possible);
        let moves = moves.map(|(name, direction, icon, _)| {
            let entry = entry.clone();
            Entry::new(icon, name, move |app: &mut Self, _, cx| {
                // After a move the menu stays open for the next one.
                if direction == 0 {
                    app.phone.sheet = None;
                }
                app.phone_step_entry(&entry, direction, cx);
            })
        });
        moves.collect()
    }

    /// The menu with the title above it, or its second step. `None` if the title is gone.
    pub(super) fn phone_menu(
        &self,
        subject: &Subject,
        is_edit: bool,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<(Div, Vec<AnyElement>)> {
        let item = self.media_item(self.phone_place_of(subject)?)?;
        let [title, second] = tv::caption(item, None, false);
        if is_edit {
            let back = self.phone_back_to(Sheet::Menu(subject.clone()), screen, cx);
            let number = tv::episode_number(item);
            let title = match number {
                Some(number) => format!("{title}, {number}"),
                None => title,
            };
            let title = t!("Edit %{title}", title = title);
            let head = super::sheet::phone_head(screen, title.into(), Some(back), Vec::new());
            let actions = self.phone_menu_actions(item, subject.card.is_none()).into_iter();
            let actions = actions.filter(|(action, _)| place(action) == Place::Edit);
            let mut actions: Vec<_> = actions.collect();
            actions.sort_by_key(|(action, _)| EDIT.iter().position(|other| other == action));
            let lines = actions.into_iter().enumerate().map(|(n, (action, icon))| {
                let entry = self.phone_action(subject, action, icon);
                self.phone_entry(screen, ("edit", n), entry, [STEP, 15.], cx)
                    .into_any_element()
            });
            return Some((head, lines.collect()));
        }
        let side = |side: f32| screen.dp(side);
        let shape = Shape::of(
            std::slice::from_ref(item),
            item.kind == "Episode" || item.media_type == "Video",
        );
        let [width, height] = match shape {
            Shape::Wide => [64., 36.],
            _ => [40., 40.],
        };
        let shape = if shape == Shape::Wide { shape } else { Shape::Square };
        let image = self.phone_art(item, shape, side(width), 0., window);
        let area = [width, height].map(side);
        let picture = self.phone_frame_of(image, tv::icon(item), area, look, screen);
        let names = div()
            .flex_1()
            .min_w_0()
            .child(words(side(16.), 1.35).font_weight(FontWeight::SEMIBOLD).child(title))
            .children(
                (!second.is_empty()).then(|| self.phone_look().weaken(words(side(13.), 1.35), 0.6).child(second)),
            );
        let headline = div().flex().items_center().gap(side(12.)).px(side(16.));
        let headline = headline.pt(side(4.)).pb(side(8.)).child(picture).child(names);
        let head = div()
            .flex_none()
            .child(phone_handle(screen))
            .child(headline)
            .child(self.phone_menu_buttons(subject, item, screen, cx))
            .child(self.phone_rule(screen, sheet_ink().opacity(0.1)));
        let lines = self.phone_menu_lines(subject, item).into_iter().enumerate();
        let lines = lines.map(|(n, entry)| {
            self.phone_entry(screen, ("line", n), entry, [LINE, 15.], cx)
                .into_any_element()
        });
        Some((head, lines.collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::{Desktop, EDIT, Item, Place, name, opens, place};
    use serde_json::json;

    /// What `manage_actions` has for an administrator.
    const MANAGE: [&str; 9] = [
        "Add to collection",
        "Remove from collection",
        "Identify",
        "Edit metadata",
        "Edit images",
        "Refresh metadata",
        "Edit subtitles",
        "Edit lyrics",
        "Delete",
    ];

    #[test]
    fn the_first_line_has_room_for_its_buttons() {
        for kind in [
            "Movie",
            "Episode",
            "Series",
            "Season",
            "Playlist",
            "Audio",
            "MusicAlbum",
            "Video",
        ] {
            let item: Item = serde_json::from_value(json!({"Type": kind})).unwrap();
            let actions = Desktop::media_actions(&item, false, false);
            let actions = actions.into_iter().map(|(action, _)| action).chain(MANAGE);
            let (buttons, others): (Vec<_>, Vec<_>) = actions.partition(|action| place(action) == Place::Button);
            // The two marks stand between them.
            assert!(
                buttons.len() <= 2 && buttons[0].starts_with("Play"),
                "{kind}: {buttons:?}"
            );
            // Nothing of the desktop is lost, and no name is there twice in one list.
            for list in [Place::Line, Place::Edit] {
                let mut names: Vec<_> = others
                    .iter()
                    .filter(|action| place(action) == list)
                    .map(|action| name(action))
                    .collect();
                let count = names.len();
                names.sort_unstable();
                names.dedup();
                assert_eq!(names.len(), count, "{kind}");
            }
        }
    }

    #[test]
    fn what_is_for_the_server_is_one_step_deeper() {
        let edit: Vec<_> = MANAGE
            .into_iter()
            .filter(|action| place(action) == Place::Edit)
            .collect();
        assert_eq!(edit.len(), EDIT.len());
        assert_eq!(place("Delete"), Place::Line);
        assert!(opens("Media Info") && opens("Identify") && !opens("Delete") && !opens("Play"));
    }
}
