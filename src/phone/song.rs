//! The page of a song or an audiobook that plays: the cover or the lyrics, the names, and the same buttons as over a film.

use super::{
    Screen,
    parts::{Look, Under, sheet_ink, with_font, words},
    player::{filled, pieces},
    sheet::End,
};
use crate::{
    Desktop, look,
    player::{Hidden, MORE, Video, chapter_name, menu_face, step_label, timestamp},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::{
    api::{Item, LyricLine},
    mpv::State,
    session::NowPlaying,
};
use jfc_text::{t, texts};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

/// The lower end of the page when a theme does not have a dark page of its own.
pub(super) const GROUND: u32 = 0x15181d;
/// How far down the color of the cover goes.
const FADES: f32 = 0.62;
/// A cover that is smaller than this says nothing, in dp.
const LEAST: f32 = 96.;
/// How long the lyrics stay where a finger has left them.
const HELD: Duration = Duration::from_secs(5);
/// The part of the way to the next line that the lyrics go in this time.
const GLIDE: Duration = Duration::from_millis(90);
/// The buttons in the line at the bottom of a song and of an audiobook. "favorite" is no key of the player.
const SONG: [&str; 4] = [LYRICS, "Queue", FAVORITE, MORE];
const BOOK: [&str; 4] = ["Chapters", "Speed", FAVORITE, MORE];
const LYRICS: &str = "lyrics";
const FAVORITE: &str = "favorite";

/// What only this page needs.
#[derive(Default)]
pub(crate) struct SongPage {
    /// The lyrics are in the place of the cover, for every song that has some.
    has_lyrics: bool,
    list: ScrollHandle,
    /// The line that is sung, and the song that it belongs to.
    sung: Option<(u64, usize)>,
    /// When a finger has moved the lyrics.
    held: Option<Instant>,
    glided: Option<Instant>,
    /// The entry of the queue whose bar is under a finger.
    pub(super) seeks: Option<u64>,
    /// The color of the cover with the id of its picture.
    tone: Cell<Option<(u64, Hsla)>>,
}

/// Where everything is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Places {
    head: Bounds<Pixels>,
    /// `None` if there is no room for it.
    cover: Option<Bounds<Pixels>>,
    /// The lyrics take the place of the cover and of the names.
    lyrics: Bounds<Pixels>,
    names: Bounds<Pixels>,
    bar: Bounds<Pixels>,
    steps: Bounds<Pixels>,
    tools: Bounds<Pixels>,
}

pub(super) fn is_book(track: &Item) -> bool {
    track.kind == "AudioBook"
}

/// Whether the lines have times.
fn is_timed(lines: &[LyricLine]) -> bool {
    lines.iter().any(|line| line.start.is_some())
}

/// The line that is sung.
fn sung(lines: &[LyricLine], position: f64) -> Option<usize> {
    let position = (position * 10_000_000.) as i64;
    lines
        .iter()
        .rposition(|line| line.start.is_some_and(|start| start <= position))
}

/// Who reads a book, as far as the server says it. Without an author nobody knows if the artist is the reader.
fn reader(track: &Item) -> Option<String> {
    let authors: Vec<_> = track.album_artists.iter().map(|author| &author.name).collect();
    let readers = track.artists.iter();
    let readers = readers.filter(|name| !authors.is_empty() && !authors.contains(name));
    let readers: Vec<_> = readers.map(String::as_str).collect();
    (!readers.is_empty()).then(|| readers.join(", "))
}

/// The small line about a song: who plays it, or who reads the book.
fn maker(track: &Item) -> String {
    if is_book(track)
        && let Some(reader) = reader(track)
    {
        return t!("Read by %{name}", name = reader);
    }
    let artists = track.artists.join(", ");
    let leader = track.album_artist.clone().unwrap_or_default();
    if artists.is_empty() { leader } else { artists }
}

/// The two lines at the top. `is_album` says whether everything in the queue is from one album.
fn heading(track: &Item, group: Option<&str>, is_album: bool) -> [String; 2] {
    let album = track.album.clone().filter(|album| !album.is_empty());
    let (above, name) = match (group, album) {
        (Some(group), album) => (group.to_owned(), album.unwrap_or_else(|| track.name.clone())),
        _ if is_book(track) => (t!("Audiobook").to_owned(), track.name.clone()),
        (None, Some(album)) if is_album => (t!("Plays from the album").to_owned(), album),
        (None, Some(album)) => (t!("From the album").to_owned(), album),
        (None, None) => (String::new(), String::new()),
    };
    [above, name]
}

/// The average color of a picture, dark enough for white words.
fn tone(pixels: &[u8]) -> Hsla {
    // A few hundred pixels are enough.
    let step = (pixels.len() / 4 / 400).max(1);
    let mut sum = [0_f32; 3];
    let mut count = 0.;
    for pixel in pixels.as_chunks::<4>().0.iter().step_by(step) {
        for (sum, part) in sum.iter_mut().zip(pixel) {
            *sum += f32::from(*part) / 255.;
        }
        count += 1.;
    }
    // gpui keeps blue first.
    let [b, g, r] = sum.map(|sum| sum / f32::max(count, 1.));
    let color = Hsla::from(Rgba { r, g, b, a: 1. });
    Hsla {
        s: color.s.min(0.45),
        l: color.l.clamp(0.1, 0.2),
        ..color
    }
}

/// The color of a cover for a page with a theme: light behind dark words, and as much of the page in it as the words need.
fn under_words(color: Hsla, look: &Look) -> Hsla {
    let color = Hsla {
        l: if look.is_light() { 1. - color.l } else { color.l },
        ..color
    };
    let mixed = (0..=4).map(|part| color.blend(look.paper.opacity(part as f32 / 4.)));
    let mut mixed = mixed.filter(|color| look::contrast(look.ink, *color) >= 4.5);
    mixed.next().unwrap_or(look.paper)
}

/// How far the lyrics go in this time on their way to a place.
fn glide(way: Pixels, time: Duration) -> Pixels {
    let part = 1. - (-time.as_secs_f32() / GLIDE.as_secs_f32()).exp();
    if way.abs() < px(1.) { way } else { way * part }
}

impl Screen {
    /// Whether the cover stands beside everything else.
    fn has_song_beside(&self) -> bool {
        !self.is_upright() && self.has_rail()
    }

    fn song(&self) -> Places {
        let d = |size: f32| self.dp(size);
        let (width, height) = (self.size.width, self.size.height);
        let rect = |x: Pixels, y: Pixels, w: Pixels, h: Pixels| Bounds::new(point(x, y), size(w, h.max(px(0.))));
        if self.has_song_beside() {
            let is_tablet = self.is_tablet();
            let left = self.side() + self.pick(12., 48.);
            let most = if is_tablet { width * 0.42 } else { width };
            let side = (height - d(80.)).min(most).max(px(0.));
            let start = left + side + self.pick(24., 48.);
            let end = width - self.side() - self.pick(4., 40.);
            // The block of names, bar and buttons is 288 high.
            let top = ((height - d(288.)) / 2. - d(12.)).max(d(4.));
            return Places {
                head: rect(start, top, end - start, d(48.)),
                cover: Some(rect(left, (height - side) / 2., side, side)),
                lyrics: rect(left, d(28.), side, height - d(56.)),
                names: rect(start, top, end - start - d(48.), d(48.)),
                bar: rect(start, top + d(82.), end - start - d(12.), d(4.)),
                steps: rect(start, top + d(126.), end - start - d(12.), d(72.)),
                tools: rect(start - d(8.), top + d(232.), end - start + d(4.), d(56.)),
            };
        }
        let side = self.side();
        let margin = side + d(24.).max((width - side * 2. - d(560.)) / 2.);
        let across = width - margin * 2.;
        let tools = height - self.bottom() - d(32. + 56.);
        let (steps, bar) = (tools - d(106.), tools - d(150.));
        let head = rect(side + d(4.), self.safe.top, width - side * 2. - d(8.), d(48.));
        let names = bar - d(82.);
        let above = head.bottom() + d(24.);
        let free = names - d(24.) - above;
        let cover = across.min(free);
        let top = above + (free - cover) / 2.;
        Places {
            head,
            cover: (cover >= d(LEAST)).then(|| rect((width - cover) / 2., top, cover, cover)),
            lyrics: rect(margin, above, across, bar - d(18.) - above),
            names: rect(margin, names, across, d(64.)),
            bar: rect(margin, bar, across, d(4.)),
            steps: rect(side, steps, width - side * 2., d(72.)),
            tools: rect(margin - d(16.), tools, across + d(32.), d(56.)),
        }
    }
}

impl Video {
    /// Whether the page of a phone shows a song.
    pub(crate) fn is_song_on_phone(&self) -> bool {
        super::is_phone() && self.track.is_some() && !self.minimized
    }

    /// Whether the lyrics are shown, which the user has asked for and the song has.
    fn shows_lyrics(&self) -> bool {
        self.phone.song.has_lyrics && !self.track_info.lyrics.lyrics.is_empty()
    }

    /// The buttons in the line at the bottom. One that has nothing to do is not there.
    fn song_tools(&self, track: &Item, now: Option<&NowPlaying>, state: &State) -> Vec<&'static str> {
        let tools = if is_book(track) { BOOK } else { SONG };
        let is_there = |key: &&str| match *key {
            LYRICS => track.has_lyrics || !self.track_info.lyrics.lyrics.is_empty(),
            FAVORITE | MORE => true,
            menu => self.has_menu(menu, now, state),
        };
        tools.into_iter().filter(is_there).collect()
    }

    /// Whether a list has a button of its own on the page of a song, so that it does not lead back to "More".
    pub(super) fn has_song_tool(&self, kind: &str) -> bool {
        let tools = self
            .track
            .as_ref()
            .map(|track| if is_book(track) { BOOK } else { SONG });
        tools.is_some_and(|tools| tools.contains(&kind))
    }

    /// Whether all songs of the queue are from one album.
    fn plays_an_album(&self, track: &Item) -> bool {
        let items = &self.listed().items;
        track.album_id.is_some() && items.iter().all(|item| item.album_id == track.album_id)
    }

    /// Moves the lyrics to the line that is sung. Says whether they have moved.
    pub(super) fn follow_lyrics(&mut self) -> bool {
        let state = self.player.state();
        let entry = self.now().map(|now| now.entry_id);
        if self.phone.song.seeks.is_some_and(|own| Some(own) != entry) {
            // The song under the finger is over.
            self.phone.song.seeks = None;
            self.seek_hover = None;
        }
        let lines = &self.track_info.lyrics.lyrics;
        if !self.shows_lyrics() {
            self.phone.song.sung = None;
            return false;
        }
        let line = sung(lines, state.position);
        let is_timed = is_timed(lines);
        let page = &mut self.phone.song;
        let next = entry.map(|entry| (entry, line.unwrap_or(0)));
        let is_other = page.sung.map(|(entry, _)| entry) != entry;
        if is_other {
            page.held = None;
            page.list.set_offset(Point::default());
        }
        let is_new = std::mem::replace(&mut page.sung, next) != next;
        let now = Instant::now();
        let time = page.glided.replace(now).map_or(Duration::ZERO, |at| now - at);
        if page.held.is_some_and(|at| at.elapsed() < HELD) || !is_timed {
            return is_new;
        }
        let list = &page.list;
        let Some(place) = list.bounds_for_item(line.unwrap_or(0)) else {
            return is_new;
        };
        let (view, offset) = (list.bounds(), list.offset());
        // Two lines stay above it.
        let to = (place.top() - view.top() - view.size.height * 0.3).clamp(px(0.), list.max_offset().y);
        let way = -to - offset.y;
        if way == px(0.) {
            return is_new;
        }
        let step = if is_other { way } else { glide(way, time) };
        list.set_offset(point(offset.x, offset.y + step));
        true
    }
}

impl Desktop {
    /// The page of the song, over everything else.
    pub(super) fn phone_song(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let video = self.video.as_ref().filter(|video| video.is_song_on_phone())?;
        let track = video.track.as_ref()?;
        let screen = &Screen::of(window);
        let state = video.player.state();
        let now = video.now();
        let places = screen.song();
        let has_lyrics = video.shows_lyrics();
        let is_beside = screen.has_song_beside();
        let under = self.phone.under.replace(Under::Song);
        let mut parts = vec![self.phone_song_ground(video, screen, window, cx)];
        if has_lyrics {
            parts.push(self.phone_lyrics(video, &state, places.lyrics, screen, cx));
        } else if let Some(cover) = places.cover {
            parts.push(self.phone_song_cover(video, cover, screen));
        }
        let has_names = is_beside || (!has_lyrics && places.names.top() >= places.head.bottom());
        if has_names {
            parts.push(self.phone_song_names(video, track, &state, places.names, screen, cx));
        }
        parts.push(self.phone_song_head(video, track, has_names, places.head, screen, cx));
        parts.extend(self.phone_song_bar_below(video, track, &state, places.bar, screen, cx));
        parts.push(self.phone_song_steps(video, now.as_deref(), &state, places.steps, screen, cx));
        parts.extend(self.phone_song_tools(video, now.as_deref(), &state, places.tools, screen, cx));
        let above = screen.size.height - places.names.top();
        if self.plugins.has_blocks("player") {
            let place = div().absolute().left(places.names.left()).bottom(above + screen.dp(8.));
            parts.push(place.child(self.plugins.slot("player", None, cx)).into_any_element());
        }
        if video.menu.is_none() && !video.asking {
            let beside = [None, Some(above + screen.dp(8.))];
            parts.extend(self.phone_offers(video, &state, true, beside, screen, cx));
        }
        parts.extend(self.phone_song_message(places.head, screen, cx));
        if video.asking {
            let page = Bounds::new(Point::default(), screen.size);
            parts.push(self.phone_question(page, screen, cx));
        }
        if let Some((kind, now)) = video.phone_sheet().filter(|_| !video.asking).zip(now.as_deref()) {
            let beside = div()
                .id("beside")
                .absolute()
                .inset_0()
                .occlude()
                .bg(black().opacity(0.55));
            let beside = beside.on_click(cx.listener(|app, _, _, cx| app.phone_close(cx)));
            parts.push(beside.into_any_element());
            parts.push(self.phone_sheet(video, kind, now, &state, screen, cx));
        }
        let place = with_font(div())
            .absolute()
            .inset_0()
            .overflow_hidden()
            .occlude()
            .text_color(self.phone_look().ink);
        self.phone.under.set(under);
        let app = cx.weak_entity();
        let place = place.when(self.phone_wants_pictures(), |d| {
            d.on_children_prepainted(move |_, _, cx| {
                let _ = app.update(cx, |app, cx| app.load_ahead(cx));
            })
        });
        Some(place.children(parts).into_any_element())
    }

    /// The color of the cover, which ends above the buttons. With a theme it lies on the page of the theme.
    fn phone_song_ground(&self, video: &Video, screen: &Screen, window: &mut Window, cx: &mut App) -> AnyElement {
        let look = self.phone_look();
        let paper = look.paper;
        let page = &video.phone.song;
        let cover = video.track_info.cover.clone();
        let color = cover.as_ref().and_then(|cover| {
            let id = cover.id();
            if let Some((_, color)) = page.tone.get().filter(|(own, _)| *own == id) {
                return Some(color);
            }
            let image = cover.clone().use_render_image(window, cx)?;
            let color = tone(image.as_bytes(0)?);
            page.tone.set(Some((id, color)));
            Some(color)
        });
        let ground = div().absolute().left_0().top_0().w_full().h(screen.size.height);
        let has_theme = !look::now().is_plain();
        let ground = if has_theme {
            ground.child(self.phone_ground(Point::default(), screen))
        } else {
            ground.bg(paper)
        };
        let Some(color) = color else {
            return ground.into_any_element();
        };
        if has_theme {
            let color = under_words(color, &look);
            let stops = [
                linear_color_stop(color, 0.),
                linear_color_stop(color.opacity(0.), FADES),
            ];
            let color = div().absolute().inset_0().bg(linear_gradient(180., stops[0], stops[1]));
            return ground.child(color).into_any_element();
        }
        let stops = [linear_color_stop(color, 0.), linear_color_stop(paper, FADES)];
        ground.bg(linear_gradient(180., stops[0], stops[1])).into_any_element()
    }

    fn phone_song_cover(&self, video: &Video, place: Bounds<Pixels>, screen: &Screen) -> AnyElement {
        let corners = screen.dp(12.);
        let frame = div()
            .absolute()
            .left(place.left())
            .top(place.top())
            .size(place.size.width)
            .rounded(corners)
            .overflow_hidden();
        let is_book = video.track.as_ref().is_some_and(is_book);
        match &video.track_info.cover {
            Some(cover) => {
                let cover = img(cover.clone()).size_full().rounded(corners);
                frame.child(cover.object_fit(ObjectFit::Cover)).into_any_element()
            }
            None => {
                let icon = if is_book { IconName::BookOpen } else { IconName::Music };
                let icon = Icon::new(icon)
                    .size(place.size.width * 0.3)
                    .text_color(self.phone_look().ink.opacity(0.25));
                let frame = frame
                    .bg(self.phone_look().ink.opacity(0.06))
                    .flex()
                    .items_center()
                    .justify_center();
                frame.child(icon).into_any_element()
            }
        }
    }

    /// The arrow that makes the song small, and where it is from. Without the names below the cover it has them.
    fn phone_song_head(
        &self,
        video: &Video,
        track: &Item,
        has_names: bool,
        place: Bounds<Pixels>,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let down = self
            .phone_button(screen, "back", Icon::new(IconName::ChevronDown), 24.)
            .role(Role::Button)
            .aria_label(t!("Back"))
            .on_click(cx.listener(|app, _, window, cx| app.phone_press("back", window, cx)));
        let row = div()
            .absolute()
            .left(place.left())
            .top(place.top())
            .w(place.size.width)
            .h(place.size.height)
            .flex()
            .items_center();
        if screen.has_song_beside() {
            return row.justify_end().child(down).into_any_element();
        }
        let group = self.group.as_ref().filter(|_| video.sync.is_some());
        let group = group.map(|group| group.name.as_str());
        let [above, name] = if has_names {
            heading(track, group, video.plays_an_album(track))
        } else {
            [maker(track), track.name.clone()]
        };
        let names = div()
            .flex_1()
            .min_w_0()
            .text_center()
            .child(self.phone_look().weaken(words(side(12.), 1.35), 0.6).child(above))
            .child(words(side(14.), 1.35).font_weight(FontWeight::SEMIBOLD).child(name));
        row.child(down)
            .child(names)
            .child(div().flex_none().w(side(48.)))
            .into_any_element()
    }

    /// The name and the artist. A book, or a song with chapters, has its chapter there with the ones before and after it.
    fn phone_song_names(
        &self,
        video: &Video,
        track: &Item,
        state: &State,
        place: Bounds<Pixels>,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let row = div().absolute().top(place.top()).h(place.size.height);
        let name = |size: f32, name: String| words(side(size), 1.35).font_weight(FontWeight::BOLD).child(name);
        let look = self.phone_look();
        let small = |size: f32, text: String| look.weaken(words(side(size), 1.35), 0.72).mt(side(2.)).child(text);
        let chapters = video.chapters();
        // The sound does not always stop exactly at the start of a chapter.
        let chapter = chapter_name(&chapters, video.osd_position(state) + 0.05).filter(|_| chapters.len() > 1);
        let Some(chapter) = chapter else {
            return row
                .left(place.left())
                .w(place.size.width)
                .child(name(23., track.name.clone()))
                .child(small(15., maker(track)))
                .into_any_element();
        };
        let is_beside = screen.has_song_beside();
        let arrow = |key: &'static str, icon: IconName| {
            let button = self.phone_button(screen, key, Icon::new(icon), 24.);
            let label = step_label(key, state.paused, &self.settings.playback);
            button
                .role(Role::Button)
                .aria_label(label)
                .on_click(cx.listener(move |app, _, window, cx| app.phone_press(key, window, cx)))
        };
        // Beside the cover nothing else has the name of the book.
        let book = if is_beside { track.name.clone() } else { String::new() };
        let below = [book, maker(track)].into_iter().filter(|text| !text.is_empty());
        let names = div()
            .flex_1()
            .min_w_0()
            .when(!is_beside, |d| d.text_center())
            .child(name(20., chapter))
            .child(small(14., below.collect::<Vec<_>>().join(", ")));
        let edge = side(20.);
        row.left(place.left() - if is_beside { side(12.) } else { edge })
            .w(place.size.width + if is_beside { side(12.) } else { edge * 2. })
            .flex()
            .items_center()
            .child(arrow("pagedown", IconName::ChevronLeft))
            .child(names)
            .child(arrow("pageup", IconName::ChevronRight))
            .into_any_element()
    }

    /// The lyrics in the place of the cover. They follow the song until a finger moves them.
    fn phone_lyrics(
        &self,
        video: &Video,
        state: &State,
        place: Bounds<Pixels>,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let lines = &video.track_info.lyrics.lyrics;
        let now = sung(lines, state.position);
        let is_timed = is_timed(lines);
        let look = self.phone_look();
        let size = match (screen.is_tablet(), screen.has_song_beside()) {
            (true, _) => 26.,
            (false, true) => 17.,
            (false, false) => 21.,
        };
        let line = |(n, line): (usize, &LyricLine)| {
            let is_empty = line.text.trim().is_empty();
            let text = div()
                .flex_none()
                .w_full()
                .text_size(side(size))
                .line_height(side(size * 1.3))
                .font_weight(FontWeight::BOLD)
                .pb(side(if is_empty { 6. } else { 12. }));
            let strength = match (is_timed, now == Some(n)) {
                (false, _) => 0.85,
                (true, true) => 1.,
                (true, false) => 0.42,
            };
            let text = text.text_color(look.weak(strength));
            if is_empty {
                text.h(side(size * 1.3 + 6.))
            } else {
                text.child(line.text.clone())
            }
        };
        let below = place.bottom() / screen.size.height;
        let paper = look::now().page_at(self.place(), below, GROUND);
        let fade = place.size.height * 0.2;
        let fade = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(fade)
            .bg(linear_gradient(
                180.,
                linear_color_stop(paper.opacity(0.), 0.),
                linear_color_stop(paper, 1.),
            ));
        let app = cx.weak_entity();
        let list = div()
            .id("lyrics")
            .role(Role::Document)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&video.phone.song.list)
            .flex()
            .flex_col()
            .children(lines.iter().enumerate().map(line))
            // The last line can go up to the place of the one that is sung.
            .child(
                div()
                    .flex_none()
                    .h(place.size.height * if is_timed { 0.6 } else { 0.2 }),
            )
            .on_scroll(move |_, _, cx| {
                let _ = app.update(cx, |app, _| {
                    if let Some(video) = &mut app.video {
                        video.phone.song.held = Some(Instant::now());
                    }
                });
            });
        div()
            .absolute()
            .left(place.left())
            .top(place.top())
            .w(place.size.width)
            .h(place.size.height)
            .overflow_hidden()
            .child(list)
            .child(fade)
            .into_any_element()
    }

    /// The seek bar with a gap at the start of every chapter, and the times below it.
    fn phone_song_bar_below(
        &self,
        video: &Video,
        track: &Item,
        state: &State,
        place: Bounds<Pixels>,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let total = video.osd_total(state)?;
        let side = |side: f32| screen.dp(side);
        let is_down = video.phone.song.seeks.is_some();
        let position = match video.seek_hover.filter(|_| is_down) {
            Some(ratio) => total * f64::from(ratio),
            None => video.osd_position(state).clamp(0., total),
        };
        let part = (position / total) as f32;
        let width = place.size.width;
        let chapters = video.chapters();
        let starts = chapters.iter().map(|(start, _)| (start / total) as f32);
        let gap = side(2.5);
        let middle = side(24.);
        let high = side(if is_down { 5. } else { 4. });
        let look = self.phone_look();
        let accent = if look::now().is_plain() {
            self.phone_accent()
        } else {
            look.bright()
        };
        let pieces = pieces(starts).into_iter().map(|[from, to]| {
            let end = if to < 1. { gap } else { px(0.) };
            let long = (width * (to - from) - end).max(px(1.));
            let done = (width * (part - from).clamp(0., to - from)).min(long);
            div()
                .absolute()
                .left(width * from)
                .top(middle - high / 2.)
                .w(long)
                .h(high)
                .rounded_full()
                .bg(look.ink.opacity(0.26))
                .child(div().h_full().w(done).rounded_full().bg(accent))
        });
        let knob = side(if is_down { 20. } else { 14. });
        let knob = div()
            .absolute()
            .left(width * part - knob / 2.)
            .top(middle - knob / 2.)
            .size(knob)
            .rounded_full()
            .bg(accent);
        let last = if is_book(track) {
            format!("-{}", timestamp(total - position))
        } else {
            timestamp(total)
        };
        let times = div()
            .absolute()
            .left_0()
            .top(middle + side(12.))
            .w_full()
            .flex()
            .justify_between()
            .text_size(side(12.))
            .line_height(side(16.))
            .text_color(look.low())
            .child(timestamp(position))
            .child(last);
        let bar = div()
            .id("seek")
            .absolute()
            .left(place.left())
            .top(place.top() + place.size.height / 2. - middle)
            .w(width)
            .h(middle * 2.)
            .children(pieces.collect::<Vec<_>>())
            .child(knob)
            .child(times)
            .child(phone_song_finger(place, cx))
            .on_click(cx.listener(move |app, event: &ClickEvent, _, cx| {
                if let Some(video) = &mut app.video {
                    video.seek(total * f64::from(ratio(event.position().x, place)));
                    cx.notify();
                }
            }));
        Some(bar.into_any_element())
    }

    /// Follows the finger on the seek bar. The song goes there when the finger is up.
    fn phone_song_seek(&mut self, event: &TouchDragEvent, place: Bounds<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(video) = &mut self.video else { return false };
        let entry = video.now().map(|now| now.entry_id);
        if event.phase == TouchPhase::Started {
            video.phone.song.seeks = entry;
        }
        if video.phone.song.seeks.is_none() || video.phone.song.seeks != entry {
            return false;
        }
        let ratio = ratio(event.position.x, place);
        video.seek_hover = Some(ratio);
        if matches!(event.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            video.phone.song.seeks = None;
            video.seek_hover = None;
            let total = video.osd_total(&video.player.state());
            if let Some(total) = total.filter(|_| event.phase == TouchPhase::Ended) {
                video.touch();
                video.osd_go(total * f64::from(ratio), false);
                video.osd_send();
            }
        }
        cx.notify();
        true
    }

    /// The buttons of the player of a film, with a white one in the middle.
    fn phone_song_steps(
        &self,
        video: &Video,
        now: Option<&NowPlaying>,
        state: &State,
        place: Bounds<Pixels>,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (buttons, sum) = self.phone_step_buttons(video, now, state, true, screen, cx);
        let most = screen.dp(if screen.has_song_beside() { 24. } else { 12. });
        let most = if screen.is_tablet() { screen.dp(32.) } else { most };
        let gap = ((place.size.width - sum) / 4.).clamp(px(0.), most);
        div()
            .absolute()
            .left(place.left())
            .top(place.top())
            .w(place.size.width)
            .h(place.size.height)
            .flex()
            .items_center()
            .justify_center()
            .gap(gap)
            .children(buttons)
            .into_any_element()
    }

    /// The line at the bottom.
    fn phone_song_tools(
        &self,
        video: &Video,
        now: Option<&NowPlaying>,
        state: &State,
        place: Bounds<Pixels>,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let track = video.track.as_ref()?;
        let side = |side: f32| screen.dp(side);
        let bright = self.phone_bright();
        let is_favorite = track.user_data.is_favorite;
        let tools = video.song_tools(track, now, state).into_iter().map(|key| {
            let (icon, name, is_on) = match key {
                LYRICS => (
                    Icon::new(IconName::MicVocal),
                    t!("Lyrics").to_owned(),
                    video.shows_lyrics(),
                ),
                "Queue" => (Icon::new(IconName::ListMusic), t!("Queue").to_owned(), false),
                FAVORITE if is_favorite => {
                    let heart = filled(IconName::Heart, "stroke-width=\"2\"");
                    (heart, t!("Favorite").to_owned(), true)
                }
                FAVORITE => (Icon::new(IconName::Heart), t!("Favorite").to_owned(), false),
                "Speed" => {
                    let speed = now.map(|now| video.menu_value(key, now, state)).unwrap_or_default();
                    let name = t!("Speed %{speed}", speed = speed);
                    (Icon::new(menu_face(key).1), name, false)
                }
                _ => {
                    let (name, icon) = menu_face(key);
                    (Icon::new(icon), name.to_owned(), false)
                }
            };
            let has_state = matches!(key, LYRICS | FAVORITE);
            let toggled = if is_on { Toggled::True } else { Toggled::False };
            div()
                .id(key)
                .role(Role::Button)
                .aria_label(name.clone())
                .when(has_state, |d| d.aria_toggled(toggled))
                .min_w(side(72.))
                .h_full()
                .px(side(4.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(side(4.))
                .cursor_pointer()
                .when(is_on, |d| d.text_color(bright))
                .child(icon.size(side(23.)))
                .child(
                    words(side(11.), 1.35)
                        .font_weight(FontWeight::MEDIUM)
                        .when(!is_on, |d| self.phone_look().weaken(d, 0.72))
                        .child(name),
                )
                .on_click(cx.listener(move |app, _, window, cx| app.phone_song_tool(key, window, cx)))
        });
        let tools: Vec<_> = tools.collect();
        let line = div()
            .absolute()
            .left(place.left())
            .top(place.top())
            .w(place.size.width)
            .h(place.size.height)
            .flex()
            .justify_around()
            .children(tools);
        Some(line.into_any_element())
    }

    fn phone_song_tool(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(video) = &mut self.video else { return };
        match key {
            LYRICS => {
                let page = &mut video.phone.song;
                page.has_lyrics = !page.has_lyrics;
                page.held = None;
                page.sung = None;
            }
            FAVORITE => {
                if let Some(track) = &video.track {
                    let (id, value) = (track.id.clone(), !track.user_data.is_favorite);
                    self.change_flag(id, true, value, cx);
                }
            }
            menu => self.phone_open(menu, window, cx),
        }
        cx.notify();
    }

    /// The message of the app, or the one of the player.
    fn phone_song_message(&self, head: Bounds<Pixels>, screen: &Screen, cx: &mut Context<Self>) -> Option<AnyElement> {
        let message = self.phone_page_message(screen, cx)?;
        let place = div().absolute().left_0().right_0().top(head.bottom() + screen.dp(8.));
        Some(place.child(message).into_any_element())
    }

    /// What is behind "More": the lists of the player, where the song is from, and what the server makes of it.
    pub(super) fn phone_song_dots(
        &self,
        video: &Video,
        track: &Item,
        now: &NowPlaying,
        state: &State,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let shown: &[&str] = if is_book(track) { &BOOK } else { &["Queue"] };
        let (stop, hidden): (Vec<_>, Vec<_>) = video
            .hidden(shown, now, state)
            .into_iter()
            .partition(|line| line.key == "stop");
        let entry = |line: Hidden, cx: &mut Context<Self>| {
            let Hidden { key, icon, name, value } = line;
            let (value, end) = match key {
                "i" => (String::new(), End::Switch(video.stats)),
                "stop" => (value, End::Nothing),
                _ => (value, End::Arrow),
            };
            let line = self.phone_line(screen, key, Some(icon), [name.into(), value.into()], end);
            line.on_click(cx.listener(move |app, _, window, cx| match key {
                "i" | "stop" => app.phone_press(key, window, cx),
                _ => app.phone_open(key, window, cx),
            }))
            .into_any_element()
        };
        let mut lines: Vec<_> = hidden.into_iter().map(|line| entry(line, cx)).collect();
        let rule = || self.phone_rule(screen, sheet_ink().opacity(0.1)).into_any_element();
        let mut others = Vec::new();
        // Nobody can leave the player in a group.
        let links = if video.sync.is_some() {
            Vec::new()
        } else if is_book(track) {
            vec![(IconName::BookOpen, track.id.clone(), track.name.clone())]
        } else {
            self.music_links(track)
        };
        for (n, (icon, id, name)) in links.into_iter().filter(|(_, id, _)| self.can_open(id)).enumerate() {
            let words = [t!("Go to %{name}", name = name).into(), SharedString::default()];
            let line = self.phone_line(screen, ("link", n), Some(icon), words, End::Nothing);
            let line = line.on_click(cx.listener(move |app, _, _, cx| app.phone_leave_for(id.clone(), cx)));
            others.push(line.into_any_element());
        }
        if track.kind == "Audio" && !self.is_away() {
            let actions = [
                (texts!("Instant Mix"), t!("Instant mix"), IconName::ListPlus),
                (texts!("Add to playlist"), t!("Add to playlist"), IconName::ListPlus),
            ];
            for (action, name, icon) in actions {
                let icon = if action == "Instant Mix" {
                    IconName::ListMusic
                } else {
                    icon
                };
                let track = track.clone();
                let words = [name.into(), SharedString::default()];
                let line = self.phone_line(screen, action, Some(icon), words, End::Nothing);
                let line = line.on_click(cx.listener(move |app, _, window, cx| {
                    app.phone_close(cx);
                    app.media_action(action, vec![track.clone()], false, window, cx);
                }));
                others.push(line.into_any_element());
            }
        }
        others.extend(self.phone_player_plugins(now, screen, cx));
        for group in [others, stop.into_iter().map(|line| entry(line, cx)).collect()] {
            if !group.is_empty() && !lines.is_empty() {
                lines.push(rule());
            }
            lines.extend(group);
        }
        lines
    }

    /// Opens a page. The song goes on in the small bar.
    pub(super) fn phone_leave_for(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some(video) = &mut self.video {
            video.menu = None;
            video.minimized = true;
        }
        // A question about a form with changes stays when the page of the song goes.
        self.phone.cover = self.phone_cover();
        if self.page != crate::browse::Page::Details(id.clone()) {
            self.open(id, cx);
        }
        cx.notify();
    }
}

/// Where on the bar a finger is.
fn ratio(x: Pixels, bar: Bounds<Pixels>) -> f32 {
    ((x - bar.left()) / bar.size.width.max(px(1.))).clamp(0., 1.)
}

/// Takes the finger on the seek bar.
fn phone_song_finger(bar: Bounds<Pixels>, cx: &mut Context<Desktop>) -> impl IntoElement + use<> {
    let app = cx.weak_entity();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox: Hitbox, window, _| {
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                let is_start = event.phase == TouchPhase::Started;
                if !phase.bubble() || (is_start && !hitbox.is_hovered_at(event.position, window)) {
                    return;
                }
                let is_taken = app.update(cx, |app, cx| app.phone_song_seek(event, bar, cx));
                if is_taken.unwrap_or(false) {
                    cx.stop_propagation();
                    if is_start {
                        window.prevent_default();
                    }
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::{
        BOOK, Bounds, Duration, Item, Look, LyricLine, SONG, Screen, glide, heading, is_timed, maker, ratio, sung,
        tone, under_words,
    };
    use crate::player::{MENUS, MORE};
    use crate::{
        look::{self, Place},
        phone::parts::with_theme,
    };
    use gpui_kit::{Edges, point, px, size};
    use serde_json::{Value, json};

    #[test]
    fn the_color_of_a_cover_goes_with_the_words_of_a_theme() {
        let cover = tone(&[200, 60, 30, 255].repeat(100));
        for (page, is_light) in [
            ("background: #ffffff; color: #555555", true),
            ("background: #000000", false),
        ] {
            with_theme(&format!("html, body, .backgroundContainer {{ {page} }}"), || {
                let look = Look::page(Place::Home);
                let color = under_words(cover, &look);
                assert!(look::contrast(look.ink, color) >= 4.5, "{page}: {color:?}");
                assert!(color != look.paper && (color.l > 0.5) == is_light, "{page}: {color:?}");
            });
        }
    }

    fn item(value: Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    fn screen(width: f32, height: f32, [top, bottom, left]: [f32; 3]) -> Screen {
        let safe = Edges {
            top: px(top),
            bottom: px(bottom),
            left: px(left),
            ..Default::default()
        };
        Screen::new(size(px(width), px(height)), safe, px(16.))
    }

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<gpui_kit::Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn everything_is_where_the_design_has_it() {
        let upright = screen(360., 780., [32., 20., 0.]).song();
        assert_eq!(upright.head, rect(4., 32., 352., 48.));
        assert_eq!(upright.cover, Some(rect(24., 104., 312., 312.)));
        assert_eq!(upright.lyrics, rect(24., 104., 312., 400.));
        assert_eq!((upright.names.top(), upright.bar.top()), (px(440.), px(522.)));
        assert_eq!(
            (upright.steps.top(), upright.tools),
            (px(566.), rect(8., 672., 344., 56.))
        );
        let beside = screen(780., 360., [0., 20., 32.]).song();
        assert_eq!(beside.cover, Some(rect(44., 40., 280., 280.)));
        assert_eq!(
            (beside.names.origin, beside.bar),
            (point(px(348.), px(24.)), rect(348., 106., 384., 4.))
        );
        assert_eq!(
            (beside.steps.top(), beside.tools),
            (px(150.), rect(340., 256., 400., 56.))
        );
    }

    #[test]
    fn nothing_covers_something_else_on_other_screens() {
        for (width, height) in [
            (320., 568.),
            (360., 640.),
            (412., 915.),
            (800., 1280.),
            (1280., 800.),
            (844., 390.),
        ] {
            let screen = screen(width, height, [24., 20., 0.]);
            let places = screen.song();
            let cover = places.cover.unwrap();
            let parts = [places.names, places.bar, places.steps, places.tools];
            for (n, part) in parts.iter().enumerate() {
                assert!(!cover.intersects(part), "{width}x{height}: {cover:?} {part:?}");
                assert!(part.bottom() <= px(height) && part.left() >= px(0.) && part.right() <= px(width));
                let next = parts.get(n + 1);
                assert!(
                    next.is_none_or(|next| part.bottom() <= next.top()),
                    "{width}x{height}: {n}"
                );
            }
            assert!(
                cover.top() >= px(24.) && cover.bottom() <= px(height),
                "{width}x{height}: {cover:?}"
            );
        }
        // Half a screen has no room for a cover, and the buttons are still there.
        let half = screen(360., 390., [32., 0., 0.]).song();
        assert!(half.cover.is_none() && half.bar.top() > half.head.bottom());
    }

    #[test]
    fn a_book_and_a_song_have_their_own_buttons() {
        for tools in [SONG, BOOK] {
            assert_eq!(tools[2..], ["favorite", MORE]);
        }
        assert!(BOOK[..2].iter().chain(&SONG[1..2]).all(|key| MENUS.contains(key)));
    }

    #[test]
    fn the_lyrics_follow_the_song() {
        let line = |start: Option<i64>| -> LyricLine {
            serde_json::from_value(json!({"Text": "x", "Start": start.map(|start| start * 10_000_000)})).unwrap()
        };
        let lines = [Some(2), Some(5), Some(9)].map(line);
        assert_eq!(
            [0., 2., 8.9, 60.].map(|at| sung(&lines, at)),
            [None, Some(0), Some(1), Some(2)]
        );
        assert!(is_timed(&lines) && !is_timed(&[line(None)]));
        assert_eq!(sung(&[line(None)], 5.), None);
        // They glide there, and the last pixel does not take for ever.
        assert!((25. ..40.).contains(&f32::from(glide(px(100.), Duration::from_millis(32)))));
        assert_eq!(glide(px(-0.5), Duration::from_millis(1)), px(-0.5));
    }

    #[test]
    fn a_page_says_where_the_song_is_from() {
        let song =
            item(json!({"Name": "Ropes", "Type": "Audio", "Album": "Low Water", "AlbumArtist": "The Tidemarks"}));
        assert_eq!(heading(&song, None, true), ["Plays from the album", "Low Water"]);
        assert_eq!(heading(&song, None, false), ["From the album", "Low Water"]);
        assert_eq!(heading(&song, Some("Kitchen"), true), ["Kitchen", "Low Water"]);
        assert_eq!(maker(&song), "The Tidemarks");
        let alone = item(json!({"Name": "Ropes", "Type": "Audio", "Artists": ["Ada Holt", "Ben Sample"]}));
        assert_eq!(
            (heading(&alone, None, false)[0].as_str(), maker(&alone)),
            ("", "Ada Holt, Ben Sample".into())
        );
        let mut book = json!({"Name": "The Log Book", "Type": "AudioBook", "Album": "The Log Book",
            "Artists": ["Ada Holt"], "AlbumArtists": [{"Id": "1", "Name": "Tobias Wren"}]});
        assert_eq!(heading(&item(book.clone()), None, true), ["Audiobook", "The Log Book"]);
        assert_eq!(maker(&item(book.clone())), "Read by Ada Holt");
        // Without another author nobody knows who reads.
        book["AlbumArtists"] = json!([]);
        assert_eq!(maker(&item(book)), "Ada Holt");
    }

    #[test]
    fn white_words_stand_out_on_the_color_of_every_cover() {
        // Blue comes first.
        let red = tone(&[0, 0, 255, 255].repeat(900));
        assert!(red.h < 0.02 && red.s <= 0.45 && red.l <= 0.2, "{red:?}");
        assert!(tone(&[255; 4000]).l <= 0.2 && tone(&[0; 4000]).l >= 0.1);
        assert!(tone(&[]).l <= 0.2);
    }

    #[test]
    fn a_finger_beside_the_bar_is_at_its_end() {
        let bar = rect(24., 522., 312., 4.);
        assert_eq!(
            [0., 24., 180., 336., 360.].map(|x| ratio(px(x), bar)),
            [0., 0., 0.5, 1., 1.]
        );
    }
}
