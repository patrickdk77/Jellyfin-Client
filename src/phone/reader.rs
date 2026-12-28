//! The reader of a phone: two lines that a tap shows and hides, and a tap at a side that turns the page.

use super::{
    Screen,
    dialog::Parts,
    parts::words,
    player::phone_shades,
    sheet::{phone_head, shown},
};
use crate::{
    Desktop,
    reader::{Lines, PageBook, Reader, State, page_label, shows_end, whole_lines},
};
use gpui_kit::{assets::IconName, base::text::TextViewStyle, component::Icon, prelude::*, *};
use jfc_text::{percent, t};
use std::{sync::OnceLock, time::Duration};

/// The line at the bottom of a book, and how far the text stays away from the two lines, in dp.
const BAR: f32 = 64.;
const APART: f32 = 12.;
/// The space at the sides of the text. The paragraphs have a part of it already.
const MARGIN: f32 = 4.;
/// The most that a line of text is wide, in dp.
const COLUMN: f32 = 680.;
/// The part of the width at each side where a tap turns the page.
const SIDE: f32 = 0.3;
/// The size of the name of a chapter by the size of the letters, and the height of a line.
const NAME: f32 = 1.25;
const LINE: f32 = 1.6;
/// How long a tap in the middle of a comic waits for a second one.
const TWICE: Duration = Duration::from_millis(280);
/// How much a double tap makes a page larger.
const LARGER: f32 = 2.;
const SERIF: &str = "Noto Serif";
/// A line of the contents, in dp.
const ENTRY: f32 = 48.;

/// What the reader needs only on a phone.
#[derive(Default)]
pub(crate) struct Reading {
    /// A finger has moved the text. Otherwise the page starts and ends with a whole line.
    is_moved: bool,
    /// The tap was on a link of the text.
    has_link: bool,
    /// What the bars of the system took from the window while they were there. The text must not move when they go.
    bars: Option<(Size<Pixels>, [Pixels; 2])>,
    /// The part of the book under a finger on the slider.
    aimed: Option<f32>,
    tap: Option<Task<()>>,
}

impl Reading {
    fn keep_bars(&mut self, screen: &mut Screen) {
        let now = [screen.safe.top, screen.safe.bottom];
        let known = self.bars.filter(|(size, _)| *size == screen.size);
        let bars = known.map_or(now, |(_, [top, bottom])| [top.max(now[0]), bottom.max(now[1])]);
        self.bars = Some((screen.size, bars));
        [screen.safe.top, screen.safe.bottom] = bars;
    }
}

/// What a tap does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tap {
    /// The page at the left side, whatever the direction of the book is.
    Left,
    Right,
    Lines,
}

impl Tap {
    fn of(x: Pixels, width: Pixels) -> Self {
        let part = x / width.max(px(1.));
        if part < SIDE {
            Self::Left
        } else if part > 1. - SIDE {
            Self::Right
        } else {
            Self::Lines
        }
    }
}

/// The names of chapters are not much larger than the text, because a line of a phone is short.
pub(crate) fn with_names(style: TextViewStyle, saved: u16) -> TextViewStyle {
    style.with_heading(move |level| {
        let name = StyleRefinement::default();
        let size = match level {
            1 => NAME,
            2 => 1.15,
            _ => return name,
        };
        name.text_size(rems(f32::from(saved) / 16. * size))
    })
}

/// The colors of the two lines, which belong to the page: their ground and what stands on it.
fn line_colors(page: &str) -> [Hsla; 2] {
    let colors = match page {
        "Sepia" => [0xe6d9bf, 0x33291a],
        "Light" => [0xe8e8e8, 0x1a1a1a],
        _ => [0x1b1c1f, 0xffffff],
    };
    colors.map(|color| rgb(color).into())
}

/// The font of a book. Android has it, and elsewhere the text keeps the one of the app if it is not there.
fn serif(window: &Window) -> Option<&'static str> {
    static HAS_SERIF: OnceLock<bool> = OnceLock::new();
    let is_here = || window.text_system().all_font_names().iter().any(|name| name == SERIF);
    HAS_SERIF.get_or_init(is_here).then_some(SERIF)
}

/// The page of a comic for a part of the slider.
fn page_at(part: f32, count: usize) -> usize {
    (part.clamp(0., 1.) * count.saturating_sub(1) as f32).round() as usize
}

impl Screen {
    /// Where the text of a book is. The two lines never cover it.
    fn text(&self) -> Bounds<Pixels> {
        let width = (self.size.width - self.side() * 2.).min(self.dp(COLUMN));
        let top = self.safe.top + self.line_height() + self.dp(APART);
        let end = self.size.height - self.safe.bottom - self.dp(BAR + APART);
        let left = (self.size.width - width) / 2.;
        Bounds::from_corners(point(left, top), point(left + width, end.max(top)))
    }
}

impl Desktop {
    /// Whether the page of the open book is light, for the signs of the system over it.
    pub(super) fn phone_book_is_light(&self) -> bool {
        let reader = self.reader.as_ref();
        reader.is_some_and(|reader| {
            matches!(reader.state, State::Text(_)) && matches!(reader.look.theme.as_str(), "Sepia" | "Light")
        })
    }

    /// The text has a link below the finger, and that is what the tap was for.
    pub(crate) fn phone_note_link(&mut self) {
        if let Some(reader) = &mut self.reader {
            reader.phone.has_link = super::is_phone();
        }
    }

    /// The open book with what lies over it.
    pub(crate) fn phone_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let screen = &Screen::of(window);
        let side = |side: f32| screen.dp(side);
        let reader = self.reader.as_ref()?;
        let message = match &reader.state {
            State::Loading(0) => Some(t!("Loading book").to_owned()),
            State::Loading(size) => Some(t!("Loading book, %{size} MB", size = size)),
            State::Failed(error) => Some(error.clone()),
            _ => None,
        };
        let is_ready = message.is_none();
        let stage = if let Some(message) = message {
            let words = div()
                .px(side(24.))
                .text_center()
                .text_size(side(15.))
                .line_height(side(21.));
            div()
                .id("reader-message")
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(0x101010))
                .text_color(white())
                .child(words.child(message))
        } else if let Some(stage) = self.page_stage(window, cx) {
            stage
        } else {
            self.text_stage(window, cx)?
        };
        let reader = self.reader.as_ref()?;
        let mut parts = Vec::new();
        match &reader.state {
            State::Text(_) if reader.controls => {
                parts.push(self.phone_book_head(reader, screen, cx));
                parts.push(self.phone_book_line(reader, screen, cx));
            }
            State::Pages(book) if reader.controls => {
                if !screen.has_rail() {
                    parts.extend(phone_shades(screen));
                }
                parts.extend(self.phone_comic_tools(reader, book, screen, cx));
            }
            _ if !is_ready => parts.push(self.phone_book_head(reader, screen, cx)),
            _ => {}
        }
        let message = self.phone_page_message(screen, cx).map(|message| {
            let place = div().absolute().left_0().right_0();
            place
                .bottom(screen.safe.bottom + side(BAR + 8.))
                .child(message)
                .into_any_element()
        });
        parts.extend(message);
        let page = self.styles.look(StyleRefinement::default(), "backgroundContainer");
        let view = div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .flex_col()
            .when_some(page.text.font_family, |d, font| d.font_family(font));
        Some(view.child(stage).children(parts).into_any_element())
    }

    /// The text between the two lines. No half line is on the page until a finger moves it.
    pub(crate) fn phone_text_stage(
        &mut self,
        text: List,
        paper: Hsla,
        ink: Hsla,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut screen = Screen::of(window);
        let stage = div()
            .id("reader-text")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(paper)
            .text_color(ink)
            .on_click(cx.listener(|app, event: &ClickEvent, window, cx| app.phone_tap_book(event, window, cx)))
            .on_scroll(cx.listener(|app, _, _, _| {
                if let Some(reader) = &mut app.reader {
                    reader.phone.is_moved = true;
                }
            }));
        let Some(reader) = &mut self.reader else { return stage };
        reader.phone.keep_bars(&mut screen);
        let read = reader.percent();
        let size = rems(f32::from(reader.look.font_size) / 16.).to_pixels(window.rem_size());
        let is_moved = reader.phone.is_moved;
        let State::Text(book) = &mut reader.state else {
            return stage;
        };
        let lines = Lines {
            height: (size * LINE).round(),
            gap: window.rem_size(),
            covered: px(0.),
        };
        book.lines = Some(lines);
        let list = book.list.clone();
        let covers = canvas(
            move |_, window, _| {
                // Only now the list knows that its end is on the page.
                if shows_end(&list) != (read == 100.) {
                    window.on_next_frame(|window, _| window.refresh());
                }
                (!is_moved).then(|| whole_lines(&list, lines).0)
            },
            move |page, whole, window, _| {
                let Some(whole) = whole else { return };
                let (top, bottom) = (page.top(), page.bottom());
                for (from, to) in [(top, whole.start), (whole.end.min(bottom), bottom)] {
                    let part = Bounds::from_corners(point(page.left(), from), point(page.right(), to));
                    window.paint_quad(fill(part, paper));
                }
            },
        );
        let area = screen.text();
        let column = div()
            .absolute()
            .left(area.left())
            .top(area.top())
            .w(area.size.width)
            .h(area.size.height)
            .px(screen.dp(MARGIN))
            .text_size(size)
            .line_height(lines.height)
            .when_some(serif(window), |d, font| d.font_family(font))
            .child(text)
            .child(covers.absolute().inset_0());
        stage.child(column)
    }

    /// A tap at a side turns the page, and one in the middle shows and hides the lines.
    pub(crate) fn phone_tap_book(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let view = window.viewport_size();
        let Some(reader) = &mut self.reader else { return };
        if std::mem::take(&mut reader.phone.has_link) {
            return;
        }
        let at = event.position();
        let tap = Tap::of(at.x, view.width);
        let mut is_larger = false;
        if let State::Pages(book) = &mut reader.state {
            is_larger = book.is_larger();
            if tap == Tap::Lines || is_larger {
                if reader.phone.tap.take().is_some() {
                    book.zoom_to(if is_larger { 1. } else { LARGER }, at, view);
                    return cx.notify();
                }
                reader.phone.tap = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(TWICE).await;
                    let _ = this.update(cx, |app, cx| {
                        if let Some(reader) = &mut app.reader {
                            reader.phone.tap = None;
                            reader.controls = !reader.controls;
                            cx.notify();
                        }
                    });
                }));
                return;
            }
        }
        match tap {
            Tap::Lines => reader.controls = !reader.controls,
            _ if is_larger => {}
            _ => {
                reader.phone.is_moved = false;
                self.reader_key(if tap == Tap::Left { "left" } else { "right" }, window, cx);
            }
        }
        cx.notify();
    }

    fn phone_book_button(
        &self,
        key: &'static str,
        name: &'static str,
        icon: IconName,
        size: f32,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.phone_button(screen, key, Icon::new(icon), size)
            .role(Role::Button)
            .aria_label(name)
            .on_click(cx.listener(move |app, _, window, cx| {
                cx.stop_propagation();
                app.phone_book_press(key, window, cx);
            }))
    }

    fn phone_book_press(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if key == "contents" {
            return self.phone_open_sheet(super::frame::Sheet::Contents, cx);
        }
        if let Some(reader) = &mut self.reader {
            reader.phone.is_moved = false;
        }
        self.reader_key(key, window, cx);
        cx.notify();
    }

    /// Back, the name of the book and its chapters.
    fn phone_book_head(&self, reader: &Reader, screen: &Screen, cx: &mut Context<Self>) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let is_text = matches!(reader.state, State::Text(_));
        let [ground, ink] = line_colors(if is_text { &reader.look.theme } else { "" });
        let name = words(side(16.), 1.35)
            .flex_1()
            .min_w_0()
            .font_weight(FontWeight::SEMIBOLD);
        let mut buttons = Vec::new();
        if let State::Text(book) = &reader.state {
            if !book.jumps.is_empty() {
                let name = t!("Back to where you were");
                buttons.push(self.phone_book_button("backspace", name, IconName::Undo2, 21., screen, cx));
            }
            if !book.contents().is_empty() {
                let icon = IconName::TableOfContents;
                buttons.push(self.phone_book_button("contents", t!("Contents"), icon, 22., screen, cx));
            }
        }
        div()
            .id("book-head")
            .absolute()
            .left_0()
            .right_0()
            .top_0()
            .h(screen.safe.top + screen.line_height())
            .pt(screen.safe.top)
            .px(side(4.) + screen.side())
            .occlude()
            .when(is_text, |d| d.bg(ground))
            .text_color(ink)
            .flex()
            .items_center()
            .child(self.phone_book_button("escape", t!("Back"), IconName::ArrowLeft, 24., screen, cx))
            .child(name.child(reader.item.name.clone()))
            .children(buttons)
            .into_any_element()
    }

    /// The size of the letters, the color of the page and the place in the book.
    fn phone_book_line(&self, reader: &Reader, screen: &Screen, cx: &mut Context<Self>) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let [ground, ink] = line_colors(&reader.look.theme);
        let part = reader.phone.aimed.unwrap_or(reader.percent() as f32 / 100.);
        let read = match reader.phone.aimed {
            Some(part) => (f64::from(part) * 100.).round(),
            None => reader.percent(),
        };
        let number = words(side(14.), 1.35)
            .flex_none()
            .w(side(44.))
            .text_right()
            .child(percent(read));
        div()
            .id("book-line")
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(screen.safe.bottom + side(BAR))
            .pb(screen.safe.bottom)
            .px(side(8.) + screen.side())
            .occlude()
            .bg(ground)
            .text_color(ink)
            .flex()
            .items_center()
            .gap(side(4.))
            .child(self.phone_book_button("-", t!("Smaller text"), IconName::AArrowDown, 23., screen, cx))
            .child(self.phone_book_button("+", t!("Larger text"), IconName::AArrowUp, 23., screen, cx))
            .child(self.phone_book_button("theme", t!("Page color"), IconName::Palette, 22., screen, cx))
            .child(self.phone_book_slider(part, ink.opacity(0.28), screen, cx).mx(side(6.)))
            .child(number)
            .into_any_element()
    }

    /// The place in the book. It goes where the finger lets go.
    fn phone_book_slider(&self, part: f32, ground: Hsla, screen: &Screen, cx: &mut Context<Self>) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let knob = side(16.);
        let accent = self.phone_accent();
        let part = part.clamp(0., 1.);
        // The finger can reach the ends, so the bar is shorter than its place.
        let bar = div()
            .absolute()
            .left(knob / 2.)
            .right(knob / 2.)
            .top(side(22.))
            .h(side(4.))
            .rounded_full()
            .bg(ground)
            .child(div().h_full().w(relative(part)).rounded_full().bg(accent))
            .child(
                div()
                    .absolute()
                    .left(relative(part))
                    .top(side(-6.))
                    .ml(-knob / 2.)
                    .size(knob)
                    .rounded_full()
                    .bg(accent),
            );
        let app = cx.weak_entity();
        let finger = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |area, hitbox: Hitbox, window, _| {
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    let is_start = event.phase == TouchPhase::Started;
                    if !phase.bubble() || (is_start && !hitbox.is_hovered_at(event.position, window)) {
                        return;
                    }
                    let part = ((event.position.x - area.left() - knob / 2.) / (area.size.width - knob)).clamp(0., 1.);
                    let is_taken = app.update(cx, |app, cx| app.phone_aim_book(event.phase, part, cx));
                    if is_taken.unwrap_or(false) {
                        cx.stop_propagation();
                        if is_start {
                            window.prevent_default();
                        }
                    }
                });
            },
        );
        div()
            .id("book-place")
            .role(Role::Slider)
            .aria_label(t!("Place in the book"))
            .relative()
            .flex_1()
            .min_w_0()
            .h(side(48.))
            .child(bar)
            .child(finger.absolute().inset_0())
    }

    /// Follows the finger on the slider.
    fn phone_aim_book(&mut self, phase: TouchPhase, part: f32, cx: &mut Context<Self>) -> bool {
        let Some(reader) = &mut self.reader else { return false };
        if phase != TouchPhase::Started && reader.phone.aimed.is_none() {
            return false;
        }
        reader.phone.aimed = Some(part);
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            reader.phone.aimed = None;
            reader.phone.is_moved = false;
            let is_done = phase == TouchPhase::Ended;
            let block = match &mut reader.state {
                State::Pages(book) if is_done => {
                    book.index = page_at(part, book.count());
                    None
                }
                State::Text(book) if is_done => Some(book.book.0.position(f64::from(part)).0),
                _ => None,
            };
            // The arrow at the top leads back.
            if let Some(block) = block {
                self.jump(block, cx);
            }
        }
        cx.notify();
        true
    }

    /// What lies over a comic or a PDF. On its side everything stands beside the pages.
    fn phone_comic_tools(
        &self,
        reader: &Reader,
        book: &PageBook,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let look = &reader.look;
        let count = book.count();
        let bright = self.phone_bright();
        let is_beside = screen.has_rail();
        let switches = (count > 1).then(|| {
            let switches = [
                ("two", t!("Two pages"), IconName::Columns2, look.two_pages),
                (
                    "direction",
                    t!("Right to left"),
                    IconName::ArrowLeftRight,
                    look.right_to_left,
                ),
            ];
            switches.map(|(key, name, icon, is_on)| {
                let toggled = if is_on { Toggled::True } else { Toggled::False };
                self.phone_book_button(key, name, icon, 22., screen, cx)
                    .aria_toggled(toggled)
                    .when(is_on, |d| d.text_color(bright))
            })
        });
        let switches = switches.into_iter().flatten();
        let label = match reader.phone.aimed {
            Some(part) => page_label(&(page_at(part, count)..page_at(part, count) + 1), count),
            None => page_label(&book.shown(look.two_pages), count),
        };
        let label = words(side(14.), 1.35).font_weight(FontWeight::SEMIBOLD).child(label);
        if is_beside {
            let back = self.phone_book_button("escape", t!("Back"), IconName::ArrowLeft, 24., screen, cx);
            // The pages can be below them, and they can be white.
            let place = || {
                div()
                    .absolute()
                    .rounded(side(24.))
                    .bg(black().opacity(0.45))
                    .text_color(white())
            };
            return vec![
                place()
                    .left(screen.side())
                    .top(screen.safe.top + side(4.))
                    .child(back)
                    .into_any_element(),
                place()
                    .right(screen.side())
                    .top(screen.safe.top + side(4.))
                    .flex()
                    .flex_col()
                    .children(switches)
                    .into_any_element(),
                place()
                    .left(screen.side())
                    .bottom(screen.bottom())
                    .px(side(8.))
                    .py(side(5.))
                    .child(label)
                    .into_any_element(),
            ];
        }
        let head = div()
            .absolute()
            .left(side(4.) + screen.side())
            .right(side(4.) + screen.side())
            .top(screen.safe.top)
            .h(side(48.))
            .flex()
            .items_center()
            .text_color(white())
            .child(self.phone_book_button("escape", t!("Back"), IconName::ArrowLeft, 24., screen, cx))
            .child(
                words(side(16.), 1.35)
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(reader.item.name.clone()),
            )
            .children(switches);
        let part = reader.phone.aimed.unwrap_or_else(|| {
            let last = count.saturating_sub(1).max(1);
            book.index as f32 / last as f32
        });
        let line = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(screen.safe.bottom)
            .h(side(BAR))
            .px(side(16.) + screen.side())
            .flex()
            .items_center()
            .gap(side(10.))
            .text_color(white())
            .when(count > 1, |d| {
                d.child(self.phone_book_slider(part, white().opacity(0.3), screen, cx))
            })
            .child(label.flex_none());
        vec![head.into_any_element(), line.into_any_element()]
    }

    /// The chapters of the open book. It can have a thousand, so only the ones in view are there.
    pub(super) fn phone_book_contents(&self, screen: &Screen, cx: &mut Context<Self>) -> Option<Parts> {
        let side = |side: f32| screen.dp(side);
        let Some(State::Text(book)) = self.reader.as_ref().map(|reader| &reader.state) else {
            return None;
        };
        let here = book.chapter();
        let contents = book.contents();
        let list = &self.phone.list;
        let height = list.bounds().size.height.max(screen.size.height / 2.);
        let range = shown(-list.offset().y, height, side(ENTRY), contents.len());
        let room = |count: usize| div().flex_none().h(side(ENTRY) * count as f32).into_any_element();
        let mut lines = vec![room(range.start)];
        for n in range.clone() {
            let entry = &contents[n];
            let block = entry.block;
            let is_on = here == Some(n);
            let name = words(side(15.), 1.35).flex_1().min_w_0().child(entry.label.clone());
            let check = is_on.then(|| Icon::new(IconName::Check).size(side(20.)).flex_none());
            let line = div()
                .id(("chapter", n))
                .role(Role::Button)
                .aria_label(entry.label.clone())
                .flex_none()
                .h(side(ENTRY))
                .pl(side(16. + 16. * entry.depth.min(5) as f32))
                .pr(side(16.))
                .flex()
                .items_center()
                .gap(side(12.))
                .cursor_pointer()
                .when(is_on, |d| d.text_color(self.phone_bright()))
                .child(name)
                .children(check)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.phone.sheet = None;
                    if let Some(reader) = &mut app.reader {
                        reader.phone.is_moved = false;
                    }
                    app.jump(block, cx);
                }));
            lines.push(line.into_any_element());
        }
        lines.push(room(contents.len() - range.end));
        Some((phone_head(screen, t!("Contents").into(), None, Vec::new()), lines))
    }

    /// Lets the contents begin at the chapter that is open.
    pub(super) fn phone_show_chapter(&self, screen: &Screen) {
        if let Some(State::Text(book)) = self.reader.as_ref().map(|reader| &reader.state)
            && let Some(at) = book.chapter()
        {
            let above = at.saturating_sub(2) as f32;
            self.phone.list.set_offset(point(px(0.), screen.dp(ENTRY) * -above));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Reading, Screen, Tap, line_colors, page_at};
    use gpui_kit::{Edges, px, size};

    #[test]
    fn a_tap_at_a_side_turns_the_page() {
        let taps = [10., 100., 110., 180., 250., 260., 359.].map(|x| Tap::of(px(x), px(360.)));
        use Tap::{Left, Lines, Right};
        assert_eq!(taps, [Left, Left, Lines, Lines, Lines, Right, Right]);
    }

    #[test]
    fn the_text_stays_between_the_two_lines() {
        let screen = |width: f32, height: f32, top: f32| {
            let safe = Edges {
                top: px(top),
                bottom: px(20.),
                ..Default::default()
            };
            Screen::new(size(px(width), px(height)), safe, px(16.))
        };
        // As in the design, where it starts 92 dp from above.
        let text = screen(360., 780., 32.).text();
        assert_eq!(
            (text.top(), text.bottom(), text.size.width),
            (px(92.), px(684.), px(360.))
        );
        let text = screen(780., 360., 0.).text();
        assert_eq!((text.left(), text.size.width), (px(50.), px(680.)));
        assert!(text.size.height > px(200.));
        // Even in a window without any room it is not upside down.
        assert_eq!(screen(360., 120., 32.).text().size.height, px(0.));
    }

    #[test]
    fn the_text_does_not_move_when_the_bars_of_the_system_go() {
        let screen = |width: f32, top: f32, bottom: f32| {
            let safe = Edges {
                top: px(top),
                bottom: px(bottom),
                ..Default::default()
            };
            Screen::new(size(px(width), px(780.)), safe, px(16.))
        };
        let mut reading = Reading::default();
        let mut text = |mut screen: Screen| {
            reading.keep_bars(&mut screen);
            screen.text()
        };
        let before = text(screen(360., 24., 20.));
        assert_eq!(text(screen(360., 0., 0.)), before);
        // In a window of another size it starts again.
        assert_eq!(text(screen(400., 0., 0.)).top(), px(60.));
    }

    #[test]
    fn the_slider_reaches_the_first_and_the_last_page() {
        assert_eq!([0., 0.5, 1., 2.].map(|part| page_at(part, 48)), [0, 24, 47, 47]);
        assert_eq!(page_at(0.7, 1), 0);
    }

    #[test]
    fn the_lines_have_the_color_of_the_page() {
        for (page, is_light) in [("Dark", false), ("Sepia", true), ("Light", true), ("", false)] {
            let [ground, ink] = line_colors(page);
            assert_eq!(ground.l > 0.5, is_light, "{page}");
            assert!((ground.l - ink.l).abs() > 0.6, "{page}");
        }
    }
}
