//! What stands above the places: the song that plays, the other device, the SyncPlay group, a message, and what can be
//! done with the titles that are selected.

use super::{
    Screen,
    frame::{BAR, Lead, Line, Sheet},
    parts::{Entry, Look, flat_skin, skin_as, words},
    player::filled,
    sheet::Drawer,
    touch::Finger,
};
use crate::{
    Desktop,
    browse::Page,
    look::{self, Part, Place},
    player::{Video, step_icon},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_text::{t, texts};

/// The bar of the song, and the one of the group, in dp.
const SONG: f32 = 58.;
const GROUP: f32 = 52.;
/// A finger that has moved the bar of the song so far down stops the song, in dp.
const STOPS: f32 = 28.;
const TOAST_GROUND: u32 = 0xe9eaed;
const TOAST_INK: u32 = 0x17181a;
const TOAST_BUTTON: u32 = 0x006a8f;
const GROUP_GROUND: u32 = 0x2c2a3f;
const GROUP_INK: u32 = 0xc3bdf2;

impl Desktop {
    /// The bars above the places, each with its height in dp.
    pub(super) fn phone_bars_above(&self, screen: &Screen) -> Vec<(&'static str, f32)> {
        let mut bars = Vec::new();
        if self.group.is_some() && self.page != Page::SyncPlay {
            bars.push(("group", GROUP));
        }
        if self.target.is_some() {
            bars.push(("device", SONG));
        }
        if self.phone_has_download_bar() {
            bars.push(("download", super::downloads::BAR));
        }
        if self.video.as_ref().is_some_and(|video| video.minimized) {
            bars.push(("song", SONG));
        }
        // At the bottom they stand in the place of the places.
        if screen.has_rail() && !self.selected_items.is_empty() {
            bars.push(("chosen", BAR));
        }
        bars
    }

    /// The message, and below it the group, the other device, the title that loads and the song.
    pub(super) fn phone_above(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Div {
        let bars = self.phone_bars_above(screen).into_iter().map(|(bar, _)| match bar {
            "group" => self.phone_group_bar(screen, cx),
            "device" => self.phone_device_bar(look, screen, cx),
            "download" => self.phone_download_bar(look, screen, cx),
            "song" => self.phone_song_bar(look, screen, cx),
            _ => Some(self.phone_choice_bar(look, screen, cx).into_any_element()),
        });
        let bars: Vec<_> = bars.flatten().collect();
        let message = self.phone_page_message(screen, cx).or_else(|| {
            let download = self.download.as_ref()?;
            Some(self.phone_toast(download.text(), true, screen, cx))
        });
        div().children(message).children(bars)
    }

    /// The message of the app, if nothing lies over the page. A sheet and the page of the remote control have it then.
    pub(super) fn phone_page_message(&self, screen: &Screen, cx: &mut Context<Self>) -> Option<AnyElement> {
        let is_free = !self.phone.has_remote && self.phone_sheet_kind() == 0;
        let message = is_free.then(|| self.phone_message(screen, cx)).flatten();
        message.map(|message| div().pb(self.phone.foot).child(message).into_any_element())
    }

    /// It would cover the field above the keyboard of a phone on its side, so there it waits.
    pub(super) fn phone_message(&self, screen: &Screen, cx: &mut Context<Self>) -> Option<AnyElement> {
        let has_room = screen.keyboard == px(0.) || !screen.is_low();
        let is_shown = has_room && !self.notice.is_empty();
        is_shown.then(|| self.phone_toast(self.notice.clone(), false, screen, cx))
    }

    /// The message of the app, or how far the download is.
    fn phone_toast(&self, text: String, is_download: bool, screen: &Screen, cx: &mut Context<Self>) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let link = match look::now().is_plain() {
            true => rgb(TOAST_BUTTON).into(),
            false => self.phone_look().on(Part::Message, Part::Message).bright(),
        };
        let cancel = is_download.then(|| {
            let cancel = div()
                .id("stop-download")
                .role(Role::Button)
                .aria_label(t!("Cancel download"))
                .flex_none()
                .h(side(48.))
                .px(side(12.))
                .flex()
                .items_center();
            cancel
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(link)
                .cursor_pointer()
                .child(t!("Cancel"))
                .on_click(cx.listener(|app, _, _, _| {
                    if let Some(download) = &app.download {
                        download.cancel();
                    }
                }))
        });
        let toast = div()
            .id("notice")
            .role(Role::Status)
            .aria_label(text.clone())
            .mx(side(12.))
            .mb(side(10.))
            .max_w(side(560.))
            .min_h(side(48.))
            .rounded(side(12.))
            .occlude()
            .bg(rgb(TOAST_GROUND))
            .text_color(rgb(TOAST_INK))
            .map(toast)
            .pl(side(16.))
            .pr(side(if cancel.is_some() { 6. } else { 16. }))
            .flex()
            .items_center()
            .text_size(side(14.))
            .line_height(side(19.))
            .cursor_pointer()
            .child(div().flex_1().min_w_0().py(side(8.)).child(text))
            .children(cancel);
        let toast = toast.when(!is_download, |d| {
            d.on_click(cx.listener(|app, _, _, cx| {
                app.notice.clear();
                cx.notify();
            }))
        });
        toast.into_any_element()
    }

    fn phone_group_bar(&self, screen: &Screen, cx: &mut Context<Self>) -> Option<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let ground = look::raise(GROUP_GROUND);
        let low = look::legible(look::accent_ink(GROUP_INK), ground);
        let group = self.group.as_ref()?;
        let people = group.people(self.settings.active().map_or("", |server| server.user_name.as_str()));
        let second = match (group.joined, people.is_empty()) {
            (false, _) => t!("Connecting...").to_owned(),
            (true, true) => t!("Nobody else is here").into(),
            (true, false) => t!("Together with %{people}", people = people),
        };
        let leave = div()
            .id("leave")
            .role(Role::Button)
            .aria_label(t!("Leave group"))
            .flex_none()
            .h(side(48.))
            .px(side(12.))
            .flex()
            .items_center()
            .text_size(side(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(low)
            .cursor_pointer()
            .child(t!("Leave"))
            .on_click(cx.listener(|app, _, _, cx| {
                cx.stop_propagation();
                app.group = None;
                cx.notify();
            }));
        let names = div()
            .flex_1()
            .min_w_0()
            .child(
                words(side(14.), 1.35)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(group.name.clone()),
            )
            .child(words(side(12.), 1.35).text_color(low).child(second));
        let bar = div()
            .id("group")
            .role(Role::Button)
            .aria_label(format!("SyncPlay, {}", group.name))
            .h(side(GROUP))
            .pl(side(16.))
            .pr(side(6.))
            .flex()
            .items_center()
            .gap(side(12.))
            .occlude()
            .bg(ground)
            .border_t(px(1.))
            .border_color(look::ink(0xffffff).opacity(0.08))
            .text_color(look::legible(look::ink(0xffffff), ground))
            .cursor_pointer()
            .child(Icon::new(IconName::Users).size(side(21.)))
            .child(names)
            .child(leave)
            .on_click(cx.listener(|app, _, _, cx| app.phone_open_groups(cx)));
        Some(bar.into_any_element())
    }

    /// The ground of the small bars, and the words on it.
    pub(super) fn phone_small_bar(&self, look: &Look, part: f32, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let step = if look.is_light() { -0.09 } else { 0.082 };
        let ground = Hsla {
            l: (look.paper.l + step).clamp(0., 1.),
            ..look.paper
        };
        let has_theme = !look::now().is_plain();
        let (ground, ink) = if has_theme {
            (look.paper, look.on(Part::Bar, Part::BarText).ink)
        } else {
            (ground, look.ink)
        };
        let accent = if has_theme {
            Part::SliderFill.at(Place::Home).ground(0x00a4dc)
        } else {
            look.accent
        };
        let fill = div().h_full().w(relative(part)).bg(accent);
        let line = div().relative().h(side(2.)).w_full().bg(ink.opacity(0.35)).child(fill);
        let bar = div().relative().h(side(SONG)).occlude().bg(ground).text_color(ink);
        // It lies on a page that can shine through the ground of a theme.
        Part::BarText.font(bar).children(flat_skin(Part::Bar)).child(line)
    }

    /// The song that plays. A tap opens its page, and a finger that moves it down stops it.
    fn phone_song_bar(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Option<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let on = &look.on(Part::Bar, Part::BarText);
        let video = self.video.as_ref().filter(|video| video.minimized)?;
        let state = video.player.state();
        let now = video.now();
        let part = video.osd_position(&state) / state.duration.unwrap_or_default().max(1.);
        let steps = video.osd_steps(now.as_deref(), &state);
        let [title, artist] = video.small_words();
        let cover = div().flex_none().size(side(40.)).rounded(side(5.)).overflow_hidden();
        let cover = cover.bg(on.ink.opacity(0.1));
        let cover = match video.small_cover() {
            Some(picture) => {
                let picture = img(picture).size_full().rounded(side(5.));
                cover.child(picture.object_fit(ObjectFit::Cover))
            }
            None => cover
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(IconName::Music).size(side(20.))),
        };
        let buttons = steps.into_iter().filter(|key| matches!(*key, "space" | "next"));
        let buttons = buttons.map(|key| {
            let is_paused = state.paused;
            let (name, size) = match key {
                "next" => (t!("Next"), 22.),
                _ if is_paused => (t!("Play"), 24.),
                _ => (t!("Pause"), 24.),
            };
            let icon = filled(step_icon(key, is_paused), "stroke-width=\"2\"");
            let button = self.phone_button(screen, key, icon, size);
            button
                .role(Role::Button)
                .aria_label(name)
                .on_click(cx.listener(move |app, _, window, cx| {
                    cx.stop_propagation();
                    if let Some(video) = &mut app.video {
                        video.key(key, window);
                        cx.notify();
                    }
                }))
        });
        let buttons: Vec<_> = buttons.collect();
        let names = div()
            .flex_1()
            .min_w_0()
            .child(
                words(side(14.), 1.35)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.clone()),
            )
            .child(words(side(12.), 1.35).text_color(on.low()).child(artist));
        let line = div()
            .id("expand")
            .role(Role::Button)
            .aria_label(title)
            .h(side(SONG - 2.))
            .pl(side(12.))
            .flex()
            .items_center()
            .gap(side(10.))
            .cursor_pointer()
            .child(cover)
            .child(names)
            .child(div().flex_none().flex().children(buttons))
            .on_click(cx.listener(|app, _, _, cx| {
                if let Some(video) = &mut app.video {
                    video.minimized = false;
                    cx.notify();
                }
            }));
        let bar = self.phone_small_bar(look, part.clamp(0., 1.) as f32, screen);
        let bar = bar.top(self.phone.song.pulled).child(line);
        Some(bar.child(self.phone_pull(Pulled::Song, cx)).into_any_element())
    }

    /// How many titles are selected, and what else can be done with them.
    pub(super) fn phone_choice_line(&self, screen: &Screen, cx: &mut Context<Self>) -> Line {
        let more = (!self.phone_choice_more().is_empty()).then(|| {
            let more = self.phone_button(screen, "more", Icon::new(IconName::EllipsisVertical), 22.);
            let more = more.role(Role::Button).aria_label(t!("More"));
            more.on_click(cx.listener(|app, _, _, cx| app.phone_open_sheet(Sheet::Chosen, cx)))
                .into_any_element()
        });
        Line {
            lead: Lead::Close,
            buttons: more.into_iter().collect(),
            ..Line::new(t!("%{count} selected", count = self.selected_items.len()))
        }
    }

    /// What can be done with the selected titles, in the bar and behind the dots.
    pub(super) fn phone_choices_of(&self) -> Vec<(&'static str, &'static str, IconName)> {
        let mut choices = vec![
            ("Play", texts!("Play"), IconName::Play),
            (texts!("Add to playlist"), texts!("Playlist"), IconName::ListPlus),
        ];
        let manage = self.manage_actions(&self.selected_items, false);
        let (last, others): (Vec<_>, Vec<_>) = manage.into_iter().partition(|(action, _)| *action == "Delete");
        let name = |action: &'static str| match action {
            "Add to collection" => texts!("Collection"),
            _ => action,
        };
        choices.extend(others.into_iter().map(|(action, icon)| (action, name(action), icon)));
        choices.push(("Download", texts!("Download"), IconName::Download));
        choices.extend(last.into_iter().map(|(action, icon)| (action, action, icon)));
        let Some(first) = self.selected_items.first() else {
            return choices;
        };
        // The account can lack a right, and without the server only a few of them work.
        let offered = choices.iter().map(|(action, _, icon)| (*action, *icon)).collect();
        let offered = self.available(first, offered);
        choices.retain(|(action, ..)| offered.iter().any(|(other, _)| other == action));
        choices
    }

    /// The ones that have no place in the bar.
    fn phone_choice_more(&self) -> Vec<(&'static str, IconName)> {
        if self.selected_items.is_empty() {
            return Vec::new();
        }
        let choices = self.phone_choices_of().into_iter();
        let choices = choices.filter(|(action, ..)| !is_in_choice_bar(action));
        choices.map(|(action, _, icon)| (action, icon)).collect()
    }

    pub(super) fn phone_choice_entries(&self) -> Vec<Entry> {
        let entries = self.phone_choice_more().into_iter().map(|(action, icon)| {
            Entry::new(icon, t(action), move |app: &mut Self, window, cx| {
                app.phone.sheet = None;
                app.media_action(action, app.selected_items.clone(), false, window, cx);
            })
        });
        entries.collect()
    }

    /// What can be done with the selected titles, in the place of the bar at the bottom.
    pub(super) fn phone_choice_bar(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Div {
        let side = |side: f32| screen.dp(side);
        let choices = self.phone_choices_of().into_iter();
        let choices = choices.filter(|(action, ..)| is_in_choice_bar(action));
        let choices = choices.map(|(action, name, icon)| {
            div()
                .id(action)
                .role(Role::Button)
                .aria_label(t(name))
                .relative()
                .flex_1()
                .min_w_0()
                .h(side(BAR))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(side(4.))
                .cursor_pointer()
                .child(Icon::new(icon).size(side(22.)))
                .child(
                    words(side(11.), 1.35)
                        .max_w_full()
                        .font_weight(FontWeight::MEDIUM)
                        .child(t(name)),
                )
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.media_action(action, app.selected_items.clone(), false, window, cx);
                }))
        });
        let left = if screen.has_rail() { screen.rail() } else { px(0.) };
        let top = screen.size.height - screen.bar();
        div()
            .when(!screen.has_rail(), |d| d.pb(screen.safe.bottom))
            .relative()
            .occlude()
            .child(self.phone_floor(point(left, top), Part::Header, look, screen))
            .text_color(look.on(Part::Header, Part::HeaderTitle).ink)
            .flex()
            .children(choices)
    }
}

/// The look of a message with a theme, on the page that can shine through it.
fn toast(el: Stateful<Div>) -> Stateful<Div> {
    if look::now().is_plain() {
        return el;
    }
    let spot = Part::Message.at(Place::Home);
    // Some themes give it the color of the page.
    let page = look::page(0x101010);
    let ink = look::legible(spot.ink(0xf6f6f6), spot.over(page));
    let el = el.relative().bg(page).shadow_lg();
    let mut el = spot.font(spot.round(el)).text_color(ink);
    let corners = el.style().corner_radii.clone();
    el.children(skin_as(spot, |mut skin| {
        skin.style().corner_radii = corners;
        skin
    }))
}

/// Whether the bar at the bottom has room for it.
fn is_in_choice_bar(action: &str) -> bool {
    matches!(
        action,
        "Play" | "Add to playlist" | "Add to collection" | "Download" | "Delete"
    )
}

/// What a finger can pull down.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Pulled {
    Sheet,
    Song,
    /// The list over the page of a song.
    List,
}

impl Desktop {
    fn phone_drawer(&mut self, what: Pulled) -> &mut Drawer {
        match what {
            Pulled::Sheet => &mut self.phone.drawer,
            Pulled::Song => &mut self.phone.song,
            Pulled::List => match &mut self.video {
                Some(video) => &mut video.phone.drawer,
                None => &mut self.phone.drawer,
            },
        }
    }

    /// The list in a sheet.
    fn phone_list_of(&self, what: Pulled) -> ScrollHandle {
        let video = self.video.as_ref().filter(|_| what == Pulled::List);
        video.map_or(&self.phone.list, |video| video.phone_list()).clone()
    }

    fn phone_let_down(&mut self, what: Pulled, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Pulled::List => self.phone_close(cx),
            _ => self.phone_dismiss(window, cx),
        }
    }

    /// Takes the fingers on a sheet or on the bar of the song. A list that scrolls keeps its fingers.
    pub(super) fn phone_pull(&self, what: Pulled, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox: Hitbox, window, _| {
                let (other, sheet) = (app.clone(), hitbox.clone());
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    let is_start = event.phase == TouchPhase::Started;
                    if !phase.bubble() || (is_start && !hitbox.is_hovered_at(event.position, window)) {
                        return;
                    }
                    let is_taken = app.update(cx, |app, cx| app.phone_drag(what, event, window, cx));
                    if is_taken.unwrap_or(false) {
                        cx.stop_propagation();
                        if is_start {
                            window.prevent_default();
                        }
                    }
                });
                if what == Pulled::Song {
                    return;
                }
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    // A list that lies over the sheet scrolls by itself.
                    let is_start = event.touch_phase == TouchPhase::Started;
                    if !phase.capture() || (is_start && !sheet.is_hovered_at(event.position, window)) {
                        return;
                    }
                    let screen = Screen::of(window);
                    let is_taken = other.update(cx, |app, cx| {
                        let list = app.phone_list_of(what);
                        let [is_taken, closes] = app.phone_drawer(what).scroll(event, &list, &screen);
                        if closes {
                            app.phone_let_down(what, window, cx);
                        }
                        if is_taken {
                            cx.notify();
                        }
                        is_taken
                    });
                    if is_taken.unwrap_or(false) {
                        cx.stop_propagation();
                        if event.touch_phase == TouchPhase::Ended {
                            window.stop_touch_momentum();
                        }
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    /// Follows a finger. True if gpui makes no click and no scroll of it.
    fn phone_drag(
        &mut self,
        what: Pulled,
        event: &TouchDragEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let screen = Screen::of(window);
        let at = event.position;
        if event.phase == TouchPhase::Started {
            let list = self.phone_list_of(what);
            // gpui offers a long press only for a finger that nobody has taken, and a text field needs it.
            let is_free = list.max_offset().y > px(0.) || self.phone_has_field();
            if what != Pulled::Song && is_free && list.bounds().contains(&at) {
                return false;
            }
            self.phone_drawer(what).finger = Some(Finger::new(at, false));
            return true;
        }
        let drawer = self.phone_drawer(what);
        let Some(mut finger) = drawer.finger.take() else {
            return false;
        };
        let up = finger.follow(at, &screen);
        drawer.pulled = (drawer.pulled - up).max(px(0.));
        cx.notify();
        if event.phase == TouchPhase::Moved {
            drawer.finger = Some(finger);
            return true;
        }
        let is_done = event.phase == TouchPhase::Ended;
        let closes = match what {
            Pulled::Sheet | Pulled::List => drawer.let_go(&screen),
            Pulled::Song => std::mem::take(&mut drawer.pulled) > screen.dp(STOPS),
        };
        if is_done && finger.is_tap() {
            Self::click_at(at, window, cx);
        } else if is_done && closes {
            match what {
                Pulled::Sheet | Pulled::List => self.phone_let_down(what, window, cx),
                Pulled::Song => {
                    if let Some(video) = &mut self.video {
                        video.key("stop", window);
                    }
                }
            }
        }
        true
    }

    /// Closes the sheet, whatever it is.
    pub(super) fn phone_dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.phone.sheet = None;
        if self.plugins.has_dialog() {
            self.plugins.close_dialog(None);
        } else {
            self.media_dialog = None;
        }
        // The keyboard belongs to a field of the sheet.
        self.focus.focus(window, cx);
        cx.notify();
    }
}

impl Video {
    /// The name of what plays in the small bar, and who made it.
    fn small_words(&self) -> [SharedString; 2] {
        let track = self.track.as_ref();
        let artists = track.map(|track| track.artists.join(", ")).unwrap_or_default();
        [self.title.clone().into(), artists.into()]
    }

    fn small_cover(&self) -> Option<std::sync::Arc<Image>> {
        self.track_info.cover.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::{TOAST_GROUND, TOAST_INK, is_in_choice_bar, toast};
    use crate::{look, phone::parts::with_theme};
    use gpui_kit::{Hsla, InteractiveElement, Styled, div, rgb};

    #[test]
    fn a_message_can_be_read_whatever_a_theme_says() {
        let colors = || {
            let message = div().id("notice").bg(rgb(TOAST_GROUND)).text_color(rgb(TOAST_INK));
            let mut message = toast(message);
            let style = message.style();
            let ground = style
                .background
                .as_ref()
                .unwrap()
                .color()
                .and_then(|color| color.as_solid());
            (style.text.color.unwrap(), ground.unwrap())
        };
        let own: (Hsla, Hsla) = (rgb(TOAST_INK).into(), rgb(TOAST_GROUND).into());
        assert_eq!(colors(), own);
        for css in [
            // Nothing about the page or about messages.
            ".sectionTitle { color: #ff0000 }",
            ".toast { background: #ffffff }",
            ".toast { color: #101010 }",
            "html, body { background: #eff1f5; color: #4c4f69 }",
        ] {
            with_theme(css, || {
                let (ink, page) = colors();
                let ground = look::Part::Message.at(look::Place::Home).over(page);
                assert!(look::contrast(ink, ground) >= 4.49, "{css}: {ink:?} on {ground:?}");
            });
        }
    }

    #[test]
    fn the_bar_of_a_selection_has_five_buttons() {
        let all = [
            "Play",
            "Add to playlist",
            "Add to collection",
            "Download",
            "Delete",
            "Refresh metadata",
            "Remove from collection",
        ];
        assert_eq!(all.into_iter().filter(|action| is_in_choice_bar(action)).count(), 5);
    }
}
