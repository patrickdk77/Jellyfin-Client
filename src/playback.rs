//! What Android shows about a song: the notification, the lock screen and the keys of a headset. As long as a song plays
//! the app has a network there, also when it is not on the screen.

use std::time::{Duration, Instant};

/// How far the position can be from the one that Android counts, and how long the app waits before it asks again whether
/// it may show something.
const APART: f64 = 1.5;
const AGAIN: Duration = Duration::from_secs(1);

/// A song the way the system shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Song {
    pub(super) title: String,
    pub(super) artist: String,
    pub(super) album: String,
    /// The file with its cover. Empty without one.
    pub(super) cover: String,
    /// In seconds.
    pub(super) length: f64,
    pub(super) speed: f64,
    pub(super) is_playing: bool,
    pub(super) has_previous: bool,
    pub(super) has_next: bool,
}

/// What the system knows.
#[derive(Default)]
pub(super) struct Notice {
    known: Option<(Song, f64, Instant)>,
    /// Android did not let the app show it.
    refused: Option<Instant>,
}

impl Notice {
    /// Whether the system has to hear about this. It moves the position on by itself.
    fn is_news(&self, song: &Song, position: f64, now: Instant) -> bool {
        if let Some(at) = self.refused {
            return now - at >= AGAIN;
        }
        let Some((known, start, at)) = &self.known else {
            return true;
        };
        let moved = if known.is_playing {
            (now - *at).as_secs_f64() * known.speed
        } else {
            0.
        };
        known != song || (position - start - moved).abs() > APART
    }

    /// `show` says whether Android has taken it.
    pub(super) fn follow(&mut self, song: Song, position: f64, now: Instant, show: impl FnOnce(&Song, f64) -> bool) {
        if self.is_news(&song, position, now) {
            self.refused = (!show(&song, position)).then_some(now);
            self.known = Some((song, position, now));
        }
    }

    /// Nothing plays any more. Says whether there was something.
    pub(super) fn end(&mut self) -> bool {
        self.refused = None;
        self.known.take().is_some()
    }
}

#[cfg(target_os = "android")]
impl Drop for Notice {
    fn drop(&mut self) {
        if self.end() {
            super::mobile::end_playback();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, Notice, Song};

    fn song(title: &str) -> Song {
        Song {
            title: title.into(),
            speed: 1.,
            is_playing: true,
            ..Default::default()
        }
    }

    /// Says how often the system hears of it.
    fn follow(notice: &mut Notice, steps: &[(Song, f64, f64)], may_show: bool) -> usize {
        let start = Instant::now();
        let mut count = 0;
        for (song, position, seconds) in steps {
            let now = start + Duration::from_secs_f64(*seconds);
            notice.follow(song.clone(), *position, now, |_, _| {
                count += 1;
                may_show
            });
        }
        count
    }

    #[test]
    fn the_system_counts_the_seconds_itself() {
        let mut notice = Notice::default();
        let steps = [(song("a"), 0., 0.), (song("a"), 0.1, 0.1), (song("a"), 60.4, 60.)];
        assert_eq!(follow(&mut notice, &steps, true), 1);
        // The user has moved it, or it has stopped to load.
        let steps = [(song("a"), 0., 0.), (song("a"), 90., 10.), (song("a"), 90., 20.)];
        assert_eq!(follow(&mut Notice::default(), &steps, true), 3);
        // A book that is read faster.
        let fast = Song {
            speed: 1.5,
            ..song("a")
        };
        let steps = [(fast.clone(), 0., 0.), (fast, 90., 60.)];
        assert_eq!(follow(&mut Notice::default(), &steps, true), 1);
    }

    #[test]
    fn a_pause_and_another_song_are_news() {
        let paused = Song {
            is_playing: false,
            ..song("a")
        };
        let count = |steps: &[(Song, f64, f64)]| follow(&mut Notice::default(), steps, true);
        assert_eq!(count(&[(song("a"), 0., 0.), (paused.clone(), 5., 5.)]), 2);
        assert_eq!(count(&[(paused.clone(), 5., 0.), (paused, 5., 500.)]), 1);
        assert_eq!(count(&[(song("a"), 0., 0.), (song("b"), 5., 5.)]), 2);
    }

    #[test]
    fn the_app_asks_again_when_android_refuses() {
        let mut notice = Notice::default();
        let steps = [
            (song("a"), 0., 0.),
            (song("a"), 0.5, 0.5),
            (song("a"), 1., 1.),
            (song("a"), 2.1, 2.1),
        ];
        assert_eq!(follow(&mut notice, &steps, false), 3);
        assert!(notice.end() && !notice.end());
    }
}
