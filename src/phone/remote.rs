//! What another device plays: the small bar above the places, and the page with everything that can be done there.

use super::{
    Screen,
    parts::{Kind, Look, words},
    player::filled,
};
use crate::{
    Desktop,
    look::{self, Part},
    player::{jump_icon, step_icon, timestamp},
    remote,
    tv::{self, Shape},
};
use gpui_kit::{
    assets::IconName,
    component::{Icon, slider::Slider},
    prelude::*,
    *,
};
use jfc_text::t;

/// The buttons in the middle, by the keys of the player, each with its size in dp.
const BUTTONS: [(&str, f32); 5] = [
    ("previous", 48.),
    ("left", 56.),
    ("space", 72.),
    ("right", 56.),
    ("next", 48.),
];

/// The line at the top, and the space below the page with the line of the system, in dp.
const AROUND: f32 = 48. + 36.;
/// What a title with two lines and the line below it need, with the gap to the picture.
const TITLE: f32 = 91.;
/// The margins of the page and the space between its two parts.
const MARGINS: f32 = 72.;
/// The space between two buttons.
const GAP: f32 = 12.;

/// How wide the buttons are together.
fn buttons() -> f32 {
    BUTTONS.iter().map(|(_, wide)| wide + GAP).sum::<f32>() - GAP
}

/// Where the parts of the page are, in dp. On a screen that is not high the picture and the title stand at the left.
struct Places {
    is_beside: bool,
    /// How wide the picture is.
    picture: f32,
}

fn places(screen: &Screen) -> Places {
    let [width, height] = [screen.size.width, screen.size.height].map(|side| side / screen.dp(1.));
    let is_beside = width > height;
    let picture = if is_beside {
        let limits = [(height - AROUND - TITLE) * 16. / 9., width - MARGINS - buttons()];
        limits.into_iter().fold(width * 0.4, f32::min)
    } else {
        (width - 48.).min(560.)
    };
    Places { is_beside, picture }
}

impl Desktop {
    /// The small bar. A tap opens the page.
    pub(super) fn phone_device_bar(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Option<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let target = self.target.as_ref()?;
        let button = |id: &'static str, name: &'static str, icon: Icon, size: f32| {
            let button = self.phone_button(screen, id, icon, size);
            button.role(Role::Button).aria_label(name)
        };
        let place = t!("On %{device}", device = target.name);
        let (title, part) = match &target.item {
            Some(item) => {
                let total = item.duration().unwrap_or_default().max(1.);
                (tv::caption(item, None, false)[0].clone(), target.position / total)
            }
            None => (t!("Nothing plays").to_owned(), 0.),
        };
        let picture = target.item.as_ref().map(|item| {
            let picture = self.phone_picture(item, size(side(64.), side(36.)), side(5.));
            picture.into_any_element()
        });
        let picture = picture.unwrap_or_else(|| {
            let sign = div().flex_none().w(side(40.)).flex().justify_center();
            sign.child(Icon::new(IconName::Cast).size(side(22.))).into_any_element()
        });
        let is_paused = target.state["IsPaused"] == true;
        let pause = target.item.as_ref().map(|_| {
            let icon = filled(step_icon("space", is_paused), "stroke-width=\"2\"");
            let pause = button(
                "target-pause",
                if is_paused { t!("Play") } else { t!("Pause") },
                icon,
                24.,
            );
            pause.on_click(cx.listener(|app, _, _, cx| {
                cx.stop_propagation();
                app.phone_command("Playing/PlayPause");
            }))
        });
        let open = button("target-open", t!("Remote control"), Icon::new(IconName::ChevronUp), 22.);
        let names = div()
            .flex_1()
            .min_w_0()
            .child(
                words(side(14.), 1.35)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.clone()),
            )
            .child(
                words(side(12.), 1.35)
                    .text_color(look.on(Part::Bar, Part::BarText).bright())
                    .child(place.clone()),
            );
        let line = div()
            .id("target")
            .role(Role::Button)
            .aria_label(format!("{title}, {place}"))
            .h(side(56.))
            .pl(side(12.))
            .flex()
            .items_center()
            .gap(side(10.))
            .cursor_pointer()
            .child(picture)
            .child(names)
            .child(div().flex_none().flex().children(pause).child(open))
            .on_click(cx.listener(|app, _, _, cx| {
                app.phone.has_remote = true;
                cx.notify();
            }));
        let bar = self.phone_small_bar(look, part.clamp(0., 1.) as f32, screen);
        // A little of the accent tells it from the bar of a song.
        let tint = div().absolute().inset_0().bg(look.accent.opacity(0.12));
        Some(bar.child(tint).child(line).into_any_element())
    }

    /// Tells the other device what to do.
    fn phone_command(&self, command: &'static str) {
        if let Some(target) = &self.target {
            target.send(command);
        }
    }

    /// Moves in what the other device plays, like the arrows of the player.
    fn phone_seek_there(&mut self, is_back: bool, cx: &mut Context<Self>) {
        let playback = &self.settings.playback;
        let way = if is_back {
            -playback.seek_back
        } else {
            playback.seek_forward
        };
        if let Some(target) = &mut self.target {
            target.run(remote::Order::Move(way));
            cx.notify();
        }
    }

    /// The page with everything that can be done on the other device.
    pub(super) fn phone_remote(
        &self,
        message: Option<AnyElement>,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let target = self.target.as_ref()?;
        let look = &self.phone_look();
        let Places { is_beside, picture } = places(screen);
        let button = |id: &'static str, name: &'static str, icon: Icon, size: f32| {
            let button = self.phone_button(screen, id, icon, size);
            button.role(Role::Button).aria_label(name)
        };
        let close = button("remote-close", t!("Back"), Icon::new(IconName::ChevronDown), 24.);
        let close = close.on_click(cx.listener(|app, _, _, cx| {
            app.phone.has_remote = false;
            cx.notify();
        }));
        let cast = button("remote-devices", t!("Play on"), Icon::new(IconName::Cast), 22.);
        let cast = cast
            .text_color(look.bright())
            .on_click(cx.listener(|app, _, _, cx| app.phone_open_devices(cx)));
        let names = div()
            .flex_1()
            .min_w_0()
            .text_center()
            .child(words(side(12.), 1.35).text_color(look.low()).child(t!("Plays on")))
            .child(
                words(side(15.), 1.35)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(target.name.clone()),
            );
        let ground = (!look::now().is_plain()).then(|| self.phone_ground(Point::default(), screen));
        let top = div()
            .relative()
            .flex_none()
            .h(side(48.))
            .px(side(4.))
            .flex()
            .items_center();
        let top = top.child(close).child(names).child(cast);
        let page = div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(look.paper)
            .text_color(look.ink)
            .children(ground)
            .pt(screen.safe.top)
            .pb(screen.safe.bottom)
            .pl(screen.safe.left)
            .pr(screen.safe.right)
            .flex()
            .flex_col()
            .child(top);
        let Some(item) = &target.item else {
            let note = div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(look.low());
            let page = page.child(note.child(t!("Nothing plays there")));
            return Some(page.children(message).into_any_element());
        };
        let [title, second] = tv::caption(item, None, false);
        let area = [side(picture), side(Shape::Wide.height(picture))];
        let image = self.phone_art(item, Shape::Wide, area[0], 0., window);
        let art = self.phone_frame_of(image, tv::icon(item), area, look, screen);
        let title = div()
            .child(
                div()
                    .text_size(side(22.))
                    .line_height(side(29.))
                    .font_weight(FontWeight::BOLD)
                    .line_clamp(2)
                    .child(title),
            )
            .child(look.weaken(words(side(14.), 1.35), 0.72).mt(side(2.)).child(second));
        let total = item.duration().unwrap_or_default();
        let times = [
            timestamp(target.position),
            format!("-{}", timestamp((total - target.position).max(0.))),
        ];
        let accent = if look::now().is_plain() {
            look.accent
        } else {
            look.bright()
        };
        let seek = Slider::new(&target.seek)
            .disabled(target.state["CanSeek"] != true)
            .bg(accent)
            .text_color(accent)
            .accessibility_label(t!("Position"));
        let times = div()
            .flex()
            .justify_between()
            .text_size(side(12.))
            .text_color(look.low())
            .children(times);
        let volume = self.phone_volume_there(target.state["IsMuted"] == true, look, screen, cx);
        let square = filled(IconName::Square, "stroke-width=\"2\"").size(side(17.));
        let name = t!("Stop on %{device}", device = target.name);
        let stop = self.phone_wide_button(screen, "remote-stop", name, Some(square), Kind::Plain);
        let stop = stop
            .when(look::now().is_plain(), |d| d.bg(look.ink.opacity(0.12)))
            .on_click(cx.listener(|app, _, _, _| app.phone_command("Playing/Stop")));
        let controls = div()
            .flex()
            .flex_col()
            .child(seek)
            .child(times.mt(side(6.)))
            .child(self.phone_buttons_there(target.state["IsPaused"] == true, look, screen, cx))
            .child(volume.mt(side(if is_beside { 12. } else { 38. })))
            .child(div().mt(side(if is_beside { 16. } else { 48. })).child(stop.w_full()));
        let body = div()
            .id("remote")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(side(24.))
            .pb(side(16.));
        let column = div().w(side(picture)).child(art);
        let body = if is_beside {
            // They stand in the middle, and if they are higher than the page it scrolls from their start.
            body.flex()
                .gap(side(24.))
                .child(column.flex_none().my_auto().child(title.mt(side(12.))))
                .child(controls.flex_1().min_w_0().my_auto())
        } else {
            let column = column.mx_auto().pt(side(30.)).child(title.mt(side(20.)));
            body.child(column.child(controls.mt(side(34.))))
        };
        Some(page.child(body).children(message).into_any_element())
    }

    /// The same buttons in the same order as over a video.
    fn phone_buttons_there(&self, is_paused: bool, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Div {
        let side = |side: f32| screen.dp(side);
        let playback = &self.settings.playback;
        let buttons = BUTTONS.map(|(key, wide)| {
            let icon = step_icon(key, is_paused);
            let (name, icon) = match key {
                "left" => (
                    t!("Back"),
                    jump_icon(icon, playback.seek_back, side(40.) / screen.rem).into_any_element(),
                ),
                "right" => {
                    let icon = jump_icon(icon, playback.seek_forward, side(40.) / screen.rem);
                    (t!("Forward"), icon.into_any_element())
                }
                "space" => {
                    let icon = filled(icon, "stroke-width=\"1\"").size(side(32.));
                    (
                        if is_paused { t!("Play") } else { t!("Pause") },
                        icon.into_any_element(),
                    )
                }
                _ => {
                    let icon = filled(icon, "stroke-width=\"2\"").size(side(26.));
                    (
                        if key == "next" { t!("Next") } else { t!("Previous") },
                        icon.into_any_element(),
                    )
                }
            };
            let button = div()
                .id(key)
                .role(Role::Button)
                .aria_label(name)
                .flex_none()
                .size(side(wide))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(icon);
            let [ground, sign] = if look::now().is_plain() {
                [look.ink, look.paper]
            } else {
                look.chosen()
            };
            let button = button.when(key == "space", |d| d.bg(ground).text_color(sign));
            button.on_click(cx.listener(move |app, _, _, cx| match key {
                "previous" => app.phone_command("Playing/PreviousTrack"),
                "next" => app.phone_command("Playing/NextTrack"),
                "space" => app.phone_command("Playing/PlayPause"),
                _ => app.phone_seek_there(key == "left", cx),
            }))
        });
        div()
            .mt(side(24.))
            .flex()
            .items_center()
            .justify_center()
            .gap(side(GAP))
            .children(buttons)
    }

    /// The volume belongs to the other device, so the keys of this one do not change it.
    fn phone_volume_there(&self, is_muted: bool, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Div {
        let side = |side: f32| screen.dp(side);
        let slider = self.target.as_ref().map(|target| {
            let slider = Slider::new(&target.volume).bg(look.ink).text_color(look.ink);
            let slider = slider.accessibility_label(t!("Volume"));
            div().flex_1().min_w_0().child(slider)
        });
        let icon = if is_muted { IconName::VolumeX } else { IconName::Volume1 };
        let mute = self.phone_button(screen, "target-mute", Icon::new(icon), 22.);
        let mute = mute
            .role(Role::Button)
            .aria_label(if is_muted { t!("Unmute") } else { t!("Mute") })
            .ml(side(-13.))
            .on_click(cx.listener(|app, _, _, _| app.phone_command("Command/ToggleMute")));
        div().flex().items_center().child(mute).children(slider).child(
            div()
                .flex_none()
                .ml(side(12.))
                .child(Icon::new(IconName::Volume2).size(side(22.))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{AROUND, BUTTONS, MARGINS, Screen, Shape, TITLE, buttons, places};
    use gpui_kit::{Edges, px, size};

    #[test]
    fn the_page_fits_on_every_screen() {
        for (width, height) in [
            (320., 640.),
            (360., 780.),
            (640., 360.),
            (780., 360.),
            (1000., 360.),
            (800., 1280.),
            (1280., 800.),
        ] {
            let screen = Screen::new(size(px(width), px(height)), Edges::default(), px(16.));
            let places = places(&screen);
            assert_eq!(places.is_beside, width > height);
            assert!(places.picture <= width - 48., "{width}");
            let above = Shape::Wide.height(places.picture) + TITLE;
            assert!(!places.is_beside || above <= height - AROUND + 0.1, "{width}");
            // Upright they reach into the margin of the narrowest phones.
            let room = if places.is_beside {
                width - MARGINS - places.picture
            } else {
                width.max(328.)
            };
            assert!(buttons() <= room + 0.1, "{width}");
            assert!(BUTTONS.iter().all(|(_, wide)| *wide >= 48.));
        }
    }
}
