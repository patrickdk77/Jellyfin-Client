//! The page of a title: a film, a show with the episodes of a season, a person, a collection or a playlist.
use super::{
    card::{
        Cards, Mark, Row, Seat, Second, Shape, episode_number, is_played, is_watchable, length, poster_of_season,
        progress,
    },
    home::{Fact, LOGO, Logo, PLOT_LINE, SEASON, Shelf, Space, TITLE, Words, plot, quality},
    library::{OPEN_TAB, TAB},
    list::{Line, apart},
    *,
};
use crate::player::{chosen_track, jump_icon, track_lines};
use jfc_core::{
    quality::{format_label, version_labels},
    session::NO_SUBTITLE,
};

pub(super) const ABOUT: &str = texts!("Description and credits");
const EPISODES: &str = texts!("Episodes");
const CAST: &str = texts!("Cast & Crew");
const SIMILAR: &str = texts!("More Like This");
/// The button that plays and the row of seasons show these.
const HIDDEN: [&str; 2] = ["Next Up", "Seasons"];
/// The rows from top to bottom. What is not listed comes after them.
const ORDER: [&str; 5] = [EPISODES, CAST, texts!("Extras"), texts!("Collections"), SIMILAR];
/// The lists that can be long. They get a new row when one is full.
const LONG: [&str; 4] = ["Items", "Playlist", "Appears in", "Albums"];
/// Where the selected row starts, below the small name of the title.
const ROW: f32 = 134.;
/// From the start of the episodes to the end of their names.
const EPISODE: f32 = 312.;
const BUTTON: f32 = 76.;
/// From one row of buttons to the next, on the page of a film and on the one of a show.
const LINE: [f32; 2] = [110., 124.];
/// Room for the shadow of the selected button.
pub(super) const SHADOW: f32 = 40.;

/// Titles of these kinds show their usual page.
pub(super) fn has_form(item: &Item) -> bool {
    !matches!(item.kind.as_str(), "Photo" | "Program" | "TvChannel")
}

/// The buttons of a title.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Press {
    #[default]
    Play,
    Read,
    /// Songs that go with an artist.
    Mix,
    Restart,
    Trailer,
    Watched,
    Favorite,
    Download,
    More,
}

/// The season that is open on the page of a show.
pub(super) struct Season {
    id: String,
    /// The answer of the server is here, or the error instead.
    pub(super) is_here: bool,
    pub(super) has_failed: bool,
    _task: Task<()>,
}

/// What a button, the choice of a track or a season shows.
#[derive(Clone, Default)]
pub(super) struct Piece {
    pub(super) icon: Option<(IconName, f32)>,
    pub(super) name: String,
    /// The number in a circle arrow.
    pub(super) seconds: Option<f64>,
    pub(super) progress: Option<f32>,
    pub(super) note: String,
    /// How many episodes of a season are not watched, or that all of them are.
    mark: Option<Mark>,
    pub(super) is_on: bool,
    /// The heart is full.
    pub(super) is_full: bool,
    /// How far the download of the title is.
    download: Option<downloads::Mark>,
}

impl Piece {
    pub(super) fn new(icon: Option<(IconName, f32)>, name: String) -> Self {
        Self {
            icon,
            name,
            ..Self::default()
        }
    }
}

/// The button that is selected when the one from before is gone. It must not change anything, because a second press can
/// arrive before the user has seen it.
fn first_press(presses: &[Press]) -> usize {
    let is_safe = |press: &Press| !matches!(press, Press::Watched | Press::Favorite);
    presses.iter().position(is_safe).unwrap_or(0)
}

/// The episode that comes next in a season, `None` after the last one.
fn next_in(episodes: &[Item]) -> Option<&Item> {
    let is_open = |episode: &&Item| !is_played(episode) && episode.location_type.as_deref() != Some("Virtual");
    let last = episodes.iter().rposition(is_played).map_or(0, |last| last + 1);
    let started = episodes
        .iter()
        .rfind(|episode| is_open(episode) && episode.resume_position() > 0.);
    let after = episodes[last..].iter().find(is_open);
    started.or(after).or_else(|| episodes.iter().find(is_open))
}

/// Asks the server which episode comes next.
pub(crate) fn next_episode(client: &Client, item: &Item) -> jfc_core::api::Result<Option<Item>> {
    if item.kind == "Series" {
        return Ok(client.next_up(Some(&item.id), 1, &[])?.into_iter().next());
    }
    let series = item.series_id.as_deref().unwrap_or_default();
    Ok(next_in(&browse::season_episodes(client, series, &item.id)?).cloned())
}

fn is_started(item: &Item) -> bool {
    !is_played(item) && item.resume_position() > 0.
}

/// What the button that plays a title says. A show or a season goes on with its `next` episode.
pub(crate) fn play_label(item: &Item, next: Option<&Item>) -> String {
    match (next.and_then(episode_number), is_started(next.unwrap_or(item))) {
        (Some(episode), true) => t!("Resume %{episode}", episode = episode),
        (Some(episode), false) => t!("Play %{episode}", episode = episode),
        (None, true) => t!("Resume").to_owned(),
        (None, false) => t!("Play").to_owned(),
    }
}

/// Where the words stand on the page. The buttons follow them at once, so that a title without a plot leaves no
/// hole.
fn space((screen, bottom): (f32, f32), words: &Words, is_show: bool, lines: usize) -> Space {
    let top = match (is_show, words.second.is_empty()) {
        (true, _) => 96.,
        (_, true) => 150.,
        _ => 110.,
    };
    // Half of the page, where the backdrop is dark.
    let width = f32::min((screen * 0.521).max(1000.), screen - 2. * RIGHT);
    let mut space = Space {
        top,
        width,
        height: 0.,
        size: if is_show { 76. } else { 84. },
        small: if is_show { 54. } else { 60. },
        most: (width * if is_show { 0.024 } else { 0.021 }) as usize,
        gaps: if is_show { [22., 22.] } else { [26., 26.] },
        lines: if is_show && bottom < 1200. { 2 } else { 4 },
        inset: SHADOW,
    };
    let plot = match space.plot_lines(words) {
        0 => -space.gaps[1],
        lines => lines as f32 * PLOT_LINE,
    };
    let end = space.plot(words) + plot + if is_show { 51. } else { 58. };
    // A large interface leaves less space, and the buttons are what matters.
    let last = bottom - 116. - LINE[usize::from(is_show)] * lines.saturating_sub(1) as f32;
    space.height = f32::min(end, last);
    space.top = f32::min(top, (space.height - 200.).max(48.));
    space
}

/// Whether a row can be on the page while others are on their way. A later one must not push it down.
fn has_place(name: &str, has_top: bool) -> bool {
    match name {
        CAST => has_top,
        _ => name != SIMILAR,
    }
}

/// Whether the user can mark it as watched. The server keeps no such mark for an album or a playlist with songs.
pub(crate) fn has_mark(item: &Item) -> bool {
    is_watchable(item) || item.kind == "Audio" || (item.kind == "Playlist" && item.media_type == "Video")
}

/// How many episodes of a show or a season are left.
pub(crate) fn unwatched(item: &Item) -> Option<String> {
    let count = item.user_data.unplayed_item_count.filter(|count| *count > 0)?;
    Some(plural!("%{count} unwatched", "%{count} unwatched", count = count))
}

impl Desktop {
    /// The title of the page, or what a list knew about it while the page loads.
    pub(crate) fn tv_opened(&self) -> Option<&Item> {
        self.content.item.as_ref().or(self.tv.known.as_ref())
    }

    fn tv_list_of(&self, name: &str) -> &[Item] {
        let mut rows = self.content.rows.iter();
        rows.find(|(row, _)| row == name).map_or(&[], |(_, items)| items)
    }

    /// The episode that a show or a season goes on with.
    pub(crate) fn tv_next(&self) -> Option<&Item> {
        match self.tv_opened()?.kind.as_str() {
            "Series" => self.tv_list_of("Next Up").first(),
            "Season" => next_in(self.tv_list_of(EPISODES)),
            _ => None,
        }
    }

    /// The one that the button plays. After it was marked as watched, only the server knows which one is next.
    pub(crate) fn tv_to_play(&self) -> Option<&Item> {
        self.tv_next().filter(|next| !is_played(next))
    }

    /// The place of the open season in the list of seasons.
    fn tv_open_season(&self) -> Option<usize> {
        let seasons = self.tv_list_of("Seasons");
        let next = self.tv_next().and_then(|episode| episode.season_id.as_ref());
        browse::open_season(seasons, self.tv.place.season.as_ref().or(next))
    }

    /// Adds what only the page on a TV has, and leaves out what it shows in another form.
    pub(super) fn tv_fill_title(&self, content: &mut Content) {
        // The user can have opened another season since the refresh began.
        let known = content.season.take();
        let known = known.filter(|(season, _)| Some(season) == self.tv.place.shown.as_ref());
        for (name, items) in &mut content.rows {
            // There is a button for them.
            items.retain(|item| name != "Extras" || item.name != "Trailers");
        }
        content.rows.retain(|(_, items)| !items.is_empty());
        if let Some((_, albums)) = content.rows.iter_mut().find(|(name, _)| name == "Albums") {
            songs::newest_first(albums);
        }
        for (_, items) in content.rows.iter_mut().filter(|(_, items)| photos::are_photos(items)) {
            items.sort_by_key(|item| !item.is_folder);
        }
        if let Some((_, seasons)) = content.rows.iter_mut().find(|(name, _)| name == "Seasons") {
            // The specials come last.
            seasons.sort_by_key(|season| season.index_number == Some(0));
            let episodes = known.map_or_else(|| self.tv_list_of(EPISODES).to_vec(), |(_, episodes)| episodes);
            content.rows.insert(0, (EPISODES.into(), episodes));
        }
        let people = content.item.iter().flat_map(|item| &item.people);
        let people = people.map(|person| {
            let role = person.role.clone().filter(|role| !role.is_empty());
            let tag = person.primary_image_tag.clone();
            Item {
                data: jfc_core::api::ItemData {
                    id: person.id.clone(),
                    name: person.name.clone(),
                    kind: "Person".into(),
                    taglines: vec![role.unwrap_or_else(|| crate::language::server_word(&person.kind))],
                    image_tags: tag.map(|tag| ("Primary".into(), tag)).into_iter().collect(),
                    ..Default::default()
                },
                ..Default::default()
            }
        });
        let people: Vec<_> = people.collect();
        if !people.is_empty() {
            content.rows.push((CAST.into(), people));
        }
    }

    /// Scrolls the rows of buttons to what is selected in them. The page before has left them somewhere else.
    pub(super) fn tv_show_pieces(&self) {
        if self.tv_form() == Some(Form::Title) {
            for spot in [Spot::Buttons, Spot::Tracks, Spot::Chips] {
                self.tv_handle(spot).scroll_to_item(self.tv_piece(spot));
            }
        }
    }

    /// Loads the episodes of the open season.
    pub(crate) fn tv_load_season(&mut self, cx: &mut Context<Self>) {
        if self.tv_form() != Some(Form::Title) {
            return;
        }
        self.tv_show_pieces();
        let place = &mut self.tv.place;
        if place.spot == Spot::Cards && place.row == 0 && place.season.is_none() {
            // The next episode can be in another season now, but the user is still in this one.
            place.season = place.shown.clone();
        }
        let season = self.tv_open_season().map(|n| self.tv_list_of("Seasons")[n].id.clone());
        let (Some(id), Some(client)) = (season, self.client.clone()) else {
            return;
        };
        let same = self.tv.season.as_ref().filter(|season| season.id == id);
        if same.is_some_and(|season| !season.is_here || !season.has_failed) {
            return;
        }
        let has_failed = same.is_some();
        if has_failed {
            self.notice.clear();
        }
        let series = self.tv_opened().map(|item| item.id.clone()).unwrap_or_default();
        let shown = self.tv.place.shown.replace(id.clone());
        if shown.as_ref() != Some(&id)
            && let Some((_, episodes)) = self.content.rows.iter_mut().find(|(name, _)| name == EPISODES)
        {
            episodes.retain(|episode| episode.season_id.as_ref() == Some(&id));
        }
        let (season, asked) = (id.clone(), Instant::now());
        let offline = self.away_store();
        let task = cx.background_spawn(async move {
            match offline {
                Some(offline) => Ok(offline::season_episodes(&offline, &series, &season)),
                None => browse::season_episodes(&client, &series, &season),
            }
        });
        let task = cx.spawn(async move |this, cx| {
            let episodes = task.await;
            let _ = this.update(cx, |app, cx| {
                if let Some(season) = &mut app.tv.season {
                    season.is_here = true;
                    season.has_failed = episodes.is_err();
                }
                match episodes {
                    Ok(mut episodes) => {
                        app.live.keep_marks(&mut episodes, asked);
                        let (old, before) = (app.tv_shelves(), app.content.clone());
                        let mut rows = app.content.rows.iter_mut();
                        if let Some((_, items)) = rows.find(|(name, _)| name == EPISODES) {
                            *items = episodes;
                        }
                        app.tv.near = 0..0;
                        app.tv_keep_rows(&old, &before);
                    }
                    Err(e) => app.notice = e.to_string(),
                }
                cx.notify();
            });
        });
        self.tv.season = Some(Season {
            id,
            is_here: false,
            has_failed,
            _task: task,
        });
    }

    pub(super) fn tv_title_shelves(&self) -> Vec<Shelf> {
        let place = |name: &str| ORDER.iter().position(|known| *known == name).unwrap_or(ORDER.len());
        let is_done = self.tv.is_complete || self.tv.has_failed;
        let is_film = self.tv_opened().is_some_and(|item| item.kind == "Movie");
        let is_book = self
            .tv_opened()
            .is_some_and(|item| matches!(item.kind.as_str(), "Book" | "AudioBook"));
        let has_top = is_film || self.content.rows.len() > 1;
        let rows = self.content.rows.iter().enumerate();
        let rows = rows.filter(|(_, (name, _))| is_done || has_place(name, has_top));
        let mut rows: Vec<_> = rows.filter(|(_, (name, _))| !HIDDEN.contains(&name.as_str())).collect();
        rows.sort_by_key(|(_, (name, _))| match name.as_str() {
            // The page of a book has its author at the top already.
            CAST if is_book => ORDER.len(),
            name if name.starts_with(SEASON) => 0,
            name => place(name),
        });
        let mut shelves = Vec::new();
        for (index, (name, items)) in rows {
            if name == "Tracks" || (name == "Playlist" && songs::are_songs(items)) {
                let discs = if name == "Tracks" {
                    songs::Discs::of(items).len()
                } else {
                    0
                };
                shelves.push(Shelf {
                    lines: items.len() + discs,
                    ..Shelf::new(index, items.len(), Shape::Square)
                });
                continue;
            }
            if name == "Items" && self.tv_has_photos() {
                shelves.extend(photos::album_rows(index, items, self.tv.screen.0));
                continue;
            }
            let is_season = name == EPISODES;
            let is_wide = is_season || name.starts_with(SEASON) || name == "Extras";
            let shelf = Shelf {
                title: (!is_season).then(|| name.clone()),

                is_season,
                // An empty row is still on its way.
                has_plots: is_season && (items.is_empty() || items.iter().any(|item| item.overview.is_some())),
                second: match name.as_str() {
                    "Albums" => Second::Year,
                    SIMILAR if is_book => Second::Author,
                    _ => Second::Usual,
                },
                ..Shelf::new(index, items.len(), Shape::of(items, is_wide))
            };
            if !LONG.contains(&name.as_str()) {
                shelves.push(shelf);
                continue;
            }
            let columns = shelf.fitting(RIGHT, self.tv.screen.0);
            shelves.extend(shelf.split(columns));
        }
        shelves
    }

    /// The card that is selected first in a row: the episode that comes next, or the one that is open.
    pub(super) fn tv_first_card(&self, shelf: &Shelf) -> (usize, usize) {
        let episode = match self.tv_opened() {
            Some(item) if item.kind == "Episode" => Some(item),
            _ => self.tv_next(),
        };
        let mut items = shelf.items(&self.content).iter();
        let at = episode.and_then(|episode| items.position(|item| item.id == episode.id));
        let at = at.unwrap_or(0);
        let fitting = shelf.fitting(self.tv_left(), self.tv.screen.0);
        (at, (at + 1).saturating_sub(fitting))
    }

    fn tv_presses(&self) -> Vec<Press> {
        let Some(item) = self.tv_opened() else {
            return Vec::new();
        };
        let has_file = item.location_type.as_deref() != Some("Virtual");
        let is_file = !item.is_folder && matches!(item.media_type.as_str(), "Audio" | "Video");
        let is_loaded = self.tv.is_complete;
        let is_list = match item.kind.as_str() {
            "Series" => !is_loaded || !self.tv_list_of("Seasons").is_empty(),
            "Season" => !is_loaded || !self.tv_list_of(EPISODES).is_empty(),
            "Playlist" => !is_loaded || !self.tv_list_of("Playlist").is_empty(),
            "MusicAlbum" => !is_loaded || !self.tv_list_of("Tracks").is_empty(),
            "BoxSet" | "Folder" | "PhotoAlbum" => !is_loaded || !self.tv_list_of("Items").is_empty(),
            _ => !self.tv_list_of("Items").is_empty(),
        };
        let path = item.raw.get("Path").and_then(|path| path.as_str());
        let is_book = item.media_type == "Book" && path.is_none_or(jfc_books::can_read);
        let presses = [
            (Press::Play, has_file && (is_file || is_list)),
            (Press::Read, is_book),
            (Press::Mix, item.kind == "MusicArtist"),
            (
                Press::Restart,
                has_file && (is_file || is_book) && item.resume_position() > 0.,
            ),
            (Press::Trailer, item.local_trailer_count > 0),
            (Press::Watched, has_mark(item) && !self.tv_has_photos()),
            (Press::Favorite, true),
            (Press::Download, self.mark_of(&item.id).is_some()),
            (Press::More, true),
        ];
        presses
            .into_iter()
            .filter(|(_, is_shown)| *is_shown)
            .map(|(press, _)| press)
            .collect()
    }

    /// The video, the audio track and the subtitles that will play. A list opens for each, also if it has one line.
    fn tv_tracks(&self) -> Vec<(Kind, Piece)> {
        let Some(item) = self.tv_opened().filter(|item| !item.is_folder) else {
            return Vec::new();
        };
        let Some(source) = self.opened_source(item) else {
            return Vec::new();
        };
        let streams = self.opened_streams(item);
        // A song or an audiobook with one track has nothing to choose.
        let has_choice =
            item.media_sources.len() > 1 || streams.iter().filter(|stream| stream.kind == "Audio").count() > 1;
        if item.media_type == "Audio" && !has_choice {
            return Vec::new();
        }
        let (audio, subtitle) = self.tv_usual_tracks(item);
        let piece = |icon, name| Piece::new(Some((icon, 28.)), name);
        let mut tracks = Vec::new();
        if item.media_sources.len() > 1 || source.video().is_some() {
            let format = format_label(source);
            let is_same = |other: &&jfc_core::api::MediaSource| format_label(other) == format;
            let name = if item.media_sources.iter().filter(is_same).count() > 1 {
                source.name.clone()
            } else if let Some((size, codec)) = format.rsplit_once(' ').filter(|_| source.video().is_some()) {
                format!("{size}, {codec}")
            } else {
                format
            };
            tracks.push((Kind::Version, piece(IconName::Layers, name)));
        }
        if streams.iter().any(|stream| stream.kind == "Audio") {
            let name = chosen_track(streams, "Audio", audio).unwrap_or_else(|| t!("Audio").into());
            tracks.push((Kind::Audio, piece(IconName::AudioLines, name)));
        }
        if streams.iter().any(|stream| stream.kind == "Subtitle") {
            let name = chosen_track(streams, "Subtitle", Some(subtitle)).filter(|_| subtitle != NO_SUBTITLE);
            let name = name.unwrap_or_else(|| t!("Subtitles off").into());
            tracks.push((Kind::Subtitles, piece(IconName::Captions, name)));
        }
        tracks
    }

    /// The tracks that will play.
    fn tv_usual_tracks(&self, item: &Item) -> (Option<i32>, i32) {
        self.tracks_with(item, self.selected_audio, self.selected_subtitle)
    }

    /// The tracks that will play when the user has chosen these.
    pub(crate) fn tracks_with(&self, item: &Item, audio: Option<i32>, subtitle: Option<i32>) -> (Option<i32>, i32) {
        let tracks = |source| {
            let playback = &self.settings.playback;
            self.last_played.tracks(item, source, playback, audio, subtitle)
        };
        self.opened_source(item).map_or((None, NO_SUBTITLE), tracks)
    }

    fn tv_pieces(&self, spot: Spot) -> Vec<Piece> {
        let Some(item) = self.tv_opened() else {
            return Vec::new();
        };
        let piece = |icon, size, name: &str| Piece::new(Some((icon, size)), name.to_owned());
        let button = |press: Press| match press {
            Press::Play if self.tv_has_photos() => piece(IconName::Play, 34., t!("Slideshow")),
            Press::Play => {
                let next = self.tv_to_play();
                let left = item.duration().map(|time| time - item.resume_position());
                let left = left.filter(|left| is_started(item) && *left > 0. && !item.is_folder);
                Piece {
                    progress: progress(item).filter(|_| left.is_some()),
                    note: left
                        .map(|left| t!("%{time} left", time = length(left)))
                        .unwrap_or_default(),
                    ..piece(IconName::Play, 34., &play_label(item, next))
                }
            }
            Press::Read => Self::tv_read_piece(item),
            Press::Mix => piece(IconName::ListMusic, 34., t!("Instant Mix")),
            Press::Restart => piece(IconName::RotateCcw, 32., t!("From the start")),
            Press::Trailer => {
                let name = if item.local_trailer_count > 1 {
                    t!("Trailers")
                } else {
                    t!("Trailer")
                };
                piece(IconName::Film, 32., name)
            }
            Press::Watched => Piece {
                is_on: item.user_data.played,
                ..piece(IconName::Check, 36., "")
            },
            Press::Favorite => Piece {
                is_on: item.user_data.is_favorite,
                ..piece(IconName::Heart, 34., "")
            },
            Press::Download => Piece {
                download: self.mark_of(&item.id),
                ..piece(IconName::Download, 34., "")
            },
            Press::More => piece(IconName::Ellipsis, 36., ""),
        };
        match spot {
            Spot::Buttons => self.tv_presses().into_iter().map(button).collect(),
            Spot::Tracks => self.tv_tracks().into_iter().map(|(_, piece)| piece).collect(),
            _ => {
                let open = self.tv_open_season();
                let seasons = self.tv_list_of("Seasons").iter().enumerate();
                let seasons = seasons.map(|(n, season)| Piece {
                    icon: None,
                    mark: self.tv_mark(season),
                    is_on: open == Some(n),
                    ..piece(IconName::Tv, 0., &season.name)
                });
                seasons.collect()
            }
        }
    }

    /// The rows of buttons that this title has, from top to bottom.
    pub(super) fn tv_title_lines(&self) -> Vec<Spot> {
        // One season is no choice, but its button asks for the episodes again if they did not come.
        let is_missing = self.tv.season.as_ref().is_some_and(|season| season.has_failed);
        let is_missing = is_missing && self.tv_list_of(EPISODES).is_empty();
        let lines = [
            (Spot::Buttons, !self.tv_presses().is_empty()),
            (Spot::Tracks, !self.tv_tracks().is_empty()),
            (Spot::Chips, self.tv_list_of("Seasons").len() > 1 || is_missing),
        ];
        let lines = lines.into_iter().filter(|(_, is_shown)| *is_shown);
        lines.map(|(spot, _)| spot).collect()
    }

    /// The selected one in a row of buttons.
    fn tv_piece(&self, spot: Spot) -> usize {
        let place = &self.tv.place;
        let (at, len) = match spot {
            Spot::Buttons => {
                let presses = self.tv_presses();
                let at = presses.iter().position(|press| *press == place.button);
                (at.unwrap_or_else(|| first_press(&presses)), presses.len())
            }
            Spot::Tracks => (place.track, self.tv_tracks().len()),
            _ => {
                let at = place.chip.or_else(|| self.tv_open_season());
                (at.unwrap_or(0), self.tv_list_of("Seasons").len())
            }
        };
        at.min(len.saturating_sub(1))
    }

    fn tv_select_piece(&mut self, spot: Spot, at: usize) {
        let press = self.tv_presses().get(at).copied();
        let place = &mut self.tv.place;
        place.spot = spot;
        place.row = 0;
        match spot {
            Spot::Buttons => place.button = press.unwrap_or_default(),
            Spot::Tracks => place.track = at,
            _ => place.chip = Some(at),
        }
        self.tv_handle(spot).scroll_to_item(at);
    }

    fn tv_handle(&self, spot: Spot) -> &ScrollHandle {
        match spot {
            Spot::Buttons => &self.tv.lines[0],
            Spot::Tracks => &self.tv.lines[1],
            _ => &self.tv.chips,
        }
    }

    /// Selects a row of buttons, the last one if there are not so many.
    pub(super) fn tv_enter_line(&mut self, line: usize) -> bool {
        let lines = self.tv_title_lines();
        let Some(spot) = lines.get(line.min(lines.len().saturating_sub(1))) else {
            return false;
        };
        self.tv_select_piece(*spot, self.tv_piece(*spot));
        true
    }

    pub(super) fn tv_title_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let spot = self.tv.place.spot;
        let lines = self.tv_title_lines();
        let line = lines.iter().position(|line| *line == spot).unwrap_or(0);
        let at = self.tv_piece(spot);
        if spot == Spot::Words {
            match key {
                "left" => self.tv_open_menu(),
                "enter" => self.tv_open_list(Kind::About, cx),
                "up" => self.tv_leave(false, window, cx),
                "down" => {
                    self.tv_enter_line(0);
                }
                _ => {}
            }
            return;
        }
        match key {
            "left" if at == 0 => self.tv_open_menu(),
            "left" => self.tv_select_piece(spot, at - 1),
            "right" if at + 1 < self.tv_pieces(spot).len() => self.tv_select_piece(spot, at + 1),
            "enter" => self.tv_press_piece(spot, at, window, cx),
            "up" if line > 0 => {
                self.tv_enter_line(line - 1);
            }
            "up" if self.tv_has_about() => self.tv.place.spot = Spot::Words,
            "up" => self.tv_leave(false, window, cx),
            "down" if line + 1 < lines.len() => {
                self.tv_enter_line(line + 1);
            }
            "down" => {
                let shelves = self.tv_shelves();
                if let Some(row) = shelves.iter().position(|shelf| shelf.len > 0) {
                    self.tv.place.row = row;
                    self.tv.place.spot = Spot::Cards;
                } else if self.tv_slot().is_some() {
                    self.tv.place.row = shelves.len();
                    self.tv.place.spot = Spot::Outside { below: true };
                } else {
                    self.tv_leave(true, window, cx);
                }
            }
            _ => {}
        }
    }

    fn tv_press_piece(&mut self, spot: Spot, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        match spot {
            Spot::Buttons => {
                if let Some(press) = self.tv_presses().get(at) {
                    self.tv_press(*press, window, cx);
                }
            }
            Spot::Tracks => {
                if let Some((kind, _)) = self.tv_tracks().get(at) {
                    self.tv_open_list(*kind, cx);
                }
            }
            _ => {
                self.tv.place.season = self.tv_list_of("Seasons").get(at).map(|season| season.id.clone());
                self.tv_load_season(cx);
            }
        }
    }

    fn tv_press(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.tv_opened().cloned() else {
            return;
        };
        let is_show = matches!(item.kind.as_str(), "Series" | "Season");
        let is_file = !item.is_folder && matches!(item.media_type.as_str(), "Audio" | "Video");
        // The titles of a collection or a folder, or itself as long as they are not here.
        let titles = self.tv_list_of("Items");
        let list = if titles.is_empty() {
            vec![item.clone()]
        } else {
            titles.to_vec()
        };
        match press {
            Press::Play if is_file => self.play_title(&item, false, window, cx),
            Press::Play if is_show => self.play_next(item, window, cx),
            Press::Play if self.tv_has_photos() => self.media_action("Slideshow", list, false, window, cx),
            Press::Play => self.media_action("Play All", list, false, window, cx),
            Press::Read => self.open_reader(item, false, window, cx),
            Press::Mix => self.media_action("Instant Mix", vec![item], true, window, cx),
            Press::Restart if item.media_type == "Book" => self.open_reader(item, true, window, cx),
            Press::Restart => self.play_title(&item, true, window, cx),
            Press::Trailer => self.play_trailer(item, window, cx),
            Press::Watched => self.change_flag(item.id.clone(), false, !item.user_data.played, cx),
            Press::Favorite => self.change_flag(item.id.clone(), true, !item.user_data.is_favorite, cx),
            Press::Download => self.tv_open_mark(cx),
            Press::More => self.tv_open_list(Kind::More, cx),
        }
    }

    /// Goes on with the show or the season of the page.
    pub(crate) fn play_next(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        match self.tv_to_play().cloned() {
            Some(next) => self.play_title(&next, false, window, cx),
            None => self.media_action("Resume", vec![item], false, window, cx),
        }
    }

    /// Plays the trailer, or opens the page with all of them if there are more.
    pub(crate) fn play_trailer(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        let only = {
            let mut links = browse::web_trailers(&item);
            let first = links.next().map(|link| link.url.clone());
            first.filter(|_| links.next().is_none())
        };
        match (item.local_trailer_count, only) {
            (1, _) => self.media_action("Trailer", vec![item], false, window, cx),
            (0, Some(link)) => self.open_link(&link, cx),
            _ => self.go(Page::Extras(item.id.clone(), "Trailers".into()), cx),
        }
    }

    /// The lines of the list with the versions, the audio tracks or the subtitles.
    pub(super) fn tv_track_lines(&self, kind: Kind) -> Vec<Line> {
        let Some(item) = self.tv_opened() else {
            return Vec::new();
        };
        if kind == Kind::Version {
            let open = self.opened_source(item).map(|source| &source.id);
            let sources = item.media_sources.iter().zip(version_labels(&item.media_sources));
            let is_only = item.media_sources.len() < 2;
            let line = |(source, label): (&jfc_core::api::MediaSource, String)| {
                let id = source.id.clone();
                let name = (!is_only).then(|| source.name.clone());
                Line {
                    value: name.unwrap_or_default().into(),
                    is_checked: Some(&source.id) == open,
                    ..Line::new(&label, move |app, _, _| {
                        app.tv.list = None;
                        // A look at the only one must not reset the tracks.
                        if !is_only {
                            app.select_version(id.clone());
                        }
                    })
                }
            };
            return sources.map(line).collect();
        }
        let is_audio = kind == Kind::Audio;
        let chosen = if is_audio {
            self.selected_audio
        } else {
            self.selected_subtitle
        };
        let streams = self.opened_streams(item);
        let choices = track_lines(streams, if is_audio { "Audio" } else { "Subtitle" });
        let line = |(index, name, value): (Option<i32>, String, &str)| Line {
            value: value.into(),
            is_checked: chosen == index,
            ..Line::new(&name, move |app, _, _| {
                app.tv.list = None;
                if is_audio {
                    app.selected_audio = index;
                } else {
                    app.selected_subtitle = index;
                }
            })
        };
        choices.into_iter().map(line).collect()
    }

    /// Everything that is not in the row of buttons.
    pub(super) fn tv_more_lines(&self) -> Vec<Line> {
        let Some(item) = &self.content.item else {
            return Vec::new();
        };
        let action = |(name, icon): (&'static str, IconName)| Line {
            icon: Some(icon),
            ..Line::new(t(name), move |app, window, cx| {
                app.tv.list = None;
                app.run_action(name, None, window, cx);
            })
        };
        let link = |icon, name: &str, id: &str| {
            let id = id.to_owned();
            Line {
                icon: Some(icon),
                ..Line::new(&t!("Go to %{name}", name = name), move |app, _, cx| {
                    app.open(id.clone(), cx)
                })
            }
        };
        let is_chosen = self.selected_items.iter().any(|chosen| chosen.id == item.id);
        let actions = self.available(item, Self::media_actions(item, is_chosen, true));
        let actions = self.tv_title_actions(item, actions);
        let has_next = self.tv_next().is_some();
        let actions: Vec<_> = actions
            .into_iter()
            .filter(|(name, _)| match *name {
                // This one is in the row, and so is the next if nothing was watched.
                "Play" => false,
                "Play All" => has_next,
                _ => true,
            })
            .collect();
        let (playing, others): (Vec<_>, Vec<_>) = actions.into_iter().partition(|(name, _)| name.starts_with("Play"));
        let mut lines: Vec<_> = playing.into_iter().map(action).collect();
        if matches!(item.kind.as_str(), "MusicAlbum" | "Audio") {
            lines.push(action((texts!("Instant Mix"), IconName::ListMusic)));
            lines.extend(self.tv_music_links(item));
        }
        let name_of = |name: &Option<String>| name.clone().filter(|name| !name.is_empty());
        if let (Some(id), Some(name)) = (&item.series_id, name_of(&item.series_name)) {
            lines.push(link(IconName::Tv, &name, id));
        }
        if let (Some(id), Some(name)) = (&item.season_id, name_of(&item.season_name)) {
            lines.push(link(IconName::Layers, &name, id));
        }
        if let Some(season) = self.tv_open_season().map(|n| &self.tv_list_of("Seasons")[n]) {
            lines.push(link(IconName::Layers, &season.name, &season.id));
        }
        if !self.tv_about_parts(item).is_empty() {
            lines.push(Line {
                icon: Some(IconName::Info),
                ..Line::new(t(ABOUT), |app, _, cx| app.tv_open_list(Kind::About, cx))
            });
        }
        lines.extend(apart(others.into_iter().map(action)));
        lines.extend(self.tv_change_lines(item));
        let plugins = self.plugins.buttons("details", item).map(|(id, name)| Line {
            icon: Some(IconName::Puzzle),
            ..Line::new(name, move |app, _, _| {
                app.tv.list = None;
                if let Some(item) = &app.content.item {
                    app.plugins.press_button(id, item);
                }
            })
        });
        lines.extend(apart(plugins));
        lines.push(Line {
            icon: Some(IconName::Settings),
            is_apart: true,
            ..Line::new(t!("Settings"), |app, _, cx| {
                app.section = SettingsSection::Details;
                app.go(Page::Settings, cx);
            })
        });
        lines
    }

    /// Whether there is a text about the title that the user can open.
    pub(super) fn tv_has_about(&self) -> bool {
        self.tv_opened()
            .is_some_and(|item| !self.tv_about_parts(item).is_empty())
    }

    /// The whole text about a title: its heading, if it has one, and the text.
    fn tv_about_parts(&self, item: &Item) -> Vec<(&'static str, String)> {
        let ui = &self.settings.ui;
        let is_shown = |name: &str| Self::is_info_shown(ui, item, name);
        let mut parts = Vec::new();
        parts.extend(item.taglines.iter().map(|line| ("", line.clone())));
        parts.extend(
            item.overview
                .clone()
                .filter(|_| is_shown("Description"))
                .map(|text| ("", text)),
        );
        parts.extend(
            self.original_title(item)
                .filter(|name| *name != item.name)
                .map(|name| (t!("Original title"), name)),
        );
        let date = browse::release_date(item, &ui.date_format).filter(|_| is_shown("Release date"));
        let label = if item.kind == "Person" {
            t!("Born")
        } else {
            t!("Released")
        };
        parts.extend(date.map(|date| (label, date)));
        parts.extend(Self::credits(item).into_iter().filter(|(name, _)| is_shown(name)));
        parts.retain(|(_, text)| !text.trim().is_empty());
        parts
    }

    /// The whole text about a title, for the list at the side.
    pub(super) fn tv_about(&self, scroll: &ScrollHandle) -> AnyElement {
        let paint = &self.tv.paint;
        let parts = match self.tv_opened() {
            Some(item) => self.tv_about_parts(item),
            None => vec![("", self.tv_program_about())],
        };
        let parts = parts.into_iter().map(|(name, text)| {
            let heading = div()
                .text_size(u(24.))
                .line_height(u(34.))
                .text_color(paint.dim(0.6))
                .child(t(name));
            div()
                .mb(u(28.))
                .children((!name.is_empty()).then_some(heading))
                .child(div().text_size(u(28.)).line_height(u(42.)).child(text))
        });
        div()
            .id("tv-about")
            .flex_1()
            .min_h_0()
            .mx(u(32.))
            .overflow_y_scroll()
            .track_scroll(scroll)
            .children(parts)
            .into_any_element()
    }

    /// The facts about the title of the page.
    fn tv_title_words(&self, item: &Item) -> Words {
        if songs::is_music(item) {
            return self.tv_music_words(item);
        }
        let ui = &self.settings.ui;
        let is_shown = |name: &str| Self::is_info_shown(ui, item, name);
        let is_episode = item.kind == "Episode";
        let series = item.series_name.clone().filter(|name| !name.is_empty());
        let series = series.filter(|_| is_episode || item.kind == "Season");
        let second = match &series {
            Some(_) => {
                let number = episode_number(item).filter(|_| is_episode && is_shown("Season and episode"));
                let parts = [number, Some(item.name.clone())];
                parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
            }
            None => self
                .original_title(item)
                .filter(|name| *name != item.name)
                .unwrap_or_default(),
        };
        let mut facts = Vec::new();
        let titles: usize = LONG.iter().map(|name| self.tv_list_of(name).len()).sum();
        let seasons = self.tv_list_of("Seasons").iter();
        match item.kind.as_str() {
            "Series" => {
                let years = browse::series_years(item, |start, end| match end {
                    Some(end) => t!("%{first} to %{last}", first = start, last = end),
                    None => t!("%{year} to Present", year = start),
                });

                facts.extend(years.map(Fact::Text));
                let seasons = seasons.filter(|season| season.index_number != Some(0)).count();
                facts.extend(
                    (seasons > 0).then(|| Fact::Text(plural!("%{count} season", "%{count} seasons", count = seasons))),
                );
                facts.extend(unwatched(item).map(Fact::Text));
            }
            "Season" => {
                let episodes = self.tv_list_of(EPISODES).len();
                facts.extend(
                    (episodes > 0)
                        .then(|| Fact::Text(plural!("%{count} episode", "%{count} episodes", count = episodes))),
                );
                facts.extend(unwatched(item).map(Fact::Text));
            }
            "Episode" | "Movie" | "Person" => {
                let date = browse::release_date(item, &ui.date_format).filter(|_| is_shown("Release date"));
                facts.extend(date.map(Fact::Text));
            }
            _ if self.tv_has_photos() => {
                let items = self.tv_list_of("Items");
                facts.extend(photos::album_facts(items, &ui.date_format).into_iter().map(Fact::Text));
            }
            _ if item.is_folder => facts
                .extend((titles > 0).then(|| Fact::Text(plural!("%{count} title", "%{count} titles", count = titles)))),
            _ => facts.extend(item.production_year.map(|year| Fact::Text(year.to_string()))),
        }
        let source = self.opened_source(item);
        let time = source
            .and_then(|source| source.run_time_ticks)
            .map(|ticks| ticks as f64 / 1e7);
        if let Some(time) = time.or_else(|| item.duration()).filter(|time| *time > 0.) {
            // For a show it is the usual length of an episode.
            facts.extend(is_shown("Runtime").then(|| Fact::Text(length(time))));
            let end = browse::end_time(clock_format(), &jiff::Zoned::now(), time, item.resume_position());
            facts.extend(end.filter(|_| is_shown("Ends at") && !item.is_folder).map(Fact::Text));
        }
        let rating = item.official_rating.clone().filter(|rating| !rating.is_empty());
        facts.extend(rating.filter(|_| is_shown("Age rating")).map(Fact::Tag));
        // With several versions this is on the button that chooses one.
        if item.media_sources.len() < 2 {
            let range = item.video().and_then(|stream| stream.video_range.as_deref());
            facts.extend(quality(item, range == Some("HDR")).map(Fact::Tag));
        }
        let rating = item.community_rating.filter(|_| is_shown("Rating"));
        facts.extend(rating.map(|rating| Fact::Rating(number(rating, 1))));
        if !item.genres.is_empty() && !is_episode {
            let first: Vec<_> = item.genres.iter().take(3).map(String::as_str).collect();
            facts.push(Fact::Long(first.join(", ")));
        }
        Words {
            name: series.unwrap_or_else(|| item.name.clone()),
            above: String::new(),
            second,
            facts,
            plot: if is_shown("Description") {
                plot(item)
            } else {
                String::new()
            },
            logo: None,
            is_selected: self.tv_selects(Spot::Words),
        }
    }

    /// The picture of the name. An episode has none, like on the desktop.
    fn tv_logo(&self, item: &Item, window: &mut Window, cx: &mut Context<Self>) -> Option<Logo> {
        let own = item.image_tags.get("Logo").map(|tag| (&item.id, tag));
        let parent = item
            .parent_logo_item_id
            .as_ref()
            .zip(item.parent_logo_image_tag.as_ref())
            // An album has the logo of its artist there, and that is not its name.
            .filter(|_| !songs::is_music(item));
        // Most logos are white, and nobody could read them on a light page.
        let is_readable = item.kind != "Episode" && self.tv.paint.paper.l < 0.6;
        let (id, tag) = own.or(parent).filter(|_| is_readable)?;
        let width = f32::from(u(LOGO.0).to_pixels(window.rem_size())) * window.scale_factor();
        let url = self.detail_url(id, tag, ImageKind::Logo, width.ceil() as u32)?;
        Some(Logo(self.artwork(url)?.use_render_image(window, cx)?))
    }

    /// Whether the facts and the buttons are on the screen, and not only the rows. `end` is where the rows start.
    fn tv_is_at_top(&self, shelves: &[Shelf], end: f32) -> bool {
        let place = &self.tv.place;
        let is_season = shelves.first().is_some_and(|shelf| shelf.is_season);
        let is_first = place.row == 0 && is_season && end + EPISODE <= self.tv.screen.1;
        match place.spot {
            Spot::Cards => shelves.is_empty() || is_first,
            Spot::Outside { below: true } => is_first,
            _ => true,
        }
    }

    pub(super) fn tv_title(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (screen, _) = self.tv.screen;
        let page = div().size_full();
        self.tv_load_hero(true, cx);
        let Some(item) = self.tv_opened() else {
            let text = div()
                .absolute()
                .left(u(RIGHT))
                .top(u(150.))
                .text_size(u(32.))
                .line_height(u(44.))
                .text_color(self.tv.paint.dim(0.6))
                .child(t(NOT_LOADED));
            return page.children(self.tv.has_failed.then_some(text));
        };
        let shelves = self.tv_shelves();
        let is_show = matches!(item.kind.as_str(), "Series" | "Season");
        let lines = self.tv_title_lines();
        let mut words = self.tv_title_words(item);
        words.logo = self.tv_logo(item, window, cx);
        let is_music = songs::is_music(item);
        let has_photos = self.tv_has_photos();
        let space = if is_music {
            songs::space(self.tv.screen, &words)
        } else if has_photos && words.plot.is_empty() {
            photos::space(self.tv.screen.0, &words)
        } else {
            space(self.tv.screen, &words, is_show, lines.len())
        };
        let below = LINE[usize::from(is_show)];
        let last = lines.len().saturating_sub(1);
        let end = space.height + below * last as f32 + if last == 0 { BUTTON } else { 60. };
        let has_head = shelves.first().is_some_and(|shelf| shelf.title.is_some());
        let end = end
            + match (has_head, last) {
                (true, _) => 62.,
                (false, 0) if has_photos => photos::BUTTONS_END,
                (false, 0) => 64.,
                (false, _) => 34.,
            };
        let has_songs = shelves.first().is_some_and(|shelf| shelf.lines > 0);
        let end = if is_music {
            let buttons = space.height + below * last as f32 + if last == 0 { BUTTON } else { 60. };
            let picture = self.tv_picture_shape(item).map(|shape| shape.height(songs::PICTURE));
            songs::rows_start(self.tv.screen.1, buttons, has_songs, picture)
        } else {
            end
        };
        if !self.tv_is_at_top(&shelves, end) {
            let name = item.series_name.clone().filter(|name| !name.is_empty());
            let name = name.unwrap_or_else(|| item.name.clone());
            let name = div()
                .absolute()
                .left(u(RIGHT))
                .top(u(48.))
                .right(u(self.tv_head_end()))
                .truncate()
                .text_size(u(48.))
                .line_height(u(66.))
                .font_weight(FontWeight::BOLD)
                .child(name);
            let name = self
                .styles
                .look(name, "skinHeader > headerTop > headerLeft > <h3 pageTitle");
            // Without a title of its own the row sits at the same height.
            let selected = shelves.get(self.tv.place.row);
            let head = selected.filter(|_| !has_photos);
            let head = head.map_or(0., |shelf| if shelf.lines > 0 { 0. } else { TITLE - shelf.head() });
            let rows = self.tv_rows(ROW + head, window, cx);
            return page.child(name).children(rows);
        }
        let words = self.tv_words(words, space, screen - 2. * RIGHT + space.inset, cx);
        let words = div().absolute().left(u(RIGHT - space.inset)).top_0().child(words);
        let words = words.on_mouse_down(
            MouseButton::Left,
            cx.listener(|app, _, _, cx| {
                if app.tv_has_about() {
                    app.tv.place.spot = Spot::Words;
                    app.tv_open_list(Kind::About, cx);
                    cx.notify();
                }
            }),
        );
        let buttons = lines.iter().enumerate().map(|(n, spot)| {
            let height = if *spot == Spot::Buttons { BUTTON } else { 60. };
            let y = space.height + below * n as f32 - SHADOW;
            let line = self.tv_title_line(*spot, height, cx);
            div().absolute().left(u(RIGHT - SHADOW)).top(u(y)).child(line)
        });
        let buttons: Vec<_> = buttons.collect();
        let backdrop = self.tv_backdrop(item, end, window, cx);
        let rows = self.tv_rows(end, window, cx);
        page.children(backdrop).child(words).children(buttons).children(rows)
    }

    /// The backdrop or the theme video, or the poster at the right side if there is none. `end` is where the rows start.
    fn tv_backdrop(&self, item: &Item, end: f32, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        const TOP: f32 = 150.;
        let (screen, _) = self.tv.screen;
        let height = screen * 9. / 16.;
        let fill = |picture: Img| picture.absolute().left_0().top_0().w(u(screen)).h(u(height));
        let paper = self.tv.paint.paper;
        if let Some(frame) = self.theme.as_ref().and_then(|theme| theme.frame.clone()) {
            let shade = |angle, from: (f32, f32), to: (f32, f32)| {
                let stop = |(alpha, at): (f32, f32)| linear_color_stop(paper.opacity(alpha), at);
                div()
                    .absolute()
                    .inset_0()
                    .bg(linear_gradient(angle, stop(from), stop(to)))
            };
            let video = fill(img(frame)).object_fit(ObjectFit::Cover);
            let video = div().absolute().left_0().top_0().w(u(screen)).h(u(height)).child(video);
            let video = video.child(shade(90., (0.96, 0.3), (0., 0.85)));
            return Some(video.child(shade(0., (1., 0.05), (0., 0.6))).into_any_element());
        }
        let backdrop = self.tv.hero.picture.clone().map(|picture| fill(img(picture)));
        let is_music = songs::is_music(item);
        // An artist has a picture next to the backdrop.
        if !is_music && (self.tv.hero.has_backdrop || backdrop.is_some()) {
            return backdrop.map(IntoElement::into_any_element);
        }
        let Some(shape) = self.tv_picture_shape(item) else {
            return backdrop.map(IntoElement::into_any_element);
        };
        let series = poster_of_season(item);
        let item = series.as_ref().unwrap_or(item);
        let most = match shape {
            _ if is_music => songs::PICTURE,
            Shape::Wide => 600.,
            Shape::Square => 480.,
            Shape::Poster => 340.,
        };
        let height = f32::min(shape.height(most), end - TOP - 34.).max(0.);
        let width = most * height / shape.height(most);
        let cards = Cards {
            width,
            gap: 0.,
            text: 0.,
            ..Cards::of(shape)
        };
        let row = Row {
            n: usize::MAX,
            seat: Seat::Still,
            items: vec![Some(item)],
            selected: None,
            cards,
            left: 0.,
        };
        let poster = self.tv_cards(row, window, cx);
        let poster = div().absolute().right(u(RIGHT)).top(u(TOP)).child(poster);
        Some(
            div()
                .absolute()
                .inset_0()
                .children(backdrop)
                .child(poster)
                .into_any_element(),
        )
    }

    /// The shape of the picture at the right side of the page, if there is one and room for it.
    fn tv_picture_shape(&self, item: &Item) -> Option<Shape> {
        let has_own = item.image_tags.contains_key("Primary");
        // A song has the cover of its album.
        let has_cover = item.kind == "Audio" && item.album_primary_image_tag.is_some();
        let has_picture = has_own || has_cover || poster_of_season(item).is_some();
        if self.tv.screen.0 < 1700. || self.tv_has_photos() || !has_picture {
            return None;
        }
        // Without a picture of its own a season has the poster of the show.
        Some(match item.primary_image_aspect_ratio.filter(|_| has_own) {
            Some(ratio) if ratio > 1.2 => Shape::Wide,
            Some(ratio) if ratio > 0.9 => Shape::Square,
            None if songs::is_music(item) && item.media_type != "Book" => Shape::Square,
            _ => Shape::Poster,
        })
    }

    /// A row of buttons as one part, with room for the shadow around it.
    fn tv_title_line(&self, spot: Spot, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let pieces = self.tv_pieces(spot);
        let selected = self.tv_selects(spot).then(|| self.tv_piece(spot));
        let shown = pieces.iter().map(|piece| {
            let icon = piece.icon.as_ref().map(|(icon, _)| icon.path());
            (
                icon,
                &piece.name,
                piece.progress.map(f32::to_bits),
                &piece.note,
                &piece.mark,
                piece.is_on,
                piece.download.map(|mark| format!("{mark:.0?}")),
            )
        });
        let key = key((shown.collect::<Vec<_>>(), selected));
        let name = match spot {
            Spot::Buttons => "buttons",
            Spot::Tracks => "tracks",
            _ => "seasons",
        };
        let size = (self.tv.screen.0 - 2. * (RIGHT - SHADOW), height + 2. * SHADOW);
        self.tv_part((name, 0), key, size, cx, move || {
            move |app, _, cx| app.tv_draw_line(spot, &pieces, selected, cx)
        })
    }

    fn tv_draw_line(
        &self,
        spot: Spot,
        pieces: &[Piece],
        selected: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const PLAY: &str = "detailPagePrimaryContainer padded-left padded-right detailRibbon > mainDetailButtons focuscontainer-x > <button button-flat btnPlay detailButton emby-button";
        const OTHER: &str = "detailPagePrimaryContainer padded-left padded-right detailRibbon > mainDetailButtons focuscontainer-x > <button button-flat detailButton emby-button";
        const TRACK: &str = "detailPagePrimaryContainer padded-left padded-right > trackSelections focuscontainer-x > selectContainer trackSelectionFieldContainer > <select detailTrackSelect emby-select-withcolor emby-select";
        let is_button = spot == Spot::Buttons;
        let is_play = |piece: &Piece| matches!(piece.icon, Some((IconName::Play | IconName::BookOpen, _)));
        let row = pieces.iter().enumerate().map(|(n, piece)| {
            let is_selected = selected == Some(n);
            let line = if is_button {
                self.tv_button(piece, is_selected, BUTTON, if is_play(piece) { PLAY } else { OTHER })
            } else {
                let look = match (spot, piece.is_on) {
                    (Spot::Tracks, _) => TRACK,
                    (_, true) => OPEN_TAB,
                    _ => TAB,
                };
                let icon = piece.icon.as_ref().map(|(icon, _)| *icon);
                let chip = self.tv_chip(icon, &piece.name, look, piece.is_on, is_selected);
                chip.children(piece.mark.as_ref().map(|mark| {
                    let mark = match mark {
                        Mark::Played => Icon::new(IconName::Check).size(u(28.)).into_any_element(),
                        Mark::Count(count) => count.clone().into_any_element(),
                    };
                    div().opacity(0.6).child(mark)
                }))
            };
            line.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, _, window, cx| {
                    app.tv_select_piece(spot, n);
                    app.tv_press_piece(spot, n, window, cx);
                    cx.notify();
                }),
            )
        });
        div()
            .id("tv-line")
            .size_full()
            .p(u(SHADOW))
            .overflow_x_scroll()
            .track_scroll(self.tv_handle(spot))
            .flex()
            .gap(u(if is_button { 20. } else { 16. }))
            .children(row)
            .into_any_element()
    }

    pub(super) fn tv_button(&self, piece: &Piece, is_selected: bool, height: f32, look: &'static str) -> Div {
        let paint = &self.tv.paint;
        let is_round = piece.name.is_empty();
        // The buttons of the player are a little smaller.
        let (side, text) = if height < BUTTON { (28., 26.) } else { (34., 28.) };
        let line = div()
            .h(u(height))
            .flex_none()
            .rounded(u(height / 2.))
            .flex()
            .items_center()
            .justify_center()
            .map(|d| if is_round { d.w(u(height)) } else { d.px(u(side)) })
            .gap(u(18.))
            .text_size(u(text))
            .line_height(u(38.))
            .bg(paint.dim(0.14));
        let line = self.styles.look(line, look);
        let mut line = calm(line.rounded(u(height / 2.)), paint);
        // Themes can have the same color for the button and what is on it.
        let own = solid(line.style()).filter(|color| color.a > 0.5);
        let ground = if is_selected {
            paint.fill
        } else {
            own.unwrap_or(paint.paper)
        };
        let ink = if is_selected { paint.on_fill } else { paint.ink };
        let is_visible = (paint.accent.l - ground.l).abs() > 0.2;
        let accent = if is_visible { paint.accent.alpha(1.) } else { ink };
        let bar = piece.progress.map(|progress| {
            let bar = div().w(u(120.)).h(u(8.)).rounded(u(4.)).bg(ink.opacity(0.25));
            bar.child(div().h_full().w(relative(progress)).rounded(u(4.)).bg(accent))
        });
        let icon = piece.icon.as_ref().map(|(icon, size)| {
            if let Some(mark) = piece.download {
                return div().child(downloads::large(mark, u(58.)));
            }
            if let Some(seconds) = piece.seconds {
                return jump_icon(*icon, seconds, u(*size).0);
            }
            // Like the mark on a card.
            let (size, disc) = if piece.is_on {
                (size * 0.75, 48.)
            } else {
                (*size, *size)
            };
            div()
                .size(u(disc))
                .flex()
                .items_center()
                .justify_center()
                .when(piece.is_on, |d| {
                    let glyph = if accent.l > 0.6 { black() } else { white() };
                    d.rounded(u(disc / 2.)).bg(accent).text_color(glyph)
                })
                .child(
                    if piece.is_full {
                        Icon::default().data(songs::HEART)
                    } else {
                        Icon::new(*icon)
                    }
                    .size(u(size)),
                )
        });
        let shadow = BoxShadow {
            offset: point(px(0.), u(10.).to_pixels(px(16. * self.styles.scale))),
            blur_radius: u(36.).to_pixels(px(16. * self.styles.scale)),
            spread_radius: px(0.),
            color: black().opacity(0.6),
            inset: false,
        };
        // Bold text would push the buttons after it to the side.
        button(line, paint, is_selected)
            .font_weight(FontWeight::MEDIUM)
            .when(is_selected, |d| d.shadow(vec![shadow]))
            .children(icon)
            .children((!is_round).then(|| div().max_w(u(480.)).truncate().child(piece.name.clone())))
            .children(bar)
            .children((!piece.note.is_empty()).then(|| {
                let note = div().font_weight(FontWeight::NORMAL);
                note.child(piece.note.clone())
            }))
    }

    /// The plot of the selected episode, below the row of its season.
    pub(super) fn tv_episode_plot(&self, episode: Option<&Item>, y: f32, cx: &mut Context<Self>) -> Option<Div> {
        const LINES: f32 = 84.;
        let (screen, bottom) = self.tv.screen;
        let text = plot(episode?);
        if text.is_empty() || y + LINES > bottom {
            return None;
        }
        let width = f32::min(1300., screen - 2. * RIGHT);
        let part = self.tv_part(("plot", 0), key(&text), (width, LINES), cx, || {
            move |app, _, _| {
                let line = div()
                    .size_full()
                    .text_size(u(28.))
                    .line_height(u(LINES / 2.))
                    .text_color(app.tv.paint.dim(0.8))
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(text.clone());
                line.into_any_element()
            }
        });
        Some(div().absolute().left(u(RIGHT)).top(u(y)).child(part))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BUTTON, LINE, ORDER, PLOT_LINE, Press, SIMILAR, Words, first_press, has_form, has_mark, has_place, next_in,
        play_label, space, unwatched,
    };
    use jfc_core::api::Item;
    use serde_json::json;

    fn episodes(states: &[(bool, i64)]) -> Vec<Item> {
        let episode = |(n, (played, position)): (usize, &(bool, i64))| {
            let data = json!({"Played": played, "PlaybackPositionTicks": position});
            serde_json::from_value(json!({"Id": n.to_string(), "Type": "Episode", "UserData": data})).unwrap()
        };
        states.iter().enumerate().map(episode).collect()
    }

    #[test]
    fn the_selection_never_starts_on_a_mark() {
        use Press::*;
        let first = |presses: &[Press]| presses[first_press(presses)];
        assert_eq!(first(&[Watched, Favorite, More]), More);
        assert_eq!(first(&[Favorite, More]), More);
        assert_eq!(first(&[Trailer, Watched, Favorite, More]), Trailer);
        assert_eq!(first_press(&[]), 0);
    }

    #[test]
    fn a_late_row_pushes_no_other_one_down() {
        let shown = |has_top| ORDER.map(|name| has_place(name, has_top));
        // The seasons are missing, and then only what comes after the cast.
        assert_eq!(shown(false), [true, false, true, true, false]);
        assert_eq!(shown(true), [true, true, true, true, false]);
        assert!(ORDER.ends_with(&[SIMILAR]));
    }

    #[test]
    fn a_season_goes_on_where_the_user_stopped() {
        let next = |states: &[(bool, i64)]| next_in(&episodes(states)).map(|episode| episode.id.clone());
        let (seen, new, started) = ((true, 0), (false, 0), (false, 5));
        assert_eq!(next(&[new, new, new]).unwrap(), "0");
        assert_eq!(next(&[seen, seen, new]).unwrap(), "2");
        assert_eq!(next(&[new, seen, new]).unwrap(), "2");
        assert_eq!(next(&[seen, started, new]).unwrap(), "1");
        assert_eq!(next(&[new, seen]).unwrap(), "0");
        assert_eq!(next(&[seen, seen]), None);
        assert_eq!(next(&[]), None);
        let mut missing = episodes(&[seen, new, new]);
        missing[1].location_type = Some("Virtual".into());
        assert_eq!(next_in(&missing).unwrap().id, "2");
    }

    #[test]
    fn a_button_says_what_it_plays() {
        let title = |number: Option<i32>, position: i64, played: bool| {
            let data = json!({"Played": played, "PlaybackPositionTicks": position});
            let title = json!({"ParentIndexNumber": number.map(|_| 2), "IndexNumber": number, "UserData": data});
            serde_json::from_value::<Item>(title).unwrap()
        };
        let show = title(None, 0, false);
        assert_eq!(play_label(&show, Some(&title(Some(4), 5, false))), "Resume S2 E4");
        assert_eq!(play_label(&show, Some(&title(Some(1), 0, false))), "Play S2 E1");
        // A show that is watched to its end, and one that is still on its way.
        assert_eq!(play_label(&show, None), "Play");
        assert_eq!(play_label(&title(None, 5, false), None), "Resume");
        assert_eq!(play_label(&title(None, 5, true), None), "Play");
    }

    #[test]
    fn a_show_says_how_many_episodes_are_left() {
        let show = |data| serde_json::from_value::<Item>(json!({"Type": "Series", "UserData": data})).unwrap();
        assert_eq!(
            unwatched(&show(json!({"UnplayedItemCount": 12}))).unwrap(),
            "12 unwatched"
        );
        assert_eq!(unwatched(&show(json!({"UnplayedItemCount": 0, "Played": true}))), None);
        assert_eq!(unwatched(&show(json!({}))), None);
    }

    #[test]
    fn an_album_or_a_playlist_with_songs_cannot_be_watched() {
        let has = |kind: &str, media: &str| {
            has_mark(&serde_json::from_value(json!({"Type": kind, "MediaType": media})).unwrap())
        };
        assert!(has("Playlist", "Video") && has("Movie", "Video") && has("Series", "Unknown") && has("Audio", "Audio"));
        assert!(!has("Playlist", "Audio") && !has("MusicAlbum", "Unknown") && !has("Person", "Unknown"));
    }

    #[test]
    fn a_logo_ends_where_the_name_would_end() {
        let words = |name: &str| Words {
            name: name.into(),
            ..Default::default()
        };
        for (screen, is_show) in [((2260., 1271.), false), ((1920., 1080.), true), ((1130., 636.), false)] {
            for name in ["Harbor Street", &"Long name ".repeat(9)] {
                let words = words(name);
                let space = space(screen, &words, is_show, 2);
                // From the top of the page to the end of the name.
                let end = |logo: (f32, f32, f32)| space.top - logo.2 + logo.1;
                let (high, wide) = (space.logo(&words, 400., 400.), space.logo(&words, 1600., 100.));
                assert!((end(high) - end(wide)).abs() < 0.1, "{screen:?} {name}");
                assert!(space.top - high.2 >= 39.9 && high.0 == high.1, "{screen:?} {high:?}");
                assert!(
                    wide.0 <= space.width && (wide.0 / wide.1 - 16.).abs() < 0.01,
                    "{wide:?}"
                );
            }
        }
    }

    #[test]
    fn the_first_screen_has_the_buttons_and_the_first_row() {
        let words = |name: &str, plot: usize| Words {
            name: name.into(),
            plot: "x".repeat(plot),
            ..Default::default()
        };
        // The sizes of a TV and of one with a larger interface.
        let (tv, large) = ((2260., 1271.), (1920., 1080.));
        let film = |screen, words: &Words| space(screen, words, false, 2).height.round();
        assert_eq!(film(large, &words("The Quiet Lighthouse", 171)), 520.);
        assert_eq!(space(large, &words("Harbor Street", 121), true, 2).height.round(), 400.);
        // Without a plot the buttons follow the facts.
        assert_eq!(film(tv, &words("The Quiet Lighthouse", 0)), 368.);

        let mut long = words(&"Long name ".repeat(9), 3000);
        long.second = "The same in another language".into();
        for (screen, is_show) in [(tv, false), (tv, true), (large, false), (large, true)] {
            let space = space(screen, &long, is_show, 2);
            assert!(
                space.plot(&long) + 2. * PLOT_LINE <= space.height,
                "{screen:?} {is_show}"
            );
            let rows = space.height + LINE[usize::from(is_show)] + BUTTON;
            assert!(rows + 180. < screen.1, "{screen:?} {is_show}");
        }
    }

    #[test]
    fn photos_and_channels_keep_their_page() {
        let has = |kind: &str| has_form(&serde_json::from_value(json!({"Type": kind})).unwrap());
        for kind in [
            "Movie",
            "Series",
            "Season",
            "Episode",
            "Person",
            "BoxSet",
            "Playlist",
            "Video",
            "MusicAlbum",
            "MusicArtist",
            "Audio",
            "AudioBook",
            "Book",
            "PhotoAlbum",
        ] {
            assert!(has(kind), "{kind}");
        }
        for kind in ["Photo", "Program", "TvChannel"] {
            assert!(!has(kind), "{kind}");
            // So a command with their id opens something else.
            assert!(crate::has_other_place(kind, true), "{kind}");
        }
    }
}
