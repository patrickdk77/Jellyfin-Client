use super::*;
use jiff::{Timestamp, tz::TimeZone};
use ui::button;

fn date_and_time(time: &jiff::Zoned, clock: &str) -> String {
    let day = language::date(time.date(), t!("%a, %b %d"));
    format!("{day}  {}", time.strftime(clock))
}

impl Desktop {
    pub(super) fn schedule(&self, series: bool, cx: &mut Context<Self>) -> AnyElement {
        let mut tools = div().flex().items_center().gap_2().flex_wrap();
        for (label, tab) in [(texts!("Schedule"), false), (texts!("Series recordings"), true)] {
            tools = tools.child(
                button(label, t(label))
                    .when(tab == series, chosen)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.page = Page::Timers(tab);
                        app.reload(cx);
                    })),
            );
        }
        let mut view = div()
            .id(("schedule", series as usize))
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .child(
                tools.child(button("refresh-dvr", t!("Refresh")).on_click(cx.listener(|app, _, _, cx| app.reload(cx)))),
            );
        if self.loading {
            return view.child(div().mt_4().child(t!("Loading..."))).into_any_element();
        }
        let zone = TimeZone::system();
        for (index, item) in self.content.programs.iter().enumerate() {
            let when = item
                .start_date
                .as_deref()
                .and_then(|s| s.parse::<Timestamp>().ok())
                .map(|t| date_and_time(&t.to_zoned(zone.clone()), clock_format()));
            let mut info = div().flex_1().min_w_0().child(item.name.clone());
            let subtitle = [
                when,
                item.channel_name.clone(),
                item.status.as_deref().map(language::server_word),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("   ");
            info = info.child(div().text_sm().opacity(faint(0.75)).child(subtitle));
            let mut row = div()
                .flex()
                .items_center()
                .gap_3()
                .p_4()
                .mt_3()
                .rounded_md()
                .bg(veil(0x80808018))
                .child(info);
            if self.policy.enable_live_tv_management
                && !item.id.is_empty()
                && item.status.as_deref() != Some("Cancelled")
            {
                let confirm = self.content.item.as_ref().is_some_and(|i| i.id == item.id);
                let label = if confirm {
                    t!("Confirm cancellation")
                } else if series {
                    t!("Cancel series")
                } else {
                    t!("Cancel recording")
                };
                row = row.child(
                    button(("cancel", index), label).on_click(cx.listener(move |app, _, _, cx| {
                        let Some(item) = app.content.programs.get(index) else {
                            return;
                        };
                        if confirm {
                            let id = item.id.clone();
                            app.server_action(cx, move |client| client.cancel_recording(&id, series));
                        } else {
                            app.content.item = Some(item.clone());
                            cx.notify();
                        }
                    })),
                );
                if confirm {
                    row = row.child(button("keep-timer", t!("Keep")).on_click(cx.listener(|app, _, _, cx| {
                        app.content.item = None;
                        cx.notify();
                    })));
                }
            }
            view = view.child(row);
        }
        if self.content.programs.is_empty() {
            view = view.child(div().mt_4().child(t!("No scheduled recordings")));
        }
        view.into_any_element()
    }

    pub(super) fn guide(&self, time: i64, cx: &mut Context<Self>) -> AnyElement {
        let now = Timestamp::now();
        let zone = TimeZone::system();
        let clock = clock_format();
        let local = |seconds| Timestamp::from_second(seconds).unwrap().to_zoned(zone.clone());
        let mut tools = div()
            .flex()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(div().text_xl().mr_4().child(format!(
                "{} - {}",
                date_and_time(&local(time), clock),
                local(time + 10800).strftime(clock)
            )));
        for (label, at) in [
            (texts!("-1 day"), time - 86400),
            (texts!("-3h"), time - 10800),
            (texts!("Now"), now.as_second().div_euclid(1800) * 1800),
            (texts!("+3h"), time + 10800),
            (texts!("+1 day"), time + 86400),
        ] {
            tools = tools.child(button(label, t(label)).on_click(cx.listener(move |app, _, _, cx| {
                app.page = Page::Guide(at);
                app.reload(cx);
            })));
        }
        if self.policy.enable_live_tv_management {
            tools = tools.child(
                button("dvr-schedule", t!("Schedule"))
                    .on_click(cx.listener(|app, _, _, cx| app.go(Page::Timers(false), cx))),
            );
        }
        let chosen = browse::guide_kinds(&self.store.get().ui);
        let mut filters = div().flex().items_center().gap_2().flex_wrap().pt_3();
        for (category, label) in [("", texts!("All"))].into_iter().chain(browse::GUIDE_CATEGORIES) {
            let on = if category.is_empty() {
                chosen.is_empty()
            } else {
                chosen.contains(&category)
            };
            filters = filters.child(
                button(label, t(label))
                    .h_8()
                    .text_sm()
                    .rounded_full()
                    .when(on, |d| accented(d, 0x007da5))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.store.update(|s| {
                            let chosen = &mut s.ui.guide_categories;
                            if category.is_empty() {
                                chosen.clear();
                            } else if on {
                                chosen.retain(|c| c != category);
                            } else {
                                chosen.push(category.into());
                            }
                        });
                        app.offset = 0;
                        app.reload(cx);
                    })),
            );
        }
        let tools = div().child(tools).child(filters);
        let mut view = div().id("guide").size_full().overflow_y_scroll().p_6().child(tools);
        if self.loading {
            view = view.child(div().py_3().child(t!("Loading...")));
        }
        let Some((_, channels)) = self.content.rows.first() else {
            return view.into_any_element();
        };
        if channels.is_empty() {
            let text = if chosen.is_empty() {
                t!("No channels")
            } else {
                t!("Nothing of this kind at this time")
            };
            return view.child(div().py_3().child(text)).into_any_element();
        }
        let mut pages = div().flex().items_center().gap_3().py_4().child(t!(
            "Channels %{first} - %{last} of %{total}",
            first = self.offset + 1,
            last = self.offset + channels.len(),
            total = self.content.total
        ));
        for (name, enabled) in [
            (texts!("Previous"), self.offset > 0),
            (texts!("Next"), self.content.more),
        ] {
            if enabled {
                pages = pages.child(button(name, t(name)).on_click(cx.listener(move |app, _, _, cx| {
                    app.turn(name == "Next", cx);
                })));
            }
        }
        view = view.child(pages);
        for (i, channel) in channels.iter().enumerate() {
            let mut list = div().flex().flex_col().gap_1().flex_1().min_w_0();
            let mut count = 0;
            for (index, p) in self
                .content
                .programs
                .iter()
                .enumerate()
                .filter(|(_, p)| p.channel_id.as_ref() == Some(&channel.id))
            {
                let (Some(start), Some(end)) = (
                    p.start_date.as_ref().and_then(|t| t.parse::<Timestamp>().ok()),
                    p.end_date.as_ref().and_then(|t| t.parse::<Timestamp>().ok()),
                ) else {
                    continue;
                };
                if end.as_second() <= time || start.as_second() >= time + 10800 || start >= end {
                    continue;
                }
                count += 1;
                let live = start <= now && now < end;
                let timer = p.raw["TimerId"].as_str().filter(|s| !s.is_empty());
                let mut row = div()
                    .rounded_md()
                    .bg(if live {
                        accent_veil(0x00a4dc30)
                    } else {
                        veil(0x80808016)
                    })
                    .px_3()
                    .py_2();
                let expanded = self.content.item.as_ref().is_some_and(|item| item.id == p.id);
                let mut title = div()
                    .id(("program", index))
                    .flex()
                    .gap_3()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.text_color(ink(0xffffff)))
                    .child(div().text_sm().opacity(faint(0.8)).child(format!(
                        "{} - {}",
                        local(start.as_second()).strftime(clock),
                        local(end.as_second()).strftime(clock)
                    )))
                    .when(live, |d| d.child(div().text_sm().child(t!("Live"))))
                    .child(div().flex_1().truncate().child(p.name.clone()))
                    .when(timer.is_some() && end > now, |d| d.child(t!("Scheduled")));
                title = title
                    .child(if expanded { t!("Hide") } else { t!("Details") })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.content.item = if expanded {
                            None
                        } else {
                            app.content.programs.get(index).cloned()
                        };
                        cx.notify();
                    }));
                row = row.child(title);
                if expanded {
                    if let Some(text) = &p.overview {
                        row = row.child(div().py_2().text_sm().child(text.clone()));
                    }
                    if self.policy.enable_live_tv_management && end > now && !self.loading {
                        let mut actions = div().flex().gap_2().mt_2();
                        if let Some(timer) = timer {
                            let id = timer.to_owned();
                            actions = actions.child(button("cancel-timer", t!("Cancel recording")).on_click(
                                cx.listener(move |app, _, _, cx| {
                                    let id = id.clone();
                                    app.server_action(cx, move |client| client.cancel_recording(&id, false));
                                }),
                            ));
                        } else {
                            for (label, series) in [(texts!("Record"), false), (texts!("Record series"), true)] {
                                // This one can be left out of a series that is recorded.
                                let is_planned = p.raw["SeriesTimerId"].as_str().is_some_and(|id| !id.is_empty());
                                if series && (p.raw["IsSeries"] != true || is_planned) {
                                    continue;
                                }
                                let id = p.id.clone();
                                actions = actions.child(button(label, t(label)).on_click(cx.listener(
                                    move |app, _, _, cx| {
                                        let id = id.clone();
                                        app.server_action(cx, move |client| client.record_program(&id, series));
                                    },
                                )));
                            }
                        }
                        row = row.child(actions);
                    }
                }
                list = list.child(row);
            }
            if count == 0 && !self.loading {
                // After the guide has gone on with the time, the programs are the ones from before.
                let text = if self.live_is_asking() {
                    t!("Loading...")
                } else {
                    t!("No listings")
                };
                list = list.child(div().opacity(faint(0.65)).child(text));
            }
            view = view.child(
                div()
                    .flex()
                    .gap_4()
                    .py_2()
                    .child(div().w(rems(14.)).child(channel.name.clone()).child(
                        button(("watch", i), t!("Watch live")).mt_2().on_click(cx.listener(
                            move |app, _, window, cx| {
                                let channel = app.content.rows[0].1[i].clone();
                                app.play_queue(vec![channel], Default::default(), window, cx);
                            },
                        )),
                    ))
                    .child(list),
            );
        }
        view.into_any_element()
    }
}
