use super::*;
use gpui_kit::{
    assets::IconName,
    base::text::{TextView, TextViewStyle},
    component::{Icon, tooltip::Tooltip},
};
use jfc_books::{Book, Pages, Text};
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

type Reports = (flume::Sender<(i64, bool)>, flume::Receiver<()>);

#[derive(Clone)]
struct Look {
    theme: String,
    font_size: u16,
    right_to_left: bool,
    two_pages: bool,
}

enum Step {
    Loading(u64),
    Ready(Book, TempPath, Look),
    Failed(String),
}

enum State {
    Loading(u64),
    Failed(String),
    Pages(PageBook),
    Text(TextBook),
}

struct PageBook {
    pages: Arc<Pages>,
    index: usize,
    drawn: HashMap<usize, Drawn>,
    zoom: f32,
    pan: Point<Pixels>,
    spare: Point<Pixels>,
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

struct TextBook {
    book: Arc<(Box<Text>, TempPath)>,
    list: ListState,
    images: Arc<Mutex<HashMap<String, Arc<Image>>>>,
    contents: bool,
    jumps: Vec<ListOffset>,
}

pub(super) struct Reader {
    pub(super) item: Item,
    state: State,
    look: Look,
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
    fn shown(&self, two_pages: bool) -> Range<usize> {
        if two_pages && self.index > 0 {
            let first = (self.index - 1) / 2 * 2 + 1;
            first..(first + 2).min(self.pages.count())
        } else {
            self.index..self.index + 1
        }
    }

    fn zoom_to(&mut self, zoom: f32, at: Point<Pixels>, view: Size<Pixels>) {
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
}

impl Reader {
    fn report(&mut self) {
        let (ticks, end) = match &self.state {
            State::Pages(book) => (
                book.index as i64 * PAGE_TICKS,
                book.shown(self.look.two_pages).end == book.pages.count(),
            ),
            State::Text(TextBook { book, list, .. }) => {
                let last = book.0.count() - 1;
                let top = list.logical_scroll_top();
                let end = list
                    .bounds_for_item(last)
                    .is_some_and(|bounds| bounds.bottom() <= list.viewport_bounds().bottom() + px(1.));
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

/// A link that leaves the book.
fn is_outside(url: &str) -> bool {
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|start| url.starts_with(start))
}

impl Desktop {
    pub(super) fn open_reader(&mut self, item: Item, restart: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        self.close_reader(cx);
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

    fn page_book(&mut self) -> Option<&mut PageBook> {
        match &mut self.reader.as_mut()?.state {
            State::Pages(book) => Some(book),
            _ => None,
        }
    }

    pub(super) fn show_reader_controls(&mut self, cx: &mut Context<Self>) {
        let Some(reader) = &mut self.reader else { return };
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

    fn save_look(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let Some(reader) = &mut self.reader else { return };
        let look = reader.look.clone();
        let book = reader.item.id.clone();
        let (id, values) = if matches!(reader.state, State::Text(_)) {
            let values = [
                ("reader_theme", look.theme.clone()),
                ("reader_font_size", look.font_size.to_string()),
            ];
            ("usersettings".to_owned(), values)
        } else {
            let values = [
                ("reader_right_to_left", look.right_to_left.to_string()),
                ("reader_two_pages", look.two_pages.to_string()),
            ];
            (book.clone(), values)
        };
        let previous = reader.saving.take();
        reader.saving = Some(cx.spawn(async move |this, cx| {
            if let Some(previous) = previous {
                previous.await;
            }
            let task = cx.background_spawn(async move {
                client.edit_display_preferences(&id, PREFERENCES, |custom| {
                    custom.extend(values.map(|(name, value)| (name.to_owned(), value.into())));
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

    fn jump(&mut self, block: usize, cx: &mut Context<Self>) {
        if let Some(reader) = &mut self.reader
            && let State::Text(book) = &mut reader.state
        {
            book.contents = false;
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
                        self.save_look(cx);
                    }
                    "two" => {
                        look.two_pages = !look.two_pages;
                        self.save_look(cx);
                    }
                    _ => return,
                }
            }
            (State::Text(book), _) => {
                let view = book.list.viewport_bounds().size.height;
                match key {
                    "space" | "pagedown" | "right" => book.list.scroll_by(view * 0.9),
                    "pageup" | "left" => book.list.scroll_by(-view * 0.9),
                    "down" => book.list.scroll_by(px(60.)),
                    "up" => book.list.scroll_by(px(-60.)),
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
                            self.save_look(cx);
                        }
                    }
                    "theme" => {
                        look.theme = match look.theme.as_str() {
                            "Dark" => "Sepia",
                            "Sepia" => "Light",
                            _ => "Dark",
                        }
                        .into();
                        self.save_look(cx);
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

    fn page_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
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
        if !reader.controls {
            return Some(stage);
        }
        let label = if shown.len() > 1 {
            t!(
                "%{first}-%{last} of %{count}",
                first = shown.start + 1,
                last = shown.end,
                count = count
            )
        } else {
            t!("%{number} of %{count}", number = shown.end, count = count)
        };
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

    fn text_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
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
            .with_blockquote_style(StyleRefinement::default().border_l(px(0.)))
            .with_dark(!matches!(reader.look.theme.as_str(), "Sepia" | "Light"));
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
                .when(index == 0, |d| d.pt_8())
                .child(div().w_full().max_w(rems(44.)).child(text))
                .into_any_element()
        })
        .size_full();
        let text = &book.book.0;
        let percent = if reader.reported == -1 {
            100.
        } else {
            (reader.reported as f64 / TEXT_TICKS * 100.).floor()
        };
        let contents = book.contents.then(|| {
            let top = book.list.logical_scroll_top().item_ix;
            let current = text.contents.iter().rposition(|entry| entry.block <= top);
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
                .bg(rgb(0x101010))
                .text_color(white())
                .child(message)
                .child(
                    Self::reader_control("escape", IconName::ArrowLeft, t!("Back"), cx)
                        .absolute()
                        .top_3()
                        .left_3(),
                )
        } else if let Some(stage) = self.page_stage(window, cx) {
            stage
        } else {
            self.text_stage(window, cx)?
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .flex_col()
                .child(stage)
                .children(self.media_bar(cx))
                .when(!self.notice.is_empty(), |d| {
                    d.child(
                        div()
                            .id("reader-notice")
                            .px_5()
                            .py_2()
                            .bg(rgb(0x202124))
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
