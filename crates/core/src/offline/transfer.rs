//! The worker that loads one title after the other.

use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use jfc_text::{t, texts};
use sha2::{Digest, Sha256};

use super::{
    Inner, LOCK, Parent, Pieces, RESERVE, Shared, State, SubtitleOnDisk, TITLE, Title, WaitsFor, absent, folder,
    is_full, is_plain, is_taken, lock_file, part_name, write,
};
use crate::api::{Client, Error, ImageKind, ImageOptions, Item, Part, PlaybackRequest, Speed};
use crate::store::write_atomic;

/// Seconds before the next try after a lost connection.
const WAITS: [u64; 6] = [1, 2, 4, 8, 15, 60];
/// Until the room on the disk is looked at again, or a server that has answered with an error twice. A change by the user
/// ends it.
const LONG_WAIT: Duration = Duration::from_secs(60);
/// Until this window looks again whether the other one has ended.
const NEXT_LOOK: Duration = Duration::from_secs(5);
/// How often a server that answers with an error is asked for the same part.
const TRIES: usize = 5;
/// Some disks have a largest size for a file. None is smaller than this, so a smaller file that does not fit means that the
/// disk is full.
const SMALLEST_LIMIT: u64 = (2 << 30) - 1;
/// The preview of the player is 256 points wide. The server makes pictures for it that are 320 wide if nobody changes that.
const SEEK_WIDTH: u32 = 320;
const SPEED_WINDOW: Duration = Duration::from_secs(15);

const OTHER_FILE: &str = texts!("The server sent another file than before.");
const OTHER_SERVER: &str = texts!("Something else answers in place of the server.");

/// How far the title is that loads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub id: String,
    pub loaded: u64,
    /// For a conversion it is an estimate.
    pub total: Option<u64>,
    pub bytes_per_second: u64,
}

impl Progress {
    pub fn percent(&self) -> Option<f64> {
        let total = self.total.filter(|total| *total > 0)?;
        Some((self.loaded as f64 / total as f64 * 100.).min(100.))
    }

    pub fn seconds_left(&self) -> Option<u64> {
        self.total?
            .saturating_sub(self.loaded)
            .checked_div(self.bytes_per_second)
    }
}

/// Why a transfer has ended before the title was whole.
#[derive(Debug)]
enum End {
    /// By the app. Nothing to do for the worker.
    Cut,
    /// The server has another file than the one that is here in part.
    Changed,
    /// The server does not answer. It goes on when it does.
    Lost(String),
    /// Something is wrong that can be over soon, and what to wait for. After a few tries it is `Never`.
    Failed(WaitsFor, String),
    Never(String),
    /// The server does not know the session any more.
    SignedOut(String),
    Disk(io::Error),
    Room,
    Limit,
    Folder,
}

impl From<Error> for End {
    fn from(error: Error) -> Self {
        let text = error.to_string();
        match error {
            _ if error.is_away() => Self::Lost(text),
            // It has too much to do.
            Error::Server { status: 429, .. } => Self::Lost(text),
            Error::Unauthorized => Self::SignedOut(text),
            Error::Server { status: 500.., .. } | Error::Unreadable(_) => Self::Failed(WaitsFor::Server, text),
            _ => Self::Never(text),
        }
    }
}

impl From<io::Error> for End {
    fn from(error: io::Error) -> Self {
        Self::Disk(error)
    }
}

/// Whether the disk cannot hold a file that has got as large as `size`. Windows says that the disk is full then.
pub(super) fn is_too_large(error: &io::Error, size: u64, free: Option<u64>) -> bool {
    let has_room = free.is_some_and(|free| free > RESERVE);
    error.kind() == ErrorKind::FileTooLarge || is_full(error) && has_room && size >= SMALLEST_LIMIT
}

/// A title that loads, with its own connections.
struct Run<'a> {
    shared: &'a Shared,
    client: Client,
    id: String,
    dir: PathBuf,
    /// How much of the file was there at the start.
    start: u64,
    /// Bytes and time of the last seconds.
    recent: VecDeque<(Instant, u64)>,
}

impl Shared {
    pub(super) fn work(&self) {
        let (mut tries, mut errors) = (0, 0);
        let mut last = String::new();
        // The server itself has answered since the last try.
        let mut is_there = false;
        // Somebody else has loaded something since the notes were read.
        let mut is_old = false;
        while !self.has_ended.load(Ordering::Acquire) {
            if !self.take_over() {
                let asked = self.lock().asked;
                self.wait(asked, Some(NEXT_LOOK));
                continue;
            }
            let (asked, next) = self.next();
            let Some((id, client)) = next else {
                self.wait(asked, None);
                continue;
            };
            // Another computer can use the same folder, and the queue that had this account before may not have ended yet.
            let hold = lock_file(&self.dir.join(LOCK));
            if hold.as_ref().is_some_and(is_taken) {
                let mut inner = self.lock();
                (inner.running, inner.waits_for) = (None, WaitsFor::OtherWindow);
                drop(inner);
                self.tell();
                self.wait(asked, Some(NEXT_LOOK));
                is_old = true;
                continue;
            }
            if std::mem::take(&mut is_old) {
                self.lock().running = None;
                self.read_again();
                continue;
            }
            let session = client.session();
            let mut run = Run {
                shared: self,
                dir: self.dir.join(&id),
                client,
                id,
                start: 0,
                recent: VecDeque::new(),
            };
            if last != run.id {
                (errors, is_there) = (0, false);
                last.clone_from(&run.id);
            }
            run.start = run.loaded();
            let end = run.load();
            if run.loaded() > run.start {
                (tries, errors) = (0, 0);
            }
            let end = end.map_err(|end| run.judge(end, errors, &mut is_there));
            drop(hold);
            let (mut wait, mut note) = (None, None);
            {
                let mut inner = self.lock();
                let end = match end {
                    Err(_) if run.client.is_closed() => Err(End::Cut),
                    end => end,
                };
                if inner.running.as_ref().is_some_and(|(id, _)| *id == run.id) {
                    inner.running = None;
                }
                match end {
                    Ok(()) => (tries, errors) = (0, 0),
                    Err(End::Cut | End::Changed | End::Disk(_)) => {}
                    Err(End::Never(problem)) => {
                        note = Some((State::Failed, problem));
                        (tries, errors) = (0, 0);
                    }
                    Err(End::Lost(problem)) => {
                        inner.waits_for = WaitsFor::Server;
                        note = Some((State::Waiting, problem));
                        wait = Some(Duration::from_secs(WAITS[tries.min(WAITS.len() - 1)]));
                        (tries, errors) = (tries + 1, 0);
                    }
                    Err(End::Failed(reason, problem)) => {
                        inner.waits_for = reason;
                        note = Some((State::Waiting, problem));
                        wait = Some(if errors == 0 { Duration::from_secs(1) } else { LONG_WAIT });
                        errors += 1;
                    }
                    Err(End::SignedOut(problem)) => {
                        // Until `connect` brings another session.
                        if inner.client.as_ref().is_some_and(|client| client.session() == session) {
                            inner.client = None;
                        }
                        note = Some((State::Waiting, problem));
                    }
                    Err(End::Room) => (inner.waits_for, wait) = (WaitsFor::Room, Some(LONG_WAIT)),
                    Err(End::Limit) => (inner.waits_for, wait) = (WaitsFor::Limit, Some(LONG_WAIT)),
                    Err(End::Folder) => (inner.waits_for, wait) = (WaitsFor::Folder, Some(LONG_WAIT)),
                }
                if let Some((state, problem)) = &note
                    && let Some(title) = inner.titles.get_mut(&run.id)
                {
                    let title = Arc::make_mut(title);
                    (title.state, title.problem) = (*state, problem.clone());
                }
            }
            if note.is_some() {
                let _ = self.save(&run.id);
            }
            self.tell();
            if wait.is_some() {
                self.wait(asked, wait);
            }
        }
    }

    /// Until the app asks for something, or for `most`.
    fn wait(&self, asked: u64, most: Option<Duration>) {
        let is_idle = |inner: &mut Inner| inner.asked == asked && !self.has_ended.load(Ordering::Acquire);
        let inner = self.lock();
        match most {
            Some(most) => drop(self.wake.wait_timeout_while(inner, most, is_idle)),
            None => drop(self.wake.wait_while(inner, is_idle)),
        }
    }

    /// What the app has asked for so far, and the first title that waits if something may load.
    fn next(&self) -> (u64, Option<(String, Client)>) {
        let is_limited = self.lock().limit.is_some();
        let used = if is_limited { self.used() } else { 0 };
        let mut inner = self.lock();
        let waiting = inner.titles.iter().filter(|(_, title)| title.state == State::Waiting);
        let first = waiting.min_by_key(|(_, title)| title.order).map(|(id, _)| id.clone());
        let is_over = inner.limit.is_some_and(|limit| used >= limit);
        inner.waits_for = match &first {
            None => WaitsFor::Nothing,
            Some(_) if inner.is_stopped => WaitsFor::User,
            Some(_) if inner.client.is_none() => WaitsFor::Server,
            Some(_) if !inner.has_network => WaitsFor::Network,
            Some(_) if is_over => WaitsFor::Limit,
            Some(_) => WaitsFor::Nothing,
        };
        let may_load = inner.waits_for == WaitsFor::Nothing && !self.has_ended.load(Ordering::Acquire);
        let id = first.filter(|_| may_load);
        let client = inner.client.as_ref();
        let client = client.map(|client| client.for_files(self.setup.silence));
        inner.running = id.zip(client);
        inner.progress = Progress {
            id: inner.running.as_ref().map(|(id, _)| id.clone()).unwrap_or_default(),
            ..Default::default()
        };
        (inner.asked, inner.running.clone())
    }
}

impl Run<'_> {
    /// What of the file is here, to see whether a try has got further. A half piece of a conversion does not count.
    fn loaded(&self) -> u64 {
        let title = self.shared.lock().titles.get(&self.id).cloned();
        title.map_or(0, |title| match title.quality {
            None => self.size_of_part(&title),
            Some(_) => title.pieces.as_ref().map_or(0, |pieces| pieces.bytes),
        })
    }

    fn size_of_part(&self, title: &Title) -> u64 {
        fs::metadata(self.dir.join(part_name(&title.file))).map_or(0, |part| part.len())
    }

    /// What an end means for the queue, after a look at the disk and at the server. Something else can have answered in
    /// place of the server until a moment ago. So a refusal is final only if the server `is_there` before and after it.
    fn judge(&self, end: End, errors: usize, is_there: &mut bool) -> End {
        let was_there = std::mem::take(is_there);
        let is_last = |tries| errors + 1 >= tries;
        let end = match end {
            End::Disk(error) => {
                return match self.judge_disk(&error) {
                    End::Failed(_, text) if is_last(TRIES) => End::Never(text),
                    end => end,
                };
            }
            End::Changed => End::Failed(WaitsFor::Server, OTHER_FILE.to_owned()),
            end => end,
        };
        let (End::Never(text) | End::SignedOut(text) | End::Failed(_, text)) = &end else {
            return end;
        };
        let text = text.clone();
        if matches!(end, End::Failed(..)) && !is_last(TRIES - 1) {
            return end;
        }
        *is_there = self.shared.is_there(&self.client);
        match end {
            _ if !*is_there => End::Lost(text),
            _ if !was_there => End::Failed(WaitsFor::Server, text),
            End::Failed(..) => End::Never(text),
            end => end,
        }
    }

    fn judge_disk(&self, error: &io::Error) -> End {
        let size = self.title().map_or(0, |title| self.size_of_part(&title));
        if is_too_large(error, size, (self.shared.setup.free)(&self.dir)) {
            return End::Never(texts!("This disk cannot hold a file of this size.").to_owned());
        }
        if is_full(error) {
            return End::Room;
        }
        match self.shared.try_folder() {
            Ok(()) => End::Failed(
                WaitsFor::Folder,
                t!("The file cannot be saved: %{error}.", error = error),
            ),
            Err(error) if is_full(&error) => End::Room,
            Err(_) => End::Folder,
        }
    }

    /// Changes the title, unless the app has taken it away meanwhile.
    fn change(&self, change: impl FnOnce(&mut Title)) -> Result<(), End> {
        self.change_in_memory(change)?;
        Ok(self.shared.save(&self.id)?)
    }

    fn change_in_memory(&self, change: impl FnOnce(&mut Title)) -> Result<(), End> {
        let mut inner = self.shared.lock();
        if self.client.is_closed() {
            return Err(End::Cut);
        }
        if let Some(title) = inner.titles.get_mut(&self.id) {
            change(Arc::make_mut(title));
        }
        Ok(())
    }

    fn title(&self) -> Result<Arc<Title>, End> {
        let inner = self.shared.lock();
        let title = inner.titles.get(&self.id).filter(|_| !self.client.is_closed());
        title.cloned().ok_or(End::Cut)
    }

    /// Writes how much of the title is here, for `Progress`.
    fn count(&mut self, loaded: u64, total: Option<u64>) {
        let now = Instant::now();
        self.recent.push_back((now, loaded));
        while self.recent.len() > 2 && now - self.recent[0].0 > SPEED_WINDOW {
            self.recent.pop_front();
        }
        let (start, before) = self.recent[0];
        let seconds = (now - start).as_secs_f64();
        let mut inner = self.shared.lock();
        if self.client.is_closed() {
            return;
        }
        let progress = &mut inner.progress;
        (progress.loaded, progress.total) = (loaded, total);
        if seconds >= 1. {
            progress.bytes_per_second = (loaded.saturating_sub(before) as f64 / seconds) as u64;
        }
        let speed = progress.bytes_per_second * 8;
        drop(inner);
        if speed > 0 {
            self.client.line().note(Speed::AtLeast(speed));
        }
        self.shared.tell();
    }

    /// Ends the transfer if `more` bytes do not fit.
    fn check_room(&self, more: u64) -> Result<(), End> {
        if (self.shared.setup.free)(&self.dir).is_some_and(|free| free < more + RESERVE) {
            return Err(End::Room);
        }
        let limit = self.shared.lock().limit;
        if limit.is_some_and(|limit| self.shared.used() + more > limit) {
            return Err(End::Limit);
        }
        Ok(())
    }

    fn load(&mut self) -> Result<(), End> {
        match self.load_title() {
            // Now the title is as new.
            Err(End::Changed) => self.load_title(),
            end => end,
        }
    }

    fn load_title(&mut self) -> Result<(), End> {
        self.shared.make_dir(&self.id)?;
        let mut title = self.title()?;
        let mut files = title
            .subtitles
            .iter()
            .map(|file| &file.file)
            .chain(title.pictures.values());
        if !title.has_details || files.any(|file| !self.dir.join(file).is_file()) {
            self.load_details()?;
            title = self.title()?;
        }
        let file = self.dir.join(&title.file);
        let part = self.dir.join(part_name(&title.file));
        let size = |path: &Path| fs::metadata(path).map(|file| file.len()).ok();
        // The app can have ended right after the last step.
        let whole = match &title.pieces {
            Some(pieces) => (pieces.done == pieces.count).then_some(pieces.bytes),
            None => title.length,
        };
        if whole.is_none() || size(&file) != whole {
            let missing = title.expected_size().map(|total| total.saturating_sub(self.loaded()));
            self.check_room(missing.unwrap_or_default())?;
            match title.quality {
                None => self.load_original(&title, &part)?,
                Some(_) => self.load_conversion(&title, &part)?,
            }
            fs::rename(&part, &file)?;
        }
        self.finish(size(&file).unwrap_or_default())
    }

    /// The title is whole. It says so when that is on the disk, because it plays without the server then.
    fn finish(&self, size: u64) -> Result<(), End> {
        let finish = |title: &mut Title| {
            title.length = Some(size);
            title.state = State::Done;
            title.problem.clear();
        };
        let _busy = self.shared.reserve(&self.id);
        let mut title = Title::clone(&*self.title()?);
        finish(&mut title);
        write(&self.dir.join(TITLE), &title)?;
        self.change_in_memory(finish)
    }

    /// Forgets what is here, because the server has another file now. Its tracks and pictures can be others too.
    fn start_again(&self, part: &Path) -> Result<(), End> {
        absent(fs::remove_file(part))?;
        self.change(|title| {
            title.has_details = false;
            (title.length, title.changed, title.pieces) = Default::default();
        })?;
        Err(End::Changed)
    }

    fn load_original(&mut self, title: &Title, path: &Path) -> Result<(), End> {
        let mut file = OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
        let size = file.metadata()?.len();
        // After a power cut the last stride can be garbage, although the length is right.
        let start = if title.is_checked {
            size
        } else {
            size.saturating_sub(self.shared.setup.stride)
        };
        if start > 0 {
            file.sync_data()?;
        }
        let is_known = title.length.is_some() || title.changed.is_some();
        let is_other = |part: &Part| {
            let has_other_length = part.total.is_some() && part.total != title.length;
            is_known && (has_other_length || part.changed != title.changed)
        };
        let mut part = self.ask_original(title, start)?;
        if is_other(&part) || !part.is_right {
            if !self.shared.is_there(&self.client) {
                return Err(End::Lost(OTHER_SERVER.to_owned()));
            }
            // The server can be back since that answer.
            part = self.ask_original(title, start)?;
        }
        if is_other(&part) {
            drop(file);
            return self.start_again(path);
        }
        if part.start != size {
            file.set_len(part.start)?;
        }
        self.start = part.start;
        self.change_in_memory(|title| title.is_checked = true)?;
        file.seek(SeekFrom::End(0))?;
        let total = part.total.or(title.expected_size());
        if (total, &part.changed) != (title.length, &title.changed) {
            self.change(|title| (title.length, title.changed) = (total, part.changed.clone()))?;
        }
        let loaded = self.copy(&mut part.body, &mut file, part.start, total)?;
        file.sync_all()?;
        match total {
            Some(total) if loaded < total => Err(End::Lost(texts!("The connection ended too early.").to_owned())),
            Some(total) if loaded > total => {
                file.set_len(0)?;
                Err(End::Failed(WaitsFor::Server, OTHER_FILE.to_owned()))
            }
            _ => Ok(()),
        }
    }

    fn ask_original(&self, title: &Title, start: u64) -> Result<Part, End> {
        match self.client.original(&title.source.id, start) {
            // The title is there, and the disk with its file is not.
            Err(Error::NotFound) if self.client.item(&self.id).is_ok() => {
                let text = texts!("The server cannot read the file of this title.");
                Err(End::Failed(WaitsFor::Server, text.to_owned()))
            }
            part => Ok(part?),
        }
    }

    /// Returns the size of the file. The disk has all of it but the last stride.
    fn copy(&mut self, from: &mut dyn Read, to: &mut File, start: u64, total: Option<u64>) -> Result<u64, End> {
        let stride = self.shared.setup.stride;
        let mut buffer = vec![0; 128 << 10];
        let (mut loaded, mut told, mut synced) = (start, None::<Instant>, start);
        self.count(loaded, total);
        loop {
            let most = buffer.len().min((synced + stride - loaded) as usize);
            let read = from.read(&mut buffer[..most]);
            if self.client.is_closed() {
                return Err(End::Cut);
            }
            let read = read.map_err(|error| End::Lost(t!("The connection was lost: %{error}.", error = error)))?;
            if read == 0 {
                self.count(loaded, total);
                return Ok(loaded);
            }
            to.write_all(&buffer[..read])?;
            loaded += read as u64;
            if loaded == synced + stride {
                to.sync_data()?;
                synced = loaded;
                self.check_room(0)?;
            }
            if told.is_none_or(|told| told.elapsed() >= Duration::from_millis(500)) {
                told = Some(Instant::now());
                self.count(loaded, total);
            }
        }
    }

    fn load_conversion(&mut self, title: &Title, path: &Path) -> Result<(), End> {
        let request = self.conversion(title);
        let info = self.client.playback_info(&title.item.id, &request)?;
        let source = info.media_sources.iter().find(|source| source.id == title.source.id);
        let source = source.ok_or_else(no_version)?;
        if source.is_direct() {
            return Err(End::Never(texts!("The server does not convert this title.").to_owned()));
        }
        let address = self.client.stream_url(&title.item, source, &info.play_session_id)?.url;
        let result = self.load_pieces(title, path, &address, source.size);
        // The server would go on with it for a while.
        let _ = self.client.apart().stop_transcode(&info.play_session_id);
        result
    }

    fn conversion(&self, title: &Title) -> PlaybackRequest {
        PlaybackRequest {
            media_source_id: Some(title.source.id.clone()),
            audio_stream_index: title.audio,
            subtitle_stream_index: Some(title.subtitle.unwrap_or(-1)),
            max_bitrate: title.quality.map(|quality| quality.max_bitrate(None)),
            is_converted: true,
            ..Default::default()
        }
    }

    fn load_pieces(&mut self, title: &Title, path: &Path, address: &str, size: Option<i64>) -> Result<(), End> {
        let pieces = self.client.pieces(address)?;
        let list = format!("{size:?}\n{}", pieces.lengths.join("\n"));
        let list = format!("{:x}", Sha256::digest(list));
        let count = pieces.addresses.len();
        let is_same = |state: &Pieces| state.list == list && state.count == count;
        if title.pieces.as_ref().is_some_and(|state| !is_same(state)) {
            return self.start_again(path);
        }
        let mut options = OpenOptions::new();
        let mut file = options.create(true).truncate(false).read(true).write(true).open(path)?;
        let known = title.pieces.clone();
        let mut state = match known {
            Some(state) if file.metadata()?.len() >= state.bytes => state,
            _ => Pieces {
                list,
                count,
                ..Default::default()
            },
        };
        self.start = state.bytes;
        // After the last complete piece there can be a half one.
        file.set_len(state.bytes)?;
        file.seek(SeekFrom::End(0))?;
        // The first piece of a new run of the server has sound from before its start. The one before is asked for again,
        // so that this is in a piece that nobody needs.
        let first = if state.done < count {
            state.done.saturating_sub(1)
        } else {
            count
        };
        let mut is_over = false;
        for (n, piece) in pieces.addresses.iter().enumerate().skip(first) {
            let (length, mut body) = self.client.piece(piece).map_err(|error| self.judge_piece(error))?;
            if n < state.done {
                let read = io::copy(&mut body, &mut io::sink());
                read.map_err(|error| End::Lost(t!("The connection was lost: %{error}.", error = error)))?;
                continue;
            }
            let expected = match state.done as u64 {
                0 => title.expected_size(),
                done => Some(state.bytes / done * count as u64),
            };
            self.check_room(length.unwrap_or_default())?;
            let end = self.copy(&mut body, &mut file, state.bytes, expected)?;
            let size = end - state.bytes;
            if size == 0 || length.is_some_and(|length| length != size) {
                return Err(End::Lost(texts!("The connection ended too early.").to_owned()));
            }
            if size % PACKET as u64 != 0 {
                let text = texts!("The server has stopped in the middle of the conversion.");
                return Err(End::Failed(WaitsFor::Server, text.to_owned()));
            }
            let mut start = vec![0; size.min(64 << 10) as usize];
            file.seek(SeekFrom::Start(state.bytes))?;
            file.read_exact(&mut start)?;
            file.seek(SeekFrom::End(0))?;
            let time = first_picture(&start);
            if is_repeated(state.time, time) {
                is_over = true;
                file.set_len(state.bytes)?;
                file.seek(SeekFrom::End(0))?;
                continue;
            }
            if is_over {
                let text = texts!("The server left out a part of the video.");
                return Err(End::Failed(WaitsFor::Server, text.to_owned()));
            }
            // First the piece, then the note that it is there.
            file.sync_data()?;
            (state.done, state.bytes, state.time) = (n + 1, end, time.or(state.time));
            self.change(|title| title.pieces = Some(state.clone()))?;
        }
        state.done = count;
        self.change(|title| title.pieces = Some(state))
    }

    /// The server makes a piece when it is asked for it. If that takes too long every time, it cannot do it.
    fn judge_piece(&self, error: Error) -> End {
        if error.is_late() && self.shared.is_there(&self.client) {
            let text = texts!("The server is too slow for this conversion.");
            return End::Failed(WaitsFor::Server, text.to_owned());
        }
        error.into()
    }

    /// Everything that belongs to the title but its file. What the server does not have is left out.
    fn load_details(&mut self) -> Result<(), End> {
        let mut title = Title::clone(&*self.title()?);
        let client = self.client.clone();
        title.item = client.item(&title.item.id)?;
        if !title.item.can_download {
            return Err(End::Never(
                texts!("Your account may not download this title.").to_owned(),
            ));
        }
        // So nobody takes away the show that it belongs to.
        self.change_in_memory(|now| now.item = title.item.clone())?;
        title.subtitles.clear();
        let wanted = std::mem::take(&mut title.source.id);
        let mut sources = title.item.media_sources.iter();
        let source = sources.find(|source| wanted.is_empty() || source.id == wanted).cloned();
        title.source = source.ok_or_else(no_version)?;
        let mut size = 0;
        title.pictures = self.save_pictures(&self.id, &title.item, &mut size)?;
        let subtitles = match title.quality {
            None => client.external_subtitles(&title.item.id, &title.source),
            // Which ones come as files depends on the conversion.
            Some(_) => {
                let info = client.playback_info(&title.item.id, &self.conversion(&title))?;
                let mut sources = info.media_sources.iter();
                let source = sources.find(|source| source.id == title.source.id);
                client.external_subtitles(&title.item.id, source.ok_or_else(no_version)?)
            }
        };
        for (n, file) in subtitles.into_iter().enumerate() {
            let ending = file.url.rsplit_once('.').map(|(_, ending)| ending);
            let name = format!(
                "subtitles-{n}.{}",
                ending.filter(|ending| is_plain(ending)).unwrap_or("srt")
            );
            if self.save(&self.id, &name, &file.url, &mut size)? {
                title.subtitles.push(SubtitleOnDisk {
                    index: file.index,
                    file: name,
                    title: file.title,
                    language: file.language,
                });
            }
        }
        let widths = title.item.trickplay.get(&title.source.id);
        let widths = widths.into_iter().flat_map(|widths| widths.values());
        title.seek = widths.min_by_key(|info| info.width.abs_diff(SEEK_WIDTH)).cloned();
        if let Some(info) = &title.seek {
            let pictures = info.tile_width.saturating_mul(info.tile_height).max(1);
            for n in 0..info.thumbnail_count.div_ceil(pictures) {
                let at = f64::from(n) * f64::from(pictures) * f64::from(info.interval) / 1000.;
                if let Some(sheet) = client.trickplay_tile(&title.item.id, &title.source.id, info, at) {
                    self.save(&self.id, &format!("seek-{n}.jpg"), &sheet.url, &mut size)?;
                }
            }
        }
        title.segments = client.segments(&title.item.id)?;
        if title.item.has_lyrics {
            title.lyrics = client.lyrics(&title.item.id)?;
        }
        self.load_parents(&title.item)?;
        let ending = match title.quality {
            Some(_) => "ts",
            None => title.source.container.split(',').next().unwrap_or_default(),
        };
        let before = std::mem::replace(
            &mut title.file,
            format!("file.{}", if is_plain(ending) { ending } else { "bin" }),
        );
        if !before.is_empty() && before != title.file {
            for name in [part_name(&before), before] {
                absent(fs::remove_file(self.dir.join(name)))?;
            }
        }
        title.has_details = true;
        title.extras = size;
        self.change(|now| {
            (title.state, title.order, title.is_kept) = (now.state, now.order, now.is_kept);
            *now = title;
        })
    }

    /// Saves a small file in the folder of a title or a show. False if the server does not have it.
    fn save(&self, id: &str, name: &str, url: &str, size: &mut u64) -> Result<bool, End> {
        let data = match self.client.fetch(url) {
            Err(Error::NotFound | Error::Server { status: 400..=501, .. }) => return Ok(false),
            data => data?,
        };
        if is_page(&data) {
            let is_there = self.shared.is_there(&self.client);
            return is_there.then_some(false).ok_or(End::Lost(OTHER_SERVER.to_owned()));
        }
        let _busy = self.shared.reserve(id);
        if self.client.is_closed() {
            return Err(End::Cut);
        }
        write_atomic(&self.shared.dir.join(id).join(name), &data)?;
        *size += data.len() as u64;
        Ok(true)
    }

    fn save_pictures(&self, id: &str, item: &Item, size: &mut u64) -> Result<BTreeMap<String, String>, End> {
        let tag = |kind: &str| item.image_tags.get(kind).cloned();
        let mut wanted = vec![
            (ImageKind::Primary, None, tag("Primary"), 800),
            (ImageKind::Thumb, None, tag("Thumb"), 800),
            (ImageKind::Logo, None, tag("Logo"), 800),
            (
                ImageKind::Backdrop,
                None,
                item.backdrop_image_tags.first().cloned(),
                1920,
            ),
        ];
        let chapters = item.chapters.iter().enumerate();
        wanted
            .extend(chapters.map(|(n, chapter)| (ImageKind::Chapter, Some(n as u32), chapter.image_tag.clone(), 400)));
        let mut pictures = BTreeMap::new();
        for (kind, index, tag, max_width) in wanted.into_iter().filter(|(_, _, tag, _)| tag.is_some()) {
            let options = ImageOptions {
                tag,
                index,
                max_width: Some(max_width),
                quality: Some(90),
                ..Default::default()
            };
            let name = index.map_or_else(|| format!("{kind:?}"), |index| format!("{kind:?}{index}"));
            let url = self.client.image_url(&item.id, kind, &options)?;
            if self.save(id, &name, &url, size)? {
                pictures.insert(name.clone(), name);
            }
        }
        Ok(pictures)
    }

    /// The show and the season of an episode, the album of a song, and the pictures of a playlist.
    fn load_parents(&self, item: &Item) -> Result<(), End> {
        let known = self.shared.lock().parents.clone();
        let mut ids: Vec<_> = [&item.series_id, &item.season_id, &item.album_id]
            .into_iter()
            .flatten()
            .collect();
        ids.extend(
            known
                .iter()
                .filter(|(_, parent)| parent.order.contains(&item.id))
                .map(|(id, _)| id),
        );
        for id in ids {
            let is_here = known.get(id).is_some_and(|parent| parent.has_details);
            let Some(name) = folder(id).ok().filter(|_| !is_here) else {
                continue;
            };
            let parent = match self.client.item(id) {
                Err(Error::NotFound) => continue,
                parent => parent?,
            };
            self.change_parent(name, |known| known.item = parent.clone())?;
            let pictures = self.save_pictures(name, &parent, &mut 0)?;
            self.change_parent(name, |known| (known.pictures, known.has_details) = (pictures, true))?;
        }
        Ok(())
    }

    fn change_parent(&self, id: &str, change: impl FnOnce(&mut Parent)) -> Result<(), End> {
        {
            let mut inner = self.shared.lock();
            if self.client.is_closed() {
                return Err(End::Cut);
            }
            change(Arc::make_mut(inner.parents.entry(id.to_owned()).or_default()));
        }
        Ok(self.shared.save_parent(id)?)
    }
}

/// A page for a browser, like the one of a network that wants a sign-in first.
fn is_page(data: &[u8]) -> bool {
    let start = data.trim_ascii_start();
    let starts_with = |text: &str| {
        start
            .get(..text.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(text.as_bytes()))
    };
    starts_with("<!doctype html") || starts_with("<html")
}

/// The size of the parts of a transport stream.
const PACKET: usize = 188;

/// When the first picture of a piece is shown, in 1/90000 seconds. A piece is an MPEG transport stream, and the first
/// packet of a picture has its time.
fn first_picture(piece: &[u8]) -> Option<u64> {
    let is_start = |packet: &&[u8; PACKET]| packet[0] == 0x47 && packet[1] & 0x40 != 0;
    let (packets, _) = piece.as_chunks();
    packets.iter().filter(is_start).find_map(|packet| {
        let before = if packet[3] & 0x20 != 0 {
            5 + usize::from(packet[4])
        } else {
            4
        };
        let &[0, 0, 1, 0xe0..=0xef, _, _, _, flags, _, a, b, c, d, e, ..] = packet.get(before..)? else {
            return None;
        };
        let [a, b, c, d, e] = [a, b, c, d, e].map(u64::from);
        (flags & 0x80 != 0).then_some((a >> 1 & 7) << 30 | b << 22 | (c >> 1) << 15 | d << 7 | e >> 1)
    })
}

/// The list goes on to the end of the longest track. If that is behind the last picture, the server has no piece for the
/// rest, starts again at the last picture that it can start at, and sends something from before.
fn is_repeated(last: Option<u64>, time: Option<u64>) -> bool {
    // The times have 33 bits and start again at 0 after 26 hours.
    let passed = |last: u64, time: u64| time.wrapping_sub(last) & 0x1_ffff_ffff;
    last.zip(time)
        .is_some_and(|(last, time)| !(1..1 << 32).contains(&passed(last, time)))
}

fn no_version() -> End {
    End::Never(texts!("The server does not have this version any more.").to_owned())
}
