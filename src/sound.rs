//! Shares the sound of a phone or a TV with the other apps, the way Android asks for it.

/// What Android says about the sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum News {
    /// A call or a short message has it now and gives it back.
    Lent,
    /// Another app plays now.
    Gone,
    Back,
}

/// What the player has to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    Take,
    GiveBack,
    Pause,
    GoOn,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State {
    /// Nothing plays here.
    #[default]
    Free,
    Held,
    /// The player has not paused yet.
    Pausing(News),
    /// The app has paused by itself. After `Back` it goes on, and after `Gone` it does not.
    Waiting(News),
    GoingOn,
}

#[derive(Default)]
pub(super) struct Sound {
    state: State,
    /// The next title is on its way.
    is_loading: bool,
    /// The next title starts with a pause, because somebody has pressed it before the title was there.
    pauses_next: bool,
}

impl Sound {
    /// Whether the app wants the sound. Between two titles it keeps what it has, because in the background Android would
    /// not give it a second time. A pause counts only for a title that is there, because mpv is paused at the end of
    /// each one and starts the next one without it.
    pub(super) fn plays(&self, is_loaded: bool, is_paused: bool, is_muted: bool) -> bool {
        let is_between = !is_loaded && matches!(self.state, State::Held | State::Pausing(_));
        is_between || (is_loaded && !is_paused && !is_muted)
    }

    /// Whether another app has the sound that this one wants.
    pub(super) fn is_lent(&self) -> bool {
        matches!(self.state, State::Pausing(_) | State::Waiting(_))
    }

    pub(super) fn load(&mut self) {
        self.is_loading = true;
    }

    /// A button outside the app. Between two titles mpv is paused by itself, and the next one starts without that. So a
    /// pause there is kept for the next one, and then this returns true. Any other button takes it back.
    pub(super) fn pauses_next(&mut self, is_pause: bool, has_ended: bool) -> bool {
        self.pauses_next = is_pause && (self.is_loading || has_ended);
        self.pauses_next
    }

    /// A title starts. Says whether the app has to pause it, because another app has the sound or because of a pause
    /// that came before the title.
    pub(super) fn start(&mut self) -> bool {
        self.state = match self.state {
            State::Pausing(News::Back) | State::GoingOn => State::Held,
            State::Waiting(news) => State::Pausing(news),
            state => state,
        };
        self.is_loading = false;
        let is_paused = std::mem::take(&mut self.pauses_next);
        if is_paused {
            self.stay_paused();
        }
        is_paused || self.is_lent()
    }

    /// Something else has paused the title too, so it stays paused when the other app gives the sound back.
    pub(super) fn stay_paused(&mut self) {
        self.state = match self.state {
            State::Pausing(_) => State::Pausing(News::Gone),
            State::Waiting(_) | State::GoingOn => State::Waiting(News::Gone),
            state => state,
        };
    }

    /// `may_play` is false while nobody sees the video.
    pub(super) fn step(&mut self, news: Option<News>, plays: bool, may_play: bool) -> Option<Step> {
        let (state, step) = match (self.state, news) {
            (State::Free, _) if plays => (State::Held, Some(Step::Take)),
            (State::Held, Some(news @ (News::Lent | News::Gone))) if plays => (State::Pausing(news), Some(Step::Pause)),
            (State::Held, _) if !plays => (State::Free, Some(Step::GiveBack)),
            (State::Pausing(News::Gone) | State::Waiting(News::Gone), _) if !plays => {
                (State::Free, Some(Step::GiveBack))
            }
            (State::Pausing(News::Gone), _) => (self.state, None),
            (State::Pausing(_), Some(news)) => (State::Pausing(news), None),
            (State::Pausing(news), _) if !plays => (State::Waiting(news), None),
            // The user goes on without waiting.
            (State::Waiting(_), _) if plays => (State::Held, Some(Step::Take)),
            (State::Waiting(_), Some(News::Gone)) => (State::Free, Some(Step::GiveBack)),
            (State::Waiting(_), Some(news)) => (State::Waiting(news), None),
            (State::Waiting(News::Back), _) if may_play => (State::GoingOn, Some(Step::GoOn)),
            (State::GoingOn, _) if plays => (State::Held, None),
            (state, _) => (state, None),
        };
        self.state = state;
        step
    }

    /// The step of a theme song, and whether it is over because another app plays now. It plays only while the user
    /// sees its page.
    pub(super) fn theme_step(
        &mut self,
        news: Option<News>,
        (plays, is_paused): (bool, bool),
        is_visible: bool,
    ) -> (Option<Step>, bool) {
        let was_lent = self.is_lent();
        let step = self.step(news, plays, is_visible);
        if self.state == State::Waiting(News::Back) && !is_visible {
            // The other apps wait for it, and the song goes on without it when the user comes back.
            self.state = State::Free;
            return (Some(Step::GiveBack), false);
        }
        let is_over = was_lent && step == Some(Step::GiveBack);
        let step = step.or(match is_visible {
            _ if self.is_lent() => None,
            true if is_paused => Some(Step::GoOn),
            false if !is_paused => Some(Step::Pause),
            _ => None,
        });
        (step, is_over)
    }
}

#[cfg(mobile)]
impl Drop for Sound {
    fn drop(&mut self) {
        if self.state != State::Free {
            super::mobile::take_sound(false, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{News, Sound, State, Step};

    /// Plays, and gives the sound to somebody else after that.
    fn lend(news: News) -> Sound {
        let mut sound = Sound::default();
        assert_eq!(sound.step(None, true, true), Some(Step::Take));
        assert_eq!(sound.step(None, true, true), None);
        assert_eq!(sound.step(Some(news), true, true), Some(Step::Pause));
        // The player needs a moment.
        assert_eq!(sound.step(None, true, true), None);
        sound
    }

    #[test]
    fn a_call_pauses_the_video_and_it_goes_on_afterwards() {
        let mut sound = lend(News::Lent);
        assert_eq!(sound.step(None, false, true), None);
        // The page of the call is still on the screen.
        assert_eq!(sound.step(Some(News::Back), false, false), None);
        assert_eq!(sound.step(None, false, false), None);
        assert_eq!(sound.step(None, false, true), Some(Step::GoOn));
        assert_eq!(sound.step(None, false, true), None);
        assert_eq!(sound.step(None, true, true), None);
        assert_eq!(sound.state, State::Held);
        // A call that ends before the player has paused.
        let mut sound = lend(News::Lent);
        assert_eq!(sound.step(Some(News::Back), true, true), None);
        assert_eq!(sound.step(None, false, true), None);
        assert_eq!(sound.step(None, false, true), Some(Step::GoOn));
    }

    #[test]
    fn a_video_that_the_user_has_paused_stays_paused() {
        let mut sound = Sound::default();
        sound.step(None, true, true);
        assert_eq!(sound.step(None, false, true), Some(Step::GiveBack));
        for news in [News::Lent, News::Back] {
            assert_eq!(sound.step(Some(news), false, true), None);
        }
        // The call comes in the same moment as the pause.
        let mut sound = Sound::default();
        sound.step(None, true, true);
        assert_eq!(sound.step(Some(News::Lent), false, true), Some(Step::GiveBack));
        assert_eq!(sound.step(Some(News::Back), false, true), None);
    }

    #[test]
    fn another_player_ends_it_until_the_user_presses_play() {
        let mut sound = lend(News::Gone);
        assert_eq!(sound.step(None, false, true), Some(Step::GiveBack));
        assert_eq!(sound.step(Some(News::Back), false, true), None);
        assert_eq!(sound.step(None, true, true), Some(Step::Take));
        // First a call, and then music in another app.
        let mut sound = lend(News::Lent);
        sound.step(None, false, true);
        assert_eq!(sound.step(Some(News::Gone), false, true), Some(Step::GiveBack));
    }

    #[test]
    fn a_title_that_starts_during_a_call_waits_for_its_end() {
        // The call comes while the server is asked for the next title, and nothing is loaded.
        let between = |news| {
            let mut sound = Sound::default();
            sound.step(None, true, true);
            // mpv is paused at the end of a title, but the next one does not start that way.
            assert!(sound.plays(false, true, false));
            assert_eq!(sound.step(Some(news), true, true), Some(Step::Pause));
            assert!(sound.plays(false, true, false));
            assert_eq!(sound.step(None, true, true), None);
            sound
        };
        let mut sound = between(News::Lent);
        assert!(sound.start());
        // It plays for a moment, until mpv has paused it.
        assert!(sound.plays(true, false, false));
        assert_eq!(sound.step(None, true, true), None);
        assert!(!sound.plays(true, true, false));
        assert_eq!(sound.step(None, false, true), None);
        assert_eq!(sound.step(Some(News::Back), false, true), None);
        assert_eq!(sound.step(None, false, true), Some(Step::GoOn));
        // Another player has the sound now.
        let mut sound = between(News::Gone);
        assert!(sound.start());
        assert_eq!(sound.step(None, false, true), Some(Step::GiveBack));
        // The call has ended before the title is there.
        let mut sound = between(News::Lent);
        sound.step(Some(News::Back), true, true);
        assert!(!sound.start());
        assert_eq!(sound.state, State::Held);
        // The user picks another title during the call.
        let mut sound = lend(News::Lent);
        sound.step(None, false, true);
        assert!(!sound.plays(false, false, false) && sound.start());
        assert_eq!(sound.step(None, true, true), None);
        // Nobody else wants the sound.
        assert!(!Sound::default().start());
    }

    #[test]
    fn a_pause_between_two_songs_is_for_the_next_one() {
        let playing = || {
            let mut sound = Sound::default();
            sound.step(None, true, true);
            sound
        };
        let mut sound = playing();
        assert!(sound.pauses_next(true, true));
        sound.load();
        assert!(sound.start());
        assert_eq!(sound.step(None, false, true), Some(Step::GiveBack));
        // It is only for this one.
        assert!(!sound.start());
        // The server is slow, and the user presses play again before the song is there.
        let mut sound = playing();
        sound.load();
        assert!(sound.pauses_next(true, false));
        assert!(!sound.pauses_next(false, false));
        assert!(!sound.start());
        // While a song plays, the player takes the pause itself.
        assert!(!sound.pauses_next(true, false));
        assert!(!sound.start());
        // A call that ends does not undo it.
        let mut sound = playing();
        sound.step(Some(News::Lent), true, true);
        sound.pauses_next(true, true);
        assert!(sound.start());
        assert_eq!(sound.step(None, false, true), Some(Step::GiveBack));
        assert_eq!(sound.step(Some(News::Back), false, true), None);
    }

    #[test]
    fn a_call_does_not_undo_another_pause() {
        let mut sound = lend(News::Lent);
        sound.step(None, false, true);
        sound.stay_paused();
        assert_eq!(sound.step(None, false, true), Some(Step::GiveBack));
        assert_eq!(sound.step(Some(News::Back), false, true), None);
        assert_eq!(sound.step(None, true, true), Some(Step::Take));
        // The player has not paused yet, or it is just going on.
        let mut sound = lend(News::Lent);
        sound.stay_paused();
        assert_eq!(sound.step(Some(News::Back), true, true), None);
        assert_eq!(sound.step(None, false, true), Some(Step::GiveBack));
        let mut sound = lend(News::Lent);
        sound.step(Some(News::Back), false, true);
        sound.step(None, false, true);
        assert_eq!(sound.step(None, false, true), Some(Step::GoOn));
        sound.stay_paused();
        assert_eq!(sound.step(None, false, true), Some(Step::GiveBack));
        // Nothing has to be given back if there is no call.
        let mut sound = Sound::default();
        sound.stay_paused();
        assert_eq!(sound.step(None, false, true), None);
    }

    #[test]
    fn a_theme_song_asks_for_the_sound_and_ends_when_another_app_plays() {
        let start = || {
            let mut sound = Sound::default();
            assert_eq!(sound.theme_step(None, (false, false), true), (None, false));
            assert_eq!(sound.theme_step(None, (true, false), true), (Some(Step::Take), false));
            assert_eq!(sound.theme_step(None, (true, false), true), (None, false));
            sound
        };
        let mut sound = start();
        assert_eq!(
            sound.theme_step(Some(News::Gone), (true, false), true),
            (Some(Step::Pause), false)
        );
        assert_eq!(
            sound.theme_step(None, (false, true), true),
            (Some(Step::GiveBack), true)
        );
        // After a call it goes on.
        let mut sound = start();
        sound.theme_step(Some(News::Lent), (true, false), true);
        assert_eq!(sound.theme_step(None, (false, true), true), (None, false));
        assert_eq!(sound.theme_step(Some(News::Back), (false, true), true), (None, false));
        assert_eq!(sound.theme_step(None, (false, true), true), (Some(Step::GoOn), false));
        // It does not keep the sound for an app that nobody sees any more.
        let mut sound = start();
        sound.theme_step(Some(News::Lent), (true, false), true);
        assert_eq!(sound.theme_step(None, (false, true), false), (None, false));
        assert_eq!(
            sound.theme_step(Some(News::Back), (false, true), false),
            (Some(Step::GiveBack), false)
        );
        assert_eq!(sound.theme_step(None, (false, true), false), (None, false));
        assert_eq!(sound.theme_step(None, (false, true), true), (Some(Step::GoOn), false));
        // The user leaves the app and comes back.
        let mut sound = start();
        assert_eq!(sound.theme_step(None, (true, false), false), (Some(Step::Pause), false));
        assert_eq!(
            sound.theme_step(None, (false, true), false),
            (Some(Step::GiveBack), false)
        );
        assert_eq!(sound.theme_step(None, (false, true), false), (None, false));
        assert_eq!(sound.theme_step(None, (false, true), true), (Some(Step::GoOn), false));
        assert_eq!(sound.theme_step(None, (true, false), true), (Some(Step::Take), false));
    }

    #[test]
    fn the_user_can_go_on_during_a_call() {
        let mut sound = lend(News::Lent);
        sound.step(None, false, true);
        assert_eq!(sound.step(None, true, true), Some(Step::Take));
        assert_eq!(sound.step(None, true, true), None);
    }
}
