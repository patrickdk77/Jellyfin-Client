use super::{
    card::{Cards, Row, Seat, Shape},
    *,
};
use jfc_core::api::ItemsQuery;
use std::collections::HashSet;

pub(super) const TOP: f32 = 236.;
pub(super) const TAB: &str =
    "skinHeader > headerTabs sectionTabs > emby-tabs > emby-tabs-slider > <button emby-tab-button emby-button";
pub(super) const OPEN_TAB: &str = "skinHeader > headerTabs sectionTabs > emby-tabs > emby-tabs-slider > <button emby-tab-button emby-button emby-tab-button-active";
/// Without tabs and buttons.
const HIGH_TOP: f32 = 150.;
/// Room for the ring around the cards at the left and upper side.
pub(super) const RING: f32 = 16.;
/// The space beside the name of a small button, between two of them, and before the ones that are apart.
pub(super) const CHIP: [f32; 3] = [28., 14., 34.];
pub(crate) const LETTERS: &str = "#ABCDEFGHIJKLMNOPQRSTUVWXYZ";
/// How many titles stay in memory, and how far the selection can go beyond them before others replace them.
const KEPT: usize = 600;
const AHEAD: usize = 60;

/// How the titles are laid out.
struct Grid {
    cards: Cards,
    top: f32,
    columns: usize,
    /// From one row to the next.
    step: f32,
    /// How many rows are complete on the screen.
    rows: usize,
    total: usize,
    width: f32,
    /// One title in a row, with its description.
    is_list: bool,
    /// One song in a line.
    are_songs: bool,
    /// Where the first title of a row starts.
    left: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Chip {
    Tab(usize),
    Sort,
    Filter,
    Play,
    /// The ones above the guide: all channels, the favorite ones, a kind of programs, the time, the other pages.
    Everything,
    Favorites,
    Kind(usize),
    Day,
    Live,
    /// The planned recordings, and the ones of series.
    Timers(bool),
}

pub(super) fn sort_name(sort: usize) -> &'static str {
    match browse::SORTS[sort].0 {
        "Title" => t!("Name"),
        name => t(name),
    }
}

fn letter_of(item: &Item) -> char {
    if item.kind == "Audio" {
        return Some(songs::first_letter(item))
            .filter(|letter| *letter != '~')
            .unwrap_or('#');
    }
    let name = item.sort_name.as_ref().unwrap_or(&item.name);
    let first = name.chars().next().unwrap_or('#').to_ascii_uppercase();
    if first.is_ascii_uppercase() { first } else { '#' }
}

/// The filter that comes from the card that has opened the list is part of its name, and not one of the user.
pub(crate) fn is_filtered(options: &browse::LibraryOptions) -> bool {
    let mut facets = options.facets.iter().enumerate();
    options.filter > 0 || facets.any(|(n, value)| !value.is_empty() && options.opened != Some(n))
}

pub(crate) fn clear_filters(options: &mut browse::LibraryOptions) {
    options.filter = 0;
    for (n, value) in options.facets.iter_mut().enumerate() {
        if options.opened != Some(n) {
            value.clear();
        }
    }
}

/// How many titles a list has, and the place of the selected one once the first ones have left the screen.
fn count(at: usize, total: usize, has_moved: bool) -> String {
    if has_moved {
        t!(
            "%{number} of %{count}",
            number = grouped(at + 1),
            count = grouped(total)
        )
    } else {
        grouped(total)
    }
}

/// Where a key leads in a grid.
#[derive(Debug, PartialEq)]
pub(super) enum Step {
    To(usize),
    Menu,
    Letters,
    Above,
    Below,
    Nowhere,
}

/// A key that is held moves faster and faster, and stops at the first and the last row.
pub(super) fn step(key: &str, at: usize, columns: usize, total: usize, repeats: usize) -> Step {
    let rows = (1 + repeats / 8).min(6);
    let last = total.saturating_sub(1);
    let (row, column) = (at / columns, at % columns);
    match key {
        "left" if column == 0 => Step::Menu,
        "left" => Step::To(at - 1),
        "right" if column + 1 == columns || at == last => Step::Letters,
        "right" => Step::To(at + 1),
        "up" if row > 0 => Step::To(row.saturating_sub(rows) * columns + column),
        "down" if row < last / columns => Step::To((at + rows * columns).min(last)),
        "up" if repeats == 0 => Step::Above,
        "down" if repeats == 0 => Step::Below,
        _ => Step::Nowhere,
    }
}

/// Puts a part of a list where it belongs, and returns where the list starts then. A part that does not touch what is
/// there replaces it.
fn join(old: Vec<Item>, start: usize, part: Vec<Item>, part_start: usize) -> (Vec<Item>, usize) {
    let end = start + old.len();
    let part_end = part_start + part.len();
    if old.is_empty() || part_start > end || part_end < start {
        return (part, part_start);
    }
    let mut old = old.into_iter();
    let mut items: Vec<_> = old.by_ref().take(part_start.saturating_sub(start)).collect();
    let replaced = part_end.saturating_sub(start.max(part_start));
    items.extend(part);
    items.extend(old.skip(replaced));
    (items, start.min(part_start))
}

/// Drops what is far away from the selection.
fn trim(items: &mut Vec<Item>, start: &mut usize, at: usize) {
    if items.len() <= KEPT {
        return;
    }
    let from = at.saturating_sub(*start + KEPT / 2).min(items.len() - KEPT);
    items.truncate(from + KEPT);
    items.drain(..from);
    *start += from;
}

/// Where the part of a list starts that comes next around the selection. `ahead` is how far the list has to go on
/// below it.
fn next_start(here: Range<usize>, total: usize, at: usize, size: usize, ahead: usize) -> Option<usize> {
    if at + AHEAD < here.start || at >= here.end + AHEAD {
        Some(at.saturating_sub(size / 2))
    } else if at + ahead >= here.end && here.end < total {
        Some(here.end)
    } else if at < here.start + AHEAD && here.start > 0 {
        Some(here.start.saturating_sub(size))
    } else {
        None
    }
}

/// The titles of a long list that are here, and the selected place.
struct Titles {
    items: Vec<Item>,
    start: usize,
    total: usize,
    at: usize,
}

impl Titles {
    /// Adds a part. The titles that are here stay where they are, also when the server has others by now.
    fn add(&mut self, mut part: Vec<Item>, part_start: usize, total: usize) {
        let end = self.start + self.items.len();
        let is_here = (self.start..end).contains(&self.at);
        if !self.items.is_empty() && part_start <= end && part_start + part.len() >= self.start {
            let is_before = part_start < self.start;
            if is_before {
                part.truncate(self.start - part_start);
            } else {
                part.drain(..part.len().min(end - part_start));
            }
            let known: HashSet<_> = self.items.iter().map(|item| &item.id).collect();
            part.retain(|item| !known.contains(&item.id));
            match (is_before, part.is_empty()) {
                (true, true) if self.at >= self.start => return,
                // The server has nothing for the selected card.
                (true, true) => self.start = part_start,
                (true, false) => {
                    self.start -= part.len();
                    part.append(&mut self.items);
                    (self.items, self.total) = (part, total);
                }
                // The server can count more titles than it has.
                (false, true) => self.total = end,
                (false, false) => {
                    self.items.append(&mut part);
                    self.total = total;
                }
            }
        } else if is_here {
            return;
        } else if part.is_empty() && part_start > 0 {
            // The list has got shorter, and the titles for its new end come next.
            self.total = total.min(part_start);
            self.at = self.at.min(self.total.saturating_sub(1));
            return;
        } else {
            (self.items, self.start, self.total) = (part, part_start, total);
        }
        trim(&mut self.items, &mut self.start, self.at);
        self.total = self.total.max(self.start + self.items.len());
        self.at = self.at.min(self.total.saturating_sub(1));
    }
}

/// What a page needs besides its usual answer to stay as it is.
pub(crate) enum Rest {
    /// The episodes of the open season.
    Season { series: String, season: String },
    /// The selected title. It is in another part of the list when titles before it have come or gone.
    Title { id: String, at: usize, total: usize },
}

impl Rest {
    /// Adds it to the answer and returns where the titles start.
    pub(crate) fn load(
        self,
        client: &Client,
        page: &Page,
        ui: &Ui,
        start: usize,
        content: &mut Content,
        is_open: impl Fn() -> bool,
    ) -> jfc_core::api::Result<usize> {
        let (id, at, total) = match self {
            Self::Title { id, at, total } => (id, at, total),
            Self::Season { series, season } => {
                match browse::season_episodes(client, &series, &season) {
                    Ok(episodes) => content.season = Some((season, episodes)),
                    // The season is gone, and the page opens another one.
                    Err(jfc_core::api::Error::NotFound) => {}
                    // The old ones stay. No row has this name, so the page is only asked for again.
                    Err(_) => content.lose(&season, false),
                }
                return Ok(start);
            }
        };
        let (come, gone) = (content.total.saturating_sub(total), total.saturating_sub(content.total));
        let Some((_, items)) = content.rows.first_mut() else {
            return Ok(start);
        };
        let has = |items: &[Item]| items.iter().any(|item| item.id == id);
        if has(items) {
            return Ok(start);
        }
        if come + gone == 0 {
            // The favorite channels come first, or the ones that were watched last.
            if matches!(page, Page::Guide(_) | Page::LiveTv) && start > 0 {
                let first = page.load(client, 0, ui, |_| is_open())?;
                if let Some((_, first)) = first.rows.into_iter().next().filter(|(_, first)| has(first)) {
                    *items = first;
                    return Ok(0);
                }
            }
            return Ok(start);
        }
        let from = start.saturating_sub(gone);
        let mut titles = Titles {
            items: if from < start {
                Vec::new()
            } else {
                std::mem::take(items)
            },
            start: from,
            total: content.total,
            at: at + come,
        };
        while !has(&titles.items) && titles.items.len() < KEPT && is_open() {
            let (len, end) = (titles.items.len(), titles.start + titles.items.len());
            if end > at + come {
                break;
            }
            let part = page.load(client, end, ui, |_| is_open())?;
            let part_items = part.rows.into_iter().next().map(|(_, items)| items);
            titles.add(part_items.unwrap_or_default(), end, part.total);
            if titles.items.len() == len {
                break;
            }
        }
        (*items, content.total) = (titles.items, titles.total);
        Ok(titles.start)
    }
}

impl Desktop {
    pub(super) fn tv_chips(&self) -> Vec<Chip> {
        let Page::Library(_, _, options) = &self.page else {
            return self.tv_live_chips();
        };
        let mut chips: Vec<_> = (0..options.tabs().len()).map(Chip::Tab).collect();
        let is_playable =
            options.kind != "books" && !matches!(options.tab(), "Suggestions" | "Upcoming" | "Genres" | "Studios");
        if is_playable {
            chips.extend([Chip::Sort, Chip::Filter]);
            if self.tv_has_cards() && options.tab() != "Collections" {
                chips.push(Chip::Play);
            }
        }
        chips
    }

    /// The places of the titles in a grid that are here.
    fn tv_here(&self) -> Range<usize> {
        let len = self.content.rows.first().map_or(0, |(_, items)| items.len());
        self.offset..self.offset + len
    }

    pub(crate) fn tv_total(&self) -> usize {
        self.content.total.max(self.tv_here().end)
    }

    fn tv_grid(&self, window: &Window) -> Grid {
        let (screen, bottom) = self.tv_size(window);
        if self.tv_has_song_lines() {
            const TOP: f32 = 222.;
            let left = LEFT - songs::INSET;
            return Grid {
                cards: songs::COVER,
                top: TOP,
                columns: 1,
                step: songs::HEIGHT,
                rows: ((bottom - TOP) / songs::HEIGHT + 0.05).max(1.) as usize,
                total: self.tv_total(),
                // The letters are at the right side.
                width: songs::IN_LIBRARY.min(screen - left - 146.),
                is_list: false,
                are_songs: true,
                left,
            };
        }
        let items = self.content.rows.first().map_or(&[][..], |(_, items)| items);
        let tab = match &self.page {
            Page::Library(_, _, options) => options.tab(),
            _ => "",
        };
        let shape = match (items.is_empty(), tab) {
            _ if matches!(self.page, Page::Extras(..) | Page::LiveTv | Page::Timers(_)) => Shape::Wide,
            _ if self.content.albums.is_some() => Shape::Square,
            (true, "Genres" | "Albums" | "Album artists" | "Artists" | "Songs") => Shape::Square,
            _ => Shape::of(items, matches!(tab, "Studios" | "Episodes")),
        };
        let is_list = matches!(&self.page, Page::Library(_, _, options) if options.list);
        let is_list = is_list || matches!(self.page, Page::Timers(_));
        let (best, gap) = if shape == Shape::Wide { (380., 28.) } else { (212., 26.) };
        let area = screen - LEFT - 104.;
        let columns = ((area + gap) / (best + gap)).round().max(1.);
        let (columns, width, below) = if is_list {
            (1., detail::picture(shape), detail::BELOW)
        } else {
            (columns, ((area + gap) / columns - gap).floor(), 107.)
        };
        let step = shape.height(width) + below;
        let top = if self.tv_chips().is_empty() { HIGH_TOP } else { TOP };
        Grid {
            cards: Cards {
                shape,
                width,
                gap,
                text: if is_list { 0. } else { 24. },
                shift: 0.,
                is_season: false,
                second: Default::default(),
            },
            columns: columns as usize,
            step,
            top,
            rows: ((bottom - top) / step + 0.05).max(1.) as usize,
            total: self.tv_total(),
            width: if is_list { area } else { columns * (width + gap) - gap },
            is_list,
            are_songs: false,
            left: LEFT,
        }
    }

    /// The letters jump, so they need a list in the order of the names.
    pub(crate) fn tv_has_letters(&self) -> bool {
        let Page::Library(_, _, options) = &self.page else {
            return false;
        };
        options.sort == 0
            // The names of photos come from the camera.
            && self.content.albums.is_none()
            && !matches!(options.tab(), "Suggestions" | "Upcoming" | "Episodes")
            && self.tv_total() > 0
    }

    pub(crate) fn tv_item(&self, at: usize) -> Option<&Item> {
        self.content.rows.first()?.1.get(at.checked_sub(self.offset)?)
    }

    fn tv_letter(&self) -> Option<char> {
        self.tv_letter_at(self.tv.place.at)
    }

    pub(crate) fn tv_letter_at(&self, at: usize) -> Option<char> {
        self.tv_item(at).map(letter_of)
    }

    pub(super) fn tv_enter_chips(&mut self) -> bool {
        let chips = self.tv_chips();
        if chips.is_empty() {
            return false;
        }
        let open = match &self.page {
            Page::Library(_, _, options) => chips.iter().position(|chip| *chip == Chip::Tab(options.tab)),
            Page::Timers(is_series) => chips.iter().position(|chip| *chip == Chip::Timers(*is_series)),
            _ => None,
        };
        let chip = self.tv.place.chip.or(open).unwrap_or(0).min(chips.len() - 1);
        self.tv.place.spot = Spot::Chips;
        self.tv_select_chip(chip);
        true
    }

    pub(super) fn tv_select_chip(&mut self, chip: usize) {
        self.tv.place.chip = Some(chip);
        self.tv.chips.scroll_to_item(chip);
    }

    fn tv_leave_chips(&mut self) {
        if self.tv_has_cards() {
            self.tv.place.spot = Spot::Cards;
        }
    }

    pub(super) fn tv_chips_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let chips = self.tv_chips();
        let at = self.tv.place.chip.unwrap_or(0).min(chips.len().saturating_sub(1));
        match key {
            "left" if at == 0 => self.tv_open_menu(),
            "left" => self.tv_select_chip(at - 1),
            "right" if at + 1 < chips.len() => self.tv_select_chip(at + 1),
            "right" if self.tv_has_letters() => self.tv_enter_letters(),
            "down" => self.tv_leave_chips(),
            "up" => self.tv_leave(false, window, cx),
            "enter" => {
                if let Some(chip) = chips.get(at) {
                    self.tv_press_chip(*chip, window, cx);
                }
            }
            _ => {}
        }
    }

    fn tv_press_chip(&mut self, chip: Chip, window: &mut Window, cx: &mut Context<Self>) {
        match chip {
            Chip::Tab(tab) => {
                let Page::Library(_, _, options) = &mut self.page else {
                    return;
                };
                *options = browse::LibraryOptions {
                    kind: std::mem::take(&mut options.kind),
                    tab,
                    ..Default::default()
                };
                self.tv.facets = None;
                self.offset = 0;
                self.tv_reload(cx);
            }
            Chip::Sort => self.tv_open_list(Kind::Sort, cx),
            Chip::Filter => self.tv_open_list(Kind::Filter, cx),
            Chip::Play => {
                let label = if self.content.albums.is_some() {
                    "Slideshow"
                } else {
                    "Play library"
                };
                if let Some(first) = self.content.rows.first().and_then(|row| row.1.first()).cloned() {
                    self.media_action(label, vec![first], false, window, cx);
                }
            }
            _ => self.tv_press_live_chip(chip, cx),
        }
    }

    /// Loads the page again and leaves the selection on the chip.
    pub(super) fn tv_reload(&mut self, cx: &mut Context<Self>) {
        let chip = self.tv.place.chip;
        self.reload(cx);
        self.tv.place.spot = Spot::Chips;
        self.tv.place.chip = chip;
    }

    /// Changes the sorting or a filter.
    pub(super) fn tv_change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut browse::LibraryOptions)) {
        let chip = self.tv.place.chip;
        self.change_view(cx, change);
        self.tv.place.spot = Spot::Chips;
        self.tv.place.chip = chip;
        if self.tv.list.is_some() && self.tv.facets.is_none() {
            self.load_filters(cx, |app, facets| app.tv.facets = Some(facets));
        }
    }

    pub(super) fn tv_grid_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let grid = self.tv_grid(window);
        let repeats = self.tv.repeats(key);
        let at = self.tv.place.at;
        if key == "enter" {
            if self.tv_item(at).is_some() {
                self.tv_open_card(0, at - self.offset, window, cx);
            }
            return;
        }
        let next = match self.tv_wall(window) {
            Some(wall) => wall.step(key, at, repeats),
            None => step(key, at, grid.columns, grid.total, repeats),
        };
        match next {
            Step::To(at) => self.tv.place.at = at,
            Step::Menu => self.tv_open_menu(),
            Step::Letters if self.tv_has_letters() => self.tv_enter_letters(),
            Step::Above if self.tv_enter_chips() => {}
            Step::Above => self.tv_leave(false, window, cx),
            Step::Below => self.tv_leave(true, window, cx),
            _ => {}
        }
        if self.tv.place.at != at {
            self.tv_show_row(&grid);
            self.tv_fill(cx);
            if repeats > 2 && matches!(key, "up" | "down") && self.tv_has_letters() {
                self.tv_flash_letter(cx);
            }
        }
    }

    /// The selected row is the last complete one on the screen, so the page moves below the selection.
    fn tv_show_row(&mut self, grid: &Grid) {
        let top = self.tv_first_row(grid);
        self.tv.grid.scroll_to_item_strict(top, ScrollStrategy::Top);
    }

    fn tv_first_row(&self, grid: &Grid) -> usize {
        (self.tv.place.at / grid.columns).saturating_sub(grid.rows - 1)
    }

    fn tv_flash_letter(&mut self, cx: &mut Context<Self>) {
        let known = self.tv.letter.as_ref().map(|(letter, _)| *letter);
        let Some(letter) = self.tv_letter().or(known) else {
            return;
        };
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(700)).await;
            let _ = this.update(cx, |app, cx| {
                app.tv.letter = None;
                cx.notify();
            });
        });
        self.tv.letter = Some((letter, task));
    }

    fn tv_enter_letters(&mut self) {
        let letter = self.tv_letter().unwrap_or('#');
        self.tv.place.letter = LETTERS.find(letter).unwrap_or(0);
        self.tv.place.spot = Spot::Letters;
    }

    pub(super) fn tv_letters_key(&mut self, key: &str, _: &mut Window, cx: &mut Context<Self>) {
        let at = self.tv.place.letter;
        match key {
            "left" => self.tv.place.spot = Spot::Cards,
            "up" if at == 0 => {
                let chips = self.tv_chips().len();
                if chips > 0 {
                    self.tv.place.spot = Spot::Chips;
                    self.tv_select_chip(chips - 1);
                }
            }
            "up" => self.tv.place.letter -= 1,
            "down" => self.tv.place.letter = (at + 1).min(LETTERS.len() - 1),
            "enter" => self.tv_jump(at, cx),
            _ => {}
        }
    }

    pub(crate) fn tv_jump_to(&mut self, letter: char, cx: &mut Context<Self>) {
        self.tv_jump(LETTERS.find(letter).unwrap_or(0), cx);
    }

    /// Selects the first title with this letter, or the next one if there is none.
    fn tv_jump(&mut self, letter: usize, cx: &mut Context<Self>) {
        let (Page::Library(id, _, options), Some(client)) = (&self.page, self.client.clone()) else {
            return;
        };
        let is_descending = options.descending;
        // In the reversed order a letter comes after all the ones that follow it.
        let limit = LETTERS.chars().nth(letter + usize::from(is_descending));
        let mut query = options.query(id, 0);
        query.limit = Some(0);
        query.name_less_than = limit.map(String::from);
        let path = options.path();
        let total = self.tv_total();
        let is_start = if is_descending { limit.is_none() } else { letter == 0 };
        let are_songs = options.tab() == "Songs";
        let task = cx.background_spawn(async move {
            if is_start {
                return Ok(0);
            }
            if let Some(limit) = limit.filter(|_| are_songs) {
                let song = |start| {
                    let query = ItemsQuery {
                        start,
                        limit: Some(1),
                        name_less_than: None,
                        ..query.clone()
                    };
                    Ok(client.page(path, &query)?.items.into_iter().next())
                };
                return songs::count_before(total, limit, is_descending, song);
            }
            let before = client.page(path, &query)?.total_record_count as usize;
            jfc_core::api::Result::Ok(if is_descending {
                total - before.min(total)
            } else {
                before
            })
        });
        self.stop_loading();
        self.tv.ahead.clear();
        self.tv.part = Some(cx.spawn(async move |this, cx| {
            let at = task.await;
            let _ = this.update(cx, |app, cx| {
                app.tv.part = None;
                app.tv.near = 0..0;
                match at {
                    Ok(at) => {
                        // The user can have left the letters meanwhile.
                        if app.tv_form().is_none() || app.tv.place.spot == Spot::Letters {
                            app.stop_loading();
                            app.tv.place.at = at.min(app.tv_total().saturating_sub(1));
                            app.tv.place.spot = Spot::Cards;
                            app.lines.jump(Some(app.tv.place.at));
                        }
                        app.tv_fill(cx);
                    }
                    Err(e) => {
                        app.lines.press(None);
                        app.notice = e.to_string();
                    }
                }
                cx.notify();
            });
        }));
    }

    /// The other lists always come as a whole.
    fn tv_has_parts(&self) -> bool {
        match self.page {
            Page::Library(..) | Page::Favorites | Page::LiveTv | Page::Recordings => true,
            Page::Guide(_) => !self.tv_guide_has_kinds(),
            _ => false,
        }
    }

    /// Whether the page is a long list, and `Place::at` the selected title in it.
    pub(crate) fn tv_is_long(&self) -> bool {
        matches!(self.tv_form(), Some(Form::Grid | Form::Guide))
    }

    /// Whether the page is one list whose parts join. On a desktop and a phone only the long ones are, and `at` is the
    /// first title in the window.
    pub(crate) fn is_grid(&self) -> bool {
        match (self.tv_form(), &self.page) {
            (Some(_), _) => self.tv_is_long(),
            (None, Page::Library(_, _, options)) => !matches!(options.tab(), "Suggestions" | "Upcoming"),
            (None, Page::LiveTv | Page::Guide(_) | Page::Recordings) => phone::is_phone(),
            (None, page) => *page == Page::Favorites && !phone::is_phone(),
        }
    }

    /// Where the server starts when the page is loaded again. The part around the selection is the one that matters.
    pub(crate) fn tv_start(&self) -> Option<usize> {
        if !self.is_grid() {
            return self.tv_form().map(|_| 0);
        }
        let is_shown = self.tv_has_parts() && !self.content.rows.is_empty();
        let part = self.tv.place.at.saturating_sub(self.part_size() / 2).max(self.offset);
        // Without its titles a page starts at the top, where the selection is.
        Some(if is_shown { part } else { 0 })
    }

    /// What a refresh has to ask for besides the page, so that the page can stay as it is.
    pub(crate) fn tv_rest(&self) -> Option<Rest> {
        if self.is_grid() && self.tv_has_parts() {
            return Some(Rest::Title {
                id: self.tv_item(self.tv.place.at)?.id.clone(),
                at: self.tv.place.at,
                total: self.tv_total(),
            });
        }
        if self.tv_form()? != Form::Title {
            return None;
        }
        let series = self.tv_opened().filter(|item| item.kind == "Series")?.id.clone();
        let season = self.tv.place.shown.clone()?;
        Some(Rest::Season { series, season })
    }

    /// The place of the selected title in a grid.
    pub(crate) fn tv_at(&self) -> usize {
        self.tv.place.at
    }

    pub(crate) fn tv_move_to(&mut self, at: usize) {
        self.tv.place.at = at;
    }

    /// Whether the user has gone on from this place to one that the answer does not have.
    pub(crate) fn tv_has_left(&self, content: &Content, start: usize, at: usize) -> bool {
        let is_list = self.is_grid() && self.tv_has_parts();
        let items = content.rows.first().map_or(&[][..], |(_, items)| items);
        let now = self.tv.place.at;
        let selected = self.tv_item(now).map(|item| &item.id);
        let is_there = (start..start + items.len()).contains(&now);
        is_list && now != at && !is_there && !items.iter().any(|item| Some(&item.id) == selected)
    }

    pub(crate) fn tv_selected_id(&self) -> Option<String> {
        let item = match self.tv_form()? {
            Form::Grid | Form::Guide => self.tv_item(self.tv.place.at),
            _ if self.tv.place.spot == Spot::Cards => self.tv_selected(),
            _ => None,
        };
        item.map(|item| item.id.clone())
    }

    /// After the viewer the photo that was `shown` last is the selected one, and not the one that has opened it.
    pub(crate) fn tv_select_photo(&mut self, shown: &[Item], index: usize, window: &Window, cx: &mut Context<Self>) {
        if self.tv_form().is_none() || self.tv.place.spot != Spot::Cards {
            return;
        }
        if self.is_grid() {
            let items = self.content.rows.first().map_or(&[][..], |(_, items)| items);
            if let Some(at) = place_of_shown(items, self.offset, self.tv.place.at, shown, index) {
                self.tv.place.at = at.min(self.tv_total().saturating_sub(1));
                self.tv_show_row(&self.tv_grid(window));
                self.tv_fill(cx);
            }
            return;
        }
        let (shelves, row) = (self.tv_shelves(), self.tv.place.row);
        // On the page of an album the lines are parts of one list.
        let own = shelves.get(row).map(|shelf| shelf.index);
        let mut lines = shelves.iter().enumerate().filter(|(_, shelf)| Some(shelf.index) == own);
        let is_shown = |item: &Item| item.id == shown[index].id;
        let found = lines.find_map(|(n, shelf)| Some((n, shelf.items(&self.content).iter().position(is_shown)?)));
        if let Some((row, at)) = found {
            self.tv.place.row = row;
            self.tv.place.cards.resize(shelves.len(), (0, 0));
            self.tv.place.cards[row].0 = at;
        }
    }

    /// Something was selected that the user has not gone to.
    pub(crate) fn tv_note_move(&mut self) {
        self.tv.moved_at = Some(Instant::now());
    }

    /// Whether a part of the page is still on its way.
    pub(crate) fn tv_is_asking(&self) -> bool {
        self.tv.part.is_some() || self.tv.season.as_ref().is_some_and(|season| !season.is_here)
    }

    /// Takes what the server has sent for the page. In a grid that is only a part of the list. `from` says where the
    /// part starts and when the server was asked for it.
    pub(crate) fn tv_take(&mut self, mut content: Content, from: (usize, Instant), is_complete: bool) -> Content {
        let (start, asked) = from;
        self.tv.is_complete |= is_complete;
        self.tv.near = 0..0;
        self.live.keep_marks(content.titles(), asked);
        if !self.tv.is_complete && self.tv_has_old_results() && content.titles().next().is_none() {
            // The next kind can have something.
            return std::mem::take(&mut self.content);
        }
        self.tv_take_results(&mut content);
        if self.content.item.is_none() && is_tv() {
            // From here on the form of the page is certain.
            self.tv.known = content.item.clone().or(self.tv.known.take());
        }
        if matches!(self.page, Page::Extras(..)) && !has_browser() {
            for (_, items) in &mut content.rows {
                items.retain(|item| item.kind != "RemoteTrailer");
            }
        }
        match self.tv_form() {
            None if self.is_grid() => self.tv_take_programs(&mut content),
            None => return content,
            Some(Form::Settings | Form::Downloads | Form::SignIn) => return content,
            Some(Form::Edit) => return self.tv_take_edit(content),
            Some(form @ (Form::Rows | Form::Title | Form::Search)) => {
                if form == Form::Title {
                    self.tv_fill_title(&mut content);
                }
                let old = self.tv_shelves();
                let before = std::mem::replace(&mut self.content, content);
                self.tv_keep_rows(&old, &before);
                return std::mem::take(&mut self.content);
            }
            Some(Form::Grid) => self.tv_take_timers(&mut content),
            Some(Form::Guide) => self.tv_take_programs(&mut content),
        }
        // The titles of the last part can leave the list now.
        self.forget_part(true);
        let selected = self.tv_item(self.tv.place.at).map(|item| item.id.clone());
        let is_same = self.tv_total() == content.total.max(start) && self.tv_has_same(&content, start);
        let old = self.content.rows.first_mut().map(|(_, items)| std::mem::take(items));
        let has_parts = self.tv_has_parts();
        let Some((_, items)) = content.rows.first_mut() else {
            return content;
        };
        let part = std::mem::take(items);
        let moved = part.iter().position(|item| Some(&item.id) == selected.as_ref());
        let at = moved.map_or(self.tv.place.at, |moved| start + moved);
        // At another place the order is another one too, also where the two parts do not meet.
        let is_same = is_same && at == self.tv.place.at;
        self.tv.place.at = at;
        (*items, self.offset) = join(old.filter(|_| is_same).unwrap_or_default(), self.offset, part, start);
        if has_parts {
            trim(items, &mut self.offset, self.tv.place.at);
        }
        let total = content.total.max(self.offset + items.len());
        self.tv.place.at = self.tv.place.at.min(total.saturating_sub(1));
        content
    }

    /// Whether the titles are still in the same order.
    fn tv_has_same(&self, content: &Content, start: usize) -> bool {
        let items = content.rows.iter().take(1).flat_map(|(_, items)| items).enumerate();
        let mut known = items.filter_map(|(n, item)| Some((item, self.tv_item(start + n)?)));
        known.all(|(new, old)| new.id == old.id)
    }

    /// Loads the titles around the selection that are not here.
    pub(crate) fn tv_fill(&mut self, cx: &mut Context<Self>) {
        if self.tv_lacks_titles() {
            self.forget_part(self.tv_item(self.tv.place.at).is_none());
        }
        self.load_part(cx);
    }

    /// Whether titles are missing on the screen or close to it.
    pub(crate) fn tv_lacks_titles(&self) -> bool {
        if matches!(self.page, Page::Images(_)) {
            return self.tv_next_images().is_some();
        }
        let (here, at) = (self.tv_here(), self.tv.place.at);
        // `near` has two screens.
        let close = AHEAD.max(self.tv.near.len() / 2);
        (at + close >= here.end && here.end < self.tv_total()) || (at < here.start + close && here.start > 0)
    }

    /// Where the part starts that comes next around the selection.
    pub(crate) fn tv_next_start(&self) -> Option<usize> {
        if matches!(self.page, Page::Images(_)) {
            return self.tv_next_images();
        }
        if !self.is_grid() {
            return None;
        }
        let (at, size) = (self.tv.place.at, self.part_size());
        // A small interface has more titles on a screen.
        let ahead = size.max(self.tv.near.end.saturating_sub(at));
        next_start(self.tv_here(), self.tv_total(), at, size, ahead)
    }

    /// Adds a part to the titles that are here.
    pub(crate) fn tv_join(&mut self, part: Content, start: usize) {
        self.tv.near = 0..0;
        if matches!(self.page, Page::Images(_)) {
            return self.tv_join_images(part, start);
        }
        let Some((_, items)) = self.content.rows.first_mut() else {
            return;
        };
        let mut titles = Titles {
            items: std::mem::take(items),
            start: self.offset,
            total: self.content.total,
            at: self.tv.place.at,
        };
        let part_items = part.rows.into_iter().next().map(|(_, items)| items);
        titles.add(part_items.unwrap_or_default(), start, part.total);
        (*items, self.offset) = (titles.items, titles.start);
        (self.content.total, self.tv.place.at) = (titles.total, titles.at);
    }

    pub(super) fn tv_library(&mut self, form: Form, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let is_empty = self.tv_is_empty();
        if is_empty && self.tv.place.spot == Spot::Cards {
            self.tv_enter_chips();
        }
        let paint = self.tv.paint;
        let (screen, bottom) = self.tv_size(window);
        let (name, count) = match &self.page {
            Page::Library(_, name, options) => {
                let parts = [name, &options.facets[0], &options.facets[4]];
                let opened = |n: usize| options.opened == Some(if n == 1 { 0 } else { 4 });
                let parts = parts.into_iter().enumerate();
                let parts = parts.filter(|(n, part)| !part.is_empty() && (*n == 0 || opened(*n)));
                let name = parts.map(|(_, part)| part.as_str()).collect::<Vec<_>>().join(", ");
                (name, self.tv_total())
            }
            Page::Playlists => (t!("Playlists").into(), self.tv_total()),
            Page::Extras(_, group) => (browse::row_title(group), self.tv_total()),
            Page::LiveTv => (t!("Channels").into(), self.tv_total()),
            Page::Recordings => (t!("Recordings").into(), self.tv_total()),
            Page::Timers(false) => (t!("Schedule").into(), self.tv_total()),
            Page::Timers(true) => (t!("Series recordings").into(), self.tv_total()),
            _ => (t!("Favorites").into(), self.tv_total()),
        };
        let has_count = form == Form::Grid && (count > 0 || self.tv.is_complete);
        let wall = self.tv_wall(window);
        let first = match &wall {
            Some(wall) => wall.first(self.tv.place.at),
            None => self.tv_first_row(&self.tv_grid(window)),
        };
        let has_moved = has_count && first > 0;
        let count = self::count(self.tv.place.at, count, has_moved);
        let title = div()
            .absolute()
            .left(u(LEFT))
            .top(u(48.))
            .right(u(self.tv_head_end()))
            .flex()
            .items_end()
            .gap(u(24.))
            .child(
                self.styles.look(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(u(48.))
                        .line_height(u(66.))
                        .font_weight(FontWeight::BOLD)
                        .child(name),
                    "skinHeader > headerTop > headerLeft > <h3 pageTitle",
                ),
            )
            .when(has_count, |d| {
                d.child(
                    self.styles.look(
                        div()
                            .flex_none()
                            .text_size(u(28.))
                            .line_height(u(38.))
                            // On one line with the name.
                            .mb(u(6.))
                            .text_color(paint.dim(0.5))
                            .child(count),
                        "libraryPage > listPaging > <span listTotalRecordCount",
                    ),
                )
            });
        let chips = (self.tv_chips().len(), self.tv.place.chip, self.tv_selects(Spot::Chips));
        let chips = (chips, wall.is_some());
        let view = match &self.page {
            Page::Library(id, _, options) => (id, options.tab, options.sort, options.filter, &options.facets[..]),
            _ => (&String::new(), 0, 0, 0, &[][..]),
        };
        let has_letters = self.tv_has_letters();
        let width = screen - LEFT + RING - if has_letters { 110. } else { 0. };
        let chips = self.tv_part(("chips", 0), key((view, chips)), (width, 60. + 2. * RING), cx, || {
            |app, window, cx| app.tv_draw_chips(window, cx)
        });
        let chips = div().absolute().left(u(LEFT - RING)).top(u(134. - RING)).child(chips);
        let page = div().size_full().child(title).child(chips);
        if is_empty {
            let is_filtered = matches!(&self.page, Page::Library(_, _, options) if is_filtered(options));
            let text = if self.tv.has_failed {
                t(NOT_LOADED)
            } else if is_filtered {
                t!("No title matches the filter")
            } else if self.page == Page::LiveTv {
                t!("No channels")
            } else if matches!(self.page, Page::Timers(_)) {
                t!("No scheduled recordings")
            } else {
                t!("Nothing here yet")
            };
            return page.child(
                div()
                    .absolute()
                    .left(u(LEFT))
                    .top(u(TOP + 40.))
                    .text_size(u(32.))
                    .line_height(u(44.))
                    .text_color(paint.dim(0.6))
                    .child(text),
            );
        }
        if form == Form::Rows {
            let rows = self.tv_rows(TOP - 12., window, cx);
            return page.children(rows);
        }
        if let Some(wall) = wall {
            let rows = self.tv_draw_wall(&wall, window, cx);
            return page.children(rows);
        }
        let grid = self.tv_grid(window);
        self.tv_look_ahead(&grid, window, cx);
        self.tv_show_row(&grid);
        let shown = self.tv_first_row(&grid)..self.tv_first_row(&grid) + grid.rows + 1;
        let total = if grid.total == 0 { grid.columns * 2 } else { grid.total };
        let rows = total.div_ceil(grid.columns);
        let (width, top, left) = (grid.width, grid.top, grid.left);
        let list = uniform_list(
            "tv-grid",
            rows,
            cx.processor(move |app, range: Range<usize>, window, cx| {
                range
                    .map(|row| {
                        // The list measures one row more than it shows.
                        let is_shown = shown.contains(&row);
                        app.tv_grid_row(is_shown.then_some(row), &grid, total, window, cx)
                    })
                    .collect::<Vec<_>>()
            }),
        );
        let list = list
            .with_width_from_item(Some(rows - 1))
            .track_scroll(&self.tv.grid)
            .absolute()
            .left(u(left - RING))
            .top(u(top - RING))
            .bottom_0()
            .w(u(width + 2. * RING))
            .pt(u(RING))
            .px(u(RING));
        let letter = self.tv.letter.as_ref().map(|(letter, _)| {
            div()
                .absolute()
                .left(u(LEFT + width / 2. - 110.))
                .top(u(430.))
                .size(u(220.))
                .rounded(u(32.))
                .bg(paint.panel().opacity(0.94))
                .flex()
                .items_center()
                .justify_center()
                .text_size(u(128.))
                .line_height(u(176.))
                .font_weight(FontWeight::BOLD)
                .child(letter.to_string())
        });
        page.child(list)
            .children(has_letters.then(|| {
                let selected = self.tv_selects(Spot::Letters).then_some(self.tv.place.letter);
                let key = key((self.tv_letter(), selected));
                let letters = self.tv_part(("letters", 0), key, (40., bottom - 154.), cx, || {
                    |app, window, cx| app.tv_draw_letters(window, cx)
                });
                div().absolute().left(u(screen - 94.)).top(u(154.)).child(letters)
            }))
            .children(letter)
    }

    fn tv_grid_row(
        &self,
        row: Option<usize>,
        grid: &Grid,
        total: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let line = div().h(u(grid.step));
        let Some(row) = row else { return line };
        let place = &self.tv.place;
        let titles = row * grid.columns..((row + 1) * grid.columns).min(total);
        let is_here = self.tv_selects(Spot::Cards) && titles.contains(&place.at);
        let selected = is_here.then(|| place.at - titles.start);
        if grid.are_songs {
            // A slot of its own for every row on the screen, so that a step of the list draws only the new one.
            let slot = (row % (grid.rows + 2), Seat::Grid { first: row });
            let song = self.tv_item(row).map(|item| (item, row));
            return line.child(self.tv_song_line(slot, song, (grid.width, true, is_here), window, cx));
        }
        let cards = Row {
            n: row - self.tv_first_row(grid),
            seat: Seat::Grid { first: titles.start },
            items: titles.map(|at| self.tv_item(at)).collect(),
            selected,
            cards: grid.cards,
            left: LEFT,
        };
        if !grid.is_list {
            return line.child(self.tv_cards(cards, window, cx));
        }
        let left = grid.cards.width + detail::GAP;
        let width = f32::min(grid.width - left, detail::WIDTH);
        let size = (width, grid.cards.shape.height(grid.cards.width));
        // A slot of its own for every row on the screen, so that a step of the list draws only the new one.
        let text = self.tv_detail(
            row % (grid.rows + 2),
            row,
            selected.is_some(),
            grid.cards.shape,
            size,
            cx,
        );
        let text = text.map(|text| div().absolute().left(u(left)).top_0().child(text));
        let line = line.relative().w(u(grid.width));
        line.child(self.tv_cards(cards, window, cx)).children(text)
    }

    /// Loads the pictures and titles of the next screen, decodes the pictures of the next two rows, and drops the
    /// decoded ones that are far away.
    fn tv_look_ahead(&mut self, grid: &Grid, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.tv_first_row(grid);
        let near = row.saturating_sub(1) * grid.columns..(row + 2 * (grid.rows + 1)) * grid.columns;
        if self.tv.near == near {
            return;
        }
        let next = (row + grid.rows) * grid.columns;
        let end = next + 2 * grid.columns;
        let urls = |titles: Range<usize>| {
            let items = titles.filter_map(|at| self.tv_item(at));
            items
                .filter_map(|item| self.tv_art(item, &grid.cards, window))
                .collect::<Vec<_>>()
        };
        let shown = urls(near.start..end);
        let ahead = (next..near.end).filter_map(|at| {
            let screens = (at / grid.columns - row) as f32 / (grid.rows + 1) as f32;
            Some((screens, self.tv_art(self.tv_item(at)?, &grid.cards, window)?))
        });
        let ahead: Vec<_> = ahead.collect();
        self.tv_prepare(&urls(next..end), window, cx);
        self.tv_keep_pictures(near, shown, ahead, cx);
    }

    /// Notes which pictures the page needs now, and drops the decoded ones that are far away.
    pub(super) fn tv_keep_pictures(
        &mut self,
        near: Range<usize>,
        shown: Vec<Arc<str>>,
        ahead: Vec<(f32, Arc<str>)>,
        cx: &mut Context<Self>,
    ) {
        self.keep_pictures(shown, &ahead, cx);
        (self.tv.near, self.tv.ahead) = (near, ahead);
    }

    /// Drops the decoded pictures that are not in `shown`, and all that are far away if there are many.
    fn keep_pictures(&mut self, shown: Vec<Arc<str>>, ahead: &[(f32, Arc<str>)], cx: &mut Context<Self>) {
        let image = |url: &Arc<str>| self.images.get(&**url).cloned().flatten();
        let kept: Vec<_> = shown.iter().filter_map(image).map(|image| image.id()).collect();
        for image in self.tv.decoded.iter().filter_map(image) {
            // Two titles can have the same picture.
            if !kept.contains(&image.id()) {
                image.release_asset(cx);
            }
        }
        if self.images.len() > KEPT {
            let avatar = self.avatar.as_ref();
            self.images.retain(|url, _| {
                let mut near = shown.iter().chain(ahead.iter().map(|(_, url)| url));
                near.any(|near| **near == **url) || Some(url) == avatar
            });
        }
        self.tv.decoded = shown;
    }

    /// Loads the titles near the window of a desktop or a phone, and drops the pictures that are far away. `picture` is
    /// the address of the one on a card.
    pub(crate) fn tv_follow(
        &mut self,
        near: Range<usize>,
        picture: impl Fn(&Self, &Item) -> Option<Arc<str>>,
        cx: &mut Context<Self>,
    ) {
        if self.tv.near == near {
            return;
        }
        let kept = &self.tv.kept;
        if self.tv.near.is_empty() || near.start < kept.start || near.end > kept.end {
            // It takes time to find the pictures, so the ones around stay until the page is that far.
            let kept = near.start.saturating_sub(AHEAD)..near.end + AHEAD;
            let titles = kept.clone().filter_map(|at| self.tv_item(at));
            let shown = titles.filter_map(|item| picture(self, item));
            self.keep_pictures(shown.collect(), &[], cx);
            self.tv.kept = kept;
        }
        self.tv.near = near;
        if self.tv_lacks_titles() {
            self.tv_fill(cx);
        }
    }

    /// Decodes pictures that are not on the screen yet.
    pub(super) fn tv_prepare(&self, urls: &[Arc<str>], window: &mut Window, cx: &mut Context<Self>) {
        for url in urls {
            if let Some(Some(image)) = self.images.get(&**url) {
                image.clone().get_render_image(window, cx);
            }
        }
    }

    /// A small button in a row above the cards. `is_on` is the one that is open, or a filter that is used.
    pub(super) fn tv_chip(
        &self,
        icon: Option<IconName>,
        name: &str,
        look: &'static str,
        is_on: bool,
        is_selected: bool,
    ) -> Div {
        let paint = &self.tv.paint;
        let line = div()
            .h(u(60.))
            .flex_none()
            .rounded(u(30.))
            .px(u(if name.is_empty() { 16. } else { CHIP[0] }))
            .gap(u(14.))
            .flex()
            .items_center()
            .text_size(u(26.))
            .line_height(u(36.))
            .bg(paint.dim(0.1));
        let chosen = |line: Div| {
            line.bg(paint.accent.opacity(0.28))
                .text_color(paint.bright(paint.accent))
        };
        let line = if is_on { chosen(line) } else { line };
        let line = self.styles.look(line, look).rounded(u(30.));
        let line = match is_on {
            true if self.styles.custom_color("accent").is_some() => chosen(line),
            true => calm(line, paint),
            false => line,
        };
        // Bold text would push the chips after it to the side.
        button(line, paint, is_selected)
            .font_weight(FontWeight::NORMAL)
            .children(icon.map(|icon| Icon::new(icon).size(u(28.))))
            .children((!name.is_empty()).then(|| name.to_owned()))
    }

    pub(super) fn tv_draw_chips(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        const TOOL: &str = "libraryPage > flex padded-top padded-left padded-right > <button paper-icon-button-light autoSize btnFilter btnSort btnShuffle";
        let options = match &self.page {
            Page::Library(_, _, options) => options,
            _ => &Default::default(),
        };
        let chips = self.tv_chips();
        let selected = self.tv.place.chip.filter(|_| self.tv_selects(Spot::Chips));
        let selected = selected.map(|chip| chip.min(chips.len().saturating_sub(1)));
        let facets = options.facets.iter().filter(|value| !value.is_empty()).count();
        let facets = facets - usize::from(options.opened.is_some());
        let part = self.tv_guide_squeeze(window);
        let [pad, gap, apart] = CHIP.map(|space| u(space * part));
        let row = chips.iter().enumerate().map(|(n, chip)| {
            let (icon, name, look) = match chip {
                Chip::Tab(tab) => {
                    let name = options.tabs()[*tab];
                    let name = match (*tab, name) {
                        (0, "Movies") => t!("All movies"),
                        (0, "Shows") => t!("All shows"),
                        (0, "Albums") => t!("All albums"),
                        _ => t(name),
                    };
                    let name = name.to_owned();
                    (None, name, if options.tab == *tab { OPEN_TAB } else { TAB })
                }
                Chip::Sort => (Some(IconName::ArrowDownUp), sort_name(options.sort).to_owned(), TOOL),
                Chip::Filter => {
                    let name = match (options.filter, facets) {
                        (0, 0) => t!("Filter").to_owned(),
                        (0, facets) => t!("Filter, %{count}", count = facets),
                        (filter, 0) => t(browse::FILTERS[filter].0).to_owned(),
                        (filter, facets) => {
                            t!(
                                "%{filter} and %{count}",
                                filter = t(browse::FILTERS[filter].0),
                                count = facets
                            )
                        }
                    };
                    (Some(IconName::Funnel), name, TOOL)
                }
                Chip::Play if self.content.albums.is_some() => (Some(IconName::Play), t!("Slideshow").to_owned(), TOOL),
                Chip::Play => (Some(IconName::Play), String::new(), TOOL),
                _ => {
                    let (icon, name, is_on) = self.tv_live_chip(*chip);
                    (icon, name, if is_on { OPEN_TAB } else { TAB })
                }
            };
            let is_on = match chip {
                Chip::Tab(tab) => options.tab == *tab,
                Chip::Filter => options.filter > 0 || facets > 0,
                Chip::Sort | Chip::Play => false,
                _ => self.tv_live_chip(*chip).2,
            };
            let is_first_tool = matches!(chip, Chip::Sort | Chip::Day) && n > 0;
            let chip = *chip;
            self.tv_chip(icon, &name, look, is_on, selected == Some(n))
                .when(!name.is_empty(), |d| d.px(pad))
                .when(is_first_tool, |d| d.ml(apart))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _, window, cx| {
                        app.tv.place.spot = Spot::Chips;
                        app.tv_select_chip(n);
                        app.tv_press_chip(chip, window, cx);
                        cx.notify();
                    }),
                )
        });
        div()
            .id("tv-chips")
            .size_full()
            .p(u(RING))
            .overflow_x_scroll()
            .track_scroll(&self.tv.chips)
            .flex()
            .gap(gap)
            .children(row)
            .into_any_element()
    }

    fn tv_draw_letters(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let paint = &self.tv.paint;
        const LETTER: &str = "alphaPicker alphaPicker-fixed alphaPicker-vertical alphaPicker-fixed-right > alphaPickerRow alphaPickerRow-vertical > <button alphaPickerButton alphaPickerButton-vertical alphaPickerButton-tv paper-icon-button-light";
        const HERE: &str = "alphaPicker alphaPicker-fixed alphaPicker-vertical alphaPicker-fixed-right > alphaPickerRow alphaPickerRow-vertical > <button alphaPickerButton alphaPickerButton-vertical alphaPickerButton-tv paper-icon-button-light alphaPickerButton-selected";
        let (_, bottom) = self.tv_size(window);
        let height = ((bottom - 154. - 35.) / LETTERS.len() as f32).min(33.);
        let place = &self.tv.place;
        let here = self.tv_letter();
        let letters = LETTERS.chars().enumerate().map(|(n, letter)| {
            let is_here = here == Some(letter);
            let line = div()
                .w(u(40.))
                .h(u(height))
                .rounded(u(height / 2.))
                .text_size(u((height * 0.8).min(23.)))
                .line_height(u(height))
                .text_center()
                .text_color(paint.dim(0.45))
                .when(is_here, |d| d.text_color(paint.ink).font_weight(FontWeight::BOLD));
            let line = self.styles.look(line, if is_here { HERE } else { LETTER });
            let is_selected = self.tv_selects(Spot::Letters) && place.letter == n;
            let line = if is_here { calm(line, paint) } else { line };
            button(line.rounded(u(height / 2.)).border_0(), paint, is_selected)
                .child(letter.to_string())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _, _, cx| {
                        app.tv_jump(n, cx);
                        cx.notify();
                    }),
                )
        });
        div().size_full().children(letters).into_any_element()
    }
}

/// Where the photo that was `shown` last stands in a list that has only some of its `items` here, from `offset` on. One
/// that is not here is as far from the one that was opened, the selected title `at`, as in the viewer.
fn place_of_shown(items: &[Item], offset: usize, at: usize, shown: &[Item], index: usize) -> Option<usize> {
    let opened = &items.get(at.checked_sub(offset)?)?.id;
    let opened = shown.iter().position(|item| item.id == *opened)?;
    let here = items.iter().position(|item| item.id == shown[index].id);
    Some(here.map_or((at + index).saturating_sub(opened), |here| offset + here))
}

#[cfg(test)]
mod tests {
    use super::{
        Content, Item, KEPT, Page, Range, Rest, Step, Titles, Ui, clear_filters, count, is_filtered, join, letter_of,
        next_start, place_of_shown, step, trim,
    };
    use serde_json::json;

    fn items(range: impl Iterator<Item = usize>) -> Vec<Item> {
        range
            .map(|n| serde_json::from_value(json!({"Id": n.to_string()})).unwrap())
            .collect()
    }

    fn ids(items: &[Item]) -> Vec<usize> {
        items.iter().map(|item| item.id.parse().unwrap()).collect()
    }

    #[test]
    fn keys_move_in_the_grid() {
        // Three rows, the last one with two titles.
        let go = |key, at| step(key, at, 7, 16, 0);
        assert_eq!(go("right", 0), Step::To(1));
        assert_eq!(go("right", 6), Step::Letters);
        assert_eq!(go("right", 15), Step::Letters);
        assert_eq!(go("left", 8), Step::To(7));
        assert_eq!(go("left", 7), Step::Menu);
        assert_eq!(go("down", 3), Step::To(10));
        assert_eq!(go("down", 12), Step::To(15));
        assert_eq!(go("down", 14), Step::Below);
        assert_eq!(go("up", 10), Step::To(3));
        assert_eq!(go("up", 3), Step::Above);
        assert_eq!(go("left", 0), Step::Menu);
        assert_eq!(step("down", 0, 7, 0, 0), Step::Below);
        assert_eq!(step("up", 0, 7, 0, 0), Step::Above);
    }

    #[test]
    fn the_photo_that_was_shown_last_is_selected() {
        // Two albums and a video stand in the list, too, and the viewer has only the photos.
        let shown = items((2..600).filter(|n| *n != 6));
        let place = |here: std::ops::Range<usize>, opened: usize, id: usize| {
            let index = shown.iter().position(|item| item.id == id.to_string()).unwrap();
            place_of_shown(&items(here.clone()), here.start, opened, &shown, index)
        };
        assert_eq!(place(0..100, 4, 4), Some(4));
        assert_eq!(place(0..100, 4, 9), Some(9));
        assert_eq!(place(0..100, 9, 3), Some(3));
        // It is not here yet.
        assert_eq!(place(0..100, 50, 170), Some(170));
        assert_eq!(place(200..400, 250, 20), Some(20));
        // The viewer has photos of another list, as after "Slideshow" on an album.
        assert_eq!(place(0..100, 1, 9), None);
    }

    #[test]
    fn all_filters_go_at_once() {
        let mut options = crate::browse::LibraryOptions {
            filter: 1,
            // The genre comes from the card that the user has opened.
            opened: Some(0),
            sort: 2,
            ..Default::default()
        };
        options.facets[0] = "Drama".into();
        options.facets[1] = "2019".into();
        assert!(is_filtered(&options));
        clear_filters(&mut options);
        assert!(!is_filtered(&options));
        assert_eq!((options.facets[0].as_str(), options.facets[1].as_str()), ("Drama", ""));
        assert_eq!((options.filter, options.sort), (0, 2));
        options.opened = None;
        assert!(is_filtered(&options));
    }

    #[test]
    fn a_list_says_where_the_selection_is() {
        assert_eq!(count(3, 2880, false), "2,880");
        assert_eq!(count(1248, 2880, true), "1,249 of 2,880");
    }

    #[test]
    fn a_held_key_gets_faster_and_stops_at_the_end() {
        assert_eq!(step("down", 0, 7, 500, 7), Step::To(7));
        assert_eq!(step("down", 0, 7, 500, 8), Step::To(14));
        assert_eq!(step("down", 0, 7, 500, 900), Step::To(42));
        assert_eq!(step("up", 10, 7, 500, 900), Step::To(3));
        assert_eq!(step("up", 3, 7, 500, 900), Step::Nowhere);
        assert_eq!(step("down", 499, 7, 500, 900), Step::Nowhere);
    }

    #[test]
    fn parts_of_a_list_come_together() {
        let (list, start) = join(Vec::new(), 0, items(0..100), 0);
        assert_eq!((list.len(), start), (100, 0));
        let (list, start) = join(list, start, items(100..200), 100);
        assert_eq!((ids(&list), start), ((0..200).collect(), 0));
        // The same part again.
        let (list, start) = join(list, start, items(50..150), 50);
        assert_eq!((ids(&list), start), ((0..200).collect(), 0));
        // Far away.
        let (list, start) = join(list, start, items(400..500), 400);
        assert_eq!((ids(&list), start), ((400..500).collect(), 400));
        let (list, start) = join(list, start, items(300..400), 300);
        assert_eq!((ids(&list), start), ((300..500).collect(), 300));
        let (list, start) = join(list, start, items(250..350), 250);
        assert_eq!((ids(&list), start), ((250..500).collect(), 250));
    }

    fn titles(range: Range<usize>, total: usize, at: usize) -> Titles {
        Titles {
            start: range.start,
            items: items(range),
            total,
            at,
        }
    }

    /// Loads the parts around the selection until nothing is missing, and returns where they started.
    fn load_ahead(list: &mut Titles, server: &[usize], total: usize) -> Vec<usize> {
        let mut asked = Vec::new();
        loop {
            let here = list.start..list.start + list.items.len();
            let start = next_start(here, list.total, list.at, 100, 100);
            let Some(start) = start.filter(|start| asked.last() != Some(start)) else {
                return asked;
            };
            asked.push(start);
            assert!(asked.len() < 20, "{asked:?}");
            let part = items(server.iter().copied().skip(start).take(100));
            list.add(part, start, total);
        }
    }

    #[test]
    fn a_part_joins_a_list_that_has_changed_on_the_server() {
        // One title more, which is before the ones that are here, so the last of them comes again.
        let mut list = titles(0..100, 250, 0);
        let server: Vec<_> = [900].into_iter().chain(0..250).collect();
        assert_eq!(load_ahead(&mut list, &server, 251), [100]);
        assert_eq!((ids(&list.items), list.start), ((0..199).collect(), 0));
        assert_eq!((list.total, list.at), (251, 0));
        // One title less, and the end of the list.
        let server: Vec<_> = (1..250).collect();
        list.at = 150;
        assert_eq!(load_ahead(&mut list, &server, 249), [199]);
        assert_eq!((list.items.len(), list.total, list.at), (249, 249, 150));
        assert_eq!((ids(&list.items)[198], ids(&list.items)[199]), (198, 200));

        // The same for a part before the list. It ends where the list starts.
        let mut list = titles(200..300, 300, 210);
        list.add(items(99..199), 100, 301);
        assert_eq!((list.start, list.items.len(), list.total), (100, 200, 301));
        assert_eq!((ids(&list.items)[110], list.at), (210, 210));
        list.add(items(99..199), 0, 301);
        assert_eq!((list.start, list.items.len()), (100, 200));
        let mut list = titles(200..300, 300, 210);
        list.add(items(101..201), 100, 299);
        assert_eq!((list.start, list.items.len(), list.total), (101, 199, 300));
        assert_eq!((ids(&list.items)[109], list.at), (210, 210));

        // A part that reaches over the list keeps its order.
        let mut list = titles(50..90, 90, 60);
        let server: Vec<_> = (0..100).collect();
        assert_eq!(load_ahead(&mut list, &server, 100), [0, 90]);
        assert_eq!(ids(&list.items), server);
        list.add(items((50..70).chain([900]).chain(70..149)), 50, 150);
        assert_eq!(ids(&list.items), (0..149).collect::<Vec<_>>());
    }

    #[test]
    fn a_part_that_does_not_touch_the_list_is_only_for_a_selection_outside() {
        let mut list = titles(20..80, 200, 70);
        list.add(items(120..180), 120, 199);
        assert_eq!((ids(&list.items), list.start), ((20..80).collect(), 20));
        assert_eq!((list.total, list.at), (200, 70));
        list.at = 150;
        list.add(items(120..180), 120, 199);
        assert_eq!((ids(&list.items), list.start), ((120..180).collect(), 120));
        assert_eq!((list.total, list.at), (199, 150));
    }

    #[test]
    fn the_same_part_is_asked_for_only_once() {
        // The server counts more titles than it sends, or sends only titles that are here already.
        let (none, twice): (Vec<_>, Vec<_>) = ((0..100).collect(), (0..100).chain(0..100).collect());
        for server in [none, twice] {
            let mut list = titles(0..100, 250, 0);
            assert_eq!(load_ahead(&mut list, &server, 250), [100]);
            assert_eq!((ids(&list.items), list.total), ((0..100).collect(), 100));
        }
        let mut list = titles(100..200, 200, 130);
        assert_eq!(load_ahead(&mut list, &(100..200).collect::<Vec<_>>(), 200), [0]);
        assert_eq!((ids(&list.items), list.start), ((100..200).collect(), 100));

        // Nothing is before the list any more. The list stays until the selection leaves it.
        let mut list = titles(400..500, 500, 410);
        let server: Vec<_> = (0..250).collect();
        assert_eq!(load_ahead(&mut list, &server, 250), [300]);
        assert_eq!(
            (ids(&list.items), list.start, list.at),
            ((400..500).collect(), 400, 410)
        );
        list.at = 390;
        assert_eq!(load_ahead(&mut list, &server, 250), [300, 199, 99]);
        assert_eq!((ids(&list.items), list.start), ((99..250).collect(), 99));
        assert_eq!((list.total, list.at), (250, 249));

        // The first title is gone, and the selection goes to its place.
        let mut list = titles(50..150, 150, 60);
        let server: Vec<_> = (1..150).collect();
        assert_eq!(load_ahead(&mut list, &server, 149), [0]);
        assert_eq!((list.start, ids(&list.items)[0], list.at), (1, 1, 60));
        list.at = 0;
        assert_eq!(load_ahead(&mut list, &server, 149), [0]);
        assert_eq!((list.start, ids(&list.items)[0], list.at), (0, 1, 0));
    }

    /// Looks for a title that was at this place among `before` titles. The server has `server` now.
    fn find(id: usize, at: usize, before: usize, server: Vec<usize>) -> (usize, Vec<usize>, usize) {
        let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = asked.clone();
        let total = server.len();
        let client = crate::browse::tests::serve(move |request, _| {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let start = request.split("startIndex=").nth(1).unwrap();
            let start: usize = start.split(['&', ' ']).next().unwrap().parse().unwrap();
            let part = server.iter().skip(start).take(100);
            let part: Vec<_> = part.map(|n| json!({"Id": n.to_string()})).collect();
            ("200 OK", json!({"Items": part, "TotalRecordCount": total}).to_string())
        });
        let page = Page::Library("films".into(), "Films".into(), Default::default());
        let (start, ui) = (at.saturating_sub(50), Ui::default());
        let mut content = page.load(&client, start, &ui, |_| true).unwrap();
        let rest = Rest::Title {
            id: id.to_string(),
            at,
            total: before,
        };
        let start = rest.load(&client, &page, &ui, start, &mut content, || true).unwrap();
        (
            start,
            ids(&content.rows[0].1),
            asked.load(std::sync::atomic::Ordering::Relaxed),
        )
    }

    #[test]
    fn a_refresh_finds_the_selected_title_again() {
        // The numbers are the names of the titles, and the new ones start at 1000.
        let with_new = |new: usize, before: usize| -> Vec<usize> {
            let new = 1000..1000 + new;
            (0..before).chain(new).chain(before..300).collect()
        };
        let all = |start: usize, len: usize, server: &[usize]| server[start..start + len].to_vec();
        // Nothing has changed, then one title has come.
        assert_eq!(find(150, 150, 300, (0..300).collect()), (100, (100..200).collect(), 1));
        let server = with_new(1, 0);
        assert_eq!(find(150, 150, 300, server.clone()), (100, all(100, 100, &server), 1));
        // 500 titles have come, all of them before the selected one, or all after it.
        let server = with_new(500, 0);
        assert_eq!(find(150, 150, 300, server.clone()), (100, all(100, 600, &server), 6));
        let server = with_new(500, 300);
        assert_eq!(find(150, 150, 300, server.clone()), (100, all(100, 100, &server), 1));
        // 90 titles before it are gone.
        let server: Vec<_> = (90..300).collect();
        assert_eq!(find(150, 150, 300, server.clone()), (10, all(10, 100, &server), 2));
        // The title itself is gone.
        let server: Vec<_> = (0..300).filter(|n| *n != 150).collect();
        assert_eq!(find(150, 150, 300, server.clone()), (99, all(99, 100, &server), 2));
        // So many have come that the title is out of reach. The list gets no longer than it may be.
        let (start, titles, asked) = find(150, 150, 300, with_new(5000, 0));
        assert_eq!((start, titles.len(), asked), (100, KEPT, 6));
        // The server counts more titles than it sends.
        let server: Vec<_> = (1000..1100).collect();
        let (_, titles, asked) = find(150, 150, 90, server);
        assert_eq!((titles.len(), asked), (0, 2));
    }

    #[test]
    fn the_search_for_a_title_ends_with_its_page() {
        let client = crate::browse::tests::serve(|_, _| panic!("nobody waits for this"));
        let page = Page::Library("films".into(), "Films".into(), Default::default());
        let mut content = Content {
            rows: vec![("Films".into(), items(0..100))],
            total: 5300,
            ..Default::default()
        };
        let rest = Rest::Title {
            id: "150".into(),
            at: 150,
            total: 300,
        };
        let start = rest.load(&client, &page, &Ui::default(), 100, &mut content, || false);
        assert_eq!((start.unwrap(), content.rows[0].1.len()), (100, 100));
    }

    #[test]
    fn a_refresh_finds_a_channel_that_comes_first_now() {
        let find = |id: &str, order: Vec<usize>| {
            let client = crate::browse::tests::serve(move |request, _| {
                let value = |name: &str| {
                    request
                        .split(['?', '&', ' '])
                        .find_map(|part| part.strip_prefix(name)?.parse().ok())
                };
                let start = value("startIndex=").unwrap_or(0);
                let part = order.iter().skip(start).take(60);
                let part: Vec<_> = part.map(|n| json!({"Id": n.to_string()})).collect();
                let page = json!({"Items": part, "TotalRecordCount": order.len()});
                ("200 OK", page.to_string())
            });
            let load = |start| Page::LiveTv.load(&client, start, &Ui::default(), |_| true).unwrap();
            let mut content = load(270);
            let rest = Rest::Title {
                id: id.into(),
                at: 300,
                total: 500,
            };
            let start = rest.load(&client, &Page::LiveTv, &Ui::default(), 270, &mut content, || true);
            (
                start.unwrap(),
                ids(&content.rows[0].1).iter().position(|n| *n.to_string() == *id),
            )
        };
        // Channel 300 is a favorite now. The number of channels is the same.
        let order = [300].into_iter().chain((0..500).filter(|n| *n != 300));
        assert_eq!(find("300", order.collect()), (0, Some(0)));
        assert_eq!(find("300", (0..500).collect()), (270, Some(30)));
        // A place that is far from the start stays as it was.
        let order = (0..300).chain(301..450).chain([300]).chain(450..500);
        assert_eq!(find("300", order.collect()), (270, None));
    }

    #[test]
    fn a_refresh_brings_the_episodes_of_the_open_season() {
        let ask = |status: &'static str| {
            let episodes = r#"{"Items":[{"Id":"e","SeasonId":"one"},{"Id":"special","SeasonId":"specials"}]}"#;
            let client = crate::browse::tests::serve(move |_, _| (status, episodes.into()));
            let rest = Rest::Season {
                series: "show".into(),
                season: "one".into(),
            };
            let mut content = Content::default();
            let page = Page::Details("show".into());
            let start = rest.load(&client, &page, &Ui::default(), 0, &mut content, || true);
            assert_eq!(start.unwrap(), 0);
            let season = content.season.map(|(id, episodes)| (id, episodes.len()));
            (season, content.lost.len())
        };
        // A special that aired between two episodes belongs to another season.
        assert_eq!(ask("200 OK"), (Some(("one".into(), 2)), 0));
        // Without the season the rest of the page is still good. After another error the page is asked for again.
        assert_eq!(ask("404 Not Found"), (None, 0));
        assert_eq!(ask("500 Internal Server Error"), (None, 1));
    }

    #[test]
    fn a_long_list_keeps_what_is_near() {
        let (mut list, mut start) = (items(1000..1700), 1000);
        trim(&mut list, &mut start, 1690);
        assert_eq!((start, list.len()), (1100, KEPT));
        assert_eq!(ids(&list)[590], 1690);
        let (mut list, mut start) = (items(1000..1700), 1000);
        trim(&mut list, &mut start, 1010);
        assert_eq!((start, ids(&list)[10]), (1000, 1010));
    }

    #[test]
    fn the_letter_comes_from_the_name_that_sorts() {
        let letter = |name: &str, sort: Option<&str>| {
            letter_of(&serde_json::from_value(json!({"Name": name, "SortName": sort})).unwrap())
        };
        assert_eq!(letter("The Harbor", Some("harbor")), 'H');
        assert_eq!(letter("12 Monkeys", Some("0000000012 monkeys")), '#');
        assert_eq!(letter("Harbor", None), 'H');
        // The server puts the number of a song before its name, and sorts them without it.
        let song = json!({"Type": "Audio", "Name": "Harbor Count", "SortName": "0001 - 0006 - Harbor Count"});
        assert_eq!(letter_of(&serde_json::from_value(song).unwrap()), 'H');
        let song = json!({"Type": "Audio", "Name": "\u{6d77}"});
        assert_eq!(letter_of(&serde_json::from_value(song).unwrap()), '#');
    }
}
