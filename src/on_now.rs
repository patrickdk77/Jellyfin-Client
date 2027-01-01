//! Shows the next program on a channel when the one before it is over: on Home, in the list of the channels and in the
//! player. The guide knows the times of its programs and only has to be drawn again.
use super::*;
use jfc_core::api::Result;
use jiff::Timestamp;

/// How often the app asks for the program after the same one, once a minute. The clock of the server can be behind.
const TRIES: usize = 10;
/// The minutes from one try to the next after that.
const LATER: usize = 15;
/// The time until the player asks again, and how far it looks ahead for the next program.
const AGAIN: Duration = Duration::from_secs(60);
const NO_GUIDE: Duration = Duration::from_secs(900);
const HALF_HOUR: i64 = 1800;
/// From the end of a recording until the server has it as a title, in seconds.
const SETTLED: i64 = 10;

/// The program that the app has asked for last, by the time when the one before it was over.
#[derive(Default)]
pub(super) struct OnNow {
    asked: Option<Timestamp>,
    tries: usize,
    /// The channel that plays, and when the app may ask for its next program.
    watched: Option<(String, Timestamp)>,
    task: Option<Task<()>>,
    player: Option<Task<()>>,
}

impl OnNow {
    /// Whether it is time to ask, for programs that were over at this time.
    fn asks(&mut self, over: Option<Timestamp>) -> bool {
        let Some(over) = over else { return false };
        if self.asked.is_none_or(|asked| asked < over) {
            (self.asked, self.tries) = (Some(over), 0);
        }
        self.tries += 1;
        self.tries <= TRIES || self.tries.is_multiple_of(LATER)
    }
}

fn time(date: &Option<String>) -> Option<Timestamp> {
    date.as_ref()?.parse().ok()
}

fn is_on(program: &Item, now: Timestamp) -> bool {
    time(&program.start_date).is_some_and(|start| start <= now) && time(&program.end_date).is_some_and(|end| end > now)
}

/// When the program ended that was the last one to end before this time.
fn last_over(channels: &[Item], now: Timestamp) -> Option<Timestamp> {
    let programs = channels.iter().filter_map(|channel| channel.current_program.as_ref());
    let ends = programs.filter_map(|program| time(&program.end_date));
    ends.filter(|end| *end <= now).max()
}

/// Whether the app does not know what is on this channel now.
fn is_old(channel: &Item, now: Timestamp) -> bool {
    let program = channel.current_program.as_ref();
    channel.kind == "TvChannel" && program.is_none_or(|program| time(&program.end_date).is_some_and(|end| end <= now))
}

/// When the next program starts, for a channel without one at this time. It can have no guide at all.
fn next_start(programs: &[Item], now: Timestamp) -> Timestamp {
    let starts = programs.iter().filter_map(|program| time(&program.start_date));
    let next = starts.filter(|start| *start > now).min();
    next.unwrap_or(now + NO_GUIDE)
}

/// Whether one of these recordings has ended between two runs. Each end is in one run only, so the app asks once for it.
fn has_ended<'a>(recordings: impl IntoIterator<Item = &'a Item>, before: i64, now: i64) -> bool {
    let run = before - SETTLED..now - SETTLED;
    let planned = recordings.into_iter().filter(|item| {
        let status = item.status.as_deref();
        status.is_some_and(|status| status != "Cancelled")
    });
    let mut ends = planned.filter_map(|item| time(&item.end_date));
    ends.any(|end| run.contains(&end.as_second()))
}

/// Whether the server goes on with one of these after its end. When it is done, it says that the file has changed.
fn runs_over<'a>(recordings: impl IntoIterator<Item = &'a Item>, now: Timestamp) -> bool {
    recordings.into_iter().any(|item| {
        let is_recording = item.status.as_deref() == Some("InProgress");
        is_recording && time(&item.end_date).is_some_and(|end| end <= now)
    })
}

/// Where the guide starts now. It goes on with the time, but not if it was behind the time `before`, because then the
/// user has gone back to it.
fn go_on(start: i64, before: i64, now: i64) -> i64 {
    let floor = |time: i64| time.div_euclid(HALF_HOUR) * HALF_HOUR;
    if start < floor(before) {
        start
    } else {
        start.max(floor(now))
    }
}

/// The programs that are on now for the channels of a page, in one answer.
fn load(client: &Client, page: &Page, ui: &Ui, start: usize, count: usize) -> Result<Vec<Item>> {
    let mut channels = browse::channels_now(client, ui, start, count)?.items;
    if *page == Page::Home {
        channels.retain(|channel| channel.current_program.is_some());
    }
    Ok(channels)
}

impl Desktop {
    /// Runs once a minute, and `before` is the time of the last run. A guide that stays open or that the user comes back
    /// to does not show programs that are over.
    pub(super) fn follow_guide(&mut self, before: i64, window: &Window) {
        if has_long_guide() {
            return self.tv_follow_guide(window);
        }
        let now = Timestamp::now().as_second();
        for visited in &mut self.history {
            if let Page::Guide(start) = &mut visited.page {
                *start = go_on(*start, before, now);
            }
        }
        if let Page::Guide(start) = self.page
            && go_on(start, before, now) != start
        {
            self.page = Page::Guide(go_on(start, before, now));
            self.live_soon();
        }
    }

    /// Runs once a minute, like `follow_guide`. The server sends no message when a recording is over.
    pub(super) fn follow_recordings(&mut self, before: i64) {
        let now = Timestamp::now().as_second() / 60 * 60;
        if has_ended(self.recordings(), before, now) {
            self.live_soon();
        }
    }

    pub(super) fn records_longer(&self) -> bool {
        runs_over(self.recordings(), Timestamp::now())
    }

    /// The recordings on the open page, also the planned ones.
    pub(super) fn recordings(&self) -> impl Iterator<Item = &Item> {
        let (is_schedule, page) = (matches!(self.page, Page::Timers(_)), &self.page);
        let rows = self.content.rows.iter().filter(move |(name, _)| match page {
            Page::Home => name == "Active Recordings",
            Page::Recordings => true,
            _ => is_schedule,
        });
        let planned = self.content.programs.iter().filter(move |_| is_schedule);
        rows.flat_map(|(_, items)| items).chain(planned)
    }

    /// Runs once a minute.
    pub(super) fn follow_programs(&mut self, window: &Window, cx: &mut Context<Self>) {
        let row = match self.page {
            Page::LiveTv => 0,
            Page::Home => {
                let Some(row) = self.content.rows.iter().position(|(name, _)| name == "On Now") else {
                    return;
                };
                row
            }
            _ => return,
        };
        let channels = self.content.rows.get(row).map_or(&[][..], |(_, items)| items);
        let over = last_over(channels, Timestamp::now());
        if over.is_none() || self.live_is_busy(window) || !self.on_now.asks(over) {
            return;
        }
        let Some(client) = self.client.clone() else { return };
        // The first 16 channels of Home are the ones that have a program, and there can be more of them now.
        let (start, count) = match self.page {
            Page::Home => (0, 16),
            _ => (self.offset, channels.len()),
        };
        let (page, settings, asked) = (self.page.clone(), self.store.get(), Instant::now());
        let generation = self.generation.load(std::sync::atomic::Ordering::Relaxed);
        let task = cx.background_spawn(async move { load(&client, &page, &settings.ui, start, count) });
        self.on_now.task = Some(cx.spawn_in(window, async move |this, cx| {
            // Without an answer the next minute tries again.
            let Ok(channels) = task.await else { return };
            let _ = this.update_in(cx, |app, window, cx| {
                let is_same = generation == app.generation.load(std::sync::atomic::Ordering::Relaxed);
                if is_same && !app.live_is_busy(window) {
                    app.show_programs(row, channels, asked, window, cx);
                }
            });
        }));
    }

    fn show_programs(
        &mut self,
        row: usize,
        channels: Vec<Item>,
        asked: Instant,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let mut content = self.content.clone();
        match content.rows.get_mut(row) {
            Some((_, old)) if self.page == Page::LiveTv => {
                // The channels can have another order by now, and the page keeps the one that the user sees.
                for channel in old {
                    if let Some(new) = channels.iter().find(|new| new.id == channel.id) {
                        channel.current_program.clone_from(&new.current_program);
                    }
                }
            }
            Some((name, old)) if name == "On Now" => *old = channels,
            _ => return,
        }
        content
            .rows
            .retain(|(name, items)| name != "On Now" || !items.is_empty());
        // Another part of the list can have come since the request.
        self.take_quietly(content, None, (self.offset, asked), true, window, cx);
        cx.notify();
    }

    /// Asks what is on the channel that plays, when its program is over or the page did not know it.
    pub(super) fn follow_watched(&mut self, cx: &mut Context<Self>) {
        let now = Timestamp::now();
        let Some(video) = &self.video else { return };
        let Some(channel) = video.item.as_ref().filter(|item| is_old(item, now)) else {
            return;
        };
        let id = channel.id.clone();
        if let Some((watched, next)) = &self.on_now.watched
            && *watched == id
            && now < *next
        {
            return;
        }
        let Some(client) = self.client.clone() else { return };
        self.on_now.watched = Some((id.clone(), now + AGAIN));
        let (from, until, channels) = (now.to_string(), (now + NO_GUIDE).to_string(), [id.clone()]);
        let task = cx.background_spawn(async move { client.live_programs(&channels, &from, &until, "") });
        self.on_now.player = Some(cx.spawn(async move |this, cx| {
            let Ok(programs) = task.await else { return };
            let _ = this.update(cx, |app, cx| {
                let video = app.video.as_mut().and_then(|video| video.item.as_mut());
                let Some(channel) = video.filter(|channel| channel.id == id) else {
                    return;
                };
                let now = Timestamp::now();
                let next = next_start(&programs, now);
                let program = programs.into_iter().find(|program| is_on(program, now));
                if program.is_none() {
                    app.on_now.watched = Some((id, next));
                }
                channel.current_program = program.map(Box::new);
                cx.notify();
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Item, LATER, NO_GUIDE, OnNow, TRIES, Timestamp, go_on, has_ended, is_old, is_on, last_over, next_start,
        runs_over,
    };
    use serde_json::{Value, json};

    fn at(time: &str) -> Timestamp {
        time.parse().unwrap()
    }

    fn channel(end: Value) -> Item {
        let program = json!({"StartDate": "2030-01-01T17:30:00Z", "EndDate": end});
        serde_json::from_value(json!({"Type": "TvChannel", "CurrentProgram": program})).unwrap()
    }

    #[test]
    fn the_app_asks_once_programs_are_over() {
        let ends = ["2030-01-01T18:00:00Z", "2030-01-01T18:30:00Z"];
        let channels: Vec<_> = ends
            .map(|end| channel(json!(end)))
            .into_iter()
            .chain([channel(Value::Null)])
            .collect();
        let over = |time: &str| last_over(&channels, at(time));
        assert_eq!(over("2030-01-01T17:59:59Z"), None);
        assert_eq!(over("2030-01-01T18:00:00Z"), Some(at(ends[0])));
        assert_eq!(over("2030-01-01T19:00:00Z"), Some(at(ends[1])));
        assert_eq!(last_over(&[], at(ends[0])), None);

        let mut now = OnNow::default();
        assert!(!now.asks(None));
        // The clock of the server is behind and it sends the old program again, but not for ever.
        let tries: Vec<_> = (1..=50).filter(|_| now.asks(over(ends[0]))).collect();
        let first: Vec<_> = (1..=TRIES).collect();
        assert_eq!(tries[..TRIES], first);
        // A clock that is a quarter of an hour behind gets the next program too.
        assert_eq!(tries[TRIES..], [LATER, 2 * LATER, 3 * LATER]);
        assert!(now.asks(over(ends[1])));
    }

    #[test]
    fn the_app_asks_once_for_the_end_of_a_recording() {
        let recording = |status: Value, end: &str| -> Item {
            serde_json::from_value(json!({"Status": status, "EndDate": format!("2030-01-01T{end}Z")})).unwrap()
        };
        let recordings = [
            recording(json!("InProgress"), "18:00:00"),
            recording(json!("New"), "18:03:20"),
            recording(json!("New"), "18:03:55"),
            recording(json!("Cancelled"), "18:06:00"),
            recording(Value::Null, "18:07:00"),
        ];
        let start = at("2030-01-01T17:50:00Z").as_second();
        let runs = (1..30).filter(|n| has_ended(&recordings, start + (n - 1) * 60, start + n * 60));
        // The minute after the end, and the one after that if there is too little time.
        assert_eq!(runs.collect::<Vec<_>>(), [11, 14, 15]);
        // The computer was asleep.
        let over = |time: &str| runs_over(&recordings, at(time));
        assert!(!over("2030-01-01T17:59:59Z") && over("2030-01-01T18:00:00Z"));
        assert!(!runs_over(&recordings[1..], at("2030-01-01T19:00:00Z")));
        assert!(has_ended(&recordings, start, start + 3600) && !has_ended([], start, start + 3600));
    }

    #[test]
    fn a_short_gap_in_the_guide_does_not_hide_the_next_program() {
        let starts = |times: &[&str]| -> Vec<Item> {
            let programs = times.iter().map(|time| json!({"StartDate": time}));
            programs
                .map(|program| serde_json::from_value(program).unwrap())
                .collect()
        };
        let now = at("2030-01-01T18:00:00Z");
        let programs = starts(&["2030-01-01T17:00:00Z", "2030-01-01T18:02:00Z", "2030-01-01T18:10:00Z"]);
        assert_eq!(next_start(&programs, now), at("2030-01-01T18:02:00Z"));
        assert_eq!(next_start(&starts(&["2030-01-01T17:00:00Z"]), now), now + NO_GUIDE);
        assert_eq!(next_start(&[], now), now + NO_GUIDE);
    }

    #[test]
    fn an_open_guide_goes_on_with_the_time() {
        let at = |half_hours: i64| half_hours * 1800;
        // The next half hour, and the morning after a night.
        assert_eq!(go_on(at(10), at(11) - 60, at(11)), at(11));
        assert_eq!(go_on(at(10), at(10) + 900, at(34) + 120), at(34));
        // A later time stays until the present has come to it.
        assert_eq!(go_on(at(16), at(10), at(12)), at(16));
        assert_eq!(go_on(at(16), at(10), at(34)), at(34));
        // The user has gone back to this one.
        assert_eq!(go_on(at(4), at(10), at(11)), at(4));
    }

    #[test]
    fn the_player_needs_the_program_that_is_on() {
        let news = channel(json!("2030-01-01T18:00:00Z"));
        assert!(!is_old(&news, at("2030-01-01T17:59:00Z")) && is_old(&news, at("2030-01-01T18:00:00Z")));
        let film: Item = serde_json::from_value(json!({"Type": "Movie"})).unwrap();
        let unknown: Item = serde_json::from_value(json!({"Type": "TvChannel"})).unwrap();
        assert!(is_old(&unknown, at("2030-01-01T17:59:00Z")) && !is_old(&film, at("2030-01-01T17:59:00Z")));

        // The server also sends the one that ends at this moment.
        let program = news.current_program.as_ref().unwrap();
        assert!(is_on(program, at("2030-01-01T17:30:00Z")) && !is_on(program, at("2030-01-01T18:00:00Z")));
    }
}
