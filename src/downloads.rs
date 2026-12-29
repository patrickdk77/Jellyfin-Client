//! What the user sees of the downloads: how a title is marked, what the page lists and what the dialog asks for.
//! `src/downloads/desktop.rs` draws it for a desktop, `src/phone/downloads.rs` for a phone, and `src/tv/download.rs` for
//! a TV.
use super::*;
use gpui_kit::assets::IconName;
use jfc_core::{
    api::{MediaSource, Result, TICKS_PER_SECOND},
    offline::{Account, Offline, Progress, State, Title, WaitsFor, Wish, disk_size, free_room},
    quality::Quality,
};
use std::collections::BTreeMap;

mod desktop;
pub(super) use desktop::{large, ring, small};

/// How many of the next episodes the user can choose.
pub(super) const COUNTS: [usize; 4] = [1, 3, 5, 10];
pub(super) const KEEP: &str = texts!("Sign out and keep the downloads");
pub(super) const DELETE: &str = texts!("Sign out and delete the downloads");
/// How many titles the server is asked for at once.
const AT_ONCE: usize = 100;

/// One of the texts for a computer, a phone and a TV.
pub(super) fn by_device<T>([computer, phone, tv]: [T; 3]) -> T {
    if is_tv() {
        tv
    } else if cfg!(mobile) {
        phone
    } else {
        computer
    }
}

pub(super) fn size(bytes: u64) -> String {
    match bytes as f64 / 1e9 {
        size if size >= 99.95 => t!("%{size} GB", size = number(size, 0)),
        size if size >= 0.9995 => t!("%{size} GB", size = number(size, 1)),
        size => t!("%{size} MB", size = number((size * 1000.).ceil(), 0)),
    }
}

/// A size that is only known roughly.
pub(super) fn about(bytes: u64) -> String {
    match bytes as f64 / 1e9 {
        size if size >= 9.95 => t!("about %{size}", size = t!("%{size} GB", size = number(size, 0))),
        _ => t!("about %{size}", size = size(bytes)),
    }
}

/// A sentence starts with a capital, also in the letters of other languages.
pub(super) fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

fn loaded(progress: &Progress, is_estimate: bool) -> String {
    let Some(total) = progress.total else {
        return size(progress.loaded);
    };
    let words = if is_estimate { about(total) } else { size(total) };
    let done = size(progress.loaded);
    // The same unit does not need to be there twice.
    match (done.split_once(' '), words.rsplit_once(' ')) {
        (Some((number, unit)), Some((_, other))) if unit == other => {
            t!("%{loaded} of %{size}", loaded = number, size = words)
        }
        _ => t!("%{loaded} of %{size}", loaded = done, size = words),
    }
}

/// How much is done, as a line says it.
pub(super) fn percent_of(percent: f32) -> String {
    t!("%{percent} %", percent = format!("{percent:.0}"))
}

/// How long it still takes.
pub(super) fn left(seconds: u64) -> String {
    match seconds.div_ceil(60) {
        0 | 1 => t!("less than 1 min left").to_owned(),
        minutes if minutes < 60 => t!("about %{minutes} min left", minutes = minutes),
        minutes => t!(
            "about %{hours} h %{minutes} min left",
            hours = minutes / 60,
            minutes = minutes % 60
        ),
    }
}

fn length(item: &Item) -> Option<String> {
    let minutes = (item.duration()? / 60.).round() as u64;
    Some(match (minutes / 60, minutes % 60) {
        (0, minutes) => t!("%{minutes} min", minutes = minutes),
        (hours, minutes) => t!("%{hours} h %{minutes} min", hours = hours, minutes = minutes),
    })
}

pub(super) fn quality_label(quality: Option<Quality>) -> String {
    quality.map_or_else(|| t!("Original", context = "quality").to_owned(), Quality::label)
}

/// The same in the middle of a line.
fn quality_fact(quality: Option<Quality>) -> String {
    quality.map_or_else(|| t!("original", context = "quality").to_owned(), Quality::label)
}

/// The name of a title where nothing else says what it belongs to.
pub(super) fn full_name(item: &Item) -> String {
    let Some(series) = item.series_name.as_deref().filter(|_| item.kind == "Episode") else {
        return match item.artists.first().filter(|_| item.kind == "Audio") {
            Some(artist) => format!("{artist}, {}", item.name),
            None => item.name.clone(),
        };
    };
    match (item.parent_index_number, item.index_number) {
        (Some(season), Some(number)) => format!("{series}, S{season} E{number}, {}", item.name),
        _ => format!("{series}, {}", item.name),
    }
}

/// The same where there is little room.
pub(super) fn short_name(item: &Item) -> String {
    match (item.series_name.as_ref(), item.parent_index_number, item.index_number) {
        (Some(series), Some(season), Some(number)) => format!("{series}, S{season} E{number}"),
        _ => item.name.clone(),
    }
}

/// Whether the disk that the user has chosen for the downloads is an SD card. It is a USB drive otherwise.
fn is_on_card() -> Option<bool> {
    let folder = CHOSEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let (_, name) = download_places()
        .into_iter()
        .find(|(place, _)| folder.starts_with(place))?;
    Some(name.to_lowercase().contains("sd"))
}

/// The folder of the downloads. Only Android looks at it, to say on which disk it is.
pub(super) static CHOSEN: std::sync::Mutex<std::path::PathBuf> = std::sync::Mutex::new(std::path::PathBuf::new());

/// How a title is marked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mark {
    Waiting,
    Loading(f32),
    Stopped(f32),
    Failed(f32),
    /// How many titles of a show, a season, an album or a playlist are here, and how many it has.
    Some(usize, usize, f32),
    Here,
}

impl Mark {
    /// The icon and its color where a ring would be too small to read.
    pub(super) fn icon(self) -> (IconName, u32) {
        match self {
            Self::Here => (IconName::CircleArrowDown, 0x4cc8f0),
            Self::Waiting => (IconName::Clock, 0xa9a9a9),
            Self::Loading(_) | Self::Some(..) => (IconName::Download, 0x00a4dc),
            Self::Stopped(_) => (IconName::Pause, 0xa9a9a9),
            Self::Failed(_) => (IconName::TriangleAlert, 0xff8a7a),
        }
    }

    /// How much of the ring is full.
    pub(super) fn percent(self) -> f32 {
        match self {
            Self::Waiting => 0.,
            Self::Loading(percent) | Self::Stopped(percent) | Self::Failed(percent) => percent,
            Self::Some(_, _, percent) => percent,
            Self::Here => 100.,
        }
    }
}

/// What can be done with a download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Play,
    Open,
    First,
    Stop,
    GoOn,
    Again,
    Remove,
    Quality,
    RemoveDownload,
    RemoveDownloads,
    Update,
}

impl Act {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Play => t!("Play"),
            Self::Open => t!("Show", context = "open"),
            Self::First => t!("Load now"),
            Self::Stop => t!("Stop"),
            Self::GoOn => t!("Go on"),
            Self::Again => t!("Try again"),
            Self::Remove => t!("Remove"),
            Self::Quality => t!("Another quality"),
            Self::RemoveDownload => t!("Remove the download"),
            Self::RemoveDownloads => t!("Remove the downloads"),
            Self::Update => t!("Add new titles"),
        }
    }

    pub(super) fn icon(self) -> IconName {
        match self {
            Self::Play | Self::GoOn => IconName::Play,
            Self::Open => IconName::ChevronRight,
            Self::First => IconName::ArrowUpToLine,
            Self::Stop => IconName::Pause,
            Self::Again | Self::Quality | Self::Update => IconName::RefreshCw,
            Self::Remove => IconName::X,
            Self::RemoveDownload | Self::RemoveDownloads => IconName::Trash,
        }
    }
}

/// A line of the page.
#[derive(Clone, Debug)]
pub(super) struct Line {
    pub(super) item: Item,
    pub(super) name: String,
    pub(super) facts: String,
    pub(super) mark: Mark,
    /// At the right side, one or two lines.
    pub(super) right: Vec<String>,
    /// The first ones are buttons.
    pub(super) acts: Vec<Act>,
    /// Name and facts for a phone, which has less room.
    pub(super) short: (String, String),
    /// How much is here of a title that waits, in percent.
    begun: Option<f32>,
}

impl Line {
    /// How long its bar is, if it has one.
    pub(super) fn percent(&self) -> Option<f32> {
        match self.mark {
            Mark::Loading(percent) | Mark::Stopped(percent) => Some(percent),
            _ => self.begun,
        }
    }
}

/// Lines below a title.
#[derive(Clone, Debug)]
pub(super) struct Part {
    pub(super) name: String,
    pub(super) lines: Vec<Line>,
}

/// What the page shows.
#[derive(Clone)]
pub(super) struct Shown {
    /// The show, album or playlist that is open.
    pub(super) open: Option<String>,
    /// Its name, what is here of it, and how many of its next episodes stay here.
    pub(super) head: Option<(Item, String, Option<usize>)>,
    pub(super) parts: Vec<Part>,
}

impl Shown {
    pub(super) fn of(store: &Offline, overview: &Overview, open: Option<String>) -> Self {
        Self {
            head: open.as_ref().and_then(|id| head(store, id)),
            parts: parts(store, overview, open.as_deref()),
            open,
        }
    }
}

/// How many of the next episodes of a show stay here.
pub(super) fn keep_choices() -> Vec<(Option<usize>, String)> {
    let counts = COUNTS.map(|count| {
        let name = plural!("%{count} episode", "%{count} episodes", count = count);
        (Some(count), name)
    });
    counts.into_iter().chain([(None, t!("Off").to_owned())]).collect()
}

/// The folder as the user knows it.
pub(super) fn short_path(dir: &std::path::Path) -> String {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    match home.and_then(|home| dir.strip_prefix(home).ok().map(std::path::Path::to_owned)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => dir.display().to_string(),
    }
}

/// What the app knows about the downloads, until they change.
#[derive(Clone, Default)]
pub(super) struct Overview {
    /// By the id of a title and of what it belongs to.
    pub(super) marks: HashMap<String, Mark>,
    pub(super) progress: Option<Progress>,
    /// How much is here of titles that wait, in percent.
    begun: HashMap<String, f32>,
    pub(super) waits_for: WaitsFor,
    pub(super) is_stopped: bool,
    pub(super) used: u64,
    pub(super) free: Option<u64>,
    pub(super) disk: Option<u64>,
    /// The next episodes of some show stay here.
    keeps: bool,
}

/// What a title belongs to, of the things that have a mark of their own.
fn parents_of(item: &Item) -> impl Iterator<Item = &String> {
    [&item.series_id, &item.season_id, &item.album_id].into_iter().flatten()
}

impl Overview {
    /// Whether the page has something to show.
    pub(super) fn has_any(&self) -> bool {
        self.keeps || !self.marks.is_empty()
    }

    /// Whether a title loaded until something got in the way.
    fn is_cut(&self, id: &str) -> bool {
        self.begun.contains_key(id) && !matches!(self.waits_for, WaitsFor::Nothing | WaitsFor::User)
    }

    pub(super) fn of(store: &Offline, dir: &std::path::Path) -> Self {
        let (titles, progress) = (store.titles(), store.progress());
        let percent = |title: &Title| match &progress {
            Some(progress) if progress.id == title.item.id => progress.percent().unwrap_or_default() as f32,
            _ => store.part_here(title) as f32,
        };
        let (mut marks, mut begun) = (HashMap::new(), HashMap::new());
        let mut counts: BTreeMap<String, (usize, usize, f32)> = BTreeMap::new();
        for title in &titles {
            let percent = if title.state == State::Done {
                100.
            } else {
                percent(title)
            };
            let is_running = progress.as_ref().is_some_and(|progress| progress.id == title.item.id);
            let mark = match title.state {
                State::Waiting if is_running => Mark::Loading(percent),
                State::Waiting => Mark::Waiting,
                State::Stopped => Mark::Stopped(percent),
                State::Failed => Mark::Failed(percent),
                State::Done => Mark::Here,
            };
            marks.insert(title.item.id.clone(), mark);
            if mark == Mark::Waiting && percent > 0. {
                begun.insert(title.item.id.clone(), percent);
            }
            for id in parents_of(&title.item) {
                let (here, all, sum) = counts.entry(id.clone()).or_default();
                *here += usize::from(title.state == State::Done);
                *all += 1;
                *sum += percent;
            }
        }
        for parent in store.parents() {
            let id = &parent.item.id;
            if !parent.order.is_empty() {
                let wanted = titles.iter().filter(|title| parent.order.contains(&title.item.id));
                let count = wanted.fold((0, 0, 0.), |(here, all, sum), title| {
                    let is_here = title.state == State::Done;
                    (
                        here + usize::from(is_here),
                        all + 1,
                        sum + if is_here { 100. } else { percent(title) },
                    )
                });
                counts.insert(id.clone(), count);
            }
            let Some((here, wanted, sum)) = counts.get(id).filter(|(_, wanted, _)| *wanted > 0) else {
                continue;
            };
            let known = match parent.item.kind.as_str() {
                "Series" => parent.item.recursive_item_count,
                _ => parent.item.child_count,
            };
            let all = (*wanted).max(known.unwrap_or_default().max(0) as usize);
            let mark = if here == wanted {
                Mark::Here
            } else {
                Mark::Some(*here, all, sum / all as f32)
            };
            marks.insert(id.clone(), mark);
        }
        Self {
            marks,
            progress,
            begun,
            waits_for: store.waits_for(),
            is_stopped: store.is_stopped(),
            used: store.used(),
            free: free_room(dir),
            disk: disk_size(dir),
            keeps: store.parents().iter().any(|parent| parent.keep.is_some()),
        }
    }
}

/// Why a title that waits does not load, in English.
pub(super) fn waiting(waits_for: WaitsFor) -> &'static str {
    texts!(match waits_for {
        WaitsFor::Nothing => "Waiting",
        WaitsFor::User => "Waiting, all downloads are stopped",
        WaitsFor::Server => "Waiting for the server",
        WaitsFor::Network => "Waiting for Wi-Fi",
        WaitsFor::Room => "Waiting for room, 1 GB has to stay free",
        WaitsFor::Limit => "Waiting, the downloads take as much as the settings allow",
        WaitsFor::Folder => "Waiting for the folder of the downloads",
        WaitsFor::OtherWindow => "Waiting, another window of the app looks after the downloads",
    })
}

/// The line that says how much is here.
pub(super) fn room(overview: &Overview) -> String {
    let used = size(overview.used);
    if let Some((is_card, free)) = is_on_card().zip(overview.free.map(size)) {
        return if is_card {
            t!(
                "Downloads use %{used}. %{free} are free on the SD card.",
                used = used,
                free = free
            )
        } else {
            t!(
                "Downloads use %{used}. %{free} are free on the USB drive.",
                used = used,
                free = free
            )
        };
    }
    match overview.free.map(size) {
        None => t!("Downloads use %{used}.", used = used),
        Some(free) => by_device([
            t!(
                "Downloads use %{used}. %{free} are free on this computer.",
                used = used,
                free = free
            ),
            t!(
                "Downloads use %{used}. %{free} are free on this phone.",
                used = used,
                free = free
            ),
            t!(
                "Downloads use %{used}. %{free} are free on this TV.",
                used = used,
                free = free
            ),
        ]),
    }
}

pub(super) fn free_text(free: u64) -> String {
    let free = size(free);
    match is_on_card() {
        Some(true) => return t!("%{free} are free on the SD card.", free = free),
        Some(false) => return t!("%{free} are free on the USB drive.", free = free),
        None => {}
    }
    by_device([
        t!("%{free} are free on this computer.", free = free),
        t!("%{free} are free on this phone.", free = free),
        t!("%{free} are free on this TV.", free = free),
    ])
}

/// What the list of a mark says at its top.
pub(super) fn describe(store: &Offline, overview: &Overview, item: &Item) -> String {
    let count = |here: usize, all: usize| {
        let is_show = matches!(item.kind.as_str(), "Series" | "Season");
        if is_show {
            by_device([
                plural!(
                    "%{here} of %{count} episode is on this computer",
                    "%{here} of %{count} episodes are on this computer",
                    count = all,
                    here = here
                ),
                plural!(
                    "%{here} of %{count} episode is on this phone",
                    "%{here} of %{count} episodes are on this phone",
                    count = all,
                    here = here
                ),
                plural!(
                    "%{here} of %{count} episode is on this TV",
                    "%{here} of %{count} episodes are on this TV",
                    count = all,
                    here = here
                ),
            ])
        } else {
            by_device([
                plural!(
                    "%{here} of %{count} title is on this computer",
                    "%{here} of %{count} titles are on this computer",
                    count = all,
                    here = here
                ),
                plural!(
                    "%{here} of %{count} title is on this phone",
                    "%{here} of %{count} titles are on this phone",
                    count = all,
                    here = here
                ),
                plural!(
                    "%{here} of %{count} title is on this TV",
                    "%{here} of %{count} titles are on this TV",
                    count = all,
                    here = here
                ),
            ])
        }
    };
    let title = store.title(&item.id);
    let keep = store.parent(&item.id).and_then(|parent| parent.keep);
    match overview.marks.get(&item.id) {
        // Nothing of the show is here at the moment.
        None if keep.is_some() => self::count(item, &[], keep),
        Some(Mark::Loading(percent)) => {
            // A TV has no line that shows it.
            let percent = is_tv().then(|| percent_of(*percent));
            let left = overview.progress.as_ref().and_then(Progress::seconds_left).map(left);
            let parts = [Some(t!("Loading").to_owned()), percent, left];
            parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
        }
        Some(Mark::Stopped(_)) => t!("Stopped").to_owned(),
        Some(Mark::Failed(_)) => title.map(|title| known(&title.problem)).unwrap_or_default(),
        Some(Mark::Some(here, all, _)) => count(*here, *all),
        Some(Mark::Here) => match title {
            Some(title) => {
                let quality = quality_fact(title.quality);
                let size = size(title.length.unwrap_or_default());
                by_device([
                    t!("On this computer, %{quality}, %{size}", quality = quality, size = size),
                    t!("On this phone, %{quality}, %{size}", quality = quality, size = size),
                    t!("On this TV, %{quality}, %{size}", quality = quality, size = size),
                ])
            }
            None => {
                let here = offline::titles_in(store, item).len();
                count(here, here)
            }
        },
        _ => t(waiting(overview.waits_for)).to_owned(),
    }
}

/// What the list of a mark offers.
pub(super) fn acts(store: &Offline, mark: Mark, item: &Item) -> Vec<Act> {
    if store.title(&item.id).is_none() {
        return vec![Act::Open, Act::RemoveDownloads];
    }
    match mark {
        Mark::Waiting => vec![Act::First, Act::Remove],
        Mark::Loading(_) => vec![Act::Stop, Act::Remove],
        Mark::Stopped(_) => vec![Act::GoOn, Act::Remove],
        Mark::Failed(_) => vec![Act::Again, Act::Remove],
        Mark::Here | Mark::Some(..) => vec![Act::Quality, Act::RemoveDownload],
    }
}

fn line(overview: &Overview, title: &Title, is_inside: bool) -> Line {
    let item = &title.item;
    let mark = *overview.marks.get(&item.id).unwrap_or(&Mark::Waiting);
    let name = match item.index_number.filter(|_| is_inside) {
        Some(number) => format!("{number}. {}", item.name),
        None if is_inside => item.name.clone(),
        None => full_name(item),
    };
    let quality = quality_label(title.quality);
    // The version is only known when its details are here.
    let listed = item.media_sources.iter().find(|source| source.id == title.source.id);
    let listed = listed.or(item.media_sources.first());
    let expected = title
        .expected_size()
        .or_else(|| Offline::size_of(item, listed?, title.quality));
    let begun = overview.begun.get(&item.id).copied();
    let part = begun.zip(expected).map(|(percent, total)| {
        let progress = Progress {
            loaded: (total as f64 * f64::from(percent) / 100.) as u64,
            total: Some(total),
            ..Default::default()
        };
        loaded(&progress, title.quality.is_some())
    });
    let expected = expected.map(|bytes| match title.quality {
        Some(_) => about(bytes),
        None => size(bytes),
    });
    let join = |parts: Vec<Option<String>>| parts.into_iter().flatten().collect::<Vec<_>>().join(", ");
    let (facts, right, acts) = match mark {
        Mark::Loading(percent) => {
            let progress = overview.progress.clone().unwrap_or_default();
            let speed = progress.bytes_per_second as f64 / 1e6;
            let speed = (speed > 0.).then(|| t!("%{speed} MB/s", speed = number(speed, 1)));
            let facts = join(vec![
                Some(quality),
                Some(loaded(&progress, title.quality.is_some())),
                speed,
            ]);
            let mut right = vec![percent_of(percent)];
            right.extend(progress.seconds_left().map(left));
            (facts, right, vec![Act::Stop, Act::Remove])
        }
        Mark::Stopped(_) => {
            let facts = join(vec![Some(quality), expected]);
            (facts, vec![t!("stopped").to_owned()], vec![Act::GoOn, Act::Remove])
        }
        Mark::Failed(_) => (known(&title.problem), Vec::new(), vec![Act::Again, Act::Remove]),
        Mark::Here => {
            let year = item.production_year.filter(|_| !is_inside && item.kind != "Episode");
            let watched = if item.user_data.played {
                Some(t!("watched").to_owned())
            } else {
                minutes_left(item).map(|minutes| t!("%{minutes} min left", minutes = minutes))
            };
            let facts = join(vec![
                year.map(|year| year.to_string()),
                length(item),
                Some(quality_fact(title.quality)),
                watched,
            ]);
            let right = vec![size(title.length.unwrap_or_default())];
            let acts = if is_inside {
                vec![Act::Play, Act::Remove]
            } else {
                vec![Act::Play, Act::Quality, Act::RemoveDownload]
            };
            (facts, right, acts)
        }
        Mark::Waiting | Mark::Some(..) => {
            let right = if is_inside {
                vec![t!("waiting").to_owned()]
            } else {
                Vec::new()
            };
            let mut acts = vec![Act::First, Act::Remove];
            if overview.is_cut(&item.id) {
                acts.remove(0);
            }
            (join(vec![Some(quality), part.clone().or(expected)]), right, acts)
        }
    };
    let short_name = match (item.series_name.as_ref(), item.parent_index_number, item.index_number) {
        (Some(series), Some(season), Some(number)) if !is_inside => format!("{series}, S{season} E{number}"),
        _ => name.clone(),
    };
    let short_facts = match mark {
        Mark::Loading(_) => right.join(", "),
        Mark::Here => {
            let watched = if item.user_data.played {
                Some(t!("Watched").to_owned())
            } else {
                minutes_left(item).map(|minutes| t!("%{minutes} min left", minutes = minutes))
            };
            join(vec![watched, Some(size(title.length.unwrap_or_default()))])
        }
        _ => part.unwrap_or_else(|| facts.clone()),
    };
    Line {
        item: item.clone(),
        name,
        facts,
        mark,
        right,
        acts,
        short: (short_name, short_facts),
        begun,
    }
}

/// What is left of a title that was started.
fn minutes_left(item: &Item) -> Option<u64> {
    let position = item.user_data.playback_position_ticks as f64 / TICKS_PER_SECOND;
    let left = item.duration().filter(|_| position > 0.)? - position;
    Some((left / 60.).ceil().max(0.) as u64)
}

/// How many titles of a show, an album or a playlist are here, of how many that are wanted.
fn count(parent: &Item, titles: &[Arc<Title>], keep: Option<usize>) -> String {
    let here = titles.iter().filter(|title| title.state == State::Done).count();
    let all = titles.len();
    let text = match parent.kind.as_str() {
        "Series" if here == all => plural!("%{count} episode", "%{count} episodes", count = all),
        "Series" => plural!(
            "%{here} of %{count} episode",
            "%{here} of %{count} episodes",
            count = all,
            here = here
        ),
        _ if here == all => plural!("%{count} title", "%{count} titles", count = all),
        _ => plural!(
            "%{here} of %{count} title",
            "%{here} of %{count} titles",
            count = all,
            here = here
        ),
    };
    match keep {
        Some(1) => t!("%{episodes}, the next one stays here", episodes = text),
        Some(keep) => t!(
            "%{episodes}, the next %{count} stay here",
            episodes = text,
            count = keep
        ),
        None => text,
    }
}

/// What the ones that are whole take on the disk.
fn size_of(titles: &[Arc<Title>]) -> Option<String> {
    let here = titles.iter().filter(|title| title.state == State::Done);
    let bytes = here.filter_map(|title| title.length).sum();
    (bytes > 0).then(|| size(bytes))
}

fn facts(parent: &Item, titles: &[Arc<Title>]) -> String {
    let facts = [Some(count(parent, titles, None)), size_of(titles)];
    facts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// The titles that belong to a show, an album or a playlist, also those that are not whole.
fn wanted(store: &Offline, titles: &[Arc<Title>], parent: &Item) -> Vec<Arc<Title>> {
    let order = store
        .parent(&parent.id)
        .map(|parent| parent.order.clone())
        .unwrap_or_default();
    if parent.kind == "Playlist" {
        let find = |id: &String| titles.iter().find(|title| title.item.id == *id).cloned();
        return order.iter().filter_map(find).collect();
    }
    let is_in = |title: &&Arc<Title>| parents_of(&title.item).any(|id| *id == parent.id);
    let mut wanted: Vec<_> = titles.iter().filter(is_in).cloned().collect();
    wanted.sort_by_key(|title| (title.item.parent_index_number, title.item.index_number));
    wanted
}

fn ids_in(store: &Offline, parent: &Item) -> Vec<String> {
    let titles = wanted(store, &store.titles(), parent);
    titles.iter().map(|title| title.item.id.clone()).collect()
}

/// Ends "keep the next episodes here" for a show of which the user removes something, because it would only come again.
/// The result tells the user.
fn end_keep(store: &Offline, show: Option<&String>) -> std::io::Result<Option<String>> {
    let name = show.map_or(Ok(None), |show| store.end_keep(show))?;
    Ok(name.map(|name| {
        t!(
            "The next episodes of %{show} do not come by themselves any more.",
            show = name
        )
    }))
}

/// Takes a title off the disk for the user. A watched episode would have gone anyway.
fn remove_title(store: &Offline, id: &str) -> std::io::Result<Option<String>> {
    let title = store.title(id).filter(|title| !title.item.user_data.played);
    let said = end_keep(store, title.as_ref().and_then(|title| title.item.series_id.as_ref()))?;
    store.remove(&[id.to_owned()])?;
    Ok(said)
}

/// The same for everything that belongs to a show, a season, an album or a playlist.
fn remove_all_of(store: &Offline, parent: &Item) -> std::io::Result<Option<String>> {
    let said = match parent.kind.as_str() {
        "Series" => {
            store.remove_show(&parent.id)?;
            None
        }
        "Season" => end_keep(store, parent.series_id.as_ref())?,
        _ => None,
    };
    store.remove(&ids_in(store, parent))?;
    Ok(said)
}

/// What the page lists, or what it lists of the show, album or playlist that is `open`.
fn parts(store: &Offline, overview: &Overview, open: Option<&str>) -> Vec<Part> {
    let titles = store.titles();
    if let Some(open) = open {
        let Some(parent) = store.parent(open) else {
            return Vec::new();
        };
        let mut parts: Vec<Part> = Vec::new();
        for title in wanted(store, &titles, &parent.item) {
            let season = title.item.season_name.clone().filter(|_| parent.item.kind == "Series");
            let name = season.unwrap_or_default();
            let line = line(overview, &title, parent.item.kind != "Playlist");
            match parts.last_mut().filter(|part| part.name == name) {
                Some(part) => part.lines.push(line),
                None => parts.push(Part {
                    name,
                    lines: vec![line],
                }),
            }
        }
        return parts;
    }
    let mut groups: BTreeMap<&str, Vec<Line>> = BTreeMap::new();
    let parents = store.parents();
    let is_group = |item: &Item| matches!(item.kind.as_str(), "Series" | "MusicAlbum" | "Playlist");
    let mut grouped = std::collections::HashSet::new();
    let mut here: Vec<Line> = Vec::new();
    for parent in parents.iter().filter(|parent| is_group(&parent.item)) {
        let titles = wanted(store, &titles, &parent.item);
        // A show with "keep" has its switch here, also when nothing of it is here at the moment.
        if parent.keep.is_none() && !titles.iter().any(|title| title.state == State::Done) {
            continue;
        }
        grouped.extend(titles.iter().map(|title| title.item.id.clone()));
        let mark = overview.marks.get(&parent.item.id);
        let mut acts = vec![Act::Open, Act::RemoveDownloads];
        if parent.item.kind == "Playlist" {
            acts.insert(1, Act::Update);
        }
        here.push(Line {
            item: parent.item.clone(),
            name: parent.item.name.clone(),
            facts: count(&parent.item, &titles, parent.keep),
            mark: *mark.unwrap_or(&Mark::Here),
            right: size_of(&titles).into_iter().collect(),
            acts,
            short: (parent.item.name.clone(), facts(&parent.item, &titles)),
            begun: None,
        });
    }
    for title in &titles {
        let line = line(overview, title, false);
        match line.mark {
            Mark::Loading(_) => groups.entry(texts!("Loading")).or_default().push(line),
            Mark::Failed(_) => groups.entry(texts!("Failed")).or_default().push(line),
            Mark::Here if grouped.contains(&title.item.id) => {}
            Mark::Here => here.push(line),
            Mark::Waiting if overview.is_cut(&title.item.id) => {
                groups.entry(waiting(overview.waits_for)).or_default().push(line);
            }
            _ => groups.entry(texts!("Waiting")).or_default().push(line),
        }
    }
    here.sort_by_key(|line| line.item.sort_name.as_ref().unwrap_or(&line.item.name).to_lowercase());
    let mut parts = Vec::new();
    for name in ["Loading", waiting(overview.waits_for), "Waiting", "Failed"] {
        let lines = groups.remove(name);
        parts.extend(lines.map(|lines| Part {
            name: t(name).to_owned(),
            lines,
        }));
    }
    if !here.is_empty() {
        let name = by_device([t!("On this computer"), t!("On this phone"), t!("On this TV")]);
        parts.push(Part {
            name: name.to_owned(),
            lines: here,
        });
    }
    parts
}

/// The head of the page of one show, album or playlist.
fn head(store: &Offline, id: &str) -> Option<(Item, String, Option<usize>)> {
    let parent = store.parent(id)?;
    let titles = wanted(store, &store.titles(), &parent.item);
    Some((parent.item.clone(), facts(&parent.item, &titles), parent.keep))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Which {
    All,
    NotWatched,
    Next,
}

/// What the dialog asks for.
#[derive(Clone)]
pub(super) struct Wanted {
    /// The title, show, album or playlist that the dialog was opened for.
    pub(super) item: Option<Item>,
    pub(super) titles: Vec<Item>,
    pub(super) source: String,
    pub(super) quality: Option<Quality>,
    pub(super) audio: Option<i32>,
    pub(super) subtitle: Option<i32>,
    pub(super) which: Which,
    pub(super) count: usize,
    /// Whether the app looks after the next episodes.
    pub(super) keep: bool,
    pub(super) free: Option<u64>,
    may_convert: bool,
}

impl Wanted {
    pub(super) fn is_show(&self) -> bool {
        let item = self.item.as_ref();
        item.is_some_and(|item| matches!(item.kind.as_str(), "Series" | "Season"))
    }

    pub(super) fn may_keep(&self) -> bool {
        self.item.as_ref().is_some_and(|item| item.kind == "Series")
    }

    /// One title that is not part of a list.
    pub(super) fn is_single(&self) -> bool {
        matches!(&self.titles[..], [title] if self.item.as_ref().is_some_and(|item| item.id == title.id))
    }

    pub(super) fn name(&self) -> String {
        match &self.item {
            Some(item) if self.is_single() => t!("Download %{name}", name = full_name(item)),
            Some(item) => t!("Download %{name}", name = item.name),
            None => plural!(
                "Download %{count} title",
                "Download %{count} titles",
                count = self.titles.len()
            ),
        }
    }

    fn version<'a>(&self, item: &'a Item) -> Option<&'a MediaSource> {
        let chosen = item.media_sources.iter().find(|source| source.id == self.source);
        chosen.or(item.media_sources.first())
    }

    /// The version of a single title.
    pub(super) fn opened(&self) -> Option<&MediaSource> {
        self.version(self.titles.first()?)
    }

    /// The qualities that need less than at least one of the titles.
    pub(super) fn qualities(&self) -> Vec<Option<Quality>> {
        let versions = self.titles.iter().filter_map(|item| Some((item, self.version(item)?)));
        let largest = versions
            .filter(|(_, source)| self.may_convert && source.video().is_some())
            .max_by_key(|(_, source)| source.bitrate);
        let steps = largest.into_iter().flat_map(|(item, source)| {
            let size = |quality| Offline::size_of(item, source, quality);
            let original = size(None);
            // The bitrate that the server names can be higher than the one of the file.
            let mut steps = Offline::qualities(source);
            steps.retain(|step| original.is_none_or(|original| size(Some(*step)).is_none_or(|size| size <= original)));
            steps
        });
        std::iter::once(None).chain(steps.map(Some)).collect()
    }

    pub(super) fn chosen(&self, which: Which) -> Vec<&Item> {
        let titles = self.titles.iter();
        match which {
            _ if !self.is_show() => titles.collect(),
            Which::All => titles.collect(),
            Which::NotWatched => titles.filter(|item| !item.user_data.played).collect(),
            Which::Next => {
                let regular = titles
                    .filter(|item| item.parent_index_number != Some(0))
                    .collect::<Vec<_>>();
                let next = regular.iter().rposition(|item| item.user_data.played);
                regular
                    .into_iter()
                    .skip(next.map_or(0, |at| at + 1))
                    .take(self.count)
                    .collect()
            }
        }
    }

    pub(super) fn choose_version(&mut self, id: String) {
        self.source = id;
        self.audio = self.opened().and_then(|source| source.default_audio_stream_index);
        self.subtitle = None;
        if !self.qualities().contains(&self.quality) {
            self.quality = None;
        }
    }

    /// How much the titles need, and how it is called.
    pub(super) fn size(&self, titles: &[&Item], quality: Option<Quality>) -> String {
        let sizes = titles
            .iter()
            .map(|item| Offline::size_of(item, self.version(item)?, quality));
        let sizes: Vec<_> = sizes.collect();
        let is_exact = quality.is_none() && sizes.iter().all(Option::is_some);
        match sizes.into_iter().flatten().sum() {
            0 => String::new(),
            bytes if is_exact && titles.len() == 1 => size(bytes),
            bytes => about(bytes),
        }
    }

    /// The names of the lines for the episodes.
    pub(super) fn which_name(&self, which: Which) -> String {
        let count = self.chosen(which).len();
        match which {
            Which::All if count == 1 => t!("The only episode").to_owned(),
            Which::All => plural!("All %{count} episode", "All %{count} episodes", count = count),
            Which::NotWatched if count == 1 => t!("The one not watched").to_owned(),
            Which::NotWatched => plural!("The %{count} not watched", "The %{count} not watched", count = count),
            Which::Next if self.count == 1 => t!("The next one not watched").to_owned(),
            Which::Next => t!("The next %{count} not watched", count = self.count),
        }
    }

    pub(super) fn keep_name(&self) -> String {
        match self.count {
            1 => t!("Keep the next one here").to_owned(),
            count => plural!(
                "Keep the next %{count} here",
                "Keep the next %{count} here",
                count = count
            ),
        }
    }

    /// The sound tracks to choose from, because a conversion has only one.
    pub(super) fn sounds(&self) -> Vec<(Option<i32>, String)> {
        let source = self.opened().filter(|_| self.is_single() && self.quality.is_some());
        let streams = source.map_or(&[][..], |source| &source.media_streams);
        let tracks = player::track_lines(streams, "Audio");
        let tracks = tracks.into_iter().filter(|(index, ..)| index.is_some());
        tracks.map(|(index, name, _)| (index, name)).collect()
    }

    /// The subtitles that cannot come as files. One of them can be drawn into the video.
    pub(super) fn drawn_subtitles(&self) -> Vec<(Option<i32>, String)> {
        let source = self.opened().filter(|_| self.is_single() && self.quality.is_some());
        let streams = source.map_or(&[][..], |source| &source.media_streams);
        let is_disc = |stream: &&jfc_core::api::MediaStream| {
            stream.kind == "Subtitle"
                && matches!(stream.codec.as_str(), "dvdsub" | "dvd_subtitle" | "dvbsub" | "vobsub")
        };
        let drawn: Vec<_> = streams.iter().filter(is_disc).cloned().collect();
        if drawn.is_empty() {
            return Vec::new();
        }
        let tracks = player::track_lines(&drawn, "Subtitle").into_iter();
        let none = std::iter::once((None, t!("None").to_owned()));
        let tracks = tracks.filter(|(index, ..)| index.is_some_and(|index| index >= 0));
        none.chain(tracks.map(|(index, name, _)| (index, name))).collect()
    }

    /// What the server makes of it.
    pub(super) fn note(&self) -> Option<&'static str> {
        self.quality?;
        Some(if self.is_single() {
            t!("The server converts the film while it loads. It takes one sound track along and all subtitles.")
        } else {
            t!("The server converts each title while it loads. It takes one sound track along and all subtitles.")
        })
    }

    /// Asks the server what the dialog has to know.
    fn load(
        client: &Client,
        items: Vec<Item>,
        source: Option<String>,
    ) -> std::result::Result<(Vec<Item>, String), String> {
        let items = match &items[..] {
            [item] if item.kind == "BoxSet" => browse::titles(client, &item.id).map_err(|error| error.to_string())?,
            _ => items,
        };
        let mut titles = media::expand(client, items)?;
        // A collection can have books and photos too.
        titles.retain(|title| matches!(title.media_type.as_str(), "Video" | "Audio"));
        if titles.is_empty() {
            return Err(t!("No playable items").into());
        }
        let mut known = HashMap::new();
        for titles in titles.chunks(AT_ONCE) {
            let ids: Vec<_> = titles.iter().map(|item| item.id.clone()).collect();
            let page = client.items_with_sources(&ids).map_err(|error| error.to_string())?;
            known.extend(page.items.into_iter().map(|item| (item.id.clone(), item)));
        }
        let titles = titles.into_iter().map(|item| known.remove(&item.id).unwrap_or(item));
        Ok((titles.collect(), source.unwrap_or_default()))
    }

    /// Puts what was chosen into the queue.
    fn add(self, store: &Offline, client: &Client) -> Result<()> {
        let refused = |error: std::io::Error| jfc_core::api::Error::Refused(error.to_string());
        if store.account().user.id.is_empty() {
            let user = client.me()?;
            let rules = client.resume_rules().unwrap_or_default();
            store.remember(Account { user, rules }).map_err(refused)?;
        }
        let is_single = self.is_single();
        let wishes = self.chosen(self.which).into_iter().map(|item| Wish {
            item: item.clone(),
            source_id: Some(self.source.clone()).filter(|id| is_single && !id.is_empty()),
            quality: self.quality.filter(|_| item.media_type == "Video"),
            audio: self.audio.filter(|_| is_single),
            subtitle: self.subtitle.filter(|_| is_single),
        });
        let wishes: Vec<_> = wishes.collect();
        let keep = (self.keep && self.may_keep()).then_some(self.count);
        let item = self.item.as_ref().map(|item| (item, item.kind.as_str()));
        if let Some((item, "Series")) = item {
            store.keep(item, keep, self.quality).map_err(refused)?;
        }
        store.add(wishes).map_err(refused)?;
        if let Some((item, "Playlist")) = item {
            let order = self.titles.iter().map(|item| item.id.clone()).collect();
            store.add_parent(item.clone(), order).map_err(refused)?;
        }
        Ok(())
    }
}

impl Desktop {
    /// The sentence of a setting. The one for the place says how much room is there.
    pub(super) fn about_setting(&self, setting: &settings::Setting) -> String {
        match self.downloads.overview.free.filter(|_| setting.name == "Place") {
            Some(free) => format!("{} {}", t!("%{size} are free.", size = size(free)), setting.about),
            None => setting.about.to_owned(),
        }
    }

    pub(super) fn mark_of(&self, id: &str) -> Option<Mark> {
        self.downloads.overview.marks.get(id).copied()
    }

    /// What the question says that comes when somebody with downloads signs out.
    pub(super) fn sign_out_words(&self) -> Vec<String> {
        let Some(store) = &self.downloads.store else {
            return Vec::new();
        };
        let titles = store.titles();
        let count = |kind: &str| titles.iter().filter(|title| title.item.kind == kind).count();
        let (films, episodes) = (count("Movie"), count("Episode"));
        let films_text = plural!("%{count} film", "%{count} films", count = films);
        let episodes_text = plural!("%{count} episode", "%{count} episodes", count = episodes);
        let what = match (films, episodes, titles.len() - films - episodes) {
            (_, 0, 0) => films_text,
            (0, _, 0) => episodes_text,
            (_, _, 0) => t!("%{films} and %{episodes}", films = films_text, episodes = episodes_text),
            _ => plural!("%{count} title", "%{count} titles", count = titles.len()),
        };
        let size = size(self.downloads.overview.used);
        let name = self
            .store
            .get()
            .active()
            .map(|server| server.user_name.clone())
            .unwrap_or_default();
        let mut words = vec![if titles.len() == 1 {
            by_device([
                t!(
                    "%{titles} is on this computer, %{size}. Keep it, and it is there again when you sign in as %{name}.",
                    titles = what,
                    size = size,
                    name = name
                ),
                t!(
                    "%{titles} is on this phone, %{size}. Keep it, and it is there again when you sign in as %{name}.",
                    titles = what,
                    size = size,
                    name = name
                ),
                t!(
                    "%{titles} is on this TV, %{size}. Keep it, and it is there again when you sign in as %{name}.",
                    titles = what,
                    size = size,
                    name = name
                ),
            ])
        } else {
            by_device([
                t!(
                    "%{titles} are on this computer, %{size}. Keep them, and they are there again when you sign in as %{name}.",
                    titles = what,
                    size = size,
                    name = name
                ),
                t!(
                    "%{titles} are on this phone, %{size}. Keep them, and they are there again when you sign in as %{name}.",
                    titles = what,
                    size = size,
                    name = name
                ),
                t!(
                    "%{titles} are on this TV, %{size}. Keep them, and they are there again when you sign in as %{name}.",
                    titles = what,
                    size = size,
                    name = name
                ),
            ])
        }];
        if let Some(since) = store.waits_since().filter(|_| self.is_away()) {
            let zone = jiff::tz::TimeZone::system();
            let day = since.to_zoned(zone.clone()).date();
            let today = jiff::Timestamp::now().to_zoned(zone).date();
            words.push(match (today - day).get_days() {
                0 => t!("The server does not answer, so it does not know yet what you have watched today. If you delete the downloads, that is lost.").to_owned(),
                1 => t!("The server does not answer, so it does not know yet what you have watched since yesterday. If you delete the downloads, that is lost.").to_owned(),
                _ => t!(
                    "The server does not answer, so it does not know yet what you have watched since %{day}. If you delete the downloads, that is lost.",
                    day = language::date(day, t!("%B %-d"))
                ),
            });
        }
        words
    }

    /// Whether the account may take a title along.
    pub(super) fn may_download(&self, item: &Item) -> bool {
        const KINDS: [&str; 10] = [
            "Movie",
            "Episode",
            "Season",
            "Series",
            "Playlist",
            "MusicAlbum",
            "Audio",
            "AudioBook",
            "Video",
            "MusicVideo",
        ];
        self.policy.enable_content_downloading
            && self.downloads.store.is_some()
            && (KINDS.contains(&item.kind.as_str()) || matches!(item.kind.as_str(), "BoxSet" | "MusicArtist"))
    }

    /// Opens the dialog for a title, for a list of them or for the ones that are selected.
    pub(super) fn ask_what_to_download(&mut self, items: Vec<Item>, source: Option<String>, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        if self.downloads.gone.is_some() || self.downloads.moving.is_some() {
            // The page says why nothing can be taken along.
            return self.go(Page::Downloads(None), cx);
        }
        let item = match &items[..] {
            [item] => Some(item.clone()),
            _ => None,
        };
        let (profile, page) = (self.cache_dir.clone(), self.page.clone());
        let quality = self.store.get().playback.download_quality;
        let may_convert = self.may_convert_downloads();
        let dir = self.download_dir();
        let task = cx.background_spawn(async move {
            let loaded = Wanted::load(&client, items, source);
            (loaded, dir.and_then(|dir| free_room(&dir)))
        });
        cx.spawn(async move |this, cx| {
            let (loaded, free) = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.page != page || app.client.is_none() || !Arc::ptr_eq(&profile, &app.cache_dir) {
                    return;
                }
                let (titles, source) = match loaded {
                    Ok(loaded) => loaded,
                    Err(error) => {
                        app.notice = error;
                        return cx.notify();
                    }
                };
                let is_series = item.as_ref().is_some_and(|item| item.kind == "Series");
                let mut wanted = Wanted {
                    item,
                    titles,
                    source,
                    quality: None,
                    audio: None,
                    subtitle: None,
                    which: if is_series { Which::Next } else { Which::All },
                    count: 3,
                    keep: is_series,
                    free,
                    may_convert,
                };
                let source = wanted.opened().filter(|_| wanted.is_single());
                (wanted.source, wanted.audio) = source.map_or_else(Default::default, |source| {
                    (source.id.clone(), source.default_audio_stream_index)
                });
                wanted.quality = quality.filter(|quality| wanted.qualities().contains(&Some(*quality)));
                if is_series && wanted.chosen(Which::Next).is_empty() {
                    wanted.which = Which::All;
                }
                if is_tv() {
                    app.tv_ask_download(wanted, cx);
                } else {
                    app.media_dialog = Some(media::Dialog::Download(Box::new(wanted)));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Conversions need a right of the account.
    fn may_convert_downloads(&self) -> bool {
        self.policy.enable_video_playback_transcoding
    }

    /// Starts what the dialog has asked for.
    pub(super) fn download_wanted(&mut self, cx: &mut Context<Self>) {
        let Some(media::Dialog::Download(wanted)) = self.media_dialog.take() else {
            return;
        };
        self.start_download(*wanted, cx);
    }

    pub(super) fn start_download(&mut self, wanted: Wanted, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        mobile::ask_for_notices();
        self.selected_items.clear();
        let Some(store) = self.downloads.store.clone() else {
            return;
        };
        cx.notify();
        self.run_task(
            cx,
            move |client| wanted.add(&store, &client),
            |app, (), _| {
                app.look_at_downloads();
                app.look_after_episodes();
            },
        );
    }

    /// Does something with a title, or with all that belongs to a show, an album or a playlist.
    pub(super) fn act(&mut self, act: Act, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = self.downloads.store.clone() else {
            return;
        };
        let id = item.id.clone();
        match act {
            Act::Play => {
                let Some(title) = store.title(&id) else { return };
                let item = title.as_item();
                let start = self.store.get().playback.resume_from(item.resume_position());
                let options = PlayOptions {
                    start,
                    ..Default::default()
                };
                return self.play_queue(vec![item], options, window, cx);
            }
            Act::Open => return self.go(Page::Downloads(Some(id)), cx),
            Act::Quality => {
                let source = store.title(&id).map(|title| title.source.id.clone());
                return self.ask_what_to_download(vec![item.clone()], source, cx);
            }
            Act::Update => return self.update_playlist(item.clone(), cx),
            Act::First => self.change_downloads(false, move |store| store.load_first(&id).map(|()| None)),
            Act::Stop => self.change_downloads(false, move |store| store.stop(&id).map(|()| None)),
            Act::GoOn | Act::Again => self.change_downloads(false, move |store| store.go_on(&id).map(|()| None)),
            Act::Remove | Act::RemoveDownload => {
                self.stop_downloaded(&[id]);
                let item = item.clone();
                self.change_downloads(false, move |store| remove_title(store, &item.id));
            }
            Act::RemoveDownloads => {
                self.stop_downloaded(&ids_in(&store, item));
                let item = item.clone();
                self.change_downloads(false, move |store| remove_all_of(store, &item));
            }
        }
        cx.notify();
    }

    /// A video that plays from one of these files ends before they go, because some systems keep an open file.
    fn stop_downloaded(&mut self, ids: &[String]) {
        let session = self.video.as_ref().and_then(|video| video.session.as_ref());
        let Some((session, now)) = session.and_then(|session| Some((session, session.now_playing()?))) else {
            return;
        };
        if now.is_on_disk && ids.contains(&now.item.id) {
            session.stop();
        }
    }

    /// Takes new titles of a playlist along.
    fn update_playlist(&mut self, item: Item, cx: &mut Context<Self>) {
        let Some(store) = self.downloads.store.clone() else {
            return;
        };
        self.run_task(
            cx,
            move |client| {
                let refused = |error: std::io::Error| jfc_core::api::Error::Refused(error.to_string());
                let titles = client.playlist_items(&item.id)?;
                let known = store
                    .parent(&item.id)
                    .map(|parent| parent.order.clone())
                    .unwrap_or_default();
                let quality = known
                    .iter()
                    .find_map(|id| store.title(id))
                    .and_then(|title| title.quality);
                let new = titles
                    .iter()
                    .filter(|title| !known.contains(&title.id))
                    .map(|title| Wish {
                        item: title.clone(),
                        quality: quality.filter(|_| title.media_type == "Video"),
                        ..Default::default()
                    });
                let new: Vec<_> = new.collect();
                let order = titles.iter().map(|title| title.id.clone()).collect();
                store.add(new).map_err(refused)?;
                store.add_parent(item, order).map_err(refused)
            },
            |app, (), _| app.look_at_downloads(),
        );
    }

    /// How many of the next episodes stay here.
    pub(super) fn keep_episodes(&mut self, series: Item, count: Option<usize>) {
        let Some(store) = self.downloads.store.clone() else {
            return;
        };
        let quality = store.parent(&series.id).and_then(|parent| parent.quality);
        self.change_downloads(true, move |store| store.keep(&series, count, quality).map(|()| None));
    }

    pub(super) fn remove_watched_downloads(&mut self) {
        let Some(store) = self.downloads.store.clone() else {
            return;
        };
        let watched = store.titles().into_iter().filter(|title| title.item.user_data.played);
        let watched: Vec<_> = watched.map(|title| title.item.id.clone()).collect();
        self.stop_downloaded(&watched);
        self.change_downloads(false, move |store| store.remove(&watched).map(|()| None));
    }

    pub(super) fn remove_all_downloads(&mut self) {
        let Some(store) = self.downloads.store.clone() else {
            return;
        };
        let all: Vec<_> = store.titles().iter().map(|title| title.item.id.clone()).collect();
        self.stop_downloaded(&all);
        self.change_downloads(false, move |store| {
            let shows = store.parents().into_iter().filter(|parent| parent.keep.is_some());
            // First these, so that no new episode comes in between.
            let shows: Vec<_> = shows.map(|parent| parent.item.id.clone()).collect();
            let result = shows.iter().try_for_each(|id| store.remove_show(id));
            result.and(store.remove(&all)).map(|()| None)
        });
    }

    /// Stops the whole queue or goes on with it. That stays so after the next start.
    pub(super) fn stop_downloads(&mut self, is_stopped: bool) {
        if let Some(store) = &self.downloads.store {
            store.stop_all(is_stopped);
        }
        self.store.update(|s| s.playback.downloads_stopped = is_stopped);
    }
}

#[cfg(test)]
pub(crate) mod tests;
