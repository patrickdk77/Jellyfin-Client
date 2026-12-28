//! Songs in a list with one line for each, and what the pages of music and books have of their own.
use super::{
    card::{Cards, Seat, Second, Shape, length, text_line},
    home::{Fact, PLOT_LINE, Shelf, Space, Words, plot},
    list::{Line, apart},
    title::{Piece, SHADOW},
    *,
};
use crate::{player::timestamp, reader};
use std::hash::Hash;

/// The height of a line, and how far what stands in it is from its sides.
pub(super) const HEIGHT: f32 = 88.;
pub(super) const INSET: f32 = 32.;
/// How wide the lines are in an album, in a list of songs from different albums, and in a library.
const IN_ALBUM: f32 = 1560.;
const IN_LIST: f32 = 2068.;
pub(super) const IN_LIBRARY: f32 = 1700.;
/// The first line of a list on the page of a title starts there, or lower if the buttons need the room.
const TOP: f32 = 532.;
/// The pictures of the pages. They start at `PICTURE_TOP`, and a row of cards starts that far below them.
pub(super) const PICTURE: f32 = 330.;
const PICTURE_TOP: f32 = 150.;
const BELOW_PICTURE: f32 = 71.;
/// The cover in the line of a song.
pub(super) const COVER: Cards = Cards {
    shape: Shape::Square,
    width: 64.,
    gap: 0.,
    text: 0.,
    shift: 0.,
    is_season: false,
    second: Second::Usual,
};
/// How many songs of a library follow the one that the user has chosen. They play for days.
const MOST: usize = 1000;

/// Whether the page of a title is one of these.
pub(super) fn is_music(item: &Item) -> bool {
    match item.kind.as_str() {
        "MusicAlbum" | "MusicArtist" | "Audio" | "AudioBook" | "Book" => true,
        "Playlist" => item.media_type == "Audio",
        _ => false,
    }
}

/// Whether a playlist has only what one can hear. The others show their covers.
pub(super) fn are_songs(items: &[Item]) -> bool {
    !items.is_empty() && items.iter().all(|item| item.media_type == "Audio")
}

/// The albums of an artist, the last one first. The ones without a year come at the end.
pub(super) fn newest_first(albums: &mut [Item]) {
    albums.sort_by_key(|album| std::cmp::Reverse(album.production_year));
}

/// Who has written a book.
pub(super) fn authors(item: &Item) -> String {
    let people = item.people.iter().filter(|person| person.kind == "Author");
    let authors: Vec<_> = people.map(|person| person.name.as_str()).collect();
    if authors.is_empty() {
        item.album_artist.clone().unwrap_or_default()
    } else {
        authors.join(", ")
    }
}

/// The song that plays has the entry of a playlist too, because a list can have the same song twice.
fn is_same(item: &Item, playing: &Item) -> bool {
    let entries = item.playlist_item_id.as_ref().zip(playing.playlist_item_id.as_ref());
    item.id == playing.id && entries.is_none_or(|(entry, other)| entry == other)
}

/// The song at this place and what comes after it. In a playlist that can be a film, in other lists only songs are
/// meant.
fn from_here(items: &[Item], at: usize, is_playlist: bool) -> Vec<Item> {
    let items = items.iter().skip(at);
    let is_there = |item: &&Item| item.location_type.as_deref() != Some("Virtual");
    let items = items.filter(|item| is_there(item) && (is_playlist || item.kind == "Audio"));
    items.cloned().collect()
}

/// Where an album goes on with another disc: the place of its first song, and its number. A line with that number
/// comes before the song.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Discs(Vec<(usize, i32)>);

#[derive(Debug, PartialEq)]
enum Entry {
    Song(usize),
    Disc(i32),
}

impl Discs {
    pub(super) fn of(items: &[Item]) -> Self {
        let pairs = items.windows(2).enumerate();
        let discs = pairs.filter_map(|(n, pair)| {
            let disc = pair[1].parent_index_number?;
            (pair[0].parent_index_number != Some(disc)).then_some((n + 1, disc))
        });
        Self(discs.collect())
    }

    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    /// The line of a song.
    fn line(&self, at: usize) -> usize {
        at + self.0.iter().filter(|(first, _)| *first <= at).count()
    }

    /// What stands in a line.
    fn entry(&self, line: usize) -> Entry {
        let before = self.0.iter().enumerate();
        let before = before.take_while(|(n, (first, _))| first + n <= line).last();
        match before {
            Some((n, (first, disc))) if first + n == line => Entry::Disc(*disc),
            Some((n, _)) => Entry::Song(line - n - 1),
            None => Entry::Song(line),
        }
    }
}

/// The first letter of a song as the server sorts them. Its other names start with the number of the song.
pub(super) fn first_letter(item: &Item) -> char {
    let first = jfc_text::sort_key(&item.name).chars().next().unwrap_or('#');
    match first.to_ascii_uppercase() {
        letter if letter.is_ascii_uppercase() => letter,
        other if other.is_ascii() => '#',
        // These come after Z.
        _ => '~',
    }
}

/// How many songs come before the ones with a letter. The server can only count names by the number of the song, so
/// this looks at a few of them. `limit` is the letter, or the one after it in the reversed order.
pub(super) fn count_before<E>(
    total: usize,
    limit: char,
    is_descending: bool,
    mut song: impl FnMut(usize) -> Result<Option<Item>, E>,
) -> Result<usize, E> {
    let (mut low, mut high) = (0, total);
    while low < high {
        let middle = (low + high) / 2;
        let letter = song(middle)?.map(|song| first_letter(&song));
        if letter.is_some_and(|letter| (letter < limit) != is_descending) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    Ok(low)
}

/// Where the words stand on these pages. The buttons follow them.
pub(super) fn space((screen, bottom): (f32, f32), words: &Words) -> Space {
    let top = if words.above.is_empty() { PICTURE_TOP } else { 106. };
    let width = f32::min((screen * 0.521).max(1000.), screen - 2. * RIGHT);
    let mut space = Space {
        top,
        width,
        height: 0.,
        size: 84.,
        small: 60.,
        most: (width * 0.021) as usize,
        gaps: [22., 20.],
        lines: 4,
        inset: SHADOW,
    };
    let plot = match space.plot_lines(words) {
        0 => -space.gaps[1],
        lines => lines as f32 * PLOT_LINE,
    };
    let end = space.plot(words) + plot + 44.;
    // A large interface leaves less space, and the buttons are what matters.
    space.height = end.min(bottom - 116.);
    space.top = top.min((space.height - 200.).max(48.));
    space
}

/// Where the rows start. `buttons` is where the buttons end, and `picture` the height of the picture next to them.
pub(super) fn rows_start(bottom: f32, buttons: f32, has_songs: bool, picture: Option<f32>) -> f32 {
    let (usual, least) = if has_songs {
        (TOP.max(buttons + 104.), 3. * HEIGHT)
    } else {
        let below = picture.map_or(0., |height| PICTURE_TOP + height + BELOW_PICTURE);
        (below.max(buttons + 78.), 480.)
    };
    usual.min(bottom - least).max(buttons + 34.)
}

/// How far the user is in a book, for the button that goes on with it: a part of it, or the page of a comic or a PDF.
/// Only the reader knows how many pages these have.
fn place_in_book(item: &Item) -> (Option<f32>, String) {
    let ticks = item.user_data.playback_position_ticks;
    let path = item.raw.get("Path").and_then(|path| path.as_str());
    match path.and_then(|path| path.rsplit_once('.')) {
        _ if ticks <= 0 => (None, String::new()),
        Some((_, ending)) if ending.eq_ignore_ascii_case("epub") => {
            let part = (ticks as f64 / reader::TEXT_TICKS).min(1.);
            (Some(part as f32), percent((part * 100.).floor()))
        }
        Some(_) => (
            None,
            t!(
                "Page %{number}",
                number = grouped((ticks / reader::PAGE_TICKS) as usize + 1)
            ),
        ),
        None => (None, String::new()),
    }
}

/// What the line of a song shows.
#[derive(Hash)]
struct Song {
    /// Its number in the album. Without one the line has a cover.
    number: Option<SharedString>,
    name: SharedString,
    by: SharedString,
    time: SharedString,
    is_favorite: bool,
    is_playing: bool,
    is_selected: bool,
}

impl Song {
    fn new(item: &Item, at: usize, has_cover: bool, playing: Option<&Item>, is_selected: bool) -> Self {
        let own = [item.artists.join(", "), item.album.clone().unwrap_or_default()];
        let [mut artist, album] = own;
        let leader = item.album_artist.clone().unwrap_or_default();
        if has_cover && artist.is_empty() {
            artist = leader;
        } else if !has_cover && artist == leader {
            // The name of the page says it.
            artist.clear();
        }
        let by = [artist, if has_cover { album } else { String::new() }];
        let by: Vec<_> = by.into_iter().filter(|part| !part.is_empty()).collect();
        let number = item
            .index_number
            .map_or_else(|| (at + 1).to_string(), |number| number.to_string());
        Self {
            number: (!has_cover).then(|| number.into()),
            name: item.name.clone().into(),
            by: by.join(", ").into(),
            time: item.duration().map(timestamp).unwrap_or_default().into(),
            is_favorite: item.user_data.is_favorite,
            is_playing: playing.is_some_and(|playing| is_same(item, playing)),
            is_selected,
        }
    }

    /// Paints everything in the line in one go, because a list has many lines and all of them move when it scrolls.
    fn paint(
        &self,
        line: Bounds<Pixels>,
        image: Option<Arc<Image>>,
        base: &TextStyle,
        paint: &Paint,
        window: &mut Window,
        cx: &mut App,
    ) {
        const GAP: f32 = 30.;
        const TIME: f32 = 80.;
        const SIGN: f32 = 34.;
        const SIDE: f32 = 28.;
        let rem = window.rem_size();
        let p = |pixels: f32| u(pixels).to_pixels(rem);
        let is_blue = self.is_playing && !self.is_selected;
        let dim = |strength: f32| match (self.is_selected, is_blue) {
            (true, _) => paint.on_fill.opacity(0.78),
            (_, true) => paint.playing,
            _ => paint.dim(strength),
        };
        let square = |left: Pixels, side: f32| {
            let top = line.center().y - p(side / 2.);
            Bounds::new(point(left, top), size(p(side), p(side)))
        };
        // Everything but the name has the usual weight on the selected line too.
        let small = |color: Hsla| TextStyle {
            color,
            font_weight: FontWeight::NORMAL,
            ..base.clone()
        };
        let text = |text: &SharedString, style: &TextStyle, height: f32, width: Option<Pixels>, window: &Window| {
            text_line(text, style, p(height), width, window)
        };
        let show = |text: ShapedLine, left: Pixels, window: &mut Window, cx: &mut App| {
            let top = line.center().y - p(20.5);
            let _ = text.paint(point(left, top), p(41.), TextAlign::Left, None, window, cx);
        };

        let left = line.left() + p(INSET);
        let name = match &self.number {
            Some(number) => {
                if self.is_playing {
                    let place = square(left, SIGN);
                    let _ = window.paint_svg(
                        place,
                        IconName::AudioLines.path(),
                        None,
                        TransformationMatrix::unit(),
                        dim(0.5),
                        cx,
                    );
                } else {
                    let number = text(number, &small(dim(0.5)), 28., None, window);
                    show(number, left, window, cx);
                }
                left + p(46. + GAP)
            }
            None => {
                self.paint_cover(square(left, COVER.width), image, paint, window, cx);
                left + p(COVER.width + GAP)
            }
        };

        let time = text(&self.time, &small(dim(0.6)), 27., None, window);
        let right = line.right() - p(INSET);
        let start = right - time.width().max(p(TIME));
        let end = right - time.width();
        show(time, end, window, cx);
        let heart = square(start - p(GAP + SIDE), SIDE);
        if self.is_favorite {
            let color = if is_blue { paint.playing } else { base.color };
            let shape: &[u8] = include_bytes!("../../assets/heart.svg");
            let unit = TransformationMatrix::unit();
            let _ = window.paint_svg(heart, "heart.svg".into(), Some(shape), unit, color, cx);
        }
        let mut end = heart.left() - p(GAP);
        if !self.by.is_empty() {
            let width = (line.size.width * 0.4).min(p(680.));
            let color = if self.is_selected { dim(0.) } else { paint.dim(0.55) };
            let by = text(&self.by, &small(color), 27., Some(width), window);
            show(by, end - width, window, cx);
            end -= width + p(GAP);
        }
        let mut style = base.clone();
        if is_blue {
            style.color = paint.playing;
        }
        let width = (end - name).max(px(0.));
        let line = text(&self.name, &style, 30., Some(width), window);
        show(line, name, window, cx);
    }

    fn paint_cover(
        &self,
        place: Bounds<Pixels>,
        image: Option<Arc<Image>>,
        paint: &Paint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let rem = window.rem_size();
        let corners = Corners::all(u(8.).to_pixels(rem));
        let icon = |icon: IconName, color: Hsla, window: &mut Window, cx: &App| {
            let side = u(34.).to_pixels(rem);
            let place = Bounds::centered_at(place.center(), size(side, side));
            let _ = window.paint_svg(place, icon.path(), None, TransformationMatrix::unit(), color, cx);
        };
        let ink = if self.is_selected { paint.on_fill } else { paint.ink };
        window.paint_quad(fill(place, ink.opacity(0.1)).corner_radii(corners));
        match image {
            Some(image) => {
                if let Some(image) = image.use_render_image(window, cx) {
                    let whole = ObjectFit::Cover.get_bounds(place, image.size(0));
                    let _ = window.paint_image(place, whole, corners, image, 0, false);
                }
            }
            None => icon(IconName::Music, ink.opacity(0.25), window, cx),
        }
        if self.is_playing {
            // The ground of the sign is dark on every page.
            window.paint_quad(fill(place, black().opacity(0.6)).corner_radii(corners));
            icon(
                IconName::AudioLines,
                Hsla {
                    l: paint.playing.l.max(0.73),
                    ..paint.playing
                },
                window,
                cx,
            );
        }
    }
}

impl Desktop {
    /// The song that plays here, or on the device that plays instead.
    pub(super) fn tv_playing_song(&self) -> Option<&Item> {
        let own = self.video.as_ref().and_then(|video| video.track.as_ref());
        let other = self.target.as_ref().and_then(remote::Target::item);
        own.or(other.filter(|item| item.media_type == "Audio"))
    }

    /// Whether the page is a library with a line for each song.
    pub(super) fn tv_has_song_lines(&self) -> bool {
        matches!(&self.page, Page::Library(_, _, options) if options.tab() == "Songs" && !options.covers)
    }

    /// The line of a song, which is the first one of `seat`. `slot` is its place on the screen. The song is missing
    /// while the server has not sent it yet.
    pub(super) fn tv_song_line(
        &self,
        (slot, seat): (usize, Seat),
        song: Option<(&Item, usize)>,
        (width, has_cover, is_selected): (f32, bool, bool),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let url = song.filter(|_| has_cover);
        let url = url.and_then(|(item, _)| self.tv_art(item, &COVER, window));
        let image = url.and_then(|url| match self.images.get(&*url) {
            Some(image) => image.clone(),
            None => {
                self.requests.borrow_mut().visible.push(url.to_string());
                None
            }
        });
        let place = song.map(|(_, at)| at);
        let song = song.map(|(item, at)| Song::new(item, at, has_cover, self.tv_playing_song(), is_selected));
        let key = key((
            &song,
            (place, is_selected),
            image.as_ref().map(|image| image.id()),
            width.to_bits(),
        ));
        let (song, image) = (song.map(std::rc::Rc::new), image);
        self.tv_part(("song", slot), key, (width, HEIGHT), cx, || {
            move |app, _, cx| {
                let (song, image, paint) = (song.clone(), image.clone(), app.tv.paint);
                let frame = app.tv_song_frame(is_selected);
                let draw = move |line: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
                    frame.paint(line, window, cx, |window, cx| {
                        if let Some(song) = &song {
                            let base = window.text_style().refined(frame.text.clone());
                            song.paint(line, image, &base, &paint, window, cx);
                        }
                    });
                };
                let press = cx.listener(move |app, _, window, cx| {
                    app.tv_press_card(seat, 0, window, cx);
                    cx.notify();
                });
                div()
                    .size_full()
                    .on_mouse_down(MouseButton::Left, press)
                    .child(canvas(|_, _, _| (), draw).size_full())
                    .into_any_element()
            }
        })
    }

    /// What the theme draws around the line of a song.
    fn tv_song_frame(&self, is_selected: bool) -> Style {
        const LOOK: &str = "detailPageContent > childrenCollapsible verticalSection detailVerticalSection > childrenItemsContainer itemsContainer padded-right vertical-list > listItem listItem-border";
        let paint = &self.tv.paint;
        let mut line = self.styles.look(div(), LOOK);
        on_page(line.text_style(), paint);
        let line = calm(line.rounded(u(16.)).border_0(), paint);
        let mut line = button(line, paint, is_selected);
        let mut frame = Style::default();
        frame.refine(line.style());
        frame
    }

    /// The line before the first song of a disc.
    fn tv_draw_disc(&self, disc: i32) -> Div {
        let paint = &self.tv.paint;
        div()
            .size_full()
            .px(u(INSET))
            .gap(u(30.))
            .flex()
            .items_center()
            .text_size(u(27.))
            .line_height(u(37.))
            .text_color(paint.dim(0.6))
            .child(div().flex_none().child(t!("Disc %{number}", number = disc)))
            .child(div().flex_1().h(u(2.)).bg(paint.dim(0.12)))
    }

    /// The songs on the page of an album or a playlist, with the first line at `top`. The page moves below the
    /// selection, like in a library.
    pub(super) fn tv_songs(&self, row: usize, shelf: &Shelf, top: f32, cx: &mut Context<Self>) -> Div {
        let (screen, bottom) = self.tv.screen;
        let index = shelf.index;
        let (name, items) = &self.content.rows[index];
        let has_covers = name != "Tracks";
        let discs = if has_covers { Discs::default() } else { Discs::of(items) };
        let left = RIGHT - INSET;
        let width = if has_covers { IN_LIST } else { IN_ALBUM }.min(screen - 2. * left);
        let is_here = self.tv_selects(Spot::Cards) && self.tv.place.row == row;
        let (at, _) = self.tv.place.cards.get(row).copied().unwrap_or_default();
        let at = at.min(shelf.len.saturating_sub(1));
        let fitting = ((bottom - top) / HEIGHT + 0.05).max(1.) as usize;
        let first = if is_here {
            (discs.line(at) + 1).saturating_sub(fitting)
        } else {
            0
        };
        self.tv.grid.scroll_to_item_strict(first, ScrollStrategy::Top);
        let lines = shelf.lines;
        let shown = first..first + fitting + 1;
        let list = uniform_list(
            "tv-songs",
            lines,
            cx.processor(move |app, range: Range<usize>, window, cx| {
                let line = |line: usize| {
                    let place = div().h(u(HEIGHT)).w(u(width));
                    // The list measures one line more than it shows.
                    if !shown.contains(&line) {
                        return place;
                    }
                    let song = match discs.entry(line) {
                        Entry::Disc(disc) => return place.child(app.tv_draw_disc(disc)),
                        Entry::Song(song) => song,
                    };
                    let item = app.content.rows.get(index).and_then(|(_, items)| items.get(song));
                    // A slot of its own for every line on the screen, so that a step draws only the new one.
                    let place_of = (line % (fitting + 2), Seat::Shelf { row, first: song });
                    let look = (width, has_covers, is_here && song == at);
                    place.child(app.tv_song_line(place_of, item.map(|item| (item, song)), look, window, cx))
                };
                range.map(line).collect::<Vec<_>>()
            }),
        );
        let list = list
            .with_width_from_item(Some(lines - 1))
            .track_scroll(&self.tv.grid)
            .size_full();
        let place = div().absolute().left(u(left)).top(u(top)).w(u(width)).bottom_0();
        place.child(list)
    }

    /// Plays a song and what comes after it in its list.
    pub(super) fn tv_play_from(&mut self, row: usize, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let is_playlist = self.tv_opened().is_some_and(|item| item.kind == "Playlist");
        let is_library = matches!(&self.page, Page::Library(_, _, options) if options.tab() == "Songs");
        let Some((_, items)) = self.content.rows.get(row) else {
            return;
        };
        let songs = from_here(items, at, is_playlist);
        let next = self.offset + items.len();
        let last = songs.last().map(|song| song.id.clone());
        let count = songs.len();
        self.play_queue(songs, PlayOptions::default(), window, cx);
        // A group and another device get the list at once.
        let is_here = self.group.is_none() && self.target.is_none();
        if let Some(last) = last.filter(|_| is_library && is_here && next < self.tv_total()) {
            self.tv_play_rest(next, last, count, cx);
        }
    }

    /// Adds the songs of the library that are not here yet while the first one plays already. `next` is the place of
    /// the first of them, and `last` the song before it.
    fn tv_play_rest(&self, next: usize, last: String, count: usize, cx: &mut Context<Self>) {
        let (Page::Library(id, _, options), Some(client)) = (&self.page, self.client.clone()) else {
            return;
        };
        let (id, options) = (id.clone(), options.clone());
        cx.spawn(async move |this, cx| {
            let (mut next, mut last, mut count) = (next, last, count);
            while count < MOST {
                let (client, query, path) = (client.clone(), options.query(&id, next), options.path());
                let page = cx.background_spawn(async move { client.page(path, &query) }).await;
                let songs = match page {
                    Ok(page) if !page.items.is_empty() => page.items,
                    Ok(_) => return,
                    Err(e) => {
                        let _ = this.update(cx, |app, cx| {
                            app.notice = e.to_string();
                            cx.notify();
                        });
                        return;
                    }
                };
                next += songs.len();
                count += songs.len();
                let after = std::mem::replace(&mut last, songs[songs.len() - 1].id.clone());
                let is_playing = this.update(cx, |app, _| {
                    let session = app.video.as_ref().and_then(|video| video.session.as_ref());
                    session.map(|session| session.extend(after, songs)).is_some()
                });
                if !is_playing.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// What stands about an album, an artist, a playlist with songs or a book.
    pub(super) fn tv_music_words(&self, item: &Item) -> Words {
        let count = |name: &str| {
            let rows = self.content.rows.iter().find(|(row, _)| row == name);
            rows.map_or(0, |(_, items)| items.len())
        };
        let year = item.production_year.map(|year| Fact::Text(year.to_string()));
        let time = item
            .duration()
            .filter(|time| *time > 0.)
            .map(|time| Fact::Text(length(time)));
        let songs = count("Tracks") + count("Playlist");
        // A film can be in a playlist that was made for songs.
        let list = self.content.rows.iter().find(|(name, _)| name == "Playlist");
        let songs = (songs > 0).then(|| {
            Fact::Text(if list.is_none_or(|(_, items)| are_songs(items)) {
                plural!("%{count} song", "%{count} songs", count = songs)
            } else {
                plural!("%{count} title", "%{count} titles", count = songs)
            })
        });
        let mut facts = Vec::new();
        let mut above = String::new();
        match item.kind.as_str() {
            "MusicArtist" => {
                let albums = count("Albums");
                let albums =
                    (albums > 0).then(|| Fact::Text(plural!("%{count} album", "%{count} albums", count = albums)));
                facts.extend(albums);
            }
            "Book" | "AudioBook" => {
                let is_audio = item.media_type == "Audio";
                facts.extend(year);
                facts.extend(Some(authors(item)).filter(|names| !names.is_empty()).map(Fact::Long));
                facts.extend(time.filter(|_| is_audio));
                let now = jiff::Zoned::now();
                let end = item.duration().filter(|_| is_audio);
                let end = end.and_then(|time| browse::end_time(clock_format(), &now, time, item.resume_position()));
                facts.extend(end.map(Fact::Text));
            }
            kind => {
                above = match kind {
                    "MusicAlbum" => item.album_artist.clone().unwrap_or_default(),
                    _ => item.artists.join(", "),
                };
                facts.extend(year);
                facts.extend(songs);
                facts.extend(time);
            }
        }
        let rating = item.official_rating.clone().filter(|rating| !rating.is_empty());
        facts.extend(rating.map(Fact::Tag));
        facts.extend(item.community_rating.map(|rating| Fact::Rating(number(rating, 1))));
        if !item.genres.is_empty() {
            let first: Vec<_> = item.genres.iter().take(3).map(String::as_str).collect();
            facts.push(Fact::Long(first.join(", ")));
        }
        Words {
            above,
            name: item.name.clone(),
            second: self
                .original_title(item)
                .filter(|name| *name != item.name)
                .unwrap_or_default(),
            facts,
            plot: plot(item),
            logo: None,
            is_selected: self.tv_selects(Spot::Words),
        }
    }

    /// The button that opens a book.
    pub(super) fn tv_read_piece(item: &Item) -> Piece {
        let is_started = item.resume_position() > 0.;
        let name = if is_started { t!("Continue") } else { t!("Read") };
        let mut piece = Piece::new(Some((IconName::BookOpen, 34.)), name.to_owned());
        (piece.progress, piece.note) = place_in_book(item);
        piece
    }

    /// The lines that lead from a song to its album and from both to their artists, without the page that is open.
    pub(super) fn tv_music_links(&self, item: &Item) -> Vec<Line> {
        let is_open = |id: &str| matches!(&self.page, Page::Details(open) if open == id);
        let album = item.album_id.as_ref().zip(item.album.as_ref());
        let album = album.filter(|_| item.kind == "Audio");
        let artists = if item.artist_items.is_empty() || item.kind == "MusicAlbum" {
            &item.album_artists
        } else {
            &item.artist_items
        };
        // The downloads have no pages of artists.
        let artists = artists.iter().take(3).filter(|_| !self.is_away());
        let artists = artists.map(|artist| (&artist.id, &artist.name));
        let albums = album.into_iter().map(|album| (IconName::Disc3, album));
        let links = albums.chain(artists.map(|artist| (IconName::CircleUser, artist)));
        let links = links.filter(|(_, (id, name))| !id.is_empty() && !name.is_empty() && !is_open(id));
        links
            .map(|(icon, (id, name))| {
                let id = id.clone();
                Line {
                    icon: Some(icon),
                    ..Line::new(&t!("Go to %{name}", name = name), move |app, _, cx| {
                        app.open(id.clone(), cx)
                    })
                }
            })
            .collect()
    }

    /// The menu of a song. "Play all from here" is not in it, because OK does that.
    pub(super) fn tv_song_lines(&self, at: (usize, usize), item: &Item) -> Vec<Line> {
        let action = |label: &'static str, name: &str, icon| Line {
            icon: Some(icon),
            ..Line::new(name, move |app, window, cx| {
                let at = app.tv_chosen();
                app.tv.list = None;
                if at.is_some() {
                    app.run_action(label, at, window, cx);
                }
            })
        };
        let mark = |is_favorite: bool, is_on: bool, icon, names: [&str; 2]| {
            let id = item.id.clone();
            Line {
                icon: Some(icon),
                ..Line::new(names[usize::from(is_on)], move |app, _, cx| {
                    app.tv.list = None;
                    app.change_flag(id.clone(), is_favorite, !is_on, cx);
                })
            }
        };
        let data = &item.user_data;
        let favorite = [t!("Add to favorites"), t!("Remove from favorites")];
        let played = [t!("Mark played"), t!("Mark unplayed")];
        let is_away = self.is_away();
        let of_server = |line| (!is_away).then_some(line);
        let mut lines = vec![action("Play", t!("Play only this song"), IconName::Play)];
        lines.extend(of_server(action("Instant Mix", t!("Instant Mix"), IconName::ListMusic)));
        lines.push(mark(true, data.is_favorite, IconName::Heart, favorite));
        lines.extend(of_server(action(
            "Add to playlist",
            t!("Add to playlist"),
            IconName::ListPlus,
        )));
        lines.extend(apart(self.tv_entry_lines(at, item)));
        lines.extend(apart(self.tv_music_links(item)));
        let can_download = !self.available(item, vec![("Download", IconName::Download)]).is_empty();
        let download = can_download.then(|| action("Download", t!("Download"), IconName::Download));
        let marks = [mark(false, data.played, IconName::Check, played)];
        lines.extend(apart(marks.into_iter().chain(download)));
        let edit = (!is_away && !self.tv_edit_actions(item).is_empty()).then(|| Line {
            icon: Some(IconName::Pencil),
            ..Line::new(t!("Edit"), |app, _, cx| app.tv_open_list(Kind::Edit, cx))
        });
        let delete = (!is_away && item.can_delete).then(|| action("Delete", t!("Delete"), IconName::Trash));
        lines.extend(apart(edit.into_iter().chain(delete)));
        lines
    }

    fn tv_edit_actions(&self, item: &Item) -> Vec<(&'static str, IconName)> {
        let mut actions = self.manage_actions(std::slice::from_ref(item), false);
        actions.retain(|(name, _)| *name != "Delete");
        actions
    }

    /// What is behind "Edit" in the menu of a song.
    pub(super) fn tv_edit_lines(&self) -> Vec<Line> {
        let item = self.tv_chosen().and_then(|at| self.media_item(Some(at)));
        let actions = item.map(|item| self.tv_edit_actions(item)).unwrap_or_default();
        let line = |(name, icon): (&'static str, IconName)| Line {
            icon: Some(icon),
            ..Line::new(t(name), move |app, window, cx| {
                let at = app.tv_chosen();
                app.tv.list = None;
                if at.is_some() {
                    app.run_action(name, at, window, cx);
                }
            })
        };
        actions.into_iter().map(line).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Discs, Entry, HEIGHT, Song, Words, are_songs, authors, count_before, first_letter, from_here, is_music,
        is_same, newest_first, place_in_book, rows_start, space,
    };
    use jfc_core::api::Item;
    use serde_json::{Value, json};
    use std::convert::Infallible;

    /// The size of a TV, and the height of a button.
    const TV: (f32, f32) = (2260., 1271.);
    const BUTTON: f32 = 76.;

    fn item(value: Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    fn song(id: &str, disc: Option<i32>) -> Item {
        item(json!({"Id": id, "Name": id, "Type": "Audio", "MediaType": "Audio", "ParentIndexNumber": disc}))
    }

    #[test]
    fn another_disc_has_a_line_before_its_first_song() {
        let songs = [Some(1), Some(1), Some(2), Some(2), Some(2), Some(4)].map(|disc| song("a", disc));
        let discs = Discs::of(&songs);
        let lines: Vec<_> = (0..songs.len() + discs.len()).map(|line| discs.entry(line)).collect();
        use Entry::{Disc, Song};
        let expected = [Song(0), Song(1), Disc(2), Song(2), Song(3), Song(4), Disc(4), Song(5)];
        assert_eq!(lines, expected);
        for at in 0..songs.len() {
            assert_eq!(discs.entry(discs.line(at)), Song(at));
        }
        // Most albums have one disc, and some songs do not say which one they are from.
        for disc in [None, Some(1), Some(2)] {
            assert_eq!(Discs::of(&[song("a", disc), song("b", disc)]), Discs::default());
        }
        assert_eq!(Discs::of(&[song("a", Some(1)), song("b", None)]).len(), 0);
        assert_eq!(Discs::of(&[]).len(), 0);
    }

    #[test]
    fn only_the_entry_that_plays_is_blue() {
        let entry = |id: &str, entry: Option<&str>| item(json!({"Id": id, "PlaylistItemId": entry}));
        let playing = entry("a", Some("3"));
        assert!(is_same(&entry("a", Some("3")), &playing));
        assert!(!is_same(&entry("a", Some("1")), &playing) && !is_same(&entry("b", Some("3")), &playing));
        // The same song in its album.
        assert!(is_same(&entry("a", None), &playing));
    }

    #[test]
    fn a_song_plays_with_what_comes_after_it() {
        let film = item(json!({"Id": "film", "Type": "Movie", "MediaType": "Video"}));
        let gone = item(json!({"Id": "gone", "Type": "Audio", "LocationType": "Virtual"}));
        let list = [song("a", None), song("b", None), film, gone, song("a", None)];
        let ids = |at, is_playlist| -> Vec<String> {
            let songs = from_here(&list, at, is_playlist);
            songs.iter().map(|song| song.id.clone()).collect()
        };
        assert_eq!(ids(1, false), ["b", "a"]);
        assert_eq!(ids(1, true), ["b", "film", "a"]);
        assert_eq!(ids(0, true), ["a", "b", "film", "a"]);
        assert!(ids(9, true).is_empty());
    }

    #[test]
    fn the_letters_find_a_song_by_its_name() {
        let letter = |name: &str| first_letter(&item(json!({"Name": name, "SortName": "0001 - 0002 - x"})));
        let names = [
            "low water",
            "\u{c9}tude in Salt",
            "'Til the Tide",
            "7 Bells",
            "",
            "\u{6d77}",
        ];
        assert_eq!(names.map(letter), ['L', 'E', '#', '#', '#', '~']);

        // The order of the server, 26 songs for each letter.
        let mut names: Vec<String> = vec!["'Til".into(), "12".into()];
        names.extend(('a'..='z').flat_map(|first| ('a'..='z').map(move |second| format!("{first}{second}"))));
        names.push("\u{6d77}".into());
        let find = |limit, is_descending| {
            let mut asked = 0;
            let song = |at: usize| {
                asked += 1;
                let at = if is_descending { names.len() - 1 - at } else { at };
                Ok::<_, Infallible>(Some(item(json!({"Name": names[at]}))))
            };
            let at = count_before(names.len(), limit, is_descending, song).unwrap();
            assert!(asked <= 10, "{asked}");
            at
        };
        assert_eq!([find('A', false), find('C', false), find('Z', false)], [2, 54, 652]);
        // In the reversed order B comes after everything from C on.
        assert_eq!([find('C', true), find('Z', true)], [625, 27]);
        assert_eq!(count_before(9, 'B', false, |_| Err("away")), Err("away"));
        assert_eq!(count_before(0, 'B', false, |_| Err("nobody asks")), Ok(0));
    }

    #[test]
    fn the_last_album_of_an_artist_comes_first() {
        let album = |(name, year): (&str, Option<i32>)| item(json!({"Name": name, "ProductionYear": year}));
        let mut albums = [("a", Some(2016)), ("b", None), ("c", Some(2022)), ("d", Some(2016))].map(album);
        newest_first(&mut albums);
        assert_eq!(albums.map(|album| album.name.clone()), ["c", "a", "d", "b"]);
    }

    #[test]
    fn a_line_says_only_what_the_page_does_not() {
        let value = |artist: &str| {
            json!({
                "Name": "Ropes", "Type": "Audio", "IndexNumber": 3, "RunTimeTicks": 1_680_000_000i64,
                "Artists": [artist], "AlbumArtist": "The Tidemarks", "Album": "Low Water"
            })
        };
        let line = |artist, has_cover| {
            let song = Song::new(&item(value(artist)), 6, has_cover, None, false);
            (song.number, song.by.to_string(), song.time.to_string())
        };
        let number = || Some("3".into());
        assert_eq!(line("The Tidemarks", false), (number(), String::new(), "2:48".into()));
        assert_eq!(line("A Guest", false).1, "A Guest");
        assert_eq!(
            line("A Guest", true),
            (None, "A Guest, Low Water".into(), "2:48".into())
        );
        // Without any facts it still has a number.
        let bare = item(json!({"Name": "Track", "AlbumArtist": "The Tidemarks"}));
        assert_eq!(Song::new(&bare, 6, false, None, false).number.unwrap(), "7");
        assert_eq!(Song::new(&bare, 6, true, None, false).by.as_ref(), "The Tidemarks");
    }

    #[test]
    fn the_pages_have_the_places_of_the_drawing() {
        let words = |above: &str, plot: usize| Words {
            above: above.into(),
            name: "Low Water".into(),
            plot: "x".repeat(plot),
            ..Default::default()
        };
        let page = |words: &Words, has_songs, picture| {
            let buttons = space(TV, words).height;
            let rows = rows_start(TV.1, buttons + BUTTON, has_songs, Some(picture));
            (buttons.round(), rows.round())
        };
        assert_eq!(page(&words("The Tidemarks", 0), true, 330.), (352., 532.));
        assert_eq!(page(&words("", 0), true, 330.), (350., 532.));
        // An artist with three lines about them, and a book with two and a higher picture.
        assert_eq!(page(&words("", 205), false, 330.), (496., 650.));
        assert_eq!(page(&words("", 148), false, 495.), (454., 716.));
        // A long text pushes the songs down.
        assert_eq!(page(&words("The Tidemarks", 900), true, 330.), (540., 720.));
        // On a small screen something of the list is left, and it never covers the buttons.
        for screen in [(1920., 1080.), (1130., 636.)] {
            for (words, has_songs) in [(words("The Tidemarks", 900), true), (words("", 900), false)] {
                let end = space(screen, &words).height + BUTTON;
                let rows = rows_start(screen.1, end, has_songs, Some(495.));
                assert!(rows >= end + 33. && screen.1 - rows > 0., "{screen:?} {end} {rows}");
            }
        }
        assert!(rows_start(1080., 428., true, None) + 3. * HEIGHT <= 1080.);
    }

    #[test]
    fn a_book_says_how_far_the_user_is() {
        let book = |path: Option<&str>, ticks: i64| {
            let data = json!({"PlaybackPositionTicks": ticks});
            place_in_book(&item(json!({"Type": "Book", "Path": path, "UserData": data})))
        };
        let (part, text) = book(Some("/books/The Log Book.EPUB"), 4_200_000);
        assert_eq!((part.unwrap(), text.as_str()), (0.42, "42%"));
        // The position in a comic is its page.
        assert_eq!(
            book(Some("/books/Harbor Nights 1.cbz"), 110_000),
            (None, "Page 12".into())
        );
        for nothing in [
            book(None, 4_200_000),
            book(Some("/books/a.epub"), 0),
            book(Some("no ending"), 5),
        ] {
            assert_eq!(nothing, (None, String::new()));
        }
    }

    #[test]
    fn music_and_books_have_pages_of_their_own() {
        let of = |kind: &str, media: &str| is_music(&item(json!({"Type": kind, "MediaType": media})));
        assert!(of("MusicAlbum", "Unknown") && of("MusicArtist", "Unknown") && of("Book", "Book"));
        assert!(of("AudioBook", "Audio") && of("Playlist", "Audio"));
        assert!(!of("Playlist", "Video") && !of("Movie", "Video") && !of("Person", "Unknown"));
        let film = item(json!({"Type": "Movie", "MediaType": "Video"}));
        assert!(are_songs(&[song("a", None)]) && !are_songs(&[song("a", None), film]) && !are_songs(&[]));

        let people = json!([{"Name": "Ada Holt", "Type": "Author"}, {"Name": "Ben Sample", "Type": "Illustrator"}]);
        assert_eq!(authors(&item(json!({"People": people}))), "Ada Holt");
        assert_eq!(
            authors(&item(json!({"AlbumArtist": "Example Author"}))),
            "Example Author"
        );
    }
}
