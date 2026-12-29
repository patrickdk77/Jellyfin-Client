//! The menu of a card. It opens when the user holds OK, and has what the desktop offers on a card.
use super::{
    card::is_played,
    list::{Line, apart},
    *,
};

/// How long OK has to be down, and how often the app looks at that.
const HOLD: Duration = Duration::from_millis(500);
const PART: Duration = Duration::from_millis(100);

/// A card. The server can send another order while its menu is open, and a playlist can have a title twice.
#[derive(Clone)]
pub(crate) struct Chosen {
    id: String,
    entry: Option<String>,
    at: (usize, usize),
}

impl Chosen {
    pub(crate) fn new(item: &Item, at: (usize, usize)) -> Self {
        Self {
            id: item.id.clone(),
            entry: item.playlist_item_id.clone(),
            at,
        }
    }

    /// Where the card is now. `None` if it is gone.
    pub(crate) fn find(&self, rows: &[(String, Vec<Item>)]) -> Option<(usize, usize)> {
        let is_it = |item: &Item| item.id == self.id && item.playlist_item_id == self.entry;
        let find = |row: usize| Some((row, media::find_again(&rows.get(row)?.1, self.at.1, is_it)?));
        find(self.at.0).or_else(|| (0..rows.len()).find_map(find))
    }
}

/// OK is down on a card.
pub(super) struct Hold {
    key: String,
    card: Chosen,
    _timer: Task<()>,
}

impl Desktop {
    /// The selected card, if it has a menu.
    fn tv_card_here(&self) -> Option<Chosen> {
        let is_over = self.tv.menu.is_some() || self.tv.list.is_some();
        if self.tv_plays() || is_over || !self.tv_selects(Spot::Cards) {
            return None;
        }
        let at = match self.tv_form()? {
            Form::Grid => (0, self.tv.place.at.checked_sub(self.offset)?),
            Form::Rows | Form::Title | Form::Search => {
                let shelves = self.tv_shelves();
                let row = self.tv.place.row;
                let shelf = shelves.get(row)?;
                (shelf.index, shelf.start + self.tv_card(&shelves, row).0)
            }
            Form::Guide => (0, self.tv.place.at.checked_sub(self.offset)?),
            Form::Settings | Form::Downloads | Form::SignIn | Form::Edit => return None,
        };
        // While titles are selected, every card leads to what can be done with them.
        let is_selecting = !self.selected_items.is_empty();
        let has_menu = |item: &&Item| is_selecting || Self::has_card_menu(item) || item.kind == "TvChannel";
        let item = self.media_item(Some(at)).filter(has_menu)?;
        Some(Chosen::new(item, at))
    }

    /// Whether OK waits on a card. The card opens when the user lets go of the key, and its menu if that takes longer.
    /// `pressed` is the name of the key.
    pub(crate) fn tv_holds(&mut self, key: &str, pressed: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.tv.hold.as_ref().is_some_and(|hold| hold.key == pressed) {
            // The system repeats the key.
            return true;
        }
        self.tv.hold = None;
        if key != "enter" || self.tv.is_late(key) {
            return false;
        }
        let Some(card) = self.tv_card_here() else {
            return false;
        };
        // Nobody would hear that the key is up.
        if window.focused(cx).is_none() {
            self.focus.focus(window, cx);
        }
        let timer = cx.spawn(async move |this, cx| {
            // A slow box can stand still for longer than that, and the app reads only afterwards that the key is up. So
            // a part that took too long does not count.
            let mut left = HOLD;
            while !left.is_zero() {
                let start = Instant::now();
                cx.background_executor().timer(PART).await;
                if start.elapsed() < PART * 2 {
                    left -= PART;
                }
            }
            let _ = this.update(cx, |app, cx| {
                if let Some(card) = app.tv.hold.take().and_then(|hold| app.tv_still_on(&hold.card)) {
                    let channel = app.media_item(Some(card.at)).filter(|item| item.kind == "TvChannel");
                    if !app.selected_items.is_empty() {
                        app.tv_open_list(Kind::Selection, cx);
                    } else if let Some(channel) = channel.cloned() {
                        app.tv_open_channel(channel, cx);
                    } else {
                        app.tv.chosen = Some(card);
                        app.tv_open_list(Kind::Card, cx);
                    }
                    cx.notify();
                }
            });
        });
        self.tv.hold = Some(Hold {
            key: pressed.to_owned(),
            card,
            _timer: timer,
        });
        true
    }

    /// The selected card if it is the one on which the user has pressed OK.
    fn tv_still_on(&self, card: &Chosen) -> Option<Chosen> {
        self.tv_card_here().filter(|here| here.id == card.id)
    }

    /// The user has let go of a key.
    pub(super) fn tv_let_go(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let hold = self.tv.hold.take_if(|hold| hold.key == key);
        if hold.is_some_and(|hold| self.tv_still_on(&hold.card).is_some()) {
            self.tv_key("enter", window, cx);
            cx.notify();
        }
    }

    /// Where the card is whose menu is open.
    pub(super) fn tv_chosen(&self) -> Option<(usize, usize)> {
        self.tv.chosen.as_ref()?.find(&self.content.rows)
    }

    pub(super) fn tv_card_name(&self) -> String {
        let item = self.media_item(Some(self.tv_chosen().unwrap_or((usize::MAX, 0))));
        item.map(|item| item.name.clone()).unwrap_or_default()
    }

    /// The lines of the menu. There are none if the title is gone.
    pub(super) fn tv_card_lines(&self) -> Vec<Line> {
        let at = self.tv_chosen();
        let Some((at, item)) = at.and_then(|at| Some((at, self.media_item(Some(at))?))) else {
            return Vec::new();
        };
        if item.kind == "Audio" {
            return self.tv_song_lines(at, item);
        }
        let action = |(name, icon): (&'static str, IconName)| Line {
            icon: Some(icon),
            ..Line::new(t(name), move |app, window, cx| {
                let at = app.tv_chosen();
                app.tv.list = None;
                if at.is_some() {
                    app.run_action(name, at, window, cx);
                }
                if name == "Select" {
                    // Another OK would take the mark away.
                    app.tv_note_move();
                }
            })
        };
        let actions = self.available(item, Self::media_actions(item, false, false));
        let actions = self.tv_title_actions(item, actions).into_iter();
        let (playing, others): (Vec<_>, Vec<_>) = actions.partition(|(name, _)| name.starts_with("Play"));
        let manage = self.manage_actions(std::slice::from_ref(item), true).into_iter();
        let inside = manage.filter(|(name, _)| *name == "Remove from collection").map(action);

        let mark = |is_favorite: bool, is_on: bool, icon: IconName, names: [&str; 2]| {
            let id = item.id.clone();
            Line {
                icon: Some(icon),
                ..Line::new(names[usize::from(is_on)], move |app, _, cx| {
                    app.tv.list = None;
                    app.change_flag(id.clone(), is_favorite, !is_on, cx);
                })
            }
        };
        let is_favorite = item.user_data.is_favorite;
        let favorite = [t!("Add to favorites"), t!("Remove from favorites")];
        let watched = [t!("Mark watched"), t!("Mark unwatched")];
        let marks = title::has_mark(item).then(|| mark(false, is_played(item), IconName::Check, watched));
        let marks = marks
            .into_iter()
            .chain([mark(true, is_favorite, IconName::Heart, favorite)]);

        let mut lines: Vec<_> = playing.into_iter().map(action).collect();
        lines.extend(apart(self.tv_entry_lines(at, item).into_iter().chain(inside)));
        lines.extend(apart(marks));
        lines.extend(apart(others.into_iter().map(action)));
        lines.extend(self.tv_change_lines(item));
        lines
    }

    /// What can be done with an entry of the open playlist.
    pub(super) fn tv_entry_lines(&self, (row, n): (usize, usize), item: &Item) -> Vec<Line> {
        let playlist = self.content.item.as_ref();
        let playlist = playlist.filter(|open| open.kind == "Playlist" && !self.is_away());
        let Some((playlist, entry)) = playlist.zip(item.playlist_item_id.as_ref()) else {
            return Vec::new();
        };
        let last = self.content.rows[row].1.len() - 1;
        let line = |name: &str, direction: isize, icon| {
            let (playlist, entry) = (playlist.id.clone(), entry.clone());
            Line {
                icon: Some(icon),
                ..Line::new(name, move |app, _, cx| {
                    let at = app.tv_chosen();
                    if direction == 0 {
                        app.tv.list = None;
                        app.tv_note_move();
                    }
                    // After a move the menu stays open for the next one.
                    if let Some(at) = at {
                        app.change_playlist(&playlist, &entry, at, direction, cx);
                    }
                })
            }
        };
        let up = (n > 0).then(|| line(t!("Move up"), -1, IconName::ArrowUp));
        let down = (n < last).then(|| line(t!("Move down"), 1, IconName::ArrowDown));
        let remove = line(t!("Remove from playlist"), 0, IconName::Close);
        up.into_iter().chain(down).chain([remove]).collect()
    }

    /// Closes the menu when its title is gone.
    pub(super) fn tv_follow_card(&mut self) {
        let is_open = self
            .tv
            .list
            .as_ref()
            .is_some_and(|list| matches!(list.kind, Kind::Card | Kind::Edit));
        if is_open && self.tv.chosen.is_some() && self.tv_chosen().is_none() {
            self.tv.list = None;
            self.tv_note_move();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Chosen, Item};
    use serde_json::json;

    fn items(entries: &[(&str, &str)]) -> Vec<Item> {
        let item = |(id, entry): &(&str, &str)| json!({"Id": id, "PlaylistItemId": entry});
        let items = entries.iter().map(item);
        items.map(|item| serde_json::from_value(item).unwrap()).collect()
    }

    #[test]
    fn the_menu_stays_with_its_card() {
        let film = Chosen {
            id: "film".into(),
            entry: Some("3".into()),
            at: (1, 2),
        };
        let row = |entries: &[(&str, &str)]| ("Row".to_owned(), items(entries));
        // The film is there twice, and another title has come before it.
        let rows = [
            row(&[]),
            row(&[("film", "1"), ("new", "4"), ("other", "2"), ("film", "3")]),
        ];
        assert_eq!(film.find(&rows), Some((1, 3)));
        // Another row has come above.
        let rows = [row(&[]), row(&[("other", "2")]), row(&[("film", "3")])];
        assert_eq!(film.find(&rows), Some((2, 0)));
        assert_eq!(film.find(&[row(&[("film", "1")])]), None);
    }
}
