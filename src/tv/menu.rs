use super::*;

/// What an entry of the menu does.
#[derive(Clone)]
pub(super) enum Goal {
    Account,
    /// The page of the song that plays.
    Song,
    /// The list of the other device that plays.
    Remote,
    Shortcut(&'static str),
    Page(Page),
}

pub(super) struct Entry {
    icon: IconName,
    pub(super) name: String,
    goal: Goal,
    /// The page that is open.
    pub(super) is_here: bool,
}

const OPTION: &str =
    "mainDrawer drawer-open > mainDrawer-scrollContainer scrollContainer > <a navMenuOption lnkMediaFolder";
const OPEN_OPTION: &str = "mainDrawer drawer-open > mainDrawer-scrollContainer scrollContainer > <a navMenuOption lnkMediaFolder navMenuOption-selected";
/// The entries on top of each other, with the space between them. Many of them move closer together.
const STEP: f32 = 80.;
const CLOSE: f32 = 72.;
/// What is above and below the entries that scroll.
const REST: f32 = 306.;
/// What plays has a higher line above them, which does not scroll.
const PLAYING: f32 = 96.;

/// From one entry to the next, when `count` of them have this height.
fn step(count: usize, height: f32) -> f32 {
    ((height - REST) / count.max(1) as f32).clamp(CLOSE, STEP)
}

impl Entry {
    fn is_playing(&self) -> bool {
        matches!(self.goal, Goal::Song | Goal::Remote)
    }

    /// Stays the same while the entry does. Songs follow each other.
    fn id(&self) -> &str {
        match self.goal {
            Goal::Song => "song",
            Goal::Remote => "remote",
            _ => &self.name,
        }
    }
}

pub(super) fn library_icon(kind: &str) -> IconName {
    match kind {
        "movies" => IconName::Clapperboard,
        "tvshows" => IconName::Tv,
        "music" => IconName::Music,
        "livetv" => IconName::Radio,
        "books" => IconName::BookOpen,
        "homevideos" | "photos" => IconName::Image,
        "musicvideos" => IconName::ListVideo,
        "playlists" => IconName::ListMusic,
        "boxsets" => IconName::Layers,
        _ => IconName::Folder,
    }
}

fn home_of(entries: &[Entry]) -> usize {
    let is_home = |entry: &Entry| matches!(entry.goal, Goal::Shortcut("Home"));
    entries.iter().position(is_home).unwrap_or(0)
}

impl Desktop {
    /// The account, what plays, everything that scrolls, and the settings.
    pub(super) fn tv_entries(&self) -> Vec<Entry> {
        let entry = |icon, name: &str, goal, is_here| Entry {
            icon,
            name: name.to_owned(),
            goal,
            is_here,
        };
        let is_live = matches!(
            self.page,
            Page::LiveTv | Page::Guide(_) | Page::Recordings | Page::Timers(_)
        );
        let settings = self.store.get();
        let user = settings.active().map(|server| server.user_name.clone());
        let home = entry(
            IconName::House,
            t!("Home"),
            Goal::Shortcut("Home"),
            self.page == Page::Home,
        );
        let is_open = matches!(self.page, Page::Downloads(_));
        let downloads = entry(
            IconName::Download,
            t!("Downloads"),
            Goal::Shortcut("Downloads"),
            is_open,
        );
        let has_downloads = self.downloads.overview.has_any();
        let account = entry(IconName::CircleUser, &user.unwrap_or_default(), Goal::Account, false);
        let is_set = matches!(self.page, Page::Settings | Page::Themes | Page::Plugins);
        let set = entry(IconName::Settings, t!("Settings"), Goal::Shortcut("Settings"), is_set);
        let playing = [(self.tv_own_song(), Goal::Song), (self.tv_other_device(), Goal::Remote)];
        let playing = playing
            .into_iter()
            .filter_map(|(playing, goal)| Some(entry(IconName::Music, &playing?.name, goal, false)));
        let mut entries = vec![account];
        entries.extend(playing);
        if self.is_away() {
            // The rest needs the server.
            entries.extend([home, downloads, set]);
            return entries;
        }
        let is_search = matches!(self.page, Page::Search(_));
        let search = entry(IconName::Search, t!("Search"), Goal::Shortcut("Search"), is_search);
        entries.extend([search, home]);
        if self.group.is_some() {
            let is_here = self.page == Page::SyncPlay;
            entries.push(entry(IconName::Users, "SyncPlay", Goal::Shortcut("SyncPlay"), is_here));
        }
        for (id, name, kind) in &self.libraries {
            let options = browse::LibraryOptions {
                kind: kind.clone(),
                ..Default::default()
            };
            let is_here = match &self.page {
                Page::Library(open, ..) => open == id,
                _ => is_live && kind == "livetv",
            };
            let goal = Goal::Page(Page::Library(id.clone(), name.clone(), options));
            entries.push(entry(library_icon(kind), name, goal, is_here));
        }
        let has_live = self.libraries.iter().any(|(.., kind)| kind == "livetv");
        if self.policy.enable_live_tv_access && !has_live && !self.libraries.is_empty() {
            entries.push(entry(
                IconName::Radio,
                t!("Live TV"),
                Goal::Shortcut("Live TV"),
                is_live,
            ));
        }
        entries.push(entry(
            IconName::Heart,
            t!("Favorites"),
            Goal::Shortcut("Favorites"),
            self.page == Page::Favorites,
        ));
        for (name, route) in self.plugins.pages() {
            let page = Page::Custom(route.to_owned());
            let is_here = self.page == page;
            entries.push(entry(IconName::Puzzle, name, Goal::Page(page), is_here));
        }
        if has_downloads || is_open {
            entries.push(downloads);
        }
        entries.push(set);
        entries
    }

    /// Opens the menu on what plays, or on the page that is open.
    pub(super) fn tv_open_menu(&mut self) {
        let entries = self.tv_entries();
        let playing = entries.iter().position(Entry::is_playing);
        let at = playing.or_else(|| entries.iter().position(|entry| entry.is_here));
        self.tv_select_entry(at.unwrap_or_else(|| home_of(&entries)));
    }

    fn tv_select_entry(&mut self, at: usize) {
        let entries = self.tv_entries();
        let above = 1 + entries.iter().filter(|entry| entry.is_playing()).count();
        self.tv.menu = Some(at);
        self.tv.entry = entries.get(at).map(|entry| entry.id().to_owned()).unwrap_or_default();
        self.tv.entries.scroll_to_item(at.saturating_sub(above));
    }

    /// Keeps the selection on its entry when there are others now.
    pub(super) fn tv_keep_entry(&mut self) {
        let Some(at) = self.tv.menu else { return };
        let entries = self.tv_entries();
        let now = find(&entries, at, |entry| entry.id() == self.tv.entry);
        if now != Some(at) {
            if now.is_none() {
                // The music is over.
                self.tv_note_move();
            }
            self.tv_select_entry(now.unwrap_or_else(|| home_of(&entries)));
        }
    }

    pub(super) fn tv_menu_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.tv_keep_entry();
        if self.tv.is_late(key) {
            return true;
        }
        let at = self.tv.menu.unwrap_or(0);
        let last = self.tv_entries().len() - 1;
        match key {
            "up" => self.tv_select_entry(at.saturating_sub(1)),
            "down" => self.tv_select_entry((at + 1).min(last)),
            "enter" => self.tv_enter_entry(at, window, cx),
            "right" | "escape" => {
                self.tv.menu = None;
                // A page without anything to select has nothing but the menu.
                if key == "escape" && self.tv_form().is_some() && self.tv_is_empty() && self.tv_chips().is_empty() {
                    return self.tv_back(cx);
                }
            }
            _ => {}
        }
        true
    }

    fn tv_enter_entry(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.tv_entries().into_iter().nth(at) else {
            return;
        };
        self.tv.menu = None;
        match entry.goal {
            Goal::Account => self.tv_open_list(Kind::Account, cx),
            Goal::Song => self.tv_open_playing(true, cx),
            Goal::Remote => self.tv_open_playing(false, cx),
            Goal::Shortcut(name) => self.shortcut(name, window, cx),
            Goal::Page(page) => self.go(page, cx),
        }
    }

    pub(super) fn tv_face(&self, name: &str, size: f32) -> AnyElement {
        let face = div()
            .size(u(size))
            .flex_none()
            .rounded_full()
            .overflow_hidden()
            .bg(rgb(0x3c5a78))
            .text_color(white())
            .text_size(u(size * 0.4375))
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .items_center()
            .justify_center();
        match self.avatar.clone().and_then(|url| self.artwork(url)) {
            Some(image) => face.child(img(image).size_full().rounded_full().object_fit(ObjectFit::Cover)),
            None => {
                let letter = name.chars().next().unwrap_or('?');
                face.child(letter.to_uppercase().to_string())
            }
        }
        .into_any_element()
    }

    /// The one of the downloads shows how far the title is that loads.
    fn tv_entry_icon(&self, entry: &Entry) -> AnyElement {
        let progress = self.downloads.overview.progress.as_ref();
        match progress.filter(|_| matches!(entry.goal, Goal::Shortcut("Downloads"))) {
            Some(progress) => {
                let percent = progress.percent().unwrap_or_default() as f32;
                let arrow = Icon::new(IconName::ArrowDownToLine).size(u(22.));
                let ring = downloads::ring(percent, self.tv.paint.accent.into(), 0.18);
                ring.size(u(44.)).child(arrow).into_any_element()
            }
            None => Icon::new(entry.icon).size(u(44.)).into_any_element(),
        }
    }

    /// The icons of the menu while it is closed.
    pub(super) fn tv_rail(&self, cx: &mut Context<Self>) -> AnyElement {
        let paint = &self.tv.paint;
        let mut entries = self.tv_entries();
        entries.retain(|entry| !entry.is_playing());
        let step = step(entries.len() - 2, self.tv.window);
        let icon = |entry: &Entry| {
            let mark = div()
                .absolute()
                .left(u(14.))
                .top(u(20.))
                .w(u(6.))
                .h(u(32.))
                .rounded(u(3.))
                .bg(paint.accent);
            let glyph = div().text_color(paint.dim(0.62)).child(self.tv_entry_icon(entry));
            let glyph = self.styles.look(glyph, OPTION).border_0();
            div()
                .relative()
                .flex_none()
                .w(u(144.))
                .h(u(72.))
                .mb(u(step - 72.))
                .flex()
                .items_center()
                .justify_center()
                .child(glyph.when(entry.is_here, |d| d.text_color(paint.ink)))
                .when(entry.is_here, |d| d.child(mark))
        };
        let (account, rest) = entries.split_first().expect("the menu has fixed entries");
        let (settings, rest) = rest.split_last().expect("the menu has fixed entries");
        div()
            .size_full()
            .pt(u(54.))
            .pb(u(54.))
            .flex()
            .flex_col()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    app.tv_open_menu();
                    cx.notify();
                }),
            )
            .child(div().ml(u(40.)).mb(u(44.)).child(self.tv_face(&account.name, 64.)))
            .child(
                div()
                    .id("tv-rail")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.tv.entries)
                    .flex()
                    .flex_col()
                    .children(rest.iter().map(&icon)),
            )
            .child(icon(settings))
            .into_any_element()
    }

    pub(super) fn tv_menu(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let paint = &self.tv.paint;
        let entries = self.tv_entries();
        let playing = entries.iter().filter(|entry| entry.is_playing()).count();
        let height = self.tv.window - PLAYING * playing as f32;
        let step = step(entries.len() - 2 - playing, height);
        let selected = self.tv.menu;
        let settings = self.store.get();
        let server = settings.active().map(|server| server.name.clone()).unwrap_or_default();
        let row = |n: usize, height: f32| {
            div()
                .h(u(height))
                .flex_none()
                .rounded(u(height / 2.))
                .flex()
                .items_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _, window, cx| {
                        app.tv_enter_entry(n, window, cx);
                        cx.notify();
                    }),
                )
        };
        let option = |n: usize, entry: &Entry| {
            let is_selected = selected == Some(n);
            let look = if entry.is_here { OPEN_OPTION } else { OPTION };
            let line = row(n, 72.)
                .mb(u(step - 72.))
                .px(u(28.))
                .gap(u(28.))
                .text_size(u(30.))
                .line_height(u(42.))
                .text_color(paint.dim(0.8));
            let line = self.styles.look(line, look).rounded(u(36.));
            let line = button(if entry.is_here { calm(line, paint) } else { line }, paint, is_selected);
            line.child(self.tv_entry_icon(entry))
                .child(div().flex_1().min_w_0().truncate().child(entry.name.clone()))
        };
        let song = |n: usize, entry: &Entry| {
            let is_selected = selected == Some(n);
            let known = match entry.goal {
                Goal::Song => self.tv_own_song(),
                _ => self.tv_other_device(),
            }?;
            let line = row(n, 88.)
                .mb(u(PLAYING - 88.))
                .px(u(20.))
                .gap(u(22.))
                .text_size(u(30.))
                .line_height(u(36.))
                .text_color(paint.dim(0.8));
            let line = self.styles.look(line, OPTION).rounded(u(44.));
            let about = div().truncate().text_size(u(22.)).line_height(u(28.));
            let about = about.font_weight(FontWeight::NORMAL).text_color(if is_selected {
                paint.on_fill.opacity(0.78)
            } else {
                paint.dim(0.55)
            });
            let name = div().truncate().child(known.name.clone());
            let has_about = !known.about.is_empty();
            let words = div().flex_1().min_w_0().child(name);
            let words = words.when(has_about, |d| d.child(about.child(known.about.clone())));
            let line = button(line, paint, is_selected).child(self.tv_small_cover(&known, 60., 8., window));
            Some(line.child(words))
        };
        let (account, rest) = entries.split_first().expect("the menu has fixed entries");
        let (last, rest) = rest.split_last().expect("the menu has fixed entries");
        let (songs, rest) = rest.split_at(playing);
        let songs = songs.iter().enumerate().filter_map(|(n, entry)| song(n + 1, entry));
        let is_account = selected == Some(0);
        let names = div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .truncate()
                    .text_size(u(28.))
                    .line_height(u(38.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(account.name.clone()),
            )
            .child(
                div()
                    .truncate()
                    .text_size(u(24.))
                    .line_height(u(33.))
                    .text_color(if is_account {
                        paint.on_fill.opacity(0.7)
                    } else {
                        paint.dim(0.5)
                    })
                    .child(server),
            );
        let drawer = self
            .styles
            .look(div().size_full().px(u(32.)).flex().flex_col(), "mainDrawer drawer-open");
        let drawer = over(drawer, paint);
        div()
            .absolute()
            .left_0()
            .top_0()
            .w(u(470.))
            .h_full()
            .occlude()
            .bg(paint.panel())
            .shadow(vec![BoxShadow {
                offset: point(px(0.), px(0.)),
                blur_radius: window.rem_size() * 2.,
                spread_radius: px(0.),
                color: black().opacity(0.8),
                inset: false,
            }])
            .child(
                drawer
                    .child(
                        button(row(0, 88.), paint, is_account)
                            .mt(u(46.))
                            .mb(u(29.))
                            .px(u(12.))
                            .gap(u(24.))
                            .child(self.tv_face(&account.name, 64.))
                            .child(names),
                    )
                    .children(songs)
                    .child(
                        div()
                            .id("tv-menu")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.tv.entries)
                            .flex()
                            .flex_col()
                            .children(rest.iter().enumerate().map(|(n, entry)| option(n + 1 + playing, entry))),
                    )
                    .child(option(entries.len() - 1, last).mt(u(8.)).mb(u(54.))),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{super::card::ICONS, CLOSE, REST, STEP, library_icon, step};
    use crate::{AssetSource, ClientAssets};

    #[test]
    fn many_entries_move_closer_together() {
        // The height of the screen at a scale of 85% and at 100%.
        let [small, usual] = [1270., 1080.];
        assert_eq!(step(5, small), STEP);
        assert!((13. * step(13, small) - (small - REST)).abs() < 1. && step(13, small) > CLOSE);
        assert_eq!(step(13, usual), CLOSE);
    }

    #[test]
    fn every_icon_is_in_the_app() {
        let kinds = [
            "movies",
            "tvshows",
            "music",
            "livetv",
            "books",
            "photos",
            "musicvideos",
            "playlists",
            "boxsets",
            "",
        ];
        for icon in kinds.map(library_icon).into_iter().chain(ICONS.iter().copied()) {
            assert!(ClientAssets.load(&icon.path()).unwrap().is_some(), "{}", icon.path());
        }
    }
}
