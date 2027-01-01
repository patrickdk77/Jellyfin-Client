//! Shows on the open page what has changed on the server: titles that come and go, and what was watched elsewhere.
use super::*;
use jfc_core::api::{LibraryChange, Result, SocketEvent};
use std::{sync::atomic::Ordering, time::SystemTime};

/// From the last message of the server to the refresh.
const WAIT: Duration = Duration::from_secs(2);
/// From one refresh to the next. A scan sends messages for as long as it runs.
const APART: Duration = Duration::from_secs(10);
/// From one answer with an error to the next try. After that the page waits for a message.
pub(super) const AGAIN: [Duration; 3] = [
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(60),
];
/// A first connection later than this can have missed what came after the page. A slow server needs a while for the
/// connection too, and to load Home twice at every start is worse for it than a change that shows a little later.
const LATE: Duration = Duration::from_secs(30);
/// The time without a tick that says that the computer was asleep. Only the clock on the wall runs then.
const ASLEEP: Duration = Duration::from_secs(30);
/// How long the message about a video that was played here can take. The page waits for the server as long.
const OWN: Duration = REPORT_WAIT;

/// A row that nobody has moved for so long stands still.
const STILL: Duration = Duration::from_millis(200);
/// How long new rows wait for a finger that rests on the screen.
const HELD: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Live {
    /// When the page is asked for again.
    due: Option<Instant>,
    /// The first message that is not on the page yet.
    first: Option<Instant>,
    refreshed: Option<Instant>,
    loaded: Option<Instant>,
    /// How many answers in a row had an error.
    failed: usize,
    /// The message about rows that the server did not send.
    missing: Option<String>,
    /// Marks with their time. An answer that was on its way can have older ones.
    marks: HashMap<String, (Instant, UserData)>,
    /// When the titles of the open playlist were changed here, or when the server has taken that.
    edited: Option<Instant>,
    was_connected: bool,
    /// Another app is on the screen of the phone or the TV.
    pub(super) is_away: bool,
    tick: Option<SystemTime>,
    /// The video that was closed here. The page was loaded after that, so the message about it brings nothing new.
    watched: Option<(String, Instant)>,
    /// The rows of the last frame as in `Content::names`, for every child of the page from the first heading on.
    pub(super) drawn: Vec<Option<(String, usize)>>,
    /// The row that stays where it is in the next frame, and the lower end of its heading.
    pub(super) anchor: Option<((String, usize), Pixels)>,
    /// When something was scrolled the last time, and whether a finger is still on it.
    scrolled: Option<(Instant, bool)>,
}

impl Live {
    /// Another user has signed in.
    pub(super) fn sign_in(&mut self) {
        *self = Self {
            is_away: self.is_away,
            ..Default::default()
        };
    }

    /// Notes a scroll. After a finger has left the screen the row goes on for a while, and a wheel has no finger.
    fn scroll(&mut self, phase: TouchPhase, now: Instant) {
        let was_down = self.scrolled.is_some_and(|(_, is_down)| is_down);
        let is_down = match phase {
            TouchPhase::Started => true,
            TouchPhase::Moved => was_down,
            TouchPhase::Ended | TouchPhase::Cancelled => false,
        };
        self.scrolled = Some((now, is_down));
    }

    /// Whether the user moves the page or a row. A finger that rests holds it, but not forever.
    fn is_moving(&self, now: Instant) -> bool {
        self.scrolled
            .is_some_and(|(at, is_down)| now - at < if is_down { HELD } else { STILL })
    }

    /// The page is loaded anyway.
    pub(super) fn load(&mut self) {
        self.ask(None);
        self.loaded = Some(Instant::now());
        self.marks.clear();
    }

    /// Asks for the page at this time, whatever has come before.
    fn ask(&mut self, due: Option<Instant>) {
        (self.due, self.first, self.failed) = (due, None, 0);
    }

    /// A message has come. The next ones can move the refresh, but not forever.
    pub(super) fn message(&mut self, now: Instant) {
        let first = *self.first.get_or_insert(now);
        self.due = Some((now + WAIT).min(first + APART));
        self.failed = 0;
    }

    /// Whether the server has said what changes.
    pub(super) fn has_connected(&self) -> bool {
        self.was_connected
    }

    fn start(&mut self, now: Instant) {
        (self.due, self.first, self.refreshed) = (None, None, Some(now));
        self.marks.clear();
    }

    /// The connection is closed for another one at once, so no message is missing.
    pub(super) fn reconnect(&mut self) {
        self.was_connected = false;
    }

    /// There is a connection, and this says whether messages can be missing.
    fn connect(&mut self, now: Instant) -> bool {
        let is_late = self.loaded.is_some_and(|at| now - at > LATE);
        std::mem::replace(&mut self.was_connected, true) || is_late
    }

    /// A message that came meanwhile has set its own time.
    pub(super) fn fail(&mut self, now: Instant) {
        if self.due.is_none() {
            self.due = AGAIN.get(self.failed).map(|wait| now + *wait);
            self.failed += 1;
        }
    }

    pub(super) fn watched(&mut self, id: Option<String>) {
        self.watched = id.map(|id| (id, Instant::now()));
    }

    /// Puts newer marks on the titles of an answer that was asked for at this time.
    pub(super) fn keep_marks<'a>(&self, titles: impl IntoIterator<Item = &'a mut Item>, asked: Instant) {
        for item in titles {
            if let Some((_, marks)) = self.marks.get(&item.id).filter(|(at, _)| *at >= asked) {
                item.user_data = marks.clone();
            }
        }
    }

    /// Notes a change of the open playlist: when the page shows it, and when the server has answered.
    pub(super) fn edit(&mut self, now: Instant) {
        self.edited = Some(now);
    }

    /// An answer that was asked for before the last change of a playlist can have the order from before that. The page
    /// keeps its titles then, and asks again at once.
    pub(super) fn keep_edited(&mut self, content: &mut Content, shown: &Content, asked: Instant) {
        if self.edited.is_none_or(|at| at < asked) {
            return;
        }
        if !shown.rows.is_empty() {
            content.rows.clone_from(&shown.rows);
        }
        (self.due, self.refreshed) = (Some(Instant::now()), None);
    }

    fn is_due(&self, now: Instant) -> bool {
        self.due.is_some_and(|due| due <= now) && self.refreshed.is_none_or(|last| now - last >= APART)
    }

    /// Asks for a page that shows what the server does at the moment, which it sends no message about: soon after the page
    /// was loaded, because an order needs a moment, and from then on again and again.
    fn grow_old(&mut self, now: Instant) {
        let last = self.refreshed.max(self.loaded);
        let age = if self.loaded > self.refreshed { WAIT } else { APART };
        if self.due.is_none() && last.is_some_and(|last| now - last >= age) {
            (self.due, self.refreshed) = (Some(now), None);
        }
    }

    fn is_own(&mut self, marks: &[UserData]) -> bool {
        // The server sends the title and the one above it.
        let is_it = |(id, at): &mut (String, Instant)| {
            at.elapsed() < OWN && marks.len() < 3 && marks.iter().any(|mark| mark.item_id == *id)
        };
        self.watched.take_if(is_it).is_some()
    }

    /// Whether the computer was asleep since the last tick. Behind another app that does not count, because the app
    /// connects again when it comes back. Two new connections at once are one too many for the server: it can send the
    /// messages to the one that closes.
    fn slept(&mut self, now: SystemTime) -> bool {
        let last = self.tick.replace(now).filter(|_| !self.is_away);
        last.is_some_and(|last| now.duration_since(last).is_ok_and(|gap| gap > ASLEEP))
    }

    #[cfg(any(mobile, test))]
    fn leave(&mut self, is_away: bool) {
        (self.is_away, self.tick) = (is_away, None);
    }
}

/// Finds the place of every row again by its name. The first rows of a page have none yet, and the page knows by that
/// where they start.
fn follow<T: Default>(old: Vec<(String, usize)>, places: Vec<T>, new: &[(String, usize)]) -> Vec<T> {
    if old.is_empty() {
        return places;
    }
    let mut places: HashMap<_, _> = old.into_iter().zip(places).collect();
    new.iter().map(|name| places.remove(name).unwrap_or_default()).collect()
}

/// Whether titles that come or go can be on the page.
fn shows_titles(page: &Page, item: Option<&Item>, change: &LibraryChange) -> bool {
    if change.items_added.is_empty() && change.items_removed.is_empty() {
        return false;
    }
    match page {
        Page::Home | Page::Libraries | Page::Favorites | Page::Playlists => true,
        Page::Search(term) => !term.is_empty(),
        Page::Library(id, ..) => {
            let folders = [
                &change.collection_folders,
                &change.folders_added_to,
                &change.folders_removed_from,
            ];
            folders.iter().all(|folders| folders.is_empty()) || folders.iter().any(|folders| folders.contains(id))
        }
        Page::Details(_) => {
            item.is_some_and(|item| item.is_folder || matches!(item.kind.as_str(), "Person" | "Episode"))
        }
        _ => false,
    }
}

/// Whether it depends on the marks which titles are on the page. The server does not say that the number of episodes
/// that are left has changed for a show, so a page with such numbers is one of them.
fn lists_by_marks(page: &Page, item: Option<&Item>, content: &Content) -> bool {
    let is_list = match page {
        Page::Home | Page::Favorites => true,
        Page::Library(_, _, options) => {
            options.tab() == "Suggestions" || options.filter != 0 || browse::SORTS[options.sort].1 == "DatePlayed"
        }
        Page::Details(_) => item.is_some_and(|item| matches!(item.kind.as_str(), "Series" | "Season")),
        _ => false,
    };
    let mut titles = content.rows.iter().flat_map(|(_, items)| items);
    is_list || (lists_titles(page) && titles.any(|item| item.user_data.unplayed_item_count.is_some()))
}

/// The pages that can be asked for again at any time. The user edits something on the others.
fn lists_titles(page: &Page) -> bool {
    match page {
        Page::Search(term) => !term.is_empty(),
        page if lists_recordings(page) || shows_server(page) => true,
        page => matches!(
            page,
            Page::Home
                | Page::Libraries
                | Page::Favorites
                | Page::Playlists
                | Page::Library(..)
                | Page::Details(_)
                | Page::Extras(..)
                | Page::LiveTv
        ),
    }
}

/// The pages with recordings. On a phone the menu of a channel says whether its program is recorded.
fn lists_recordings(page: &Page) -> bool {
    let is_menu = phone::is_phone() && *page == Page::LiveTv;
    is_menu || matches!(page, Page::Guide(_) | Page::Timers(_) | Page::Recordings)
}

/// The administration has nothing to edit on a TV, and on a phone in the parts that say what the server does.
fn shows_server(page: &Page) -> bool {
    match page {
        Page::Admin(section) => is_tv() || (phone::is_phone() && phone::shows_now(section)),
        _ => false,
    }
}

/// The titles of the pages that the user can go back to.
fn kept_titles<'a>(history: impl IntoIterator<Item = &'a mut Visited>) -> impl Iterator<Item = &'a mut Item> {
    let views = history.into_iter().filter_map(|visited| visited.view.as_mut());
    views.flat_map(|view| view.content.titles().chain(&mut view.known))
}

impl Desktop {
    pub(super) fn live_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.live.slept(SystemTime::now()) {
            self.live_return(cx);
        }
        self.tv_follow_timers(cx);
        if shows_server(&self.page) && self.screensaver_view(window).is_none() {
            self.live.grow_old(Instant::now());
        }
        if self.live.is_due(Instant::now()) && !self.live_is_busy(window) {
            self.refresh_quietly(window, cx);
        }
    }

    pub(super) fn live_is_busy(&self, window: &Window) -> bool {
        let is_asking = self.loading || self.request.as_ref().is_some_and(|request| !request.is_ready());
        let is_asking = is_asking || self.is_loading_part() || self.tv_is_asking();
        is_asking || self.is_covered() || self.live.is_away || has_menu(window) || self.phone.is_editing()
    }

    /// The app is in front again or the computer has woken up. All connections can be dead without a sign of it, and
    /// nobody knows what the app has missed.
    fn live_return(&mut self, cx: &mut Context<Self>) {
        self.remote = None;
        self.client = self.client.take().map(|client| client.apart());
        self.stop_loading();
        (self.loader, self.finder) = (None, None);
        self.ask_server(cx);
        self.live_miss(WAIT);
        self.news.forget();
        cx.notify();
    }

    /// Asks for the page again soon, if nothing else does.
    pub(super) fn live_soon(&mut self) {
        if self.live.due.is_none() {
            self.live_miss(Duration::ZERO);
        }
    }

    /// Whether an answer for the open page is on its way or will be soon.
    pub(super) fn live_is_asking(&self) -> bool {
        self.live.due.is_some() || self.request.as_ref().is_some_and(|request| !request.is_ready())
    }

    /// The server is back. The last refresh failed at once, so nothing has to wait for it.
    pub(super) fn live_again(&mut self) {
        self.live.refreshed = None;
        self.live_miss(Duration::ZERO);
    }

    pub(super) fn live_miss(&mut self, wait: Duration) {
        if lists_titles(&self.page) {
            self.live.ask(Some(Instant::now() + wait));
        }
    }

    #[cfg(mobile)]
    pub(super) fn live_leave(&mut self, is_away: bool, cx: &mut Context<Self>) {
        self.live.leave(is_away);
        if !is_away {
            self.live_return(cx);
        }
        self.follow_connection();
    }

    /// What the server says on the connection of the app or of a SyncPlay group.
    pub(super) fn live_event(&mut self, event: SocketEvent) {
        match event {
            SocketEvent::Connected => {
                self.meet_again();
                if self.live.connect(Instant::now()) {
                    self.live_miss(Duration::ZERO);
                    self.news.forget();
                }
            }
            SocketEvent::LibraryChanged(change) => {
                self.news_library(&change);
                let item = self.content.item.as_ref().or(self.tv.known.as_ref());
                if shows_titles(&self.page, item, &change) || self.records_longer() {
                    self.live.message(Instant::now());
                }
            }
            SocketEvent::UserDataChanged(marks) => self.live_marks(marks),
            // "TimerCreated", "SeriesTimerCancelled" and the like.
            SocketEvent::Other { kind, .. } if kind.contains("Timer") => {
                if kind == "TimerCancelled" {
                    self.tv_note_canceled();
                }
                if lists_recordings(&self.page) || self.recordings().next().is_some() {
                    self.live.message(Instant::now());
                }
            }
            _ => {}
        }
    }

    fn live_marks(&mut self, marks: Vec<UserData>) {
        let is_own = self.live.is_own(&marks);
        self.keep_marks(&marks);
        self.set_marks(marks);
        let item = self.content.item.as_ref().or(self.tv.known.as_ref());
        if !is_own && lists_by_marks(&self.page, item, &self.content) {
            self.live.message(Instant::now());
        }
    }

    /// Changes the marks everywhere, also on the pages that the user can go back to.
    pub(super) fn set_marks(&mut self, marks: Vec<UserData>) {
        self.news_marks(&marks);
        self.marks.note(&marks);
        let photos = self.photos.iter_mut().flat_map(|photos| &mut photos.items);
        let next = self.next.iter_mut().flat_map(|next| &mut next.content);
        let track = self.video.iter_mut().filter_map(|video| video.track.as_mut());
        let titles = self
            .content
            .titles()
            .chain(&mut self.tv.known)
            .chain(photos)
            .chain(track);
        let titles = titles.chain(next.flat_map(Content::titles));
        for item in titles.chain(kept_titles(self.history.iter_mut().chain(self.phone.visited()))) {
            if let Some(mark) = marks.iter().find(|mark| mark.item_id == item.id) {
                item.user_data = mark.clone();
            }
        }
        if let Some(video) = &mut self.video {
            video.set_marks(&marks);
        }
        let now = Instant::now();
        let marks = marks.into_iter().map(|mark| (mark.item_id.clone(), (now, mark)));
        self.live.marks.extend(marks);
    }

    /// Asks the server for the open page again without a sign of it. Without an answer the page stays as it is, and the
    /// app tries again later.
    fn refresh_quietly(&mut self, window: &Window, cx: &mut Context<Self>) {
        let asked = Instant::now();
        self.live.start(asked);
        let Some(client) = self.client.clone().filter(|_| lists_titles(&self.page)) else {
            return;
        };
        let (page, dir, settings) = (self.page.clone(), self.cache_dir.clone(), self.store.get());
        let limits = browse::next_up_limits(&settings.ui);
        let serial = self.home_sync.is_none().then_some(self.home_serial);
        // The other lists join their parts.
        let has_pages = self.tv_form().is_none() && !self.is_grid();
        let is_part = self.is_grid();
        let start = self.tv_start().unwrap_or(self.offset);
        let size = has_pages.then(|| self.part_size());
        let (rest, seen, at) = (self.tv_rest(), self.seen(), self.tv_at());
        let (generation, epoch) = (self.generation.clone(), self.generation.load(Ordering::Relaxed));
        let (tx, parts) = flume::unbounded();
        let task = cx.background_spawn(async move {
            let is_open = || generation.load(Ordering::Relaxed) == epoch;
            let publish = |content: &Content| {
                if content.has_gaps {
                    let _ = tx.send(content.clone());
                }
                is_open()
            };
            let (mut content, mut start) = load(&page, &client, start, size, &settings.ui, publish).ok()?;
            drop(tx);
            if !is_open() {
                return None;
            }
            if start == 0 || !is_part {
                cache::save_page(&dir, &page, start, &content);
            }
            if let Some(rest) = rest {
                start = rest
                    .load(&client, &page, &settings.ui, start, &mut content, is_open)
                    .ok()?;
            }
            if let Some(seen) = seen {
                seen.load(&client, &page, &settings.ui, start, &mut content, is_open);
            }
            Some((content, start))
        });
        self.request = Some(cx.spawn_in(window, async move |this, cx| {
            // Every row of Home takes the place of its old one when it is here.
            while let Ok(content) = parts.recv_async().await {
                rests(&this, cx).await;
                let _ = this.update_in(cx, |app, window, cx| {
                    if !has_menu(window) {
                        app.take_quietly(content, serial, (start, asked), false, window, cx);
                        cx.notify();
                    }
                });
            }
            let answer = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                let Some((content, start)) = answer else {
                    if shows_server(&app.page) {
                        // What the devices did a while ago says nothing any more.
                        app.tv.has_failed = true;
                        app.content.server_data = serde_json::Value::Null;
                        cx.notify();
                    }
                    return app.live.fail(Instant::now());
                };
                if has_menu(window) || app.tv_has_left(&content, start, at) {
                    app.live.due = Some(Instant::now());
                    return;
                }
                if has_pages {
                    app.offset = start;
                }
                app.take_quietly(content, serial, (start, asked), true, window, cx);
                // The profile had other limits than this computer.
                if app.page == Page::Home && browse::next_up_limits(&app.store.get().ui) != limits {
                    app.live.due = Some(Instant::now());
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn take_quietly(
        &mut self,
        mut content: Content,
        serial: Option<usize>,
        from: (usize, Instant),
        is_complete: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if is_complete {
            self.keep_lost(&mut content, false);
        } else {
            content.keep_lost(&self.content);
        }
        self.phone_fill_title(&mut content);
        if self.tv.has_failed {
            // The message about the page that did not load.
            self.notice.clear();
        }
        // Its titles are as old as the page.
        self.next = None;
        let pointed = self.pointed_row(window);
        self.keep_shelves(&content);
        let selected = self.tv_selected_id();
        self.tv.refresh();
        self.take(content, serial, from, is_complete, cx);
        let is_same = |(row, titles): (_, Vec<String>)| self.titles_of(&row) == titles;
        if self.tv_selected_id() != selected || !pointed.is_none_or(is_same) {
            self.tv_note_move();
        }
        if self.is_grid() {
            self.tv_fill(cx);
        }
    }

    /// Keeps the rows that the server did not send, and asks for them again later. When Home opens, a message names the
    /// ones that were not there before, until they come.
    pub(super) fn keep_lost(&mut self, content: &mut Content, is_opening: bool) {
        if content.lost.is_empty() {
            self.live.failed = 0;
        } else {
            self.live.fail(Instant::now());
        }
        let missing = content.keep_lost(&self.content);
        let is_named = self.live.missing.take().is_some_and(|text| text == self.notice);
        if is_named {
            self.notice.clear();
        }
        let is_named = is_named || (is_opening && self.notice.is_empty());
        if self.page == Page::Home && is_named && !missing.is_empty() {
            let rows: Vec<_> = missing.iter().map(|name| browse::row_title(name)).collect();
            self.notice = t!("The server did not send these rows: %{rows}", rows = rows.join(", "));
            self.live.missing = Some(self.notice.clone());
        }
    }

    /// Every row stays where the user has scrolled it to, and the page at the row that is at its upper end.
    pub(super) fn keep_shelves(&mut self, content: &Content) {
        let (old, new) = (self.content.names(), content.names());
        if old == new {
            return;
        }
        self.live.anchor = self.top_row();
        self.shelves = follow(old, std::mem::take(&mut self.shelves), &new);
    }

    fn top_row(&self) -> Option<((String, usize), Pixels)> {
        let first = self.scroll.children_count().checked_sub(self.live.drawn.len())?;
        let top = self.scroll.top_item().checked_sub(first)?;
        let mut above = self.live.drawn.iter().take(top + 1).enumerate().rev();
        let (n, name) = above.find_map(|(n, name)| Some((n, name.clone()?)))?;
        let end = self.scroll.bounds_for_item(first + n)?.bottom();
        Some((name, end + self.scroll.offset().y - self.scroll.bounds().top()))
    }

    /// The row where the arrow keys or a gamepad have put the pointer, and its titles.
    fn pointed_row(&self, window: &Window) -> Option<((String, usize), Vec<String>)> {
        let at = window.mouse_position();
        if !self.steering() || !self.scroll.bounds().contains(&at) {
            return None;
        }
        let first = self.scroll.children_count().checked_sub(self.live.drawn.len())?;
        let at = at - self.scroll.offset();
        let is_there = |n: &usize| {
            let row = self.scroll.bounds_for_item(first + n);
            row.is_some_and(|row| row.contains(&at))
        };
        let n = (0..self.live.drawn.len()).find(is_there)?;
        let name = self.live.drawn[..=n].iter().rev().find_map(Clone::clone)?;
        let titles = self.titles_of(&name);
        Some((name, titles))
    }

    fn titles_of(&self, row: &(String, usize)) -> Vec<String> {
        let at = self.content.names().iter().position(|name| name == row);
        let items = at.map_or(&[][..], |at| &self.content.rows[at].1);
        items.iter().map(|item| item.id.clone()).collect()
    }
}

/// Waits until no finger moves the page or one of its rows. Other titles would come under it.
pub(super) async fn rests(app: &WeakEntity<Desktop>, cx: &mut AsyncApp) {
    let is_moving = |app: &mut Desktop, _: &mut Context<Desktop>| app.live.is_moving(Instant::now());
    while app.update(cx, is_moving).unwrap_or(false) {
        cx.background_executor().timer(STILL).await;
    }
}

/// Has to come before the rows of the window, which keep the scrolls for themselves.
pub(super) fn follow_scrolls(cx: &Context<Desktop>) -> impl IntoElement {
    let app = cx.weak_entity();
    let follow = move |window: &mut Window| {
        window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
            if phase.capture() {
                let _ = app.update(cx, |app, _| app.live.scroll(event.touch_phase, Instant::now()));
            }
        });
    };
    canvas(|_, _, _| (), move |_, _, window, _| follow(window)).absolute()
}

/// Loads the page again. When titles are gone, the page of a list can be behind its end. Then the one before comes.
/// `publish` gets what is here already and says whether to go on.
fn load(
    page: &Page,
    client: &Client,
    mut start: usize,
    size: Option<usize>,
    ui: &Ui,
    publish: impl Fn(&Content) -> bool,
) -> Result<(Content, usize)> {
    loop {
        let content = page.load(client, start, ui, &publish)?;
        let is_empty = content.rows.iter().all(|(_, items)| items.is_empty());
        match size.filter(|_| is_empty && start > 0 && publish(&content)) {
            Some(size) => start = start.saturating_sub(size),
            None => return Ok((content, start)),
        }
    }
}

/// The menu of a card belongs to a place on the page and not to a title.
pub(super) fn has_menu(window: &Window) -> bool {
    let mut stack = window.context_stack().into_iter();
    stack.any(|context| context.contains("PopupMenu"))
}

#[cfg(test)]
mod tests {
    use super::{
        AGAIN, APART, Content, Duration, Instant, Item, LATE, LibraryChange, Live, Page, REPORT_WAIT, SystemTime,
        TouchPhase, Ui, UserData, View, Visited, WAIT, browse, follow, kept_titles, lists_by_marks, lists_titles, load,
        shows_titles,
    };
    use browse::LibraryOptions;
    use serde_json::json;

    fn item(kind: &str) -> Item {
        let is_folder = matches!(kind, "Series" | "Season" | "BoxSet");
        serde_json::from_value(json!({"Id": kind, "Type": kind, "IsFolder": is_folder})).unwrap()
    }

    fn library(change: impl FnOnce(&mut LibraryOptions)) -> Page {
        let mut options = LibraryOptions {
            kind: "movies".into(),
            ..Default::default()
        };
        change(&mut options);
        Page::Library("films".into(), "Films".into(), options)
    }

    fn mark(id: &str, played: bool) -> UserData {
        serde_json::from_value(json!({"ItemId": id, "Played": played})).unwrap()
    }

    #[test]
    fn a_row_keeps_its_place_and_the_first_ones_have_none() {
        let rows = |names: &[&str]| names.iter().map(|name| ((*name).to_owned(), 0)).collect::<Vec<_>>();
        let new = rows(&["Next Up", "Seasons", "Extras"]);
        assert_eq!(
            follow(rows(&["Seasons", "Cast", "Extras"]), vec![7, 8, 9], &new),
            [0, 7, 9]
        );
        assert!(follow(Vec::new(), Vec::<i32>::new(), &rows(&["More from Season 2"])).is_empty());
    }

    #[test]
    fn new_titles_concern_the_pages_that_can_show_them() {
        let change = |folders: &[&str]| LibraryChange {
            items_added: vec!["new".into()],
            collection_folders: folders.iter().map(|id| (*id).to_owned()).collect(),
            ..Default::default()
        };
        let shows = |page: &Page, kind: &str, change: &LibraryChange| shows_titles(page, Some(&item(kind)), change);
        let film = change(&["films"]);
        for page in [
            Page::Home,
            Page::Libraries,
            Page::Favorites,
            Page::Playlists,
            Page::Search("a".into()),
        ] {
            assert!(shows(&page, "", &film) && lists_titles(&page), "{page:?}");
        }
        let films = library(|_| {});
        assert!(shows(&films, "", &film) && shows(&films, "", &change(&[])));
        assert!(!shows(&films, "", &change(&["shows"])));
        let title = Page::Details("a".into());
        for kind in ["Series", "Season", "BoxSet", "Person", "Episode"] {
            assert!(shows(&title, kind, &film), "{kind}");
        }
        assert!(!shows(&title, "Movie", &film));
        for page in [
            Page::Settings,
            Page::Admin("Libraries"),
            Page::LiveTv,
            Page::Metadata("a".into()),
            Page::Search(String::new()),
        ] {
            assert!(!shows(&page, "", &film), "{page:?}");
        }
        let updated = LibraryChange {
            items_updated: vec!["old".into()],
            ..Default::default()
        };
        assert!(!shows(&Page::Home, "", &updated));
        let removed = LibraryChange {
            items_removed: vec!["old".into()],
            folders_removed_from: vec!["films".into()],
            ..Default::default()
        };
        assert!(shows(&films, "", &removed) && !shows(&library(|_| {}), "", &change(&["shows"])));
    }

    #[test]
    fn marks_concern_the_lists_that_depend_on_them() {
        let empty = Content::default();
        let lists = |page: &Page, kind: &str| lists_by_marks(page, Some(&item(kind)), &empty);
        assert!(lists(&Page::Home, "") && lists(&Page::Favorites, ""));
        assert!(!lists(&library(|_| {}), ""));
        assert!(lists(&library(|options| options.filter = 1), ""));
        let played = browse::SORTS.iter().position(|sort| sort.1 == "DatePlayed").unwrap();
        assert!(lists(&library(|options| options.sort = played), ""));
        let suggestions = |options: &mut LibraryOptions| {
            options.tab = options.tabs().iter().position(|tab| *tab == "Suggestions").unwrap();
        };
        assert!(lists(&library(suggestions), ""));
        let title = Page::Details("a".into());
        assert!(lists(&title, "Series") && lists(&title, "Season") && !lists(&title, "Movie"));
        assert!(!lists(&Page::Settings, ""));

        // The server does not send the new number of a show.
        let mut show = item("Series");
        show.user_data.unplayed_item_count = Some(3);
        let shows = Content {
            rows: vec![("Shows".into(), vec![show])],
            ..Default::default()
        };
        assert!(lists_by_marks(&library(|_| {}), None, &shows));
        assert!(!lists_by_marks(&Page::Settings, None, &shows));
    }

    #[test]
    fn a_page_about_the_server_is_asked_for_again_and_again() {
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let mut live = Live::default();
        live.grow_old(at(100));
        assert!(!live.is_due(at(100)), "nothing was loaded yet");
        live.start(at(0));
        live.loaded = Some(at(5));
        live.grow_old(at(6));
        assert!(!live.is_due(at(6)));
        // Soon after an order the server knows what has come of it.
        live.grow_old(at(7));
        assert!(live.is_due(at(7)));
        live.start(at(7));
        live.grow_old(at(16));
        assert!(!live.is_due(at(16)));
        live.grow_old(at(17));
        assert!(live.is_due(at(17)));
        // Without an answer the next try has its own time.
        live.start(at(17));
        live.fail(at(18));
        live.grow_old(at(27));
        assert!(!live.is_due(at(27)) && live.is_due(at(28)));
    }

    #[test]
    fn messages_close_together_lead_to_one_refresh() {
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let mut live = Live::default();
        assert!(!live.is_due(at(100)));
        live.message(at(0));
        live.message(at(1));
        assert!(!live.is_due(at(2)) && live.is_due(at(3)));
        // The refresh starts, and more messages come.
        live.start(at(3));
        live.message(at(4));
        assert!(!live.is_due(at(6)) && !live.is_due(at(12)) && live.is_due(at(13)));
        live.load();
        assert!(!live.is_due(at(100)));
    }

    #[test]
    fn messages_without_an_end_do_not_hold_the_refresh_back() {
        let start = Instant::now();
        let mut live = Live::default();
        let mut refreshes = Vec::new();
        for second in 0..60 {
            let now = start + Duration::from_secs(second);
            live.message(now);
            if live.is_due(now) {
                live.start(now);
                refreshes.push(second);
            }
        }
        assert_eq!(refreshes, [10, 21, 32, 43, 54]);
        assert_eq!(APART, Duration::from_secs(10));
    }

    #[test]
    fn a_refresh_with_an_error_is_tried_again_three_times() {
        let mut now = Instant::now();
        let mut live = Live::default();
        let mut tries = |live: &mut Live| {
            let mut waits = Vec::new();
            live.start(now);
            loop {
                live.fail(now);
                let Some(due) = live.due else { return waits };
                waits.push(due - now);
                assert!(live.is_due(due) && waits.len() < 9);
                now = due;
                live.start(now);
            }
        };
        assert_eq!(tries(&mut live), AGAIN);
        assert!(tries(&mut live).is_empty());
        // A message starts again, and so do a new connection and another page.
        live.message(Instant::now());
        assert_eq!(tries(&mut live), AGAIN);
        live.ask(Some(Instant::now()));
        assert_eq!(tries(&mut live), AGAIN);
        live.load();
        assert_eq!(tries(&mut live), AGAIN);
        // A message that came while the server was asked is first.
        live.load();
        live.message(now);
        live.fail(now);
        assert_eq!(live.due, Some(now + WAIT));
    }

    #[test]
    fn a_first_connection_that_comes_late_has_missed_something() {
        let mut live = Live::default();
        live.load();
        let loaded = live.loaded.unwrap();
        assert!(!live.connect(loaded + Duration::from_secs(10)));
        assert!(live.connect(loaded + Duration::from_secs(11)));
        // The profile says that nobody controls this device, so the connection is another one now.
        live.reconnect();
        assert!(!live.connect(loaded + Duration::from_secs(12)));
        let mut live = Live::default();
        live.load();
        assert!(live.connect(live.loaded.unwrap() + LATE + Duration::from_secs(1)));
    }

    #[test]
    fn the_page_before_comes_when_the_last_one_is_empty() {
        // The list has as many titles as the server says now.
        let open = |total: usize, start: usize, size: Option<usize>| {
            let client = browse::tests::serve(move |request, _| {
                let start = request.split("startIndex=").nth(1);
                let start = start.map_or(0, |start| start.split(['&', ' ']).next().unwrap().parse().unwrap());
                let items: Vec<_> = (start..total.min(start + 100))
                    .map(|n| json!({"Id": n.to_string()}))
                    .collect();
                ("200 OK", json!({"Items": items, "TotalRecordCount": total}).to_string())
            });
            let (content, start) = load(&library(|_| {}), &client, start, size, &Ui::default(), |_| true).unwrap();
            (start, content.rows[0].1.len())
        };
        assert_eq!(open(301, 300, Some(100)), (300, 1));
        assert_eq!(open(300, 300, Some(100)), (200, 100));
        assert_eq!(open(100, 300, Some(100)), (0, 100));
        assert_eq!(open(0, 100, Some(100)), (0, 0));
        // On a TV the refresh finds the place of the selected title itself.
        assert_eq!(open(300, 300, None), (300, 0));
    }

    #[test]
    fn the_message_about_an_own_video_asks_for_nothing() {
        let mut live = Live::default();
        let marks = [mark("episode", true), mark("season", false)];
        assert!(!live.is_own(&marks));
        live.watched(Some("episode".into()));
        assert!(!live.is_own(&[mark("other", true)]));
        // Something else can have changed at the same time.
        assert!(!live.is_own(&[&marks[..], &[mark("other", true)]].concat()));
        assert!(live.is_own(&marks) && !live.is_own(&marks));
        // The page has not waited for a report that took longer, so the message brings something new.
        let long_ago = Instant::now().checked_sub(REPORT_WAIT + Duration::from_secs(1));
        live.watched = long_ago.map(|at| ("episode".into(), at));
        assert!(!live.is_own(&marks));
    }

    #[test]
    fn a_long_time_without_a_tick_was_sleep() {
        let mut live = Live::default();
        let at = |seconds: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
        assert!(!live.slept(at(1000)) && !live.slept(at(1001)));
        assert!(live.slept(at(5000)) && !live.slept(at(5001)));
        // Somebody sets the clock back.
        assert!(!live.slept(at(1000)));
        // Asleep behind another app. The app comes to the front before the next tick, or after it.
        live.leave(true);
        live.leave(false);
        assert!(!live.slept(at(5000)) && live.slept(at(9000)));
        live.leave(true);
        assert!(!live.slept(at(9001)) && !live.slept(at(20000)));
        live.leave(false);
        assert!(!live.slept(at(20001)) && live.slept(at(30000)));
    }

    #[test]
    fn a_mark_is_newer_than_an_answer_that_was_on_its_way() {
        let mut live = Live::default();
        let before = Instant::now();
        let marked = before + Duration::from_secs(1);
        live.marks.insert("Movie".into(), (marked, mark("Movie", true)));
        let played = |asked: Instant| {
            let mut titles = [item("Movie"), item("Episode")];
            live.keep_marks(&mut titles, asked);
            titles.map(|title| title.user_data.played)
        };
        assert_eq!(played(before), [true, false]);
        assert_eq!(played(marked + Duration::from_secs(1)), [false, false]);
    }

    #[test]
    fn an_older_answer_does_not_bring_the_old_order_back() {
        let page = |titles: &[&str]| Content {
            rows: vec![("Playlist".into(), titles.iter().map(|kind| item(kind)).collect())],
            ..Default::default()
        };
        let order = |content: &Content| -> Vec<_> { content.rows[0].1.iter().map(|item| item.id.clone()).collect() };
        let taken = |live: &mut Live, shown: &Content, asked| {
            let mut answer = page(&["Movie", "Episode", "Video"]);
            live.keep_edited(&mut answer, shown, asked);
            order(&answer)
        };
        let (now, second) = (Instant::now(), Duration::from_secs(1));
        let (old, new) = (["Movie", "Episode", "Video"], ["Video", "Movie"]);
        let shown = page(&new);
        let mut live = Live::default();
        assert_eq!(taken(&mut live, &shown, now), old);
        assert!(!live.is_due(now + second));
        // The refresh was asked for, then the user has changed the list. The page asks again at once.
        live.start(now);
        live.edit(now + second);
        assert_eq!(taken(&mut live, &shown, now), new);
        assert!(live.is_due(Instant::now()));
        // The server can have answered before it had the change, so its answer to that counts.
        live.start(now + second * 2);
        live.edit(now + second * 3);
        assert_eq!(taken(&mut live, &shown, now + second * 2), new);
        live.start(now + second * 4);
        assert_eq!(taken(&mut live, &shown, now + second * 4), old);
        assert!(!live.is_due(now + second * 60));
        // A page without titles takes the ones that come.
        assert_eq!(taken(&mut live, &Content::default(), now), old);
        assert!(live.due.is_some());
    }

    #[test]
    fn new_rows_wait_for_the_finger() {
        let start = Instant::now();
        let after = |ms: u64| start + Duration::from_millis(ms);
        let mut live = Live::default();
        assert!(!live.is_moving(start));
        // It rests on the row, and then the row goes on without it.
        live.scroll(TouchPhase::Started, start);
        live.scroll(TouchPhase::Moved, after(20));
        assert!(live.is_moving(after(2000)));
        live.scroll(TouchPhase::Ended, after(2100));
        live.scroll(TouchPhase::Moved, after(2200));
        assert!(live.is_moving(after(2300)) && !live.is_moving(after(2400)));
        // A wheel does not say when it ends, and the end of a finger can get lost.
        live.scroll(TouchPhase::Moved, after(3000));
        assert!(live.is_moving(after(3100)) && !live.is_moving(after(3200)));
        live.scroll(TouchPhase::Started, after(4000));
        assert!(!live.is_moving(after(9000)));
    }

    #[test]
    fn marks_reach_the_pages_to_go_back_to() {
        let view = View {
            content: Content {
                item: Some(item("Season")),
                rows: vec![("Episodes".into(), vec![item("Episode"), item("Movie")])],
                ..Default::default()
            },
            known: Some(item("Series")),
            ..Default::default()
        };
        let visited = |view| Visited {
            page: Page::Home,
            offset: 0,
            view,
        };
        let mut history = [visited(None), visited(Some(view))];
        let ids: Vec<_> = kept_titles(&mut history).map(|item| item.id.clone()).collect();
        assert_eq!(ids, ["Season", "Episode", "Movie", "Series"]);
    }
}
