//! The sheets for a channel and its programs. What can be done with a program comes from `src/tv/timers.rs`.

use super::{
    Screen,
    dialog::Parts,
    frame::Sheet,
    live::{clock, seconds},
    parts::{End, Entry, Kind, Look, sheet_ink, words},
    player::filled,
    sheet::{phone_handle, shown},
};
use crate::{
    Desktop, Item, browse, has_24_hours, look,
    tv::{self, Order, Show},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::api::Client;
use jfc_text::t;
use jiff::Timestamp;
use std::sync::Arc;

/// The height of a program in the list of a channel, and of a line of the menu, in dp.
const LINE: f32 = 60.;
const ENTRY: f32 = 52.;
/// The logo in the head of a sheet, in dp.
const LOGO: [f32; 2] = [48., 36.];
const RED: u32 = 0xff7070;

/// The programs of a channel for a day.
pub(super) struct Day {
    channel: String,
    from: i64,
    /// `None` until the server has answered. An answer with an error is an empty list.
    programs: Option<Vec<Arc<Show>>>,
    has_failed: bool,
    /// How far the list was scrolled when one of its programs was opened.
    pub(super) at: Pixels,
}

impl Day {
    /// Whether an answer is for this list. The user can have opened the same channel at another time meanwhile.
    fn is_for(&self, channel: &str, from: i64) -> bool {
        self.channel == channel && self.from == from
    }
}

impl super::Frame {
    /// Whether a sheet about a channel or a program is open.
    pub(crate) fn shows_program(&self) -> bool {
        matches!(self.sheet, Some(Sheet::Channel | Sheet::Day | Sheet::Program { .. }))
    }

    /// The programs of the channel whose list is open.
    pub(crate) fn shows_of_day(&mut self) -> impl Iterator<Item = &mut Arc<Show>> {
        let day = self.live.day.iter_mut();
        day.flat_map(|day| &mut day.programs).flatten()
    }
}

/// Asks for the programs of a channel that are on in the day after this time.
fn load(client: &Client, channel: &str, from: i64) -> jfc_core::api::Result<Vec<Arc<Show>>> {
    let until = from + browse::GUIDE_DAY;
    let time = |time: i64| Timestamp::from_second(time).unwrap_or_default().to_string();
    let programs = client.live_programs(&[channel.to_owned()], &time(from), &time(until), "")?;
    let shows = programs.into_iter().filter_map(Show::new);
    // The server also sends the ones that end or start at the limits.
    let mut shows: Vec<_> = shows.filter(|show| show.end > from && show.start < until).collect();
    shows.sort_by_key(|show| show.start);
    Ok(shows.into_iter().map(Arc::new).collect())
}

/// How the button of an order looks. The first one is the one that the sheet is for, unless the program is on now.
fn kind_of(n: usize, order: Order, is_on: bool) -> Kind {
    if n == 0 && order == Order::Record && !is_on {
        Kind::Main
    } else {
        Kind::Plain
    }
}

/// The buttons below a program, one line after the other. Watching has a line of its own.
fn lines_of(can_watch: bool, orders: &[Order]) -> Vec<Vec<Option<Order>>> {
    let orders: Vec<_> = orders.iter().copied().map(Some).collect();
    let lines = [can_watch.then(|| vec![None]), Some(orders)];
    lines.into_iter().flatten().filter(|line| !line.is_empty()).collect()
}

impl Desktop {
    /// The menu of a channel, by its place in the list.
    pub(super) fn phone_open_channel(&mut self, n: usize, cx: &mut Context<Self>) {
        if let Some(channel) = self.tv_item(n).cloned() {
            self.phone_choose_channel(channel, cx);
        }
    }

    pub(super) fn phone_choose_channel(&mut self, channel: Item, cx: &mut Context<Self>) {
        let program = channel.current_program.as_deref().cloned();
        self.tv_choose(channel, true, program.and_then(Show::new).map(Arc::new));
        self.phone_open_sheet(Sheet::Channel, cx);
    }

    /// A program that is not in the guide, like one that was searched for.
    pub(crate) fn phone_open_program(&mut self, program: Item, cx: &mut Context<Self>) {
        if self.tv_choose_found(program) {
            self.phone_open_sheet(Sheet::Program { is_of_day: false }, cx);
        }
    }

    /// The programs of a channel from the time of the guide on, or from now on.
    pub(crate) fn phone_open_day(&mut self, channel: Item, cx: &mut Context<Self>) {
        let is_guide = matches!(self.page, browse::Page::Guide(_));
        let now = tv::now();
        let from = if is_guide { self.phone_guide_time(now) } else { now };
        let id = channel.id.clone();
        self.phone.live.day = Some(Day {
            channel: id.clone(),
            from,
            programs: None,
            has_failed: false,
            at: px(0.),
        });
        self.tv_choose(channel, true, None);
        self.phone_open_sheet(Sheet::Day, cx);
        let asked = id.clone();
        self.run_task(
            cx,
            move |client| Ok(load(&client, &asked, from)),
            move |app, answer, _| {
                let day = app.phone.live.day.as_mut();
                let Some(day) = day.filter(|day| day.is_for(&id, from)) else {
                    return;
                };
                day.has_failed = answer.is_err();
                day.programs = Some(answer.unwrap_or_else(|e| {
                    app.notice = e.to_string();
                    Vec::new()
                }));
            },
        );
    }

    fn phone_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let channel = self.tv_chosen_channel().map(|(channel, _)| channel.clone());
        self.phone.sheet = None;
        if let Some(channel) = channel {
            self.tv_watch(channel, window, cx);
        }
    }

    fn phone_run_order(&mut self, order: Order, cx: &mut Context<Self>) {
        self.phone.sheet = None;
        self.tv_run_order(order, cx);
    }

    /// The handle, and the channel with what belongs to it.
    fn phone_channel_head(
        &self,
        channel: &Item,
        second: Option<String>,
        end: Option<Stateful<Div>>,
        look: &Look,
        screen: &Screen,
        window: &Window,
    ) -> Div {
        let side = |side: f32| screen.dp(side);
        // The sheet has its own colors, also on a light page.
        let look = &Look {
            ink: sheet_ink(),
            ..*look
        };
        let logo = self.phone_channel_logo(channel, LOGO, look, screen, window);
        let second = second.map(|second| look.weaken(words(side(13.), 1.35), 0.6).child(second));
        let name = words(side(17.), 1.35).font_weight(FontWeight::SEMIBOLD);
        let names = div().flex_1().min_w_0().child(name.child(channel.name.clone()));
        let line = div()
            .flex()
            .items_center()
            .gap(side(14.))
            .pl(side(16.))
            .pr(side(if end.is_some() { 4. } else { 16. }))
            .pt(side(4.))
            .pb(side(8.))
            .child(logo)
            .child(names.children(second))
            .children(end);
        div().flex_none().child(phone_handle(screen)).child(line)
    }

    /// The names of the button for the favorites, for a channel without the mark and for one with it.
    fn phone_favorite(&self, channel: &Item) -> (&'static str, bool) {
        let names = [t!("Add channel to favorites"), t!("Remove channel from favorites")];
        let is_favorite = self.tv_is_favorite(channel);
        (names[usize::from(is_favorite)], is_favorite)
    }

    /// What the three dots of a channel have.
    pub(super) fn phone_channel_menu(
        &self,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Parts> {
        let (channel, _) = self.tv_chosen_channel()?;
        let now = tv::now();
        let program = self.tv_chosen_show().filter(|show| show.end > now);
        let name = program.as_ref().map(|show| show.item.name.clone());
        let second = program.as_ref().map(|show| {
            let until = t!("until %{time}", time = clock(show.end));
            [show.item.name.clone(), until].join(", ")
        });
        let head = self.phone_channel_head(channel, second, None, look, screen, window);
        let (favorite, is_favorite) = self.phone_favorite(channel);
        let id = channel.id.clone();
        let mut entries = vec![Entry::new(IconName::Heart, favorite, move |app: &mut Self, _, cx| {
            app.phone.sheet = None;
            app.change_flag(id.clone(), true, !is_favorite, cx);
        })];
        let day = channel.clone();
        let day = Entry::new(
            IconName::Calendar,
            t!("Programs of this channel"),
            move |app: &mut Self, _, cx| {
                app.phone_open_day(day.clone(), cx);
            },
        );
        entries.push(day.end(End::Arrow));
        for order in self.tv_program_orders() {
            let icon = if order == Order::Cancel {
                IconName::Close
            } else {
                IconName::CircleDot
            };
            let entry = Entry::new(icon, order.name(), move |app: &mut Self, _, cx| {
                app.phone_run_order(order, cx);
            });
            entries.push(entry.second(name.clone().unwrap_or_default()));
        }
        let lines = entries.into_iter().enumerate().map(|(n, entry)| {
            self.phone_entry(screen, ("line", n), entry, [ENTRY, 15.], cx)
                .into_any_element()
        });
        Some((head, lines.collect()))
    }

    /// The button that plays the channel.
    fn phone_watch_button(&self, screen: &Screen, cx: &mut Context<Self>) -> Stateful<Div> {
        let icon = filled(IconName::Play, "stroke-width=\"2\"").size(screen.dp(18.));
        self.phone_wide_button(screen, "watch", t!("Watch live"), Some(icon), Kind::Main)
            .on_click(cx.listener(|app, _, window, cx| app.phone_watch(window, cx)))
    }

    /// The programs of a channel, one below the other.
    pub(super) fn phone_day(
        &self,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Parts> {
        let side = |side: f32| screen.dp(side);
        let (channel, _) = self.tv_chosen_channel()?;
        let (name, is_favorite) = self.phone_favorite(channel);
        let heart = if is_favorite {
            filled(IconName::Heart, "stroke-width=\"2\"").text_color(look::signal(0xff6b81))
        } else {
            Icon::new(IconName::Heart)
        };
        let id = channel.id.clone();
        let heart = self
            .phone_button(screen, "favorite", heart, 22.)
            .role(Role::Button)
            .aria_label(name)
            .on_click(cx.listener(move |app, _, _, cx| app.change_flag(id.clone(), true, !is_favorite, cx)));
        let head = self.phone_channel_head(channel, None, Some(heart), look, screen, window);
        let watch = div().px(side(16.)).pb(side(8.));
        let head = head.child(watch.child(self.phone_watch_button(screen, cx).w_full()));
        let day = self.phone.live.day.as_ref().filter(|day| day.channel == channel.id)?;
        let Some(programs) = &day.programs else {
            return Some((head, vec![self.phone_note(t!("Loading..."), screen)]));
        };
        if programs.is_empty() {
            let text = if day.has_failed {
                t!("This could not be loaded")
            } else {
                t!("No listings")
            };
            let again = day.has_failed.then(|| {
                let channel = channel.clone();
                let again = self.phone_wide_button(screen, "again", t!("Try again"), None, Kind::Main);
                let again = again.on_click(cx.listener(move |app, _, _, cx| {
                    app.notice.clear();
                    app.phone_open_day(channel.clone(), cx);
                }));
                let line = div().flex_none().flex().justify_center().pt(side(4.)).pb(side(8.));
                line.child(again).into_any_element()
            });
            return Some((head, [self.phone_note(text, screen)].into_iter().chain(again).collect()));
        }
        // A channel can have a program every five minutes.
        let (line, list) = (side(LINE), &self.phone.list);
        let height = list.bounds().size.height.max(screen.size.height / 2.);
        let range = shown(-list.offset().y, height, line, programs.len());
        let room = |count: usize| div().flex_none().h(line * count as f32).into_any_element();
        let mut lines = vec![room(range.start)];
        lines.extend(
            range
                .clone()
                .map(|n| self.phone_day_line(n, channel, &programs[n], screen, cx)),
        );
        lines.push(room(programs.len() - range.end));
        Some((head, lines))
    }

    fn phone_day_line(
        &self,
        n: usize,
        channel: &Item,
        show: &Arc<Show>,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let now = tv::now();
        let is_on = (show.start..show.end).contains(&now);
        let second = if is_on {
            t!("until %{time}", time = clock(show.end))
        } else {
            tv::length((show.end - show.start) as f64)
        };
        let label = [
            Some(clock(show.start)),
            Some(show.item.name.clone()),
            Some(second.clone()),
        ];
        let label = label.into_iter().flatten().chain(show.state(now).map(str::to_owned));
        let time = div()
            .flex_none()
            .w(side(if has_24_hours() { 44. } else { 64. }))
            .text_size(side(14.))
            .when(!is_on, |d| self.phone_look().weaken(d, 0.72))
            .child(clock(show.start));
        let names = div()
            .flex_1()
            .min_w_0()
            .child(
                words(side(15.), 1.35)
                    .font_weight(FontWeight::MEDIUM)
                    .child(show.item.name.clone()),
            )
            .child(self.phone_look().weaken(words(side(12.), 1.35), 0.6).child(second));
        let dot = (!show.timer.is_empty()).then(|| self.phone_red_dot(screen));
        let chosen = (channel.clone(), show.clone());
        div()
            .id(("program", n))
            .role(Role::Button)
            .aria_label(label.collect::<Vec<_>>().join(", "))
            .flex_none()
            .h(side(LINE))
            .px(side(16.))
            .flex()
            .items_center()
            .gap(side(14.))
            .cursor_pointer()
            .when(is_on, |d| d.text_color(self.phone_bright().alpha(1.)))
            .child(time)
            .child(names)
            .children(dot)
            .on_click(cx.listener(move |app, _, _, cx| {
                let (channel, show) = chosen.clone();
                if let Some(day) = &mut app.phone.live.day {
                    day.at = app.phone.list.offset().y;
                }
                app.tv_choose(channel, true, Some(show));
                app.phone_open_sheet(Sheet::Program { is_of_day: true }, cx);
            }))
            .into_any_element()
    }

    /// A program with what can be done with it.
    pub(super) fn phone_program(&self, is_of_day: bool, screen: &Screen, cx: &mut Context<Self>) -> Option<Parts> {
        let side = |side: f32| screen.dp(side);
        let (show, (channel, _)) = self.tv_chosen_show().zip(self.tv_chosen_channel())?;
        let is_on = (show.start..show.end).contains(&tv::now());
        let title = div()
            .text_size(side(20.))
            .line_height(side(26.))
            .font_weight(FontWeight::BOLD)
            .child(show.item.name.clone());
        let handle = div().flex_none().child(phone_handle(screen));
        let head = if is_of_day {
            let back = self.phone_back_to(Sheet::Day, screen, cx);
            let line = div().flex().items_center().pl(side(4.)).pr(side(16.));
            handle.child(line.child(back).child(title.flex_1().min_w_0()))
        } else {
            handle.child(title.px(side(16.)).pt(side(6.)))
        };
        let small = |text: String| {
            let text = div().text_size(side(14.)).line_height(side(19.)).child(text);
            self.phone_look().weaken(text, 0.72)
        };
        let about = self.tv_program_about();
        let about = (!about.is_empty()).then(|| {
            let about = div()
                .mt(side(10.))
                .text_size(side(15.))
                .line_height(side(22.))
                .child(about);
            about.opacity(0.86)
        });
        let words = div()
            .flex_none()
            .px(side(16.))
            .pt(side(3.))
            .child(small(self.tv_program_facts()))
            .children(show.episode().map(small))
            .children(about);
        let lines = lines_of(is_on && !channel.id.is_empty(), &self.tv_program_orders());
        let lines = lines.into_iter().map(|line| {
            let buttons = line.into_iter().enumerate().map(|(n, order)| {
                let Some(order) = order else {
                    return self.phone_watch_button(screen, cx).flex_1().min_w_0();
                };
                let icon = match order {
                    Order::Record => {
                        let dot = filled(IconName::Circle, "stroke-width=\"0\"").size(side(15.));
                        Some(dot.text_color(look::signal(RED)))
                    }
                    Order::RecordSeries => None,
                    Order::Cancel => Some(Icon::new(IconName::Close).size(side(18.))),
                };
                self.phone_wide_button(screen, order.name(), order.name(), icon, kind_of(n, order, is_on))
                    .px(side(8.))
                    .flex_1()
                    .min_w_0()
                    .on_click(cx.listener(move |app, _, _, cx| app.phone_run_order(order, cx)))
            });
            let buttons: Vec<_> = buttons.collect();
            div().flex().gap(side(10.)).children(buttons)
        });
        let buttons = div()
            .flex_none()
            .px(side(16.))
            .pt(side(16.))
            .pb(side(8.))
            .flex()
            .flex_col()
            .gap(side(10.))
            .children(lines.collect::<Vec<_>>());
        Some((head, vec![words.into_any_element(), buttons.into_any_element()]))
    }
}

/// The program of a planned recording, with what the server says about the recording. One that was canceled can be
/// planned again.
pub(super) fn program_of(timer: &Item) -> Option<Item> {
    let mut program = timer.raw["ProgramInfo"].clone();
    let fields = program.as_object_mut()?;
    let is_planned = timer.status.as_deref() != Some("Cancelled");
    let id = is_planned.then(|| timer.raw["Id"].clone());
    fields.insert("TimerId".into(), id.unwrap_or_default());
    fields.insert("Status".into(), timer.raw["Status"].clone());
    let program: Item = serde_json::from_value(program).ok()?;
    let has_times = seconds(&program.start_date).is_some() && seconds(&program.end_date).is_some();
    has_times.then_some(program)
}

#[cfg(test)]
mod tests {
    use super::{Day, Item, Kind, Order, Show, kind_of, lines_of, program_of};
    use serde_json::{Value, json};

    fn show(more: Value) -> Show {
        let mut program = json!({"Id": "p", "StartDate": "2030-01-01T20:00:00Z", "EndDate": "2030-01-01T21:00:00Z"});
        let fields = more.as_object().unwrap().clone();
        program.as_object_mut().unwrap().extend(fields);
        Show::new(serde_json::from_value(program).unwrap()).unwrap()
    }

    #[test]
    fn a_late_answer_does_not_put_another_day_into_the_list() {
        let tomorrow = Day {
            channel: "c".into(),
            from: 100_000,
            programs: None,
            has_failed: false,
            at: gpui_kit::px(0.),
        };
        assert!(tomorrow.is_for("c", 100_000));
        assert!(!tomorrow.is_for("c", 13_600) && !tomorrow.is_for("d", 100_000));
    }

    #[test]
    fn a_program_can_be_recorded_until_it_is_over() {
        use Order::*;
        let film = show(json!({}));
        assert_eq!(film.orders(film.start - 60), [Record]);
        assert_eq!(film.orders(film.end - 60), [Record]);
        assert!(film.orders(film.end).is_empty());
        let series = show(json!({"IsSeries": true}));
        assert_eq!(series.orders(series.start), [Record, RecordSeries]);
        // The server records the series, but not this one.
        let planned = show(json!({"IsSeries": true, "SeriesTimerId": "s"}));
        assert_eq!(planned.orders(planned.start), [Record]);
        let recorded = show(json!({"IsSeries": true, "SeriesTimerId": "s", "TimerId": "t"}));
        assert_eq!(recorded.orders(recorded.start), [Cancel]);
    }

    #[test]
    fn watching_and_recording_have_lines_of_their_own() {
        use Order::*;
        assert_eq!(
            lines_of(true, &[Record, RecordSeries]),
            [vec![None], vec![Some(Record), Some(RecordSeries)]]
        );
        assert_eq!(lines_of(true, &[]), [vec![None]]);
        assert!(lines_of(false, &[]).is_empty());
        // One button is the one that the sheet is for.
        let is_main = |n, order, is_on| kind_of(n, order, is_on) == Kind::Main;
        assert!(is_main(0, Record, false) && !is_main(0, Record, true));
        assert!(!is_main(1, RecordSeries, false) && !is_main(0, Cancel, false));
    }

    #[test]
    fn a_planned_recording_leads_to_its_program() {
        let with = |status: &str, program: Value| -> Item {
            let timer = json!({"Id": "t", "Type": "Timer", "Name": "News", "Status": status, "ProgramInfo": program});
            serde_json::from_value(timer).unwrap()
        };
        let timer = |program: Value| with("InProgress", program);
        let program = json!({
            "Id": "p", "Name": "Evening News", "StartDate": "2030-01-01T20:00:00Z", "EndDate": "2030-01-01T21:00:00Z",
        });
        // The server keeps one that was taken out of a series, and it will not be recorded.
        let canceled = Show::new(program_of(&with("Cancelled", program.clone())).unwrap()).unwrap();
        assert_eq!(canceled.state(canceled.start - 60), None);
        assert_eq!(canceled.orders(canceled.start - 60), [Order::Record]);
        let program = Show::new(program_of(&timer(program)).unwrap()).unwrap();
        assert_eq!(
            (program.item.name.as_str(), program.timer.as_str()),
            ("Evening News", "t")
        );
        assert_eq!(program.orders(program.start), [Order::Cancel]);
        assert!(program_of(&timer(Value::Null)).is_none());
        // Without its times nothing is known about it.
        assert!(program_of(&timer(json!({"Id": "p", "Name": "News"}))).is_none());
    }
}
