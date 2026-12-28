//! Home on a phone: the rows of the profile in their order.

use super::{
    PhonePage, Screen,
    card::Shelf,
    frame::{Lead, Line},
    music::Held,
    parts::Look,
};
use crate::{
    Desktop, browse,
    tv::{self, Shape},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::api::Item;
use jfc_text::{known, t};
use std::sync::atomic::Ordering;

/// The space above the first row and above the others, in dp.
const FIRST: f32 = 2.;
/// How many rows without titles stand there until the first ones come.
const WAITING: usize = 3;

/// Where the user is on a page, so that it finds its place again when somebody has turned the phone.
#[derive(Default)]
pub(crate) struct Spot {
    top: Top,
    pub(super) held: Held,
}

/// The row at the top of the page, and how much of it is above the upper end.
#[derive(Default)]
struct Top {
    /// The width of the page that this belongs to.
    width: Pixels,
    row: Option<((String, usize), f32)>,
}

/// How many screens a part of the page is away from the one that is shown.
pub(super) fn away(top: Pixels, height: Pixels, scrolled: Pixels, screen: Pixels) -> f32 {
    (top - scrolled - screen).max(scrolled - top - height).max(px(0.)) / screen
}

/// The part of the page at `scrolled`, by the places where the parts start, and how much of it is above.
fn part_at(starts: &[Pixels], scrolled: Pixels) -> Option<(usize, f32)> {
    let n = starts.iter().rposition(|start| *start <= scrolled)?;
    let end = starts.get(n + 1)?;
    Some((n, (scrolled - starts[n]) / (*end - starts[n]).max(px(1.))))
}

impl Screen {
    /// The space from the words of a row to the name of the next one, in dp.
    pub(super) fn above(&self) -> f32 {
        if self.is_tablet() { 18. } else { 14. }
    }
}

impl Desktop {
    /// The libraries are the first row of the answer, and the profile says where it stands.
    fn phone_home_shelves(&self, rows: &[(String, Vec<Item>)], screen: &Screen) -> Vec<Shelf> {
        let sections = &self.settings.ui.home_sections;
        let is_from_disk = self.content.is_from_disk;
        let rows = rows.iter().enumerate();
        let shown = rows.filter_map(|(index, (name, items))| {
            // The downloads have rows of their own, in the right order.
            let place = is_from_disk.then_some(index);
            let place = place.or_else(|| browse::home_place(name, sections));
            let place = place.filter(|_| !items.is_empty())?;
            Some((place, index, name, items))
        });
        let mut shown: Vec<_> = shown.collect();
        shown.sort_by_key(|(place, ..)| *place);
        let shelves = shown.into_iter().map(|(_, index, name, items)| {
            let is_library = index == 0;
            let shape = match name.as_str() {
                "Continue Watching" | "Next Up" | "On Now" | "Active Recordings" => Shape::Wide,
                "Continue Listening" => Shape::Square,
                _ => Shape::of(items, is_library),
            };
            let width = match (is_library, screen.is_tablet()) {
                (true, true) => 160.,
                (true, false) => 126.,
                _ => screen.card(shape),
            };
            Shelf {
                index,
                name: if is_from_disk {
                    known(name)
                } else {
                    browse::row_title(name)
                }
                .into(),
                goal: self.phone_latest(index),
                shape,
                width,
                plays: matches!(name.as_str(), "Continue Watching" | "Next Up"),
                has_second: !is_library,
                away: 0.,
            }
        });
        shelves.collect()
    }

    /// The library whose new titles are in this row.
    fn phone_latest(&self, index: usize) -> Option<browse::Page> {
        let (name, nth) = self.phone.names.get(index)?;
        let name = name.strip_prefix("Latest ")?;
        let library = self.libraries.iter().filter(|(_, other, _)| other == name).nth(*nth)?;
        Some(super::libraries::page_of(library))
    }

    /// The two lines below a card of Home.
    fn phone_home_lines(&self, name: &str, item: &Item) -> [String; 2] {
        let ui = &self.settings.ui;
        if name.starts_with("Latest ") && item.kind == "Series" && !ui.hide_updated {
            return [item.name.clone(), t!("Updated").into()];
        }
        tv::caption(item, ui.episode_format.as_ref(), false)
    }

    pub(super) fn phone_home(&mut self, screen: &Screen, window: &Window, cx: &mut Context<Self>) -> PhonePage {
        let look = self.phone_look();
        let settings = self.store.get();
        let server = settings.active().map(|server| server.name.trim().to_owned());
        let server = server.filter(|name| !name.is_empty()).unwrap_or("Kasafin".into());
        let is_playing_there = self.target.is_some();
        let cast = self
            .phone_button(screen, "cast", Icon::new(IconName::Cast), 22.)
            .role(Role::Button)
            .aria_label(t!("Play on"))
            .when(is_playing_there, |d| d.text_color(look.bright()))
            .on_click(cx.listener(|app, _, _, cx| app.phone_open_devices(cx)));
        let line = Line {
            lead: Lead::Logo,
            buttons: (!self.is_away()).then(|| cast.into_any_element()).into_iter().collect(),
            ..Line::new(server)
        };
        self.phone.names = self.content.names();
        let rows = std::mem::take(&mut self.content.rows);
        self.shelves.resize_with(rows.len(), ScrollHandle::new);
        let mut shelves = self.phone_home_shelves(&rows, screen);
        let content = self.phone_home_rows(&rows, &mut shelves, None, screen, window, cx);
        self.content.rows = rows;
        PhonePage {
            line: Some(line),
            content,
        }
    }

    /// A page with rows of cards. `above` stands above the first one.
    pub(super) fn phone_home_rows(
        &mut self,
        rows: &[(String, Vec<Item>)],
        shelves: &mut [Shelf],
        above: Option<AnyElement>,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = &self.phone_look();
        let side = |side: f32| screen.dp(side);
        let page = screen.page().size;
        let is_home = self.page == browse::Page::Home;
        let has_blocks = is_home && self.plugins.has_blocks("home");
        let slot = has_blocks.then(|| {
            let slot = self.plugins.slot("home", None, cx);
            div().px(side(screen.margin())).py(side(8.)).child(slot)
        });
        // The titles of the other pages are not the downloads.
        let strip = is_home.then(|| self.phone_away(screen, cx)).flatten();
        // These have the only heights that are not known before.
        let room = screen.room();
        let has_more = slot.is_some() || strip.is_some() || above.is_some();
        let before = match (has_more, self.scroll.bounds_for_item(0)) {
            (true, Some(bounds)) => bounds.size.height,
            _ => px(0.),
        };
        let height = |n: usize, shelf: &Shelf| {
            let head = super::card::head(
                n == 0,
                shelf.goal.is_some(),
                if n == 0 { FIRST } else { screen.above() },
            );
            side(head[0] + shelf.height())
        };
        let mut starts = vec![room + before];
        for (n, shelf) in shelves.iter().enumerate() {
            starts.push(starts[n] + height(n, shelf));
        }
        self.phone_keep_row(shelves, &starts, page.width);
        let mut drawn = Vec::new();
        let first = self.scroll.children_count().saturating_sub(self.live.drawn.len());
        let scrolled = -self.scroll.offset().y;
        let mut view = div()
            .id(("home", self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .restrict_scroll_to_axis()
            .pt(room)
            .pb(screen.end())
            .child(div().children(strip).children(above).children(slot));
        for (n, shelf) in shelves.iter_mut().enumerate() {
            let (name, items) = &rows[shelf.index];
            shelf.away = away(starts[n], starts[n + 1] - starts[n], scrolled, page.height);
            let above = if n == 0 { FIRST } else { screen.above() };
            let label = self.phone.names[shelf.index].clone();
            let anchor = self.live.anchor.take_if(|(row, _)| *row == label);
            view = view.child(self.phone_shelf_head(shelf, n == 0, above, screen, cx));
            drawn.push(Some(label));
            // The row that was at the top stays there when others come or go above it.
            if let Some((_, end)) = anchor {
                self.scroll.scroll_to_top_of_item(first + drawn.len());
                view = view.child(div().relative().top(-end));
                drawn.push(None);
            }
            let lines = |item: &Item| self.phone_home_lines(name, item);
            view = view.child(self.phone_shelf(shelf, items, lines, screen, window, cx));
            drawn.push(None);
        }
        self.live.anchor = None;
        self.live.drawn = drawn;
        if shelves.is_empty() && self.loading {
            view = view.children((0..WAITING).map(|n| self.phone_waiting_row(n == 0, look, screen)));
        }
        view.into_any_element()
    }

    /// With another width the rows have other heights. The one at the top stays there.
    pub(super) fn phone_keep_row(&mut self, shelves: &[Shelf], starts: &[Pixels], width: Pixels) {
        let name = |shelf: &Shelf| self.phone.names[shelf.index].clone();
        let scrolled = -self.scroll.offset().y;
        let top = &self.phone.spot.top;
        if top.width != width && top.width > px(0.) {
            let kept = top.row.as_ref().and_then(|(row, part)| {
                let n = shelves.iter().position(|shelf| name(shelf) == *row)?;
                Some(starts[n] + (starts[n + 1] - starts[n]) * *part)
            });
            if let Some(to) = kept {
                let x = self.scroll.offset().x;
                self.scroll.set_offset(point(x, -to));
            }
        }
        let is_kept = top.width != width && top.row.is_some();
        let row = if is_kept {
            self.phone.spot.top.row.take()
        } else {
            let part = part_at(starts, scrolled).filter(|_| scrolled > px(0.));
            part.map(|(n, part)| (name(&shelves[n]), part))
        };
        self.phone.spot.top = Top { width, row };
    }

    /// The place of a row that has not come yet.
    pub(super) fn phone_waiting_row(&self, is_first: bool, look: &Look, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let shape = if is_first { Shape::Wide } else { Shape::Poster };
        let width = screen.card(shape);
        let block = |width: f32, height: f32| {
            let block = div().flex_none().w(side(width)).h(side(height));
            block.rounded(side(8.)).bg(look.ink.opacity(0.08))
        };
        let cards = (0..6).map(|_| block(width, shape.height(width)));
        let above = if is_first { FIRST } else { screen.above() };
        div()
            .pt(side(above + 8.))
            .px(side(screen.margin()))
            .child(block(150., 20.))
            .child(
                div()
                    .mt(side(10.))
                    .mb(side(40.))
                    .flex()
                    .gap(side(screen.gap()))
                    .overflow_hidden()
                    .children(cards),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{away, part_at};
    use gpui_kit::px;

    #[test]
    fn only_rows_close_to_the_screen_are_near() {
        let at = |top: f32, scrolled: f32| away(px(top), px(200.), px(scrolled), px(700.));
        assert_eq!([at(0., 0.), at(699., 0.), at(0., 199.), at(1000., 400.)], [0.; 4]);
        assert_eq!(at(1400., 0.), 1.);
        assert_eq!(at(0., 550.), 0.5);
    }

    #[test]
    fn the_page_finds_the_row_at_its_top() {
        let starts = [80., 280., 500., 700.].map(px);
        assert_eq!(part_at(&starts, px(10.)), None);
        assert_eq!(part_at(&starts, px(80.)), Some((0, 0.)));
        assert_eq!(part_at(&starts, px(390.)), Some((1, 0.5)));
        // Below the last row there is nothing to keep.
        assert_eq!(part_at(&starts, px(900.)), None);
    }
}
