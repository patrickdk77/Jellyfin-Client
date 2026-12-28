//! The dialog, the page and the marks on a desktop and a phone.
use super::*;
use crate::ui::button;
use gpui_kit::component::{
    Icon,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    plot::shape::{Arc as RingArc, ArcData},
    switch::Switch,
};
use std::f32::consts::TAU;

const ACCENT: u32 = 0x00a4dc;
const HERE: u32 = 0x4cc8f0;
const WARNING: u32 = 0xff8a7a;
const QUIET: u32 = 0x9a9a9a;

/// A ring that is full to some percent, with something in its middle.
pub(crate) fn ring(percent: f32, color: Rgba, width: f32) -> Div {
    let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let radius = f32::from(bounds.size.width.min(bounds.size.height)) / 2.;
        let arc = RingArc::new().inner_radius(radius * (1. - width)).outer_radius(radius);
        let part = |from: f32, to: f32| ArcData::new(&(), 0, 100., from * TAU, to * TAU);
        arc.paint(&part(0., 1.), rgba(0xffffff38), &bounds, window);
        if percent > 0. {
            let end = (percent / 100.).clamp(0.01, 1.);
            arc.paint(&part(0., end), color, &bounds, window);
        }
    };
    div()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .child(canvas(|_, _, _| (), paint).absolute().inset_0().size_full())
}

/// The mark of a title that is on the device: an arrow that has arrived.
pub(crate) fn here(size: Rems) -> Div {
    div()
        .size(size)
        .rounded_full()
        .bg(rgb(HERE))
        .flex()
        .items_center()
        .justify_center()
        .child(
            Icon::new(IconName::ArrowDownToLine)
                .size(size * 0.68)
                .text_color(rgb(0x0c0c0c)),
        )
}

/// The small mark in front of the second line of a card.
pub(crate) fn small(mark: Mark) -> Div {
    let size = rems(0.85);
    let element = match mark {
        Mark::Here => here(size).into_any_element(),
        Mark::Waiting => Icon::new(IconName::Clock).size(size).into_any_element(),
        Mark::Failed(_) => Icon::new(IconName::TriangleAlert)
            .size(size)
            .text_color(rgb(WARNING))
            .into_any_element(),
        Mark::Stopped(percent) => ring(percent, rgb(QUIET), 0.33).size(size).into_any_element(),
        Mark::Loading(percent) | Mark::Some(_, _, percent) => {
            ring(percent, rgb(ACCENT), 0.33).size(size).into_any_element()
        }
    };
    div().flex_shrink_0().child(element)
}

/// What stands in the button of a mark.
pub(crate) fn large(mark: Mark, size: Rems) -> AnyElement {
    let ring = |color: u32| ring(mark.percent(), rgb(color), 0.16).size(size);
    let number = |text: String| div().text_size(size * 0.39).font_weight(FontWeight::MEDIUM).child(text);
    match mark {
        Mark::Here => here(size * 0.675).into_any_element(),
        Mark::Waiting => ring(ACCENT)
            .child(Icon::new(IconName::Clock).size_4())
            .into_any_element(),
        Mark::Loading(percent) => ring(ACCENT).child(number(format!("{percent:.0}"))).into_any_element(),
        Mark::Stopped(_) => ring(QUIET)
            .child(Icon::new(IconName::Pause).size_4())
            .into_any_element(),
        Mark::Failed(_) => ring(WARNING)
            .child(
                number("!".to_owned())
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(WARNING)),
            )
            .into_any_element(),
        Mark::Some(here, all, _) => ring(ACCENT).child(number(format!("{here}/{all}"))).into_any_element(),
    }
}

fn low(text: impl Into<SharedString>) -> Div {
    div().text_sm().text_color(rgb(0xa9a9a9)).child(text.into())
}

/// A choice of the dialog, with the circle of a radio button.
fn option(id: (&'static str, usize), is_on: bool, name: impl IntoElement, right: String) -> Stateful<Div> {
    let circle = div().size(rems(1.1)).flex_shrink_0().rounded_full();
    let circle = if is_on {
        let dot = div().size(rems(0.44)).rounded_full().bg(white());
        circle.bg(rgb(ACCENT)).flex().items_center().justify_center().child(dot)
    } else {
        circle.border_2().border_color(rgb(0x8a8a8a))
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(rems(0.8))
        .min_h(rems(2.6))
        .px(rems(0.75))
        .py(rems(0.3))
        .rounded_md()
        .cursor_pointer()
        .when(is_on, |d| d.bg(rgb(0x2f3136)))
        .hover(|d| d.bg(rgb(0x2f3136)))
        .child(circle)
        .child(div().flex_1().min_w_0().child(name))
        .child(div().flex_shrink_0().text_sm().text_color(rgb(0xc6c6c6)).child(right))
}

/// The line of a menu that only says something.
fn note(text: String) -> PopupMenuItem {
    let text = SharedString::from(text);
    PopupMenuItem::element(move |_: &mut Window, _: &mut App| {
        div()
            .max_w(rems(22.))
            .whitespace_normal()
            .text_color(rgb(0xa8a8a8))
            .child(text.clone())
    })
    .disabled(true)
}

fn add_acts(mut menu: PopupMenu, app: &WeakEntity<Desktop>, item: &Item, acts: &[Act]) -> PopupMenu {
    for act in acts.iter().copied() {
        let (app, item) = (app.clone(), item.clone());
        let entry = PopupMenuItem::new(act.name()).icon(act.icon());
        menu = menu.item(entry.on_click(move |_, window, cx| {
            let _ = app.update(cx, |app, cx| app.act(act, &item, window, cx));
        }));
    }
    menu
}

impl Desktop {
    /// A dialog that does not touch the edges of a phone.
    fn with_margin(panel: Stateful<Div>, window: &Window) -> Stateful<Div> {
        panel.max_w(window.viewport_size().width - window.rem_size() * 2.)
    }

    /// Whether there is not enough room for two columns in a line.
    fn is_narrow(window: &Window) -> bool {
        window.viewport_size().width / window.rem_size() < 43.
    }

    /// The button that says how far the download of a title is. Its list has what can be done.
    pub(crate) fn mark_button(&self, item: &Item, cx: &mut Context<Self>) -> Option<Div> {
        let mark = self.mark_of(&item.id)?;
        let app = cx.weak_entity();
        let title = item.clone();
        let menu = move |menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>| {
            let Some(this) = app.upgrade() else { return menu };
            let this = this.read(cx);
            let Some(store) = this.downloads.store.as_ref() else {
                return menu;
            };
            let overview = &this.downloads.overview;
            let Some(mark) = overview.marks.get(&title.id).copied() else {
                return menu;
            };
            let mut acts = acts(store, mark, &title);
            acts.retain(|act| *act != Act::Quality || !this.is_away());
            let text = describe(store, overview, &title);
            add_acts(menu.item(note(text)), &app, &title, &acts)
        };
        let button = Button::new("download-mark").ghost().p_0().rounded_full().size_10();
        Some(
            div()
                .bg(rgba(0x0c1017aa))
                .rounded_full()
                .child(button.child(large(mark, rems(2.))).dropdown_menu(menu)),
        )
    }

    /// The button in the header that opens the page. It is there while there are downloads, or while their folder is
    /// missing.
    pub(crate) fn downloads_button(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let overview = &self.downloads.overview;
        if !self.has_downloads_page() {
            return None;
        }
        let is_busy = overview.progress.is_some();
        let percent = overview.progress.as_ref().and_then(Progress::percent);
        let inner = if is_busy {
            ring(percent.unwrap_or_default() as f32, rgb(ACCENT), 0.18)
                .size(rems(1.42))
                .child(Icon::new(IconName::ArrowDownToLine).size(rems(0.7)))
                .into_any_element()
        } else {
            Icon::new(IconName::Download).size_5().into_any_element()
        };
        Some(
            button("downloads", "")
                .size_9()
                .px_0()
                .rounded_full()
                .bg(transparent_black())
                .child(inner)
                .tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Downloads")).build(window, cx))
                .on_click(cx.listener(|app, _, _, cx| app.go(Page::Downloads(None), cx))),
        )
    }

    /// The bar for the disk: what the downloads use, and what else is on it.
    fn room_bar(overview: &Overview) -> Div {
        let part = |bytes: u64| {
            overview
                .disk
                .map(|disk| (bytes as f32 / disk.max(1) as f32).clamp(0., 1.))
        };
        let full = overview
            .disk
            .zip(overview.free)
            .map(|(disk, free)| disk.saturating_sub(free));
        let fill = |width: Option<f32>, color: u32| {
            let width = relative(width.unwrap_or_default());
            div().absolute().left_0().top_0().h_full().w(width).bg(rgb(color))
        };
        div()
            .relative()
            .h(rems(0.35))
            .rounded(rems(0.2))
            .overflow_hidden()
            .bg(rgba(0xffffff2e))
            .child(fill(full.and_then(part), 0x5c6066))
            .child(fill(part(overview.used).map(|part| part.max(0.002)), ACCENT))
    }

    fn act_button(act: Act, id: (&'static str, usize), item: &Item, cx: &mut Context<Self>) -> Stateful<Div> {
        let item = item.clone();
        div()
            .id(id)
            .size_10()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|d| d.bg(rgba(0xffffff18)))
            .child(Icon::new(act.icon()).size(rems(1.1)))
            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(act.name()).build(window, cx))
            .on_click(cx.listener(move |app, _, window, cx| {
                cx.stop_propagation();
                app.act(act, &item, window, cx);
            }))
    }

    fn download_line(&mut self, n: usize, line: Line, is_narrow: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let is_wide = matches!(line.item.kind.as_str(), "Episode" | "Video" | "MusicVideo");
        let is_square = matches!(
            line.item.kind.as_str(),
            "Audio" | "MusicAlbum" | "Playlist" | "AudioBook"
        );
        let [width, height] = match (is_narrow, is_wide, is_square) {
            (false, true, _) => [5.6, 3.15],
            (false, _, true) => [3.15, 3.15],
            (false, ..) => [2.7, 4.05],
            (true, true, _) => [4.4, 2.48],
            (true, _, true) => [2.6, 2.6],
            (true, ..) => [2.35, 3.5],
        };
        // A mark would cover most of such a small picture.
        let mut plain = line.item.clone();
        plain.user_data = Default::default();
        let picture = div()
            .w(rems(width))
            .h(rems(height))
            .flex_shrink_0()
            .child(self.picture(&plain, is_wide, None));
        let picture = div()
            .w(rems(if is_narrow { 4.4 } else { 5.6 }))
            .flex_shrink_0()
            .flex()
            .justify_center()
            .child(picture);
        let (name, facts) = if is_narrow {
            (line.short.0.clone(), line.short.1.clone())
        } else {
            (line.name.clone(), line.facts.clone())
        };
        let warning = matches!(line.mark, Mark::Failed(_)).then(|| {
            let icon = Icon::new(IconName::TriangleAlert).size(rems(0.85));
            icon.flex_shrink_0().text_color(rgb(WARNING))
        });
        let bar = line.percent().map(|percent| {
            div()
                .mt_2()
                .h(rems(0.22))
                .rounded_full()
                .overflow_hidden()
                .bg(rgba(0xffffff2e))
                .child(div().h_full().w(relative(percent / 100.)).bg(rgb(ACCENT)))
        });
        let text = div()
            .flex_1()
            .min_w_0()
            .child(div().truncate().child(name))
            .child(low(facts).flex().items_center().gap(rems(0.4)).children(warning))
            .children(bar);
        let right = (!is_narrow && !line.right.is_empty()).then(|| {
            let lines = line.right.iter().map(|text| div().child(text.clone()));
            let right = div().flex_shrink_0().text_right().text_sm().text_color(rgb(0xc6c6c6));
            right.children(lines)
        });
        let mut acts = div().flex().flex_shrink_0().when(is_narrow, |d| d.mr(rems(-0.6)));
        let is_here = line.mark == Mark::Here || line.acts.contains(&Act::Open);
        let (shown, more) = if is_here && !line.acts.contains(&Act::Remove) {
            line.acts.split_at(1)
        } else {
            (&line.acts[..], &[][..])
        };
        for (at, act) in shown.iter().enumerate() {
            acts = acts.child(Self::act_button(*act, ("download-act", n * 4 + at), &line.item, cx));
        }
        if !more.is_empty() {
            let (app, item) = (cx.weak_entity(), line.item.clone());
            let is_away = self.is_away();
            let more: Vec<_> = more
                .iter()
                .copied()
                .filter(|act| !is_away || *act == Act::RemoveDownload || *act == Act::RemoveDownloads)
                .collect();
            acts = acts.child(
                Button::new(("download-more", n))
                    .ghost()
                    .size_10()
                    .rounded_full()
                    .icon(IconName::EllipsisVertical)
                    .dropdown_menu(move |menu, _, _| add_acts(menu, &app, &item, &more)),
            );
        }
        let item = line.item.clone();
        let is_open = line.acts.contains(&Act::Open);
        div()
            .id(("download", n))
            .flex()
            .items_center()
            .gap(rems(if is_narrow { 0.75 } else { 1. }))
            .py(rems(if is_narrow { 0.45 } else { 0.55 }))
            .when(!is_narrow, |d| d.px(rems(0.6)))
            .rounded_md()
            .cursor_pointer()
            .hover(|d| d.bg(rgba(0xffffff0a)))
            .on_click(cx.listener(move |app, _, window, cx| {
                if is_open {
                    app.act(Act::Open, &item, window, cx);
                } else {
                    app.open(item.id.clone(), cx);
                }
            }))
            .child(picture)
            .child(text)
            .children(right)
            .child(acts)
    }

    /// The page with everything that is here or on its way, or with one show of it.
    pub(crate) fn downloads_page(
        &mut self,
        open: Option<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_narrow = Self::is_narrow(window);
        let side = rems(if is_narrow { 0. } else { 0.6 });
        let page = div()
            .id("downloads-page")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(margin(window.rem_size() * if is_narrow { 1.5 } else { 2. }, TV_SIDE))
            .pt(rems(1.4))
            .pb_8();
        let column = div().w_full().max_w(rems(56.25)).flex().flex_col();
        let whole = |column: Div| {
            page.child(div().flex().justify_center().child(column))
                .into_any_element()
        };
        if let Some(text) = self.downloads.moving.clone() {
            let title = div().px(side).pb_4().text_2xl().child(t!("Downloads"));
            return whole(column.child(title).child(low(text).px(side)));
        }
        if let Some(dir) = self.downloads.gone.clone() {
            let icon = Icon::new(IconName::Unplug).size(rems(1.6)).text_color(rgb(0xffb86b));
            let text = t!(
                "%{folder}. Is the drive connected? Nothing is lost, the app only waits for it.",
                folder = dir.display()
            );
            let words = div()
                .flex_1()
                .min_w_0()
                .child(t!("The folder with your downloads is not there."))
                .child(low(text));
            let again = button("look-again", t!("Look again"))
                .on_click(cx.listener(|app, _, _, cx| app.reopen_downloads(offline::Moves::Now, cx)));
            // It looks like the one next to it, which has no menu.
            let other = Button::new("other-folder").ghost().h_10().px_4().bg(rgb(0x292929));
            let other = other.child(div().text_size(rems(1.)).child(t!("Another folder")));
            let other = self.folder_button(other, cx);
            let card = div()
                .mx(side)
                .px_5()
                .py_4()
                .rounded_lg()
                .bg(rgb(0x222326))
                .flex()
                .flex_wrap()
                .items_center()
                .gap_4()
                .child(icon.flex_shrink_0())
                .child(words.when(is_narrow, |d| d.min_w(rems(12.))))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(again)
                        .when(!cfg!(mobile), |d| d.child(other)),
                );
            return whole(
                column
                    .child(div().px(side).pb_4().text_2xl().child(t!("Downloads")))
                    .child(card),
            );
        }
        let overview = self.downloads.overview.clone();
        let Some(Shown { head, parts, .. }) = self.downloads.shown.clone().filter(|shown| shown.open == open) else {
            // The disk has not answered yet.
            return whole(div());
        };
        // The page of a show has its switch, also without an episode.
        if parts.is_empty() && head.is_none() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(rems(0.6))
                .px_4()
                .child(Icon::new(IconName::Download).size(rems(2.6)).text_color(rgb(0x8a8a8a)))
                .child(
                    div()
                        .mt_2()
                        .text_xl()
                        .font_weight(FontWeight::MEDIUM)
                        .child(t!("Nothing is downloaded")),
                )
                .child(
                    div()
                        .text_center()
                        .text_color(rgb(0xc6c6c6))
                        .child(t!("Open a film, a show or an album, then the dots, then Download.")),
                )
                .into_any_element();
        }
        let mut column = match head {
            Some((item, facts, keep)) => column.child(self.group_head(item, facts, keep, side, cx)),
            None => {
                let is_stopped = overview.is_stopped;
                let (glyph, name) = if is_stopped {
                    (IconName::Play, t!("Go on with all"))
                } else {
                    (IconName::Pause, t!("Stop all"))
                };
                let is_waiting = |mark: &Mark| matches!(mark, Mark::Waiting | Mark::Loading(_));
                let has_open = overview.marks.values().any(is_waiting);
                let stop = has_open.then(|| {
                    button("stop-downloads", name)
                        .h(rems(2.2))
                        .gap_2()
                        .flex_row_reverse()
                        .child(Icon::new(glyph).size(rems(0.9)))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.stop_downloads(!is_stopped);
                            cx.notify();
                        }))
                });
                let app = cx.weak_entity();
                let more = Button::new("downloads-more")
                    .ghost()
                    .size_10()
                    .rounded_full()
                    .icon(IconName::EllipsisVertical)
                    .dropdown_menu(move |mut menu, _, _| {
                        for (name, icon) in [
                            (texts!("Remove what is watched"), IconName::Check),
                            (texts!("Remove everything"), IconName::Trash),
                            (texts!("Settings"), IconName::Settings),
                        ] {
                            let app = app.clone();
                            menu = menu.item(PopupMenuItem::new(t(name)).icon(icon).on_click(move |_, _, cx| {
                                let _ = app.update(cx, |app, cx| {
                                    match name {
                                        "Remove everything" => app.ask(tv::Question::Downloads),
                                        "Settings" => {
                                            app.section = SettingsSection::Downloads;
                                            app.go(Page::Settings, cx);
                                        }
                                        _ => app.remove_watched_downloads(),
                                    }
                                    cx.notify();
                                });
                            }));
                        }
                        menu
                    });
                let title = div()
                    .px(side)
                    .pb_2()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1().text_2xl().child(t!("Downloads")))
                    .children(stop)
                    .child(more);
                let room = div()
                    .px(side)
                    .mt_2()
                    .child(Self::room_bar(&overview))
                    .child(low(room(&overview)).mt(rems(0.45)));
                column.child(title).child(room)
            }
        };
        #[cfg(target_os = "android")]
        if overview.waits_for == WaitsFor::Network && !is_tv() {
            let icon = Icon::new(IconName::Wifi).size(rems(1.2)).text_color(rgb(0xffb86b));
            let allow = button("mobile-data", t!("Use mobile data"))
                .text_size(rems(0.85))
                .px(rems(0.7))
                .flex_shrink_0();
            let card = div()
                .mx(side)
                .mt(rems(0.9))
                .px(rems(0.9))
                .py(rems(0.7))
                .rounded_lg()
                .bg(rgb(0x222326))
                .flex()
                .items_center()
                .gap(rems(0.8))
                .child(icon.flex_shrink_0())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(rems(0.9))
                        .line_height(relative(1.35))
                        .child(t!("No Wi-Fi. The downloads go on when it is back.")),
                )
                .child(allow.on_click(cx.listener(|_, _, _, cx| {
                    keeper::MAY_COST.store(true, std::sync::atomic::Ordering::Relaxed);
                    cx.notify();
                })));
            column = column.child(card);
        }
        let mut n = 0;
        for part in parts {
            if !part.name.is_empty() {
                let name = div().font_weight(FontWeight::MEDIUM).child(part.name);
                column = column.child(name.px(side).mt(rems(1.35)).mb(rems(0.25)));
            }
            for line in part.lines {
                column = column.child(self.download_line(n, line, is_narrow, cx));
                n += 1;
            }
        }
        whole(column)
    }

    /// The button for another folder. Who has chosen one before can also go back to the one of the app.
    fn folder_button(&self, button: Button, cx: &mut Context<Self>) -> AnyElement {
        if self.store.get().playback.download_folder.is_empty() {
            let choose = cx.listener(|app, _, window, cx| app.choose_download_folder(window, cx));
            return button.on_click(choose).into_any_element();
        }
        let app = cx.weak_entity();
        button
            .dropdown_menu(move |menu, _, _| {
                let (other, usual) = (app.clone(), app.clone());
                let other = PopupMenuItem::new(t!("Choose another folder")).on_click(move |_, window, cx| {
                    let _ = other.update(cx, |app, cx| app.choose_download_folder(window, cx));
                });
                let usual = PopupMenuItem::new(t!("Back to the usual folder")).on_click(move |_, _, cx| {
                    let _ = usual.update(cx, |app, cx| app.move_downloads(None, cx));
                });
                menu.item(other).item(usual)
            })
            .into_any_element()
    }

    /// The upper part of the page of one show, album or playlist.
    fn group_head(&self, item: Item, facts: String, keep: Option<usize>, side: Rems, cx: &mut Context<Self>) -> Div {
        let is_show = item.kind == "Series";
        let keeps = is_show.then(|| {
            let series = item.clone();
            let count = Self::dropdown(
                "keep-episodes".into(),
                keep_choices(),
                keep,
                move |app, count| app.keep_episodes(series.clone(), count),
                cx,
            );
            div()
                .flex()
                .items_center()
                .gap(rems(0.7))
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(0xc6c6c6))
                        .child(t!("Keep the next here")),
                )
                .child(count)
        });
        let acts = if item.kind == "Playlist" && !self.is_away() {
            vec![Act::Update, Act::RemoveDownloads]
        } else {
            vec![Act::RemoveDownloads]
        };
        let app = cx.weak_entity();
        let title = item.clone();
        let more = Button::new("downloads-more")
            .ghost()
            .size_10()
            .rounded_full()
            .icon(IconName::EllipsisVertical)
            .dropdown_menu(move |menu, _, _| add_acts(menu, &app, &title, &acts));
        div()
            .px(side)
            .pb(rems(0.8))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rems(0.7))
            .child(
                div()
                    .flex_1()
                    .min_w(rems(10.))
                    .child(div().text_2xl().child(item.name.clone()))
                    .child(low(facts)),
            )
            .children(keeps)
            .child(more)
    }

    /// The dialog that asks what to take along.
    pub(crate) fn download_dialog(
        &self,
        wanted: &Wanted,
        panel: Stateful<Div>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let is_narrow = Self::is_narrow(window);
        fn change(app: &mut Desktop, change: impl FnOnce(&mut Wanted)) {
            if let Some(media::Dialog::Download(wanted)) = &mut app.media_dialog {
                change(wanted);
            }
        }
        let titles = wanted.chosen(wanted.which);
        let mut choices = div().flex().flex_col().flex_shrink_0().gap(rems(0.15)).mx(rems(-0.4));
        let line = |name: &'static str, list: AnyElement| {
            let name = div().text_sm().text_color(rgb(0xc6c6c6)).child(name);
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .gap_4()
                .child(name)
                .child(list)
        };
        let mut more = Vec::new();
        if wanted.is_show() {
            for (n, which) in [Which::All, Which::NotWatched, Which::Next].into_iter().enumerate() {
                let titles = wanted.chosen(which);
                if titles.is_empty() {
                    continue;
                }
                let is_next = which == Which::Next;
                let name = if is_next {
                    let counts = COUNTS.map(|count| (count, count.to_string()));
                    let count = Self::dropdown(
                        "next-episodes".into(),
                        counts.to_vec(),
                        wanted.count,
                        |app, count| change(app, |wanted| (wanted.count, wanted.which) = (count, Which::Next)),
                        cx,
                    );
                    // The list stands where the sentence has the number.
                    let words = t!("The next %{count} not watched", count = '\n');
                    let (before, after) = words.split_once('\n').unwrap_or((&words, ""));
                    let line = div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(rems(0.8))
                        .whitespace_nowrap();
                    let part = |text: &str| (!text.trim().is_empty()).then(|| div().child(text.trim().to_owned()));
                    line.children(part(before))
                        .child(div().flex_none().child(count))
                        .children(part(after))
                        .into_any_element()
                } else {
                    div().child(wanted.which_name(which)).into_any_element()
                };
                let right = if is_next && is_narrow {
                    String::new()
                } else {
                    wanted.size(&titles, wanted.quality)
                };
                choices = choices.child(option(("episodes", n), wanted.which == which, name, right).on_click(
                    cx.listener(move |app, _, _, cx| {
                        change(app, |wanted| wanted.which = which);
                        cx.notify();
                    }),
                ));
            }
            if wanted.may_keep() {
                let words = div()
                    .flex_1()
                    .min_w_0()
                    .child(div().child(wanted.keep_name()))
                    .child(low(t!(
                        "An episode that you have watched goes away and the next one comes."
                    )));
                let switch = Switch::new("keep-next")
                    .color(rgb(ACCENT))
                    .checked(wanted.keep)
                    .on_click(cx.listener(|app, on: &bool, _, cx| {
                        let on = *on;
                        change(app, |wanted| wanted.keep = on);
                        cx.notify();
                    }));
                let keep = div().flex().flex_shrink_0().items_center().gap_4().px(rems(0.35));
                more.push(keep.child(words).child(switch).into_any_element());
            }
        }
        let qualities = wanted.qualities();
        if wanted.is_single() && wanted.opened().is_some_and(|source| source.video().is_some()) {
            let versions = wanted.titles.first().map_or(&[][..], |title| &title.media_sources);
            if versions.len() > 1 {
                let names = jfc_core::quality::version_labels(versions).into_iter();
                let names = versions
                    .iter()
                    .zip(names)
                    .map(|(source, name)| (source.id.clone(), name));
                let list = Self::dropdown(
                    "download-version".into(),
                    names.collect(),
                    wanted.source.clone(),
                    |app, id| change(app, |wanted| wanted.choose_version(id)),
                    cx,
                );
                choices = choices.child(line(t!("Version"), list.into_any_element()).px(rems(0.4)).pb_2());
            }
            for (n, quality) in qualities.into_iter().enumerate() {
                let original = wanted.opened().filter(|_| quality.is_none());
                let facts = original.map(|source| {
                    let facts = jfc_core::quality::version_labels(std::slice::from_ref(source)).remove(0);
                    low(t!("%{facts}, every sound track and all subtitles", facts = facts))
                });
                let name = div().child(quality_label(quality)).children(facts);
                choices = choices.child(
                    option(
                        ("quality", n),
                        wanted.quality == quality,
                        name,
                        wanted.size(&titles, quality),
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        change(app, |wanted| wanted.quality = quality);
                        cx.notify();
                    })),
                );
            }
        } else if qualities.len() > 1 {
            let names = qualities.into_iter().map(|quality| (quality, quality_label(quality)));
            let list = Self::dropdown(
                "download-quality".into(),
                names.collect(),
                wanted.quality,
                |app, quality| change(app, |wanted| wanted.quality = quality),
                cx,
            );
            more.push(line(t!("Quality"), list.into_any_element()).into_any_element());
        } else if !wanted.is_show() {
            let count = plural!("%{count} title", "%{count} titles", count = titles.len());
            let size = wanted.size(&titles, None);
            choices = choices.child(
                div()
                    .flex()
                    .justify_between()
                    .px(rems(0.4))
                    .child(count)
                    .child(low(size)),
            );
        }
        more.extend(wanted.note().map(|note| low(note).flex_shrink_0().into_any_element()));
        for (name, tracks, current) in [
            (texts!("Sound"), wanted.sounds(), wanted.audio),
            (
                texts!("Subtitles in the picture"),
                wanted.drawn_subtitles(),
                wanted.subtitle,
            ),
        ] {
            let is_sound = name == "Sound";
            if tracks.len() < 2 {
                continue;
            }
            let list = Self::dropdown(
                format!("download-{name}"),
                tracks,
                current,
                move |app, index| {
                    change(app, |wanted| {
                        if is_sound {
                            wanted.audio = index;
                        } else {
                            wanted.subtitle = index;
                        }
                    })
                },
                cx,
            );
            more.push(line(t(name), list.into_any_element()).into_any_element());
        }
        let free = wanted.free.map(free_text).unwrap_or_default();
        let free = if is_narrow && wanted.is_show() {
            let size = sentence(&wanted.size(&titles, wanted.quality));
            format!("{size}. {free}")
        } else {
            free
        };
        let is_empty = titles.is_empty();
        let save = can_download().then(|| {
            let name = if wanted.is_single() {
                t!("Save as a file")
            } else {
                t!("Save as files")
            };
            button("save-files", name)
                .flex_shrink_0()
                .on_click(cx.listener(|app, _, window, cx| {
                    if let Some(media::Dialog::Download(wanted)) = app.media_dialog.take() {
                        let items = wanted
                            .item
                            .clone()
                            .map_or_else(|| wanted.titles.clone(), |item| vec![item]);
                        app.media_action(texts!("Save as files"), items, false, window, cx);
                    }
                    cx.notify();
                }))
        });
        Self::with_margin(panel, window)
            .child(
                div()
                    .flex_shrink_0()
                    .text_xl()
                    .font_weight(FontWeight::MEDIUM)
                    .child(wanted.name()),
            )
            .child(choices)
            .children(more)
            .child(low(free).flex_shrink_0())
            .child(
                button("start-download", t!("Download"))
                    .flex_shrink_0()
                    .bg(rgb(0x007da9))
                    .when(is_empty, |d| d.opacity(0.45))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if !is_empty {
                            app.download_wanted(cx);
                        }
                    })),
            )
            .children(save)
    }

    /// Asks what happens to the downloads when the user signs out.
    pub(crate) fn sign_out_dialog(
        &self,
        panel: Stateful<Div>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut panel = Self::with_margin(panel, window)
            .child(div().text_xl().font_weight(FontWeight::MEDIUM).child(t!("Sign out?")));
        for text in self.sign_out_words() {
            panel = panel.child(text);
        }
        let answer = |id: &'static str, name: &'static str, deletes: bool| {
            let button = button(id, name).flex_shrink_0().when(deletes, |d| d.bg(rgb(0x8f2d2d)));
            button.on_click(cx.listener(move |app, _, window, cx| {
                app.media_dialog = None;
                app.sign_out(deletes, window, cx);
                cx.notify();
            }))
        };
        panel
            .child(answer("keep-downloads", t(KEEP), false))
            .child(answer("delete-downloads", t(DELETE), true))
    }

    /// The section of the settings. Every line says what it does.
    pub(crate) fn download_settings(&self, panel: Div, groups: Vec<settings::Group>, cx: &mut Context<Self>) -> Div {
        let line = |name: &'static str, about: String| {
            let about = (!about.is_empty()).then(|| {
                let text = div().text_size(rems(0.8)).line_height(relative(1.35));
                text.text_color(rgb(0xa9a9a9)).child(about)
            });
            let name = div().text_sm().opacity(0.8).child(name);
            div()
                .min_h(rems(2.5))
                .mb_2()
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .child(div().flex_1().min_w_0().child(name).children(about))
        };
        let folder = self.download_dir().filter(|_| !cfg!(mobile)).map(|dir| {
            let text = self.downloads.moving.clone().unwrap_or_else(|| short_path(&dir));
            let change = Button::new("download-folder").label(t!("Change"));
            line(t!("Folder"), text).child(self.folder_button(change, cx))
        });
        let settings = groups.into_iter().flat_map(|group| group.settings).map(|setting| {
            let about = self.about_setting(&setting);
            let choices = (setting.choices)();
            let names = choices.iter().map(|choice| choice.name.clone()).enumerate().collect();
            let current = choices.iter().position(|choice| choice.is_on).unwrap_or(usize::MAX);
            let changes: std::rc::Rc<[_]> = choices.into_iter().map(|choice| choice.change).collect();
            let select = move |app: &mut Self, n: usize| app.change_setting(&*changes[n]);
            let list = Self::dropdown(format!("selector-{}", setting.name), names, current, select, cx);
            line(t(setting.name), about).child(list)
        });
        panel.children(folder).children(settings.collect::<Vec<_>>())
    }
}
