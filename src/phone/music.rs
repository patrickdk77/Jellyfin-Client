//! The pages of an album, an artist, a song, an audiobook and a book.

use super::{
    PhonePage, Screen,
    card::{Card, Shelf},
    frame::Line,
    parts::{Kind, Look, words},
    player::filled,
    sheet::shown,
};
use crate::{
    Desktop,
    browse::Page,
    downloads, language,
    look::{self, Part, Place},
    player::timestamp,
    tv::{self, Shape, length},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::api::Item;
use jfc_text::{number, plural, t, texts};
use std::{ops::Range, sync::atomic::Ordering};

/// The line of a song, and how wide its number is, in dp.
const SONG: f32 = 54.;
const NUMBER: f32 = 28.;
/// The picture beside the names: on a phone and on a tablet.
const COVER: [f32; 2] = [132., 200.];
/// The least and the most width of an album in the list of an artist, in dp.
const ALBUM: [f32; 2] = [99., 160.];
/// A text up to this many lines is whole. Of a longer one the first lines are there.
const WHOLE: usize = 5;
const LINES: usize = 3;
/// The space above the name of a row, in dp.
const ABOVE: f32 = 18.;
const HEART: u32 = 0xff6b81;

/// What only the pages of music and books need.
#[derive(Default)]
pub(crate) struct Music {
    /// The title whose whole text is shown.
    text: Option<String>,
    /// The last library that had squares, because there are photos in it.
    pub(super) squares: Option<String>,
}

/// The part of the page at its upper end and how much of it is above, for a page with this width.
#[derive(Default)]
pub(super) struct Held {
    page: Option<Page>,
    width: Pixels,
    at: Option<(usize, f32)>,
}

/// The part at the upper end of a page, by where the parts start and how high they are.
fn part_above(parts: &[(Pixels, Pixels)], scrolled: Pixels) -> Option<(usize, f32)> {
    let n = parts.iter().rposition(|(top, _)| *top <= scrolled)?;
    let (top, height) = parts[n];
    (scrolled > px(0.)).then(|| (n, ((scrolled - top) / height.max(px(1.))).min(1.)))
}

/// Whether the title has one of these pages.
pub(super) fn has_page(item: &Item) -> bool {
    matches!(
        item.kind.as_str(),
        "MusicAlbum" | "MusicArtist" | "Audio" | "AudioBook" | "Book"
    )
}

/// What stands in a line of an album.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Entry {
    Song(usize),
    /// Another disc starts here.
    Disc(i32),
}

fn entries(songs: &[Item]) -> Vec<Entry> {
    let mut entries = Vec::with_capacity(songs.len());
    for (n, song) in songs.iter().enumerate() {
        let before = n.checked_sub(1).map(|before| songs[before].parent_index_number);
        if let (Some(before), Some(disc)) = (before, song.parent_index_number)
            && before != Some(disc)
        {
            entries.push(Entry::Disc(disc));
        }
        entries.push(Entry::Song(n));
    }
    entries
}

/// The small line about an album, an artist or a book: "2022, 8 songs, 30 min".
fn facts(item: &Item, count: usize) -> String {
    let time = item.duration().filter(|time| *time > 0.).map(length);
    let year = item.production_year.map(|year| year.to_string());
    let count = (count > 0).then(|| match item.kind.as_str() {
        "MusicArtist" => plural!("%{count} album", "%{count} albums", count = count),
        _ => plural!("%{count} song", "%{count} songs", count = count),
    });
    let facts = match item.kind.as_str() {
        "MusicArtist" => vec![count],
        "MusicAlbum" => vec![year, count, time],
        // The server has no length for a book that is read.
        "Book" => vec![year],
        _ => vec![year, time],
    };
    let rating = item.official_rating.clone().filter(|rating| !rating.is_empty());
    let score = item
        .community_rating
        .map(|score| format!("\u{2605} {}", number(score, 1)));
    let facts = facts.into_iter().chain([rating, score]).flatten();
    facts.collect::<Vec<_>>().join(", ")
}

/// A line below everything else: what it is, and its names. A name with an id has a page.
type AboutLine = (String, Vec<(String, Option<String>)>);
/// What a tap on a name does.
type Run = Box<dyn Fn(&mut Desktop, &mut Context<Desktop>)>;

/// What the page says below everything else. People come with what they did.
fn about(item: &Item) -> Vec<AboutLine> {
    let mut lines: Vec<AboutLine> = Vec::new();
    for person in item.people.iter().filter(|person| !person.name.is_empty()) {
        let role = language::server_word(&person.kind);
        let id = Some(person.id.clone()).filter(|id| !id.is_empty());
        let name = (person.name.clone(), id);
        match lines.iter_mut().find(|(other, _)| *other == role) {
            Some((_, names)) => names.push(name),
            None => lines.push((role, vec![name])),
        }
    }
    let studios: Vec<_> = item.studios.iter().map(|studio| studio.name.clone()).collect();
    let others = [
        (t!("Studios"), studios),
        (t!("Genres"), item.genres.clone()),
        (t!("Tags"), item.tags.clone()),
    ];
    let others = others.into_iter().filter(|(_, names)| !names.is_empty());
    lines.extend(others.map(|(label, names)| (label.to_owned(), vec![(names.join(", "), None)])));
    lines
}

/// How many albums stand next to each other in this width, and how wide each one is, in dp.
fn columns(width: f32, gap: f32) -> (usize, f32) {
    let [least, most] = ALBUM;
    let count = ((width + gap) / (least + gap)).floor().max(1.);
    let count = if width / count > most * 1.2 { count + 1. } else { count };
    // gpui draws whole dots, and without the half the last album of a line can have no room there.
    (count as usize, ((width + gap) / count - gap - 0.5).min(most).floor())
}

/// The albums in their order on the page, the last one first. The ones without a year come at the end.
fn newest_first(albums: &[Item]) -> Vec<usize> {
    let mut order: Vec<_> = (0..albums.len()).collect();
    order.sort_by_key(|n| std::cmp::Reverse(albums[*n].production_year));
    order
}

impl Desktop {
    /// Which lines of the part `n` of a page have to be there. The part has `count` of them, each `line` high.
    pub(super) fn phone_part_shown(&self, n: usize, line: Pixels, count: usize, window: &Window) -> Range<usize> {
        let view = self.scroll.bounds();
        let height = view.size.height.max(window.viewport_size().height / 2.);
        let start = self.scroll.bounds_for_item(n).map(|part| part.top() - view.top());
        let offset = start.map_or(px(0.), |start| -self.scroll.offset().y - start);
        shown(offset.max(px(0.)), height, line, count)
    }

    /// A page has other heights when somebody turns the phone. The part at its upper end stays there.
    pub(super) fn phone_hold_place(&mut self, screen: &Screen, window: &mut Window) {
        let width = screen.page().size.width;
        let scroll = self.scroll.clone();
        let start = scroll.bounds().top();
        let parts = (0..scroll.children_count()).filter_map(|n| scroll.bounds_for_item(n));
        let parts: Vec<_> = parts.collect();
        let held = &mut self.phone.spot.held;
        if held.page.as_ref() != Some(&self.page) {
            *held = Held {
                page: Some(self.page.clone()),
                width,
                at: None,
            };
            return;
        }
        let is_drawn = parts.iter().any(|part| (part.size.width - width).abs() < px(1.));
        let parts: Vec<_> = parts
            .iter()
            .map(|part| (part.top() - start, part.size.height))
            .collect();
        if held.width == width {
            held.at = part_above(&parts, -scroll.offset().y);
            return;
        }
        if !is_drawn {
            // The new heights are known after this frame.
            return window.request_animation_frame();
        }
        held.width = width;
        if let Some((n, above)) = held.at
            && let Some((top, height)) = parts.get(n)
        {
            scroll.set_offset(point(scroll.offset().x, -(*top + *height * above)));
            window.request_animation_frame();
        }
    }

    /// The page of the title that is open. `None` if it has another form.
    pub(super) fn phone_music(
        &mut self,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PhonePage> {
        let item = self.tv_opened().filter(|item| has_page(item))?.clone();
        // The page before is not here any more, and this one does not move when rows come or go.
        self.live.drawn.clear();
        self.live.anchor = None;
        self.shelves.resize_with(self.content.rows.len(), ScrollHandle::new);
        let look = &self.phone_look();
        let side = |side: f32| screen.dp(side);
        let rows = std::mem::take(&mut self.content.rows);
        let row = |name: &str| rows.iter().position(|(row, items)| row == name && !items.is_empty());
        let (songs, albums) = (row("Tracks"), row("Albums"));
        let count = songs.or(albums).map_or(0, |n| rows[n].1.len());
        let buttons = self.phone_music_buttons(&item, screen, cx);
        // A page that is low has room for them beside the picture.
        let (beside, below) = if screen.has_rail() {
            (buttons, None)
        } else {
            (None, buttons)
        };
        let mut parts = vec![self.phone_music_head(&item, count, beside, screen, window, cx)];
        // The page has the same parts in both forms, so that it finds its place again when somebody turns the phone.
        parts.push(match below {
            Some(buttons) => {
                let row = div().flex_none().px(side(screen.margin())).pt(side(14.)).pb(side(8.));
                row.child(buttons).into_any_element()
            }
            None => div().flex_none().into_any_element(),
        });
        let is_first = item.kind != "MusicAlbum";
        let text = self.phone_music_text(&item, look, screen, window, cx);
        let (before, after) = if is_first { (text, None) } else { (None, text) };
        parts.extend(before);
        if let Some(n) = songs {
            let list = self.phone_songs((n, &rows[n].1), &item, parts.len(), screen, window, cx);
            parts.push(list);
        }
        parts.extend(after);
        if let Some(n) = albums {
            parts.extend(self.phone_albums((n, &rows[n].1), look, screen, window, cx));
        }
        let mut heads = Vec::new();
        let others = rows.iter().enumerate();
        let others = others.filter(|(n, (_, items))| Some(*n) != songs && Some(*n) != albums && !items.is_empty());
        for (n, (name, items)) in others {
            // The covers of audiobooks are square.
            let shape = if items.iter().all(|item| item.media_type == "Audio") {
                Shape::Square
            } else {
                Shape::of(items, false)
            };
            let shelf = Shelf {
                index: n,
                name: crate::browse::row_title(name).into(),
                goal: None,
                shape,
                width: screen.card(shape),
                plays: false,
                has_second: true,
                away: 0.,
            };
            heads.push(self.phone_shelf_head(&shelf, false, ABOVE, screen, cx));
            let lines = |item: &Item| tv::caption(item, None, false);
            heads.push(self.phone_shelf(&shelf, items, lines, screen, window, cx));
        }
        parts.extend(heads);
        if rows.iter().all(|(_, items)| items.is_empty()) {
            if self.loading {
                parts.push(self.phone_note(t!("Loading..."), screen));
            } else if self.tv.has_failed {
                parts.extend(self.phone_nothing(false, screen, cx));
            }
        }
        parts.extend(self.phone_music_about(&item, look, screen, cx));
        if self.plugins.has_blocks("details") && self.content.item.is_some() {
            let slot = self.plugins.slot("details", Some(&item), cx);
            parts.push(
                div()
                    .px(side(screen.margin()))
                    .pt(side(14.))
                    .child(slot)
                    .into_any_element(),
            );
        }
        self.content.rows = rows;
        self.phone_hold_place(screen, window);
        let is_past = -self.scroll.offset().y > side(100.);
        let view = div()
            .id(("music", self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .restrict_scroll_to_axis()
            .pt(screen.room())
            .pb(screen.end())
            .flex()
            .flex_col()
            .children(parts);
        Some(PhonePage {
            line: Some(Line {
                buttons: self.phone_title_buttons(&item, look, screen, cx),
                ..Line::new(if is_past { item.name.clone() } else { String::new() })
            }),
            content: view.into_any_element(),
        })
    }

    /// How far the download is, the heart and the dots in the line at the top.
    pub(super) fn phone_title_buttons(
        &self,
        item: &Item,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let is_favorite = item.user_data.is_favorite;
        let heart = if is_favorite {
            filled(IconName::Heart, "stroke-width=\"2\"")
        } else {
            Icon::new(IconName::Heart)
        };
        let id = item.id.clone();
        let heart = self
            .phone_button(screen, "heart", heart, 22.)
            .role(Role::Button)
            .aria_label(t!("Favorite"))
            .aria_toggled(if is_favorite { Toggled::True } else { Toggled::False })
            .when(is_favorite, |d| d.text_color(look.bright()))
            .on_click(cx.listener(move |app, _, _, cx| app.change_flag(id.clone(), true, !is_favorite, cx)));
        let dots = self
            .phone_button(screen, "more", Icon::new(IconName::EllipsisVertical), 22.)
            .role(Role::Button)
            .aria_label(t!("More"))
            .on_click(cx.listener(|app, _, _, cx| app.phone_open_menu(None, cx)));
        let mark = self.mark_button(item, cx).map(IntoElement::into_any_element);
        let buttons = [heart.into_any_element(), dots.into_any_element()];
        mark.into_iter().chain(buttons).collect()
    }

    /// The picture with the names beside it.
    fn phone_music_head(
        &self,
        item: &Item,
        count: usize,
        buttons: Option<Div>,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = &self.phone_look();
        let side = |side: f32| screen.dp(side);
        let is_tablet = screen.is_tablet();
        let is_artist = item.kind == "MusicArtist";
        // The cover of a book is a poster.
        let shape = if item.kind == "Book" {
            Shape::Poster
        } else {
            Shape::Square
        };
        let width = COVER[usize::from(is_tablet)] * if shape == Shape::Poster { 0.76 } else { 1. };
        let width = if is_artist && !is_tablet { 108. } else { width };
        let area = [width, shape.height(width)].map(side);
        let image = self.phone_art(item, shape, area[0], 0., window);
        let picture = match image {
            // A face is round, like the one of a person.
            Some(image) if is_artist => {
                let face = img(image).size_full().rounded_full().object_fit(ObjectFit::Cover);
                div()
                    .flex_none()
                    .size(area[0])
                    .rounded_full()
                    .overflow_hidden()
                    .child(face)
            }
            image => {
                let picture = self.phone_frame_of(image, tv::icon(item), area, look, screen);
                picture.when(is_artist, |d| d.rounded_full())
            }
        };
        let size = if is_tablet { 36. } else { 26. };
        let name = div()
            .text_size(side(size))
            .line_height(side(size * 1.15))
            .font_weight(FontWeight::BOLD)
            .line_clamp(4)
            .text_ellipsis();
        let name = self
            .phone_card_words(name, Part::Name, look)
            .child(Part::Name.words(item.name.clone()));
        let original = self.original_title(item).filter(|name| *name != item.name);
        let original = original.map(|name| words(side(13.), 1.35).text_color(look.low()).child(name));
        let links = self.phone_makers(item, look, screen, cx);
        let facts = facts(item, count);
        let facts = (!facts.is_empty()).then(|| {
            let line = div().text_size(side(if is_tablet { 15. } else { 13. }));
            line.line_height(side(18.)).text_color(look.low()).child(facts)
        });
        let names = div()
            .flex_1()
            .min_w_0()
            .child(name)
            .children(original)
            .children(links)
            .children(facts)
            .children(buttons.map(|buttons| buttons.mt(side(12.))));
        div()
            .flex_none()
            .px(side(screen.margin()))
            .flex()
            .items_center()
            .gap(side(16.))
            .when(screen.has_rail(), |d| d.pb(side(10.)))
            .child(picture)
            .child(names)
            .into_any_element()
    }

    /// The album of a song and who made it, each with its page.
    fn phone_makers(&self, item: &Item, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let mut links: Vec<_> = self
            .music_links(item)
            .into_iter()
            .map(|(_, id, name)| (id, name))
            .collect();
        if matches!(item.kind.as_str(), "Book" | "AudioBook") {
            let authors = item.people.iter().filter(|person| person.kind == "Author");
            let authors: Vec<_> = authors.map(|person| (person.id.clone(), person.name.clone())).collect();
            if !authors.is_empty() {
                links = authors;
            }
        } else if item.kind == "MusicArtist" {
            links.clear();
        }
        let bright = link_color(look);
        let links = links.into_iter().take(3).enumerate().map(|(n, (id, name))| {
            if id.is_empty() || !self.can_open(&id) {
                let name = words(side(15.), 1.35).text_color(look.low()).child(name);
                return name.into_any_element();
            }
            // Only the words show, and the finger finds the room above and below them.
            let link = div()
                .id(("maker", n))
                .role(Role::Link)
                .aria_label(name.clone())
                .min_w(side(48.))
                .max_w_full()
                .h(side(48.))
                .my(side(-12.))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_color(bright)
                .child(words(side(15.), 1.35).child(name))
                .on_click(cx.listener(move |app, _, _, cx| app.open(id.clone(), cx)));
            div().flex().child(link).into_any_element()
        });
        links.collect()
    }

    /// The large buttons: play or read, and what the server makes of an album or an artist.
    fn phone_music_buttons(&self, item: &Item, screen: &Screen, cx: &mut Context<Self>) -> Option<Div> {
        let side = |side: f32| screen.dp(side);
        let play = || Some(filled(IconName::Play, "stroke-width=\"2\"").size(side(18.)));
        let icon = |icon: IconName| Some(Icon::new(icon).size(side(20.)));
        let is_started = item.resume_position() > 0.;
        let mut buttons = Vec::new();
        let mut progress = None;
        match item.kind.as_str() {
            "MusicAlbum" => buttons.push((texts!("Play All"), t!("Play all").to_owned(), play())),
            "Audio" => buttons.push(("play", t!("Play").to_owned(), play())),
            "AudioBook" => {
                let left = item.duration().unwrap_or_default() - item.resume_position();
                let name = if is_started && left > 0. {
                    progress = item.duration().map(|time| (item.resume_position() / time) as f32);
                    t!("Resume, %{time} left", time = length(left))
                } else {
                    t!("Play").to_owned()
                };
                buttons.push(("play", name, play()));
            }
            "Book" => {
                let path = item.raw.get("Path").and_then(|path| path.as_str());
                if path.is_none_or(jfc_books::can_read) && !self.is_away() {
                    let (part, place) = tv::place_in_book(item);
                    progress = part;
                    let name = match (is_started, place.is_empty()) {
                        (true, false) => t!("Continue, %{place}", place = place),
                        (true, true) => t!("Continue").to_owned(),
                        (false, _) => t!("Read").to_owned(),
                    };
                    buttons.push(("read", name, icon(IconName::BookOpen)));
                }
            }
            _ => {}
        }
        let is_book = matches!(item.kind.as_str(), "AudioBook" | "Book");
        if is_book && is_started && !buttons.is_empty() {
            buttons.push(("restart", t!("From start").to_owned(), icon(IconName::RotateCcw)));
        }
        if !is_book && !self.is_away() {
            buttons.push((
                texts!("Instant Mix"),
                t!("Instant mix").to_owned(),
                icon(IconName::ListMusic),
            ));
        }
        if buttons.is_empty() {
            return None;
        }
        let first = buttons[0].0;
        let buttons = buttons.into_iter().map(|(action, name, icon)| {
            let kind = if action == first && action != "Instant Mix" {
                Kind::Play
            } else {
                Kind::Plain
            };
            let progress = progress.filter(|_| kind == Kind::Play).map(|part: f32| {
                let bright = Part::Play.at(Place::Title).ink(0xffffff).opacity(0.6);
                let mut round = Part::Play.at(Place::Title).round(div().rounded(side(24.)));
                let corners = Corners::default().refined(round.style().corner_radii.clone());
                let high = side(4.);
                let paint = move |button: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
                    // The button has round ends, and so has the line at its lower edge.
                    let mut line = button;
                    line.origin.y = button.bottom() - high;
                    line.size = size(button.size.width * part.clamp(0., 1.), high);
                    let corners = corners
                        .to_pixels(window.rem_size())
                        .clamp_radii_for_quad_size(button.size);
                    window.with_content_mask(Some(ContentMask { bounds: line }), |window| {
                        window.paint_quad(fill(button, bright).corner_radii(corners));
                    });
                };
                canvas(|_, _, _| (), paint).absolute().inset_0()
            });
            let look = self.phone_look();
            self.phone_wide_button(screen, action, name, icon, kind)
                .when(kind == Kind::Plain && look::now().is_plain(), |d| {
                    d.bg(look.ink.opacity(0.12))
                })
                .relative()
                .px(side(12.))
                .flex_1()
                .min_w_0()
                .children(progress)
                .on_click(cx.listener(move |app, _, window, cx| app.phone_music_act(action, window, cx)))
        });
        let row = div().w_full().max_w(side(500.)).flex().gap(side(10.));
        Some(row.children(buttons.collect::<Vec<_>>()))
    }

    fn phone_music_act(&mut self, action: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.tv_opened().cloned() else { return };
        match action {
            "play" => self.play_title(&item, false, window, cx),
            "restart" if item.media_type != "Book" => self.play_title(&item, true, window, cx),
            "read" | "restart" => self.open_reader(item, action == "restart", window, cx),
            _ => self.media_action(action, vec![item], true, window, cx),
        }
        cx.notify();
    }

    /// What the server says about the title. A long text is whole after a tap.
    pub(super) fn phone_music_text(
        &self,
        item: &Item,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let text = item
            .overview
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())?;
        let text = SharedString::from(text.to_owned());
        let size = side(if screen.is_tablet() { 16. } else { 15. });
        let margin = side(screen.margin());
        let width = (screen.page().size.width - margin * 2.).min(side(640.));
        let run = window.text_style().to_run(text.len());
        let lines = window
            .text_system()
            .shape_text(text.clone(), size, &[run], Some(width), None);
        let lines = lines.map_or(0, |lines| {
            lines.iter().map(|line| line.wrap_boundaries().len() + 1).sum::<usize>()
        });
        let block = div()
            .flex_none()
            .mx(margin)
            .pt(side(12.))
            .w(width)
            .text_size(size)
            .line_height(size * 1.45)
            .text_color(look.soft(0.86));
        if lines <= WHOLE {
            return Some(block.child(text).into_any_element());
        }
        let is_open = self.phone.music.text.as_ref() == Some(&item.id);
        let id = item.id.clone();
        let (more, words) = if is_open {
            (t!("less"), div().child(text))
        } else {
            (t!("more"), div().line_clamp(LINES).text_ellipsis().child(text))
        };
        let more = div()
            .text_color(link_color(look))
            .font_weight(FontWeight::MEDIUM)
            .child(more);
        let block = block
            .id("text")
            .role(Role::Button)
            .aria_label(more_label(is_open))
            .cursor_pointer()
            .child(words)
            .child(more)
            .on_click(cx.listener(move |app, _, _, cx| {
                app.phone.music.text = (!is_open).then(|| id.clone());
                cx.notify();
            }));
        Some(block.into_any_element())
    }

    /// People, genres and links in lines, each with what it is.
    pub(super) fn phone_music_about(
        &self,
        item: &Item,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let color = link_color(look);
        let line = |label: String, values: Vec<AnyElement>| {
            let label = words(side(14.), 1.35)
                .flex_none()
                .w(side(96.))
                .text_color(look.low())
                .child(label);
            let values = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_wrap()
                .gap_x(side(14.))
                .children(values);
            div()
                .min_h(side(28.))
                .flex()
                .items_center()
                .gap(side(8.))
                .child(label)
                .child(values)
        };
        let mut count = 0_usize;
        let mut link = |name: String, run: Run, cx: &mut Context<Self>| {
            count += 1;
            div()
                .id(("about", count))
                .role(Role::Link)
                .aria_label(name.clone())
                .min_w(side(48.))
                .h(side(48.))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(side(14.))
                .line_height(side(19.))
                .text_color(color)
                .child(name)
                .on_click(cx.listener(move |app, _, _, cx| run(app, cx)))
                .into_any_element()
        };
        let mut lines = Vec::new();
        for (label, names) in about(item) {
            // Without the server only the pages of the downloads are here.
            let names = names
                .into_iter()
                .map(|(name, id)| match id.filter(|id| self.can_open(id)) {
                    Some(id) => link(name, Box::new(move |app, cx| app.open(id.clone(), cx)), cx),
                    None => {
                        let text = div().text_size(side(14.)).line_height(side(19.));
                        text.child(name).into_any_element()
                    }
                });
            let names: Vec<_> = names.collect();
            lines.push(line(label, names));
        }
        if crate::has_browser() && !item.external_urls.is_empty() {
            let urls = item.external_urls.iter().map(|url| {
                let address = url.url.clone();
                link(
                    url.name.clone(),
                    Box::new(move |app, cx| app.open_link(&address, cx)),
                    cx,
                )
            });
            let urls: Vec<_> = urls.collect();
            lines.push(line(t!("Links").to_owned(), urls));
        }
        let page = div().flex_none().px(side(screen.margin())).pt(side(16.));
        (!lines.is_empty()).then(|| page.children(lines).into_any_element())
    }

    /// The songs of an album, which is part `part` of the page. Only the ones close to the screen are there.
    fn phone_songs(
        &self,
        (row, songs): (usize, &[Item]),
        album: &Item,
        part: usize,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = &self.phone_look();
        let entries = entries(songs);
        let line = screen.dp(SONG);
        let range = self.phone_part_shown(part, line, entries.len(), window);
        let leader = album.album_artist.clone().unwrap_or_default();
        let lines = range.clone().map(|n| {
            let place = div().absolute().left_0().w_full().top(line * n as f32).h(line);
            match entries[n] {
                Entry::Disc(disc) => place.child(self.phone_disc(disc, look, screen)),
                Entry::Song(song) => {
                    let item = &songs[song];
                    let artists = item.artists.join(", ");
                    let by = if artists == leader { String::new() } else { artists };
                    place.child(self.phone_song_line((row, song), item, by, look, screen, cx))
                }
            }
        });
        let lines: Vec<_> = lines.collect();
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(line * entries.len() as f32)
            .children(lines)
            .into_any_element()
    }

    /// The line between two discs.
    fn phone_disc(&self, disc: i32, look: &Look, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let name = div().text_size(side(13.)).line_height(side(18.)).text_color(look.low());
        div()
            .size_full()
            .px(side(screen.margin()))
            .flex()
            .items_center()
            .gap(side(12.))
            .child(name.flex_none().child(t!("Disc %{number}", number = disc)))
            .child(div().flex_1().h(px(1.)).bg(look.rule()))
    }

    /// A song with its number, its length and its menu. A tap plays it and everything after it.
    fn phone_song_line(
        &self,
        at: (usize, usize),
        song: &Item,
        by: String,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let is_playing = self.is_playing(song);
        let color = if is_playing { look.bright() } else { look.ink };
        let low = if is_playing { look.bright() } else { look.low() };
        let index = song
            .index_number
            .map_or_else(|| (at.1 + 1).to_string(), |number| number.to_string());
        let number = div().flex_none().w(side(NUMBER)).text_size(side(14.)).text_color(low);
        let number = if is_playing {
            number.child(Icon::new(IconName::AudioLines).size(side(18.)))
        } else {
            number.child(index)
        };
        let names = div()
            .flex_1()
            .min_w_0()
            .child(
                Part::Item
                    .font(words(side(16.), 1.3))
                    .text_color(color)
                    .child(song.name.clone()),
            )
            .children((!by.is_empty()).then(|| words(side(12.), 1.3).text_color(look.low()).child(by)));
        let heart = song.user_data.is_favorite.then(|| {
            let heart = filled(IconName::Heart, "stroke-width=\"2\"").size(side(12.));
            div().flex_none().text_color(look::signal(HEART)).child(heart)
        });
        // Without the server every song on the page is here.
        let mark = self.mark_of(&song.id).filter(|_| !self.is_away());
        let time = song.duration().map(timestamp).unwrap_or_default();
        let label = if is_playing {
            t!("%{name}, playing", name = song.name)
        } else {
            song.name.clone()
        };
        let line = div()
            .id(("song", at.1))
            .role(Role::Button)
            .aria_label(label)
            .size_full()
            .pl(side(screen.margin()))
            .pr(side(48. + 4.))
            .flex()
            .items_center()
            .gap(side(6.))
            .cursor_pointer()
            .child(number)
            .child(names)
            .children(mark.map(downloads::small))
            .children(heart)
            .child(div().flex_none().text_size(side(13.)).text_color(low).child(time))
            .on_click(cx.listener(move |app, _, window, cx| app.open_card(at.0, at.1, window, cx)));
        let dots = self
            .phone_button(screen, "more", Icon::new(IconName::EllipsisVertical), 20.)
            .role(Role::Button)
            .aria_label(t!("More"))
            .on_click(cx.listener(move |app, _, _, cx| app.phone_open_menu(Some(at), cx)));
        div()
            .id(("line", at.1))
            .relative()
            .size_full()
            .child(self.phone_card_menu(line, at, cx))
            .child(
                div()
                    .absolute()
                    .right(side(4.))
                    .top(side((SONG - 48.) / 2.))
                    .child(dots),
            )
            .into_any_element()
    }

    /// The albums of an artist, the last one first.
    fn phone_albums(
        &self,
        (row, albums): (usize, &[Item]),
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let width = screen.page().size.width / side(1.) - screen.margin() * 2.;
        let (count, width) = columns(width, screen.gap());
        let shelf = Shelf {
            index: row,
            name: t!("Albums").into(),
            goal: None,
            shape: Shape::Square,
            width,
            plays: false,
            has_second: true,
            away: 0.,
        };
        let name = self.phone_shelf_head(&shelf, false, ABOVE, screen, cx);
        let cards = newest_first(albums).into_iter().enumerate().map(|(place, n)| {
            let item = &albums[n];
            let year = item.production_year.map(|year| year.to_string()).unwrap_or_default();
            let card = Card {
                n,
                item,
                lines: [item.name.clone(), year],
                // The pictures at the upper end come first.
                away: (place / count) as f32 / 4.,
            };
            self.phone_card(&shelf, card, look, screen, window, cx)
        });
        let cards: Vec<_> = cards.collect();
        let grid = div()
            .flex_none()
            .px(side(screen.margin()))
            .flex()
            .flex_wrap()
            .gap_x(side(screen.gap()))
            .gap_y(side(10.))
            .children(cards);
        vec![name, grid.into_any_element()]
    }
}

/// The color of words that lead somewhere.
fn link_color(look: &Look) -> Hsla {
    let bright = look.bright();
    if look.is_light() {
        bright
    } else {
        Hsla {
            l: bright.l.max(0.73),
            ..bright
        }
    }
}

fn more_label(is_open: bool) -> &'static str {
    if is_open { t!("less") } else { t!("more") }
}

#[cfg(test)]
mod tests {
    use super::{Entry, Item, about, columns, entries, facts, has_page, newest_first, part_above, px};
    use serde_json::{Value, json};

    fn item(value: Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_line_stands_between_the_discs() {
        let song = |disc: Option<i32>| item(json!({"Type": "Audio", "ParentIndexNumber": disc}));
        let of = |discs: &[Option<i32>]| entries(&discs.iter().map(|disc| song(*disc)).collect::<Vec<_>>());
        use Entry::{Disc, Song};
        assert_eq!(
            of(&[Some(1), Some(1), Some(2), Some(4)]),
            [Song(0), Song(1), Disc(2), Song(2), Disc(4), Song(3)]
        );
        // Most albums have one disc, and some songs do not say which one they are from.
        assert_eq!(of(&[Some(2), Some(2)]), [Song(0), Song(1)]);
        assert_eq!(of(&[None, None]), [Song(0), Song(1)]);
        assert_eq!(of(&[Some(1), None]), [Song(0), Song(1)]);
        assert!(of(&[]).is_empty());
    }

    #[test]
    fn a_page_says_what_it_has() {
        let page = |kind: &str| {
            let page = json!({"Type": kind, "ProductionYear": 2022, "RunTimeTicks": 18_000_000_000_i64});
            facts(&item(page), 8)
        };
        assert_eq!(page("MusicAlbum"), "2022, 8 songs, 30 min");
        assert_eq!(page("MusicArtist"), "8 albums");
        assert_eq!(page("AudioBook"), "2022, 30 min");
        assert_eq!(page("Book"), "2022");
        assert_eq!(facts(&item(json!({"Type": "MusicAlbum"})), 0), "");
        assert_eq!(facts(&item(json!({"Type": "MusicAlbum"})), 1), "1 song");
    }

    #[test]
    fn music_and_books_have_these_pages_and_others_do_not() {
        let has = |kind: &str| has_page(&item(json!({"Type": kind})));
        assert!(
            ["MusicAlbum", "MusicArtist", "Audio", "AudioBook", "Book"]
                .into_iter()
                .all(has)
        );
        assert!(
            !["Movie", "Playlist", "Photo", "PhotoAlbum", "Person"]
                .into_iter()
                .any(has)
        );
    }

    #[test]
    fn three_albums_stand_in_a_line_of_a_phone() {
        assert_eq!(columns(328., 10.), (3, 102.));
        // A phone on its side and a tablet have more of them, and none is larger than its picture.
        assert_eq!(columns(668., 10.).0, 6);
        assert!(columns(1144., 14.).1 <= 160.);
        assert_eq!(columns(180., 10.), (1, 160.));
        assert_eq!(columns(60., 10.).0, 1);
        // The line is not longer than the page when every album and every gap is a whole number of dots.
        for width in 320..420 {
            for dots in [2., 2.625, 2.75, 3., 3.5] {
                let (count, side) = columns(width as f32, 10.);
                let line = (side * dots).round() * count as f32 + (10. * dots).round() * (count - 1) as f32;
                assert!(line <= width as f32 * dots, "{width} {dots}: {line}");
            }
        }
    }

    #[test]
    fn the_last_album_comes_first() {
        let albums = [Some(2016), None, Some(2022), Some(2016)].map(|year| item(json!({"ProductionYear": year})));
        assert_eq!(newest_first(&albums), [2, 0, 3, 1]);
    }

    #[test]
    fn a_page_finds_what_is_at_its_upper_end() {
        let parts = [(0., 150.), (150., 60.), (210., 5400.)].map(|(top, height)| (px(top), px(height)));
        assert_eq!(part_above(&parts, px(0.)), None);
        assert_eq!(part_above(&parts, px(75.)), Some((0, 0.5)));
        // In the middle of the songs, whatever is above them.
        assert_eq!(part_above(&parts, px(2910.)), Some((2, 0.5)));
        assert_eq!(part_above(&[], px(75.)), None);
    }

    #[test]
    fn people_stand_with_what_they_did() {
        let book = json!({"Type": "Book", "Genres": ["Sea", "Fog"], "People": [
            {"Name": "Ada Holt", "Id": "a", "Type": "Author"}, {"Name": "Ben Sample", "Type": "Illustrator"},
            {"Name": "Tobias Wren", "Id": "t", "Type": "Author"}]});
        let lines = about(&item(book));
        let names = |n: usize| -> Vec<_> {
            lines[n]
                .1
                .iter()
                .map(|(name, id)| (name.as_str(), id.is_some()))
                .collect()
        };
        assert_eq!(names(0), [("Ada Holt", true), ("Tobias Wren", true)]);
        assert_eq!(names(1), [("Ben Sample", false)]);
        assert_eq!((lines[2].0.as_str(), names(2)), ("Genres", vec![("Sea, Fog", false)]));
        assert!(about(&item(json!({"Type": "Book"}))).is_empty());
    }
}
