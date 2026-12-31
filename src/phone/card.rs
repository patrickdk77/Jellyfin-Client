//! The cards of a phone and the rows that they stand in.

use super::{
    Screen,
    parts::{Look, skin_at, words},
    player::filled,
    sheet::shown,
};
use crate::{
    Desktop,
    browse::Page,
    look::{self, Part, Place, Spot},
    tv::{self, Shape},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::api::Item;
use jfc_text::t;
use std::{collections::HashMap, sync::Arc};

/// From the end of a picture to the words, the height of the two lines, and what a finger has below them, in dp.
const WORDS: f32 = 7.;
const NAME: f32 = 17.5;
const SECOND: f32 = 16.2;
const BELOW: f32 = 4.;
/// The lower end of a picture belongs to the words, so that a finger finds them.
const SHARED: f32 = 4.;
/// The line with the name of a row, and the space from it to the cards.
const HEAD: f32 = 36.;
const UNDER: f32 = 2.;
/// The height that a finger needs.
const TARGET: f32 = 48.;
/// Rows that are farther away than this have no cards, in screens.
const FAR: f32 = 0.6;
const HEART: u32 = 0xff6b81;
/// The words of a card keep this away from the sides of a box that a theme draws around it, in dp.
const INSIDE: f32 = 5.;
/// How many pictures of cards and lines stay decoded.
const MOST: usize = 150;

/// The pictures that cards and lines have shown, each with the last frame that it was in. gpui keeps the decoded form
/// until the app drops it, and the ones of a long list would fill the memory.
#[derive(Default)]
pub(super) struct Drawn {
    frame: usize,
    last: HashMap<Arc<str>, usize>,
}

impl Drawn {
    /// Ends a frame. If there are too many pictures, the ones that were on the screen the longest time ago can go.
    fn end(&mut self) -> Vec<Arc<str>> {
        let count = self.last.len().saturating_sub(MOST);
        let is_past = |(_, frame): &(&Arc<str>, &usize)| **frame < self.frame;
        let mut far: Vec<_> = match count {
            0 => Vec::new(),
            _ => self
                .last
                .iter()
                .filter(is_past)
                .map(|(url, frame)| (*frame, url.clone()))
                .collect(),
        };
        far.sort();
        far.truncate(count);
        self.frame += 1;
        for (_, url) in &far {
            self.last.remove(url);
        }
        far.into_iter().map(|(_, url)| url).collect()
    }
}

/// A row of cards that a finger moves.
pub(super) struct Shelf {
    /// Its place in the content of the page.
    pub(super) index: usize,
    pub(super) name: SharedString,
    /// The page that its name opens.
    pub(super) goal: Option<Page>,
    pub(super) shape: Shape,
    /// How wide a card is, in dp.
    pub(super) width: f32,
    /// A tap on a picture plays the title, and one on the words opens its page.
    pub(super) plays: bool,
    /// The cards have a second line.
    pub(super) has_second: bool,
    /// How many screens it is below or above the one that is shown.
    pub(super) away: f32,
}

/// A title of a row.
pub(super) struct Card<'a> {
    /// Its place in the row.
    pub(super) n: usize,
    pub(super) item: &'a Item,
    /// The two lines below its picture.
    pub(super) lines: [String; 2],
    pub(super) away: f32,
}

impl Shelf {
    /// How high its cards are with their words, in dp.
    pub(super) fn height(&self) -> f32 {
        let second = if self.has_second { SECOND } else { 0. };
        self.shape.height(self.width) + WORDS + NAME + second + BELOW
    }

    /// Whether a tap on the picture plays the title. The card for all trailers stands between videos and opens a page.
    fn starts(&self, item: &Item) -> bool {
        self.plays && item.kind != "Extras"
    }
}

/// How large the head of a row is, and how far its name is from the top. The row before ends with what a finger has
/// below its words, or with the line at the top.
pub(super) fn head(is_first: bool, is_target: bool, above: f32) -> [f32; 2] {
    let above = if is_first { above } else { above - BELOW };
    let height = above + HEAD + UNDER;
    if is_target {
        let height = height.max(TARGET);
        return [height, height - HEAD - UNDER];
    }
    [height, above]
}

/// Whether a title is one that a selection can have.
pub(super) fn can_choose(item: &Item) -> bool {
    matches!(item.kind.as_str(), "Movie" | "Series" | "Season" | "Episode")
}

impl Screen {
    /// The space from the page to its edges, in dp.
    pub(super) fn margin(&self) -> f32 {
        if self.is_tablet() { 24. } else { 16. }
    }

    /// The space between two cards, in dp.
    pub(super) fn gap(&self) -> f32 {
        if self.is_tablet() { 14. } else { 10. }
    }

    /// The width of a card in a row, in dp. An upright phone has three posters and the start of the next one.
    pub(super) fn card(&self, shape: Shape) -> f32 {
        let is_tablet = self.is_tablet();
        match shape {
            Shape::Wide if is_tablet => 250.,
            Shape::Wide => 212.,
            _ if is_tablet => 124.,
            _ if self.has_rail() => 108.,
            _ => {
                let [margin, gap] = [self.margin(), self.gap()];
                let next = 11.;
                ((self.size.width / self.dp(1.) - margin - gap * 3. - next) / 3.).floor()
            }
        }
    }
}

impl Desktop {
    /// A picture of the server for a card of this width. One that is not here yet is asked for, sooner if it is closer:
    /// `away` is 0 on the screen, and else the number of screens to it.
    pub(super) fn phone_art(
        &self,
        item: &Item,
        shape: Shape,
        width: Pixels,
        away: f32,
        window: &Window,
    ) -> Option<Arc<Image>> {
        let url = self.sized_art(item, shape == Shape::Wide, width, window)?;
        if let Some(image) = self.images.get(&*url) {
            if image.is_some() {
                let mut drawn = self.phone.drawn_pictures.borrow_mut();
                let frame = drawn.frame;
                drawn.last.insert(url, frame);
            }
            return image.clone();
        }
        let mut requests = self.requests.borrow_mut();
        if away > 0. {
            requests.nearby.push((away, url));
        } else {
            requests.visible.push(url.to_string());
        }
        None
    }

    /// Drops the decoded pictures that are far away on a long page.
    pub(super) fn phone_drop_far(&self, cx: &mut Context<Self>) {
        let mut drawn = self.phone.drawn_pictures.borrow_mut();
        if self.is_grid() {
            // `tv_follow` does that there.
            *drawn = Drawn::default();
            return;
        }
        let far = drawn.end();
        if far.is_empty() {
            return;
        }
        let image = |url: &Arc<str>| self.images.get(&**url).cloned().flatten();
        let kept: Vec<_> = drawn.last.keys().filter_map(image).map(|image| image.id()).collect();
        for image in far.iter().filter_map(image) {
            // Two titles can have the same picture.
            if !kept.contains(&image.id()) {
                image.release_asset(cx);
            }
        }
    }

    /// The frame of a picture in the form that the theme gives it, with a sign if there is no picture.
    pub(super) fn phone_frame_of(
        &self,
        image: Option<Arc<Image>>,
        sign: IconName,
        [width, height]: [Pixels; 2],
        look: &Look,
        screen: &Screen,
    ) -> Div {
        let place = self.place();
        let part = if self.page == Page::Libraries {
            Part::LibraryImage
        } else {
            Part::CardImage
        };
        frame_of(part.at(place), image, sign, [width, height], look, screen)
    }

    /// What lies on the picture of a card: the marks, the part that is watched, the play sign and the selection.
    pub(super) fn phone_marks(&self, item: &Item, shelf: &Shelf, look: &Look, screen: &Screen) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let place = self.place();
        let mut marks = Vec::new();
        if let Some(part) = tv::progress(item) {
            marks.push(progress_of(place, part, screen).into_any_element());
        }
        if shelf.starts(item) && !self.phone_is_choosing() {
            marks.push(play_sign(place, screen).into_any_element());
        }
        let count = item.user_data.unplayed_item_count.filter(|count| *count > 0);
        if tv::is_watchable(item) && (count.is_some() || tv::is_played(item)) && !self.phone_is_choosing() {
            let part = if count.is_some() { Part::Count } else { Part::Watched };
            let mark = div().rounded(side(10.)).bg(look.accent).text_color(white());
            let mark = part
                .at(place)
                .on(mark)
                .absolute()
                .right(side(5.))
                .top(side(5.))
                .min_w(side(20.))
                .h(side(20.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(side(12.))
                .font_weight(FontWeight::SEMIBOLD);
            let mark = match count {
                Some(100..) => mark.px(side(6.)).child("99+"),
                Some(count) => mark.px(side(6.)).child(count.to_string()),
                None => mark.child(Icon::new(IconName::Check).size(side(14.))),
            };
            marks.push(mark.into_any_element());
        }
        if self.phone_is_choosing() && can_choose(item) {
            let is_chosen = self.selected_items.iter().any(|chosen| chosen.id == item.id);
            let ring = div()
                .absolute()
                .left(side(6.))
                .top(side(6.))
                .size(side(24.))
                .rounded_full();
            let ring = ring.flex().items_center().justify_center().text_color(white());
            if is_chosen {
                let area = div().absolute().inset_0().rounded(side(8.)).border(side(3.));
                let area = area.border_color(look.accent).bg(look.accent.opacity(0.28));
                marks.push(area.into_any_element());
                let check = Icon::new(IconName::Check).size(side(16.));
                let ring = ring.bg(look.accent).text_color(look.on_accent);
                marks.push(ring.child(check).into_any_element());
            } else {
                let ring = ring.border(side(2.)).border_color(white()).bg(black().opacity(0.35));
                marks.push(ring.into_any_element());
            }
        }
        marks
    }

    /// Gives a card its menu, for a finger that rests on it and for a right click. gpui makes no tap of the finger then.
    pub(crate) fn phone_card_menu(
        &self,
        card: Stateful<Div>,
        at: (usize, usize),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.phone_rests(card, move |app, cx| app.phone_open_menu(Some(at), cx), cx)
    }

    /// Does something when a finger rests on an element, and for a right click.
    pub(super) fn phone_rests(
        &self,
        element: Stateful<Div>,
        run: impl Fn(&mut Self, &mut Context<Self>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (app, clicked) = (cx.weak_entity(), run.clone());
        let rests = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox: Hitbox, window, _| {
                window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                    let is_start = phase.bubble() && event.phase == TouchPhase::Started;
                    if is_start && hitbox.is_hovered_at(event.start_position, window) {
                        window.prevent_default();
                        cx.stop_propagation();
                        let _ = app.update(cx, |app, cx| run(app, cx));
                    }
                });
            },
        );
        element
            .relative()
            .child(rests.absolute().inset_0())
            .on_aux_click(cx.listener(move |app, event: &ClickEvent, _, cx| {
                if event.is_secondary() {
                    clicked(app, cx);
                }
            }))
    }

    /// Where a title of a long list is now. More titles can have come before it since the card was drawn.
    pub(super) fn phone_now_at(&self, n: usize, start: usize) -> usize {
        (n + start).saturating_sub(self.offset)
    }

    pub(super) fn phone_card(
        &self,
        shelf: &Shelf,
        card: Card,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Card { n, item, lines, away } = card;
        let side = |side: f32| screen.dp(side);
        let at = (shelf.index, n);
        let shape = shelf.shape;
        let [width, height] = [side(shelf.width), side(shape.height(shelf.width))];
        let image = self.phone_art(item, shape, width, away, window);
        let picture = self.phone_frame_of(image, tv::icon(item), [width, height], look, screen);
        let picture = picture.children(self.phone_marks(item, shelf, look, screen));
        let [name, second] = lines;
        let label = if second.is_empty() {
            name.clone()
        } else {
            format!("{name}, {second}")
        };
        let place = self.place();
        let title = name_of(place, name, shape, screen);
        // Without the server everything on the page is here.
        let mark = self.mark_of(&item.id).filter(|_| !self.is_away());
        let second = shelf.has_second.then(|| {
            let text = second_of(place, second, look, screen);
            let heart = item.user_data.is_favorite.then(|| {
                let heart = filled(IconName::Heart, "stroke-width=\"2\"").size(side(11.));
                div().flex_none().text_color(look::signal(HEART)).child(heart)
            });
            let line = div().h(side(SECOND)).flex().items_center().gap(side(5.));
            let has_year = item.kind != "Episode" && item.current_program.is_none();
            let line = match self.settings.ui.year_alignment.as_str() {
                "Center" if has_year => line.justify_center(),
                "Right" if has_year => line.justify_end(),
                _ => line,
            };
            line.children(mark.map(crate::downloads::small))
                .child(text.min_w_0())
                .children(heart)
        });
        let words = inside(place, look, screen).w(width).child(title).children(second);
        let card = div()
            .id(("card", n))
            .relative()
            .flex_none()
            .w(width)
            .h(side(shelf.height()))
            .children(skin_at(Part::CardBox.at(place)));
        let card = if Self::has_card_menu(item) {
            self.phone_card_menu(card, at, cx)
        } else if item.kind == "TvChannel" {
            let channel = item.clone();
            self.phone_rests(card, move |app, cx| app.phone_choose_channel(channel.clone(), cx), cx)
        } else {
            card
        };
        let start = self.offset;
        let open = cx.listener(move |app, _, window, cx| {
            app.open_card(at.0, app.phone_now_at(at.1, start), window, cx);
        });
        if !shelf.starts(item) {
            let card = card
                .role(Role::Button)
                .aria_label(label)
                .cursor_pointer()
                .on_click(open);
            return card.child(picture).child(words.pt(side(WORDS))).into_any_element();
        }
        let id = item.id.clone();
        let play = cx.listener(move |app, _, window, cx| {
            if app.phone_is_choosing() {
                app.open_card(at.0, app.phone_now_at(at.1, start), window, cx);
            } else {
                app.quick_play(&id, window, cx);
            }
        });
        let play = div()
            .id("play")
            .role(Role::Button)
            .aria_label(t!("Play %{episode}", episode = label))
            .absolute()
            .top_0()
            .left_0()
            .w(width)
            .h(height - side(SHARED))
            .cursor_pointer()
            .on_click(play);
        let words = words
            .id("words")
            .role(Role::Button)
            .aria_label(label)
            .absolute()
            .left_0()
            .bottom_0()
            .top(height - side(SHARED))
            .pt(side(WORDS + SHARED))
            .cursor_pointer()
            .on_click(open);
        card.child(picture).child(play).child(words).into_any_element()
    }

    /// The name of a row, with an arrow if it opens a page. `above` is the space to the row before, in dp.
    pub(super) fn phone_shelf_head(
        &self,
        shelf: &Shelf,
        is_first: bool,
        above: f32,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let [height, top] = head(is_first, shelf.goal.is_some(), above);
        let name = heading_of(self.place(), shelf.name.clone(), screen);
        let line = div()
            .id(("heading", shelf.index))
            .flex_none()
            .h(side(height))
            .pt(side(top))
            .pb(side(UNDER))
            .px(side(screen.margin()))
            .flex()
            .items_center()
            .gap(side(2.))
            .child(name.min_w_0());
        let Some(goal) = shelf.goal.clone() else {
            return line.into_any_element();
        };
        let arrow = Icon::new(IconName::ChevronRight).size(side(19.));
        line.role(Role::Button)
            .aria_label(shelf.name.clone())
            .cursor_pointer()
            .child(div().flex_none().opacity(0.6).child(arrow))
            .on_click(cx.listener(move |app, _, _, cx| app.go(goal.clone(), cx)))
            .into_any_element()
    }

    /// The cards of a row. `lines` has the two lines below a picture. The cards that are not close to the screen are not
    /// there, only their room is.
    pub(super) fn phone_shelf(
        &self,
        shelf: &Shelf,
        items: &[Item],
        lines: impl Fn(&Item) -> [String; 2],
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.phone_look();
        let side = |side: f32| screen.dp(side);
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
        let step = side(shelf.width + screen.gap());
        let all = step * items.len() as f32 + side(screen.margin() * 2. - screen.gap());
        if shelf.away > FAR {
            return row.child(div().flex_none().w(all)).into_any_element();
        }
        let width = screen.page().size.width;
        let offset = handle.map_or(px(0.), |handle| -handle.offset().x);
        let range = shown(offset - side(screen.margin()), width, step, items.len());
        let room = |count: usize| div().flex_none().w(step * count as f32);
        let mut cards = vec![room(range.start).ml(side(screen.margin())).into_any_element()];
        for n in range.clone() {
            let left = side(screen.margin()) + step * n as f32 - offset;
            let beside = (-(left + step)).max(left - width).max(px(0.)) / width;
            let item = &items[n];
            let card = Card {
                n,
                item,
                lines: lines(item),
                away: shelf.away + beside,
            };
            cards.push(self.phone_card(shelf, card, &look, screen, window, cx));
            cards.push(div().flex_none().w(side(screen.gap())).into_any_element());
        }
        let after = step * (items.len() - range.end) as f32 + side(screen.margin() - screen.gap());
        cards.push(div().flex_none().w(after.max(px(0.))).into_any_element());
        row.children(cards).into_any_element()
    }
}

/// A picture in the form that the theme gives it, with a sign if there is none.
pub(super) fn frame_of(
    part: Spot,
    image: Option<Arc<Image>>,
    sign: IconName,
    [width, height]: [Pixels; 2],
    look: &Look,
    screen: &Screen,
) -> Div {
    let frame = div().rounded(screen.dp(8.)).bg(look.ink.opacity(0.08));
    let frame = frame.relative().flex_none().w(width).h(height).overflow_hidden();
    match image {
        Some(image) => {
            let mut frame = part.on(frame);
            let mut image = img(image).size_full().object_fit(ObjectFit::Cover);
            image.style().corner_radii = frame.style().corner_radii.clone();
            frame.bg(transparent_black()).child(image)
        }
        None => {
            let empty = part.of(Part::CardSign);
            let frame = part.round(empty.dress(part.round(frame)));
            let ink = if look::now().is_plain() {
                look.ink
            } else {
                empty.ink(0xf6f6f6)
            };
            let sign = Icon::new(sign).size(screen.dp(28.)).text_color(ink.opacity(0.25));
            frame.flex().items_center().justify_center().child(sign)
        }
    }
}

/// How much of a title is watched, at the lower end of its picture.
pub(super) fn progress_of(place: Place, part: f32, screen: &Screen) -> impl IntoElement + use<> {
    let groove = Part::Progress.at(place).over(black().opacity(0.55));
    let accent = Part::ProgressFill.at(place).ground(0x00a4dc);
    let high = screen.dp(4.);
    let mut frame = Part::CardImage.at(place).round(div().rounded(screen.dp(8.)));
    let corners = Corners::default().refined(frame.style().corner_radii.clone());
    let bar = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            // The picture has round corners, and so has the bar at its lower end.
            let corners = corners
                .to_pixels(window.rem_size())
                .clamp_radii_for_quad_size(bounds.size);
            let bar = |width: f32, window: &mut Window, color: Hsla| {
                let mut strip = bounds;
                strip.origin.y = bounds.bottom() - high;
                strip.size = size(bounds.size.width * width, high);
                window.with_content_mask(Some(ContentMask { bounds: strip }), |window| {
                    window.paint_quad(fill(bounds, color).corner_radii(corners));
                });
            };
            bar(1., window, groove);
            bar(part, window, accent);
        },
    );
    bar.absolute().inset_0()
}

/// The sign on a picture that plays the title.
pub(super) fn play_sign(place: Place, screen: &Screen) -> Div {
    let side = |side: f32| screen.dp(side);
    let sign = filled(IconName::Play, "stroke-width=\"2\"").size(side(16.));
    div()
        .absolute()
        .right(side(6.))
        .bottom(side(9.))
        .size(side(32.))
        .rounded_full()
        .bg(black().opacity(0.62))
        .text_color(white())
        .map(|d| Part::CardPlay.at(place).on(d))
        .flex()
        .items_center()
        .justify_center()
        .child(sign)
}

/// The two lines below a picture stand in it. A theme can draw a box around the whole card.
pub(super) fn inside(place: Place, look: &Look, screen: &Screen) -> Div {
    let is_boxed = Part::CardBox.at(place).is_seen(look.paper);
    div().when(is_boxed, |d| d.px(screen.dp(INSIDE)))
}

pub(super) fn name_of(place: Place, name: impl Into<SharedString>, shape: Shape, screen: &Screen) -> Div {
    let part = Part::CardText.at(place);
    let name = part.words(name);
    let line = words(screen.dp(if shape == Shape::Wide { 14. } else { 13. }), 1.25);
    let line = line.h(screen.dp(NAME)).font_weight(FontWeight::MEDIUM);
    // The box of the card is around it, and nothing else.
    part.on(line).border_0().child(name)
}

pub(super) fn second_of(place: Place, text: impl Into<SharedString>, look: &Look, screen: &Screen) -> Div {
    let part = Part::CardMore.at(place);
    let line = words(screen.dp(12.), 1.35).text_color(look.low());
    part.on(line).child(part.words(text))
}

/// The name of a row.
pub(super) fn heading_of(place: Place, name: impl Into<SharedString>, screen: &Screen) -> Div {
    let part = Part::Heading.at(place);
    let line = part.on(div().truncate().font_weight(FontWeight::SEMIBOLD));
    let line = line.child(part.words(name)).border_0();
    line.text_size(screen.dp(17.)).line_height(screen.dp(23.))
}

#[cfg(test)]
mod tests {
    use super::{BELOW, Drawn, HEAD, MOST, SHARED, Screen, Shape, Shelf, TARGET, UNDER, head};
    use gpui_kit::{Edges, px, size};

    fn screen(width: f32, height: f32) -> Screen {
        Screen::new(size(px(width), px(height)), Edges::default(), px(16.))
    }

    fn shelf(shape: Shape, width: f32, plays: bool) -> Shelf {
        Shelf {
            index: 0,
            name: "Row".into(),
            goal: None,
            shape,
            width,
            plays,
            has_second: true,
            away: 0.,
        }
    }

    #[test]
    fn the_pictures_that_are_far_away_go() {
        let mut drawn = Drawn::default();
        let mut show = |from: usize| {
            for n in from..from + 20 {
                drawn.last.insert(n.to_string().into(), drawn.frame);
            }
            let gone: Vec<usize> = drawn.end().iter().map(|url| url.parse().unwrap()).collect();
            (gone, drawn.last.len())
        };
        for n in 0..=(MOST - 20) / 10 {
            assert_eq!(show(n * 10), (Vec::new(), 20 + n * 10));
        }
        // The first ones were on the screen before all others.
        let (mut gone, count) = show(MOST - 10);
        gone.sort();
        assert_eq!((gone, count), ((0..10).collect(), MOST));
        // Back at the start they are there again, and others go.
        let (mut gone, count) = show(0);
        gone.sort();
        assert_eq!((gone, count), ((20..30).collect(), MOST));
        // A page that shows more than that at once keeps all of them.
        for n in 1000..1000 + 2 * MOST {
            drawn.last.insert(n.to_string().into(), drawn.frame);
        }
        assert!(drawn.end().iter().all(|url| url.parse::<usize>().unwrap() < 1000));
        assert_eq!(drawn.last.len(), 2 * MOST);
    }

    #[test]
    fn the_card_for_all_trailers_opens_its_page() {
        let item = |kind: &str| serde_json::from_value(serde_json::json!({"Id": "a", "Type": kind})).unwrap();
        let row = shelf(Shape::Wide, 160., true);
        assert!(row.starts(&item("Trailer")) && row.starts(&item("Video")));
        assert!(!row.starts(&item("Extras")));
        assert!(!shelf(Shape::Wide, 160., false).starts(&item("Video")));
    }

    #[test]
    fn three_posters_and_the_next_one_fit_on_a_phone() {
        // The design is 360 dp wide.
        assert_eq!(screen(360., 780.).card(Shape::Poster), 101.);
        assert_eq!(screen(780., 360.).card(Shape::Poster), 108.);
        assert_eq!(screen(800., 1280.).card(Shape::Poster), 124.);
        for width in [320., 360., 393., 412., 430., 480.] {
            let screen = screen(width, 900.);
            let three = screen.margin() + 3. * (screen.card(Shape::Poster) + screen.gap());
            assert!((9. ..15.).contains(&(width - three)), "{width}");
        }
    }

    #[test]
    fn a_finger_finds_the_words_the_picture_and_the_name_of_a_row() {
        for screen in [
            screen(320., 640.),
            screen(360., 780.),
            screen(780., 360.),
            screen(1280., 800.),
        ] {
            for shape in [Shape::Wide, Shape::Poster, Shape::Square] {
                let shelf = shelf(shape, screen.card(shape), true);
                let picture = shape.height(shelf.width) - SHARED;
                let words = shelf.height() - picture;
                assert!(shelf.width >= TARGET && picture >= TARGET && words >= TARGET, "{words}");
            }
            for (is_first, above) in [(true, 2.), (false, 14.), (false, 18.)] {
                assert!(head(is_first, true, above)[0] >= TARGET);
            }
        }
    }

    #[test]
    fn a_row_stands_where_the_design_has_it() {
        // 14 dp from the words above to the line with the name, and the cards 38 dp below its start.
        assert_eq!(head(false, false, 14.), [14. - BELOW + HEAD + UNDER, 14. - BELOW]);
        assert_eq!(head(false, true, 14.), head(false, false, 14.));
        assert_eq!(head(true, false, 2.), [2. + HEAD + UNDER, 2.]);
        let height = shelf(Shape::Wide, 212., true).height();
        assert!((height - BELOW - 159.7).abs() < 0.1, "{height}");
    }
}
