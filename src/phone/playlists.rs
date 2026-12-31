//! The list of the playlists, and a playlist with its titles, which a finger can put in another order.

use super::{
    PhonePage, Screen,
    frame::{Lead, Line, Sheet},
    libraries::BESIDE,
    lines::{self, Strip},
    parts::{Kind, Look},
    player::filled,
    sheet::shown,
};
use crate::{Desktop, browse::Page, look, tv};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::api::Item;
use jfc_text::{grouped, plural, t, texts};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// From the line at the top to the first title, and the button above the titles with the space around it, in dp.
const FIRST: f32 = 4.;
const PLAY: f32 = 72.;
/// How wide the button is at most, in dp.
const WIDEST: f32 = 400.;
/// How wide the text about a playlist is at most, in dp.
const WORDS: f32 = 640.;
/// The handle at the right end of a line, in dp.
const HANDLE: f32 = 48.;
/// A finger that carries a title so close to an end of the page moves it, in dp, and how fast at most, in dp a second.
const EDGE: f32 = 72.;
const SPEED: f32 = 900.;
/// A finger on the handle carries the title from this way on, in dp. Before that it is a tap.
const CARRIES: f32 = 8.;
/// After a title was taken away the next line stands under the finger. It takes no tap on its red sign for so long.
const STAYS: Duration = Duration::from_millis(300);
const REMOVE: u32 = 0xff7a85;

/// The playlist that the user puts in order.
#[derive(Default)]
pub(super) struct Editing {
    /// Its id.
    list: Option<String>,
    lifted: Option<Lifted>,
    /// The changes that the server does not know yet. They go there one after the other.
    waiting: usize,
    sends: Option<Task<()>>,
    /// When the last title was taken away.
    removed: Option<Instant>,
}

impl Editing {
    /// Whether another answer of the server would bring the old order back.
    pub(super) fn is_busy(&self) -> bool {
        self.lifted.is_some() || self.waiting > 0
    }

    /// Starts again for another account. What is still on its way goes to the server from before.
    pub(super) fn leave(&mut self) {
        if let Some(sends) = std::mem::take(self).sends {
            sends.detach();
        }
    }

    /// Whether a tap on a red sign is meant for that title, and not a second one for the title that was there before.
    fn removes(&mut self, now: Instant) -> bool {
        let is_meant = self.removed.is_none_or(|at| now - at >= STAYS);
        if is_meant {
            self.removed = Some(now);
        }
        is_meant
    }
}

/// A title that a finger carries.
struct Lifted {
    entry: String,
    start: Point<Pixels>,
    /// The finger was so far from its start that this is no tap.
    is_carried: bool,
    /// Where the finger is in the window, and how far it is from the upper end of the line.
    finger: Pixels,
    hold: Pixels,
    /// When the page was moved the last time because the finger is at one of its ends.
    moved: Instant,
}

impl Lifted {
    /// `far` is how long the way is that makes it more than a tap.
    fn follow(&mut self, at: Point<Pixels>, far: Pixels, now: Instant) {
        self.finger = at.y;
        if !self.is_carried && (at - self.start).magnitude() >= f64::from(far) {
            (self.is_carried, self.moved) = (true, now);
        }
    }

    /// How far the page moves until `now`. A finger that only taps does not move it.
    fn drift(&mut self, ends: [Pixels; 2], edge: Pixels, now: Instant) -> f32 {
        let seconds = (now - std::mem::replace(&mut self.moved, now)).as_secs_f32();
        if self.is_carried {
            drift(self.finger, ends, edge, seconds)
        } else {
            0.
        }
    }
}

/// The place that a line belongs to when its upper end is so far from the start of the list.
fn slot(top: Pixels, height: Pixels, count: usize) -> usize {
    let place = (top / height.max(px(1.))).round().max(0.) as usize;
    place.min(count.saturating_sub(1))
}

/// Where a line stands while another one is on its way between two places.
fn place(n: usize, way: Option<(usize, usize)>) -> usize {
    match way {
        Some((from, to)) if n == from => to,
        Some((from, to)) if from < n && n <= to => n - 1,
        Some((from, to)) if to <= n && n < from => n + 1,
        _ => n,
    }
}

/// How far the page moves in `seconds` when the finger is there. Up is less than nothing.
fn drift(finger: Pixels, [top, bottom]: [Pixels; 2], edge: Pixels, seconds: f32) -> f32 {
    let depth = |way: Pixels| (way / edge).clamp(0., 1.);
    let (up, down) = (depth(top + edge - finger), depth(finger - bottom + edge));
    (down - up) * SPEED * seconds.min(0.1)
}

/// "7 titles, 9 h 35 min"
fn summary(items: &[Item]) -> String {
    let count = items.len();
    let words = if tv::are_songs(items) {
        plural!("%{count} song", "%{count} songs", count = count)
    } else {
        plural!("%{count} title", "%{count} titles", count = count)
    };
    let seconds: f64 = items.iter().filter_map(Item::duration).sum();
    if seconds > 0. {
        format!("{words}, {}", tv::length(seconds))
    } else {
        words
    }
}

impl Desktop {
    pub(super) fn phone_playlists(&mut self, screen: &Screen, window: &Window, cx: &mut Context<Self>) -> PhonePage {
        let new = (!self.is_away()).then(|| {
            let new = self.phone_button(screen, "new-list", Icon::new(IconName::Plus), 24.);
            let new = new.role(Role::Button).aria_label(t!("New playlist"));
            new.on_click(cx.listener(|app, _, window, cx| app.phone_open_name(Sheet::NewPlaylist, window, cx)))
                .into_any_element()
        });
        let lists = self.content.rows.first().map_or(&[][..], |(_, lists)| lists);
        let has_columns = screen.has_columns();
        let columns = if has_columns { 2 } else { 1 };
        let strip = Strip::COVER;
        let width = screen.page().size.width - screen.dp(screen.margin() * 2.);
        let height = screen.dp(BESIDE.max(strip.height));
        let list_top = screen.room() + screen.dp(FIRST);
        let count = lists.len();
        let range = self.phone_in_view(list_top, height, count.div_ceil(columns), screen);
        let range = range.start * columns..(range.end * columns).min(count);
        let lines = range.map(|n| {
            let line = self.phone_title_line((0, n), &lists[n], &strip, screen, window, cx);
            let left = (n % columns) as f32 / columns as f32;
            line.absolute()
                .top(height * (n / columns) as f32)
                .left(relative(left))
                .w(relative(1. / columns as f32))
                .when(has_columns, |d| d.pr(screen.dp(16.)))
        });
        let lines = div()
            .relative()
            .mt(screen.dp(FIRST))
            .mx(screen.dp(screen.margin()))
            .w(width)
            .h(height * count.div_ceil(columns) as f32)
            .children(lines.collect::<Vec<_>>());
        let view = self.phone_scroller(screen).child(lines);
        let nothing = (count == 0).then(|| self.phone_no_lines(screen, cx)).flatten();
        let shown_count = if count > 0 { grouped(count) } else { String::new() };
        PhonePage {
            line: Some(Line {
                count: shown_count.into(),
                buttons: new.into_iter().collect(),
                ..Line::new(t!("Playlists"))
            }),
            content: view.children(nothing).into_any_element(),
        }
    }

    /// What stands there until the server has sent the lines, or if there are none.
    fn phone_no_lines(&self, screen: &Screen, cx: &mut Context<Self>) -> Option<AnyElement> {
        let waits = self.loading.then(|| self.phone_note(t!("Loading..."), screen));
        waits.or_else(|| self.phone_nothing(false, screen, cx))
    }

    /// The lines of a list that are on the screen or close to it. `top` is where the list starts on the page.
    fn phone_in_view(&self, top: Pixels, height: Pixels, count: usize, screen: &Screen) -> std::ops::Range<usize> {
        shown(-self.scroll.offset().y - top, screen.page().size.height, height, count)
    }

    /// Makes an empty playlist.
    pub(super) fn phone_make_playlist(&mut self, name: String, cx: &mut Context<Self>) {
        self.run_task(
            cx,
            move |client| client.create_playlist(&name, &[]).map(drop),
            |app, (), cx| {
                if app.page == Page::Playlists {
                    app.refresh_behind(cx);
                }
                app.tell(t!("Playlist created"));
            },
        );
    }

    /// The playlist that is open.
    pub(super) fn phone_playlist_here(&self) -> Option<&Item> {
        self.tv_opened().filter(|item| item.kind == "Playlist")
    }

    /// The titles of the open playlist. They are the only row of its page.
    fn phone_entries(&self) -> &[Item] {
        self.content.rows.first().map_or(&[], |(_, items)| items)
    }

    /// Whether the open playlist can be put in another order.
    fn phone_is_editing(&self) -> bool {
        let open = self.phone_playlist_here().map(|item| &item.id);
        open.is_some() && open == self.phone.editing.list.as_ref() && !self.is_away()
    }

    /// Ends the editing for Back. Says whether there was one.
    pub(super) fn phone_ends_editing(&mut self) -> bool {
        self.phone.editing.lifted = None;
        self.phone.editing.list.take().is_some()
    }

    /// Ends the editing when another page is open.
    pub(super) fn phone_follow_editing(&mut self) {
        if self.phone.editing.list.is_some() && !self.phone_is_editing() {
            self.phone_ends_editing();
        }
    }

    pub(super) fn phone_playlist(
        &mut self,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PhonePage> {
        let list = self.phone_playlist_here()?.clone();
        let look = self.phone_look();
        let is_editing = self.phone_is_editing();
        let side = |side: f32| screen.dp(side);
        let count = self.phone_entries().len();
        let is_known = count > 0 || self.tv.is_complete;
        let line = if is_editing {
            let done = self.phone_text_button(screen, "done", t!("Done"), look.bright());
            let done = done.text_size(side(15.)).on_click(cx.listener(|app, _, _, cx| {
                app.phone_ends_editing();
                cx.notify();
            }));
            Line {
                lead: Lead::Nothing,
                buttons: vec![done.into_any_element()],
                ..Line::new(t!("Edit"))
            }
        } else {
            let can_edit = !self.is_away() && self.phone_entries().iter().any(|item| item.playlist_item_id.is_some());
            let edit = can_edit.then(|| {
                let id = list.id.clone();
                let edit = self.phone_button(screen, "edit", Icon::new(IconName::Pencil), 21.);
                let edit = edit.role(Role::Button).aria_label(t!("Edit"));
                let edit = edit.on_click(cx.listener(move |app, _, _, cx| {
                    app.phone.editing.list = Some(id.clone());
                    cx.notify();
                }));
                edit.into_any_element()
            });
            let more = self.phone_button(screen, "more", Icon::new(IconName::EllipsisVertical), 22.);
            let more = more.role(Role::Button).aria_label(t!("More"));
            let more = more.on_click(cx.listener(|app, _, _, cx| app.phone_open_menu(None, cx)));
            // Until the titles are here only the list knows how many there are.
            let second = if is_known {
                summary(self.phone_entries())
            } else {
                lines::count(&list).unwrap_or_default()
            };
            Line {
                second: second.into(),
                buttons: edit.into_iter().chain([more.into_any_element()]).collect(),
                ..Line::new(list.name.clone())
            }
        };
        let has_play = !is_editing && count > 0;
        let play = has_play.then(|| {
            let sign = filled(IconName::Play, "stroke-width=\"2\"").size(side(20.));
            let play = self.phone_wide_button(screen, "play", t!("Play all"), Some(sign), Kind::Main);
            let play = play
                .w_full()
                .max_w(side(WIDEST))
                .on_click(cx.listener(|app, _, window, cx| {
                    app.run_action("Play All", None, window, cx);
                }));
            div().h(side(PLAY)).pt(side(12.)).px(side(screen.margin())).child(play)
        });
        let strip = if tv::are_songs(self.phone_entries()) {
            Strip::COVER
        } else {
            Strip::STILL
        };
        let (height, above) = (side(strip.height), side(if has_play { PLAY } else { FIRST }));
        let top = screen.room() + above;
        self.phone_drift(screen, window);
        let way = self.phone_way(top, height);
        let range = self.phone_in_view(top, height, count, screen);
        // The title under the finger lies over the others.
        let carried = way.map(|(from, _)| from).filter(|from| *from < count);
        let lines = range.filter(|n| Some(*n) != carried).chain(carried);
        let lines = lines.map(|n| {
            let item = &self.phone_entries()[n];
            let line = if is_editing {
                self.phone_edit_line((n, item), &strip, carried == Some(n), screen, window, cx)
            } else {
                let line = self.phone_title_line((0, n), item, &strip, screen, window, cx);
                line.pl(side(screen.margin())).pr(side(screen.margin() - 12.))
            };
            let y = match &self.phone.editing.lifted {
                Some(lifted) if carried == Some(n) => lifted.finger - lifted.hold - self.scroll.offset().y - top,
                _ => height * place(n, way) as f32,
            };
            line.absolute().left_0().right_0().top(y)
        });
        let lines = div()
            .relative()
            .h(height * count as f32)
            .children(lines.collect::<Vec<_>>());
        let view = self.phone_scroller(screen).children(play);
        let view = view.child(lines.when(!has_play, |d| d.mt(side(FIRST))));
        let nothing = (count == 0).then(|| self.phone_no_lines(screen, cx)).flatten();
        let about = (!is_editing)
            .then(|| self.phone_list_about(&look, screen, cx))
            .flatten();
        let handles = is_editing.then(|| self.phone_handles(top, height, cx));
        let view = view.children(nothing).children(about);
        let page = div().relative().size_full().child(view);
        Some(PhonePage {
            line: Some(line),
            content: page.children(handles).into_any_element(),
        })
    }

    /// What the server knows about the playlist besides its titles, and the blocks of plugins, below the last title.
    fn phone_list_about(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Option<AnyElement> {
        let item = self.content.item.as_ref()?;
        let side = |side: f32| screen.dp(side);
        let rating = item.official_rating.clone().unwrap_or_default();
        let facts = Self::credits(item).into_iter().chain([(texts!("Age rating"), rating)]);
        let facts = facts.filter(|(_, value)| !value.is_empty()).map(|(name, value)| {
            let name = div().flex_none().w(side(96.)).text_color(look.low()).child(t(name));
            let value = div().flex_1().min_w_0().child(value);
            div().py(side(4.)).flex().gap(side(12.)).child(name).child(value)
        });
        let facts: Vec<_> = facts.collect();
        let text = item.overview.clone().filter(|text| !text.trim().is_empty());
        // The buttons of plugins belong into the menu.
        let blocks = self.plugins.has_blocks("details");
        let blocks = blocks.then(|| self.plugins.slot("details", None, cx));
        if text.is_none() && facts.is_empty() && blocks.is_none() {
            return None;
        }
        let about = div()
            .px(side(screen.margin()))
            .pt(side(24.))
            .max_w(side(WORDS))
            .text_size(side(14.))
            .line_height(side(20.))
            .children(text.map(|text| {
                div()
                    .pb(side(12.))
                    .text_size(side(15.))
                    .line_height(side(22.))
                    .child(text)
            }))
            .children(facts)
            .children(blocks);
        Some(about.into_any_element())
    }

    /// A title that can be taken away or carried to another place.
    fn phone_edit_line(
        &self,
        (n, item): (usize, &Item),
        strip: &Strip,
        is_carried: bool,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let look = &self.phone_look();
        let side = |side: f32| screen.dp(side);
        let entry = item.playlist_item_id.clone().unwrap_or_default();
        let remove = self.phone_button(screen, "remove", Icon::new(IconName::CircleMinus), 22.);
        let remove = remove
            .role(Role::Button)
            .aria_label(t!("Remove %{title} from the playlist", title = item.name))
            .text_color(look::signal(REMOVE))
            .ml(side(screen.margin() - 24.))
            .mr(side(-10.))
            .on_click(cx.listener(move |app, _, _, cx| {
                if app.phone.editing.removes(Instant::now()) {
                    app.phone_change_entry(entry.clone(), None, cx);
                }
            }));
        // A finger carries the title. A click has the menu instead, which can move it too.
        let handle = div()
            .id("handle")
            .role(Role::Button)
            .aria_label(t!("Move %{title}", title = item.name))
            .flex_none()
            .w(side(HANDLE))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .opacity(0.7)
            .child(Icon::new(IconName::GripHorizontal).size(side(22.)))
            .on_click(cx.listener(move |app, _, _, cx| app.phone_open_menu(Some((0, n)), cx)));
        let step = if look.is_light() { -0.06 } else { 0.11 };
        let ground = Hsla {
            l: (look.paper.l + step).clamp(0., 1.),
            a: 1.,
            ..look.paper
        };
        div()
            .id(("entry", n))
            .h(side(strip.height))
            .pl(side(8.))
            .flex()
            .items_center()
            .gap(side(12.))
            .when(is_carried, |d| {
                d.rounded(side(12.)).bg(ground).shadow(vec![BoxShadow {
                    color: black().opacity(0.6),
                    offset: point(px(0.), side(8.)),
                    blur_radius: side(24.),
                    spread_radius: px(0.),
                    inset: false,
                }])
            })
            .child(remove)
            .child(self.phone_line_picture(item, strip, false, look, screen, window))
            .child(self.phone_line_words(item, strip, look, screen))
            .child(handle)
    }

    /// From where to where the title under the finger is on its way. `top` is where the list starts on the page.
    fn phone_way(&self, top: Pixels, height: Pixels) -> Option<(usize, usize)> {
        let lifted = self.phone.editing.lifted.as_ref()?;
        let entries = self.phone_entries();
        let is_it = |item: &Item| item.playlist_item_id.as_ref() == Some(&lifted.entry);
        let from = entries.iter().position(is_it)?;
        let y = lifted.finger - lifted.hold - self.scroll.offset().y - top;
        Some((from, slot(y, height, entries.len())))
    }

    /// Takes the fingers on the handles, so that gpui makes no click and no scroll of them.
    fn phone_handles(&self, top: Pixels, height: Pixels, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox: Hitbox, window, _| {
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    let is_start = event.phase == TouchPhase::Started;
                    if !phase.bubble() || (is_start && !hitbox.is_hovered_at(event.position, window)) {
                        return;
                    }
                    let edge = hitbox.bounds.right();
                    let is_taken = app.update(cx, |app, cx| app.phone_carry(event, edge, [top, height], window, cx));
                    if is_taken.unwrap_or(false) {
                        cx.stop_propagation();
                        if is_start {
                            window.prevent_default();
                        }
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    /// Follows the finger that carries a title. True if it is one.
    fn phone_carry(
        &mut self,
        event: &TouchDragEvent,
        edge: Pixels,
        [top, height]: [Pixels; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let at = event.position;
        if event.phase == TouchPhase::Started {
            let y = at.y - self.scroll.offset().y - top;
            if y < px(0.) || at.x < edge - Screen::of(window).dp(HANDLE) {
                return false;
            }
            let n = (y / height) as usize;
            let entry = self
                .phone_entries()
                .get(n)
                .and_then(|item| item.playlist_item_id.clone());
            let Some(entry) = entry else { return false };
            self.phone.editing.lifted = Some(Lifted {
                entry,
                start: at,
                is_carried: false,
                finger: at.y,
                hold: y - height * n as f32,
                moved: Instant::now(),
            });
            cx.notify();
            return true;
        }
        let Some(lifted) = &mut self.phone.editing.lifted else {
            return false;
        };
        lifted.follow(at, Screen::of(window).dp(CARRIES), Instant::now());
        cx.notify();
        if event.phase == TouchPhase::Moved {
            return true;
        }
        let way = self.phone_way(top, height);
        let lifted = self.phone.editing.lifted.take();
        let is_done = event.phase == TouchPhase::Ended;
        if let (Some((from, to)), Some(lifted)) = (way.filter(|_| is_done), lifted) {
            if !lifted.is_carried {
                Self::click_at(at, window, cx);
            } else if from != to {
                self.phone_change_entry(lifted.entry, Some(to), cx);
            }
        }
        true
    }

    /// Moves the page while the finger carries a title to one of its ends.
    fn phone_drift(&mut self, screen: &Screen, window: &mut Window) {
        let Some(lifted) = &mut self.phone.editing.lifted else {
            return;
        };
        let ends = [screen.room(), screen.page().size.height];
        let way = lifted.drift(ends, screen.dp(EDGE), Instant::now());
        let offset = self.scroll.offset();
        let y = (offset.y - screen.dp(way)).clamp(-self.scroll.max_offset().y, px(0.));
        if y != offset.y {
            self.scroll.set_offset(point(offset.x, y));
            window.request_animation_frame();
        }
    }

    /// Moves an entry of the open playlist up or down by one place, or takes it away with 0. On every version.
    pub(crate) fn phone_step_entry(&mut self, entry: &str, direction: isize, cx: &mut Context<Self>) {
        if let Some(to) = step(self.phone_entries(), entry, direction) {
            self.phone_change_entry(entry.to_owned(), (direction != 0).then_some(to), cx);
        }
    }

    /// Puts an entry of the open playlist somewhere else, or takes it away. The page does not wait for the server, and
    /// the server gets the changes one after the other, because each one counts on the ones before.
    fn phone_change_entry(&mut self, entry: String, to: Option<usize>, cx: &mut Context<Self>) {
        let list = self.phone_playlist_here().map(|item| item.id.clone());
        let (Some(client), Some(list)) = (self.client.clone(), list) else {
            return;
        };
        self.change_rows(|content| content.move_entry(0, &entry, to));
        self.live.edit(Instant::now());
        let before = self.phone.editing.sends.take();
        let (account, page) = (self.cache_dir.clone(), self.page.clone());
        self.phone.editing.waiting += 1;
        self.phone.editing.sends = Some(cx.spawn(async move |this, cx| {
            if let Some(before) = before {
                before.await;
            }
            let task = cx.background_spawn(async move {
                match to {
                    Some(to) => client.move_playlist_entry(&list, &entry, to),
                    None => client.remove_from_playlist(&list, &[entry]),
                }
            });
            let answer = task.await;
            let _ = this.update(cx, |app, cx| {
                if !Arc::ptr_eq(&account, &app.cache_dir) {
                    return;
                }
                app.phone.editing.waiting = app.phone.editing.waiting.saturating_sub(1);
                if let Err(e) = answer {
                    app.notice = e.to_string();
                }
                // The page asks for the order that the server has now, also after an error.
                if app.page == page {
                    app.live.edit(Instant::now());
                    app.live.message(Instant::now());
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

/// Where an entry goes with one step. `None` if it is gone or at the end.
fn step(entries: &[Item], entry: &str, direction: isize) -> Option<usize> {
    let is_it = |item: &Item| item.playlist_item_id.as_deref() == Some(entry);
    let to = entries.iter().position(is_it)?.saturating_add_signed(direction);
    (to < entries.len()).then_some(to)
}

#[cfg(test)]
mod tests {
    use super::{CARRIES, EDGE, Editing, Item, Lifted, STAYS, drift, place, slot, step, summary};
    use crate::browse::Content;
    use gpui_kit::{point, px};
    use serde_json::json;
    use std::time::{Duration, Instant};

    #[test]
    fn another_account_does_not_wait_for_the_playlist_of_this_one() {
        let mut editing = Editing {
            waiting: 1,
            ..Default::default()
        };
        assert!(editing.is_busy());
        editing.leave();
        assert!(!editing.is_busy());
    }

    #[test]
    fn a_title_goes_to_the_place_that_it_covers_most() {
        let at = |top: f32| slot(px(top), px(72.), 7);
        assert_eq!([at(-50.), at(0.), at(35.), at(37.), at(216.)], [0, 0, 0, 1, 3]);
        assert_eq!([at(432.), at(9000.)], [6, 6]);
        assert_eq!(slot(px(500.), px(72.), 0), 0);
    }

    #[test]
    fn a_second_step_starts_where_the_first_one_ended() {
        let title = |entry| serde_json::from_value(json!({"Id": "a", "PlaylistItemId": entry})).unwrap();
        let mut content = Content {
            rows: vec![("Playlist".into(), ["1", "2", "3", "4"].map(title).into())],
            ..Default::default()
        };
        // What the server is told for each press, without an answer in between.
        let mut press = |entry, direction| {
            let to = step(&content.rows[0].1, entry, direction)?;
            content.move_entry(0, entry, (direction != 0).then_some(to));
            Some(to)
        };
        assert_eq!(
            [press("4", -1), press("4", -1), press("4", 1)],
            [Some(2), Some(1), Some(2)]
        );
        assert_eq!([press("4", 1), press("4", 1)], [Some(3), None]);
        assert_eq!([press("1", 0), press("1", 0)], [Some(0), None]);
    }

    #[test]
    fn the_others_make_room_for_it() {
        let order = |way: Option<(usize, usize)>| (0..5).map(|n| place(n, way)).collect::<Vec<_>>();
        assert_eq!(order(None), [0, 1, 2, 3, 4]);
        assert_eq!(order(Some((3, 3))), [0, 1, 2, 3, 4]);
        assert_eq!(order(Some((3, 1))), [0, 2, 3, 1, 4]);
        assert_eq!(order(Some((0, 4))), [4, 0, 1, 2, 3]);
        // It is the order that the list has afterwards.
        for (from, to) in [(0, 4), (4, 0), (1, 3), (3, 2)] {
            let mut list: Vec<_> = (0..5).collect();
            let title = list.remove(from);
            list.insert(to, title);
            assert!((0..5).all(|n| list[place(n, Some((from, to)))] == n));
        }
    }

    #[test]
    fn the_page_moves_only_when_the_finger_is_at_an_end() {
        let at = |finger: f32| drift(px(finger), [px(80.), px(700.)], px(EDGE), 0.05);
        assert_eq!([at(152.), at(400.), at(628.)], [0.; 3]);
        assert!(at(100.) < 0. && at(690.) > 0.);
        // Beyond the end it is not faster, and a frame that was late does not make it jump.
        assert_eq!(at(700.), at(900.));
        assert_eq!(drift(px(900.), [px(80.), px(700.)], px(EDGE), 5.), 90.);
    }

    #[test]
    fn a_tap_on_a_handle_at_the_end_does_not_move_the_page() {
        let start = Instant::now();
        let ends = [px(80.), px(700.)];
        let mut lifted = Lifted {
            entry: String::new(),
            start: point(px(340.), px(680.)),
            is_carried: false,
            finger: px(680.),
            hold: px(20.),
            moved: start,
        };
        let mut goes_to = |y: f32, ms: u64| {
            let now = start + Duration::from_millis(ms);
            lifted.follow(point(px(340.), px(y)), px(CARRIES), now);
            (
                lifted.is_carried,
                lifted.drift(ends, px(EDGE), now + Duration::from_millis(16)),
            )
        };
        assert_eq!([goes_to(680., 50), goes_to(673., 500)], [(false, 0.); 2]);
        // The time before the finger has moved does not count, and the page does not jump.
        let (is_carried, way) = goes_to(671., 900);
        assert!(is_carried && way > 0. && way < 10., "{way}");
        // Back at its start it still carries the title.
        assert!(goes_to(680., 950).1 > 0.);
    }

    #[test]
    fn a_double_tap_takes_one_title_away() {
        let mut editing = Editing::default();
        let start = Instant::now();
        assert!(editing.removes(start));
        assert!(!editing.removes(start + STAYS / 2) && !editing.removes(start + STAYS * 9 / 10));
        assert!(editing.removes(start + STAYS));
        assert!(!editing.removes(start + STAYS));
    }

    #[test]
    fn a_playlist_says_how_long_it_is() {
        let item = |kind: &str, minutes: i64| -> Item {
            let kinds = json!({"Type": "Movie", "MediaType": kind, "RunTimeTicks": minutes * 600_000_000});
            serde_json::from_value(kinds).unwrap()
        };
        assert_eq!(
            summary(&[item("Video", 112), item("Video", 47)]),
            "2 titles, 2 h 39 min"
        );
        assert_eq!(summary(&[item("Audio", 4)]), "1 song, 4 min");
        assert_eq!(summary(&[]), "0 titles");
    }
}
