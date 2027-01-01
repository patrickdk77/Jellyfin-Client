//! Loads the pictures on the screen, and what the user sees next.

use super::{live::AGAIN, *};
use std::collections::HashSet;

/// How many pictures are loaded at the same time. One of them is always for the screen.
pub(super) const THREADS: usize = 5;

pub(super) struct Artwork {
    pub(super) client: Client,
    pub(super) url: String,
    pub(super) dir: Arc<std::path::PathBuf>,
}

/// The pictures of the page that are not here yet.
#[derive(Default)]
pub(super) struct Requests {
    pub(super) visible: Vec<String>,
    /// The ones of the next screen, and how many screens they are away.
    pub(super) nearby: Vec<(f32, Arc<str>)>,
    /// The ones of `nearby` whose cards are built already.
    pub(super) built: HashSet<Arc<str>>,
    /// The cards of the next screen that need no picture any more. To find that out takes time while the page scrolls.
    pub(super) done: HashSet<(usize, usize)>,
    /// The ones that are being loaded, and whether they were not on the screen when that began.
    pub(super) pending: HashMap<String, bool>,
}

/// The next part of a long list.
#[derive(Default)]
pub(super) struct NextPart {
    start: usize,
    /// Is there until the server has answered.
    task: Option<Task<()>>,
    /// What "Next" shows. In a list without pages the titles go to the ones that are here.
    pub(super) content: Option<Content>,
    pub(super) pictures: Vec<String>,
}

/// How many shows, albums or collections are in the first question about marks, and in the next ones. The server counts the
/// titles in each of them.
const COUNTED: [usize; 2] = [24, 48];
/// When the server needs too long for a question, the next one is half as long. It has at least these.
const FEWEST: usize = 4;
/// An error that comes sooner says nothing about how many shows the server can count at once.
const TOO_LONG: std::time::Duration = std::time::Duration::from_secs(30);

/// The titles of the page whose marks are still on the server, see `ItemsQuery::is_light`.
#[derive(Default)]
pub(super) struct Marks {
    pub(super) left: HashSet<String>,
    task: Option<Task<()>>,
    /// A title that waits for its marks to play.
    opening: Option<Task<()>>,
    /// How many shows are in the next question, if it is not the first one.
    most: Option<usize>,
    /// How many errors came one after the other, and whether there was one at all.
    failed: usize,
    is_slow: bool,
    /// The titles that had an error more than once. The others come before them.
    later: HashSet<String>,
    /// The titles whose marks have changed since the question that is on its way. The answer can be older than that.
    changed: HashSet<String>,
}

impl Marks {
    /// The titles for the next question. `from` is the first one in the window, and the ones above it come last.
    fn next<'a>(&self, titles: impl Iterator<Item = &'a Item> + Clone, from: usize) -> Vec<String> {
        let most = self.most.unwrap_or(COUNTED[0]);
        let all = browse::PAGE_SIZE.min(most * 4);
        let (mut ids, mut counted) = (Vec::new(), 0);
        for is_later in [false, true] {
            for item in titles.clone().skip(from).chain(titles.clone().take(from)) {
                if counted == most || ids.len() == all {
                    break;
                }
                let is_next = self.left.contains(&item.id) && self.later.contains(&item.id) == is_later;
                if is_next && !ids.contains(&item.id) {
                    ids.push(item.id.clone());
                    counted += usize::from(item.is_folder);
                }
            }
            if !ids.is_empty() {
                break;
            }
        }
        ids
    }

    /// The server has answered. A title that it does not know any more is not asked for again.
    fn take(&mut self, ids: &[String]) {
        self.left.retain(|id| !ids.contains(id) || self.changed.contains(id));
        self.failed = 0;
        if !self.is_slow {
            self.most = Some(COUNTED[1]);
        }
    }

    /// Says how long to wait until the next try.
    fn fail(&mut self, ids: &[String], took: std::time::Duration, is_away: bool) -> std::time::Duration {
        let wait = AGAIN[self.failed.min(AGAIN.len() - 1)];
        self.failed += 1;
        if took > TOO_LONG {
            self.is_slow = true;
            self.most = Some((self.most.unwrap_or(COUNTED[0]) / 2).max(FEWEST));
        }
        if self.failed > 1 && (took > TOO_LONG || !is_away) {
            self.later.extend(ids.iter().cloned());
        }
        wait
    }

    /// Somebody has changed these marks.
    pub(super) fn note(&mut self, marks: &[UserData]) {
        self.changed.extend(marks.iter().map(|mark| mark.item_id.clone()));
    }
}

/// The requests of a page, or of a search, that somebody waits for. They end when nobody does any more.
pub(super) struct Search {
    pub(super) client: Client,
    pub(super) is_done: bool,
}

impl Search {
    /// Ends the last search, if somebody still waits for it, and gives the next one its connections. The ones in `kept`
    /// stay when a search ends by itself. A task that is dropped lets go of what it has only later, and would close the
    /// connections of the next search, so `last` is not in a task.
    pub(super) fn start(last: &mut Option<Self>, kept: &mut Option<Client>, client: &Client) -> Client {
        *last = None;
        kept.take_if(|kept| kept.is_closed());
        let client = kept.get_or_insert_with(|| client.apart()).clone();
        *last = Some(Self {
            client: client.clone(),
            is_done: false,
        });
        client
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        if !self.is_done {
            self.client.close();
        }
    }
}

/// Picks what the free threads load. The next screen has to wait until all pictures on this one are here, and only one
/// thread loads it while the page still `loads`. A slow server needs its time for the page.
fn take<'a>(
    pending: &mut HashMap<String, bool>,
    shown: impl Iterator<Item = &'a str>,
    ahead: impl Iterator<Item = &'a str>,
    loads: bool,
) -> Vec<String> {
    let mut taken = Vec::new();
    let most = if loads { 1 } else { THREADS - 1 };
    let mut is_missing = false;
    let urls = shown.map(|url| (url, false)).chain(ahead.map(|url| (url, true)));
    for (url, is_ahead) in urls {
        let count = pending.values().filter(|is_ahead| **is_ahead).count();
        if pending.len() >= THREADS || (is_ahead && (is_missing || count >= most)) {
            break;
        }
        is_missing |= !is_ahead;
        if !pending.contains_key(url) {
            pending.insert(url.to_owned(), is_ahead);
            taken.push(url.to_owned());
        }
    }
    taken
}

impl Desktop {
    /// Whether something hides the whole page.
    pub(super) fn is_covered(&self) -> bool {
        self.watching() || self.photos.is_some() || self.reader.is_some()
    }

    /// Has connections of its own, so that `stop_loading` can close them.
    pub(super) fn loader(&mut self) -> Option<Client> {
        let client = self.client.as_ref()?;
        Some(self.loader.get_or_insert_with(|| client.apart()).clone())
    }

    /// The connections for the requests of a page. They close when the user leaves it before everything is here.
    pub(super) fn start_page(&mut self, client: &Client) -> Client {
        Search::start(&mut self.searching, &mut self.finder, client)
    }

    /// Forgets the pictures and lists that are not here yet, and closes the requests for them.
    pub(super) fn stop_loading(&mut self) {
        let requests = self.requests.take();
        let next = self.next.take_if(|next| next.task.is_some());
        let part = self.tv.part.take();
        let is_loading = !requests.pending.is_empty() || next.is_some() || part.is_some();
        self.queued_art.drain();
        if let Some(loader) = self.loader.take_if(|_| is_loading) {
            loader.close();
        }
        if self.client.is_none() {
            (self.loader, self.finder) = (None, None);
        }
    }

    /// Loads the pictures on the screen, then the next part of the list, and then the pictures that are nearest.
    pub(super) fn load_ahead(&mut self, cx: &mut Context<Self>) {
        if self.is_covered() && !self.phone_wants_pictures() {
            return;
        }
        self.load_marks(cx);
        let Some(client) = self.loader() else { return };
        let mut requests = self.requests.borrow_mut();
        let Requests {
            visible,
            nearby,
            pending,
            ..
        } = &mut *requests;
        nearby.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        let is_missing = |url: &&str| !self.images.contains_key(*url);
        let shown = visible.iter().chain(&self.avatar).map(String::as_str);
        let mut shown = shown.filter(is_missing);
        let next = self.next.iter().flat_map(|next| &next.pictures);
        let ahead = nearby.iter().map(|(_, url)| &**url).chain(next.map(String::as_str));
        let loads = !(self.tv.is_complete || self.tv.has_failed);
        for url in take(pending, shown.clone(), ahead.filter(is_missing), loads) {
            let _ = self.art.send(Artwork {
                client: client.clone(),
                url,
                dir: self.cache_dir.clone(),
            });
        }
        let is_waiting = shown.next().is_some();
        drop(requests);
        if !is_waiting && self.tv.is_complete && !self.is_covered() {
            self.load_part(cx);
        }
    }

    /// Whether the next part of the list is on its way.
    pub(super) fn is_loading_part(&self) -> bool {
        self.next.as_ref().is_some_and(|next| next.task.is_some())
    }

    /// Loads the next part of the list, if there is one that nobody has asked for.
    pub(super) fn load_part(&mut self, cx: &mut Context<Self>) {
        let start = match self.page {
            _ if self.tv_form().is_some() || self.is_grid() => self.tv_next_start(),
            Page::Images(_) => self.next_images(),
            _ => self.content.more.then(|| self.offset + self.part_size()),
        };
        let Some(start) = start.filter(|_| self.tv.part.is_none()) else {
            return;
        };
        let is_known = |next: &NextPart| next.task.is_some() || next.start == start;
        if self.next.as_ref().is_some_and(is_known) {
            return;
        }
        let Some(client) = self.loader() else { return };
        let (page, settings, asked) = (self.page.clone(), self.store.get(), Instant::now());
        let images = self.images_query(start as u64);
        let is_joined = self.is_joined();
        let task = cx.background_spawn(async move {
            let Page::Images(id) = &page else {
                return page.load_as(&client, start, &settings.ui, is_joined, |_| true);
            };
            let server_data = client.request("GET", &format!("Items/{id}/RemoteImages"), &images, None)?;
            Ok(Content {
                server_data,
                ..Default::default()
            })
        });
        let task = cx.spawn(async move |this, cx| {
            let mut answer = task.await;
            let _ = this.update(cx, |app, cx| {
                app.live.keep_marks(answer.iter_mut().flat_map(Content::titles), asked);
                app.take_part(start, answer, cx);
            });
        });
        self.next = Some(NextPart {
            start,
            task: Some(task),
            ..Default::default()
        });
    }

    /// Whether the parts of the list are one list on the page, without a "Next".
    fn is_joined(&self) -> bool {
        self.tv_form().is_some() || self.is_grid()
    }

    fn take_part(&mut self, start: usize, answer: jfc_core::api::Result<Content>, cx: &mut Context<Self>) {
        self.next = None;
        let is_joined = self.is_joined();
        let content = match answer {
            Ok(content) if is_joined => {
                self.tv_join(content, start);
                if self.lines.error.take().is_some_and(|error| error == self.notice) {
                    self.notice.clear();
                }
                self.requests.borrow_mut().done.clear();
                self.await_marks();
                cx.notify();
                // It stays without its titles, so that nobody asks for it again.
                self.next = Some(NextPart {
                    start,
                    content: Some(Content::default()),
                    ..Default::default()
                });
                return self.load_part(cx);
            }
            Ok(content) => Some(content),
            Err(e) => {
                // "Next" asks again and shows the error. On a TV the selection does when it comes closer.
                if is_joined && self.tv_lacks_titles() {
                    self.notice = e.to_string();
                    self.lines.error = Some(self.notice.clone());
                    cx.notify();
                }
                None
            }
        };
        let (count, wide) = self.fits;
        let items = content.iter().flat_map(|content| &content.rows).flat_map(|row| &row.1);
        let pictures = items.take(count).filter_map(|item| self.picture_url(item, wide));
        let images = content
            .iter()
            .filter_map(|content| content.server_data["Images"].as_array());
        let pictures = pictures.chain(images.flatten().filter_map(images::preview));
        self.next = Some(NextPart {
            start,
            task: None,
            pictures: pictures.collect(),
            content,
        });
        self.load_ahead(cx);
    }

    /// Lets `load_part` ask again for what the server has refused, or for `any` part.
    pub(super) fn forget_part(&mut self, any: bool) {
        self.next
            .take_if(|next| next.task.is_none() && (any || next.content.is_none()));
    }

    /// Notes which titles of the page came without their marks, and asks for them.
    pub(super) fn await_marks(&mut self) {
        if browse::marks_come_later(&self.page, self.content.item.as_ref()) {
            let ids = self.content.unmarked().map(|item| item.id.clone());
            self.marks.left.extend(ids);
        }
    }

    /// Asks for the marks that are missing, from the upper end of the window on. After an error it asks again.
    fn load_marks(&mut self, cx: &mut Context<Self>) {
        let is_idle = self.marks.task.is_none() && !self.marks.left.is_empty();
        if !is_idle || self.live.is_away || self.is_covered() {
            return;
        }
        // On a TV this is the selected card, and there are up to two lines above it.
        let above = if self.tv_form().is_some() { 16 } else { 0 };
        let from = if self.is_grid() {
            self.tv_at().saturating_sub(self.offset + above)
        } else {
            0
        };
        let titles = self.content.rows.iter().flat_map(|(_, items)| items);
        let ids = self.marks.next(titles, from);
        if ids.is_empty() {
            // The titles are not on the page any more.
            self.marks.left.clear();
            return;
        }
        // Not the ones of `loader`, because a jump in the list closes these, and the server would count again.
        let Some(client) = self.finder.clone().or_else(|| self.client.clone()) else {
            return;
        };
        let (request, asked, wanted) = (client.clone(), Instant::now(), ids.clone());
        self.marks.changed.clear();
        let task = cx.background_spawn(async move { browse::by_id(&request, wanted) });
        self.marks.task = Some(cx.spawn(async move |this, cx| {
            let answer = task.await;
            if let Err(error) = &answer
                && !client.is_closed()
            {
                let is_away = matches!(error, jfc_core::api::Error::Unreachable { .. });
                let wait = this.update(cx, |app, _| app.marks.fail(&ids, asked.elapsed(), is_away));
                cx.background_executor().timer(wait.unwrap_or_default()).await;
            }
            let _ = this.update(cx, |app, cx| {
                app.marks.task = None;
                if let Ok(mut titles) = answer {
                    app.live.keep_marks(&mut titles, asked);
                    app.marks.take(&ids);
                    titles.retain(|item| !app.marks.changed.contains(&item.id));
                    let titles: HashMap<_, _> = titles.iter().map(|item| (&item.id, item)).collect();
                    for item in app.content.rows.iter_mut().flat_map(|(_, items)| items) {
                        if let Some(title) = titles.get(&item.id).filter(|title| title.kind == item.kind) {
                            *item = (*title).clone();
                        }
                    }
                    app.save_marked(cx);
                    cx.notify();
                }
                app.load_marks(cx);
            });
        }));
    }

    /// Keeps the start of a library on the disk once all of its marks are here.
    fn save_marked(&self, cx: &mut Context<Self>) {
        let Some((name, items)) = self.content.rows.first() else {
            return;
        };
        if !self.marks.left.is_empty() || self.offset > 0 || !matches!(self.page, Page::Library(..)) {
            return;
        }
        let start: Vec<_> = items.iter().take(browse::PAGE_SIZE).cloned().collect();
        let content = Content {
            more: start.len() < self.content.total,
            rows: vec![(name.clone(), start)],
            total: self.content.total,
            albums: self.content.albums,
            has_photos: self.content.has_photos,
            ..Default::default()
        };
        let (dir, page) = (self.cache_dir.clone(), self.page.clone());
        cx.background_spawn(async move { cache::save_page(&dir, &page, 0, &content) })
            .detach();
    }

    /// Goes on with a title once its marks are here. Without them it would start at its beginning.
    pub(super) fn with_marks(
        &mut self,
        item: Item,
        window: &mut Window,
        cx: &mut Context<Self>,
        run: impl FnOnce(&mut Self, Item, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let client = self
            .client
            .clone()
            .filter(|_| browse::lacks_marks(&item) && !self.is_away());
        self.stop_opening();
        let Some(client) = client else {
            return run(self, item, window, cx);
        };
        let task = cx.background_spawn(async move { client.item(&item.id) });
        self.marks.opening = Some(cx.spawn_in(window, async move |this, cx| {
            let item = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.stop_opening();
                match item {
                    Ok(item) => run(app, item, window, cx),
                    Err(e) => app.notice = e.to_string(),
                }
                cx.notify();
            });
        }));
        self.notice = t!("Loading...").into();
        cx.notify();
    }

    /// Something else plays now, so nothing may take its place later.
    pub(super) fn stop_opening(&mut self) {
        if self.marks.opening.take().is_some() && self.notice == t!("Loading...") {
            self.notice.clear();
        }
    }

    /// Takes the content of the part that starts there, if it is here.
    pub(super) fn take_next(&mut self, start: usize) -> Option<Content> {
        self.next.as_mut().filter(|next| next.start == start)?.content.take()
    }

    /// How many titles of the list the page shows.
    pub(super) fn part_size(&self) -> usize {
        match self.page {
            Page::Library(..) => browse::PAGE_SIZE,
            Page::Guide(_) if has_long_guide() => browse::PAGE_SIZE,
            Page::Guide(_) => browse::GUIDE_CHANNELS,
            _ => browse::SHORT_PAGE,
        }
    }

    /// Goes to the next or the previous part of a long list.
    pub(super) fn turn(&mut self, is_next: bool, cx: &mut Context<Self>) {
        let size = self.part_size();
        self.offset = if is_next {
            self.offset + size
        } else {
            self.offset.saturating_sub(size)
        };
        let view = self.take_next(self.offset).map(|content| View {
            content,
            aimed: self.aimed,
            ..Default::default()
        });
        self.load(view, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{AGAIN, Item, Marks, Search, TOO_LONG, UserData, take};

    fn load(running: &[(&str, bool)], shown: &[&str], ahead: &[&str], loads: bool) -> Vec<String> {
        let mut pending = running
            .iter()
            .map(|(url, is_ahead)| ((*url).to_owned(), *is_ahead))
            .collect();
        take(&mut pending, shown.iter().copied(), ahead.iter().copied(), loads)
    }

    #[test]
    fn the_screen_comes_first() {
        assert_eq!(
            load(&[], &["a", "b", "c", "d", "e", "f"], &["x"], false),
            ["a", "b", "c", "d", "e"]
        );
        // The next screen waits for the last picture of this one.
        assert_eq!(load(&[("a", false)], &["a", "b", "b"], &["w", "x"], false), ["b"]);
        assert!(load(&[("a", false)], &["a"], &["w", "x"], false).is_empty());
        assert_eq!(
            load(
                &[("w", true), ("x", true), ("y", true), ("z", true)],
                &["a", "b"],
                &["v"],
                false
            ),
            ["a"]
        );
    }

    #[test]
    fn a_page_that_loads_leaves_the_server_its_time() {
        assert_eq!(load(&[], &[], &["w", "x"], true), ["w"]);
        assert!(load(&[("w", true)], &[], &["x"], true).is_empty());
        assert_eq!(load(&[("w", true)], &["a", "b"], &["x"], true), ["a", "b"]);
    }

    #[test]
    fn marks_come_for_the_window_first() {
        let title = |n: usize, is_folder: bool| {
            let item = serde_json::json!({"Id": n.to_string(), "IsFolder": is_folder});
            serde_json::from_value::<Item>(item).unwrap()
        };
        let ends = |ids: Vec<String>| (ids.first().cloned(), ids.last().cloned(), ids.len());
        let end = |n: usize| Some(n.to_string());
        let shows: Vec<_> = (0..100).map(|n| title(n, true)).collect();
        let mut marks = Marks {
            left: shows.iter().map(|item| item.id.clone()).collect(),
            ..Default::default()
        };
        let first = marks.next(shows.iter(), 60);
        assert_eq!(ends(first.clone()), (end(60), end(83), 24));
        marks.take(&first);
        assert_eq!(ends(marks.next(shows.iter(), 60)), (end(84), end(31), 48));
        // The titles that have left the page are nobody's business.
        assert!(marks.next([].iter(), 0).is_empty());
        // Films cost the server little.
        let films: Vec<_> = (0..300).map(|n| title(n, false)).collect();
        marks.left = films.iter().map(|item| item.id.clone()).collect();
        assert_eq!(ends(marks.next(films.iter(), 0)), (end(0), end(99), 100));
        // A server that needs too long for so many gets fewer, and it stays like that.
        marks.left = shows.iter().map(|item| item.id.clone()).collect();
        let [first, second, third] = AGAIN;
        let waits = [(); 5].map(|()| (marks.fail(&[], TOO_LONG * 2, true), marks.next(shows.iter(), 0).len()));
        assert_eq!(waits, [(first, 24), (second, 12), (third, 6), (third, 4), (third, 4)]);
        marks.take(&[]);
        // The network is gone for a moment.
        let asked = marks.next(shows.iter(), 0);
        let now = std::time::Duration::ZERO;
        assert_eq!([(); 2].map(|()| marks.fail(&asked, now, true)), [first, second]);
        assert_eq!(marks.next(shows.iter(), 0), asked);
        // With titles that the server cannot count the others go on.
        marks.fail(&asked, now, false);
        assert_eq!(ends(marks.next(shows.iter(), 0)), (end(4), end(7), 4));
        marks.left.retain(|id| asked.contains(id));
        assert_eq!(marks.next(shows.iter(), 0), asked);
        // The user has marked one meanwhile, so the answer about it does not count.
        marks.note(&[UserData {
            item_id: asked[1].clone(),
            ..Default::default()
        }]);
        marks.take(&asked);
        assert_eq!(marks.next(shows.iter(), 0), asked[1..2]);
    }

    #[test]
    fn a_search_that_nobody_waits_for_ends() {
        let client = jfc_core::api::Client::new("http://192.0.2.1", "test").unwrap();
        let search = |is_done| Search {
            client: client.clone(),
            is_done,
        };
        drop(search(true));
        assert!(!client.is_closed());
        drop(search(false));
        assert!(client.is_closed());

        // The next one ends the one that is not done, and has other connections.
        let (mut last, mut kept) = (None, None);
        let first = Search::start(&mut last, &mut kept, &client);
        let second = Search::start(&mut last, &mut kept, &client);
        assert!(first.is_closed() && !second.is_closed());
        // It keeps the ones of a search that is done.
        last.as_mut().unwrap().is_done = true;
        let third = Search::start(&mut last, &mut kept, &client);
        assert!(!third.is_closed());
        last = None;
        assert!(last.is_none() && second.is_closed() && third.is_closed());
    }

    #[test]
    fn one_thread_stays_free_for_the_screen() {
        assert_eq!(load(&[], &[], &["v", "w", "x", "y", "z"], false), ["v", "w", "x", "y"]);
        let running = [("v", true), ("w", true), ("x", true), ("y", true)];
        assert!(load(&running, &[], &["z"], false).is_empty());
        assert_eq!(load(&running, &["a"], &["z"], false), ["a"]);
        // A picture that has come onto the screen is not loaded twice.
        assert!(load(&running, &["x"], &["z"], false).is_empty());
    }
}
