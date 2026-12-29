//! Loads the pictures on the screen, and what the user sees next.

use super::*;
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

/// A search that somebody waits for. Its requests end when nobody does any more.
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

/// Picks what the free threads load.
fn take<'a>(
    pending: &mut HashMap<String, bool>,
    shown: impl Iterator<Item = &'a str>,
    ahead: impl Iterator<Item = &'a str>,
) -> Vec<String> {
    let mut taken = Vec::new();
    let urls = shown.map(|url| (url, false)).chain(ahead.map(|url| (url, true)));
    for (url, is_ahead) in urls {
        let count = pending.values().filter(|is_ahead| **is_ahead).count();
        if pending.len() >= THREADS || (is_ahead && count + 1 >= THREADS) {
            break;
        }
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

    pub(super) fn start_search(&mut self, client: &Client) -> Client {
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
        for url in take(pending, shown.clone(), ahead.filter(is_missing)) {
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
        let task = cx.background_spawn(async move {
            let Page::Images(id) = &page else {
                return page.load(&client, start, &settings.ui, |_| true);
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

    fn take_part(&mut self, start: usize, answer: jfc_core::api::Result<Content>, cx: &mut Context<Self>) {
        self.next = None;
        let is_joined = self.tv_form().is_some() || self.is_grid();
        let content = match answer {
            Ok(content) if is_joined => {
                self.tv_join(content, start);
                if self.lines.error.take().is_some_and(|error| error == self.notice) {
                    self.notice.clear();
                }
                self.requests.borrow_mut().done.clear();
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
    use super::{Search, take};

    fn load(running: &[(&str, bool)], shown: &[&str], ahead: &[&str]) -> Vec<String> {
        let mut pending = running
            .iter()
            .map(|(url, is_ahead)| ((*url).to_owned(), *is_ahead))
            .collect();
        take(&mut pending, shown.iter().copied(), ahead.iter().copied())
    }

    #[test]
    fn the_screen_comes_first() {
        assert_eq!(
            load(&[], &["a", "b", "c", "d", "e", "f"], &["x"]),
            ["a", "b", "c", "d", "e"]
        );
        assert_eq!(
            load(&[("a", false)], &["a", "b", "b"], &["w", "x", "y", "z"]),
            ["b", "w", "x", "y"]
        );
        assert_eq!(
            load(
                &[("w", true), ("x", true), ("y", true), ("z", true)],
                &["a", "b"],
                &["v"]
            ),
            ["a"]
        );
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
        assert_eq!(load(&[], &[], &["v", "w", "x", "y", "z"]), ["v", "w", "x", "y"]);
        let running = [("v", true), ("w", true), ("x", true), ("y", true)];
        assert!(load(&running, &[], &["z"]).is_empty());
        assert_eq!(load(&running, &["a"], &["z"]), ["a"]);
        // A picture that has come onto the screen is not loaded twice.
        assert!(load(&running, &["x"], &["z"]).is_empty());
    }
}
