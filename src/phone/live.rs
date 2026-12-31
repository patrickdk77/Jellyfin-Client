//! Live TV on a phone: its four pages next to each other, the channels with what is on now, and the recordings. What
//! the guide knows and what can be recorded comes from `src/tv/guide.rs` and `src/tv/timers.rs`.

use super::{
    PhonePage, Screen,
    card::Shelf,
    frame::{Lead, Line, Sheet},
    parts::{End, Entry, Look, sheet_ink, words},
    player::filled,
    program::Day,
    sheet::phone_head,
};
use crate::{
    Desktop,
    browse::{self, Page},
    clock_format,
    grid::Shown,
    look,
    tv::{self, Rows, Shape},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::{
    api::{ImageKind, ImageOptions, Item},
    store::ChannelOrder,
};
use jfc_text::{t, texts};
use jiff::{Timestamp, tz::TimeZone};
use std::{
    ops::Range,
    sync::{Arc, atomic::Ordering},
    time::Instant,
};

/// A tab or a time, and what a finger can hit of it, in dp.
const PILL: f32 = 36.;
pub(super) const TARGET: f32 = 48.;
/// The height of a channel and of a recording, in dp.
const CHANNEL: f32 = 72.;
const RECORDING: f32 = 80.;
/// The logo of a channel, and the picture of a recording, in dp.
pub(super) const LOGO: [f32; 2] = [60., 44.];
const PICTURE: [f32; 2] = [112., 63.];
/// The sign for something that is recorded.
pub(super) const RED: u32 = 0xff5a5a;
const HEART: u32 = 0xff6b81;
/// How many rows without a title stand there until the first ones come.
const WAITING: usize = 8;

/// How wide a round button is, in dp.
#[derive(Clone, Copy)]
pub(super) enum Pill {
    /// The space at both sides of its words.
    Pad(f32),
    Width(f32),
}

/// The pages of Live TV.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tab {
    Channels,
    Guide,
    Recordings,
    Schedule,
}

impl Tab {
    fn of(page: &Page) -> Option<Self> {
        match page {
            Page::LiveTv => Some(Self::Channels),
            Page::Guide(_) => Some(Self::Guide),
            Page::Recordings => Some(Self::Recordings),
            Page::Timers(_) => Some(Self::Schedule),
            _ => None,
        }
    }

    fn page(self) -> Page {
        match self {
            Self::Channels => Page::LiveTv,
            Self::Guide => Page::Guide(tv::now().div_euclid(1800) * 1800),
            Self::Recordings => Page::Recordings,
            Self::Schedule => Page::Timers(false),
        }
    }

    /// Its name in English.
    fn name(self) -> &'static str {
        match self {
            Self::Channels => texts!("Channels"),
            Self::Guide => texts!("Guide"),
            Self::Recordings => texts!("Recordings"),
            Self::Schedule => texts!("Schedule"),
        }
    }

    /// The ones that a user has. Who may not record has nothing to plan.
    fn shown(may_record: bool) -> Vec<Self> {
        let tabs = [Self::Channels, Self::Guide, Self::Recordings, Self::Schedule];
        let tabs = tabs.into_iter().filter(|tab| may_record || *tab != Self::Schedule);
        tabs.collect()
    }
}

/// What the pages of Live TV need between two frames.
#[derive(Default)]
pub(crate) struct Kept {
    /// How far the tabs are moved, and the tab that they were moved for.
    tabs: (Option<Tab>, ScrollHandle),
    /// How much time the guide shows, in seconds. 0 until it was drawn.
    pub(super) long: i64,
    /// How far the times of the guide are moved, and the day and the present that they were moved for.
    pub(super) times: ((i64, i64), ScrollHandle),
    /// The programs of the channel whose list is open.
    pub(super) day: Option<Day>,
    /// How high the page was when its rows were drawn last.
    height: Pixels,
}

impl super::Frame {
    /// How much time the guide shows, in seconds.
    pub(crate) fn guide_long(&self) -> i64 {
        Some(self.live.long)
            .filter(|long| *long > 0)
            .unwrap_or(browse::GUIDE_TIME)
    }
}

/// Whether a page of Live TV or a sheet about a program is open.
fn has_times(page: &Page, sheet: Option<&Sheet>) -> bool {
    Tab::of(page).is_some() || matches!(sheet, Some(Sheet::Channel | Sheet::Day | Sheet::Program { .. }))
}

/// The time of day in the form of the user.
pub(super) fn clock(time: i64) -> String {
    let time = Timestamp::from_second(time).unwrap_or_default();
    time.to_zoned(TimeZone::system()).strftime(clock_format()).to_string()
}

pub(super) fn seconds(date: &Option<String>) -> Option<i64> {
    Some(date.as_ref()?.parse::<Timestamp>().ok()?.as_second())
}

/// How much of a program is over.
pub(super) fn part_over(start: i64, end: i64, now: i64) -> f32 {
    ((now - start) as f32 / (end - start).max(1) as f32).clamp(0., 1.)
}

/// The size of a number in the place of a logo, in dp. It has the usual size up to two digits.
fn number_size(number: &str, width: f32) -> f32 {
    let digits = number.chars().count().max(2) as f32;
    (width * 0.3).min(width * 0.85 / digits / 0.6)
}

/// The two lines of a recording. The server only knows the channel while it records.
fn recording_words(item: &Item, now: i64) -> [String; 2] {
    let [name, second] = tv::caption(item, None, false);
    let channel = item.channel_name.clone().filter(|name| !name.is_empty());
    let parts = if item.status.as_deref() == Some("InProgress") {
        let until = seconds(&item.end_date).map(|end| t!("until %{time}", time = clock(end)));
        vec![Some(t!("Recording now").to_owned()), until, channel]
    } else {
        let day = seconds(&item.date_created).map(|time| tv::day_name(time, now));
        // The caption of a film is its year, which is the one of the recording.
        let about = Some(second).filter(|text| !text.is_empty());
        let about = about.filter(|_| item.kind == "Episode" || tv::time_left(item).is_some());
        vec![day, channel, about]
    };
    [name, parts.into_iter().flatten().collect::<Vec<_>>().join(", ")]
}

impl Screen {
    /// Whether the tabs stand in the line at the top, as on a phone on its side.
    pub(super) fn has_tabs_above(&self) -> bool {
        self.has_rail() && !self.is_tablet()
    }

    /// How wide the page is, in dp.
    pub(super) fn page_dp(&self) -> f32 {
        self.page().size.width / self.dp(1.)
    }
}

impl Desktop {
    /// Whether something on the page or in the open sheet changes with the time.
    pub(crate) fn phone_shows_time(&self) -> bool {
        self.is_on_phone() && has_times(&self.page, self.phone.sheet.as_ref())
    }

    /// A round button with words. `is_on` is the one that is open.
    pub(super) fn phone_live_pill(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        (size, icon): (Pill, Option<IconName>),
        is_on: bool,
        look: &Look,
        screen: &Screen,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let name = name.into();
        let (ground, ink) = if is_on {
            (look.ink, look.paper.alpha(1.))
        } else {
            (look.rule(), look.ink)
        };
        let icon = icon.map(|icon| Icon::new(icon).size(side(15.)).flex_none());
        let pill = div()
            .h(side(PILL))
            .min_w(side(TARGET))
            .map(|d| match size {
                Pill::Pad(pad) => d.px(side(pad)),
                Pill::Width(width) => d.w(side(width)),
            })
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(side(6.))
            .bg(ground)
            .text_color(ink)
            .text_size(side(13.))
            .line_height(side(18.))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap();
        let pill = super::parts::pill(pill, is_on, look).child(name.clone()).children(icon);
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(name)
            .flex_none()
            .h(side(TARGET))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(pill)
    }

    fn phone_open_live(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if Tab::of(&self.page) == Some(tab) {
            return self.scroll.set_offset(point(self.scroll.offset().x, px(0.)));
        }
        self.page = tab.page();
        self.offset = 0;
        self.reload(cx);
    }

    /// The tabs in a line that moves sideways.
    pub(super) fn phone_live_tabs(&mut self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Stateful<Div> {
        let open = Tab::of(&self.page);
        let tabs = Tab::shown(self.policy.enable_live_tv_management);
        let kept = &mut self.phone.live.tabs;
        if kept.0 != open {
            kept.1
                .scroll_to_item(tabs.iter().position(|tab| Some(*tab) == open).unwrap_or(0));
            kept.0 = open;
        }
        let handle = kept.1.clone();
        let pad = Pill::Pad(if screen.has_tabs_above() { 11. } else { 14. });
        let pills = tabs.into_iter().map(|tab| {
            let is_on = Some(tab) == open;
            self.phone_live_pill(tab.name(), t(tab.name()), (pad, None), is_on, look, screen)
                .role(Role::Tab)
                .aria_selected(is_on)
                .on_click(cx.listener(move |app, _, _, cx| app.phone_open_live(tab, cx)))
        });
        div()
            .id("tabs")
            .flex()
            .gap(screen.dp(if screen.has_tabs_above() { 6. } else { 8. }))
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&handle)
            .children(pills.collect::<Vec<_>>())
    }

    /// The line at the top. `own` are the buttons of the page. On a phone on its side the tabs have the place of the
    /// name.
    pub(super) fn phone_live_line(
        &mut self,
        own: Vec<AnyElement>,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Line {
        let lead = if self.history.is_empty() {
            Lead::Nothing
        } else {
            Lead::Back
        };
        let more = self.phone_button(screen, "live-more", Icon::new(IconName::EllipsisVertical), 22.);
        let more = more.role(Role::Button).aria_label(t!("More"));
        let more = more.on_click(cx.listener(|app, _, _, cx| app.phone_open_sheet(Sheet::Live, cx)));
        if !screen.has_tabs_above() {
            let buttons = own.into_iter().chain([more.into_any_element()]);
            return Line {
                lead,
                buttons: buttons.collect(),
                ..Line::new(t!("Live TV"))
            };
        }
        let first = if lead == Lead::Back { TARGET } else { screen.margin() };
        let tabs = self.phone_live_tabs(look, screen, cx).flex_1().min_w_0();
        let line = div()
            .flex_none()
            .w(screen.dp(screen.page_dp() - first - 4.))
            .flex()
            .items_center()
            .child(tabs)
            .children(own)
            .child(more);
        Line {
            lead,
            buttons: vec![line.into_any_element()],
            ..Line::new("")
        }
    }

    /// The part of a page that scrolls, with the tabs at its top. `beside` stands in the same line.
    pub(super) fn phone_live_view(
        &mut self,
        id: &'static str,
        beside: Option<Div>,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // The rows are not the ones of Home.
        self.live.drawn.clear();
        self.live.anchor = None;
        let tabs = (!screen.has_tabs_above()).then(|| {
            let margin = screen.dp(screen.margin());
            let tabs = self.phone_live_tabs(look, screen, cx).flex_1().min_w_0();
            div()
                .flex_none()
                .flex()
                .child(tabs.px(margin))
                .children(beside.map(|beside| beside.pr(screen.dp(screen.margin() - 12.))))
        });
        div()
            .id((id, self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(screen.room())
            .pb(screen.end())
            .children(tabs)
    }

    /// Words in the place of the rows. After an error there is a button that asks again.
    pub(super) fn phone_live_note(
        &self,
        text: impl Into<SharedString>,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.tv.has_failed
            && let Some(nothing) = self.phone_nothing(false, screen, cx)
        {
            return nothing;
        }
        let side = |side: f32| screen.dp(side);
        let note = div()
            .px(side(screen.margin()))
            .pt(side(20.))
            .text_size(side(15.))
            .line_height(side(21.));
        note.text_color(look.low()).child(text.into()).into_any_element()
    }

    /// Finds the rows in the window. All of them have the same height.
    pub(super) fn phone_live_shown(
        &mut self,
        total: usize,
        columns: usize,
        height: Pixels,
        screen: &Screen,
        window: &Window,
    ) -> Shown {
        let width = screen.page().size.width / columns as f32;
        self.lines.set_look(columns, width, columns == 1);
        self.lines_here(total, width, height, window)
    }

    /// Puts the rows on the page, and asks for the ones that come next. `rows` has the ones of `before` and `here`, and
    /// `places` says where they are in the list. `picture` is the address of the picture in a row.
    pub(super) fn phone_live_list(
        &mut self,
        shown: &Shown,
        (places, known): (&Rows, Range<usize>),
        rows: Vec<AnyElement>,
        picture: impl Fn(&Self, &Item) -> Option<Arc<str>>,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let height = screen.page().size.height;
        if std::mem::replace(&mut self.phone.live.height, height) != height {
            // The rows are the ones for the page before the phone was turned.
            let app = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = app.update(cx, |_, cx| cx.notify());
            });
        }
        let list = div().id("rows").flex();
        let list = self.place_lines(list, shown, known, rows, cx);
        let count = shown.next.len().max(1) as f32;
        for (n, row) in shown.next.clone().enumerate() {
            let item = places.channel(row).and_then(|at| self.tv_item(at));
            if let Some(url) = item.and_then(|item| picture(self, item)) {
                self.requests.borrow_mut().nearby.push(((n + 1) as f32 / count, url));
            }
        }
        self.tv_follow(places.channels(shown.before.start..shown.next.end), picture, cx);
        list
    }

    /// The channels or the recordings, `height` dp each. `picture` is the address of the picture that `draw` shows.
    fn phone_live_titles(
        &mut self,
        (lack, height, picture): (&'static str, f32, impl Fn(&Self, &Item) -> Option<Arc<str>>),
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
        draw: impl Fn(&Self, usize, &mut Context<Self>) -> Stateful<Div>,
    ) -> AnyElement {
        let is_empty = self.content.rows.iter().all(|(_, items)| items.is_empty());
        let columns = if screen.has_columns() { 2 } else { 1 };
        // Whole pixels, so that the last one does not go into the next line.
        let width = (screen.page().size.width / columns as f32).floor();
        if is_empty && !self.loading {
            return self.phone_live_note(lack, look, screen, cx);
        }
        if is_empty {
            let rows = (0..WAITING * columns).map(|_| phone_waiting_row(height, look, screen).w(width));
            return div().flex().flex_wrap().children(rows).into_any_element();
        }
        let shown = self.phone_live_shown(self.tv_total(), columns, screen.dp(height), screen, window);
        let here = shown.before.clone().chain(shown.here.clone());
        let rows = here.map(|n| match self.tv_item(n) {
            Some(_) => draw(self, n, cx).w(width).into_any_element(),
            None => phone_waiting_row(height, look, screen).w(width).into_any_element(),
        });
        let rows = rows.collect();
        let known = self.offset..self.offset + self.content.rows[0].1.len();
        let places = (&Rows::All(self.tv_total()), known);
        self.phone_live_list(&shown, places, rows, picture, screen, cx)
            .into_any_element()
    }

    /// The address of the logo of a channel. Most of them let the page through, so they come as PNG.
    pub(super) fn phone_logo_url(&self, channel: &Item, width: Pixels, window: &Window) -> Option<Arc<str>> {
        let options = ImageOptions {
            tag: Some(channel.image_tags.get("Primary")?.clone()),
            max_width: Some((f32::from(width) * window.scale_factor() / 20.).ceil() as u32 * 20),
            format: Some("Png".into()),
            ..Default::default()
        };
        let url = self
            .client
            .as_ref()?
            .image_url(&channel.id, ImageKind::Primary, &options);
        url.ok().map(Arc::from)
    }

    fn phone_channel_logo_art(&self, channel: &Item, width: Pixels, window: &Window) -> Option<Arc<Image>> {
        let url = self.phone_logo_url(channel, width, window)?;
        if let Some(image) = self.images.get(&*url) {
            return image.clone();
        }
        self.requests.borrow_mut().visible.push(url.to_string());
        None
    }

    /// The logo of a channel, or its number.
    pub(super) fn phone_channel_logo(
        &self,
        channel: &Item,
        [width, height]: [f32; 2],
        look: &Look,
        screen: &Screen,
        window: &Window,
    ) -> Div {
        let side = |side: f32| screen.dp(side);
        let frame = div()
            .flex_none()
            .w(side(width))
            .h(side(height))
            .rounded(side(8.))
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .bg(look.ink.opacity(0.09));
        if let Some(image) = self.phone_channel_logo_art(channel, side(width), window) {
            let image = img(image).size_full().object_fit(ObjectFit::Contain);
            return frame.child(image.rounded(side(8.)));
        }
        match channel.channel_number.as_deref().filter(|number| !number.is_empty()) {
            Some(number) => frame
                .text_size(side(number_size(number, width)))
                .font_weight(FontWeight::EXTRA_BOLD)
                .child(number.to_owned()),
            None => frame.child(Icon::new(tv::icon(channel)).size(side(22.)).opacity(0.5)),
        }
    }

    pub(super) fn phone_heart(&self, screen: &Screen) -> Div {
        let heart = filled(IconName::Heart, "stroke-width=\"2\"").size(screen.dp(12.));
        div().flex_none().text_color(look::signal(HEART)).child(heart)
    }

    /// How much of a program is over.
    pub(super) fn phone_time_bar(&self, part: f32, look: &Look, screen: &Screen) -> Div {
        let bar = div().h(screen.dp(3.)).rounded_full().overflow_hidden();
        let fill = div().h_full().rounded_full().bg(look.accent).w(relative(part));
        bar.bg(look.ink.opacity(0.3)).child(fill)
    }

    /// The red point of a program that is recorded or will be.
    pub(super) fn phone_red_dot(&self, screen: &Screen) -> Div {
        div()
            .flex_none()
            .size(screen.dp(8.))
            .rounded_full()
            .bg(look::signal(RED))
    }

    pub(super) fn phone_channels(&mut self, screen: &Screen, window: &Window, cx: &mut Context<Self>) -> PhonePage {
        let look = &self.phone_look();
        let line = self.phone_live_line(Vec::new(), look, screen, cx);
        let view = self.phone_live_view("channels", None, look, screen, cx);
        let now = tv::now();
        let draw = |app: &Self, n: usize, cx: &mut Context<Self>| app.phone_channel(n, now, look, screen, window, cx);
        let picture = |app: &Self, channel: &Item| app.phone_logo_url(channel, screen.dp(LOGO[0]), window);
        let kind = (t!("No channels"), CHANNEL, picture);
        let list = self.phone_live_titles(kind, look, screen, window, cx, draw);
        PhonePage {
            line: Some(line),
            content: view.child(list).into_any_element(),
        }
    }

    /// A channel with the program that is on now. `n` is its place in the whole list.
    fn phone_channel(
        &self,
        n: usize,
        now: i64,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let Some(channel) = self.tv_item(n) else {
            return div().id(("channel", n));
        };
        let program = channel.current_program.as_deref();
        let time = program.and_then(|program| seconds(&program.start_date).zip(seconds(&program.end_date)));
        let until = time.map(|(_, end)| t!("until %{time}", time = clock(end)));
        let label = [Some(channel.name.clone()), program.map(|program| program.name.clone())];
        let label = label.into_iter().flatten().chain(until.clone());
        let label = label.collect::<Vec<_>>().join(", ");
        let name = div()
            .flex()
            .items_center()
            .gap(side(6.))
            .child(
                words(side(15.), 1.3)
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(channel.name.clone()),
            )
            .children(channel.user_data.is_favorite.then(|| self.phone_heart(screen)));
        let second = program.map(|program| {
            let second = words(side(13.), 1.3).text_color(look.soft(0.72));
            second.child(program.name.clone())
        });
        let bar = time.zip(until).map(|((start, end), until)| {
            let bar = self.phone_time_bar(part_over(start, end, now), look, screen);
            let until = div()
                .flex_none()
                .min_w(side(62.))
                .text_size(side(12.))
                .line_height(side(16.))
                .text_color(look.low())
                .child(until);
            let line = div().mt(side(2.)).flex().items_center().gap(side(8.));
            line.child(bar.flex_1()).child(until)
        });
        let more = self.phone_button(screen, "channel-more", Icon::new(IconName::EllipsisVertical), 20.);
        let more = more
            .role(Role::Button)
            .aria_label(format!("{}, {}", t!("More"), channel.name));
        let more = more.on_click(cx.listener(move |app, _, _, cx| {
            cx.stop_propagation();
            app.phone_open_channel(n, cx);
        }));
        let row = div()
            .id(("channel", n))
            .role(Role::Button)
            .aria_label(label)
            .flex_none()
            .h(side(CHANNEL))
            .pl(side(screen.margin()))
            .pr(side(4.))
            .flex()
            .items_center()
            .gap(side(14.))
            .cursor_pointer()
            .child(self.phone_channel_logo(channel, LOGO, look, screen, window))
            .child(div().flex_1().min_w_0().child(name).children(second).children(bar))
            .child(more)
            .on_click(cx.listener(move |app, _, window, cx| {
                if let Some(n) = n.checked_sub(app.offset) {
                    app.open_card(0, n, window, cx);
                }
            }));
        self.phone_rests(row, move |app, cx| app.phone_open_channel(n, cx), cx)
    }

    pub(super) fn phone_recordings(&mut self, screen: &Screen, window: &Window, cx: &mut Context<Self>) -> PhonePage {
        let look = &self.phone_look();
        let line = self.phone_live_line(Vec::new(), look, screen, cx);
        let view = self.phone_live_view("recordings", None, look, screen, cx);
        let now = tv::now();
        let draw = |app: &Self, n: usize, cx: &mut Context<Self>| app.phone_recording(n, now, look, screen, window, cx);
        let picture = |app: &Self, item: &Item| app.sized_art(item, true, screen.dp(PICTURE[0]), window);
        let kind = (t!("Nothing here yet"), RECORDING, picture);
        let list = self.phone_live_titles(kind, look, screen, window, cx, draw);
        PhonePage {
            line: Some(line),
            content: view.child(list).into_any_element(),
        }
    }

    /// A recording. Its picture plays it, and its name opens its page.
    fn phone_recording(
        &self,
        n: usize,
        now: i64,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let Some((item, at)) = self.tv_item(n).zip(n.checked_sub(self.offset)) else {
            return div().id(("recording", n));
        };
        let is_active = item.status.as_deref() == Some("InProgress");
        let [name, second] = recording_words(item, now);
        let shelf = Shelf {
            index: 0,
            name: SharedString::default(),
            goal: None,
            shape: Shape::Wide,
            width: PICTURE[0],
            plays: !is_active,
            has_second: true,
            away: 0.,
        };
        let area = PICTURE.map(side);
        let image = self.phone_art(item, Shape::Wide, area[0], 0., window);
        let sign = if is_active {
            IconName::RadioTower
        } else {
            tv::icon(item)
        };
        let picture = self.phone_frame_of(image, sign, area, look, screen);
        let picture = picture.children(self.phone_marks(item, &shelf, look, screen));
        let id = item.id.clone();
        let picture = div()
            .id("play")
            .flex_none()
            .role(Role::Button)
            .aria_label(t!("Play %{episode}", episode = name))
            .child(picture)
            .cursor_pointer()
            .on_click(cx.listener(move |app, _, window, cx| {
                cx.stop_propagation();
                if app.selected_items.is_empty() && !is_active {
                    app.quick_play(&id, window, cx);
                } else {
                    app.open_card(0, at, window, cx);
                }
            }));
        let color = match (is_active, look.is_light()) {
            (true, true) => look::legible(look::signal(0xb3303c), look.paper),
            (true, false) => look::legible(look::signal(0xff8a8a), look.paper),
            (false, _) => look.low(),
        };
        let more = self.phone_button(screen, "recording-more", Icon::new(IconName::EllipsisVertical), 20.);
        let more = more.role(Role::Button).aria_label(format!("{}, {name}", t!("More")));
        let more = more.on_click(cx.listener(move |app, _, _, cx| {
            cx.stop_propagation();
            app.phone_open_recording(at, cx);
        }));
        let label = format!("{name}, {second}");
        // What records now has the most to say, and two columns leave little room for it.
        let second = div()
            .mt(side(2.))
            .text_size(side(12.))
            .line_height(side(16.))
            .line_clamp(2)
            .text_ellipsis()
            .text_color(color)
            .child(second);
        let names = div()
            .flex_1()
            .min_w_0()
            .child(words(side(15.), 1.3).font_weight(FontWeight::SEMIBOLD).child(name))
            .child(second);
        let row = div()
            .id(("recording", n))
            .role(Role::Button)
            .aria_label(label)
            .flex_none()
            .h(side(RECORDING))
            .pl(side(screen.margin()))
            .pr(side(4.))
            .flex()
            .items_center()
            .gap(side(12.))
            .cursor_pointer()
            .child(picture)
            .child(names)
            .child(more)
            .on_click(cx.listener(move |app, _, window, cx| app.open_card(0, at, window, cx)));
        self.phone_rests(row, move |app, cx| app.phone_open_recording(at, cx), cx)
    }

    /// The menu of a recording. The server does not have a title yet for what records now, only the program.
    fn phone_open_recording(&mut self, at: usize, cx: &mut Context<Self>) {
        let item = self.content.rows.first().and_then(|(_, items)| items.get(at));
        let Some(item) = item.cloned() else { return };
        if item.status.as_deref() == Some("InProgress") {
            self.phone_open_program(item, cx);
        } else {
            self.phone_open_menu(Some((0, at)), cx);
        }
    }

    /// What the three dots of Live TV have: loading again, and the order of the channels where they are shown.
    pub(super) fn phone_live_menu(&self, screen: &Screen, cx: &mut Context<Self>) -> super::dialog::Parts {
        let head = phone_head(screen, t!("Live TV").into(), None, Vec::new());
        let entry = |id: &'static str, entry: Entry, cx: &mut Context<Self>| {
            self.phone_entry(screen, id, entry, [52., 15.], cx).into_any_element()
        };
        let refresh = Entry::new(IconName::RotateCcw, t!("Refresh"), |app: &mut Self, _, cx| {
            app.phone.sheet = None;
            app.refresh(cx);
        });
        let mut lines = vec![entry("refresh", refresh, cx)];
        if !matches!(self.page, Page::LiveTv | Page::Guide(_)) {
            return (head, lines);
        }
        let ui = &self.settings.ui;
        lines.push(self.phone_rule(screen, sheet_ink().opacity(0.1)).into_any_element());
        let (name, is_on) = (t!("Favorite channels first"), ui.favorite_channels_first);
        lines.push(
            self.phone_switch_line("favorites-first", name, is_on, screen)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.store.update(|s| s.ui.favorite_channels_first = !is_on);
                    app.phone_reload_channels(cx);
                }))
                .into_any_element(),
        );
        let title = self
            .phone_look()
            .weaken(words(screen.dp(13.), 1.4), 0.6)
            .child(t!("Order of channels"));
        let title = title
            .flex_none()
            .px(screen.dp(16.))
            .pt(screen.dp(12.))
            .pb(screen.dp(4.));
        lines.push(title.into_any_element());
        for (id, icon, name, order) in [
            ("by-number", IconName::ListOrdered, t!("Number"), ChannelOrder::Number),
            (
                "by-date",
                IconName::Clock,
                t!("Last watched first"),
                ChannelOrder::DatePlayed,
            ),
        ] {
            let end = if ui.channel_order == order {
                End::Check
            } else {
                End::Nothing
            };
            let line = Entry::new(icon, name, move |app: &mut Self, _, cx| {
                app.store.update(|s| s.ui.channel_order = order);
                app.phone_reload_channels(cx);
            });
            lines.push(entry(id, line.end(end), cx));
        }
        (head, lines)
    }

    /// Shows a setting that was changed just now. The tick finds nothing new after that, and only sends it to the server.
    pub(super) fn phone_take_settings(&mut self) {
        (self.settings, self.settings_changed) = (self.store.get(), Some(Instant::now()));
    }

    /// The server sorts the channels.
    fn phone_reload_channels(&mut self, cx: &mut Context<Self>) {
        self.phone_take_settings();
        if matches!(self.page, Page::Guide(_)) {
            self.tv_guide_reload(cx);
        } else {
            self.offset = 0;
            self.reload(cx);
        }
    }

    /// A line of a sheet that switches something on and off.
    pub(super) fn phone_switch_line(
        &self,
        id: impl Into<ElementId>,
        name: &'static str,
        is_on: bool,
        screen: &Screen,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let state = if is_on { Toggled::True } else { Toggled::False };
        div()
            .id(id)
            .role(Role::Switch)
            .aria_label(name)
            .aria_toggled(state)
            .flex_none()
            .min_h(side(52.))
            .px(side(16.))
            .flex()
            .items_center()
            .gap(side(16.))
            .cursor_pointer()
            .child(words(side(15.), 1.35).flex_1().min_w_0().child(name))
            .child(self.phone_switch(is_on, screen))
    }
}

/// The place of a row that has not come yet.
pub(super) fn phone_waiting_row(height: f32, look: &Look, screen: &Screen) -> Div {
    let side = |side: f32| screen.dp(side);
    let block = |width: Pixels, height: f32| {
        let block = div().w(width).h(side(height)).rounded(side(6.));
        block.bg(look.ink.opacity(0.08))
    };
    let [width, logo] = if height == RECORDING { PICTURE } else { LOGO };
    let names = div().flex().flex_col().gap(side(8.));
    let names = names.child(block(side(150.), 14.)).child(block(side(100.), 11.));
    let row = div().flex_none().h(side(height)).px(side(screen.margin()));
    row.flex()
        .items_center()
        .gap(side(14.))
        .child(block(side(width), logo).flex_none())
        .child(names)
}

#[cfg(test)]
mod tests {
    use super::{Item, Page, Sheet, Tab, has_times, number_size, part_over, recording_words};
    use serde_json::{Value, json};

    #[test]
    fn every_page_of_live_tv_is_a_tab() {
        let all = Tab::shown(true);
        assert_eq!(all, [Tab::Channels, Tab::Guide, Tab::Recordings, Tab::Schedule]);
        for tab in &all {
            assert_eq!(Tab::of(&tab.page()), Some(*tab));
        }
        // Somebody who may not record can still watch the recordings.
        assert_eq!(Tab::shown(false), [Tab::Channels, Tab::Guide, Tab::Recordings]);
        assert_eq!(Tab::of(&Page::Home), None);
    }

    #[test]
    fn a_page_or_a_sheet_with_times_is_drawn_every_minute() {
        for tab in Tab::shown(true) {
            assert!(has_times(&tab.page(), None), "{tab:?}");
        }
        // Home and Search open the same sheets.
        for sheet in [Sheet::Channel, Sheet::Day, Sheet::Program { is_of_day: false }] {
            assert!(has_times(&Page::Home, Some(&sheet)));
        }
        assert!(!has_times(&Page::Home, None) && !has_times(&Page::Home, Some(&Sheet::Devices)));
    }

    #[test]
    fn a_number_fits_into_the_place_of_a_logo() {
        assert_eq!(number_size("7", 60.), 18.);
        assert_eq!(number_size("42", 60.), 18.);
        for number in ["123", "1234", "12.1", "10001"] {
            let size = number_size(number, 60.);
            assert!(
                size <= 18. && size * 0.6 * number.len() as f32 <= 60.,
                "{number} {size}"
            );
        }
        // The small logo of the grid.
        assert!(number_size("10001", 38.) * 0.6 * 5. <= 38. && number_size("10001", 38.) < number_size("7", 38.));
    }

    #[test]
    fn the_bar_shows_how_much_is_over() {
        assert_eq!(part_over(100, 300, 150), 0.25);
        assert_eq!([part_over(100, 300, 50), part_over(100, 300, 400)], [0., 1.]);
        // The guide can have a program that ends when it starts.
        assert!(part_over(100, 100, 100).is_finite());
    }

    fn recording(more: Value) -> Item {
        let mut item = json!({"Id": "a", "Type": "Movie", "Name": "The Tide Pools", "ProductionYear": 2030});
        let fields = more.as_object().unwrap().clone();
        item.as_object_mut().unwrap().extend(fields);
        serde_json::from_value(item).unwrap()
    }

    #[test]
    fn a_recording_says_when_it_was_made() {
        let now = 1_893_520_800;
        let words = |more| recording_words(&recording(more), now);
        assert_eq!(words(json!({})), ["The Tide Pools", ""]);
        let day = |time: i64| jiff::Timestamp::from_second(time).unwrap().to_string();
        assert_eq!(words(json!({"DateCreated": day(now - 60)}))[1], "Today");
        let old = words(json!({"DateCreated": day(now - 86_400), "ChannelName": "Nature Wide"}));
        assert_eq!(old[1], "Yesterday, Nature Wide");
        let episode = json!({
            "DateCreated": day(now), "Type": "Episode", "Name": "Ice", "SeriesName": "Coast", "IndexNumber": 2,
            "ParentIndexNumber": 1,
        });
        assert_eq!(words(episode), ["Coast", "Today, S1 E2, Ice"]);
        // What records now says for how long.
        let active = json!({"Status": "InProgress", "EndDate": day(now + 600), "ChannelName": "Nature Wide"});
        let active = words(active);
        assert!(active[1].starts_with("Recording now, until ") && active[1].ends_with(", Nature Wide"));
        assert_eq!(words(json!({"Status": "InProgress"}))[1], "Recording now");
    }
}
