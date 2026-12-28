//! What the user has watched while the server did not answer.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{MARKS, Offline, Shared, absent, lock_file, write};
use crate::api::{self, Client, Error, Item, PlaybackReport, ResumeRules, TICKS_PER_SECOND, UserData};

/// Two times that are not further apart are the same one, by a clock that was asked twice.
const SAME: SignedDuration = SignedDuration::from_secs(5);

/// Changes of a title that wait for the server. What is None has not changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    /// What the server had said before the first change.
    base: Base,
    pub position: Option<i64>,
    pub played: Option<bool>,
    pub favorite: Option<bool>,
    pub(super) plays: i64,
    /// When the position or the watched mark has changed, by the clock of this device.
    pub(super) at: Option<Timestamp>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Base {
    position: i64,
    played: bool,
    favorite: bool,
    last_played: Option<Timestamp>,
}

impl From<&UserData> for Base {
    fn from(data: &UserData) -> Self {
        Self {
            position: data.playback_position_ticks,
            played: data.played,
            favorite: data.is_favorite,
            last_played: data.last_played(),
        }
    }
}

impl Mark {
    /// Puts the changes over what the server has said.
    pub(super) fn show(&self, data: &mut UserData) {
        if let Some(position) = self.position {
            data.playback_position_ticks = position;
        }
        data.played = self.played.unwrap_or(data.played);
        data.is_favorite = self.favorite.unwrap_or(data.is_favorite);
        data.play_count += self.plays;
        if let Some(at) = self.at {
            data.last_played_date = Some(at.to_string());
        }
    }

    /// What the server has to change, now that it says `now`. `ahead` is how much its clock is before ours, and `latest`
    /// is the time there. None if another device has gone further, or if the server has it already.
    pub(super) fn settle(&self, now: &UserData, ahead: SignedDuration, latest: Timestamp) -> Option<Value> {
        let state = Base::from(now);
        let mut change = json!({});
        if let Some(favorite) = self.favorite.filter(|favorite| *favorite != state.favorite) {
            change["IsFavorite"] = favorite.into();
        }
        let has_changed = (state.position, state.played, state.last_played)
            != (self.base.position, self.base.played, self.base.last_played);
        // A mark that the user sets by hand leaves the time as it was, so the one that says "watched" stays.
        let was_marked = state.played
            && !self.base.played
            && self.played != Some(true)
            // After a title has played here, ours is the time of the last position, and the server has that of the start.
            && state.last_played <= self.base.last_played;
        let position = self.position.unwrap_or(state.position);
        let played = self.played.unwrap_or(state.played);
        // The clock of this device can have been wrong when the title was played, and right again now.
        let earliest = self.base.last_played.map(|last| last + SignedDuration::from_secs(1));
        let at = self
            .at
            .map(|at| (at + ahead).max(earliest.unwrap_or(Timestamp::MIN)).min(latest));
        // It has arrived, only the answer was lost.
        let is_there = (position, played) == (state.position, state.played)
            && state
                .last_played
                .zip(at)
                .is_some_and(|(last, at)| is_same_time(last, at));
        if let Some(at) = at
            && !is_there
            && !(has_changed && (state.last_played > Some(at) || was_marked))
        {
            change["PlaybackPositionTicks"] = position.into();
            change["Played"] = played.into();
            change["PlayCount"] = (now.play_count + self.plays).into();
            // Taking a mark away is not watching.
            if self.plays > 0 || self.played == Some(true) {
                change["LastPlayedDate"] = at.to_string().into();
            }
        }
        change
            .as_object()
            .is_some_and(|change| !change.is_empty())
            .then_some(change)
    }
}

pub(super) fn is_same_time(one: Timestamp, other: Timestamp) -> bool {
    one.duration_since(other).abs() < SAME
}

pub(super) fn last_watched(data: &UserData) -> Timestamp {
    data.last_played().unwrap_or(Timestamp::UNIX_EPOCH)
}

/// The marks of the last time. A file that is broken is put aside, and one that cannot be read must not be written over.
pub(super) fn read_marks(path: &Path) -> io::Result<BTreeMap<String, Mark>> {
    let data = match fs::read(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
        data => data?,
    };
    serde_json::from_slice(&data).or_else(|_| {
        fs::rename(path, path.with_extension("json.bak"))?;
        Ok(BTreeMap::new())
    })
}

/// What the server says about a title. An account that may not change its settings gets it only with the title.
fn ask(client: &Client, id: &str) -> api::Result<UserData> {
    match client.user_data(id) {
        Err(Error::Forbidden) => Ok(client.item(id)?.user_data.clone()),
        answer => answer,
    }
}

/// Gives a change to the server. For an account that may not change its settings it is told like something that plays.
fn send(client: &Client, id: &str, change: &Value) -> api::Result<UserData> {
    match client.set_user_data(id, change) {
        Err(Error::Forbidden) => {}
        answer => return answer,
    }
    if let Some(favorite) = change["IsFavorite"].as_bool() {
        client.set_favorite(id, favorite)?;
    }
    let position = change["PlaybackPositionTicks"].as_i64().unwrap_or_default();
    match change["Played"].as_bool() {
        Some(false) if position > 0 => {
            let report = PlaybackReport {
                item_id: id.to_owned(),
                media_source_id: id.to_owned(),
                position_ticks: position,
                repeat_mode: "RepeatNone".to_owned(),
                ..Default::default()
            };
            client.report_start(&report)?;
            client.report_stopped(&report)?;
        }
        Some(played) => drop(client.set_played(id, played)?),
        None => {}
    }
    ask(client, id)
}

/// The position to keep and whether the title counts as watched, by the rules of the server.
fn outcome(item: &Item, seconds: f64, rules: &ResumeRules) -> (i64, bool) {
    let Some(length) = item.duration().filter(|length| *length > 0.) else {
        return (0, true);
    };
    let percent = seconds / length * 100.;
    let (is_start, is_end) = match (item.kind.as_str(), item.media_type.as_str()) {
        ("AudioBook", _) => (
            seconds < rules.book_from * 60.,
            length - seconds < rules.book_left * 60. || seconds >= length,
        ),
        (_, "Video") => (
            percent < rules.from,
            percent > rules.to || seconds >= length - 1. || length < rules.shortest,
        ),
        _ => (false, true),
    };
    match (is_start, is_end) {
        (true, _) => (0, false),
        (false, true) => (0, true),
        (false, false) => ((seconds * TICKS_PER_SECOND) as i64, false),
    }
}

impl Offline {
    fn mark(&self, item: &Item, change: impl FnOnce(&mut Mark)) -> io::Result<()> {
        let known = self.shared.lock().titles.get(&item.id).cloned();
        let result = self.shared.change_mark(&item.id, |mark| {
            change(mark.get_or_insert_with(|| Mark {
                base: Base::from(known.as_ref().map_or(&item.user_data, |title| &title.item.user_data)),
                ..Default::default()
            }));
        });
        self.shared.tell();
        result
    }

    /// The user starts a title from the disk.
    pub fn started(&self, item: &Item) -> io::Result<()> {
        let has_position = item.media_type == "Video" || item.kind == "AudioBook";
        self.mark(item, |mark| {
            mark.plays += 1;
            mark.played = Some(!has_position);
            mark.at = Some(Timestamp::now());
        })
    }

    /// Where the title is that plays, or where it has ended.
    pub fn watched_to(&self, item: &Item, seconds: f64) -> io::Result<()> {
        let rules = self.account().rules;
        let (position, played) = outcome(item, seconds, &rules);
        self.mark(item, |mark| {
            mark.position = Some(position);
            mark.played = Some(played);
            mark.at = Some(Timestamp::now());
        })
    }

    pub fn set_played(&self, item: &Item, played: bool) -> io::Result<()> {
        self.mark(item, |mark| {
            mark.position = Some(0);
            mark.played = Some(played);
            mark.at = Some(Timestamp::now());
        })
    }

    pub fn set_favorite(&self, item: &Item, favorite: bool) -> io::Result<()> {
        self.mark(item, |mark| mark.favorite = Some(favorite))
    }

    /// The marks that the server does not have yet, by title.
    pub fn marks(&self) -> Vec<(String, Mark)> {
        let inner = self.shared.lock();
        inner
            .marks
            .iter()
            .map(|(id, mark)| (id.clone(), mark.clone()))
            .collect()
    }

    /// Gives the server what it does not know yet. A title that it does not have any more loses its mark. After another
    /// error the mark stays for the next time, and the others still go. Only a server that is not there ends it.
    pub fn send_marks(&self, client: &Client) -> api::Result<usize> {
        let marks = self.marks();
        if marks.is_empty() {
            return Ok(0);
        }
        let ahead = match client.time() {
            Ok(time) => time.duration_since(Timestamp::now()),
            // Something in front of the server leaves the time out.
            Err(Error::Unreadable(_)) => SignedDuration::ZERO,
            Err(error) => return Err(error),
        };
        let (mut sent, mut failure) = (0, None);
        for (id, mark) in marks {
            let latest = Timestamp::now() + ahead;
            let answer = ask(client, &id).and_then(|now| match mark.settle(&now, ahead, latest) {
                Some(change) => {
                    let now = send(client, &id, &change)?;
                    sent += 1;
                    Ok(now)
                }
                None => Ok(now),
            });
            let result = match answer {
                Ok(now) => self.shared.settled(&id, &mark, Some(now)),
                Err(Error::NotFound) if self.shared.is_gone(client, &id) => self.shared.settled(&id, &mark, None),
                Err(error) if error.is_away() || error == Error::Unauthorized => {
                    failure = Some(error);
                    break;
                }
                Err(error) => {
                    failure.get_or_insert(error);
                    continue;
                }
            };
            if let Err(error) = result {
                failure.get_or_insert(Error::Refused(error.to_string()));
            }
        }
        self.shared.tell();
        failure.map_or(Ok(sent), Err)
    }

    /// Takes over what the server says about titles that are here. A mark that waits for the server stays.
    pub fn heard(&self, marks: &[UserData]) {
        for mark in marks {
            let is_new = |data: &UserData| json!(data) != json!(mark);
            let (title, parent) = {
                let inner = self.shared.lock();
                if inner.marks.contains_key(&mark.item_id) {
                    continue;
                }
                (
                    inner.titles.get(&mark.item_id).cloned(),
                    inner.parents.get(&mark.item_id).cloned(),
                )
            };
            // If the disk does not take it, it is known at least until the app ends.
            if title.is_some_and(|title| is_new(&title.item.user_data)) {
                let _ = self
                    .shared
                    .change(&mark.item_id, |title| title.item.set_user_data(mark));
            } else if parent.is_some_and(|parent| is_new(&parent.item.user_data)) {
                let _ = self
                    .shared
                    .change_parent(&mark.item_id, |parent| parent.item.set_user_data(mark));
            }
        }
    }
}

impl Shared {
    /// Whether the server itself says that it does not have a title, and not something that has answered until a moment ago.
    fn is_gone(&self, client: &Client, id: &str) -> bool {
        self.is_there(client) && matches!(ask(client, id), Err(Error::NotFound)) && self.is_there(client)
    }

    /// Changes the mark of a title in memory and in the file. Another window of the app can have changed the file since.
    fn change_mark(&self, id: &str, change: impl FnOnce(&mut Option<Mark>)) -> io::Result<()> {
        let _busy = self.reserve(MARKS);
        let hold = lock_file(&self.marks_file.with_extension("lock"));
        let _ = hold.as_ref().map(fs::File::lock);
        let known = read_marks(&self.marks_file);
        let marks = {
            let mut inner = self.lock();
            if let Ok(known) = &known {
                let ours = std::mem::replace(&mut inner.marks, known.clone());
                for id in inner.unsaved.clone() {
                    match ours.get(&id) {
                        Some(mark) => inner.marks.insert(id, mark.clone()),
                        None => inner.marks.remove(&id),
                    };
                }
            }
            let mut mark = inner.marks.remove(id);
            change(&mut mark);
            inner.marks.extend(mark.map(|mark| (id.to_owned(), mark)));
            inner.unsaved.insert(id.to_owned());
            inner.marks.clone()
        };
        known?;
        write(&self.marks_file, &marks)?;
        self.lock().unsaved.clear();
        Ok(())
    }

    /// Forgets all marks.
    pub(super) fn drop_marks(&self) -> io::Result<()> {
        let _busy = self.reserve(MARKS);
        self.lock().marks.clear();
        let backup = self.marks_file.with_extension("json.bak");
        absent(fs::remove_file(&self.marks_file)).and(absent(fs::remove_file(backup)))
    }

    /// Forgets a mark that the server has, unless the user has changed it meanwhile.
    pub(super) fn settled(&self, id: &str, mark: &Mark, now: Option<UserData>) -> io::Result<()> {
        let result = now
            .as_ref()
            .map_or(Ok(()), |now| self.change(id, |title| title.item.set_user_data(now)));
        let forgotten = self.change_mark(id, |known| match known {
            Some(newer) if newer != mark => {
                // Somebody else can have sent the same one.
                if let Some(now) = now.as_ref().filter(|_| newer.base == mark.base) {
                    newer.base = Base::from(now);
                    newer.plays -= mark.plays;
                }
            }
            known => *known = None,
        });
        result.and(forgotten)
    }
}

#[cfg(test)]
impl Mark {
    pub(super) fn test(base: &UserData, position: i64, played: bool, at: &str) -> Self {
        Self {
            base: base.into(),
            position: Some(position),
            played: Some(played),
            plays: 1,
            at: at.parse().ok(),
            ..Default::default()
        }
    }
}
