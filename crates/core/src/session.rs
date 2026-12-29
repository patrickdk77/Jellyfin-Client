use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use arc_swap::ArcSwapOption;
use flume::{Receiver, Selector, Sender};
use jfc_text::{t, texts};

use crate::api::{
    self, Client, ExternalSubtitle, Item, MediaSource, MediaStream, PlayMethod, PlaybackReport, PlaybackRequest, Relay,
    Speed, TICKS_PER_SECOND,
};
use crate::automatic::{self, Start};
use crate::mpv::{Event, Load, Player, State, SubtitleFile, TrackChoice};
use crate::offline::{Media, Offline, Step, Title, Watch};
use crate::quality::{self, Quality, same_version};
use crate::queue::{Entry, Queue, Repeat};
use crate::skip::{self, Segment, SkipMode};
use crate::store::{Normalization, Playback, Store, SubtitleMode};

const REPORT_INTERVAL: Duration = Duration::from_secs(10);
/// How many seconds before its end the next song is made ready.
const PREPARE_NEXT: f64 = 20.;
const VOLUME_REPORT_DELAY: Duration = Duration::from_millis(300);
/// How long the start of a video waits at most until "Automatic" knows the connection and the account.
const START_LIMIT: Duration = Duration::from_secs(1);
/// How long a test may take while the video stands still. Its data waits behind what the video has already asked for.
const STILL_LIMIT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 3 });
pub const NO_SUBTITLE: i32 = -1;

pub const LANGUAGES: &[(&str, &[&str])] = &[
    (texts!("Arabic"), &["ar", "ara"]),
    (texts!("Chinese"), &["zh", "chi", "zho"]),
    (texts!("Czech"), &["cs", "cze", "ces"]),
    (texts!("Danish"), &["da", "dan"]),
    (texts!("Dutch"), &["nl", "dut", "nld"]),
    (texts!("English"), &["en", "eng"]),
    (texts!("Finnish"), &["fi", "fin"]),
    (texts!("French"), &["fr", "fre", "fra"]),
    (texts!("German"), &["de", "ger", "deu"]),
    (texts!("Greek"), &["el", "gre", "ell"]),
    (texts!("Hebrew"), &["he", "heb"]),
    (texts!("Hindi"), &["hi", "hin"]),
    (texts!("Hungarian"), &["hu", "hun"]),
    (texts!("Icelandic"), &["is", "ice", "isl"]),
    (texts!("Indonesian"), &["id", "ind"]),
    (texts!("Italian"), &["it", "ita"]),
    (texts!("Japanese"), &["ja", "jpn"]),
    (texts!("Korean"), &["ko", "kor"]),
    (texts!("Malay"), &["ms", "may", "msa"]),
    (texts!("Norwegian"), &["no", "nor", "nb", "nob"]),
    (texts!("Persian"), &["fa", "per", "fas"]),
    (texts!("Polish"), &["pl", "pol"]),
    (texts!("Portuguese"), &["pt", "por"]),
    (texts!("Romanian"), &["ro", "rum", "ron"]),
    (texts!("Russian"), &["ru", "rus"]),
    (texts!("Slovak"), &["sk", "slo", "slk"]),
    (texts!("Spanish"), &["es", "spa"]),
    (texts!("Swedish"), &["sv", "swe"]),
    (texts!("Thai"), &["th", "tha"]),
    (texts!("Turkish"), &["tr", "tur"]),
    (texts!("Ukrainian"), &["uk", "ukr"]),
    (texts!("Vietnamese"), &["vi", "vie"]),
];

pub trait Backend: Send + Sync {
    fn load(&self, load: Load) -> u64;
    fn load_next(&self, load: Load) -> u64;
    fn forget_next(&self);
    fn stop(&self);
    fn state(&self) -> Arc<State>;
    fn events(&self) -> Receiver<Event>;
    fn select_audio(&self, track: TrackChoice);
    fn select_subtitle(&self, track: TrackChoice);
    fn select_second_subtitle(&self, track: TrackChoice);
    fn set_segments(&self, segments: Vec<Segment>);
}

impl Backend for Player {
    fn load(&self, load: Load) -> u64 {
        self.load(load)
    }

    fn load_next(&self, load: Load) -> u64 {
        self.load_next(load)
    }

    fn forget_next(&self) {
        self.forget_next();
    }

    fn stop(&self) {
        self.stop();
    }

    fn state(&self) -> Arc<State> {
        self.state()
    }

    fn events(&self) -> Receiver<Event> {
        self.events()
    }

    fn select_audio(&self, track: TrackChoice) {
        self.select_audio(track);
    }

    fn select_subtitle(&self, track: TrackChoice) {
        self.select_subtitle(track);
    }

    fn select_second_subtitle(&self, track: TrackChoice) {
        self.select_second_subtitle(track);
    }

    fn set_segments(&self, segments: Vec<Segment>) {
        self.set_segments(segments);
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayOptions {
    pub sync_entry: Option<String>,
    pub start: f64,
    pub paused: bool,
    pub media_source_id: Option<String>,
    pub audio_stream_index: Option<i32>,
    pub subtitle_stream_index: Option<i32>,
}

#[derive(Clone, Debug)]
pub struct NowPlaying {
    pub sync_entry: Option<String>,
    pub entry_id: u64,
    pub item: Item,
    pub source: MediaSource,
    pub quality: Option<Quality>,
    /// Whether the app has chosen `quality`.
    pub is_automatic: bool,
    pub method: PlayMethod,
    pub play_session_id: String,
    pub audio_stream_index: Option<i32>,
    pub subtitle_stream_index: i32,
    pub second_subtitle_index: i32,
    pub external_subtitles: Vec<ExternalSubtitle>,
    pub fell_back: bool,
    /// It plays from a file of the downloads.
    pub is_on_disk: bool,
}

#[derive(Default)]
pub struct LastPlayed {
    now: ArcSwapOption<NowPlaying>,
    subtitles_off: ArcSwapOption<String>,
    second_subtitle: ArcSwapOption<NowPlaying>,
    /// The TV channel of now and the one before.
    channels: Mutex<[Option<Item>; 2]>,
}

impl LastPlayed {
    fn same_series(&self, item: &Item) -> Option<Arc<NowPlaying>> {
        let last = self.now.load_full()?;
        (item.series_id.is_some() && item.series_id == last.item.series_id).then_some(last)
    }

    pub fn version(&self, item: &Item) -> Option<String> {
        let last = self.same_series(item).filter(|_| item.media_sources.len() > 1)?;
        same_version(&last.source, &item.media_sources).map(|at| item.media_sources[at].id.clone())
    }

    /// The audio and the subtitle track that play, where the user has not chosen one.
    pub fn tracks(
        &self,
        item: &Item,
        source: &MediaSource,
        playback: &Playback,
        audio: Option<i32>,
        subtitle: Option<i32>,
    ) -> (Option<i32>, i32) {
        let last = self.same_series(item);
        let last = last.as_deref();
        let same_audio = || same_track(&last?.source, source, "Audio", last?.audio_stream_index);
        let same_subtitle = || self.subtitle(last?, source);
        choose_tracks(
            source,
            playback,
            audio.or_else(|| same_audio().filter(|_| playback.remember_audio)),
            subtitle.or_else(|| same_subtitle().filter(|_| playback.remember_subtitles)),
        )
    }

    fn keep(&self, now: &Arc<NowPlaying>) {
        if now.item.series_id.is_some() {
            self.now.store(Some(now.clone()));
        }
        let mut channels = self.channels.lock().unwrap_or_else(PoisonError::into_inner);
        if now.item.kind == "TvChannel" && channels[0].as_ref().is_none_or(|channel| channel.id != now.item.id) {
            channels.swap(0, 1);
            channels[0] = Some(now.item.clone());
        }
    }

    fn chose_subtitle(&self, item: &Item, index: i32) {
        if let Some(series) = &item.series_id {
            let off = (index == NO_SUBTITLE).then(|| Arc::new(series.clone()));
            self.subtitles_off.store(off);
        }
    }

    fn second_subtitle(&self, now: &NowPlaying, remember: bool) -> i32 {
        let same = |last: &Arc<NowPlaying>| {
            let series = &now.item.series_id;
            last.item.id == now.item.id || remember && series.is_some() && *series == last.item.series_id
        };
        let last = self.second_subtitle.load_full().filter(same);
        last.and_then(|last| same_track(&last.source, &now.source, "Subtitle", Some(last.second_subtitle_index)))
            .filter(|index| now.second_subtitles().any(|s| s.index == *index))
            .unwrap_or(NO_SUBTITLE)
    }

    fn subtitle(&self, last: &NowPlaying, source: &MediaSource) -> Option<i32> {
        let index = last.subtitle_stream_index;
        if index == NO_SUBTITLE {
            let off = self.subtitles_off.load_full();
            return (off.as_deref() == last.item.series_id.as_ref()).then_some(NO_SUBTITLE);
        }
        let forced = |source: &MediaSource, index| source.media_streams.iter().any(|s| s.index == index && s.is_forced);
        same_track(&last.source, source, "Subtitle", Some(index))
            .filter(|found| forced(source, *found) == forced(&last.source, index))
    }
}

impl NowPlaying {
    /// The player can show text subtitles in a second place, if they reach it as a track of their own.
    pub fn second_subtitles(&self) -> impl Iterator<Item = &MediaStream> {
        let streams = self.source.media_streams.iter().filter(|s| s.kind == "Subtitle");
        streams.filter(|s| {
            s.is_text_subtitle_stream && s.index != self.subtitle_stream_index && self.has_subtitle(s.index)
        })
    }

    /// Whether mpv gets this subtitle. The server draws the others into the video.
    pub fn has_subtitle(&self, index: i32) -> bool {
        self.source.is_direct() || self.external_subtitles.iter().any(|file| file.index == index)
    }
}

#[derive(Clone, Debug)]
pub enum SessionEvent {
    Loading(Item),
    Playing(Arc<NowPlaying>),
    QueueChanged,
    Failed { item: Item, message: String },
    Notice(String),
    Stopped,
}

enum Command {
    Play {
        items: Vec<Item>,
        index: usize,
        options: PlayOptions,
    },
    Extend {
        after: String,
        items: Vec<Item>,
    },
    PlayCurrent,
    CheckNext,
    Next,
    Previous,
    Stop,
    Restart,
    Audio(i32),
    Subtitle(i32),
    SecondSubtitle(i32),
    Version(String),
    Quality(Option<Quality>),
    AutomaticQuality,
    LeaveGroup,
    PluginSegments {
        plugin: String,
        item_id: String,
        segments: Vec<Segment>,
    },
    Shutdown(Sender<()>),
}

enum Extra {
    Segments {
        id: u64,
        segments: Vec<Segment>,
    },
    /// The episodes before and after the one that plays.
    Neighbors {
        id: u64,
        previous: Option<Box<Item>>,
        next: Option<Box<Item>>,
    },
}

enum Message {
    Command(Command),
    Event(Event),
    Extra(Extra),
    Closed,
}

enum Report {
    Start(PlaybackReport),
    Progress(PlaybackReport),
    Stopped(PlaybackReport),
    /// About a title that plays from the disk.
    OnDisk(Offline, Step, Box<Item>, PlaybackReport),
    StopTranscode(String),
    CloseLiveStream(String),
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    now: ArcSwapOption<NowPlaying>,
    only_original: AtomicBool,
    stop_after_current: AtomicBool,
    listeners: Mutex<Vec<Sender<SessionEvent>>>,
    downloads: Mutex<Option<Watch>>,
}

impl Shared {
    fn queue<T>(&self, change: impl FnOnce(&mut Queue) -> T) -> T {
        change(&mut self.queue.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn emit(&self, event: &SessionEvent) {
        let mut listeners = self.listeners.lock().unwrap_or_else(PoisonError::into_inner);
        listeners.retain(|listener| listener.send(event.clone()).is_ok());
    }

    fn downloads(&self) -> Option<Offline> {
        let downloads = self.downloads.lock().unwrap_or_else(PoisonError::into_inner);
        downloads.as_ref()?.store()
    }
}

#[derive(Clone)]
pub struct PlaybackSession {
    shared: Arc<Shared>,
    commands: Sender<Command>,
    last: Arc<LastPlayed>,
}

impl PlaybackSession {
    pub fn new(client: Client, store: Store, backend: Arc<dyn Backend>, last: Arc<LastPlayed>) -> Self {
        let shared = Arc::<Shared>::default();
        let (commands, received) = flume::unbounded();
        let (reports, outgoing) = flume::unbounded();
        // A stream can go on while the app takes the server for away.
        let (reporting, on_disk) = (client.probe(), client.clone());
        let reporter = thread::spawn(move || {
            while let Ok(report) = outgoing.recv() {
                let _ = match report {
                    Report::OnDisk(_, Step::Position, ..) if !outgoing.is_empty() => Ok(()),
                    Report::OnDisk(offline, step, item, report) => {
                        offline.follow(&on_disk, &item, step, &report);
                        Ok(())
                    }
                    Report::Start(report) => reporting.report_start(&report),
                    Report::Progress(_) if !outgoing.is_empty() => Ok(()),
                    Report::Progress(report) => reporting.report_progress(&report),
                    Report::Stopped(report) => reporting.report_stopped(&report),
                    Report::StopTranscode(id) => reporting.stop_transcode(&id),
                    Report::CloseLiveStream(id) => reporting.close_live_stream(&id),
                };
            }
        });
        let (account, answer) = (client.clone(), shared.clone());
        let (asking, asked) = flume::bounded(0);
        thread::spawn(move || {
            if let Ok(user) = account.me() {
                let allowed = user.policy.enable_video_playback_transcoding;
                answer.only_original.store(!allowed, Ordering::Relaxed);
            }
            drop(asking);
        });
        let worker = Worker {
            events: backend.events(),
            relay: client.probe().open_relay().ok(),
            client,
            from_server: None,
            broken: None,
            store,
            backend,
            shared: shared.clone(),
            commands: received,
            extras: flume::unbounded(),
            reports,
            current: None,
            last: last.clone(),
            quality: Wanted::default(),
            watch: automatic::Watch::default(),
            account: asked,
            picked: BTreeMap::new(),
            intros: HashSet::new(),
            second_shown: false,
            next: None,
            next_report: Instant::now(),
        };
        thread::spawn(move || worker.run(reporter));
        Self { shared, commands, last }
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    pub fn events(&self) -> Receiver<SessionEvent> {
        let (sender, receiver) = flume::unbounded();
        self.shared
            .listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(sender);
        receiver
    }

    /// What is in these downloads plays from there. Only a title that does holds them, so they can close at any time.
    pub fn use_downloads(&self, downloads: Option<Watch>) {
        let known = &self.shared.downloads;
        *known.lock().unwrap_or_else(PoisonError::into_inner) = downloads;
    }

    pub fn now_playing(&self) -> Option<Arc<NowPlaying>> {
        self.shared.now.load_full()
    }

    /// The TV channel before the one that plays.
    pub fn last_channel(&self) -> Option<Item> {
        let playing = self.now_playing()?;
        let channels = self.last.channels.lock().unwrap_or_else(PoisonError::into_inner);
        channels[1].clone().filter(|_| playing.item.kind == "TvChannel")
    }

    pub fn queue(&self) -> Queue {
        self.shared.queue(|queue| queue.clone())
    }

    pub fn up_next(&self) -> Option<Item> {
        self.shared.queue(|queue| {
            queue
                .peek_next()
                .filter(|_| queue.repeat != Repeat::One)
                .map(|entry| entry.item.clone())
        })
    }

    pub fn edit_queue(&self, change: impl FnOnce(&mut Queue)) {
        let moved = self.shared.queue(|queue| {
            let before = queue.current().map(|entry| entry.id);
            change(queue);
            before != queue.current().map(|entry| entry.id)
        });
        self.shared.emit(&SessionEvent::QueueChanged);
        self.send(if moved {
            Command::PlayCurrent
        } else {
            Command::CheckNext
        });
    }

    pub fn play(&self, items: Vec<Item>, index: usize, options: PlayOptions) {
        self.send(Command::Play { items, index, options });
    }

    /// Adds what comes after the last item of the queue. Nothing happens if another list plays by now, because the last
    /// item is another one than `after` then.
    pub fn extend(&self, after: String, items: Vec<Item>) {
        self.send(Command::Extend { after, items });
    }

    pub fn next(&self) {
        self.send(Command::Next);
    }

    pub fn previous(&self) {
        self.send(Command::Previous);
    }

    pub fn stop(&self) {
        self.send(Command::Stop);
    }

    pub fn restart(&self) {
        self.send(Command::Restart);
    }

    pub fn select_audio(&self, stream_index: i32) {
        self.send(Command::Audio(stream_index));
    }

    pub fn select_subtitle(&self, stream_index: i32) {
        self.send(Command::Subtitle(stream_index));
    }

    pub fn select_second_subtitle(&self, stream_index: i32) {
        self.send(Command::SecondSubtitle(stream_index));
    }

    pub fn select_version(&self, media_source_id: String) {
        self.send(Command::Version(media_source_id));
    }

    pub fn select_quality(&self, quality: Option<Quality>) {
        self.send(Command::Quality(quality));
    }

    /// Lets the connection decide. That is on until the user chooses, unless the settings have a limit.
    pub fn select_automatic_quality(&self) {
        self.send(Command::AutomaticQuality);
    }

    /// What plays goes on without the SyncPlay group.
    pub fn leave_group(&self) {
        self.send(Command::LeaveGroup);
    }

    pub fn stop_after_current(&self, stop: bool) {
        self.shared.stop_after_current.store(stop, Ordering::Relaxed);
        self.send(Command::CheckNext);
    }

    pub fn may_convert(&self) -> bool {
        !self.shared.only_original.load(Ordering::Relaxed)
    }

    /// The speeds that the user can choose for what plays, up to the `limit` in the settings.
    pub fn qualities(&self, limit: Option<u64>) -> Vec<Quality> {
        let now = self.now_playing();
        now.filter(|_| self.may_convert())
            .map(|now| quality::steps(&now.source, limit, now.quality))
            .unwrap_or_default()
    }

    pub fn set_plugin_segments(&self, plugin: &str, item_id: &str, segments: Vec<Segment>) {
        self.send(Command::PluginSegments {
            plugin: plugin.to_owned(),
            item_id: item_id.to_owned(),
            segments,
        });
    }

    pub fn shutdown(&self, timeout: Duration) -> bool {
        let (done, finished) = flume::bounded(1);
        self.send(Command::Shutdown(done));
        finished.recv_timeout(timeout).is_ok()
    }

    pub fn shutdown_in_background(self, timeout: Duration) -> Receiver<()> {
        let (done, finished) = flume::bounded(0);
        thread::spawn(move || {
            self.shutdown(timeout);
            drop(done);
        });
        finished
    }
}

struct Current {
    id: u64,
    now: Arc<NowPlaying>,
    direct: bool,
    started: bool,
    position: f64,
    server_segments: Vec<Segment>,
    plugin_segments: BTreeMap<String, Vec<Segment>>,
    before_switch: Option<Choice>,
    /// The downloads, if it plays from there.
    offline: Option<Offline>,
}

impl Current {
    fn entry(&self) -> Entry {
        Entry {
            id: self.now.entry_id,
            item: self.now.item.clone(),
        }
    }
}

/// The song that mpv plays after the one of now.
struct Next {
    after: u64,
    /// Nothing if the server did not give it. It gets asked again at the end of the song.
    loaded: Option<(u64, NowPlaying)>,
}

/// What the user has chosen in the list of speeds, and the speed that is on.
#[derive(Clone, Copy, Default)]
struct Wanted {
    is_automatic: Option<bool>,
    step: Option<Quality>,
}

struct Choice {
    options: PlayOptions,
    quality: Wanted,
    forced: bool,
    from_server: Option<String>,
}

struct Worker {
    client: Client,
    /// The title that the user wants from the server in another version or quality than the one on the disk.
    from_server: Option<String>,
    /// The title whose file on the disk does not play.
    broken: Option<String>,
    relay: Option<Relay>,
    store: Store,
    backend: Arc<dyn Backend>,
    shared: Arc<Shared>,
    commands: Receiver<Command>,
    events: Receiver<Event>,
    extras: (Sender<Extra>, Receiver<Extra>),
    reports: Sender<Report>,
    current: Option<Current>,
    last: Arc<LastPlayed>,
    quality: Wanted,
    watch: automatic::Watch,
    /// Ends when the server has said whether the account may convert videos.
    account: Receiver<()>,
    picked: BTreeMap<String, String>,
    /// What cinema mode has put before the item that was started.
    intros: HashSet<String>,
    second_shown: bool,
    next: Option<Next>,
    next_report: Instant,
}

/// Whether a video has other colors than the one that mpv shows with the light curve `shown`. Nobody knows which ones
/// an HDR video has after the server has converted it.
fn has_other_colors(shown: &str, source: &MediaSource) -> bool {
    source.video().is_some_and(|video| {
        let next = quality::transfer(video);
        next != Some(shown).filter(|shown| ["pq", "hlg"].contains(shown)) || (next.is_some() && !source.is_direct())
    })
}

/// The episodes before and after one in the list of the server, without those that have no file.
fn neighbors(mut episodes: Vec<Item>, id: &str) -> (Option<Item>, Option<Item>) {
    let is_here = |episode: &Item| episode.location_type.as_deref() != Some("Virtual");
    let Some(at) = episodes.iter().position(|episode| episode.id == id) else {
        return (None, None);
    };
    let next = episodes.split_off(at + 1).into_iter().find(is_here);
    // The list starts with the specials. They do not come before the first season.
    let first = episodes
        .iter()
        .position(|episode| episode.parent_index_number != Some(0));
    let previous = episodes.drain(first.unwrap_or(0)..at).rfind(is_here);
    (previous, next)
}

impl Worker {
    fn run(mut self, reporter: JoinHandle<()>) {
        let done = loop {
            let message = Selector::new()
                .recv(&self.commands, |command| {
                    command.map_or(Message::Closed, Message::Command)
                })
                .recv(&self.events, |event| event.map_or(Message::Closed, Message::Event))
                .recv(&self.extras.1, |extra| extra.map_or(Message::Closed, Message::Extra))
                .wait_deadline(self.next_look());
            match message {
                Ok(Message::Command(Command::Shutdown(done))) => break Some(done),
                Ok(Message::Closed | Message::Event(Event::Closed)) => break None,
                Ok(Message::Command(command)) => self.command(command),
                Ok(Message::Event(event)) => self.event(event),
                Ok(Message::Extra(extra)) => self.extra(extra),
                Err(_) if Instant::now() >= self.next_report => self.progress(),
                Err(_) => {}
            }
            self.keep_up();
        };
        self.stop();
        drop(self);
        let _ = reporter.join();
        if let Some(done) = done {
            let _ = done.send(());
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Play {
                mut items,
                index,
                mut options,
            } => {
                self.intros.clear();
                self.broken = None;
                let picked = items.get(index).zip(options.media_source_id.take());
                self.picked = picked.map(|(item, id)| (item.id.clone(), id)).into_iter().collect();
                if let Some((item, subtitle)) = items.get(index).zip(options.subtitle_stream_index) {
                    self.last.chose_subtitle(item, subtitle);
                }
                let first = items
                    .get(index)
                    .filter(|item| matches!(item.kind.as_str(), "Movie" | "Episode"));
                if let Some(first) = first
                    && options.sync_entry.is_none()
                    && options.start == 0.0
                    && self.store.get().playback.cinema_mode
                {
                    let intros = self.client.intros(&first.id).unwrap_or_default();
                    self.intros.extend(intros.iter().map(|intro| intro.id.clone()));
                    items.splice(index..index, intros);
                }
                self.shared.queue(|queue| queue.set(items, index));
                self.shared.emit(&SessionEvent::QueueChanged);
                self.start(options, false);
            }
            Command::PlayCurrent => self.start(PlayOptions::default(), false),
            Command::Extend { after, items } => {
                let is_same = self.shared.queue(|queue| {
                    let is_same = queue.last_item() == Some(&after);
                    if is_same {
                        queue.append(items);
                    }
                    is_same
                });
                if is_same {
                    self.shared.emit(&SessionEvent::QueueChanged);
                    self.check_next();
                }
            }
            Command::CheckNext => self.check_next(),
            Command::Next => {
                if self.shared.queue(|queue| queue.go_next().is_some()) {
                    self.start(PlayOptions::default(), false);
                }
            }
            Command::Previous => {
                if self.shared.queue(|queue| queue.go_previous().is_some()) {
                    self.start(PlayOptions::default(), false);
                }
            }
            Command::Stop => self.stop(),
            Command::Restart => {
                if self.current.is_some() {
                    let (options, forced) = self.resume_options();
                    self.reopen(&options, forced);
                }
            }
            Command::Audio(index) => {
                let Some(current) = &mut self.current else { return };
                if current.direct {
                    let Some(track) = embedded_track(&current.now.source, "Audio", index) else {
                        return;
                    };
                    self.backend.select_audio(track);
                    let now = NowPlaying {
                        audio_stream_index: Some(index),
                        ..NowPlaying::clone(&current.now)
                    };
                    self.show(now);
                } else {
                    let (mut options, forced) = self.resume_options();
                    options.audio_stream_index = Some(index);
                    self.switch(&options, self.quality, forced);
                }
            }
            Command::Subtitle(index) => {
                let Some(current) = &self.current else { return };
                let now = &current.now;
                self.last.chose_subtitle(&now.item, index);
                let burned_in = !current.direct
                    && now.subtitle_stream_index != NO_SUBTITLE
                    && now
                        .external_subtitles
                        .iter()
                        .all(|s| s.index != now.subtitle_stream_index);
                if let Some(track) = self.subtitle_track(current, index).filter(|_| !burned_in) {
                    let second = Some(now.second_subtitle_index).filter(|second| *second != index);
                    if second.is_none() && std::mem::take(&mut self.second_shown) {
                        self.backend.select_second_subtitle(TrackChoice::Off);
                    }
                    self.backend.select_subtitle(track);
                    let now = NowPlaying {
                        subtitle_stream_index: index,
                        second_subtitle_index: second.unwrap_or(NO_SUBTITLE),
                        ..NowPlaying::clone(now)
                    };
                    self.show(now);
                } else if !current.direct {
                    let (mut options, forced) = self.resume_options();
                    options.subtitle_stream_index = Some(index);
                    self.switch(&options, self.quality, forced);
                }
            }
            Command::SecondSubtitle(index) => {
                let Some(current) = &self.current else { return };
                let now = NowPlaying {
                    second_subtitle_index: index,
                    ..NowPlaying::clone(&current.now)
                };
                let chosen = (index != NO_SUBTITLE).then(|| Arc::new(now.clone()));
                self.last.second_subtitle.store(chosen);
                self.backend.select_second_subtitle(TrackChoice::Off);
                self.second_shown = false;
                self.show(now);
                self.show_second_subtitle();
            }
            Command::Version(id) => {
                let Some(current) = &self.current else { return };
                let now = current.now.clone();
                let mut sources = now.item.media_sources.iter();
                let Some(source) = sources.find(|s| s.id == id && id != now.source.id) else {
                    return;
                };
                let here = self.on_disk(&now.item.id).filter(|title| title.source.id == id);
                let from_server = here.is_none().then(|| now.item.id.clone());
                let options = PlayOptions {
                    audio_stream_index: same_track(&now.source, source, "Audio", now.audio_stream_index),
                    subtitle_stream_index: match now.subtitle_stream_index {
                        NO_SUBTITLE => Some(NO_SUBTITLE),
                        index => same_track(&now.source, source, "Subtitle", Some(index)),
                    },
                    media_source_id: Some(id),
                    ..Default::default()
                };
                let mut quality = self.quality;
                if self.is_automatic() {
                    quality.step = None;
                    self.watch = automatic::Watch::default();
                }
                self.switch_to(&options, quality, false, from_server);
            }
            Command::Quality(step) => self.choose_quality(false, step),
            Command::AutomaticQuality => {
                let Some(current) = &self.current else { return };
                if current.now.is_on_disk {
                    // It does not need the connection.
                    self.quality = Wanted {
                        is_automatic: Some(true),
                        step: None,
                    };
                    let now = NowPlaying {
                        is_automatic: true,
                        ..NowPlaying::clone(&current.now)
                    };
                    return self.show(now);
                }
                let step = self.first_step(&current.now.item, &current.now.source, false);
                self.watch = automatic::Watch::default();
                self.choose_quality(true, step);
            }
            Command::LeaveGroup => {
                let Some(current) = &self.current else { return };
                let now = NowPlaying {
                    sync_entry: None,
                    ..NowPlaying::clone(&current.now)
                };
                self.show(now);
            }
            Command::PluginSegments {
                plugin,
                item_id,
                segments,
            } => {
                if let Some(current) = self.current.as_mut().filter(|current| current.now.item.id == item_id) {
                    current.plugin_segments.insert(plugin, segments);
                    self.send_segments();
                }
            }
            Command::Shutdown(_) => {}
        }
    }

    fn choose_quality(&mut self, is_automatic: bool, step: Option<Quality>) {
        let Some(current) = &self.current else { return };
        let quality = Wanted {
            is_automatic: Some(is_automatic),
            step,
        };
        if step != current.now.quality {
            let here = self.on_disk(&current.now.item.id);
            let here = here.filter(|title| title.quality == step && title.source.id == current.now.source.id);
            let from_server = here.is_none().then(|| current.now.item.id.clone());
            let (options, forced) = self.resume_options();
            return self.switch_to(&options, quality, forced, from_server);
        }
        // The server can have ignored the one that is on.
        self.quality = quality;
        if is_automatic != current.now.is_automatic {
            let now = NowPlaying {
                is_automatic,
                ..NowPlaying::clone(&current.now)
            };
            self.show(now);
        }
    }

    fn is_automatic(&self) -> bool {
        let chosen = self.quality.is_automatic;
        chosen.unwrap_or_else(|| self.store.get().playback.max_bitrate.is_none())
    }

    /// Whether "Automatic" can choose. Live TV has nothing that is loaded ahead, and the server has no other speed for a
    /// video from another server.
    fn has_steps(&self, item: &Item, source: &MediaSource) -> bool {
        let is_live = item.kind == "TvChannel" || source.is_infinite_stream;
        !is_live && !source.is_remote && !self.shared.only_original.load(Ordering::Relaxed)
    }

    /// The speed that "Automatic" starts with, nothing for the original.
    fn first_step(&self, item: &Item, source: &MediaSource, may_test: bool) -> Option<Quality> {
        match self.look_at_line(item, source, may_test.then_some(START_LIMIT)) {
            Start::Step(step) => Some(step),
            _ => None,
        }
    }

    /// `test` is how long the app may load test data if it knows too little.
    fn look_at_line(&self, item: &Item, source: &MediaSource, test: Option<Duration>) -> Start {
        if !self.has_steps(item, source) {
            return Start::Original;
        }
        let limit = self.store.get().playback.max_bitrate;
        let steps = quality::steps(source, limit, None);
        let needed = source.bitrate.map(|bits| bits as u64);
        let needed = needed.map(|bits| limit.map_or(bits, |limit| limit.min(bits)));
        let (line, end) = (self.client.line(), Instant::now() + test.unwrap_or(START_LIMIT));
        let mut start = automatic::start(line.speed(), needed, &steps);
        if start == Start::Test && test.is_some() {
            let is_enough = |speed| needed.is_none_or(|needed| automatic::carries(speed, needed));
            self.client.test_speed(end, is_enough);
            start = automatic::start(line.speed(), needed, &steps);
        }
        if matches!(start, Start::Step(_)) {
            // The server offers every speed to every account. It sends one that may not convert the video as it is.
            let _ = self.account.recv_deadline(end);
            if !self.has_steps(item, source) {
                return Start::Original;
            }
        }
        start
    }

    /// What plays, if "Automatic" can take a lower speed for it.
    fn watched(&self) -> Option<&Current> {
        self.current.as_ref().filter(|current| {
            let now = &current.now;
            // The others in a group would have to wait for a switch.
            let is_alone = now.sync_entry.is_none();
            let is_on = now.is_automatic && !now.is_on_disk && !self.watch.is_over;
            is_alone && is_on && current.before_switch.is_none() && self.has_steps(&now.item, &now.source)
        })
    }

    fn next_look(&self) -> Instant {
        let is_playing = self.watched().is_some() && !self.backend.state().paused;
        let look = is_playing.then(|| Instant::now() + automatic::Watch::INTERVAL);
        look.map_or(self.next_report, |look| look.min(self.next_report))
    }

    /// Takes a lower speed when the connection is too slow for the video.
    fn keep_up(&mut self) {
        let state = self.backend.state();
        let Some(current) = self.watched().filter(|current| current.id == state.id) else {
            return;
        };
        let (now, entry) = (current.now.clone(), current.entry());
        let (line, is_original) = (self.client.line(), now.quality.is_none());
        let Some(speed) = self.watch.look(Instant::now(), &state, line, is_original) else {
            return;
        };
        let step = if is_original {
            // The disk of the server can be the slow part too. The test data does not come from there.
            line.forget();
            match self.look_at_line(&now.item, &now.source, Some(STILL_LIMIT)) {
                Start::Step(step) => Some(step),
                // The data came faster and faster, so nobody knows yet.
                Start::Test if line.speed() != Speed::Unknown => return,
                _ => None,
            }
        } else {
            let limit = self.store.get().playback.max_bitrate;
            let below = now.quality.map(|step| step.max_bitrate(limit)).or(limit);
            automatic::fitting(&quality::steps(&now.source, below, None), speed)
        };
        let Some(step) = step else {
            self.watch.is_over = true;
            return;
        };
        let (options, forced) = self.resume_options();
        let old = self.quality.step.replace(step);
        match self.open(&entry, &options, forced) {
            // The title can have come to the disk meanwhile.
            Ok((now, mut load)) if now.is_on_disk || now.quality == Some(step) => {
                let before = Choice {
                    options: options.clone(),
                    quality: Wanted {
                        step: old,
                        ..self.quality
                    },
                    forced,
                    from_server: self.from_server.clone(),
                };
                let (latest, _) = self.resume_options();
                (load.start, load.paused) = (latest.start, latest.paused);
                let is_on_disk = now.is_on_disk;
                self.replace(now, load, Some(before));
                if !is_on_disk {
                    self.notice(t!("The connection is slow, now %{quality}.", quality = step.label()));
                }
            }
            // The server has no lower speed. If it did not answer, it can still have one.
            answer => {
                self.quality.step = old;
                self.watch.is_over = !answer.is_err_and(|error| error.is_away());
            }
        }
    }

    fn event(&mut self, event: Event) {
        let Some(current) = &mut self.current else { return };
        match event {
            Event::Started { id } if id == current.id => {
                current.before_switch = None;
                if std::mem::replace(&mut current.started, true) {
                    self.progress();
                } else {
                    self.send_report(Step::Start, false);
                    self.next_report = Instant::now() + REPORT_INTERVAL;
                }
            }
            Event::Position { id, position } if id == current.id => {
                current.position = position;
                self.prepare_next();
            }
            Event::Paused(_) => self.progress(),
            Event::Seeked { id } if id == current.id => {
                self.watch.restart();
                self.progress();
            }
            Event::Loaded { id } if id == current.id => self.show_second_subtitle(),
            Event::TracksChanged => {
                self.show_second_subtitle();
            }
            Event::VolumeChanged => self.next_report = self.next_report.min(Instant::now() + VOLUME_REPORT_DELAY),
            Event::Ended { id } if id == current.id => {
                let item = &current.now.item;
                let episode = item.kind == "Episode";
                let state = self.backend.state();
                let duration = state.duration.filter(|_| state.id == id).or(item.duration());
                let position = if state.id == id {
                    state.position
                } else {
                    current.position
                };
                let file = current.offline.as_ref().and_then(|offline| offline.media(&item.id));
                if let Some((file, duration)) = file.zip(duration)
                    && is_cut_off(&file.file, position, duration)
                {
                    let item = item.clone();
                    self.finish(true);
                    return self.fail(
                        item,
                        t!("The file of this download is not there any more. Is the drive connected?").to_owned(),
                    );
                }
                current.position = duration.unwrap_or(current.position);
                self.finish(false);
                let auto_play = self.store.get().playback.auto_play_next;
                let stop = self.shared.stop_after_current.swap(false, Ordering::Relaxed);
                let next = self.shared.queue(|queue| {
                    (auto_play || !episode || queue.repeat != Repeat::Off) && queue.finished().is_some()
                });
                if next && !stop {
                    self.start_next(id);
                } else {
                    self.stop();
                }
            }
            Event::Failed { id, message } if id == current.id => {
                let failed = &current.now;
                let is_chosen_by_app = failed.is_automatic && failed.quality.is_some() && !failed.is_on_disk;
                if let Some(before) = current.before_switch.take() {
                    self.notice(t!(
                        "Could not switch. The player could not play this: %{message}.",
                        message = message
                    ));
                    let (latest, _) = self.resume_options();
                    self.quality = before.quality;
                    self.from_server = before.from_server;
                    self.watch.is_over |= is_chosen_by_app;
                    let options = PlayOptions {
                        start: latest.start,
                        paused: latest.paused,
                        ..before.options
                    };
                    self.reopen(&options, before.forced);
                } else if is_chosen_by_app && !current.now.fell_back {
                    // The server cannot convert it, so the original has to do.
                    let has_worked = current.started;
                    let (options, forced) = self.resume_options();
                    self.quality.step = None;
                    self.watch.is_over = true;
                    self.reopen(&options, forced);
                    self.watch.is_over = !has_worked;
                } else if current.now.fell_back || (current.now.is_on_disk && self.client.is_away()) {
                    let item = current.now.item.clone();
                    if !current.now.is_on_disk && self.files_on_disk(&item).is_some() {
                        // The server cannot give more than what is here.
                        let (options, _) = self.resume_options();
                        self.from_server = None;
                        return self.start(options, false);
                    }
                    self.finish(true);
                    self.fail(
                        item,
                        t!("The player could not play this: %{message}.", message = message),
                    );
                } else {
                    self.broken = current.now.is_on_disk.then(|| current.now.item.id.clone());
                    let (options, _) = self.resume_options();
                    self.start(options, true);
                }
            }
            _ => {}
        }
    }

    fn extra(&mut self, extra: Extra) {
        let Some(current) = &mut self.current else { return };
        match extra {
            Extra::Segments { id, segments } if id == current.id => {
                current.server_segments = segments;
                self.send_segments();
            }
            Extra::Neighbors { id, previous, next } if id == current.id => {
                let intros = &self.intros;
                let added = self.shared.queue(|queue| {
                    if queue.repeat != Repeat::Off {
                        return false;
                    }
                    let after = queue.peek_next().map(|entry| entry.item.id.clone());
                    // A playlist that goes on with something else keeps its beginning.
                    let is_series = after.is_none() || after == next.as_ref().map(|item| item.id.clone());
                    let is_first = queue.before().all(|entry| intros.contains(&entry.item.id));
                    let previous = previous.filter(|item| is_series && is_first && !queue.has_item(&item.id));
                    let next = next.filter(|_| after.is_none());
                    let added = previous.is_some() || next.is_some();
                    if let Some(item) = previous {
                        queue.insert_before(*item);
                    }
                    queue.append(next.map(|item| *item).into_iter().collect());
                    added
                });
                if added {
                    self.shared.emit(&SessionEvent::QueueChanged);
                }
            }
            _ => {}
        }
    }

    fn send_segments(&self) {
        let Some(current) = &self.current else { return };
        let plugins = current.plugin_segments.values().flatten();
        self.backend
            .set_segments(current.server_segments.iter().chain(plugins).cloned().collect());
    }

    fn show(&mut self, now: NowPlaying) {
        let now = Arc::new(now);
        if let Some(current) = &mut self.current {
            current.now = now.clone();
        }
        self.last.keep(&now);
        self.shared.now.store(Some(now.clone()));
        self.shared.emit(&SessionEvent::Playing(now));
        self.progress();
    }

    fn resume_options(&self) -> (PlayOptions, bool) {
        let Some(current) = &self.current else {
            return Default::default();
        };
        let state = self.backend.state();
        let options = PlayOptions {
            sync_entry: current.now.sync_entry.clone(),
            start: if state.id == current.id {
                state.position
            } else {
                current.position
            },
            paused: state.paused,
            media_source_id: Some(current.now.source.id.clone()),
            audio_stream_index: current.now.audio_stream_index,
            subtitle_stream_index: Some(current.now.subtitle_stream_index),
        };
        (options, current.now.fell_back)
    }

    fn report(&self, failed: bool) -> PlaybackReport {
        let Some(Current { id, now, position, .. }) = &self.current else {
            return PlaybackReport::default();
        };
        let state = self.backend.state();
        let position = if state.id == *id && !state.ended {
            state.position
        } else {
            *position
        };
        PlaybackReport {
            item_id: now.item.id.clone(),
            media_source_id: now.source.id.clone(),
            play_session_id: now.play_session_id.clone(),
            live_stream_id: now.source.live_stream_id.clone(),
            playlist_item_id: Some(now.sync_entry.clone().unwrap_or_else(|| now.entry_id.to_string())),
            position_ticks: (position * TICKS_PER_SECOND) as i64,
            is_paused: state.paused,
            is_muted: state.muted,
            volume_level: state.volume as i32,
            play_method: now.method,
            audio_stream_index: now.audio_stream_index,
            subtitle_stream_index: Some(now.subtitle_stream_index),
            can_seek: !now.source.is_infinite_stream,
            repeat_mode: self.shared.queue(|queue| queue.repeat.server_name()).to_owned(),
            failed,
        }
    }

    fn progress(&mut self) {
        self.next_report = Instant::now() + REPORT_INTERVAL;
        if self.current.as_ref().is_some_and(|current| current.started) {
            self.send_report(Step::Position, false);
        }
    }

    fn send_report(&self, step: Step, failed: bool) {
        let Some(current) = &self.current else { return };
        let report = self.report(failed);
        if current.now.is_on_disk {
            if let Some(offline) = current.offline.clone() {
                let item = Box::new(current.now.item.clone());
                let _ = self.reports.send(Report::OnDisk(offline, step, item, report));
            }
            return;
        }
        let _ = self.reports.send(match step {
            Step::Start => Report::Start(report),
            Step::Position => Report::Progress(report),
            Step::End => Report::Stopped(report),
        });
    }

    fn finish(&mut self, failed: bool) {
        if self.current.as_ref().is_some_and(|current| current.started) {
            self.send_report(Step::End, failed);
        }
        let Some(current) = self.current.take() else { return };
        self.shared.now.store(None);
        self.close_stream(&current);
    }

    fn close_stream(&self, current: &Current) {
        if !current.direct {
            let _ = self
                .reports
                .send(Report::StopTranscode(current.now.play_session_id.clone()));
        }
        if let Some(id) = &current.now.source.live_stream_id {
            let _ = self.reports.send(Report::CloseLiveStream(id.clone()));
        }
    }

    fn stop(&mut self) {
        self.finish(false);
        self.backend.stop();
        self.shared.emit(&SessionEvent::Stopped);
    }

    fn fail(&self, item: Item, message: String) {
        self.backend.stop();
        self.shared.emit(&SessionEvent::Failed { item, message });
    }

    fn notice(&self, message: String) {
        self.shared.emit(&SessionEvent::Notice(message));
    }

    fn subtitle_track(&self, current: &Current, index: i32) -> Option<TrackChoice> {
        let now = &current.now;
        let file = now.external_subtitles.iter().find(|s| s.index == index);
        let url = file.and_then(|file| self.address(&file.url, now.is_on_disk));
        let state = self.backend.state();
        let loaded = state
            .tracks
            .iter()
            .find(|t| t.kind == "sub" && t.external_filename == url.as_deref().unwrap_or("-"));
        match loaded {
            Some(track) => Some(TrackChoice::Id(track.id)),
            None if index == NO_SUBTITLE => Some(TrackChoice::Off),
            None if current.direct => embedded_track(&now.source, "Subtitle", index),
            None => None,
        }
    }

    /// What mpv opens. It gets a file by its path and the rest through the relay.
    fn address(&self, url: &str, is_on_disk: bool) -> Option<String> {
        if is_on_disk {
            return Some(url.to_owned());
        }
        self.relay.as_ref()?.url(url)
    }

    /// An external file has a track only some time after the video is open, so this is called again when tracks appear.
    fn show_second_subtitle(&mut self) {
        let Some(current) = &self.current else { return };
        let index = current.now.second_subtitle_index;
        let state = self.backend.state();
        if index != NO_SUBTITLE
            && !self.second_shown
            && state.id == current.id
            && state.loaded
            && let Some(track) = self.subtitle_track(current, index)
        {
            self.backend.select_second_subtitle(track);
            self.second_shown = true;
        }
    }

    /// The title on the disk that plays instead of the one of the server.
    fn on_disk(&self, id: &str) -> Option<Arc<Title>> {
        let offline = self.shared.downloads()?;
        offline.media(id).and_then(|_| offline.title(id))
    }

    fn switch(&mut self, options: &PlayOptions, quality: Wanted, forced: bool) {
        self.switch_to(options, quality, forced, self.from_server.clone());
    }

    fn switch_to(&mut self, options: &PlayOptions, quality: Wanted, forced: bool, from_server: Option<String>) {
        let Some(entry) = self.current.as_ref().map(Current::entry) else {
            return;
        };
        let old_quality = std::mem::replace(&mut self.quality, quality);
        let old_choice = std::mem::replace(&mut self.from_server, from_server);
        let (now, mut load) = match self.open(&entry, options, forced) {
            Ok(opened) => opened,
            Err(error) => {
                self.quality = old_quality;
                self.from_server = old_choice;
                return self.notice(t!("Could not switch. %{error}", error = error));
            }
        };
        if let Some(quality) = quality.step.filter(|_| now.quality.is_none() && !now.is_on_disk) {
            self.quality.step = None;
            self.notice(t!(
                "The server sent the original video instead of %{quality}.",
                quality = quality.label()
            ));
        }
        let (old, old_forced) = self.resume_options();
        (load.start, load.paused) = (old.start, old.paused);
        let Some(current) = &mut self.current else { return };
        let before = current.before_switch.take().unwrap_or(Choice {
            options: old,
            quality: old_quality,
            forced: old_forced,
            from_server: old_choice,
        });
        self.replace(now, load, Some(before));
    }

    fn reopen(&mut self, options: &PlayOptions, forced: bool) {
        let Some(entry) = self.current.as_ref().map(Current::entry) else {
            return;
        };
        match self.open_or_convert(&entry, options, forced) {
            Ok((now, load)) => self.replace(now, load, None),
            Err(error) => {
                self.finish(false);
                self.fail(entry.item, error.to_string());
            }
        }
    }

    fn replace(&mut self, now: NowPlaying, load: Load, before_switch: Option<Choice>) {
        let Some(old) = self.current.take() else { return };
        self.close_stream(&old);
        self.shared.emit(&SessionEvent::Loading(now.item.clone()));
        self.begin(now, load);
        if let Some(current) = &mut self.current {
            current.started = old.started;
            current.plugin_segments = old.plugin_segments;
            current.before_switch = before_switch;
        }
        self.send_segments();
    }

    fn start(&mut self, options: PlayOptions, forced: bool) {
        self.finish(false);
        self.watch = automatic::Watch::default();
        if self.quality.is_automatic != Some(false) {
            self.quality.step = None;
        }
        let Some(entry) = self.shared.queue(|queue| queue.current().cloned()) else {
            return self.stop();
        };
        self.shared.emit(&SessionEvent::Loading(entry.item.clone()));
        match self.open_or_convert(&entry, &options, forced) {
            Ok((now, load)) => self.begin(now, load),
            Err(error) => self.fail(entry.item, error.to_string()),
        }
    }

    /// What plays after the current song, if mpv can go on with it by itself.
    fn next_song(&self) -> Option<Entry> {
        let current = &self.current.as_ref()?.now;
        let next = self.shared.queue(|queue| queue.peek_finished().cloned())?;
        let songs = [&current.item, &next.item]
            .iter()
            .all(|item| item.media_type == "Audio");
        let stop = self.shared.stop_after_current.load(Ordering::Relaxed);
        (songs && !stop && current.sync_entry.is_none()).then_some(next)
    }

    fn prepare_next(&mut self) {
        let Some(current) = &self.current else { return };
        let state = self.backend.state();
        let left = state.duration.map_or(f64::MAX, |duration| duration - state.position);
        if state.id != current.id || state.ended || left > PREPARE_NEXT || self.next.is_some() {
            return;
        }
        let after = current.id;
        let Some(entry) = self.next_song() else { return };
        let opened = self.open_or_convert(&entry, &PlayOptions::default(), false);
        if self.backend.state().ended {
            // The server was slow. mpv has paused itself at the end of the song, and one that is added now would start
            // paused. `start_next` loads it.
            return;
        }
        let loaded = opened.ok().map(|(now, load)| (self.backend.load_next(load), now));
        self.next = Some(Next { after, loaded });
    }

    fn check_next(&mut self) {
        let wanted = self.next_song().map(|entry| entry.id);
        let loaded = self.next.as_ref().and_then(|next| next.loaded.as_ref());
        if loaded.is_some_and(|(_, now)| Some(now.entry_id) != wanted) {
            self.next = None;
            self.backend.forget_next();
        }
    }

    fn start_next(&mut self, ended: u64) {
        let entry = self.shared.queue(|queue| queue.current().map(|entry| entry.id));
        let next = self.next.take().filter(|next| next.after == ended);
        match next.and_then(|next| next.loaded) {
            Some((id, now)) if Some(now.entry_id) == entry => {
                self.shared.emit(&SessionEvent::Loading(now.item.clone()));
                self.began(now, id, 0.);
            }
            _ => self.start(PlayOptions::default(), false),
        }
    }

    fn begin(&mut self, now: NowPlaying, load: Load) {
        let position = load.start;
        if std::mem::take(&mut self.second_shown) {
            self.backend.select_second_subtitle(TrackChoice::Off);
        }
        self.next = None;
        let id = self.backend.load(load);
        self.began(now, id, position);
    }

    fn began(&mut self, now: NowPlaying, id: u64, position: f64) {
        let item = now.item.clone();
        self.shared.queue(|queue| queue.update(now.entry_id, item.clone()));
        if item.series_id.is_some() {
            self.picked.remove(&item.id);
        } else if item.media_sources.len() > 1 && now.source.live_stream_id.is_none() {
            self.picked.insert(item.id.clone(), now.source.id.clone());
        }
        let now = Arc::new(now);
        self.last.keep(&now);
        self.watch.restart();
        if now.is_automatic {
            self.quality.step = now.quality;
        }
        self.current = Some(Current {
            id,
            now: now.clone(),
            direct: now.source.is_direct(),
            started: false,
            position,
            server_segments: Vec::new(),
            plugin_segments: BTreeMap::new(),
            before_switch: None,
            offline: self.shared.downloads().filter(|_| now.is_on_disk),
        });
        self.shared.now.store(Some(now.clone()));
        self.shared.emit(&SessionEvent::Playing(now.clone()));

        if now.sync_entry.is_some() {
            return;
        }
        let modes = self.store.get().playback.skip.clone();
        let (client, extras) = (self.client.clone(), self.extras.0.clone());
        let known = self.shared.clone();
        let here = self.on_disk(&item.id).filter(|_| now.is_on_disk);
        let intros = &self.intros;
        let is_edge = self.shared.queue(|queue| {
            let is_first = queue.before().all(|entry| intros.contains(&entry.item.id));
            queue.peek_next().is_none() || is_first
        });
        thread::spawn(move || {
            if item.media_type == "Video" && modes.values().any(|mode| *mode != SkipMode::Off) {
                let known = here
                    .map(|title| title.segments.clone())
                    .filter(|known| !known.is_empty());
                let segments = known.unwrap_or_else(|| client.segments(&item.id).unwrap_or_default());
                let segments = skip::from_server(&segments, &modes);
                let _ = extras.send(Extra::Segments { id, segments });
            }
            if let Some(series) = item.series_id.as_deref().filter(|_| is_edge && item.kind == "Episode") {
                let on_disk = |_| {
                    let offline = known.downloads();
                    offline.map(|offline| offline.episodes(series)).unwrap_or_default()
                };
                let episodes = client.episodes(series, None).unwrap_or_else(on_disk);
                let (previous, next) = neighbors(episodes, &item.id);
                let _ = extras.send(Extra::Neighbors {
                    id,
                    previous: previous.map(Box::new),
                    next: next.map(Box::new),
                });
            }
        });
    }

    fn open_or_convert(&self, entry: &Entry, options: &PlayOptions, forced: bool) -> api::Result<(NowPlaying, Load)> {
        self.open(entry, options, forced).or_else(|error| match error {
            // The one on the disk has to do.
            error if error.is_away() && options.sync_entry.is_none() => {
                let here = self.files_on_disk(&entry.item).ok_or(error);
                here.map(|(title, media)| self.open_file(entry, options, &title, media))
            }
            api::Error::NotFound | api::Error::Server { .. } | api::Error::Refused(_) if !forced => {
                self.open(entry, options, true)
            }
            error => Err(error),
        })
    }

    /// The title on the disk, if it is what the user wants. Without the server it has to do.
    fn choose_on_disk(&self, item: &Item, options: &PlayOptions) -> Option<(Arc<Title>, Media)> {
        let is_away = self.client.is_away();
        let is_refused = options.sync_entry.is_some() || (self.from_server.as_ref() == Some(&item.id) && !is_away);
        let (title, media) = self.files_on_disk(item).filter(|_| !is_refused)?;
        let picked = options.media_source_id.as_ref().or(self.picked.get(&item.id));
        let source = title.version();
        let has = |index: i32| index == NO_SUBTITLE || source.media_streams.iter().any(|s| s.index == index);
        let is_wanted = picked.is_none_or(|id| *id == source.id)
            && options.audio_stream_index.is_none_or(has)
            && options.subtitle_stream_index.is_none_or(has);
        (is_wanted || is_away).then_some((title, media))
    }

    fn files_on_disk(&self, item: &Item) -> Option<(Arc<Title>, Media)> {
        let offline = self
            .shared
            .downloads()
            .filter(|_| self.broken.as_ref() != Some(&item.id))?;
        let media = offline.media(&item.id).filter(|media| media.file.is_file())?;
        Some((offline.title(&item.id)?, media))
    }

    fn open_file(&self, entry: &Entry, options: &PlayOptions, title: &Title, media: Media) -> (NowPlaying, Load) {
        let playback = &self.store.get().playback;
        let mut item = entry.item.clone();
        let source = title.version();
        if item.media_sources.is_empty() {
            item.media_sources = vec![source.clone()];
        }
        let streams = &source.media_streams;
        let has = |index: &i32| *index == NO_SUBTITLE || streams.iter().any(|s| s.index == *index);
        let (audio, subtitle) = self.last.tracks(
            &item,
            &source,
            playback,
            options.audio_stream_index.filter(has),
            options.subtitle_stream_index.filter(has),
        );
        let is_file = |index| streams.iter().any(|s| s.index == index && s.is_external);
        let files = media.subtitles.into_iter().filter(|(file, _)| is_file(file.index));
        let external_subtitles: Vec<_> = files
            .map(|(file, path)| ExternalSubtitle {
                index: file.index,
                url: path.to_string_lossy().into_owned(),
                title: file.title,
                language: file.language,
            })
            .collect();
        let shown = self.backend.state().transfer.clone();
        // Nobody knows the colors of a conversion.
        let is_other = |shown: String| title.quality.is_some() || has_other_colors(&shown, &source);
        let load = Load {
            url: media.file.to_string_lossy().into_owned(),
            start: options.start,
            gain: gain(&item, playback),
            paused: options.paused,
            audio: audio
                .and_then(|index| embedded_track(&source, "Audio", index))
                .unwrap_or(TrackChoice::Auto),
            subtitle: embedded_track(&source, "Subtitle", subtitle).unwrap_or(TrackChoice::Off),
            subtitle_files: subtitle_files(&external_subtitles, subtitle, |url| Some(url.to_owned())),
            has_other_colors: shown.is_some_and(is_other),
            ..Default::default()
        };
        let is_automatic = self.is_automatic() && source.video().is_some();
        let mut now = NowPlaying {
            sync_entry: None,
            entry_id: entry.id,
            item,
            source,
            quality: title.quality,
            is_automatic,
            method: PlayMethod::DirectPlay,
            play_session_id: String::new(),
            audio_stream_index: audio,
            subtitle_stream_index: subtitle,
            second_subtitle_index: NO_SUBTITLE,
            external_subtitles,
            fell_back: false,
            is_on_disk: true,
        };
        now.second_subtitle_index = self.last.second_subtitle(&now, playback.remember_subtitles);
        (now, load)
    }

    fn open(&self, entry: &Entry, options: &PlayOptions, forced: bool) -> api::Result<(NowPlaying, Load)> {
        let mut chosen = None;
        let opened = self.open_with(entry, options, forced, Some(&mut chosen));
        if opened.is_err() && chosen.is_some() {
            // The server cannot convert it, so the original has to do.
            return self.open_with(entry, options, forced, None);
        }
        opened
    }

    /// `chosen` gets the speed that the app has chosen. Without it the app does not choose one.
    fn open_with(
        &self,
        entry: &Entry,
        options: &PlayOptions,
        forced: bool,
        mut chosen: Option<&mut Option<Quality>>,
    ) -> api::Result<(NowPlaying, Load)> {
        let here = self.choose_on_disk(&entry.item, options).filter(|_| !forced);
        if let Some((title, media)) = here {
            return Ok(self.open_file(entry, options, &title, media));
        }
        let settings = self.store.get();
        let playback = &settings.playback;
        let mut item = entry.item.clone();
        let last = self.last.same_series(&item);
        let last = last.as_deref();
        let picked = options.media_source_id.as_ref().or(self.picked.get(&item.id));
        let listed = picked.filter(|_| !item.media_sources.is_empty());
        let limits_of = |step: Option<Quality>| match step {
            Some(step) => (Some(step.max_bitrate(playback.max_bitrate)), true),
            None => (playback.max_bitrate, false),
        };
        let mut step = self.quality.step;
        let mut limits = limits_of(step);
        let all_chosen =
            listed.is_some() && options.audio_stream_index.is_some() && options.subtitle_stream_index.is_some();
        let none_chosen = picked.is_none() && step.is_none();
        // The server opens a channel once, there is no second request.
        let (max_bitrate, is_converted) = if all_chosen || none_chosen || item.kind == "TvChannel" {
            limits
        } else {
            (None, false)
        };
        let mut request = PlaybackRequest {
            media_source_id: listed.cloned(),
            start_ticks: 0,
            audio_stream_index: options.audio_stream_index,
            subtitle_stream_index: options.subtitle_stream_index,
            max_bitrate,
            is_converted,
            transcode: playback.transcode.clone(),
            force_transcode: forced,
        };
        let mut asked_again = false;
        let (source, play_session_id, direct, audio, subtitle) = loop {
            let mut info = self.client.playback_info(&item.id, &request)?;
            if let Some(code) = info.error_code {
                return Err(api::Error::Refused(t!(
                    "the server cannot play this item (%{code})",
                    code = code
                )));
            }
            if info.media_sources.is_empty() {
                return Err(api::Error::Refused(
                    t!("the server has no file for this item").to_owned(),
                ));
            }
            if item.media_sources.is_empty() {
                item.media_sources = info.media_sources.clone();
            }
            let wanted = picked.or(request.media_source_id.as_ref());
            let wanted = info.media_sources.iter().position(|s| Some(&s.id) == wanted);
            if picked.is_some() && wanted.is_none() {
                return Err(api::Error::Refused(
                    t!("The selected version is unavailable.").to_owned(),
                ));
            }
            let version_of =
                last.filter(|_| options.audio_stream_index.is_none() && options.subtitle_stream_index.is_none());
            let wanted = wanted.or_else(|| same_version(&version_of?.source, &info.media_sources));
            let mut source = info.media_sources.swap_remove(wanted.unwrap_or_default());
            if forced {
                (source.supports_direct_play, source.supports_direct_stream) = (false, false);
            }
            let direct = source.is_direct();
            if let Some(chosen) = chosen.as_mut()
                && step.is_none()
                && !asked_again
                && self.is_automatic()
                && !self.watch.is_over
            {
                // A test takes data away from a video that plays, and a group does not wait for it.
                let may_test = self.current.is_none() && options.sync_entry.is_none();
                step = self.first_step(&item, &source, may_test);
                **chosen = step;
                limits = limits_of(step);
            }
            let chosen = (request.audio_stream_index, request.subtitle_stream_index);
            let (audio, subtitle) = self.last.tracks(&item, &source, playback, chosen.0, chosen.1);
            let agreed = request.audio_stream_index == audio && request.subtitle_stream_index == Some(subtitle);
            let limited = (request.max_bitrate, request.is_converted) == limits;
            if asked_again || source.live_stream_id.is_some() || limited && (direct || agreed) {
                break (source, info.play_session_id, direct, audio, subtitle);
            }
            asked_again = true;
            request.media_source_id = Some(source.id.clone());
            request.audio_stream_index = audio;
            request.subtitle_stream_index = Some(subtitle);
            (request.max_bitrate, request.is_converted) = limits;
        };

        let resolved = self.client.stream_url(&item, &source, &play_session_id)?;
        self.client.stream(&resolved.url)?;
        let relay = |url: &str| self.relay.as_ref().and_then(|relay| relay.url(url));
        let url = relay(&resolved.url)
            .ok_or_else(|| api::Error::Refused(t!("the app could not open a local port for the player").to_owned()))?;
        let mut external_subtitles = self.client.external_subtitles(&item.id, &source);
        if direct {
            external_subtitles.retain(|file| {
                source
                    .media_streams
                    .iter()
                    .any(|s| s.index == file.index && s.is_external)
            });
        }
        let subtitle_files = subtitle_files(&external_subtitles, subtitle, relay);
        let audio_track = audio
            .filter(|_| direct)
            .and_then(|index| embedded_track(&source, "Audio", index));
        let subtitle_track = embedded_track(&source, "Subtitle", subtitle).filter(|_| direct);
        let gain = gain(&item, playback);
        let shown = self.backend.state().transfer.clone();
        let load = Load {
            url,
            headers: Vec::new(),
            start: options.start,
            gain,
            paused: options.paused,
            audio: audio_track.unwrap_or(TrackChoice::Auto),
            subtitle: subtitle_track.unwrap_or(TrackChoice::Off),
            subtitle_files,
            segments: Vec::new(),
            has_other_colors: shown.is_some_and(|shown| has_other_colors(&shown, &source)),
            is_converted: !direct,
        };
        // Jellyfin has no limit for a video that comes from another server.
        let is_ignored = |quality: &Quality| {
            let most = quality.max_bitrate(playback.max_bitrate);
            direct && (source.is_remote || source.bitrate.is_some_and(|bits| bits as u64 > most))
        };
        let is_automatic = self.is_automatic() && source.video().is_some();
        // "Automatic" says what is there. With another version that can be the original.
        let quality = step.filter(|step| !is_ignored(step) && !(is_automatic && direct));
        let mut now = NowPlaying {
            sync_entry: options.sync_entry.clone(),
            entry_id: entry.id,
            item,
            source,
            quality,
            is_automatic,
            method: resolved.method,
            play_session_id,
            audio_stream_index: audio,
            subtitle_stream_index: subtitle,
            second_subtitle_index: NO_SUBTITLE,
            external_subtitles,
            fell_back: forced,
            is_on_disk: false,
        };
        now.second_subtitle_index = self.last.second_subtitle(&now, playback.remember_subtitles);
        Ok((now, load))
    }
}

/// Whether a file of the downloads has ended before its time because its disk is gone. mpv takes a read error for the end.
fn is_cut_off(file: &Path, position: f64, duration: f64) -> bool {
    // The length of some files is not exact.
    if position > duration - 10. {
        return false;
    }
    // Between here and the end nobody has read yet, so the answer comes from the disk.
    let read = || {
        let mut file = File::open(file)?;
        let part = (position / duration + 1.) / 2.;
        file.seek(SeekFrom::Start((file.metadata()?.len() as f64 * part) as u64))?;
        file.read_exact(&mut [0])
    };
    read().is_err()
}

fn gain(item: &Item, playback: &Playback) -> f64 {
    let track = item.raw["NormalizationGain"].as_f64();
    let gain = match playback.normalization {
        Normalization::Off => None,
        Normalization::Track => track,
        Normalization::Album => item.raw["AlbumNormalizationGain"].as_f64().or(track),
    };
    gain.unwrap_or_default()
}

fn subtitle_files(
    files: &[ExternalSubtitle],
    chosen: i32,
    address: impl Fn(&str) -> Option<String>,
) -> Vec<SubtitleFile> {
    let files = files.iter().map(|file| SubtitleFile {
        url: address(&file.url).unwrap_or_default(),
        title: file.title.clone(),
        language: file.language.clone(),
        selected: file.index == chosen,
    });
    files.collect()
}

fn embedded_track(source: &MediaSource, kind: &str, index: i32) -> Option<TrackChoice> {
    let mut embedded = source.media_streams.iter().filter(|s| s.kind == kind && !s.is_external);
    embedded
        .position(|s| s.index == index)
        .map(|at| TrackChoice::Id(at as i64 + 1))
}

fn same_language(a: &str, b: &str) -> bool {
    let known = |code: &str| {
        let code = code.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
        let group = LANGUAGES.iter().find(|(_, group)| group.contains(&code.as_str()));
        group.map_or(code, |(_, group)| group[0].to_owned())
    };
    !a.is_empty() && known(a) == known(b)
}

fn same_track(old: &MediaSource, new: &MediaSource, kind: &str, index: Option<i32>) -> Option<i32> {
    let mut playing = old.media_streams.iter().filter(|s| s.kind == kind);
    let playing = playing.find(|s| Some(s.index) == index)?;
    let language = |s: &MediaStream| s.language.clone().unwrap_or_default();
    let same = |s: &&MediaStream| s.language == playing.language || same_language(&language(s), &language(playing));
    let streams = new.media_streams.iter().filter(|s| s.kind == kind).filter(same);
    let differences = |s: &&MediaStream| {
        (
            s.is_forced != playing.is_forced,
            s.codec != playing.codec,
            s.index != playing.index,
        )
    };
    streams.min_by_key(differences).map(|s| s.index)
}

fn choose_tracks(
    source: &MediaSource,
    playback: &Playback,
    audio: Option<i32>,
    subtitle: Option<i32>,
) -> (Option<i32>, i32) {
    let streams = |kind: &'static str| source.media_streams.iter().filter(move |s| s.kind == kind);
    let spoken = |wanted: &str, language: &Option<String>| same_language(wanted, language.as_deref().unwrap_or(""));
    let audio = audio
        .or(source.default_audio_stream_index)
        .or_else(|| streams("Audio").next().map(|s| s.index));
    if let Some(subtitle) = subtitle {
        return (audio, subtitle);
    }
    let wanted = playback.subtitle_language.as_str();
    let matching = |forced: bool| {
        streams("Subtitle")
            .filter(|s| s.is_forced == forced)
            .find(|s| wanted.is_empty() || spoken(wanted, &s.language))
            .map(|s| s.index)
    };
    let understood = streams("Audio").any(|s| Some(s.index) == audio && spoken(wanted, &s.language));
    let subtitle = match playback.subtitle_mode {
        SubtitleMode::Smart if audio == source.default_audio_stream_index => source.default_subtitle_stream_index,
        SubtitleMode::Smart if understood => matching(true),
        SubtitleMode::Smart => matching(false).or_else(|| matching(true)),
        _ => source.default_subtitle_stream_index,
    };
    (audio, subtitle.unwrap_or(NO_SUBTITLE))
}

#[cfg(test)]
mod tests;
