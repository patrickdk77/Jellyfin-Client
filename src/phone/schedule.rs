//! What will be recorded, day by day, and the series below. `browse::Page::load` has both lists for a phone.

use super::{
    PhonePage, Screen,
    live::{TARGET, clock, seconds},
    parts::{Look, words},
    program::program_of,
};
use crate::{Desktop, Item, has_24_hours, tv};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_text::t;
use std::ops::Range;

/// The height of a recording and of the name of a day, in dp.
const LINE: f32 = 64.;
const HEAD: f32 = 36.;

/// What stands below each other on the page.
#[derive(Debug, PartialEq)]
enum Part {
    Head(String),
    /// A recording by its place in the list, or a series by its place in the other list.
    Timer {
        at: usize,
        is_series: bool,
    },
}

impl Part {
    fn height(&self) -> f32 {
        match self {
            Self::Head(_) => HEAD,
            Self::Timer { .. } => LINE,
        }
    }
}

/// The recordings with the name of a day above the first one of that day, and then the series. `starts` has the times
/// of the recordings.
fn parts(starts: &[Option<i64>], series: usize, now: i64) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut last = None;
    for (at, start) in starts.iter().enumerate() {
        let day = start.map(|start| tv::day_name(start, now));
        if day.is_some() && day != last {
            parts.extend(day.clone().map(Part::Head));
            last = day;
        }
        parts.push(Part::Timer { at, is_series: false });
    }
    if series > 0 {
        parts.push(Part::Head(t!("Series recordings").into()));
        parts.extend((0..series).map(|at| Part::Timer { at, is_series: true }));
    }
    parts
}

/// The parts that are on the screen or close to it, and how high the ones above and below them are together. The list can
/// have got shorter since the page was scrolled.
pub(super) fn near(heights: &[f32], scrolled: f32, screen: f32) -> (Range<usize>, f32, f32) {
    let all: f32 = heights.iter().sum();
    let scrolled = scrolled.min((all - screen).max(0.));
    let (from, until) = (scrolled - screen / 2., scrolled + screen * 1.5);
    let (mut top, mut above, mut range) = (0., 0., 0..0);
    for (n, height) in heights.iter().enumerate() {
        let end = top + height;
        if end <= from {
            (above, range) = (end, n + 1..n + 1);
        } else if top < until {
            range.end = n + 1;
        }
        top = end;
    }
    let shown: f32 = heights[range.clone()].iter().sum();
    (range, above, all - above - shown)
}

/// The line below the name: what the server says about it, the time if it has no place of its own, and the channel.
fn about(timer: &Item, is_series: bool, time: Option<String>) -> String {
    let has = |key: &str| timer.raw[key] == true;
    let channel = timer
        .channel_name
        .clone()
        .filter(|name| !name.is_empty() && !has("RecordAnyChannel"));
    if is_series {
        let channel = channel.unwrap_or_else(|| t!("All channels").into());
        return if has("RecordNewOnly") {
            t!("%{channel}, new episodes only", channel = channel)
        } else {
            channel
        };
    }
    let is_of_series = timer.raw["SeriesTimerId"].as_str().is_some_and(|id| !id.is_empty());
    let channel = channel.map(|channel| match is_of_series {
        true => t!("%{channel}, whole series", channel = channel),
        false => channel,
    });
    let parts = [tv::state_of(timer), time, channel].into_iter().flatten();
    parts.collect::<Vec<_>>().join(", ")
}

impl Desktop {
    pub(super) fn phone_schedule(&mut self, screen: &Screen, cx: &mut Context<Self>) -> PhonePage {
        let look = &self.phone_look();
        let line = self.phone_live_line(Vec::new(), look, screen, cx);
        let view = self.phone_live_view("schedule", None, look, screen, cx);
        let series = self.content.rows.first().map_or(&[][..], |(_, series)| series);
        let timers = &self.content.programs;
        let starts: Vec<_> = timers.iter().map(|timer| seconds(&timer.start_date)).collect();
        let parts = parts(&starts, series.len(), tv::now());
        let view = if parts.is_empty() {
            let text = if self.loading {
                t!("Loading...")
            } else {
                t!("No scheduled recordings")
            };
            view.child(self.phone_live_note(text, look, screen, cx))
        } else {
            // A series can plan hundreds of recordings.
            let heights: Vec<_> = parts.iter().map(Part::height).collect();
            let tabs = if screen.has_tabs_above() { 0. } else { TARGET };
            let scrolled = (-self.scroll.offset().y - screen.room()) / screen.dp(1.) - tabs;
            let (range, above, below) = near(&heights, scrolled, screen.page().size.height / screen.dp(1.));
            let room = |height: f32| div().flex_none().h(screen.dp(height));
            let lines = parts[range].iter().map(|part| match part {
                Part::Head(name) => {
                    let name = words(screen.dp(13.), 1.35)
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.clone());
                    let head = div().flex_none().h(screen.dp(HEAD)).flex().items_end();
                    let head = head.px(screen.dp(screen.margin())).pb(screen.dp(4.));
                    head.text_color(look.low()).child(name).into_any_element()
                }
                Part::Timer { at, is_series } => {
                    let timer = if *is_series { &series[*at] } else { &timers[*at] };
                    self.phone_timer(*at, timer, *is_series, look, screen, cx)
                }
            });
            let lines: Vec<_> = lines.collect();
            view.child(room(above)).children(lines).child(room(below))
        };
        PhonePage {
            line: Some(line),
            content: view.into_any_element(),
        }
    }

    /// A planned recording or a series, with a cross that asks before it cancels.
    fn phone_timer(
        &self,
        at: usize,
        timer: &Item,
        is_series: bool,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let time = seconds(&timer.start_date).zip(seconds(&timer.end_date));
        let time = time
            .filter(|_| !is_series)
            .map(|(start, end)| t!("%{first} to %{last}", first = clock(start), last = clock(end)));
        // Two times with "AM" and "PM" leave no room for the channel on an upright phone.
        let has_place = has_24_hours() || screen.has_columns();
        let about = about(timer, is_series, time.clone().filter(|_| !has_place));
        let is_off = timer.status.as_deref() == Some("Cancelled");
        let time = time.filter(|_| has_place);
        let label = [Some(timer.name.clone()), Some(about.clone()), time.clone()]
            .into_iter()
            .flatten();
        let label = label.filter(|text| !text.is_empty()).collect::<Vec<_>>().join(", ");
        let names = div()
            .flex_1()
            .min_w_0()
            .child(
                words(side(15.), 1.35)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(timer.name.clone()),
            )
            .child(words(side(12.), 1.35).mt(side(2.)).text_color(look.low()).child(about));
        let time = time.map(|time| {
            let time = div()
                .flex_none()
                .text_size(side(13.))
                .line_height(side(18.))
                .child(time);
            time.text_color(look.low())
        });
        let cancel = self.tv_may_cancel(timer).then(|| {
            let name = if is_series {
                t!("Cancel series")
            } else {
                t!("Cancel recording")
            };
            let timer = timer.clone();
            let cancel = self.phone_button(screen, "cancel", Icon::new(IconName::Close), 20.);
            let cancel = cancel.role(Role::Button).aria_label(format!("{name}, {}", timer.name));
            cancel.on_click(cx.listener(move |app, _, _, cx| {
                cx.stop_propagation();
                app.tv_ask_to_cancel(&timer, is_series, cx);
            }))
        });
        let row = div()
            .id((if is_series { "series" } else { "timer" }, at))
            .flex_none()
            .h(side(LINE))
            .pl(side(screen.margin()))
            .pr(side(if cancel.is_some() { 4. } else { 16. }))
            .flex()
            .items_center()
            .gap(side(14.))
            .child(self.phone_red_dot(screen).when(is_off, |d| d.opacity(0.3)))
            .child(names)
            .children(time)
            .children(cancel);
        if is_series || !timer.raw["ProgramInfo"]["EndDate"].is_string() {
            return row.into_any_element();
        }
        let timer = timer.clone();
        row.role(Role::Button)
            .aria_label(label)
            .cursor_pointer()
            .on_click(cx.listener(move |app, _, _, cx| {
                if let Some(program) = program_of(&timer) {
                    app.phone_open_program(program, cx);
                }
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Item, Part, about, near, parts};
    use serde_json::{Value, json};

    #[test]
    fn the_recordings_stand_below_their_days() {
        let now = 1_893_520_800;
        let day = 86_400;
        let timer = |at| Part::Timer { at, is_series: false };
        let series = |at| Part::Timer { at, is_series: true };
        let head = |name: &str| Part::Head(name.into());
        // One without a time does not start its day again.
        let starts = [Some(now), None, Some(now + 60), Some(now + day), Some(now + day + 60)];
        assert_eq!(
            parts(&starts, 2, now),
            [
                head("Today"),
                timer(0),
                timer(1),
                timer(2),
                head("Tomorrow"),
                timer(3),
                timer(4),
                head("Series recordings"),
                series(0),
                series(1),
            ]
        );
        assert_eq!(parts(&[], 1, now), [head("Series recordings"), series(0)]);
        assert!(parts(&[], 0, now).is_empty());
    }

    #[test]
    fn only_the_lines_close_to_the_screen_are_built() {
        let heights = [36., 64., 64., 64., 64.].repeat(100);
        let all: f32 = heights.iter().sum();
        for scrolled in [-128., 0., 500., 9000., all - 700.] {
            let (range, above, below) = near(&heights, scrolled, 700.);
            let shown: f32 = heights[range.clone()].iter().sum();
            assert!((above + shown + below - all).abs() < 1., "{scrolled}");
            assert!(
                above <= scrolled.max(0.) && above + shown >= (scrolled + 700.).min(all),
                "{scrolled}"
            );
            assert!(range.len() < 30, "{scrolled} {range:?}");
        }
        // A canceled series takes its recordings along.
        let (range, above, below) = near(&heights[..20], 9000., 700.);
        assert!(range.end == 20 && below == 0. && above < 20. * 64. - 700.);
        assert_eq!(near(&[], 0., 700.), (0..0, 0., 0.));
        assert_eq!(near(&[36., 64.], 0., 700.), (0..2, 0., 0.));
    }

    fn timer(more: Value) -> Item {
        let mut timer = json!({"Id": "t", "Name": "Harbor Kitchen", "ChannelName": "Harbor TV", "Status": "New"});
        let fields = more.as_object().unwrap().clone();
        timer.as_object_mut().unwrap().extend(fields);
        serde_json::from_value(timer).unwrap()
    }

    #[test]
    fn a_recording_says_what_it_belongs_to() {
        let text = |more: Value| about(&timer(more), false, None);
        assert_eq!(text(json!({})), "Harbor TV");
        assert_eq!(text(json!({"SeriesTimerId": "s"})), "Harbor TV, whole series");
        assert_eq!(text(json!({"Status": "InProgress"})), "Recording now, Harbor TV");
        assert_eq!(text(json!({"ChannelName": null})), "");
        let time = Some("6:46 AM to 7:46 AM".to_owned());
        let active = about(&timer(json!({"Status": "InProgress"})), false, time);
        assert_eq!(active, "Recording now, 6:46 AM to 7:46 AM, Harbor TV");
        let series = |more: Value| about(&timer(more), true, None);
        assert_eq!(series(json!({})), "Harbor TV");
        assert_eq!(series(json!({"RecordNewOnly": true})), "Harbor TV, new episodes only");
        assert_eq!(series(json!({"RecordAnyChannel": true})), "All channels");
    }
}
