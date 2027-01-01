//! The guide of Live TV on a phone. Upright a line of times chooses the time for all channels, and each of them shows
//! what is on then and what comes next. On its side and on a tablet there is room for a grid. The programs come from
//! `src/tv/guide.rs`, which asks for them in parts for the rows on the screen.

use super::{
    PhonePage, Screen,
    frame::Sheet,
    live::{LOGO, Pill, TARGET, clock, part_over, phone_waiting_row},
    parts::{End, Entry, Look, words},
    sheet::phone_head,
};
use crate::{
    Desktop, Item, browse,
    grid::Shown,
    has_24_hours, look,
    tv::{self, Rows, Show, Slot},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_text::{t, texts};
use jiff::{Timestamp, tz::TimeZone};
use std::sync::Arc;

const HALF_HOUR: i64 = 1800;
/// The height of a channel with two programs, each as high as a finger needs it, in dp.
const ROW: f32 = 96.;
/// The height of a row of the grid and of its boxes, and the space after a box, in dp.
const STEP: f32 = 52.;
const BOX: f32 = 48.;
const SPACE: f32 = 3.;
/// About how wide a minute is in the grid, in dp. The time on the screen is a number of half hours.
const MINUTE: f32 = 4.6;
/// The line with the times above the grid, in dp.
const RULER: f32 = 24.;
/// How far a row of the upright guide looks for the next program. The app has asked for no more.
const AHEAD: i64 = 12 * 3600;
/// The last day that the guide has, from today on.
const DAYS: i64 = 14;
/// A box that is narrower has no words, in dp.
const LEAST: f32 = 48.;
const NOW: u32 = 0xff7070;

fn floor(time: i64) -> i64 {
    time.div_euclid(HALF_HOUR) * HALF_HOUR
}

/// The day of this time, from midnight to midnight.
fn day_of(time: i64, zone: &TimeZone) -> std::ops::Range<i64> {
    let local = Timestamp::from_second(time).unwrap_or_default().to_zoned(zone.clone());
    let midnight = |date: jiff::civil::Date| {
        let start = date.to_zoned(zone.clone()).ok();
        start.map(|start| start.timestamp().as_second())
    };
    let next = local.date().tomorrow().ok().and_then(midnight);
    let start = midnight(local.date()).unwrap_or(floor(time));
    start..next.unwrap_or(start + browse::GUIDE_DAY)
}

/// The last time that the guide has something for.
fn last_time(now: i64) -> i64 {
    floor(now) + DAYS * browse::GUIDE_DAY
}

/// The times that the line above the guide has: every half hour of the day that is open, and the first one after it,
/// which leads to the next day. They are the half hours of `floor`, so where the clock differs by a quarter of an hour
/// the first one is a quarter past midnight. After `last` there is nothing.
fn times_of(day: std::ops::Range<i64>, last: i64) -> Vec<i64> {
    let first = |time: i64| floor(time + HALF_HOUR - 1);
    let count = (first(day.end) - first(day.start)) / HALF_HOUR;
    let times = (0..=count).map(|n| first(day.start) + n * HALF_HOUR);
    times.filter(|time| *time <= last).collect()
}

/// Whether the guide has something at this time. Yesterday is there for a look back.
fn has_time(start: i64, now: i64) -> bool {
    let days = floor(now) - browse::GUIDE_DAY..=last_time(now);
    days.contains(&start)
}

/// How far down something is that goes away with the page, but not above `line`.
fn stuck(place: Pixels, scrolled: Pixels, line: Pixels) -> Pixels {
    (place - scrolled).max(line)
}

/// What every row is drawn with.
#[derive(Clone, Copy)]
struct Scene<'a> {
    now: i64,
    look: &'a Look,
    screen: &'a Screen,
    window: &'a Window,
}

/// How the grid stands on the page, in dp.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Board {
    /// Where the logos and the boxes start.
    left: f32,
    time: f32,
    logo: [f32; 2],
    /// How wide a minute is, and how many seconds there are.
    minute: f32,
    long: i64,
}

impl Board {
    fn new(page: f32, is_tablet: bool) -> Self {
        let (left, names, logo) = if is_tablet {
            (24., 156., [52., 38.])
        } else {
            (12., 116., [38., 34.])
        };
        let time = left + names;
        let area = (page - time - if is_tablet { 24. } else { 12. }).max(60.);
        let half_hours = (area / MINUTE / 30.).round().max(2.);
        Self {
            left,
            time,
            logo,
            minute: area / half_hours / 30.,
            long: half_hours as i64 * HALF_HOUR,
        }
    }

    /// Where a box starts and how wide it is, for a time that starts at `start`.
    fn place(&self, start: i64, from: i64, until: i64) -> [f32; 2] {
        let at = |time: i64| (time.clamp(start, start + self.long) - start) as f32 / 60. * self.minute;
        [self.time + at(from), (at(until) - at(from) - SPACE).max(1.)]
    }
}

impl Desktop {
    /// The time that the upright guide shows. It starts with the program that is on now, and not at the last half hour.
    pub(super) fn phone_guide_time(&self, now: i64) -> i64 {
        let start = self.tv_guide_start();
        if start == floor(now) { now } else { start }
    }

    pub(super) fn phone_guide(&mut self, screen: &Screen, window: &Window, cx: &mut Context<Self>) -> PhonePage {
        let look = &self.phone_look();
        let now = tv::now();
        let is_grid = screen.has_rail();
        let board = Board::new(screen.page_dp(), screen.is_tablet());
        self.phone.live.long = if is_grid { board.long } else { browse::GUIDE_TIME };
        let start = self.tv_guide_start();
        let scene = Scene {
            now,
            look,
            screen,
            window,
        };
        let kinds = &self.settings.ui.guide_categories;
        let is_filtered = !kinds.is_empty();
        let filter = self
            .phone_button(screen, "guide-filter", Icon::new(IconName::ListFilter), 22.)
            .role(Role::Button)
            .aria_label(if is_filtered { t!("Filtered") } else { t!("Filter") })
            .when(is_filtered, |d| d.text_color(look.bright()))
            .on_click(cx.listener(|app, _, _, cx| app.phone_open_sheet(Sheet::Kinds, cx)))
            .into_any_element();
        let mut own = Vec::new();
        if screen.has_tabs_above() {
            own.push(self.phone_guide_steps(start, now, look, screen, cx).into_any_element());
        }
        own.push(filter);
        let line = self.phone_live_line(own, look, screen, cx);
        let steps = screen
            .is_tablet()
            .then(|| self.phone_guide_steps(start, now, look, screen, cx));
        let mut view = self.phone_live_view("guide", steps, look, screen, cx);
        let bar = screen.dp(if is_grid { RULER } else { TARGET });
        let above = if screen.has_tabs_above() { 0. } else { TARGET };
        // The line with the times stays on the screen, above the page.
        view = view.child(div().flex_none().h(bar));
        let from = if is_grid { start } else { self.phone_guide_time(now) };
        let rows = self.tv_guide_rows_from(from, start + self.phone.guide_long());
        if let Some(lack) = self.tv_guide_lack(rows.len() > 0) {
            view = view.child(self.phone_live_note(lack, look, screen, cx));
        } else if rows.len() == 0 {
            let height = if is_grid { STEP } else { ROW };
            view = view.children((0..8).map(|_| phone_waiting_row(height, look, screen)));
        } else {
            let height = screen.dp(if is_grid { STEP } else { ROW });
            let shown = self.phone_live_shown(rows.len(), 1, height, screen, window);
            self.tv_guide_show_rows(&rows, shown.here.start, shown.here.len(), now, cx);
            let list = if is_grid {
                let list = self.phone_guide_grid(&rows, &shown, &board, start, scene, cx);
                let mark = (start..start + board.long).contains(&now).then(|| {
                    let at = board.time + (now - start) as f32 / 60. * board.minute;
                    let mark = div().absolute().top_0().bottom_0().left(screen.dp(at - 1.));
                    mark.w(screen.dp(2.)).bg(look::signal(NOW))
                });
                div().relative().children(mark).child(list)
            } else {
                div().child(self.phone_guide_list(&rows, &shown, scene, cx))
            };
            view = view.child(list);
        }
        // The rows can have moved the page.
        let way = self.phone_line_settled(screen);
        let scrolled = -self.scroll.offset().y;
        let place = stuck(screen.room() + screen.dp(above), scrolled, screen.room() - way);
        let bar = if is_grid {
            self.phone_guide_ruler(&board, start, now, look, screen)
        } else {
            self.phone_guide_times(start, now, look, screen, cx)
        };
        let page = screen.page();
        let ground = self.phone_ground(point(page.left(), place), screen);
        let bar = div()
            .absolute()
            .left_0()
            .right_0()
            .top(place)
            .occlude()
            .child(ground)
            .child(bar.relative());
        PhonePage {
            line: Some(line),
            content: div().relative().size_full().child(view).child(bar).into_any_element(),
        }
    }

    /// The day, which opens the list of days.
    fn phone_guide_day(
        &self,
        start: i64,
        now: i64,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = tv::day_name(start, now);
        let more = (Pill::Pad(12.), Some(IconName::ChevronDown));
        self.phone_live_pill("guide-day", name, more, false, look, screen)
            .on_click(cx.listener(|app, _, _, cx| app.phone_open_sheet(Sheet::Days, cx)))
    }

    /// The day and the time above the grid, with an arrow at both sides.
    fn phone_guide_steps(&self, start: i64, now: i64, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Div {
        let side = |side: f32| screen.dp(side);
        let long = self.phone.guide_long();
        let arrow = |id: &'static str, icon: IconName, name: &'static str, to: i64, cx: &mut Context<Self>| {
            let has_more = has_time(to, now);
            let arrow = self.phone_button(screen, id, Icon::new(icon), 22.);
            arrow
                .role(Role::Button)
                .aria_label(name)
                .when(!has_more, |d| d.opacity(0.3))
                .when(has_more, |d| {
                    d.on_click(cx.listener(move |app, _, _, cx| app.phone_guide_go(to, cx)))
                })
        };
        let time = words(side(14.), 1.35).font_weight(FontWeight::SEMIBOLD);
        div()
            .flex_none()
            .flex()
            .items_center()
            .child(self.phone_guide_day(start, now, look, screen, cx))
            .child(arrow(
                "guide-earlier",
                IconName::ChevronLeft,
                t!("Earlier"),
                start - long,
                cx,
            ))
            .child(time.flex_none().child(clock(start)))
            .child(arrow(
                "guide-later",
                IconName::ChevronRight,
                t!("Later"),
                start + long,
                cx,
            ))
    }

    fn phone_guide_go(&mut self, to: i64, cx: &mut Context<Self>) {
        self.tv_guide_go(to, cx);
        cx.notify();
    }

    /// The day, and the times of that day in a line that moves sideways. It starts with "Now", and the times before it
    /// are at the left.
    fn phone_guide_times(&mut self, start: i64, now: i64, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Div {
        let side = |side: f32| screen.dp(side);
        let gap = 8.;
        let width = if has_24_hours() { 58. } else { 82. };
        let present = floor(now);
        let day = day_of(start, &TimeZone::system());
        // The list of days can lead an hour further when the clock is changed.
        let times = times_of(day.clone(), last_time(now).max(start));
        // The first time that a finger finds is the open one, until another day or the next half hour comes.
        let moved_for = (day.start, if start == present { present } else { 0 });
        let kept = &mut self.phone.live.times;
        let was = std::mem::replace(&mut kept.0, moved_for);
        if was.0 != moved_for.0 || (moved_for.1 != 0 && was.1 != moved_for.1) {
            let at = times.iter().position(|time| *time == start).unwrap_or(0);
            // A little of the space before it, so that its round end is whole.
            let to = side(3. - at as f32 * (width + gap)).min(px(0.));
            kept.1.set_offset(point(to, px(0.)));
        }
        let handle = kept.1.clone();
        let pills = times.into_iter().enumerate().map(|(n, time)| {
            let is_present = time == present;
            let name = if is_present { t!("Now").to_owned() } else { clock(time) };
            let size = if is_present { Pill::Pad(12.) } else { Pill::Width(width) };
            let pill = self.phone_live_pill(("time", n), name, (size, None), time == start, look, screen);
            pill.aria_selected(time == start)
                .on_click(cx.listener(move |app, _, _, cx| app.phone_guide_go(time, cx)))
        });
        let times = div()
            .id("times")
            .flex_1()
            .min_w_0()
            .flex()
            .gap(side(gap))
            .pr(side(screen.margin()))
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&handle)
            .children(pills.collect::<Vec<_>>());
        div()
            .h(side(TARGET))
            .pl(side(screen.margin()))
            .flex()
            .items_center()
            .gap(side(gap))
            .child(self.phone_guide_day(start, now, look, screen, cx))
            .child(div().flex_none().w(px(1.)).h(side(24.)).bg(look.ink.opacity(0.2)))
            .child(times)
    }

    /// The channels, each with the program at the time of the guide and the one after it.
    fn phone_guide_list(&mut self, rows: &Rows, shown: &Shown, scene: Scene, cx: &mut Context<Self>) -> Stateful<Div> {
        let Scene {
            now,
            look,
            screen,
            window,
        } = scene;
        let from = self.phone_guide_time(now);
        let here = shown.before.clone().chain(shown.here.clone());
        let lines = here.map(|row| {
            let channel = rows.channel(row).and_then(|n| Some((n, self.tv_item(n)?)));
            let Some((n, channel)) = channel else {
                return phone_waiting_row(ROW, look, screen).w_full().into_any_element();
            };
            let slots = self.tv_guide_slots(Some(channel), from, from + AHEAD, true);
            self.phone_guide_row(row, (n, channel), slots, scene, cx)
        });
        let lines = lines.collect();
        let picture = |app: &Self, channel: &Item| app.phone_logo_url(channel, screen.dp(LOGO[0]), window);
        self.phone_live_list(shown, (rows, 0..rows.len()), lines, picture, screen, cx)
    }

    fn phone_guide_row(
        &self,
        row: usize,
        (n, channel): (usize, &Item),
        slots: Vec<Slot>,
        scene: Scene,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Scene {
            now,
            look,
            screen,
            window,
        } = scene;
        let side = |side: f32| screen.dp(side);
        let time_width = if has_24_hours() { 38. } else { 58. };
        let (first, second) = two_of(slots);
        // Half a row is as high as a finger needs it.
        let half = |half: Stateful<Div>| half.h(side(ROW / 2.)).pl(side(7.)).pr(side(screen.margin()));
        let line = |time: Option<i64>, name: Div, has_dot: bool, color: Hsla| {
            let time = div()
                .flex_none()
                .w(side(time_width))
                .text_size(side(13.))
                .line_height(side(18.))
                .text_color(color)
                .children(time.map(clock));
            div()
                .flex()
                .items_center()
                .gap(side(10.))
                .child(time)
                .child(name.flex_1().min_w_0())
                .children(has_dot.then(|| self.phone_red_dot(screen)))
        };
        let upper = match &first {
            Some(Slot { show: Some(show), .. }) => {
                let name = words(side(15.), 1.35).font_weight(FontWeight::SEMIBOLD);
                let name = name.child(show.item.name.clone());
                let is_on = (show.start..show.end).contains(&now);
                let bar = is_on.then(|| {
                    let part = part_over(show.start, show.end, now);
                    self.phone_time_bar(part, look, screen)
                        .ml(side(time_width + 10.))
                        .mt(side(4.))
                });
                let line = line(Some(show.start), name, !show.timer.is_empty(), look.soft(0.72));
                half(self.phone_guide_program(("program", row), (n, channel), show, cx))
                    .pt(side(15.))
                    .child(line)
                    .children(bar)
            }
            slot => {
                let is_known = slot.as_ref().is_some_and(|slot| slot.is_known);
                let name = words(side(15.), 1.35).text_color(look.low());
                let name = name.child(self.tv_guide_word(is_known));
                half(div().id(("program", row)))
                    .pt(side(15.))
                    .child(line(None, name, false, look.low()))
            }
        };
        let lower = second.map(|show| {
            let name = words(side(14.), 1.35)
                .text_color(look.low())
                .child(show.item.name.clone());
            let line = line(Some(show.start), name, !show.timer.is_empty(), look.low());
            half(self.phone_guide_program(("next", row), (n, channel), &show, cx))
                .pt(side(7.))
                .child(line)
        });
        let logo = self.phone_channel_logo(channel, LOGO, look, screen, window);
        let logo = self.phone_guide_channel(("logo", row), (n, channel), cx).child(logo);
        div()
            .relative()
            .w_full()
            .h(side(ROW))
            .flex()
            .border_b(px(1.))
            .border_color(look.ink.opacity(0.07))
            .child(
                logo.h_full()
                    .pl(side(screen.margin()))
                    .pr(side(7.))
                    .flex()
                    .items_center(),
            )
            .child(div().flex_1().min_w_0().child(upper).children(lower))
            .into_any_element()
    }

    /// Opens a program of a channel, which is at the place `n` of the list.
    fn phone_guide_program(
        &self,
        id: impl Into<ElementId>,
        (n, channel): (usize, &Item),
        show: &Arc<Show>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut label = vec![show.item.name.clone(), tv::when(show.start, show.end, tv::now())];
        label.extend(show.state(tv::now()).map(str::to_owned));
        label.push(channel.name.clone());
        let show = show.clone();
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label.join(", "))
            .cursor_pointer()
            .on_click(cx.listener(move |app, _, _, cx| {
                if let Some(channel) = app.tv_item(n).cloned() {
                    app.tv_choose(channel, true, Some(show.clone()));
                    app.phone_open_sheet(Sheet::Program { is_of_day: false }, cx);
                }
            }))
    }

    /// Opens the programs of a channel, which is at the place `n` of the list.
    fn phone_guide_channel(
        &self,
        id: impl Into<ElementId>,
        (n, channel): (usize, &Item),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let label = channel.name.clone();
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label)
            .flex_none()
            .cursor_pointer()
            .on_click(cx.listener(move |app, _, _, cx| {
                if let Some(channel) = app.tv_item(n).cloned() {
                    app.phone_open_day(channel, cx);
                }
            }))
    }

    /// The times above the grid.
    fn phone_guide_ruler(&self, board: &Board, start: i64, now: i64, look: &Look, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let times = (0..board.long / HALF_HOUR).map(|n| start + n * HALF_HOUR);
        let times = times.map(|time| {
            let [left, _] = board.place(start, time, time);
            let time = div().child(clock(time)).text_color(look.low());
            time.absolute().left(side(left)).top(side(3.))
        });
        let mark = (start..start + board.long).contains(&now).then(|| {
            let at = board.time + (now - start) as f32 / 60. * board.minute;
            let mark = div().absolute().left(side(at - 1.)).bottom_0();
            mark.w(side(2.)).h(side(4.)).bg(look::signal(NOW))
        });
        let ruler = div().h(side(RULER)).text_size(side(12.)).line_height(side(17.));
        ruler.children(times).children(mark)
    }

    fn phone_guide_grid(
        &mut self,
        rows: &Rows,
        shown: &Shown,
        board: &Board,
        start: i64,
        scene: Scene,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Scene {
            now,
            look,
            screen,
            window,
        } = scene;
        let side = |side: f32| screen.dp(side);
        let size = if screen.is_tablet() { 14. } else { 13. };
        let solid = |part: Hsla| look.paper.alpha(1.).blend(part).alpha(0.9);
        let [over, on, later] = [
            solid(look.ink.opacity(0.06)),
            solid(look.accent.opacity(0.36)),
            solid(look.ink.opacity(0.13)),
        ];
        let here = shown.before.clone().chain(shown.here.clone());
        let lines = here.map(|row| {
            let channel = rows.channel(row).and_then(|n| Some((n, self.tv_item(n)?)));
            let Some((at, channel)) = channel else {
                return phone_waiting_row(STEP, look, screen).w_full().into_any_element();
            };
            let logo = self.phone_channel_logo(channel, board.logo, look, screen, window);
            let name = div()
                .flex_1()
                .min_w_0()
                .text_size(side(12.))
                .line_height(side(14.5))
                .font_weight(FontWeight::MEDIUM)
                .line_clamp(2)
                .text_ellipsis()
                .child(channel.name.clone());
            let names = self
                .phone_guide_channel(("logo", row), (at, channel), cx)
                .absolute()
                .left(side(board.left))
                .w(side(board.time - board.left - 4.))
                .h(side(BOX))
                .flex()
                .items_center()
                .gap(side(8.))
                .child(logo)
                .child(name);
            let slots = self.tv_guide_slots(Some(channel), start, start + board.long, false);
            let boxes = slots.into_iter().enumerate().map(|(n, slot)| {
                let [left, width] = board.place(start, slot.start, slot.end);
                let id = ("program", row * 1000 + n);
                let (cell, name, ground, has_dot) = match &slot.show {
                    Some(show) => {
                        let ground = match () {
                            _ if show.end <= now => over,
                            _ if show.start <= now => on,
                            _ => later,
                        };
                        let cell = self.phone_guide_program(id, (at, channel), show, cx);
                        let cell = cell.text_color(look::legible(look.ink, ground));
                        (cell, show.item.name.clone(), ground, !show.timer.is_empty())
                    }
                    None => {
                        let name = self.tv_guide_word(slot.is_known).to_owned();
                        (
                            div().id(id).text_color(look::legible(look.low(), over)),
                            name,
                            over,
                            false,
                        )
                    }
                };
                let name = words(side(size), 1.35).font_weight(FontWeight::MEDIUM).child(name);
                let has_room = width >= LEAST + if has_dot { 14. } else { 0. };
                cell.absolute()
                    .left(side(left))
                    .w(side(width))
                    .h(side(BOX))
                    .px(side(if has_room { 8. } else { 0. }))
                    .rounded(side(7.))
                    .overflow_hidden()
                    .bg(ground)
                    .flex()
                    .items_center()
                    .when(!has_room, |d| d.justify_center())
                    .gap(side(6.))
                    .children(has_room.then(|| name.flex_1().min_w_0()))
                    .children(has_dot.then(|| self.phone_red_dot(screen)))
            });
            let boxes: Vec<_> = boxes.collect();
            let line = div().relative().w_full().h(side(STEP));
            line.child(names).children(boxes).into_any_element()
        });
        let lines = lines.collect();
        let picture = |app: &Self, channel: &Item| app.phone_logo_url(channel, side(board.logo[0]), window);
        self.phone_live_list(shown, (rows, 0..rows.len()), lines, picture, screen, cx)
    }

    /// The days that the guide can go to.
    pub(super) fn phone_guide_days(&self, screen: &Screen, cx: &mut Context<Self>) -> super::dialog::Parts {
        let (now, start) = (tv::now(), self.tv_guide_start());
        let present = floor(now);
        let days = tv::days(start, now).into_iter();
        let days = days.map(|day| (tv::day_name(day, now), IconName::Calendar, day));
        let days = [(t!("Now").to_owned(), IconName::Clock, present)]
            .into_iter()
            .chain(days);
        let lines = days.enumerate().map(|(n, (name, icon, to))| {
            let entry = Entry::new(icon, name, move |app: &mut Self, _, cx| {
                app.phone.sheet = None;
                app.phone_guide_go(to, cx);
            });
            let end = if to == start { End::Check } else { End::Nothing };
            self.phone_entry(screen, ("day", n), entry.end(end), [50., 15.], cx)
                .into_any_element()
        });
        (phone_head(screen, t!("Day").into(), None, Vec::new()), lines.collect())
    }

    /// The kinds of programs that the guide shows. Without one it shows all.
    pub(super) fn phone_guide_kinds(&self, screen: &Screen, cx: &mut Context<Self>) -> super::dialog::Parts {
        let chosen = &self.settings.ui.guide_categories;
        let clear = (!chosen.is_empty()).then(|| {
            let clear = div()
                .id("clear-kinds")
                .role(Role::Button)
                .aria_label(t!("Clear"))
                .h(screen.dp(48.))
                .px(screen.dp(12.))
                .flex()
                .items_center()
                .text_size(screen.dp(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(self.phone_bright().alpha(1.))
                .cursor_pointer()
                .child(t!("Clear"));
            clear.on_click(cx.listener(|app, _, _, cx| app.phone_choose_kind("", cx)))
        });
        let kinds = [(browse::GUIDE_FAVORITES, texts!("Favorites"))]
            .into_iter()
            .chain(browse::GUIDE_CATEGORIES);
        let lines = kinds.map(|(kind, name)| {
            let is_on = chosen.iter().any(|chosen| chosen == kind);
            self.phone_switch_line(kind, t(name), is_on, screen)
                .on_click(cx.listener(move |app, _, _, cx| app.phone_choose_kind(kind, cx)))
                .into_any_element()
        });
        let head = phone_head(screen, t!("Filter").into(), None, clear.into_iter().collect());
        (head, lines.collect())
    }

    fn phone_choose_kind(&mut self, kind: &'static str, cx: &mut Context<Self>) {
        self.tv_guide_choose(kind, cx);
        self.phone_take_settings();
        cx.notify();
    }
}

/// What a row of the upright guide shows: the box at its time, and the next program. After a time that the server has
/// not sent yet nobody knows which one is the next.
fn two_of(slots: Vec<Slot>) -> (Option<Slot>, Option<Arc<Show>>) {
    let mut slots = slots.into_iter();
    let first = slots.next();
    let mut next = slots.take_while(|slot| slot.is_known);
    (first, next.find_map(|slot| slot.show))
}

#[cfg(test)]
mod tests {
    use super::{
        BOX, Board, DAYS, HALF_HOUR, SPACE, Slot, TimeZone, day_of, floor, has_time, last_time, stuck, times_of, two_of,
    };
    use crate::{browse::GUIDE_DAY, tv::Show};
    use gpui_kit::px;
    use serde_json::json;
    use std::sync::Arc;

    fn at(time: &str) -> i64 {
        time.parse::<jiff::Timestamp>().unwrap().as_second()
    }

    #[test]
    fn a_day_has_every_half_hour_and_leads_to_the_next() {
        let zone = TimeZone::get("America/New_York").unwrap();
        let day = day_of(at("2030-01-01T20:42:00Z"), &zone);
        assert_eq!(day, at("2030-01-01T05:00:00Z")..at("2030-01-02T05:00:00Z"));
        let times_of = |day| times_of(day, i64::MAX);
        let times = times_of(day.clone());
        assert_eq!((times.len(), times[0], times[48]), (49, day.start, day.end));
        assert!(times.windows(2).all(|pair| pair[1] - pair[0] == HALF_HOUR));
        // Midnight belongs to the day that starts then.
        assert_eq!(day_of(day.end, &zone).start, day.end);
        // On these days the clock is changed.
        assert_eq!(times_of(day_of(at("2030-03-10T17:00:00Z"), &zone)).len(), 47);
        assert_eq!(times_of(day_of(at("2030-11-03T17:00:00Z"), &zone)).len(), 51);
    }

    #[test]
    fn the_present_is_one_of_the_times_everywhere() {
        for (zone, first) in [
            ("Asia/Kathmandu", "00:15"),
            ("Pacific/Chatham", "00:15"),
            ("Asia/Kolkata", "00:00"),
            ("America/New_York", "00:00"),
        ] {
            let zone = TimeZone::get(zone).unwrap();
            let clock = |time: i64| {
                let time = jiff::Timestamp::from_second(time).unwrap();
                time.to_zoned(zone.clone()).strftime("%H:%M").to_string()
            };
            // Every half hour of a day, also of one when the clock is changed.
            for day in ["2030-01-01", "2030-04-06", "2030-09-28"] {
                let start = at(&format!("{day}T00:00:00Z"));
                for now in (0..48).map(|n| start + n * HALF_HOUR + 600) {
                    let day = day_of(floor(now), &zone);
                    let times = times_of(day.clone(), i64::MAX);
                    assert!(times.contains(&floor(now)), "{zone:?} {}", clock(now));
                    assert_eq!(clock(times[0]), first, "{zone:?}");
                    // The last one belongs to the next day.
                    let last = times[times.len() - 1];
                    assert!(last >= day.end && times[times.len() - 2] < day.end);
                    assert_eq!(day_of(last, &zone).start, day.end);
                }
            }
        }
    }

    #[test]
    fn the_line_of_times_ends_where_the_guide_ends() {
        let zone = TimeZone::get("America/New_York").unwrap();
        let now = at("2030-01-01T20:42:00Z");
        let last = last_time(now);
        let times = times_of(day_of(last, &zone), last);
        assert_eq!((times.last(), times.len()), (Some(&last), 32));
        assert!(times.iter().all(|time| has_time(*time, now)));
        // The day before leads to it.
        assert_eq!(times_of(day_of(last - GUIDE_DAY, &zone), last).len(), 49);
    }

    #[test]
    fn the_arrows_end_where_the_guide_ends() {
        let now = at("2030-01-01T20:42:00Z");
        let present = at("2030-01-01T20:30:00Z");
        assert!(has_time(present - GUIDE_DAY, now) && !has_time(present - GUIDE_DAY - HALF_HOUR, now));
        let last = present + DAYS * GUIDE_DAY;
        assert!(has_time(last, now) && !has_time(last + HALF_HOUR, now));
    }

    #[test]
    fn the_times_stay_below_the_line_at_the_top() {
        let place = |scrolled: f32, line: f32| stuck(px(128.), px(scrolled), px(line));
        assert_eq!(
            [place(0., 80.), place(30., 80.), place(500., 32.)],
            [128., 98., 32.].map(px)
        );
        // A page that is pulled down takes them along.
        assert_eq!(place(-20., 80.), px(148.));
    }

    #[test]
    fn the_grid_has_whole_half_hours() {
        for (page, is_tablet, hours) in [
            (700., false, 2.),
            (640., false, 2.),
            (1192., true, 3.5),
            (712., true, 2.),
        ] {
            let board = Board::new(page, is_tablet);
            assert_eq!(board.long as f32 / 3600., hours, "{page}");
            assert!((3.8..5.6).contains(&board.minute), "{page} {}", board.minute);
            let start = at("2030-01-01T20:00:00Z");
            // A program that started before and goes on ends at both sides of the grid.
            let [left, width] = board.place(start, start - 900, start + board.long + 900);
            let right = page - if is_tablet { 24. } else { 12. };
            assert!(
                left == board.time && (left + width + SPACE - right).abs() < 0.1,
                "{page}"
            );
            let [next, _] = board.place(start, start + 1800, start + 3600);
            assert!((next - board.time - 30. * board.minute).abs() < 0.1);
            // Fifteen minutes are wide enough for a finger, and the name of the channel is too.
            assert!(15. * board.minute >= BOX && board.time - board.left - 4. >= BOX);
        }
    }

    fn slot(name: &str, is_known: bool) -> Slot {
        let item =
            json!({"Id": name, "Name": name, "StartDate": "2030-01-01T20:00:00Z", "EndDate": "2030-01-01T21:00:00Z"});
        let show = (!name.is_empty()).then(|| Arc::new(Show::new(serde_json::from_value(item).unwrap()).unwrap()));
        Slot {
            start: 0,
            end: 1,
            show,
            is_known,
        }
    }

    #[test]
    fn a_row_has_the_program_of_the_time_and_the_next_one() {
        let names = |slots: Vec<Slot>| {
            let (first, second) = two_of(slots);
            let first = first.map(|slot| slot.show.map(|show| show.item.name.clone()).ok_or(slot.is_known));
            (first, second.map(|show| show.item.name.clone()))
        };
        let film = || slot("Film", true);
        assert_eq!(
            names(vec![film(), slot("News", true)]),
            (Some(Ok("Film".into())), Some("News".into()))
        );
        // Between two programs the row says that nothing is on, and what comes then.
        assert_eq!(
            names(vec![slot("", true), film()]),
            (Some(Err(true)), Some("Film".into()))
        );
        assert_eq!(
            names(vec![film(), slot("", true), slot("News", true)]).1,
            Some("News".into())
        );
        assert_eq!(names(vec![slot("", false)]), (Some(Err(false)), None));
        // Nobody knows what comes before the news.
        assert_eq!(names(vec![film(), slot("", false), slot("News", true)]).1, None);
        assert_eq!(names(Vec::new()), (None, None));
    }
}
