use super::{
    card::{Cards, Row, Seat, Second, Shape, episode_number, length},
    library::{Step, step},
    *,
};

/// Where the selected row starts. The film that is selected in it fills the space above.
pub(super) const ROW: f32 = 474.;
const GAP: f32 = 28.;
/// How the title of a row starts that has the other episodes of a season.
pub(super) const SEASON: &str = "More from ";
/// From the title of a row to its cards, and from the end of the pictures to the title of the next row.
pub(super) const TITLE: f32 = 62.;
const BELOW: f32 = 138.;
/// From the pictures of the episodes to the plot of the selected one, and to the next row.
const EPISODE_PLOT: f32 = 108.;
const EPISODE_END: f32 = 248.;
/// The backdrop changes when the selection has not moved for this long.
const REST: Duration = Duration::from_millis(350);
const BACKDROP: (f32, f32) = (1480., 832.);
const BACKDROP_PIXELS: u32 = 1280;

/// How the left and the lower side of a backdrop fade out: the opacity at three places from the left and from below.
pub(super) type Fade = [[(f32, f32); 3]; 2];
pub(super) const AT_SIDE: Fade = [
    [(0., 0.), (0.28, 0.25), (0.7, 0.95)],
    [(0., 0.), (0.18, 0.15), (0.55, 1.)],
];
pub(super) const FULL: Fade = [
    [(0., 0.04), (0.45, 0.14), (0.8, 0.9)],
    [(0., 0.), (0.28, 0.12), (0.65, 1.)],
];

/// The picture of the selected film.
#[derive(Default)]
pub(super) struct Hero {
    /// Stands for the title, its backdrop and how it is shown. 0 before the first one.
    key: u64,
    /// The title has a backdrop, and the settings show it.
    pub(super) has_backdrop: bool,
    /// It fills the page.
    is_full: bool,
    pub(super) picture: Option<Arc<RenderImage>>,
    task: Option<Task<()>>,
    /// Whether a video is HDR. Lists do not say it.
    hdr: HashMap<String, bool>,
}

/// A row of the page.
pub(super) struct Shelf {
    /// Its place in the content, and the part of that list that it shows.
    pub(super) index: usize,
    pub(super) start: usize,
    pub(super) len: usize,
    pub(super) title: Option<String>,
    pub(super) shape: Shape,
    /// The episodes of a season, and whether they have plots. The one of the selected episode is below them.
    pub(super) is_season: bool,
    pub(super) has_plots: bool,
    /// How far to the right the row starts, if it is on one line with the row before.
    pub(super) beside: Option<f32>,
    /// How many lines the songs of an album or a playlist have. A row of cards has none.
    pub(super) lines: usize,
    pub(super) second: Second,
    /// The tiles of an album with photos.
    pub(super) tiles: Option<Cards>,
}

impl Shelf {
    pub(super) fn new(index: usize, len: usize, shape: Shape) -> Self {
        Self {
            index,
            start: 0,
            len,
            title: None,
            shape,
            is_season: false,
            has_plots: false,
            beside: None,
            lines: 0,
            second: Second::Usual,
            tiles: None,
        }
    }

    /// How wide the row is with all its cards.
    pub(super) fn width(&self) -> f32 {
        let cards = self.cards();
        self.len as f32 * (cards.width + cards.gap) - cards.gap
    }

    pub(super) fn cards(&self) -> Cards {
        if let Some(tiles) = self.tiles {
            return tiles;
        }
        let title = self.title.as_deref().unwrap_or_default();
        let usual = Cards::of(self.shape);
        Cards {
            is_season: self.is_season || title.starts_with(SEASON),
            second: self.second,
            // The covers of an artist are a little larger.
            width: if self.second == Second::Year { 252. } else { usual.width },
            ..usual
        }
    }

    /// From its first line to its cards.
    pub(super) fn head(&self) -> f32 {
        if self.title.is_some() { TITLE } else { 0. }
    }

    /// From its first line to the one of the next row.
    fn height(&self) -> f32 {
        if self.lines > 0 {
            return self.lines as f32 * songs::HEIGHT + 64.;
        }
        let cards = self.cards();
        let below = if self.tiles.is_some() {
            cards.gap
        } else if self.is_season && self.has_plots {
            EPISODE_END
        } else {
            BELOW + cards.shift
        };
        self.head() + self.shape.height(cards.width) + below
    }

    /// How many cards are complete between `left` and the end of the screen.
    pub(super) fn fitting(&self, left: f32, screen: f32) -> usize {
        let cards = self.cards();
        (((screen - left + cards.gap) / (cards.width + cards.gap)) as usize).max(1)
    }

    /// The card of another row that is above or below this one. An album is wider than the photos below it.
    pub(super) fn across(&self, at: usize, other: &Self) -> usize {
        let step = |cards: Cards| cards.width + cards.gap;
        ((at as f32 + 0.5) * step(self.cards()) / step(other.cards())) as usize
    }

    /// Splits a long list into rows, which have the title above the first one only.
    pub(super) fn split(self, columns: usize) -> impl Iterator<Item = Self> {
        (0..self.len).step_by(columns).map(move |start| Self {
            start,
            len: columns.min(self.len - start),
            title: self.title.clone().filter(|_| start == 0),
            ..self
        })
    }

    pub(super) fn items<'a>(&self, content: &'a Content) -> &'a [Item] {
        &content.rows[self.index].1[self.start..self.start + self.len]
    }
}

/// Where something is in a list now. The list can have it twice, so its old place comes first.
pub(super) fn find<T>(list: &[T], at: usize, is_it: impl Fn(&T) -> bool) -> Option<usize> {
    let same = list.get(at).is_some_and(&is_it).then_some(at);
    same.or_else(|| list.iter().position(is_it))
}

/// Whether it is the same title. A playlist can have a title twice, and its entry says which one it is.
fn is_title(item: &Item, other: &Item) -> bool {
    item.id == other.id && item.playlist_item_id == other.playlist_item_id
}

/// The rows that stand next to each other with this one.
fn line_of(shelves: &[Shelf], row: usize) -> Range<usize> {
    let start = (0..=row).rev().find(|n| shelves[*n].beside.is_none()).unwrap_or(0);
    let end = (row + 1..shelves.len()).find(|n| shelves[*n].beside.is_none());
    start..end.unwrap_or(shelves.len())
}

/// The film that is selected in the first row fills the top of Home, so the row with the libraries comes after it. Until
/// everything is here, it waits for that row.
fn libraries_second<T>(rows: &mut Vec<T>, is_done: bool, is_libraries: impl Fn(&T) -> bool) {
    if rows.first().is_some_and(is_libraries) {
        match rows.len() {
            1 if !is_done => rows.clear(),
            1 => {}
            _ => rows.swap(0, 1),
        }
    }
}

/// The row that has this place of a long list, or the last one if the list is shorter now.
fn row_at(rows: &[usize], shelves: &[Shelf], place: usize) -> Option<usize> {
    rows.iter().copied().rfind(|n| shelves[*n].start <= place)
}

/// One of the facts below the name of a title.
#[derive(Hash)]
pub(super) enum Fact {
    Text(String),
    /// Is cut off if there is no room for it.
    Long(String),
    Tag(String),
    Rating(String),
}

/// The picture that stands in place of the name of a title.
#[derive(Clone)]
pub(super) struct Logo(pub(super) Arc<RenderImage>);

impl std::hash::Hash for Logo {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.id.hash(state);
    }
}

/// What stands about a title at the top of a page.
#[derive(Default, Hash)]
pub(super) struct Words {
    pub(super) name: String,
    /// A smaller line above the name.
    pub(super) above: String,
    pub(super) logo: Option<Logo>,
    /// A smaller line below the name.
    pub(super) second: String,
    pub(super) facts: Vec<Fact>,
    pub(super) plot: String,
    /// The remote is on the plot, or on the facts if there is none.
    pub(super) is_selected: bool,
}

/// Where it stands there.
#[derive(Clone, Copy)]
pub(super) struct Space {
    pub(super) top: f32,
    pub(super) width: f32,
    /// Where the next part of the page starts.
    pub(super) height: f32,
    /// The size of the name, and the one of a name with more letters than `most`, which has two lines.
    pub(super) size: f32,
    pub(super) small: f32,
    pub(super) most: usize,
    /// From the name to the facts, and from the facts to the plot.
    pub(super) gaps: [f32; 2],
    /// The plot has no more lines than this.
    pub(super) lines: usize,
    /// Room at the left side for the frame around the selected plot.
    pub(super) inset: f32,
}

const NAME_LINE: f32 = 1.12;
/// The space for a logo. It ends where the letters of the name would end, and is higher.
pub(super) const LOGO: (f32, f32) = (700., 128.);
/// What the name has below its letters.
const DESCENT: f32 = 0.16;
const FACTS: f32 = 40.;
const SECOND: f32 = 56.;
const ABOVE: f32 = 46.;
pub(super) const PLOT_LINE: f32 = 42.;

impl Space {
    /// The size and the number of lines of the name.
    fn name(&self, words: &Words) -> (f32, usize) {
        if letters(&words.name) > self.most {
            (self.small, 2)
        } else {
            (self.size, 1)
        }
    }

    /// How large a logo of this size is, and how far it reaches above the place of the name.
    pub(super) fn logo(&self, words: &Words, width: f32, height: f32) -> (f32, f32, f32) {
        let (size, lines) = self.name(words);
        let name = size * (NAME_LINE * lines as f32 - DESCENT);
        let high = LOGO.1.max(name).min(name + self.top - 40.);
        let scale = (LOGO.0.min(self.width) / width).min(high / height);
        (width * scale, height * scale, height * scale - name)
    }

    /// Where the plot starts.
    pub(super) fn plot(&self, words: &Words) -> f32 {
        let (size, lines) = self.name(words);
        let second = if words.second.is_empty() { 0. } else { SECOND };
        let above = if words.above.is_empty() { 0. } else { ABOVE };
        self.top + above + size * NAME_LINE * lines as f32 + second + self.gaps[0] + FACTS + self.gaps[1]
    }

    /// How many lines the plot takes, by the usual width of a letter.
    pub(super) fn plot_lines(&self, words: &Words) -> usize {
        let letters = (self.width * 0.07).max(1.) as usize;
        jfc_text::letters(&words.plot).div_ceil(letters).min(self.lines)
    }
}

/// Moves the selection in a row, and the row only as far as the card needs it to be complete.
pub(super) fn slide((at, first): (usize, usize), key: &str, len: usize, fitting: usize) -> (usize, usize) {
    if key == "left" {
        let at = at.saturating_sub(1);
        (at, first.min(at))
    } else {
        let at = (at + 1).min(len - 1);
        (at, first.max((at + 1).saturating_sub(fitting)))
    }
}

/// Cuts the picture to 16:9 and lets its left and lower side fade out, so that it fits every background.
pub(super) fn faded(bytes: &[u8], fade: Fade) -> Option<Arc<RenderImage>> {
    let picture = ::image::load_from_memory(bytes).ok()?;
    let (width, height) = (picture.width(), picture.height());
    let (wide, high) = (width.min(height * 16 / 9), height.min(width * 9 / 16));
    let picture = picture.crop_imm((width - wide) / 2, (height - high) / 3, wide, high);
    let mut picture = picture.into_rgba8();
    let across: Vec<f32> = (0..wide).map(|x| opacity(x as f32 / wide as f32, fade[0])).collect();
    let down: Vec<f32> = (0..high)
        .map(|y| opacity(1. - y as f32 / high as f32, fade[1]))
        .collect();
    for (row, down) in picture.chunks_exact_mut(wide as usize * 4).zip(down) {
        for (pixel, across) in row.as_chunks_mut::<4>().0.iter_mut().zip(&across) {
            pixel.swap(0, 2);
            pixel[3] = (across * down * 255.) as u8;
        }
    }
    Some(Arc::new(RenderImage::new([::image::Frame::new(picture)])))
}

/// The opacity at a place, between the points before and after it.
fn opacity(at: f32, points: [(f32, f32); 3]) -> f32 {
    for pair in points.windows(2) {
        let ((from, low), (to, high)) = (pair[0], pair[1]);
        if at < to {
            return low + (high - low) * (at - from) / (to - from);
        }
    }
    points[2].1
}

pub(crate) fn is_4k(width: i32, height: i32) -> bool {
    width > 3200 || height > 1800
}

/// "4K HDR"
pub(super) fn quality(item: &Item, is_hdr: bool) -> Option<String> {
    let size = match (item.width?, item.height?) {
        (width, height) if is_4k(width, height) => "4K",
        (width, height) if width >= 1200 || height >= 700 => "HD",
        _ => "",
    };
    let parts = [size, if is_hdr { "HDR" } else { "" }];
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

impl Desktop {
    pub(super) fn tv_shelves(&self) -> Vec<Shelf> {
        match self.tv_form() {
            Some(Form::Rows) => {}
            Some(Form::Title) => return self.tv_title_shelves(),
            Some(Form::Search) => return self.tv_result_shelves(),
            _ => return Vec::new(),
        }
        let is_home = self.page == Page::Home;
        let is_upcoming = matches!(&self.page, Page::Library(_, _, options) if options.tab() == "Upcoming");
        let shelf = |(index, (name, items)): (usize, &(String, Vec<Item>))| {
            let is_wide = is_upcoming
                || (is_home && index == 0)
                || matches!(name.as_str(), "Continue Watching" | "Next Up" | "On Now");
            Shelf {
                title: Some(name.clone()),
                second: if self.has_news(name, items) {
                    Second::New
                } else {
                    Second::Usual
                },
                ..Shelf::new(index, items.len(), Shape::of(items, is_wide))
            }
        };
        let rows = self.content.rows.iter().enumerate();
        let rows = rows.filter(|(_, (_, items))| !items.is_empty());
        if !is_home || self.content.is_from_disk {
            return rows.map(shelf).collect();
        }
        let settings = self.store.get();
        let place = |name: &str| browse::home_place(name, &settings.ui.home_sections);
        let shown = rows.clone().filter_map(|row| Some((place(&row.1.0)?, row)));
        let mut shown: Vec<_> = shown.collect();
        shown.sort_by_key(|(place, _)| *place);
        let mut shown: Vec<_> = shown.into_iter().map(|(_, row)| row).collect();
        let is_done = self.tv.is_complete || self.tv.has_failed;
        libraries_second(&mut shown, is_done, |(index, _)| *index == 0);
        let mut shelves: Vec<_> = shown.into_iter().map(shelf).collect();
        if shelves.is_empty() && self.tv.is_complete {
            shelves.extend(rows.take(1).map(shelf));
        }
        shelves
    }

    /// Keeps the selected title when the server sends the rows again.
    pub(super) fn tv_keep_rows(&mut self, old: &[Shelf], before: &Content) {
        let shelves = self.tv_shelves();
        let known = std::mem::take(&mut self.tv.place.cards);
        let is_in_rows = self.tv.place.spot == Spot::Cards;
        let content = &self.content;
        let (names, known_names) = (content.names(), before.names());
        let is_same = |shelf: &Shelf, old: &Shelf| names[shelf.index] == known_names[old.index];

        let title = |old: &Shelf, at: usize| old.items(before).get(at);
        let find = |shelf: &Shelf, at: usize, title: Option<&Item>| {
            find(shelf.items(content), at, |item| {
                title.is_some_and(|title| is_title(item, title))
            })
        };
        let mut cards = Vec::new();
        for shelf in &shelves {
            let same = |old: &Shelf| is_same(shelf, old) && old.start == shelf.start && old.len > 0;
            let same = old.iter().position(same);
            let card = same.and_then(|n| Some((&old[n], *known.get(n)?)));
            // Until the user goes to the episodes, the one that comes next is in front.
            let card = card.filter(|_| !shelf.is_season || is_in_rows);
            cards.push(match card {
                Some((old, (at, first))) => {
                    let moved = find(shelf, at, title(old, at)).unwrap_or(at);
                    let moved = moved.min(shelf.len.saturating_sub(1));
                    // New cards at the start of the row are on the screen if the start was there.
                    let shift = if first == 0 {
                        0
                    } else {
                        (first + moved).saturating_sub(at)
                    };
                    (moved, shift.min(moved))
                }
                None => self.tv_first_card(shelf),
            });
        }
        let row = self.tv.place.row;
        let mut next = None;
        if let Some(old) = old.get(row).filter(|_| is_in_rows) {
            let at = known.get(row).map_or(0, |(at, _)| *at);
            let (selected, place) = (title(old, at), old.start + at);
            let rows: Vec<_> = (0..shelves.len()).filter(|n| is_same(&shelves[*n], old)).collect();
            let near = row_at(&rows, &shelves, place);
            // A long list has several rows, and the title can be in another one now.
            let found = |n: usize| {
                let at = place.saturating_sub(shelves[n].start);
                Some((n, find(&shelves[n], at, selected)?))
            };
            if let Some((n, at)) = near.into_iter().chain(rows).find_map(found) {
                cards[n].0 = at;
                next = Some(n);
            }
            next = next.or(near);
        }
        // The user is still at the start of the page, so a new row above has to come into sight.
        let is_first = known.first().is_none_or(|(at, _)| *at == 0);
        let is_at_start = row == 0 && (is_first || !self.tv.place.has_moved);
        if is_at_start && self.tv_form() == Some(Form::Rows) && next.is_some_and(|n| n > 0) {
            cards[0] = (0, 0);
            next = Some(0);
            self.tv.moved_at = Some(Instant::now());
        }
        // The block of a plugin comes after the last row.
        let is_in_block = self.tv.place.spot == Spot::Outside { below: true } && row >= old.len();
        let row = if is_in_block && self.tv_slot().is_some() {
            shelves.len()
        } else {
            next.unwrap_or(row).min(shelves.len().saturating_sub(1))
        };
        self.tv.place.row = row;
        self.tv.place.cards = cards;
        let is_gone = match self.tv.place.spot {
            Spot::Cards => shelves.get(row).is_none_or(|shelf| shelf.len == 0),
            spot @ (Spot::Tracks | Spot::Chips) => !self.tv_title_lines().contains(&spot),
            Spot::Words => !self.tv_has_about(),
            _ => false,
        };
        if is_gone && self.tv_form() == Some(Form::Title) {
            self.tv.place.spot = Spot::Buttons;
            self.tv.place.row = 0;
        }
    }

    /// Changes the rows without waiting for the server. The selection of a TV goes along with its title.
    pub(crate) fn change_rows(&mut self, change: impl FnOnce(&mut Content)) {
        let (old, before) = (self.tv_shelves(), self.content.clone());
        change(&mut self.content);
        self.tv_keep_rows(&old, &before);
    }

    /// Looks up the selected title again when the page has another width, because a long list has other rows then.
    pub(super) fn tv_fit_rows(&mut self) {
        let width = self.tv.screen.0;
        let old = std::mem::replace(&mut self.tv.place.width, width);
        if old == width || old == 0. {
            return;
        }
        self.tv.screen.0 = old;
        let shelves = self.tv_shelves();
        self.tv.screen.0 = width;
        let content = self.content.clone();
        self.tv_keep_rows(&shelves, &content);
    }

    /// The selected card of a row, and the first one on the screen.
    pub(super) fn tv_card(&self, shelves: &[Shelf], row: usize) -> (usize, usize) {
        let (at, first) = self.tv.place.cards.get(row).copied().unwrap_or_default();
        let Some(shelf) = shelves.get(row) else { return (0, 0) };
        let at = at.min(shelf.len.saturating_sub(1));
        let fitting = shelf.fitting(self.tv_left(), self.tv.screen.0);
        (at, first.min(at).max((at + 1).saturating_sub(fitting)))
    }

    /// The name of the slot for plugins that this page has below its rows.
    pub(super) fn tv_slot(&self) -> Option<&'static str> {
        let name = if self.page == Page::Home { "home" } else { "details" };
        let has_slot = self.page == Page::Home || self.tv_form() == Some(Form::Title);
        (has_slot && self.plugins.has_blocks(name)).then_some(name)
    }

    pub(super) fn tv_rows_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.tv.place.has_moved |= key != "enter";
        let shelves = self.tv_shelves();
        let row = self.tv.place.row;
        let Some(shelf) = shelves.get(row) else {
            match key {
                "left" => self.tv_open_menu(),
                "up" => {
                    self.tv_go_above();
                }
                _ => {}
            }
            return;
        };
        let fitting = shelf.fitting(self.tv_left(), self.tv.screen.0);
        self.tv.place.cards.resize(shelves.len(), (0, 0));
        let (at, first) = self.tv_card(&shelves, row);
        if shelf.lines > 0 && key != "enter" {
            let repeats = self.tv.repeats(key);
            match step(key, at, 1, shelf.len, repeats) {
                Step::To(at) => return self.tv.place.cards[row].0 = at,
                Step::Menu => return self.tv_open_menu(),
                Step::Above | Step::Below => {}
                _ => return,
            }
        }
        // The rows of a long list belong together, so the selection keeps its column there.
        let go = |app: &mut Self, next: usize| {
            if shelves[next].index == shelf.index {
                app.tv.place.cards[next].0 = shelf.across(at, &shelves[next]);
            }
            app.tv.place.row = next;
        };
        let own = line_of(&shelves, row);
        let place = shelf.beside.unwrap_or(0.) + (at - first) as f32 * (shelf.cards().width + shelf.cards().gap);
        // On a line with several rows the one above or below the card is next.
        let nearest = |n: usize| {
            let line = line_of(&shelves, n);
            line.rev().find(|n| shelves[*n].beside.unwrap_or(0.) <= place)
        };
        let above = (0..own.start).rev().find(|n| shelves[*n].len > 0).and_then(nearest);
        let below = (own.end..shelves.len()).find(|n| shelves[*n].len > 0).and_then(nearest);
        match key {
            "left" if at == 0 && row > own.start => {
                self.tv.place.row = row - 1;
                self.tv.place.cards[row - 1].0 = shelves[row - 1].len - 1;
            }
            "right" if at + 1 == shelf.len && row + 1 < own.end => {
                self.tv.place.row = row + 1;
                self.tv.place.cards[row + 1].0 = 0;
            }
            "left" if at == 0 => self.tv_open_menu(),
            "left" | "right" if shelf.len > 0 => {
                self.tv.place.cards[row] = slide((at, first), key, shelf.len, fitting);
            }
            "up" => match above {
                Some(above) => go(self, above),
                None if self.tv_go_above() => {}
                None => self.tv_leave(false, window, cx),
            },
            "down" => match below {
                Some(below) => go(self, below),
                None if self.tv_slot().is_some() => {
                    self.tv.place.row = shelves.len();
                    self.tv.place.spot = Spot::Outside { below: true };
                }
                None => self.tv_leave(true, window, cx),
            },
            "enter" => self.tv_open_card(shelf.index, shelf.start + at, window, cx),
            _ => {}
        }
    }

    /// Selects what lies above the rows, if the page has something there.
    fn tv_go_above(&mut self) -> bool {
        match self.tv_form() {
            Some(Form::Title) => self.tv_enter_line(usize::MAX),
            Some(Form::Search) => {
                self.tv.place.spot = Spot::Field;
                true
            }
            _ => self.tv_enter_chips(),
        }
    }

    /// Opens a card, if there is one.
    pub(super) fn tv_open_card(&mut self, row: usize, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let item = self.content.rows.get(row).and_then(|(_, items)| items.get(at));
        let Some(item) = item.filter(|item| !item.id.is_empty()).cloned() else {
            return;
        };
        if matches!(self.page, Page::Timers(_)) {
            return self.tv_open_timer(&item, cx);
        }
        if !self.selected_items.is_empty() {
            return self.tv_select_card(row, at, cx);
        }
        if item.kind == "Audio" {
            return self.tv_play_from(row, at, window, cx);
        }
        // On the pages of Live TV and on Home a channel plays at once.
        let is_found = matches!(self.page, Page::Search(_) | Page::Favorites);
        if item.kind == "Program" || (item.kind == "TvChannel" && is_found) {
            return self.tv_open_found(item, cx);
        }
        self.open_card(row, at, window, cx);
    }

    /// Loads the pictures of the next screen, and decodes the ones of the next rows and cards before they are on the
    /// screen. `height` is the space for the rows.
    fn tv_look_ahead_rows(&mut self, shelves: &[Shelf], height: f32, window: &mut Window, cx: &mut Context<Self>) {
        const MOST: usize = 1000;
        const FAR: usize = 5;
        /// How many rows, and how many cards that are not on the screen.
        const CLOSE: usize = 3;
        let place = &self.tv.place;
        let near = place.row * MOST + self.tv_card(shelves, place.row).0..shelves.len() * MOST;
        if self.tv.near == near {
            return;
        }
        let (left, screen) = (self.tv_left(), self.tv.screen.0);
        let (mut next, mut top, mut end) = (Vec::new(), 0., 0.);
        for (away, shelf) in shelves.iter().skip(place.row).enumerate() {
            if shelf.beside.is_none() {
                (top, end) = (end, end + shelf.height());
            }
            if away >= CLOSE && top >= height + self.tv.screen.1 {
                break;
            }
            let below = (top / height) as usize;
            let (_, first) = self.tv_card(shelves, place.row + away);
            if shelf.lines > 0 {
                let songs = shelf.items(&self.content).iter().skip(first).enumerate();
                let fitting = (height / songs::HEIGHT) as usize;
                next.extend(songs.take(3 * fitting).filter_map(|(at, item)| {
                    let url = self.tv_art(item, &songs::COVER, window)?;
                    Some((at < fitting + CLOSE, ((at / fitting.max(1)) as f32, url)))
                }));
                continue;
            }
            let fitting = shelf.fitting(left, screen);
            let items = shelf.items(&self.content).iter().skip(first).take(2 * (fitting + 1));
            next.extend(items.enumerate().filter_map(|(at, item)| {
                let url = self.tv_art(item, &shelf.cards(), window)?;
                let is_close = away < CLOSE && at < fitting + CLOSE;
                Some((is_close, ((below + at / fitting) as f32, url)))
            }));
        }
        let close = next.iter().filter(|(is_close, _)| *is_close);
        let urls: Vec<_> = close.map(|(_, (_, url))| url.clone()).collect();
        // The decoded pictures of a long list would fill the memory. Every row comes to this distance.
        let (far, close): (Vec<_>, Vec<_>) = (shelves.iter().enumerate())
            .map(|(n, shelf)| (n.abs_diff(place.row), shelf))
            .filter(|(away, _)| *away <= FAR)
            .partition(|(away, shelf)| *away == FAR && shelf.start > 0);
        let images = |rows: &[(usize, &Shelf)]| {
            let items = rows.iter().flat_map(|(_, shelf)| {
                let items = shelf.items(&self.content).iter();
                items.filter_map(|item| self.tv_art(item, &shelf.cards(), window))
            });
            let images = items.filter_map(|url| self.images.get(&*url).cloned().flatten());
            images.collect::<Vec<_>>()
        };
        let kept = if far.is_empty() { Vec::new() } else { images(&close) };
        for image in images(&far) {
            // Titles can have the same picture, like the episodes of one show.
            if !kept.iter().any(|kept| kept.id() == image.id()) {
                image.release_asset(cx);
            }
        }
        self.tv_prepare(&urls, window, cx);
        (self.tv.near, self.tv.decoded) = (near, urls);
        self.tv.ahead = next.into_iter().map(|(_, picture)| picture).collect();
    }

    /// The rows from the selected one on, with their first line at `top`.
    pub(super) fn tv_rows(&mut self, top: f32, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        let (screen, bottom) = self.tv.screen;
        let left = self.tv_left();
        let shelves = self.tv_shelves();
        self.tv_look_ahead_rows(&shelves, bottom - top, window, cx);
        let mut y = top;
        let mut parts = Vec::new();
        let place = &self.tv.place;
        let is_selecting = self.tv_selects(Spot::Cards);
        let title = |title: &str, x: f32, y: f32, width: f32| {
            let name = if self.content.is_from_disk {
                known(title)
            } else {
                browse::row_title(title)
            };
            self.tv_heading(self.place(), name.into(), (x, y, width))
        };
        if shelves.is_empty() && self.tv_form() == Some(Form::Rows) {
            if self.tv_is_empty() {
                return parts;
            }
            let row = Row {
                n: 0,
                seat: Seat::Shelf { row: 0, first: 0 },
                items: vec![None; 5],
                selected: is_selecting.then_some(0),
                cards: Cards::of(Shape::Wide),
                left,
            };
            let row = self.tv_cards(row, window, cx);
            parts.push(div().absolute().left(u(left)).top(u(y + TITLE)).child(row));
            return parts;
        }
        let first_row = shelves
            .get(place.row)
            .map_or(place.row, |_| line_of(&shelves, place.row).start);
        let mut line = y;
        for (n, shelf) in shelves.iter().enumerate().skip(first_row) {
            if shelf.beside.is_some() {
                y = line;
            }
            if y >= bottom {
                break;
            }
            line = y;
            if shelf.lines > 0 {
                parts.push(self.tv_songs(n, shelf, y, cx));
                y += shelf.height();
                continue;
            }
            let left = left + shelf.beside.unwrap_or(0.);
            let (at, first) = self.tv_card(&shelves, n);
            let cards = y + shelf.head();
            let items = shelf.items(&self.content).iter().skip(first);
            let mut items: Vec<_> = items.take(shelf.fitting(left, screen) + 1).map(Some).collect();
            let season = self.tv.season.as_ref().filter(|season| season.is_here);
            if let Some(season) = season.filter(|_| items.is_empty()) {
                let text = if season.has_failed {
                    t(NOT_LOADED)
                } else {
                    t!("No episodes yet")
                };
                let line = div().text_size(u(28.)).line_height(u(42.));
                let text = line.text_color(self.tv.paint.dim(0.6)).child(text);
                parts.push(div().absolute().left(u(left)).top(u(cards)).child(text));
                y += shelf.height();
                continue;
            }
            if items.is_empty() {
                // The episodes are still on their way.
                items = vec![None; shelf.fitting(left, screen) + 1];
            }
            let names = self.tv_video_names(&items, &shelf.cards(), (left, cards));
            let row = Row {
                n: n - first_row,
                seat: Seat::Shelf { row: n, first },
                items,
                selected: (is_selecting && n == place.row).then(|| at - first),
                cards: shelf.cards(),
                left,
            };
            let row = div()
                .absolute()
                .left(u(left))
                .top(u(cards))
                .child(self.tv_cards(row, window, cx));
            let is_alone = shelf.beside.is_none() && shelves.get(n + 1).is_none_or(|next| next.beside.is_none());
            let width = if is_alone { screen - left - RIGHT } else { shelf.width() };
            parts.extend(shelf.title.as_ref().map(|name| title(name, left, y, width)));
            parts.push(row);
            parts.extend(names);
            if shelf.is_season {
                let plot = cards + shelf.shape.height(shelf.cards().width) + EPISODE_PLOT;
                let plot = self.tv_episode_plot(shelf.items(&self.content).get(at), plot, cx);
                parts.extend(plot);
            }
            y += shelf.height();
        }
        if let Some(name) = self.tv_slot().filter(|_| y < bottom) {
            let slot = self.plugins.slot(name, None, cx);
            let place = div().absolute().left(u(left)).right(u(RIGHT)).top(u(y));
            parts.push(place.child(slot));
        }
        parts
    }

    /// The title of a row at this place, with this width.
    pub(super) fn tv_heading(&self, place: look::Place, name: SharedString, (x, y, width): (f32, f32, f32)) -> Div {
        let heading = Part::Heading.at(place);
        let title = div()
            .absolute()
            .left(u(x))
            .top(u(y))
            .w(u(width))
            .truncate()
            .text_size(u(32.))
            .line_height(u(44.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(heading.words(name));
        marked(heading.on(title))
    }

    /// The picture behind the title that is selected on Home.
    pub(super) fn tv_hero_picture(&self, picture: Arc<RenderImage>) -> Img {
        let picture = img(picture).absolute().right_0().top_0();
        picture.w(u(BACKDROP.0)).h(u(BACKDROP.1))
    }

    /// A click of a mouse on a card.
    pub(super) fn tv_press_card(&mut self, seat: Seat, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(seat, Seat::Still) {
            self.tv.place.spot = Spot::Cards;
        }
        match seat {
            Seat::Grid { first } => {
                self.tv.place.at = first + column;
                self.tv_grid_key("enter", window, cx);
            }
            Seat::Still => {}
            Seat::Entry { row, first } => self.tv_click_edit(row, first + column, cx),
            Seat::Shelf { row, first } => {
                let rows = self.tv_shelves().len();
                let place = &mut self.tv.place;
                place.cards.resize(rows, (0, 0));
                place.row = row;
                if let Some(card) = place.cards.get_mut(row) {
                    card.0 = first + column;
                }
                self.tv_rows_key("enter", window, cx);
            }
        }
    }

    pub(super) fn tv_selected(&self) -> Option<&Item> {
        let shelves = self.tv_shelves();
        let row = self.tv.place.row;
        let (at, _) = self.tv_card(&shelves, row);
        shelves.get(row)?.items(&self.content).get(at)
    }

    pub(super) fn tv_home(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (screen, bottom) = self.tv.screen;
        // A large interface scale leaves less space above the row.
        let row = ROW.min(bottom - 606.).max(120.);
        self.tv_load_hero(false, cx);
        let picture = self.tv.hero.picture.clone().filter(|_| !self.tv.hero.is_full);
        let picture = picture.map(|picture| self.tv_hero_picture(picture));
        // Without room for the name there is only the picture.
        let selected = self.tv_selected().filter(|_| row >= 260.);
        let hero = selected.map(|item| {
            let space = Space {
                top: 96.,
                width: 900.,
                height: row,
                size: 68.,
                small: 48.,
                most: 26,
                gaps: [20., 22.],
                // The line about the server takes the place of the plot.
                lines: if self.is_away() { 0 } else { 3 },
                inset: 0.,
            };
            self.tv_words(self.tv_facts(item), space, screen - LEFT - RIGHT, cx)
        });
        let away = self.is_away().then(|| {
            let icon = Icon::new(IconName::CloudOff)
                .size(u(32.))
                .text_color(look::signal(0xffb86b));
            div()
                .absolute()
                .left(u(LEFT))
                .top(u((row - 180.).max(20.)))
                .h(u(70.))
                .px(u(28.))
                .rounded(u(16.))
                .bg(look::panel_veil(0x202124eb))
                .text_color(self.tv.paint.panel_ink)
                .flex()
                .items_center()
                .gap(u(18.))
                .text_size(u(27.))
                .child(icon)
                .child(self.away_words())
        });
        let rows = self.tv_rows(row, window, cx);
        div()
            .size_full()
            .children(picture)
            .child(div().absolute().left(u(LEFT)).top_0().children(hero))
            .children(away)
            .children(rows)
    }

    /// What Home tells about a title.
    fn tv_facts(&self, item: &Item) -> Words {
        let show = item.current_program.as_deref().unwrap_or(item);
        let is_episode = item.kind == "Episode";
        let series = item.series_name.clone().filter(|name| is_episode && !name.is_empty());
        let year = if item.kind == "Series" {
            browse::series_caption(item)
        } else {
            show.production_year.map(|year| year.to_string())
        };
        let shelves = self.tv_shelves();
        let is_new = shelves
            .get(self.tv.place.row)
            .is_some_and(|shelf| shelf.second == Second::New);
        let news = (is_new && item.kind == "Series").then(|| self.news_of(&item.id));
        let is_hdr = self.tv.hero.hdr.get(&item.id) == Some(&true);
        let mut facts = Vec::new();
        facts.extend(item.current_program.is_some().then(|| Fact::Text(item.name.clone())));
        if series.is_some() {
            facts.extend(episode_number(item).map(Fact::Text));
            facts.push(Fact::Long(item.name.clone()));
        } else if let Some(news) = news {
            // The page of the show has the years.
            facts.extend(Some(news).filter(|news| !news.is_empty()).map(Fact::Long));
        } else {
            facts.extend(year.map(Fact::Text));
        }
        let time = show.duration().filter(|_| !show.is_folder);
        facts.extend(time.map(|time| Fact::Text(length(time))));
        let rating = show.official_rating.clone().filter(|rating| !rating.is_empty());
        facts.extend(rating.map(Fact::Tag));
        facts.extend(quality(item, is_hdr).map(Fact::Tag));
        facts.extend(show.community_rating.map(|rating| Fact::Rating(number(rating, 1))));
        Words {
            name: series.unwrap_or_else(|| show.name.clone()),
            second: String::new(),
            facts,
            plot: plot(show),
            ..Words::default()
        }
    }

    /// Draws what stands about a title at the top of a page.
    pub(super) fn tv_words(&self, words: Words, space: Space, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let place = [space.top, space.height, space.width].map(f32::to_bits);
        let key = key((&words, place));
        self.tv_part(("hero", 0), key, (width, space.height), cx, || {
            move |app, _, _| app.tv_draw_words(&words, space).into_any_element()
        })
    }

    pub(super) fn tv_draw_words(&self, words: &Words, space: Space) -> Div {
        /// Room for letters like g, which the line height would cut off.
        const TAIL: f32 = 14.;
        /// From the plot to the outside of the frame around it.
        const FRAME: (f32, f32) = (26., 16.);
        let paint = &self.tv.paint;
        let (size, lines) = space.name(words);
        let name = div()
            .text_size(u(size))
            .line_height(u(size * NAME_LINE))
            .font_weight(FontWeight::BOLD)
            .w(u(space.width))
            .pb(u(TAIL));
        let name = match &words.logo {
            Some(Logo(logo)) => {
                let own = logo.size(0).map(|side| side.0.max(1) as f32);
                let (width, height, above) = space.logo(words, own.width, own.height);
                let logo = img(logo.clone()).mt(u(-above)).w(u(width)).h(u(height));
                name.pb(u(TAIL + size * DESCENT)).child(logo)
            }
            None => name
                .line_clamp(lines)
                .text_ellipsis()
                .child(Part::Name.words(words.name.clone())),
        };
        let above = (!words.above.is_empty()).then(|| {
            div()
                .w(u(space.width))
                .h(u(ABOVE))
                .truncate()
                .text_size(u(32.))
                .line_height(u(44.))
                .text_color(paint.dim(0.72))
                .child(words.above.clone())
        });
        let has_second = !words.second.is_empty();
        let second = has_second.then(|| {
            div()
                .w(u(space.width))
                .h(u(SECOND))
                .truncate()
                .text_size(u(36.))
                .line_height(u(SECOND))
                .font_weight(FontWeight::MEDIUM)
                .child(words.second.clone())
        });
        // The theme writes these over the ground that it has there, and here the page is behind them. They stay at the
        // left side, where every line starts.
        let look = |part: Part, line: Div| {
            let mut line = part.on(line);
            let below = solid(line.style()).map_or(paint.paper, |ground| paint.paper.blend(ground));
            on_page(line.text_style(), &Paint { paper: below, ..*paint });
            line.text_style().text_align = None;
            line.style().backdrop_filter = None;
            line
        };
        let facts = words.facts.iter().map(|fact| match fact {
            Fact::Text(text) => {
                let has_box = Part::Facts.at(look::Place::Title).is_boxed();
                let text = div().flex_none().when(has_box, |d| d.px(u(10.))).child(text.clone());
                look(Part::Facts, text)
            }
            Fact::Long(text) => div().min_w_0().truncate().child(text.clone()),
            Fact::Tag(text) => {
                let tag = div()
                    .flex_none()
                    .border(u(2.))
                    .border_color(paint.dim(0.45))
                    .rounded(u(6.))
                    .px(u(10.))
                    .text_size(u(24.))
                    .line_height(u(36.))
                    .child(text.clone());
                look(Part::Rating, tag)
            }
            Fact::Rating(text) => div()
                .flex_none()
                .flex()
                .items_center()
                .gap(u(10.))
                .child(Icon::new(IconName::Star).size(u(28.)))
                .child(text.clone()),
        });
        let frame = |is_here: bool| {
            let edge = div()
                .absolute()
                .left(u(-FRAME.0))
                .right(u(-FRAME.0))
                .top(u(-FRAME.1))
                .bottom(u(-FRAME.1))
                .rounded(u(18.))
                .border(u(6.))
                .border_color(paint.fill);
            (words.is_selected && is_here).then_some(edge)
        };
        let facts = div()
            .relative()
            .mt(u(space.gaps[0] - TAIL))
            .h(u(FACTS))
            .flex()
            .items_center()
            .gap(u(28.))
            .text_size(u(28.))
            .line_height(u(FACTS))
            .text_color(paint.dim(0.85))
            .children(frame(words.plot.is_empty()))
            .children(facts);
        let lines = ((space.height - space.plot(words) - 6.) / PLOT_LINE).max(0.) as usize;
        let lines = if words.plot.is_empty() {
            0
        } else {
            lines.min(space.lines)
        };
        let plot = div()
            .w_full()
            .text_size(u(28.))
            .line_height(u(PLOT_LINE))
            .text_color(paint.dim(0.8))
            .line_clamp(lines)
            .text_ellipsis()
            .child(words.plot.clone());
        let info = div().size_full().overflow_hidden().pt(u(space.top)).pl(u(space.inset));
        info.children(above)
            .child(look(Part::Name, name))
            .children(second)
            .child(Part::Facts.font(facts))
            .children((lines > 0).then(|| {
                let plot = look(Part::Plot, plot);
                let place = div().relative().w(u(space.width)).mt(u(space.gaps[1]));
                place.children(frame(true)).child(plot)
            }))
    }

    /// Loads the backdrop of the title that is open, or of the selected one once the selection rests on it.
    pub(super) fn tv_load_hero(&mut self, is_full: bool, cx: &mut Context<Self>) {
        let item = if is_full { self.tv_opened() } else { self.tv_selected() };
        let (Some(item), Some(client)) = (item, self.client.clone()) else {
            return;
        };
        let has_backdrops = self.settings.ui.backdrops;
        let shown = backdrops(item.current_program.as_deref().unwrap_or(item)).filter(|_| has_backdrops);
        // The backdrop of its artist is no picture of an album, and the lines of the songs need a calm ground.
        let is_plain = is_full && songs::is_music(item);
        let shown = shown.filter(|(id, ..)| !is_plain || (item.kind == "MusicArtist" && *id == Some(&item.id)));
        let shown: Vec<_> = shown.filter_map(|(id, tag, kind)| Some((id?, tag?, kind))).collect();
        let tags: Vec<_> = shown.iter().map(|(id, tag, _)| (id, tag)).collect();
        let key = key((&item.id, tags, is_full));
        if self.tv.hero.key == key {
            return;
        }
        let url = shown.first().and_then(|&(id, tag, kind)| {
            let options = ImageOptions {
                tag: Some(tag.clone()),
                max_width: Some(BACKDROP_PIXELS),
                quality: Some(80),
                format: Some("Jpg".into()),
                ..Default::default()
            };
            client.image_url(id, kind, &options).ok()
        });
        let item = item.clone();
        let hero = &mut self.tv.hero;
        let was_full = std::mem::replace(&mut hero.is_full, is_full);
        let is_first = std::mem::replace(&mut hero.key, key) == 0 || is_full || was_full;
        hero.has_backdrop = url.is_some();
        if let Some(old) = hero.picture.take_if(|_| is_full || was_full) {
            cx.drop_image(old, None);
        }
        let id = item.id.clone();
        let is_video =
            !is_full && item.media_type == "Video" && item.width.is_some() && !self.tv.hero.hdr.contains_key(&id);
        let dir = self.cache_dir.clone();
        self.tv.hero.task = Some(cx.spawn(async move |this, cx| {
            if !is_first {
                cx.background_executor().timer(REST).await;
            }
            let (from, video) = (client.clone(), id.clone());
            let fade = if is_full { FULL } else { AT_SIDE };
            let picture = cx.background_spawn(async move { faded(&cache::artwork(&dir, &from, &url?)?.bytes, fade) });
            let picture = picture.await;
            let _ = this.update(cx, |app, cx| {
                if let Some(old) = std::mem::replace(&mut app.tv.hero.picture, picture) {
                    cx.drop_image(old, None);
                }
                cx.notify();
            });
            if !is_video {
                return;
            }
            let video = cx.background_spawn(async move { client.item(&video) }).await;
            let Ok(video) = video else { return };
            let range = video.video().and_then(|stream| stream.video_range.as_deref());
            let is_hdr = range == Some("HDR");
            let _ = this.update(cx, |app, cx| {
                app.tv.hero.hdr.insert(id, is_hdr);
                if is_hdr {
                    cx.notify();
                }
            });
        }));
    }
}

/// The pictures that can fill the page behind a title, the best one first.
pub(super) fn backdrops(item: &Item) -> impl Iterator<Item = (Option<&String>, Option<&String>, ImageKind)> {
    [
        (Some(&item.id), item.backdrop_image_tags.first(), ImageKind::Backdrop),
        (
            item.parent_backdrop_item_id.as_ref(),
            item.parent_backdrop_image_tags.first(),
            ImageKind::Backdrop,
        ),
        (Some(&item.id), item.image_tags.get("Thumb"), ImageKind::Thumb),
    ]
    .into_iter()
}

/// The plot in one paragraph, without what no page has room for.
pub(super) fn plot(item: &Item) -> String {
    let plot = item.overview.as_deref().unwrap_or_default();
    let start = plot.char_indices().nth(900).map_or(plot, |(end, _)| &plot[..end]);
    start.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Cards {
    pub(super) fn of(shape: Shape) -> Self {
        let is_wide = shape == Shape::Wide;
        Self {
            shape,
            width: if is_wide { 380. } else { 224. },
            gap: GAP,
            text: if is_wide { 26. } else { 24. },
            shift: if is_wide { 8. } else { 0. },
            is_season: false,
            second: Second::Usual,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AT_SIDE, Shape, Shelf, faded, find, is_title, libraries_second, opacity, plot, quality, row_at, slide,
    };
    use jfc_core::api::Item;
    use serde_json::json;

    #[test]
    fn a_row_moves_when_the_card_does_not_fit() {
        let go = |mut card, keys: &[&str]| {
            for key in keys {
                card = slide(card, key, 6, 4);
            }
            card
        };
        assert_eq!(go((0, 0), &["right"; 3]), (3, 0));
        assert_eq!(go((0, 0), &["right"; 4]), (4, 1));
        assert_eq!(go((0, 0), &["right"; 9]), (5, 2));
        assert_eq!(go((5, 2), &["left"; 3]), (2, 2));
        assert_eq!(go((5, 2), &["left"; 4]), (1, 1));
        assert_eq!(go((5, 2), &["left"; 9]), (0, 0));
    }

    #[test]
    fn a_long_list_has_several_rows() {
        let list = |len| Shelf {
            title: Some("Items".into()),
            ..Shelf::new(3, len, Shape::Poster)
        };
        let rows: Vec<_> = list(16).split(7).collect();
        let parts: Vec<_> = rows.iter().map(|row| (row.index, row.start, row.len)).collect();
        assert_eq!(parts, [(3, 0, 7), (3, 7, 7), (3, 14, 2)]);
        let titles: Vec<_> = rows.iter().map(|row| row.title.is_some()).collect();
        assert_eq!(titles, [true, false, false]);
        assert_eq!(list(0).split(7).count(), 0);

        // The seventh to fourteenth title are in the second row, and what is gone at the end was in the last one.
        let row = |len, place| {
            let rows: Vec<_> = list(len).split(7).collect();
            row_at(&(0..rows.len()).collect::<Vec<_>>(), &rows, place)
        };
        assert_eq!([0, 6, 7, 13, 15].map(|place| row(16, place).unwrap()), [0, 0, 1, 1, 2]);
        assert_eq!(row(14, 14), Some(1));
        assert_eq!(row(0, 3), None);
    }

    #[test]
    fn home_never_starts_with_the_libraries() {
        let order = |rows: &str, is_done| {
            let mut rows: Vec<_> = rows.chars().collect();
            libraries_second(&mut rows, is_done, |row| *row == 'L');
            rows.into_iter().collect::<String>()
        };
        assert_eq!(order("Lab", false), "aLb");
        assert_eq!(order("abL", true), "abL");
        // Films that come later would push the libraries down.
        assert_eq!(order("L", false), "");
        assert_eq!(order("L", true), "L");
        assert_eq!(order("", true), "");
    }

    #[test]
    fn two_entries_of_a_playlist_with_the_same_title_are_not_mixed_up() {
        let item = |(id, entry): (&str, &str)| json!({"Id": id, "PlaylistItemId": entry});
        let item = |entry| serde_json::from_value::<Item>(item(entry)).unwrap();
        let last = item(("a", "5"));
        let go = |items: &[Item]| find(items, 4, |other| is_title(other, &last));
        assert_eq!(
            go(&[("a", "1"), ("b", "2"), ("c", "3"), ("a", "5"), ("d", "4")].map(item)),
            Some(3)
        );
        // It was removed, so the selection keeps its place.
        assert_eq!(go(&[("a", "1"), ("b", "2"), ("c", "3"), ("d", "4")].map(item)), None);
    }

    #[test]
    fn the_selection_stays_on_the_same_title() {
        let items = ["a", "b", "a", "c"].map(|id| serde_json::from_value::<Item>(json!({"Id": id})).unwrap());
        let go = |id: &str, at| find(&items, at, |item: &Item| item.id == id);
        assert_eq!(go("a", 2), Some(2));
        assert_eq!(go("a", 3), Some(0));
        assert_eq!(go("c", 9), Some(3));
        assert_eq!(go("d", 1), None);
    }

    #[test]
    fn a_plot_is_one_paragraph() {
        let item = |text: &str| serde_json::from_value::<Item>(json!({"Overview": text})).unwrap();
        assert_eq!(plot(&item("One.\n\n  Two. ")), "One. Two.");
        assert_eq!(plot(&item(&"\u{e4}".repeat(5000))).chars().count(), 900);
        assert_eq!(plot(&Item::default()), "");
    }

    #[test]
    fn the_backdrop_fades_to_the_left_and_down() {
        assert_eq!(opacity(0.14, [(0., 0.), (0.28, 0.25), (0.7, 0.95)]), 0.125);
        assert_eq!(opacity(0.9, [(0., 0.), (0.28, 0.25), (0.7, 0.95)]), 0.95);

        let mut bytes = std::io::Cursor::new(Vec::new());
        let poster = ::image::RgbImage::from_pixel(320, 480, ::image::Rgb([200, 100, 50]));
        poster.write_to(&mut bytes, ::image::ImageFormat::Png).unwrap();
        let picture = faded(bytes.get_ref(), AT_SIDE).unwrap();
        let size = picture.size(0);
        assert_eq!((size.width.0, size.height.0), (320, 180));
        let pixels = picture.as_bytes(0).unwrap();
        let pixel = |x: usize, y: usize| &pixels[(y * 320 + x) * 4..][..4];
        assert_eq!(pixel(319, 0), [50, 100, 200, 242]);
        assert_eq!(pixel(0, 0)[3], 0);
        assert!(pixel(319, 179)[3] < 2);
        assert!(faded(b"no picture", AT_SIDE).is_none());
    }

    #[test]
    fn a_video_says_how_sharp_it_is() {
        let video = |width, height| serde_json::from_value::<Item>(json!({"Width": width, "Height": height})).unwrap();
        assert_eq!(quality(&video(3840, 1600), true).unwrap(), "4K HDR");
        assert_eq!(quality(&video(1920, 800), false).unwrap(), "HD");
        assert_eq!(quality(&video(720, 576), false), None);
        assert_eq!(quality(&Item::default(), true), None);
    }
}
