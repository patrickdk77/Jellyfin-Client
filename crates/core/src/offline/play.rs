//! What the player and the pages need of a title while nobody asks the server.

use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use url::Url;

use super::{Account, End, Offline, Shared, State, Title};
use crate::api::{
    self, Client, Error, Item, ItemsQuery, MediaSource, MediaStream, PlaybackReport, TICKS_PER_SECOND, User, UserData,
};

/// How many titles the server is asked for at once.
const AT_ONCE: usize = 100;

impl Title {
    /// The version that is in the file. A conversion has one sound track, and all its subtitles are files.
    pub fn version(&self) -> MediaSource {
        let mut source = MediaSource {
            supports_direct_play: true,
            transcoding_url: None,
            ..self.source.clone()
        };
        if self.quality.is_none() {
            return source;
        }
        let sound = source.media_streams.iter().find(|stream| stream.kind == "Audio");
        let audio = self.audio.or(source.default_audio_stream_index);
        let audio = audio.or(sound.map(|stream| stream.index));
        let has_file = |index| self.subtitles.iter().any(|file| file.index == index);
        source.media_streams.retain(|stream| match stream.kind.as_str() {
            "Audio" => Some(stream.index) == audio,
            "Subtitle" => has_file(stream.index),
            _ => true,
        });
        for stream in &mut source.media_streams {
            match stream.kind.as_str() {
                // Size and colors are those that the server has chosen.
                "Video" => {
                    *stream = MediaStream {
                        index: stream.index,
                        kind: "Video".to_owned(),
                        codec: "h264".to_owned(),
                        ..Default::default()
                    }
                }
                "Audio" => stream.is_external = false,
                "Subtitle" => stream.is_external = true,
                _ => {}
            }
        }
        source.container = "ts".to_owned();
        source.default_audio_stream_index = audio;
        source.default_subtitle_stream_index = source.default_subtitle_stream_index.filter(|index| has_file(*index));
        source
    }

    /// The title as the server would give it if it had only what is here.
    pub fn as_item(&self) -> Item {
        let mut item = self.item.clone();
        let seek = self.seek.iter().map(|info| (info.width.to_string(), info.clone()));
        item.trickplay = [(self.source.id.clone(), seek.collect())].into();
        item.media_sources = vec![self.version()];
        let position = item.resume_position();
        let length = item.duration().filter(|length| *length > 0. && position > 0.);
        item.user_data.played_percentage = length.map(|length| position / length * 100.);
        item
    }
}

impl Offline {
    /// The episodes of a show that are here, in the order of the server. The specials come first.
    pub fn episodes(&self, series: &str) -> Vec<Item> {
        let titles = self.titles().into_iter().filter(|title| title.state == State::Done);
        let is_from = |item: &Item| item.kind == "Episode" && item.series_id.as_deref() == Some(series);
        let mut episodes: Vec<_> = titles
            .filter(|title| is_from(&title.item))
            .map(|title| title.as_item())
            .collect();
        episodes.sort_by_key(|item| (item.parent_index_number, item.index_number));
        episodes
    }

    /// How much of a title is here, in percent.
    pub fn part_here(&self, title: &Title) -> f64 {
        let dir = self.shared.dir.join(&title.item.id);
        let part = std::fs::metadata(dir.join(super::part_name(&title.file)));
        let here = part.map_or(0, |part| part.len()) as f64;
        let all = title.expected_size().filter(|size| *size > 0);
        all.map_or(0., |all| (here / all as f64 * 100.).min(100.))
    }

    /// The title that plays, which `refill` leaves alone.
    pub fn set_playing(&self, id: Option<&str>) {
        self.shared.lock().playing = id.map(str::to_owned);
    }

    /// Since when the server does not know what was watched here.
    pub fn waits_since(&self) -> Option<Timestamp> {
        self.shared.lock().marks.values().filter_map(|mark| mark.at).min()
    }

    /// Waits until nobody else holds the downloads, like a video that sends its last position.
    pub fn wait_alone(&self, most: Duration) {
        let end = Instant::now() + most;
        while Arc::strong_count(&self._end) > 1 && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// A show, a season or an album with the marks that wait for the server.
    pub fn with_marks(&self, item: &Item) -> Item {
        let mut item = item.clone();
        if let Some(mark) = self.shared.lock().marks.get(&item.id) {
            mark.show(&mut item.user_data);
        }
        item
    }

    /// Whether there is something to watch without the server.
    pub fn has_titles(&self) -> bool {
        let inner = self.shared.lock();
        inner.titles.values().any(|title| title.state == State::Done)
    }

    /// Whether the app has to go on with what is here after this error, because the server of the titles is not there. The
    /// server can be asked for that, so it takes a while.
    pub fn has_lost(&self, client: &Client, error: &Error) -> bool {
        self.has_titles() && client.has_lost(error, &self.shared.server)
    }

    /// Brings these titles and their server together, and says who is signed in there. What was watched here goes first. It
    /// fails only if the server is not there or does not know the session any more. A mark that the server refuses and a
    /// disk that takes nothing do not count.
    pub fn meet(&self, client: &Client) -> api::Result<User> {
        let user = client.me_at(&self.shared.server)?;
        for result in [self.send_marks(client).map(drop), self.ask_marks(client)] {
            match result {
                Err(error) if error.is_away() || error == Error::Unauthorized => return Err(error),
                _ => {}
            }
        }
        // Without its folder nothing may come up in its place.
        if self.shared.dir.is_dir() {
            let rules = client.resume_rules().unwrap_or(self.account().rules);
            let _ = self.remember(Account {
                user: user.clone(),
                rules,
            });
        }
        Ok(user)
    }

    pub fn watch(&self) -> Watch {
        Watch(Arc::downgrade(&self.shared), Arc::downgrade(&self._end))
    }

    /// Ends the queue. Others can still hold it, like a video that sends its last position.
    pub fn close(self) -> Closing {
        self.connect(None);
        Closing(Arc::downgrade(&self.shared))
    }

    /// The file for a picture of the server, or for a sheet of pictures of the seek bar.
    fn picture(&self, url: &Url) -> Option<PathBuf> {
        let parts: Vec<_> = url.path_segments()?.collect();
        let at = parts.iter().position(|part| matches!(*part, "Items" | "Videos"))?;
        match parts[at..] {
            ["Items", id, "Images", kind] => self.file(id, kind),
            ["Items", id, "Images", kind, index] => self.file(id, &format!("{kind}{index}")),
            ["Videos", id, "Trickplay", width, sheet] => {
                let seek = self.title(id)?.seek.clone()?;
                let file = || self.file(id, &format!("seek-{sheet}"));
                (seek.width.to_string() == width).then(file).flatten()
            }
            _ => None,
        }
    }

    /// Lets a client take the pictures from here while the server does not answer.
    pub fn show_pictures(&self, client: &Client) {
        let (shared, end) = (Arc::downgrade(&self.shared), Arc::downgrade(&self._end));
        client.set_disk(Box::new(move |url| {
            let (shared, _end) = (shared.upgrade()?, end.upgrade()?);
            Self { shared, _end }.picture(url)
        }));
    }

    /// Asks the server what was watched and marked on other devices.
    pub fn ask_marks(&self, client: &Client) -> api::Result<()> {
        let titles = self.titles();
        let ids = titles.iter().map(|title| title.item.id.clone());
        let ids: Vec<_> = ids
            .chain(self.parents().iter().map(|parent| parent.item.id.clone()))
            .collect();
        for ids in ids.chunks(AT_ONCE) {
            let query = ItemsQuery {
                ids: ids.to_vec(),
                ..Default::default()
            };
            let marks = client.items(&query)?.items.into_iter().map(|item| UserData {
                item_id: item.id.clone(),
                ..item.user_data.clone()
            });
            self.heard(&marks.collect::<Vec<_>>());
        }
        Ok(())
    }

    /// Keeps where a title is that plays from here, and tells the server. The note goes when the server has it, so what
    /// is watched while the server is away is not lost, also if the app ends.
    pub(crate) fn follow(&self, client: &Client, item: &Item, step: Step, report: &PlaybackReport) {
        let seconds = report.position_ticks as f64 / TICKS_PER_SECOND;
        // The one from the disk has its length for sure.
        let title = self.title(&item.id);
        let item = title.as_ref().map_or(item, |title| &title.item);
        let waiting = |id: &str| self.shared.lock().marks.get(id).cloned();
        if matches!(step, Step::Start) {
            // An older mark has its own time.
            let is_sent = waiting(&item.id).is_none() || self.send_marks(client).is_ok();
            let _ = self.started(item);
            if !is_sent || client.report_start(report).is_err() {
                return;
            }
        } else {
            if !report.failed {
                let _ = self.watched_to(item, seconds);
            }
            let has_missed = waiting(&item.id).is_some_and(|mark| mark.plays > 0);
            if has_missed && self.send_marks(client).is_err() {
                return;
            }
            let answer = match step {
                Step::End => client.report_stopped(report),
                _ => client.report_progress(report),
            };
            if answer.is_err() {
                return;
            }
        }
        if let (Some(mark), Some(title)) = (waiting(&item.id), self.title(&item.id)) {
            let _ = self.shared.settled(&item.id, &mark, Some(title.item.user_data.clone()));
        }
    }
}

/// Follows the downloads without holding them.
#[derive(Clone)]
pub struct Watch(Weak<Shared>, Weak<End>);

impl Watch {
    /// None when they are closed.
    pub fn store(&self) -> Option<Offline> {
        Some(Offline {
            shared: self.0.upgrade()?,
            _end: self.1.upgrade()?,
        })
    }
}

/// Downloads that close. The same account must not open them before that is done, or it would be a second window. Their
/// thread is the last one that holds them.
pub struct Closing(Weak<Shared>);

impl Closing {
    pub fn wait(&self, most: Duration) {
        let end = Instant::now() + most;
        while self.0.strong_count() > 0 && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
    }
}

/// What has happened to a title that plays.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Step {
    Start,
    Position,
    End,
}
