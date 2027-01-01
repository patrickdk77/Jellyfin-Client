use super::{player::LET_GO, *};
use gpui_kit::component::{WindowExt, input::AnyInputState};
use std::collections::BTreeMap;

pub(super) const ACTIONS: [(&str, &[&str]); 15] = [
    (texts!("Select"), &["gamepad a"]),
    (texts!("Back"), &["gamepad b"]),
    (
        texts!("Play or pause"),
        &["gamepad x", "media play pause", "media play", "media pause", "headset"],
    ),
    (texts!("Stop"), &["media stop"]),
    (texts!("Rewind"), &["gamepad l1", "media rewind"]),
    (texts!("Fast forward"), &["gamepad r1", "media fast forward"]),
    (texts!("Previous"), &["gamepad l2", "media previous"]),
    (texts!("Next"), &["gamepad r2", "media next"]),
    (texts!("Subtitles"), &["gamepad left stick", "captions"]),
    (texts!("Audio track"), &["gamepad right stick", "media audio track"]),
    (texts!("Playback info"), &["info"]),
    (texts!("Home"), &["gamepad select"]),
    (texts!("Search"), &["gamepad y", "search"]),
    (texts!("Settings"), &["gamepad start", "menu"]),
    (texts!("Favorites"), &[]),
];

/// What the keyboard on the screen is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Typing {
    pub(super) is_address: bool,
    /// No keyboard may show or learn it.
    pub(super) is_secret: bool,
    /// What the button that goes on does. In a field with several lines it starts a new one.
    pub(super) action: TextInputAction,
}

/// The desktop has the keyboard for the rest.
pub(super) const KEYS: &str = if cfg!(mobile) {
    texts!("Keys")
} else {
    texts!("Gamepad")
};

fn action(keys: &BTreeMap<String, String>, key: &str) -> Option<&'static str> {
    ACTIONS
        .iter()
        .find(|(name, defaults)| match keys.get(key) {
            Some(bound) => bound == name,
            None => defaults.contains(&key),
        })
        .map(|(name, _)| *name)
}

fn bound(keys: &BTreeMap<String, String>, name: &str) -> Vec<String> {
    ACTIONS
        .iter()
        .flat_map(|(_, defaults)| defaults.iter().copied())
        .chain(keys.keys().map(String::as_str))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .filter(|key| action(keys, key) == Some(name))
        .map(str::to_owned)
        .collect()
}

/// The keys of an action, as the settings show them.
pub(super) fn shown(keys: &BTreeMap<String, String>, name: &str) -> String {
    let mut keys = bound(keys, name);
    keys.retain(|key| cfg!(mobile) || key.starts_with("gamepad"));
    if keys.is_empty() {
        t!("None").into()
    } else {
        keys.join(", ")
    }
}

pub(super) fn stops(mut targets: Vec<ClickTarget>, viewport: Size<Pixels>) -> Vec<ClickTarget> {
    targets.retain(|t| t.bounds.size.width < viewport.width * 0.9 || t.bounds.size.height < viewport.height * 0.5);
    let cards: Vec<_> = targets
        .iter()
        .map(|t| t.bounds)
        .filter(|b| b.size.width < b.size.height * 4.)
        .collect();
    targets.retain(|t| {
        !cards
            .iter()
            .any(|card| *card != t.bounds && card.contains(&t.bounds.origin) && card.contains(&t.bounds.bottom_right()))
    });
    targets
}

fn next(stops: &[ClickTarget], current: &ClickTarget, key: &str) -> Option<ClickTarget> {
    let from = current.bounds;
    let gap = |low: Pixels, high: Pixels, other_low: Pixels, other_high: Pixels| {
        f32::from((other_low - high).max(low - other_high)).max(0.)
    };
    let overlap = |a: Bounds<Pixels>, b: Bounds<Pixels>| a.bottom().min(b.bottom()) - a.top().max(b.top()) > px(1.);
    let page = |t: &ClickTarget| {
        std::iter::successors(t.scroller.as_ref(), |s| s.parent.as_ref())
            .last()
            .map(std::rc::Rc::as_ptr)
    };
    let sign = if matches!(key, "up" | "left") { -1. } else { 1. };
    if matches!(key, "left" | "right") {
        return stops
            .iter()
            .filter(|t| {
                let to = t.bounds;
                to != from
                    && f32::from(to.center().x - from.center().x) * sign > 1.
                    && overlap(from, to)
                    // Buttons in a row may touch each other.
                    && ((to.left() - from.right()).max(from.left() - to.right()) > px(-1.)
                        || from.contains(&to.center())
                        || to.contains(&from.center()))
            })
            .min_by(|a, b| {
                let far = |t: &ClickTarget| {
                    let away = t.bounds.center() - from.center();
                    gap(from.left(), from.right(), t.bounds.left(), t.bounds.right()) + f32::from(away.y).abs() * 0.1
                };
                far(a).total_cmp(&far(b))
            })
            .cloned();
    }
    let along = |t: &ClickTarget| gap(from.top(), from.bottom(), t.bounds.top(), t.bounds.bottom());
    let ahead: Vec<_> = stops
        .iter()
        .filter(|t| f32::from(t.bounds.center().y - from.center().y) * sign > 1. && !overlap(from, t.bounds))
        .collect();
    let same: Vec<_> = ahead
        .iter()
        .copied()
        .filter(|t| page(current).is_some() && page(t) == page(current))
        .collect();
    let ahead = if same.is_empty() {
        ahead
            .into_iter()
            .filter(|t| page(current).is_none() || page(t).is_none())
            .collect()
    } else {
        same
    };
    let row = ahead.iter().min_by(|a, b| along(a).total_cmp(&along(b)))?.bounds;
    ahead
        .into_iter()
        .filter(|t| overlap(row, t.bounds))
        .min_by(|a, b| {
            let aside = |t: &ClickTarget| {
                gap(from.left(), from.right(), t.bounds.left(), t.bounds.right()) * 3.
                    + f32::from(t.bounds.center().x - from.center().x).abs() * 0.1
            };
            aside(a).total_cmp(&aside(b))
        })
        .cloned()
}

fn reveal(target: &ClickTarget, window: &mut Window) -> Point<Pixels> {
    let mut bounds = target.bounds;
    let mut visible = target.bounds;
    let mut parent = target.scroller.as_deref();
    while let Some(scroller) = parent {
        let view = scroller.bounds;
        let need = |low: Pixels, high: Pixels, view_low: Pixels, view_high: Pixels, margin: f32| {
            let margin = ((view_high - view_low) * margin).min((view_high - view_low - high + low).max(px(0.)) / 2.);
            (view_low + margin - low).max(px(0.)) + (view_high - margin - high).min(px(0.))
        };
        let mut offset = scroller.offset.borrow_mut();
        let moved = point(
            (offset.x + need(bounds.left(), bounds.right(), view.left(), view.right(), 0.04))
                .clamp(-scroller.max.x, px(0.)),
            (offset.y + need(bounds.top(), bounds.bottom(), view.top(), view.bottom(), 0.2))
                .clamp(-scroller.max.y, px(0.)),
        );
        let shift = moved - *offset;
        if shift != Point::default() {
            *offset = moved;
            window.refresh();
        }
        bounds.origin += shift;
        visible.origin += shift;
        visible = visible.intersect(&view);
        parent = scroller.parent.as_deref();
    }
    if visible.is_empty() {
        bounds.center()
    } else {
        visible.center()
    }
}

impl Desktop {
    pub(super) fn current(&self, window: &Window) -> Option<ClickTarget> {
        let area = |t: &ClickTarget| f32::from(t.visible.size.width) * f32::from(t.visible.size.height);
        stops(
            window.click_targets(Some(window.mouse_position())),
            window.viewport_size(),
        )
        .into_iter()
        .filter(|t| !t.visible.is_empty())
        .min_by(|a, b| area(a).total_cmp(&area(b)))
    }

    /// What the keyboard has to know about the field that the user types into.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(super) fn typing(&self, window: &mut Window, cx: &mut App) -> Option<Typing> {
        let AnyInputState::Input(field) = window.focused_input(cx)? else {
            return Some(Typing {
                is_address: false,
                is_secret: false,
                action: TextInputAction::Enter,
            });
        };
        let state = field.read(cx);
        // A password stays one when the user has made it readable. A PIN becomes the new password.
        let is_password = field == self.password || self.phone.secret.get() == Some(field.entity_id());
        Some(Typing {
            is_address: field == self.address,
            is_secret: is_password || state.presentation().is_masked(),
            action: if is_tv() {
                TextInputAction::Go
            } else {
                state.text_input_configuration().input_action
            },
        })
    }

    /// Closes an open menu before its card is somewhere else. Then nothing would draw the menu, but it would stay open.
    pub(super) fn close_menu(window: &mut Window, cx: &mut App) {
        if window.context_stack().iter().any(|c| c.contains("PopupMenu")) {
            window.defer(cx, |window, cx| {
                window.dispatch_keystroke(
                    Keystroke {
                        key: "escape".into(),
                        ..Default::default()
                    },
                    cx,
                );
            });
        }
    }

    pub(super) fn steering(&self) -> bool {
        self.steer
            && !self.tv_owns_keys()
            && self.video.as_ref().is_none_or(|v| v.minimized || v.controls_visible)
            && self.photos.as_ref().is_none_or(|p| p.controls)
            && self.reader.as_ref().is_none_or(|r| r.controls)
    }

    /// With a remote something is always selected, also on a page that just opened.
    pub(super) fn aim(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_busy = (self.loading && self.tv_form().is_none())
            || self.waits_for_title()
            || (self.watching() && self.media_dialog.is_none())
            || self.photo_has_keys()
            || self.reader.is_some()
            || self.screensaver_view(window).is_some()
            || window.has_focused_input(cx)
            || window.context_stack().iter().any(|c| c.contains("PopupMenu"));
        if is_busy || !(self.steer || is_tv()) || !self.tv_aims_at_old(window, cx) {
            return;
        }
        if let Some(position) = self.aim_at.take() {
            return self.point_at(position, window, cx);
        }
        if self.current(window).is_some() {
            if !std::mem::replace(&mut self.steer, true) {
                cx.notify();
            }
            return;
        }
        let stops = stops(window.click_targets(None), window.viewport_size());
        let on_page = |t: &ClickTarget| self.client.is_none() || t.scroller.is_some() || self.tv_form().is_some();
        if stops.iter().any(|t| on_page(t) && !t.visible.is_empty()) {
            self.step("down", window, cx);
        }
    }

    /// Whether something in this direction can be selected.
    pub(super) fn has_next(&self, key: &str, window: &Window) -> bool {
        let stops = stops(window.click_targets(None), window.viewport_size());
        self.current(window)
            .is_some_and(|current| next(&stops, &current, key).is_some())
    }

    pub(super) fn step(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.aim_at = None;
        let view = window.viewport_size();
        let mut stops = stops(window.click_targets(None), view);
        let in_menu = self.watching() && self.video.as_ref().is_some_and(|v| v.menu.is_some());
        // Some buttons of a list on a phone do not scroll with its lines.
        let is_menu = |t: &ClickTarget| t.scroller.is_some() || self.phone_has_in_list(t);
        if in_menu {
            stops.retain(is_menu);
        }
        let current = self
            .current(window)
            .filter(|t| self.steering() && (!in_menu || is_menu(t)));
        let target = match current {
            Some(current) => next(&stops, &current, key),
            None => {
                let from = if self.photos.is_some() || self.reader.is_some() {
                    point(view.width / 2., px(0.))
                } else if self.watching() && self.media_dialog.is_none() {
                    point(view.width / 2., view.height * 0.9)
                } else {
                    window.mouse_position()
                };
                let far = |t: &ClickTarget| {
                    let away = t.visible.center() - from;
                    (t.scroller.is_none(), f32::from(away.x).hypot(f32::from(away.y)))
                };
                stops.into_iter().filter(|t| !t.visible.is_empty()).min_by(|a, b| {
                    let (a, b) = (far(a), far(b));
                    a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
                })
            }
        };
        self.steer = true;
        if let Some(target) = target {
            let position = reveal(&target, window);
            self.point_at(position, window, cx);
        }
        cx.notify();
    }

    pub(super) fn point_at(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.aimed = position;
        window.defer(cx, move |window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    ..Default::default()
                }),
                cx,
            );
        });
        cx.notify();
    }

    pub(super) fn click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.current(window) else { return };
        let area = target.visible;
        let inner = window.click_targets(None);
        let position = [(0.5, 0.5), (0.5, 0.2), (0.2, 0.2), (0.2, 0.5), (0.5, 0.8)]
            .map(|(x, y)| area.origin + point(area.size.width * x, area.size.height * y))
            .into_iter()
            .find(|at| {
                !inner.iter().any(|t| {
                    t.bounds != target.bounds
                        && t.visible.contains(at)
                        && target.bounds.contains(&t.bounds.origin)
                        && target.bounds.contains(&t.bounds.bottom_right())
                })
            })
            .unwrap_or(area.center());
        Self::click_at(position, window, cx);
    }

    /// Does what a click of a mouse does there.
    pub(super) fn click_at(position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        window.defer(cx, move |window, cx| {
            let (button, modifiers, click_count) = (MouseButton::Left, Modifiers::default(), 1);
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                }),
                cx,
            );
        });
    }

    /// `is_key` is false for a button that the system does not send as a key.
    pub(super) fn press(&mut self, pressed: &str, is_key: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = self.binding {
            cx.stop_propagation();
            cx.notify();
            // The second press of the button that has chosen the line is not meant for it.
            if self.tv_has_just_bound() {
                return;
            }
            if pressed == "escape" {
                self.binding = None;
            } else if pressed.len() > 1 && !matches!(pressed, "up" | "down" | "left" | "right" | "enter" | "backspace")
            {
                self.binding = None;
                self.store.update(|s| {
                    let to = if action(&s.ui.keys, pressed) == Some(name) {
                        ""
                    } else {
                        name
                    };
                    s.ui.keys.insert(pressed.to_owned(), to.to_owned());
                });
            }
            return;
        }
        let named = action(&self.store.get().ui.keys, pressed);
        let key = match named {
            Some("Select") => "enter",
            Some("Back") => "escape",
            Some(name) => {
                cx.stop_propagation();
                self.run(name, pressed, is_key, window, cx);
                cx.notify();
                return;
            }
            None => pressed,
        };
        let forward = |window: &mut Window, cx: &mut Context<Self>| {
            if named.is_some() || !is_key {
                cx.stop_propagation();
                let keystroke = Keystroke {
                    key: key.to_owned(),
                    ..Default::default()
                };
                window.defer(cx, move |window, cx| {
                    window.dispatch_keystroke(keystroke, cx);
                });
            }
        };
        if window.context_stack().iter().any(|c| c.contains("PopupMenu")) {
            return forward(window, cx);
        }
        if let Some(input) = window.focused_input(cx) {
            match key {
                "up" | "down" => self.focus.focus(window, cx),
                "escape" => {
                    cx.stop_propagation();
                    return self.focus.focus(window, cx);
                }
                "enter" if is_tv() && self.tv_typed(window, cx) => {
                    cx.stop_propagation();
                    return cx.notify();
                }
                // The field gets the key first. The keyboard would cover what the key has started.
                "enter" if cfg!(mobile) && matches!(input, AnyInputState::Input(_)) => {
                    forward(window, cx);
                    let (field, page) = (window.focused(cx), self.focus.clone());
                    window.defer(cx, move |window, cx| {
                        if window.focused(cx) == field {
                            page.focus(window, cx);
                        }
                    });
                    return;
                }
                _ => return forward(window, cx),
            }
        }
        let leaves = |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            app.close_dialog() || app.stop_sign_in(cx) || app.phone_leaves_sign_in(window, cx) || app.phone_back(cx)
        };
        if key == "escape" && leaves(self, window, cx) {
            cx.stop_propagation();
            return cx.notify();
        }
        // A gamepad on the desktop does not say when a button is let go, and does not send this one again either.
        if is_key
            && key == "enter"
            && self.watching()
            && let Some(video) = &mut self.video
            && !video.is_new_press(pressed, LET_GO)
        {
            cx.stop_propagation();
            return;
        }
        if is_key && self.phone_holds(key, pressed, window, cx) {
            cx.stop_propagation();
            return;
        }
        if is_tv() && ((is_key && self.tv_holds(key, pressed, window, cx)) || self.tv_key(key, window, cx)) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let steering = self.steering();
        if self.watching()
            && !steering
            && let Some(video) = &mut self.video
        {
            match key {
                // Escape would only leave fullscreen.
                "escape" if window.is_fullscreen() && video.menu.is_none() && video.next.is_none() => {
                    video.key("back", window);
                }
                "enter" => video.confirm(window),
                "left" | "right" if !is_key => {
                    self.plugins.key(&Keystroke {
                        key: key.to_owned(),
                        ..Default::default()
                    });
                    self.seek_by_key(key, key == "left");
                }
                "up" | "down" => {
                    video.active = std::time::Instant::now();
                    video.controls_visible = true;
                    self.steer = false;
                    cx.on_next_frame(window, |_, window, cx| {
                        cx.on_next_frame(window, |app, window, cx| app.step("up", window, cx));
                    });
                }
                _ => return forward(window, cx),
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.photo_has_keys() {
            match key {
                "left" | "right" | "enter" if !steering => {
                    self.photo_key(if key == "enter" { "space" } else { key }, window, cx);
                }
                "up" | "down" if !steering => {
                    self.steer = false;
                    self.show_photo_controls(cx);
                    cx.on_next_frame(window, |_, window, cx| {
                        cx.on_next_frame(window, |app, window, cx| app.step("up", window, cx));
                    });
                }
                "up" | "down" | "left" | "right" | "enter" => {
                    if key == "enter" {
                        self.click(window, cx);
                    } else {
                        self.step(key, window, cx);
                    }
                    self.show_photo_controls(cx);
                }
                "escape" if steering => self.steer = false,
                _ => return forward(window, cx),
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.reader.is_some() {
            match key {
                "left" | "right" | "up" | "down" if !steering => self.reader_key(key, window, cx),
                "enter" if !steering => {
                    self.steer = false;
                    self.show_reader_controls(cx);
                    cx.on_next_frame(window, |_, window, cx| {
                        cx.on_next_frame(window, |app, window, cx| app.step("up", window, cx));
                    });
                }
                "up" | "down" | "left" | "right" | "enter" => {
                    if key == "enter" {
                        self.click(window, cx);
                    } else {
                        self.step(key, window, cx);
                    }
                    self.show_reader_controls(cx);
                }
                "escape" if steering => self.steer = false,
                _ => return forward(window, cx),
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.tv.is_late(key) {
            cx.stop_propagation();
            return;
        }
        let on_seek_bar = steering
            && self.watching()
            && self
                .current(window)
                .is_some_and(|t| t.bounds.size.width > window.viewport_size().width * 0.9);
        match key {
            "left" | "right" if on_seek_bar => self.seek_by_key(key, key == "left"),
            "enter" if on_seek_bar => {
                if let Some(video) = &mut self.video {
                    video.key("space", window);
                }
            }
            "up" | "down" | "left" | "right" => self.step(key, window, cx),
            "enter" if steering => self.click(window, cx),
            "enter" => self.step("down", window, cx),
            "escape" if self.watching() && self.video.as_ref().is_some_and(|v| v.menu.is_none()) => self.steer = false,
            "escape" if window.is_fullscreen() && !self.watching() && self.media_dialog.is_none() => self.back(cx),
            _ => return forward(window, cx),
        }
        if let Some(video) = &mut self.video {
            video.active = std::time::Instant::now();
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn run(&mut self, name: &str, pressed: &str, is_key: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.photos.is_some()
            && let Some(key) = match name {
                "Play or pause" => Some("space"),
                "Stop" => Some("escape"),
                "Rewind" | "Previous" => Some("left"),
                "Fast forward" | "Next" => Some("right"),
                "Playback info" => Some("info"),
                _ => None,
            }
        {
            return self.photo_key(key, window, cx);
        }
        if self.reader.is_some()
            && let Some(key) = match name {
                "Stop" => Some("escape"),
                "Rewind" | "Previous" => Some("pageup"),
                "Fast forward" | "Next" => Some("pagedown"),
                _ => None,
            }
        {
            return self.reader_key(key, window, cx);
        }
        if self.tv_plays() && matches!(name, "Subtitles" | "Audio track") {
            return self.tv_show_tracks(name == "Subtitles", cx);
        }
        let Some(video) = &mut self.video else {
            let target = self.target.as_mut().filter(|target| target.item().is_some());
            if let Some((target, order)) = target.zip(order_for(name, &self.store.get().playback)) {
                // A key that is down comes again and again.
                if !is_key || target.is_new_press(pressed) {
                    target.run(order);
                }
                return;
            }
            return self.shortcut(name, window, cx);
        };
        // The desktop sends these only once.
        if is_key && matches!(name, "Rewind" | "Fast forward") {
            return self.seek_by_key(pressed, name == "Rewind");
        }
        video.key(
            match name {
                "Play or pause" => "space",
                "Stop" => "stop",
                "Rewind" => "left",
                "Fast forward" => "right",
                "Previous" => "previous",
                "Next" => "next",
                "Playback info" => "i",
                "Subtitles" | "Audio track" => {
                    self.steer = true;
                    if name == "Subtitles" { "Subtitle" } else { "Audio" }
                }
                _ if video.minimized => return self.shortcut(name, window, cx),
                _ => {
                    video.key("stop", window);
                    return self.shortcut(name, window, cx);
                }
            },
            window,
        );
    }

    pub(super) fn ring(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                let weak = app.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                    let _ = weak.update(cx, |app, cx| {
                        if app.steer && !is_tv() && event.position != app.aimed {
                            app.steer = false;
                            cx.notify();
                        }
                    });
                });
                let Some(app) = app.upgrade() else { return };
                let app = app.read(cx);
                if !app.steering() {
                    return;
                }
                if let Some(target) = app.current(window) {
                    let mut ring = outline(target.visible.dilate(px(2.)), accent(0x00a4dc), BorderStyle::Solid);
                    ring.border_widths = px(3.).into();
                    ring.corner_radii = px(8.).into();
                    window.paint_quad(ring);
                }
            },
        )
        .absolute()
        .size_full()
    }

    pub(super) fn key_settings(&self, cx: &mut Context<Self>) -> Div {
        let settings = self.store.get();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(headed(Part::FormHeading, div().text_2xl().mb_3(), t(KEYS)))
            .children(ACTIONS.map(|(name, _)| {
                div()
                    .id(name)
                    .flex()
                    .justify_between()
                    .gap_4()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(veil(0xffffff10))
                    .hover(|s| s.bg(veil(0xffffff20)))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.binding = Some(name);
                        cx.notify();
                    }))
                    .child(div().min_w_0().child(t(name)))
                    .child(if self.binding == Some(name) {
                        t!("Press a button to add or remove it").into()
                    } else {
                        shown(&settings.ui.keys, name)
                    })
            }))
            .child(
                div()
                    .id("reset-keys")
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(veil(0xffffff10))
                    .hover(|s| s.bg(veil(0xffffff20)))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.ask(tv::Question::Keys);
                        cx.notify();
                    }))
                    .child(t!("Reset keys")),
            )
    }
}

/// What the other device does for an action or a key of the player while nothing plays here. The server has orders to
/// rewind too, but none of them says how far.
pub(super) fn order_for(name: &str, playback: &jfc_core::store::Playback) -> Option<remote::Order> {
    use remote::Order::*;
    match name {
        "Play or pause" | "space" => Some(Press("Playing/PlayPause")),
        "Stop" | "stop" => Some(Press("Playing/Stop")),
        "Rewind" | "left" => Some(Move(-playback.seek_back)),
        "Fast forward" | "right" => Some(Move(playback.seek_forward)),
        "Previous" | "previous" => Some(Press("Playing/PreviousTrack")),
        "Next" | "next" => Some(Press("Playing/NextTrack")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{action, bound, next, order_for, remote::Order::*, stops};
    use gpui_kit::{Bounds, ClickTarget, point, px, size};
    use std::collections::BTreeMap;

    fn target(x: f32, y: f32, width: f32, height: f32) -> ClickTarget {
        let bounds = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
        ClickTarget {
            bounds,
            visible: bounds,
            scroller: None,
        }
    }

    #[test]
    fn arrows_move_between_neighbours() {
        let all = [
            target(0., 0., 100., 30.),
            target(0., 60., 100., 150.),
            target(120., 60., 100., 150.),
            target(120., 260., 100., 150.),
            target(0., 460., 600., 40.),
            target(500., 465., 40., 30.),
        ];
        let go = |from: usize, key| {
            next(&all, &all[from], key).map(|t| all.iter().position(|a| a.bounds == t.bounds).unwrap())
        };
        assert_eq!(go(0, "down"), Some(1));
        assert_eq!(go(1, "right"), Some(2));
        assert_eq!(go(2, "right"), None);
        assert_eq!(go(1, "down"), Some(3));
        assert_eq!(go(3, "up"), Some(2));
        assert_eq!(go(3, "down"), Some(4));
        assert_eq!(go(4, "right"), Some(5));
        assert_eq!(go(5, "left"), Some(4));
        assert_eq!(go(1, "up"), Some(0));
    }

    #[test]
    fn down_goes_to_the_nearest_row() {
        let all = [
            target(600., 100., 280., 180.),
            target(30., 400., 280., 180.),
            target(840., 700., 40., 30.),
        ];
        assert_eq!(next(&all, &all[0], "down").unwrap().bounds, all[1].bounds);
    }

    #[test]
    fn buttons_in_a_row_may_touch() {
        let row: Vec<_> = (0..4).map(|n| target(n as f32 * 40., 0., 40., 40.)).collect();
        for n in 0..3 {
            assert_eq!(next(&row, &row[n], "right").unwrap().bounds, row[n + 1].bounds);
            assert_eq!(next(&row, &row[n + 1], "left").unwrap().bounds, row[n].bounds);
        }
    }

    #[test]
    fn rows_may_touch() {
        let all = [
            target(896., 12., 40., 40.),
            target(0., 464., 960., 24.),
            target(444., 488., 40., 40.),
            target(908., 488., 40., 40.),
        ];
        assert_eq!(next(&all, &all[0], "down").unwrap().bounds, all[1].bounds);
        assert_eq!(next(&all, &all[1], "down").unwrap().bounds, all[2].bounds);
        assert_eq!(next(&all, &all[3], "up").unwrap().bounds, all[1].bounds);
    }

    #[test]
    fn buttons_inside_a_card_are_skipped() {
        let view = size(px(1000.), px(600.));
        let all = vec![
            target(0., 0., 100., 150.),
            target(40., 60., 20., 20.),
            target(0., 200., 900., 40.),
            target(800., 205., 30., 30.),
            target(0., 0., 1000., 600.),
        ];
        assert_eq!(stops(all, view).len(), 3);
    }

    #[test]
    fn the_keys_of_a_remote_reach_the_other_device() {
        let playback = jfc_core::store::Playback {
            seek_back: 10.,
            seek_forward: 45.,
            ..Default::default()
        };
        let order = |key| order_for(action(&BTreeMap::new(), key).unwrap(), &playback);
        assert_eq!(order("media pause"), Some(Press("Playing/PlayPause")));
        assert_eq!(order("media next"), Some(Press("Playing/NextTrack")));
        assert_eq!(order("media previous"), Some(Press("Playing/PreviousTrack")));
        assert_eq!(order("media stop"), Some(Press("Playing/Stop")));
        // As far as the buttons of the own player.
        assert_eq!(order("media rewind"), Some(Move(-10.)));
        assert_eq!(order("media fast forward"), Some(Move(45.)));
        // This one opens a page here.
        assert_eq!(order("search"), None);
    }

    #[test]
    fn a_custom_key_replaces_the_default() {
        let mut keys = BTreeMap::new();
        assert_eq!(action(&keys, "gamepad x"), Some("Play or pause"));
        keys.insert("gamepad x".to_owned(), "Stop".to_owned());
        assert_eq!(action(&keys, "gamepad x"), Some("Stop"));
        assert_eq!(bound(&keys, "Stop"), ["gamepad x", "media stop"]);
        keys.insert("gamepad x".to_owned(), String::new());
        assert_eq!(action(&keys, "gamepad x"), None);
    }
}
