//! What can be done with a program or a channel, and the recordings that are planned.
use super::{
    guide::{Show, day_name, now, on_day, when},
    home::plot,
    list::{Line, apart, is_cut},
    *,
};

/// The line that opens the whole description of a program.
pub(super) const ABOUT: &str = texts!("Description");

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

/// The line below the name of a planned recording.
pub(super) fn note(timer: &Item) -> Option<String> {
    let time = |date: &Option<String>| Some(date.as_ref()?.parse::<jiff::Timestamp>().ok()?.as_second());
    let time = time(&timer.start_date).zip(time(&timer.end_date));
    let time = time.map(|(start, end)| when(start, end, now()));
    let state = match timer.status.as_deref() {
        Some("InProgress") => Some(t!("Recording now").to_owned()),
        None | Some("New" | "") => None,
        status => status.map(language::server_word),
    };
    let parts: Vec<_> = [state, time, timer.channel_name.clone()]
        .into_iter()
        .flatten()
        .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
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
        let Page::Timers(is_series) = self.page else { return };
        let id = timer.raw["Id"].as_str().unwrap_or_default().to_owned();
        if !id.is_empty() && self.policy.enable_live_tv_management && timer.status.as_deref() != Some("Cancelled") {
            let about = [Some(timer.name.clone()), note(timer)].into_iter().flatten();
            self.tv.guide.timer = Some((id, about.collect::<Vec<_>>().join("\n")));
            self.tv_open_list(Kind::Ask(Question::Recording { is_series }), cx);
        }
    }

    /// Cancels the recording that the user was asked about. Somebody else can have done it meanwhile.
    pub(super) fn tv_cancel_timer(&mut self, is_series: bool, cx: &mut Context<Self>) {
        if let Some((id, _)) = self.tv.guide.timer.take() {
            self.tv_order(cx, move |client| match client.cancel_recording(&id, is_series) {
                Err(jfc_core::api::Error::NotFound) => Ok(()),
                result => result,
            });
        }
    }

    /// Sends an order about a recording, also while the page loads. Orders go one after the other, because the second
    /// "Record series" has to see what the first one has done.
    fn tv_order(
        &mut self,
        cx: &mut Context<Self>,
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
                    Ok(()) if std::mem::discriminant(&app.page) == page => app.refresh(cx),
                    Ok(()) => {}
                    Err(e) => app.notice = e.to_string(),
                }
                cx.notify();
            });
        }));
    }

    /// The list for a channel, and for the selected program if the guide is open.
    pub(super) fn tv_open_channel(&mut self, channel: Item, cx: &mut Context<Self>) {
        let show = matches!(self.page, Page::Guide(_))
            .then(|| self.tv_guide_selected())
            .flatten();
        self.tv.guide.chosen = Some(Chosen {
            channel,
            has_marks: true,
            show,
        });
        self.tv_open_list(Kind::Program, cx);
    }

    /// The list for a channel or a program that is not on a page of Live TV.
    pub(super) fn tv_open_found(&mut self, item: Item, cx: &mut Context<Self>) {
        if item.kind == "TvChannel" {
            return self.tv_open_channel(item, cx);
        }
        let channel = serde_json::json!({
            "Id": item.channel_id, "Name": item.channel_name, "Type": "TvChannel", "MediaType": "Video",
        });
        let (Ok(channel), Some(show)) = (serde_json::from_value(channel), Show::new(item)) else {
            return;
        };
        self.tv.guide.chosen = Some(Chosen {
            channel,
            has_marks: false,
            show: Some(Arc::new(show)),
        });
        self.tv_open_list(Kind::Program, cx);
    }

    /// The program whose list is open, as the server has sent it last. What the guide knows is older on another page.
    fn tv_chosen_show(&self) -> Option<Arc<Show>> {
        let chosen = self.tv.guide.chosen.as_ref()?;
        let show = chosen.show.as_ref()?;
        let is_guide = matches!(self.page, Page::Guide(_));
        let now = is_guide.then(|| self.tv.guide.find(&chosen.channel.id, &show.item.id));
        Some(now.flatten().unwrap_or_else(|| show.clone()))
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

    pub(super) fn tv_program_text(&self) -> String {
        let (Some(chosen), Some(show)) = (&self.tv.guide.chosen, self.tv_chosen_show()) else {
            return String::new();
        };
        let now = now();
        let time = when(show.start, show.end, now);
        let state = show.state(now).map(str::to_owned);
        let facts = [Some(chosen.channel.name.clone()), Some(time), state]
            .into_iter()
            .flatten();
        let facts = facts.collect::<Vec<_>>().join(", ");
        let plot = plot(&show.item);
        if plot.is_empty() {
            facts
        } else {
            format!("{facts}\n{plot}")
        }
    }

    /// The whole description of the program whose list is open.
    pub(super) fn tv_program_about(&self) -> String {
        let show = self.tv_chosen_show();
        let text = show.and_then(|show| show.item.overview.clone());
        browse::overview_text(text.unwrap_or_default())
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
        let recording = show
            .as_ref()
            .filter(|show| self.policy.enable_live_tv_management && show.end > now);
        let mut lines = Vec::new();
        if let Some(show) = recording {
            if show.timer.is_empty() {
                let names = [(t!("Record"), false), (t!("Record series"), true)];
                let can_plan = show.is_series && !show.is_planned;
                let names = names.into_iter().filter(|(_, is_series)| !is_series || can_plan);
                lines.extend(names.map(|(name, is_series)| {
                    let id = show.item.id.clone();
                    Line {
                        icon: Some(IconName::CircleDot),
                        ..Line::new(name, move |app, _, cx| {
                            let id = id.clone();
                            app.tv.list = None;
                            app.tv_order(cx, move |client| client.record_program(&id, is_series));
                        })
                    }
                }));
            } else {
                let time = when(show.start, show.end, now);
                let (id, text) = (
                    show.timer.clone(),
                    format!("{}\n{time}, {}", show.item.name, channel.name),
                );
                lines.push(Line {
                    icon: Some(IconName::Close),
                    ..Line::new(t!("Cancel recording"), move |app, _, cx| {
                        app.tv.guide.timer = Some((id.clone(), text.clone()));
                        app.tv_open_list(Kind::Ask(Question::Recording { is_series: false }), cx);
                    })
                });
            }
        }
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
    fn tv_is_favorite(&self, channel: &Item) -> bool {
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
        const DAYS: std::ops::RangeInclusive<i64> = -1..=14;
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
        let is_today = on_day(start, 0, now) == Some(start);
        let days = DAYS.filter(|n| *n != 0 || !is_today).filter_map(|n| {
            // Earlier today is over, and "3 hours earlier" goes there.
            let day = on_day(start, n, now).map(|day| if n == 0 { day.max(present) } else { day })?;
            Some(Line {
                is_checked: day == start,
                ..go(&day_name(day, now), day)
            })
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
    use super::{Item, card, note};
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
