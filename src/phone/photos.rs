//! Photos on a phone: the squares of an album and of a library, and one photo with what a finger does there.

use super::{
    PhonePage, Screen,
    dialog::Parts,
    frame::{Line, Sheet},
    menu::Subject,
    parts::{End, Entry, sheet_ink, with_font, words},
    player::{filled, phone_shades},
    sheet::phone_head,
};
use crate::{
    Desktop, browse,
    browse::Page,
    clock_format,
    photos::{Photo, albums_in, facts, with_size},
    tv::{self, Chosen, Shape},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::{api::Item, store::EpisodeArtwork};
use jfc_text::{plural, t, texts};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

/// The space between two squares, and how wide one is at least, on a phone and on a tablet, in dp.
const GAP: f32 = 3.;
const TILE: [f32; 2] = [110., 150.];
/// The space between two photos while a finger moves them, in dp.
const BETWEEN: f32 = 16.;
/// The part of the width that a finger has to move a photo, or how fast it has to be, in dp for each second.
const FAR: f32 = 0.3;
const FAST: f32 = 320.;
/// How long a photo needs to its place after the finger is gone.
const GLIDE: Duration = Duration::from_millis(220);
/// How long a tap waits for a second one.
const TWICE: Duration = Duration::from_millis(280);
/// How much a double tap makes a photo larger.
const LARGER: f32 = 2.5;

/// A photo on its way after the finger is gone.
struct Glide {
    from: Pixels,
    to: Pixels,
    start: Instant,
    /// The photo that is open afterwards, or 0 for the same one.
    step: i32,
}

/// What the viewer needs only on a phone.
#[derive(Default)]
pub(crate) struct Viewer {
    /// How far the photo is beside its place.
    slide: Pixels,
    /// How fast the finger was, and when it has moved the last time.
    speed: f32,
    moved: Option<Instant>,
    /// A finger moves the photo. It does not if it was down before the photo came.
    is_held: bool,
    glide: Option<Glide>,
    tap: Option<Task<()>>,
    /// Everything that the server knows about a photo. The list has only a part of it.
    known: Option<Item>,
    asked: Option<Task<()>>,
}

impl Viewer {
    /// Another photo is open.
    pub(crate) fn turned(&mut self) {
        self.slide = px(0.);
        self.glide = None;
        self.is_held = false;
    }

    fn follow(&mut self, by: Pixels, now: Instant) {
        let time = self.moved.replace(now).map_or(0., |at| (now - at).as_secs_f32());
        if time > 0. {
            // The last events count the most.
            self.speed = self.speed * 0.4 + f32::from(by) / time * 0.6;
        }
        self.slide += by;
    }
}

/// Where a photo goes after the finger: to the one before it, to the next one or back.
fn step(slide: f32, speed: f32, width: f32) -> i32 {
    let is_far = slide.abs() > width * FAR;
    let is_fast = speed.abs() > FAST && speed.signum() == slide.signum();
    if slide == 0. || !(is_far || is_fast) {
        0
    } else if slide < 0. {
        1
    } else {
        -1
    }
}

/// How many squares stand in a line of this width, how wide each one is and how much is between them, in dp. gpui draws
/// whole dots, and a line that is one dot too long has no room for the last square. `dots` is how many a dp has.
fn tiles(width: f32, least: f32, dots: f32) -> (usize, [f32; 2]) {
    let count = ((width + GAP) / (least + GAP)).floor().max(3.);
    let gap = (GAP * dots).round();
    let tile = (((width * dots).floor() - gap * (count - 1.)) / count).floor();
    (count as usize, [tile / dots, gap / dots])
}

/// What is in an album: "2 albums, 86 photos, 1 video".
pub(super) fn contents(items: &[Item]) -> String {
    let count = |is_it: fn(&Item) -> bool| items.iter().filter(|item| is_it(item)).count();
    let albums = count(|item| item.is_folder);
    let photos = count(|item| item.kind == "Photo");
    let videos = items.len() - albums - photos;
    let parts = [
        (albums > 0).then(|| plural!("%{count} album", "%{count} albums", count = albums)),
        (photos > 0).then(|| plural!("%{count} photo", "%{count} photos", count = photos)),
        (videos > 0).then(|| plural!("%{count} video", "%{count} videos", count = videos)),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// How wide the picture of a square is, in dp. A square shows only the middle of a wide photo, so the whole picture is
/// wider than its place.
fn picture_width(item: &Item, tile: f32) -> f32 {
    let ratio = item.primary_image_aspect_ratio.unwrap_or(1.) as f32;
    tile * ratio.clamp(1., 3.)
}

/// Whether a library has squares. `is_known` is for one with photos that are not in this part, because they come later or
/// because the user is far down in it.
fn has_squares(kind: &str, items: &[Item], is_waiting: bool, is_known: bool) -> bool {
    kind == "photos" || is_known || albums_in(items).is_some() || (items.is_empty() && is_waiting)
}

/// How many photos are in an album, as far as the server says it.
fn count_in(album: &Item) -> Option<String> {
    let count = album.recursive_item_count.or(album.child_count);
    let count = count.filter(|count| *count > 0)?;
    Some(plural!("%{count} photo", "%{count} photos", count = count))
}

impl Desktop {
    /// Whether the open page shows photos, or will show them when the server has answered.
    fn phone_has_photos(&self) -> bool {
        let items = self.content.rows.first().map_or(&[][..], |(_, items)| items);
        match &self.page {
            Page::Library(id, _, options) if !options.list && options.may_have_photos() => {
                let had_squares = self.phone.music.squares.as_ref() == Some(id);
                let is_known = had_squares || self.content.has_photos;
                has_squares(&options.kind, items, self.loading, is_known)
            }
            Page::Details(_) => self.tv_opened().is_some_and(|item| match item.kind.as_str() {
                "PhotoAlbum" => true,
                "Folder" => albums_in(items).is_some(),
                _ => false,
            }),
            _ => false,
        }
    }

    /// The page of an album or a library with photos. `None` for another page.
    pub(super) fn phone_photos(
        &mut self,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PhonePage> {
        if !self.phone_has_photos() {
            return None;
        }
        // The page before is not here any more, and this one has no rows that others could come before.
        self.live.drawn.clear();
        self.live.anchor = None;
        let side = |side: f32| screen.dp(side);
        let width = screen.page().size.width / side(1.);
        let dots = f32::from(side(1.)) * window.scale_factor();
        let (columns, [tile, gap]) = tiles(width, TILE[usize::from(screen.is_tablet())], dots);
        let total = self.tv_total();
        let above = self.phone_album_text(screen, window, cx);
        let rows = std::mem::take(&mut self.content.rows);
        let items = rows.first().map_or(&[][..], |(_, items)| items);
        let list = div().id("photos").flex().flex_wrap().gap(side(gap));
        let is_library = self.is_grid();
        if let Page::Library(id, ..) = &self.page
            && (self.content.has_photos || albums_in(items).is_some())
            && self.phone.music.squares.as_ref() != Some(id)
        {
            self.phone.music.squares = Some(id.clone());
        }
        let height = side(tile + gap);
        let list = if is_library {
            self.lines.set_look(columns, side(tile), false);
            let shown = self.lines_here(total, height, height, window);
            let start = self.offset;
            let cards = (shown.before.start..shown.here.end).map(|at| {
                let known = at.checked_sub(start).and_then(|n| Some((n, items.get(n)?)));
                self.phone_tile(known, tile, 0., screen, window, cx)
            });
            let cards = cards.collect();
            let list = self.place_lines(list, &shown, start..start + items.len(), cards, cx);
            self.content.rows = rows;
            // The same address as for the square, or the server makes a second picture and nothing is ever dropped.
            let width = |item: &Item| side(picture_width(item, tile));
            let count = shown.next.len().max(1) as f32;
            for (n, at) in shown.next.clone().enumerate() {
                if let Some(item) = self.tv_item(at) {
                    self.phone_art(item, Shape::Square, width(item), (n + 1) as f32 / count, window);
                }
            }
            let picture = |app: &Self, item: &Item| app.sized_art(item, false, width(item), window);
            self.tv_follow(shown.before.start..shown.next.end, picture, cx);
            self.follow_letter(cx);
            list.into_any_element()
        } else {
            let lines = items.len().div_ceil(columns);
            let range = self.phone_part_shown(usize::from(above.is_some()), height, lines, window);
            let tiles = (range.start * columns..(range.end * columns).min(items.len())).map(|n| {
                let place = div()
                    .absolute()
                    .left(side((tile + gap) * (n % columns) as f32))
                    .top(height * (n / columns) as f32);
                place.child(self.phone_tile(Some((n, &items[n])), tile, 0., screen, window, cx))
            });
            let tiles: Vec<_> = tiles.collect();
            let list = div()
                .relative()
                .flex_none()
                .w_full()
                .h(height * lines as f32)
                .children(tiles);
            self.content.rows = rows;
            list.into_any_element()
        };
        if !is_library {
            self.phone_hold_place(screen, window);
        }
        let items = self.content.rows.first().map_or(&[][..], |(_, items)| items);
        let note = if self.tv.has_failed && items.is_empty() && !self.loading {
            self.phone_nothing(false, screen, cx)
        } else {
            let note = if self.loading {
                t!("Loading...")
            } else {
                t!("There are no photos here")
            };
            items.is_empty().then(|| self.phone_note(note, screen))
        };
        let (name, second) = match &self.page {
            Page::Library(_, name, _) if items.len() < total => {
                let count = plural!("%{count} title", "%{count} titles", count = total);
                (name.clone(), count)
            }
            Page::Library(_, name, _) => (name.clone(), contents(items)),
            _ => {
                let name = self.tv_opened().map(|item| item.name.clone());
                (name.unwrap_or_default(), contents(items))
            }
        };
        let has_photos = |item: &Item| item.kind == "Photo" || (is_library && item.is_folder);
        // They can come in a later part of a library.
        let is_known = matches!(&self.page, Page::Library(id, ..) if self.phone.music.squares.as_ref() == Some(id));
        let has_photos = is_known || items.iter().any(has_photos);
        let play = has_photos.then(|| {
            let button = self.phone_button(screen, "play", Icon::new(IconName::Play), 21.);
            button
                .role(Role::Button)
                .aria_label(t!("Play slideshow"))
                .on_click(cx.listener(|app, _, window, cx| app.phone_start_slideshow(window, cx)))
                .into_any_element()
        });
        let more = self.phone_button(screen, "more", Icon::new(IconName::EllipsisVertical), 22.);
        let more = more.role(Role::Button).aria_label(t!("More"));
        let more = more.on_click(cx.listener(move |app, _, _, cx| {
            if is_library {
                app.phone_open_sheet(Sheet::Wall, cx);
            } else {
                app.phone_open_menu(None, cx);
            }
        }));
        let view = div()
            .id(("photos", self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .restrict_scroll_to_axis()
            .pt(screen.room())
            .pb(screen.end())
            .children(above)
            .child(list)
            .children(note);
        Some(PhonePage {
            line: Some(Line {
                second: second.into(),
                buttons: play.into_iter().chain([more.into_any_element()]).collect(),
                ..Line::new(name)
            }),
            content: view.into_any_element(),
        })
    }

    /// What stands above the squares of an album: its text, its tags and the blocks of plugins.
    fn phone_album_text(&self, screen: &Screen, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let item = self.content.item.as_ref()?;
        let look = &self.phone_look();
        let side = |side: f32| screen.dp(side);
        let text = self.phone_music_text(item, look, screen, window, cx);
        let about = self.phone_music_about(item, look, screen, cx);
        let slot = self.plugins.has_blocks("details").then(|| {
            let slot = self.plugins.slot("details", Some(item), cx);
            div().px(side(screen.margin())).pt(side(14.)).child(slot)
        });
        if text.is_none() && about.is_none() && slot.is_none() {
            return None;
        }
        let above = div().flex_none().pb(side(14.));
        Some(above.children(text).children(about).children(slot).into_any_element())
    }

    /// A square. An album and a video have their name on it, a photo needs none.
    fn phone_tile(
        &self,
        known: Option<(usize, &Item)>,
        width: f32,
        away: f32,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let look = self.phone_look();
        let tile = div()
            .flex_none()
            .size(side(width))
            .overflow_hidden()
            .bg(look.ink.opacity(0.08));
        let Some((n, item)) = known else {
            // The server has not sent it yet.
            return tile.into_any_element();
        };
        let is_photo = item.kind == "Photo";
        let image = self.phone_art(item, Shape::Square, side(picture_width(item, width)), away, window);
        let picture = match image {
            Some(image) => img(image).size_full().object_fit(ObjectFit::Cover).into_any_element(),
            None => {
                let icon = Icon::new(tv::icon(item))
                    .size(side(28.))
                    .text_color(look.ink.opacity(0.25));
                let place = div().size_full().flex().items_center().justify_center();
                place.child(icon).into_any_element()
            }
        };
        let name = (!is_photo).then(|| {
            let (icon, second) = if item.is_folder {
                (IconName::Images, count_in(item))
            } else {
                (IconName::Play, None)
            };
            let stops = [(0.85, 0.), (0., 1.)].map(|(dark, at)| linear_color_stop(black().opacity(dark), at));
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .pt(side(22.))
                .px(side(6.))
                .pb(side(5.))
                .bg(linear_gradient(0., stops[0], stops[1]))
                .text_color(white())
                .flex()
                .items_end()
                .gap(side(5.))
                .child(Icon::new(icon).size(side(14.)).flex_none().mb(side(1.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            words(side(12.), 1.3)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(item.name.clone()),
                        )
                        .children(second.map(|second| words(side(11.), 1.3).opacity(0.8).child(second))),
                )
        });
        let heart = item.user_data.is_favorite.then(|| {
            let heart = filled(IconName::Heart, "stroke-width=\"2\"").size(side(14.));
            div()
                .absolute()
                .right(side(6.))
                .top(side(6.))
                .text_color(white())
                .child(heart)
        });
        let tile = tile
            .id(("photo", n))
            .role(Role::Button)
            .aria_label(item.name.clone())
            .cursor_pointer()
            .child(picture)
            .children(name)
            .children(heart)
            .on_click(cx.listener(move |app, _, window, cx| app.open_card(0, n, window, cx)));
        self.phone_card_menu(tile, (0, n), cx).into_any_element()
    }

    /// Starts with the first photo of the page. The app asks for the ones of a library first.
    fn phone_start_slideshow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, items)) = self.content.rows.first() else {
            return;
        };
        if self.is_grid() {
            if let Some(first) = items.first().cloned() {
                // "Play library" plays the videos if the first title is not a photo.
                self.media_action("Slideshow", vec![first], false, window, cx);
            }
            return;
        }
        let items: Vec<_> = items.iter().filter(|item| item.kind == "Photo").cloned().collect();
        if let Some(id) = items.first().map(|item| item.id.clone()) {
            self.open_photos(items, &id, true, window, cx);
        }
    }

    /// How a library with photos is sorted and what is left out.
    pub(super) fn phone_wall_lines(&self, screen: &Screen, cx: &mut Context<Self>) -> Option<Parts> {
        const LINE: [f32; 2] = [50., 15.];
        let Page::Library(_, _, options) = &self.page else {
            return None;
        };
        let end = |is_on: bool| if is_on { End::Check } else { End::Nothing };
        let change = |run: fn(&mut browse::LibraryOptions, usize), n: usize| {
            move |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                app.phone.sheet = None;
                app.change_view(cx, |options| run(options, n));
            }
        };
        let sorts = browse::SORTS.iter().enumerate().map(|(n, sort)| {
            let entry = Entry::new(
                IconName::ArrowDownAZ,
                jfc_text::t(sort.0),
                change(|options, n| options.sort = n, n),
            );
            entry.end(end(options.sort == n))
        });
        let ways = [
            (texts!("Ascending"), IconName::ArrowUp),
            (texts!("Descending"), IconName::ArrowDown),
        ];
        let ways = ways.into_iter().enumerate().map(|(n, (name, icon))| {
            let entry = Entry::new(
                icon,
                jfc_text::t(name),
                change(|options, n| options.descending = n == 1, n),
            );
            entry.end(end(options.descending == (n == 1)))
        });
        let filters = browse::FILTERS.iter().enumerate().map(|(n, filter)| {
            let entry = Entry::new(
                IconName::Funnel,
                jfc_text::t(filter.0),
                change(|options, n| options.filter = n, n),
            );
            entry.end(end(options.filter == n))
        });
        let more = Entry::new(
            IconName::SlidersHorizontal,
            t!("More filters"),
            |app: &mut Self, _, cx| {
                app.phone.sheet = None;
                app.load_filters(cx, |app, options| {
                    if let Page::Library(_, _, view) = &app.page {
                        let facets = view.facets.clone();
                        app.media_dialog = Some(crate::media::Dialog::Filters(options, facets));
                    }
                });
            },
        );
        let list = Entry::new(IconName::List, t!("List"), change(|options, _| options.list = true, 0));
        let groups: [Vec<Entry>; 4] = [
            sorts.collect(),
            ways.collect(),
            filters.chain([more.end(End::Arrow)]).collect(),
            vec![list],
        ];
        let mut lines = Vec::new();
        let mut count = 0_usize;
        for group in groups {
            if !lines.is_empty() {
                lines.push(self.phone_rule(screen, sheet_ink().opacity(0.1)).into_any_element());
            }
            for entry in group {
                count += 1;
                lines.push(
                    self.phone_entry(screen, ("wall", count), entry, LINE, cx)
                        .into_any_element(),
                );
            }
        }
        Some((
            phone_head(screen, t!("Sort and filter").into(), None, Vec::new()),
            lines,
        ))
    }

    /// The photo with the ones beside it, and the buttons over it.
    pub(crate) fn phone_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let screen = &Screen::of(window);
        self.phone_glide(window, cx);
        let view = window.viewport_size();
        let photos = self.photos.as_ref()?;
        // The ones beside it are decoded before a finger or the slideshow shows them.
        for photo in photos.images.values() {
            if let Photo::Ready(image) = photo {
                let _ = image.clone().use_render_image(window, cx);
            }
        }
        let count = photos.items.len();
        let slide = photos.phone.slide;
        let steps: &[i32] = match (count > 1, slide > px(0.)) {
            _ if slide == px(0.) => &[0],
            (true, true) => &[-1, 0],
            (true, false) => &[0, 1],
            (false, _) => &[0],
        };
        let mut pages = Vec::new();
        for step in steps {
            let index = (photos_index(self.photos.as_ref()?.index, *step, count)).min(count - 1);
            let place = slide + (view.width + screen.dp(BETWEEN)) * *step as f32;
            pages.push(self.phone_photo_at(index, *step == 0, place, screen, window, cx));
        }
        let photos = self.photos.as_ref()?;
        let mut parts = pages;
        if photos.controls {
            // On its side nothing stands below the photo.
            let count = if screen.has_rail() { 1 } else { 2 };
            parts.extend(phone_shades(screen).into_iter().take(count));
            parts.extend(self.phone_photo_tools(screen, cx));
        }
        let message = self.phone_page_message(screen, cx).map(|message| {
            let place = div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(screen.bottom() + screen.dp(72.));
            place.child(message).into_any_element()
        });
        parts.extend(message);
        let stage = with_font(div())
            .id("photo")
            .absolute()
            .inset_0()
            .occlude()
            .overflow_hidden()
            .bg(black())
            .text_color(white())
            .on_click(cx.listener(|app, event: &ClickEvent, window, cx| app.phone_tap_photo(event, window, cx)))
            .on_scroll(cx.listener(|app, event: &ScrollEvent, window, cx| app.phone_slide_photo(event, window, cx)))
            .on_pinch(cx.listener(|app, event: &PinchEvent, window, cx| {
                if let Some(photos) = &mut app.photos {
                    photos.phone.turned();
                    let zoom = photos.zoom * (1. + event.delta);
                    photos.zoom_to(zoom, event.position, window.viewport_size());
                    cx.notify();
                }
            }));
        Some(stage.children(parts).into_any_element())
    }

    /// One photo at a place beside the middle. Until it is here the small one of the page stands there.
    fn phone_photo_at(
        &mut self,
        index: usize,
        is_open: bool,
        place: Pixels,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = window.viewport_size();
        let frame = div()
            .absolute()
            .left(place)
            .top_0()
            .w(view.width)
            .h(view.height)
            .flex()
            .items_center()
            .justify_center();
        let Some(photos) = &mut self.photos else {
            return frame.into_any_element();
        };
        let item = &photos.items[index];
        let has_failed = matches!(photos.images.get(&item.id), Some(Photo::Failed));
        let image = match photos.images.get(&item.id) {
            Some(Photo::Ready(image)) => image.clone().use_render_image(window, cx),
            _ => None,
        };
        let is_larger = is_open && photos.zoom > 1.;
        if let (Some(image), true) = (&image, is_larger) {
            let size = image.size(0).map(|side| side.0 as f32);
            let fit = (f32::from(view.width) / size.width).min(f32::from(view.height) / size.height) * photos.zoom;
            let spare = |side: f32, view: Pixels| ((px(side * fit) - view) / 2.).max(px(0.));
            let spare = point(spare(size.width, view.width), spare(size.height, view.height));
            photos.pan.x = photos.pan.x.clamp(-spare.x, spare.x);
            photos.pan.y = photos.pan.y.clamp(-spare.y, spare.y);
        }
        let (zoom, pan) = if is_larger {
            (photos.zoom, photos.pan)
        } else {
            (1., Point::default())
        };
        let picture = match image {
            Some(image) => Some(img(image)),
            None => {
                let client = self.client.as_ref();
                let url = |wide| browse::artwork(client?, item, wide, EpisodeArtwork::Still);
                let known = [true, false].into_iter().filter_map(url);
                let known = known.into_iter().find_map(|url| self.images.get(&url)?.clone());
                let tile = || self.images.iter().find(|(url, _)| url.contains(&item.id))?.1.clone();
                known.or_else(tile).map(img)
            }
        };
        let picture = picture.map(|image| {
            image
                .flex_shrink_0()
                .relative()
                .left(pan.x)
                .top(pan.y)
                .w(relative(zoom))
                .h(relative(zoom))
                .object_fit(ObjectFit::Contain)
        });
        let words = has_failed.then(|| {
            let words = div().absolute().text_size(screen.dp(15.)).line_height(screen.dp(21.));
            words.child(t!("Could not load this photo"))
        });
        frame.children(picture).children(words).into_any_element()
    }

    /// The place of the photo and the buttons: below an upright photo, and in one line above one on its side.
    fn phone_photo_tools(&self, screen: &Screen, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let Some(photos) = &self.photos else { return Vec::new() };
        let item = photos.current();
        let count = photos.items.len();
        let is_favorite = item.user_data.is_favorite;
        let is_running = photos.slideshow.is_some();
        let tools = [
            (
                "space",
                t!("Slideshow"),
                Icon::new(if is_running { IconName::Pause } else { IconName::Play }),
                count > 1,
            ),
            (
                "favorite",
                t!("Favorite"),
                if is_favorite {
                    filled(IconName::Heart, "stroke-width=\"2\"")
                } else {
                    Icon::new(IconName::Heart)
                },
                true,
            ),
            (
                "download",
                t!("Download"),
                Icon::new(IconName::Download),
                crate::can_download() && !self.is_away(),
            ),
            ("info", t!("Details"), Icon::new(IconName::Info), true),
        ];
        let tools = tools.into_iter().filter(|(.., is_shown)| *is_shown);
        let is_beside = screen.has_rail();
        let tools = tools.map(|(key, name, icon, _)| {
            let is_on = (key == "favorite" && is_favorite) || (key == "space" && is_running);
            let toggled = if is_on { Toggled::True } else { Toggled::False };
            let button = div()
                .id(key)
                .role(Role::Button)
                .aria_label(name)
                .when(matches!(key, "favorite" | "space"), |d| d.aria_toggled(toggled))
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(side(4.))
                .cursor_pointer()
                .when(key == "favorite" && is_favorite, |d| {
                    d.text_color(self.phone_bright_over())
                })
                .child(icon.size(side(if is_beside { 22. } else { 23. })))
                .on_click(cx.listener(move |app, _, window, cx| {
                    cx.stop_propagation();
                    app.phone_photo_tool(key, window, cx);
                }));
            if is_beside {
                button.size(side(48.)).into_any_element()
            } else {
                let name = words(side(11.), 1.35).opacity(0.72).child(name);
                button.w(side(76.)).h(side(56.)).child(name).into_any_element()
            }
        });
        let tools: Vec<_> = tools.collect();
        let back = self
            .phone_button(screen, "back", Icon::new(IconName::ArrowLeft), 24.)
            .role(Role::Button)
            .aria_label(t!("Back"))
            .on_click(cx.listener(|app, _, window, cx| {
                cx.stop_propagation();
                app.photo_key("escape", window, cx);
            }));
        let place = if count > 1 {
            t!("%{number} of %{count}", number = photos.index + 1, count = count)
        } else {
            item.name.clone()
        };
        let place = words(side(16.), 1.35)
            .flex_1()
            .min_w_0()
            .font_weight(FontWeight::SEMIBOLD)
            .child(place);
        let head = div()
            .absolute()
            .left(screen.side() + side(if is_beside { 0. } else { 4. }))
            .right(screen.side() + side(if is_beside { 0. } else { 4. }))
            .top(screen.safe.top + side(if is_beside { 4. } else { 0. }))
            .h(side(48.))
            .flex()
            .items_center()
            .child(back)
            .child(place);
        if is_beside {
            return vec![head.children(tools).into_any_element()];
        }
        let line = div()
            .absolute()
            .left(side(8.))
            .right(side(8.))
            .bottom(screen.bottom() + side(8.))
            .flex()
            .justify_around()
            .children(tools);
        vec![head.into_any_element(), line.into_any_element()]
    }

    fn phone_photo_tool(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if key == "info" {
            self.phone_open_sheet(Sheet::Photo, cx);
            return self.phone_ask_photo(cx);
        }
        self.photo_key(key, window, cx);
        // The slideshow takes the buttons away after a moment.
        self.show_photo_controls(cx);
    }

    /// The first tap waits for a second one, which makes the photo larger.
    fn phone_tap_photo(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(photos) = &mut self.photos else { return };
        if photos.phone.tap.take().is_some() {
            let zoom = if photos.zoom > 1. { 1. } else { LARGER };
            photos.zoom_to(zoom, event.position(), window.viewport_size());
            return cx.notify();
        }
        photos.phone.tap = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TWICE).await;
            let _ = this.update(cx, |app, cx| {
                let Some(photos) = &mut app.photos else { return };
                photos.phone.tap = None;
                if photos.controls {
                    photos.controls = false;
                    cx.notify();
                } else {
                    app.show_photo_controls(cx);
                }
            });
        }));
    }

    /// Follows a finger. It moves a large photo, and otherwise it goes on to the next one.
    fn phone_slide_photo(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ScrollDelta::Pixels(delta) = event.delta else {
            return;
        };
        let width = window.viewport_size().width;
        let unit = Screen::of(window).dp(1.);
        let Some(photos) = &mut self.photos else { return };
        if photos.zoom > 1. {
            photos.pan += delta;
            if event.touch_phase == TouchPhase::Ended {
                // The next tap would only end the way that is left.
                window.stop_touch_momentum();
            }
            return cx.notify();
        }
        let has_others = photos.items.len() > 1;
        let phone = &mut photos.phone;
        match event.touch_phase {
            TouchPhase::Started => {
                (phone.is_held, phone.speed, phone.moved) = (true, 0., None);
                if let Some(glide) = phone.glide.take().filter(|glide| glide.step != 0) {
                    // The next finger does not wait for the photo.
                    let index = photos_index(photos.index, glide.step, photos.items.len());
                    self.turn_photo(index, cx);
                    if let Some(photos) = &mut self.photos {
                        photos.phone.is_held = true;
                    }
                    return;
                }
                phone.follow(delta.x, Instant::now());
            }
            TouchPhase::Moved if phone.is_held => {
                // One that is alone does not go far.
                phone.follow(if has_others { delta.x } else { delta.x / 3. }, Instant::now());
            }
            TouchPhase::Ended | TouchPhase::Cancelled if phone.is_held => {
                phone.is_held = false;
                let is_over = event.touch_phase == TouchPhase::Cancelled || !has_others;
                // A finger that has rested before it went up was not fast.
                let is_fresh = phone.moved.is_some_and(|at| at.elapsed() < Duration::from_millis(80));
                let speed = if is_fresh { phone.speed / f32::from(unit) } else { 0. };
                let slide = phone.slide / unit;
                let step = if is_over { 0 } else { step(slide, speed, width / unit) };
                phone.glide = Some(Glide {
                    from: phone.slide,
                    to: -(width + unit * BETWEEN) * step as f32,
                    start: Instant::now(),
                    step,
                });
                window.stop_touch_momentum();
            }
            _ => return,
        }
        cx.notify();
    }

    /// Moves a photo on its way, and opens the next one at the end.
    fn phone_glide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(photos) = &mut self.photos else { return };
        let phone = &mut photos.phone;
        let Some(glide) = &phone.glide else { return };
        let part = (glide.start.elapsed().as_secs_f32() / GLIDE.as_secs_f32()).min(1.);
        // Fast at first, and slower at its place.
        phone.slide = glide.from + (glide.to - glide.from) * (1. - (1. - part).powi(3));
        if part < 1. {
            return window.request_animation_frame();
        }
        let step = glide.step;
        phone.turned();
        if step != 0 {
            let index = photos_index(photos.index, step, photos.items.len());
            self.turn_photo(index, cx);
        }
    }

    /// Asks for everything about the open photo while its details are shown.
    pub(crate) fn phone_ask_photo(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.phone.sheet, Some(Sheet::Photo)) {
            return;
        }
        let (Some(photos), Some(client)) = (&mut self.photos, self.client.clone()) else {
            return;
        };
        let id = photos.current().id.clone();
        if photos.phone.known.as_ref().is_some_and(|known| known.id == id) {
            return;
        }
        let task = cx.background_spawn(async move { client.item(&id).map(|item| with_size(&client, item)) });
        photos.phone.asked = Some(cx.spawn(async move |this, cx| {
            let item = task.await;
            let _ = this.update(cx, |app, cx| {
                match (item, &mut app.photos) {
                    (Ok(item), Some(photos)) => photos.phone.known = Some(item),
                    (Err(e), Some(_)) => app.notice = e.to_string(),
                    _ => {}
                }
                cx.notify();
            });
        }));
    }

    /// What the camera has written into the open photo, and the menu that it has on its page.
    pub(super) fn phone_photo_facts(&self, screen: &Screen, cx: &mut Context<Self>) -> Option<Parts> {
        let side = |side: f32| screen.dp(side);
        let photos = self.photos.as_ref()?;
        let current = photos.current();
        let known = photos.phone.known.as_ref().filter(|known| known.id == current.id);
        let item = known.unwrap_or(current);
        let rows = facts(item, &self.settings.ui.date_format, clock_format());
        let mut lines: Vec<_> = rows
            .into_iter()
            .map(|(label, value)| {
                let label = self
                    .phone_look()
                    .weaken(div(), 0.6)
                    .flex_none()
                    .w(side(96.))
                    .child(jfc_text::t(label));
                let line = div().flex_none().px(side(16.)).py(side(5.)).flex();
                line.text_size(side(15.))
                    .line_height(side(20.))
                    .child(label)
                    .child(div().flex_1().min_w_0().child(value))
                    .into_any_element()
            })
            .collect();
        let about = item
            .overview
            .clone()
            .map(browse::overview_text)
            .filter(|text| !text.is_empty());
        lines.extend(about.map(|text| self.phone_note(text, screen)));
        let rows = self.content.rows.iter().enumerate();
        let mut places = rows.filter_map(|(row, (_, items))| {
            let n = items.iter().position(|item| item.id == current.id)?;
            Some((row, n))
        });
        let place = places
            .next()
            .filter(|_| !self.manage_actions(std::slice::from_ref(current), true).is_empty());
        if let Some(at) = place {
            let subject = Subject::card(current, Chosen::new(current, at));
            let more = Entry::new(IconName::Ellipsis, t!("More"), move |app: &mut Self, _, cx| {
                // The menu can delete the photo or open another page.
                app.close_photos(cx);
                app.phone_open_sheet(Sheet::Menu(subject.clone()), cx);
            });
            lines.push(self.phone_rule(screen, sheet_ink().opacity(0.1)).into_any_element());
            let more = self.phone_entry(screen, "photo-more", more.end(End::Arrow), [50., 15.], cx);
            lines.push(more.into_any_element());
        }
        Some((phone_head(screen, t!("Details").into(), None, Vec::new()), lines))
    }

    /// The page of a photo, which only a link leads to. The viewer has everything else.
    pub(super) fn phone_photo_page(
        &mut self,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<PhonePage> {
        let item = self.tv_opened().filter(|item| item.kind == "Photo")?.clone();
        let look = &self.phone_look();
        let side = |side: f32| screen.dp(side);
        let margin = screen.margin();
        let width = (screen.page().size.width / side(1.) - margin * 2.).min(560.);
        let ratio = item.primary_image_aspect_ratio.unwrap_or(1.5).clamp(0.6, 3.) as f32;
        let height = (width / ratio).min(screen.size.height / side(1.) * 0.55);
        let image: Option<Arc<Image>> = self.phone_art(&item, Shape::Square, side(width), 0., window);
        let picture = div()
            .id("view")
            .role(Role::Button)
            .aria_label(item.name.clone())
            .w(side(height * ratio))
            .max_w_full()
            .h(side(height))
            .rounded(side(8.))
            .overflow_hidden()
            .bg(look.ink.opacity(0.08))
            .cursor_pointer()
            .children(image.map(|image| img(image).size_full().rounded(side(8.)).object_fit(ObjectFit::Cover)));
        let photo = item.clone();
        let picture = picture.on_click(cx.listener(move |app, _, window, cx| {
            app.open_photos(vec![photo.clone()], &photo.id, false, window, cx);
        }));
        let rows = facts(&item, &self.settings.ui.date_format, clock_format());
        let rows = rows.into_iter().map(|(label, value)| {
            let label = div()
                .flex_none()
                .w(side(96.))
                .text_color(look.low())
                .child(jfc_text::t(label));
            let line = div().flex().py(side(5.)).text_size(side(15.)).line_height(side(20.));
            line.child(label).child(div().flex_1().min_w_0().child(value))
        });
        let about = item
            .overview
            .clone()
            .map(browse::overview_text)
            .filter(|text| !text.is_empty());
        let about = about.map(|text| {
            let about = div().mt(side(12.)).text_size(side(15.)).line_height(side(21.75));
            about.text_color(look.soft(0.86)).child(text)
        });
        let view = div()
            .id(("photo", self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(screen.room())
            .pb(screen.end())
            .px(side(margin))
            .child(picture)
            .child(div().mt(side(12.)).children(rows))
            .children(about);
        Some(PhonePage {
            line: Some(Line {
                buttons: self.phone_title_buttons(&item, look, screen, cx),
                ..Line::new(item.name.clone())
            }),
            content: view.into_any_element(),
        })
    }
}

/// The photo so many steps further. After the last one comes the first one.
fn photos_index(index: usize, step: i32, count: usize) -> usize {
    (index as i64 + i64::from(step)).rem_euclid(count.max(1) as i64) as usize
}

#[cfg(test)]
mod tests {
    use super::{Instant, Item, Viewer, contents, has_squares, photos_index, px, step, tiles};
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn a_finger_goes_on_far_or_fast_and_otherwise_back() {
        assert_eq!([step(-120., 0., 360.), step(120., 0., 360.)], [1, -1]);
        assert_eq!([step(-60., 0., 360.), step(0., -900., 360.)], [0, 0]);
        assert_eq!([step(-30., -900., 360.), step(30., 900., 360.)], [1, -1]);
        // One that goes back at the end does not want the next photo.
        assert_eq!(step(-60., 900., 360.), 0);
    }

    #[test]
    fn the_photos_go_round() {
        assert_eq!(
            [photos_index(0, -1, 3), photos_index(2, 1, 3), photos_index(1, 1, 3)],
            [2, 0, 2]
        );
        assert_eq!(photos_index(0, 1, 1), 0);
    }

    #[test]
    fn a_photo_follows_the_finger() {
        let start = Instant::now();
        let mut viewer = Viewer::default();
        for n in 0..5 {
            viewer.follow(px(-10.), start + Duration::from_millis(10 * n));
        }
        assert_eq!(viewer.slide, px(-50.));
        assert!((-1000. ..-800.).contains(&viewer.speed), "{}", viewer.speed);
        viewer.turned();
        assert_eq!(viewer.slide, px(0.));
    }

    #[test]
    fn three_squares_fill_an_upright_phone() {
        let (count, [width, _]) = tiles(360., 110., 3.);
        assert_eq!((count, width.round()), (3, 118.));
        for (width, least) in [(320., 110.), (691.4, 110.), (712., 150.), (1192., 150.)] {
            for dots in [1., 1.5, 2., 2.625, 2.75, 3., 3.5] {
                let (count, [tile, gap]) = tiles(width, least, dots);
                let [tile, gap] = [tile, gap].map(|side| side * dots);
                assert!((tile - tile.round()).abs() < 0.01 && (gap - gap.round()).abs() < 0.01);
                let left = width * dots - tile.round() * count as f32 - gap.round() * (count - 1) as f32;
                assert!((-0.01..count as f32 + 1.).contains(&left), "{width} {dots}: {left}");
            }
        }
        // Never less than three, even in a narrow window.
        assert_eq!(tiles(240., 110., 2.).0, 3);
    }

    #[test]
    fn a_library_keeps_its_squares() {
        let item = |kind: &str| -> Item { serde_json::from_value(json!({"Type": kind})).unwrap() };
        let videos = vec![item("Video"); 100];
        assert!(!has_squares("homevideos", &videos, false, false));
        assert!(has_squares("homevideos", &[item("Video"), item("Photo")], false, false));
        // Far down in the library only videos are loaded.
        assert!(has_squares("homevideos", &videos, false, true));
        // This kind has nothing but photos.
        assert!(has_squares("photos", &videos, false, false));
        // Nothing is there yet, or there is nothing.
        assert!(has_squares("homevideos", &[], true, false) && !has_squares("homevideos", &[], false, false));
    }

    #[test]
    fn an_album_says_what_is_in_it() {
        let item = |kind: &str, is_folder: bool| -> Item {
            serde_json::from_value(json!({"Type": kind, "IsFolder": is_folder})).unwrap()
        };
        let (photo, album, video) = (item("Photo", false), item("PhotoAlbum", true), item("Video", false));
        assert_eq!(contents(&vec![photo.clone(); 86]), "86 photos");
        assert_eq!(
            contents(&[album, photo, video.clone(), video]),
            "1 album, 1 photo, 2 videos"
        );
        assert_eq!(contents(&[]), "");
    }
}
