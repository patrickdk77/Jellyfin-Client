use jfc_core::api::{Client, ImageKind, ImageOptions, Item, ItemData, ItemsQuery, Result};
use jfc_core::store::EpisodeArtwork;

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Home,
    Favorites,
    Playlists,
    Admin(&'static str),
    Editor(jfc_core::api::AdminEditor, String),
    Metadata(String),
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
    Custom(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibraryOptions {
    pub kind: String,
    pub tab: usize,
    pub filter: usize,
    pub facets: Box<[String; 10]>,
    pub list: bool,
    pub sort: usize,
    pub descending: bool,
    pub letter: Option<char>,
}

pub const PAGE_SIZE: usize = 100;
pub const FILTERS: &[(&str, &str)] = &[
    ("All", ""),
    ("Unwatched", "IsUnplayed"),
    ("Watched", "IsPlayed"),
    ("Favorites", "IsFavorite"),
    ("In progress", "IsResumable"),
];

pub const FACETS: [(&str, &str); 10] = [
    ("Genre", "genres"),
    ("Year", "years"),
    ("Age rating", "officialRatings"),
    ("Tag", "tags"),
    ("Studio", "studios"),
    ("Audio language", "audioLanguages"),
    ("Subtitle language", "subtitleLanguages"),
    ("Status", "seriesStatus"),
    ("Video", ""),
    ("Features", ""),
];

pub const SORTS: &[(&str, &str)] = &[
    ("Title", "SortName"),
    ("Date added", "DateCreated"),
    ("Release date", "PremiereDate"),
    ("Rating", "CommunityRating"),
    ("Runtime", "Runtime"),
    ("Last played", "DatePlayed"),
];

pub const EPISODE_PRESETS: &[(&str, [&str; 2])] = &[
    ("Default", ["S{season} E{episode} · {title}", "{series}"]),
    ("Padded", ["S{season:02}E{episode:02} · {title}", "{series}"]),
    ("Compact", ["{season}x{episode:02} · {title}", "{series}"]),
    ("Title first", ["{title}", "{series} · S{season} E{episode}"]),
    ("Series first", ["{series}", "S{season} E{episode} · {title}"]),
    ("Episode number", ["E{episode} · {title}", "{series}"]),
    ("Title only", ["{title}", ""]),
];

pub const HOME_SECTIONS: [(&str, &str); 6] = [
    ("views", "My Media"),
    ("resume", "Continue Watching"),
    ("resume_audio", "Continue Listening"),
    ("live_tv", "On Now"),
    ("next_up", "Next Up"),
    ("latest", "Latest"),
];
pub const DATE_FORMATS: &[&str] = &["%m/%d/%Y", "%d/%m/%Y", "%Y-%m-%d", "%B %-d, %Y", "%-d %B %Y", "%Y"];

pub fn release_date(item: &Item, format: &str) -> Option<String> {
    item.premiere_date
        .as_deref()
        .and_then(|date| date.get(..10))
        .and_then(|date| date.parse::<jiff::civil::Date>().ok())
        .map(|date| {
            date.strftime(if DATE_FORMATS.contains(&format) {
                format
            } else {
                DATE_FORMATS[0]
            })
            .to_string()
        })
        .or_else(|| item.production_year.map(|year| year.to_string()))
}

pub fn end_time(now: &jiff::Zoned, duration: f64, position: f64) -> Option<String> {
    let seconds = (duration - position).ceil() as i64;
    if seconds <= 0 {
        return None;
    }
    let end = now.checked_add(std::time::Duration::from_secs(seconds as u64)).ok()?;
    Some(format!("Ends at {}", end.strftime("%-I:%M %p")))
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

pub fn series_caption(item: &Item, updated: bool) -> Option<String> {
    let years = release_date(item, "%Y").map(|start| {
        let end = item
            .end_date
            .as_deref()
            .and_then(|v| v.get(..10))
            .and_then(|v| v.parse::<jiff::civil::Date>().ok())
            .map(|v| v.year().to_string());
        match end {
            Some(end) if end > start => format!("{start} - {end}"),
            None if item.status.as_deref() == Some("Continuing") => format!("{start} - Present"),
            _ => start,
        }
    });
    if updated {
        Some(years.map_or_else(|| "Updated".to_owned(), |years| format!("Updated · {years}")))
    } else {
        years
    }
}

impl LibraryOptions {
    pub fn tabs(&self) -> &'static [&'static str] {
        match self.kind.as_str() {
            "movies" => &["Movies", "Suggestions", "Genres", "Studios"],
            "tvshows" => &["Shows", "Suggestions", "Upcoming", "Episodes", "Genres", "Studios"],
            "music" => &["Albums", "Suggestions", "Album artists", "Artists", "Songs", "Genres"],
            _ => &[],
        }
    }

    pub fn tab(&self) -> &'static str {
        self.tabs().get(self.tab).copied().unwrap_or_default()
    }

    pub fn path(&self) -> &'static str {
        match self.tab() {
            "Album artists" => "Artists/AlbumArtists",
            "Upcoming" => "Shows/Upcoming",
            tab @ ("Artists" | "Genres" | "Studios") => tab,
            _ => "Items",
        }
    }

    pub fn item_kind(&self) -> Option<&'static str> {
        match self.tab() {
            "Movies" => Some("Movie"),
            "Shows" => Some("Series"),
            "Episodes" => Some("Episode"),
            "Albums" => Some("MusicAlbum"),
            "Songs" => Some("Audio"),
            _ => None,
        }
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
        if matches!(self.tab(), "Episodes" | "Albums" | "Songs") {
            query.recursive = true;
        }
        match self.tab() {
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
    pub tuners: serde_json::Value,
    pub server_data: serde_json::Value,
    pub log_offset: usize,
    pub confirm_action: Option<&'static str>,
    pub admin_user: Option<usize>,
    pub admin_folders: Option<Vec<(String, String)>>,
    pub admin_edits: serde_json::Map<String, serde_json::Value>,
    pub programs: Vec<Item>,
    pub total: usize,
    pub more: bool,
}

fn latest_shows(items: Vec<Item>, fetch: impl FnOnce(Vec<String>) -> Vec<Item>) -> Vec<Item> {
    let series_id = |item: &Item| {
        match item.kind.as_str() {
            "Episode" => item.series_id.clone(),
            "Season" => item.series_id.clone().or_else(|| item.parent_id.clone()),
            _ => None,
        }
        .filter(|id| !id.is_empty())
    };
    let mut ids = Vec::new();
    for id in items.iter().filter_map(series_id) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let shows = if ids.is_empty() { Vec::new() } else { fetch(ids) };
    let mut seen = std::collections::HashSet::new();
    items.into_iter().filter_map(|item| {
        let entry = if matches!(item.kind.as_str(), "Episode" | "Season") {
            let id = series_id(&item)?;
            if let Some(show) = shows.iter().find(|s| s.id == id) {
                show.clone()
            } else {
                let name = item.series_name.as_ref().filter(|n| !n.is_empty())?;
                serde_json::from_value(serde_json::json!({"Type":"Series","IsFolder":true,"Name":name,"Id":id,"ImageTags":{"Primary":item.series_primary_image_tag.as_deref().unwrap_or_default()}})).ok()?
            }
        } else { item };
        seen.insert(entry.id.clone()).then_some(entry)
    }).collect()
}

fn latest(client: &Client, id: &str) -> Result<Vec<Item>> {
    Ok(latest_shows(client.latest(id, 16)?, |ids| {
        client
            .items(&ItemsQuery {
                ids,
                recursive: true,
                ..Default::default()
            })
            .map(|r| r.items)
            .unwrap_or_default()
    }))
}

impl Page {
    pub fn route(&self) -> &str {
        match self {
            Self::Home => "home",
            Self::Favorites => "favorites",
            Self::Playlists => "playlists",
            Self::Admin(_)
            | Self::Editor(..)
            | Self::Metadata(_)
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
            Self::Custom(route) => route,
        }
    }

    pub fn load(
        &self,
        client: &Client,
        start: usize,
        sections: &[String],
        mut publish: impl FnMut(&Content) -> bool,
    ) -> Result<Content> {
        let shown = |section: &str| sections.iter().any(|s| s == section);
        let mut content = Content::default();
        match self {
            Self::Settings => content.rows.push(("My Media".into(), client.views()?)),
            Self::Home => {
                std::thread::scope(|scope| -> Result<()> {
                    let resume = shown("resume").then(|| scope.spawn(|| client.resume("Video", 16)));
                    let listening = shown("resume_audio").then(|| scope.spawn(|| client.resume("Audio", 16)));
                    let live = shown("live_tv").then(|| {
                        scope.spawn(|| {
                            let mut channels = client
                                .live_channels(&ItemsQuery {
                                    limit: Some(16),
                                    extra: vec![("enableCurrentProgram".into(), "true".into())],
                                    ..Default::default()
                                })?
                                .items;
                            channels.retain(|channel| channel.current_program.is_some());
                            Ok(channels)
                        })
                    });
                    let next = shown("next_up").then(|| scope.spawn(|| client.next_up(None, 16)));
                    let views = client.views()?;
                    content.rows.push(("My Media".into(), views));
                    if !publish(&content) {
                        return Ok(());
                    }
                    let (work, jobs) = flume::unbounded();
                    let mut shelves = Vec::new();
                    for view in content.rows[0].1.iter().filter(|_| shown("latest")) {
                        let (tx, rx) = flume::bounded(1);
                        work.send((view.id.clone(), tx)).unwrap();
                        shelves.push((format!("Latest {}", view.name), rx));
                    }
                    drop(work);
                    for _ in 0..shelves.len().min(4) {
                        let jobs = jobs.clone();
                        scope.spawn(move || {
                            for (id, tx) in jobs {
                                if tx.is_disconnected() {
                                    break;
                                }
                                let _ = tx.send(latest(client, &id));
                            }
                        });
                    }
                    for (name, task) in [
                        ("Continue Watching", resume),
                        ("Continue Listening", listening),
                        ("On Now", live),
                        ("Next Up", next),
                    ] {
                        if let Some(Ok(Ok(items))) = task.map(|task| task.join())
                            && !items.is_empty()
                        {
                            content.rows.push((name.into(), items));
                            if !publish(&content) {
                                return Ok(());
                            }
                        }
                    }
                    for (name, rx) in shelves {
                        if let Ok(Ok(items)) = rx.recv()
                            && !items.is_empty()
                        {
                            content.rows.push((name, items));
                            if !publish(&content) {
                                break;
                            }
                        }
                    }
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
                if item.kind == "Episode"
                    && let (Some(series), Some(season)) = (item.series_id.as_deref(), item.season_id.as_deref())
                    && !series.is_empty()
                    && !season.is_empty()
                    && let Ok(episodes) = client.episodes(series, Some(season))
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
                    let name = item
                        .season_name
                        .clone()
                        .filter(|name| !name.trim().is_empty())
                        .unwrap_or_else(|| {
                            item.parent_index_number
                                .map_or_else(|| "this season".into(), |n| format!("Season {n}"))
                        });
                    content.rows.push((format!("More from {name}"), episodes));
                    return Ok(content);
                }
                let (title, items) = match item.kind.as_str() {
                    "Series" | "Movie" => {
                        std::thread::scope(|scope| {
                            let trailers =
                                (item.local_trailer_count > 0).then(|| scope.spawn(|| client.local_trailers(id)));
                            let extras =
                                (item.special_feature_count > 0).then(|| scope.spawn(|| client.special_features(id)));
                            let similar = scope.spawn(|| client.similar(id, 16));
                            let collections = scope.spawn(|| client.item_collections(id));
                            if item.kind == "Series" {
                                let next = scope.spawn(|| client.next_up(Some(id), 1));
                                let mut seasons = client.seasons(id).unwrap_or_default();
                                for season in &mut seasons {
                                    season.series_id = Some(id.clone());
                                    season.series_primary_image_tag = item.image_tags.get("Primary").cloned();
                                }
                                if let Ok(Ok(items)) = next.join()
                                    && !items.is_empty()
                                {
                                    content.rows.push(("Next Up".into(), items));
                                }
                                if !seasons.is_empty() {
                                    content.rows.push(("Seasons".into(), seasons));
                                }
                            }
                            if !publish(&content) {
                                return;
                            }
                            let mut groups = Vec::new();
                            for (label, task, remote) in [
                                ("Trailers", trailers, !item.remote_trailers.is_empty()),
                                ("Special Features", extras, false),
                            ] {
                                let first = task.and_then(|t| t.join().ok()?.ok()?.into_iter().next());
                                if first.is_some() || remote {
                                    let still = first.filter(|video| video.image_tags.contains_key("Primary"));
                                    groups.push(extras_card(label, still.as_ref().unwrap_or(&item)));
                                }
                            }
                            if !groups.is_empty() {
                                content.rows.push(("Extras".into(), groups));
                            }
                            if let Ok(Ok(items)) = similar.join()
                                && !items.is_empty()
                            {
                                content.rows.push(("More Like This".into(), items));
                                if !publish(&content) {
                                    return;
                                }
                            }
                            if let Ok(Ok(items)) = collections.join()
                                && !items.is_empty()
                            {
                                content.rows.insert(
                                    content
                                        .rows
                                        .iter()
                                        .position(|row| row.0 == "More Like This")
                                        .unwrap_or(content.rows.len()),
                                    ("Collections".into(), items),
                                );
                            }
                        });
                        return Ok(content);
                    }
                    "Season" => {
                        let mut episodes = client.episodes(item.series_id.as_deref().unwrap_or_default(), Some(id))?;
                        for episode in &mut episodes {
                            episode.overview = episode.overview.take().map(overview_text);
                        }
                        ("Episodes", episodes)
                    }
                    "Playlist" => ("Playlist", client.playlist_items(id)?),
                    "Person" => ("Appears in", client.items_by_person(id)?.items),
                    "MusicAlbum" => ("Tracks", client.album_tracks(id)?),
                    "MusicArtist" => ("Albums", client.albums(Some(id), &ItemsQuery::default())?.items),
                    _ if item.is_folder || item.kind == "BoxSet" => (
                        "Items",
                        client
                            .items(&ItemsQuery {
                                parent_id: Some(id.clone()),
                                sort_by: vec!["SortName".into()],
                                ..Default::default()
                            })?
                            .items,
                    ),
                    _ => ("More Like This", client.similar(id, 16).unwrap_or_default()),
                };
                if !items.is_empty() {
                    content.rows.push((title.into(), items))
                }
                if !item.remote_trailers.is_empty() {
                    content
                        .rows
                        .push(("Extras".into(), vec![extras_card("Trailers", &item)]));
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
                    for (i, link) in item.remote_trailers.iter().enumerate() {
                        if url::Url::parse(&link.url).is_ok_and(|url| matches!(url.scheme(), "https" | "http")) {
                            items.push(Item {
                                data: ItemData {
                                    id: item.id.clone(),
                                    name: if link.name.trim().is_empty() {
                                        format!("Trailer {}", i + 1)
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
                }
            }
            Self::Timers(series) => content.programs = client.recording_schedule(*series)?,
            Self::Guide(time) => {
                let page = client.live_channels(&ItemsQuery {
                    start,
                    limit: Some(12),
                    ..Default::default()
                })?;
                content.total = page.total_record_count as usize;
                content.more = !page.items.is_empty() && start + page.items.len() < content.total;
                let ids = page.items.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
                content.rows.push(("Channels".into(), page.items));
                if !ids.is_empty() && publish(&content) {
                    let from = jiff::Timestamp::from_second(*time).unwrap();
                    let until = jiff::Timestamp::from_second(*time + 10800).unwrap();
                    content.programs = client.live_programs(&ids, &from.to_string(), &until.to_string())?;
                }
            }
            Self::Recordings => {
                let page = client.recordings(start)?;
                content.more = !page.items.is_empty() && start + page.items.len() < page.total_record_count as usize;
                content.rows.push(("Recordings".into(), page.items));
            }
            Self::LiveTv => {
                let page = client.live_channels(&ItemsQuery {
                    start,
                    limit: Some(60),
                    extra: vec![("enableCurrentProgram".into(), "true".into())],
                    ..Default::default()
                })?;
                content.more = !page.items.is_empty() && start + page.items.len() < page.total_record_count as usize;
                content.rows.push(("Live TV".into(), page.items));
            }
            Self::Playlists => content.rows.push(("Playlists".into(), client.playlists()?)),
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
                        ("Recently Played", "Audio", "IsPlayed", "DatePlayed"),
                        ("Frequently Played", "Audio", "IsPlayed", "PlayCount"),
                    ],
                    "tvshows" => &[("Continue Watching", "Episode", "IsResumable", "DatePlayed")],
                    _ => &[("Continue Watching", "Movie", "IsResumable", "DatePlayed")],
                };
                for &(title, kind, filter, sort) in lists {
                    let page = client.items(&ItemsQuery {
                        types: vec![kind.into()],
                        filters: vec![filter.into()],
                        sort_by: vec![sort.into()],
                        ..query.clone()
                    })?;
                    content.rows.push((title.into(), page.items));
                }
                content.rows.push(("Latest".into(), latest(client, id)?));
                if options.kind == "tvshows" {
                    let next = client.page(
                        "Shows/NextUp",
                        &ItemsQuery {
                            parent_id: Some(id.clone()),
                            limit: Some(16),
                            ..Default::default()
                        },
                    )?;
                    content.rows.push(("Next Up".into(), next.items));
                }
                if options.kind == "movies" {
                    let query = [
                        ("userId", "{userId}"),
                        ("parentId", id),
                        ("categoryLimit", "6"),
                        ("itemLimit", "16"),
                    ]
                    .map(|(key, value)| (key.to_owned(), value.to_owned()));
                    let groups = client.request("GET", "Movies/Recommendations", &query, None)?;
                    for group in groups.as_array().into_iter().flatten() {
                        let name = group["BaselineItemName"].as_str().unwrap_or("Unknown");
                        let title = match group["RecommendationType"].as_str().unwrap_or_default() {
                            "SimilarToLikedItem" => format!("Because you like {name}"),
                            "HasDirectorFromRecentlyPlayed" | "HasLikedDirector" => format!("Directed by {name}"),
                            "HasActorFromRecentlyPlayed" | "HasLikedActor" => format!("Starring {name}"),
                            _ => format!("Because you watched {name}"),
                        };
                        let items = serde_json::from_value(group["Items"].clone()).unwrap_or_default();
                        content.rows.push((title, items));
                    }
                }
                content.rows.retain(|(_, items)| !items.is_empty());
                if content.rows.is_empty() {
                    content.rows.push(("Suggestions".into(), Vec::new()));
                }
            }
            Self::Library(..) | Self::Favorites | Self::Search(_) => {
                let mut query = ItemsQuery {
                    start,
                    limit: Some(60),
                    sort_by: vec!["SortName".into()],
                    ..Default::default()
                };
                let mut path = "Items";
                let title = match self {
                    Self::Library(id, name, options) => {
                        query = options.query(id, start);
                        path = options.path();
                        let name = if options.tab == 0 { name } else { options.tab() };
                        [name, &options.facets[0], &options.facets[4]]
                            .into_iter()
                            .filter(|part| !part.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · ")
                    }
                    Self::Search(term) => {
                        if term.is_empty() {
                            return Ok(content);
                        }
                        query.recursive = true;
                        query.search = Some(term.clone());
                        query.sort_by.clear();
                        "Search Results".into()
                    }
                    _ => {
                        query.recursive = true;
                        query.filters.push("IsFavorite".into());
                        "Favorites".into()
                    }
                };
                let result = client.page(path, &query)?;
                content.total = result.total_record_count as usize;
                content.more =
                    !result.items.is_empty() && start + result.items.len() < result.total_record_count as usize;
                if path == "Shows/Upcoming" && !result.items.is_empty() {
                    for item in result.items {
                        let day = release_date(&item, "%B %-d, %Y").unwrap_or_else(|| "Unknown".into());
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

fn overview_text(source: String) -> String {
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
                max_width: Some(if wide { 640 } else { 360 }),
                format: Some("Jpg".into()),
                quality: Some(88),
                ..Default::default()
            },
        )
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_shows_keep_update_order_and_group_seasons_with_episodes() {
        let items = serde_json::from_str(r#"[{"Type":"Episode","Id":"e","SeriesId":"b"},{"Type":"Movie","Id":"m"},{"Type":"Season","Id":"s","ParentId":"a"},{"Type":"Episode","Id":"e2","SeriesId":"a"},{"Type":"Series","Id":"b"}]"#).unwrap();
        let result = latest_shows(items, |ids| {
            assert_eq!(ids, ["b", "a"]);
            serde_json::from_str(r#"[{"Id":"a","Type":"Series"},{"Id":"b","Type":"Series"}]"#).unwrap()
        });
        assert_eq!(
            result.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            ["b", "m", "a"]
        );
        assert_eq!(result[0].kind, "Series");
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
        let result = Page::Details("e".into()).load(&client, 0, &[], |_| true).unwrap();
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
    fn series_years_can_hide_the_update_label() {
        let mut item = Item::default();
        assert_eq!(series_caption(&item, false), None);
        item.production_year = Some(2020);
        assert_eq!(series_caption(&item, true).as_deref(), Some("Updated · 2020"));
        item.status = Some("Continuing".into());
        assert_eq!(series_caption(&item, false).as_deref(), Some("2020 - Present"));
        item.end_date = Some("2024-02-09T00:00:00Z".into());
        assert_eq!(series_caption(&item, true).as_deref(), Some("Updated · 2020 - 2024"));
        item.end_date = Some("2020-12-09".into());
        assert_eq!(series_caption(&item, false).as_deref(), Some("2020"));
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
        let now: jiff::Zoned = "2026-04-17T23:55:00Z[UTC]".parse().unwrap();
        assert_eq!(end_time(&now, 1440., 600.).as_deref(), Some("Ends at 12:09 AM"));
        assert_eq!(end_time(&now, 20., 20.), None);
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
