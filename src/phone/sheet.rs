//! The sheets: lists that come from the lower edge, or stand at the right side when the screen lies on its side. The
//! player and the pages have the same ones.

use super::{
    Screen,
    bars::Pulled,
    parts::{Under, sheet_ink, skin_as},
    touch::Finger,
};
use crate::{
    Desktop,
    look::{self, Part},
    player::{Choice, Entry, Hidden, MORE, Stepper, Video, audio_lines, menu_face},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::{mpv::State, queue::Repeat, session::NowPlaying};
use jfc_text::t;
use std::{cell::Cell, rc::Rc};

/// The list with the second subtitles. It has no button of its own.
pub(super) const SECOND: &str = "Second";
/// The statistics. They stay open while the video goes on.
pub(super) const STATS: &str = "Stats";

/// The height of a line, and of a title of the queue with its picture, in dp.
const LINE: f32 = 48.;
const ENTRY: f32 = 64.;
/// The upper part of a sheet with the handle, and the line with its name.
const HANDLE: f32 = 18.;
const HEADING: f32 = 44.;
/// A sheet that a finger has moved so far down closes.
const CLOSES: f32 = 64.;
pub(super) const GROUND: u32 = 0x1e1f22;

/// Where an open sheet is, and how far a finger has pulled it down.
#[derive(Default)]
pub(super) struct Drawer {
    /// Without what the finger has pulled.
    pub(super) area: Rc<Cell<Bounds<Pixels>>>,
    pub(super) pulled: Pixels,
    /// Whether the finger that scrolls the list has begun at its start.
    is_at_start: bool,
    /// The finger on a part that does not scroll. In the player it is one of its own.
    pub(super) finger: Option<Finger>,
}

impl Drawer {
    /// Follows a finger that scrolls the list. At its start the sheet goes down with the finger. Says whether the list
    /// has to stay where it is, and whether the sheet closes.
    pub(super) fn scroll(&mut self, event: &ScrollEvent, list: &ScrollHandle, screen: &Screen) -> [bool; 2] {
        let ScrollDelta::Pixels(delta) = event.delta else {
            return [false; 2];
        };
        if event.touch_phase == TouchPhase::Started {
            self.is_at_start = list.offset().y >= px(0.);
        }
        let is_over = matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled);
        // What comes after the finger is gone only scrolls.
        let is_at_start = if is_over {
            std::mem::take(&mut self.is_at_start)
        } else {
            self.is_at_start
        };
        if !is_at_start || (self.pulled <= px(0.) && delta.y <= px(0.)) {
            return [false; 2];
        }
        self.pulled = (self.pulled + delta.y).max(px(0.));
        [true, is_over && self.let_go(screen)]
    }

    /// Another sheet begins where this one was.
    pub(super) fn reset(&mut self) {
        self.pulled = px(0.);
        self.is_at_start = false;
        self.finger = None;
    }

    /// The finger is gone. Says whether it has pulled far enough to close the sheet.
    pub(super) fn let_go(&mut self, screen: &Screen) -> bool {
        std::mem::take(&mut self.pulled) > screen.dp(CLOSES)
    }
}

/// What stands at the right end of a line.
pub(super) enum End {
    Nothing,
    /// It is the one that is on.
    Check,
    /// It opens another list.
    Arrow,
    Switch(bool),
}

/// Where the arrow of a list leads back to.
fn parent(kind: &str) -> Option<&'static str> {
    match kind {
        "Quality" | "Speed" | "Queue" | "Aspect" | "Version" => Some(MORE),
        SECOND => Some("Subtitle"),
        _ => None,
    }
}

/// The name of a list. The one behind the three dots needs none.
fn heading(kind: &str) -> Option<&'static str> {
    match kind {
        MORE => None,
        SECOND => Some(t!("Second subtitle, at the top")),
        STATS => Some(t!("Statistics")),
        _ => Some(menu_face(kind).0),
    }
}

/// The entries of a long list that have to be there, when `offset` of the list is above its frame.
pub(super) fn shown(offset: Pixels, height: Pixels, line: Pixels, count: usize) -> std::ops::Range<usize> {
    let first = (offset / line).floor().max(0.) as usize;
    let last = ((offset + height) / line).ceil().max(0.) as usize;
    // Some more, so that a gamepad can go on.
    first.saturating_sub(3).min(count)..(last + 3).min(count)
}

impl Video {
    /// The list that is open.
    pub(super) fn phone_sheet(&self) -> Option<&'static str> {
        self.menu.or(self.stats.then_some(STATS))
    }

    /// The height of the part of a sheet that does not scroll.
    pub(super) fn phone_sheet_top(kind: &str, screen: &Screen) -> Pixels {
        screen.dp(HANDLE + heading(kind).map_or(0., |_| HEADING))
    }

    fn phone_choices(&self, kind: &str, now: &NowPlaying, state: &State) -> Vec<Entry> {
        let is_second = |entry: &Entry| matches!(entry.choice, Choice::SecondSubtitle(_));
        let entries = self.choices(if kind == SECOND { "Subtitle" } else { kind }, now, state);
        let entries = entries.into_iter().filter(|entry| match kind {
            "Subtitle" => !is_second(entry),
            SECOND => is_second(entry),
            _ => true,
        });
        let mut entries: Vec<_> = entries.collect();
        if kind == "Audio" {
            let lines = audio_lines(&now.source.media_streams);
            for entry in &mut entries {
                let Choice::Audio(index) = entry.choice else { continue };
                let mut own = lines.iter().filter(|(other, ..)| *other == index);
                // The streams of a channel can all have the same index.
                if let (Some((_, name, format)), None) = (own.next(), own.next()) {
                    (entry.name, entry.value) = (name.clone().into(), format.clone().into());
                }
            }
        }
        entries
    }

    /// Lets a list begin at the line that is on.
    pub(crate) fn phone_show_choice(&mut self, screen: &Screen) {
        self.menu_scroll = ScrollHandle::new();
        let now = self.now();
        let Some((kind, now)) = self.menu.zip(now) else { return };
        let entries = self.phone_choices(kind, &now, &self.player.state());
        let mut entries = entries.iter().filter(|entry| !entry.choice.is_switch());
        let at = entries
            .position(|entry| entry.is_on)
            .map_or(0, |at| at.saturating_sub(2));
        // Two titles or lines above it show that the list goes on there.
        if kind == "Queue" {
            // The most of them have no element.
            self.menu_scroll
                .set_offset(point(px(0.), screen.dp(ENTRY) * -(at as f32)));
        } else if at > 0 {
            self.menu_scroll.scroll_to_top_of_item(at);
        }
    }
}

impl Desktop {
    /// A line of a sheet.
    pub(super) fn phone_line(
        &self,
        screen: &Screen,
        id: impl Into<ElementId>,
        icon: Option<IconName>,
        [name, value]: [SharedString; 2],
        end: End,
    ) -> Stateful<Div> {
        let is_on = matches!(end, End::Check);
        let side = |side: f32| screen.dp(side);
        let id: ElementId = id.into();
        let icon = icon.map(|icon| {
            let icon = Icon::new(icon).size(side(22.));
            div().flex_none().opacity(0.75).child(icon)
        });
        let value = (!value.is_empty()).then(|| {
            let value = div()
                .flex_none()
                .max_w(relative(0.5))
                .line_clamp(2)
                .text_ellipsis()
                .text_right()
                .text_size(side(14.))
                .child(value);
            value.when(!is_on, |d| self.phone_look().weaken(d, 0.62))
        });
        let end = match end {
            End::Nothing => None,
            End::Check => Some(Icon::new(IconName::Check).size(side(20.)).into_any_element()),
            End::Arrow => {
                let arrow = Icon::new(IconName::ChevronRight).size(side(18.));
                Some(
                    div()
                        .ml(side(-10.))
                        .mr(side(-6.))
                        .opacity(0.62)
                        .child(arrow)
                        .into_any_element(),
                )
            }
            // The whole line is the switch.
            End::Switch(is_on) => Some(self.phone_switch(is_on, screen).into_any_element()),
        };
        div()
            .id(id)
            .flex_none()
            .min_h(side(LINE))
            .px(side(16.))
            .py(side(4.))
            .flex()
            .items_center()
            .gap(side(16.))
            .text_size(side(15.))
            .line_height(side(20.))
            .cursor_pointer()
            .when(is_on, |d| d.text_color(self.phone_bright()))
            .children(icon)
            // Two tracks can differ in the last word of a long name only.
            .child(div().flex_1().min_w_0().child(name))
            .children(value)
            .children(end.map(|end| div().flex_none().child(end)))
    }

    pub(super) fn phone_switch(&self, is_on: bool, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let look = self.phone_look();
        let [ground, knob] = match (is_on, look::now().is_plain()) {
            (true, true) => [self.phone_accent(), white()],
            (true, false) => look.switched(),
            (false, _) => [sheet_ink().opacity(0.22), sheet_ink()],
        };
        let knob = div().size(side(20.)).rounded_full().bg(knob);
        let switch = div().w(side(44.)).h(side(26.)).p(side(3.)).rounded_full().bg(ground);
        switch.flex_none().flex().when(is_on, |d| d.justify_end()).child(knob)
    }

    /// A line with a value that goes up and down.
    fn phone_stepper(&self, screen: &Screen, stepper: Stepper, cx: &mut Context<Self>) -> Div {
        let side = |side: f32| screen.dp(side);
        let Stepper {
            label,
            value,
            steps,
            set,
        } = stepper;
        let button = |icon: IconName| {
            let round = div().size(side(40.)).rounded_full().bg(sheet_ink().opacity(0.1));
            let round = round.flex().items_center().justify_center();
            round.child(Icon::new(icon).size(side(20.))).into_any_element()
        };
        let value = div().text_center().text_size(side(14.)).child(value).into_any_element();
        let pieces = [
            (button(IconName::Minus), 48.),
            (value, 68.),
            (button(IconName::Plus), 48.),
        ];
        let pieces = pieces
            .into_iter()
            .zip(steps)
            .enumerate()
            .map(|(n, ((piece, width), step))| {
                let piece = div().id((label, n)).w(side(width)).h(side(LINE)).child(piece);
                let piece = piece.flex().items_center().justify_center();
                let Some(step) = step else {
                    // At the end of the list there is nothing more to choose.
                    return if n == 1 { piece } else { piece.invisible() };
                };
                piece.on_click(cx.listener(move |app, _, _, cx| {
                    if let Some(video) = &mut app.video {
                        set(video, step);
                        video.touch();
                        cx.notify();
                    }
                }))
            });
        let pieces: Vec<_> = pieces.collect();
        div()
            .flex_none()
            .h(side(LINE))
            .pl(side(16.))
            .pr(side(10.))
            .flex()
            .items_center()
            .text_size(side(15.))
            .line_height(side(20.))
            .child(div().flex_1().child(label))
            .children(pieces)
    }

    /// The part above the lines that a finger can pull down.
    fn phone_heading(
        &self,
        video: &Video,
        kind: &'static str,
        now: &NowPlaying,
        state: &State,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(name) = heading(kind) else {
            return div().flex_none().child(phone_handle(screen));
        };
        let back = parent(kind).filter(|_| !video.has_song_tool(kind)).map(|parent| {
            let back = self.phone_button(screen, "sheet-back", Icon::new(IconName::ArrowLeft), 24.);
            back.on_click(cx.listener(move |app, _, window, cx| app.phone_open(parent, window, cx)))
        });
        let mut buttons = Vec::new();
        if kind == STATS {
            let close = self.phone_button(screen, "sheet-close", Icon::new(IconName::Close), 22.);
            buttons.push(close.on_click(cx.listener(|app, _, window, cx| app.phone_press("i", window, cx))));
        }
        let switches = self.phone_queue_switches(video, kind, now, state);
        buttons.extend(switches.into_iter().map(|(id, icon, is_on, choice)| {
            let button = self.phone_button(screen, id, Icon::new(icon), 21.);
            let button = button.when(is_on, |d| d.text_color(self.phone_bright()));
            button.on_click(cx.listener(move |app, _, _, cx| app.phone_choose(&choice, cx)))
        }));
        phone_head(screen, name.into(), back, buttons)
    }

    /// Shuffle and repeat, which are buttons above the queue.
    fn phone_queue_switches(
        &self,
        video: &Video,
        kind: &str,
        now: &NowPlaying,
        state: &State,
    ) -> Vec<(&'static str, IconName, bool, Choice)> {
        if kind != "Queue" {
            return Vec::new();
        }
        let entries = video.choices(kind, now, state).into_iter();
        let switches = entries.filter_map(|entry| match entry.choice {
            Choice::Shuffle => Some((t!("Shuffle"), IconName::Shuffle, entry.is_on, entry.choice)),
            Choice::Repeat => {
                let is_one = video.listed().repeat == Repeat::One;
                let icon = if is_one { IconName::Repeat1 } else { IconName::Repeat };
                Some((t!("Repeat"), icon, entry.is_on, entry.choice))
            }
            _ => None,
        });
        switches.collect()
    }

    /// Everything behind the three dots. The last channel comes first, because people go there and back.
    fn phone_dots(
        &self,
        video: &Video,
        now: &NowPlaying,
        state: &State,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut hidden = video.hidden(&["Audio", "Subtitle", "Chapters"], now, state);
        hidden.sort_by_key(|line| line.key != "backspace");
        let lines = hidden.into_iter().map(|Hidden { key, icon, name, value }| {
            let (value, end) = match key {
                "i" => (String::new(), End::Switch(video.stats)),
                "decoder" | "backspace" => (value, End::Nothing),
                _ => (value, End::Arrow),
            };
            let line = self.phone_line(screen, key, Some(icon), [name.into(), value.into()], end);
            let line = line.on_click(cx.listener(move |app, _, window, cx| match key {
                "i" | "decoder" | "backspace" => app.phone_press(key, window, cx),
                _ => app.phone_open(key, window, cx),
            }));
            line.into_any_element()
        });
        let mut lines: Vec<_> = lines.collect();
        lines.extend(self.phone_player_plugins(now, screen, cx));
        lines
    }

    /// The buttons that plugins have in the player.
    pub(super) fn phone_player_plugins(
        &self,
        now: &NowPlaying,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let plugins = self.plugins.buttons("player", &now.item).map(|(id, name)| {
            let words = [name.to_owned().into(), SharedString::default()];
            let line = self.phone_line(screen, ("plugin", id), Some(IconName::Puzzle), words, End::Nothing);
            let line = line.on_click(cx.listener(move |app, _, _, cx| {
                let now = app.video.as_ref().and_then(Video::now);
                app.phone_close(cx);
                if let Some(now) = now {
                    app.plugins.press_button(id, &now.item);
                }
            }));
            line.into_any_element()
        });
        plugins.collect()
    }

    /// The titles of the queue. It can have hundreds of them, so only the ones in view are there.
    fn phone_queue(&self, video: &Video, now: &NowPlaying, screen: &Screen, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let items = &video.listed().items;
        let ids = video.listed().entries.iter().map(|(id, ..)| *id);
        let height = video.menu_scroll.bounds().size.height.max(screen.size.height / 2.);
        let range = shown(-video.menu_scroll.offset().y, height, side(ENTRY), items.len());
        let room = |count: usize| div().flex_none().h(side(ENTRY) * count as f32).into_any_element();
        let mut lines = vec![room(range.start)];
        let entries = items.iter().zip(ids).enumerate();
        for (n, (item, id)) in entries.skip(range.start).take(range.len()) {
            let is_on = id == now.entry_id;
            // A cover is square.
            let is_song = item.media_type == "Audio";
            let area = if is_song { [48.; 2] } else { [92., 52.] };
            let picture = self.phone_picture(item, size(side(area[0]), side(area[1])), side(6.));
            let number = if is_song {
                Some(item.artists.join(", ").into()).filter(|names: &SharedString| !names.is_empty())
            } else {
                video.listed().entries[n].2.clone()
            };
            let words = div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(item.name.clone()),
                )
                .children(number.map(|number| {
                    let line = div().truncate().text_size(side(12.)).line_height(side(16.));
                    line.when(!is_on, |d| self.phone_look().weaken(d, 0.6)).child(number)
                }));
            let playing = is_on.then(|| Icon::new(IconName::AudioLines).size(side(20.)).flex_none());
            let line = div()
                .id(("queue", id))
                .flex_none()
                .h(side(ENTRY))
                .px(side(16.))
                .flex()
                .items_center()
                .gap(side(12.))
                .text_size(side(15.))
                .line_height(side(20.))
                .cursor_pointer()
                .when(is_on, |d| d.text_color(self.phone_bright()))
                .child(picture)
                .child(words)
                .children(playing)
                .on_click(cx.listener(move |app, _, _, cx| app.phone_choose(&Choice::Queue(id), cx)));
            lines.push(line.into_any_element());
        }
        lines.push(room(items.len() - range.end));
        lines
    }

    fn phone_stats(&self, video: &Video, state: &State, screen: &Screen) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let lines = video.stats_lines(state).into_iter().map(|(label, value)| {
            let line = div()
                .flex_none()
                .px(side(16.))
                .py(side(5.))
                .flex()
                .items_start()
                .text_size(side(13.))
                .line_height(side(17.5));
            if value.is_empty() {
                let line = line.font_weight(FontWeight::SEMIBOLD).text_color(self.phone_bright());
                return line.child(label).into_any_element();
            }
            line.child(
                self.phone_look()
                    .weaken(div(), 0.6)
                    .w(side(86.))
                    .flex_none()
                    .child(label),
            )
            .child(div().flex_1().min_w_0().child(value))
            .into_any_element()
        });
        lines.collect()
    }

    fn phone_sheet_lines(
        &self,
        video: &Video,
        kind: &'static str,
        now: &NowPlaying,
        state: &State,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        match kind {
            MORE => {
                return match &video.track {
                    Some(track) => self.phone_song_dots(video, track, now, state, screen, cx),
                    None => self.phone_dots(video, now, state, screen, cx),
                };
            }
            STATS => return self.phone_stats(video, state, screen),
            "Queue" => return self.phone_queue(video, now, screen, cx),
            _ => {}
        }
        let (switches, entries): (Vec<_>, Vec<_>) = video
            .phone_choices(kind, now, state)
            .into_iter()
            .partition(|entry| entry.choice.is_switch());
        let line = |(n, entry): (usize, Entry), cx: &mut Context<Self>| {
            let Entry {
                choice,
                name,
                value,
                is_on,
            } = entry;
            let is_switch = choice.is_switch();
            let (value, end) = match is_on {
                _ if is_switch => (SharedString::default(), End::Switch(is_on)),
                true => (value, End::Check),
                false => (value, End::Nothing),
            };
            let line = self.phone_line(screen, ("choice", n), None, [name, value], end);
            line.on_click(cx.listener(move |app, _, _, cx| app.phone_choose(&choice, cx)))
                .into_any_element()
        };
        let count = entries.len();
        let mut lines: Vec<_> = entries.into_iter().enumerate().map(|entry| line(entry, cx)).collect();
        let mut others: Vec<_> = switches
            .into_iter()
            .enumerate()
            .map(|(n, entry)| line((count + n, entry), cx))
            .collect();
        if kind == "Subtitle" {
            let second = video.phone_choices(SECOND, now, state).into_iter();
            others.extend(second.filter(|entry| entry.is_on).map(|entry| {
                let words = [t!("Second subtitle, at the top").into(), entry.name];
                let line = self.phone_line(screen, SECOND, None, words, End::Arrow);
                line.on_click(cx.listener(|app, _, window, cx| app.phone_open(SECOND, window, cx)))
                    .into_any_element()
            }));
        }
        let steppers = video.steppers(kind, now, state).into_iter().rev();
        others.extend(steppers.map(|stepper| self.phone_stepper(screen, stepper, cx).into_any_element()));
        if !lines.is_empty() && !others.is_empty() {
            let line = div().flex_none().h(px(1.)).mx(screen.dp(16.)).my(screen.dp(4.));
            lines.push(line.bg(sheet_ink().opacity(0.1)).into_any_element());
        }
        lines.extend(others);
        lines
    }

    /// The list that is open, over everything else.
    pub(super) fn phone_sheet(
        &self,
        video: &Video,
        kind: &'static str,
        now: &NowPlaying,
        state: &State,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_more = matches!(kind, STATS | "Queue") || !video.steppers(kind, now, state).is_empty();
        let _menu = look::in_menu(!has_more);
        let (heading, lines) = self.phone_draw_on(Under::Sheet, || {
            let heading = self.phone_heading(video, kind, now, state, screen, cx);
            (heading, self.phone_sheet_lines(video, kind, now, state, screen, cx))
        });
        let drawer = &video.phone.drawer;
        self.phone_panel(
            screen,
            drawer,
            video.phone_list(),
            video.phone_most(screen),
            heading,
            lines,
        )
        // Over a video the player takes the fingers itself.
        .when(video.track.is_some(), |d| {
            d.occlude().child(self.phone_pull(Pulled::List, cx))
        })
        .into_any_element()
    }

    /// The frame of a sheet. `heading` stays where it is and `lines` scroll. The sheet is not higher than `most`.
    pub(super) fn phone_panel(
        &self,
        screen: &Screen,
        drawer: &Drawer,
        scroll: &ScrollHandle,
        most: Pixels,
        heading: impl IntoElement,
        lines: Vec<AnyElement>,
    ) -> Div {
        let side = |side: f32| screen.dp(side);
        let is_wide = screen.has_sheet_beside();
        let below = match (is_wide, screen.is_tablet()) {
            // The keyboard covers the line of the system.
            _ if screen.keyboard > px(0.) => side(12.),
            (false, _) => screen.bottom(),
            (true, false) => side(8.).max(screen.safe.bottom),
            (true, true) => side(12.).max(screen.safe.bottom),
        };
        let list = div()
            .id("phone-list")
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .flex()
            .flex_col()
            .children(lines);
        let place = drawer.area.clone();
        let pulled = drawer.pulled;
        let measure = canvas(
            move |bounds: Bounds<Pixels>, _: &mut Window, _: &mut App| place.set(bounds - point(px(0.), pulled)),
            |_, _, _, _| (),
        );
        let mut panel = div().bg(rgb(GROUND)).text_color(white());
        let corners = side(20.);
        panel = panel.rounded_none().rounded_tl(corners).rounded_tr(corners);
        // A sheet lies on a dark page or on a video, so nothing of them comes through.
        let skin = skin_as(Part::Menu.at(look::Place::Home), |skin| {
            let mut skin = skin.rounded_b_none();
            let corners = &mut skin.style().corner_radii;
            corners.top_left.get_or_insert(side(20.).into());
            corners.top_right.get_or_insert(side(20.).into());
            panel.style().corner_radii = corners.clone();
            skin.when(!is_wide, |d| d.border_l_0().border_r_0()).border_b_0()
        });
        let panel = Part::MenuLine.font(panel.bg(look::page(GROUND))).children(skin);
        panel
            .absolute()
            .bottom(screen.keyboard - pulled)
            .map(|d| match is_wide {
                true => d.right(screen.sheet_edge()).w(screen.sheet_width()),
                false => d.left_0().right_0(),
            })
            .max_h(most)
            .pb(below)
            .flex()
            .flex_col()
            .child(measure.absolute().inset_0())
            .child(heading)
            .child(list)
    }
}

/// The upper end of a sheet, which a finger pulls down.
pub(super) fn phone_handle(screen: &Screen) -> Div {
    let side = |side: f32| screen.dp(side);
    let handle = div()
        .w(side(36.))
        .h(side(4.))
        .rounded_full()
        .bg(sheet_ink().opacity(0.3));
    div().h(side(HANDLE)).pt(side(8.)).flex().justify_center().child(handle)
}

/// The handle and the line with the name of the sheet.
pub(super) fn phone_head(
    screen: &Screen,
    name: SharedString,
    back: Option<Stateful<Div>>,
    buttons: Vec<Stateful<Div>>,
) -> Div {
    let side = |side: f32| screen.dp(side);
    let line = div().h(side(HEADING)).flex().items_center();
    div().flex_none().child(phone_handle(screen)).child(
        line.pl(side(if back.is_some() { 4. } else { 16. }))
            .pr(side(if buttons.is_empty() { 16. } else { 4. }))
            .children(back)
            .child(
                Part::MenuHeading
                    .font(div())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(side(16.))
                    .line_height(side(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            )
            .children(buttons),
    )
}

#[cfg(test)]
mod tests {
    use super::{SECOND, parent, shown};
    use gpui_kit::px;

    #[test]
    fn every_list_leads_back_to_where_it_was_opened() {
        for kind in crate::player::MENUS {
            let is_in_row = matches!(kind, "Audio" | "Subtitle" | "Chapters");
            // A phone has no sleep timer.
            assert_eq!(parent(kind).is_none(), is_in_row || kind == "Sleep", "{kind}");
        }
        assert_eq!(parent(SECOND), Some("Subtitle"));
    }

    #[test]
    fn only_the_titles_in_view_are_there() {
        assert_eq!(shown(px(0.), px(400.), px(64.), 300), 0..10);
        assert_eq!(shown(px(6400.), px(400.), px(64.), 300), 97..110);
        assert_eq!(shown(px(18_800.), px(400.), px(64.), 300), 290..300);
        assert_eq!(shown(px(500.), px(400.), px(64.), 2), 2..2);
    }
}
