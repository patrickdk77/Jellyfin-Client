use super::{card::Shape, home::Shelf, *};
use gpui_kit::component::input::Input;

/// These have wide pictures.
pub(crate) const WIDE: [&str; 4] = ["Episodes", "Videos", "Channels", "Programs"];
/// From the top of the screen to the title of the first row.
const TOP: f32 = 196.;
/// Between two short rows that stand next to each other.
const BESIDE: f32 = 72.;
/// A row gets more titles when the selection comes at least this close to its end.
const AHEAD: usize = 20;
/// The size of the field.
const WIDTH: f32 = 1200.;
const HEIGHT: f32 = 92.;
const HINT: &str = texts!("Search movies, shows, music");

/// Puts a row next to the one before if both are complete there.
fn stand_beside(shelves: &mut [Shelf], width: f32) {
    let mut end = f32::INFINITY;
    for n in 0..shelves.len() {
        let own = shelves[n].width();
        let left = end + BESIDE;
        let is_same = n > 0 && shelves[n - 1].shape == shelves[n].shape;
        let is_beside = is_same && left + own <= width;
        shelves[n].beside = is_beside.then_some(left);
        end = if is_beside { left + own } else { own };
    }
}

/// The titles that came after this first part of a row. Others can have come or gone since then.
fn after(old: &[Item], part: &[Item]) -> Vec<Item> {
    let place = |new: &Item| old.iter().position(|item| item.id == new.id);
    let from = part.iter().rev().find_map(place).map_or(old.len(), |last| last + 1);
    let is_new = |item: &&Item| !part.iter().any(|other| other.id == item.id);
    old[from..].iter().filter(is_new).cloned().collect()
}

/// Whether the server can have more titles for a row that has this many. After its last answer the row is whole.
fn goes_on(titles: usize, is_whole: bool) -> bool {
    !is_whole && titles >= browse::results_size()
}

/// Whether a row that the user has scrolled has less than two more screens. A row that fits on the screen cannot be
/// scrolled. `end` is how far a row can be scrolled, and `at` how far it is.
fn ends_soon(width: Pixels, end: Pixels, at: Pixels) -> bool {
    let is_scrolled = at > px(0.) || end <= px(0.);
    width > px(0.) && is_scrolled && end - at < width * 2.
}

impl Desktop {
    pub(super) fn tv_result_shelves(&self) -> Vec<Shelf> {
        let rows = self.content.rows.iter().enumerate();
        let mut shelves: Vec<_> = rows
            .filter(|(_, (_, items))| !items.is_empty())
            .map(|(index, (name, items))| Shelf {
                title: Some(known(name)),
                ..Shelf::new(index, items.len(), Shape::of(items, WIDE.contains(&name.as_str())))
            })
            .collect();
        stand_beside(&mut shelves, self.tv.screen.0 - LEFT - RIGHT);
        shelves
    }

    /// Whether the rows belong to another word. They stay until the first answer for this one.
    pub(crate) fn tv_has_old_results(&self) -> bool {
        matches!(&self.page, Page::Search(term) if self.tv.place.results.as_ref() != Some(term))
    }

    /// Whether only some of the rows for the word are here.
    pub(crate) fn tv_lacks_results(&self) -> bool {
        let is_part = matches!(self.page, Page::Search(_)) && !self.tv.is_complete && !self.tv_has_old_results();
        is_part && self.content.rows.iter().any(|(_, titles)| !titles.is_empty())
    }

    /// The first answer for another word replaces all rows. The selection leaves them, because nobody has seen the new
    /// titles yet. For the same word the server sends the first part of every row again, and the other parts stay.
    pub(super) fn tv_take_results(&mut self, content: &mut Content) {
        let is_favorites = self.page == Page::Favorites && phone::is_phone();
        let term = match &self.page {
            Page::Search(term) => term.clone(),
            _ if is_favorites => String::new(),
            _ => return,
        };
        if self.tv_has_old_results() {
            let place = &mut self.tv.place;
            place.results = Some(term);
            place.cards.clear();
            place.row = 0;
            self.shelves.clear();
            self.scroll = Default::default();
            if place.spot == Spot::Cards {
                place.spot = Spot::Field;
                self.tv.moved_at = Some(Instant::now());
            }
            return;
        }
        for (name, titles) in &mut content.rows {
            let old = self.content.rows.iter().find(|(other, _)| other == name);
            if let Some((_, old)) = old.filter(|_| titles.len() == browse::results_size()) {
                let after = after(old, titles).into_iter();
                titles.extend(after.filter(|item| !is_favorites || item.user_data.is_favorite));
            }
        }
    }

    /// The row whose selected title is close to its end.
    fn tv_ending_row(&self) -> Option<usize> {
        let shelves = self.tv_shelves();
        let row = self.tv.place.row;
        let shelf = shelves.get(row).filter(|_| self.tv.place.spot == Spot::Cards)?;
        // A small interface has more titles on a screen.
        let ahead = AHEAD.max(2 * shelf.fitting(self.tv_left(), self.tv.screen.0));
        (self.tv_card(&shelves, row).0 + ahead >= shelf.len).then_some(shelf.index)
    }

    /// Loads the next titles of a row when the user comes close to its end. The server sends them in parts.
    pub(crate) fn tv_more_results(&mut self, cx: &mut Context<Self>) {
        let is_done = (self.tv.is_complete && !self.tv_has_old_results()) || self.tv.has_failed;
        // An open photo or book lies over the page.
        let is_free = self.tv.part.is_none() && !self.is_covered();
        let is_part = |row: &usize| {
            let (name, titles) = &self.content.rows[*row];
            goes_on(titles.len(), self.tv.whole.contains(name))
        };
        let row = if is_tv() {
            self.tv_ending_row().filter(is_part)
        } else {
            let mut parts = (0..self.content.rows.len()).filter(is_part);
            let ends = |row: &ScrollHandle| ends_soon(row.bounds().size.width, row.max_offset().x, -row.offset().x);
            parts.find(|row| self.shelves.get(*row).is_some_and(ends))
        };
        let term = match &self.page {
            Page::Search(term) => Some(term.clone()),
            Page::Favorites => None,
            _ => return,
        };
        let Some(row) = row else { return };
        let (name, titles) = &self.content.rows[row];
        let (name, start) = (name.clone(), titles.len());
        let Some(client) = self.loader().filter(|_| is_done && is_free) else {
            return;
        };
        let asked = Instant::now();
        let task = cx.background_spawn(async move {
            let titles = match term {
                Some(term) => browse::results(&client, &term, &name, start),
                None => browse::favorites(&client, &name, start),
            };
            (titles, name)
        });
        self.tv.part = Some(cx.spawn(async move |this, cx| {
            let (titles, name) = task.await;
            let _ = this.update(cx, |app, cx| {
                app.tv.part = None;
                let row = app.content.rows.iter_mut().find(|(other, _)| *other == name);
                match (titles, row) {
                    (Ok(mut titles), Some((_, row))) => {
                        let is_last = titles.len() < browse::results_size();
                        titles.retain(|title| !row.iter().any(|other| other.id == title.id));
                        if is_last || titles.is_empty() {
                            app.tv.whole.push(name);
                        }
                        app.live.keep_marks(&mut titles, asked);
                        row.extend(titles);
                    }
                    (titles, _) => {
                        app.tv.whole.push(name);
                        if let Err(e) = titles {
                            app.notice = e.to_string();
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    /// Opens the keyboard on the page that was just opened.
    pub(crate) fn tv_start_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tv.menu = None;
        self.tv.place.spot = Spot::Field;
        self.tv_type(&self.search.clone(), window, cx);
    }

    pub(super) fn tv_field_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.tv.is_late(key) {
            return;
        }
        match key {
            "enter" => self.tv_start_search(window, cx),
            "left" => self.tv_open_menu(),
            "up" => self.tv_leave(false, window, cx),
            "down" if self.tv_shelves().is_empty() => self.tv_leave(true, window, cx),
            "down" => self.tv.place.spot = Spot::Cards,
            _ => {}
        }
    }

    /// The button of the keyboard that goes on leads to the results, if they are here. After an error it asks again.
    pub(super) fn tv_typed_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.focus.focus(window, cx);
        let is_same = self.tv.place.results.as_deref() == Some(self.search.read(cx).value().trim());
        let is_done = self.tv.is_complete || self.tv.has_failed;
        if self.tv.has_failed {
            self.refresh(cx);
        }
        if is_same && is_done && !self.tv_shelves().is_empty() {
            self.tv.place.spot = Spot::Cards;
            self.tv.place.row = 0;
        }
        true
    }

    pub(super) fn tv_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Page::Search(term) = &self.page else { return div() };
        let term = term.clone();
        let is_typing = Focusable::focus_handle(self.search.read(cx), cx).is_focused(window);
        if self.tv.has_failed && self.tv_has_old_results() {
            self.tv.place.spot = Spot::Field;
        }
        self.tv_more_results(cx);
        let rows = self.tv_rows(TOP, window, cx);
        let text = if term.is_empty() || !rows.is_empty() {
            String::new()
        } else if self.tv.has_failed {
            t(NOT_LOADED).into()
        } else if self.tv.is_complete && !self.tv_has_old_results() {
            t!("Nothing found for \"%{term}\"", term = term)
        } else {
            t!("Searching").into()
        };
        let width = WIDTH.min(self.tv.screen.0 - LEFT - self.tv_head_end());
        let text = div()
            .absolute()
            .left(u(LEFT))
            .top(u(TOP + 40.))
            .w(u(width))
            .truncate()
            .text_size(u(32.))
            .line_height(u(44.))
            .text_color(self.tv.paint.dim(0.6))
            .child(text);
        let value = self.search.read(cx).value();
        let is_selected = self.tv_selects(Spot::Field);
        let key = key((&value, is_selected, is_typing));
        let field = self.tv_part(
            ("field", 0),
            if is_typing { 0 } else { key },
            (width, HEIGHT),
            cx,
            || move |app, _, cx| app.tv_draw_field(is_selected, is_typing, cx),
        );
        div()
            .size_full()
            .child(div().absolute().left(u(LEFT)).top(u(54.)).child(field))
            .child(text)
            .children(rows)
    }

    fn tv_draw_field(&self, is_selected: bool, is_typing: bool, cx: &mut Context<Self>) -> AnyElement {
        const LOOK: &str = "#searchPage page libraryPage > searchFields > searchFieldsInner flex align-items-center justify-content-center focuscontainer-x > inputContainer flex-grow > <input searchfields-txtSearch emby-input";
        let paint = &self.tv.paint;
        let line = div()
            .size_full()
            .rounded(u(46.))
            .px(u(36.))
            .gap(u(24.))
            .flex()
            .items_center()
            .text_size(u(36.))
            .line_height(u(50.))
            .bg(paint.dim(0.1));
        let line = calm(self.styles.look(line, LOOK).rounded(u(46.)), paint);
        let field = self.search.read(cx);
        let value = field.value();
        let text = div().flex_1().min_w_0();
        let text = if is_typing {
            let field = Input::new(&self.search)
                .appearance(false)
                .px_0()
                .h(u(70.))
                .text_size(u(36.));
            text.child(field.line_height(u(50.)).text_color(paint.on_fill))
        } else if value.is_empty() {
            text.truncate().opacity(0.6).child(t(HINT))
        } else {
            text.truncate().child(value)
        };
        button(line, paint, is_selected || is_typing)
            .font_weight(FontWeight::MEDIUM)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, window, cx| {
                    app.tv_start_search(window, cx);
                    cx.notify();
                }),
            )
            .child(Icon::new(IconName::Search).size(u(40.)))
            .child(text)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Item, Shape, Shelf, after, browse, ends_soon, goes_on, px, stand_beside};
    use serde_json::json;

    #[test]
    fn short_rows_stand_next_to_each_other() {
        let shelves = |sizes: &[(usize, Shape)]| {
            let shelf = |(n, (len, shape)): (usize, &(usize, Shape))| Shelf::new(n, *len, *shape);
            let mut shelves: Vec<_> = sizes.iter().enumerate().map(shelf).collect();
            stand_beside(&mut shelves, 1988.);
            shelves.iter().map(|shelf| shelf.beside).collect::<Vec<_>>()
        };
        let (poster, wide) = (Shape::Poster, Shape::Wide);
        // Three posters are 728 wide.
        assert_eq!(
            shelves(&[(3, poster), (1, poster), (3, wide)]),
            [None, Some(800.), None]
        );
        assert_eq!(
            shelves(&[(3, poster), (1, poster), (2, poster)]),
            [None, Some(800.), Some(1096.)]
        );
        assert_eq!(
            shelves(&[(7, poster), (1, poster), (1, poster)]),
            [None, None, Some(296.)]
        );
        assert_eq!(shelves(&[(500, poster), (1, poster)]), [None, None]);
    }

    #[test]
    fn a_row_loads_more_before_its_end_is_on_the_screen() {
        let ends = |width, end, at| ends_soon(px(width), px(end), px(at));
        assert!(ends(1000., 2100., 101.) && ends(1000., 2100., 2100.));
        assert!(!ends(1000., 2100., 100.));
        // Nobody has scrolled it, so the first titles are enough. They are not if all of them fit on the screen.
        assert!(!ends(1000., 900., 0.) && ends(1000., 0., 0.));
        // The row was not on the screen yet.
        assert!(!ends(0., 0., 0.));
    }

    #[test]
    fn a_row_loads_all_titles_that_the_server_has() {
        let first = browse::results_size();
        assert!(goes_on(first, false) && goes_on(600, false) && goes_on(3000, false));
        assert!(!goes_on(first - 1, false) && !goes_on(3000, true));
    }

    #[test]
    fn a_row_of_results_goes_on_after_its_new_first_part() {
        let item = |n: usize| -> Item { serde_json::from_value(json!({"Id": n.to_string()})).unwrap() };
        let old: Vec<_> = (0..120).map(item).collect();
        let joined = |part: &mut dyn Iterator<Item = usize>| -> Vec<usize> {
            let part: Vec<_> = part.map(item).collect();
            let rest = after(&old, &part);
            part.iter().chain(&rest).map(|item| item.id.parse().unwrap()).collect()
        };
        let all: Vec<_> = (0..120).collect();
        assert_eq!(joined(&mut (0..60)), all);
        // One has come, or two are gone, or the last one of the first part is new.
        assert_eq!(joined(&mut [900].into_iter().chain(0..59)), [&[900], &all[..]].concat());
        assert_eq!(joined(&mut (1..30).chain(31..62)), [&all[1..30], &all[31..]].concat());
        assert_eq!(
            joined(&mut (0..59).chain([900])),
            [&all[..59], &[900], &all[59..]].concat()
        );
        // Nothing of the old row is there any more.
        assert_eq!(joined(&mut (200..260)), (200..260).collect::<Vec<_>>());
    }
}
