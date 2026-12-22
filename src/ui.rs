use super::*;
use gpui_kit::component::input::Input;

pub(super) fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h_10()
        .px_4()
        .rounded_md()
        .bg(rgb(0x292929))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x404040)))
        .child(label.into())
}

fn icon(id: &'static str, glyph: &'static str) -> Stateful<Div> {
    button(id, glyph)
        .font_family("Segoe MDL2 Assets")
        .text_lg()
        .rounded_full()
        .w_10()
        .px_0()
        .bg(transparent_black())
}

fn brand() -> Div {
    let logo=Image::from_bytes(ImageFormat::Svg,br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48"><defs><linearGradient id="a" x2="1" y2="1"><stop stop-color="#aa5cc3"/><stop offset="1" stop-color="#00a4dc"/></linearGradient></defs><path fill="url(#a)" fill-rule="evenodd" d="M24 2C19 2 0 37 2 41S46 45 46 41 29 2 24 2ZM24 11Q32 21 39 37Q24 39 9 37Q16 21 24 11ZM24 20Q29 26 31 32H17Q19 26 24 20Z"/></svg>"##.to_vec());
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(img(Arc::new(logo)).size_9())
        .child("Jellyfin")
        .text_2xl()
        .font_weight(FontWeight::LIGHT)
}

impl Desktop {
    fn picture(&mut self, item: &Item, wide: bool) -> Div {
        let mut frame = div()
            .relative()
            .size_full()
            .bg(rgb(0x252a31))
            .overflow_hidden()
            .rounded_md();
        if let Some(client) = &self.client
            && let Some(url) = browse::artwork(client, item, wide)
        {
            let image = self.images.entry(url.clone()).or_insert_with(|| {
                let _ = self.art.send((
                    client.clone(),
                    url,
                    self.generation.load(std::sync::atomic::Ordering::Relaxed),
                ));
                None
            });
            if let Some(image) = image {
                frame = frame.child(img(image.clone()).size_full().object_fit(ObjectFit::Cover));
            }
        }
        if item.user_data.played {
            frame = frame.child(
                div()
                    .absolute()
                    .top_2()
                    .right_2()
                    .rounded_full()
                    .size_6()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(0x00a4dc))
                    .child("✓"),
            );
        } else if let Some(progress) = item.user_data.played_percentage {
            frame = frame.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .h_1()
                    .w(relative((progress as f32 / 100.).clamp(0., 1.)))
                    .bg(rgb(0x00a4dc)),
            );
        }
        self.styles
            .apply(frame, "card > cardBox > cardScalable > cardImageContainer")
    }

    fn details(&mut self, item: Item, cx: &mut Context<Self>) -> Div {
        let mut meta = Vec::new();
        if let Some(year) = item.production_year {
            meta.push(year.to_string())
        }
        if let Some(rating) = &item.official_rating {
            meta.push(rating.clone())
        }
        if let Some(duration) = item.duration() {
            meta.push(format!("{} min", (duration / 60.).round() as u64))
        }
        if let Some(score) = item.community_rating {
            meta.push(format!("★ {score:.1}"))
        }
        let mut actions = div().flex().flex_wrap().gap_2();
        if !item.is_folder && matches!(item.media_type.as_str(), "Audio" | "Video") {
            let start = item.resume_position();
            for (label, position) in [("Resume", start), ("Play", 0.)] {
                if label == "Resume" && start <= 0. {
                    continue;
                }
                let media = item.clone();
                actions = actions.child(
                    self.styles
                        .apply(button(label, label).bg(rgb(0x008bb9)), "button-submit btnPlay")
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.play_queue(
                                vec![media.clone()],
                                PlayOptions {
                                    start: position,
                                    ..Default::default()
                                },
                                window,
                                cx,
                            )
                        })),
                );
            }
        }
        for (favorite, active, label) in [
            (true, item.user_data.is_favorite, "Favorite"),
            (false, item.user_data.played, "Watched"),
        ] {
            let id = item.id.clone();
            actions = actions.child(
                button(label, label)
                    .when(active, |b| {
                        b.text_color(rgb(if favorite { 0xff5465 } else { 0x00b4ed }))
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        let Some(client) = app.client.clone() else { return };
                        let id = id.clone();
                        let target = id.clone();
                        let task = cx.background_spawn(async move {
                            if favorite {
                                client.set_favorite(&target, !active)
                            } else {
                                client.set_played(&target, !active)
                            }
                        });
                        cx.spawn(async move |this, cx| {
                            let result = task.await;
                            let _ = this.update(cx, |app, cx| {
                                if let Some(item) = &mut app.content.item
                                    && item.id == id
                                {
                                    match result {
                                        Ok(data) => item.user_data = data,
                                        Err(e) => app.notice = e.to_string(),
                                    }
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    })),
            );
        }
        let wide = item.kind == "Episode";
        div()
            .flex()
            .gap_6()
            .py_4()
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(if wide { 260. } else { 185. }))
                    .h(px(if wide { 146. } else { 278. }))
                    .child(self.picture(&item, wide)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(item.series_name.clone())
                    .child(self.styles.apply(
                        div().text_3xl().child(item.name.clone()),
                        "detailPagePrimaryContainer > itemName",
                    ))
                    .child(div().text_color(rgb(0xc8c8c8)).child(meta.join("    ")))
                    .child(actions)
                    .child(
                        self.styles
                            .apply(div().child(item.overview.clone().unwrap_or_default()), "overview"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(0xbebebe))
                            .child(item.genres.join("  /  ")),
                    )
                    .child(self.plugins.slot("details", Some(&item), cx)),
            )
    }

    fn library(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut view = div()
            .id(("body", self.generation.load(std::sync::atomic::Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .px_8()
            .pb_8();
        if self.page == Page::Home {
            view = view.child(self.plugins.slot("home", None, cx))
        }
        if let Page::Search(_) = self.page {
            view = view.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_4()
                    .child(div().flex_1().child(Input::new(&self.search)))
                    .child(button("submit", "Search").on_click(cx.listener(|app, _, _, cx| {
                        app.go(Page::Search(app.search.read(cx).value().trim().to_owned()), cx)
                    }))),
            );
        }
        if let Some(item) = self.content.item.clone() {
            view = view.child(self.details(item, cx))
        }
        let rows = std::mem::take(&mut self.content.rows);
        self.shelves.resize_with(rows.len(), ScrollHandle::new);
        for (index, (name, items)) in rows.iter().enumerate() {
            let home = self.page == Page::Home;
            let library = home && index == 0;
            let wide = library || matches!(name.as_str(), "Continue Watching" | "Next Up" | "Episodes");
            let area = f32::from(window.viewport_size().width) - 64.;
            let cols = (area / if wide { 255. } else { 164. }).floor().max(1.);
            let width = ((area + 14.) / cols - 14.).floor();
            let mut row = div().id(("row", index)).flex().gap(px(14.)).py_2().when_else(
                home,
                |d| {
                    d.overflow_x_scroll()
                        .restrict_scroll_to_axis()
                        .track_scroll(&self.shelves[index])
                },
                |d| d.flex_wrap(),
            );
            if items.is_empty() {
                row = row.child("No results")
            }
            for (n, item) in items.iter().enumerate() {
                let id = item.id.clone();
                let title = item.name.clone();
                let mut caption = if item.kind == "Episode" {
                    format!(
                        "S{} E{} · {}",
                        item.parent_index_number.unwrap_or_default(),
                        item.index_number.unwrap_or_default(),
                        title
                    )
                } else {
                    title.clone()
                };
                let mut sub = if item.kind == "Episode" {
                    item.series_name.clone()
                } else {
                    item.production_year.map(|v| v.to_string())
                };
                if !wide
                    && item.kind == "Episode"
                    && let Some(series) = &mut sub
                {
                    std::mem::swap(&mut caption, series);
                }
                let picture = self.picture(item, wide);
                let card = div()
                    .id(("card", n))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .w(px(width))
                    .rounded_md()
                    .hover(|s| s.bg(rgb(0x303030)).text_color(rgb(0x43c9f7)))
                    .child(
                        div()
                            .w_full()
                            .h(px(width * if wide { 0.5625 } else { 1.5 }))
                            .child(picture),
                    )
                    .child(
                        self.styles
                            .apply(div().mt_1().text_ellipsis().child(caption), "card > cardBox > cardText"),
                    )
                    .when_some(sub, |el, subtitle| {
                        el.child(
                            div()
                                .text_sm()
                                .text_ellipsis()
                                .text_color(rgb(0xa9a9a9))
                                .child(subtitle),
                        )
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if library {
                            app.go(Page::Library(id.clone(), title.clone()), cx)
                        } else {
                            app.open(id.clone(), cx)
                        }
                    }));
                row = row.child(self.styles.apply(
                    card,
                    if wide {
                        "card overflowBackdropCard"
                    } else {
                        "card portraitCard"
                    },
                ));
            }
            let mut heading = div().id(("heading", index)).mt_5().flex().items_center().child(
                self.styles.apply(
                    div()
                        .flex_1()
                        .text_xl()
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.clone()),
                    "sectionTitle",
                ),
            );
            if home && items.len() > cols as usize {
                for (id, glyph, direction) in [("previous", "\u{e76b}", 1.), ("next", "\u{e76c}", -1.)] {
                    let handle = self.shelves[index].clone();
                    heading = heading.child(icon(id, glyph).h_8().on_click(cx.listener(move |_, _, _, cx| {
                        let x = handle.offset().x + px(direction * cols * (width + 14.));
                        handle.set_offset(point(x.clamp(-handle.max_offset().x, px(0.)), px(0.)));
                        cx.notify();
                    })));
                }
            }
            view = view.child(heading).child(row);
        }
        self.content.rows = rows;
        if self.offset > 0 || self.content.more {
            let mut pager = div().flex().gap_3().mt_4();
            for (label, next) in [("Previous", false), ("Next", true)] {
                if if next { self.content.more } else { self.offset > 0 } {
                    pager = pager.child(button(label, label).on_click(cx.listener(move |app, _, _, cx| {
                        app.offset = if next {
                            app.offset + 60
                        } else {
                            app.offset.saturating_sub(60)
                        };
                        app.reload(cx);
                    })));
                }
            }
            view = view.child(pager);
        }
        if self.loading {
            view = view.child(div().py_4().text_color(rgb(0xaaaaaa)).child("Loading..."))
        }
        view.into_any_element()
    }
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.styles.frame(window, cx);
        let mut root = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family("Segoe UI")
            .text_color(rgb(0xf6f6f6))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|app, event: &KeyDownEvent, window, cx| {
                if app.client.is_some() && app.focus.is_focused(window) {
                    app.plugins.key(&event.keystroke);
                }
                if let Some(video) = &mut app.video {
                    video.key(&event.keystroke.key, window);
                    cx.notify()
                } else if event.keystroke.key == "escape" && !app.history.is_empty() {
                    app.back(cx)
                }
            }));
        if let Some(video) = &self.video {
            let now = video.session.as_ref().and_then(|session| session.now_playing());
            let slot = self.plugins.slot("player", now.as_ref().map(|n| &n.item), cx);
            root = root.child(video.view(cx, slot, &self.styles));
        } else {
            root = self.styles.apply(root.bg(rgb(0x101010)), "backgroundContainer");
            if self.client.is_some() {
                let mut header = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h_16()
                    .flex_shrink_0()
                    .px_5()
                    .bg(rgb(0x080808));
                let left = div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .when(!self.history.is_empty(), |d| {
                        d.child(icon("back", "\u{e72b}").on_click(cx.listener(|app, _, _, cx| app.back(cx))))
                    })
                    .when(window.viewport_size().width > px(790.), |d| d.child(brand()));
                let mut tabs = div().flex().items_center().gap_2();
                for (label, page) in [
                    ("Home", Page::Home),
                    ("Favorites", Page::Favorites),
                    ("Themes", Page::Themes),
                    ("Plugins", Page::Plugins),
                ] {
                    let active = self.page == page;
                    tabs = tabs.child(
                        self.styles
                            .apply(
                                button(label, label).px_3().bg(transparent_black()).when(active, |d| {
                                    d.text_color(rgb(0x00b4ef)).border_b_2().border_color(rgb(0x00a4dc))
                                }),
                                if active {
                                    "emby-tab-button emby-tab-button-active"
                                } else {
                                    "emby-tab-button"
                                },
                            )
                            .on_click(cx.listener(move |app, _, _, cx| app.go(page.clone(), cx))),
                    );
                }
                let right = div()
                    .flex()
                    .gap_2()
                    .child(icon("search", "\u{e721}").on_click(cx.listener(|app, _, window, cx| {
                        app.go(Page::Search(String::new()), cx);
                        app.search.read(cx).focus_handle(cx).focus(window, cx);
                    })))
                    .child(
                        button("logout", "Sign Out")
                            .bg(transparent_black())
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.plugins.session(None);
                                if let Some(client) = app.client.take() {
                                    cx.background_spawn(async move {
                                        let _ = client.logout();
                                    })
                                    .detach()
                                }
                                app.store.update(|s| {
                                    let id = s.active_server.take();
                                    s.servers.retain(|v| Some(&v.id) != id.as_ref())
                                });
                                app.go(Page::Home, cx);
                            })),
                    );
                header = header.child(left).child(tabs).child(right);
                root = root.child(self.styles.apply(header, "skinHeader"));
            }
            if let Some(update) = &self.update {
                let label = if self.installer.is_some() {
                    "Restart and install"
                } else {
                    "Download"
                };
                root = root.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .py_2()
                        .child(format!("Jellyfin Client {}", update.version))
                        .child(button("update", label).on_click(cx.listener(|app, _, _, cx| {
                            if let Some(installer) = &app.installer {
                                match app.store.flush().and_then(|_| installer.install()) {
                                    Ok(()) => cx.quit(),
                                    Err(e) => {
                                        app.notice = e.to_string();
                                        cx.notify()
                                    }
                                }
                            } else if !app.downloading
                                && let Some(update) = app.update.take()
                            {
                                app.downloading = true;
                                let task = cx.background_spawn(async move {
                                    let result = update.download().map_err(|e| e.to_string());
                                    (update, result)
                                });
                                cx.spawn(async move |this, cx| {
                                    let (update, result) = task.await;
                                    let _ = this.update(cx, |app, cx| {
                                        app.downloading = false;
                                        app.update = Some(update);
                                        match result {
                                            Ok(path) => app.installer = Some(path),
                                            Err(e) => app.notice = format!("Update failed. {e}"),
                                        }
                                        cx.notify();
                                    });
                                })
                                .detach();
                                cx.notify();
                            }
                        })))
                        .child(button("later", "Later").on_click(cx.listener(|app, _, _, cx| {
                            app.update = None;
                            app.installer = None;
                            cx.notify();
                        }))),
                );
            } else if self.downloading {
                root = root.child(div().p_3().child("Downloading update..."));
            }
            if !self.notice.is_empty() {
                root = root.child(
                    div()
                        .id("notice")
                        .mx_8()
                        .my_2()
                        .p_3()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(0x565656))
                        .bg(rgb(0x292929))
                        .cursor_pointer()
                        .child(self.notice.clone())
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.notice.clear();
                            cx.notify()
                        })),
                );
            }
            let content = if self.client.is_none() {
                let mut form = div()
                    .flex()
                    .flex_col()
                    .w(px(355.))
                    .gap_4()
                    .child(div().flex().justify_center().mb_5().child(brand()));
                for (label, input) in [
                    ("Server", &self.address),
                    ("Username", &self.username),
                    ("Password", &self.password),
                ] {
                    form = form.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_sm().text_color(rgb(0xcacaca)).child(label))
                            .child(Input::new(input)),
                    );
                }
                form = form.child(
                    self.styles
                        .apply(
                            button("login", if self.loading { "Connecting..." } else { "Sign In" })
                                .mt_3()
                                .bg(rgb(0x008cbf)),
                            "button-submit",
                        )
                        .on_click(cx.listener(|app, _, window, cx| app.login(None, window, cx))),
                );
                div()
                    .size_full()
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(self.styles.apply(form, "readOnlyContent loginPage"))
                    .into_any_element()
            } else {
                match self.page {
                    Page::Themes => self.styles.view(window, cx),
                    Page::Custom(ref route) => div()
                        .id("custom-page")
                        .size_full()
                        .overflow_y_scroll()
                        .px_8()
                        .py_4()
                        .child(self.plugins.slot(&format!("page/{route}"), None, cx))
                        .into_any_element(),
                    Page::Plugins => div()
                        .id("plugins-page")
                        .size_full()
                        .overflow_y_scroll()
                        .px_8()
                        .py_4()
                        .child(self.plugins.view(window, cx))
                        .into_any_element(),
                    _ => self.library(window, cx),
                }
            };
            root = root.child(div().flex_1().min_h_0().child(content));
        }
        root.children(self.plugins.dialog(cx))
    }
}
