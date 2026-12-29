//! A long list of titles on a desktop and a phone. Only the lines in the window and the ones next to it are built, and
//! empty space stands for the others. The titles come from the server in parts, like on a TV.

use super::*;
use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
};

/// The titles that a page builds, and where they are.
#[derive(Debug, PartialEq)]
pub(super) struct Shown {
    /// The titles of the line above the window.
    pub(super) before: Range<usize>,
    /// The titles from the first line in the window to the one below it.
    pub(super) here: Range<usize>,
    /// The titles of the next screen.
    pub(super) next: Range<usize>,
    /// Where `here` starts, from the top of the first line.
    pub(super) start: Pixels,
    /// How high all lines are together.
    pub(super) height: Pixels,
}

/// The lines of a list. A theme can make them higher or give the cards margins, so their places come from the ones that
/// were drawn. The others count as high as these are on average.
#[derive(Default)]
pub(super) struct Lines {
    /// How many cards fit into a line, how wide the page is, and whether every title has a line of its own. When this
    /// changes the lines have other heights.
    look: (usize, Pixels, bool),
    /// How many cards fewer are in a line because of the theme.
    fewer: usize,
    /// How far it is from the top of a line to the one of the next line.
    steps: BTreeMap<usize, Pixels>,
    /// How high a line is that was not drawn yet.
    usual: Pixels,
    /// How much of a step is not the card.
    space: Pixels,
    /// How far the first line is from the top of the page.
    head: Pixels,
    /// How much of the window something covers at its upper end.
    above: Pixels,
    /// How far the first line in the window is from the top of the page, unless it is the first one of all.
    top: Option<Pixels>,
    /// How many titles are in the window.
    seen: usize,
    /// The title that goes to the top.
    jump: Option<usize>,
    /// The letter that the user has pressed, and how far the page is scrolled since its titles are there.
    pressed: Option<(char, Option<Pixels>)>,
    /// The jump was not drawn yet, and the page can be too short for it.
    is_landing: bool,
    /// The last title of the first line that is not hidden for the most part.
    named: Option<usize>,
    /// The letter in the bar.
    pub(super) letter: Option<char>,
    /// The message about a part that did not come.
    pub(super) error: Option<String>,
}

impl Lines {
    pub(super) fn set_look(&mut self, cards: usize, width: Pixels, is_list: bool) {
        let look = (cards.max(1), width, is_list);
        if self.look != look {
            self.look = look;
            self.steps.clear();
        }
    }

    fn columns(&self) -> usize {
        self.look.0.saturating_sub(self.fewer).max(1)
    }

    /// Something covers `above` of the window at its upper end. `head` is where the first line starts, for as long as it
    /// was not drawn.
    pub(super) fn start_below(&mut self, above: Pixels, head: Pixels) {
        // Without the bar the first line moves up to the edge, so that the one before does not come into the window.
        let way = above - std::mem::replace(&mut self.above, above);
        self.top = self.top.map(|top| top + way);
        if self.head == px(0.) {
            self.head = head;
        }
    }

    /// Whether the page is on its way to a letter, or still there.
    pub(super) fn is_at_letter(&self) -> bool {
        self.pressed.is_some()
    }

    /// The letter is blue until its titles are here and the user scrolls on.
    pub(super) fn press(&mut self, letter: Option<char>) {
        self.pressed = letter.map(|letter| (letter, None));
        self.letter = letter;
    }

    /// Goes to a title, or to the top of the page. Nothing holds the page at its old place then.
    pub(super) fn jump(&mut self, title: Option<usize>) {
        (self.jump, self.top) = (title, None);
    }

    /// Finds the titles for a window of this height. `at` is the first title in it, and `offset` how far the page is
    /// scrolled. Both change when the user has scrolled or the lines have moved. A line that nobody has seen is
    /// `usual` high.
    pub(super) fn show(
        &mut self,
        at: &mut usize,
        total: usize,
        usual: Pixels,
        offset: &mut Pixels,
        window: Pixels,
    ) -> Shown {
        let columns = self.columns();
        let count = total.div_ceil(columns);
        let drawn = self.steps.values().fold(px(0.), |all, step| all + *step);
        self.usual = if self.steps.is_empty() {
            usual
        } else {
            drawn / self.steps.len() as f32
        };
        let mut starts = Vec::with_capacity(count + 1);
        starts.push(px(0.));
        for line in 0..count {
            starts.push(starts[line] + self.steps.get(&line).copied().unwrap_or(self.usual));
        }
        let last = count.saturating_sub(1);
        if let Some(title) = self.jump.take() {
            *at = title;
            let top = self.above + self.space / 2.;
            *offset = (top - self.head - starts[(title / columns).min(last)]).min(px(0.));
            self.is_landing = true;
        } else if let Some(top) = self.top {
            // The lines above have other heights now, or the title is in another line. It stays where it was.
            let moved = top - self.head - starts[(*at / columns).min(last)];
            *offset += moved;
            if let Some((_, Some(offset))) = &mut self.pressed {
                *offset += moved;
            }
        }
        let from = self.above - *offset - self.head;
        // The space below a card is not a part of its line here.
        let line_at = |y: Pixels| (0..last).find(|line| starts[line + 1] - self.space > y).unwrap_or(last);
        let first = line_at(from);
        let named = (0..last)
            .find(|line| (starts[*line] + starts[line + 1] - self.space) / 2. > from)
            .unwrap_or(last);
        self.named = (from > px(0.)).then(|| ((named + 1) * columns).min(total).saturating_sub(1));
        self.top = (from > px(0.)).then(|| self.head + starts[first]);
        if *at / columns != first || self.top.is_none() {
            *at = first * columns;
        }
        let titles = |lines: Range<usize>| lines.start * columns..(lines.end * columns).min(total);
        let below = (line_at(from + window) + 2).min(count);
        let end = (line_at(from + window * 2.) + 1).clamp(below, count.max(below));
        self.seen = titles(first..below).len();
        Shown {
            before: titles(first.saturating_sub(1)..first),
            here: titles(first..below),
            next: titles(below..end),
            start: starts[first],
            height: starts[count],
        }
    }

    /// Takes the places of cards. The first one belongs to the title `first`, and the titles in `known` are here. Says
    /// whether the page has to be drawn again.
    fn measure(&mut self, first: usize, known: Range<usize>, cards: &[Bounds<Pixels>]) -> bool {
        let mut lines: Vec<Range<usize>> = Vec::new();
        for (n, card) in cards.iter().enumerate() {
            match lines.last_mut() {
                Some(line) if card.left() > cards[line.end - 1].left() => line.end = n + 1,
                _ => lines.push(n..n + 1),
            }
        }
        let columns = self.columns();
        if lines.len() > 1 && lines[0].len() != columns {
            self.fewer = self.look.0.saturating_sub(lines[0].len());
            self.steps.clear();
            return true;
        }
        let mut is_new = false;
        for (n, line) in lines.iter().enumerate() {
            let height = cards[line.clone()].iter().map(|card| card.size.height);
            let height = height.fold(px(0.), Pixels::max);
            let top = cards[line.start].top();
            let next = lines.get(n + 1).map(|next| cards[next.start].top() - top);
            if let Some(step) = next {
                self.space = (step - height).max(px(0.));
            } else if self.space == px(0.) {
                continue;
            }
            let titles = first + line.start..first + line.end;
            if titles.start < known.start || titles.end > known.end {
                continue;
            }
            let (line, step) = (titles.start / columns, next.unwrap_or(height + self.space));
            let old = self.steps.get(&line).copied();
            // The places on a screen are whole pixels, so the same line can be a pixel higher somewhere else.
            let is_other = (old.unwrap_or(self.usual) - step).abs() > px(1.);
            if is_other || old.is_none() {
                self.steps.insert(line, step);
            }
            is_new |= is_other;
        }
        is_new
    }
}

/// The titles in the window. When the page is asked for again and the list is another one, they have to come in one go,
/// because gray cards would take the place of the missing ones.
pub(super) struct Seen {
    first: String,
    at: usize,
    count: usize,
}

impl Seen {
    /// Adds the next parts to the one from `start`, until all titles of the window are here.
    pub(super) fn load(
        &self,
        client: &Client,
        page: &Page,
        ui: &Ui,
        start: usize,
        content: &mut Content,
        is_open: impl Fn() -> bool,
    ) {
        let total = content.total;
        let Some((_, items)) = content.rows.first_mut() else {
            return;
        };
        let first = items.iter().position(|item| item.id == self.first);
        let end = first.map_or(self.at, |n| start + n) + self.count;
        while start + items.len() < end.min(total) && is_open() {
            // Without an answer the page asks for them again when it is drawn.
            let Ok(part) = page.load(client, start + items.len(), ui, |_| is_open()) else {
                return;
            };
            let known: HashSet<_> = items.iter().map(|item| item.id.clone()).collect();
            let part = part.rows.into_iter().next().map_or(Vec::new(), |(_, part)| part);
            let part = part.into_iter().filter(|item| !known.contains(&item.id));
            let before = items.len();
            items.extend(part);
            if items.len() == before {
                return;
            }
        }
    }
}

impl Desktop {
    pub(super) fn seen(&self) -> Option<Seen> {
        let is_drawn = self.tv_form().is_none() && self.is_grid();
        let first = self.tv_item(self.tv_at()).filter(|_| is_drawn)?;
        Some(Seen {
            first: first.id.clone(),
            at: self.tv_at(),
            count: self.lines.seen,
        })
    }

    /// Finds the titles of the list that belong into the window, and moves the page if they are somewhere else now. A
    /// card takes `step` from one to the next, and `usual` is how high a line is as long as none was drawn.
    pub(super) fn lines_here(&mut self, total: usize, step: Pixels, usual: Pixels, window: &Window) -> Shown {
        let (view, mut offset) = (self.scroll.bounds(), self.scroll.offset());
        let height = Some(view.size.height).filter(|height| *height > px(0.));
        let height = height.unwrap_or(window.viewport_size().height);
        let (mut at, before, jump) = (self.tv_at(), offset.y, self.lines.jump);
        let shown = self.lines.show(&mut at, total, usual, &mut offset.y, height);
        if offset.y != before {
            self.scroll.set_offset(offset);
        }
        self.tv_move_to(at);
        if let Some(title) = jump.filter(|_| self.steering()) {
            // The arrow keys and a gamepad go on from there.
            let column = title % self.lines.columns();
            let side = margin(window.rem_size() * 2., TV_SIDE);
            let x = view.left() + side + step * (column as f32 + 0.5);
            self.aim_at = Some(point(x, view.top() + self.lines.above + self.lines.usual * 0.3));
        }
        shown
    }

    /// Puts the built cards where they belong. The ones above the window stand on the line at its top, so that nothing
    /// moves when they are higher than it was thought.
    pub(super) fn place_lines(
        &self,
        mut list: Stateful<Div>,
        shown: &Shown,
        known: Range<usize>,
        mut cards: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let style = list.style();
        let (gap, justify, align) = (style.gap.clone(), style.justify_content, style.align_items);
        let block = |first: usize, cards: Vec<AnyElement>| {
            let (app, known) = (cx.weak_entity(), known.clone());
            let mut block = div()
                .absolute()
                .left_0()
                .w_full()
                .flex()
                .flex_wrap()
                .on_children_prepainted(move |cards, _, cx| {
                    let _ = app.update(cx, |app, cx| {
                        if app.lines.measure(first, known.clone(), &cards) {
                            cx.notify();
                        }
                    });
                })
                .children(cards);
            let style = block.style();
            (style.gap, style.justify_content, style.align_items) = (gap.clone(), justify, align);
            block
        };
        let here = cards.split_off(shown.before.len());
        let mut above = block(shown.before.start, cards).bottom(shown.height - shown.start);
        above.style().padding.bottom = gap.height;
        let app = cx.weak_entity();
        list.flex_col().child(
            div()
                .relative()
                .flex_shrink_0()
                .w_full()
                .h(shown.height)
                .child(canvas(
                    move |bounds, _, cx| {
                        let _ = app.update(cx, |app, cx| app.note_head(bounds.top(), cx));
                    },
                    |_, _, _, _| {},
                ))
                .children((!shown.before.is_empty()).then_some(above))
                .child(block(shown.here.start, here).top(shown.start)),
        )
    }

    /// Takes the place of the first line, and how far the page is scrolled after a jump.
    fn note_head(&mut self, top: Pixels, cx: &mut Context<Self>) {
        let offset = self.scroll.offset().y;
        let head = top - self.scroll.bounds().top() - offset;
        if (self.lines.head - head).abs() > px(1.) {
            self.lines.head = head;
            cx.notify();
        }
        if std::mem::take(&mut self.lines.is_landing)
            && let Some((_, place)) = &mut self.lines.pressed
        {
            *place = Some(offset);
        }
    }

    /// Asks for the titles and pictures that come next.
    pub(super) fn look_around(&mut self, shown: &Shown, wide: bool, cx: &mut Context<Self>) {
        let count = shown.next.len().max(1) as f32;
        for (n, title) in shown.next.clone().enumerate() {
            if let Some(at) = title.checked_sub(self.offset) {
                self.ask_for((0, at), wide, n as f32 / count);
            }
        }
        let picture = |app: &Self, item: &Item| app.picture_url(item, wide).map(Arc::from);
        self.tv_follow(shown.before.start..shown.next.end, picture, cx);
        self.follow_letter(cx);
    }

    /// Finds the letter of the first line for the bar.
    pub(super) fn follow_letter(&mut self, cx: &mut Context<Self>) {
        let offset = self.scroll.offset().y;
        let is_there = |place: Option<Pixels>| place.is_none_or(|place| (place - offset).abs() < px(1.));
        self.lines.pressed = self.lines.pressed.filter(|(_, place)| is_there(*place));
        let letter = match (self.lines.pressed, self.lines.named) {
            (Some((letter, _)), _) => Some(letter),
            // The titles are still on their way.
            (None, Some(title)) => self.tv_letter_at(title).or(self.lines.letter),
            (None, None) => None,
        };
        if std::mem::replace(&mut self.lines.letter, letter) != letter {
            cx.notify();
        }
    }

    /// Whether the first title in the window is still on its way. Nobody can select its gray card.
    pub(super) fn waits_for_title(&self) -> bool {
        let is_drawn = self.tv_form().is_none() && self.is_grid();
        is_drawn && self.tv_total() > 0 && self.tv_item(self.tv_at()).is_none()
    }

    /// Goes to the titles with this letter, or to the top of the list.
    pub(super) fn go_to_letter(&mut self, letter: Option<char>, cx: &mut Context<Self>) {
        self.lines.press(letter);
        match letter {
            Some(letter) => self.tv_jump_to(letter, cx),
            None => {
                self.stop_loading();
                self.lines.jump(None);
                self.scroll.set_offset(point(self.scroll.offset().x, px(0.)));
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Bounds, Lines, Page, Pixels, Seen, Shown, Ui, browse, point, px, size};
    use std::ops::Range;

    const WINDOW: Pixels = px(1000.);

    /// Cards in lines of `columns`, with these heights and 10 pixels below each line.
    fn cards(columns: usize, heights: &[f32]) -> Vec<Bounds<Pixels>> {
        let mut top = 50.;
        let lines = heights.iter().map(|height| {
            let line = top;
            top += height + 10.;
            (line, *height)
        });
        let card = |(line, height): (f32, f32)| {
            (0..columns).map(move |n| Bounds::new(point(px(n as f32 * 100.), px(line)), size(px(90.), px(height))))
        };
        lines.flat_map(card).collect()
    }

    /// Lines of 5 cards that are 290 and 10 pixels high, below 200 pixels of other things.
    fn lines() -> Lines {
        let mut lines = Lines {
            head: px(200.),
            ..Default::default()
        };
        lines.set_look(5, px(90.), false);
        lines.measure(0, 0..2000, &cards(5, &[290.; 4]));
        lines
    }

    fn show(lines: &mut Lines, at: &mut usize, offset: &mut f32) -> Shown {
        let mut pixels = px(*offset);
        let shown = lines.show(at, 2000, px(70.), &mut pixels, WINDOW);
        *offset = pixels.into();
        shown
    }

    fn titles(shown: &Shown) -> [Range<usize>; 3] {
        [shown.before.clone(), shown.here.clone(), shown.next.clone()]
    }

    #[test]
    fn only_the_lines_near_the_window_are_built() {
        let (mut lines, mut at, mut offset) = (lines(), 0, 0.);
        let shown = show(&mut lines, &mut at, &mut offset);
        assert_eq!(titles(&shown), [0..0, 0..20, 20..35]);
        assert_eq!(lines.seen, 20);
        assert_eq!((shown.start, shown.height, at, offset), (px(0.), px(120_000.), 0, 0.));
        assert_eq!(lines.named, None);
        // The fourth line is at the top, with 100 pixels above the window.
        offset = -1200.;
        let shown = show(&mut lines, &mut at, &mut offset);
        assert_eq!(titles(&shown), [10..15, 15..40, 40..55]);
        assert_eq!((shown.start, at, offset), (px(900.), 15, -1200.));
        assert_eq!(lines.named, Some(19));
        // More than half of it is above the window.
        offset = -1280.;
        show(&mut lines, &mut at, &mut offset);
        assert_eq!((at, lines.named), (15, Some(24)));
        offset = -119_300.;
        let shown = show(&mut lines, &mut at, &mut offset);
        assert_eq!(titles(&shown), [1980..1985, 1985..2000, 2000..2000]);
    }

    #[test]
    fn the_title_at_the_top_stays_there() {
        let (mut lines, mut at, mut offset) = (lines(), 0, -3250.);
        show(&mut lines, &mut at, &mut offset);
        assert_eq!((at, offset), (50, -3250.));
        // The line above was higher than it was thought.
        assert!(lines.measure(45, 0..2000, &cards(5, &[390.])));
        let steps: Pixels = lines.steps.values().fold(px(0.), |all, step| all + *step);
        let mean = f32::from(steps / lines.steps.len() as f32);
        let shown = show(&mut lines, &mut at, &mut offset);
        assert_eq!((at, shown.start), (50, px(4. * 300. + 5. * mean + 400.)));
        assert_eq!(f32::from(shown.start) + 200. + offset, -50.);
        // Another width has other lines, and nothing is known about their heights.
        lines.set_look(4, px(110.), false);
        let shown = show(&mut lines, &mut at, &mut offset);
        assert_eq!((at, shown.start), (50, px(12. * 70.)));
        assert_eq!(f32::from(shown.start) + 200. + offset, -50.);
        // Two titles have come before it.
        at += 2;
        show(&mut lines, &mut at, &mut offset);
        assert_eq!((at, offset), (52, -50. - 200. - 13. * 70.));
    }

    #[test]
    fn a_letter_goes_to_the_top() {
        let (mut lines, mut at, mut offset) = (lines(), 0, 0.);
        lines.jump(Some(1002));
        let shown = show(&mut lines, &mut at, &mut offset);
        assert_eq!((at, shown.start, offset), (1002, px(60_000.), -60_195.));
        assert_eq!(titles(&shown)[..2], [995..1000, 1000..1025]);
        // It stays when the page is drawn again.
        show(&mut lines, &mut at, &mut offset);
        assert_eq!((at, offset), (1002, -60_195.));
        lines.jump(None);
        offset = 0.;
        show(&mut lines, &mut at, &mut offset);
        assert_eq!((at, offset, lines.named), (0, 0., None));
    }

    #[test]
    fn a_title_keeps_away_from_what_covers_the_window() {
        let (mut lines, mut at, mut offset) = (lines(), 0, 0.);
        lines.start_below(px(32.), px(1.));
        lines.jump(Some(1002));
        let shown = show(&mut lines, &mut at, &mut offset);
        assert_eq!((shown.start, offset), (px(60_000.), -60_163.));
        // Its line counts as the first one, although the one before is still below the upper end of the window.
        assert_eq!((at, lines.named), (1002, Some(1004)));
        assert_eq!(titles(&shown)[..2], [995..1000, 1000..1025]);
        show(&mut lines, &mut at, &mut offset);
        assert_eq!((at, offset), (1002, -60_163.));
        // The phone lies on its side, and has no status bar there.
        lines.start_below(px(0.), px(1.));
        show(&mut lines, &mut at, &mut offset);
        assert_eq!((at, offset), (1002, -60_195.));
        // A page that has just opened stays at its start until its lines are drawn.
        let (mut lines, mut at, mut offset) = (Lines::default(), 0, 0.);
        lines.set_look(5, px(90.), false);
        lines.start_below(px(32.), px(128.));
        show(&mut lines, &mut at, &mut offset);
        lines.head = px(132.);
        show(&mut lines, &mut at, &mut offset);
        assert_eq!((at, offset, lines.top), (0, 0., None));
    }

    #[test]
    fn a_refresh_brings_all_titles_of_the_window() {
        // A list with the titles 0 to 219, in parts of 100.
        let client = browse::tests::serve(|request, _| {
            let start = request.split("startIndex=").nth(1).unwrap_or("0");
            let start = start.split(['&', ' ']).next().unwrap().parse::<usize>().unwrap();
            let titles = (start..220).take(100).map(|n| format!(r#"{{"Id":"{n}"}}"#));
            let titles = titles.collect::<Vec<_>>().join(",");
            ("200 OK", format!(r#"{{"Items":[{titles}],"TotalRecordCount":220}}"#))
        });
        let page = Page::Library("films".into(), "Films".into(), Default::default());
        let load = |first: &str, at, count| {
            let mut content = page.load(&client, 10, &Ui::default(), |_| true).unwrap();
            let first = first.to_owned();
            Seen { first, at, count }.load(&client, &page, &Ui::default(), 10, &mut content, || true);
            let ids: Vec<_> = content.rows[0]
                .1
                .iter()
                .map(|item| item.id.parse::<usize>().unwrap())
                .collect();
            assert_eq!(ids, (10..10 + ids.len()).collect::<Vec<_>>());
            10 + ids.len()
        };
        assert_eq!(load("60", 60, 50), 110);
        assert_eq!(load("60", 60, 51), 210);
        assert_eq!(load("60", 60, 500), 220);
        // A title before it has gone, or the first one itself.
        assert_eq!(load("60", 61, 50), 110);
        assert_eq!(load("gone", 61, 50), 210);
    }

    #[test]
    fn a_theme_can_leave_room_for_fewer_cards() {
        let (mut lines, mut at, mut offset) = (lines(), 0, 0.);
        assert!(lines.measure(0, 0..2000, &cards(4, &[290.; 4])));
        let shown = show(&mut lines, &mut at, &mut offset);
        assert_eq!((shown.height, shown.here), (px(500. * 70.), 0..52));
        assert!(lines.measure(0, 0..2000, &cards(4, &[290.; 4])));
        assert!(!lines.measure(0, 0..2000, &cards(4, &[290., 290.5, 289.5])));
        assert_eq!(show(&mut lines, &mut at, &mut offset).height, px(500. * 300.));
        // It is the same with another width, and titles that are not here say nothing about the height.
        lines.set_look(7, px(90.), false);
        assert_eq!(lines.columns(), 6);
        assert!(!lines.measure(600, 0..600, &cards(6, &[100.; 3])));
        assert!(lines.steps.is_empty());
    }
}
