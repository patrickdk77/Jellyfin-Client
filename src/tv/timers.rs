//! What can be done with a program or a channel, and the recordings that are planned.
use super::{
    guide::{Show, day_name, now, on_day, when},
    home::plot,
    list::{Line, apart, is_cut},
    *,
};

/// The messages about the parts of a series come one after the other.
const SETTLED: Duration = Duration::from_millis(500);
/// The line that opens the whole description of a program.
pub(super) const ABOUT: &str = texts!("Description");

/// What can be done with a program.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Order {
    Record,
    RecordSeries,
    Cancel,
}

impl Order {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Record => t!("Record"),
            Self::RecordSeries => t!("Record series"),
            Self::Cancel => t!("Cancel recording"),
        }
    }
}

/// Takes the recording away from a program if it is not among the ones that the server still has.
fn keep_planned(show: &mut Arc<Show>, timers: &[Item]) {
    if !show.timer.is_empty() && !timers.iter().any(|timer| timer.id == show.timer) {
        let show = Arc::make_mut(show);
        show.timer.clear();
        show.is_recording = false;
    }
}

impl Show {
    /// What a user who may record can do with it.
    pub(crate) fn orders(&self, now: i64) -> Vec<Order> {
        if self.end <= now {
            return Vec::new();
        }
        if !self.timer.is_empty() {
            return vec![Order::Cancel];
        }
        let can_plan = self.is_series && !self.is_planned;
        let series = can_plan.then_some(Order::RecordSeries);
        [Order::Record].into_iter().chain(series).collect()
    }
}

/// The channel whose list is open, and its program. The page behind it can be another one by now.
pub(crate) struct Chosen {
    channel: Item,
    /// The marks of the channel are here. A program only has its name.
    has_marks: bool,
    show: Option<Arc<Show>>,
}

/// A planned recording as a card. The picture is the one of its program, and `raw` keeps the answer of the server with
/// the id of the recording.
fn card(timer: Item) -> Item {
    let program: Option<Item> = serde_json::from_value(timer.raw["ProgramInfo"].clone()).ok();
    let mut card = timer.clone();
    if let Some(program) = program.filter(|program| !program.id.is_empty()) {
        card.data = program.data;
        card.data.kind.clone_from(&timer.kind);
        card.data.name.clone_from(&timer.name);
        card.data.channel_name.clone_from(&timer.channel_name);
        card.data.status.clone_from(&timer.status);
        card.data.start_date.clone_from(&timer.start_date);
        card.data.end_date.clone_from(&timer.end_date);
        card.data.overview = timer
            .data
            .overview
            .filter(|text| !text.is_empty())
            .or(card.data.overview);
    }
    card
}

/// What the server says about a planned recording, if there is something to say.
pub(crate) fn state_of(timer: &Item) -> Option<String> {
    match timer.status.as_deref() {
        Some("InProgress") => Some(t!("Recording now").to_owned()),
        None | Some("New" | "") => None,
        status => status.map(language::server_word),
    }
}

/// The line below the name of a planned recording.
pub(super) fn note(timer: &Item) -> Option<String> {
    let time = |date: &Option<String>| Some(date.as_ref()?.parse::<jiff::Timestamp>().ok()?.as_second());
    let time = time(&timer.start_date).zip(time(&timer.end_date));
    let time = time.map(|(start, end)| when(start, end, now()));
    let parts: Vec<_> = [state_of(timer), time, timer.channel_name.clone()]
        .into_iter()
        .flatten()
        .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// The same time of day as `start` on the days that the guide has. The one of `start` is not among them if that is
/// today, because "Now" goes there.
pub(crate) fn days(start: i64, now: i64) -> Vec<i64> {
    const DAYS: std::ops::RangeInclusive<i64> = -1..=14;
    let present = now.div_euclid(1800) * 1800;
    let is_today = on_day(start, 0, now) == Some(start);
    let days = DAYS.filter(|n| *n != 0 || !is_today);
    // Earlier today is over, and "3 hours earlier" goes there.
    let day = |n| on_day(start, n, now).map(|day| if n == 0 { day.max(present) } else { day });
    days.filter_map(day).collect()
}

impl Desktop {
    /// The list of the planned recordings is a list of cards on a TV.
    pub(super) fn tv_take_timers(&self, content: &mut Content) {
        if let Page::Timers(is_series) = self.page {
            let name = if is_series { "Series recordings" } else { "Schedule" };
            let timers = std::mem::take(&mut content.programs);
            content.rows = vec![(name.into(), timers.into_iter().map(card).collect())];
        }
    }

    /// Asks before a planned recording is canceled.
    pub(super) fn tv_open_timer(&mut self, timer: &Item, cx: &mut Context<Self>) {
        if let Page::Timers(is_series) = self.page {
            self.tv_ask_to_cancel(timer, is_series, cx);
        }
    }

    pub(crate) fn tv_may_cancel(&self, timer: &Item) -> bool {
        let has_id = timer.raw["Id"].as_str().is_some_and(|id| !id.is_empty());
        has_id && self.policy.enable_live_tv_management && timer.status.as_deref() != Some("Cancelled")
    }

    pub(crate) fn tv_ask_to_cancel(&mut self, timer: &Item, is_series: bool, cx: &mut Context<Self>) {
        if self.tv_may_cancel(timer) {
            let id = timer.raw["Id"].as_str().unwrap_or_default().to_owned();
            let about = [Some(timer.name.clone()), note(timer)].into_iter().flatten();
            self.tv_ask_timer(id, about.collect::<Vec<_>>().join("\n"), is_series, cx);
        }
    }

    /// Asks whether the recording with this id has to be canceled. `about` says which one it is.
    fn tv_ask_timer(&mut self, id: String, about: String, is_series: bool, cx: &mut Context<Self>) {
        let question = Question::Recording { is_series };
        self.tv.guide.timer = Some((id, about));
        if is_tv() {
            self.tv_open_list(Kind::Ask(question), cx);
        } else {
            self.ask(question);
            cx.notify();
        }
    }

    /// What is said about the recording that the app asks about.
    pub(crate) fn tv_timer_text(&self) -> String {
        let timer = self.tv.guide.timer.as_ref();
        timer.map(|(_, about)| about.clone()).unwrap_or_default()
    }

    /// Cancels the recording that the user was asked about. Somebody else can have done it meanwhile.
    pub(super) fn tv_cancel_timer(&mut self, is_series: bool, cx: &mut Context<Self>) {
        if let Some((id, _)) = self.tv.guide.timer.take() {
            let said = if is_series {
                t!("The series is not recorded any more")
            } else {
                t!("The recording is canceled")
            };
            self.tv_order(cx, said, move |client| match client.cancel_recording(&id, is_series) {
                Err(jfc_core::api::Error::NotFound) => Ok(()),
                result => result,
            });
        }
    }

    /// Sends an order about a recording, also while the page loads. Orders go one after the other, because the second
    /// "Record series" has to see what the first one has done. A phone says that it is done, because the page can have
    /// no mark for it.
    fn tv_order(
        &mut self,
        cx: &mut Context<Self>,
        said: &'static str,
        run: impl FnOnce(Client) -> jfc_core::api::Result<()> + Send + 'static,
    ) {
        let Some(client) = self.client.clone() else { return };
        let (profile, page) = (self.cache_dir.clone(), std::mem::discriminant(&self.page));
        let last = self.tv.guide.order.take();
        self.notice.clear();
        self.tv.guide.order = Some(cx.spawn(async move |this, cx| {
            if let Some(last) = last {
                last.await;
            }
            let result = cx.background_spawn(async move { run(client) }).await;
            let _ = this.update(cx, |app, cx| {
                if app.client.is_none() || !Arc::ptr_eq(&profile, &app.cache_dir) {
                    return;
                }
                match result {
                    Ok(()) => {
                        if std::mem::discriminant(&app.page) == page {
                            app.refresh_behind(cx);
                        }
                        if app.is_on_phone() {
                            app.tell(said);
                        }
                    }
                    Err(e) => app.notice = e.to_string(),
                }
                cx.notify();
            });
        }));
    }

    /// Records a program or its series.
    fn tv_record(&mut self, id: String, is_series: bool, cx: &mut Context<Self>) {
        let said = if is_series {
            t!("The series will be recorded")
        } else {
            t!("Will be recorded")
        };
        self.tv_order(cx, said, move |client| client.record_program(&id, is_series));
    }

    /// Chooses what a list is about: a channel, or one of its programs.
    pub(crate) fn tv_choose(&mut self, channel: Item, has_marks: bool, show: Option<Arc<Show>>) {
        self.tv.guide.chosen = Some(Chosen {
            channel,
            has_marks,
            show,
        });
    }

    /// The list for a channel, and for the selected program if the guide is open.
    pub(super) fn tv_open_channel(&mut self, channel: Item, cx: &mut Context<Self>) {
        let show = matches!(self.page, Page::Guide(_))
            .then(|| self.tv_guide_selected())
            .flatten();
        self.tv_choose(channel, true, show);
        self.tv_open_list(Kind::Program, cx);
    }

    /// The list for a channel or a program that was not selected on a page of Live TV.
    pub(crate) fn tv_open_found(&mut self, item: Item, cx: &mut Context<Self>) {
        if item.kind == "TvChannel" {
            self.tv_choose(item, true, None);
            return self.tv_open_list(Kind::Program, cx);
        }
        if self.tv_choose_found(item) {
            self.tv_open_list(Kind::Program, cx);
        }
    }

    /// Chooses a program that is not in the guide. Says whether it has its times.
    pub(crate) fn tv_choose_found(&mut self, item: Item) -> bool {
        let channel = serde_json::json!({
            "Id": item.channel_id.as_deref().unwrap_or_default(),
            "Name": item.channel_name.as_deref().unwrap_or_default(),
            "Type": "TvChannel",
            "MediaType": "Video",
        });
        let (Ok(channel), Some(show)) = (serde_json::from_value(channel), Show::new(item)) else {
            return false;
        };
        self.tv_choose(channel, false, Some(Arc::new(show)));
        true
    }

    /// The channel that a list is about, and whether its marks are here.
    pub(crate) fn tv_chosen_channel(&self) -> Option<(&Item, bool)> {
        let chosen = self.tv.guide.chosen.as_ref()?;
        Some((&chosen.channel, chosen.has_marks))
    }

    /// The program whose list is open, as the server has sent it last. What the guide knows is older on another page.
    pub(crate) fn tv_chosen_show(&self) -> Option<Arc<Show>> {
        let chosen = self.tv.guide.chosen.as_ref()?;
        let show = chosen.show.as_ref()?;
        let is_guide = matches!(self.page, Page::Guide(_));
        let now = is_guide.then(|| self.tv.guide.find(&chosen.channel.id, &show.item.id));
        Some(now.flatten().unwrap_or_else(|| show.clone()))
    }

    /// Another device has canceled a recording. The message has an id that no program knows.
    pub(crate) fn tv_note_canceled(&mut self) {
        self.tv.guide.canceled = Some(Instant::now());
    }

    /// Asks what is still planned if the open list says that something is. The page behind it asks for its titles itself,
    /// but the program of the list does not have to be one of them. A whole series comes with a message for each part.
    pub(crate) fn tv_follow_timers(&mut self, cx: &mut Context<Self>) {
        let canceled = &mut self.tv.guide.canceled;
        if canceled.take_if(|at| at.elapsed() >= SETTLED).is_none() {
            return;
        }
        let is_open = self.tv.list.is_some() || self.phone.shows_program();
        let is_planned = self.tv_listed_shows().any(|show| !show.timer.is_empty());
        let Some(client) = self.client.clone().filter(|_| is_open && is_planned) else {
            return;
        };
        let profile = self.cache_dir.clone();
        let task = cx.background_spawn(async move { client.recording_schedule(false) });
        cx.spawn(async move |this, cx| {
            let Ok(timers) = task.await else { return };
            let _ = this.update(cx, |app, cx| {
                if Arc::ptr_eq(&profile, &app.cache_dir) {
                    app.tv_listed_shows().for_each(|show| keep_planned(show, &timers));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The program whose list is open, and the ones of its channel.
    fn tv_listed_shows(&mut self) -> impl Iterator<Item = &mut Arc<Show>> {
        let chosen = self
            .tv
            .guide
            .chosen
            .iter_mut()
            .filter_map(|chosen| chosen.show.as_mut());
        chosen.chain(self.phone.shows_of_day())
    }

    pub(super) fn tv_program_name(&self) -> String {
        let channel = self.tv.guide.chosen.as_ref().map(|chosen| &chosen.channel);
        let show = self.tv_chosen_show();
        let name = show
            .as_ref()
            .map(|show| &show.item)
            .or(channel)
            .map(|item| item.name.clone());
        name.unwrap_or_default()
    }

    /// Where and when the program is on, and whether it will be recorded.
    pub(crate) fn tv_program_facts(&self) -> String {
        let (Some(chosen), Some(show)) = (&self.tv.guide.chosen, self.tv_chosen_show()) else {
            return String::new();
        };
        let now = now();
        let time = when(show.start, show.end, now);
        let state = show.state(now).map(str::to_owned);
        let facts = [Some(chosen.channel.name.clone()), Some(time), state]
            .into_iter()
            .flatten();
        facts.collect::<Vec<_>>().join(", ")
    }

    pub(super) fn tv_program_text(&self) -> String {
        let Some(show) = self.tv_chosen_show() else {
            return String::new();
        };
        let (facts, plot) = (self.tv_program_facts(), plot(&show.item));
        if plot.is_empty() {
            facts
        } else {
            format!("{facts}\n{plot}")
        }
    }

    /// The whole description of the program whose list is open.
    pub(crate) fn tv_program_about(&self) -> String {
        let show = self.tv_chosen_show();
        let text = show.and_then(|show| show.item.overview.clone());
        browse::overview_text(text.unwrap_or_default())
    }

    /// What the user can do with the program whose list is open.
    pub(crate) fn tv_program_orders(&self) -> Vec<Order> {
        let show = self.tv_chosen_show().filter(|_| self.policy.enable_live_tv_management);
        show.map(|show| show.orders(now())).unwrap_or_default()
    }

    pub(crate) fn tv_run_order(&mut self, order: Order, cx: &mut Context<Self>) {
        let Some((show, (channel, _))) = self.tv_chosen_show().zip(self.tv_chosen_channel()) else {
            return;
        };
        if order == Order::Cancel {
            let time = when(show.start, show.end, now());
            let about = format!("{}\n{time}, {}", show.item.name, channel.name);
            self.tv_ask_timer(show.timer.clone(), about, false, cx);
        } else {
            self.tv_record(show.item.id.clone(), order == Order::RecordSeries, cx);
        }
    }

    /// What the desktop offers for a program and its channel.
    pub(super) fn tv_program_lines(&self) -> Vec<Line> {
        let Some(chosen) = &self.tv.guide.chosen else {
            return Vec::new();
        };
        let (channel, now) = (&chosen.channel, now());
        let show = self.tv_chosen_show();
        let watch = channel.clone();
        let watch = Line {
            icon: Some(IconName::Play),
            ..Line::new(t!("Watch live"), move |app, window, cx| {
                app.tv.list = None;
                app.tv_watch(watch.clone(), window, cx);
            })
        };
        let orders = self.tv_program_orders().into_iter().map(|order| Line {
            icon: Some(if order == Order::Cancel {
                IconName::Close
            } else {
                IconName::CircleDot
            }),
            ..Line::new(order.name(), move |app, _, cx| {
                app.tv.list = None;
                app.tv_run_order(order, cx);
            })
        });
        let mut lines: Vec<_> = orders.collect();
        let is_on = show.as_ref().is_none_or(|show| (show.start..show.end).contains(&now));
        let at = if is_on { 0 } else { lines.len() };
        lines.insert(at, watch);
        let (id, is_favorite) = (channel.id.clone(), self.tv_is_favorite(channel));
        let names = [t!("Add channel to favorites"), t!("Remove channel from favorites")];
        let favorite = Line {
            icon: Some(IconName::Heart),
            ..Line::new(names[usize::from(is_favorite)], move |app, _, cx| {
                app.tv.list = None;
                app.change_flag(id.clone(), true, !is_favorite, cx);
            })
        };
        let favorite = chosen.has_marks.then(|| apart([favorite]));
        let count = lines.len() + 1 + usize::from(favorite.is_some());
        if is_cut(&self.tv_program_text(), self.tv.screen.1, count) {
            lines.push(Line {
                icon: Some(IconName::Info),
                ..Line::new(t(ABOUT), |app, _, cx| app.tv_open_list(Kind::About, cx))
            });
        }
        lines.into_iter().chain(favorite.into_iter().flatten()).collect()
    }

    /// The channel can have got the mark while its list is open.
    pub(crate) fn tv_is_favorite(&self, channel: &Item) -> bool {
        let mut channels = self.content.rows.iter().flat_map(|(_, items)| items);
        let known = channels.find(|item| item.id == channel.id);
        known.unwrap_or(channel).user_data.is_favorite
    }

    /// The other pages of Live TV.
    pub(super) fn tv_live_lines(&self) -> Vec<Line> {
        let pages = [
            (t!("Channels"), IconName::Tv, Page::LiveTv, true),
            (t!("Recordings"), IconName::Film, Page::Recordings, true),
            (
                t!("Schedule"),
                IconName::Calendar,
                Page::Timers(false),
                self.policy.enable_live_tv_management,
            ),
            (
                t!("Series recordings"),
                IconName::Layers,
                Page::Timers(true),
                self.policy.enable_live_tv_management,
            ),
        ];
        let pages = pages.into_iter().filter(|(.., is_shown)| *is_shown);
        let pages = pages.map(|(name, icon, page, _)| Line {
            icon: Some(icon),
            ..Line::new(name, move |app, _, cx| app.go(page.clone(), cx))
        });
        let refresh = Line {
            icon: Some(IconName::RotateCcw),
            ..Line::new(t!("Refresh"), |app, _, cx| {
                app.tv.list = None;
                app.refresh(cx);
            })
        };
        pages.chain(apart([refresh])).collect()
    }

    /// The times that the guide can go to.
    pub(super) fn tv_day_lines(&self) -> Vec<Line> {
        const HOURS: i64 = 3 * 3600;
        let (now, start) = (now(), self.tv_guide_start());
        let present = now.div_euclid(1800) * 1800;
        let go = |name: &str, to: i64| {
            Line::new(name, move |app, _, cx| {
                app.tv.list = None;
                app.tv_guide_go(to, cx);
            })
        };
        let hours = [
            go(t!("3 hours earlier"), start - HOURS),
            go(t!("3 hours later"), start + HOURS),
        ];
        let days = days(start, now).into_iter().map(|day| Line {
            is_checked: day == start,
            ..go(&day_name(day, now), day)
        });
        let first = Line {
            is_checked: start == present,
            ..go(t!("Now"), present)
        };
        [first].into_iter().chain(hours).chain(apart(days)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, Item, Order, Show, card, keep_planned, note};
    use serde_json::{Value, json};

    fn timer(more: Value) -> Item {
        let mut timer = json!({
            "Id": "t1", "Type": "Timer", "Name": "Evening News", "ChannelName": "Channel One", "Status": "New",
            "StartDate": "2030-01-01T17:30:00Z", "EndDate": "2030-01-01T18:30:00Z", "Overview": "",
        });
        let fields = more.as_object().unwrap().clone();
        timer.as_object_mut().unwrap().extend(fields);
        serde_json::from_value(timer).unwrap()
    }

    #[test]
    fn a_program_is_not_recorded_any_more_when_its_timer_is_gone() {
        let times = json!({"StartDate": "1970-01-01T01:00:00Z", "EndDate": "1970-01-01T02:00:00Z", "TimerId": "t1", "Status": "InProgress"});
        let mut show = Arc::new(Show::new(serde_json::from_value(times).unwrap()).unwrap());
        let kept = show.clone();
        keep_planned(&mut show, &[timer(json!({})), timer(json!({"Id": "t2"}))]);
        assert!(Arc::ptr_eq(&show, &kept));
        assert_eq!(
            (show.state(4000), show.orders(4000)),
            (Some("Recording now"), vec![Order::Cancel])
        );
        // Words and buttons change together.
        keep_planned(&mut show, &[timer(json!({"Id": "t2"}))]);
        assert_eq!((show.state(4000), show.orders(4000)), (None, vec![Order::Record]));
    }

    #[test]
    fn a_planned_recording_has_the_picture_of_its_program() {
        let program = json!({"Id": "p1", "Name": "News", "Type": "Program", "ImageTags": {"Primary": "a"}, "Overview": "Weather"});
        let news = card(timer(json!({"ProgramInfo": program})));
        assert_eq!(
            (news.id.as_str(), news.kind.as_str(), news.name.as_str()),
            ("p1", "Timer", "Evening News")
        );
        assert!(news.image_tags.contains_key("Primary"));
        assert_eq!(news.overview.as_deref(), Some("Weather"));
        // The id of the recording, which the server cancels.
        assert_eq!(news.raw["Id"], "t1");
        assert_eq!(card(timer(json!({"ProgramInfo": null}))).id, "t1");
    }

    #[test]
    fn a_planned_recording_says_when_and_where() {
        let text = |more| note(&timer(more)).unwrap();
        assert!(text(json!({})).ends_with(", Channel One") && text(json!({})).contains(" to "));
        assert!(text(json!({"Status": "InProgress"})).starts_with("Recording now, "));
        assert!(text(json!({"Status": "Error"})).starts_with("Error, "));
        let series = json!({"StartDate": null, "ChannelName": null, "Status": null});
        assert_eq!(note(&timer(series)), None);
    }
}
