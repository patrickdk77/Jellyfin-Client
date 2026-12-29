//! The rows of Home in the settings: which ones are there, and their order. A finger moves a row by its handle.

use super::{
    Screen,
    choices::{Choices, Line, Pick, PickKind, What},
    frame::Sheet,
    parts::{End, Entry, Look, words},
    settings::library_picks,
};
use crate::{
    Desktop,
    browse::{self, HomeEdit, ProfileEdit},
    tv,
    ui::section_about,
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_text::t;
use std::rc::Rc;

/// A row, and a library below them, in dp.
const ROW: f32 = 68.;
const LIBRARY: f32 = 60.;
/// A finger that has not moved so far taps the handle.
const SLOP: f32 = 12.;

/// The handle that a finger holds.
pub(super) struct Grip {
    key: &'static str,
    start: Pixels,
    /// How far down the finger is from there, once it has moved.
    way: Option<Pixels>,
}

/// The rows in their order, first the ones that Home shows, and how many these are.
fn rows_of(shown: &[String]) -> (Vec<(&'static str, &'static str)>, usize) {
    let place = |key: &str| shown.iter().position(|other| other == key);
    let mut rows: Vec<_> = browse::HOME_SECTIONS.into();
    rows.sort_by_key(|(key, _)| place(key).unwrap_or(shown.len()));
    let count = rows.iter().filter(|(key, _)| place(key).is_some()).count();
    (rows, count)
}

/// Where a row lands that was moved so far, out of `count`.
fn landing(from: usize, way: Pixels, height: Pixels, count: usize) -> usize {
    let steps = (way / height).round() as isize;
    from.saturating_add_signed(steps).min(count.saturating_sub(1))
}

/// The rows that a row changes places with on its way, one after the other.
fn passed<T: Copy>(rows: &[T], from: usize, to: usize) -> Vec<T> {
    if to > from {
        rows[from + 1..=to].to_vec()
    } else {
        rows[to..from].iter().rev().copied().collect()
    }
}

impl Desktop {
    pub(super) fn phone_home_parts(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (mut rows, count) = rows_of(&self.store.get().ui.home_sections);
        let height = screen.dp(ROW);
        let grip = self.phone.grip.as_ref().and_then(|grip| {
            let from = rows[..count].iter().position(|(key, _)| *key == grip.key)?;
            let way = grip.way?;
            Some((from, landing(from, way, height, count), way))
        });
        // The others make room while the finger is on its way.
        if let Some((from, to, _)) = grip {
            let row = rows.remove(from);
            rows.insert(to, row);
        }
        let mut parts = vec![self.phone_group_title(t!("Rows"), look, screen).into_any_element()];
        for (n, row) in rows.into_iter().enumerate() {
            let held = grip.filter(|(_, to, _)| *to == n);
            let held = held.map(|(from, to, way)| way - height * (to as f32 - from as f32));
            parts.push(self.phone_home_row(row, n < count, held, look, screen, cx));
        }
        let libraries = &self.home.libraries;
        if libraries.is_empty() {
            return parts;
        }
        let title = self.phone_group_title(t!("Libraries"), look, screen);
        parts.push(title.into_any_element());
        for (n, library) in libraries.iter().enumerate() {
            let shown = match (library.my_media, library.latest) {
                (false, _) => t!("Hidden"),
                (true, Some(true)) => t!("Libraries and Latest"),
                (true, _) => t!("Libraries"),
            };
            let id = library.id.clone();
            let entry = Entry::new(
                tv::library_icon(&library.kind),
                library.name.clone(),
                move |app, _, cx| {
                    app.phone_open_library_sheet(&id, cx);
                },
            );
            let entry = entry.second(shown).end(End::Arrow);
            let line = self.phone_entry(screen, ("library", n), entry, [LIBRARY, 16.], cx);
            parts.push(line.into_any_element());
        }
        let hide = self.home.hide_watched;
        let hide = Line::switch(t!("Hide watched items in Latest"), hide, move |app, _, cx| {
            app.sync_home(Some(ProfileEdit::HideWatched(!hide)), cx);
        });
        let hide = hide.about(t!("For the rows with what is new."));
        parts.push(self.phone_set_line("hide-watched", hide, look, screen, cx));
        parts
    }

    fn phone_open_library_sheet(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(library) = self.home.libraries.iter().find(|library| library.id == id) else {
            return;
        };
        let (name, id) = (library.name.clone(), id.to_owned());
        let picks = move |app: &Self| {
            let libraries = &app.home.libraries;
            let Some(n) = libraries.iter().position(|library| library.id == id) else {
                return Vec::new();
            };
            let other = |n: Option<usize>| Some(libraries.get(n?)?.id.clone());
            library_picks(&libraries[n], [other(n.checked_sub(1)), other(Some(n + 1))])
        };
        let choices = Choices {
            name: name.into(),
            about: t!("My Media shows a library on Home, Latest the row with its new titles.").into(),
            picks: Box::new(picks),
        };
        self.phone_open_sheet(Sheet::List(Rc::new(choices)), cx);
    }

    /// The other way to move a row, for a keyboard and a screen reader.
    fn phone_open_row_sheet(&mut self, key: &'static str, name: String, cx: &mut Context<Self>) {
        let picks = move |app: &Self| {
            let (rows, count) = rows_of(&app.store.get().ui.home_sections);
            let Some(n) = rows[..count].iter().position(|(other, _)| *other == key) else {
                return Vec::new();
            };
            let other = |n: Option<usize>| Some(rows[..count].get(n?)?.0);
            let moves = [
                (t!("Move up"), other(n.checked_sub(1))),
                (t!("Move down"), other(Some(n + 1))),
            ];
            let moves = moves.into_iter().filter_map(|(name, other)| {
                let edit = ProfileEdit::Section(HomeEdit::Swap(key, other?));
                let run = move |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    app.sync_home(Some(edit.clone()), cx);
                };
                Some(Pick::new(name, PickKind::Act, false, run))
            });
            moves.collect()
        };
        let choices = Choices {
            name: name.into(),
            about: SharedString::default(),
            picks: Box::new(picks),
        };
        self.phone_open_sheet(Sheet::List(Rc::new(choices)), cx);
    }

    /// A row with its switch at the left and its handle at the right. `held` is how far the finger has it out of place.
    fn phone_home_row(
        &self,
        (key, name): (&'static str, &'static str),
        is_shown: bool,
        held: Option<Pixels>,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let name = browse::row_title(name);
        let edit = if is_shown {
            HomeEdit::Hide(key)
        } else {
            HomeEdit::Show(key)
        };
        let switch = What::Switch(
            is_shown,
            Rc::new(move |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                app.sync_home(Some(ProfileEdit::Section(edit)), cx);
            }),
        );
        let turn = div()
            .id("words")
            .role(Role::Switch)
            .aria_label(name.clone())
            .aria_toggled(is_shown.into())
            .flex_1()
            .min_w_0()
            .h_full()
            .pl(side(16.))
            .flex()
            .items_center()
            .gap(side(14.))
            .cursor_pointer()
            .child(self.phone_set_switch(is_shown, look, screen))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(words(side(16.), 1.3).child(name.clone()))
                    .child(
                        div()
                            .text_size(side(13.))
                            .line_height(side(17.55))
                            .line_clamp(2)
                            .text_ellipsis()
                            .text_color(look.low())
                            .child(section_about(key)),
                    ),
            )
            .on_click(cx.listener(move |app, _, window, cx| app.phone_press_line(&switch, window, cx)));
        // A row that Home does not show has no place there.
        let handle = is_shown.then(|| {
            let sign = Icon::new(IconName::GripHorizontal);
            let handle = self.phone_button(screen, "handle", sign, 22.).opacity(0.7);
            let label = t!("Move %{row}", row = name);
            handle
                .role(Role::Button)
                .aria_label(label)
                .relative()
                .child(self.phone_grips(key, cx))
                .on_click(cx.listener(move |app, _, _, cx| app.phone_open_row_sheet(key, name.clone(), cx)))
        });
        let row = div()
            .id(key)
            .relative()
            .flex_none()
            .h(side(ROW))
            .pr(side(4.))
            .flex()
            .items_center()
            .child(turn)
            .children(handle);
        let row = row.when_some(held, |d, way| d.top(way).rounded(side(12.)).bg(look.ink.opacity(0.12)));
        row.into_any_element()
    }

    /// Takes the finger on a handle, so that the page does not scroll with it.
    fn phone_grips(&self, key: &'static str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        let grips = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox: Hitbox, window, _| {
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    let is_start = event.phase == TouchPhase::Started;
                    if !phase.bubble() || (is_start && !hitbox.is_hovered_at(event.position, window)) {
                        return;
                    }
                    let is_taken = app.update(cx, |app, cx| app.phone_grip(key, event, window, cx));
                    if is_taken.unwrap_or(false) {
                        cx.stop_propagation();
                        if is_start {
                            window.prevent_default();
                        }
                    }
                });
            },
        );
        grips.absolute().inset_0()
    }

    fn phone_grip(
        &mut self,
        key: &'static str,
        event: &TouchDragEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (screen, at) = (Screen::of(window), event.position);
        if event.phase == TouchPhase::Started {
            self.phone.grip = Some(Grip {
                key,
                start: at.y,
                way: None,
            });
            return true;
        }
        let Some(mut grip) = self.phone.grip.take_if(|grip| grip.key == key) else {
            return false;
        };
        let way = at.y - grip.start;
        if grip.way.is_some() || way.abs() > screen.dp(SLOP) {
            grip.way = Some(way);
        }
        cx.notify();
        match (event.phase, grip.way) {
            (TouchPhase::Moved, _) => self.phone.grip = Some(grip),
            (TouchPhase::Ended, None) => Self::click_at(at, window, cx),
            (TouchPhase::Ended, Some(way)) => {
                let (rows, count) = rows_of(&self.store.get().ui.home_sections);
                let keys: Vec<_> = rows[..count].iter().map(|(key, _)| *key).collect();
                if let Some(from) = keys.iter().position(|other| *other == key) {
                    let to = landing(from, way, screen.dp(ROW), count);
                    for other in passed(&keys, from, to) {
                        self.sync_home(Some(ProfileEdit::Section(HomeEdit::Swap(key, other))), cx);
                    }
                }
            }
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{landing, passed, rows_of};
    use crate::browse::{HOME_SECTIONS, HomeEdit};
    use gpui_kit::px;

    #[test]
    fn the_rows_of_home_come_first() {
        let shown = ["next_up", "views"].map(str::to_owned);
        let (rows, count) = rows_of(&shown);
        assert_eq!((rows[0].0, rows[1].0, count), ("next_up", "views", 2));
        assert_eq!(rows.len(), HOME_SECTIONS.len());
    }

    #[test]
    fn a_row_lands_where_the_finger_is() {
        let to = |from: usize, way: f32| landing(from, px(way), px(56.), 5);
        assert_eq!((to(1, 27.), to(1, 29.), to(1, 120.), to(3, -60.)), (1, 2, 3, 2));
        // It stays among the rows that Home shows.
        assert_eq!((to(1, 900.), to(1, -900.)), (4, 0));
    }

    #[test]
    fn a_moved_row_leaves_the_others_in_their_order() {
        let start = ["resume", "next_up", "views", "latest"];
        for (from, to, end) in [
            (0, 3, ["next_up", "views", "latest", "resume"]),
            (3, 1, ["resume", "latest", "next_up", "views"]),
            (2, 2, start),
        ] {
            let mut rows: Vec<_> = start.map(str::to_owned).into();
            for other in passed(&start, from, to) {
                HomeEdit::Swap(start[from], other).preview(&mut rows);
            }
            assert_eq!(rows, end);
        }
    }
}
