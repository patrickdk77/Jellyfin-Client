//! Search on a phone: the field, suggestions until somebody types, and then a row for each kind of title.

use super::{
    PhonePage, Screen,
    card::{Shelf, head},
    home::away,
    parts::{Look, field_colors, words},
};
use crate::{
    Desktop,
    browse::{self, Page},
    look::{Part, Place},
    tv::{self, Shape, WIDE},
};
use gpui_kit::{
    assets::IconName,
    component::{Icon, input::Input},
    prelude::*,
    *,
};
use jfc_core::api::Item;
use jfc_text::{known, t};
use std::sync::atomic::Ordering;

/// The line with the field, in dp.
const FIELD: f32 = 56.;
/// The space above the first row.
const FIRST: f32 = 4.;
/// The second row of the suggestions has no name.
const NAMELESS: f32 = 10.;
/// The picture of a person, the place that it has in the row, and the space above its name.
const FACE: f32 = 76.;
const PERSON: f32 = 84.;
const BELOW: f32 = 6.;
const NAME: f32 = 34.;

/// How far the cards of a row are below the start of the row.
fn head_of(shelf: &Shelf, n: usize, above: f32) -> f32 {
    if shelf.name.is_empty() {
        NAMELESS
    } else {
        head(n == 0, false, if n == 0 { FIRST } else { above })[0]
    }
}

/// How high the cards of a row are.
fn height_of(shelf: &Shelf, name: &str) -> f32 {
    if name == browse::PEOPLE {
        FACE + BELOW + NAME
    } else {
        shelf.height()
    }
}

/// The two lines below a title that was found. The word is in the name of an episode, so that comes first.
fn found_lines(item: &Item, format: Option<&[String; 2]>) -> [String; 2] {
    if item.kind != "Episode" || format.is_some() {
        return tv::caption(item, format, false);
    }
    let place = [item.series_name.clone(), tv::episode_number(item)];
    let place = place.into_iter().flatten().filter(|part| !part.is_empty());
    [item.name.clone(), place.collect::<Vec<_>>().join(", ")]
}

impl Screen {
    /// The space above the results.
    fn below_field(&self) -> Pixels {
        self.safe.top + self.dp(FIELD)
    }
}

impl Desktop {
    /// Whether the page to search asks for suggestions. The ones that are there stay when the user comes back.
    pub(crate) fn phone_suggests(&self, is_shown: bool) -> bool {
        super::is_phone() && !is_shown && !self.is_away()
    }

    fn phone_result_shelves(&self, rows: &[(String, Vec<Item>)], screen: &Screen) -> Vec<Shelf> {
        let rows = rows.iter().enumerate().filter(|(_, (_, items))| !items.is_empty());
        let shelves = rows.map(|(index, (name, items))| {
            let shape = Shape::of(items, WIDE.contains(&name.as_str()));
            let is_wide = shape == Shape::Wide;
            let width = match (is_wide, screen.is_tablet()) {
                (true, false) => 160.,
                (true, true) => 200.,
                _ => screen.card(shape),
            };
            Shelf {
                index,
                name: known(name).into(),
                goal: None,
                shape,
                width,
                plays: matches!(name.as_str(), "Episodes" | "Videos"),
                has_second: true,
                away: 0.,
            }
        });
        shelves.collect()
    }

    /// Follows a finger that moves the results. The keyboard would cover them.
    fn phone_hide_keyboard(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let is_moved = matches!(event.delta, ScrollDelta::Pixels(delta) if delta.y != px(0.));
        if is_moved && Self::phone_types_in(&self.search, window, cx) {
            self.focus.focus(window, cx);
        }
    }

    pub(super) fn phone_search(&mut self, screen: &Screen, window: &mut Window, cx: &mut Context<Self>) -> PhonePage {
        self.tv_more_results(cx);
        let look = self.phone_look();
        self.phone.names = self.content.names();
        let rows = std::mem::take(&mut self.content.rows);
        self.shelves.resize_with(rows.len(), ScrollHandle::new);
        let mut shelves = self.phone_result_shelves(&rows, screen);
        let mut starts = vec![screen.below_field()];
        for (n, shelf) in shelves.iter().enumerate() {
            let height = head_of(shelf, n, screen.above()) + height_of(shelf, &rows[shelf.index].0);
            starts.push(starts[n] + screen.dp(height));
        }
        let page = screen.page().size;
        self.phone_keep_row(&shelves, &starts, page.width);
        let scrolled = -self.scroll.offset().y;
        let mut view = div()
            .id(("search", self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .restrict_scroll_to_axis()
            .on_scroll(cx.listener(|app, event, window, cx| app.phone_hide_keyboard(event, window, cx)))
            .pt(screen.below_field())
            .pb(screen.end());
        for (n, shelf) in shelves.iter_mut().enumerate() {
            let (name, items) = &rows[shelf.index];
            shelf.away = away(starts[n], starts[n + 1] - starts[n], scrolled, page.height);
            let above = if n == 0 { FIRST } else { screen.above() };
            view = view.child(if shelf.name.is_empty() {
                div().flex_none().h(screen.dp(NAMELESS)).into_any_element()
            } else {
                self.phone_shelf_head(shelf, n == 0, above, screen, cx)
            });
            view = view.child(if name == browse::PEOPLE {
                self.phone_people(shelf, items, &look, screen, window, cx)
            } else {
                let format = self.settings.ui.episode_format.clone();
                let lines = |item: &Item| found_lines(item, format.as_ref());
                self.phone_shelf(shelf, items, lines, screen, window, cx)
            });
        }
        self.content.rows = rows;
        if shelves.is_empty() {
            view = view.children(self.phone_no_results(&look, screen));
        }
        // The line with the selected titles takes its place.
        let field = self.selected_items.is_empty();
        let field = field.then(|| self.phone_search_field(&look, screen, window, cx));
        let content = div().relative().size_full().child(view).children(field);
        PhonePage {
            line: None,
            content: content.into_any_element(),
        }
    }

    /// The field at the top. The results move below it.
    fn phone_search_field(&self, look: &Look, screen: &Screen, window: &Window, cx: &mut Context<Self>) -> Div {
        let side = |side: f32| screen.dp(side);
        let is_open = Self::phone_types_in(&self.search, window, cx);
        let (line, color) = if is_open {
            (2., look.sign())
        } else {
            (1., look.ink.opacity(0.2))
        };
        let (ground, ink) = field_colors(Part::Search, 0.08, look);
        let cross = self.phone_empty_button(screen, &self.search, cx);
        let text = Input::new(&self.search)
            .appearance(false)
            .text_color(ink)
            .px_0()
            .aria_label(t!("Search"));
        let field = div()
            .id("search-field")
            .h(side(48.))
            .pl(side(16. - line))
            .pr(side(2.))
            .flex()
            .items_center()
            .gap(side(10.))
            .rounded(side(24.))
            .map(|d| Part::Search.at(Place::Home).round(d))
            .border(side(line))
            .border_color(color)
            .bg(ground)
            .text_color(ink)
            .text_size(side(16.))
            .child(div().flex_none().child(Icon::new(IconName::Search).size(side(20.))))
            .child(div().flex_1().min_w_0().child(text))
            .children(cross)
            .on_click(cx.listener(|app, _, window, cx| app.search.read(cx).focus_handle(cx).focus(window, cx)));
        let area = screen.page();
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .pt(screen.safe.top + side(4.))
            .pb(side(4.))
            .px(side(screen.margin() - 4.))
            .occlude()
            .child(self.phone_ground(area.origin, screen))
            .child(div().relative().child(field))
    }

    /// What stands there without a result. While the server searches there is nothing yet.
    fn phone_no_results(&self, look: &Look, screen: &Screen) -> Option<Div> {
        let side = |side: f32| screen.dp(side);
        let Page::Search(term) = &self.page else { return None };
        let is_over = self.tv.is_complete && !self.tv_has_old_results();
        if !is_over {
            let is_waiting = !self.tv.has_failed && !self.is_away();
            return is_waiting.then(|| self.phone_waiting_row(false, look, screen));
        }
        if term.is_empty() {
            return None;
        }
        let top = if screen.is_upright() && screen.keyboard == px(0.) {
            150.
        } else {
            24.
        };
        let text = t!("No title, person or channel has \"%{term}\" in its name.", term = term);
        let sign = Icon::new(IconName::SearchX).size(side(44.));
        let nothing = div()
            .pt(side(top))
            .px(side(32.))
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .gap(side(10.))
            .child(div().opacity(0.5).child(sign))
            .child(
                div()
                    .text_size(side(18.))
                    .line_height(side(24.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t!("Nothing found")),
            )
            .child(
                div()
                    .text_size(side(15.))
                    .line_height(side(21.))
                    .max_w(side(420.))
                    .text_color(look.soft(0.72))
                    .child(text),
            );
        Some(nothing)
    }

    /// A row of people with round pictures.
    fn phone_people(
        &self,
        shelf: &Shelf,
        people: &[Item],
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let width = screen.page().size.width;
        let handle = self.shelves.get(shelf.index);
        let end = width - handle.map_or(px(0.), |handle| handle.offset().x);
        let faces = people.iter().enumerate().map(|(n, person)| {
            let left = side(screen.margin() + (PERSON + screen.gap()) * n as f32);
            let beside = (left - end).max(px(0.)) / width;
            let image = self.phone_art(person, Shape::Square, side(FACE), shelf.away + beside, window);
            let face = div()
                .size(side(FACE))
                .rounded_full()
                .overflow_hidden()
                .bg(look.ink.opacity(0.08))
                .flex()
                .items_center()
                .justify_center();
            let face = match image {
                Some(image) => face.child(img(image).size_full().rounded_full().object_fit(ObjectFit::Cover)),
                None => {
                    let sign = Icon::new(tv::icon(person)).size(side(28.));
                    face.child(sign.text_color(look.ink.opacity(0.25)))
                }
            };
            let name = words(side(13.), 1.25)
                .max_w_full()
                .whitespace_normal()
                .line_clamp(2)
                .text_center()
                .font_weight(FontWeight::MEDIUM)
                .child(person.name.clone());
            let at = (shelf.index, n);
            div()
                .id(("person", n))
                .role(Role::Button)
                .aria_label(person.name.clone())
                .flex_none()
                .w(side(PERSON))
                .h(side(FACE + BELOW + NAME))
                .flex()
                .flex_col()
                .items_center()
                .gap(side(BELOW))
                .cursor_pointer()
                .child(face)
                .child(name)
                .on_click(cx.listener(move |app, _, window, cx| app.open_card(at.0, at.1, window, cx)))
        });
        div()
            .id(("row", shelf.index))
            .flex_none()
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .when_some(self.shelves.get(shelf.index), |d, handle| d.track_scroll(handle))
            .px(side(screen.margin() - (PERSON - FACE) / 2.))
            .flex()
            .gap(side(screen.gap()))
            .children(faces)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Item, NAMELESS, found_lines, head_of, height_of};
    use crate::{phone::card::Shelf, tv::Shape};

    #[test]
    fn an_episode_that_was_found_starts_with_its_name() {
        let item = |value: serde_json::Value| -> Item { serde_json::from_value(value).unwrap() };
        let episode = item(serde_json::json!({
            "Type": "Episode", "Name": "Salt", "SeriesName": "Harbor Street", "ParentIndexNumber": 2, "IndexNumber": 4,
        }));
        assert_eq!(found_lines(&episode, None), ["Salt", "Harbor Street, S2 E4"]);
        // The user has chosen other lines for all cards.
        let own = ["{series}", "{title}"].map(str::to_owned);
        assert_eq!(found_lines(&episode, Some(&own)), ["Harbor Street", "Salt"]);
        let film = item(serde_json::json!({"Type": "Movie", "Name": "Paper Harbor", "ProductionYear": 2008}));
        assert_eq!(found_lines(&film, None), ["Paper Harbor", "2008"]);
    }

    #[test]
    fn every_row_of_results_has_its_height() {
        let shelf = |name: &'static str| Shelf {
            index: 0,
            name: name.into(),
            goal: None,
            shape: Shape::Poster,
            width: 101.,
            plays: false,
            has_second: true,
            away: 0.,
        };
        // The second row of the suggestions follows the first one closely, and other rows have room for their name.
        assert_eq!(head_of(&shelf(""), 1, 14.), NAMELESS);
        assert!(head_of(&shelf("Movies"), 0, 14.) > 36. && head_of(&shelf("Shows"), 1, 14.) > 46.);
        let movies = shelf("Movies");
        assert_eq!(height_of(&movies, "Movies"), movies.height());
        // A face is smaller than a poster.
        assert!(height_of(&movies, "People") < movies.height());
    }
}
