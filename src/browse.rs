use jfc_core::api::{
    Client, DisplayPreferences, Error, ExternalUrl, ImageKind, ImageOptions, Item, ItemData, ItemsPage, ItemsQuery,
    Result, UserConfiguration,
};
use jfc_core::news::Words;
use jfc_core::store::{APP_SETTINGS, ChannelOrder, EpisodeArtwork, JELLYFIN_SETTINGS, LibraryView, Settings, Ui};
use jfc_text::{t, texts};

use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::{
    is_tv, language,
    phone::{self, is_phone},
    photos,
    reader::PREFERENCES,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Home,
    /// Only a phone has this page and the next one.
    Libraries,
    Account,
    Favorites,
    Playlists,
    Admin(&'static str),
    Editor(jfc_core::api::AdminEditor, String),
    Metadata(String),
    /// Only a TV has this page. The others ask in a dialog.
    Identify(String),
    Images(String),
    Subtitles(String),
    Lyrics(String),
    SyncPlay,
    LiveTv,
    Guide(i64),
    Recordings,
    Timers(bool),
    Search(String),
    Library(String, String, LibraryOptions),
    Details(String),
    Extras(String, String),
    Themes,
    Plugins,
    Settings,
    /// Everything that is on this device, or the titles of one show, album or playlist.
    Downloads(Option<String>),
    Custom(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibraryOptions {
    pub kind: String,
    pub tab: usize,
    pub filter: usize,
    pub facets: Box<[String; 10]>,
    pub list: bool,
    pub covers: bool,
    pub sort: usize,
    pub descending: bool,
    pub letter: Option<char>,
    /// The entry of `facets` that comes from the card the user opened. It is not part of the view.
    pub opened: Option<usize>,
}

pub const PAGE_SIZE: usize = 100;
/// The lists that are not a library.
pub const SHORT_PAGE: usize = 60;
pub const FILTERS: &[(&str, &str)] = &[
    (texts!("All"), ""),
    (texts!("Unwatched"), "IsUnplayed"),
    (texts!("Watched"), "IsPlayed"),
    (texts!("Favorites"), "IsFavorite"),
    (texts!("In progress"), "IsResumable"),
];

pub const FACETS: [(&str, &str); 10] = [
    (texts!("Genre"), "genres"),
    (texts!("Year"), "years"),
    (texts!("Age rating"), "officialRatings"),
    (texts!("Tag"), "tags"),
    (texts!("Studio"), "studios"),
    (texts!("Audio language"), "audioLanguages"),
    (texts!("Subtitle language"), "subtitleLanguages"),
    (texts!("Status"), "seriesStatus"),
    (texts!("Video"), ""),
    (texts!("Features"), ""),
];

pub const SORTS: &[(&str, &str)] = &[
    (texts!("Title"), "SortName"),
    (texts!("Date added"), "DateCreated"),
    (texts!("Release date"), "PremiereDate"),
    (texts!("Rating"), "CommunityRating"),
    (texts!("Runtime"), "Runtime"),
    (texts!("Last played"), "DatePlayed"),
];

pub const GUIDE_CHANNELS: usize = 12;
pub const GUIDE_CATEGORIES: [(&str, &str); 5] = [
    ("isMovie", texts!("Movies")),
    ("isSeries", texts!("Shows")),
    ("isSports", texts!("Sports")),
    ("isNews", texts!("News")),
    ("isKids", texts!("Kids")),
];
/// Stands next to the names of `GUIDE_CATEGORIES`. The guide of the desktop has no button for it.
pub const GUIDE_FAVORITES: &str = "isFavorite";
/// The time for which one answer has the programs. On a TV and a phone it has only the ones of the chosen kinds, for a
/// day. The others come for the channels on the screen, see `tv/guide.rs`.
pub const GUIDE_TIME: i64 = 10800;
pub const GUIDE_DAY: i64 = 86400;

pub const EPISODE_PRESETS: &[(&str, [&str; 2])] = &[
    (texts!("Default"), ["S{season} E{episode} · {title}", "{series}"]),
    (texts!("Padded"), ["S{season:02}E{episode:02} · {title}", "{series}"]),
    (texts!("Compact"), ["{season}x{episode:02} · {title}", "{series}"]),
    (texts!("Title first"), ["{title}", "{series} · S{season} E{episode}"]),
    (texts!("Series first"), ["{series}", "S{season} E{episode} · {title}"]),
    (texts!("Episode number"), ["E{episode} · {title}", "{series}"]),
    (texts!("Title only"), ["{title}", ""]),
];

pub const HOME_SECTIONS: [(&str, &str); 8] = [
    ("views", texts!("My Media")),
    ("resume", texts!("Continue Watching")),
    ("resume_audio", texts!("Continue Listening")),
    ("resume_book", texts!("Continue Reading")),
    ("live_tv", texts!("On Now")),
    ("next_up", texts!("Next Up")),
    ("latest", texts!("Latest")),
    ("active_recordings", texts!("Active Recordings")),
];

/// The place that the profile gives a row of Home. `None` if it does not show the row.
pub fn home_place(name: &str, sections: &[String]) -> Option<usize> {
    let name = if name.starts_with("Latest ") { "Latest" } else { name };
    let section = HOME_SECTIONS.iter().find(|(_, label)| *label == name)?.0;
    sections.iter().position(|shown| shown == section)
}

/// How many titles of a row of results the server sends at once.
pub fn results_size() -> usize {
    if is_tv() { SHORT_PAGE } else { 20 }
}

/// How many people a search finds. The server cannot send the next part of them.
const PEOPLE_SIZE: usize = 100;

/// The rows with the results of a search, and the kinds of titles in them.
pub const RESULTS: [(&str, &[&str]); 15] = [
    (texts!("Movies"), &["Movie"]),
    (texts!("Shows"), &["Series"]),
    (texts!("Episodes"), &["Episode"]),
    (texts!("Collections"), &["BoxSet"]),
    (texts!("Videos"), &["Video", "MusicVideo", "Trailer"]),
    (texts!("Artists"), &["MusicArtist"]),
    (texts!("Albums"), &["MusicAlbum"]),
    (texts!("Songs"), &["Audio"]),
    (texts!("Channels"), &["LiveTvChannel"]),
    (texts!("Programs"), &["LiveTvProgram"]),
    (texts!("Books"), &["Book", "AudioBook"]),
    (texts!("Photos"), &["Photo", "PhotoAlbum"]),
    (texts!("Playlists"), &["Playlist"]),
    (texts!("Seasons"), &["Season"]),
    (texts!("Folders"), &["Folder"]),
];
/// A phone has this row too, after the episodes. The server has a list of its own for them.
pub const PEOPLE: &str = texts!("People");

/// The names of the rows with the results of a search.
fn result_rows(has_people: bool) -> Vec<&'static str> {
    let mut rows: Vec<_> = RESULTS.iter().map(|(name, _)| *name).collect();
    if has_people {
        rows.insert(3, PEOPLE);
    }
    rows
}

const PROFILE_SECTIONS: [&str; 8] = [
    "smalllibrarytiles",
    "resume",
    "resumeaudio",
    "resumebook",
    "livetv",
    "nextup",
    "latestmedia",
    "activerecordings",
];
// One entry per account or theme. An entry that only one side has stays, and goes to the other side.
const MAPS: [&str; 3] = ["pinned_libraries", "library_views", "theme_colors"];
pub const DATE_FORMATS: &[&str] = &["%m/%d/%Y", "%d/%m/%Y", "%Y-%m-%d", "%B %-d, %Y", "%-d %B %Y", "%Y"];

pub fn release_date(item: &Item, format: &str) -> Option<String> {
    let taken = photos::taken(item).map(|time| time.date());
    let date = taken.or_else(|| item.premiere_date.as_deref()?.get(..10)?.parse().ok());
    let date = date.and_then(|date| shown_day(date, format));
    date.or_else(|| item.production_year.map(|year| year.to_string()))
}

/// A date of the server the way the user wants it.
pub fn day(date: &str, format: &str) -> Option<String> {
    shown_day(date.get(..10)?.parse().ok()?, format)
}

fn shown_day(date: jiff::civil::Date, format: &str) -> Option<String> {
    // The server sends 0001-01-01 for a song without a date.
    (date.year() > 1).then(|| {
        let is_known = DATE_FORMATS.contains(&format) || format == t!("%B %-d, %Y");
        language::date(date, if is_known { format } else { t!("%m/%d/%Y") })
    })
}

/// The rows that the app names. They keep the English names in `Content`, because the pages and the cache know them by
/// these, and `row_title` is what the user reads.
const ROWS: &[&str] = texts!(&[
    "Active Recordings",
    "Albums",
    "Appears in",
    "Cast & Crew",
    "Channels",
    "Collections",
    "Continue Listening",
    "Continue Reading",
    "Continue Watching",
    "Episodes",
    "Extras",
    "Favorites",
    "Frequently Played",
    "Items",
    "Latest",
    "Live TV",
    "More Like This",
    "My Media",
    "Next Up",
    "On Now",
    "Playlist",
    "Playlists",
    "Recently Played",
    "Recordings",
    "Seasons",
    "Special Features",
    "Suggestions",
    "Tracks",
    "Trailers",
]);

pub fn row_title(name: &str) -> String {
    if let Some(row) = ROWS.iter().find(|row| **row == name) {
        return t(row).to_owned();
    }
    match name.strip_prefix("Latest ") {
        Some(library) if is_tv() => t!("Recently Added in %{library}", library = library),
        Some(library) => t!("Latest %{library}", library = library),
        _ => match name.strip_prefix("More from ") {
            Some("this season") => t!("More from this season").to_owned(),
            Some(season) => t!("More from %{season}", season = season),
            None => name.to_owned(),
        },
    }
}

pub fn end_time(format: &str, now: &jiff::Zoned, duration: f64, position: f64) -> Option<String> {
    end(format, now, duration, position).map(|time| t!("Ends at %{time}", time = time))
}

/// The time when a title is over.
pub fn end(format: &str, now: &jiff::Zoned, duration: f64, position: f64) -> Option<String> {
    let seconds = (duration - position).ceil() as i64;
    if seconds <= 0 {
        return None;
    }
    let end = now.checked_add(std::time::Duration::from_secs(seconds as u64)).ok()?;
    Some(end.strftime(format).to_string())
}

pub fn episode_label(
    mut pattern: &str,
    title: &str,
    series: &str,
    season: i32,
    episode: i32,
) -> (String, Vec<std::ops::Range<usize>>) {
    use std::fmt::Write;

    let mut text = String::new();
    let mut links = Vec::new();
    while let Some((prefix, rest)) = pattern.split_once('{') {
        text.push_str(prefix);
        let Some((field, tail)) = rest.split_once('}') else {
            text.push('{');
            text.push_str(rest);
            return (text, links);
        };
        match field {
            "title" => text.push_str(title),
            "series" => {
                let start = text.len();
                text.push_str(series);
                if !series.trim().is_empty() {
                    links.push(start..text.len());
                }
            }
            "season" => write!(text, "{season}").unwrap(),
            "episode" => write!(text, "{episode}").unwrap(),
            "season:02" => write!(text, "{season:02}").unwrap(),
            "episode:02" => write!(text, "{episode:02}").unwrap(),
            _ => write!(text, "{{{field}}}").unwrap(),
        }
        pattern = tail;
    }
    text.push_str(pattern);
    (text, links)
}

/// The years of a show. `range` writes the first one and the last one, which is not there while the show goes on.
pub fn series_years(item: &Item, range: impl FnOnce(&str, Option<&str>) -> String) -> Option<String> {
    release_date(item, "%Y").map(|start| {
        let end = item
            .end_date
            .as_deref()
            .and_then(|v| v.get(..10))
            .and_then(|v| v.parse::<jiff::civil::Date>().ok())
            .map(|v| v.year().to_string());
        match end {
            Some(end) if end > start => range(&start, Some(&end)),
            None if item.status.as_deref() == Some("Continuing") => range(&start, None),
            _ => start,
        }
    })
}

pub fn series_caption(item: &Item) -> Option<String> {
    series_years(item, |start, end| match end {
        Some(end) => format!("{start} - {end}"),
        None => t!("%{year} - Present", year = start),
    })
}

impl LibraryOptions {
    /// Whether the library can have photos.
    pub fn may_have_photos(&self) -> bool {
        matches!(self.kind.as_str(), "homevideos" | "photos")
    }

    pub fn tabs(&self) -> &'static [&'static str] {
        match self.kind.as_str() {
            "movies" if is_tv() || phone::is_phone() => {
                texts!(&["Movies", "Suggestions", "Genres", "Collections", "Studios"])
            }
            "movies" => texts!(&["Movies", "Suggestions", "Genres", "Studios", "Collections"]),
            "tvshows" => texts!(&["Shows", "Suggestions", "Upcoming", "Episodes", "Genres", "Studios"]),
            "music" => texts!(&["Albums", "Suggestions", "Album artists", "Artists", "Songs", "Genres"]),
            _ => &[],
        }
    }

    pub fn tab(&self) -> &'static str {
        self.tabs().get(self.tab).copied().unwrap_or_default()
    }

    /// The name of the tab in `library_views`.
    pub fn view_name(&self) -> &'static str {
        Some(self.tab()).filter(|tab| !tab.is_empty()).unwrap_or("Items")
    }

    pub fn show(&mut self, view: &LibraryView) {
        let find = |list: &[(&str, &str)], name: &str| list.iter().position(|(_, value)| *value == name);
        self.sort = find(SORTS, &view.sort).unwrap_or_default();
        self.filter = find(FILTERS, &view.filter).unwrap_or_default();
        self.descending = view.descending;
        self.list = view.list;
        self.covers = view.covers;
        for (n, (name, _)) in FACETS.iter().enumerate().filter(|(n, _)| self.opened != Some(*n)) {
            self.facets[n] = view.facets.get(*name).cloned().unwrap_or_default();
        }
        self.clear_letter();
    }

    /// In the order of the names a letter is a place in the list, and no filter.
    fn clear_letter(&mut self) {
        if self.sort == 0 {
            self.letter = None;
        }
    }

    /// Makes a change of the user, and puts only what it changed into `view`.
    pub fn change(&mut self, view: &mut LibraryView, change: impl FnOnce(&mut Self)) {
        let before = self.clone();
        change(self);
        self.clear_letter();
        if self.sort != before.sort {
            view.sort = SORTS[self.sort].1.into();
        }
        if self.filter != before.filter {
            view.filter = FILTERS[self.filter].1.into();
        }
        if self.descending != before.descending {
            view.descending = self.descending;
        }
        if self.list != before.list {
            view.list = self.list;
        }
        if self.covers != before.covers {
            view.covers = self.covers;
        }
        for (n, (name, _)) in FACETS.iter().enumerate() {
            let value = &self.facets[n];
            if *value == before.facets[n] {
                continue;
            }
            self.opened = self.opened.filter(|opened| *opened != n);
            if value.is_empty() {
                view.facets.remove(*name);
            } else {
                view.facets.insert((*name).into(), value.clone());
            }
        }
    }

    pub fn path(&self) -> &'static str {
        match self.tab() {
            "Album artists" => "Artists/AlbumArtists",
            "Upcoming" => "Shows/Upcoming",
            tab @ ("Artists" | "Genres" | "Studios") => tab,
            _ => "Items",
        }
    }

    /// Whether the server counts the titles in each one of the list, see `ItemsQuery::is_light`.
    fn has_counts(&self) -> bool {
        match self.tab() {
            "Shows" | "Albums" | "Album artists" | "Artists" | "Collections" => true,
            "" => matches!(self.kind.as_str(), "" | "boxsets"),
            _ => false,
        }
    }

    pub fn item_kind(&self) -> Option<&'static str> {
        match self.tab() {
            "Movies" => Some("Movie"),
            "Shows" => Some("Series"),
            "Episodes" => Some("Episode"),
            "Albums" => Some("MusicAlbum"),
            "Songs" => Some("Audio"),
            "Collections" => Some("BoxSet"),
            _ => None,
        }
    }

    /// The same query with the folders first. A library with photos on a TV starts with its albums.
    pub fn query_with_albums(&self, id: &str, start: usize, has_albums: bool) -> ItemsQuery {
        let mut query = self.query(id, start);
        if has_albums {
            query.sort_by.insert(0, "IsFolder".into());
        }
        query
    }

    pub fn query(&self, id: &str, start: usize) -> ItemsQuery {
        let mut query = ItemsQuery {
            parent_id: Some(id.to_owned()),
            sort_by: vec![SORTS[self.sort].1.into()],
            descending: self.descending,
            start,
            limit: Some(PAGE_SIZE),
            ..Default::default()
        };
        if matches!(self.tab(), "Episodes" | "Albums" | "Songs" | "Collections") {
            query.recursive = true;
        }
        match self.tab() {
            // The server does not say how many there are, so a part would look like the whole list.
            "Upcoming" => query.limit = None,
            "Episodes" if self.sort == 0 => query.sort_by.insert(0, "SeriesSortName".into()),
            "Songs" if self.sort == 0 => query.sort_by = vec!["Name".into()],
            _ => {}
        }
        if self.filter != 0 {
            query.filters.push(FILTERS[self.filter].1.into());
        }
        let [genre, year, rating, tag, more @ ..] = &*self.facets;
        if !genre.is_empty() {
            query.genres.push(genre.clone());
        }
        if let Ok(year) = year.parse() {
            query.years.push(year);
        }
        if !rating.is_empty() {
            query.official_ratings.push(rating.clone());
        }
        if !tag.is_empty() {
            query.tags.push(tag.clone());
        }
        for (n, value) in more.iter().enumerate().filter(|(_, value)| !value.is_empty()) {
            let (key, value) = value.split_once('=').unwrap_or((FACETS[n + 4].1, value));
            query.extra.push((key.into(), value.into()));
            if n > 0 {
                query.recursive = true;
            }
        }
        if query.recursive {
            query.types = self.item_kind().into_iter().map(str::to_owned).collect();
        }
        match self.letter {
            Some('#') => query.name_less_than = Some("A".into()),
            Some(letter) => query.name_starts_with = Some(letter.to_string()),
            None => {}
        }
        query
    }
}

#[derive(Clone, Default)]
pub struct Content {
    pub item: Option<Item>,
    pub romaji: Option<String>,
    pub rows: Vec<(String, Vec<Item>)>,
    pub sections: Option<Vec<String>>,
    pub settings: Map<String, Value>,
    pub app_preferences: Option<BTreeMap<String, Option<String>>>,
    pub tuners: serde_json::Value,
    pub server_data: serde_json::Value,
    pub log_offset: usize,
    pub confirm_action: Option<&'static str>,
    /// Where the lines of the open log start, once somebody has asked for them.
    pub log_lines: Vec<usize>,
    pub admin_user: Option<usize>,
    pub admin_folders: Option<Vec<(String, String)>>,
    pub admin_ratings: Vec<([Value; 2], String)>,
    pub admin_edits: serde_json::Map<String, serde_json::Value>,
    pub programs: Vec<Item>,
    pub total: usize,
    pub more: bool,
    /// How many albums a library with photos starts with on a TV. `None` for a library without photos.
    pub albums: Option<usize>,
    /// The library has photos, also if all of them come behind this part.
    pub has_photos: bool,
    /// The rows that an error has kept away. While Home loads, also the ones that are still on their way.
    pub lost: Vec<Lost>,
    /// Home still loads, and the rows that are on their way are empty.
    pub has_gaps: bool,
    /// The open season of a show on a TV, and its episodes. Only a refresh brings them.
    pub season: Option<(String, Vec<Item>)>,
    /// The rows of Home are from the downloads. They stay until the server has sent others.
    pub is_from_disk: bool,
    /// The words below the shows of Home that the app knew when it was last open.
    pub news: HashMap<String, Words>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lost {
    name: String,
    /// Two libraries can have the same name. This is how many rows with it come before.
    nth: usize,
    /// The rest of the row is here.
    is_part: bool,
}

/// A row of Home that the server was asked for.
struct Row {
    /// The section or the library.
    id: String,
    name: String,
    answer: Option<Titles>,
    /// Whether nothing comes after this answer.
    is_done: bool,
}

/// Rows with their names.
type Rows = Vec<(String, Vec<Item>)>;

/// The titles of a row of Home, and whether they have their details.
type Titles = Result<(Vec<Item>, bool)>;

/// What Home asks the server for.
enum Ask {
    Section(String),
    /// The new titles of a library, and whether they come without their marks first.
    Latest(String, bool),
}

impl Row {
    fn new(id: &str, name: String) -> Self {
        Self {
            id: id.into(),
            name,
            answer: None,
            is_done: false,
        }
    }
}

impl Content {
    /// Puts the rows of Home below the libraries, in the order of the profile. One that is still on its way is empty.
    fn take_rows(&mut self, rows: &[Row]) {
        self.rows.truncate(1);
        self.lost.clear();
        self.has_gaps = true;
        for row in rows {
            match &row.answer {
                Some(Ok((items, is_whole))) => drop(self.add_latest(&row.name, Ok((items.clone(), *is_whole)))),
                Some(Err(Error::Forbidden)) => {}
                Some(Err(_)) => self.lose(&row.name, false),
                None => {
                    self.lose(&row.name, true);
                    self.rows.push((row.name.clone(), Vec::new()));
                }
            }
        }
    }

    /// The rows that are here, for a page that has none yet. The others come between them later.
    pub fn without_gaps(&self) -> Self {
        let mut content = self.clone();
        if std::mem::take(&mut content.has_gaps) {
            let mut is_first = true;
            content
                .rows
                .retain(|(_, items)| std::mem::take(&mut is_first) || !items.is_empty());
            content.lost.clear();
        }
        content
    }

    /// Whether nothing goes from the page when it takes this in place of `shown`. The people and the episodes of a phone
    /// and a TV do not come with the page.
    pub fn has_rows_of(&self, shown: &Self) -> bool {
        let has = |name: &str| self.rows.iter().any(|(other, _)| other == name);
        let mut names = shown.rows.iter().map(|(name, _)| name.as_str());
        names.all(|name| matches!(name, "Cast & Crew" | "Episodes") || has(name))
    }

    /// The titles that came without their marks. People have none, and the card of the trailers has the id of its page.
    pub fn unmarked(&self) -> impl Iterator<Item = &Item> {
        let titles = self.rows.iter().flat_map(|(_, items)| items);
        titles.filter(|item| lacks_marks(item) && !matches!(item.kind.as_str(), "Person" | "Extras" | "RemoteTrailer"))
    }

    /// Takes the marks of titles that came without them from a page that has these titles too.
    pub fn take_marks(&mut self, old: &Self) {
        let marked = old.rows.iter().flat_map(|(_, items)| items);
        fill(self.rows.iter_mut().flat_map(|(_, items)| items), marked);
    }

    /// Whether there is still a card in the place of every card when `next` is shown instead.
    pub fn keeps_places(&self, next: &Content) -> bool {
        let mut rows = self.rows.iter().zip(&next.rows);
        self.rows.len() <= next.rows.len() && rows.all(|(old, new)| old.0 == new.0 && old.1.len() == new.1.len())
    }

    /// Adds a row and says whether there is something in it.
    fn add(&mut self, name: &str, answer: Result<Vec<Item>>) -> bool {
        match answer {
            Ok(items) if !items.is_empty() => {
                self.rows.push((name.into(), items));
                true
            }
            // An account that may not see this has no such row.
            Ok(_) | Err(Error::Forbidden) => false,
            Err(_) => {
                self.lose(name, false);
                false
            }
        }
    }

    /// Adds the new titles of a library. Without its details the row is not whole.
    fn add_latest(&mut self, name: &str, answer: Result<(Vec<Item>, bool)>) -> bool {
        let answer = answer.map(|(items, is_whole)| {
            if !is_whole {
                self.lose(name, true);
            }
            items
        });
        self.add(name, answer)
    }

    /// Notes that the titles of this row lack their marks.
    fn lose_marks(&mut self, row: usize) {
        let name = self.rows[row].0.clone();
        self.lost.push(Lost {
            nth: self.rows[..row].iter().filter(|(other, _)| *other == name).count(),
            name,
            is_part: true,
        });
    }

    /// Notes a row that is missing at this place, or a part of the one that comes next.
    pub(crate) fn lose(&mut self, name: &str, is_part: bool) {
        let rows = self.rows.iter().filter(|(row, _)| row == name).count();
        let lost = self.lost.iter().filter(|lost| lost.name == name && !lost.is_part);
        self.lost.push(Lost {
            name: name.into(),
            nth: rows + lost.count(),
            is_part,
        });
    }

    /// Puts an entry of a playlist somewhere else, or takes it away.
    pub fn move_entry(&mut self, row: usize, entry: &str, to: Option<usize>) {
        let Some((_, titles)) = self.rows.get_mut(row) else {
            return;
        };
        let is_it = |title: &Item| title.playlist_item_id.as_deref() == Some(entry);
        if let Some(from) = titles.iter().position(is_it) {
            let title = titles.remove(from);
            if let Some(to) = to {
                titles.insert(to.min(titles.len()), title);
            }
        }
    }

    /// Takes titles out of all rows.
    pub fn remove(&mut self, ids: &[String]) {
        if let (Some(albums), Some((_, titles))) = (&mut self.albums, self.rows.first()) {
            let gone = titles.iter().filter(|title| title.is_folder && ids.contains(&title.id));
            *albums = albums.saturating_sub(gone.count());
        }
        for (_, titles) in &mut self.rows {
            titles.retain(|title| !ids.contains(&title.id));
        }
    }

    /// The names of the rows, and how many rows with the same name come before.
    pub fn names(&self) -> Vec<(String, usize)> {
        let mut seen = HashMap::new();
        let names = self.rows.iter().map(|(name, _)| {
            let count = seen.entry(name).or_insert(0);
            *count += 1;
            (name.clone(), *count - 1)
        });
        names.collect()
    }

    /// Takes the rows that are lost from the page that was here before. Returns the ones that it did not have either.
    pub fn keep_lost(&mut self, old: &Self) -> Vec<String> {
        let known = old.names();
        let mut missing = Vec::new();
        for lost in std::mem::take(&mut self.lost) {
            let row = (lost.name, lost.nth);
            let names = self.names();
            let place = |row: &(String, usize)| names.iter().position(|name| name == row);
            let here = place(&row).filter(|_| lost.is_part);
            let Some(at) = known.iter().position(|name| *name == row) else {
                let is_empty = here.is_none_or(|part| self.rows[part].1.is_empty());
                missing.extend(is_empty.then_some(row.0));
                continue;
            };
            let kept = old.rows[at].clone();
            match here {
                Some(part) => self.rows[part] = kept,
                None => {
                    let before = known[..at].iter().rev().find_map(place);
                    self.rows.insert(before.map_or(0, |n| n + 1), kept);
                }
            }
        }
        self.rows
            .retain(|(name, items)| !items.is_empty() || !missing.contains(name));
        missing
    }

    pub fn titles(&mut self) -> impl Iterator<Item = &mut Item> {
        let rows = self.rows.iter_mut().flat_map(|(_, items)| items);
        self.item.iter_mut().chain(rows)
    }

    pub fn schedule(&mut self, index: usize) -> Option<&mut Value> {
        let policy = &self.server_data[self.admin_user?]["Policy"];
        self.admin_edits
            .entry("AccessSchedules")
            .or_insert_with(|| policy["AccessSchedules"].clone())
            .get_mut(index)
    }
}

#[derive(Clone, Copy)]
pub enum HomeEdit {
    Show(&'static str),
    Hide(&'static str),
    Swap(&'static str, &'static str),
}

impl HomeEdit {
    fn apply(self, slots: &mut Vec<String>) {
        let find = |key| slots.iter().position(|slot| section_key(slot) == Some(key));
        match self {
            Self::Swap(a, b) => {
                if let (Some(a), Some(b)) = (find(a), find(b)) {
                    slots.swap(a, b);
                }
            }
            Self::Hide(key) => {
                for slot in slots.iter_mut().filter(|slot| section_key(slot) == Some(key)) {
                    *slot = "none".into();
                }
            }
            Self::Show(key) => {
                let used = slots.iter().rposition(|slot| slot != "none").map_or(0, |last| last + 1);
                let free = slots.iter().position(|slot| slot == "none");
                if find(key).is_none()
                    && let Some(free) = free
                    && let Some(n) = HOME_SECTIONS.iter().position(|(name, _)| *name == key)
                {
                    slots.remove(if used == slots.len() { free } else { used });
                    slots.insert(used.min(slots.len()), PROFILE_SECTIONS[n].into());
                }
            }
        }
    }

    pub fn preview(self, sections: &mut Vec<String>) {
        let name = |key: &String| HOME_SECTIONS.iter().position(|(name, _)| name == key);
        let mut slots: Vec<_> = sections
            .iter()
            .filter_map(|key| Some(PROFILE_SECTIONS[name(key)?].to_owned()))
            .collect();
        slots.resize(10, "none".into());
        self.apply(&mut slots);
        *sections = section_keys(&slots);
    }
}

fn section_key(slot: &str) -> Option<&'static str> {
    let slot = if slot == "librarybuttons" {
        PROFILE_SECTIONS[0]
    } else {
        slot
    };
    let n = PROFILE_SECTIONS.iter().position(|section| *section == slot)?;
    Some(HOME_SECTIONS[n].0)
}

fn section_keys(slots: &[String]) -> Vec<String> {
    let mut keys = Vec::new();
    for key in slots.iter().filter_map(|slot| section_key(slot)) {
        if !keys.iter().any(|k| k == key) {
            keys.push(key.to_owned());
        }
    }
    keys
}

fn home_slots<'a>(stored: impl Fn(&str) -> Option<&'a str>) -> Vec<String> {
    (0..10)
        .map(|slot| match stored(&format!("homesection{slot}")).unwrap_or_default() {
            "" => PROFILE_SECTIONS[..7].get(slot).copied().unwrap_or("none").to_owned(),
            "folders" => PROFILE_SECTIONS[0].to_owned(),
            section => section.to_owned(),
        })
        .collect()
}

fn home_sections(preferences: &DisplayPreferences) -> Vec<String> {
    section_keys(&home_slots(|key| preferences.custom_prefs.get(key)?.as_deref()))
}

/// `own` is the app's own object, if the server has sent it.
fn profile_playback(
    user: &UserConfiguration,
    preferences: &DisplayPreferences,
    own: Option<&BTreeMap<String, Option<String>>>,
) -> Map<String, Value> {
    let user = json!(user);
    let value = |field: &str| match user.get(field) {
        Some(Value::Null) => Some("".into()),
        Some(value) => Some(value.clone()),
        None => {
            let text = preferences.custom_prefs.get(field)?.as_deref()?;
            if field.starts_with("skip") {
                let length = text.parse::<f64>().ok()?;
                // The server says 10 seconds for everybody who has never chosen how far to go back.
                if field == "skipBackLength" && length == 10000. && !own?.contains_key("seek_backward") {
                    return Some(json!(Settings::default().playback.seek_back));
                }
                return (length > 0.).then(|| json!(length / 1000.));
            }
            Some(text.parse::<bool>().map_or_else(|_| text.into(), Value::from))
        }
    };
    let shared = JELLYFIN_SETTINGS.iter();
    shared
        .filter_map(|(name, field)| Some(((*name).to_owned(), value(field)?)))
        .collect()
}

fn save_playback(client: &Client, mut values: Map<String, Value>) -> Result<()> {
    for name in ["audio_language", "subtitle_language"] {
        if let Some(language) = values.get_mut(name)
            && let Some(code) = language.as_str().filter(|code| !code.is_empty())
        {
            *language = client.language_code(code)?.into();
        }
    }
    let (web, user): (Vec<_>, Vec<_>) = JELLYFIN_SETTINGS
        .iter()
        .filter_map(|(name, field)| Some(((*field).to_owned(), values.remove(*name)?)))
        .partition(|(field, _)| field.starts_with("skip") || field.starts_with("livetv-"));
    let saved = match user.is_empty() {
        true => Ok(()),
        false => client.edit_user_configuration(|configuration| configuration.extend(user)),
    };
    if !web.is_empty() {
        let milliseconds = |value: Value| (value.as_f64().unwrap_or_default() * 1000.).round().to_string();
        let web = web.into_iter().map(|(field, value)| {
            let value = if field.starts_with("skip") {
                milliseconds(value).into()
            } else {
                to_text(&value)
            };
            (field, value)
        });
        client.edit_display_preferences("usersettings", "emby", |custom| custom.extend(web))?;
    }
    saved
}

/// A setting that is text is stored as it is, and every other one as JSON.
fn from_text(default: &Value, text: &str) -> Option<Value> {
    match default {
        Value::String(_) => Some(text.into()),
        _ => serde_json::from_str(text).ok(),
    }
}

fn to_text(value: &Value) -> Value {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned).into()
}

fn app_settings(stored: &BTreeMap<String, Option<String>>) -> Map<String, Value> {
    let default = Settings::default().shared();
    let value = |name: &str| from_text(default.get(name)?, stored.get(name)?.as_deref()?);
    let settings = APP_SETTINGS.iter();
    settings
        .filter_map(|name| Some(((*name).to_owned(), value(name)?)))
        .collect()
}

fn save_app_settings(client: &Client, before: &Map<String, Value>, after: Map<String, Value>) -> Result<()> {
    if after.is_empty() {
        return Ok(());
    }
    client.edit_display_preferences("usersettings", PREFERENCES, |custom| {
        for (name, value) in after {
            let stored = custom.get(&name).and_then(Value::as_str);
            let mut stored = stored
                .and_then(|text| serde_json::from_str(text).ok())
                .unwrap_or_default();
            merge(&mut stored, before.get(&name), &value);
            custom.insert(name, to_text(&stored));
        }
    })
}

/// Makes the change from `before` to `after` in `value`, and keeps the other entries of an object.
fn merge(value: &mut Value, before: Option<&Value>, after: &Value) {
    if let (Value::Object(value), Some(Value::Object(before)), Value::Object(after)) = (&mut *value, before, after) {
        value.retain(|key, _| after.contains_key(key) || !before.contains_key(key));
        for (key, after) in after.iter().filter(|(key, after)| before.get(*key) != Some(*after)) {
            merge(value.entry(key).or_insert(Value::Null), before.get(key), after);
        }
    } else {
        value.clone_from(after);
    }
}

fn add_missing(stored: &mut Map<String, Value>, local: &Map<String, Value>) {
    for (key, value) in local {
        stored.entry(key).or_insert_with(|| value.clone());
    }
}

/// What the app's own object in the profile does not have yet. Default values do not go up: on a new computer they
/// would win over what the user has set on another one.
pub fn missing<'a>(stored: impl Fn(&str) -> Option<&'a str>, local: &Map<String, Value>) -> Map<String, Value> {
    let default = Settings::default().shared();
    let local = local.iter().filter(|(name, _)| APP_SETTINGS.contains(&name.as_str()));
    local
        .filter_map(|(name, local)| {
            let value = match stored(name) {
                None if default.get(name) == Some(local) => return None,
                None => local.clone(),
                Some(text) if MAPS.contains(&name.as_str()) => {
                    let mut entries: Map<String, Value> = serde_json::from_str(text).ok()?;
                    let known = entries.len();
                    add_missing(&mut entries, local.as_object()?);
                    (entries.len() > known).then(|| entries.into())?
                }
                Some(_) => return None,
            };
            Some((name.clone(), to_text(&value)))
        })
        .collect()
}

pub fn edit_home(client: &Client, edit: HomeEdit) -> Result<()> {
    client.edit_display_preferences("usersettings", "emby", |custom| {
        let mut slots = home_slots(|key| custom.get(key)?.as_str());
        edit.apply(&mut slots);
        for (slot, section) in slots.into_iter().enumerate() {
            custom.insert(format!("homesection{slot}"), section.into());
        }
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Library {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub my_media: bool,
    pub latest: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub sections: Vec<String>,
    pub libraries: Vec<Library>,
    pub hide_watched: bool,
    pub settings: Map<String, Value>,
}

#[derive(Clone)]
pub enum ProfileEdit {
    Section(HomeEdit),
    MyMedia(String, bool),
    Latest(String, bool),
    SwapLibraries(String, String),
    HideWatched(bool),
    Settings(Map<String, Value>, Map<String, Value>),
    Missing(Map<String, Value>),
}

impl Profile {
    pub fn load(client: &Client) -> Result<Self> {
        std::thread::scope(|scope| {
            let preferences = scope.spawn(|| client.display_preferences("usersettings", "emby"));
            let user = scope.spawn(|| client.me());
            let app = scope.spawn(|| client.display_preferences("usersettings", PREFERENCES));
            let views = client.all_views()?;
            let user = user.join().unwrap()?.configuration;
            let preferences = preferences.join().unwrap()?;
            let app = app.join().unwrap()?.custom_prefs;
            let mut settings = profile_playback(&user, &preferences, Some(&app));
            settings.extend(app_settings(&app));
            let library = |view: Item| Library {
                my_media: !user.my_media_excludes.contains(&view.id),
                latest: has_latest(&view).then(|| !user.latest_items_excludes.contains(&view.id)),
                kind: view.data.collection_type.unwrap_or_default(),
                id: view.data.id,
                name: view.data.name,
            };
            Ok(Self {
                sections: home_sections(&preferences),
                libraries: views.into_iter().map(library).collect(),
                hide_watched: user.hide_played_in_latest,
                settings,
            })
        })
    }

    /// Takes over what the server has. A setting that has no value there stays as it was.
    pub fn update(&mut self, mut stored: Self) {
        for name in MAPS {
            if let Some(Value::Object(kept)) = self.settings.get(name)
                && let Some(Value::Object(stored)) = stored.settings.get_mut(name)
            {
                add_missing(stored, kept);
            }
        }
        let mut settings = std::mem::take(&mut self.settings);
        settings.append(&mut stored.settings);
        *self = Self { settings, ..stored };
    }

    /// The change that the server does not know yet.
    pub fn unsent(&self, settings: &Settings) -> Option<ProfileEdit> {
        let (mut before, mut after) = (self.settings.clone(), settings.shared());
        after.retain(|name, value| before.get(name) != Some(value));
        before.retain(|name, _| after.contains_key(name));
        (!after.is_empty()).then_some(ProfileEdit::Settings(before, after))
    }

    /// Puts the profile into the settings, without the values that this version cannot read. `unsent` is added on top.
    pub fn apply(&mut self, unsent: Option<ProfileEdit>, settings: &mut Settings) {
        settings.keep_shared(&self.settings);
        settings.ui.home_sections.clone_from(&self.sections);
        self.settings = settings.shared();
        if let Some(unsent) = unsent {
            let mut shown = self.clone();
            unsent.preview(&mut shown);
            settings.keep_shared(&shown.settings);
        }
    }
}

impl ProfileEdit {
    pub fn preview(self, profile: &mut Profile) {
        let libraries = &mut profile.libraries;
        let find = |id| libraries.iter().position(|library| library.id == id);
        match self {
            Self::Section(edit) => edit.preview(&mut profile.sections),
            Self::MyMedia(id, shown) => {
                if let Some(n) = find(id) {
                    libraries[n].my_media = shown;
                }
            }
            Self::Latest(id, shown) => {
                if let Some(n) = find(id) {
                    libraries[n].latest = Some(shown);
                }
            }
            Self::SwapLibraries(a, b) => {
                if let (Some(a), Some(b)) = (find(a), find(b)) {
                    libraries.swap(a, b);
                }
            }
            Self::HideWatched(hide) => profile.hide_watched = hide,
            Self::Settings(before, after) => {
                for (name, value) in &after {
                    merge(
                        profile.settings.entry(name).or_insert(Value::Null),
                        before.get(name),
                        value,
                    );
                }
            }
            Self::Missing(_) => {}
        }
    }

    pub fn save(self, client: &Client) -> Result<()> {
        let show = |user: &mut serde_json::Map<_, _>, key: &str, id: String, shown: bool| {
            let mut hidden: Vec<String> = ids(user.get(key));
            hidden.retain(|other| *other != id);
            if !shown {
                hidden.push(id);
            }
            user.insert(key.into(), hidden.into());
        };
        match self {
            Self::Section(edit) => edit_home(client, edit),
            Self::MyMedia(id, shown) => client.edit_user_configuration(|user| show(user, "MyMediaExcludes", id, shown)),
            Self::Latest(id, shown) => {
                client.edit_user_configuration(|user| show(user, "LatestItemsExcludes", id, shown))
            }
            Self::SwapLibraries(a, b) => {
                let mut order: Vec<_> = client.all_views()?.into_iter().map(|view| view.data.id).collect();
                let find = |id| order.iter().position(|other| *other == id);
                if let (Some(a), Some(b)) = (find(a), find(b)) {
                    order.swap(a, b);
                }
                client.edit_user_configuration(|user| {
                    let mut stored = ids(user.get("OrderedViews"));
                    stored.retain(|id| !order.contains(id));
                    order.append(&mut stored);
                    user.insert("OrderedViews".into(), order.into());
                })
            }
            Self::HideWatched(hide) => client.edit_user_configuration(|user| {
                user.insert("HidePlayedInLatest".into(), hide.into());
            }),
            Self::Settings(before, after) => {
                let own = |(name, _): &(String, _)| APP_SETTINGS.contains(&name.as_str());
                let (mut app, playback): (Map<_, _>, Map<_, _>) = after.into_iter().partition(own);
                // Says that it was chosen, see `profile_playback`.
                if let Some(back) = playback.get("seek_backward") {
                    app.insert("seek_backward".into(), back.clone());
                }
                let saved = save_app_settings(client, &before, app);
                save_playback(client, playback).and(saved)
            }
            Self::Missing(local) => client.edit_display_preferences("usersettings", PREFERENCES, |custom| {
                let missing = missing(|name| custom.get(name)?.as_str(), &local);
                custom.extend(missing);
            }),
        }
    }
}

fn ids(stored: Option<&serde_json::Value>) -> Vec<String> {
    let stored = stored.and_then(serde_json::Value::as_array);
    let ids = stored.into_iter().flatten().filter_map(|id| id.as_str());
    ids.map(str::to_owned).collect()
}

fn has_latest(view: &Item) -> bool {
    let kind = view.collection_type.as_deref();
    !matches!(kind, Some("playlists" | "livetv" | "boxsets" | "channels" | "folders"))
}

/// The titles with their shows in place of the episodes and seasons. An episode knows only the name and the picture of its
/// show.
fn latest_shows(items: Vec<Item>) -> Vec<Item> {
    let series_id = |item: &Item| {
        match item.kind.as_str() {
            "Episode" => item.series_id.clone(),
            "Season" => item.series_id.clone().or_else(|| item.parent_id.clone()),
            _ => None,
        }
        .filter(|id| !id.is_empty())
    };
    let is_show = |item: &&Item| item.kind == "Series";
    let shows: HashMap<_, _> = items
        .iter()
        .filter(is_show)
        .map(|show| (show.id.clone(), show.clone()))
        .collect();
    let mut seen = HashSet::new();
    let titles = items.into_iter().filter_map(|item| {
        let title = if matches!(item.kind.as_str(), "Episode" | "Season") {
            let id = series_id(&item)?;
            match shows.get(&id) {
                Some(show) => show.clone(),
                None => {
                    let picture = item.series_primary_image_tag.as_deref().unwrap_or_default();
                    let show = json!({"Type": "Series", "IsFolder": true, "Name": item.series_name, "Id": id,
                        "ImageTags": {"Primary": picture}});
                    serde_json::from_value(show).ok()?
                }
            }
        } else {
            item
        };
        seen.insert(title.id.clone()).then_some(title)
    });
    titles.collect()
}

/// Whether the server was not asked for the marks of the user, see `ItemsQuery::is_light`.
pub(crate) fn lacks_marks(item: &Item) -> bool {
    item.raw.get("UserData").is_none()
}

/// Puts the titles of `whole` in the place of the same ones without marks.
pub(crate) fn fill<'a>(items: impl Iterator<Item = &'a mut Item>, whole: impl Iterator<Item = &'a Item>) {
    let mut light = items.filter(|item| lacks_marks(item)).peekable();
    if light.peek().is_none() {
        return;
    }
    let whole = whole.filter(|item| !lacks_marks(item));
    let whole: HashMap<_, _> = whole.map(|item| (item.id.as_str(), item)).collect();
    for item in light {
        if let Some(whole) = whole.get(item.id.as_str()) {
            *item = (*whole).clone();
        }
    }
}

/// The titles of these pages come without their marks at first, and `Desktop::load_marks` asks for them.
pub(crate) fn marks_come_later(page: &Page, item: Option<&Item>) -> bool {
    match page {
        Page::Library(_, _, options) => options.has_counts(),
        Page::Details(_) => item.is_some_and(|item| {
            matches!(
                item.kind.as_str(),
                "Person" | "MusicArtist" | "Genre" | "MusicGenre" | "Studio" | "Year" | "BoxSet"
            )
        }),
        _ => false,
    }
}

pub(crate) fn by_id(client: &Client, ids: Vec<String>) -> Result<Vec<Item>> {
    let query = ItemsQuery {
        ids,
        recursive: true,
        ..Default::default()
    };
    Ok(client.items(&query)?.items)
}

fn channels(ui: &Ui, start: usize, limit: usize) -> ItemsQuery {
    let mut query = ItemsQuery {
        start,
        limit: Some(limit),
        extra: vec![("enableFavoriteSorting".into(), ui.favorite_channels_first.to_string())],
        ..Default::default()
    };
    if ui.channel_order == ChannelOrder::DatePlayed {
        (query.sort_by, query.descending) = (vec!["DatePlayed".into()], true);
    }
    query
}

/// The kinds of programs that the guide shows. Empty is all.
pub fn guide_kinds(ui: &Ui) -> Vec<&'static str> {
    let kinds = GUIDE_CATEGORIES.iter().map(|(name, _)| *name);
    kinds
        .filter(|name| ui.guide_categories.iter().any(|c| c == name))
        .collect()
}

fn guide_channels(ui: &Ui, start: usize, limit: usize, is_tv: bool) -> ItemsQuery {
    let mut query = channels(ui, start, limit);
    if is_tv && ui.guide_categories.iter().any(|c| c == GUIDE_FAVORITES) {
        query.extra.push(("isFavorite".into(), "true".into()));
    }
    query
}

/// Channels with the programs that are on now.
pub fn channels_now(client: &Client, ui: &Ui, start: usize, limit: usize) -> Result<ItemsPage> {
    let mut query = channels(ui, start, limit);
    query.extra.push(("enableCurrentProgram".into(), "true".into()));
    client.live_channels(&query)
}

pub fn next_up_limits(ui: &Ui) -> Vec<(String, String)> {
    let mut limits = Vec::new();
    if ui.max_days_for_next_up > 0 {
        let days = jiff::Span::new().days(ui.max_days_for_next_up.min(36500));
        let oldest = jiff::Zoned::now().date().saturating_sub(days);
        limits.push(("nextUpDateCutoff".into(), oldest.to_string()));
    }
    if ui.rewatching_in_next_up {
        limits.push(("enableRewatching".into(), "true".into()));
    }
    limits
}

/// Whether the new titles of such a library are shows or albums, whose titles the server counts.
fn counts_new(kind: Option<&str>) -> bool {
    matches!(kind, None | Some("" | "tvshows" | "music"))
}

/// The new titles of a library, and whether their details are here. `tell` gets the shows while the server still counts
/// their episodes.
fn latest(client: &Client, id: &str, is_light: bool, tell: impl FnOnce(Vec<Item>)) -> Titles {
    let mut items = latest_shows(client.latest(id, 16, is_light)?);
    let light = items.iter().filter(|item| lacks_marks(item));
    let ids: Vec<_> = light.map(|item| item.id.clone()).collect();
    let mut is_whole = true;
    if !ids.is_empty() {
        // An episode does not always know the name of its show.
        let is_known = |item: &Item| !(item.name.is_empty() && lacks_marks(item));
        tell(items.iter().filter(|item| is_known(item)).cloned().collect());
        match by_id(client, ids) {
            Ok(whole) => fill(items.iter_mut(), whole.iter()),
            Err(_) => is_whole = false,
        }
        items.retain(is_known);
    }
    Ok((items, is_whole))
}

/// What the server recommends in a library with films.
fn recommendations(client: &Client, id: &str) -> Result<Rows> {
    let query = [
        ("userId", "{userId}"),
        ("parentId", id),
        ("categoryLimit", "6"),
        ("itemLimit", "16"),
    ]
    .map(|(key, value)| (key.to_owned(), value.to_owned()));
    let groups = client.request("GET", "Movies/Recommendations", &query, None)?;
    let row = |group: &Value| {
        let name = group["BaselineItemName"].as_str().unwrap_or(t!("Unknown"));
        let title = match group["RecommendationType"].as_str().unwrap_or_default() {
            "SimilarToLikedItem" => t!("Because you like %{name}", name = name),
            "HasDirectorFromRecentlyPlayed" | "HasLikedDirector" => t!("Directed by %{name}", name = name),
            "HasActorFromRecentlyPlayed" | "HasLikedActor" => t!("Starring %{name}", name = name),
            _ => t!("Because you watched %{name}", name = name),
        };
        (
            title,
            serde_json::from_value(group["Items"].clone()).unwrap_or_default(),
        )
    };
    Ok(groups.as_array().into_iter().flatten().map(row).collect())
}

/// The titles of a row of Home.
fn section(client: &Client, ui: &Ui, name: &str) -> Result<Vec<Item>> {
    match name {
        "resume" => client.resume("Video", 16),
        "resume_audio" => client.resume("Audio", 16),
        "resume_book" => client.resume("Book", 16),
        "live_tv" => {
            let mut channels = channels_now(client, ui, 0, 16)?.items;
            channels.retain(|channel| channel.current_program.is_some());
            Ok(channels)
        }
        "next_up" => client.next_up(None, 16, &next_up_limits(ui)),
        _ => client.active_recordings(16),
    }
}

impl Page {
    pub fn route(&self) -> &str {
        match self {
            Self::Home => "home",
            Self::Libraries => "libraries",
            Self::Account => "account",
            Self::Favorites => "favorites",
            Self::Playlists => "playlists",
            Self::Admin(_)
            | Self::Editor(..)
            | Self::Metadata(_)
            | Self::Identify(_)
            | Self::Images(_)
            | Self::Subtitles(_)
            | Self::Lyrics(_) => "admin",
            Self::SyncPlay => "syncplay",
            Self::LiveTv => "live-tv",
            Self::Timers(_) => "recording-schedule",
            Self::Guide(_) => "guide",
            Self::Recordings => "recordings",
            Self::Search(_) => "search",
            Self::Library(..) => "library",
            Self::Details(_) => "details",
            Self::Extras(..) => "extras",
            Self::Themes => "themes",
            Self::Plugins => "plugins",
            Self::Settings => "settings",
            Self::Downloads(_) => "downloads",
            Self::Custom(route) => route,
        }
    }

    pub fn load(
        &self,
        client: &Client,
        start: usize,
        ui: &Ui,
        publish: impl FnMut(&Content) -> bool,
    ) -> Result<Content> {
        self.load_as(client, start, ui, false, publish)
    }

    /// With `is_light` a list comes without the marks of its titles, if they take the server long. See
    /// `marks_come_later`.
    pub fn load_as(
        &self,
        client: &Client,
        start: usize,
        ui: &Ui,
        is_light: bool,
        mut publish: impl FnMut(&Content) -> bool,
    ) -> Result<Content> {
        let mut content = Content::default();
        match self {
            Self::Settings | Self::Libraries => content.rows.push((texts!("My Media").into(), client.views()?)),
            Self::Home => {
                std::thread::scope(|scope| -> Result<()> {
                    let (tell, answers) = flume::unbounded();
                    let (work, jobs) = flume::unbounded();
                    // Not all rows at once, so that a slow server has the libraries and the first rows done early.
                    for _ in 0..3 {
                        let (jobs, tell) = (jobs.clone(), tell.clone());
                        scope.spawn(move || {
                            for ask in jobs {
                                if tell.is_disconnected() {
                                    break;
                                }
                                let (id, answer) = match ask {
                                    Ask::Section(name) => {
                                        let answer = section(client, ui, &name);
                                        (name, answer.map(|items| (items, true)))
                                    }
                                    Ask::Latest(id, is_light) => {
                                        let light = |items| _ = tell.send((id.clone(), Ok((items, false)), false));
                                        let answer = latest(client, &id, is_light, light);
                                        (id, answer)
                                    }
                                };
                                let _ = tell.send((id, answer, true));
                            }
                        });
                    }
                    drop((jobs, tell));
                    let mut asked = HashSet::new();
                    let mut ask = |sections: &[String]| {
                        for name in sections {
                            let is_row = !matches!(name.as_str(), "views" | "latest");
                            if is_row && HOME_SECTIONS.iter().any(|(key, _)| key == name) && asked.insert(name.clone())
                            {
                                let _ = work.send(Ask::Section(name.clone()));
                            }
                        }
                    };
                    let preferences = scope.spawn(|| client.display_preferences("usersettings", "emby"));
                    let user = scope.spawn(|| client.me());
                    let app = scope.spawn(|| client.display_preferences("usersettings", PREFERENCES));
                    ask(&ui.home_sections);
                    let views = client.views()?;
                    let preferences = preferences.join().ok().and_then(Result::ok);
                    content.sections = preferences.as_ref().map(home_sections);
                    let sections = content.sections.clone().unwrap_or_else(|| ui.home_sections.clone());
                    ask(&sections);
                    content.rows.push((texts!("My Media").into(), views));
                    if !publish(&content) {
                        return Ok(());
                    }
                    let user = user.join().ok().and_then(Result::ok);
                    let app = app.join().ok().and_then(Result::ok).map(|app| app.custom_prefs);
                    if let Some((user, preferences)) = user.as_ref().zip(preferences.as_ref()) {
                        content.settings = profile_playback(&user.configuration, preferences, app.as_ref());
                    }
                    if let Some(app) = app {
                        content.settings.extend(app_settings(&app));
                        content.app_preferences = Some(app);
                    }
                    let user = user.unwrap_or_default();
                    let mut rows = Vec::new();
                    for section in &sections {
                        if section == "latest" {
                            let views = content.rows[0].1.iter().filter(|view| {
                                has_latest(view) && !user.configuration.latest_items_excludes.contains(&view.id)
                            });
                            for view in views {
                                let _ = work.send(Ask::Latest(
                                    view.id.clone(),
                                    counts_new(view.collection_type.as_deref()),
                                ));
                                rows.push(Row::new(&view.id, format!("Latest {}", view.name)));
                            }
                        } else if section != "views"
                            && let Some((_, name)) = HOME_SECTIONS.iter().find(|(key, _)| key == section)
                        {
                            rows.push(Row::new(section, (*name).into()));
                        }
                    }
                    drop(work);
                    while rows.iter().any(|row| !row.is_done)
                        && let Ok(first) = answers.recv()
                    {
                        for (id, answer, is_done) in std::iter::once(first).chain(answers.try_iter()) {
                            if let Some(row) = rows.iter_mut().find(|row| row.id == id && !row.is_done) {
                                (row.answer, row.is_done) = (Some(answer), is_done);
                            }
                        }
                        content.take_rows(&rows);
                        if !publish(&content) {
                            return Ok(());
                        }
                    }
                    content.has_gaps = false;
                    Ok(())
                })?;
            }
            Self::Details(id) => {
                let mut item = client.item(id)?;
                item.overview = item.overview.take().map(overview_text);
                if let Some(original) = item.original_title.as_deref()
                    && kakasi::is_japanese(original) != kakasi::IsJapanese::False
                {
                    content.romaji = Some(kakasi::convert(original).romaji);
                }
                content.item = Some(item.clone());
                if !publish(&content) {
                    return Ok(content);
                }
                if item.kind == "Photo" {
                    item = photos::with_size(client, item);
                    content.item = Some(item.clone());
                }
                if item.kind == "Episode"
                    && let (Some(series), Some(season)) = (item.series_id.as_deref(), item.season_id.as_deref())
                    && !series.is_empty()
                    && !season.is_empty()
                    && let episodes = client.episodes(series, Some(season))?
                    && !episodes.is_empty()
                {
                    if item.overview.as_deref().is_none_or(|text| text.trim().is_empty())
                        && let Some(overview) = episodes
                            .iter()
                            .find(|ep| ep.id == item.id)
                            .and_then(|ep| ep.overview.clone())
                    {
                        item.overview = Some(overview_text(overview));
                        content.item = Some(item.clone());
                    }
                    let name = season_name(&item).unwrap_or_else(|| "this season".into());
                    content.rows.push((format!("More from {name}"), episodes));
                    return Ok(content);
                }
                let (title, items) = match item.kind.as_str() {
                    "Series" | "Movie" => {
                        let mut seasons_at = None;
                        if item.kind == "Series" {
                            let (next, mut seasons) = std::thread::scope(|scope| {
                                let next = scope.spawn(|| client.next_up(Some(id), 1, &[]));
                                let seasons = client.seasons(id, true);
                                (next.join().unwrap(), seasons)
                            });
                            of_series(seasons.iter_mut().flatten(), &item);
                            // A TV asks for them itself, because the user picks the season there.
                            let episodes = (!is_tv()).then(|| open_episodes(client, id, &next, &seasons));
                            content.add(texts!("Next Up"), next);
                            match episodes {
                                Some(Some(episodes)) => drop(content.add(texts!("Episodes"), episodes)),
                                Some(None) => content.lose(texts!("Episodes"), false),
                                None => {}
                            }
                            let is_there = content.add(texts!("Seasons"), seasons);
                            seasons_at = is_there.then(|| content.rows.len() - 1);
                            if !publish(&content) {
                                return Ok(content);
                            }
                        }
                        std::thread::scope(|scope| {
                            let trailers =
                                (item.local_trailer_count > 0).then(|| scope.spawn(|| client.local_trailers(id)));
                            let extras =
                                (item.special_feature_count > 0).then(|| scope.spawn(|| client.special_features(id)));
                            let similar = scope.spawn(|| client.similar(id, 16, false));
                            let collections = scope.spawn(|| client.item_collections(id));
                            if let Some(row) = seasons_at {
                                match client.seasons(id, false) {
                                    Ok(mut whole) => {
                                        of_series(&mut whole, &item);
                                        fill(content.rows[row].1.iter_mut(), whole.iter());
                                    }
                                    Err(_) => content.lose_marks(row),
                                }
                            }
                            let mut groups = Vec::new();
                            for (label, task, remote) in [
                                (texts!("Trailers"), trailers, !item.remote_trailers.is_empty()),
                                (texts!("Special Features"), extras, false),
                            ] {
                                let answer = task.and_then(|t| t.join().ok());
                                if let Some(Err(_)) = answer {
                                    content.lose(texts!("Extras"), true);
                                }
                                let mut videos = answer.and_then(|videos| videos.ok()).unwrap_or_default();
                                if is_phone() {
                                    // Its page shows the videos themselves.
                                    groups.append(&mut videos);
                                    groups.extend(
                                        (remote && has_more_trailers(&item)).then(|| extras_card(label, &item)),
                                    );
                                    continue;
                                }
                                let first = videos.into_iter().next();
                                if first.is_some() || remote {
                                    let still = first.filter(|video| video.image_tags.contains_key("Primary"));
                                    groups.push(extras_card(label, still.as_ref().unwrap_or(&item)));
                                }
                            }
                            if !groups.is_empty() {
                                content.rows.push((texts!("Extras").into(), groups));
                            }
                            if !publish(&content) {
                                return;
                            }
                            let last = content.rows.len();
                            if let Ok(answer) = similar.join()
                                && content.add(texts!("More Like This"), answer)
                                && !publish(&content)
                            {
                                return;
                            }
                            if let Ok(answer) = collections.join()
                                && content.add(texts!("Collections"), answer)
                            {
                                content.rows[last..].rotate_right(1);
                            }
                        });
                        return Ok(content);
                    }
                    "Season" => {
                        let series = item.series_id.as_deref().unwrap_or_default();
                        (texts!("Episodes"), season_episodes(client, series, id)?)
                    }
                    "Playlist" => (texts!("Playlist"), client.playlist_items(id)?),
                    "Person" => (texts!("Appears in"), client.items_by_person(id, is_light)?.items),
                    "MusicAlbum" => (texts!("Tracks"), client.album_tracks(id)?),
                    "MusicArtist" => {
                        let query = ItemsQuery {
                            is_light,
                            ..Default::default()
                        };
                        (texts!("Albums"), client.albums(Some(id), &query)?.items)
                    }
                    "Genre" | "MusicGenre" | "Studio" | "Year" | "BoxSet" => {
                        let query = match item.kind.as_str() {
                            "BoxSet" => inside(id),
                            _ => with(&item),
                        };
                        let query = ItemsQuery { is_light, ..query };
                        (texts!("Items"), client.items(&query)?.items)
                    }
                    _ if item.is_folder => (texts!("Items"), titles(client, id)?),
                    _ => {
                        let is_book = item.media_type == "Book";
                        let similar = client.similar(id, 16, is_book).unwrap_or_else(|_| {
                            content.lose(texts!("More Like This"), false);
                            Vec::new()
                        });
                        (texts!("More Like This"), similar)
                    }
                };
                if !items.is_empty() {
                    content.rows.push((title.into(), items))
                }
                if !item.remote_trailers.is_empty() {
                    content
                        .rows
                        .push((texts!("Extras").into(), vec![extras_card(texts!("Trailers"), &item)]));
                }
            }
            Self::Extras(id, group) => {
                let items = if group == "Trailers" {
                    let item = client.item(id)?;
                    let mut items = if item.local_trailer_count > 0 {
                        client.local_trailers(id)?
                    } else {
                        Vec::new()
                    };
                    for (i, link) in web_trailers(&item).enumerate() {
                        items.push(Item {
                            data: ItemData {
                                id: item.id.clone(),
                                name: if link.name.trim().is_empty() {
                                    t!("Trailer %{number}", number = i + 1)
                                } else {
                                    link.name.clone()
                                },
                                kind: "RemoteTrailer".into(),
                                image_tags: item.image_tags.clone(),
                                backdrop_image_tags: item.backdrop_image_tags.clone(),
                                external_urls: vec![link.clone()],
                                ..Default::default()
                            },
                            ..Default::default()
                        });
                    }
                    items
                } else {
                    client.special_features(id)?
                };
                content.rows.push((group.clone(), items));
            }
            Self::SyncPlay => content.server_data = client.request("GET", "SyncPlay/List", &[], None)?,
            Self::Editor(editor, _) => {
                content.server_data = client.editor_data(editor)?;
                if matches!(editor, jfc_core::api::AdminEditor::Tuner(_)) {
                    content.tuners = client
                        .request("GET", "LiveTv/TunerHosts/Types", &[], None)
                        .unwrap_or_default();
                }
            }
            Self::Metadata(id) => {
                let item = client.request(
                    "GET",
                    &format!("Items/{id}"),
                    &[("userId".into(), "{userId}".into())],
                    None,
                )?;
                for key in ["LockedFields", "AirDays"] {
                    let list = item[key].as_array().cloned().unwrap_or_default();
                    content.admin_edits.insert(key.into(), list.into());
                }
                content
                    .admin_edits
                    .insert("LockData".into(), (item["LockData"] == true).into());
                let mut people = item["People"].as_array().cloned().unwrap_or_default();
                for (row, person) in people.iter_mut().enumerate() {
                    person["Row"] = row.into();
                }
                content.admin_edits.insert("People".into(), people.into());
                let editor = client.request("GET", &format!("Items/{id}/MetadataEditor"), &[], None)?;
                content.server_data = serde_json::json!({"Item": item, "Editor": editor});
            }
            Self::Identify(id) => {
                let user = [("userId".into(), "{userId}".into())];
                let item = client.request("GET", &format!("Items/{id}"), &user, None)?;
                let ids = client.request("GET", &format!("Items/{id}/ExternalIdInfos"), &[], None)?;
                for (field, key) in [("Name", "Name"), ("Year", "ProductionYear")] {
                    content.admin_edits.insert(field.into(), item[key].clone());
                }
                content.server_data = serde_json::json!({"Item": item, "Ids": ids});
            }
            Self::Images(id) => {
                let user = [("userId".into(), "{userId}".into())];
                let item = client.request("GET", &format!("Items/{id}"), &user, None)?;
                let images = client.request("GET", &format!("Items/{id}/Images"), &[], None)?;
                let providers = client.request("GET", &format!("Items/{id}/RemoteImages/Providers"), &[], None)?;
                content.server_data = serde_json::json!({"Item": item, "Images": images, "Providers": providers});
            }
            Self::Subtitles(id) => {
                let user = [("userId".into(), "{userId}".into())];
                let item = client.request("GET", &format!("Items/{id}"), &user, None)?;
                let cultures = client.request("GET", "Localization/Cultures", &[], None)?;
                let language = client.me()?.configuration.subtitle_language_preference;
                let language = language.filter(|l| !l.is_empty()).unwrap_or_else(|| "eng".into());
                content.admin_edits.insert("Language".into(), language.into());
                content.server_data = serde_json::json!({"Item": item, "Cultures": cultures});
            }
            Self::Lyrics(id) => {
                let user = [("userId".into(), "{userId}".into())];
                let item = client.request("GET", &format!("Items/{id}"), &user, None)?;
                content.server_data = serde_json::json!({"Item": item, "Lyrics": client.lyrics(id)?});
            }
            Self::Admin(section) => {
                content.server_data = client.admin_section(section)?;
                if *section == "Overview" && crate::phone::is_phone() {
                    content.server_data["Sessions"] = client.admin_section("Sessions")?;
                }
                if *section == "Users" {
                    content.admin_folders = client
                        .request("GET", "Library/VirtualFolders", &[], None)
                        .ok()
                        .and_then(|data| {
                            Some(
                                data.as_array()?
                                    .iter()
                                    .filter_map(|folder| {
                                        let id = folder["ItemId"].as_str().filter(|id| !id.is_empty())?;
                                        Some((id.to_owned(), folder["Name"].as_str().unwrap_or(id).to_owned()))
                                    })
                                    .collect(),
                            )
                        });
                    let ratings = client
                        .request("GET", "Localization/ParentalRatings", &[], None)
                        .unwrap_or_default();
                    for rating in ratings.as_array().into_iter().flatten() {
                        let name = rating["Name"].as_str().unwrap_or_default();
                        let score = match &rating["RatingScore"] {
                            Value::Null => [rating["Value"].clone(), Value::Null],
                            score => [score["score"].clone(), score["subScore"].clone()],
                        };
                        match content.admin_ratings.last_mut() {
                            _ if score[0].is_null() => {}
                            Some((last, names)) if *last == score => *names += &format!("/{name}"),
                            _ => content.admin_ratings.push((score, name.to_owned())),
                        }
                    }
                }
            }
            Self::Timers(series) => {
                content.programs = client.recording_schedule(*series)?;
                // A phone has both lists on one page.
                if crate::phone::is_phone() && publish(&content) {
                    let series = client.recording_schedule(true)?;
                    content.rows.push((texts!("Series recordings").into(), series));
                }
            }
            Self::Guide(time) => {
                let is_long = crate::has_long_guide();
                let from = jiff::Timestamp::from_second(*time).unwrap().to_string();
                let end = *time + if is_long { GUIDE_DAY } else { GUIDE_TIME };
                let until = jiff::Timestamp::from_second(end).unwrap().to_string();
                let chosen = guide_kinds(ui);
                if chosen.is_empty() {
                    let size = if is_long { PAGE_SIZE } else { GUIDE_CHANNELS };
                    let page = client.live_channels(&guide_channels(ui, start, size, is_long))?;
                    content.total = page.total_record_count as usize;
                    content.more = !page.items.is_empty() && start + page.items.len() < content.total;
                    let ids = page.items.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
                    content.rows.push((texts!("Channels").into(), page.items));
                    if !is_long && !ids.is_empty() && publish(&content) {
                        content.programs = client.live_programs(&ids, &from, &until, "")?;
                    }
                } else {
                    // The server combines several filters with "and", and has none for the channels of such programs.
                    let (mut programs, mut known) = (Vec::new(), HashSet::new());
                    for category in chosen {
                        let new = client.live_programs(&[], &from, &until, category)?;
                        programs.extend(new.into_iter().filter(|program| known.insert(program.id.clone())));
                    }
                    // The server also gives the ones that end or start at the limits of the time.
                    let seconds =
                        |date: &Option<String>| Some(date.as_ref()?.parse::<jiff::Timestamp>().ok()?.as_second());
                    programs.retain(|program| {
                        seconds(&program.end_date).is_some_and(|end| end > *time)
                            && seconds(&program.start_date).is_some_and(|start| start < end)
                    });
                    programs.sort_by(|a, b| a.start_date.cmp(&b.start_date));
                    let mut query = guide_channels(ui, 0, 0, is_long);
                    query.limit = None;
                    let mut items = client.live_channels(&query)?.items;
                    let channels: HashSet<_> = programs.iter().filter_map(|p| p.channel_id.as_ref()).collect();
                    items.retain(|channel| channels.contains(&channel.id));
                    content.total = items.len();
                    let size = if is_long { usize::MAX } else { GUIDE_CHANNELS };
                    let items: Vec<_> = items.into_iter().skip(start).take(size).collect();
                    content.more = start + items.len() < content.total;
                    content.rows.push((texts!("Channels").into(), items));
                    content.programs = programs;
                }
            }
            Self::Recordings => {
                let mut page = client.recordings(start)?;
                if crate::phone::is_phone() && start == 0 {
                    // What records now stands at the top there.
                    page.items
                        .sort_by_key(|item| item.status.as_deref() != Some("InProgress"));
                }
                content.total = page.total_record_count as usize;
                content.more = !page.items.is_empty() && start + page.items.len() < page.total_record_count as usize;
                content.rows.push((texts!("Recordings").into(), page.items));
            }
            Self::LiveTv => {
                let page = channels_now(client, ui, start, SHORT_PAGE)?;
                content.total = page.total_record_count as usize;
                content.more = !page.items.is_empty() && start + page.items.len() < page.total_record_count as usize;
                content.rows.push((texts!("Live TV").into(), page.items));
            }
            Self::Playlists => content.rows.push((texts!("Playlists").into(), client.playlists()?)),
            Self::Library(id, _, options) if options.tab() == "Suggestions" => {
                let query = ItemsQuery {
                    parent_id: Some(id.clone()),
                    descending: true,
                    recursive: true,
                    limit: Some(16),
                    ..Default::default()
                };
                let lists: &[_] = match options.kind.as_str() {
                    "music" => &[
                        (texts!("Recently Played"), "Audio", "IsPlayed", "DatePlayed"),
                        (texts!("Frequently Played"), "Audio", "IsPlayed", "PlayCount"),
                    ],
                    "tvshows" => &[(texts!("Continue Watching"), "Episode", "IsResumable", "DatePlayed")],
                    _ => &[(texts!("Continue Watching"), "Movie", "IsResumable", "DatePlayed")],
                };
                let (tell, answers) = flume::unbounded();
                let mut asks: Vec<Box<dyn FnOnce() -> Result<Rows> + Send>> = Vec::new();
                for &(title, kind, filter, sort) in lists {
                    let query = ItemsQuery {
                        types: vec![kind.into()],
                        filters: vec![filter.into()],
                        sort_by: vec![sort.into()],
                        ..query.clone()
                    };
                    asks.push(Box::new(move || Ok(vec![(title.into(), client.items(&query)?.items)])));
                }
                let (slot, early) = (asks.len(), tell.clone());
                asks.push(Box::new(move || {
                    let row = |shows| vec![("Latest".into(), shows)];
                    let light = |shows| _ = early.send((slot, Ok(row(shows))));
                    Ok(row(latest(client, id, counts_new(Some(&options.kind)), light)?.0))
                }));
                if options.kind == "tvshows" {
                    asks.push(Box::new(|| {
                        let query = ItemsQuery {
                            parent_id: Some(id.clone()),
                            limit: Some(16),
                            extra: next_up_limits(ui),
                            ..Default::default()
                        };
                        let next = client.page("Shows/NextUp", &query)?.items;
                        Ok(vec![(texts!("Next Up").into(), next)])
                    }));
                }
                if options.kind == "movies" {
                    asks.push(Box::new(|| recommendations(client, id)));
                }
                let mut slots = vec![Rows::new(); asks.len()];
                std::thread::scope(|scope| {
                    for (slot, ask) in asks.into_iter().enumerate() {
                        let tell = tell.clone();
                        scope.spawn(move || tell.send((slot, ask())));
                    }
                    drop(tell);
                    let mut answer = Ok(());
                    while let Ok((slot, rows)) = answers.recv() {
                        match rows {
                            Ok(rows) => slots[slot] = rows,
                            Err(error) => {
                                answer = Err(error);
                                continue;
                            }
                        }
                        let rows = slots.iter().flatten().filter(|(_, items)| !items.is_empty());
                        content.rows = rows.cloned().collect();
                        if !content.rows.is_empty() && !publish(&content) {
                            break;
                        }
                    }
                    answer
                })?;
                let lacks = |(name, items): &(String, Vec<Item>)| name == "Latest" && items.iter().any(lacks_marks);
                if let Some(row) = content.rows.iter().position(lacks) {
                    content.lose_marks(row);
                }
                if content.rows.is_empty() {
                    content.rows.push((texts!("Suggestions").into(), Vec::new()));
                }
            }
            Self::Search(term) if !term.is_empty() => search(client, term, &mut content, publish)?,
            Self::Favorites if phone::is_phone() => {
                let rows = result_rows(false);
                by_kind(rows, |row| favorites(client, row, 0), &mut content, publish)?;
            }
            Self::Search(_) if phone::is_phone() => content.rows = suggestions(client)?,
            Self::Library(..) | Self::Favorites => {
                let mut query = ItemsQuery {
                    start,
                    limit: Some(SHORT_PAGE),
                    sort_by: vec!["SortName".into()],
                    ..Default::default()
                };
                let mut path = "Items";
                let title = match self {
                    Self::Library(id, name, options) => {
                        query = options.query(id, start);
                        query.is_light = is_light && options.has_counts();
                        path = options.path();
                        let name = if options.tab == 0 { name } else { t(options.tab()) };
                        [name, &options.facets[0], &options.facets[4]]
                            .into_iter()
                            .filter(|part| !part.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · ")
                    }
                    _ => {
                        query.recursive = true;
                        query.filters.push("IsFavorite".into());
                        texts!("Favorites").into()
                    }
                };
                let photos = match self {
                    Self::Library(id, _, options) if is_tv() && options.may_have_photos() => {
                        photos::library(client, id, options, start)?
                    }
                    _ => None,
                };
                let result = match photos {
                    Some((albums, page)) => {
                        content.albums = albums;
                        page
                    }
                    None => client.page(path, &query)?,
                };
                if let Self::Library(_, _, options) = self {
                    // A phone draws a library with photos in another way from the first part on.
                    let is_asked = phone::is_phone() && start == 0 && options.may_have_photos();
                    content.has_photos =
                        content.albums.is_some() || (is_asked && photos::has_photos(client, &query, &result));
                }
                content.total = result.total_record_count as usize;
                content.more =
                    !result.items.is_empty() && start + result.items.len() < result.total_record_count as usize;
                if path == "Shows/Upcoming" && !result.items.is_empty() {
                    for item in result.items {
                        let day = release_date(&item, t!("%B %-d, %Y")).unwrap_or_else(|| t!("Unknown").into());
                        match content.rows.last_mut() {
                            Some((title, items)) if *title == day => items.push(item),
                            _ => content.rows.push((day, vec![item])),
                        }
                    }
                } else {
                    content.rows.push((title, result.items));
                }
            }
            _ => {}
        }
        Ok(content)
    }
}

/// Seasons do not say to which show they belong when they stand alone.
fn of_series<'a>(seasons: impl IntoIterator<Item = &'a mut Item>, show: &Item) {
    for season in seasons {
        season.series_id = Some(show.id.clone());
        season.series_primary_image_tag = show.image_tags.get("Primary").cloned();
    }
}

fn inside(id: &str) -> ItemsQuery {
    ItemsQuery {
        parent_id: Some(id.to_owned()),
        sort_by: vec!["SortName".into()],
        ..Default::default()
    }
}

/// The titles in a collection or a folder.
pub fn titles(client: &Client, id: &str) -> Result<Vec<Item>> {
    Ok(client.items(&inside(id))?.items)
}

/// The titles of all libraries with this genre, this studio or from this year.
fn with(item: &Item) -> ItemsQuery {
    let kinds = [
        "Movie",
        "Series",
        "MusicAlbum",
        "MusicVideo",
        "Video",
        "Book",
        "AudioBook",
    ];
    let mut query = ItemsQuery {
        types: kinds.map(str::to_owned).into(),
        sort_by: vec!["SortName".into()],
        recursive: true,
        ..Default::default()
    };
    match item.kind.as_str() {
        "Studio" => query.studio_ids.push(item.id.clone()),
        // Without a number it would be everything.
        "Year" => query.years.push(item.name.parse().unwrap_or_default()),
        _ => query.genre_ids.push(item.id.clone()),
    }
    query
}

fn search(client: &Client, term: &str, content: &mut Content, publish: impl FnMut(&Content) -> bool) -> Result<()> {
    let rows = result_rows(phone::is_phone());
    by_kind(rows, |row| results(client, term, row, 0), content, publish)
}

/// What a phone shows below the field until somebody types, in two rows. The favorites come first, and the others by
/// chance.
fn suggestions(client: &Client) -> Result<Vec<(String, Vec<Item>)>> {
    let query = ItemsQuery {
        types: ["Movie", "Series"].map(str::to_owned).into(),
        sort_by: ["IsFavoriteOrLiked", "Random"].map(str::to_owned).into(),
        descending: true,
        recursive: true,
        limit: Some(24),
        ..Default::default()
    };
    let mut first = client.items(&query)?.items;
    let second = first.split_off(first.len().div_ceil(2));
    Ok(vec![(texts!("Suggestions").into(), first), (String::new(), second)])
}

/// Asks for each of the rows on its own. What has come is published also when others fail. Nothing more is asked for
/// when `publish` says that nobody waits for it.
fn by_kind(
    rows: Vec<&'static str>,
    titles: impl Fn(&str) -> Result<Vec<Item>> + Sync,
    content: &mut Content,
    mut publish: impl FnMut(&Content) -> bool,
) -> Result<()> {
    let titles = &titles;
    let (ask, asked) = flume::unbounded::<&str>();
    let (done, found) = flume::unbounded();
    let rows = &rows;
    let mut rest = rows.iter().copied();
    std::thread::scope(move |scope| {
        let mut running = 0;
        for name in rest.by_ref().take(4) {
            let (asked, done) = (asked.clone(), done.clone());
            scope.spawn(move || {
                for name in asked {
                    let _ = done.send((name, titles(name)));
                }
            });
            let _ = ask.send(name);
            running += 1;
        }
        drop(done);
        let place = |name: &str| rows.iter().position(|other| *other == name);
        let mut answer = Ok(());
        while running > 0
            && let Ok((name, titles)) = found.recv()
        {
            running -= 1;
            match titles {
                Ok(titles) => {
                    let at = content.rows.partition_point(|(other, _)| place(other) < place(name));
                    content.rows.insert(at, (name.to_owned(), titles));
                    if !publish(content) {
                        break;
                    }
                    if let Some(next) = rest.next() {
                        let _ = ask.send(next);
                        running += 1;
                    }
                }
                // With a server that is away nobody asks for the rest.
                Err(e) => answer = Err(e),
            }
        }
        answer
    })
}

/// The titles for one of `RESULTS`.
pub fn results(client: &Client, term: &str, row: &str, start: usize) -> Result<Vec<Item>> {
    let query = ItemsQuery {
        search: Some(term.to_owned()),
        ..Default::default()
    };
    titles_of(client, query, row, start)
}

/// The favorites that belong to one of `RESULTS`.
pub fn favorites(client: &Client, row: &str, start: usize) -> Result<Vec<Item>> {
    let query = ItemsQuery {
        filters: vec!["IsFavorite".into()],
        sort_by: vec!["SortName".into()],
        ..Default::default()
    };
    titles_of(client, query, row, start)
}

fn titles_of(client: &Client, query: ItemsQuery, row: &str, start: usize) -> Result<Vec<Item>> {
    let kinds = RESULTS
        .iter()
        .find(|(name, _)| *name == row)
        .map_or(&[][..], |(_, kinds)| kinds);
    let query = ItemsQuery {
        types: kinds.iter().map(|kind| (*kind).to_owned()).collect(),
        recursive: true,
        start,
        limit: Some(results_size()),
        ..query
    };
    if row == PEOPLE {
        if start > 0 {
            return Ok(Vec::new());
        }
        let limit = Some(PEOPLE_SIZE);
        return Ok(client.people(&ItemsQuery { limit, ..query })?.items);
    }
    Ok(client.items(&query)?.items)
}

/// The place of the season with this id, else the first one that is not the specials.
pub fn open_season(seasons: &[Item], id: Option<&String>) -> Option<usize> {
    let open = seasons.iter().position(|season| Some(&season.id) == id);
    let first = || seasons.iter().position(|season| season.index_number != Some(0));
    open.or_else(first).or((!seasons.is_empty()).then_some(0))
}

/// The episodes of the season with the next one, `None` if it is not known which season that is.
fn open_episodes(
    client: &Client,
    series: &str,
    next: &Result<Vec<Item>>,
    seasons: &Result<Vec<Item>>,
) -> Option<Result<Vec<Item>>> {
    let (Ok(next), Ok(seasons)) = (next, seasons) else {
        return None;
    };
    let id = next.first().and_then(|next| next.season_id.as_ref());
    let season = open_season(seasons, id).map(|at| season_episodes(client, series, &seasons[at].id));
    Some(season.unwrap_or_else(|| Ok(Vec::new())))
}

/// The name of the season of an episode.
pub fn season_name(episode: &Item) -> Option<String> {
    let name = episode.season_name.clone().filter(|name| !name.trim().is_empty());
    let number = episode.parent_index_number;
    name.or_else(|| number.map(|number| t!("Season %{number}", number = number)))
}

/// The name of the season with these episodes. The specials that belong between them have another one.
pub fn season_title(episodes: &[Item]) -> Option<String> {
    let is_usual = |episode: &&Item| episode.parent_index_number != Some(0);
    episodes
        .iter()
        .find(is_usual)
        .or(episodes.first())
        .and_then(season_name)
}

/// The trailers that a browser can show. The others lead to a file or to another player.
pub fn web_trailers(item: &Item) -> impl Iterator<Item = &ExternalUrl> {
    let is_web = |url: url::Url| matches!(url.scheme(), "https" | "http");
    let links = item.remote_trailers.iter();
    links.filter(move |link| url::Url::parse(&link.url).is_ok_and(is_web))
}

/// Whether the button for the trailer plays the only one on the server although there are others on the web.
fn has_more_trailers(item: &Item) -> bool {
    item.local_trailer_count == 1 && web_trailers(item).next().is_some()
}

pub fn season_episodes(client: &Client, series: &str, season: &str) -> Result<Vec<Item>> {
    let mut episodes = client.episodes(series, Some(season))?;
    for episode in &mut episodes {
        episode.overview = episode.overview.take().map(overview_text);
    }
    Ok(episodes)
}

pub fn overview_text(source: String) -> String {
    use html5ever::{QualName, local_name, namespace_url, ns, parse_fragment, tendril::TendrilSink};
    use markup5ever_rcdom::{NodeData, RcDom};

    if !source.contains(['<', '&']) {
        return source;
    }
    let context = QualName::new(None, ns!(html), local_name!("div"));
    let dom = parse_fragment(RcDom::default(), Default::default(), context, vec![]).one(source);
    let mut text = String::new();
    let mut pending = vec![Some(dom.document.clone())];
    while let Some(entry) = pending.pop() {
        let Some(node) = entry else {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            continue;
        };
        match &node.data {
            NodeData::Text { contents } => text.push_str(&contents.borrow()),
            NodeData::Element { name, .. } => match name.local.as_ref() {
                "script" | "style" | "template" | "noscript" | "title" => continue,
                "br" => text.push('\n'),
                "p" | "div" | "li" | "blockquote" | "hr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    if !text.is_empty() && !text.ends_with('\n') {
                        text.push('\n');
                    }
                    pending.push(None);
                }
                _ => {}
            },
            _ => {}
        }
        pending.extend(node.children.borrow().iter().rev().cloned().map(Some));
    }
    text.trim().to_owned()
}

/// The name on the card of a title. The cards for trailers and extras have theirs from the app.
pub fn card_name(item: &Item) -> String {
    if item.kind == "Extras" {
        row_title(&item.name)
    } else {
        item.name.clone()
    }
}

fn extras_card(label: &str, source: &Item) -> Item {
    Item {
        data: ItemData {
            id: source.id.clone(),
            name: label.into(),
            kind: "Extras".into(),
            image_tags: source.image_tags.clone(),
            backdrop_image_tags: source.backdrop_image_tags.clone(),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn artwork(client: &Client, item: &Item, wide: bool, preference: EpisodeArtwork) -> Option<String> {
    sized_artwork(client, item, wide, preference, if wide { 640 } else { 360 })
}

pub fn sized_artwork(
    client: &Client,
    item: &Item,
    wide: bool,
    preference: EpisodeArtwork,
    width: u32,
) -> Option<String> {
    if item.kind == "RemoteTrailer"
        && let Some(url) = item
            .external_urls
            .first()
            .and_then(|link| url::Url::parse(&link.url).ok())
        && let Some(video) = match url.host_str().unwrap_or_default().trim_start_matches("www.") {
            "youtube.com" | "m.youtube.com" => url
                .query_pairs()
                .find(|(key, _)| key == "v")
                .map(|(_, id)| id.into_owned()),
            "youtu.be" => Some(url.path().trim_start_matches('/').to_owned()),
            _ => None,
        }
        && !video.is_empty()
        && video
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Some(format!("https://i.ytimg.com/vi/{video}/mqdefault.jpg"));
    }
    let preferred = match preference {
        EpisodeArtwork::Still => None,
        EpisodeArtwork::Backdrop => item
            .parent_backdrop_item_id
            .as_ref()
            .or(item.series_id.as_ref())
            .map(|id| (id, ImageKind::Backdrop, item.parent_backdrop_image_tags.first())),
        EpisodeArtwork::Thumb => item
            .parent_thumb_item_id
            .as_ref()
            .or(item.series_id.as_ref())
            .map(|id| (id, ImageKind::Thumb, item.parent_thumb_image_tag.as_ref())),
    };
    let (id, kind, tag) = if wide
        && item.kind == "Episode"
        && let Some(image) = preferred
    {
        image
    } else if item.kind == "Audio"
        && !item.image_tags.contains_key("Primary")
        && let Some(album) = &item.album_id
    {
        (album, ImageKind::Primary, item.album_primary_image_tag.as_ref())
    } else if !wide
        && item.kind == "Episode"
        && let Some(series) = &item.series_id
    {
        (series, ImageKind::Primary, item.series_primary_image_tag.as_ref())
    } else if wide
        && matches!(item.kind.as_str(), "Episode" | "Trailer" | "Video")
        && item.image_tags.contains_key("Primary")
    {
        (&item.id, ImageKind::Primary, item.image_tags.get("Primary"))
    } else if wide && !item.backdrop_image_tags.is_empty() {
        (&item.id, ImageKind::Backdrop, item.backdrop_image_tags.first())
    } else if wide && let Some(id) = &item.parent_backdrop_item_id {
        (id, ImageKind::Backdrop, item.parent_backdrop_image_tags.first())
    } else if wide && item.image_tags.contains_key("Thumb") {
        (&item.id, ImageKind::Thumb, item.image_tags.get("Thumb"))
    } else {
        (&item.id, ImageKind::Primary, item.image_tags.get("Primary"))
    };
    client
        .image_url(
            id,
            kind,
            &ImageOptions {
                tag: tag.cloned(),
                max_width: Some(width),
                // The page is seen through most logos of channels, and a JPEG has a black ground there.
                format: Some(if item.kind == "TvChannel" { "Png" } else { "Jpg" }.into()),
                quality: Some(88),
                ..Default::default()
            },
        )
        .ok()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn the_logo_of_a_channel_comes_without_a_ground() {
        let client = Client::new("https://example.com", "test").unwrap();
        let format = |kind: &str| {
            let item = json!({"Id": "a", "Type": kind, "ImageTags": {"Primary": "b"}});
            let item = serde_json::from_value(item).unwrap();
            let url = artwork(&client, &item, true, EpisodeArtwork::Still).unwrap();
            let url = url::Url::parse(&url).unwrap();
            let format = url.query_pairs().find(|(name, _)| name == "format");
            format.unwrap().1.into_owned()
        };
        assert_eq!(
            (format("TvChannel"), format("Movie")),
            ("Png".to_owned(), "Jpg".to_owned())
        );
    }

    #[test]
    fn latest_shows_keep_update_order_and_group_seasons_with_episodes() {
        let items = serde_json::from_str(r#"[{"Type":"Episode","Id":"e","SeriesId":"b"},{"Type":"Movie","Id":"m"},{"Type":"Season","Id":"s","ParentId":"a"},{"Type":"Episode","Id":"e2","SeriesId":"a"},{"Type":"Series","Id":"b"}]"#).unwrap();
        let result = latest_shows(items);
        assert_eq!(
            result.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            ["b", "m", "a"]
        );
        assert_eq!(result[0].kind, "Series");
    }

    #[test]
    fn a_list_of_shows_does_not_wait_until_the_server_has_counted() {
        let (tx, asked) = flume::unbounded();
        let client = serve(move |request, _| {
            let is_light = request.contains("enableUserData=false") && !request.contains("RecursiveItemCount");
            if request.contains("enableTotalRecordCount") {
                tx.send(is_light).unwrap();
            }
            let title = |n: usize| {
                let mut title = json!({"Id": n.to_string(), "Type": "Series"});
                if !is_light {
                    title["UserData"] = json!({});
                }
                title
            };
            let titles: Vec<_> = (0..3).map(title).collect();
            let body = json!({"Id": "a", "Type": "Studio", "Items": titles, "TotalRecordCount": 3});
            ("200 OK", body.to_string())
        });
        let library = |tab: &str| {
            let mut options = LibraryOptions {
                kind: "tvshows".into(),
                ..Default::default()
            };
            options.tab = options.tabs().iter().position(|name| *name == tab).unwrap();
            Page::Library("a".into(), "A".into(), options)
        };
        let load = |page: &Page, is_light: bool| {
            let content = page.load_as(&client, 0, &Ui::default(), is_light, |_| true).unwrap();
            let unmarked = content.unmarked().count();
            // The page asks for the marks of every list that comes without them.
            assert!(unmarked == 0 || super::marks_come_later(page, content.item.as_ref()));
            (content.rows[0].1.len(), unmarked, asked.drain().collect::<Vec<_>>())
        };
        for page in [library("Shows"), Page::Details("a".into())] {
            assert_eq!(load(&page, true), (3, 3, vec![true]));
            // A refresh stays behind the page, so it can wait for everything.
            assert_eq!(load(&page, false), (3, 0, vec![false]));
        }
        // The server has nothing to count for a list of episodes.
        assert_eq!(load(&library("Episodes"), true), (3, 0, vec![false]));
    }

    #[test]
    fn a_page_takes_only_what_has_its_rows() {
        let page = |names: &[&str]| Content {
            rows: names.iter().map(|name| ((*name).to_owned(), Vec::new())).collect(),
            ..Default::default()
        };
        // A phone adds the people and the episodes itself.
        let shown = page(&["Next Up", "Seasons", "Cast & Crew", "Episodes"]);
        assert!(!page(&[]).has_rows_of(&shown) && !page(&["Seasons"]).has_rows_of(&shown));
        assert!(page(&["Next Up", "Seasons", "More Like This"]).has_rows_of(&shown));
    }

    #[test]
    fn titles_without_marks_take_them_from_the_page() {
        let page = |titles: &[(&str, Option<i64>)]| {
            let title = |(id, position): &(&str, Option<i64>)| {
                let mut title = json!({"Id": id});
                if let Some(position) = position {
                    title["UserData"] = json!({"PlaybackPositionTicks": position});
                }
                serde_json::from_value(title).unwrap()
            };
            Content {
                rows: vec![("A".into(), titles.iter().map(title).collect())],
                ..Default::default()
            }
        };
        let mut content = page(&[("new", None), ("a", None), ("b", Some(2)), ("c", None)]);
        content.take_marks(&page(&[("a", Some(1)), ("b", Some(7)), ("c", None)]));
        let titles = content.rows[0].1.iter();
        let marks: Vec<_> = titles.map(|title| title.user_data.playback_position_ticks).collect();
        // The marks of the server are newer than the ones on the page.
        assert_eq!(marks, [0, 1, 2, 0]);
    }

    #[test]
    fn a_row_of_results_asks_for_its_kinds() {
        let client = serve(|request, _| {
            let titles = if request.contains("startIndex=60") {
                r#"{"Id":"late"}"#
            } else {
                r#"{"Id":"a"},{"Id":"b"}"#
            };
            let is_right = [
                "includeItemTypes=Book%2CAudioBook",
                "searchTerm=sea",
                "recursive=true",
                "limit=20",
            ];
            if is_right.iter().all(|part| request.contains(part)) {
                ("200 OK", format!(r#"{{"Items":[{titles}]}}"#))
            } else {
                ("400 Bad Request", request.to_owned())
            }
        });
        let ids = |start| {
            let titles = super::results(&client, "sea", "Books", start).unwrap();
            titles.into_iter().map(|title| title.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(ids(0), ["a", "b"]);
        assert_eq!(ids(60), ["late"]);
        let mut kinds: Vec<_> = super::RESULTS.iter().flat_map(|(_, kinds)| *kinds).collect();
        let count = kinds.len();
        kinds.sort();
        kinds.dedup();
        assert_eq!(kinds.len(), count);
    }

    #[test]
    fn the_favorites_of_a_phone_come_by_kind() {
        let client = serve(|request, _| {
            let is_right = ["filters=IsFavorite", "sortBy=SortName", "recursive=true", "limit=20"];
            if !is_right.iter().all(|part| request.contains(part)) || request.contains("searchTerm") {
                return ("400 Bad Request", request.to_owned());
            }
            let title = match request {
                _ if request.contains("startIndex=20") => r#"{"Id":"late"}"#,
                _ if request.contains("includeItemTypes=Movie&") => r#"{"Id":"film"}"#,
                _ if request.contains("includeItemTypes=Episode&") => r#"{"Id":"episode"}"#,
                _ => "",
            };
            ("200 OK", format!(r#"{{"Items":[{title}]}}"#))
        });
        let mut content = Content::default();
        let rows = super::result_rows(false);
        super::by_kind(rows, |row| super::favorites(&client, row, 0), &mut content, |_| true).unwrap();
        let names: Vec<_> = content.rows.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, super::RESULTS.map(|(name, _)| name));
        let full = content.rows.iter().filter(|(_, titles)| !titles.is_empty());
        let full: Vec<_> = full
            .map(|(name, titles)| (name.as_str(), titles[0].id.as_str()))
            .collect();
        assert_eq!(full, [("Movies", "film"), ("Episodes", "episode")]);
        assert_eq!(super::favorites(&client, "Movies", 20).unwrap()[0].id, "late");
    }

    #[test]
    fn a_phone_finds_people_after_the_episodes() {
        let rows = super::result_rows(true);
        assert_eq!(rows[..4], ["Movies", "Shows", "Episodes", "People"]);
        assert_eq!(rows.len(), super::RESULTS.len() + 1);
        assert!(!super::result_rows(false).contains(&super::PEOPLE));
        let client = serve(|request, _| {
            let is_right = request.starts_with("GET /Persons?") && request.contains("searchTerm=har&");
            // The server does not know "startIndex" here.
            let count = if request.contains("limit=100") { 67 } else { 20 };
            let people: Vec<_> = (0..count * usize::from(is_right))
                .map(|n| json!({"Id": n.to_string()}))
                .collect();
            ("200 OK", json!({"Items": people}).to_string())
        });
        let people = |start| super::results(&client, "har", super::PEOPLE, start).unwrap();
        assert_eq!(people(0).len(), 67);
        assert!(people(67).is_empty());
    }

    #[test]
    fn a_genre_a_studio_and_a_year_show_their_titles() {
        let client = serve(|request, _| {
            let is_right = request.contains("recursive=true") && request.contains("includeItemTypes=Movie%2CSeries%2C");
            let title = match request {
                _ if !is_right => "",
                _ if request.contains("genreIds=1") => r#"{"Id":"genre"}"#,
                _ if request.contains("studioIds=1") => r#"{"Id":"studio"}"#,
                _ if request.contains("years=2019") => r#"{"Id":"year"}"#,
                _ => "",
            };
            ("200 OK", format!(r#"{{"Items":[{title}]}}"#))
        });
        let shown = |kind: &str, name: &str| {
            let item = serde_json::from_value(json!({"Id": "1", "Name": name, "Type": kind})).unwrap();
            let titles = client.items(&super::with(&item)).unwrap().items;
            titles.first().map(|title| title.id.clone()).unwrap_or_default()
        };
        assert_eq!([shown("Genre", "Drama"), shown("MusicGenre", "Jazz")], ["genre"; 2]);
        assert_eq!([shown("Studio", "Toei"), shown("Year", "2019")], ["studio", "year"]);
    }

    #[test]
    fn suggestions_do_not_wait_for_each_other() {
        let client = serve(|request, _| {
            let title = |id: &str| json!([{"Id": id, "Name": id, "Type": "Movie", "UserData": {}}]);
            let body = match request {
                _ if request.contains("/Latest") => title("new"),
                _ if request.contains("/Recommendations") => json!([
                    {"BaselineItemName": "A", "RecommendationType": "SimilarToRecentlyPlayed", "Items": title("like")},
                    {"BaselineItemName": "B", "Items": []}
                ]),
                _ => return ("500 Internal Server Error", String::new()),
            };
            ("200 OK", body.to_string())
        });
        let options = LibraryOptions {
            kind: "movies".into(),
            tab: 1,
            ..Default::default()
        };
        let mut shown = Vec::new();
        let page = Page::Library("a".into(), "A".into(), options);
        let answer = page.load(&client, 0, &Ui::default(), |content| {
            shown.push(content.names().into_iter().map(|(name, _)| name).collect::<Vec<_>>());
            true
        });
        // The rows that are here stay, and the app says that something is missing.
        assert!(answer.is_err());
        assert_eq!(shown.last().unwrap(), &["Latest", "Because you watched A"]);
    }

    #[test]
    fn suggestions_stand_in_two_rows() {
        let client = serve(|request, _| {
            let is_right = request.contains("includeItemTypes=Movie%2CSeries") && request.contains("Random");
            let count = if is_right { 7 } else { 0 };
            let titles: Vec<_> = (0..count).map(|n| json!({"Id": n.to_string()})).collect();
            ("200 OK", json!({"Items": titles}).to_string())
        });
        let rows = super::suggestions(&client).unwrap();
        let rows: Vec<_> = rows
            .iter()
            .map(|(name, titles)| (name.as_str(), titles.len()))
            .collect();
        assert_eq!(rows, [("Suggestions", 4), ("", 3)]);
    }

    #[test]
    fn a_search_finds_every_kind_on_its_own() {
        let client = serve(|request, _| {
            let title = |kind: &str| request.contains(&format!("includeItemTypes={kind}&"));
            let found = if title("Movie") {
                15
            } else {
                20 * usize::from(title("Episode") && request.contains("limit=20&"))
            };
            let titles: Vec<_> = (0..found).map(|n| json!({"Id": n.to_string()})).collect();
            ("200 OK", json!({"Items": titles, "TotalRecordCount": 230}).to_string())
        });
        let content = Page::Search("har".into())
            .load(&client, 0, &Ui::default(), |_| true)
            .unwrap();
        let rows = content.rows.iter().map(|(name, titles)| (name.as_str(), titles.len()));
        let found: Vec<_> = rows.filter(|(_, count)| *count > 0).collect();
        assert_eq!(found, [("Movies", 15), ("Episodes", 20)]);
        assert!(!content.more);
    }

    #[test]
    fn the_rows_that_came_stay_when_another_one_fails() {
        use std::sync::{Arc, Mutex};
        let ask = |failing: &'static [&'static str], wanted: usize| {
            let asked = Arc::new(Mutex::new(0));
            let count = asked.clone();
            let client = serve(move |request, _| {
                *count.lock().unwrap() += 1;
                if failing.iter().any(|kind| request.contains(kind)) {
                    ("500 Internal Server Error", String::new())
                } else {
                    ("200 OK", r#"{"Items":[{"Id":"a"}]}"#.to_owned())
                }
            });
            let mut shown = Vec::new();
            let result = super::search(&client, "sea", &mut Content::default(), |content| {
                shown = content.rows.iter().map(|(name, _)| name.clone()).collect();
                shown.len() < wanted
            });
            let asked = *asked.lock().unwrap();
            (result.is_ok(), shown, asked)
        };
        let names: Vec<_> = super::RESULTS.iter().map(|(name, _)| (*name).to_owned()).collect();
        assert_eq!(ask(&[], 99), (true, names.clone(), 15));
        let others = [&names[..1], &names[2..]].concat();
        assert_eq!(ask(&["includeItemTypes=Series"], 99), (false, others, 15));
        // Nobody waits for the other requests if the server is away.
        assert_eq!(ask(&["includeItemTypes"], 99), (false, Vec::new(), 4));
        // The user has typed on, so the first answer is for nobody.
        assert_eq!(ask(&[], 1).2, 4);
    }

    pub(crate) fn serve(mut answer: impl FnMut(&str, &str) -> (&'static str, String) + Send + 'static) -> Client {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = Client::new(&format!("http://{}", listener.local_addr().unwrap()), "test").unwrap();
        client.set_session(Some(jfc_core::api::Session {
            user_id: "viewer".into(),
            user_name: "viewer".into(),
            token: "test".into(),
        }));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(&stream);
                let (mut request, mut length) = (String::new(), 0);
                reader.read_line(&mut request).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let (status, body) = answer(&request, str::from_utf8(&body).unwrap());
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        client
    }

    #[test]
    fn home_edits_keep_the_other_slots() {
        let slots = |stored: &'static [&'static str]| {
            home_slots(|key| {
                stored
                    .get(key.strip_prefix("homesection")?.parse::<usize>().ok()?)
                    .copied()
            })
        };
        let default = slots(&[]);
        assert_eq!(default[..7], PROFILE_SECTIONS[..7]);
        assert_eq!(default[7..], ["none", "none", "none"]);
        assert_eq!(
            slots(&["folders", "", "none"])[..3],
            ["smalllibrarytiles", "resume", "none"]
        );

        let mut edited = slots(&[
            "librarybuttons",
            "resume",
            "later",
            "resumebook",
            "none",
            "nextup",
            "resume",
        ]);
        assert_eq!(section_keys(&edited), ["views", "resume", "resume_book", "next_up"]);
        HomeEdit::Swap("next_up", "views").apply(&mut edited);
        HomeEdit::Hide("resume").apply(&mut edited);
        HomeEdit::Show("latest").apply(&mut edited);
        assert_eq!(edited[..4], ["nextup", "none", "later", "resumebook"]);
        assert_eq!(
            edited[4..],
            ["none", "librarybuttons", "latestmedia", "none", "none", "none"]
        );
        for _ in 0..4 {
            HomeEdit::Hide("latest").apply(&mut edited);
            HomeEdit::Show("live_tv").apply(&mut edited);
            HomeEdit::Hide("live_tv").apply(&mut edited);
            HomeEdit::Show("latest").apply(&mut edited);
        }
        edited[9] = "later".into();
        HomeEdit::Show("resume").apply(&mut edited);
        assert_eq!(edited.len(), 10);
        assert_eq!(edited.last().unwrap(), "resume");
        assert_eq!(edited.iter().filter(|slot| *slot == "later").count(), 2);

        let mut shown = section_keys(&default);
        HomeEdit::Swap("views", "resume").preview(&mut shown);
        HomeEdit::Hide("live_tv").preview(&mut shown);
        HomeEdit::Show("active_recordings").preview(&mut shown);
        assert_eq!(
            shown.join(" "),
            "resume views resume_audio resume_book next_up latest active_recordings"
        );
    }

    #[test]
    fn home_edits_send_back_the_whole_profile() {
        let mut stored = serde_json::json!({
            "Id": "p", "SortBy": "SortName", "ShowSidebar": true, "Later": {"a": [1]},
            "CustomPrefs": {"skipBackLength": "10000", "tvhome": null, "homesection0": "resumebook", "homesection1": "later"}
        });
        let (tx, posted) = flume::unbounded();
        let answer = stored.to_string();
        let client = serve(move |request, body| {
            assert!(request.contains("/DisplayPreferences/usersettings?userId=viewer&client=emby"));
            if request.starts_with("POST") {
                tx.send(body.to_owned()).unwrap();
                return ("204 No Content", String::new());
            }
            ("200 OK", answer.clone())
        });
        edit_home(&client, HomeEdit::Hide("live_tv")).unwrap();
        let slots = "resumebook later resumeaudio resumebook none nextup latestmedia none none none";
        for (slot, section) in slots.split(' ').enumerate() {
            stored["CustomPrefs"][format!("homesection{slot}")] = section.into();
        }
        let posted: serde_json::Value = serde_json::from_str(&posted.recv().unwrap()).unwrap();
        assert_eq!(posted, stored);
        assert!(edit_home(&serve(|_, _| ("200 OK", "{}".into())), HomeEdit::Hide("views")).is_err());
    }

    #[test]
    fn library_edits_keep_the_rest_of_the_user() {
        let mut stored = serde_json::json!({
            "AudioLanguagePreference": "ger", "HidePlayedInLatest": true, "Later": {"a": [1, null]},
            "MyMediaExcludes": ["c", "gone"], "LatestItemsExcludes": ["c"], "OrderedViews": ["b", "gone"]
        });
        let (tx, posted) = flume::unbounded();
        let mut user = stored.clone();
        let client = serve(move |request, body| {
            let body = match request.split(' ').nth(1).unwrap() {
                "/Users/Me" => serde_json::json!({ "Id": "viewer", "Configuration": user }).to_string(),
                "/Users/Configuration?userId=viewer" => {
                    user = serde_json::from_str(body).unwrap();
                    tx.send(user.clone()).unwrap();
                    return ("204 No Content", String::new());
                }
                "/UserViews?userId=viewer&includeHidden=true" => {
                    let place = |id: &str| user["OrderedViews"].as_array().unwrap().iter().position(|v| v == id);
                    let mut views = [("a", "movies"), ("b", "boxsets"), ("c", "music"), ("d", "tvshows")];
                    views.sort_by_key(|(id, _)| place(id).unwrap_or(9));
                    let views = views.map(
                        |(id, kind)| serde_json::json!({ "Id": id, "Name": id.to_uppercase(), "CollectionType": kind }),
                    );
                    serde_json::json!({ "Items": views }).to_string()
                }
                _ => r#"{"CustomPrefs":{}}"#.into(),
            };
            ("200 OK", body)
        });
        let mut shown = Profile::load(&client).unwrap();
        let library = |id: &str, kind: &str, my_media, latest| Library {
            id: id.into(),
            name: id.to_uppercase(),
            kind: kind.into(),
            my_media,
            latest,
        };
        let libraries = [
            library("b", "boxsets", true, None),
            library("a", "movies", true, Some(true)),
            library("c", "music", false, Some(false)),
            library("d", "tvshows", true, Some(true)),
        ];
        assert_eq!((shown.libraries.as_slice(), shown.hide_watched), (&libraries[..], true));
        assert_eq!(shown.sections.len(), 7);
        for (edit, key, value) in [
            (
                ProfileEdit::MyMedia("a".into(), false),
                "MyMediaExcludes",
                serde_json::json!(["c", "gone", "a"]),
            ),
            (
                ProfileEdit::MyMedia("c".into(), true),
                "MyMediaExcludes",
                serde_json::json!(["gone", "a"]),
            ),
            (
                ProfileEdit::Latest("d".into(), false),
                "LatestItemsExcludes",
                serde_json::json!(["c", "d"]),
            ),
            (
                ProfileEdit::Latest("c".into(), true),
                "LatestItemsExcludes",
                serde_json::json!(["d"]),
            ),
            (
                ProfileEdit::SwapLibraries("c".into(), "a".into()),
                "OrderedViews",
                serde_json::json!(["b", "c", "a", "d", "gone"]),
            ),
            (ProfileEdit::HideWatched(false), "HidePlayedInLatest", false.into()),
        ] {
            edit.clone().preview(&mut shown);
            edit.save(&client).unwrap();
            stored[key] = value;
            assert_eq!(posted.recv().unwrap(), stored);
            assert_eq!(Profile::load(&client).unwrap(), shown);
        }
        let edit = ProfileEdit::HideWatched(true);
        assert!(edit.clone().save(&serve(|_, _| ("200 OK", "{}".into()))).is_err());
        let refuse = |request: &str, _: &str| match request.starts_with("POST") {
            true => ("403 Forbidden", String::new()),
            false => ("200 OK", r#"{"Configuration":{}}"#.into()),
        };
        assert!(edit.save(&serve(refuse)).is_err());
    }

    #[test]
    fn playback_settings_go_both_ways() {
        use jfc_core::store::{Playback, SubtitleMode};
        let mut user = json!({
            "AudioLanguagePreference": null, "SubtitleLanguagePreference": "fra", "SubtitleMode": "Smart",
            "PlayDefaultAudioTrack": true, "RememberAudioSelections": false, "RememberSubtitleSelections": true,
            "EnableNextEpisodeAutoPlay": false, "Later": {"a": [1, null]}
        });
        let mut preferences = json!({
            "Id": "p", "Later": 1, "CustomPrefs": {"skipBackLength": "10000", "skipForwardLength": "x", "tvhome": null}
        });
        let (tx, posted) = flume::unbounded();
        let (mut stored, mut own) = (
            (user.clone(), preferences.clone()),
            json!({"Id": "s", "CustomPrefs": {}}),
        );
        let client = serve(move |request, body| {
            let answer = match (request.split([' ', '?']).nth(1).unwrap(), request.starts_with("POST")) {
                ("/DisplayPreferences/usersettings", is_edit) if !request.contains("client=emby") => {
                    if is_edit {
                        own = serde_json::from_str(body).unwrap();
                    }
                    own.clone()
                }
                ("/Users/Me", _) => json!({ "Configuration": stored.0 }),
                ("/DisplayPreferences/usersettings", false) => stored.1.clone(),
                ("/UserViews", _) => json!({}),
                ("/Localization/Cultures", _) => json!([
                    {"TwoLetterISOLanguageName": "en", "ThreeLetterISOLanguageName": "eng"},
                    {"TwoLetterISOLanguageName": "de", "ThreeLetterISOLanguageName": "deu"}
                ]),
                (path, _) => {
                    let new: Value = serde_json::from_str(body).unwrap();
                    match path {
                        "/Users/Configuration" => stored.0 = new,
                        _ => stored.1 = new,
                    }
                    tx.send(stored.clone()).unwrap();
                    return ("204 No Content", String::new());
                }
            };
            ("200 OK", answer.to_string())
        });
        let mut local = Settings::default();
        local.playback.audio_language = "ja".into();
        local.playback.volume = 40.;
        let mut shown = Profile::load(&client).unwrap();
        local.keep_shared(&shown.settings);
        let mut expected = Playback {
            subtitle_language: "fra".into(),
            subtitle_mode: SubtitleMode::Smart,
            remember_audio: false,
            auto_play_next: false,
            volume: 40.,
            ..Default::default()
        };
        assert_eq!(local.playback, expected);
        for (name, value, field, sent) in [
            ("audio_language", json!("de"), "AudioLanguagePreference", json!("deu")),
            ("audio_language", json!("tlh"), "AudioLanguagePreference", json!("tlh")),
            ("subtitle_language", json!(""), "SubtitleLanguagePreference", json!("")),
            (
                "subtitle_mode",
                json!("OnlyForced"),
                "SubtitleMode",
                json!("OnlyForced"),
            ),
            (
                "play_default_audio",
                json!(false),
                "PlayDefaultAudioTrack",
                json!(false),
            ),
            ("remember_audio", json!(true), "RememberAudioSelections", json!(true)),
            (
                "remember_subtitles",
                json!(false),
                "RememberSubtitleSelections",
                json!(false),
            ),
            ("auto_play_next", json!(true), "EnableNextEpisodeAutoPlay", json!(true)),
            ("seek_backward", json!(7.5), "skipBackLength", json!("7500")),
            ("seek_backward", json!(10.), "skipBackLength", json!("10000")),
            ("seek_forward", json!(45.), "skipForwardLength", json!("45000")),
            (
                "favorite_channels_first",
                json!(false),
                "livetv-favoritechannelsattop",
                json!("false"),
            ),
            (
                "channel_order",
                json!("DatePlayed"),
                "livetv-channelorder",
                json!("DatePlayed"),
            ),
        ] {
            let edit = ProfileEdit::Settings(Map::new(), [(name.to_owned(), value)].into_iter().collect());
            edit.clone().preview(&mut shown);
            edit.save(&client).unwrap();
            match field.starts_with("skip") || field.starts_with("livetv-") {
                true => preferences["CustomPrefs"][field] = sent.clone(),
                false => user[field] = sent.clone(),
            }
            assert_eq!(posted.recv().unwrap(), (user.clone(), preferences.clone()));
            if sent == "deu" {
                shown.settings[name] = sent;
            }
            assert_eq!(Profile::load(&client).unwrap(), shown);
        }
        assert!(posted.is_empty());
        local.keep_shared(&shown.settings);
        expected = Playback {
            audio_language: "tlh".into(),
            subtitle_mode: SubtitleMode::OnlyForced,
            play_default_audio: false,
            remember_subtitles: false,
            seek_back: 10.,
            seek_forward: 45.,
            volume: expected.volume,
            ..Default::default()
        };
        assert_eq!(local.playback, expected);
        local.keep_shared(&[("subtitle_mode".to_owned(), json!("Later"))].into_iter().collect());
        assert_eq!(local.playback, expected);
    }

    #[test]
    fn app_settings_go_both_ways() {
        use jfc_core::store::Placement;
        let (tx, posted) = flume::unbounded();
        let mut stored = json!({"Id": "s", "Later": [1, null], "CustomPrefs": {
            "backdrops": "false", "cinema_mode": "{oops", "header": r#"{"Home":"Later","Themes":"Icon"}"#,
            "later": r#"{"a":1}"#, "pinned_libraries": r#"{"other":["x"]}"#, "reader_theme": "Sepia", "reader_font_size": "20",
            "skip": null, "volume": "7.0"
        }});
        let client = serve(move |request, body| {
            if !request.contains("/DisplayPreferences/usersettings?userId=viewer&client=Jellyfin") {
                return ("200 OK", "{}".into());
            }
            if request.starts_with("POST") {
                stored = serde_json::from_str(body).unwrap();
                tx.send(stored.clone()).unwrap();
            }
            ("200 OK", stored.to_string())
        });
        let mut local = Settings::default();
        local.playback.cinema_mode = true;
        local.playback.volume = 40.;
        local.ui.date_format = "%Y-%m-%d".into();
        local.ui.header.insert("Plugins".into(), Placement::Menu);
        local.ui.pinned_libraries.insert("mine".into(), vec!["a".into()]);
        let mut expected = local.clone();
        expected.ui.backdrops = false;
        expected.ui.reader_theme = "Sepia".into();
        expected.ui.reader_font_size = 20;
        expected.ui.pinned_libraries.insert("other".into(), vec!["x".into()]);
        let mut home = Profile {
            settings: local.shared(),
            ..Default::default()
        };
        let mut profile = Profile::load(&client).unwrap();
        profile
            .settings
            .retain(|name, _| JELLYFIN_SETTINGS.iter().all(|(jellyfin, _)| jellyfin != name));
        home.update(profile);
        home.apply(None, &mut local);
        expected.ui.home_sections.clone_from(&home.sections);
        assert_eq!(local, expected);
        assert!(home.unsent(&local).is_none());

        ProfileEdit::Missing(local.shared()).save(&client).unwrap();
        let first = posted.try_recv().unwrap();
        assert_eq!((&first["Id"], &first["Later"]), (&json!("s"), &json!([1, null])));
        let first = &first["CustomPrefs"];
        let uploaded = json!({
            "backdrops": "false", "cinema_mode": "{oops", "date_format": "%Y-%m-%d",
            "header": r#"{"Home":"Later","Themes":"Icon"}"#, "later": r#"{"a":1}"#,
            "pinned_libraries": r#"{"other":["x"],"mine":["a"]}"#, "reader_theme": "Sepia", "reader_font_size": "20",
            "skip": null, "volume": "7.0"
        });
        assert_eq!(*first, uploaded);
        assert!(missing(|name| first[name].as_str(), &local.shared()).is_empty());

        local.playback.volume = 10.;
        local.ui.scale = 150;
        assert!(home.unsent(&local).is_none());
        local.playback.cinema_mode = false;
        local.playback.times_on_seek_bar = false;
        local.playback.end_time_on_top = false;
        local.playback.player_controls = ["left", "space", "right", "end_time"].map(str::to_owned).into();
        local.playback.subtitle_style.size = 54.;
        local.ui.header.insert("Home".into(), Placement::Icon);
        home.unsent(&local).unwrap().save(&client).unwrap();
        let mut second = first.clone();
        second["cinema_mode"] = "false".into();
        second["times_on_seek_bar"] = "false".into();
        second["end_time_on_top"] = "false".into();
        second["player_controls"] = r#"["left","space","right","end_time"]"#.into();
        second["header"] = r#"{"Home":"Icon","Themes":"Icon"}"#.into();
        second["subtitle_style"] = local.shared()["subtitle_style"].to_string().into();
        assert_eq!(posted.try_recv().unwrap()["CustomPrefs"], second);
        assert!(posted.is_empty());
    }

    #[test]
    fn library_views_of_two_computers_come_together() {
        let view = |settings: &mut Settings, account: &str, library: &str, change: fn(&mut LibraryView)| {
            let libraries = settings.ui.library_views.entry(account.into()).or_default();
            let tabs = libraries.entry(library.into()).or_default();
            change(tabs.entry("Movies".into()).or_default());
        };
        let mut local = Settings::default();
        view(&mut local, "me", "movies", |view| view.list = true);
        let mut home = Profile {
            settings: local.shared(),
            ..Default::default()
        };
        let mut other = local.clone();
        view(&mut other, "me", "movies", |view| view.descending = true);
        view(&mut other, "me", "more", |view| view.sort = "Runtime".into());
        view(&mut local, "me", "movies", |view| view.filter = "IsUnplayed".into());
        view(&mut local, "guest", "movies", |view| view.sort = "DatePlayed".into());
        let edit = home.unsent(&local);
        home.update(Profile {
            settings: other.shared(),
            ..Default::default()
        });
        home.apply(edit, &mut local);
        view(&mut other, "me", "movies", |view| view.filter = "IsUnplayed".into());
        view(&mut other, "guest", "movies", |view| view.sort = "DatePlayed".into());
        assert_eq!(local.ui.library_views, other.ui.library_views);
    }

    #[test]
    fn edits_at_the_same_time_keep_each_other() {
        let mut stored = json!({"CustomPrefs": {}});
        let client = serve(move |request, body| {
            if request.starts_with("POST") {
                stored = serde_json::from_str(body).unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            ("200 OK", stored.to_string())
        });
        std::thread::scope(|scope| {
            for name in ["a", "b", "c"] {
                let edit = |custom: &mut Map<String, Value>| drop(custom.insert(name.into(), "1".into()));
                let client = &client;
                scope.spawn(move || client.edit_display_preferences("usersettings", PREFERENCES, edit));
            }
        });
        let stored = client.display_preferences("usersettings", PREFERENCES).unwrap();
        assert_eq!(stored.custom_prefs.len(), 3);
    }

    #[test]
    fn changes_from_two_computers_come_together() {
        let color = |settings: &mut Settings, theme: &str, key: &str, value| {
            let colors = settings.ui.theme_colors.entry(theme.into()).or_default();
            colors.insert(key.into(), value);
        };
        let mut settings = Settings::default();
        color(&mut settings, "a", "text", 1);
        color(&mut settings, "a", "accent", 1);
        let saved = Profile {
            settings: settings.shared(),
            ..Default::default()
        };
        let mut home = saved.clone();
        let mut stored = Profile::default();
        stored.settings.insert(
            "theme_colors".into(),
            json!({"a": {"text": 1, "accent": 1, "header": 2}, "b": {"text": 2}}),
        );
        stored.settings.insert("backdrops".into(), false.into());

        color(&mut settings, "a", "accent", 3);
        settings.ui.theme_colors.get_mut("a").unwrap().remove("text");
        color(&mut settings, "c", "accent", 3);
        settings.ui.hide_updated = true;
        let edit = home.unsent(&settings);
        home.update(stored.clone());
        home.apply(edit, &mut settings);
        assert_eq!(home.settings["theme_colors"], stored.settings["theme_colors"]);
        let shown = settings.shared();
        let both = json!({"a": {"accent": 3, "header": 2}, "b": {"text": 2}, "c": {"accent": 3}});
        assert_eq!(shown["theme_colors"], both);
        assert_eq!(
            (&shown["backdrops"], &shown["hide_updated"]),
            (&json!(false), &json!(true))
        );

        let edit = home.unsent(&settings).unwrap();
        edit.clone().preview(&mut stored);
        assert_eq!(stored.settings["theme_colors"], both);
        edit.preview(&mut home);
        assert!(home.unsent(&settings).is_none());

        let mut refused = saved;
        refused.apply(home.unsent(&settings), &mut settings);
        assert_eq!(settings.shared(), refused.settings);
        assert_eq!(settings.ui.theme_colors.len(), 1);
        assert!(!settings.ui.hide_updated);
    }

    #[test]
    fn home_loads_the_sections_of_the_profile() {
        let load = |preferences: Option<&'static str>| {
            let client = serve(move |request, _| {
                let body = match request.split([' ', '?']).nth(1).unwrap() {
                    "/DisplayPreferences/usersettings" if request.contains("client=emby") => match preferences {
                        Some(body) => body,
                        None => return ("500 Internal Server Error", String::new()),
                    },
                    "/Users/Me" => r#"{"Configuration":{"LatestItemsExcludes":["b"]}}"#,
                    "/UserViews" => {
                        r#"{"Items":[{"Id":"a","Name":"A","CollectionType":"movies"},{"Id":"b","Name":"B"},
                        {"Id":"c","Name":"C","CollectionType":"boxsets"},{"Id":"d","Name":"D"}]}"#
                    }
                    "/Items/Latest" => r#"[{"Id":"new","Type":"Movie","Name":"New","UserData":{}}]"#,
                    _ => r#"{"Items":[{"Id":"item","CurrentProgram":{}}]}"#,
                };
                ("200 OK", body.into())
            });
            let mut shown = Vec::new();
            let ui = Ui {
                home_sections: ["latest", "next_up"].map(str::to_owned).into(),
                ..Default::default()
            };
            let content = Page::Home.load(&client, 0, &ui, |content| {
                shown.push(content.without_gaps().names());
                true
            });
            let content = content.unwrap();
            // A page that has no rows yet gets each one as soon as it is here, at its place.
            assert_eq!(shown[0].len(), 1);
            for rows in &shown {
                let mut names = content.names().into_iter();
                assert!(rows.iter().all(|row| names.any(|name| name == *row)));
            }
            assert!(shown.last() == Some(&content.names()) && !content.has_gaps);
            assert_eq!(content.settings.is_empty(), preferences.is_none());
            assert!(content.app_preferences.is_some());
            let rows = content.rows.into_iter().map(|row| row.0).collect::<Vec<_>>();
            (content.sections, rows.join(", "))
        };
        assert_eq!(load(None), (None, "My Media, Latest A, Latest D, Next Up".into()));
        let preferences = r#"{"CustomPrefs":{"homesection0":"activerecordings","homesection5":"none"}}"#;
        let (sections, rows) = load(Some(preferences));
        assert_eq!(
            sections.unwrap().join(" "),
            "active_recordings resume resume_audio resume_book live_tv latest"
        );
        assert_eq!(
            rows,
            "My Media, Active Recordings, Continue Watching, Continue Listening, Continue Reading, On Now, Latest A, Latest D"
        );
    }

    #[test]
    fn a_page_names_the_rows_that_the_server_did_not_send() {
        let client = serve(|request, _| {
            let is_lost = ["/NextUp", "/Similar", "/Shows/show/Episodes"];
            if is_lost.iter().any(|path| request.contains(path)) {
                ("500 Internal Server Error", String::new())
            } else if request.contains("/UserViews") {
                (
                    "200 OK",
                    r#"{"Items":[{"Id":"a","Name":"A","CollectionType":"movies"}]}"#.into(),
                )
            } else if request.contains("/Items/show?") {
                ("200 OK", r#"{"Id":"show","Type":"Series"}"#.into())
            } else if request.contains("/Items/video?") {
                ("200 OK", r#"{"Id":"video","Type":"Video"}"#.into())
            } else if request.contains("/Items/episode?") {
                (
                    "200 OK",
                    r#"{"Id":"episode","Type":"Episode","SeriesId":"show","SeasonId":"season"}"#.into(),
                )
            } else if request.contains("/Seasons") {
                ("200 OK", r#"{"Items":[{"Id":"season"}]}"#.into())
            } else {
                ("200 OK", r#"{"Items":[]}"#.into())
            }
        });
        let load = |page: Page| {
            let content = page.load(&client, 0, &Ui::default(), |_| true).unwrap();
            let mut lost: Vec<_> = content.lost.into_iter().map(|lost| lost.name).collect();
            lost.sort();
            let rows: Vec<_> = content.rows.into_iter().map(|row| row.0).collect();
            (rows, lost)
        };
        // Only this one is lost, and a row without titles is not.
        let (rows, lost) = load(Page::Home);
        assert_eq!((rows[0].as_str(), rows.len()), ("My Media", 1));
        assert!(
            lost.contains(&"Next Up".into()) && !lost.contains(&"Continue Watching".into()),
            "{lost:?}"
        );
        let (rows, lost) = load(Page::Details("show".into()));
        // Without the next episode nobody knows which season to show.
        let right = ["Episodes", "More Like This", "Next Up"].map(str::to_owned);
        assert_eq!((rows, lost), (vec!["Seasons".into()], right.to_vec()));
        let (rows, lost) = load(Page::Details("video".into()));
        assert_eq!((rows, lost), (vec![], vec!["More Like This".into()]));
        // Another row must not take the place of the episodes.
        let episode = Page::Details("episode".into()).load(&client, 0, &Ui::default(), |_| true);
        assert!(episode.is_err());
    }

    fn page_of(rows: &[(&str, &str)]) -> Content {
        let row = |(name, id): &(&str, &str)| {
            let item = serde_json::from_value(serde_json::json!({"Id": id})).unwrap();
            ((*name).to_owned(), vec![item])
        };
        Content {
            rows: rows.iter().map(row).collect(),
            ..Default::default()
        }
    }

    fn ids(content: &Content) -> Vec<&str> {
        content.rows.iter().map(|(_, items)| items[0].id.as_str()).collect()
    }

    #[test]
    fn a_lost_row_stays_the_way_it_was() {
        let (views, films, shows) = ("My Media", "Latest Movies", "Latest Shows");
        let old = page_of(&[(views, "v"), (films, "a"), (films, "b"), (shows, "s")]);
        assert_eq!(old.names()[1..3], [(films.into(), 0), (films.into(), 1)]);
        let titles = |id: &str| Ok(page_of(&[("", id)]).rows.remove(0).1);
        let error = || Err(Error::Unreadable(String::new()));
        // Two libraries have the same name, and another row has come.
        for (first, second, right) in [
            (titles("a2"), titles("b2"), ["v2", "n", "a2", "b2", "s"]),
            (titles("a2"), error(), ["v2", "n", "a2", "b", "s"]),
            (error(), error(), ["v2", "a", "b", "s", "n"]),
        ] {
            let mut new = page_of(&[(views, "v2"), ("Next Up", "n")]);
            new.add(films, first);
            new.add(films, second);
            new.add(shows, error());
            assert!(new.keep_lost(&old).is_empty());
            assert_eq!(ids(&new), right);
            assert!(new.lost.is_empty());
        }
        let mut new = page_of(&[(views, "v2")]);
        new.add(films, error());
        new.add(films, titles("b2"));
        new.keep_lost(&old);
        assert_eq!(ids(&new), ["v2", "a", "b2"]);
        // Only a part of the second one is here, and a row that nobody has seen before is lost.
        let mut new = page_of(&[(views, "v2")]);
        new.add(films, titles("a2"));
        new.add_latest(films, titles("b2").map(|titles| (titles, false)));
        new.add("Continue Watching", error());
        new.add(shows, Err(Error::Forbidden));
        assert_eq!(new.keep_lost(&old), ["Continue Watching"]);
        assert_eq!(ids(&new), ["v2", "a2", "b"]);
    }

    #[test]
    fn a_row_of_home_does_not_wait_for_the_others() {
        let rows = |ids: &[(&str, &str)]| -> Vec<(String, Vec<Item>)> {
            let row = |(name, id): &(&str, &str)| {
                let item = serde_json::from_value(json!({"Id": id})).unwrap();
                ((*name).to_owned(), vec![item])
            };
            ids.iter().map(row).collect()
        };
        let page = |ids: &[(&str, &str)]| Content {
            rows: rows(ids),
            ..Default::default()
        };
        let ids = |content: &Content| -> Vec<String> {
            let ids = content
                .rows
                .iter()
                .map(|(_, titles)| titles.iter().map(|title| title.id.clone()).collect());
            ids.collect()
        };
        let (views, films, watching, next) = ("My Media", "Latest Films", "Continue Watching", "Next Up");
        // Two libraries have the same name, and "Next Up" was not there before.
        let old = page(&[
            (views, "v"),
            (watching, "w"),
            (films, "a"),
            (films, "b"),
            ("Latest Gone", "g"),
        ]);
        let mut asked = [watching, next, films, films].map(|name| Row::new(name, name.into()));
        let mut content = page(&[(views, "v2")]);
        // The answers come from the last one to the first one, and every row has its place at once.
        for (n, id, shown, here) in [
            (3, "b2", ["v2", "w", "", "a", "b2"], &["v2", "b2"][..]),
            (1, "n2", ["v2", "w", "n2", "a", "b2"], &["v2", "n2", "b2"]),
            (2, "a2", ["v2", "w", "n2", "a2", "b2"], &["v2", "n2", "a2", "b2"]),
        ] {
            asked[n].answer = Some(Ok((rows(&[("", id)]).remove(0).1, true)));
            content.take_rows(&asked);
            assert_eq!(ids(&content.without_gaps()), here);
            let mut page = content.clone();
            page.keep_lost(&old);
            let shown: Vec<_> = shown.into_iter().filter(|id| !id.is_empty()).collect();
            assert_eq!(ids(&page), shown);
        }
        // A row without titles goes, and one with an error stays.
        for (answer, first) in [
            (Ok((Vec::new(), true)), None),
            (Err(Error::Unreadable(String::new())), Some("w")),
        ] {
            asked[0].answer = Some(answer);
            content.take_rows(&asked);
            assert!(content.has_gaps);
            let mut page = content.clone();
            page.keep_lost(&old);
            let shown: Vec<_> = ["v2"].into_iter().chain(first).chain(["n2", "a2", "b2"]).collect();
            assert_eq!(ids(&page), shown);
        }
    }

    #[test]
    fn new_titles_say_when_the_details_of_their_shows_are_missing() {
        for has_details in [true, false] {
            let client = serve(move |request, _| {
                if request.contains("/Latest") {
                    (
                        "200 OK",
                        r#"[{"Id":"e","Type":"Episode","SeriesId":"s","SeriesName":"S"}]"#.into(),
                    )
                } else if has_details {
                    ("200 OK", r#"{"Items":[{"Id":"s","Type":"Series","Name":"S"}]}"#.into())
                } else {
                    ("500 Internal Server Error", String::new())
                }
            });
            let mut early = Vec::new();
            let (items, is_whole) = super::latest(&client, "shows", true, |shows| early = shows).unwrap();
            assert_eq!((items[0].id.as_str(), is_whole), ("s", has_details));
            assert_eq!((early[0].name.as_str(), early.len()), ("S", 1));
        }
    }

    #[test]
    fn the_guide_shows_only_the_chosen_programs() {
        let (tx, asked) = flume::unbounded();
        let client = serve(move |request, _| {
            tx.send(request.to_owned()).unwrap();
            let program = |id: &str, channel: &str, start: &str| json!({"Id": id, "ChannelId": channel, "StartDate": start, "EndDate": "1970-01-01T04:00:00Z"});
            let items = if request.contains("isNews=true") {
                vec![
                    program("late", "c", "1970-01-01T02:00:00Z"),
                    program("both", "a", "1970-01-01T01:00:00Z"),
                    program("after", "b", "1970-01-01T03:00:00Z"),
                ]
            } else if request.contains("isMovie=true") {
                vec![program("both", "a", "1970-01-01T01:00:00Z")]
            } else {
                ["a", "b", "c"].map(|id| json!({"Id": id})).to_vec()
            };
            (
                "200 OK",
                json!({"Items": items, "TotalRecordCount": items.len()}).to_string(),
            )
        });
        let ids = |items: &[Item]| items.iter().map(|item| item.id.clone()).collect::<Vec<_>>();
        let mut ui = Ui::default();
        let content = Page::Guide(0).load(&client, 0, &ui, |_| true).unwrap();
        assert_eq!(
            (ids(&content.rows[0].1), content.total),
            (vec!["a".into(), "b".into(), "c".into()], 3)
        );
        let channels = asked.try_recv().unwrap();
        assert!(
            channels.contains("enableFavoriteSorting=true") && !channels.contains("sortBy"),
            "{channels}"
        );

        ui.guide_categories = ["isNews", "isMovie", "later"].map(str::to_owned).into();
        (ui.favorite_channels_first, ui.channel_order) = (false, ChannelOrder::DatePlayed);
        let content = Page::Guide(0).load(&client, 0, &ui, |_| true).unwrap();
        assert_eq!(
            (ids(&content.rows[0].1), content.total),
            (vec!["a".into(), "c".into()], 2)
        );
        assert_eq!(ids(&content.programs), ["both", "late"]);
        let channels = asked.try_iter().last().unwrap();
        assert!(
            channels.contains("enableFavoriteSorting=false") && channels.contains("sortBy=DatePlayed"),
            "{channels}"
        );
        let content = Page::Guide(0).load(&client, 1, &ui, |_| true).unwrap();
        assert_eq!((ids(&content.rows[0].1), content.more), (vec!["c".into()], false));

        // Only a TV has a button for the favorite channels, and the choice is in the profile for all.
        ui.guide_categories = vec![GUIDE_FAVORITES.into(), "isNews".into()];
        assert_eq!(guide_kinds(&ui), ["isNews"]);
        let asks = |is_tv| {
            let query = guide_channels(&ui, 0, 1, is_tv);
            query.extra.iter().any(|(name, _)| name == GUIDE_FAVORITES)
        };
        assert!(asks(true) && !asks(false));
    }

    #[test]
    fn long_lists_of_live_tv_say_how_long_they_are() {
        let client = serve(|_, _| {
            let page = json!({"Items": [{"Id": "a"}], "TotalRecordCount": 500});
            ("200 OK", page.to_string())
        });
        for page in [Page::LiveTv, Page::Recordings] {
            let content = page.load(&client, 0, &Ui::default(), |_| true).unwrap();
            assert_eq!((content.total, content.more), (500, true), "{page:?}");
        }
    }

    #[test]
    fn next_up_follows_the_settings() {
        let mut ui = Ui {
            home_sections: vec!["next_up".into()],
            ..Default::default()
        };
        assert!(next_up_limits(&ui).is_empty());
        (ui.max_days_for_next_up, ui.rewatching_in_next_up) = (30, true);
        let (tx, asked) = flume::unbounded();
        let client = serve(move |request, _| {
            if request.contains("/Shows/NextUp") {
                tx.send(request.to_owned()).unwrap();
            }
            let latest = request.contains("/Items/Latest");
            ("200 OK", if latest { "[]" } else { r#"{"Items":[]}"# }.into())
        });
        let oldest = jiff::Zoned::now().date().saturating_sub(jiff::Span::new().days(30));
        for page in [
            Page::Home,
            Page::Library(
                "shows".into(),
                "Shows".into(),
                LibraryOptions {
                    kind: "tvshows".into(),
                    tab: 1,
                    ..Default::default()
                },
            ),
        ] {
            let _ = page.load(&client, 0, &ui, |_| true);
            let request = asked.try_recv().unwrap();
            assert!(request.contains(&format!("nextUpDateCutoff={oldest}")), "{request}");
            assert!(request.contains("enableRewatching=true"), "{request}");
        }
        ui.max_days_for_next_up = u32::MAX;
        assert_eq!(next_up_limits(&ui).len(), 2);
    }

    #[test]
    fn a_show_has_the_season_with_the_next_episode() {
        let rows = |next: &'static str, error: &'static str| {
            let client = serve(move |request, _| {
                if !error.is_empty() && request.contains(error) {
                    return ("500 Internal Server Error", String::new());
                }
                let body = if request.contains("/Shows/NextUp") {
                    next
                } else if request.contains("/Seasons") {
                    r#"[{"Id":"s0","IndexNumber":0},{"Id":"s1","IndexNumber":1},{"Id":"s2","IndexNumber":2}]"#
                } else if request.contains("seasonId=s1") {
                    r#"[{"Id":"a","ParentIndexNumber":1}]"#
                } else if request.contains("seasonId=s2") {
                    r#"[{"Id":"b","SeasonName":"The end"},{"Id":"c"}]"#
                } else if request.contains("/Items/show?") {
                    return ("200 OK", r#"{"Id":"show","Type":"Series"}"#.into());
                } else {
                    "[]"
                };
                ("200 OK", format!(r#"{{"Items":{body}}}"#))
            });
            let content = Page::Details("show".into()).load(&client, 0, &Ui::default(), |_| true);
            let content = content.unwrap();
            let rows = content.rows.iter().map(|(name, items)| {
                let ids: Vec<_> = items.iter().map(|item| item.id.as_str()).collect();
                format!("{name} {}", ids.join(" "))
            });
            let lost: Vec<_> = content.lost.iter().map(|lost| lost.name.clone()).collect();
            (rows.collect::<Vec<_>>(), lost, content.rows)
        };
        let next = r#"[{"Id":"c","SeasonId":"s2"}]"#;
        let (names, lost, content) = rows(next, "");
        assert_eq!(names, ["Next Up c", "Episodes b c", "Seasons s0 s1 s2"]);
        assert!(lost.is_empty());
        assert_eq!(season_title(&content[1].1).unwrap(), "The end");
        // Everything or nothing is watched.
        let (names, lost, content) = rows("[]", "");
        assert_eq!(names, ["Episodes a", "Seasons s0 s1 s2"]);
        assert!(lost.is_empty());
        assert_eq!(season_title(&content[0].1).unwrap(), "Season 1");
        let (names, lost, _) = rows(next, "/Episodes");
        assert_eq!(names, ["Next Up c", "Seasons s0 s1 s2"]);
        assert_eq!(lost, ["Episodes"]);
        // Nobody knows which season it is.
        let (names, lost, _) = rows(next, "/Shows/NextUp");
        assert_eq!(names, ["Seasons s0 s1 s2"]);
        assert_eq!(lost, ["Next Up", "Episodes"]);
    }

    #[test]
    fn a_special_does_not_name_the_season() {
        let episode =
            |season: i32| json!({"ParentIndexNumber": season, "SeasonName": if season == 0 { "Specials" } else { "" }});
        let name = |seasons: &[i32]| {
            let episodes: Vec<Item> = seasons
                .iter()
                .map(|season| serde_json::from_value(episode(*season)).unwrap())
                .collect();
            season_title(&episodes)
        };
        assert_eq!(name(&[0, 2, 2]).unwrap(), "Season 2");
        assert_eq!(name(&[0, 0]).unwrap(), "Specials");
        assert_eq!(name(&[]), None);
    }

    #[test]
    fn only_links_for_a_browser_are_trailers() {
        let link = |url: &str| json!({"Url": url});
        let links = [
            "plugin://video/?id=1",
            "file:///tmp/trailer.mkv",
            "https://example.com/1",
            "nothing",
        ]
        .map(link);
        let film: Item = serde_json::from_value(json!({"RemoteTrailers": links})).unwrap();
        let links: Vec<_> = web_trailers(&film).map(|link| link.url.as_str()).collect();
        assert_eq!(links, ["https://example.com/1"]);
    }

    #[test]
    fn a_trailer_on_the_server_does_not_hide_the_ones_on_the_web() {
        let film = |local: u32, url: &str| -> Item {
            let film = json!({"LocalTrailerCount": local, "RemoteTrailers": [{"Url": url}]});
            serde_json::from_value(film).unwrap()
        };
        let web = "https://example.com/1";
        assert!(has_more_trailers(&film(1, web)));
        // The button opens the page with all of them then.
        assert!(!has_more_trailers(&film(0, web)) && !has_more_trailers(&film(2, web)));
        assert!(!has_more_trailers(&film(1, "file:///tmp/trailer.mkv")));
    }

    #[test]
    fn episode_details_load_the_same_season() {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = Client::new(&format!("http://{}", listener.local_addr().unwrap()), "test").unwrap();
        client.set_session(Some(jfc_core::api::Session {
            user_id: "viewer".into(),
            user_name: "viewer".into(),
            token: "test".into(),
        }));
        let server = std::thread::spawn(move || {
            for (path, body) in [
                (
                    "/Items/e?",
                    r#"{"Id":"e","Type":"Episode","SeriesId":"show","SeasonId":"s2","ParentIndexNumber":2,"OriginalTitle":"カタカナ"}"#,
                ),
                (
                    "/Shows/show/Episodes?",
                    r#"{"Items":[{"Id":"a"},{"Id":"e","Overview":"First<br>Second"},{"Id":"b"}]}"#,
                ),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut lines = BufReader::new(&stream).lines();
                let request = lines.next().unwrap().unwrap();
                assert!(request.contains(path), "{request}");
                if path.contains("Episodes") {
                    assert!(request.contains("seasonId=s2"));
                }
                while !lines.next().unwrap().unwrap().is_empty() {}
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let result = Page::Details("e".into())
            .load(&client, 0, &Ui::default(), |_| true)
            .unwrap();
        server.join().unwrap();
        assert_eq!(result.romaji.as_deref(), Some("katakana"));
        assert_eq!(result.item.unwrap().overview.as_deref(), Some("First\nSecond"));
        assert_eq!(result.rows[0].0, "More from Season 2");
        assert_eq!(result.rows[0].1[1].id, "e");
    }

    #[test]
    fn remote_trailers_use_youtube_thumbnails() {
        let client = Client::new("http://127.0.0.1:1", "test").unwrap();
        for (url, expected) in [
            (
                "https://www.youtube.com/watch?v=a-B_1",
                "https://i.ytimg.com/vi/a-B_1/mqdefault.jpg",
            ),
            (
                "https://youtu.be/a-B_1?t=3",
                "https://i.ytimg.com/vi/a-B_1/mqdefault.jpg",
            ),
            ("https://www.youtube.com/watch?v=../x", "http://127.0.0.1:1/"),
            ("https://vimeo.com/1", "http://127.0.0.1:1/"),
        ] {
            let item = Item {
                data: ItemData {
                    id: "m".into(),
                    kind: "RemoteTrailer".into(),
                    external_urls: vec![jfc_core::api::ExternalUrl {
                        url: url.into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                ..Default::default()
            };
            let art = artwork(&client, &item, true, EpisodeArtwork::Still).unwrap();
            assert!(art.starts_with(expected), "{art}");
        }
    }

    #[test]
    fn a_show_has_the_years_from_its_first_to_its_last() {
        let mut item = Item::default();
        assert_eq!(series_caption(&item), None);
        item.production_year = Some(2020);
        assert_eq!(series_caption(&item).as_deref(), Some("2020"));
        item.status = Some("Continuing".into());
        assert_eq!(series_caption(&item).as_deref(), Some("2020 - Present"));
        item.end_date = Some("2024-02-09T00:00:00Z".into());
        assert_eq!(series_caption(&item).as_deref(), Some("2020 - 2024"));
        item.end_date = Some("2020-12-09".into());
        assert_eq!(series_caption(&item).as_deref(), Some("2020"));
    }

    #[test]
    fn a_menu_stays_open_while_its_card_has_a_place() {
        let content = |rows: &[&str]| Content {
            rows: rows
                .iter()
                .map(|ids| {
                    let item = |id: char| serde_json::from_value(json!({"Id": id})).unwrap();
                    (String::new(), ids.chars().map(item).collect())
                })
                .collect(),
            ..Default::default()
        };
        let old = content(&["ab", "c"]);
        assert!(old.keeps_places(&content(&["ba", "c", "d"])));
        for changed in [&["a", "c"][..], &["ab"], &["d", "ab", "c"]] {
            assert!(!old.keeps_places(&content(changed)), "{changed:?}");
        }
        let mut other = content(&["ab", "c"]);
        other.rows[0].0 = "Next Up".into();
        assert!(!old.keeps_places(&other));
    }

    #[test]
    fn metadata_uses_calendar_date_and_remaining_runtime() {
        let mut item: Item = serde_json::from_str(r#"{"PremiereDate":"2026-04-17T00:00:00Z"}"#).unwrap();
        for (format, expected) in DATE_FORMATS.iter().zip([
            "04/17/2026",
            "17/04/2026",
            "2026-04-17",
            "April 17, 2026",
            "17 April 2026",
            "2026",
        ]) {
            assert_eq!(release_date(&item, format).as_deref(), Some(expected));
        }
        item.premiere_date = None;
        item.production_year = Some(2026);
        assert_eq!(release_date(&item, DATE_FORMATS[0]).as_deref(), Some("2026"));
        item.premiere_date = Some("0001-01-01T05:00:00.0000000Z".into());
        assert_eq!(release_date(&item, DATE_FORMATS[0]).as_deref(), Some("2026"));
        item.production_year = None;
        assert_eq!(release_date(&item, DATE_FORMATS[0]), None);
        item.premiere_date = Some("0999-01-01T05:00:00.0000000Z".into());
        assert_eq!(release_date(&item, "%Y-%m-%d").as_deref(), Some("0999-01-01"));
        let now: jiff::Zoned = "2026-04-17T23:55:00Z[UTC]".parse().unwrap();
        assert_eq!(
            end_time("%-I:%M %p", &now, 1440., 600.).as_deref(),
            Some("Ends at 12:09 AM")
        );
        assert_eq!(end_time("%H:%M", &now, 1440., 600.).as_deref(), Some("Ends at 00:09"));
        assert_eq!(end_time("%H:%M", &now, 20., 20.), None);
    }

    #[test]
    fn episode_labels_allow_custom_order_and_literal_title_text() {
        let label = |pattern| episode_label(pattern, "Ghost Hunt", "Example", 2, 3).0;
        assert_eq!(label(EPISODE_PRESETS[0].1[0]), "S2 E3 · Ghost Hunt");
        assert_eq!(label("{series} / {episode:02} / {season:02}"), "Example / 03 / 02");
        let (text, links) = episode_label("{title} · S{season} E{episode} · {series} / {series}", "春", "春", 2, 3);
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].start, "春 · S2 E3 · ".len());
        assert!(links.iter().all(|r| &text[r.clone()] == "春"));
        assert_eq!(label(""), "");
        assert_eq!(episode_label("{title}", "{episode}", "", 1, 2).0, "{episode}");
        assert_eq!(label("{unknown} {"), "{unknown} {");
    }

    #[test]
    fn overview_preserves_line_breaks_and_readable_text() {
        assert_eq!(
            overview_text("Story<br>Source: Dark Horse<BR />Note: A &amp; B<br/><br>End".into()),
            "Story\nSource: Dark Horse\nNote: A & B\n\nEnd"
        );
        assert_eq!(
            overview_text(
                "<p><b>One</b> &#38; <a href='/'>two</a></p><div>Three</div><script>hidden</script><style>css</style>"
                    .into()
            ),
            "One & two\nThree"
        );
        assert_eq!(overview_text("1 < 2\nTom & Jerry".into()), "1 < 2\nTom & Jerry");
    }

    #[test]
    fn library_filter_applies_across_pages() {
        let mut options = LibraryOptions {
            sort: 1,
            descending: true,
            letter: Some('A'),
            filter: 1,
            facets: ["Drama", "2024", "PG", "Anime", "Toei", "", "", "", "", ""]
                .map(str::to_owned)
                .into(),
            ..Default::default()
        };
        let page = options.query("anime", 60);
        assert_eq!(page.parent_id.as_deref(), Some("anime"));
        assert_eq!(page.start, 60);
        assert_eq!(page.filters, ["IsUnplayed"]);
        assert_eq!(page.years, [2024]);
        assert_eq!(page.genres, ["Drama"]);
        assert_eq!(page.tags, ["Anime"]);
        assert_eq!(page.official_ratings, ["PG"]);
        assert_eq!(page.extra, [("studios".into(), "Toei".into())]);
        assert!(!page.recursive);
        assert_eq!(page.limit, Some(100));
        assert_eq!(page.sort_by, ["DateCreated"]);
        assert!(page.descending);
        assert_eq!(page.name_starts_with.as_deref(), Some("A"));
        options.letter = Some('#');
        assert_eq!(options.query("anime", 0).name_less_than.as_deref(), Some("A"));
        options.letter = None;
        options.kind = "tvshows".into();
        options.facets[7] = "Ended".into();
        options.facets[9] = "hasTrailer=true".into();
        let page = options.query("anime", 0);
        assert_eq!(page.name_starts_with, None);
        assert_eq!(page.extra[1], ("seriesStatus".into(), "Ended".into()));
        assert_eq!(page.extra[2], ("hasTrailer".into(), "true".into()));
        assert_eq!(page.types, ["Series"]);
        assert!(page.recursive);
        let mut songs = LibraryOptions {
            kind: "music".into(),
            tab: 4,
            ..Default::default()
        };
        assert_eq!((songs.tab(), songs.path()), ("Songs", "Items"));
        let page = songs.query("music", 0);
        assert_eq!(page.types, ["Audio"]);
        assert_eq!(page.sort_by, ["Name"]);
        assert!(page.recursive);
        songs.tab = 2;
        assert_eq!(songs.path(), "Artists/AlbumArtists");
        assert!(songs.query("music", 0).types.is_empty());
    }

    #[test]
    fn a_row_changes_without_the_server() {
        let title = |(id, entry): (&str, &str)| json!({"Id": id, "PlaylistItemId": entry});
        let titles = [("a", "1"), ("b", "2"), ("a", "3")].map(title);
        let titles = titles.map(|title| serde_json::from_value(title).unwrap());
        let mut content = Content {
            rows: vec![("Playlist".into(), titles.into())],
            ..Default::default()
        };
        let entries = |content: &Content| {
            let entries = content.rows[0]
                .1
                .iter()
                .filter_map(|title| title.playlist_item_id.clone());
            entries.collect::<String>()
        };
        for (entry, to, expected) in [
            ("3", Some(1), "132"),
            ("3", Some(9), "123"),
            ("gone", Some(0), "123"),
            ("1", None, "23"),
        ] {
            content.move_entry(0, entry, to);
            assert_eq!(entries(&content), expected);
        }
        content.remove(&["b".into()]);
        assert_eq!(entries(&content), "3");
    }

    #[test]
    fn upcoming_episodes_come_all_at_once() {
        // The total of the server is only the number of the episodes that it sends.
        let client = serve(|request, _| {
            let sent = if request.contains("limit=") { 100 } else { 250 };
            let episode = |n| json!({"Id": format!("{n}"), "Type": "Episode", "PremiereDate": format!("2030-01-{:02}T00:00:00Z", 1 + n / 10)});
            let episodes: Vec<_> = (0..sent).map(episode).collect();
            (
                "200 OK",
                json!({"Items": episodes, "TotalRecordCount": sent}).to_string(),
            )
        });
        let mut options = LibraryOptions {
            kind: "tvshows".into(),
            ..Default::default()
        };
        options.tab = options.tabs().iter().position(|tab| *tab == "Upcoming").unwrap();
        let page = Page::Library("shows".into(), "Shows".into(), options);
        let content = page.load(&client, 0, &Ui::default(), |_| true).unwrap();
        assert_eq!(content.rows.len(), 25);
        assert_eq!(
            content.rows.iter().map(|(_, episodes)| episodes.len()).sum::<usize>(),
            250
        );
    }

    #[test]
    fn a_letter_is_no_filter_in_the_order_of_the_names() {
        let (mut options, mut view) = (LibraryOptions::default(), LibraryView::default());
        options.change(&mut view, |options| options.sort = 1);
        options.letter = Some('M');
        options.change(&mut view, |options| options.descending = true);
        assert_eq!(options.query("films", 0).name_starts_with.as_deref(), Some("M"));
        options.change(&mut view, |options| options.sort = 0);
        assert_eq!(options.query("films", 0).name_starts_with, None);
        // The user has changed the order on another page of the library, or on another device.
        options.letter = Some('M');
        options.show(&view);
        assert_eq!(options.query("films", 0).name_starts_with, None);
    }

    #[test]
    fn library_views_keep_what_the_user_changed() {
        let library = |opened: Option<(usize, &str)>, view: &LibraryView| {
            let mut options = LibraryOptions {
                kind: "movies".into(),
                opened: opened.map(|(facet, _)| facet),
                ..Default::default()
            };
            if let Some((facet, value)) = opened {
                options.facets[facet] = value.into();
            }
            options.show(view);
            options
        };
        let mut view = LibraryView::default();
        let mut movies = library(None, &view);
        assert_eq!(
            (movies.view_name(), LibraryOptions::default().view_name()),
            ("Movies", "Items")
        );
        movies.change(&mut view, |options| options.sort = 1);
        movies.change(&mut view, |options| options.descending = true);
        movies.change(&mut view, |options| options.filter = 1);
        movies.change(&mut view, |options| options.list = true);
        movies.change(&mut view, |options| options.covers = true);
        movies.change(&mut view, |options| options.facets[8] = "is4K=true".into());
        movies.letter = Some('A');
        let stored = json!({
            "sort": "DateCreated", "descending": true, "filter": "IsUnplayed",
            "facets": {"Video": "is4K=true"}, "list": true, "covers": true
        });
        assert_eq!(json!(view), stored);
        movies.letter = None;
        assert_eq!(library(None, &serde_json::from_value(stored).unwrap()), movies);

        let mut drama = library(Some((0, "Drama")), &view);
        assert_eq!((drama.sort, drama.filter, drama.facets[0].as_str()), (1, 1, "Drama"));
        drama.change(&mut view, |options| options.sort = 3);
        drama.change(&mut view, |options| options.facets[1] = "2024".into());
        assert_eq!(view.sort, "CommunityRating");
        assert_eq!(json!(view.facets), json!({"Video": "is4K=true", "Year": "2024"}));
        drama.show(&view);
        assert_eq!((drama.facets[0].as_str(), drama.opened), ("Drama", Some(0)));
        drama.change(&mut view, |options| options.facets[0] = "Comedy".into());
        assert_eq!((view.facets["Genre"].as_str(), drama.opened), ("Comedy", None));
        drama.change(&mut view, |options| {
            *options.facets = Default::default();
            options.filter = 0;
        });
        assert!(view.facets.is_empty() && view.filter.is_empty());

        view.sort = "Later".into();
        let mut movies = library(None, &view);
        assert_eq!(movies.sort, 0);
        movies.change(&mut view, |options| options.list = false);
        assert_eq!((view.sort.as_str(), view.list), ("Later", false));
    }

    #[test]
    fn album_art_is_a_fallback_for_tracks() {
        let client = Client::new("https://example.invalid", "test").unwrap();
        let mut track: Item = serde_json::from_value(
            serde_json::json!({"Type":"Audio","Id":"track","AlbumId":"album","AlbumPrimaryImageTag":"cover"}),
        )
        .unwrap();
        let url = artwork(&client, &track, false, EpisodeArtwork::Still).unwrap();
        assert!(url.contains("/Items/album/Images/Primary?") && url.contains("tag=cover"));
        track.image_tags.insert("Primary".into(), "single".into());
        assert!(
            artwork(&client, &track, false, EpisodeArtwork::Still)
                .unwrap()
                .contains("/Items/track/Images/Primary?")
        );
    }

    #[test]
    fn portrait_uses_series_poster_and_wide_uses_episode_still() {
        let client = Client::new("https://example.invalid", "test").unwrap();
        let episode: Item = serde_json::from_value(serde_json::json!({
            "Id":"episode","Type":"Episode","SeriesId":"series","SeriesPrimaryImageTag":"poster",
            "ImageTags":{"Primary":"still"},"ParentBackdropItemId":"series"
        }))
        .unwrap();
        let portrait = artwork(&client, &episode, false, EpisodeArtwork::Backdrop).unwrap();
        assert!(portrait.contains("/Items/series/Images/Primary?") && portrait.contains("tag=poster"));
        let wide = artwork(&client, &episode, true, EpisodeArtwork::Still).unwrap();
        assert!(wide.contains("/Items/episode/Images/Primary?") && wide.contains("tag=still"));
        for (mode, kind) in [(EpisodeArtwork::Backdrop, "Backdrop"), (EpisodeArtwork::Thumb, "Thumb")] {
            assert!(
                artwork(&client, &episode, true, mode)
                    .unwrap()
                    .contains(&format!("/Items/series/Images/{kind}"))
            );
        }
    }
}
