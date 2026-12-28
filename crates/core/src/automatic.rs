//! "Automatic" in the list of speeds: the original if the connection carries it, else a speed that it does carry.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::api::{Line, Speed, bits};
use crate::mpv::State;
use crate::quality::Quality;

/// What the connection has to carry for each bit of the video.
const ROOM: f64 = 1.1;
/// How long the app looks at a video before it takes a lower speed. In each part more has to be played than loaded.
const PART: Duration = if cfg!(test) {
    Duration::from_millis(80)
} else {
    Duration::from_secs(4)
};
const PARTS: usize = 3;
/// When the video would stop, in seconds. A switch throws away what is loaded, so it waits until then.
const SOON: f64 = 4.;
/// With less than this many seconds mpv is about to stop, however slowly they shrink.
const LEAST: f64 = 1.;
/// A switch takes many seconds, so it does not help when only this many are left.
const END: f64 = 60.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Start {
    Original,
    Step(Quality),
    /// Too little is known.
    Test,
}

/// What a video of `needed` bits per second starts with. `steps` are the speeds below it, the highest first.
pub(crate) fn start(speed: Speed, needed: Option<u64>, steps: &[Quality]) -> Start {
    let (Some(needed), Some(_)) = (needed, steps.first()) else {
        return Start::Original;
    };
    match speed {
        Speed::AtLeast(speed) | Speed::About(speed) if carries(speed, needed) => Start::Original,
        Speed::About(speed) => fitting(steps, speed).map_or(Start::Original, Start::Step),
        _ => Start::Test,
    }
}

/// The highest speed that the connection carries, or else the lowest.
pub(crate) fn fitting(steps: &[Quality], speed: u64) -> Option<Quality> {
    let fits = |step: &&Quality| carries(speed, step.max_bitrate(None));
    steps.iter().find(fits).or(steps.last()).copied()
}

pub(crate) fn carries(speed: u64, needed: u64) -> bool {
    speed as f64 >= needed as f64 * ROOM
}

/// What came in some seconds of a video.
#[derive(Clone, Copy, Debug)]
struct Part {
    time: f64,
    /// Seconds of the video.
    loaded: f64,
    bytes: u64,
    /// How long the connection was busy.
    waited: f64,
    /// The bytes of downloads.
    downloaded: u64,
}

/// What the connection carries, if it is too slow for a video with `left` seconds that are loaded and not played yet.
/// `rate` is 1 at most, because the speed does not go up again after the user has gone fast through a part.
fn too_slow(parts: &[Part], left: f64, rate: f64) -> Option<u64> {
    let sum = |value: fn(&Part) -> f64| parts.iter().map(value).sum::<f64>();
    let (time, waited) = (sum(|part| part.time), sum(|part| part.waited));
    let shrinks = rate - sum(|part| part.loaded) / time;
    // A part without anything is a connection that was gone. No lower speed helps then.
    let keeps_shrinking = parts
        .iter()
        .all(|part| part.bytes > 0 && part.loaded < rate * part.time);
    // The app hardly waits for the rest of an answer when the server is too slow to begin it.
    let is_the_line = waited > time / 2.;
    let all = |value: fn(&Part) -> u64| parts.iter().map(value).sum::<u64>();
    let speed = || bits(all(|part| part.bytes), waited) + bits(all(|part| part.downloaded), time);
    (keeps_shrinking && is_the_line && left < LEAST.max(SOON * shrinks)).then(speed)
}

struct Reading {
    at: Instant,
    /// Until where the video is loaded, in seconds.
    loaded: f64,
    bytes: u64,
    waited: f64,
    downloaded: u64,
}

/// Looks at a video that plays with "Automatic".
#[derive(Default)]
pub(crate) struct Watch {
    readings: VecDeque<Reading>,
    fastest: u64,
    /// No lower speed can help this video.
    pub(crate) is_over: bool,
}

impl Watch {
    pub(crate) const INTERVAL: Duration = PART.checked_div(4).unwrap();

    /// A seek or a pause begins a new time to look at.
    pub(crate) fn restart(&mut self) {
        self.readings.clear();
    }

    /// Looks once a second, and returns what the connection carries when it is too slow. An original has to stand still
    /// for that, because the server is asked then.
    pub(crate) fn look(&mut self, now: Instant, state: &State, line: &Line, is_original: bool) -> Option<u64> {
        let is_early = |last: &Reading| now - last.at < Self::INTERVAL;
        if self.readings.back().is_some_and(is_early) {
            return None;
        }
        let Some(loaded) = state
            .cached_until
            .filter(|_| state.loaded && !state.paused && !state.seeking)
        else {
            self.restart();
            return None;
        };
        let (bytes, waited, downloaded) = line.totals();
        self.readings.push_back(Reading {
            at: now,
            loaded,
            bytes,
            waited,
            downloaded,
        });
        let start = |part: usize| {
            let start = |reading: &Reading| now - reading.at >= PART * part as u32;
            self.readings.iter().rposition(start)
        };
        let parts = (0..PARTS).map(|part| {
            let (from, to) = (&self.readings[start(part + 1)?], &self.readings[start(part)?]);
            Some(Part {
                time: (to.at - from.at).as_secs_f64(),
                loaded: to.loaded - from.loaded,
                bytes: to.bytes - from.bytes,
                waited: to.waited - from.waited,
                downloaded: to.downloaded - from.downloaded,
            })
        });
        let mut parts: Vec<_> = parts.map_while(|part| part).collect();
        parts.reverse();
        if let Some(part) = parts.last() {
            let speed = bits(part.bytes + part.downloaded, part.time);
            if speed > self.fastest {
                self.fastest = speed;
                line.note(Speed::AtLeast(speed));
            }
        }
        if parts.len() < PARTS {
            return None;
        }
        let first = start(PARTS).unwrap_or(0);
        self.readings.drain(..first);
        let is_near_end = state.duration.is_some_and(|duration| duration - state.position < END);
        if is_near_end || is_original && !state.buffering {
            return None;
        }
        // On Android mpv can wait although it has loaded some seconds more.
        let left = if state.buffering { 0. } else { loaded - state.position };
        let speed = too_slow(&parts, left, state.rate.min(1.))?;
        line.note(Speed::About(speed));
        self.restart();
        Some(speed)
    }
}

#[cfg(test)]
mod tests;
