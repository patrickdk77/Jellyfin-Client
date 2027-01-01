//! A library on a phone: its tabs, the filters that are on, and its titles. The favorites have their rows here too.

use super::{
    PhonePage, Screen,
    card::{Card, Shelf},
    filters::{Filter, active},
    frame::{Line, Sheet},
    lines::Strip,
    parts::Look,
};
use crate::{
    Desktop,
    browse::{LibraryOptions, Page},
    grid::Shown,
    look,
    tv::{self, Shape},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::api::Item;
use jfc_text::{grouped, known, plural, t};
use std::sync::atomic::Ordering;

/// A tab or a filter, and the part of its line that a finger can hit, in dp.
const PILL: f32 = 36.;
const TARGET: f32 = 48.;
/// The space above the first line of titles, in dp.
const FIRST: f32 = 4.;
/// How narrow a poster and a wide card can be, in dp. As many as fit stand next to each other.
const POSTER: f32 = 99.;
const WIDE: f32 = 150.;
const TABLET_WIDE: f32 = 190.;
/// The height of a line with only a name, in dp.
const NAME: f32 = 56.;
/// How many lines without titles stand there until the first ones come.
const WAITING: usize = 5;

/// What the open library needs between two frames.
#[derive(Default)]
pub(super) struct Kept {
    /// The library that the tabs belong to, and how far they are moved.
    tabs: (String, ScrollHandle),
    /// How far the list with the filters was scrolled when one of its lines was opened.
    pub(super) filters_at: Pixels,
    /// The page that has asked for the names of its filters.
    asked: usize,
}

/// How the titles of a library look.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Form {
    Cards(Shape),
    /// One title in a line, with its description.
    List(Shape),
    Songs,
    /// Genres and studios.
    Names,
}

impl Form {
    fn of(options: &LibraryOptions, items: &[Item]) -> Self {
        let shape = match (items.is_empty(), options.tab()) {
            (true, "Albums" | "Album artists" | "Artists") => Shape::Square,
            (_, tab) => Shape::of(items, tab == "Episodes"),
        };
        match options.tab() {
            "Genres" | "Studios" => Self::Names,
            "Songs" if !options.covers => Self::Songs,
            "Songs" => Self::Cards(Shape::Square),
            _ if options.list => Self::List(shape),
            _ => Self::Cards(shape),
        }
    }

    fn shape(self) -> Shape {
        match self {
            Self::Cards(shape) | Self::List(shape) => shape,
            Self::Songs | Self::Names => Shape::Square,
        }
    }
}

/// How the titles stand on the page, in dp.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cells {
    form: Form,
    columns: usize,
    width: f32,
    height: f32,
    /// Between two titles in a line, and between two lines.
    gap: [f32; 2],
    /// The space at both sides. The letters stand in the right one.
    sides: [f32; 2],
}

impl Cells {
    /// How wide the pictures are, in dp.
    fn picture(&self) -> f32 {
        match self.form {
            Form::Cards(_) | Form::Names => self.width,
            Form::List(shape) => Strip::plot(shape).picture[0],
            Form::Songs => Strip::SONG.picture[0],
        }
    }
}

impl Screen {
    /// Whether the tabs stand in the line with the name of the page.
    fn has_long_line(&self) -> bool {
        self.has_rail() && !self.is_tablet()
    }

    fn cells(&self, form: Form, has_letters: bool) -> Cells {
        let (page, is_tablet) = (self.page().size.width / self.dp(1.), self.is_tablet());
        let left = self.margin();
        let right = match (has_letters, is_tablet, self.has_rail()) {
            (false, ..) => left,
            (true, true, _) => 42.,
            (true, false, true) => 36.,
            (true, false, false) => 28.,
        };
        let area = page - left - right;
        let gap = if self.has_rail() || !has_letters {
            self.gap()
        } else {
            8.
        };
        let gap = match form {
            Form::Cards(_) => [gap, if is_tablet { 14. } else { 8. }],
            Form::Names => [gap, 0.],
            Form::List(_) | Form::Songs => [0.; 2],
        };
        let fits = |least: f32| ((area + gap[0]) / (least + gap[0])).floor().max(1.);
        let columns = match form {
            Form::Cards(Shape::Wide) => fits(if is_tablet { TABLET_WIDE } else { WIDE }),
            // An upright phone has three, however wide it is.
            Form::Cards(_) if !self.has_rail() => 3.,
            Form::Cards(_) => fits(POSTER),
            Form::Names if self.has_columns() => 2.,
            Form::Names | Form::List(_) | Form::Songs => 1.,
        };
        // Whole pixels, so that the last one does not go into the next line.
        let width = ((area + gap[0]) / columns - gap[0]).max(TARGET);
        let width = (width * self.unit).floor() / self.unit;
        let height = match form {
            Form::Cards(shape) => shelf_of(shape, width).height(),
            Form::List(shape) => Strip::plot(shape).height,
            Form::Songs => Strip::SONG.height,
            Form::Names => NAME,
        };
        Cells {
            form,
            columns: columns as usize,
            width,
            height,
            gap,
            sides: [left, right],
        }
    }
}

/// The cards of a library are the ones of a row that goes on in the next line.
fn shelf_of(shape: Shape, width: f32) -> Shelf {
    Shelf {
        index: 0,
        name: SharedString::default(),
        goal: None,
        shape,
        width,
        plays: shape == Shape::Wide,
        has_second: true,
        away: 0.,
    }
}

/// Whether the titles of the tab can be played, sorted and filtered.
fn is_playable(options: &LibraryOptions) -> bool {
    options.kind != "books" && !matches!(options.tab(), "Suggestions" | "Upcoming" | "Genres" | "Studios")
}

/// The name of the page. A list that was opened with a genre or a studio has its name too.
fn title(name: &str, options: &LibraryOptions) -> String {
    let opened = options.opened.and_then(|facet| options.facets.get(facet));
    let opened = opened.map(String::as_str).filter(|name| !name.is_empty());
    let parts = [Some(name), opened].into_iter().flatten();
    parts.collect::<Vec<_>>().join(", ")
}

impl Desktop {
    /// Something round with a name that a finger can press.
    pub(super) fn phone_filter_pill(
        &self,
        screen: &Screen,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        icon: Option<IconName>,
        (is_on, [ground, ink]): (Option<bool>, [Hsla; 2]),
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let name = name.into();
        let pill = div()
            .h(side(PILL))
            .min_w(side(TARGET))
            .px(side(14.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(side(6.))
            .bg(ground)
            .text_color(ink)
            .text_size(side(13.))
            .line_height(side(18.))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap();
        let pill = match is_on {
            Some(is_on) => super::parts::pill(pill, is_on, &self.phone_look()),
            None => pill,
        };
        let pill = pill
            .child(name.clone())
            .children(icon.map(|icon| Icon::new(icon).size(side(15.))));
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(name)
            .flex_none()
            .h(side(TARGET))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(pill)
    }

    /// The tabs of the library in a line that moves sideways.
    fn phone_tabs(&mut self, inset: f32, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Page::Library(id, _, options) = &self.page else {
            return None;
        };
        let tabs = options.tabs();
        if tabs.is_empty() {
            return None;
        }
        let kept = &mut self.phone.library.tabs;
        if kept.0 != *id {
            let handle = ScrollHandle::new();
            handle.scroll_to_item(options.tab);
            *kept = (id.clone(), handle);
        }
        let (open, handle) = (options.tab, kept.1.clone());
        let pills = tabs.iter().enumerate().map(|(n, &name)| {
            let colors = if n == open {
                [look.ink, look.paper.alpha(1.)]
            } else {
                [look.rule(), look.ink]
            };
            self.phone_filter_pill(screen, ("tab", n), t(name), None, (Some(n == open), colors))
                .role(Role::Tab)
                .aria_selected(n == open)
                .on_click(cx.listener(move |app, _, _, cx| app.phone_open_tab(n, cx)))
        });
        let line = div()
            .id("tabs")
            .flex()
            .gap(screen.dp(8.))
            .px(screen.dp(inset))
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&handle)
            .children(pills.collect::<Vec<_>>());
        Some(line.into_any_element())
    }

    fn phone_open_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        let Page::Library(_, _, options) = &mut self.page else {
            return;
        };
        if options.tab == tab {
            return self.go_to_letter(None, cx);
        }
        *options = LibraryOptions {
            kind: std::mem::take(&mut options.kind),
            tab,
            ..Default::default()
        };
        self.phone.library.tabs.1.scroll_to_item(tab);
        self.tv.facets = None;
        self.offset = 0;
        self.reload(cx);
    }

    /// The filters that are on. A tap takes one off.
    fn phone_active(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Page::Library(_, _, options) = &self.page else {
            return None;
        };
        let filters = active(options, self.tv.facets.as_deref());
        if filters.is_empty() {
            return None;
        }
        let side = |side: f32| screen.dp(side);
        let ground = look.accent.opacity(0.24);
        let ink = look::legible(look.bright(), look.paper.blend(ground));
        let pills = filters.into_iter().enumerate().map(|(n, (filter, name))| {
            let label = t!("Remove %{filter}", filter = name);
            self.phone_filter_pill(
                screen,
                ("filter", n),
                name,
                Some(IconName::Close),
                (None, [ground, ink]),
            )
            .aria_label(label)
            .on_click(cx.listener(move |app, _, _, cx| {
                app.phone_change_view(cx, |options| match filter {
                    Filter::Show => options.filter = 0,
                    Filter::Facet(facet) => options.facets[facet].clear(),
                });
            }))
        });
        let pills = div()
            .id("filters")
            .flex_1()
            .min_w_0()
            .flex()
            .gap(side(8.))
            .pl(side(screen.margin()))
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .children(pills.collect::<Vec<_>>());
        let line = div()
            .flex()
            .items_center()
            .child(pills)
            .child(self.phone_clear(look.bright(), screen, cx));
        Some(line.pr(side(screen.margin() - 12.)).into_any_element())
    }

    /// "Clear", which takes all filters off.
    pub(super) fn phone_clear(&self, color: Hsla, screen: &Screen, cx: &mut Context<Self>) -> Stateful<Div> {
        let clear = self.phone_text_button(screen, "clear-filters", t!("Clear"), color);
        clear.on_click(cx.listener(|app, _, _, cx| app.phone_change_view(cx, tv::clear_filters)))
    }

    /// The page of a library. `None` if it is another page.
    pub(super) fn phone_library_page(
        &mut self,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<PhonePage> {
        let Page::Library(_, name, options) = &self.page else {
            return None;
        };
        let (title, is_playable) = (title(name, options), is_playable(options));
        let is_grid = self.is_grid();
        let look = self.phone_look();
        self.phone_name_filters(cx);
        let total = self.tv_total();
        let is_known = is_grid && (total > 0 || self.tv.is_complete);
        let filter = self.phone_button(screen, "filter", Icon::new(IconName::SlidersHorizontal), 22.);
        let filter = filter.role(Role::Button).aria_label(t!("Sort and filter"));
        let filter = filter.on_click(cx.listener(|app, _, _, cx| app.phone_open_filters(cx)));
        let more = self.phone_button(screen, "more", Icon::new(IconName::EllipsisVertical), 22.);
        let more = more.role(Role::Button).aria_label(t!("More"));
        let more = more.on_click(cx.listener(|app, _, _, cx| app.phone_open_sheet(Sheet::Library, cx)));
        // Without the server nothing of it can be asked for.
        let filter = (is_playable && !self.is_away()).then(|| filter.into_any_element());
        let more = is_playable.then(|| more.into_any_element());
        let count = if is_known {
            grouped(total).into()
        } else {
            SharedString::default()
        };
        let has_long_line = screen.has_long_line();
        let inset = if has_long_line { 12. } else { screen.margin() };
        let mut tabs = self.phone_tabs(inset, &look, screen, cx);
        let line = Line {
            count,
            middle: tabs.take_if(|_| has_long_line),
            buttons: filter.into_iter().chain(more).collect(),
            ..Line::new(title)
        };
        let active = self.phone_active(&look, screen, cx);
        // Where the titles start on the page. The letters follow that.
        let lines = usize::from(tabs.is_some()) + usize::from(active.is_some());
        let head = screen.room() + screen.dp(TARGET * lines as f32);
        let above = div().children(tabs).children(active).into_any_element();
        let content = if is_grid {
            self.phone_titles(above, head, &look, screen, window, cx)
        } else {
            self.phone_row_page(above, screen, window, cx)
        };
        Some(PhonePage {
            line: Some(line),
            content,
        })
    }

    /// Suggestions, what comes next, and the favorites: rows like on Home.
    fn phone_row_page(
        &mut self,
        above: AnyElement,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_upcoming = matches!(&self.page, Page::Library(_, _, options) if options.tab() == "Upcoming");
        self.phone.names = self.content.names();
        let rows = std::mem::take(&mut self.content.rows);
        self.shelves.resize_with(rows.len(), ScrollHandle::new);
        let shown = rows.iter().enumerate().filter(|(_, (_, items))| !items.is_empty());
        let shelves = shown.map(|(index, (name, items))| {
            let goes_on = matches!(name.as_str(), "Continue Watching" | "Next Up");
            let is_wide = goes_on || is_upcoming || tv::WIDE.contains(&name.as_str());
            let shape = Shape::of(items, is_wide);
            Shelf {
                index,
                name: known(name).into(),
                width: screen.card(shape),
                // The ones that come next are not on the server yet.
                plays: goes_on || name == "Episodes",
                ..shelf_of(shape, 0.)
            }
        });
        let mut shelves: Vec<_> = shelves.collect();
        let page = if shelves.is_empty() && !self.loading {
            let view = self.phone_scroller(screen).child(above);
            view.children(self.phone_nothing(false, screen, cx)).into_any_element()
        } else {
            self.phone_home_rows(&rows, &mut shelves, Some(above), screen, window, cx)
        };
        self.content.rows = rows;
        page
    }

    /// The favorites, with a row for every kind.
    pub(super) fn phone_favorites(&mut self, screen: &Screen, window: &Window, cx: &mut Context<Self>) -> PhonePage {
        self.tv_more_results(cx);
        PhonePage {
            line: Some(Line::new(t!("Favorites"))),
            content: self.phone_row_page(div().into_any_element(), screen, window, cx),
        }
    }

    /// The part of a page that scrolls. It has no rows that others could come before.
    pub(super) fn phone_scroller(&mut self, screen: &Screen) -> Stateful<Div> {
        self.live.drawn.clear();
        self.live.anchor = None;
        div()
            .id(("titles", self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .restrict_scroll_to_axis()
            .pt(screen.room())
            .pb(screen.end())
    }

    /// What a page says that has no titles, with a button that can bring some.
    pub(super) fn phone_nothing(
        &self,
        is_filtered: bool,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let has_failed = self.tv.has_failed;
        if self.loading || !(has_failed || self.tv.is_complete) {
            return None;
        }
        let (text, button) = match (has_failed, is_filtered) {
            (true, _) => (t!("This could not be loaded"), Some(t!("Try again"))),
            (_, true) => (t!("No title matches the filter"), Some(t!("Clear"))),
            _ => (t!("Nothing here yet"), None),
        };
        let button = button.map(|name| {
            let button = self.phone_wide_button(screen, "again", name, None, super::parts::Kind::Main);
            button.on_click(cx.listener(move |app, _, _, cx| {
                if has_failed {
                    app.refresh(cx);
                } else {
                    app.phone_change_view(cx, tv::clear_filters);
                }
            }))
        });
        Some(self.phone_empty(text, button, screen))
    }

    /// The titles of a long list. Only the lines in the window and the ones next to it are there, see `grid.rs`.
    fn phone_titles(
        &mut self,
        above: AnyElement,
        head: Pixels,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Page::Library(_, _, options) = &self.page else {
            return above;
        };
        let is_filtered = tv::is_filtered(options);
        let items = self.content.rows.first().map_or(&[][..], |(_, items)| items);
        let (form, count) = (Form::of(options, items), items.len());
        let is_waiting = count == 0 && !(self.tv.is_complete || self.tv.has_failed);
        let has_letters = self.tv_has_letters();
        // The titles do not move when the letters come.
        let cells = screen.cells(form, has_letters || (is_waiting && options.sort == 0));
        let view = self.phone_scroller(screen).child(above);
        let list = self.phone_cells(&cells, screen);
        if count == 0 {
            let waiting = is_waiting.then(|| {
                let cells = (0..WAITING * cells.columns).map(|_| self.phone_gray(&cells, look, screen));
                list.flex_wrap().children(cells)
            });
            let nothing = self.phone_nothing(is_filtered, screen, cx);
            return view.children(waiting).children(nothing).into_any_element();
        }
        let side = |side: f32| screen.dp(side);
        let (total, has_jumped) = (self.tv_total(), self.lines.is_at_letter());
        self.lines.start_below(screen.safe.top, head + side(FIRST));
        self.lines
            .set_look(cells.columns, side(cells.width), cells.columns == 1);
        let step = [side(cells.width + cells.gap[0]), side(cells.height + cells.gap[1])];
        let shown = self.lines_here(total, step[0], step[1], window);
        let way = self.phone_line_way(has_jumped, screen);
        let titles = (shown.before.start..shown.here.end).map(|at| match self.tv_item(at) {
            Some(item) => self.phone_cell(&cells, (at, item), look, screen, window, cx),
            // The server has not sent it yet.
            None => self.phone_gray(&cells, look, screen),
        });
        let titles: Vec<_> = titles.collect();
        let known = self.offset..self.offset + count;
        let list = self.place_lines(list, &shown, known, titles, cx);
        self.phone_look_around(&shown, form, side(cells.picture()), window, cx);
        let letters = (has_letters && !self.phone_is_choosing()).then(|| {
            let top = [
                screen.safe.top + side(8.),
                screen.room() - way,
                head + self.scroll.offset().y,
            ];
            let top = top.into_iter().fold(px(0.), Pixels::max);
            self.phone_letters(top, look, screen, cx)
        });
        let page = div().relative().size_full().child(view.child(list));
        page.children(letters.into_iter().flatten()).into_any_element()
    }

    /// The place of the titles, with the space around them.
    fn phone_cells(&self, cells: &Cells, screen: &Screen) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        div()
            .id("grid")
            .flex()
            .gap_x(side(cells.gap[0]))
            .gap_y(side(cells.gap[1]))
            .pt(side(FIRST))
            .pl(side(cells.sides[0]))
            .pr(side(cells.sides[1]))
    }

    /// A title in the form of the library. `at` is its place in the whole list.
    fn phone_cell(
        &self,
        cells: &Cells,
        (at, item): (usize, &Item),
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let n = at - self.offset;
        let strip = match cells.form {
            Form::Cards(shape) => {
                let card = Card {
                    n,
                    item,
                    lines: tv::caption(item, self.settings.ui.episode_format.as_ref(), false),
                    away: 0.,
                };
                return self.phone_card(&shelf_of(shape, cells.width), card, look, screen, window, cx);
            }
            Form::Names => return self.phone_name_line(n, item, cells.width, look, screen, cx),
            Form::List(shape) => Strip::plot(shape),
            Form::Songs => Strip::SONG,
        };
        let line = self.phone_title_line((0, n), item, &strip, screen, window, cx);
        line.w(screen.dp(cells.width)).into_any_element()
    }

    /// The place of a title that is not here yet.
    fn phone_gray(&self, cells: &Cells, look: &Look, screen: &Screen) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let [width, height] = match cells.form {
            Form::Cards(shape) => [cells.width, shape.height(cells.width)],
            Form::List(shape) => Strip::plot(shape).picture,
            Form::Songs => Strip::SONG.picture,
            Form::Names => [cells.width * 0.6, 18.],
        };
        let picture = div().w(side(width)).h(side(height)).rounded(side(8.));
        let place = div().flex_none().w(side(cells.width)).h(side(cells.height));
        let place = place.when(!matches!(cells.form, Form::Cards(_)), |d| d.flex().items_center());
        place.child(picture.bg(look.ink.opacity(0.08))).into_any_element()
    }

    /// Asks for the titles and pictures of the next screen, and finds the letter at the top.
    fn phone_look_around(&mut self, shown: &Shown, form: Form, width: Pixels, window: &Window, cx: &mut Context<Self>) {
        let (shape, has_pictures) = (form.shape(), form != Form::Names);
        let count = shown.next.len().max(1) as f32;
        for (n, at) in shown.next.clone().enumerate().filter(|_| has_pictures) {
            if let Some(item) = self.tv_item(at) {
                self.phone_art(item, shape, width, (n + 1) as f32 / count, window);
            }
        }
        let picture = |app: &Self, item: &Item| {
            let picture = app.sized_art(item, shape == Shape::Wide, width, window);
            picture.filter(|_| has_pictures)
        };
        self.tv_follow(shown.before.start..shown.next.end, picture, cx);
        self.follow_letter(cx);
    }

    /// The names of some filters are only in the list with all of them.
    fn phone_name_filters(&mut self, cx: &mut Context<Self>) {
        let Page::Library(_, _, options) = &self.page else {
            return;
        };
        let has_language = options.facets[5..7].iter().any(|language| !language.is_empty());
        let page = self.generation.load(Ordering::Relaxed);
        if has_language && self.tv.facets.is_none() && self.phone.library.asked != page {
            self.phone.library.asked = page;
            self.load_filters(cx, |app, facets| app.tv.facets = Some(facets));
        }
    }

    /// Closes the lists of a library when another page is open.
    pub(super) fn phone_follow_library(&mut self) {
        let is_open = matches!(self.page, Page::Library(..));
        if matches!(self.phone.sheet, Some(Sheet::Filter | Sheet::Facet(_) | Sheet::Library)) && !is_open {
            self.phone.sheet = None;
        }
        if self.page != Page::Playlists && matches!(self.phone.sheet, Some(Sheet::NewPlaylist)) {
            self.phone.sheet = None;
        }
        self.phone_follow_editing();
        self.phone_follow_slide();
    }

    /// "Show 12 titles". Without a number until the server has answered.
    pub(super) fn phone_show_words(&self) -> String {
        if self.tv.is_complete || self.tv.has_failed {
            let total = self.tv_total();
            let text = plural!("Show %{count} title", "Show %{count} titles", count = total);
            text.replace(&total.to_string(), &grouped(total))
        } else {
            t!("Show titles").to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Cells, Form, Shape, TARGET, title};
    use crate::{ClientAssets, browse::LibraryOptions, phone::Screen};
    use gpui_kit::{AssetSource, Edges, assets::IconName, px, size};
    use jfc_core::api::Item;
    use serde_json::json;

    fn screen(width: f32, height: f32) -> Screen {
        Screen::new(size(px(width), px(height)), Edges::default(), px(16.))
    }

    fn width(cells: &Cells) -> f32 {
        cells.columns as f32 * (cells.width + cells.gap[0]) - cells.gap[0]
    }

    #[test]
    fn the_posters_stand_as_in_the_design() {
        let of = |width: f32, height: f32| screen(width, height).cells(Form::Cards(Shape::Poster), true);
        let upright = of(360., 780.);
        assert_eq!((upright.columns, upright.width, upright.gap[0]), (3, 100., 8.));
        let side = of(780., 360.);
        assert_eq!((side.columns, side.width, side.gap[0]), (6, 99., 10.));
        let tablet = of(800., 1280.);
        assert_eq!((tablet.columns, tablet.width, tablet.gap[0]), (5, 118., 14.));
        // Without the letters they are a little wider, and an upright phone always has three.
        for width in [320., 360., 412., 480., 590.] {
            assert_eq!(screen(width, 900.).cells(Form::Cards(Shape::Poster), false).columns, 3);
        }
    }

    #[test]
    fn the_titles_of_a_line_fit_on_every_screen() {
        let forms = [
            Form::Cards(Shape::Poster),
            Form::Cards(Shape::Wide),
            Form::Cards(Shape::Square),
            Form::List(Shape::Poster),
            Form::List(Shape::Wide),
            Form::Songs,
            Form::Names,
        ];
        for (page, tall) in [
            (320., 640.),
            (360., 780.),
            (411.4, 891.),
            (780., 360.),
            (800., 1280.),
            (1280., 800.),
        ] {
            for scale in [2.625, 3.] {
                let screen = Screen::new(
                    size(px(page * scale), px(tall * scale)),
                    Edges::default(),
                    px(16. * scale),
                );
                for (form, has_letters) in forms.into_iter().flat_map(|form| [(form, true), (form, false)]) {
                    let cells = screen.cells(form, has_letters);
                    let area = screen.page().size.width / screen.dp(1.) - cells.sides[0] - cells.sides[1];
                    assert!(width(&cells) <= area + 0.001, "{form:?} on {page}");
                    assert!(area - width(&cells) < cells.columns as f32, "{form:?} on {page}");
                    assert!(cells.width >= TARGET && cells.height >= TARGET, "{form:?} on {page}");
                    // The column of the letters is 30 dp wide, and the cards keep away from it.
                    assert!(!has_letters || cells.sides[1] >= 28.);
                }
            }
        }
    }

    #[test]
    fn a_library_has_the_form_that_the_user_has_chosen() {
        let item = |kind: &str| -> Vec<Item> { vec![serde_json::from_value(json!({"Type": kind})).unwrap()] };
        let form = |kind: &str, tab: usize, list: bool, items: &[Item]| {
            let options = LibraryOptions {
                kind: kind.into(),
                tab,
                list,
                ..Default::default()
            };
            (options.tab(), Form::of(&options, items))
        };
        assert_eq!(
            form("movies", 0, false, &item("Movie")),
            ("Movies", Form::Cards(Shape::Poster))
        );
        assert_eq!(
            form("movies", 0, true, &item("Movie")),
            ("Movies", Form::List(Shape::Poster))
        );
        assert_eq!(
            form("tvshows", 3, false, &item("Episode")),
            ("Episodes", Form::Cards(Shape::Wide))
        );
        assert_eq!(form("tvshows", 4, true, &item("Genre")), ("Genres", Form::Names));
        assert_eq!(form("music", 0, false, &[]), ("Albums", Form::Cards(Shape::Square)));
        assert_eq!(form("music", 4, false, &item("Audio")), ("Songs", Form::Songs));
        let covers = LibraryOptions {
            kind: "music".into(),
            tab: 4,
            covers: true,
            ..Default::default()
        };
        assert_eq!(Form::of(&covers, &item("Audio")), Form::Cards(Shape::Square));
    }

    #[test]
    fn every_sign_of_the_pages_is_there() {
        for icon in [
            IconName::SlidersHorizontal,
            IconName::EllipsisVertical,
            IconName::ArrowUp,
            IconName::ArrowDown,
            IconName::Close,
            IconName::Play,
            IconName::SquareCheck,
            IconName::LayoutGrid,
            IconName::Grid3x3,
            IconName::List,
            IconName::Plus,
            IconName::Pencil,
            IconName::CircleMinus,
            IconName::GripHorizontal,
        ] {
            let icon = icon.path();
            assert!(ClientAssets.load(&icon).unwrap().is_some(), "{icon}");
        }
    }

    #[test]
    fn a_list_from_a_genre_has_its_name() {
        let mut options = LibraryOptions::default();
        options.facets[0] = "Drama".into();
        assert_eq!(title("Movies", &options), "Movies");
        options.opened = Some(0);
        assert_eq!(title("Movies", &options), "Movies, Drama");
    }
}
