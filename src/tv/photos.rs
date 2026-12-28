//! Photos: the albums and tiles of a library, the tiles of an album, and what lies over an open photo.
use super::{
    card::{Cards, Row, Seat, Shape},
    home::{Shelf, Space, Words},
    library::Step,
    list::{Line, apart},
    title::Piece,
    *,
};
use crate::photos::{date_taken, days_taken, facts, with_size};

/// The side of a tile and the space to the next one, in a library and on the page of an album.
const LIBRARY: (f32, f32) = (236., 14.);
const ALBUM: (f32, f32) = (246., 12.);
/// From the picture of an album to the next one, and how much of that is its name.
const BELOW: f32 = 107.;
const NAME: f32 = 80.;
/// Between the albums and the photos.
const BETWEEN: f32 = 12.;
/// The ring around the selected picture.
const RING: f32 = 10.;
/// From the buttons on the page of an album to its photos.
pub(super) const BUTTONS_END: f32 = 94.;
/// How long the sentence about the keys stays.
const HINT: Duration = Duration::from_secs(5);
/// The height of the buttons over a photo, the space for their shadow, and where they end from below.
const BUTTON: f32 = 68.;
const SHADOW: f32 = 40.;
const END: f32 = 53.;
/// The picture that shows which part of a large photo is on the screen.
const SMALL: (f32, f32) = (300., 200.);

/// Square pictures close to each other that fill this width, and how many of them stand in a row.
fn tiles(width: f32, (side, gap): (f32, f32)) -> (Cards, usize) {
    fill(width, side, gap, Cards::of(Shape::Square))
}

fn fill(space: f32, best: f32, gap: f32, cards: Cards) -> (Cards, usize) {
    let columns = ((space + gap) / (best + gap)).round().max(1.);
    let width = ((space + gap) / columns - gap).floor();
    let text = if cards.shape == Shape::Wide { 24. } else { 0. };
    let cards = Cards {
        width,
        gap,
        text,
        shift: 0.,
        ..cards
    };
    (cards, columns as usize)
}

/// The rows on the page of an album: other albums in it, then its photos.
pub(super) fn album_rows(index: usize, items: &[Item], screen: f32) -> Vec<Shelf> {
    let albums = items.iter().take_while(|item| item.is_folder).count();
    let above = Shelf::new(index, albums, Shape::Wide);
    let fitting = above.fitting(RIGHT, screen);
    let (tiles, columns) = tiles(screen - 2. * RIGHT, ALBUM);
    let photos = Shelf {
        tiles: Some(tiles),
        ..Shelf::new(index, items.len() - albums, Shape::Square)
    };
    let photos = photos.split(columns).map(|row| Shelf {
        start: albums + row.start,
        ..row
    });
    above.split(fitting).chain(photos).collect()
}

/// Whether the titles of a folder are photos or albums with photos.
pub(super) fn are_photos(items: &[Item]) -> bool {
    crate::photos::albums_in(items).is_some()
}

/// How much wider than its place the picture has to be, because a tile shows only the middle of a photo.
pub(super) fn overhang(item: &Item, shape: Shape) -> f32 {
    let ratio = item.primary_image_aspect_ratio.unwrap_or(1.) as f32;
    let is_cut = shape == Shape::Square && matches!(item.kind.as_str(), "Photo" | "Video");
    if is_cut { ratio.clamp(1., 3.) } else { 1. }
}

/// "128 photos"
pub(super) fn count_in(album: &Item) -> Option<String> {
    let count = album.recursive_item_count.or(album.child_count);
    let count = count.filter(|count| *count > 0)?;
    Some(plural!("%{count} photo", "%{count} photos", count = count))
}

/// What an album has in it, and the days of its photos.
pub(super) fn album_facts(items: &[Item], format: &str) -> Vec<String> {
    let count = |is_it: fn(&Item) -> bool| Some(items.iter().filter(|item| is_it(item)).count()).filter(|n| *n > 0);
    let albums = count(|item| item.is_folder);
    let photos = count(|item| item.kind == "Photo");
    let videos = count(|item| !item.is_folder && item.kind != "Photo");
    [
        albums.map(|count| plural!("%{count} album", "%{count} albums", count = count)),
        photos.map(|count| plural!("%{count} photo", "%{count} photos", count = count)),
        videos.map(|count| plural!("%{count} video", "%{count} videos", count = count)),
        days_taken(items, format),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Where the name of an album and what is in it stand. The buttons follow at once.
pub(super) fn space(screen: f32, words: &Words) -> Space {
    let width = f32::min(1300., screen - 2. * RIGHT);
    let mut space = Space {
        top: 110.,
        width,
        height: 0.,
        size: 84.,
        small: 60.,
        most: (width * 0.021) as usize,
        gaps: [22., 44.],
        lines: 0,
        inset: SHADOW,
    };
    space.height = space.plot(words);
    space
}

/// A library with photos: rows of albums, and below them the photos that are in no album.
#[derive(Clone, Copy)]
pub(super) struct Wall {
    /// The cards of the albums and the tiles of the photos, each with how many of them stand in a row.
    parts: [(Cards, usize); 2],
    albums: usize,
    total: usize,
    /// The space for the rows.
    height: f32,
}

impl Wall {
    fn new((screen, bottom): (f32, f32), top: f32, albums: usize, total: usize) -> Self {
        let width = screen - LEFT - 104.;
        Self {
            parts: [fill(width, 380., 28., Cards::of(Shape::Wide)), tiles(width, LIBRARY)],
            albums: albums.min(total),
            total,
            height: bottom - top,
        }
    }

    fn album_rows(&self) -> usize {
        self.albums.div_ceil(self.parts[0].1)
    }

    fn rows(&self) -> usize {
        self.album_rows() + (self.total - self.albums).div_ceil(self.parts[1].1)
    }

    fn row(&self, at: usize) -> usize {
        match at.checked_sub(self.albums) {
            Some(photo) => self.album_rows() + photo / self.parts[1].1,
            None => at / self.parts[0].1,
        }
    }

    /// The titles of a row and the cards that it has.
    fn line(&self, row: usize) -> (Range<usize>, &Cards) {
        let (start, end, (cards, columns)) = match row.checked_sub(self.album_rows()) {
            Some(row) => (self.albums + row * self.parts[1].1, self.total, &self.parts[1]),
            None => (row * self.parts[0].1, self.albums, &self.parts[0]),
        };
        (start.min(end)..(start + columns).min(end), cards)
    }

    pub(super) fn cards(&self, at: usize) -> &Cards {
        &self.parts[usize::from(at >= self.albums)].0
    }

    /// From the first row to this one.
    fn top(&self, row: usize) -> f32 {
        let [albums, photos] = self.parts.map(|(cards, _)| cards.shape.height(cards.width));
        let above = self.album_rows();
        match row.checked_sub(above) {
            Some(row) => {
                let between = if above > 0 { BETWEEN } else { 0. };
                above as f32 * (albums + BELOW) + between + row as f32 * (photos + LIBRARY.1)
            }
            None => row as f32 * (albums + BELOW),
        }
    }

    /// The first row on the screen. The page moves only as far as the selected row needs it to be complete.
    pub(super) fn first(&self, at: usize) -> usize {
        let row = self.row(at);
        let (_, cards) = self.line(row);
        let name = if row < self.album_rows() { NAME } else { RING };
        let end = self.top(row) + cards.shape.height(cards.width) + name;
        (0..row)
            .find(|first| end - self.top(*first) <= self.height)
            .unwrap_or(row)
    }

    /// The rows that are on the screen, also in part.
    fn shown(&self, at: usize) -> Range<usize> {
        let first = self.first(at);
        let top = self.top(first);
        let end = (first..self.rows()).find(|row| self.top(*row) - top >= self.height);
        first..end.unwrap_or(self.rows())
    }

    /// Where a key leads. A key that is held moves faster and faster, as in the other libraries.
    pub(super) fn step(&self, key: &str, at: usize, repeats: usize) -> Step {
        let rows = (1 + repeats / 8).min(6);
        let (row, last) = (self.row(at), self.rows().saturating_sub(1));
        let (titles, cards) = self.line(row);
        let column = at - titles.start;
        let to = |row: usize| {
            // The one that is closest to it, because an album is wider than a photo.
            let middle = (column as f32 + 0.5) * (cards.width + cards.gap);
            let (titles, cards) = self.line(row);
            let column = (middle / (cards.width + cards.gap)) as usize;
            Step::To((titles.start + column).min(titles.end - 1))
        };
        match key {
            "left" if column == 0 => Step::Menu,
            "left" => Step::To(at - 1),
            "right" if at + 1 < titles.end => Step::To(at + 1),
            "up" if row > 0 => to(row.saturating_sub(rows)),
            "down" if row < last => to((row + rows).min(last)),
            "up" if repeats == 0 => Step::Above,
            "down" if repeats == 0 => Step::Below,
            _ => Step::Nowhere,
        }
    }
}

/// The part of a photo that is on the screen: where it starts and its size, as parts of the whole.
fn part_shown(image: Size<f32>, view: Size<f32>, zoom: f32, pan: (f32, f32)) -> [f32; 4] {
    let fit = (view.width / image.width).min(view.height / image.height) * zoom;
    let side = |image: f32, view: f32, pan: f32| {
        let long = image * fit;
        let part = (view / long).min(1.);
        // The middle of the photo is at `pan` from the middle of the screen.
        let start = (0.5 - pan / long - part / 2.).clamp(0., 1. - part);
        (start, part)
    };
    let (x, width) = side(image.width, view.width, pan.0);
    let (y, height) = side(image.height, view.height, pan.1);
    [x, y, width, height]
}

/// A photo that is larger than the screen, with its size and the part of it that is shown.
pub(crate) struct Enlarged {
    image: Arc<RenderImage>,
    ratio: f32,
    part: [f32; 4],
}

impl Enlarged {
    pub(crate) fn new(image: &Arc<RenderImage>, view: Size<Pixels>, zoom: f32, pan: Point<Pixels>) -> Option<Self> {
        let own = image.size(0).map(|side| side.0.max(1) as f32);
        let part = part_shown(own, view.map(f32::from), zoom, (pan.x.into(), pan.y.into()));
        (zoom > 1.).then(|| Self {
            image: image.clone(),
            ratio: own.width / own.height,
            part,
        })
    }
}

/// The buttons over a photo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Press {
    #[default]
    Slideshow,
    Larger,
    Favorite,
    Facts,
    More,
}

/// What the keys do now.
#[derive(Clone, Copy, PartialEq)]
enum Hint {
    Slideshow,
    Larger,
}

/// The lists that open over a photo.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Menu {
    More,
    Edit,
    Facts,
}

/// What the viewer of photos needs only on a TV.
#[derive(Default)]
pub(crate) struct Viewer {
    /// The line with the buttons is open.
    has_line: bool,
    press: Press,
    row: ScrollHandle,
    hint: Option<(Hint, Task<()>)>,
    /// Everything that the server knows about a photo. The list has only a part of it.
    known: Option<Item>,
    asked: Option<Task<()>>,
}

impl Viewer {
    /// Long words in a large interface can make the row longer than the screen.
    fn select(&mut self, presses: &[Press], at: usize) {
        self.press = presses[at];
        // The space between the two sides of the row counts too.
        let has_space = presses[..=at].contains(&Press::Favorite);
        self.row.scroll_to_item(at + usize::from(has_space));
    }
}

impl Desktop {
    /// The layout of a library with photos. As a list with descriptions it has the usual one.
    pub(super) fn tv_wall(&self, window: &Window) -> Option<Wall> {
        let Page::Library(_, _, options) = &self.page else {
            return None;
        };
        let albums = self.content.albums.filter(|_| !options.list && self.tv_total() > 0)?;
        Some(Wall::new(self.tv_size(window), library::TOP, albums, self.tv_total()))
    }

    pub(super) fn tv_draw_wall(&mut self, wall: &Wall, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        self.tv_look_ahead_on(wall, window, cx);
        let at = self.tv.place.at;
        let shown = wall.shown(at);
        let start = wall.top(shown.start);
        let mut parts = Vec::new();
        for (n, row) in shown.enumerate() {
            let (titles, cards) = wall.line(row);
            let items: Vec<_> = titles.clone().map(|at| self.tv_item(at)).collect();
            let is_here = self.tv_selects(Spot::Cards) && titles.contains(&at);
            let y = library::TOP + wall.top(row) - start;
            let names = self.tv_video_names(&items, cards, (LEFT, y));
            let row = Row {
                n,
                seat: Seat::Grid { first: titles.start },
                items,
                selected: is_here.then(|| at - titles.start),
                cards: *cards,
                left: LEFT,
            };
            let row = self.tv_cards(row, window, cx);
            parts.push(div().absolute().left(u(LEFT)).top(u(y)).child(row));
            parts.extend(names);
        }
        parts
    }

    /// Loads the pictures and titles of the next screen, and decodes the pictures of the next two rows.
    fn tv_look_ahead_on(&mut self, wall: &Wall, window: &mut Window, cx: &mut Context<Self>) {
        let shown = wall.shown(self.tv.place.at);
        let last = wall.rows() - 1;
        let start = |row: usize| wall.line(row.min(last)).0.start;
        let end = |row: usize| wall.line(row.min(last)).0.end;
        let near = start(shown.start.saturating_sub(1))..end(shown.end + shown.len());
        if self.tv.near == near {
            return;
        }
        let url = |at: usize| self.tv_art(self.tv_item(at)?, wall.cards(at), window);
        let next = end(shown.end - 1);
        let close = end(shown.end + 1);
        let kept = (near.start..close).filter_map(url).collect();
        let ahead = (next..near.end).filter_map(|at| {
            let screens = (wall.row(at) - shown.start) as f32 / shown.len() as f32;
            Some((screens, url(at)?))
        });
        let ahead = ahead.collect();
        let soon: Vec<_> = (next..close).filter_map(url).collect();
        self.tv_prepare(&soon, window, cx);
        self.tv_keep_pictures(near, kept, ahead, cx);
    }

    /// The names of videos between the photos. They say something, other than the ones of photos.
    pub(super) fn tv_video_names(&self, items: &[Option<&Item>], cards: &Cards, (left, top): (f32, f32)) -> Vec<Div> {
        const HEIGHT: f32 = 76.;
        if cards.text > 0. {
            return Vec::new();
        }
        let videos = items.iter().enumerate().filter_map(|(n, item)| Some((n, (*item)?)));
        let videos = videos.filter(|(_, item)| !matches!(item.kind.as_str(), "Photo" | "PhotoAlbum"));
        let name = |(n, item): (usize, &Item)| {
            let shade = linear_gradient(
                0.,
                linear_color_stop(black().opacity(0.8), 0.),
                linear_color_stop(black().opacity(0.), 1.),
            );
            let end = top + cards.shape.height(cards.width);
            div()
                .absolute()
                .left(u(left + n as f32 * (cards.width + cards.gap)))
                .top(u(end - HEIGHT))
                .w(u(cards.width))
                .h(u(HEIGHT))
                .rounded_b(u(10.))
                .bg(shade)
                .px(u(14.))
                .pb(u(10.))
                .flex()
                .items_end()
                .gap(u(10.))
                .text_size(u(22.))
                .line_height(u(30.))
                .text_color(white())
                .child(Icon::new(IconName::Play).size(u(24.)).flex_none().mb(u(3.)))
                .child(div().min_w_0().truncate().child(browse::card_name(item)))
        };
        videos.map(name).collect()
    }

    /// Whether the open page is an album or a folder with photos.
    pub(super) fn tv_has_photos(&self) -> bool {
        self.tv_opened().is_some_and(|item| match item.kind.as_str() {
            "PhotoAlbum" => true,
            "Folder" => self.content.rows.iter().any(|(_, items)| are_photos(items)),
            _ => false,
        })
    }

    /// The buttons for the open photo. One that cannot do anything is not there.
    fn tv_photo_presses(&self) -> Vec<Press> {
        let Some(photos) = &self.photos else {
            return Vec::new();
        };
        [
            (Press::Slideshow, photos.items.len() > 1),
            (Press::Larger, !photos.has_failed()),
            (Press::Favorite, true),
            (Press::Facts, true),
            (Press::More, !self.tv_photo_more().is_empty()),
        ]
        .into_iter()
        .filter(|(_, is_shown)| *is_shown)
        .map(|(press, _)| press)
        .collect()
    }

    /// Left and Right show other photos as long as nothing lies over the photo. OK or Down opens the line.
    pub(super) fn tv_photo_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_known = matches!(key, "up" | "down" | "left" | "right" | "enter" | "escape");
        if self.media_dialog.is_some() || self.plugins.has_dialog() || !is_known {
            return false;
        }
        let is_held = self.tv.repeats(key) > 0;
        if self.tv.is_late(key) || (key == "enter" && is_held) {
            return true;
        }
        if self.tv.list.is_some() {
            self.tv_list_key(key, window, cx);
            return true;
        }
        let presses = self.tv_photo_presses();
        let Some(photos) = &mut self.photos else {
            return false;
        };
        if photos.is_larger() {
            photos.move_larger(key, window.viewport_size());
            if !photos.is_larger() {
                photos.tv.hint = None;
            }
        } else if photos.tv.has_line {
            let at = presses.iter().position(|press| *press == photos.tv.press).unwrap_or(0);
            match key {
                "left" => photos.tv.select(&presses, at.saturating_sub(1)),
                "right" => photos.tv.select(&presses, (at + 1).min(presses.len() - 1)),
                "enter" => self.tv_press_over_photo(presses[at], window, cx),
                "up" | "escape" => photos.tv.has_line = false,
                _ => {}
            }
        } else {
            match key {
                "enter" | "down" => {
                    photos.stop_slideshow();
                    photos.tv = Viewer {
                        has_line: true,
                        press: presses.first().copied().unwrap_or_default(),
                        known: photos.tv.known.take(),
                        ..Viewer::default()
                    };
                    // The second press of two would start the slideshow.
                    self.tv.moved_at = (key == "enter").then(Instant::now);
                }
                "left" | "right" | "escape" => self.photo_key(key, window, cx),
                _ => {}
            }
        }
        cx.notify();
        true
    }

    fn tv_press_over_photo(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) {
        match press {
            Press::Slideshow => self.photo_key("space", window, cx),
            Press::Larger => {
                if let Some(photos) = &mut self.photos {
                    photos.tv.has_line = false;
                    photos.move_larger("enter", window.viewport_size());
                }
                self.tv_show_hint(Hint::Larger, cx);
            }
            Press::Favorite => self.photo_key("favorite", window, cx),
            Press::Facts => self.tv_open_facts(cx),
            Press::More => self.tv_open_list(Kind::Photo(Menu::More), cx),
        }
    }

    fn tv_show_hint(&mut self, hint: Hint, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HINT).await;
            let _ = this.update(cx, |app, cx| {
                if let Some(photos) = &mut app.photos {
                    photos.tv.hint = None;
                    cx.notify();
                }
            });
        });
        if let Some(photos) = &mut self.photos {
            photos.tv.hint = Some((hint, task));
        }
    }

    /// The slideshow has started or ended.
    pub(crate) fn tv_follow_slideshow(&mut self, is_on: bool, cx: &mut Context<Self>) {
        if let Some(photos) = &mut self.photos {
            photos.tv.has_line = false;
            photos.tv.hint = None;
        }
        if is_on {
            self.tv_show_hint(Hint::Slideshow, cx);
        }
    }

    /// Opens the facts of the photo. The list knows most of them, and the server sends the rest.
    pub(crate) fn tv_open_facts(&mut self, cx: &mut Context<Self>) {
        self.tv_open_list(Kind::Photo(Menu::Facts), cx);
        self.tv_ask_facts(cx);
    }

    /// Another photo is open. If its facts are on the screen, the server has to send the rest of them.
    pub(crate) fn tv_follow_photo(&mut self, cx: &mut Context<Self>) {
        let facts = Kind::Photo(Menu::Facts);
        if self.tv.list.as_ref().is_some_and(|list| list.kind == facts) {
            self.tv_ask_facts(cx);
        }
    }

    fn tv_ask_facts(&mut self, cx: &mut Context<Self>) {
        let (Some(photos), Some(client)) = (&mut self.photos, self.client.clone()) else {
            return;
        };
        let id = photos.current().id.clone();
        if photos.tv.known.as_ref().is_some_and(|known| known.id == id) {
            return;
        }
        let task = cx.background_spawn(async move { client.item(&id).map(|item| with_size(&client, item)) });
        photos.tv.asked = Some(cx.spawn(async move |this, cx| {
            let item = task.await;
            let _ = this.update(cx, |app, cx| {
                match (item, &mut app.photos) {
                    (Ok(item), Some(photos)) => photos.tv.known = Some(item),
                    (Err(e), Some(_)) => app.notice = e.to_string(),
                    _ => {}
                }
                cx.notify();
            });
        }));
    }

    /// The facts of the open photo, and the words that somebody has written about it.
    pub(super) fn tv_photo_facts(&self, scroll: &ScrollHandle) -> AnyElement {
        let paint = &self.tv.paint;
        let ui = &self.settings.ui;
        let item = self.photos.as_ref().map(|photos| {
            let current = photos.current();
            photos
                .tv
                .known
                .as_ref()
                .filter(|known| known.id == current.id)
                .unwrap_or(current)
        });
        let mut rows = item.map_or_else(Vec::new, |item| facts(item, &ui.date_format, clock_format()));
        if let Some(item) = item {
            let about = item.overview.clone().map(browse::overview_text).unwrap_or_default();
            let about = [(texts!("Description"), about), (texts!("Tags"), item.tags.join(", "))];
            rows.extend(about.into_iter().filter(|(_, text)| !text.trim().is_empty()));
        }
        let rows = rows.into_iter().map(|(name, value)| {
            let name = div().text_size(u(24.)).line_height(u(32.)).child(t(name));
            let value = div().text_size(u(29.)).line_height(u(40.)).child(value);
            div().pb(u(18.)).child(name.text_color(paint.dim(0.55))).child(value)
        });
        div()
            .id("tv-facts")
            .flex_1()
            .min_h_0()
            .mx(u(32.))
            .overflow_y_scroll()
            .track_scroll(scroll)
            .children(rows)
            .into_any_element()
    }

    pub(super) fn tv_photo_title(&self, menu: Menu) -> String {
        match menu {
            Menu::More => self
                .photos
                .as_ref()
                .map(|photos| photos.current().name.clone())
                .unwrap_or_default(),
            Menu::Edit => t!("Edit").into(),
            Menu::Facts => t!("Facts").into(),
        }
    }

    /// The lines of a list over a photo. The facts have none.
    pub(super) fn tv_photo_lines(&self, menu: Menu) -> Vec<Line> {
        match menu {
            Menu::More => self.tv_photo_more(),
            Menu::Edit => {
                let line = |(name, icon): (&'static str, IconName)| self.tv_photo_action(name, icon);
                self.tv_photo_edits().into_iter().map(line).collect()
            }
            Menu::Facts => Vec::new(),
        }
    }

    fn tv_photo_action(&self, name: &'static str, icon: IconName) -> Line {
        let item = self.photos.as_ref().map(|photos| photos.current().clone());
        Line {
            icon: Some(icon),
            ..Line::new(t(name), move |app, window, cx| {
                app.tv.list = None;
                app.media_action(name, item.clone().into_iter().collect(), false, window, cx);
            })
        }
    }

    fn tv_photo_edits(&self) -> Vec<(&'static str, IconName)> {
        let Some(photos) = &self.photos else {
            return Vec::new();
        };
        let mut actions = self.manage_actions(std::slice::from_ref(photos.current()), false);
        // The form with all fields is for a computer or a phone.
        actions.retain(|(name, _)| !matches!(*name, "Delete" | "Edit metadata"));
        actions
    }

    fn tv_photo_more(&self) -> Vec<Line> {
        let Some(photos) = &self.photos else {
            return Vec::new();
        };
        let item = photos.current();
        let album = item.album_id.clone().zip(item.album.clone());
        let album = album.filter(|(id, name)| !id.is_empty() && !name.is_empty());
        let album = album.map(|(id, name)| Line {
            icon: Some(IconName::Image),
            ..Line::new(&t!("Go to %{name}", name = name), move |app, _, cx| {
                app.tv.list = None;
                app.close_photos(cx);
                if app.page != Page::Details(id.clone()) {
                    app.open(id.clone(), cx);
                }
            })
        });
        let turn = |name: &str, icon: IconName, key: &'static str| Line {
            icon: Some(icon),
            ..Line::new(name, move |app, window, cx| {
                app.tv.list = None;
                app.photo_key(key, window, cx);
            })
        };
        let place = photos.place();
        let first = (place.0 > 0).then(|| turn(t!("First photo"), IconName::ChevronsLeft, "home"));
        let last = (place.0 + 1 < place.1).then(|| turn(t!("Last photo"), IconName::ChevronsRight, "end"));
        let download = can_download().then(|| self.tv_photo_action(texts!("Download"), IconName::Download));
        let edit = (!self.tv_photo_edits().is_empty()).then(|| Line {
            icon: Some(IconName::Pencil),
            ..Line::new(t!("Edit"), |app, _, cx| app.tv_open_list(Kind::Photo(Menu::Edit), cx))
        });
        let delete = item
            .can_delete
            .then(|| self.tv_photo_action(texts!("Delete"), IconName::Trash));
        let mut lines: Vec<_> = album.into_iter().chain(first).chain(last).collect();
        lines.extend(apart(download.into_iter().chain(edit).chain(delete)));
        let plugins = self.plugins.buttons("details", item).map(|(id, name)| Line {
            icon: Some(IconName::Puzzle),
            ..Line::new(name, move |app, _, _| {
                app.tv.list = None;
                if let Some(photos) = &app.photos {
                    app.plugins.press_button(id, photos.current());
                }
            })
        });
        lines.extend(apart(plugins));
        lines
    }

    /// Everything that lies over a photo on a TV.
    pub(crate) fn tv_photo(&mut self, larger: Option<Enlarged>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.tv_follow_look(self.tv_player_paint());
        let side = |side: Pixels| side / window.rem_size() * 32.;
        let size = window.viewport_size();
        self.tv.screen = (side(size.width), side(size.height));
        let lines = self.tv_keep_line(cx);
        let paint = self.tv.paint;
        let mut parts = Vec::new();
        let open = self.tv.list.as_ref().map(|list| list.kind);
        let Some(photos) = &self.photos else {
            return div();
        };
        if photos.tv.has_line && open != Some(Kind::Photo(Menu::Facts)) {
            // A gradient has two colors only.
            let (_, height) = self.tv.screen;
            let shade = |angle: f32, from: f32, to: f32| {
                let stops = [(from, 0.), (to, 1.)].map(|(dark, at)| linear_color_stop(black().opacity(dark), at));
                let shade = div().absolute().left_0().right_0();
                shade.bg(linear_gradient(angle, stops[0], stops[1]))
            };
            parts.push(shade(180., 0.7, 0.).top_0().h(u(height * 0.2)).into_any_element());
            parts.push(shade(0., 0.85, 0.45).bottom_0().h(u(height * 0.16)).into_any_element());
            let above = shade(0., 0.45, 0.).bottom(u(height * 0.16)).h(u(height * 0.16));
            parts.push(above.into_any_element());
            parts.push(self.tv_photo_top(cx));
            parts.push(self.tv_photo_buttons(open.is_none(), cx));
        }
        if let Some(Enlarged { image, ratio, part }) = larger {
            parts.push(self.tv_photo_place(image, ratio, part));
        }
        // The key "Next" of a remote shows another photo in its usual size.
        let hint = photos.tv.hint.as_ref().map(|(hint, _)| *hint);
        if let Some(hint) = hint.filter(|hint| *hint == Hint::Slideshow || photos.is_larger()) {
            let text = match hint {
                Hint::Slideshow => t!("Slideshow, a new photo every 5 seconds. OK stops it."),
                Hint::Larger => t!("OK makes it larger, the arrows move it, Back shows all of it."),
            };
            let line = div()
                .absolute()
                .left(u(RIGHT))
                .bottom(u(54.))
                .max_w(u(self.tv.screen.0 - 2. * RIGHT - SMALL.0 - 40.))
                .px(u(30.))
                .py(u(18.))
                .rounded(u(16.))
                .bg(rgba(0x181818eb))
                .text_color(white())
                .text_size(u(28.))
                .line_height(u(40.))
                .child(text);
            parts.push(line.into_any_element());
        }
        if open.is_some() {
            let veil = div().absolute().inset_0().occlude().bg(rgba(0x00000080));
            parts.push(veil.into_any_element());
            parts.push(self.tv_list(lines, cx));
        }
        if !self.notice.is_empty() {
            parts.push(self.tv_toast(&self.notice, 54.));
        }
        div().absolute().inset_0().text_color(paint.ink).children(parts)
    }

    /// The album and the time of the photo at the left side, the clock and its place in the album at the right one.
    fn tv_photo_top(&self, cx: &mut Context<Self>) -> AnyElement {
        const TITLE: &str = "skinHeader osdHeader > headerTop > headerLeft > <h3 pageTitle";
        const CLOCK: &str = "skinHeader osdHeader > headerTop > headerRight > headerClock";
        let Some(photos) = &self.photos else {
            return div().into_any_element();
        };
        let item = photos.current();
        let name = item
            .album
            .clone()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| item.name.clone());
        let time = date_taken(item, &self.settings.ui.date_format, clock_format()).unwrap_or_default();
        let clock = jiff::Zoned::now().strftime(clock_format()).to_string();
        let (at, count) = photos.place();
        let place = if count > 1 {
            t!(
                "%{number} of %{count}",
                number = grouped(at + 1),
                count = grouped(count)
            )
        } else {
            String::new()
        };
        let key = key((&name, &time, &clock, &place));
        self.tv_part(("photo-top", 0), key, (self.tv.screen.0, 160.), cx, move || {
            move |app, _, _| {
                let paint = &app.tv.paint;
                let line = |size: f32, height: f32| div().text_size(u(size)).line_height(u(height)).truncate();
                let look = |line: Div, look| {
                    let mut line = app.styles.look(line, look);
                    readable(line.text_style(), paint.paper.l);
                    line
                };
                let small = |text: &String| line(26., 36.).text_color(paint.dim(0.72)).child(text.clone());
                let name = line(40., 54.).font_weight(FontWeight::SEMIBOLD).child(name.clone());
                let clock = line(32., 44.).font_weight(FontWeight::MEDIUM).child(clock.clone());
                let left = div().flex_1().min_w_0().child(look(name, TITLE));
                let right = div().flex_none().text_right().child(look(clock, CLOCK));
                div()
                    .size_full()
                    .px(u(RIGHT))
                    .pt(u(54.))
                    .flex()
                    .gap(u(96.))
                    .child(left.child(small(&time).mt(u(4.))))
                    .child(right.child(small(&place).mt(u(6.))))
                    .into_any_element()
            }
        })
    }

    fn tv_photo_buttons(&self, is_free: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(photos) = &self.photos else {
            return div().into_any_element();
        };
        let presses = self.tv_photo_presses();
        let selected = presses.iter().position(|press| *press == photos.tv.press);
        let selected = selected.or(Some(0)).filter(|_| is_free);
        let handle = photos.tv.row.clone();
        let is_favorite = photos.current().user_data.is_favorite;
        let shown: Vec<_> = presses.iter().map(|press| *press as usize).collect();
        let key = key((shown, selected, is_favorite));
        let size = (self.tv.screen.0 - 2. * (RIGHT - SHADOW), BUTTON + 2. * SHADOW);
        let row = self.tv_part(("photo-buttons", 0), key, size, cx, move || {
            move |app, _, cx| {
                const LOOK: &str = "#videoOsdPage page libraryPage > videoOsdBottom videoOsdBottom-maincontrols > osdControls > buttons focuscontainer-x > <button paper-icon-button-light autoSize";
                let piece = |press: Press| {
                    let (icon, name) = match press {
                        Press::Slideshow => (IconName::Play, t!("Slideshow")),
                        Press::Larger => (IconName::ZoomIn, t!("Larger")),
                        Press::Favorite => (IconName::Heart, ""),
                        Press::Facts => (IconName::Info, t!("Facts")),
                        Press::More => (IconName::Ellipsis, ""),
                    };
                    let mut piece = Piece::new(Some((icon, 32.)), name.to_owned());
                    piece.is_on = press == Press::Favorite && is_favorite;
                    piece
                };
                let mut row = Vec::new();
                for (n, press) in presses.iter().enumerate() {
                    let press = *press;
                    if press == Press::Favorite {
                        row.push(div().flex_1());
                    }
                    let is_selected = selected == Some(n);
                    let mut line = app.tv_button(&piece(press), is_selected, BUTTON, LOOK);
                    // The photo below can be white.
                    if solid(line.style()).is_none_or(|color| color.a < 0.5) {
                        line = line.bg(rgba(0x3c3c3ccc));
                    }
                    row.push(line.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |app, _, window, cx| {
                            if let Some(photos) = &mut app.photos {
                                photos.tv.press = press;
                            }
                            app.tv_press_over_photo(press, window, cx);
                            cx.notify();
                        }),
                    ));
                }
                div()
                    .id("photo-buttons")
                    .size_full()
                    .p(u(SHADOW))
                    .overflow_x_scroll()
                    .track_scroll(&handle)
                    .flex()
                    .gap(u(16.))
                    .children(row)
                    .into_any_element()
            }
        });
        let place = div().absolute().left(u(RIGHT - SHADOW)).bottom(u(END - SHADOW));
        place.child(row).into_any_element()
    }

    /// The whole photo in small, with a frame around the part that is on the screen.
    fn tv_photo_place(&self, image: Arc<RenderImage>, ratio: f32, [x, y, width, height]: [f32; 4]) -> AnyElement {
        let wide = SMALL.0.min(SMALL.1 * ratio);
        let high = wide / ratio;
        let frame = div()
            .absolute()
            .left(u(x * wide))
            .top(u(y * high))
            .w(u((width * wide).max(12.)))
            .h(u((height * high).max(12.)))
            .border(u(4.))
            .rounded(u(6.))
            .border_color(white());
        let shadow = BoxShadow {
            offset: point(px(0.), px(4.)),
            blur_radius: px(20.),
            spread_radius: px(0.),
            color: black(),
            inset: false,
        };
        div()
            .absolute()
            .right(u(RIGHT))
            .bottom(u(54.))
            .w(u(wide))
            .h(u(high))
            .rounded(u(10.))
            .shadow(vec![shadow])
            .child(img(image).size_full().rounded(u(10.)))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(u(10.))
                    .border(u(2.))
                    .border_color(white().opacity(0.35)),
            )
            .child(frame)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Item, LEFT, NAME, RIGHT, Shape, Step, Wall, album_facts, album_rows, count_in, overhang, part_shown, tiles,
    };
    use gpui_kit::size;
    use serde_json::json;

    const SCREEN: (f32, f32) = (2260., 1271.);

    fn wall(albums: usize, total: usize) -> Wall {
        Wall::new(SCREEN, 236., albums, total)
    }

    fn items(kinds: &[(&str, &str)]) -> Vec<Item> {
        let item = |(kind, date): &(&str, &str)| {
            let is_folder = matches!(*kind, "PhotoAlbum" | "Folder");
            json!({"Type": kind, "IsFolder": is_folder, "PremiereDate": date})
        };
        let items = kinds.iter().map(item);
        items.map(|item| serde_json::from_value(item).unwrap()).collect()
    }

    #[test]
    fn albums_stand_above_the_photos() {
        let wall = wall(7, 47);
        assert_eq!(wall.parts.map(|(_, columns)| columns), [5, 8]);
        assert_eq!((wall.album_rows(), wall.rows()), (2, 7));
        let titles = |row| wall.line(row).0;
        assert_eq!(
            [titles(0), titles(1), titles(2), titles(6)],
            [0..5, 5..7, 7..15, 39..47]
        );
        assert_eq!([0, 6, 7, 14, 15].map(|at| wall.row(at)), [0, 1, 2, 2, 3]);
        assert_eq!((wall.cards(6).shape, wall.cards(7).shape), (Shape::Wide, Shape::Square));
        // Everything is on the screen, and a row starts below the one before.
        for row in 0..wall.rows() {
            let (titles, cards) = wall.line(row);
            let right = LEFT + titles.len() as f32 * (cards.width + cards.gap) - cards.gap;
            assert!(right <= SCREEN.0 - 60., "{row}: {right}");
            let end = wall.top(row) + cards.shape.height(cards.width);
            let end = end + if row < 2 { NAME } else { 0. };
            assert!(row + 1 == wall.rows() || end < wall.top(row + 1), "{row}");
        }
        assert_eq!((super::Wall::new(SCREEN, 236., 9, 3).rows(), wall.albums), (1, 7));
    }

    #[test]
    fn the_page_moves_only_as_far_as_the_selection_needs_it() {
        let wall = wall(7, 1007);
        assert_eq!([0, 6, 7].map(|at| wall.first(at)), [0, 0, 0]);
        let mut last = 0;
        for row in 0..wall.rows() {
            let (titles, cards) = wall.line(row);
            let first = wall.first(titles.start);
            let end = wall.top(row) + cards.shape.height(cards.width) - wall.top(first);
            assert!(
                first >= last && first <= row && end <= wall.height,
                "{row}: {first} {end}"
            );
            assert!(wall.shown(titles.start).contains(&row));
            last = first;
        }
        // A very large interface has no room for a whole row, and the selected one is on the screen all the same.
        let small = Wall::new((1130., 400.), 236., 7, 1007);
        for row in 0..small.rows() {
            assert_eq!(small.first(small.line(row).0.start), row);
        }
    }

    #[test]
    fn keys_go_from_the_albums_to_the_photo_below() {
        let wall = wall(7, 47);
        let go = |key, at| wall.step(key, at, 0);
        assert_eq!(
            [go("left", 0), go("left", 5), go("left", 7)],
            [Step::Menu, Step::Menu, Step::Menu]
        );
        assert_eq!(
            [go("right", 0), go("right", 4), go("right", 6)],
            [Step::To(1), Step::Nowhere, Step::Nowhere]
        );
        assert_eq!([go("down", 4), go("up", 6)], [Step::To(6), Step::To(1)]);
        // The second album is above the third photo, and the last photo of the row is below no album.
        assert_eq!(
            [go("down", 6), go("up", 9), go("up", 14)],
            [Step::To(9), Step::To(6), Step::To(6)]
        );
        assert_eq!([go("down", 46), go("up", 2)], [Step::Below, Step::Above]);
        // The last row can be shorter.
        assert_eq!(self::wall(0, 11).step("down", 7, 0), Step::To(10));
        // A key that is held gets faster and stays on the page.
        let held = |key, at| wall.step(key, at, 20);
        assert_eq!([held("down", 7), held("up", 46)], [Step::To(31), Step::To(22)]);
        assert_eq!([held("down", 46), held("up", 0)], [Step::Nowhere, Step::Nowhere]);
    }

    #[test]
    fn the_small_picture_shows_the_part_on_the_screen() {
        let view = size(1920., 1080.);
        let part = |width: f32, height: f32, zoom, pan| {
            let part = part_shown(size(width, height), view, zoom, pan);
            part.map(|side| (side * 1000.).round() / 1000.)
        };
        // The photo is 1620 wide on the screen, and 3240 when it is twice as large.
        assert_eq!(part(6000., 4000., 2., (0., 0.)), [0.204, 0.25, 0.593, 0.5]);
        assert_eq!(part(6000., 4000., 2., (660., 540.)), [0., 0., 0.593, 0.5]);
        assert_eq!(part(6000., 4000., 2., (-660., -540.)), [0.407, 0.5, 0.593, 0.5]);
        // One that is higher than wide still fits between the sides.
        assert_eq!(part(2000., 3000., 2., (0., 0.)), [0., 0.25, 1., 0.5]);
        assert_eq!(part(3840., 500., 8., (0., 0.)), [0.438, 0.23, 0.125, 0.54]);
    }

    #[test]
    fn an_album_says_what_is_in_it() {
        let _english = jfc_text::set_language("en", Vec::new());
        let facts = |kinds: &[(&str, &str)]| album_facts(&items(kinds), "%Y-%m-%d");
        let noon = |day: &str| format!("{day}T12:00:00Z");
        let days = [noon("2024-06-14"), noon("2024-06-29")];
        assert_eq!(
            facts(&[
                ("Photo", &days[1]),
                ("PhotoAlbum", ""),
                ("Photo", &days[0]),
                ("Video", "")
            ]),
            ["1 album", "2 photos", "1 video", "2024-06-14 to 2024-06-29"]
        );
        assert_eq!(facts(&[("Photo", "")]), ["1 photo"]);
        let count = |item: serde_json::Value| count_in(&serde_json::from_value(item).unwrap());
        let album = json!({"Type": "PhotoAlbum", "ChildCount": 3, "RecursiveItemCount": 128});
        assert_eq!(count(album).unwrap(), "128 photos");
        assert_eq!(count(json!({"Type": "PhotoAlbum", "ChildCount": 0})), None);
    }

    #[test]
    fn an_album_shows_other_albums_first() {
        let kinds = [vec![("Folder", ""); 6], vec![("Photo", ""); 20]].concat();
        for (screen, columns) in [(SCREEN.0, [5, 8]), (1130., [2, 4])] {
            let rows = album_rows(3, &items(&kinds), screen);
            let mut next = 0;
            for row in &rows {
                let columns = columns[usize::from(row.start >= 6)];
                assert!(row.index == 3 && row.start == next && row.len <= columns && row.title.is_none());
                assert!(
                    row.width() <= screen - 2. * RIGHT && row.fitting(RIGHT, screen) >= columns,
                    "{screen}"
                );
                assert_eq!(row.tiles.is_some(), row.start >= 6);
                next += row.len;
            }
            assert_eq!(next, 26);
            let (albums, photos) = (&rows[0], &rows[rows.len() - 1]);
            assert_eq!([0, 1].map(|at| albums.across(at, photos)), [0, 2]);
            assert_eq!([1, 3].map(|at| photos.across(at, albums)), [0, 2]);
            assert_eq!([0, 1, 3].map(|at| photos.across(at, photos)), [0, 1, 3]);
        }
        assert_eq!(album_rows(0, &items(&[("Photo", "")]), SCREEN.0).len(), 1);
    }

    #[test]
    fn tiles_fill_the_width_and_their_pictures_are_large_enough() {
        for (width, columns) in [(2068., 8), (1980., 8), (1000., 4), (300., 1)] {
            let (cards, n) = tiles(width, super::ALBUM);
            let taken = n as f32 * (cards.width + cards.gap) - cards.gap;
            assert!(
                n == columns && taken <= width && taken > width - n as f32,
                "{width}: {n} {taken}"
            );
        }
        let photo = |ratio: f32| {
            let item = json!({"Type": "Photo", "PrimaryImageAspectRatio": ratio});
            overhang(&serde_json::from_value(item).unwrap(), Shape::Square)
        };
        // The server makes a picture as wide as it is asked for, and a tile is as high as that.
        assert_eq!([photo(1.5), photo(0.7), photo(8.)], [1.5, 1., 3.]);
    }
}
