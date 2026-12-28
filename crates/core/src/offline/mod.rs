//! Titles on the disk that play without the server. Every title has a folder with its files and `title.json`. That one says
//! what the user wants, and the files say what is there, so the app can end at any point.

mod marks;
mod place;
mod play;
mod room;
mod transfer;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use flume::{Receiver, Sender};
use jfc_text::{t, texts};
use jiff::Timestamp;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::api::{Client, Error, Item, Lyrics, MediaSegment, MediaSource, ResumeRules, TrickplayInfo, User, UserData};
use crate::quality::{self, Quality};
use crate::store::write_atomic;

pub use marks::Mark;
pub use place::{disk_size, has_downloads, move_all};
pub(crate) use play::Step;
pub use play::{Closing, Watch};
pub use room::free_room;
pub use transfer::Progress;

/// What always stays free on the disk.
pub const RESERVE: u64 = 1 << 30;

const TITLE: &str = "title.json";
const PARENT: &str = "parent.json";
/// The notes of a folder get this name when it is taken away, so that the next start can go on with that.
const REMOVED: &str = "removed.json";
const ACCOUNT: &str = "account.json";
const MARKS: &str = "marks.json";
/// Written to see whether the disk takes anything.
const PROBE: &str = "probe";
const LOCK: &str = "lock";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    #[default]
    Waiting,
    /// By the user.
    Stopped,
    /// Trying again would not help. `Title::problem` says why.
    Failed,
    Done,
}

/// A file with subtitles, by the index of its stream.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleOnDisk {
    pub index: i32,
    pub file: String,
    pub title: String,
    pub language: String,
}

/// How far a conversion is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Pieces {
    list: String,
    count: usize,
    done: usize,
    /// The size of the complete ones.
    bytes: u64,
    /// Where the last one starts in the video, see `first_picture`.
    time: Option<u64>,
}

/// One title and what belongs to it. The names of files are those in its folder.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Title {
    pub item: Item,
    pub source: MediaSource,
    /// None is the original.
    pub quality: Option<Quality>,
    /// The only sound track of a conversion.
    pub audio: Option<i32>,
    /// Subtitles that the server draws into a conversion.
    pub subtitle: Option<i32>,
    pub state: State,
    /// In English if it has no values, so `jfc_text::known` can translate it where the user sees it.
    pub problem: String,
    /// Smaller is earlier.
    pub order: i64,
    /// Came because its show keeps the next episodes here.
    pub is_kept: bool,
    pub file: String,
    /// The size of the whole file, once it is known.
    pub length: Option<u64>,
    changed: Option<String>,
    pieces: Option<Pieces>,
    has_details: bool,
    /// It has been loaded since the app has started, so all of the file is there.
    #[serde(skip)]
    is_checked: bool,
    /// When it was watched before it came here.
    seen: Option<Timestamp>,
    /// The size of everything but the file.
    extras: u64,
    pub subtitles: Vec<SubtitleOnDisk>,
    /// By the kind, like "Primary" and "Chapter3".
    pub pictures: BTreeMap<String, String>,
    /// The pictures of the seek bar are the files `seek-0.jpg` and so on.
    pub seek: Option<TrickplayInfo>,
    pub segments: Vec<MediaSegment>,
    pub lyrics: Lyrics,
}

impl Title {
    /// How large the file will be. For a conversion it is an estimate.
    pub fn expected_size(&self) -> Option<u64> {
        match self.quality {
            None => self.length.or(self.source.size.map(|size| size.max(0) as u64)),
            Some(quality) => Some((quality.max_bitrate(None) as f64 / 8. * self.item.duration()?) as u64),
        }
    }
}

/// What a title belongs to: a show, a season, an album or a playlist.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Parent {
    pub item: Item,
    pub pictures: BTreeMap<String, String>,
    /// The titles of a playlist in their order.
    pub order: Vec<String>,
    /// How many episodes that are not watched stay here. None is what the user has chosen, and no more.
    pub keep: Option<usize>,
    /// For the episodes that come because of `keep`.
    pub quality: Option<Quality>,
    has_details: bool,
}

/// What the server has said about the account at last.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub user: User,
    pub rules: ResumeRules,
}

/// What the user asks for.
#[derive(Clone, Debug, Default)]
pub struct Wish {
    pub item: Item,
    /// The version. Without one it is the first.
    pub source_id: Option<String>,
    pub quality: Option<Quality>,
    pub audio: Option<i32>,
    pub subtitle: Option<i32>,
}

/// The files that a player needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Media {
    pub file: PathBuf,
    pub subtitles: Vec<(SubtitleOnDisk, PathBuf)>,
}

#[derive(Default)]
struct Inner {
    titles: BTreeMap<String, Arc<Title>>,
    parents: BTreeMap<String, Arc<Parent>>,
    marks: BTreeMap<String, Mark>,
    account: Account,
    client: Option<Client>,
    /// The marks that have changed here and are not in the file yet.
    unsaved: BTreeSet<String>,
    /// The title that plays, which `refill` leaves alone.
    playing: Option<String>,
    /// The folders whose files somebody changes right now, see `Shared::reserve`.
    busy: BTreeSet<String>,
    /// This window looks after the downloads. Another one only shows and plays them.
    is_first: bool,
    /// The folder of the downloads has been there.
    has_folder: bool,
    /// The title that loads, with connections of its own.
    running: Option<(String, Client)>,
    progress: Progress,
    is_stopped: bool,
    has_network: bool,
    /// The most that all titles may take.
    limit: Option<u64>,
    waits_for: WaitsFor,
    /// Counts what the app has asked for, so that the worker does not wait when there is something new.
    asked: u64,
}

/// Why nothing loads although titles are waiting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WaitsFor {
    #[default]
    Nothing,
    /// The user has stopped the queue.
    User,
    Server,
    /// The network is there but may not be used.
    Network,
    Room,
    /// The titles take as much as the user allows.
    Limit,
    /// The folder of the downloads is gone, like with a stick that was pulled out, or its disk takes nothing.
    Folder,
    /// Another window of the app looks after the downloads. This one shows and plays them, and its queue goes on when
    /// the other one has ended.
    OtherWindow,
}

impl Inner {
    /// Ends what loads. The worker cannot change the title after that.
    fn cut(&mut self, id: Option<&str>) {
        if id.is_none_or(|id| self.running.as_ref().is_some_and(|(running, _)| running == id))
            && let Some((_, client)) = self.running.take()
        {
            client.close();
        }
    }

    /// What has to be written. Only the first window does that.
    fn writable<T>(&self, get: impl FnOnce(&Self) -> Option<T>) -> Option<T> {
        self.is_first.then(|| get(self)).flatten()
    }

    fn marked(&self, title: &Arc<Title>) -> Arc<Title> {
        let Some(mark) = self.marks.get(&title.item.id) else {
            return title.clone();
        };
        let mut title = Title::clone(title);
        let mut data = title.item.user_data.clone();
        mark.show(&mut data);
        title.item.set_user_data(&data);
        Arc::new(title)
    }

    fn is_needed(&self, id: &str, parent: &Parent) -> bool {
        parent.keep.is_some()
            || parent.order.iter().any(|title| self.titles.contains_key(title))
            || self.titles.values().any(|title| {
                let parents = [&title.item.series_id, &title.item.season_id, &title.item.album_id];
                parents.into_iter().flatten().any(|parent| parent == id)
            })
    }
}

type FreeRoom = Box<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

/// What is another one in tests.
struct Setup {
    free: FreeRoom,
    /// How long a connection may be without a byte.
    silence: Duration,
    /// How much is written before the disk has to have it, and before the room on it is looked at again.
    stride: u64,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            free: Box::new(free_room),
            silence: Duration::from_secs(60),
            stride: 64 << 20,
        }
    }
}

struct Shared {
    server: String,
    dir: PathBuf,
    marks_file: PathBuf,
    inner: Mutex<Inner>,
    wake: Condvar,
    changes: (Sender<()>, Receiver<()>),
    has_ended: AtomicBool,
    setup: Setup,
    /// Locked by the window that looks after the downloads.
    hold: Option<File>,
}

/// The downloads of one account.
#[derive(Clone)]
pub struct Offline {
    shared: Arc<Shared>,
    _end: Arc<End>,
}

struct End(Arc<Shared>);

impl Drop for End {
    fn drop(&mut self) {
        self.0.has_ended.store(true, Ordering::Release);
        {
            let mut inner = self.0.lock();
            inner.cut(None);
            // The next one can open the same files from now on.
            inner.is_first = false;
        }
        if let Some(hold) = &self.0.hold {
            let _ = hold.unlock();
        }
        self.0.wake();
    }
}

/// The files of a folder, which only one thread changes at a time. Everybody else can still read what is in memory.
struct Busy<'a> {
    shared: &'a Shared,
    id: String,
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.shared.lock().busy.remove(&self.id);
        self.shared.wake.notify_all();
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self) {
        let _ = self.changes.0.try_send(());
    }

    fn wake(&self) {
        self.lock().asked += 1;
        self.wake.notify_all();
        self.tell();
    }

    /// Waits until nobody else changes the files of a folder. Nobody may hold the lock or another folder here.
    fn reserve(&self, id: &str) -> Busy<'_> {
        let is_busy = |inner: &mut Inner| inner.busy.contains(id);
        let inner = self.wake.wait_while(self.lock(), is_busy);
        let mut inner = inner.unwrap_or_else(PoisonError::into_inner);
        inner.busy.insert(id.to_owned());
        Busy {
            shared: self,
            id: id.to_owned(),
        }
    }

    /// Changes a title in memory and then on the disk. Nothing happens if it is gone.
    fn change(&self, id: &str, change: impl FnOnce(&mut Title)) -> io::Result<()> {
        if let Some(title) = self.lock().titles.get_mut(id) {
            change(Arc::make_mut(title));
        }
        self.save(id)
    }

    /// Writes what the memory says about a title. After two changes at once the last one is on the disk.
    fn save(&self, id: &str) -> io::Result<()> {
        let _busy = self.reserve(id);
        let title = self.lock().writable(|inner| inner.titles.get(id).cloned());
        title.map_or(Ok(()), |title| {
            self.make_dir(id)?;
            write(&self.dir.join(id).join(TITLE), &*title)
        })
    }

    fn change_parent(&self, id: &str, change: impl FnOnce(&mut Parent)) -> io::Result<()> {
        change(Arc::make_mut(self.lock().parents.entry(id.to_owned()).or_default()));
        self.save_parent(id)
    }

    fn save_parent(&self, id: &str) -> io::Result<()> {
        let _busy = self.reserve(id);
        let parent = self.lock().writable(|inner| inner.parents.get(id).cloned());
        parent.map_or(Ok(()), |parent| {
            self.make_dir(id)?;
            write(&self.dir.join(id).join(PARENT), &*parent)
        })
    }

    /// Makes the folder for a title. When the disk with the downloads is gone, they must not come up somewhere else.
    fn make_dir(&self, id: &str) -> io::Result<()> {
        let dir = self.dir.join(id);
        if !self.lock().has_folder {
            fs::create_dir_all(&self.dir)?;
            self.lock().has_folder = true;
        }
        match fs::create_dir(&dir) {
            Err(error) if error.kind() == ErrorKind::NotFound => Err(io::Error::new(
                ErrorKind::NotFound,
                t!("The folder of the downloads is not there."),
            )),
            Err(error) if error.kind() == ErrorKind::AlreadyExists && is_folder(&dir) => Ok(()),
            result => result,
        }
    }

    /// Whether the disk takes anything at all.
    fn try_folder(&self) -> io::Result<()> {
        let path = self.dir.join(PROBE);
        write_atomic(&path, b"")?;
        fs::remove_file(path)
    }

    fn check_first(&self) -> io::Result<()> {
        if self.lock().is_first {
            return Ok(());
        }
        Err(io::Error::new(
            ErrorKind::ResourceBusy,
            t!("Another window of the app looks after the downloads. Change them there."),
        ))
    }

    /// Whether this window looks after the downloads. It takes the place of one that has ended.
    fn take_over(&self) -> bool {
        if self.lock().is_first {
            return true;
        }
        if self.hold.as_ref().is_some_and(is_taken) {
            return false;
        }
        self.read_again();
        let mut inner = self.lock();
        (inner.is_first, inner.waits_for) = (true, WaitsFor::Nothing);
        drop(inner);
        self.tell();
        true
    }

    /// Takes over what somebody else has changed on the disk.
    fn read_again(&self) {
        let mut inner = self.lock();
        (inner.titles, inner.parents) = scan(&self.dir, true);
        inner.has_folder = self.dir.is_dir();
        if let Some(account) = read(&self.dir.join(ACCOUNT)) {
            inner.account = account;
        }
    }

    /// Whether the server of these downloads answers, and not something in front of it.
    fn is_there(&self, client: &Client) -> bool {
        client.is_server(&self.server)
    }

    fn used(&self) -> u64 {
        let titles = self.lock().titles.clone();
        let size = |id: &str, title: &Title| {
            let dir = self.dir.join(id);
            let file = fs::metadata(dir.join(&title.file)).or_else(|_| fs::metadata(dir.join(part_name(&title.file))));
            file.ok().filter(|file| file.is_file()).map_or(0, |file| file.len()) + title.extras
        };
        titles.iter().map(|(id, title)| size(id, title)).sum()
    }

    /// Takes a title away, and what loads of it.
    fn take_away(&self, id: &str) -> io::Result<()> {
        let _busy = self.reserve(id);
        let title = {
            let mut inner = self.lock();
            let title = inner.titles.remove(id);
            if title.is_some() {
                inner.cut(Some(id));
            }
            title
        };
        title.map_or(Ok(()), |title| clear(&self.dir.join(id), &title.file))
    }

    /// Takes away the shows and albums that nothing here belongs to any more.
    fn drop_parents(&self) -> io::Result<()> {
        let parents = self.lock().parents.clone();
        let mut result = Ok(());
        for id in parents.keys() {
            let _busy = self.reserve(id);
            {
                let mut inner = self.lock();
                if inner.parents.get(id).is_none_or(|parent| inner.is_needed(id, parent)) {
                    continue;
                }
                inner.parents.remove(id);
            }
            result = result.and(clear(&self.dir.join(id), ""));
        }
        result
    }
}

fn part_name(file: &str) -> String {
    format!("{file}.part")
}

/// An id becomes the name of a folder, so it must not lead out of the store, and Windows must know no device by it.
fn folder(id: &str) -> io::Result<&str> {
    let is_plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    let is_device = match id.to_ascii_lowercase().as_bytes() {
        b"con" | b"prn" | b"aux" | b"nul" => true,
        name => matches!(name, [b'c', b'o', b'm', b'0'..=b'9'] | [b'l', b'p', b't', b'0'..=b'9']),
    };
    if !id.is_empty() && !is_device && id.bytes().all(is_plain) {
        return Ok(id);
    }
    Err(io::Error::new(
        ErrorKind::InvalidInput,
        t!("The server uses an id that cannot be the name of a folder."),
    ))
}

fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Where the marks of an account are, below the folder of the settings. `account` is its server and its user.
fn marks_dir(data: &Path, account: &Path) -> PathBuf {
    data.join("offline").join(account)
}

/// A file that others look at to see that somebody is there. None if the folder does not take it.
fn lock_file(path: &Path) -> Option<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .ok()
}

/// Whether somebody else has locked the file. If not, it is locked now. Android and some disks have no locks, and then
/// nobody else counts.
fn is_taken(file: &File) -> bool {
    matches!(file.try_lock(), Err(TryLockError::WouldBlock))
}

fn is_full(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded)
}

/// A link is none, wherever it leads to.
fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|path| path.is_dir())
}

fn write<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    write_atomic(path, &serde_json::to_vec(value)?)
}

impl Offline {
    /// `dir` is the folder for all downloads of this device, and `data` the one of the settings. Marks that wait for the
    /// server are in the second one, because the first can be on a disk that is not connected.
    pub fn open(dir: &Path, data: &Path, server_id: &str, user_id: &str) -> io::Result<Self> {
        Self::open_with(dir, data, server_id, user_id, Setup::default())
    }

    fn open_with(dir: &Path, data: &Path, server_id: &str, user_id: &str, setup: Setup) -> io::Result<Self> {
        let (server, user) = (folder(server_id)?, folder(user_id)?);
        let marks = marks_dir(data, &Path::new(server).join(user));
        fs::create_dir_all(&marks)?;
        let dir = dir.join(server).join(user);
        let hold = lock_file(&marks.join(LOCK));
        let is_first = !hold.as_ref().is_some_and(is_taken);
        if is_first {
            drop_unfinished(&marks);
        }
        let marks_file = marks.join(MARKS);
        let (titles, parents) = scan(&dir, is_first);
        let inner = Inner {
            titles,
            parents,
            // A file that cannot be read stays as it is, see `change_mark`.
            marks: marks::read_marks(&marks_file).unwrap_or_default(),
            account: read(&dir.join(ACCOUNT)).unwrap_or_default(),
            is_first,
            has_folder: dir.is_dir(),
            has_network: true,
            waits_for: if is_first {
                WaitsFor::Nothing
            } else {
                WaitsFor::OtherWindow
            },
            ..Default::default()
        };
        let shared = Arc::new(Shared {
            server: server.to_owned(),
            dir,
            marks_file,
            inner: Mutex::new(inner),
            wake: Condvar::new(),
            changes: flume::bounded(1),
            has_ended: AtomicBool::new(false),
            setup,
            hold,
        });
        let worker = shared.clone();
        thread::spawn(move || worker.work());
        Ok(Self {
            _end: Arc::new(End(shared.clone())),
            shared,
        })
    }

    /// How much more a version needs on the disk in a quality, before it is added.
    pub fn size_of(item: &Item, source: &MediaSource, quality: Option<Quality>) -> Option<u64> {
        let (item, source) = (item.clone(), source.clone());
        let title = Title {
            item,
            source,
            quality,
            ..Default::default()
        };
        title.expected_size()
    }

    /// One message for any number of changes. The rest is in `titles` and `progress`.
    pub fn changes(&self) -> Receiver<()> {
        self.shared.changes.1.clone()
    }

    /// In the order of the queue. Their marks are those of this device.
    pub fn titles(&self) -> Vec<Arc<Title>> {
        let inner = self.shared.lock();
        let mut titles: Vec<_> = inner.titles.values().map(|title| inner.marked(title)).collect();
        titles.sort_by_key(|title| title.order);
        titles
    }

    pub fn title(&self, id: &str) -> Option<Arc<Title>> {
        let inner = self.shared.lock();
        inner.titles.get(id).map(|title| inner.marked(title))
    }

    pub fn parents(&self) -> Vec<Arc<Parent>> {
        self.shared.lock().parents.values().cloned().collect()
    }

    pub fn parent(&self, id: &str) -> Option<Arc<Parent>> {
        self.shared.lock().parents.get(id).cloned()
    }

    pub fn account(&self) -> Account {
        self.shared.lock().account.clone()
    }

    pub fn progress(&self) -> Option<Progress> {
        let inner = self.shared.lock();
        inner.running.is_some().then(|| inner.progress.clone())
    }

    pub fn waits_for(&self) -> WaitsFor {
        self.shared.lock().waits_for
    }

    /// What all titles take on the disk.
    pub fn used(&self) -> u64 {
        self.shared.used()
    }

    /// The files of a title that is whole.
    pub fn media(&self, id: &str) -> Option<Media> {
        let title = self.shared.lock().titles.get(id).cloned()?;
        let dir = self.shared.dir.join(id);
        (title.state == State::Done).then(|| Media {
            file: dir.join(&title.file),
            subtitles: title
                .subtitles
                .iter()
                .map(|file| (file.clone(), dir.join(&file.file)))
                .collect(),
        })
    }

    /// A file that belongs to a title or to its show, like a picture.
    pub fn file(&self, id: &str, name: &str) -> Option<PathBuf> {
        let path = self.shared.dir.join(folder(id).ok()?).join(name);
        (Path::new(name).file_name() == Some(name.as_ref()) && path.is_file()).then_some(path)
    }

    /// The speeds that the server can convert a version to.
    pub fn qualities(source: &MediaSource) -> Vec<Quality> {
        quality::steps(source, None, None)
    }

    /// Puts titles at the end of the queue. One that is here in the same quality stays as it is.
    pub fn add(&self, wishes: Vec<Wish>) -> io::Result<()> {
        self.add_titles(wishes, None)
    }

    /// `show` is the one that keeps its next episodes here, if they come for that.
    fn add_titles(&self, wishes: Vec<Wish>, show: Option<&str>) -> io::Result<()> {
        self.shared.check_first()?;
        let result = wishes.into_iter().try_for_each(|wish| self.add_title(wish, show));
        self.shared.wake();
        result
    }

    fn add_title(&self, wish: Wish, show: Option<&str>) -> io::Result<()> {
        let id = folder(&wish.item.id)?.to_owned();
        let _busy = self.shared.reserve(&id);
        let (before, order, data) = {
            let mut inner = self.shared.lock();
            let is_same = |title: &Arc<Title>| {
                // Only a conversion has less than all tracks, and only who takes a single title chooses them.
                let has_choice = wish.quality.is_some() && (wish.audio.is_some() || wish.subtitle.is_some());
                let audio = title.audio.or(title.source.default_audio_stream_index);
                title.state != State::Failed
                    && title.quality == wish.quality
                    && wish.source_id.as_ref().is_none_or(|source| title.source.id == *source)
                    && (!has_choice || audio == wish.audio && title.subtitle == wish.subtitle)
            };
            // The user can have changed his mind about the show while the server was asked for its episodes.
            let is_unwanted = |show: &str| inner.parents.get(show).is_none_or(|show| show.keep.is_none());
            if show.is_some_and(is_unwanted) || inner.titles.get(&id).is_some_and(is_same) {
                return Ok(());
            }
            inner.cut(Some(&id));
            let last = inner.titles.values().map(|title| title.order).max();
            let mut data = wish.item.user_data.clone();
            if let Some(mark) = inner.marks.get(&id) {
                mark.show(&mut data);
            }
            (inner.titles.remove(&id), last.map_or(0, |last| last + 1), data)
        };
        let dir = self.shared.dir.join(&id);
        clear(&dir, before.as_ref().map_or("", |title| &title.file))?;
        self.shared.make_dir(&id)?;
        let title = Title {
            item: wish.item,
            source: MediaSource {
                id: wish.source_id.unwrap_or_default(),
                ..Default::default()
            },
            quality: wish.quality,
            audio: wish.audio,
            subtitle: wish.subtitle,
            order,
            is_kept: show.is_some(),
            seen: data.played.then(|| marks::last_watched(&data)),
            ..Default::default()
        };
        write(&dir.join(TITLE), &title)?;
        self.shared.lock().titles.insert(id, Arc::new(title));
        Ok(())
    }

    /// Keeps what a title belongs to. `order` is that of a playlist.
    pub fn add_parent(&self, item: Item, order: Vec<String>) -> io::Result<()> {
        self.shared.check_first()?;
        let id = folder(&item.id)?.to_owned();
        self.shared.change_parent(&id, |parent| {
            parent.item = item;
            parent.order = order;
        })
    }

    /// How many episodes of a show stay here that are not watched. `refill` does it.
    pub fn keep(&self, series: &Item, count: Option<usize>, quality: Option<Quality>) -> io::Result<()> {
        self.shared.check_first()?;
        let id = folder(&series.id)?.to_owned();
        self.shared.change_parent(&id, |parent| {
            parent.item = series.clone();
            parent.keep = count;
            parent.quality = quality;
        })?;
        if count.is_none() {
            self.shared.drop_parents()?;
        }
        Ok(())
    }

    /// No new episodes of a show come any more. The result is its name, if some would have come.
    pub fn end_keep(&self, id: &str) -> io::Result<Option<String>> {
        let Some(show) = self.parent(id).filter(|show| show.keep.is_some()) else {
            return Ok(None);
        };
        self.keep(&show.item, None, show.quality)?;
        Ok(Some(show.item.name.clone()))
    }

    /// Takes titles off the disk, and what they belong to if nothing else needs it. Marks stay until the server has them.
    /// A show that keeps its next episodes here goes on with that. It goes away with `remove_show`.
    pub fn remove(&self, ids: &[String]) -> io::Result<()> {
        self.shared.check_first()?;
        let mut result = Ok(());
        for id in ids {
            result = result.and(self.shared.take_away(id));
        }
        let result = result.and(self.shared.drop_parents());
        self.shared.wake();
        result
    }

    /// Takes a show off the disk with all its episodes, and no new ones come.
    pub fn remove_show(&self, id: &str) -> io::Result<()> {
        self.shared.check_first()?;
        let episodes: Vec<_> = {
            let mut inner = self.shared.lock();
            if let Some(show) = inner.parents.get_mut(id) {
                Arc::make_mut(show).keep = None;
            }
            let is_from = |title: &Arc<Title>| title.item.series_id.as_deref() == Some(id);
            let episodes = inner.titles.iter().filter(|(_, title)| is_from(title));
            episodes.map(|(id, _)| id.clone()).collect()
        };
        self.shared.save_parent(id).and(self.remove(&episodes))
    }

    /// Takes everything of this account off the disk, also its marks. What the store has not made itself stays.
    pub fn clear(self) -> io::Result<()> {
        self.shared.check_first()?;
        let (titles, parents) = {
            let mut inner = self.shared.lock();
            inner.cut(None);
            self.shared.has_ended.store(true, Ordering::Release);
            (std::mem::take(&mut inner.titles), std::mem::take(&mut inner.parents))
        };
        let titles = titles.iter().map(|(id, title)| (id, title.file.as_str()));
        let mut result = self.shared.drop_marks();
        for (id, file) in titles.chain(parents.keys().map(|id| (id, ""))) {
            let _busy = self.shared.reserve(id);
            result = result.and(clear(&self.shared.dir.join(id), file));
        }
        for name in [ACCOUNT, LOCK] {
            result = result.and(absent(fs::remove_file(self.shared.dir.join(name))));
        }
        let _ = fs::remove_dir(&self.shared.dir);
        result
    }

    pub fn stop(&self, id: &str) -> io::Result<()> {
        self.shared.check_first()?;
        {
            let mut inner = self.shared.lock();
            inner.cut(Some(id));
            if let Some(title) = inner.titles.get_mut(id).filter(|title| title.state == State::Waiting) {
                Arc::make_mut(title).state = State::Stopped;
            }
        }
        let result = self.shared.save(id);
        self.shared.wake();
        result
    }

    /// Goes on with a title that was stopped or has failed.
    pub fn go_on(&self, id: &str) -> io::Result<()> {
        self.shared.check_first()?;
        let result = self.shared.change(id, |title| {
            if title.state != State::Done {
                title.state = State::Waiting;
                title.problem.clear();
            }
        });
        self.shared.wake();
        result
    }

    /// Loads a title before all others.
    pub fn load_first(&self, id: &str) -> io::Result<()> {
        self.shared.check_first()?;
        {
            let mut inner = self.shared.lock();
            let first = inner.titles.values().map(|title| title.order).min();
            if let Some(title) = inner.titles.get_mut(id) {
                Arc::make_mut(title).order = first.unwrap_or_default() - 1;
            }
            if inner.running.as_ref().is_some_and(|(running, _)| running != id) {
                inner.cut(None);
            }
        }
        self.go_on(id)
    }

    /// Stops the whole queue without a change of its titles.
    pub fn stop_all(&self, is_stopped: bool) {
        let mut inner = self.shared.lock();
        inner.is_stopped = is_stopped;
        if is_stopped {
            inner.cut(None);
        }
        drop(inner);
        self.shared.wake();
    }

    pub fn is_stopped(&self) -> bool {
        self.shared.lock().is_stopped
    }

    /// The server that the titles come from. None while it does not answer.
    pub fn connect(&self, client: Option<&Client>) {
        let mut inner = self.shared.lock();
        inner.client = client.cloned();
        if client.is_none() {
            inner.cut(None);
        }
        drop(inner);
        self.shared.wake();
    }

    /// Whether this network may be used, for a phone that waits for Wi-Fi.
    pub fn allow_network(&self, is_allowed: bool) {
        let mut inner = self.shared.lock();
        inner.has_network = is_allowed;
        if !is_allowed {
            inner.cut(None);
        }
        drop(inner);
        self.shared.wake();
    }

    pub fn set_limit(&self, limit: Option<u64>) {
        self.shared.lock().limit = limit;
        self.shared.wake();
    }

    /// Keeps what the start without a server needs to know about the account.
    pub fn remember(&self, account: Account) -> io::Result<()> {
        if !self.shared.lock().has_folder {
            fs::create_dir_all(&self.shared.dir)?;
            self.shared.lock().has_folder = true;
        }
        write(&self.shared.dir.join(ACCOUNT), &account)?;
        self.shared.lock().account = account;
        Ok(())
    }

    /// For every show that keeps its next episodes here: takes the watched ones away, also those that the user has chosen,
    /// and adds new ones. An episode counts as watched if the server or this device says so.
    pub fn refill(&self, client: &Client) -> crate::api::Result<()> {
        let mut failure = None;
        for parent in self.parents() {
            let Some(count) = parent.keep.filter(|_| self.shared.lock().is_first) else {
                continue;
            };
            match self.refill_show(client, &parent, count) {
                Ok(()) | Err(Error::NotFound) => {}
                Err(error) if error.is_away() || error == Error::Unauthorized => return Err(error),
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }

    fn refill_show(&self, client: &Client, parent: &Parent, count: usize) -> crate::api::Result<()> {
        let episodes = client.episodes(&parent.item.id, None)?;
        let said = episodes.iter().map(|item| UserData {
            item_id: item.id.clone(),
            ..item.user_data.clone()
        });
        self.heard(&said.collect::<Vec<_>>());
        let (add, remove) = {
            let inner = self.shared.lock();
            let (add, mut remove) = refill(&episodes, &inner.titles, &inner.marks, count);
            remove.retain(|id| inner.playing.as_ref() != Some(id));
            (add, remove)
        };
        let wishes = add.into_iter().map(|item| Wish {
            item,
            quality: parent.quality,
            ..Default::default()
        });
        let added = self.add_titles(wishes.collect(), Some(&parent.item.id));
        let result = added.and_then(|()| self.remove(&remove));
        result.map_err(|error| Error::Refused(error.to_string()))
    }
}

/// The next episodes that are not watched, after the last watched one, and those here that were watched since they came.
fn refill(
    episodes: &[Item],
    titles: &BTreeMap<String, Arc<Title>>,
    marks: &BTreeMap<String, Mark>,
    count: usize,
) -> (Vec<Item>, Vec<String>) {
    let data = |item: &Item| {
        let mut data = item.user_data.clone();
        if let Some(mark) = marks.get(&item.id) {
            mark.show(&mut data);
        }
        data
    };
    let is_watched = |item: &Item| data(item).played;
    let is_special =
        |item: &Item| item.parent_index_number == Some(0) || item.location_type.as_deref() == Some("Virtual");
    let regular: Vec<_> = episodes.iter().filter(|item| !is_special(item)).collect();
    let next = regular.iter().rposition(|item| is_watched(item)).map_or(0, |at| at + 1);
    let next = regular[next..].iter().take(count);
    let next = next.filter(|item| !titles.contains_key(&item.id));
    // Somebody who takes a watched episode along wants to see it again.
    let is_old = |item: &&Item| {
        let is_new = |seen| !marks::is_same_time(seen, marks::last_watched(&data(item)));
        is_watched(item) && titles.get(&item.id).is_some_and(|title| title.seen.is_none_or(is_new))
    };
    (
        next.map(|item| (*item).clone()).collect(),
        episodes.iter().filter(is_old).map(|item| item.id.clone()).collect(),
    )
}

type Folders = (BTreeMap<String, Arc<Title>>, BTreeMap<String, Arc<Parent>>);

/// Reads what is on the disk. Only the window that looks after the downloads may tidy up there.
fn scan(dir: &Path, may_tidy: bool) -> Folders {
    let (mut titles, mut parents) = Folders::default();
    if may_tidy {
        drop_unfinished(dir);
    }
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        let Some(id) = name.to_str().filter(|name| folder(name).is_ok() && is_folder(&path)) else {
            continue;
        };
        let was_unfinished = may_tidy && drop_unfinished(&path);
        if let Some(title) = note::<Title>(&path.join(TITLE)) {
            let mut title = title.unwrap_or_else(|| lost_title(id, &path));
            let size = || fs::metadata(path.join(&title.file)).map(|file| file.len()).ok();
            if title.state == State::Done && size() != title.length {
                title.state = State::Failed;
                title.problem = texts!("The file is not there any more, or it is not whole.").to_owned();
            }
            titles.insert(id.to_owned(), Arc::new(title));
        } else if let Some(parent) = note::<Parent>(&path.join(PARENT)) {
            let parent = parent.unwrap_or_else(|| Parent {
                item: nameless(id),
                ..Default::default()
            });
            parents.insert(id.to_owned(), Arc::new(parent));
        } else if let Some(removed) = note::<Title>(&path.join(REMOVED)) {
            if may_tidy {
                let _ = clear(&path, &removed.unwrap_or_default().file);
            }
        } else if was_unfinished {
            let _ = fs::remove_dir(&path);
        }
    }
    (titles, parents)
}

/// None if there is no such file, and nothing in it if it cannot be read.
fn note<T: DeserializeOwned>(path: &Path) -> Option<Option<T>> {
    match fs::read(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        data => Some(data.ok().and_then(|data| serde_json::from_slice(&data).ok())),
    }
}

fn nameless(id: &str) -> Item {
    serde_json::from_value(serde_json::json!({"Id": id, "Name": id})).unwrap_or_default()
}

/// A title whose notes cannot be read. The user can remove it or load it again.
fn lost_title(id: &str, dir: &Path) -> Title {
    let film = |file: fs::DirEntry| {
        let name = file.file_name().into_string().ok()?;
        let name = name.strip_suffix(".part").unwrap_or(&name);
        is_plain(name.strip_prefix("file.")?).then_some((file.metadata().ok()?.len(), name.to_owned()))
    };
    let files = fs::read_dir(dir).into_iter().flatten().flatten().filter_map(film);
    Title {
        item: nameless(id),
        // The user can have put subtitles next to it.
        file: files.max().map(|(_, name)| name).unwrap_or_default(),
        state: State::Failed,
        problem: texts!("The notes about this title cannot be read.").to_owned(),
        ..Default::default()
    }
}

fn is_plain(ending: &str) -> bool {
    !ending.is_empty() && ending.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Whether the store gives this name to a file of a title or a show. `film` is the name of the video.
fn is_ours(name: &str, film: &str) -> bool {
    let has_number = |before: &str, after: fn(&str) -> bool| {
        name.strip_prefix(before).is_some_and(|rest| {
            let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            end > 0 && after(&rest[end..])
        })
    };
    matches!(
        name,
        TITLE | PARENT | REMOVED | "Primary" | "Thumb" | "Logo" | "Backdrop"
    ) || !film.is_empty() && (name == film || name == part_name(film))
        || has_number("Chapter", str::is_empty)
        || has_number("seek-", |rest| rest == ".jpg")
        || has_number("subtitles-", |rest| rest.strip_prefix('.').is_some_and(is_plain))
        || unfinished(name).is_some_and(|name| is_ours(name, ""))
}

/// The name of the file that `write_atomic` was about to make.
fn unfinished(name: &str) -> Option<&str> {
    let is_number = |text: &str| text.parse::<u64>().is_ok();
    let (name, count) = name.strip_suffix(".tmp")?.rsplit_once('.')?;
    let (name, process) = name.rsplit_once('.')?;
    (is_number(count) && is_number(process)).then_some(name)
}

/// Removes what `write_atomic` has left behind when the app ended, and says whether there was something.
fn drop_unfinished(dir: &Path) -> bool {
    let is_ours = |name: &str| is_ours(name, "") || matches!(name, ACCOUNT | MARKS | PROBE);
    let files = fs::read_dir(dir).into_iter().flatten().flatten();
    let files = files.filter(|file| file.file_name().to_str().and_then(unfinished).is_some_and(is_ours));
    let files: Vec<_> = files.collect();
    for file in &files {
        let _ = fs::remove_file(file.path());
    }
    !files.is_empty()
}

fn absent(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Takes away what the store has made in a folder, and the folder if nothing else is in it. `film` is the name of the video.
fn clear(dir: &Path, film: &str) -> io::Result<()> {
    if !is_folder(dir) {
        return Ok(());
    }
    for name in [TITLE, PARENT] {
        absent(fs::rename(dir.join(name), dir.join(REMOVED)))?;
    }
    let files = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    let is_ours = |file: &fs::DirEntry| {
        let is_file = !file.file_type().is_ok_and(|kind| kind.is_dir());
        let name = file.file_name();
        is_file && name.to_str().is_some_and(|name| name != REMOVED && is_ours(name, film))
    };
    let mut result = Ok(());
    for file in files.iter().filter(|file| is_ours(file)) {
        result = result.and(absent(fs::remove_file(file.path())));
    }
    result?;
    absent(fs::remove_file(dir.join(REMOVED)))?;
    let _ = fs::remove_dir(dir);
    Ok(())
}

#[cfg(test)]
mod tests;
