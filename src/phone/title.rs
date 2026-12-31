//! The page of a title: a film, a show with its episodes, an episode, a person or a collection.

use super::{
    PhonePage, Screen,
    card::{Card, Shelf, head},
    episodes::{EPISODES, SEASONS, has_file},
    facts::{Known, facts},
    frame::{Lead, Line},
    parts::{Kind, Look, page_words, press, words},
    player::filled,
    sheet::shown,
};
use crate::{
    Desktop, UserData,
    browse::{self, Page},
    look::{self, Part, Place},
    tv::{self, Shape, length},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::api::{ImageKind, Item};
use jfc_text::{plural, t};
use std::sync::atomic::Ordering;

pub(super) const CAST: &str = "Cast & Crew";
const EXTRAS: &str = "Extras";
/// These have a place of their own on the page.
const APART: [&str; 3] = ["Next Up", SEASONS, EPISODES];
/// The rows from top to bottom. "More from Season 2" comes before them, and what is not listed after them.
const ORDER: [&str; 4] = [CAST, EXTRAS, "Collections", "More Like This"];
/// The lists that fill the page.
const ITEMS: &str = "Items";
const GRIDS: [&str; 2] = ["Appears in", ITEMS];

/// How high the picture of a film and the one of a show are, and how far the words reach into it, in dp.
pub(super) const FILM: f32 = 236.;
const SHOW: f32 = 210.;
pub(super) const OVER: f32 = 52.;
/// How high the logo is that stands in the place of the name, and how far it reaches above the place of the name.
const LOGO: [f32; 2] = [64., 34.];
/// The line with the name of the show, and how far it reaches above the place of the name.
const LINK: [f32; 2] = [48., 29.];
/// The least and the most width of a poster in a list that fills the page, in dp.
const POSTER: [f32; 2] = [99., 124.];
/// The width of the picture of an extra or of an episode in a row, in dp.
const STILL: f32 = 160.;
/// How wide the color fades in while the picture moves away below the line at the top, in dp.
const FADES: f32 = 40.;
/// How wide a piece of the page over the picture is, for a theme whose page has more than one color, in dp.
const FADE_STEP: f32 = 4.;

/// What the page of a title looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Form {
    Film,
    Episode,
    /// A show or a season.
    Show,
    Person,
    /// A collection or a folder.
    List,
}

/// The buttons in the line below the large one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Act {
    Restart,
    Trailer,
    Watched,
    Favorite,
    Download,
    More,
}

/// The place of the page before the phone was turned: the part at the upper end, and how much of it was above. It goes
/// with the page when the user opens another one, because the phone can turn there.
#[derive(Default)]
pub(crate) struct Kept {
    page: Option<Page>,
    /// The width of the page and the space above it. Android hides the status bar a moment after the turn.
    room: [Pixels; 2],
    /// The parts have other heights since the last frame.
    has_turned: bool,
    at: Option<(usize, f32)>,
}

impl Form {
    /// `None` for a title that has another page or none at all.
    pub(super) fn of(item: &Item) -> Option<Self> {
        Some(match item.kind.as_str() {
            "Movie" | "Video" | "MusicVideo" | "Trailer" => Self::Film,
            "Episode" => Self::Episode,
            "Series" | "Season" => Self::Show,
            "Person" => Self::Person,
            "Playlist" | "MusicAlbum" | "MusicArtist" | "Audio" | "AudioBook" | "Book" => return None,
            "Photo" | "PhotoAlbum" | "Program" | "TvChannel" => return None,
            _ => Self::List,
        })
    }

    /// How many lines of the text are shown, and up to how many it is whole.
    fn lines(self, screen: &Screen) -> [usize; 2] {
        match self {
            _ if screen.is_tablet() => [4, 4],
            Self::Film | Self::Episode if screen.has_rail() => [2, 2],
            Self::Film | Self::Episode => [3, 5],
            Self::Person => [4, 4],
            Self::Show | Self::List => [2, 2],
        }
    }
}

/// The large picture of a title: its own, or the one of its show.
fn picture_of(item: &Item) -> Option<(&str, &str, ImageKind)> {
    let own = item
        .image_tags
        .get("Primary")
        .map(|tag| (&*item.id, &**tag, ImageKind::Primary));
    let backdrop = item.backdrop_image_tags.first();
    let backdrop = backdrop.map(|tag| (&*item.id, &**tag, ImageKind::Backdrop));
    let show = item
        .parent_backdrop_item_id
        .as_ref()
        .zip(item.parent_backdrop_image_tags.first());
    let show = show.map(|(id, tag)| (&**id, &**tag, ImageKind::Backdrop));
    let is_wide = item.primary_image_aspect_ratio.is_some_and(|ratio| ratio > 1.2);
    match item.kind.as_str() {
        "Episode" => own.or(backdrop).or(show),
        _ => backdrop.or(show).or(own.filter(|_| is_wide)),
    }
}

/// The buttons of a film, an episode, a show or a season.
fn acts(item: &Item, has_trailer: bool, has_download: bool) -> Vec<Act> {
    let is_file = !item.is_folder && has_file(item);
    let acts = [
        (Act::Restart, is_file && item.resume_position() > 0.),
        (Act::Trailer, has_trailer),
        (Act::Watched, tv::has_mark(item)),
        (Act::Favorite, true),
        (Act::Download, has_download),
        (Act::More, true),
    ];
    let acts = acts.into_iter().filter(|(_, is_shown)| *is_shown);
    acts.map(|(act, _)| act).collect()
}

/// The rows of the page from top to bottom, by their place in the content.
fn rows_of(rows: &[(String, Vec<Item>)]) -> Vec<usize> {
    let place = |name: &str| match name {
        name if name.starts_with("More from ") => 0,
        name => ORDER
            .iter()
            .position(|known| *known == name)
            .map_or(ORDER.len(), |at| at + 1),
    };
    let shown = rows.iter().enumerate();
    let shown = shown.filter(|(_, (name, items))| !items.is_empty() && !APART.contains(&name.as_str()));
    let mut shown: Vec<_> = shown.map(|(index, (name, _))| (place(name), index)).collect();
    shown.sort_by_key(|(place, _)| *place);
    shown.into_iter().map(|(_, index)| index).collect()
}

/// How many posters stand next to each other in this width, and how wide each one is, in dp.
fn columns(width: f32, gap: f32, [least, most]: [f32; 2]) -> (usize, f32) {
    let count = ((width + gap) / (least + gap)).floor().max(1.);
    (count as usize, ((width + gap) / count - gap).min(most))
}

/// What a collection has in it: "4 films, 7 h 20 min" and "1 watched".
fn summary(items: &[Item]) -> [String; 2] {
    if items.is_empty() {
        return Default::default();
    }
    let are_films = items.iter().all(|item| item.kind == "Movie");
    let count = match are_films {
        true => plural!("%{count} film", "%{count} films", count = items.len()),
        false => plural!("%{count} title", "%{count} titles", count = items.len()),
    };
    // Nobody knows how long a show is.
    let time: Option<f64> = items
        .iter()
        .map(|item| item.duration().filter(|_| !item.is_folder))
        .sum();
    let first = match time.filter(|time| *time > 0.) {
        Some(time) => format!("{count}, {}", length(time)),
        None => count,
    };
    let watched = items.iter().filter(|item| tv::is_played(item)).count();
    let watched = (watched > 0).then(|| plural!("%{count} watched", "%{count} watched", count = watched));
    [first, watched.unwrap_or_default()]
}

/// How much of the color of the page is behind the line at the top, when the name of the title starts at `name`.
fn ground(scrolled: Pixels, name: Pixels, screen: &Screen) -> f32 {
    // On a phone on its side the name stands right below the line.
    let start = (name - screen.room() - screen.dp(FADES)).max(px(0.));
    ((scrolled - start) / screen.dp(FADES)).clamp(0., 1.)
}

impl Screen {
    /// The width of the words of a title, in dp. On a wide screen the picture stands beside them.
    fn title_width(&self) -> f32 {
        let page = self.page().size.width / self.dp(1.) - self.margin() * 2.;
        if self.has_rail() {
            page.min(if self.is_tablet() { 600. } else { 440. })
        } else {
            page
        }
    }
}

impl Desktop {
    /// The page of the title that is open. `None` if it has no form for a phone.
    pub(super) fn phone_title_page(
        &mut self,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PhonePage> {
        let look = self.phone_look();
        let rows = self.content.rows.len();
        self.shelves.resize_with(rows, ScrollHandle::new);
        let Some(item) = self.tv_opened() else {
            let text = if self.tv.has_failed {
                let again = self.phone_wide_button(screen, "again", t!("Try again"), None, Kind::Main);
                let again = again.on_click(cx.listener(|app, _, _, cx| app.refresh(cx)));
                Some(self.phone_empty(t!("This could not be loaded"), Some(again), screen))
            } else {
                self.loading.then(|| self.phone_note(t!("Loading..."), screen))
            };
            let page = div().size_full().pt(screen.room()).children(text);
            return Some(PhonePage {
                line: Some(Line::new("")),
                content: page.into_any_element(),
            });
        };
        let form = Form::of(item)?;
        let (line, head) = match form {
            Form::Person | Form::List => self.phone_still_head(item, form, &look, screen, window, cx),
            _ => self.phone_film_head(item, form, &look, screen, window, cx),
        };
        // On a wide screen the start of the status bar is over the page.
        self.phone.is_over_picture = line.lead == Lead::Round && line.ground < 0.5;
        let (content, drawn) = self.phone_title_rows(form, head, &look, screen, window, cx);
        self.live.anchor = None;
        self.live.drawn = drawn;
        self.phone_keep_part(screen, window);
        Some(PhonePage {
            line: Some(line),
            content,
        })
    }

    /// With another width the parts of the page have other heights. The one at the top stays there.
    fn phone_keep_part(&mut self, screen: &Screen, window: &mut Window) {
        let room = [screen.page().size.width, screen.room()];
        let scroll = self.scroll.clone();
        let scrolled = -scroll.offset().y;
        let part = |n: usize| {
            let part = scroll.bounds_for_item(n)?;
            Some((part.top() - scroll.bounds().top(), part.size.height.max(px(1.))))
        };
        let kept = &mut self.phone.kept;
        if kept.page.as_ref() != Some(&self.page) {
            *kept = Kept {
                page: Some(self.page.clone()),
                room,
                ..Default::default()
            };
        }
        if kept.room != room {
            // The new heights are known after this frame.
            kept.room = room;
            kept.has_turned = true;
            window.request_animation_frame();
            return;
        }
        if std::mem::take(&mut kept.has_turned) {
            if let Some((n, above)) = kept.at
                && let Some((top, height)) = part(n)
            {
                scroll.set_offset(point(scroll.offset().x, -(top + height * above)));
            }
            return;
        }
        let at = (0..scroll.children_count()).rev().find_map(|n| {
            let (top, height) = part(n).filter(|(top, _)| *top <= scrolled)?;
            Some((n, (scrolled - top) / height))
        });
        kept.at = at.filter(|_| scrolled > px(0.));
    }

    /// Where the large picture of a title is. `None` if the title has none, the user wants none or it did not load.
    fn phone_picture_url(&self, item: &Item, screen: &Screen, window: &Window) -> Option<String> {
        if !self.settings.ui.backdrops {
            return None;
        }
        let (id, tag, kind) = picture_of(item)?;
        let width = screen.page().size.width
            * if screen.has_rail() && !screen.is_tablet() {
                0.75
            } else {
                1.
            };
        let width = (f32::from(width) * window.scale_factor()).ceil().min(1920.) as u32;
        let url = self.detail_url(id, tag, kind, width)?;
        (!matches!(self.images.get(&url), Some(None))).then_some(url)
    }

    /// The large picture with the color of the page around it. It moves with the page.
    fn phone_backdrop(&self, url: String, form: Form, look: &Look, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let page = screen.page().size.width / side(1.);
        let (left, height) = match (screen.has_rail(), screen.is_tablet()) {
            (true, true) => (0., (page * 0.6).min(540.)),
            (true, false) => (0.26, 300.),
            _ if form == Form::Show => (0., SHOW),
            _ => (0., FILM),
        };
        let frame = self.theme.as_ref().and_then(|theme| theme.frame.clone());
        let picture = match frame {
            Some(frame) => Some(img(frame)),
            None => self.artwork(url).map(img),
        };
        let picture = picture.map(|picture| {
            let picture = picture.absolute().top_0().right_0().h(side(height));
            picture
                .left(relative(left))
                .w(relative(1. - left))
                .object_fit(ObjectFit::Cover)
        });
        let across = |x: [f32; 2], alpha: [f32; 2]| {
            let place = Bounds::new(point(page * x[0], 0.), size(page * (x[1] - x[0]), height));
            // Dark words need more of a light page behind them than light words of a dark one.
            let alpha = if look.is_light() { alpha.map(f32::sqrt) } else { alpha };
            self.phone_fade(place, true, alpha, look, screen)
        };
        let down = |top: f32, high: f32, alpha: [f32; 2]| {
            let place = Bounds::new(point(0., top), size(page, high));
            self.phone_fade(place, false, alpha, look, screen)
        };
        let shades = match (screen.has_rail(), screen.is_tablet()) {
            (true, true) => vec![
                across([0., 0.45], [1., 0.6]),
                across([0.45, 0.8], [0.6, 0.05]),
                across([0.8, 1.], [0.05, 0.]),
                down(height * 0.45, height * 0.55, [0., 1.]),
            ],
            (true, false) => vec![
                across([left, 0.6], [1., 0.55]),
                across([0.6, 1.], [0.55, 0.15]),
                down(height - 160., 160., [0., 1.]),
            ],
            _ => {
                // The words of the status bar are white.
                let stop = |alpha: f32, at: f32| linear_color_stop(black().opacity(alpha), at);
                let dark = div().absolute().top_0().left_0().w_full().h(side(60.));
                vec![
                    down(height - 130., 70., [0., 0.75]),
                    down(height - 60., 60., [0.75, 1.]),
                    dark.bg(linear_gradient(180., stop(0.45, 0.), stop(0., 1.))),
                ]
            }
        };
        let layer = div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(side(height))
            .overflow_hidden();
        layer.children(picture).children(shades)
    }

    /// Lets a part of the picture go over into the page, from left to right or from the top down. `place` is in dp, and
    /// `alpha` says how much of the page is there at both ends.
    fn phone_fade(&self, place: Bounds<f32>, is_across: bool, alpha: [f32; 2], look: &Look, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let is_even = look::now().is_even(self.place());
        let [x, y] = match is_even {
            true => [place.origin.x, place.origin.y].map(side),
            false => [place.origin.x, place.origin.y].map(|at| look::on_pixel(side(at))),
        };
        let strip = div().absolute().left(x).top(y);
        let strip = strip.w(side(place.size.width)).h(side(place.size.height));
        if is_even {
            let stop = |alpha: f32, at: f32| linear_color_stop(look.paper.opacity(alpha), at);
            let angle = if is_across { 90. } else { 180. };
            return strip.bg(linear_gradient(angle, stop(alpha[0], 0.), stop(alpha[1], 1.)));
        }
        // The page has another color at every height, so narrow pieces of the page itself lie on the picture.
        let length = if is_across { place.size.width } else { place.size.height };
        let count = (length / FADE_STEP).ceil();
        let corner = point(screen.page().left(), self.scroll.offset().y);
        let corner = corner + point(x, y);
        let pieces = (0..count as usize).map(|n| {
            let [from, to] = [n, n + 1].map(|n| look::on_pixel(side(length * n as f32 / count)));
            let part = (n as f32 + 0.5) / count;
            let piece = div().absolute().opacity(alpha[0] + (alpha[1] - alpha[0]) * part);
            let (piece, at) = if is_across {
                let piece = piece.left(from).top_0().w(to - from).h_full();
                (piece, corner + point(from, px(0.)))
            } else {
                let piece = piece.top(from).left_0().h(to - from).w_full();
                (piece, corner + point(px(0.), from))
            };
            piece.child(self.phone_ground(at, screen))
        });
        strip.children(pieces)
    }

    /// The poster beside the words, for a title without a large picture.
    fn phone_poster(&self, item: &Item, form: Form, look: &Look, screen: &Screen, window: &Window) -> Div {
        let side = |side: f32| screen.dp(side);
        let is_wide = form == Form::Episode || item.primary_image_aspect_ratio.is_some_and(|ratio| ratio > 1.2);
        let shape = if is_wide { Shape::Wide } else { Shape::Poster };
        let width = match (shape, screen.is_tablet()) {
            (Shape::Wide, true) => 230.,
            (Shape::Wide, false) => 140.,
            (_, true) => 140.,
            (_, false) => 92.,
        };
        let area = [width, shape.height(width)].map(side);
        let image = self.phone_art(item, shape, area[0], 0., window);
        self.phone_frame_of(image, tv::icon(item), area, look, screen)
    }

    /// The picture that stands in the place of the name. Most of them are white, and nobody could read them on a light
    /// page.
    fn phone_logo(&self, item: &Item, look: &Look, screen: &Screen, window: &Window) -> Option<Img> {
        let own = item.image_tags.get("Logo").map(|tag| (&item.id, tag));
        let show = item
            .parent_logo_item_id
            .as_ref()
            .zip(item.parent_logo_image_tag.as_ref());
        let is_shown = item.kind != "Episode" && item.kind != "Season" && !look.is_light();
        let (id, tag) = own.or(show).filter(|_| is_shown)?;
        let width = f32::from(screen.dp(280.)) * window.scale_factor();
        let url = self.detail_url(id, tag, ImageKind::Logo, width.ceil() as u32)?;
        Some(img(self.artwork(url)?))
    }

    /// The name of a title with what belongs to it, and how far that reaches above the place of the name, in dp.
    fn phone_names(
        &self,
        item: &Item,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (Div, f32) {
        let side = |side: f32| screen.dp(side);
        let mut above = 0.;
        let show = item.series_name.clone().zip(item.series_id.clone());
        let show = show.filter(|(name, id)| !name.is_empty() && !id.is_empty() && item.kind != "Series");
        let link = show.map(|(name, id)| {
            above = LINK[1];
            let arrow = Icon::new(IconName::ChevronRight).size(side(16.));
            div()
                .id("show")
                .role(Role::Link)
                .aria_label(name.clone())
                .flex()
                .items_end()
                .h(side(LINK[0]))
                // Only the words stand in the page, and the finger finds the room above them.
                .mt(side(LINK[1] - LINK[0]))
                .max_w_full()
                .self_start()
                .cursor_pointer()
                .text_color(look.link())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .child(words(side(14.), 1.35).font_weight(FontWeight::MEDIUM).child(name))
                        .child(arrow.flex_none()),
                )
                .on_click(cx.listener(move |app, _, _, cx| app.open(id.clone(), cx)))
        });
        let size = if screen.is_tablet() { 40. } else { 26. };
        let logo = self.phone_logo(item, look, screen, window);
        let has_logo = logo.is_some();
        let name = match logo {
            Some(logo) => {
                above += LOGO[1];
                let logo = logo.h_full().max_w(side(280.)).object_fit(ObjectFit::Contain);
                div().h(side(LOGO[0])).flex().child(logo)
            }
            None => name_face(item.name.clone(), size, look, screen),
        };
        let original = self.original_title(item).filter(|name| has_logo || *name != item.name);
        let original = original.map(|name| {
            let line = div().mt(side(2.)).text_size(side(14.)).line_height(side(19.));
            line.text_color(look.soft(0.72)).child(name)
        });
        (
            div().flex().flex_col().children(link).child(name).children(original),
            above,
        )
    }

    /// The top of the page of a film, an episode, a show or a season: the picture, the name, the buttons and the text.
    fn phone_film_head(
        &self,
        item: &Item,
        form: Form,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (Line, Div) {
        let side = |side: f32| screen.dp(side);
        let [is_tablet, has_rail] = [screen.is_tablet(), screen.has_rail()];
        let picture = self.phone_picture_url(item, screen, window);
        let is_here = self.content.item.is_some();
        let (names, above) = self.phone_names(item, look, screen, window, cx);
        let line_of = |facts| {
            let line = self.phone_facts(facts, if is_tablet { 16. } else { 14. }, look, screen);
            line.mt(side(6.))
        };
        let facts = line_of(self.phone_facts_of(item, is_tablet));
        let play = self.phone_play(item, look, screen, cx);
        let buttons = self.phone_title_acts(item, look, screen, cx);
        let tracks = self.phone_track_buttons(item, look, screen, cx);
        let size = if is_tablet { 17. } else { 15. };
        let width = screen.title_width();
        let has_picture = picture.is_some();
        // The words stand beside the poster, if there is one.
        let poster = (!has_picture).then(|| self.phone_poster(item, form, look, screen, window));
        let beside = if has_rail && poster.is_some() {
            let page = screen.page().size.width / side(1.) - screen.margin() * 2.;
            width.min(page - 16. - if is_tablet { 230. } else { 140. })
        } else {
            width
        };
        let text = is_here.then(|| self.phone_text(item, form, [beside, size], screen, window, cx));
        let text = match text {
            Some(text) => text,
            None => self.loading.then(|| self.phone_gray_text(look, screen)),
        };
        let text = text.map(|text| div().mt(side(8.)).child(text));
        let about = (form == Form::Film && !is_tablet && is_here).then(|| self.phone_about(look, screen, cx));
        let about = about.flatten().map(|about| about.mt(side(12.)));
        let page = div().relative().px(side(screen.margin())).flex().flex_col();
        let top = match (has_picture, has_rail) {
            (true, false) => side(if form == Form::Show { SHOW } else { FILM } - OVER),
            (_, _) if is_tablet => screen.room() + side(58.),
            _ => screen.room(),
        };
        let backdrop = picture.map(|url| self.phone_backdrop(url, form, look, screen));
        let page = if has_rail {
            let line = div().mt(side(10.)).flex().items_center().gap(side(12.));
            let line = line.children(play).child(buttons);
            let tracks = tracks.map(|tracks| div().mt(side(6.)).child(tracks));
            let words = div()
                .w(side(beside))
                .max_w_full()
                .child(names)
                .child(facts)
                .children(text);
            let words = div().min_w_0().child(words).child(line).children(tracks);
            let words = match poster {
                Some(poster) => div().flex().gap(side(16.)).child(poster).child(words.flex_1()),
                None => words,
            };
            page.pt(top).child(words).children(about)
        } else {
            let play = play.map(|play| div().mt(side(14.)).child(play));
            let tracks = tracks.map(|tracks| div().mt(side(2.)).child(tracks));
            let words = match poster {
                Some(poster) => {
                    let words = div().flex_1().min_w_0().child(names).child(facts);
                    div()
                        .pt(top)
                        .flex()
                        .items_center()
                        .gap(side(16.))
                        .child(poster)
                        .child(words)
                }
                None => div().pt(top - side(above)).child(names).child(facts),
            };
            let page = page.child(words).children(play);
            page.child(buttons).children(tracks).children(text).children(about)
        };
        let scrolled = -self.scroll.offset().y;
        let ground = if has_picture { ground(scrolled, top, screen) } else { 1. };
        let is_past = scrolled + screen.room() > top + side(20.);
        let line = Line {
            lead: if has_picture && !has_rail {
                Lead::Round
            } else {
                Lead::Back
            },
            ground,
            ..Line::new(if is_past { item.name.clone() } else { String::new() })
        };
        (line, div().w_full().children(backdrop).child(page))
    }

    /// The tagline and the text of a title.
    fn phone_text(
        &self,
        item: &Item,
        form: Form,
        size: [f32; 2],
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let look = self.phone_look();
        let side = |side: f32| screen.dp(side);
        let tagline = item.taglines.iter().find(|line| !line.trim().is_empty());
        let tagline = tagline.filter(|_| form == Form::Film || form == Form::Show);
        // On a phone on its side the buttons would leave the screen.
        let tagline = tagline.filter(|_| !screen.has_rail() || screen.is_tablet());
        let tagline = tagline.map(|line| {
            let line = div().w(side(size[0])).max_w_full().mb(side(4.)).child(line.clone());
            let line = line.text_size(side(size[1])).line_height(side(size[1] * 1.45));
            Part::Tagline.font(line.italic()).text_color(look.soft(0.72))
        });
        let plot = self.phone_plot(item, size, form.lines(screen), screen, window, cx);
        let is_there = tagline.is_some() || plot.is_some();
        is_there.then(|| div().children(tagline).children(plot).into_any_element())
    }

    /// Stands in the place of a text that is on its way.
    pub(super) fn phone_gray_text(&self, look: &Look, screen: &Screen) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let line = |width: f32| {
            let line = div()
                .w(relative(width))
                .max_w(side(440.))
                .h(side(12.))
                .rounded(side(6.));
            line.bg(look.ink.opacity(0.08))
        };
        let text = div().pt(side(6.)).flex().flex_col().gap(side(10.));
        text.children([0.96, 0.9, 0.6].map(line)).into_any_element()
    }

    fn phone_facts_of(&self, item: &Item, is_wide: bool) -> Vec<super::facts::Fact> {
        let rows = &self.content.rows;
        let count = |name: &str| {
            let row = rows.iter().find(|(other, _)| other == name);
            row.map_or(0, |(_, items)| {
                items.iter().filter(|item| item.index_number != Some(0)).count()
            })
        };
        let known = Known {
            parts: count(if item.kind == "Series" { SEASONS } else { EPISODES }),
            time: self.phone_time(item),
            end: self
                .phone_end(item)
                .filter(|_| is_wide && !item.is_folder && Self::is_info_shown(&self.settings.ui, item, "Ends at"))
                .map(|time| t!("Ends at %{time}", time = time)),
            is_wide,
        };
        facts(item, &self.settings.ui, &known)
    }

    /// The large button. It says which episode it plays and how much is left. `None` if there is nothing to play.
    fn phone_play(&self, item: &Item, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Option<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let is_list = matches!(item.kind.as_str(), "BoxSet" | "Folder");
        let row = |name: &str| {
            self.content
                .rows
                .iter()
                .any(|(other, items)| other == name && !items.is_empty())
        };
        let has_parts = match item.kind.as_str() {
            "Series" => row(SEASONS),
            "Season" => row(EPISODES),
            _ if is_list => row(ITEMS),
            _ => matches!(item.media_type.as_str(), "Audio" | "Video"),
        };
        let is_coming = item.is_folder && !self.tv.is_complete;
        if !has_file(item) || !(has_parts || is_coming) {
            return None;
        }
        let next = self.tv_to_play();
        let playing = next.unwrap_or(item);
        let left = tv::time_left(playing).filter(|_| !is_list && !tv::is_played(playing) && !playing.is_folder);
        let part = tv::progress(playing).filter(|_| left.is_some());
        let name = if is_list {
            t!("Play all").to_owned()
        } else {
            tv::play_label(item, next)
        };
        let label = match &left {
            Some(left) => format!("{name}, {left}"),
            None => name.clone(),
        };
        let button = play_face(name, left, part, look, screen)
            .id("play-title")
            .role(Role::Button)
            .aria_label(label)
            .cursor_pointer();
        // It has room for the longest episode, so nothing moves when the server says which one it is.
        let button = match (screen.has_rail(), item.is_folder && !is_list) {
            (false, _) => button.w_full(),
            (true, true) => button.flex_none().w(side(if screen.is_tablet() { 300. } else { 280. })),
            (true, false) => button.flex_none().w(side(if screen.is_tablet() { 250. } else { 230. })),
        };
        let button = button.on_click(cx.listener(move |app, _, window, cx| app.phone_play_title(window, cx)));
        Some(button.into_any_element())
    }

    fn phone_play_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.tv_opened().cloned() else { return };
        match item.kind.as_str() {
            "Series" | "Season" => self.play_next(item, window, cx),
            "BoxSet" | "Folder" => self.media_action("Play All", vec![item], true, window, cx),
            _ => self.play_title(&item, false, window, cx),
        }
    }

    /// The buttons below the large one, or beside it on a wide screen.
    fn phone_title_acts(&self, item: &Item, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Div {
        let side = |side: f32| screen.dp(side);
        let has_words = !screen.has_rail() || screen.is_tablet();
        let has_trailer = Self::has_trailer(item) && !self.is_away();
        let acts = acts(item, has_trailer, self.mark_of(&item.id).is_some()).into_iter();
        let buttons = acts.filter_map(|act| {
            let (name, icon, is_on) = match act {
                Act::Restart => (t!("From start"), IconName::RotateCcw, None),
                Act::Trailer => (t!("Trailer"), IconName::Film, None),
                Act::Watched => (t!("Watched"), IconName::Check, Some(item.user_data.played)),
                Act::Favorite => (t!("Favorite"), IconName::Heart, Some(item.user_data.is_favorite)),
                Act::Download => (t!("Download"), IconName::Download, None),
                Act::More => (t!("More"), IconName::Ellipsis, None),
            };
            let is_lit = is_on == Some(true);
            let part = match act {
                Act::Favorite => Part::Heart,
                Act::More => Part::More,
                _ => Part::Button,
            };
            let color = match is_lit {
                true => look.bright(),
                false if look::now().is_plain() => look.ink,
                false => self.phone_ink_of(part, look),
            };
            let text = has_words.then(|| {
                let text = words(side(12.), 1.35).max_w(relative(1.16)).child(name);
                text.when(!is_lit, |d| look.weaken(d, 0.72))
            });
            let place = div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(side(5.))
                .map(|d| match (screen.has_rail(), screen.is_tablet()) {
                    (false, _) => d.flex_1().min_w_0().h(side(60.)),
                    (true, true) => d.flex_none().w(side(84.)).h(side(60.)),
                    (true, false) => d.flex_none().size(side(48.)),
                });
            if act == Act::Download {
                // It is a button of its own that says how far the download is.
                let mark = self.mark_button(item, cx)?;
                // It is larger than an icon, but the words stand in one line.
                let mark = div()
                    .h(side(23.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(mark.flex_none());
                return Some(place.child(mark).children(text).into_any_element());
            }
            let size = side(if screen.is_tablet() { 24. } else { 23. });
            let icon = if is_lit && act == Act::Favorite {
                filled(icon, "stroke-width=\"2\"")
            } else {
                Icon::new(icon)
            };
            let button = place
                .id(name)
                .role(Role::Button)
                .aria_label(name)
                .when_some(is_on, |d, is_on| {
                    d.aria_toggled(if is_on { Toggled::True } else { Toggled::False })
                })
                .cursor_pointer()
                .text_color(color)
                .child(icon.size(size))
                .children(text)
                .on_click(cx.listener(move |app, _, window, cx| app.phone_act(act, window, cx)));
            Some(button.into_any_element())
        });
        let buttons: Vec<_> = buttons.collect();
        let line = div().flex();
        if screen.has_rail() {
            line.gap(side(4.)).children(buttons)
        } else {
            line.mt(side(8.)).mx(side(-8.)).children(buttons)
        }
    }

    fn phone_act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_moved_buttons() {
            return;
        }
        let Some(item) = self.tv_opened().cloned() else { return };
        let UserData {
            played, is_favorite, ..
        } = item.user_data;
        match act {
            Act::Restart => self.play_title(&item, true, window, cx),
            Act::Trailer => self.play_trailer(item, window, cx),
            Act::Watched => self.change_flag(item.id.clone(), false, !played, cx),
            Act::Favorite => self.change_flag(item.id.clone(), true, !is_favorite, cx),
            Act::Download => {}
            Act::More => self.phone_open_menu(None, cx),
        }
    }
}

/// The name of a title on its page.
pub(super) fn name_face(name: String, size: f32, look: &Look, screen: &Screen) -> Div {
    let part = Part::Name.at(Place::Title);
    let line = div().text_size(screen.dp(size)).line_height(screen.dp(size * 1.15));
    let line = part.on(line.font_weight(FontWeight::BOLD));
    page_words(line, part, look).child(part.words(name))
}

/// The large button of a title: what it plays, how much is left and how much is watched.
pub(super) fn play_face(name: String, left: Option<String>, part: Option<f32>, look: &Look, screen: &Screen) -> Div {
    let side = |side: f32| screen.dp(side);
    let bright = match look::now().is_plain() {
        true => Hsla {
            l: 0.73,
            a: 1.,
            ..look.accent
        },
        false => Part::Play.at(Place::Title).ink(0xffffff).opacity(0.7),
    };
    let mut round = Part::Play.at(Place::Title).round(div().rounded(side(24.)));
    let corners = Corners::default().refined(round.style().corner_radii.clone());
    let high = side(4.);
    let bar = part.map(|part| {
        let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
            // The button has round ends, and so has the bar at its lower edge.
            let mut strip = bounds;
            strip.origin.y = bounds.bottom() - high;
            strip.size = size(bounds.size.width * part, high);
            let corners = corners
                .to_pixels(window.rem_size())
                .clamp_radii_for_quad_size(bounds.size);
            window.with_content_mask(Some(ContentMask { bounds: strip }), |window| {
                window.paint_quad(fill(bounds, bright).corner_radii(corners));
            });
        };
        canvas(|_, _, _| (), paint).absolute().inset_0()
    });
    let icon = filled(IconName::Play, "stroke-width=\"2\"").size(side(19.));
    let left = left.map(|text| {
        let left = div().flex_none().font_weight(FontWeight::NORMAL).opacity(0.9);
        left.child(text)
    });
    let button = div()
        .relative()
        .h(side(48.))
        .px(side(12.))
        .rounded(side(24.))
        .flex()
        .items_center()
        .justify_center()
        .gap(side(10.))
        .text_size(side(15.))
        .line_height(side(20.))
        .font_weight(FontWeight::SEMIBOLD)
        .bg(look::accent(0x007da9))
        .text_color(look::on_accent(0xffffff));
    press(Part::Play, button, look.paper)
        .child(icon)
        .child(div().min_w_0().truncate().child(Part::Play.words(name)))
        .children(left)
        .children(bar)
}

/// The rest of the page: the episodes, the people, and rows or a list of other titles.
impl Desktop {
    /// The picture of a person or a collection with the name beside it, and the text below.
    fn phone_still_head(
        &self,
        item: &Item,
        form: Form,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (Line, Div) {
        let side = |side: f32| screen.dp(side);
        let is_tablet = screen.is_tablet();
        let is_here = self.content.item.is_some();
        let is_person = form == Form::Person;
        let picture = if is_person {
            let width = if is_tablet { 140. } else { 108. };
            self.phone_face_of(item, width, 0., look, screen, window)
        } else {
            self.phone_poster(item, form, look, screen, window)
        };
        let (names, _) = self.phone_names(item, look, screen, window, cx);
        let lines: Vec<String> = if is_person {
            self.phone_life(item)
        } else {
            let row = self.content.rows.iter().find(|(name, _)| name == ITEMS);
            summary(row.map_or(&[], |(_, items)| items)).into()
        };
        let lines = lines.into_iter().filter(|line| !line.is_empty()).map(|line| {
            let size = if is_tablet { 16. } else { 14. };
            let line = div().text_size(side(size)).line_height(side(size * 1.35)).child(line);
            line.text_color(look.soft(0.72))
        });
        let facts = (!is_person)
            .then(|| self.phone_facts_of(item, false))
            .filter(|facts| !facts.is_empty());
        let facts = facts.map(|facts| self.phone_facts(facts, if is_tablet { 16. } else { 14. }, look, screen));
        let words = div().flex_1().min_w_0().child(names).child(
            div()
                .mt(side(6.))
                .children(lines)
                .children(facts.map(|facts| facts.mt(side(2.)))),
        );
        let play = (!is_person).then(|| self.phone_play(item, look, screen, cx)).flatten();
        let play = play.map(|play| div().mt(side(14.)).child(play));
        let (beside, below) = if screen.has_rail() { (play, None) } else { (None, play) };
        let head = div()
            .flex()
            .gap(side(16.))
            .items_center()
            .child(picture)
            .child(words.children(beside));
        let size = if is_tablet { 17. } else { 15. };
        let width = [screen.title_width(), size];
        let text = is_here.then(|| self.phone_text(item, form, width, screen, window, cx));
        let text = text.flatten().map(|text| div().mt(side(12.)).child(text));
        let about = (is_person && is_here)
            .then(|| self.phone_about(look, screen, cx))
            .flatten();
        let about = about.map(|about| about.mt(side(4.)));
        let page = div()
            .w_full()
            .pt(screen.room() + side(4.))
            .px(side(screen.margin()))
            .child(head)
            .children(below)
            .children(text)
            .children(about);
        let is_past = -self.scroll.offset().y > side(60.);
        let is_favorite = item.user_data.is_favorite;
        let heart = if is_favorite {
            filled(IconName::Heart, "stroke-width=\"2\"")
        } else {
            Icon::new(IconName::Heart)
        };
        let heart = self
            .phone_button(screen, "heart", heart, 22.)
            .role(Role::Button)
            .aria_label(t!("Favorite"))
            .aria_toggled(if is_favorite { Toggled::True } else { Toggled::False })
            .when(is_favorite, |d| d.text_color(look.bright()))
            .on_click(cx.listener(|app, _, window, cx| app.phone_act(Act::Favorite, window, cx)));
        let dots = self
            .phone_button(screen, "more", Icon::new(IconName::EllipsisVertical), 22.)
            .role(Role::Button)
            .aria_label(t!("More"))
            .on_click(cx.listener(|app, _, window, cx| app.phone_act(Act::More, window, cx)));
        let line = Line {
            buttons: vec![heart.into_any_element(), dots.into_any_element()],
            ..Line::new(if is_past { item.name.clone() } else { String::new() })
        };
        (line, page)
    }

    /// When and where a person was born, and when the person died.
    fn phone_life(&self, item: &Item) -> Vec<String> {
        let format = &self.settings.ui.date_format;
        let born = browse::release_date(item, format).map(|date| t!("Born %{date}", date = date));
        let died = item.end_date.as_deref().and_then(|date| browse::day(date, format));
        let died = died.map(|date| t!("Died %{date}", date = date));
        let place = item.raw["ProductionLocations"][0].as_str().map(str::to_owned);
        [born, died, place].into_iter().flatten().collect()
    }

    /// The picture of a person as a circle.
    fn phone_face_of(&self, item: &Item, width: f32, away: f32, look: &Look, screen: &Screen, window: &Window) -> Div {
        let width = screen.dp(width);
        let face = div().relative().flex_none().size(width).rounded_full();
        match self.phone_art(item, Shape::Square, width, away, window) {
            Some(image) => {
                let image = img(image).absolute().inset_0().size_full().rounded_full();
                let face = Part::PersonImage.on(face).bg(transparent_black()).rounded_full();
                face.child(image.object_fit(ObjectFit::Cover))
            }
            None => {
                let sign = Icon::new(IconName::CircleUser).size(width * 0.4);
                let sign = sign.text_color(look.ink.opacity(0.25));
                let face = face.bg(look.ink.opacity(0.08)).flex().items_center();
                face.justify_center().child(sign)
            }
        }
    }

    /// The two lines below a card of the page.
    fn phone_title_lines(&self, name: &str, item: &Item) -> [String; 2] {
        match name {
            _ if name == EXTRAS || item.kind == "RemoteTrailer" || item.kind == "Trailer" => {
                let time = tv::time_left(item).or_else(|| item.duration().map(length));
                // The name of the only one is the name of its file.
                let is_only = item.kind == "Trailer" && item.local_trailer_count == 0 && name == EXTRAS;
                let own = self.tv_opened().filter(|open| is_only && open.local_trailer_count == 1);
                let title = own.map_or_else(|| browse::card_name(item), |_| t!("Trailer").into());
                [title, time.unwrap_or_default()]
            }
            "Collections" => {
                let count = item.child_count.filter(|count| *count > 0);
                let count = count.map(|count| plural!("%{count} title", "%{count} titles", count = count));
                [item.name.clone(), count.unwrap_or_default()]
            }
            _ if name.starts_with("More from ") => {
                super::episodes::lines(item, self.settings.ui.episode_format.as_ref())
            }
            _ => tv::caption(item, None, false),
        }
    }

    fn phone_title_shelf(&self, index: usize, screen: &Screen) -> Shelf {
        let (name, items) = &self.content.rows[index];
        let is_wide = name == EXTRAS || name.starts_with("More from ");
        let shape = if name == CAST {
            Shape::Square
        } else {
            Shape::of(items, is_wide)
        };
        Shelf {
            index,
            name: browse::row_title(name).into(),
            goal: None,
            shape,
            width: match shape {
                _ if name == CAST => screen.face_width()[1],
                Shape::Wide if screen.is_tablet() => 220.,
                Shape::Wide => STILL,
                _ => screen.card(shape),
            },
            plays: is_wide,
            has_second: true,
            away: 0.,
        }
    }

    /// The whole page below the line at the top. Also gives what stands in which place, so that a row that comes later
    /// does not move the ones that the user looks at.
    fn phone_title_rows(
        &self,
        form: Form,
        top: Div,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Vec<Option<(String, usize)>>) {
        let side = |side: f32| screen.dp(side);
        let page = screen.page().size;
        let scrolled = -self.scroll.offset().y;
        // The heights of the first two parts are known after they were drawn once.
        let end_of = |n: usize| {
            let part = self.scroll.bounds_for_item(n)?;
            Some(part.bottom() - self.scroll.bounds().top())
        };
        let first = end_of(0).unwrap_or(page.height * 0.6);
        let episodes = self.phone_episodes([first, scrolled], look, screen, window, cx);
        let blocks = self.plugins.has_blocks("details").then(|| {
            let blocks = self.plugins.slot("details", None, cx);
            div().px(side(screen.margin())).pt(side(8.)).child(blocks)
        });
        let mut view = div()
            .id(("title", self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .restrict_scroll_to_axis()
            .pb(screen.end())
            .child(top)
            .child(div().w_full().children(episodes).children(blocks));
        let known = end_of(1);
        if known.is_none() {
            window.request_animation_frame();
        }
        let mut start = known.unwrap_or(page.height * 0.8);
        let names = self.content.names();
        let mut drawn = Vec::new();
        let fixed = self.scroll.children_count().saturating_sub(self.live.drawn.len());
        for index in rows_of(&self.content.rows) {
            let mut shelf = self.phone_title_shelf(index, screen);
            let (name, items) = &self.content.rows[index];
            let is_grid = GRIDS.contains(&name.as_str());
            let above = if screen.is_tablet() { 18. } else { 14. };
            // The titles of a collection need no name.
            let line = if name == ITEMS {
                start += side(above);
                div().h(side(above)).into_any_element()
            } else {
                start += side(head(false, false, above)[0]);
                self.phone_shelf_head(&shelf, false, above, screen, cx)
            };
            view = view.child(line);
            drawn.push(Some(names[index].clone()));
            let anchor = self.live.anchor.as_ref().filter(|(row, _)| *row == names[index]);
            if let Some((_, end)) = anchor {
                self.scroll.scroll_to_top_of_item(fixed + drawn.len());
                view = view.child(div().relative().top(-*end));
                drawn.push(None);
            }
            let row = if is_grid {
                let (grid, height) = self.phone_grid(shelf, [start, scrolled], screen, window, cx);
                start += height;
                grid
            } else {
                let height = side(shelf.height());
                shelf.away = (start - scrolled - page.height)
                    .max(scrolled - start - height)
                    .max(px(0.))
                    / page.height;
                start += height;
                if name == CAST {
                    self.phone_cast(&shelf, items, look, screen, window, cx)
                } else {
                    self.phone_place_shelf(&shelf, items, screen);
                    let lines = |item: &Item| self.phone_title_lines(name, item);
                    self.phone_shelf(&shelf, items, lines, screen, window, cx)
                }
            };
            view = view.child(row);
            drawn.push(None);
        }
        let is_last =
            matches!(form, Form::Episode | Form::Show | Form::List) || (form == Form::Film && screen.is_tablet());
        let about = (is_last && self.content.item.is_some())
            .then(|| self.phone_about(look, screen, cx))
            .flatten();
        if let Some(about) = about {
            let name = div()
                .pt(side(14.))
                .pb(side(2.))
                .text_size(side(17.))
                .line_height(side(36.));
            let heading = Part::Heading.at(self.place());
            let name = heading.on(name.font_weight(FontWeight::SEMIBOLD));
            let name = name
                .border_0()
                .text_size(side(17.))
                .line_height(side(36.))
                .child(heading.words(t!("Details")));
            view = view.child(div().px(side(screen.margin())).child(name).child(about));
            drawn.push(None);
        }
        let waits = matches!(form, Form::Person | Form::List) && self.loading && drawn.is_empty();
        let view = view.children(waits.then(|| self.phone_gray_grid(look, screen)));
        (view.into_any_element(), drawn)
    }

    /// The row with the season of an episode starts at that episode, with the one before it in view.
    fn phone_place_shelf(&self, shelf: &Shelf, items: &[Item], screen: &Screen) {
        let Some(handle) = self
            .shelves
            .get(shelf.index)
            .filter(|handle| handle.children_count() == 0)
        else {
            return;
        };
        let open = self.tv_opened().filter(|item| item.kind == "Episode");
        let at = open.and_then(|open| items.iter().position(|item| item.id == open.id));
        if let Some(at) = at.filter(|at| *at > 1) {
            let x = screen.dp(shelf.width + screen.gap()) * (at - 1) as f32;
            handle.set_offset(point(-x, px(0.)));
        }
    }

    /// The people of a title.
    fn phone_cast(
        &self,
        shelf: &Shelf,
        items: &[Item],
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let [width, face] = screen.face_width();
        let gap = if screen.is_tablet() { 12. } else { 8. };
        let step = side(width + gap);
        let row = div()
            .id(("row", shelf.index))
            .flex_none()
            .h(side(shelf.height()))
            .flex()
            .overflow_x_scroll()
            .restrict_scroll_to_axis();
        let handle = self.shelves.get(shelf.index);
        let row = match handle {
            Some(handle) => row.track_scroll(handle),
            None => row,
        };
        let page = screen.page().size.width;
        let offset = handle.map_or(px(0.), |handle| -handle.offset().x) - side(screen.margin());
        let range = shown(offset, page, step, items.len());
        let room = |count: usize| div().flex_none().w(step * count as f32);
        let people = range.clone().map(|n| {
            let item = &items[n];
            let left = step * n as f32 - offset;
            let beside = (-(left + step)).max(left - page).max(px(0.)) / page;
            let picture = self.phone_face_of(item, face, shelf.away + beside, look, screen, window);
            let [name, role] = tv::caption(item, None, false);
            let label = if role.is_empty() {
                name.clone()
            } else {
                format!("{name}, {role}")
            };
            let size = if screen.is_tablet() { 14. } else { 13. };
            let name = words(side(size), 1.35).font_weight(FontWeight::MEDIUM).child(name);
            let name = self.phone_card_words(name, Part::PersonText, look);
            let role = words(side(12.), 1.35).text_color(look.low()).child(role);
            let person = div()
                .id(("person", n))
                .flex_none()
                .w(side(width))
                .mr(side(gap))
                .flex()
                .flex_col()
                .items_center()
                .child(picture)
                .child(name.mt(side(6.)).max_w_full())
                .child(role.max_w_full());
            if self.is_away() || item.id.is_empty() {
                return person;
            }
            let at = (shelf.index, n);
            let open = cx.listener(move |app, _, window, cx| app.open_card(at.0, at.1, window, cx));
            person
                .role(Role::Button)
                .aria_label(label)
                .cursor_pointer()
                .on_click(open)
        });
        let people: Vec<_> = people.collect();
        row.child(room(range.start).ml(side(screen.margin())))
            .children(people)
            .child(room(items.len() - range.end).mr(side(screen.margin() - gap)))
            .into_any_element()
    }

    /// Titles that fill the width of the page, and how high they are. Only the lines close to the screen are built.
    fn phone_grid(
        &self,
        shelf: Shelf,
        [top, scrolled]: [Pixels; 2],
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Pixels) {
        let side = |side: f32| screen.dp(side);
        let look = self.phone_look();
        let (name, items) = &self.content.rows[shelf.index];
        let page = screen.page().size;
        let width = page.width / side(1.) - screen.margin() * 2.;
        let (count, width) = columns(width, screen.gap(), screen.grid_width(shelf.shape));
        let shelf = Shelf { width, ..shelf };
        let step = side(shelf.height() + 8.);
        let lines = items.len().div_ceil(count);
        let list = scrolled - top;
        let range = shown(list, page.height, step, lines);
        let rows = range.clone().map(|line| {
            let y = step * line as f32 - list;
            let away = (y - page.height).max(-y - step).max(px(0.)) / page.height;
            let cards = (line * count..((line + 1) * count).min(items.len())).map(|n| {
                let item = &items[n];
                let card = Card {
                    n,
                    item,
                    lines: self.phone_title_lines(name, item),
                    away,
                };
                // A trailer on the web opens in the browser.
                let plays = shelf.plays && item.kind != "RemoteTrailer";
                let shelf = Shelf {
                    name: shelf.name.clone(),
                    goal: None,
                    plays,
                    away,
                    ..shelf
                };
                self.phone_card(&shelf, card, &look, screen, window, cx)
            });
            let row = div().h(step).px(side(screen.margin())).flex().gap(side(screen.gap()));
            row.children(cards.collect::<Vec<_>>())
        });
        let rows: Vec<_> = rows.collect();
        let room = |count: usize| div().h(step * count as f32);
        let grid = div()
            .w_full()
            .child(room(range.start))
            .children(rows)
            .child(room(lines - range.end));
        (grid.into_any_element(), step * lines as f32)
    }

    fn phone_gray_grid(&self, look: &Look, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let width = screen.page().size.width / side(1.) - screen.margin() * 2.;
        let (count, width) = columns(width, screen.gap(), POSTER);
        let cards = (0..count).map(|_| {
            let card = div().flex_none().w(side(width)).h(side(Shape::Poster.height(width)));
            card.rounded(side(8.)).bg(look.ink.opacity(0.08))
        });
        let row = div().pt(side(48.)).px(side(screen.margin())).flex();
        row.gap(side(screen.gap())).children(cards)
    }

    /// The trailers or the extras of a title, if it has several.
    pub(super) fn phone_extras(
        &mut self,
        group: &str,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        let title = browse::row_title(group);
        let look = self.phone_look();
        let scrolled = -self.scroll.offset().y;
        let index = self.content.rows.iter().position(|(_, items)| !items.is_empty());
        let grid = index.map(|index| {
            let shelf = Shelf {
                shape: Shape::Wide,
                plays: true,
                ..self.phone_title_shelf(index, screen)
            };
            self.phone_grid(shelf, [screen.room(), scrolled], screen, window, cx).0
        });
        let is_empty = grid.is_none() && !self.loading;
        let note = is_empty.then(|| {
            let text = if self.tv.has_failed {
                t!("This could not be loaded")
            } else {
                t!("No trailer")
            };
            self.phone_note(text, screen)
        });
        let gray = (grid.is_none() && self.loading).then(|| self.phone_gray_text(&look, screen));
        let gray = gray.map(|gray| div().px(screen.dp(screen.margin())).child(gray));
        self.live.drawn.clear();
        self.live.anchor = None;
        let view = div()
            .id(("extras", self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .restrict_scroll_to_axis()
            .pt(screen.room())
            .pb(screen.end())
            .children(grid)
            .children(note)
            .children(gray);
        PhonePage {
            line: Some(Line::new(title)),
            content: view.into_any_element(),
        }
    }
}

impl Screen {
    /// How much room a person has in a row, and how wide the picture is, in dp.
    fn face_width(&self) -> [f32; 2] {
        if self.is_tablet() { [104., 92.] } else { [84., 76.] }
    }

    /// The least and the most width of a card in a list that fills the page, in dp.
    fn grid_width(&self, shape: Shape) -> [f32; 2] {
        match shape {
            Shape::Wide if self.is_tablet() => [220., 280.],
            Shape::Wide => [150., 212.],
            _ => POSTER,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Act, CAST, FADES, Form, POSTER, Screen, acts, columns, ground, picture_of, rows_of, summary};
    use gpui_kit::{Edges, px, size};
    use jfc_core::api::{ImageKind, Item};
    use serde_json::{Value, json};

    fn item(value: Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    fn screen(width: f32, height: f32) -> Screen {
        let safe = Edges {
            top: px(32.),
            ..Edges::default()
        };
        Screen::new(size(px(width), px(height)), safe, px(16.))
    }

    #[test]
    fn films_shows_people_and_collections_have_a_form() {
        let form = |kind: &str| Form::of(&item(json!({"Type": kind})));
        for (kind, own) in [
            ("Movie", Form::Film),
            ("Video", Form::Film),
            ("MusicVideo", Form::Film),
            ("Trailer", Form::Film),
            ("Episode", Form::Episode),
            ("Series", Form::Show),
            ("Season", Form::Show),
            ("Person", Form::Person),
            ("BoxSet", Form::List),
            ("Folder", Form::List),
            // Only a command with their id leads to these.
            ("ManualPlaylistsFolder", Form::List),
            ("UserRootFolder", Form::List),
            ("Channel", Form::List),
            ("ChannelFolderItem", Form::List),
            ("Genre", Form::List),
            ("MusicGenre", Form::List),
            ("Studio", Form::List),
            ("Year", Form::List),
        ] {
            assert_eq!(form(kind), Some(own), "{kind}");
        }
        // The files of music, photos and playlists have these pages.
        for kind in [
            "Playlist",
            "MusicAlbum",
            "MusicArtist",
            "Audio",
            "AudioBook",
            "Book",
            "Photo",
            "PhotoAlbum",
        ] {
            assert_eq!(form(kind), None, "{kind}");
            assert!(!crate::has_other_place(kind, false), "{kind}");
        }
        for kind in ["Program", "TvChannel", "CollectionFolder", "UserView"] {
            assert!(crate::has_other_place(kind, false), "{kind}");
        }
    }

    #[test]
    fn a_title_has_the_buttons_that_work_for_it() {
        use Act::*;
        let film = |position: i64| {
            let data = json!({"PlaybackPositionTicks": position});
            item(json!({"Type": "Movie", "MediaType": "Video", "UserData": data}))
        };
        assert_eq!(
            acts(&film(5), true, true),
            [Restart, Trailer, Watched, Favorite, Download, More]
        );
        assert_eq!(acts(&film(0), false, false), [Watched, Favorite, More]);
        let show = item(json!({"Type": "Series", "IsFolder": true, "UserData": {"PlaybackPositionTicks": 5}}));
        assert_eq!(acts(&show, true, false), [Trailer, Watched, Favorite, More]);
        // An episode that is not out yet has no start.
        let missing = json!({"Type": "Episode", "MediaType": "Video", "LocationType": "Virtual",
            "UserData": {"PlaybackPositionTicks": 5}});
        assert_eq!(acts(&item(missing), false, false), [Watched, Favorite, More]);
    }

    #[test]
    fn the_rows_have_the_order_of_the_design() {
        let rows = |names: &[&str]| {
            let row = |name: &&str| ((*name).to_owned(), vec![item(json!({"Id": "a"}))]);
            names.iter().map(row).collect::<Vec<_>>()
        };
        let order = |names: &[&'static str]| {
            let rows = rows(names);
            rows_of(&rows).into_iter().map(|n| names[n]).collect::<Vec<_>>()
        };
        let film = ["More Like This", "Extras", "Collections", CAST];
        assert_eq!(order(&film), [CAST, "Extras", "Collections", "More Like This"]);
        // The large button and the page itself show the rest of a show.
        assert_eq!(order(&["Next Up", "Episodes", "Seasons", CAST]), [CAST]);
        assert_eq!(order(&[CAST, "More from Season 2"]), ["More from Season 2", CAST]);
        let mut empty = rows(&["Extras", "Items"]);
        empty[0].1.clear();
        assert_eq!(rows_of(&empty), [1]);
    }

    #[test]
    fn as_many_posters_stand_in_a_line_as_fit() {
        // An upright phone, the same on its side next to the places, and a tablet both ways.
        assert_eq!(columns(328., 10., POSTER).0, 3);
        assert_eq!(columns(668., 10., POSTER).0, 6);
        assert_eq!(columns(664., 14., POSTER).0, 6);
        assert_eq!(columns(1144., 14., POSTER).0, 10);
        for width in 288..1400 {
            let (count, card) = columns(width as f32, 10., POSTER);
            let all = card * count as f32 + 10. * (count - 1) as f32;
            assert!(
                (88. ..=POSTER[1]).contains(&card) && all <= width as f32 + 0.1,
                "{width}: {count} {card}"
            );
        }
    }

    #[test]
    fn a_collection_says_what_it_has() {
        let minute = 600_000_000i64;
        let film = |played: bool| {
            let data = json!({"Played": played});
            item(json!({"Type": "Movie", "RunTimeTicks": 110 * minute, "UserData": data}))
        };
        let films = [film(true), film(false), film(false), film(false)];
        assert_eq!(summary(&films), ["4 films, 7 h 20 min", "1 watched"]);
        let show = item(json!({"Type": "Series", "IsFolder": true, "RunTimeTicks": 47 * minute}));
        assert_eq!(summary(&[film(false), show]), ["2 titles", ""]);
        assert_eq!(summary(&[]), ["", ""]);
    }

    #[test]
    fn an_episode_has_its_own_picture_and_a_film_its_backdrop() {
        let mut value = json!({"Id": "own", "Type": "Episode", "ImageTags": {"Primary": "still"},
            "ParentBackdropItemId": "show", "ParentBackdropImageTags": ["wide"]});
        assert_eq!(
            picture_of(&item(value.clone())),
            Some(("own", "still", ImageKind::Primary))
        );
        value["ImageTags"] = json!({});
        assert_eq!(
            picture_of(&item(value.clone())),
            Some(("show", "wide", ImageKind::Backdrop))
        );
        // The poster of a film stands beside its name.
        let film = |ratio: f64| {
            let tags = json!({"Primary": "poster"});
            item(json!({"Id": "own", "Type": "Movie", "ImageTags": tags, "PrimaryImageAspectRatio": ratio}))
        };
        assert_eq!(picture_of(&film(0.67)), None);
        assert_eq!(picture_of(&film(1.78)), Some(("own", "poster", ImageKind::Primary)));
    }

    #[test]
    fn the_line_at_the_top_gets_its_ground_when_the_name_is_below_it() {
        let screen = screen(360., 780.);
        let at = |scrolled: f32| ground(px(scrolled), px(184.), &screen);
        assert_eq!(screen.room(), px(80.));
        assert_eq!([at(0.), at(104. - FADES), at(104.), at(900.)], [0., 0., 1., 1.]);
        assert!((at(104. - FADES / 2.) - 0.5).abs() < 0.01);
        // On its side the name has no space above it, but the picture is there until the page moves.
        assert_eq!(
            [0., FADES].map(|scrolled| ground(px(scrolled), screen.room(), &screen)),
            [0., 1.]
        );
    }
}
