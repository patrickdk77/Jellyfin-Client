use super::*;
use gpui_kit::{
    assets::IconName,
    base::text::{TextView, TextViewStyle},
    component::{Icon, tooltip::Tooltip},
};
use jfc_books::{Book, Contents, Pages, Text};
use jfc_core::api::PlaybackReport;
use std::{
    io::{Read, Write},
    ops::Range,
    path::Path,
    sync::Mutex,
};
use tempfile::{NamedTempFile, TempPath};

pub(super) const PREFERENCES: &str = "Jellyfin Client";
/// What the server gets as the position: a page of a comic or a PDF, and the whole text of a book.
pub(super) const PAGE_TICKS: i64 = 10_000;
pub(super) const TEXT_TICKS: f64 = 10_000_000.;
const TEXT_SIZES: Range<u16> = 12..41;
const SHARPEST: f32 = 4096.;
const FAR: Pixels = px(1_000_000.);
/// How much of the screen a page is wide that a remote makes larger. The rest has room for the picture of all of it.
const WIDE: f32 = 0.84;

type Reports = (flume::Sender<(i64, bool)>, flume::Receiver<()>);

#[derive(Clone)]
pub(super) struct Look {
    pub(super) theme: String,
    pub(super) font_size: u16,
    pub(super) right_to_left: bool,
    pub(super) two_pages: bool,
}

enum Step {
    Loading(u64),
    Ready(Book, TempPath, Look),
    Failed(String),
}

pub(super) enum State {
    Loading(u64),
    Failed(String),
    Pages(PageBook),
    Text(TextBook),
}

pub(super) struct PageBook {
    pages: Arc<Pages>,
    pub(super) index: usize,
    drawn: HashMap<usize, Drawn>,
    zoom: f32,
    /// A remote has made one page larger, so the one next to it is not shown.
    is_single: bool,
    pub(super) pan: Point<Pixels>,
    pub(super) spare: Point<Pixels>,
    drag: Option<Point<Pixels>>,
    swipe: Option<Point<Pixels>>,
    lines: f32,
}

#[derive(Default)]
struct Drawn {
    size: Size<f32>,
    image: Option<Arc<RenderImage>>,
    task: Option<Task<()>>,
}

pub(super) struct TextBook {
    pub(super) book: Arc<(Box<Text>, TempPath)>,
    pub(super) list: ListState,
    images: Arc<Mutex<HashMap<String, Arc<Image>>>>,
    contents: bool,
    pub(super) jumps: Vec<ListOffset>,
    /// The lines of the page on a TV or a phone. On a desktop a line can end outside of the page.
    pub(super) lines: Option<Lines>,
}

/// How high a line of text and the space below a paragraph are, and how much of the page is covered from below.
#[derive(Clone, Copy)]
pub(super) struct Lines {
    pub(super) height: Pixels,
    pub(super) gap: Pixels,
    pub(super) covered: Pixels,
}

pub(super) struct Reader {
    pub(super) item: Item,
    pub(super) state: State,
    pub(super) look: Look,
    pub(super) tv: tv::Reading,
    pub(super) phone: phone::Reading,
    saved: Look,
    saving: Option<Task<()>>,
    pub(super) controls: bool,
    hide: Task<()>,
    fullscreen: bool,
    reports: Option<Reports>,
    reported: i64,
    _load: Task<()>,
    _focus: Subscription,
}

impl PageBook {
    pub(super) fn count(&self) -> usize {
        self.pages.count()
    }

    /// The picture of the first page on the screen.
    pub(super) fn image(&self, two_pages: bool) -> Option<&Arc<RenderImage>> {
        self.drawn.get(&self.shown(two_pages).start)?.image.as_ref()
    }

    pub(super) fn is_larger(&self) -> bool {
        self.zoom > 1.
    }

    /// Whether the first page on the screen is damaged.
    pub(super) fn has_failed(&self, two_pages: bool) -> bool {
        let page = self.drawn.get(&self.shown(two_pages).start);
        page.is_some_and(|page| page.task.is_none() && page.image.is_none())
    }

    pub(super) fn shown(&self, two_pages: bool) -> Range<usize> {
        if two_pages && self.index > 0 && !self.is_single {
            let first = (self.index - 1) / 2 * 2 + 1;
            first..(first + 2).min(self.pages.count())
        } else {
            self.index..self.index + 1
        }
    }

    pub(super) fn zoom_to(&mut self, zoom: f32, at: Point<Pixels>, view: Size<Pixels>) {
        let zoom = zoom.clamp(1., 8.);
        let from = at - point(view.width / 2., view.height / 2.);
        self.pan = from - (from - self.pan) * (zoom / self.zoom);
        self.zoom = zoom;
    }

    fn turn(&mut self, forward: bool, look: &Look) {
        let shown = self.shown(look.two_pages);
        let index = if forward {
            shown.end
        } else {
            shown.start.wrapping_sub(1)
        };
        if index < self.pages.count() {
            self.index = index;
            let side = if forward { FAR } else { -FAR };
            self.pan = point(if look.right_to_left { -side } else { side }, side);
        }
    }

    fn advance(&mut self, by: Pixels, look: &Look) {
        let edge = if by > px(0.) { -self.spare.y } else { self.spare.y };
        if (self.pan.y - edge).abs() < px(1.) {
            self.turn(by > px(0.), look);
        } else {
            self.pan.y -= by;
        }
    }

    /// What the keys of a remote do with a page that is larger than the screen. OK shows one page almost as wide as the
    /// screen and then doubles it until it is eight times as large. The arrows move it by a third of the screen. Up and
    /// Down go on to the other pages, and so do Left and Right if there is nothing beside the screen.
    pub(super) fn move_larger(&mut self, key: &str, look: &Look, view: Size<Pixels>) {
        let (x, y) = (view.width / 3., view.height / 3.);
        match key {
            "up" => self.advance(-y, look),
            "down" => self.advance(y, look),
            "left" if self.spare.x > px(0.) => self.pan.x += x,
            "right" if self.spare.x > px(0.) => self.pan.x -= x,
            "left" | "right" => self.turn((key == "right") != look.right_to_left, look),
            "enter" if !self.is_larger() => {
                let part = self.image(look.two_pages).map_or(1., |image| {
                    let sides = image.size(0).map(|side| side.0 as f32);
                    (f32::from(view.height) / sides.height * sides.width / f32::from(view.width)).min(1.)
                });
                self.index = self.shown(look.two_pages).start;
                self.is_single = true;
                self.zoom = (WIDE / part).clamp(2., 8.);
                self.pan = point(if look.right_to_left { -FAR } else { FAR }, FAR);
            }
            "enter" if self.zoom < 8. => {
                self.zoom_to(self.zoom * 2., point(view.width / 2., view.height / 2.), view);
            }
            _ => {
                self.is_single = false;
                self.zoom = 1.;
                self.pan = Point::default();
            }
        }
    }
}

/// Whether the last line of the book is on the page.
pub(super) fn shows_end(list: &ListState) -> bool {
    let last = list.bounds_for_item(list.item_count().saturating_sub(1));
    last.is_some_and(|last| last.bottom() <= list.viewport_bounds().bottom() + px(1.))
}

/// The part of the page with whole lines, and how much of it the first and the last block show again on another page.
pub(super) fn whole_lines(list: &ListState, lines: Lines) -> (Range<Pixels>, [Pixels; 2]) {
    let view = list.viewport_bounds();
    let page = view.top()..view.bottom() - lines.covered;
    let block = |index| {
        let block = list.bounds_for_item(index)?;
        Some(block.top()..block.bottom() - lines.gap)
    };
    let top = list.logical_scroll_top().item_ix;
    let last = (top..list.item_count())
        .map_while(block)
        .find(|block| block.end > page.end);
    whole(page, block(top), last, lines.height)
}

/// `first` and `last` are the blocks of text at the two ends of the page, without the space below them.
fn whole(
    page: Range<Pixels>,
    first: Option<Range<Pixels>>,
    last: Option<Range<Pixels>>,
    line: Pixels,
) -> (Range<Pixels>, [Pixels; 2]) {
    // Where the last whole line ends before `edge`. The sum of many lines is not exact.
    let before =
        |edge: Pixels, block: &Range<Pixels>| block.start + line * ((edge - block.start) / line + 0.02).floor();
    // A list, a table or a name has lines of another height, and one of them can be cut on both pages.
    let again = |block: Option<Range<Pixels>>| {
        let count = block.map_or(0., |block| (block.end - block.start) / line);
        if (count - count.round()).abs() > 0.02 {
            line
        } else {
            px(0.)
        }
    };
    let start = first.as_ref().map_or(page.start, |block| {
        let end = before(page.start, block);
        let next = if page.start - end < px(1.) { end } else { end + line };
        // There is no line in the space below a block.
        if next + px(1.) < block.end { next } else { block.end }.max(page.start)
    });
    let end = last
        .as_ref()
        .map_or(page.end, |block| before(page.end, block).max(block.start));
    if start < end {
        (start..end, [again(first), again(last)])
    } else {
        (page, [line; 2])
    }
}

impl TextBook {
    /// The chapter at the start of the page.
    pub(super) fn chapter(&self) -> Option<usize> {
        let top = self.list.logical_scroll_top().item_ix;
        self.contents().iter().rposition(|entry| entry.block <= top)
    }

    pub(super) fn contents(&self) -> &[Contents] {
        &self.book.0.contents
    }

    /// How far the keys move the text: a page back, a page forward and a line.
    fn steps(&self) -> [Pixels; 3] {
        let view = self.list.viewport_bounds();
        let Some(lines) = self.lines else {
            let page = view.size.height * 0.9;
            return [page, page, px(60.)];
        };
        let (whole, [before, after]) = whole_lines(&self.list, lines);
        let (back, forward) = (view.bottom() - lines.covered - whole.start, whole.end - view.top());
        [(back - before), (forward - after), px(0.)].map(|step| step.max(lines.height))
    }
}

impl Reader {
    /// How much of a text is read.
    pub(super) fn percent(&self) -> f64 {
        if self.reported == -1 {
            100.
        } else {
            (self.reported as f64 / TEXT_TICKS * 100.).floor()
        }
    }

    fn report(&mut self) {
        let (ticks, end) = match &self.state {
            State::Pages(book) => (
                book.index as i64 * PAGE_TICKS,
                book.shown(self.look.two_pages).end == book.pages.count(),
            ),
            State::Text(TextBook { book, list, .. }) => {
                let last = book.0.count() - 1;
                let top = list.logical_scroll_top();
                let end = shows_end(list);
                let part = list
                    .bounds_for_item(top.item_ix)
                    .map_or(0., |bounds| top.offset_in_item / bounds.size.height.max(px(1.)));
                let progress = book.0.progress(top.item_ix.min(last), part.clamp(0., 1.));
                ((progress * TEXT_TICKS).ceil() as i64, end)
            }
            _ => return,
        };
        let value = if end { -1 } else { ticks };
        if self.reported != value
            && let Some((reports, _)) = &self.reports
        {
            self.reported = value;
            let _ = reports.send((ticks, end));
        }
    }

    pub(super) fn finish(mut self) -> Option<flume::Receiver<()>> {
        self.report();
        if let Some(saving) = self.saving.take() {
            saving.detach();
        }
        self.reports.map(|(_, done)| done)
    }
}

fn fetch(client: &Client, item: &Item, dir: &Path, tx: &flume::Sender<Step>) -> Result<Option<TempPath>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let changed = entry.metadata().and_then(|meta| meta.modified()).ok();
        if changed.and_then(|time| time.elapsed().ok()) > Some(Duration::from_secs(86_400)) {
            let _ = std::fs::remove_file(entry.path()).or_else(|_| std::fs::remove_dir_all(entry.path()));
        }
    }
    let mut file = NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    let (_, _, mut data) = client.download(item).map_err(|e| e.to_string())?;
    let mut buffer = vec![0; 1 << 18];
    let mut size = 0;
    loop {
        let count = data.read(&mut buffer).map_err(|e| e.to_string())?;
        if count == 0 {
            return Ok(Some(file.into_temp_path()));
        }
        file.write_all(&buffer[..count]).map_err(|e| e.to_string())?;
        let before = size >> 20;
        size += count as u64;
        if size >> 20 > before && tx.send(Step::Loading(size >> 20)).is_err() {
            return Ok(None);
        }
    }
}

fn load_look(client: &Client, id: &str, look: &mut Look) {
    for id in ["usersettings", id] {
        let Ok(preferences) = client.display_preferences(id, PREFERENCES) else {
            continue;
        };
        for (name, value) in preferences.custom_prefs {
            let Some(value) = value else { continue };
            match name.as_str() {
                "reader_theme" => look.theme = value,
                "reader_font_size" => look.font_size = value.parse().unwrap_or(look.font_size),
                "reader_right_to_left" => look.right_to_left = value == "true",
                "reader_two_pages" => look.two_pages = value == "true",
                _ => {}
            }
        }
    }
    look.font_size = look.font_size.clamp(TEXT_SIZES.start, TEXT_SIZES.end - 1);
}

fn send_reports(client: Client, id: String, start: i64) -> Reports {
    let (reports, queue) = flume::unbounded();
    let (finished, done) = flume::bounded(1);
    std::thread::spawn(move || {
        let mut report = PlaybackReport {
            item_id: id.clone(),
            media_source_id: id,
            position_ticks: start,
            can_seek: true,
            repeat_mode: "RepeatNone".into(),
            ..Default::default()
        };
        let _ = client.report_start(&report);
        let mut unsent = false;
        let mut end = false;
        loop {
            let next = if unsent {
                queue.recv_timeout(Duration::from_secs(2))
            } else {
                queue.recv().map_err(|_| flume::RecvTimeoutError::Disconnected)
            };
            match next {
                Ok(position) => {
                    (report.position_ticks, end) = position;
                    unsent = true;
                }
                Err(flume::RecvTimeoutError::Timeout) => {
                    let _ = client.report_progress(&report);
                    unsent = false;
                }
                Err(flume::RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = client.report_stopped(&report);
        if end {
            let _ = client.set_played(&report.item_id, true);
        }
        let _ = finished.send(());
    });
    (reports, done)
}

/// Which pages of a comic are on the screen.
pub(super) fn page_label(shown: &Range<usize>, count: usize) -> String {
    if shown.len() > 1 {
        t!(
            "%{first}-%{last} of %{count}",
            first = shown.start + 1,
            last = shown.end,
            count = count
        )
    } else {
        t!("%{number} of %{count}", number = shown.end, count = count)
    }
}

/// A link that leaves the book.
fn is_outside(url: &str) -> bool {
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|start| url.starts_with(start))
}

impl Desktop {
    pub(super) fn open_reader(&mut self, item: Item, restart: bool, window: &mut Window, cx: &mut Context<Self>) {
        if restart {
            return self.start_reader(item, true, window, cx);
        }
        self.with_marks(item, window, cx, |app, item, window, cx| {
            app.start_reader(item, false, window, cx);
        });
    }

    fn start_reader(&mut self, item: Item, restart: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        self.stop_opening();
        self.close_reader(cx);
        self.tv.close_list();
        if is_tv() {
            // The second press of two was not for the book.
            self.tv_note_move();
        }
        self.stop_theme(cx);
        self.focus.focus(window, cx);
        self.steer = false;
        let ui = &self.store.get().ui;
        let look = Look {
            theme: ui.reader_theme.clone(),
            font_size: ui.reader_font_size,
            right_to_left: false,
            two_pages: false,
        };
        let start = if restart {
            0
        } else {
            item.user_data.playback_position_ticks
        };
        let (tx, rx) = flume::unbounded();
        let (server, media, mut shared, dir) =
            (client.clone(), item.clone(), look.clone(), self.cache_dir.join("books"));
        std::thread::spawn(move || {
            let opened = fetch(&server, &media, &dir, &tx).and_then(|path| {
                let Some(path) = path else { return Ok(None) };
                jfc_books::open(&path).map(|book| Some((book, path)))
            });
            let _ = match opened {
                Ok(Some((book, path))) => {
                    if let Book::Pages(pages) = &book {
                        shared.right_to_left = pages.right_to_left;
                        shared.two_pages = is_tv() && pages.are_upright();
                    }
                    load_look(&server, &media.id, &mut shared);
                    tx.send(Step::Ready(book, path, shared))
                }
                Ok(None) => return,
                Err(error) => tx.send(Step::Failed(error)),
            };
        });
        let load = cx.spawn(async move |this, cx| {
            while let Ok(step) = rx.recv_async().await {
                let _ = this.update(cx, |app, cx| {
                    let Some(reader) = &mut app.reader else { return };
                    reader.state = match step {
                        Step::Loading(size) => State::Loading(size),
                        Step::Failed(error) => State::Failed(error),
                        Step::Ready(book, path, look) => {
                            reader.saved = look.clone();
                            reader.look = look;
                            reader.reports = Some(send_reports(client.clone(), reader.item.id.clone(), start));
                            match book {
                                Book::Pages(pages) => State::Pages(PageBook {
                                    index: ((start / PAGE_TICKS).max(0) as usize).min(pages.count() - 1),
                                    pages: Arc::new(pages),
                                    drawn: HashMap::new(),
                                    zoom: 1.,
                                    is_single: false,
                                    pan: Point::default(),
                                    spare: Point::default(),
                                    drag: None,
                                    swipe: None,
                                    lines: 0.,
                                }),
                                Book::Text(text) => {
                                    let list = ListState::new(text.count(), ListAlignment::Top, px(600.));
                                    list.scroll_to(ListOffset {
                                        item_ix: text.position(start as f64 / TEXT_TICKS).0,
                                        offset_in_item: px(0.),
                                    });
                                    State::Text(TextBook {
                                        book: Arc::new((text, path)),
                                        list,
                                        images: Default::default(),
                                        contents: false,
                                        jumps: Vec::new(),
                                        lines: None,
                                    })
                                }
                            }
                        }
                    };
                    if matches!(reader.state, State::Pages(_)) {
                        app.show_reader_controls(cx);
                    }
                    cx.notify();
                });
            }
        });
        self.reader = Some(Reader {
            item,
            state: State::Loading(0),
            tv: Default::default(),
            phone: Default::default(),
            saved: look.clone(),
            look,
            saving: None,
            controls: true,
            hide: Task::ready(()),
            fullscreen: window.is_fullscreen(),
            reports: None,
            reported: start,
            _load: load,
            _focus: cx.on_focus_lost(window, |app, window, cx| app.focus.focus(window, cx)),
        });
        cx.notify();
    }

    pub(super) fn close_reader(&mut self, cx: &mut Context<Self>) {
        let Some(mut reader) = self.reader.take() else { return };
        self.tv.close_list();
        match &mut reader.state {
            State::Pages(book) => {
                for image in book.drawn.values_mut().filter_map(|page| page.image.take()) {
                    cx.drop_image(image, None);
                }
            }
            State::Text(book) => {
                for (_, image) in book.images.lock().unwrap().drain() {
                    image.remove_asset(cx);
                }
            }
            _ => {}
        }
        if let Some(done) = reader.finish() {
            self.reported = Some(done);
        }
    }

    pub(super) fn page_book(&mut self) -> Option<&mut PageBook> {
        match &mut self.reader.as_mut()?.state {
            State::Pages(book) => Some(book),
            _ => None,
        }
    }

    pub(super) fn show_reader_controls(&mut self, cx: &mut Context<Self>) {
        let Some(reader) = &mut self.reader else { return };
        if phone::is_phone() {
            // There a tap shows and hides them.
            return cx.notify();
        }
        reader.controls = true;
        if matches!(reader.state, State::Pages(_)) {
            reader.hide = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let _ = this.update(cx, |app, cx| {
                    if let Some(reader) = &mut app.reader {
                        reader.controls = false;
                        cx.notify();
                    }
                });
            });
        }
        cx.notify();
    }

    /// Saves only what this key has changed. A TV and the other devices start a comic in different ways, and the direction
    /// must not decide how many pages they show.
    fn save_look(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let Some(reader) = &mut self.reader else { return };
        let look = reader.look.clone();
        let book = reader.item.id.clone();
        let (id, value) = match key {
            "direction" => (book.clone(), ("reader_right_to_left", look.right_to_left.to_string())),
            "two" => (book.clone(), ("reader_two_pages", look.two_pages.to_string())),
            "theme" => ("usersettings".to_owned(), ("reader_theme", look.theme.clone())),
            _ => (
                "usersettings".to_owned(),
                ("reader_font_size", look.font_size.to_string()),
            ),
        };
        let previous = reader.saving.take();
        reader.saving = Some(cx.spawn(async move |this, cx| {
            if let Some(previous) = previous {
                previous.await;
            }
            let task = cx.background_spawn(async move {
                client.edit_display_preferences(&id, PREFERENCES, |custom| {
                    custom.insert(value.0.to_owned(), value.1.into());
                })
            });
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                let reader = app.reader.as_mut().filter(|reader| reader.item.id == book);
                match result {
                    Ok(()) => {
                        app.store.update(|s| {
                            s.ui.reader_theme = look.theme.clone();
                            s.ui.reader_font_size = look.font_size;
                        });
                        if let Some(reader) = reader {
                            reader.saved = look;
                        }
                    }
                    Err(error) => {
                        app.notice = error.to_string();
                        if let Some(reader) = reader {
                            reader.look = reader.saved.clone();
                            if let State::Text(book) = &reader.state {
                                book.list.remeasure();
                            }
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn jump(&mut self, block: usize, cx: &mut Context<Self>) {
        if let Some(reader) = &mut self.reader
            && let State::Text(book) = &mut reader.state
        {
            book.contents = false;
            reader.tv.close();
            book.jumps.push(book.list.logical_scroll_top());
            book.list.scroll_to(ListOffset {
                item_ix: block,
                offset_in_item: px(0.),
            });
            cx.notify();
        }
    }

    pub(super) fn reader_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reader) = &mut self.reader else { return };
        let look = &mut reader.look;
        match (&mut reader.state, key) {
            (_, "f" | "f11") => window.toggle_fullscreen(),
            (State::Text(book), "escape") if book.contents => book.contents = false,
            (_, "escape") => {
                if window.is_fullscreen() != reader.fullscreen {
                    window.toggle_fullscreen();
                }
                self.close_reader(cx);
                self.refresh(cx);
            }
            (State::Pages(book), _) => {
                let view = window.viewport_size();
                match key {
                    "left" | "right" => book.turn((key == "right") != look.right_to_left, look),
                    "space" | "pagedown" => book.advance(view.height * 0.9, look),
                    "pageup" => book.advance(-view.height * 0.9, look),
                    "down" => book.advance(px(80.), look),
                    "up" => book.advance(px(-80.), look),
                    "home" => book.index = 0,
                    "end" => book.index = book.pages.count() - 1,
                    "=" | "+" | "-" => {
                        let zoom = book.zoom * if key == "-" { 0.8 } else { 1.25 };
                        book.zoom_to(zoom, point(view.width / 2., view.height / 2.), view);
                    }
                    "direction" => {
                        look.right_to_left = !look.right_to_left;
                        self.save_look(key, cx);
                    }
                    "two" => {
                        look.two_pages = !look.two_pages;
                        self.save_look(key, cx);
                    }
                    _ => return,
                }
            }
            (State::Text(book), _) => {
                let [back, forward, line] = book.steps();
                match key {
                    "space" | "pagedown" | "right" => book.list.scroll_by(forward),
                    "pageup" | "left" => book.list.scroll_by(-back),
                    "down" => book.list.scroll_by(line),
                    "up" => book.list.scroll_by(-line),
                    "home" => book.list.scroll_to(ListOffset::default()),
                    "end" => book.list.scroll_to_end(),
                    "contents" => book.contents = !book.contents,
                    "backspace" => {
                        if let Some(place) = book.jumps.pop() {
                            book.list.scroll_to(place);
                        }
                    }
                    "=" | "+" | "-" => {
                        let size = if key == "-" {
                            look.font_size - 2
                        } else {
                            look.font_size + 2
                        };
                        if TEXT_SIZES.contains(&size) {
                            look.font_size = size;
                            book.list.remeasure();
                            self.save_look(key, cx);
                        }
                    }
                    "theme" => {
                        look.theme = match look.theme.as_str() {
                            "Dark" => "Sepia",
                            "Sepia" => "Light",
                            _ => "Dark",
                        }
                        .into();
                        self.save_look(key, cx);
                    }
                    _ => return,
                }
            }
            _ => return,
        }
        cx.notify();
    }

    fn draw_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reader) = &mut self.reader else { return };
        let State::Pages(book) = &mut reader.state else { return };
        let shown = book.shown(reader.look.two_pages);
        let near = shown.start.saturating_sub(shown.len())..(shown.end + shown.len()).min(book.pages.count());
        let view = window.viewport_size().map(f32::from);
        let scale = window.scale_factor();
        book.drawn.retain(|index, page| {
            let keep = near.contains(index);
            if !keep && let Some(image) = page.image.take() {
                cx.drop_image(image, Some(window));
            }
            keep
        });
        for index in near {
            let zoom = if shown.contains(&index) { book.zoom } else { 1. };
            let wanted = size(view.width / shown.len() as f32, view.height)
                .map(|side| (side * scale * zoom).round().clamp(1., SHARPEST));
            let page = book.drawn.entry(index).or_default();
            let first = page.size.width == 0.;
            let sharp = [wanted.width / page.size.width, wanted.height / page.size.height]
                .iter()
                .all(|ratio| (0.8..1.25).contains(ratio));
            if page.task.is_some() || sharp || (!first && page.image.is_none()) {
                continue;
            }
            page.size = wanted;
            let pages = book.pages.clone();
            page.task = Some(cx.spawn_in(window, async move |this, cx| {
                if !first {
                    cx.background_executor().timer(Duration::from_millis(150)).await;
                }
                let task = cx.background_spawn(async move {
                    let page = pages.page(index, wanted.width as u32, wanted.height as u32)?;
                    let pixels = ::image::RgbaImage::from_raw(page.width, page.height, page.bgra)?;
                    Some(Arc::new(RenderImage::new([::image::Frame::new(pixels)])))
                });
                let image = task.await;
                let _ = this.update_in(cx, |app, window, cx| {
                    if let Some(page) = app.page_book().and_then(|book| book.drawn.get_mut(&index)) {
                        page.task = None;
                        if let Some(old) = std::mem::replace(&mut page.image, image) {
                            cx.drop_image(old, Some(window));
                        }
                        cx.notify();
                    }
                });
            }));
        }
    }

    fn reader_control(key: &'static str, icon: IconName, label: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(key)
            .size_10()
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|d| d.bg(rgba(0x80808050)))
            .child(Icon::new(icon).size_5())
            .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
            .on_click(cx.listener(move |app, _, window, cx| {
                cx.stop_propagation();
                app.reader_key(key, window, cx);
                app.show_reader_controls(cx);
            }))
    }

    pub(super) fn page_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        self.draw_pages(window, cx);
        let reader = self.reader.as_mut()?;
        let State::Pages(book) = &mut reader.state else {
            return None;
        };
        let look = &reader.look;
        let shown = book.shown(look.two_pages);
        let view = window.viewport_size();
        let room = size(view.width / shown.len() as f32, view.height);
        let mut total = size(px(0.), px(0.));
        let mut spread = div()
            .flex_shrink_0()
            .relative()
            .flex()
            .items_center()
            .when(look.right_to_left, |d| d.flex_row_reverse());
        for index in shown.clone() {
            let page = book.drawn.get(&index);
            let image = page.and_then(|page| page.image.clone());
            let sides = image.as_ref().map_or(room, |image| {
                let sides = image.size(0).map(|side| side.0 as f32);
                let fit = (f32::from(room.width) / sides.width).min(f32::from(room.height) / sides.height);
                sides.map(|side| px(side * fit * book.zoom))
            });
            total.width += sides.width;
            total.height = total.height.max(sides.height);
            let failed = page.is_some_and(|page| page.task.is_none() && page.image.is_none());
            spread = spread.child(
                div()
                    .flex_shrink_0()
                    .w(sides.width)
                    .h(sides.height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(image.map(|image| img(image).size_full()))
                    .when(failed, |d| d.child(t!("Could not show this page"))),
            );
        }
        book.spare = point(
            ((total.width - view.width) / 2.).max(px(0.)),
            ((total.height - view.height) / 2.).max(px(0.)),
        );
        book.pan.x = book.pan.x.clamp(-book.spare.x, book.spare.x);
        book.pan.y = book.pan.y.clamp(-book.spare.y, book.spare.y);
        let count = book.pages.count();
        let stage = div()
            .id("reader-pages")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .bg(black())
            .text_color(white())
            .on_click(cx.listener(|app, event: &ClickEvent, window, cx| {
                if phone::is_phone() {
                    return app.phone_tap_book(event, window, cx);
                }
                if event.click_count() == 2
                    && let Some(book) = app.page_book()
                {
                    let zoom = if book.zoom > 1. { 1. } else { 2. };
                    book.zoom_to(zoom, event.position(), window.viewport_size());
                }
                app.show_reader_controls(cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, event: &MouseDownEvent, _, _| {
                    if let Some(book) = app.page_book() {
                        book.drag = Some(event.position);
                    }
                }),
            )
            .on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, _, cx| {
                if let Some(book) = app.page_book() {
                    book.drag = book.drag.filter(|_| event.pressed_button == Some(MouseButton::Left));
                    if let Some(from) = &mut book.drag {
                        book.pan += event.position - *from;
                        *from = event.position;
                    }
                }
                app.show_reader_controls(cx);
            }))
            .on_scroll(cx.listener(|app, event: &ScrollEvent, window, cx| {
                if phone::is_phone() && event.touch_phase == TouchPhase::Ended {
                    // The next tap would only end the way that is left.
                    window.stop_touch_momentum();
                }
                let Some(reader) = &mut app.reader else { return };
                let State::Pages(book) = &mut reader.state else { return };
                let look = &reader.look;
                match event.delta {
                    ScrollDelta::Lines(delta) if event.modifiers.control => {
                        let zoom = book.zoom * 1.08_f32.powf(delta.y.clamp(-3., 3.));
                        book.zoom_to(zoom, event.position, window.viewport_size());
                    }
                    ScrollDelta::Lines(delta) => {
                        book.lines += delta.y;
                        if book.lines.abs() >= 1. {
                            book.advance(px(-40. * book.lines), look);
                            book.lines = 0.;
                        }
                    }
                    ScrollDelta::Pixels(delta) if book.zoom > 1. => book.pan += delta,
                    ScrollDelta::Pixels(delta) => {
                        if event.touch_phase == TouchPhase::Started {
                            book.swipe = Some(Point::default());
                        }
                        if let Some(moved) = &mut book.swipe {
                            *moved += delta;
                            let sideways = moved.x.abs() > moved.y.abs();
                            let far = if sideways { moved.x } else { moved.y };
                            if far.abs() > px(60.) {
                                book.swipe = None;
                                book.turn((far < px(0.)) != (sideways && look.right_to_left), look);
                            }
                        }
                    }
                }
                cx.notify();
            }))
            .on_pinch(cx.listener(|app, event: &PinchEvent, window, cx| {
                if let Some(book) = app.page_book() {
                    let zoom = book.zoom * (1. + event.delta);
                    book.zoom_to(zoom, event.position, window.viewport_size());
                    cx.notify();
                }
            }))
            .child(spread.left(book.pan.x).top(book.pan.y));
        if !reader.controls || is_tv() || phone::is_phone() {
            return Some(stage);
        }
        let label = page_label(&shown, count);
        let bar = div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .flex()
            .items_center()
            .gap_3()
            .p_3()
            .map(clear_top)
            .bg(rgba(0x090b10cc))
            .child(Self::reader_control("escape", IconName::ArrowLeft, t!("Back"), cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_lg()
                    .child(reader.item.name.clone()),
            )
            .child(label)
            .when(count > 1, |d| {
                d.child(
                    Self::reader_control("direction", IconName::ArrowLeftRight, t!("Right to left"), cx)
                        .when(look.right_to_left, |d| d.bg(rgba(0xffffff30))),
                )
                .child(
                    Self::reader_control("two", IconName::Columns2, t!("Two pages"), cx)
                        .when(look.two_pages, |d| d.bg(rgba(0xffffff30))),
                )
            })
            .children(Self::fullscreen_control(window, cx));
        let labels = if look.right_to_left {
            [t!("Next"), t!("Previous")]
        } else {
            [t!("Previous"), t!("Next")]
        };
        Some(stage.child(bar).when(count > 1, |d| {
            d.child(
                Self::reader_control("left", IconName::ChevronLeft, labels[0], cx)
                    .absolute()
                    .left_3()
                    .bg(rgba(0x090b10cc)),
            )
            .child(
                Self::reader_control("right", IconName::ChevronRight, labels[1], cx)
                    .absolute()
                    .right_3()
                    .bg(rgba(0x090b10cc)),
            )
        }))
    }

    fn fullscreen_control(window: &Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (icon, label) = if window.is_fullscreen() {
            (IconName::Minimize, t!("Exit fullscreen"))
        } else {
            (IconName::Maximize, t!("Fullscreen"))
        };
        (!cfg!(mobile)).then(|| Self::reader_control("f11", icon, label, cx))
    }

    pub(super) fn text_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let reader = self.reader.as_ref()?;
        let State::Text(book) = &reader.state else {
            return None;
        };
        let (paper, ink, link) = match reader.look.theme.as_str() {
            "Sepia" => (rgb(0xf4ecd8), rgb(0x3b2f20), rgb(0x005a9e)),
            "Light" => (rgb(0xffffff), rgb(0x1a1a1a), rgb(0x005a9e)),
            _ => (rgb(0x101010), rgb(0xd8d8d8), rgb(0x6cb8ff)),
        };
        let ink = Hsla::from(ink);
        let style = TextViewStyle::default()
            .with_foreground(ink)
            .with_muted_foreground(ink.opacity(0.75))
            .with_link(link.into())
            .with_border(ink.opacity(0.25))
            .with_code_background(ink.opacity(0.08))
            .with_table(StyleRefinement::default().bg(paper))
            .with_table_cell(table_cell())
            .with_blockquote_style(StyleRefinement::default().border_l(px(0.)))
            .with_dark(!matches!(reader.look.theme.as_str(), "Sepia" | "Light"));
        let style = if is_tv() {
            tv::with_names(style, reader.look.font_size)
        } else if phone::is_phone() {
            phone::with_names(style, reader.look.font_size)
        } else {
            style
        };
        let app = cx.weak_entity();
        let (open, images) = (book.book.clone(), book.images.clone());
        let page = list(book.list.clone(), move |index, _, _| {
            let (app, images) = (app.clone(), images.clone());
            let (resources, links) = (open.clone(), open.clone());
            let text = TextView::html(("reader-block", index), open.0.block(index).to_owned())
                .style(style.clone())
                .image_source(move |uri| {
                    let mut images = images.lock().unwrap();
                    let image = images.entry(uri.to_string()).or_insert_with(|| {
                        let bytes = resources.0.resource(uri.as_ref()).unwrap_or_default();
                        if bytes.starts_with(b"GIF8") {
                            Arc::new(Image::from_bytes(ImageFormat::Gif, bytes))
                        } else if uri.to_ascii_lowercase().ends_with(".svg") {
                            Arc::new(Image::from_bytes(ImageFormat::Svg, bytes))
                        } else {
                            art_image(bytes).unwrap_or_else(|| Arc::new(Image::empty()))
                        }
                    });
                    image.clone().into()
                })
                .link(|link, _| (has_browser() || !is_outside(&link.url)).then(|| link.clone()))
                .on_link_click(move |url, _, _, cx| {
                    let _ = app.update(cx, |app, _| app.phone_note_link());
                    if is_outside(url) {
                        let _ = app.update(cx, |app, cx| app.open_link(url, cx));
                    } else if let Some(block) = links.0.link(url) {
                        let _ = app.update(cx, |app, cx| app.jump(block, cx));
                    }
                });
            div()
                .w_full()
                .flex()
                .justify_center()
                .px_5()
                .pb_4()
                .when(index == 0 && !is_tv() && !phone::is_phone(), |d| d.pt_8())
                .child(div().w_full().max_w(rems(44.)).child(text))
                .into_any_element()
        })
        .size_full();
        if is_tv() {
            return Some(self.tv_text_stage(page, paper.into(), ink, window));
        }
        if phone::is_phone() {
            return Some(self.phone_text_stage(page, paper.into(), ink, window, cx));
        }
        let text = &book.book.0;
        let percent = reader.percent();
        let contents = book.contents.then(|| {
            let current = book.chapter();
            div()
                .id("reader-contents")
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .w(rems(22.))
                .max_w_full()
                .p_2()
                .overflow_y_scroll()
                .occlude()
                .bg(paper)
                .border_r_1()
                .border_color(ink.opacity(0.25))
                .children(text.contents.iter().enumerate().map(|(i, entry)| {
                    let block = entry.block;
                    div()
                        .id(("reader-chapter", i))
                        .py_2()
                        .pr_3()
                        .pl(rems(0.75 + entry.depth.min(5) as f32))
                        .rounded_md()
                        .cursor_pointer()
                        .when(current == Some(i), |d| d.bg(ink.opacity(0.12)))
                        .hover(|d| d.bg(ink.opacity(0.08)))
                        .child(entry.label.clone())
                        .on_click(cx.listener(move |app, _, _, cx| app.jump(block, cx)))
                }))
        });
        let bar = div()
            .flex()
            .items_center()
            .gap_3()
            .p_3()
            .map(clear_top)
            .border_b_1()
            .border_color(ink.opacity(0.15))
            .child(Self::reader_control("escape", IconName::ArrowLeft, t!("Back"), cx))
            .when(!text.contents.is_empty(), |d| {
                d.child(Self::reader_control(
                    "contents",
                    IconName::TableOfContents,
                    t!("Contents"),
                    cx,
                ))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_lg()
                    .child(reader.item.name.clone()),
            )
            .when(!book.jumps.is_empty(), |d| {
                d.child(Self::reader_control(
                    "backspace",
                    IconName::Undo2,
                    t!("Back to where you were"),
                    cx,
                ))
            })
            .child(super::percent(percent))
            .child(Self::reader_control("-", IconName::AArrowDown, t!("Smaller text"), cx))
            .child(Self::reader_control("+", IconName::AArrowUp, t!("Larger text"), cx))
            .child(Self::reader_control("theme", IconName::Palette, t!("Page color"), cx))
            .children(Self::fullscreen_control(window, cx));
        let font_size = rems(f32::from(reader.look.font_size) / 16.);
        Some(
            div()
                .id("reader-text")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .bg(paper)
                .text_color(ink)
                .child(bar)
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(
                            div()
                                .size_full()
                                .text_size(font_size)
                                .line_height(relative(1.6))
                                .child(page),
                        )
                        .children(contents),
                ),
        )
    }

    pub(super) fn reader_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let reader = self.reader.as_mut()?;
        reader.report();
        if phone::is_phone() {
            return self.phone_reader(window, cx);
        }
        let message = match &reader.state {
            State::Loading(0) => Some(t!("Loading book").to_owned()),
            State::Loading(size) => Some(t!("Loading book, %{size} MB", size = size)),
            State::Failed(error) => Some(error.clone()),
            _ => None,
        };
        let stage = if let Some(message) = message {
            div()
                .id("reader-message")
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(look::page(0x101010))
                .text_color(ink(0xffffff))
                .child(message)
                .when(!is_tv(), |d| {
                    let back = Self::reader_control("escape", IconName::ArrowLeft, t!("Back"), cx);
                    d.child(back.absolute().top_3().left_3())
                })
        } else if let Some(stage) = self.page_stage(window, cx) {
            stage
        } else {
            self.text_stage(window, cx)?
        };
        let view = div().absolute().inset_0().occlude().flex().flex_col().child(stage);
        if is_tv() {
            return Some(view.child(self.tv_reader(window, cx)).into_any_element());
        }
        Some(
            view.children(self.media_bar(cx))
                .when(!self.notice.is_empty(), |d| {
                    d.child(
                        div()
                            .id("reader-notice")
                            .px_5()
                            .py_2()
                            .bg(panel(0x202124))
                            .child(self.notice.clone())
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.notice.clear();
                                cx.notify();
                            })),
                    )
                })
                .into_any_element(),
        )
    }
}

/// The space that a cell has anyway. gpui-base only counts it right for the width of a column if it is named. Otherwise it
/// takes 12 pixels at any size of the interface, and a larger one breaks short words.
fn table_cell() -> StyleRefinement {
    StyleRefinement::default().px_3()
}

#[cfg(test)]
mod tests {
    use super::{Drawn, FAR, HashMap, Look, PageBook, Point, RenderImage, point, px, rems, size, table_cell, whole};
    use jfc_books::Book;
    use std::sync::Arc;

    #[test]
    fn the_space_of_a_cell_grows_with_the_interface() {
        let (space, padding) = (Some(rems(0.75).into()), table_cell().padding);
        assert_eq!((padding.left, padding.right), (space, space));
    }

    /// A comic with pages that are twice as high as wide.
    fn comic(count: usize) -> PageBook {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book");
        let names: String = (3..count + 3).map(|page| format!("{page} 0 R ")).collect();
        let page = |page| format!("{page} 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 100 200]>> endobj\n");
        let pages: String = (3..count + 3).map(page).collect();
        let pdf = format!(
            "%PDF-1.4\n1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj\n\
            2 0 obj <</Type/Pages/Kids[{names}]/Count {count}>> endobj\n{pages}trailer <</Root 1 0 R>>"
        );
        std::fs::write(&path, pdf).unwrap();
        let Ok(Book::Pages(pages)) = jfc_books::open(&path) else {
            panic!("not a PDF")
        };
        let picture = ::image::Frame::new(::image::RgbaImage::new(90, 180));
        let page = |index| {
            let image = Some(Arc::new(RenderImage::new([picture.clone()])));
            let size = size(90., 180.);
            (
                index,
                Drawn {
                    size,
                    image,
                    task: None,
                },
            )
        };
        PageBook {
            pages: Arc::new(pages),
            index: 0,
            drawn: (0..count).map(page).collect::<HashMap<_, _>>(),
            zoom: 1.,
            is_single: false,
            pan: Point::default(),
            spare: Point::default(),
            drag: None,
            swipe: None,
            lines: 0.,
        }
    }

    #[test]
    fn a_remote_goes_through_a_larger_page_and_on_to_the_next_one() {
        let mut book = comic(6);
        let look = |right_to_left| Look {
            theme: String::new(),
            font_size: 18,
            right_to_left,
            two_pages: true,
        };
        let (look, other_way) = (look(false), look(true));
        assert_eq!((book.count(), book.shown(true)), (6, 0..1));
        book.turn(true, &look);
        book.turn(true, &look);
        assert_eq!(book.shown(true), 3..5);

        // One of the two pages is almost as wide as the screen, and it starts at its top.
        let view = size(px(1800.), px(900.));
        book.move_larger("enter", &look, view);
        assert_eq!((book.shown(true), book.pan), (3..4, point(FAR, FAR)));
        assert!((book.zoom - 3.36).abs() < 0.001, "{}", book.zoom);
        (book.spare.y, book.pan.y) = (px(1062.), px(1062.));
        for y in [762., 462., 162., -138., -438., -738., -1038.] {
            book.move_larger("down", &look, view);
            assert_eq!((book.index, book.pan.y), (3, px(y)));
        }
        book.pan.y = px(-1062.);
        book.move_larger("down", &look, view);
        assert_eq!((book.shown(true), book.pan.y), (4..5, FAR));
        book.pan.y = px(1062.);
        book.move_larger("up", &look, view);
        assert_eq!((book.index, book.pan.y), (3, -FAR));

        // Nothing is beside the screen, so the keys turn the pages. A wider page moves.
        book.move_larger("right", &look, view);
        assert_eq!(book.index, 4);
        book.move_larger("right", &other_way, view);
        assert_eq!(book.index, 3);
        (book.spare.x, book.pan.x) = (px(500.), px(0.));
        book.move_larger("right", &look, view);
        assert_eq!((book.index, book.pan.x), (3, px(-600.)));

        book.move_larger("enter", &look, view);
        assert!((book.zoom - 6.72).abs() < 0.001);
        book.move_larger("enter", &look, view);
        assert_eq!(book.zoom, 8.);
        book.move_larger("enter", &look, view);
        assert_eq!((book.zoom, book.pan, book.shown(true)), (1., Point::default(), 3..5));
        book.move_larger("enter", &look, view);
        book.move_larger("escape", &look, view);
        assert_eq!((book.is_larger(), book.shown(true)), (false, 3..5));
    }

    #[test]
    fn a_page_of_text_starts_and_ends_with_a_whole_line() {
        let page = |first: (f32, f32), last: (f32, f32)| {
            let block = |(top, bottom): (f32, f32)| Some(px(top)..px(bottom));
            let (whole, again) = whole(px(80.)..px(1000.), block(first), block(last), px(60.));
            [whole.start, whole.end, again[0], again[1]].map(f32::from)
        };
        // Both blocks have whole lines, and one of them is cut at each end.
        assert_eq!(page((20., 320.), (900., 1200.)), [80., 960., 0., 0.]);
        assert_eq!(page((0., 300.), (910., 1210.)), [120., 970., 0., 0.]);
        assert_eq!(page((79.99, 379.99), (940.01, 1240.01)), [80., 1000.01, 0., 0.]);
        // The first line of the last block does not fit, and only the space below the first one is on the page.
        assert_eq!(page((-250., 50.), (960., 1200.)), [80., 960., 0., 0.]);
        assert_eq!(page((-200., 100.), (960., 1200.)), [100., 960., 0., 0.]);
        // Lines of another height come again on the next page.
        assert_eq!(page((10., 90.), (900., 1210.)), [90., 960., 60., 60.]);
        // Without a cut block the whole page is there, and with a line that is larger than the page too.
        let page = px(80.)..px(1000.);
        assert_eq!(whole(page.clone(), None, None, px(60.)), (page.clone(), [px(0.); 2]));
        let large = Some(px(80.)..px(2080.));
        assert_eq!(
            whole(page.clone(), large.clone(), large, px(1000.)),
            (page, [px(1000.); 2])
        );
    }
}
