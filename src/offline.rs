//! The downloads of the account that is signed in, and what the app shows while the server does not answer.
use super::*;
use gpui_kit::{assets::IconName, component::Icon};
use jfc_core::{
    api::{Error, User, UserPolicy},
    offline::{Closing, Offline, State, Watch},
    store::Placement,
};

/// From one question to the server to the next while it does not answer.
const AGAIN: [Duration; 3] = [
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(60),
];

pub(super) const NOT_HERE: &str = texts!("This is not on this device, and the server does not answer.");

#[derive(Default)]
pub(super) struct Downloads {
    /// None if nobody is signed in or if the folder cannot be used.
    pub(super) store: Option<Offline>,
    away: Option<Away>,
    /// The ones of the account before.
    pub(super) closing: Option<Closing>,
}

/// The server does not answer.
struct Away {
    /// When it is asked again.
    due: Instant,
    tries: usize,
    asking: Option<Task<()>>,
    /// It is back and does not know the session any more.
    is_refused: bool,
}

impl Downloads {
    pub(super) fn watch(&self) -> Option<Watch> {
        self.store.as_ref().map(Offline::watch)
    }
}

impl Away {
    fn new(now: Instant) -> Self {
        Self {
            due: now + AGAIN[0],
            tries: 0,
            asking: None,
            is_refused: false,
        }
    }

    /// It has still not answered. While it starts it says so, and then it is there soon.
    fn fail(&mut self, now: Instant, is_starting: bool) {
        if is_starting {
            self.tries = 0;
        } else {
            self.tries += 1;
        }
        self.due = now + AGAIN[self.tries.min(AGAIN.len() - 1)];
        self.asking = None;
    }
}

/// What the account may do without the server.
fn away_policy() -> UserPolicy {
    UserPolicy {
        enable_media_playback: true,
        sync_play_access: "None".into(),
        ..Default::default()
    }
}

/// The entries of the header that work without the server.
pub(super) fn shortcut(label: &'static str, glyph: IconName) -> Option<(&'static str, IconName, Placement)> {
    matches!(label, "Home" | "Settings").then_some((label, glyph, Placement::Text))
}

/// Opens the downloads of an account. The last ones have to be closed before, because both would write the same files.
pub(super) fn open(store: &Store, server: &Server, before: Option<Closing>) -> Option<Offline> {
    if let Some(before) = before {
        before.wait(REPORT_WAIT);
    }
    let dir = jfc_core::store::download_dir().ok()?;
    Offline::open(&dir, store.dir(), &server.id, &server.user_id).ok()
}

fn here(store: &Offline) -> Vec<Item> {
    let titles = store.titles().into_iter().filter(|title| title.state == State::Done);
    titles.map(|title| title.as_item()).collect()
}

fn sort_by_name(items: &mut [Item]) {
    items.sort_by_key(|item| item.sort_name.as_ref().unwrap_or(&item.name).to_lowercase());
}

/// The episode after the last one that was watched, or the first one that was not.
fn next_up(episodes: &[Item]) -> Option<&Item> {
    let after = episodes.iter().rposition(|item| item.user_data.played);
    let regular = |item: &&Item| item.parent_index_number != Some(0) && !item.user_data.played;
    let rest = &episodes[after.map_or(0, |at| at + 1)..];
    rest.iter().find(regular).or_else(|| episodes.iter().find(regular))
}

/// What is left of a show, a season or an album when only `items` of it are here.
fn with_only(mut parent: Item, items: &[&Item]) -> Item {
    let left = items.iter().filter(|item| !item.user_data.played).count();
    parent.user_data.unplayed_item_count = Some(left as i64);
    parent.user_data.played = left == 0;
    parent.child_count = Some(items.len() as i64);
    parent
}

pub(super) fn season_episodes(store: &Offline, series: &str, season: &str) -> Vec<Item> {
    let mut episodes = store.episodes(series);
    episodes.retain(|item| item.season_id.as_deref() == Some(season));
    for episode in &mut episodes {
        episode.overview = episode.overview.take().map(browse::overview_text);
    }
    episodes
}

/// The titles in a show, a season, an album or a playlist that are here.
pub(super) fn titles_in(store: &Offline, parent: &Item) -> Vec<Item> {
    match parent.kind.as_str() {
        "Series" => store.episodes(&parent.id),
        "Season" => season_episodes(store, parent.series_id.as_deref().unwrap_or_default(), &parent.id),
        _ => list_of(store, parent, &here(store)),
    }
}

/// What of `titles` is in an album or a playlist.
fn list_of(store: &Offline, parent: &Item, titles: &[Item]) -> Vec<Item> {
    if parent.kind == "Playlist" {
        let order = store.parent(&parent.id).map(|parent| parent.order.clone());
        let find = |id: &String| titles.iter().find(|item| item.id == *id).cloned();
        return order.iter().flatten().filter_map(find).collect();
    }
    let songs = titles.iter().filter(|item| item.album_id.as_ref() == Some(&parent.id));
    let mut songs: Vec<_> = songs.cloned().collect();
    songs.sort_by_key(|item| (item.parent_index_number, item.index_number));
    songs
}

pub(super) fn next_episode(store: &Offline, item: &Item) -> Option<Item> {
    next_up(&titles_in(store, item)).cloned()
}

/// Every show, album or playlist with what of `here` is in it.
fn parents(store: &Offline, kind: &str, here: &[Item]) -> Vec<(Item, Vec<Item>)> {
    let parents = store.parents().into_iter().map(|parent| store.with_marks(&parent.item));
    let parents = parents.filter(|item| item.kind == kind).map(|item| {
        let titles = match kind {
            "Series" => store.episodes(&item.id),
            _ => list_of(store, &item, here),
        };
        let shown = match kind {
            "Playlist" => item,
            _ => with_only(item, &titles.iter().collect::<Vec<_>>()),
        };
        (shown, titles)
    });
    parents.filter(|(_, titles)| !titles.is_empty()).collect()
}

/// Home with nothing but the downloads. The rows of the user come first.
fn home(store: &Offline, sections: &[String]) -> Content {
    let titles = here(store);
    let shows = parents(store, "Series", &titles);
    let last = |item: &Item| item.user_data.last_played();
    let started = |kind: &str| {
        let is_it = |item: &&Item| item.media_type == kind && item.user_data.playback_position_ticks > 0;
        let mut items: Vec<_> = titles.iter().filter(is_it).cloned().collect();
        items.sort_by_key(|item| std::cmp::Reverse(last(item)));
        items
    };
    // The place of "My Media" stays, because the first row has the libraries.
    let mut rows = vec![("My Media".to_owned(), Vec::new())];
    for section in sections {
        match section.as_str() {
            "resume" => rows.push(("Continue Watching".into(), started("Video"))),
            "resume_audio" => rows.push(("Continue Listening".into(), started("Audio"))),
            "next_up" => {
                let next = |(_, episodes): &(Item, Vec<Item>)| {
                    let next = next_up(episodes).filter(|item| item.user_data.playback_position_ticks == 0)?;
                    Some((episodes.iter().filter_map(last).max(), next.clone()))
                };
                let mut next: Vec<_> = shows.iter().filter_map(next).collect();
                next.sort_by_key(|(last, _)| std::cmp::Reverse(*last));
                rows.push(("Next Up".into(), next.into_iter().map(|(_, item)| item).collect()));
            }
            _ => {}
        }
    }
    let of_kind = |kinds: &[&str]| {
        let items = titles.iter().filter(|item| kinds.contains(&item.kind.as_str()));
        items.cloned().collect::<Vec<_>>()
    };
    let known = |kind: &str| {
        parents(store, kind, &titles)
            .into_iter()
            .map(|(item, _)| item)
            .collect::<Vec<_>>()
    };
    let albums = known("MusicAlbum");
    let mut music = of_kind(&["Audio"]);
    music.retain(|song| !albums.iter().any(|album| song.album_id.as_ref() == Some(&album.id)));
    music.splice(0..0, albums);
    for (name, mut items) in [
        (texts!("Movies"), of_kind(&["Movie"])),
        (texts!("Shows"), shows.into_iter().map(|(item, _)| item).collect()),
        (texts!("Videos"), of_kind(&["Video", "MusicVideo", "Trailer"])),
        (texts!("Music"), music),
        (texts!("Audiobooks"), of_kind(&["AudioBook"])),
        (texts!("Playlists"), known("Playlist")),
    ] {
        sort_by_name(&mut items);
        rows.push((name.into(), items));
    }
    Content {
        rows,
        is_from_disk: true,
        ..Default::default()
    }
}

/// The page of a title, with what is here of it.
fn details(store: &Offline, id: &str) -> Option<Content> {
    let title = store.title(id).filter(|title| title.state == State::Done);
    let mut item = match title {
        Some(title) => title.as_item(),
        None => {
            let item = store.with_marks(&store.parent(id)?.item);
            let titles = titles_in(store, &item);
            (!titles.is_empty()).then(|| with_only(item, &titles.iter().collect::<Vec<_>>()))?
        }
    };
    item.overview = item.overview.take().map(browse::overview_text);
    let mut content = Content::default();
    if let Some(original) = item.original_title.as_deref()
        && kakasi::is_japanese(original) != kakasi::IsJapanese::False
    {
        content.romaji = Some(kakasi::convert(original).romaji);
    }
    let titles = titles_in(store, &item);
    match item.kind.as_str() {
        "Series" => {
            content
                .rows
                .extend(next_up(&titles).map(|next| ("Next Up".into(), vec![next.clone()])));
            let mut seasons: Vec<_> = store.parents().iter().map(|parent| parent.item.clone()).collect();
            seasons.retain(|season| season.kind == "Season" && season.series_id.as_deref() == Some(id));
            seasons.sort_by_key(|season| season.index_number);
            let seasons = seasons.into_iter().filter_map(|mut season| {
                let is_in = |episode: &&Item| episode.season_id.as_ref() == Some(&season.id);
                let episodes: Vec<_> = titles.iter().filter(is_in).collect();
                season.series_primary_image_tag = item.image_tags.get("Primary").cloned();
                (!episodes.is_empty()).then(|| with_only(season, &episodes))
            });
            content.rows.push(("Seasons".into(), seasons.collect()));
        }
        "Season" => content.rows.push(("Episodes".into(), titles)),
        "Episode" => {
            let [series, season] = [&item.series_id, &item.season_id].map(|id| id.as_deref().unwrap_or_default());
            let episodes = season_episodes(store, series, season);
            let name = item.season_name.clone().filter(|name| !name.trim().is_empty());
            let name = name.unwrap_or_else(|| "this season".into());
            content.rows.push((format!("More from {name}"), episodes));
        }
        "MusicAlbum" => content.rows.push(("Tracks".into(), titles)),
        "Playlist" => content.rows.push(("Playlist".into(), titles)),
        _ => {}
    }
    content.item = Some(item);
    Some(content)
}

/// What an entry of the menu does with titles that are here.
pub(super) fn queue(store: &Offline, label: &str, items: Vec<Item>, is_page: bool) -> Option<media::Dialog> {
    let first = items.first()?;
    if label == "Media Info" {
        return Some(media::Dialog::Info(Box::new(store.title(&first.id)?.as_item())));
    }
    if label == "Resume"
        && let Some(next) = next_episode(store, first)
    {
        return Some(media::Dialog::Queue(vec![next]));
    }
    let mut queue = Vec::new();
    if is_page && label == "Play all from here" {
        queue = store.episodes(first.series_id.as_deref()?);
        queue.retain(|item| item.season_id == first.season_id);
        let at = queue.iter().position(|item| item.id == first.id)?;
        queue.drain(..at);
    } else {
        for item in items {
            match store.title(&item.id).filter(|title| title.state == State::Done) {
                Some(title) => queue.push(title.as_item()),
                None => queue.extend(titles_in(store, &item)),
            }
        }
    }
    (!queue.is_empty()).then_some(media::Dialog::Queue(queue))
}

/// A page from the downloads. None if only the server has it.
pub(super) fn page(store: &Offline, page: &Page, sections: &[String]) -> Option<Content> {
    match page {
        Page::Home => Some(home(store, sections)),
        Page::Details(id) => details(store, id),
        Page::Settings => Some(Content {
            rows: vec![("My Media".into(), Vec::new())],
            ..Default::default()
        }),
        _ => None,
    }
}

impl Desktop {
    /// The line that says why Home has only the downloads.
    pub(super) fn away_strip(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let away = self.downloads.away.as_ref().filter(|_| self.page == Page::Home)?;
        let settings = self.store.get();
        let name = settings.active().map(|server| server.name.trim()).unwrap_or_default();
        let text = match name {
            "" => t!("The server does not answer. These are your downloads.").to_owned(),
            name => t!("%{name} does not answer. These are your downloads.", name = name),
        };
        let icon = Icon::new(IconName::CloudOff).size_5().text_color(rgb(0xffb86b));
        let button = ui::button(
            "ask-server",
            if away.asking.is_some() {
                t!("Connecting...")
            } else {
                t!("Try again")
            },
        );
        // On a phone it has three lines.
        let is_narrow = window.viewport_size().width / window.rem_size() < 43.;
        let text = div()
            .flex_1()
            .min_w_0()
            .when(is_narrow, |d| d.py_2().text_size(rems(0.9)).line_height(relative(1.35)))
            .child(text);
        Some(
            div()
                .flex()
                .items_center()
                .gap_3()
                .px(margin(window.rem_size() * 2., TV_SIDE))
                .py_1()
                .bg(rgb(0x202124))
                .child(icon.flex_shrink_0())
                .child(text)
                .child(
                    button
                        .h_8()
                        .text_sm()
                        .flex_shrink_0()
                        .on_click(cx.listener(|app, _, _, cx| app.ask_server(cx))),
                ),
        )
    }

    pub(super) fn is_away(&self) -> bool {
        self.downloads.away.is_some()
    }

    /// The downloads, if they have to do because the server does not answer.
    pub(super) fn away_store(&self) -> Option<Offline> {
        self.downloads.store.clone().filter(|_| self.is_away())
    }

    /// Somebody has signed in, or would have if the server had answered.
    pub(super) fn open_downloads(&mut self, client: &Client, store: Option<Offline>, is_away: bool) {
        self.downloads = Downloads {
            store,
            away: is_away.then(|| Away::new(Instant::now())),
            closing: None,
        };
        if let Some(store) = &self.downloads.store {
            store.show_pictures(client);
            store.connect((!is_away).then_some(client));
        }
        if is_away {
            self.policy = away_policy();
        }
    }

    /// Lets go of the downloads. The files stay.
    pub(super) fn close_downloads(&mut self) {
        let store = std::mem::take(&mut self.downloads).store;
        self.downloads.closing = store.map(Offline::close);
    }

    /// Tells the server what was watched here, and asks what was watched elsewhere. Home does not wait for that.
    pub(super) fn meet_downloads(&mut self, cx: &mut Context<Self>) {
        let Some((client, store)) = self.client.clone().zip(self.downloads.store.clone()) else {
            return;
        };
        let has_marks = !store.marks().is_empty();
        if self.is_away() || (store.titles().is_empty() && !has_marks) {
            return;
        }
        let account = self.cache_dir.clone();
        let task = cx.background_spawn(async move { store.meet(&client) });
        cx.spawn(async move |this, cx| {
            let has_met = task.await.is_ok();
            let _ = this.update(cx, |app, _| {
                if has_met && has_marks && Arc::ptr_eq(&account, &app.cache_dir) {
                    app.live_miss(Duration::ZERO);
                }
            });
        })
        .detach();
    }

    /// The server has not answered. Says whether the app goes on with the downloads.
    pub(super) fn lose_server(&mut self) -> bool {
        let Some(store) = self.downloads.store.as_ref().filter(|store| store.has_titles()) else {
            return false;
        };
        if !self.is_away() {
            store.connect(None);
            if let Some(client) = &self.client {
                client.set_away(true);
            }
            self.policy = away_policy();
            self.downloads.away = Some(Away::new(Instant::now()));
        }
        true
    }

    /// The page that is open could not be loaded. Loads it from the downloads if they have it.
    pub(super) fn goes_on_here(&mut self, cx: &mut Context<Self>) -> bool {
        let was_away = self.is_away();
        if !self.lose_server() || was_away {
            return false;
        }
        cx.notify();
        let is_here = match &self.page {
            Page::Home => true,
            Page::Details(id) => self
                .downloads
                .store
                .as_ref()
                .is_some_and(|store| details(store, id).is_some()),
            _ => false,
        };
        if is_here {
            self.reload(cx);
        }
        is_here
    }

    /// The live connection says that the session is over. The router of another network can have said that, so with downloads
    /// the app goes on and asks the server itself.
    pub(super) fn doubts_server(&mut self, cx: &mut Context<Self>) -> bool {
        self.goes_on_here(cx);
        self.ask_server(cx);
        self.is_away()
    }

    /// The version of a title that is here.
    pub(super) fn version_here(&self, id: &str) -> Option<String> {
        let title = self.downloads.store.as_ref()?.title(id)?;
        (title.state == State::Done).then(|| title.source.id.clone())
    }

    /// Asks the server whether it is back.
    pub(super) fn ask_server(&mut self, cx: &mut Context<Self>) {
        let Some((client, store)) = self.client.clone().zip(self.away_store()) else {
            return;
        };
        let Some(away) = &mut self.downloads.away else { return };
        if away.asking.is_some() {
            return;
        }
        let account = self.cache_dir.clone();
        let task = cx.background_spawn(async move { store.meet(&client.probe()) });
        away.asking = Some(cx.spawn(async move |this, cx| {
            let answer = task.await;
            let _ = this.update(cx, |app, cx| {
                if !Arc::ptr_eq(&account, &app.cache_dir) {
                    return;
                }
                match answer {
                    Ok(user) => app.find_server_again(user, cx),
                    Err(error) => {
                        if let Some(away) = &mut app.downloads.away {
                            let is_starting = matches!(error, Error::Server { status: 503, .. });
                            away.fail(Instant::now(), is_starting);
                            away.is_refused = error == Error::Unauthorized;
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn find_server_again(&mut self, user: User, cx: &mut Context<Self>) {
        self.downloads.away = None;
        let Some(client) = &self.client else { return };
        client.set_away(false);
        if let Some(store) = &self.downloads.store {
            store.connect(Some(client));
        }
        self.avatar = client.user_image_url(&user);
        self.policy = user.policy;
        // A new connection tells the server what this device can do.
        self.remote = None;
        self.live_again();
        // The libraries are not known without the server.
        self.sync_home(None, cx);
    }

    pub(super) fn offline_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(away) = &self.downloads.away else { return };
        if away.is_refused {
            self.shortcut("Select Server", window, cx);
            self.notice = t!("Session expired").into();
        } else if away.asking.is_none() && away.due <= Instant::now() {
            self.ask_server(cx);
        }
    }

    /// The connection of the app is there again, and maybe the server too.
    pub(super) fn meet_again(&mut self) {
        self.send_marks();
        if let Some(away) = &mut self.downloads.away {
            away.due = Instant::now();
        }
    }

    /// Sends what was watched here while the server was away for a moment. The app may not have noticed that.
    fn send_marks(&self) {
        let Some((client, store)) = self.client.clone().zip(self.downloads.store.clone()) else {
            return;
        };
        if !store.marks().is_empty() {
            std::thread::spawn(move || store.send_marks(&client));
        }
    }

    /// Keeps what the server has said about titles that are here, for the time without it.
    pub(super) fn keep_marks(&self, marks: &[UserData]) {
        let Some(store) = self.downloads.store.as_ref().filter(|_| !self.is_away()) else {
            return;
        };
        let is_known = |mark: &UserData| store.title(&mark.item_id).is_some() || store.parent(&mark.item_id).is_some();
        let marks: Vec<_> = marks.iter().filter(|mark| is_known(mark)).cloned().collect();
        if !marks.is_empty() {
            let store = store.clone();
            std::thread::spawn(move || store.heard(&marks));
        }
    }

    /// Marks a title here, to tell the server later. False if it is not here.
    pub(super) fn mark_here(&mut self, id: &str, favorite: bool, value: bool, cx: &mut Context<Self>) -> bool {
        let Some(store) = self.downloads.store.clone() else {
            return false;
        };
        let title = store.title(id).map(|title| title.item.clone());
        let Some(item) = title.or_else(|| Some(store.parent(id)?.item.clone())) else {
            return false;
        };
        let result = if favorite {
            store.set_favorite(&item, value)
        } else if store.title(id).is_some() {
            store.set_played(&item, value)
        } else {
            let titles = titles_in(&store, &item);
            titles.iter().try_for_each(|item| store.set_played(item, value))
        };
        if let Err(error) = result {
            self.notice = error.to_string();
        }
        self.refresh(cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Away, Duration, Instant, Item, next_up};

    fn episode(id: &str, season: i32, number: i32, played: bool) -> Item {
        serde_json::from_value(serde_json::json!({
            "Id": id, "Type": "Episode", "ParentIndexNumber": season, "IndexNumber": number,
            "UserData": {"Played": played}
        }))
        .unwrap()
    }

    #[test]
    fn the_next_episode_comes_after_the_last_watched_one() {
        let next = |episodes: &[Item]| next_up(episodes).map(|item| item.id.clone());
        let mut show = vec![
            episode("special", 0, 1, false),
            episode("a", 1, 1, false),
            episode("b", 1, 2, true),
            episode("d", 1, 4, false),
        ];
        assert_eq!(next(&show).as_deref(), Some("d"));
        show[3].user_data.played = true;
        assert_eq!(next(&show).as_deref(), Some("a"));
        show[1].user_data.played = true;
        assert_eq!(next(&show), None);
    }

    #[test]
    fn a_server_that_is_away_is_asked_less_and_less_often() {
        let start = Instant::now();
        let mut away = Away::new(start);
        assert_eq!(away.due - start, Duration::from_secs(10));
        let waits = [30, 60, 60].map(Duration::from_secs);
        for wait in waits {
            away.fail(start, false);
            assert_eq!(away.due - start, wait);
        }
        away.fail(start, true);
        assert_eq!(away.due - start, Duration::from_secs(10));
    }
}
