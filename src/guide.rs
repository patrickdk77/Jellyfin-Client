use super::*;
use jiff::{Timestamp, tz::TimeZone};
use ui::button;

impl Desktop {
    pub(super) fn server_action(
        &mut self,
        cx: &mut Context<Self>,
        run: impl FnOnce(Client) -> jfc_core::api::Result<()> + Send + 'static,
    ) {
        let Some(client) = self.client.clone() else { return };
        if self.loading {
            return;
        }
        self.loading = true;
        self.notice.clear();
        cx.notify();
        let (tx, rx) = flume::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send(run(client));
        });
        self.request = Some(cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.recv_async().await {
                let _ = this.update(cx, |app, cx| {
                    app.loading = false;
                    match result {
                        Ok(()) => app.reload(cx),
                        Err(e) => {
                            app.notice = e.to_string();
                            cx.notify();
                        }
                    }
                });
            }
        }));
    }

    pub(super) fn guide(&self, time: i64, cx: &mut Context<Self>) -> AnyElement {
        let now = Timestamp::now();
        let zone = TimeZone::system();
        let local = |seconds| Timestamp::from_second(seconds).unwrap().to_zoned(zone.clone());
        let mut tools = div()
            .flex()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(div().text_xl().mr_4().child(format!(
                "{} - {}",
                local(time).strftime("%a, %b %d  %H:%M"),
                local(time + 10800).strftime("%H:%M")
            )));
        for (label, at) in [
            ("-1 day", time - 86400),
            ("-3h", time - 10800),
            ("Now", now.as_second().div_euclid(1800) * 1800),
            ("+3h", time + 10800),
            ("+1 day", time + 86400),
        ] {
            tools = tools.child(button(label, label).on_click(cx.listener(move |app, _, _, cx| {
                app.page = Page::Guide(at);
                app.reload(cx);
            })));
        }
        tools = tools.child(
            button("dvr", "Manage recordings")
                .on_click(cx.listener(|app, _, _, cx| app.open_server_window("TV Guide", cx))),
        );
        let mut view = div().id("guide").size_full().overflow_y_scroll().p_6().child(tools);
        if self.loading {
            view = view.child(div().py_3().child("Loading..."));
        }
        let Some((_, channels)) = self.content.rows.first() else {
            return view.into_any_element();
        };
        if channels.is_empty() {
            return view.child(div().py_3().child("No channels")).into_any_element();
        }
        let mut pages = div().flex().items_center().gap_3().py_4().child(format!(
            "Channels {} - {} of {}",
            self.offset + 1,
            self.offset + channels.len(),
            self.content.total
        ));
        for (name, enabled, offset) in [
            ("Previous", self.offset > 0, self.offset.saturating_sub(12)),
            ("Next", self.content.more, self.offset + 12),
        ] {
            if enabled {
                pages = pages.child(button(name, name).on_click(cx.listener(move |app, _, _, cx| {
                    app.offset = offset;
                    app.reload(cx);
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
                    .bg(rgba(if live { 0x00a4dc30 } else { 0x80808016 }))
                    .px_3()
                    .py_2();
                let expanded = self.content.item.as_ref().is_some_and(|item| item.id == p.id);
                let mut title = div()
                    .id(("program", index))
                    .flex()
                    .gap_3()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.text_color(white()))
                    .child(div().text_sm().opacity(0.8).child(format!(
                        "{} - {}",
                        local(start.as_second()).strftime("%H:%M"),
                        local(end.as_second()).strftime("%H:%M")
                    )))
                    .when(live, |d| d.child(div().text_sm().child("Live")))
                    .child(div().flex_1().truncate().child(p.name.clone()))
                    .when(timer.is_some(), |d| d.child("Scheduled"));
                title = title
                    .child(if expanded { "Hide" } else { "Details" })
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
                            actions = actions.child(button("cancel-timer", "Cancel recording").on_click(cx.listener(
                                move |app, _, _, cx| {
                                    let id = id.clone();
                                    app.server_action(cx, move |client| client.cancel_recording(&id));
                                },
                            )));
                        } else {
                            for (label, series) in [("Record", false), ("Record series", true)] {
                                if series && p.raw["IsSeries"] != true {
                                    continue;
                                }
                                let id = p.id.clone();
                                actions =
                                    actions.child(button(label, label).on_click(cx.listener(move |app, _, _, cx| {
                                        let id = id.clone();
                                        app.server_action(cx, move |client| client.record_program(&id, series));
                                    })));
                            }
                        }
                        row = row.child(actions);
                    }
                }
                list = list.child(row);
            }
            if count == 0 && !self.loading {
                list = list.child(div().opacity(0.65).child("No listings"));
            }
            view =
                view.child(
                    div()
                        .flex()
                        .gap_4()
                        .py_2()
                        .child(div().w(rems(14.)).child(channel.name.clone()).child(
                            button(("watch", i), "Watch live").mt_2().on_click(cx.listener(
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
