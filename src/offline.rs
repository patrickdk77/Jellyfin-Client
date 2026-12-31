//! The downloads of the account that is signed in, and what the app shows while the server does not answer.
use super::*;
use gpui_kit::{assets::IconName, component::Icon};
use jfc_core::{
    api::{Error, User, UserPolicy},
    offline::{Closing, Offline, State, WaitsFor, Watch, has_downloads, move_all},
    store::{Placement, Playback},
};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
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
    pub(super) overview: downloads::Overview,
    /// What the page shows.
    pub(super) shown: Option<downloads::Shown>,
    looking: Option<Task<()>>,
    looked: Option<Instant>,
    /// Something has changed that the overview does not have yet.
    is_new: bool,
    /// The folder is not there, like one on a disk that is not connected.
    pub(super) gone: Option<PathBuf>,
    /// How far they are on the way to another folder.
    pub(super) moving: Option<String>,
    opening: Option<Task<()>>,
    /// The next episodes of the shows have to be looked after.
    is_behind: bool,
    /// The title that played at the last look.
    played: Option<String>,
    /// Where they are.
    dir: Option<PathBuf>,
    /// Signing out deletes them.
    is_deleted: bool,
    /// Folders from before that are not there. When one is back, the rest of the downloads comes along.
    missing: Vec<PathBuf>,
    /// Some are still in another folder.
    has_rest: bool,
    /// What the user has asked for, in its order. The disk can be slow, so the page does not wait for it.
    changes: Vec<Change>,
    changing: Option<Task<()>>,
    /// One of the changes is about the next episodes of a show.
    is_about_shows: bool,
}

/// Changes the downloads, and can have something to say to the user afterwards.
type Change = Box<dyn FnOnce(&Offline) -> std::io::Result<Option<String>> + Send>;

/// The downloads as `open` has found them.
#[derive(Default)]
pub(super) struct Opened {
    store: Option<Offline>,
    /// Where they are.
    dir: Option<PathBuf>,
    gone: Option<PathBuf>,
    problem: Option<String>,
    /// Folders from before that are not there. Some downloads can still be in them.
    missing: Vec<PathBuf>,
    /// Some are still in another folder.
    has_rest: bool,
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

/// The entries of the header without the server.
pub(super) const SHORTCUTS: [(&str, IconName, Placement); 3] = [
    (texts!("Home"), IconName::House, Placement::Text),
    (texts!("Downloads"), IconName::Download, Placement::Text),
    (texts!("Settings"), IconName::Settings, Placement::Text),
];

/// The folder of the app in one that the user has chosen, so that its files do not lie between those of the user.
fn own_folder(picked: PathBuf) -> PathBuf {
    const NAME: &str = "Kasafin";
    if picked.file_name().is_some_and(|name| name == NAME) {
        picked
    } else {
        picked.join(NAME)
    }
}

impl Opened {
    pub(super) fn store(&self) -> Option<&Offline> {
        self.store.as_ref()
    }
}

/// The folder of the downloads, as the user wants it.
pub(super) fn folder(settings: &Settings) -> Option<PathBuf> {
    match settings.playback.download_folder.as_str() {
        "" => jfc_core::store::download_dir().ok(),
        dir => Some(dir.into()),
    }
}

/// Takes another folder for the downloads, or the one of the app if `dir` is empty. They still have to move out of the
/// one before, and out of others where some have stayed.
pub(super) fn choose_folder(settings: &mut Settings, dir: String) {
    let path = |settings: &Settings| folder(settings).map(|dir| dir.to_string_lossy().into_owned());
    let old = path(settings);
    settings.playback.download_folder = dir;
    let new = path(settings);
    let before = &mut settings.playback.download_folders_before;
    before.retain(|dir| Some(dir) != old.as_ref());
    before.extend(old);
    before.retain(|dir| Some(dir) != new.as_ref());
}

/// What happens with downloads that are still in a folder from before.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Moves {
    /// They wait until the first page is there, because it can take very long.
    Later,
    Now,
    /// The user has just chosen another folder.
    Chosen,
}

/// Opens the downloads of an account. The last ones have to be closed before, because both would write the same files.
/// `told` hears how far they are on the way to another folder.
pub(super) fn open(
    store: &Store,
    server: &Server,
    before: Option<Closing>,
    moves: Moves,
    told: &dyn Fn(usize, usize),
) -> Opened {
    if let Some(before) = before {
        before.wait(REPORT_WAIT);
    }
    let settings = store.get();
    let Some(mut dir) = folder(&settings) else {
        return Opened::default();
    };
    // The app makes its own folder. One that the user has chosen can be on a disk that is not connected. If it is there, a
    // new folder comes up on it.
    if moves == Moves::Chosen && dir.parent().is_some_and(Path::is_dir) {
        let _ = std::fs::create_dir_all(&dir);
    }
    let is_missing = |dir: &Path| !settings.playback.download_folder.is_empty() && !dir.is_dir();
    // The last one has the most.
    let old = settings
        .playback
        .download_folders_before
        .iter()
        .rev()
        .map(PathBuf::from);
    let (old, missing): (Vec<_>, Vec<_>) = old.partition(|old| old.is_dir());
    let mut opened = Opened {
        missing,
        ..Default::default()
    };
    if is_missing(&dir) {
        // They stay where they are until it is back.
    } else if moves == Moves::Later {
        opened.has_rest = !old.is_empty();
        if !has_downloads(&dir) {
            dir = old.into_iter().find(|old| has_downloads(old)).unwrap_or(dir);
        }
    } else {
        if !old.is_empty() {
            // The app can end at any point from here on, and the next start has to know all folders.
            let _ = store.flush();
        }
        for old in old {
            let Err(error) = move_all(&old, &dir, store.dir(), told) else {
                store.update(|s| forget_folder(&mut s.playback, &old));
                continue;
            };
            let text = match error.kind() {
                ErrorKind::StorageFull => {
                    t!("There is not enough room for your downloads. They stay where they are.")
                }
                // Another window can be about to move them when this one starts.
                ErrorKind::ResourceBusy if moves == Moves::Chosen => {
                    t!("Another window of the app uses your downloads. They stay where they are.")
                }
                _ => "",
            };
            if !text.is_empty() && !has_downloads(&dir) {
                store.update(|s| {
                    let is_own = jfc_core::store::download_dir().is_ok_and(|own| own == old);
                    forget_folder(&mut s.playback, &old);
                    s.playback.download_folder = if is_own {
                        String::new()
                    } else {
                        old.to_string_lossy().into_owned()
                    };
                });
                return Opened {
                    problem: Some(text.to_owned()),
                    ..open(store, server, None, Moves::Now, told)
                };
            }
            opened.problem.get_or_insert_with(|| {
                t!(
                    "Not all downloads could be moved: %{error}. The next start of the app goes on.",
                    error = error
                )
            });
        }
    }
    opened.store = Offline::open(&dir, store.dir(), &server.id, &server.user_id).ok();
    opened.dir = Some(dir.clone());
    if let Some(offline) = &opened.store {
        offline.set_limit(settings.playback.download_limit);
        offline.stop_all(settings.playback.downloads_stopped);
    }
    opened.gone = is_missing(&dir).then_some(dir);
    opened
}

/// Nothing is in this folder any more.
fn forget_folder(playback: &mut Playback, old: &Path) {
    playback.download_folders_before.retain(|dir| Path::new(dir) != old);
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
        // On a phone it belongs to the page, below the line at the top.
        let is_here = self.page == Page::Home && !self.is_on_phone();
        let away = self.downloads.away.as_ref().filter(|_| is_here)?;
        let text = self.away_words();
        let icon = Icon::new(IconName::CloudOff).size_5().text_color(signal(0xffb86b));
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
                .bg(panel(0x202124))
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

    pub(super) fn away_words(&self) -> String {
        let settings = self.store.get();
        match settings.active().map(|server| server.name.trim()).unwrap_or_default() {
            "" => t!("The server does not answer. These are your downloads.").to_owned(),
            name => t!("%{name} does not answer. These are your downloads.", name = name),
        }
    }

    pub(super) fn is_away(&self) -> bool {
        self.downloads.away.is_some()
    }

    /// Whether the page of a title can open. Without the server only the downloads have one.
    pub(super) fn can_open(&self, id: &str) -> bool {
        self.away_store()
            .is_none_or(|store| store.title(id).is_some() || store.parent(id).is_some())
    }

    /// Whether the app asks a server that is away right now. `None` if it is there.
    pub(super) fn is_asking_server(&self) -> Option<bool> {
        self.downloads.away.as_ref().map(|away| away.asking.is_some())
    }

    /// The downloads, if they have to do because the server does not answer.
    pub(super) fn away_store(&self) -> Option<Offline> {
        self.downloads.store.clone().filter(|_| self.is_away())
    }

    /// Whether the menu leads to the page with the downloads. If their folder is not there, only this page says why there
    /// are none.
    pub(super) fn has_downloads_page(&self) -> bool {
        let is_missing = self.downloads.gone.is_some() && self.policy.enable_content_downloading;
        is_missing || self.downloads.overview.has_any()
    }

    /// Somebody has signed in, or would have if the server had answered.
    pub(super) fn open_downloads(&mut self, client: &Client, opened: Opened, is_away: bool) {
        self.downloads = Downloads {
            store: opened.store,
            gone: opened.gone,
            away: is_away.then(|| Away::new(Instant::now())),
            missing: opened.missing,
            has_rest: opened.has_rest,
            is_new: true,
            is_behind: true,
            ..Default::default()
        };
        if let Some(video) = &mut self.video {
            video.use_downloads(self.downloads.watch());
        }
        if let Some(problem) = opened.problem {
            self.notice = problem;
        }
        if let Some(dir) = &opened.dir {
            downloads::CHOSEN
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone_from(dir);
        }
        // The user can have chosen another one since. Then they move once more.
        self.downloads.dir = opened.dir;
        if let Some(store) = &self.downloads.store {
            #[cfg(target_os = "android")]
            keeper::keep_running(store, self.store.clone());
            store.show_pictures(client);
            let may_load = !is_away && self.downloads.gone.is_none();
            store.connect(may_load.then_some(client));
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

    /// The same for somebody who signs out. What the server does not know yet goes first. The result is what is left to
    /// do before the session ends.
    pub(super) fn leave_downloads(&mut self) -> impl FnOnce(&Client) + Send + 'static {
        let (deletes, store) = (self.downloads.is_deleted, self.downloads.store.clone());
        self.close_downloads();
        move |client| {
            let Some(store) = store else { return };
            store.wait_alone(REPORT_WAIT);
            let _ = store.send_marks(client);
            if deletes {
                let _ = store.clear();
            }
        }
    }

    /// What waits until the first page is there: the rest of a move, and what was watched here and elsewhere.
    pub(super) fn begin_downloads(&mut self, cx: &mut Context<Self>) {
        if self.downloads.has_rest {
            self.reopen_downloads(Moves::Now, cx);
        } else {
            self.meet_downloads(cx);
        }
    }

    /// Tells the server what was watched here, and asks what was watched elsewhere.
    fn meet_downloads(&mut self, cx: &mut Context<Self>) {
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
            Page::Libraries => self.phone_shows_downloads(),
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
        let Some(client) = self.client.clone() else { return };
        let (store, settings) = (self.downloads.store.clone(), self.store.get());
        let Some(away) = &mut self.downloads.away else { return };
        if away.asking.is_some() {
            return;
        }
        let account = self.cache_dir.clone();
        let task = cx.background_spawn(async move {
            let client = client.probe();
            match store {
                Some(store) => store.meet(&client),
                // They are on the way to another folder.
                None => client.me_at(settings.active().map_or("", |server| &server.id)),
            }
        });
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
        if let Some(store) = self.downloads.store.as_ref().filter(|_| self.downloads.gone.is_none()) {
            store.connect(Some(client));
        }
        self.downloads.is_behind = true;
        self.avatar = client.user_image_url(&user);
        self.policy = user.policy;
        // A new connection tells the server what this device can do.
        self.remote = None;
        self.live_again();
        // The libraries are not known without the server.
        self.sync_home(None, cx);
    }

    pub(super) fn offline_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_downloads(cx);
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
    pub(super) fn keep_marks(&mut self, marks: &[UserData]) {
        let Some(store) = self.downloads.store.clone().filter(|_| !self.is_away()) else {
            return;
        };
        let is_known = |mark: &UserData| store.title(&mark.item_id).is_some() || store.parent(&mark.item_id).is_some();
        let marks: Vec<_> = marks.iter().filter(|mark| is_known(mark)).cloned().collect();
        if !marks.is_empty() {
            self.downloads.is_behind = true;
            std::thread::spawn(move || store.heard(&marks));
        }
    }

    /// Looks at the downloads again when something has changed, and after the next episodes.
    fn follow_downloads(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.downloads.store.clone() else {
            return;
        };
        if self.downloads.changing.is_none() && !self.downloads.changes.is_empty() {
            self.do_changes(store.clone(), cx);
        }
        self.downloads.is_new |= store.changes().try_recv().is_ok();
        // The user has chosen another place in the settings.
        if self.downloads.moving.is_none() && self.downloads.dir != folder(&self.store.get()) {
            return self.reopen_downloads(Moves::Chosen, cx);
        }
        let is_due = |at: &Instant| at.elapsed() >= AGAIN[0];
        // A disk can be pulled out and put back at any time.
        let is_chosen = !self.store.get().playback.download_folder.is_empty();
        let can_change = is_chosen || !self.downloads.missing.is_empty();
        if can_change && self.downloads.looked.as_ref().is_none_or(is_due) {
            self.downloads.is_new = true;
        }
        if self.downloads.is_new && self.downloads.looking.is_none() {
            self.look(store.clone(), cx);
        }
        let playing = self
            .video
            .as_ref()
            .and_then(|video| video.session.as_ref()?.now_playing());
        let playing = playing.map(|now| now.item.id.clone());
        if playing != self.downloads.played {
            store.set_playing(playing.as_deref());
            self.downloads.played = playing.clone();
            self.downloads.is_behind = true;
        }
        let is_free = !self.is_away() && self.downloads.gone.is_none();
        if self.downloads.is_behind
            && is_free
            && let Some(client) = self.client.clone()
        {
            // While a title loads, the one before is still the last one that the user has seen.
            let is_between = self.video.is_some() && playing.is_none();
            self.downloads.is_behind = is_between;
            if !is_between && store.parents().iter().any(|parent| parent.keep.is_some()) {
                std::thread::spawn(move || store.refill(&client));
            }
        }
    }

    /// Changes the downloads for the user, in the order in which he asks for it.
    pub(super) fn change_downloads(
        &mut self,
        is_about_shows: bool,
        change: impl FnOnce(&Offline) -> std::io::Result<Option<String>> + Send + 'static,
    ) {
        self.downloads.changes.push(Box::new(change));
        self.downloads.is_about_shows |= is_about_shows;
    }

    fn do_changes(&mut self, store: Offline, cx: &mut Context<Self>) {
        let changes = std::mem::take(&mut self.downloads.changes);
        let is_about_shows = std::mem::take(&mut self.downloads.is_about_shows);
        let task = cx.background_spawn(async move {
            let results = changes.into_iter().map(|change| change(&store));
            results.collect::<Vec<_>>()
        });
        self.downloads.changing = Some(cx.spawn(async move |this, cx| {
            let results = task.await;
            let _ = this.update(cx, |app, cx| {
                app.downloads.changing = None;
                for result in results {
                    match result {
                        Ok(None) => {}
                        Ok(Some(text)) => app.notice = text,
                        Err(error) => app.notice = error.to_string(),
                    }
                }
                app.downloads.is_new = true;
                app.downloads.is_behind |= is_about_shows;
                cx.notify();
            });
        }));
    }

    /// Asks the disk what is there. That can take a while, so it is not done while the app draws.
    fn look(&mut self, store: Offline, cx: &mut Context<Self>) {
        let Some(dir) = folder(&self.store.get()) else { return };
        self.downloads.is_new = false;
        self.downloads.looked = Some(Instant::now());
        let open = match &self.page {
            Page::Downloads(open) => Some(open.clone()),
            _ => self.phone_shows_downloads().then_some(None),
        };
        let is_chosen = !self.store.get().playback.download_folder.is_empty();
        let missing = self.downloads.missing.clone();
        let task = cx.background_spawn(async move {
            let overview = downloads::Overview::of(&store, &dir);
            let shown = open.map(|open| downloads::Shown::of(&store, &overview, open));
            let is_gone = is_chosen && !dir.is_dir();
            let is_more = missing.iter().any(|dir| dir.is_dir());
            (overview, shown, is_gone.then_some(dir), is_more)
        });
        self.downloads.looking = Some(cx.spawn(async move |this, cx| {
            let (overview, shown, gone, is_more) = task.await;
            let _ = this.update(cx, |app, cx| {
                app.downloads.looking = None;
                app.downloads.overview = overview;
                app.downloads.shown = shown;
                let is_back = app.downloads.gone.is_some() || is_more && !app.plays_download();
                if gone.is_none() && is_back {
                    return app.reopen_downloads(Moves::Now, cx);
                }
                if gone.is_some() && app.downloads.gone.is_none() {
                    // Nothing may be written where the disk was.
                    if let Some(store) = &app.downloads.store {
                        store.connect(None);
                    }
                    app.downloads.gone = gone;
                }
                if !app.is_covered() {
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn look_at_downloads(&mut self) {
        self.downloads.is_new = true;
    }

    pub(super) fn look_after_episodes(&mut self) {
        self.downloads.is_behind = true;
    }

    pub(super) fn download_dir(&self) -> Option<PathBuf> {
        folder(&self.store.get())
    }

    /// Whether a file of the downloads plays.
    fn plays_download(&self) -> bool {
        let session = self.video.as_ref().and_then(|video| video.session.as_ref());
        session.is_some_and(|session| session.now_playing().is_some_and(|now| now.is_on_disk))
    }

    /// Closes the downloads and opens them again, in another folder or because their disk is back.
    pub(super) fn reopen_downloads(&mut self, moves: Moves, cx: &mut Context<Self>) {
        let settings = self.store.get();
        let (Some(server), Some(client)) = (settings.active().cloned(), self.client.clone()) else {
            return;
        };
        if self.downloads.moving.is_some() {
            return;
        }
        let is_away = self.is_away();
        // A video holds the file that it plays, and some systems do not let go of it.
        if let Some(session) = self.video.as_ref().and_then(|video| video.session.as_ref())
            && self.plays_download()
        {
            session.stop();
        }
        let away = self.downloads.away.take();
        self.close_downloads();
        self.downloads.away = away;
        self.downloads.moving = Some(t!("Opening your downloads").to_owned());
        let (store, closing, account) = (
            self.store.clone(),
            self.downloads.closing.take(),
            self.cache_dir.clone(),
        );
        let (steps, done) = flume::unbounded();
        let task = cx.background_spawn(async move {
            let told = |done: usize, all: usize| {
                let _ = steps.send(t!(
                    "Moving your downloads, %{done} of %{all} are done",
                    done = done,
                    all = all
                ));
            };
            open(&store, &server, closing, moves, &told)
        });
        self.downloads.opening = Some(cx.spawn(async move |this, cx| {
            while let Ok(text) = done.recv_async().await {
                let _ = this.update(cx, |app, cx| {
                    app.downloads.moving = Some(text);
                    cx.notify();
                });
            }
            let opened = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.client.is_none() || !Arc::ptr_eq(&account, &app.cache_dir) {
                    return;
                }
                app.open_downloads(&client, opened, is_away && app.is_away());
                app.meet_downloads(cx);
                if app.is_away() {
                    // The page has only what was here before.
                    app.refresh(cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Lets the user choose a folder. The downloads move there.
    pub(super) fn choose_download_folder(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("Keep downloads here").into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = match picker.await {
                Ok(Ok(Some(mut paths))) => paths.pop(),
                Ok(Ok(None)) => None,
                _ => {
                    let _ = this.update(cx, |app, cx| {
                        app.notice = t!("Could not open the folder picker").into();
                        cx.notify();
                    });
                    None
                }
            };
            let Some(picked) = picked else { return };
            let _ = this.update(cx, |app, cx| app.move_downloads(Some(own_folder(picked)), cx));
        })
        .detach();
    }

    /// Moves the downloads into another folder, or back into the one of the app.
    pub(super) fn move_downloads(&mut self, dir: Option<PathBuf>, cx: &mut Context<Self>) {
        let dir = dir.map(|dir| dir.to_string_lossy().into_owned()).unwrap_or_default();
        if self.store.get().playback.download_folder == dir || self.downloads.moving.is_some() {
            return;
        }
        if !dir.is_empty()
            && let Err(error) = std::fs::create_dir_all(&dir)
        {
            self.notice = t!("The app cannot use this folder: %{error}.", error = error);
            return cx.notify();
        }
        self.store.update(|s| choose_folder(s, dir));
        self.reopen_downloads(Moves::Chosen, cx);
    }

    /// Signs out, and keeps the downloads for the next time or deletes them.
    pub(super) fn sign_out(&mut self, deletes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.downloads.store.as_ref();
        if deletes && store.is_some_and(|store| store.waits_for() == WaitsFor::OtherWindow) {
            self.notice = t!("Another window of the app looks after the downloads. Delete them there.").into();
            return cx.notify();
        }
        if deletes && self.downloads.gone.is_some() {
            self.notice = t!("The folder with your downloads is not there, so the app cannot delete them. Connect its disk first, or keep them.").into();
            return cx.notify();
        }
        self.downloads.is_deleted = deletes;
        self.shortcut("Sign Out", window, cx);
    }

    /// Asks before the user signs out.
    pub(super) fn ask_to_sign_out(&mut self) {
        self.ask(self.sign_out_question());
    }

    /// With downloads there is more to decide.
    pub(super) fn sign_out_question(&self) -> tv::Question {
        let has_downloads = self
            .downloads
            .store
            .as_ref()
            .is_some_and(|store| !store.titles().is_empty());
        if has_downloads {
            tv::Question::SignOutWith
        } else {
            tv::Question::SignOut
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
        if let Some((video, title)) = self.video.as_mut().zip(store.title(id)) {
            video.set_marks(&[UserData {
                item_id: id.to_owned(),
                ..title.item.user_data.clone()
            }]);
        }
        self.refresh(cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Away, Duration, Instant, Item, Moves, Server, Settings, Store, choose_folder, next_up, open};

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
    fn no_folder_with_downloads_is_forgotten() {
        let mut settings = Settings::default();
        let mut choose = |dir: &str| {
            choose_folder(&mut settings, dir.to_owned());
            settings.playback.download_folders_before.clone()
        };
        let own = choose("/stick");
        assert_eq!(own.len(), 1);
        assert_eq!(choose("/videos"), [&own[0], "/stick"]);
        assert_eq!(choose("/stick"), [&own[0], "/videos"]);
        // Back to the one of the app.
        assert_eq!(choose(""), ["/videos", "/stick"]);
    }

    #[test]
    fn downloads_come_along_from_every_folder_that_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let place = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        let put = |folder: &str, id: &str| {
            let title = dir.path().join(folder).join("server/user").join(id);
            std::fs::create_dir_all(&title).unwrap();
            std::fs::write(title.join("title.json"), "{}").unwrap();
        };
        let store = Store::open_at(dir.path().join("settings")).unwrap();
        store.update(|s| {
            s.playback.download_folder = place("new");
            s.playback.download_folders_before = vec![place("old"), place("stick")];
        });
        std::fs::create_dir(dir.path().join("new")).unwrap();
        put("old", "a");
        let server = Server {
            id: "server".into(),
            user_id: "user".into(),
            ..Default::default()
        };
        let titles = |moves: Moves| {
            let opened = open(&store, &server, None, moves, &|_, _| {});
            // The start can have opened the folder from before, and the app knows that.
            let is_right = opened.dir == super::folder(&store.get());
            assert_eq!(is_right, moves != Moves::Later);
            let offline = opened.store.unwrap();
            let ids: Vec<_> = offline.titles().iter().map(|title| title.item.id.clone()).collect();
            offline.close().wait(Duration::from_secs(5));
            (ids.len(), opened.has_rest, opened.missing.len())
        };
        // The start does not wait for a move, and shows what is there.
        assert_eq!(titles(Moves::Later), (1, true, 1));
        assert!(dir.path().join("old/server/user/a").exists());
        assert_eq!(titles(Moves::Now), (1, false, 1));
        assert_eq!(store.get().playback.download_folders_before, [place("stick")]);
        put("stick", "b");
        assert_eq!(titles(Moves::Now), (2, false, 0));
        assert!(store.get().playback.download_folders_before.is_empty());
        // The disk with the new folder is not there. Nothing may come up in its place.
        store.update(|s| {
            s.playback.download_folder = place("gone");
            s.playback.download_folders_before = vec![place("new")];
        });
        assert_eq!(titles(Moves::Now), (0, false, 0));
        assert!(!dir.path().join("gone").exists() && dir.path().join("new/server/user/a").exists());
        assert_eq!(store.get().playback.download_folders_before, [place("new")]);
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
