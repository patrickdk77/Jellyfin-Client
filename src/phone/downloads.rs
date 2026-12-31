//! The page with the downloads, how far they are above the places, and what the pages show without the server. The
//! sheets are in `takes.rs`, and `src/downloads.rs` has everything that is not about the look.

use super::{
    PhonePage, Screen,
    frame::{Lead, Line, Sheet},
    home::away as far_off,
    parts::{End, Entry, Look, words},
};
use crate::{
    Desktop, Item, Visited,
    browse::Page,
    downloads::{self, Act, Mark, Overview, Shown},
    look::{self, Part},
    offline::Moves,
    tv::{self, Shape},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::offline::Progress;
use jfc_text::t;
use std::rc::Rc;

/// The bar above the places, in dp.
pub(super) const BAR: f32 = 48.;
/// The width of the pictures, and how wide the page gets on a tablet, in dp.
const PICTURE: f32 = 70.;
const LARGE: f32 = 90.;
const WIDEST: f32 = 900.;
const WARNING: u32 = 0xff8a7a;
const AMBER: u32 = 0xffb86b;

/// The buttons of a line, and whether the rest is behind three dots. A title that is not here yet has room for both of
/// its buttons.
pub(super) fn buttons(acts: &[Act]) -> (&[Act], bool) {
    if acts.contains(&Act::Remove) {
        return (acts, false);
    }
    (&acts[..acts.len().min(1)], acts.len() > 1)
}

/// The form of a picture, and its size in dp in a place of this width.
fn picture(kind: &str, width: f32) -> (Shape, [f32; 2]) {
    match kind {
        "Episode" | "Video" | "MusicVideo" => (Shape::Wide, [width, width / 16. * 9.]),
        "Audio" | "MusicAlbum" | "Playlist" | "AudioBook" => (Shape::Square, [width * 0.6; 2]),
        _ => (Shape::Poster, [width * 0.54, width * 0.8]),
    }
}

/// How much of the disk something takes.
fn part_of(bytes: u64, disk: Option<u64>) -> f32 {
    disk.map_or(0., |disk| (bytes as f32 / disk.max(1) as f32).clamp(0., 1.))
}

/// How far the title is that loads.
pub(super) fn far(progress: &Progress) -> String {
    let percent = progress.percent().map(|percent| downloads::percent_of(percent as f32));
    let left = progress.seconds_left().map(downloads::left);
    let parts: Vec<_> = percent.into_iter().chain(left).collect();
    parts.join(", ")
}

/// Whether the user has come to this page from the list of downloads that was in the place of the libraries.
fn is_from_downloads(history: &[Visited], page: &Page) -> bool {
    let next = history.get(1).map_or(page, |next| &next.page);
    let is_first = history.first().is_some_and(|first| first.page == Page::Libraries);
    is_first && matches!(next, Page::Downloads(Some(_)) | Page::Details(_))
}

impl Desktop {
    /// Without the server the place of the libraries has the downloads.
    pub(crate) fn phone_shows_downloads(&self) -> bool {
        self.is_on_phone() && self.is_away() && self.page == Page::Libraries
    }

    /// Follows a server that goes and comes back. Who looks at the downloads then goes on with that, and the libraries
    /// are one page before.
    pub(super) fn phone_follow_server(&mut self) {
        let is_away = self.is_away();
        let was_away = std::mem::replace(&mut self.phone.is_away, is_away);
        if !was_away || is_away {
            return;
        }
        let visited = |page| Visited {
            page,
            offset: 0,
            view: None,
        };
        if self.page == Page::Libraries {
            self.history.push(visited(Page::Libraries));
            self.page = Page::Downloads(None);
            self.look_at_downloads();
        } else if is_from_downloads(&self.history, &self.page) {
            self.history.insert(1, visited(Page::Downloads(None)));
        }
    }

    /// A button with words on a page. A finger has 48 dp of it.
    fn phone_pill(
        &self,
        id: &'static str,
        name: impl Into<SharedString>,
        icon: Option<IconName>,
        screen: &Screen,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let name = name.into();
        let icon = icon.map(|icon| Icon::new(icon).size(side(15.)).flex_none());
        let pill = div()
            .h(side(36.))
            .px(side(14.))
            .rounded(side(18.))
            .bg(self.phone_look().ink.opacity(0.12))
            .flex()
            .items_center()
            .gap(side(7.))
            .text_size(side(14.))
            .font_weight(FontWeight::MEDIUM)
            .children(icon)
            .child(div().whitespace_nowrap().child(name.clone()));
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(name)
            .flex_none()
            .h(side(48.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(pill)
            .on_click(cx.listener(move |app, _, window, cx| {
                run(app, window, cx);
                cx.notify();
            }))
    }

    /// Something that the page has to say, with a button.
    fn phone_word(&self, icon: IconName, text: Div, button: Option<Stateful<Div>>, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let icon = Icon::new(icon)
            .size(side(20.))
            .text_color(look::signal(AMBER))
            .flex_none();
        div()
            .flex_none()
            .px(side(16.))
            .py(side(8.))
            .bg(self.phone_look().ink.opacity(0.07))
            .flex()
            .items_center()
            .gap(side(12.))
            .text_size(side(14.))
            .line_height(side(19.))
            .child(icon)
            .child(text.flex_1().min_w_0())
            .children(button)
    }

    /// The line that says why only the downloads are here.
    pub(super) fn phone_away(&self, screen: &Screen, cx: &mut Context<Self>) -> Option<Div> {
        let is_asking = self.is_asking_server()?;
        let name = if is_asking {
            t!("Connecting...")
        } else {
            t!("Try again")
        };
        let button = self.phone_pill("ask-server", name, None, screen, |app, _, cx| app.ask_server(cx), cx);
        let text = div().child(self.away_words());
        let line = self.phone_word(IconName::CloudOff, text, Some(button), screen);
        Some(line.px(screen.dp(screen.margin())))
    }

    /// The title that loads, above the places. The page with the downloads has it already.
    pub(super) fn phone_has_download_bar(&self) -> bool {
        self.downloads.overview.progress.is_some() && !matches!(self.page, Page::Downloads(_)) && !self.is_away()
    }

    pub(super) fn phone_download_bar(
        &self,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let on = &look.on(Part::Bar, Part::BarText);
        let progress = self.downloads.overview.progress.as_ref()?;
        let title = self.downloads.store.as_ref()?.title(&progress.id)?;
        let (name, second) = (downloads::short_name(&title.item), far(progress));
        let part = progress.percent().unwrap_or_default() as f32 / 100.;
        let names = div()
            .flex_1()
            .min_w_0()
            .child(
                words(side(13.), 1.25)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name.clone()),
            )
            .child(words(side(12.), 1.25).text_color(on.low()).child(second.clone()));
        let arrow = Icon::new(IconName::ChevronRight).size(side(18.));
        let bar = self.phone_small_bar(look, part.clamp(0., 1.), screen).h(side(BAR));
        let line = div()
            .absolute()
            .inset_0()
            .pl(side(16.))
            .pr(side(12.))
            .flex()
            .items_center()
            .gap(side(14.))
            .child(Icon::new(IconName::ArrowDownToLine).size(side(20.)).flex_none())
            .child(names)
            .child(div().flex_none().opacity(0.6).child(arrow));
        let bar = bar
            .id("loading")
            .role(Role::Button)
            .aria_label(format!("{}, {name}, {second}", t!("Downloads")))
            .cursor_pointer()
            .child(line)
            .on_click(cx.listener(|app, _, _, cx| app.go(Page::Downloads(None), cx)));
        Some(bar.into_any_element())
    }

    /// Everything that is here or on its way, or what is here of the show, album or playlist that is `open`.
    pub(super) fn phone_downloads(
        &mut self,
        open: Option<String>,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        let look = self.phone_look();
        let mut line = Line {
            lead: if self.history.is_empty() {
                Lead::Nothing
            } else {
                Lead::Back
            },
            ..Line::new(t!("Downloads"))
        };
        let is_first = open.is_none();
        let away = self.phone_away(screen, cx).filter(|_| is_first);
        let page = screen.page().size;
        let edge = if screen.has_columns() {
            screen.margin() - 16.
        } else {
            0.
        };
        let place = |column: Div| div().flex().justify_center().px(screen.dp(edge)).child(column);
        let mut column = div().w_full().max_w(screen.dp(WIDEST));
        let mut lines = Vec::new();
        let shown = self.downloads.shown.take();
        if let Some(text) = self.downloads.moving.clone() {
            column = column.child(self.phone_note(text, screen));
        } else if let Some(dir) = self.downloads.gone.clone() {
            column = column.child(self.phone_gone(&dir, &look, screen, cx));
        } else if let Some(Shown { head, parts, .. }) = shown.as_ref().filter(|shown| shown.open == open) {
            let is_empty = parts.is_empty() && head.is_none();
            if let Some((item, facts, keep)) = head {
                (line.title, line.second) = (item.name.clone().into(), facts.clone().into());
                line.buttons.push(self.phone_download_dots(item, screen, cx));
                let keep = (item.kind == "Series").then(|| self.phone_keep_line(item, *keep, screen, cx));
                column = column.children(keep);
            } else if !is_empty {
                let overview = &self.downloads.overview;
                line.buttons = self.phone_downloads_buttons(overview, screen, cx);
                column = column
                    .child(self.phone_disk(overview, &look, screen))
                    .children(self.phone_wifi(overview, screen, cx));
            }
            if is_empty {
                column = column.child(self.phone_no_downloads(&look, screen));
            }
            // There can be hundreds of lines. They are children of the page itself, so their places in the last frame are
            // known, and the ones that are far away only have that.
            let before = usize::from(away.is_some()) + 1;
            let count = |part: &downloads::Part| part.lines.len() + usize::from(!part.name.is_empty());
            let is_same = self.scroll.children_count() == before + parts.iter().map(count).sum::<usize>();
            let top = self.scroll.bounds().top();
            let scrolled = (-self.scroll.offset().y).min(self.scroll.max_offset().y);
            let is_far = |line: &Bounds<Pixels>| {
                let has_width = (line.size.width - page.width).abs() < px(1.);
                is_same && has_width && far_off(line.top() - top, line.size.height, scrolled, page.height) > 1.
            };
            let mut n = 0;
            for part in parts {
                let name = (!part.name.is_empty()).then(|| {
                    let name = words(screen.dp(15.), 1.35).font_weight(FontWeight::SEMIBOLD);
                    name.px(screen.dp(16.)).pt(screen.dp(14.)).pb(screen.dp(4.))
                });
                lines.extend(name.map(|name| place(name.child(part.name.clone()).w_full().max_w(screen.dp(WIDEST)))));
                for line in &part.lines {
                    let known = self.scroll.bounds_for_item(before + lines.len());
                    lines.push(match known.filter(is_far) {
                        Some(known) => div().h(known.size.height),
                        None => {
                            let line = self.phone_download(n, line, &look, screen, window, cx);
                            place(div().w_full().max_w(screen.dp(WIDEST)).child(line))
                        }
                    });
                    n += 1;
                }
            }
        }
        self.downloads.shown = shown;
        let content = div()
            .id("downloads")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(screen.room())
            .pb(screen.end())
            .children(away)
            .child(place(column))
            .children(lines);
        PhonePage {
            line: Some(line),
            content: content.into_any_element(),
        }
    }

    /// The buttons in the line at the top: the whole queue, and what is behind the dots.
    fn phone_downloads_buttons(&self, overview: &Overview, screen: &Screen, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let is_stopped = overview.is_stopped;
        let is_waiting = |mark: &Mark| matches!(mark, Mark::Waiting | Mark::Loading(_));
        let stop = overview.marks.values().any(is_waiting).then(|| {
            let (icon, name) = if is_stopped {
                (IconName::Play, t!("Go on with all"))
            } else {
                (IconName::Pause, t!("Stop all"))
            };
            let run = move |app: &mut Self, _: &mut Window, _: &mut Context<Self>| app.stop_downloads(!is_stopped);
            self.phone_pill("stop-downloads", name, Some(icon), screen, run, cx)
                .into_any_element()
        });
        let more = self.phone_button(screen, "downloads-more", Icon::new(IconName::EllipsisVertical), 22.);
        let more = more.role(Role::Button).aria_label(t!("More"));
        let more = more.on_click(cx.listener(|app, _, _, cx| app.phone_open_sheet(Sheet::Downloads, cx)));
        stop.into_iter().chain([more.into_any_element()]).collect()
    }

    /// The dots of one show, album or playlist.
    fn phone_download_dots(&self, item: &Item, screen: &Screen, cx: &mut Context<Self>) -> AnyElement {
        let item = item.clone();
        let more = self.phone_button(screen, "downloads-more", Icon::new(IconName::EllipsisVertical), 22.);
        let more = more.role(Role::Button).aria_label(t!("More"));
        more.on_click(cx.listener(move |app, _, _, cx| app.phone_open_download(&item, cx)))
            .into_any_element()
    }

    /// What the downloads use of the disk, and what else is on it.
    fn phone_disk(&self, overview: &Overview, look: &Look, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let full = overview.disk.zip(overview.free);
        let full = full.map_or(0, |(disk, free)| disk.saturating_sub(free));
        let fill = |part: f32, color: Hsla| {
            let fill = div().absolute().left_0().top_0().h_full().w(relative(part));
            fill.rounded_full().bg(color)
        };
        let used = part_of(overview.used, overview.disk).max(0.004);
        let bar = div()
            .relative()
            .h(side(6.))
            .rounded_full()
            .overflow_hidden()
            .bg(look.ink.opacity(0.18))
            .child(fill(part_of(full, overview.disk), look.ink.opacity(0.28)))
            .child(fill(used, look.accent));
        let text = div()
            .mt(side(6.))
            .text_size(side(13.))
            .line_height(side(18.))
            .text_color(look.low())
            .child(downloads::room(overview));
        div().px(side(16.)).pt(side(8.)).child(bar).child(text)
    }

    /// The queue waits for Wi-Fi, and the user can let it go on without.
    #[cfg(target_os = "android")]
    fn phone_wifi(&self, overview: &Overview, screen: &Screen, cx: &mut Context<Self>) -> Option<Div> {
        if overview.waits_for != jfc_core::offline::WaitsFor::Network {
            return None;
        }
        let allow = |_: &mut Self, _: &mut Window, _: &mut Context<Self>| {
            crate::keeper::MAY_COST.store(true, std::sync::atomic::Ordering::Relaxed);
        };
        let allow = self.phone_pill("mobile-data", t!("Use mobile data"), None, screen, allow, cx);
        let text = div().child(t!("No Wi-Fi. The downloads go on when it is back."));
        let card = self.phone_word(IconName::Wifi, text, Some(allow), screen);
        let side = |side: f32| screen.dp(side);
        Some(card.mx(side(16.)).mt(side(14.)).rounded(side(12.)))
    }

    #[cfg(not(target_os = "android"))]
    fn phone_wifi(&self, _: &Overview, _: &Screen, _: &mut Context<Self>) -> Option<Div> {
        None
    }

    /// The disk with the downloads is not connected.
    fn phone_gone(&self, dir: &std::path::Path, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Div {
        let side = |side: f32| screen.dp(side);
        let about = t!(
            "%{folder}. Is the drive connected? Nothing is lost, the app only waits for it.",
            folder = dir.display()
        );
        let text = div()
            .child(t!("The folder with your downloads is not there."))
            .child(div().text_size(side(13.)).text_color(look.low()).child(about));
        let look_again = |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| app.reopen_downloads(Moves::Now, cx);
        let button = self.phone_pill("look-again", t!("Look again"), None, screen, look_again, cx);
        let card = self.phone_word(IconName::Unplug, text, None, screen);
        let card = card
            .mx(side(16.))
            .mt(side(8.))
            .pt(side(14.))
            .pb(side(4.))
            .rounded(side(12.));
        let button = div().w_full().flex().justify_end().child(button);
        card.flex_wrap().child(button)
    }

    fn phone_no_downloads(&self, look: &Look, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let icon = Icon::new(IconName::Download).size(side(42.)).text_color(look.low());
        let title = div()
            .mt(side(10.))
            .text_size(side(18.))
            .line_height(side(24.))
            .font_weight(FontWeight::MEDIUM)
            .child(t!("Nothing is downloaded"));
        let how = div()
            .text_size(side(14.))
            .line_height(side(20.))
            .text_center()
            .text_color(look.low())
            .child(t!("Hold your finger on a film, a show or an album, then tap Download."));
        div()
            .px(side(32.))
            .pt(side(if screen.is_upright() { 150. } else { 40. }))
            .flex()
            .flex_col()
            .items_center()
            .gap(side(6.))
            .child(icon)
            .child(title)
            .child(how)
    }

    /// How many of the next episodes of a show stay here.
    fn phone_keep_line(
        &self,
        show: &Item,
        keep: Option<usize>,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut choices = downloads::keep_choices().into_iter();
        let current = choices.find_map(|(count, name)| (count == keep).then_some(name));
        let show = show.clone();
        let entry = Entry::new(IconName::RefreshCw, t!("Keep the next here"), move |app, _, cx| {
            app.phone_open_sheet(Sheet::Keep(Box::new(show.clone())), cx)
        });
        let entry = entry.second(current.unwrap_or_default()).end(End::Arrow);
        self.phone_entry(screen, "keep-episodes", entry, [60., 16.], cx)
    }

    /// A title, or a show, an album or a playlist, with how far it is and what can be done with it.
    fn phone_download(
        &self,
        n: usize,
        line: &downloads::Line,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let is_wide = screen.has_columns();
        let place = if is_wide { LARGE } else { PICTURE };
        let (shape, area) = picture(&line.item.kind, place);
        let area = area.map(side);
        let image = self.phone_art(&line.item, shape, area[0], 0., window);
        let image = self.phone_frame_of(image, tv::icon(&line.item), area, look, screen);
        let image = div().flex_none().w(side(place)).flex().justify_center().child(image);
        let (name, facts) = if is_wide {
            (line.name.clone(), line.facts.clone())
        } else {
            line.short.clone()
        };
        let label = format!("{name}, {facts}");
        // Every line has the same buttons, and a screen reader has to tell them apart.
        let of_title = |button: &str| format!("{button}, {name}");
        let warning = matches!(line.mark, Mark::Failed(_)).then(|| {
            let icon = Icon::new(IconName::TriangleAlert).size(side(14.));
            icon.flex_none().text_color(look::signal(WARNING))
        });
        let bar = line.percent().map(|percent| {
            let fill = div().h_full().rounded_full().bg(look.accent);
            let bar = div().mt(side(6.)).h(side(4.)).rounded_full().overflow_hidden();
            bar.bg(look.ink.opacity(0.18))
                .child(fill.w(relative((percent / 100.).clamp(0., 1.))))
        });
        let title = div()
            .text_size(side(15.))
            .line_height(side(20.))
            .line_clamp(2)
            .text_ellipsis()
            .child(name.clone());
        let facts = div()
            .flex()
            .items_center()
            .gap(side(6.))
            .text_size(side(13.))
            .line_height(side(18.))
            .text_color(look.low())
            .children(warning)
            .child(div().min_w_0().child(facts));
        let text = div().flex_1().min_w_0().child(title).child(facts).children(bar);
        let right = (is_wide && !line.right.is_empty()).then(|| {
            let right = div()
                .flex_none()
                .text_right()
                .text_size(side(13.))
                .line_height(side(18.));
            let lines = line.right.iter().map(|text| div().child(text.clone()));
            right.text_color(look.low()).children(lines)
        });
        let (shown, has_more) = buttons(&line.acts);
        let item = Rc::new(line.item.clone());
        let mut acts = div().flex().flex_none();
        for act in shown.iter().copied() {
            let item = item.clone();
            let button = self.phone_button(screen, act.name(), Icon::new(act.icon()), 21.);
            let button = button.role(Role::Button).aria_label(of_title(act.name()));
            acts = acts.child(button.on_click(cx.listener(move |app, _, window, cx| {
                cx.stop_propagation();
                app.act(act, &item, window, cx);
            })));
        }
        if has_more {
            let item = item.clone();
            let more = self.phone_button(screen, "more", Icon::new(IconName::EllipsisVertical), 21.);
            let more = more.role(Role::Button).aria_label(of_title(t!("More")));
            acts = acts.child(more.on_click(cx.listener(move |app, _, _, cx| {
                cx.stop_propagation();
                app.phone_open_download(&item, cx);
            })));
        }
        let is_group = line.acts.contains(&Act::Open);
        let held = item.clone();
        let row = div()
            .id(("download", n))
            .role(Role::Button)
            .aria_label(label)
            .min_h(side(60.))
            .pl(side(16.))
            .pr(side(4.))
            .py(side(7.))
            .flex()
            .items_center()
            .gap(side(12.))
            .cursor_pointer()
            .child(image)
            .child(text)
            .children(right)
            .child(acts)
            .on_click(cx.listener(move |app, _, window, cx| {
                if is_group {
                    app.act(Act::Open, &item, window, cx);
                } else {
                    app.open(item.id.clone(), cx);
                }
            }));
        self.phone_rests(row, move |app, cx| app.phone_open_download(&held, cx), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{Act, Page, Shape, Visited, buttons, far, is_from_downloads, part_of, picture};
    use jfc_core::offline::Progress;

    #[test]
    fn back_leads_to_the_downloads_after_the_server_has_come_back() {
        let visited = |pages: Vec<Page>| -> Vec<_> {
            let visited = |page| Visited {
                page,
                offset: 0,
                view: None,
            };
            pages.into_iter().map(visited).collect()
        };
        let (list, show) = (Page::Libraries, Page::Downloads(Some("show".into())));
        let film = || Page::Details("film".into());
        assert!(is_from_downloads(&visited(vec![list.clone()]), &show));
        assert!(is_from_downloads(&visited(vec![list.clone()]), &film()));
        assert!(is_from_downloads(&visited(vec![list.clone(), show.clone()]), &film()));
        // These were opened with the server.
        let library = Page::Library("films".into(), "Films".into(), Default::default());
        assert!(!is_from_downloads(&visited(vec![list.clone(), library]), &film()));
        assert!(!is_from_downloads(&visited(vec![list.clone()]), &Page::Downloads(None)));
        assert!(!is_from_downloads(&visited(vec![list, Page::Downloads(None)]), &show));
        assert!(!is_from_downloads(&visited(vec![Page::Home]), &film()));
        assert!(!is_from_downloads(&[], &show));
    }

    #[test]
    fn a_line_has_room_for_two_buttons() {
        use Act::*;
        // What `src/downloads.rs` gives to a line.
        for (acts, shown, has_more) in [
            (&[Stop, Remove][..], &[Stop, Remove][..], false),
            (&[First, Remove], &[First, Remove], false),
            (&[Again, Remove], &[Again, Remove], false),
            (&[Remove], &[Remove], false),
            (&[Play, Remove], &[Play, Remove], false),
            (&[Play, Quality, RemoveDownload], &[Play], true),
            (&[Open, RemoveDownloads], &[Open], true),
            (&[Open, Update, RemoveDownloads], &[Open], true),
        ] {
            assert_eq!(buttons(acts), (shown, has_more), "{acts:?}");
        }
    }

    #[test]
    fn every_picture_fits_into_its_place() {
        for (kind, form) in [
            ("Episode", Shape::Wide),
            ("Movie", Shape::Poster),
            ("Series", Shape::Poster),
            ("MusicAlbum", Shape::Square),
        ] {
            let (shape, [width, height]) = picture(kind, 70.);
            assert!(shape == form && width <= 70. && height <= 60., "{kind}");
            assert!((shape.height(width) - height).abs() < 1.5, "{kind} {width}x{height}");
        }
    }

    #[test]
    fn the_bar_says_how_far_a_title_is() {
        let progress = |loaded, total, bytes_per_second| Progress {
            loaded,
            total,
            bytes_per_second,
            ..Default::default()
        };
        assert_eq!(far(&progress(430, Some(1000), 1)), "43 %, about 10 min left");
        // Nobody knows how long a title takes that has not begun.
        assert_eq!(far(&progress(0, Some(1000), 0)), "0 %");
        assert_eq!(far(&progress(10, None, 1)), "");
    }

    #[test]
    fn the_disk_can_be_unknown() {
        assert_eq!(part_of(25, Some(100)), 0.25);
        assert_eq!(
            [part_of(25, None), part_of(25, Some(0)), part_of(200, Some(100))],
            [0., 1., 1.]
        );
    }
}
