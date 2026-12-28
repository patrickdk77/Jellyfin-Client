//! The reader: what a key does while a book is open, and what lies over its pages.
use super::{list::Line, title::Piece, *};
use crate::reader::{Lines, Look, PageBook, Reader, State, page_label, shows_end, whole_lines};
use gpui_kit::base::text::TextViewStyle;

/// The width of the text, where it starts, and how far it ends above the lower edge of the screen.
const COLUMN: f32 = 1300.;
const START: f32 = 80.;
const END: f32 = 105.;
/// The size of the letters for each step of the setting, which counts for a desktop. 18 becomes 38.
const LETTER: f32 = 38. / 18.;
/// The height of a line and the size of the name of a chapter, both by the size of the letters.
const LINE: f32 = 1.62;
const NAME: f32 = 1.35;
/// The height of the line with the buttons below a text, of its buttons, and the end of the ones over a comic.
const BAR: f32 = 196.;
const BUTTON: f32 = 68.;
const BUTTONS_END: f32 = 53.;
/// The picture that shows which part of a larger page is on the screen.
const SMALL: (f32, f32) = (300., 200.);
/// How long the sentence about the keys stays.
const HINT: Duration = Duration::from_secs(5);

/// The size of the letters for a value of the setting.
fn letters(saved: u16) -> f32 {
    f32::from(saved) * LETTER
}

/// The name of a chapter takes less of the page than on a desktop, because the text around it is larger.
pub(crate) fn with_names(style: TextViewStyle, saved: u16) -> TextViewStyle {
    style.with_heading(move |level| {
        let name = StyleRefinement::default();
        if level == 1 {
            name.text_size(u(letters(saved) * NAME))
        } else {
            name
        }
    })
}

/// What the reader needs only on a TV.
#[derive(Default)]
pub(crate) struct Reading {
    /// The line with the buttons is open.
    has_line: bool,
    /// The selected button, by its name in `reader_key`.
    press: &'static str,
    /// The pointer selects a link in the text.
    has_link: bool,
    hint: Option<Task<()>>,
}

impl Reading {
    pub(super) fn has_link(&self) -> bool {
        self.has_link
    }

    /// Closes the line, because the text goes on somewhere else.
    pub(crate) fn close(&mut self) {
        self.has_line = false;
        self.has_link = false;
    }
}

/// The line below a text has the color of the page, which is not one of the theme.
fn line_paint(page: &str, accent: Hsla) -> Paint {
    let (paper, ink, fill, on_fill) = match page {
        "Sepia" => (0xe6d9bf, 0x33291a, 0xffffff, 0x101010),
        "Light" => (0xe8e8e8, 0x1a1a1a, 0x1a1a1a, 0xffffff),
        _ => (0x1a1a1a, 0xffffff, 0xffffff, 0x101010),
    };
    let [paper, ink, fill, on_fill]: [Hsla; 4] = [paper, ink, fill, on_fill].map(|color| rgb(color).into());
    // A theme can have an accent for dark pages only.
    let is_visible = (accent.l - paper.l).abs() > 0.2;
    let accent = if is_visible { accent.alpha(1.) } else { ink };
    Paint {
        ink,
        paper,
        fill,
        on_fill,
        accent,
        playing: ink,
    }
}

/// Where the part of a larger page starts that is on the screen, and how long it is, both as a part of the whole.
/// `spare` is what does not fit on each side.
fn part_shown(view: f32, spare: f32, pan: f32) -> (f32, f32) {
    let whole = view + 2. * spare;
    ((spare - pan) / whole, view / whole)
}

/// The buttons, by their names in `reader_key`. One that cannot do anything is not there.
fn presses(reader: &Reader) -> Vec<&'static str> {
    let all = match &reader.state {
        State::Text(book) => vec![
            ("contents", !book.contents().is_empty()),
            ("backspace", !book.jumps.is_empty()),
            ("-", true),
            ("+", true),
            ("theme", true),
        ],
        State::Pages(book) => {
            let has_more = book.count() > 1;
            let is_there = !book.has_failed(reader.look.two_pages);
            vec![("larger", is_there), ("two", has_more), ("direction", has_more)]
        }
        _ => Vec::new(),
    };
    let shown = all.into_iter().filter(|(_, is_shown)| *is_shown);
    shown.map(|(name, _)| name).collect()
}

/// What a button shows. The ones for the pages say what is on now, and OK changes it.
fn piece(press: &str, look: &Look) -> Piece {
    let (icon, name) = match press {
        "contents" => (IconName::TableOfContents, t!("Contents")),
        "backspace" => (IconName::Undo2, t!("Back to where you were")),
        "-" => (IconName::AArrowDown, ""),
        "+" => (IconName::AArrowUp, ""),
        "theme" => {
            let name = match look.theme.as_str() {
                "Sepia" => t!("Sepia"),
                "Light" => t!("Light"),
                _ => t!("Dark"),
            };
            (IconName::Palette, name)
        }
        "two" if look.two_pages => (IconName::Columns2, t!("Two pages")),
        "two" => (IconName::Columns2, t!("One page")),
        "direction" if look.right_to_left => (IconName::ArrowLeftRight, t!("Right to left")),
        "direction" => (IconName::ArrowLeftRight, t!("Left to right")),
        _ => (IconName::ZoomIn, t!("Larger")),
    };
    Piece::new(Some((icon, 32.)), name.to_owned())
}

impl Desktop {
    /// Left and Right turn the pages as long as nothing lies over them. OK opens the line, and in a comic Down does too.
    pub(super) fn tv_reader_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_known = matches!(key, "up" | "down" | "left" | "right" | "enter" | "escape");
        if self.media_dialog.is_some() || self.plugins.has_dialog() || !is_known {
            return false;
        }
        let is_held = self.tv.repeats(key) > 0;
        if self.tv.is_late(key) || (key == "enter" && is_held) {
            return true;
        }
        if self.tv.list.is_some() {
            self.tv_list_key(key, window, cx);
            return true;
        }
        let has = |is_so: fn(&Reading) -> bool| self.reader.as_ref().is_some_and(|reader| is_so(&reader.tv));
        let is_above = key == "up" && has(|tv| tv.has_line) && !self.tv_links(window).is_empty();
        if is_above || has(|tv| tv.has_link) {
            self.tv_link_key(key, window, cx);
            cx.notify();
            return true;
        }
        let Some(reader) = &mut self.reader else {
            return false;
        };
        let presses = presses(reader);
        let at = presses.iter().position(|press| *press == reader.tv.press).unwrap_or(0);
        let press = |at: usize| presses.get(at).copied().unwrap_or_default();
        match (&mut reader.state, key) {
            (State::Pages(book), _) if book.is_larger() => {
                book.move_larger(key, &reader.look, window.viewport_size());
                if !book.is_larger() {
                    reader.tv.hint = None;
                }
            }
            (_, "left") if reader.tv.has_line => reader.tv.press = press(at.saturating_sub(1)),
            (_, "right") if reader.tv.has_line => {
                reader.tv.press = press((at + 1).min(presses.len().saturating_sub(1)));
            }
            (_, "up" | "escape") if reader.tv.has_line => reader.tv.has_line = false,
            (_, "enter") if reader.tv.has_line => self.tv_press_in_reader(press(at), window, cx),
            (_, "down") if reader.tv.has_line => {}
            (State::Text(_) | State::Pages(_), "enter") | (State::Pages(_), "down") => {
                reader.tv.has_line = true;
                reader.tv.press = press(0);
                // The second press of two would open the contents or make the page larger.
                self.tv.moved_at = (key == "enter").then(Instant::now);
            }
            (State::Pages(_), "up") => {}
            _ => self.reader_key(key, window, cx),
        }
        cx.notify();
        true
    }

    /// The links in the text from the top to the bottom, without the ones in a line that is not drawn.
    fn tv_links(&self, window: &Window) -> Vec<Bounds<Pixels>> {
        let Some(State::Text(book)) = self.reader.as_ref().map(|reader| &reader.state) else {
            return Vec::new();
        };
        let Some(lines) = book.lines else { return Vec::new() };
        let (whole, _) = whole_lines(&book.list, lines);
        let targets = keys::stops(window.click_targets(None), window.viewport_size());
        let links = targets.into_iter().map(|target| target.visible);
        let mut links: Vec<_> = links.filter(|link| whole.contains(&link.center().y)).collect();
        links.sort_by_key(|link| (link.top(), link.left()));
        links
    }

    /// Goes through the links in the text. Below the last one are the buttons.
    fn tv_link_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let links = self.tv_links(window);
        let has_link = self.reader.as_ref().is_some_and(|reader| reader.tv.has_link);
        let here = self.current(window).filter(|_| has_link).map(|target| target.visible);
        let at = here.and_then(|here| links.iter().position(|link| *link == here));
        let next = match key {
            "enter" if at.is_some() => return self.click(window, cx),
            "up" | "left" => at.unwrap_or(links.len()).checked_sub(1).or(at),
            "down" | "right" => at.map(|at| at + 1),
            _ => None,
        };
        let link = next.and_then(|next| links.get(next));
        if let Some(reader) = &mut self.reader {
            reader.tv.has_link = link.is_some();
        }
        if let Some(link) = link {
            self.steer = true;
            self.point_at(link.center(), window, cx);
        }
    }

    fn tv_press_in_reader(&mut self, press: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reader) = &mut self.reader else { return };
        match press {
            "" => {}
            "contents" => self.tv_open_list(Kind::Contents, cx),
            "larger" => {
                reader.tv.has_line = false;
                reader.tv.hint = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(HINT).await;
                    let _ = this.update(cx, |app, cx| {
                        if let Some(reader) = &mut app.reader {
                            reader.tv.hint = None;
                            cx.notify();
                        }
                    });
                }));
                if let State::Pages(book) = &mut reader.state {
                    book.move_larger("enter", &reader.look, window.viewport_size());
                }
            }
            _ => {
                // The text goes on where the user was before, so nothing has to lie over it.
                reader.tv.has_line = press != "backspace";
                self.reader_key(press, window, cx);
            }
        }
    }

    /// The chapters of the open book.
    pub(super) fn tv_contents_lines(&self) -> Vec<Line> {
        let Some(State::Text(book)) = self.reader.as_ref().map(|reader| &reader.state) else {
            return Vec::new();
        };
        let here = book.chapter();
        let line = |(n, entry): (usize, &jfc_books::Contents)| {
            let block = entry.block;
            Line {
                is_checked: here == Some(n),
                depth: entry.depth.min(5),
                ..Line::new(&entry.label, move |app, _, cx| {
                    app.tv.list = None;
                    app.jump(block, cx);
                })
            }
        };
        book.contents().iter().enumerate().map(line).collect()
    }

    /// The text of a book in a column, with the chapter and how much is read below it.
    pub(crate) fn tv_text_stage(&mut self, text: List, paper: Hsla, ink: Hsla, window: &Window) -> Stateful<Div> {
        let stage = div()
            .id("reader-text")
            .relative()
            .flex_1()
            .min_h_0()
            .bg(paper)
            .text_color(ink);
        let has_list = self.tv.list.is_some();
        let Some(reader) = &mut self.reader else { return stage };
        let read = reader.percent();
        let State::Text(book) = &mut reader.state else {
            return stage;
        };
        let p = |pixels: f32| u(pixels).to_pixels(window.rem_size());
        let size = letters(reader.look.font_size);
        let is_covered = reader.tv.has_line && !has_list;
        let lines = Lines {
            height: (p(size) * LINE).round(),
            gap: window.rem_size(),
            covered: if is_covered { p(BAR - END) } else { px(0.) },
        };
        book.lines = Some(lines);
        let list = book.list.clone();
        // A page starts and ends with a whole line.
        let covers = canvas(
            move |_, window, _| {
                // Only now the list knows that its end is on the page.
                if shows_end(&list) != (read == 100.) {
                    window.on_next_frame(|window, _| window.refresh());
                }
                whole_lines(&list, lines).0
            },
            move |page, whole, window, _| {
                let (top, bottom) = (page.top(), page.bottom());
                for (from, to) in [(top, whole.start), (whole.end.min(bottom), bottom)] {
                    let part = Bounds::from_corners(point(page.left(), from), point(page.right(), to));
                    window.paint_quad(fill(part, paper));
                }
            },
        );
        let column = div()
            .relative()
            // The paragraphs keep a space at both sides.
            .w(u(COLUMN + 80.))
            .h_full()
            .text_size(u(size))
            .line_height(lines.height)
            .child(text)
            .child(covers.absolute().inset_0());
        let chapter = book.chapter().map(|at| book.contents()[at].label.clone());
        let chapter = chapter.unwrap_or_else(|| reader.item.name.clone());
        let below = div()
            .w(u(COLUMN))
            .mx(u(40.))
            .flex()
            .gap(u(40.))
            .text_size(u(24.))
            .line_height(u(32.))
            .text_color(ink.opacity(0.5))
            .child(div().flex_1().min_w_0().truncate().child(chapter))
            .child(div().flex_none().child(percent(read)));
        let place = || div().absolute().left_0().right_0().flex().justify_center();
        stage
            .child(place().top(u(START)).bottom(u(END)).child(column))
            .child(place().bottom(u(BUTTONS_END)).child(below))
    }

    /// Everything that lies over the pages.
    pub(crate) fn tv_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(reader) = &self.reader else { return div() };
        let has_list = self.tv.list.is_some();
        let paint = match &reader.state {
            State::Text(_) if !has_list => line_paint(&reader.look.theme, self.tv_paint().accent),
            _ => self.tv_player_paint(),
        };
        self.tv_follow_look(paint);
        let side = |side: Pixels| side / window.rem_size() * 32.;
        let size = window.viewport_size();
        self.tv.screen = (side(size.width), side(size.height));
        let lines = self.tv_keep_line(cx);
        let mut parts = Vec::new();
        if let Some(reader) = &self.reader {
            let has_line = reader.tv.has_line && !has_list;
            match &reader.state {
                State::Text(_) if has_line => parts.push(self.tv_text_line(reader, cx)),
                State::Pages(book) if book.is_larger() => {
                    parts.extend(self.tv_small_page(book, &reader.look, size));
                    parts.extend(reader.tv.hint.as_ref().map(|_| self.tv_larger_hint()));
                }
                State::Pages(book) if has_line => parts.extend(self.tv_over_comic(reader, book, cx)),
                _ => {}
            }
        }
        if has_list {
            let veil = div().absolute().inset_0().occlude().bg(rgba(0x00000080));
            parts.push(veil.into_any_element());
            parts.push(self.tv_list(lines, cx));
        }
        if !self.notice.is_empty() {
            parts.push(self.tv_toast(&self.notice, 54.));
        }
        div().absolute().inset_0().text_color(paint.ink).children(parts)
    }

    /// The buttons of the line, with something in the space before the ones at the right side.
    fn tv_reader_buttons(&self, reader: &Reader, look: &'static str, middle: Div, cx: &mut Context<Self>) -> Div {
        let presses = presses(reader);
        let selected = presses.iter().position(|press| *press == reader.tv.press).unwrap_or(0);
        let paint = &self.tv.paint;
        let mut middle = Some(middle);
        let mut row = div().flex().items_center().gap(u(16.));
        for (n, press) in presses.into_iter().enumerate() {
            if matches!(press, "-" | "two") {
                row = row.children(middle.take());
            }
            let piece = piece(press, &reader.look);
            let is_selected = n == selected && !reader.tv.has_link;
            let mut button = self.tv_button(&piece, is_selected, BUTTON, look);
            if look.is_empty() && !is_selected {
                // The page has colors of its own, and a theme changes the text everywhere.
                button = button.bg(paint.dim(0.14)).text_color(paint.ink);
            } else if solid(button.style()).is_none_or(|color| color.a < 0.5) {
                // The page below it can be white.
                button = button.bg(rgba(0x3c3c3ccc));
            }
            if !piece.name.is_empty() {
                // Long words in a large interface get shorter, so that the last button stays on the screen.
                button = button.flex_shrink(1.).min_w_0();
            }
            row = row.child(button.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, _, window, cx| {
                    if let Some(reader) = &mut app.reader {
                        reader.tv.press = press;
                    }
                    app.tv_press_in_reader(press, window, cx);
                    cx.notify();
                }),
            ));
        }
        row
    }

    fn tv_text_line(&self, reader: &Reader, cx: &mut Context<Self>) -> AnyElement {
        let paint = &self.tv.paint;
        let read = reader.percent();
        let done = div().h_full().w(relative(read as f32 / 100.));
        let bar = div()
            .absolute()
            .left(u(RIGHT))
            .right(u(RIGHT))
            .top(u(26.))
            .h(u(12.))
            .rounded(u(6.))
            .bg(rgba(0x80808066))
            .child(done.rounded(u(6.)).bg(paint.accent));
        let words = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_center()
            .text_size(u(26.))
            .line_height(u(36.))
            .text_color(paint.dim(0.72))
            .child(format!("{}, {}", reader.item.name, percent(read)));
        let row = self.tv_reader_buttons(reader, "", words, cx);
        let p = |pixels: f32| u(pixels).to_pixels(px(16. * self.styles.scale));
        let shadow = BoxShadow {
            offset: point(px(0.), p(-20.)),
            blur_radius: p(60.),
            spread_radius: px(0.),
            color: black().opacity(if paint.paper.l > 0.6 { 0.12 } else { 0.45 }),
            inset: false,
        };
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(u(BAR))
            .bg(paint.paper)
            .shadow(vec![shadow])
            .child(bar)
            .child(row.absolute().left(u(RIGHT)).right(u(RIGHT)).top(u(80.)))
            .into_any_element()
    }

    /// The name of a comic, the time, the pages that are open, and the buttons.
    fn tv_over_comic(&self, reader: &Reader, book: &PageBook, cx: &mut Context<Self>) -> Vec<AnyElement> {
        const TITLE: &str = "skinHeader osdHeader > headerTop > headerLeft > <h3 pageTitle";
        const CLOCK: &str = "skinHeader osdHeader > headerTop > headerRight > headerClock";
        const BUTTONS: &str = "#videoOsdPage page libraryPage > videoOsdBottom videoOsdBottom-maincontrols > osdControls > buttons focuscontainer-x > <button paper-icon-button-light autoSize";
        let paint = &self.tv.paint;
        let (_, height) = self.tv.screen;
        // A gradient has two colors only.
        let shade = |angle: f32, from: f32, to: f32| {
            let stops = [(from, 0.), (to, 1.)].map(|(dark, at)| linear_color_stop(black().opacity(dark), at));
            let shade = div().absolute().left_0().right_0();
            shade.bg(linear_gradient(angle, stops[0], stops[1]))
        };
        let shades = [
            shade(180., 0.7, 0.).top_0().h(u(height * 0.2)),
            shade(0., 0.85, 0.45).bottom_0().h(u(height * 0.16)),
            shade(0., 0.45, 0.).bottom(u(height * 0.16)).h(u(height * 0.16)),
        ];
        let line = |size: f32, height: f32| div().text_size(u(size)).line_height(u(height)).truncate();
        let look = |line: Div, look| {
            let mut line = self.styles.look(line, look);
            readable(line.text_style(), paint.paper.l);
            line
        };
        let name = line(40., 54.).font_weight(FontWeight::SEMIBOLD);
        let clock = jiff::Zoned::now().strftime(clock_format()).to_string();
        let clock = line(32., 44.).font_weight(FontWeight::MEDIUM).child(clock);
        let pages = line(26., 36.).mt(u(6.)).text_color(paint.dim(0.72));
        let pages = pages.child(page_label(&book.shown(reader.look.two_pages), book.count()));
        let name = look(name.child(reader.item.name.clone()), TITLE);
        let right = div().flex_none().text_right().child(look(clock, CLOCK)).child(pages);
        let top = div()
            .absolute()
            .left(u(RIGHT))
            .right(u(RIGHT))
            .top(u(54.))
            .flex()
            .gap(u(96.))
            .child(div().flex_1().min_w_0().child(name))
            .child(right);
        let row = self.tv_reader_buttons(reader, BUTTONS, div().flex_1(), cx);
        let row = row.absolute().left(u(RIGHT)).right(u(RIGHT)).bottom(u(BUTTONS_END));
        let parts = shades.into_iter().chain([top, row]);
        parts.map(IntoElement::into_any_element).collect()
    }

    /// The whole page in small, with a frame around the part that is on the screen.
    fn tv_small_page(&self, book: &PageBook, look: &Look, view: Size<Pixels>) -> Option<AnyElement> {
        let image = book.image(look.two_pages)?.clone();
        let sides = image.size(0).map(|side| side.0.max(1) as f32);
        let wide = SMALL.0.min(SMALL.1 * sides.width / sides.height);
        let high = wide * sides.height / sides.width;
        let (x, width) = part_shown(view.width.into(), book.spare.x.into(), book.pan.x.into());
        let (y, height) = part_shown(view.height.into(), book.spare.y.into(), book.pan.y.into());
        let frame = div()
            .absolute()
            .left(u(x * wide))
            .top(u(y * high))
            .w(u((width * wide).max(12.)))
            .h(u((height * high).max(12.)))
            .border(u(4.))
            .rounded(u(6.))
            .border_color(white());
        let edge = div().absolute().inset_0().rounded(u(6.)).border(u(2.));
        let picture = div()
            .absolute()
            .right(u(40.))
            .bottom(u(54.))
            .w(u(wide))
            .h(u(high))
            .rounded(u(6.))
            .child(img(image).size_full().rounded(u(6.)))
            .child(edge.border_color(white().opacity(0.35)))
            .child(frame);
        Some(picture.into_any_element())
    }

    fn tv_larger_hint(&self) -> AnyElement {
        div()
            .absolute()
            .left(u(RIGHT))
            .bottom(u(54.))
            .max_w(u(self.tv.screen.0 - 2. * RIGHT - SMALL.0 - 40.))
            .px(u(30.))
            .py(u(18.))
            .rounded(u(16.))
            .bg(rgba(0x181818eb))
            .text_color(white())
            .text_size(u(28.))
            .line_height(u(40.))
            .child(t!("OK makes it larger, the arrows move it, Back shows all of it."))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Look, letters, line_paint, part_shown, piece};
    use gpui_kit::white;

    #[test]
    fn the_buttons_for_the_pages_say_what_is_on() {
        let names = |theme: &str, is_on: bool| {
            let look = Look {
                theme: theme.into(),
                font_size: 18,
                right_to_left: is_on,
                two_pages: is_on,
            };
            ["theme", "two", "direction"].map(|press| piece(press, &look).name)
        };
        assert_eq!(names("Dark", false), ["Dark", "One page", "Left to right"]);
        assert_eq!(names("Sepia", true), ["Sepia", "Two pages", "Right to left"]);
        assert_eq!(names("Light", true)[0], "Light");
    }

    #[test]
    fn letters_are_larger_on_a_tv_and_have_the_same_steps() {
        assert_eq!(
            [18, 20, 12, 40].map(|saved| letters(saved).round()),
            [38., 42., 25., 84.]
        );
    }

    #[test]
    fn the_small_page_shows_the_part_on_the_screen() {
        // The page is two and a half times as high as the screen.
        assert_eq!(part_shown(1000., 750., 750.), (0., 0.4));
        assert_eq!(part_shown(1000., 750., 0.), (0.3, 0.4));
        assert_eq!(part_shown(1000., 750., -750.), (0.6, 0.4));
        // It is narrower than the screen.
        assert_eq!(part_shown(1000., 0., 0.), (0., 1.));
    }

    #[test]
    fn the_selected_button_is_easy_to_see_on_every_page() {
        for page in ["Dark", "Sepia", "Light", ""] {
            let paint = line_paint(page, white());
            assert!((paint.accent.l - paint.paper.l).abs() > 0.2, "{page}");
            assert!((paint.ink.l - paint.paper.l).abs() > 0.6, "{page}");
            assert!((paint.fill.l - paint.on_fill.l).abs() > 0.6, "{page}");
            assert!((paint.fill.l - paint.paper.l).abs() > 0.1, "{page}");
        }
    }
}
