use super::*;
use browse::{HomeEdit, ProfileEdit};
use gpui_kit::component::{
    Disableable, Icon, WindowExt,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    checkbox::Checkbox,
    input::Input,
    menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
    switch::Switch,
};
use jfc_core::api::{ImageKind, ImageOptions};
use jfc_core::quality::version_labels;
use jfc_core::store::{EpisodeArtwork, OriginalTitle, Placement};
use manage::Picked;
use player::{LET_GO, chosen_track, track_lines};

use gpui_kit::assets::IconName;

/// How far outside the window cards are built, in rems.
const NEARBY: f32 = 19.;
pub(super) const SHORTCUTS: &[(&str, IconName, Placement)] = &[
    (texts!("Home"), IconName::House, Placement::Text),
    (texts!("Favorites"), IconName::Star, Placement::Text),
    (texts!("Playlists"), IconName::ListMusic, Placement::Menu),
    (texts!("Themes"), IconName::Palette, Placement::Text),
    (texts!("Plugins"), IconName::Puzzle, Placement::Text),
    (texts!("Settings"), IconName::Settings, Placement::Text),
    (texts!("Client Settings"), IconName::MonitorCog, Placement::Menu),
    (texts!("Play on"), IconName::Cast, Placement::BesideAvatar),
    // Android has no windows.
    #[cfg(not(mobile))]
    (texts!("Fullscreen"), IconName::Maximize, Placement::BesideAvatar),
    (texts!("Search"), IconName::Search, Placement::BesideAvatar),
];

/// What the settings say about a button of the header.
fn shortcut_about(label: &str) -> &'static str {
    match label {
        "Home" => t!("The page that the app starts with."),
        "Favorites" => t!("The titles that you have marked with a star."),
        "Playlists" => t!("Your own lists of films, episodes and songs."),
        "Themes" => t!("Themes change how the app looks."),
        "Plugins" => t!("Plugins add new things to the app."),
        "Settings" => t!("The settings, starting with Playback."),
        "Client Settings" => t!("The settings, starting with this page."),
        "Play on" => t!("Plays on another device that is signed in."),
        "Fullscreen" => t!("Fills the screen with the app."),
        "Search" => t!("Finds titles and people in all libraries."),
        _ => "",
    }
}

/// What the settings say about a row of Home.
pub(super) fn section_about(key: &str) -> &'static str {
    match key {
        "views" => t!("Your libraries."),
        "resume" => t!("Films and episodes that you have started."),
        "resume_audio" => t!("Songs and audiobooks that you have started."),
        "resume_book" => t!("Books that you have started."),
        "live_tv" => t!("What your TV channels show at the moment."),
        "next_up" => t!("The next episode of every show that you watch."),
        "latest" => t!("The new titles of every library."),
        "active_recordings" => t!("What the server records at the moment."),
        _ => "",
    }
}

/// What can be hidden on the page of an episode.
pub(super) const EPISODE_INFO: [&str; 12] = [
    texts!("Season and episode"),
    texts!("Release date"),
    texts!("Runtime"),
    texts!("Ends at"),
    texts!("Age rating"),
    texts!("Rating"),
    texts!("Directors"),
    texts!("Studios"),
    texts!("Tags"),
    texts!("Genres"),
    texts!("Description"),
    texts!("Provider links"),
];

fn placement(ui: &jfc_core::store::Ui, label: &str, default: Placement) -> Placement {
    match (label, ui.header.get(label).copied().unwrap_or(default)) {
        ("Home", Placement::Menu | Placement::Hidden | Placement::BesideAvatar) | ("Settings", Placement::Hidden) => {
            Placement::Icon
        }
        (_, value) => value,
    }
}

pub(super) fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    painted_button(Part::Raised, id, label)
}

/// A button that a theme paints like this part.
pub(super) fn painted_button(part: Part, id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    let button = match part {
        Part::Play => bare_button(id).bg(accent(0x007da5)).text_color(on_accent(0xffffff)),
        _ => bare_button(id).bg(raise(0x292929)),
    };
    let button = part.dress(button).child(label.into());
    button.hover(move |s| part.hover(s.bg(raise_more(0x404040)).text_color(ink(0xffffff))))
}

/// The button that a page or a dialog is for. `own` is its color without a theme.
pub(super) fn main_button(id: impl Into<ElementId>, label: impl Into<SharedString>, own: u32) -> Stateful<Div> {
    let button = Part::Submit.dress(bare_button(id).bg(accent(own))).child(label.into());
    button.hover(|s| Part::Submit.hover(s.bg(raise_more(0x404040)).text_color(ink(0xffffff))))
}

/// A button that deletes something. It is red with every theme.
pub(super) fn delete_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    let button = Part::Raised.on(bare_button(id)).bg(rgb(0x8f2d2d)).child(label.into());
    let is_plain = look::now().is_plain();
    let button = button.when(!is_plain, |d| d.text_color(white()));
    button.hover(|s| match is_plain {
        true => s.bg(raise_more(0x404040)).text_color(ink(0xffffff)),
        // Below a pointer that rests the ground changes at once, and the words only when it moves.
        false => s.bg(rgb(0xa83a3a)),
    })
}

/// A box with words next to it. The library gives them the color of its menus, which a theme can have like paper on a dark
/// page.
pub(super) fn check_box(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Checkbox {
    let (own, label) = (Checkbox::new(id), label.into());
    if look::now().has_paper() {
        let words = div().text_color(ink(0xf6f6f6)).child(label.clone());
        own.accessibility_label(label).child(words)
    } else {
        own.label(label)
    }
}

/// The same without any color and without words.
fn bare_button(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h_10()
        .px_4()
        .rounded_md()
        .cursor_pointer()
}

/// One line of a list at the side.
pub(super) fn section_button(id: impl Into<ElementId>, label: &'static str, is_open: bool) -> Stateful<Div> {
    let part = if is_open { Part::DrawerLineOn } else { Part::DrawerLine };
    let line = bare_button(id).justify_start();
    let line = line.when(is_open, |line| line.bg(veil(0x88888844)));
    let line = part.dress(line).child(label);
    line.hover(move |s| part.hover(s.bg(raise_more(0x404040)).text_color(ink(0xffffff))))
}

/// The main button of the page to sign in.
fn sign_in_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    let button = bare_button(id)
        .mt_3()
        .bg(accent(0x008cbf))
        .text_color(on_accent(0xf6f6f6));
    let button = Part::SignInButton.dress(button).child(label);
    button.hover(|s| Part::SignInButton.hover(s.bg(raise_more(0x404040)).text_color(ink(0xffffff))))
}

/// A round button of a list of which one is on.
fn tab_button(id: impl Into<ElementId>, label: impl Into<SharedString>, is_on: bool) -> Stateful<Div> {
    let button = bare_button(id)
        .rounded_full()
        .bg(transparent_black())
        .child(label.into());
    let button = if is_on {
        button.bg(accent(0x007da5)).text_color(on_accent(0xf6f6f6))
    } else {
        button
    };
    button.hover(|s| s.bg(raise_more(0x404040)).text_color(ink(0xffffff)))
}

/// The same for a letter next to a library.
fn letter_button(id: impl Into<ElementId>, label: impl Into<SharedString>, is_on: bool) -> Stateful<Div> {
    let part = if is_on { Part::LetterOn } else { Part::Letter };
    part.on(tab_button(id, label, is_on)).rounded_full()
}

fn more_style(ink: Hsla, cx: &App) -> ButtonCustomVariant {
    let highlight = ink.opacity(f32::from(0x29_u8) / 255.);
    ButtonCustomVariant::new(cx)
        .foreground(ink)
        .hover(highlight)
        .active(highlight)
}

/// The menu scrolls if the window is too low for it, like a phone on its side.
fn fitted(menu: PopupMenu, window: &Window) -> PopupMenu {
    // The bars of the system and the camera are over the edges of the window.
    let safe_area = window.insets().safe_area;
    let height = window.viewport_size().height - safe_area.top - safe_area.bottom;
    menu.scrollable(true).max_h(height - px(16.))
}

/// The card at the top of the page, by its row and its place there, and how much of it is hidden.
#[derive(Default)]
pub(super) struct TopCard {
    at: Option<(usize, usize)>,
    hidden: f32,
    /// The window and the page had this width and were scrolled this far.
    width: Pixels,
    offset: Pixels,
}

/// "4K HDR", or nothing if the video is neither.
fn best_quality(video: &jfc_core::api::MediaStream) -> Option<&'static str> {
    let size = video.width.zip(video.height);
    let is_4k = size.is_some_and(|(width, height)| tv::is_4k(width, height));
    match (is_4k, video.video_range.as_deref() == Some("HDR")) {
        (true, true) => Some("4K HDR"),
        (true, false) => Some("4K"),
        (false, true) => Some("HDR"),
        (false, false) => None,
    }
}

/// Whether the row "Episodes" on the page of a show has the `next` one.
fn has_season(rows: &[(String, Vec<Item>)], next: Option<&String>) -> bool {
    let is_next = |episode: &Item| Some(&episode.id) == next;
    let mut rows = rows.iter().filter(|(name, _)| name == "Episodes");
    rows.any(|(_, episodes)| next.is_none() || episodes.iter().any(is_next))
}

/// The line below the name of a title that is not an episode. The name of a season says nothing without its show, except
/// on the page of that show.
fn detail(item: &Item, tab: &str, is_show: bool) -> Option<String> {
    if matches!(tab, "Songs" | "Albums") && item.album_artist.is_some() {
        return item.album_artist.clone();
    }
    match item.kind.as_str() {
        "Series" => browse::series_caption(item),
        "Season" if !is_show => item.series_name.clone(),
        _ => item.production_year.map(|year| year.to_string()),
    }
}

/// Whether a card of a row that scrolls is behind the next screen, or more than its width before this one. `view` is
/// the place of the row, `offset` how far it is scrolled, and `screen` how wide the window is.
fn is_far(card: Bounds<Pixels>, offset: Pixels, view: Bounds<Pixels>, screen: Pixels) -> bool {
    let left = card.left() + offset;
    left > view.left() + screen * 2. || left + card.size.width * 2. < view.left()
}

/// None if something else is at the top.
fn top_card(cards: &[Bounds<Pixels>], top: Pixels) -> Option<(usize, f32)> {
    let n = cards.iter().position(|card| card.bottom() > top)?;
    let hidden = (top - cards[n].top()) / cards[n].size.height;
    (hidden > -0.5).then_some((n, hidden))
}

fn icon(part: Part, id: &'static str, glyph: &'static str) -> Stateful<Div> {
    let symbol = if cfg!(windows) {
        glyph
    } else {
        match id {
            "back" => "←",
            "previous" => "‹",
            "next" => "›",
            "search" => "🔍",
            "fullscreen" => "⛶",
            _ => glyph,
        }
    };
    round_button(part, id)
        .child(symbol)
        .when(cfg!(windows), |d| d.font_family("Segoe MDL2 Assets"))
        .text_lg()
        .w_10()
}

/// A button without a ground of its own, that shows only a sign.
pub(super) fn round_button(part: Part, id: impl Into<ElementId>) -> Stateful<Div> {
    let button = bare_button(id).rounded_full().px_0().bg(transparent_black());
    let button = part.dress(button);
    button.hover(move |s| part.hover(s.bg(raise_more(0x404040)).text_color(ink(0xffffff))))
}

/// The logo of the app with this side.
pub(super) fn logo(side: Pixels, window: &mut Window, cx: &mut App) -> Arc<RenderImage> {
    let side = (f32::from(side) * window.scale_factor()).round() as i32;
    let logo = window.use_keyed_state(("brand", side as usize), cx, move |_, cx| {
        let renderer = cx.svg_renderer();
        let svg = renderer
            .parse_svg(include_bytes!("../assets/kasafin.svg"))
            .expect("Kasafin SVG");
        renderer
            .render_parsed(&svg, SvgSize::ExactSize(size(DevicePixels(side), DevicePixels(side))))
            .expect("Kasafin icon")
    });
    logo.read(cx).clone()
}

fn brand(window: &mut Window, cx: &mut App, name: &str) -> Div {
    let logo = logo(window.rem_size() * 2.25, window, cx);
    div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(img(logo).size_9().flex_shrink_0())
        .child(div().min_w_0().truncate().child(name.to_owned()))
        .text_lg()
        .font_weight(FontWeight::SEMIBOLD)
}

/// Builds its content only for the visible part of the window and what is close to it, because a page can have
/// hundreds of cards. The content learns whether it is visible. For a card of the next screen only `ask` runs.
fn near(
    build: impl FnOnce(bool, &mut App) -> AnyElement + 'static,
    ask: impl FnOnce(f32, &mut App) + 'static,
) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let view = Bounds::new(Point::default(), window.viewport_size());
            let close = window.rem_size() * NEARBY;
            if !view.dilate(close).intersects(&bounds) {
                if let Some(distance) = distance(bounds, view.size, close) {
                    ask(distance, cx);
                }
                return None;
            }
            let is_visible = view.intersects(&bounds) && window.content_mask().bounds.intersects(&bounds);
            let mut content = build(is_visible, cx);
            content.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
            Some(content)
        },
        |_, content, window, cx| {
            if let Some(mut content) = content {
                content.paint(window, cx);
            }
        },
    )
    .size_full()
}

/// How many screens away something is, if it is on the next one, further down or to the right, or no more than `close`
/// away.
fn distance(bounds: Bounds<Pixels>, view: Size<Pixels>, close: Pixels) -> Option<f32> {
    let next = Bounds::new(Point::default(), view.map(|side| side * 2.));
    let view = Bounds::new(Point::default(), view);
    (next.intersects(&bounds) || view.dilate(close).intersects(&bounds)).then(|| {
        let (from, to) = (bounds.origin - view.bottom_right(), view.origin - bounds.bottom_right());
        from.x.max(to.x).max(px(0.)) / view.size.width + from.y.max(to.y).max(px(0.)) / view.size.height
    })
}

impl Desktop {
    pub(super) fn shortcut(&mut self, label: &str, window: &mut Window, cx: &mut Context<Self>) {
        if is_tv() && self.client.is_none() {
            // A remote has keys for these, also on the page to sign in.
            return;
        }
        if is_tv() {
            // The keyboard belongs to a field of the page before.
            self.focus.focus(window, cx);
        }
        if self.phone_shortcut(label, cx) {
            return;
        }
        match label {
            "Home" => self.go(Page::Home, cx),
            "Admin Panel" if self.policy.is_administrator => {
                self.go(Page::Admin(if is_tv() { "Sessions" } else { "Overview" }), cx);
            }
            "SyncPlay" if self.policy.sync_play_access != "None" => self.go(Page::SyncPlay, cx),
            "Live TV" if self.policy.enable_live_tv_access => self.go(live_page(), cx),
            "Favorites" => self.go(Page::Favorites, cx),
            "Playlists" => self.go(Page::Playlists, cx),
            "Themes" => self.go(Page::Themes, cx),
            "Downloads" => self.go(Page::Downloads(None), cx),
            "Plugins" => self.go(Page::Plugins, cx),
            "Settings" | "Client Settings" | "Profile" => {
                self.section = match label {
                    "Profile" => SettingsSection::Profile,
                    "Client Settings" => SettingsSection::Header,
                    _ => {
                        self.load_audio_devices(cx);
                        SettingsSection::Playback
                    }
                };
                self.go(Page::Settings, cx);
            }
            "Search" => {
                if !matches!(self.page, Page::Search(_)) {
                    self.go(Page::Search(self.search.read(cx).value().trim().to_owned()), cx);
                }
                if is_tv() {
                    return self.tv_start_search(window, cx);
                }
                self.search.read(cx).focus_handle(cx).focus(window, cx);
            }
            "Play on" if is_tv() && !self.watching() => self.tv_show_devices(cx),
            "Play on" => self.run_task(
                cx,
                |client| remote::devices(&client),
                |app, devices, _| app.media_dialog = Some(media::Dialog::Devices(devices)),
            ),
            "Fullscreen" => {
                window.toggle_fullscreen();
                cx.notify();
            }
            "Select Server" | "Sign Out" => {
                if let Some(video) = &mut self.video {
                    video.key("stop", window);
                }
                self.group = None;
                self.remote = None;
                self.target = None;
                self.plugins.session(None);
                self.send_settings(cx);
                let leave = self.leave_downloads();
                let logout = label == "Sign Out";
                let sync = self.home_sync.take();
                if let Some(client) = self.client.take() {
                    cx.background_spawn(async move {
                        if let Some(sync) = sync {
                            sync.await;
                        }
                        leave(&client);
                        if logout {
                            let _ = client.logout();
                        }
                    })
                    .detach();
                }
                self.store.update(|s| {
                    let id = s.active_server.take();
                    if logout {
                        s.servers.retain(|v| Some(&v.id) != id.as_ref());
                    }
                });
                self.avatar = None;
                self.policy = Default::default();
                self.libraries.clear();
                self.home.libraries.clear();
                self.search.update(cx, |field, cx| field.set_value("", window, cx));
                self.go(Page::Home, cx);
                self.find_servers(cx);
            }
            "Exit Application" => window.remove_window(),
            _ => {}
        }
    }

    fn library_settings(&self, cx: &Context<Self>) -> Div {
        let libraries = &self.home.libraries;
        let list = div().flex().flex_col().gap_2();
        let about = t!("My Media shows a library on Home, Latest the row with its new titles.");
        let list = list
            .child(headed(Part::FormHeading, div().mt_5().text_lg(), t!("Libraries")))
            .child(div().mb_1().text_xs().opacity(faint(0.62)).child(about));
        let rows = libraries.iter().enumerate().map(|(i, library)| {
            let name = div().flex_1().min_w_24().truncate().child(library.name.clone());
            let id = library.id.clone();
            let my_media = Switch::new(format!("{id}-my-media"))
                .label(t!("My Media"))
                .checked(library.my_media)
                .on_click(cx.listener(move |app, shown, _, cx| {
                    app.sync_home(Some(ProfileEdit::MyMedia(id.clone(), *shown)), cx);
                }));
            let id = library.id.clone();
            let latest = Switch::new(format!("{id}-latest"))
                .label(t!("Latest"))
                .checked(library.latest == Some(true))
                .disabled(!library.my_media || library.latest.is_none())
                .on_click(cx.listener(move |app, shown, _, cx| {
                    app.sync_home(Some(ProfileEdit::Latest(id.clone(), *shown)), cx);
                }));
            let latest = div().when(library.latest.is_none(), |d| d.invisible()).child(latest);
            // On a phone the switches go below the name.
            let row = div().flex().flex_wrap().items_center().gap_2();
            row.child(name.when(!library.my_media, |d| d.opacity(0.5)))
                .children(
                    [
                        ("up", IconName::ArrowUp, i.wrapping_sub(1)),
                        ("down", IconName::ArrowDown, i + 1),
                    ]
                    .map(|(name, glyph, to)| {
                        let other = libraries.get(to).map(|other| (library.id.clone(), other.id.clone()));
                        Button::new(format!("{}-{name}", library.id))
                            .ghost()
                            .icon(Icon::new(glyph))
                            .disabled(other.is_none())
                            .on_click(cx.listener(move |app, _, _, cx| {
                                let edit = other.clone().map(|(a, b)| ProfileEdit::SwapLibraries(a, b));
                                app.sync_home(edit, cx);
                            }))
                    }),
                )
                .child(div().flex().flex_wrap().gap_2().child(my_media).child(latest))
        });
        let hide = Switch::new("hide-watched").checked(self.home.hide_watched);
        let hide = hide.on_click(cx.listener(|app, hide, _, cx| {
            app.sync_home(Some(ProfileEdit::HideWatched(*hide)), cx);
        }));
        let hide_name = Self::setting_name(t!("Hide watched items in Latest"), t!("For the rows with what is new."));
        list.children(rows)
            .child(div().flex().items_center().gap_2().child(hide_name).child(hide))
    }

    pub(super) fn library_profile(&self) -> &str {
        self.cache_dir.file_name().and_then(|s| s.to_str()).unwrap_or_default()
    }

    fn series_link(label: Div, item: &Item, secondary: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(id) = item.series_id.clone().filter(|id| !id.is_empty() && id != &item.id) else {
            return label.into_any_element();
        };
        label
            .id("series-link")
            .cursor_pointer()
            .hover(move |d| d.text_color(ink(if secondary { 0xd3d3d3 } else { 0xffffff })))
            .on_click(cx.listener(move |app, _, _, cx| {
                cx.stop_propagation();
                app.open(id.clone(), cx);
            }))
            .into_any_element()
    }

    pub(super) fn change_scale(&mut self, delta: i16, window: &Window, cx: &mut Context<Self>) {
        self.store.update(|s| {
            let current = interface_scale(&s.ui, window.viewport_size());
            s.ui.scale = if delta == 0 {
                100
            } else {
                current.saturating_add_signed(delta).clamp(75, 200)
            };
            s.ui.auto_scale = false;
        });
        apply_scale(&self.store.get().ui, window, cx);
        cx.notify();
    }

    pub(super) fn artwork(&self, url: String) -> Option<Arc<Image>> {
        if let Some(image) = self.images.get(&url) {
            return image.clone();
        }
        self.requests.borrow_mut().visible.push(url);
        None
    }

    pub(super) fn image_frame(&self, frame: Div, url: String, round: bool) -> Div {
        match self.images.get(&url) {
            Some(Some(image)) => frame.bg(transparent_black()).child(
                img(image.clone())
                    .size_full()
                    .rounded_md()
                    .when(self.styles.elegant, |i| i.rounded_xl())
                    .map(|i| Part::CardImage.at(self.place()).round(i))
                    .when(round, |i| i.rounded_full())
                    .object_fit(ObjectFit::Cover),
            ),
            Some(None) => frame,
            None => {
                let requests = self.requests.clone();
                frame.child(
                    canvas(
                        move |bounds, window, _| {
                            let viewport = Bounds::new(Point::default(), window.viewport_size());
                            if viewport.intersects(&bounds) && window.content_mask().bounds.intersects(&bounds) {
                                requests.borrow_mut().visible.push(url);
                            } else if let Some(distance) = distance(bounds, viewport.size, window.rem_size() * NEARBY) {
                                let url: Arc<str> = url.into();
                                let mut requests = requests.borrow_mut();
                                requests.built.insert(url.clone());
                                requests.nearby.push((distance, url));
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0()
                    .size_full(),
                )
            }
        }
    }

    pub(super) fn detail_url(&self, id: &str, tag: &str, kind: ImageKind, width: u32) -> Option<String> {
        let format = if matches!(kind, ImageKind::Logo) { "Png" } else { "Jpg" };
        self.client
            .as_ref()?
            .image_url(
                id,
                kind,
                &ImageOptions {
                    tag: Some(tag.into()),
                    max_width: Some(width),
                    format: Some(format.into()),
                    ..Default::default()
                },
            )
            .ok()
    }

    /// Whether the page of a title has a button for its trailers.
    pub(super) fn has_trailer(item: &Item) -> bool {
        let is_on_web = has_browser() && browse::web_trailers(item).next().is_some();
        // The page of a phone has room for the one of a show too.
        (item.kind == "Movie" || phone::is_phone()) && (item.local_trailer_count > 0 || is_on_web)
    }

    /// Whether the buttons of the title have just made room for the trailer. A click then was meant for what stood there
    /// before.
    pub(super) fn has_moved_buttons(&self) -> bool {
        const TIME: Duration = Duration::from_millis(500);
        self.trailer_came.is_some_and(|at| at.elapsed() < TIME)
    }

    /// Makes the song that plays a favorite, or takes that back.
    pub(super) fn change_favorite_song(&mut self, cx: &mut Context<Self>) {
        let video = self.video.as_ref();
        let song = video.and_then(|video| Some((video.track.as_ref()?.id.clone(), video.is_favorite_song()?)));
        if let Some((id, is_favorite)) = song {
            self.change_flag(id, true, !is_favorite, cx);
        }
    }

    pub(super) fn change_flag(&mut self, id: String, favorite: bool, value: bool, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        if self.is_away() && self.mark_here(&id, favorite, value, cx) {
            return;
        }
        let target = id.clone();
        let profile = self.cache_dir.clone();
        let downloads = self.downloads.watch();
        let task = cx.background_spawn(async move {
            let result = if favorite {
                client.set_favorite(&target, value)
            } else {
                client.set_played(&target, value)
            };
            let store = downloads.and_then(|downloads| downloads.store());
            let has_lost = |error| store.is_some_and(|store| store.has_lost(&client, error));
            let is_lost = result.as_ref().err().is_some_and(has_lost);
            (result, is_lost)
        });
        cx.spawn(async move |this, cx| {
            let (result, is_lost) = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.client.is_none() || !Arc::ptr_eq(&profile, &app.cache_dir) {
                    return;
                }
                match result {
                    Ok(data) => {
                        app.set_marks(vec![UserData {
                            item_id: id.clone(),
                            ..data
                        }]);
                        let opened = app
                            .tv_opened()
                            .filter(|item| matches!(item.kind.as_str(), "Season" | "Series"));
                        if let Some(is_opened) = opened.map(|item| item.id == id).filter(|_| !favorite) {
                            if is_opened && !app.loading {
                                app.refresh(cx);
                            } else {
                                // Another episode can come next.
                                app.live_soon();
                            }
                        }
                    }
                    Err(_) if is_lost && app.lose_server() && app.mark_here(&id, favorite, value, cx) => {}
                    // The page with the message is behind the player.
                    Err(e) => match app.video.as_mut().filter(|video| !video.minimized) {
                        Some(video) => video.notice = Some((Instant::now(), e.to_string())),
                        None => app.notice = e.to_string(),
                    },
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The address of the picture on a card.
    pub(super) fn picture_url(&self, item: &Item, wide: bool) -> Option<String> {
        let client = self.client.as_ref()?;
        let preference = self.store.get().ui.episode_artwork;
        [preference, EpisodeArtwork::Still]
            .into_iter()
            .filter_map(|mode| browse::artwork(client, item, wide, mode))
            .filter(|_| item.kind != "Season" || item.image_tags.contains_key("Primary"))
            .chain(
                (item.kind == "Season")
                    .then(|| {
                        let id = item.series_id.as_deref().or(item.parent_id.as_deref())?;
                        client
                            .image_url(
                                id,
                                ImageKind::Primary,
                                &ImageOptions {
                                    max_width: Some(360),
                                    tag: item.series_primary_image_tag.clone(),
                                    format: Some("Jpg".into()),
                                    quality: Some(88),
                                    ..Default::default()
                                },
                            )
                            .ok()
                    })
                    .flatten(),
            )
            .find(|url| !matches!(self.images.get(url), Some(None)))
    }

    /// Asks for the picture of a card that is not built yet.
    pub(super) fn ask_for(&self, card: (usize, usize), wide: bool, distance: f32) {
        let mut requests = self.requests.borrow_mut();
        if requests.done.contains(&card) {
            return;
        }
        let item = self.content.rows.get(card.0).and_then(|(_, items)| items.get(card.1));
        let url = item.and_then(|item| self.picture_url(item, wide));
        if let Some(url) = url.filter(|url| !self.images.contains_key(url)) {
            requests.nearby.push((distance, url.into()));
        } else {
            requests.done.insert(card);
        }
    }

    /// How many titles in it are not watched yet, or whether it was watched.
    fn watched(item: &Item) -> (Option<i64>, bool) {
        let eligible = item.kind != "Program"
            && (matches!(item.kind.as_str(), "Season" | "Series" | "BoxSet" | "Folder")
                || item.media_type == "Book"
                || (item.media_type == "Video" && item.kind != "TvChannel")
                || (item.media_type == "Audio" && item.kind == "AudioBook"));
        let count = item.user_data.unplayed_item_count.filter(|n| eligible && *n > 0);
        let played = eligible
            && count.is_none()
            && (item.user_data.played || item.user_data.played_percentage.is_some_and(|p| p >= 100.));
        (count, played)
    }

    pub(super) fn has_card_menu(item: &Item) -> bool {
        item.playlist_item_id.is_some()
            || matches!(
                item.kind.as_str(),
                "Season"
                    | "Episode"
                    | "Series"
                    | "Movie"
                    | "Playlist"
                    | "Audio"
                    | "MusicAlbum"
                    | "Trailer"
                    | "Video"
                    | "MusicVideo"
            )
    }

    /// The menu of a card. With the marks it also has what the other buttons on the card do, for a finger.
    fn card_menu(menu: PopupMenu, app: &WeakEntity<Self>, at: (usize, usize), with_marks: bool, cx: &App) -> PopupMenu {
        let Some(this) = app.upgrade() else { return menu };
        let this = this.read(cx);
        let Some(item) = this.media_item(Some(at)) else {
            return menu;
        };
        let is_selected = this.selected_items.iter().any(|m| m.id == item.id);
        let offered = this.available(item, Self::media_actions(item, is_selected, false));
        let mut menu = Self::media_menu(menu, app.clone(), &item.id, Some(at), &offered);
        if with_marks {
            menu = menu.separator();
            for (is_favorite, is_on, icon, names) in [
                (
                    true,
                    item.user_data.is_favorite,
                    if item.user_data.is_favorite {
                        IconName::StarFill
                    } else {
                        IconName::Star
                    },
                    [t!("Add to favorites"), t!("Remove from favorites")],
                ),
                (
                    false,
                    Self::watched(item).1,
                    IconName::Check,
                    [t!("Mark watched"), t!("Mark unwatched")],
                ),
            ] {
                if !is_favorite && !tv::has_mark(item) {
                    continue;
                }
                let (app, id) = (app.clone(), item.id.clone());
                let entry = PopupMenuItem::new(names[usize::from(is_on)]).icon(icon);
                menu = menu.item(entry.on_click(move |_, _, cx| {
                    let _ = app.update(cx, |app, cx| app.change_flag(id.clone(), is_favorite, !is_on, cx));
                }));
            }
        }
        let manage = this.manage_actions(std::slice::from_ref(item), true);
        menu = Self::manage_menu(menu, app.clone(), &item.id, Some(at), &manage);
        let playlist = this.content.item.as_ref();
        let playlist = playlist.filter(|open| open.kind == "Playlist" && !this.is_away());
        let Some(entry) = playlist.and(item.playlist_item_id.as_ref()) else {
            return menu;
        };
        menu = menu.separator();
        for (label, direction) in [
            (texts!("Move up"), -1),
            (texts!("Move down"), 1),
            (texts!("Remove from playlist"), 0),
        ] {
            if at.1 == 0 && direction < 0 {
                continue;
            }
            let (app, entry) = (app.clone(), entry.clone());
            menu = menu.item(PopupMenuItem::new(t(label)).on_click(move |_, _, cx| {
                let _ = app.update(cx, |app, cx| app.phone_step_entry(&entry, direction, cx));
            }));
        }
        menu
    }

    /// Plays a title of the page at once, from where the user has stopped if the settings say so.
    pub(super) fn quick_play(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut titles = self.content.rows.iter().flat_map(|(_, items)| items);
        let Some(media) = titles.find(|item| item.id == id).cloned() else {
            return;
        };
        self.with_marks(media, window, cx, |app, media, window, cx| {
            let settings = app.store.get();
            let start = if settings.ui.resume_quick_play {
                settings.playback.resume_from(media.resume_position().max(0.))
            } else {
                0.
            };
            let options = PlayOptions {
                start,
                ..Default::default()
            };
            app.play_queue(vec![media], options, window, cx);
        });
    }

    pub(super) fn picture(&mut self, item: &Item, wide: bool, card: Option<(usize, usize, &mut Context<Self>)>) -> Div {
        let place = self.place();
        let mut frame = div()
            .relative()
            .size_full()
            .bg(raise(0x252a31))
            .overflow_hidden()
            .rounded_md()
            .when(self.styles.elegant, |d| d.rounded_xl());

        if let Some(url) = self.picture_url(item, wide) {
            frame = self.image_frame(Part::CardImage.at(place).on(frame), url, false);
        } else {
            frame = Part::CardImage.at(place).round(Part::CardSign.at(place).dress(frame));
        }
        let (count, played) = Self::watched(item);
        if card.is_some() {
            frame = frame.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_md()
                    .when(self.styles.elegant, |d| d.rounded_xl())
                    .map(|d| Part::CardImage.at(place).round(d))
                    .group_hover("media-card", |d| d.bg(veil(0xffffff12))),
            );
        }
        if let Some((row, column, cx)) = card
            && Self::has_card_menu(item)
        {
            if matches!(
                item.kind.as_str(),
                "Episode" | "Movie" | "Audio" | "Trailer" | "Video" | "MusicVideo"
            ) && !item.is_folder
            {
                let id = item.id.clone();
                let resume = self.store.get().ui.resume_quick_play && item.resume_position() > 0.;
                frame = frame.child(
                    div().absolute().inset_0().flex().items_center().justify_center().child(
                        div()
                            .id("quick-play")
                            .size_10()
                            .rounded_full()
                            .bg(rgba(0x101010dc))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(white())
                            .map(|d| Part::CardPlay.at(place).on(d).rounded_full())
                            .cursor_pointer()
                            .invisible()
                            .group_hover("media-card", |d| d.visible())
                            .hover(|d| d.bg(accent(0x007da5)))
                            .child(svg().size_6().text_color(Part::CardPlay.at(place).ink(0xffffff)).data(
                                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M7 4L22 12L7 20Z"/></svg>"#,
                            ))
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(if resume { t!("Resume") } else { t!("Play") })
                                    .build(window, cx)
                            })
                            .on_click(cx.listener(move |app, _, window, cx| {
                                cx.stop_propagation();
                                app.quick_play(&id, window, cx);
                            })),
                    ),
                );
            }
            let favorite = item.user_data.is_favorite;
            let mut controls = div()
                .absolute()
                .bottom_2()
                .right_2()
                .flex()
                .items_center()
                .rounded_full()
                .bg(rgba(0x101010df))
                .map(|d| Part::CardButton.at(place).on(d).rounded_full())
                .invisible()
                .group_hover("media-card", |d| d.visible());
            for (key, active, glyph, tip) in [
                (
                    "favorite",
                    favorite,
                    Icon::new(if favorite { IconName::StarFill } else { IconName::Star }),
                    if favorite {
                        t!("Remove from favorites")
                    } else {
                        t!("Add to favorites")
                    },
                ),
                (
                    "watched",
                    played,
                    Icon::default().data(
                        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 12L10 18L20 6" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
                    ),
                    if played { t!("Mark unwatched") } else { t!("Mark watched") },
                ),
            ] {
                if key == "watched" && !tv::has_mark(item) {
                    continue;
                }
                let id = item.id.clone();
                controls = controls.child(
                    div()
                        .id(key)
                        .size_8()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_color(match (active, key) {
                            (true, "favorite") => rgb(0xffcf57).into(),
                            (true, _) => accent_ink(0x00b4ed),
                            _ => Part::CardButton.at(place).ink(0xffffff),
                        })
                        .hover(|d| d.bg(veil(0xffffff29)))
                        .child(glyph.size_4())
                        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            cx.stop_propagation();
                            app.change_flag(id.clone(), key == "favorite", !active, cx);
                        })),
                );
            }
            let app = cx.weak_entity();
            let selected = self.selected_items.iter().any(|m| m.id == item.id);
            if selected {
                frame = frame.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_2()
                        .rounded_md()
                        .map(|d| Part::CardImage.at(place).round(d))
                        .border_color(accent(0x00b4ed))
                        .bg(accent_veil(0x00b4ed22))
                        .child(
                            div()
                                .absolute()
                                .top_2()
                                .left_2()
                                .size_6()
                                .rounded_full()
                                .bg(accent(0x007da5))
                                .text_color(on_accent(0xf6f6f6))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::Check).size_4()),
                        ),
                );
            }
            frame = frame.child(
                controls.child(
                    div()
                        .id("more-trigger")
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            Button::new("card-more")
                                .custom(more_style(Part::CardButton.at(place).ink(0xffffff), cx))
                                .rounded_full()
                                .size_8()
                                .p_0()
                                .child(Icon::new(IconName::EllipsisVertical).size_4())
                                .dropdown_menu(move |menu, _, cx| {
                                    Self::card_menu(menu, &app, (row, column), false, cx)
                                }),
                        ),
                ),
            );
        }
        let mark = if count.is_some() { Part::Count } else { Part::Watched }.at(place);
        if (count.is_some() || played) && !mark.is_hidden() {
            frame = frame.child(
                div()
                    .absolute()
                    .top_2()
                    .right_2()
                    .rounded_full()
                    .min_w_6()
                    .h_6()
                    .px_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(accent(0x00a4dc))
                    .text_xs()
                    .text_color(on_accent(0xffffff))
                    .map(|d| mark.on(d))
                    .when_else(
                        count.is_some(),
                        |d| {
                            let n = count.unwrap_or_default();
                            d.child(if n >= 100 { "99+".into() } else { n.to_string() })
                        },
                        |d| d.child(Icon::new(IconName::Check).size_4()),
                    ),
            );
        }
        let groove = Part::Progress.at(place);
        if !groove.is_hidden()
            && let Some(progress) = tv::progress(item)
        {
            if groove.is_boxed() {
                frame = frame.child(groove.on(div()).absolute().bottom_0().left_0().right_0().h_1());
            }
            let fill = div()
                .absolute()
                .bottom_0()
                .left_0()
                .h_1()
                .w(relative(progress))
                .bg(accent(0x00a4dc));
            frame = frame.child(Part::ProgressFill.at(place).on(fill));
        }
        frame
    }

    /// The page of the web client that this one is like, for the rules of a theme.
    pub(super) fn place(&self) -> Place {
        match self.page {
            _ if self.client.is_none() => Place::SignIn,
            Page::Home => Place::Home,
            Page::Details(_) | Page::Extras(..) => Place::Title,
            Page::Search(_) => Place::Search,
            _ => Place::Library,
        }
    }

    /// The version that is open on the page of a title.
    pub(super) fn opened_source<'a>(&self, item: &'a Item) -> Option<&'a jfc_core::api::MediaSource> {
        self.selected_source
            .as_ref()
            .and_then(|id| item.media_sources.iter().find(|s| s.id == *id))
            .or_else(|| item.media_sources.first())
    }

    pub(super) fn opened_streams<'a>(&self, item: &'a Item) -> &'a [jfc_core::api::MediaStream] {
        let versions = item.media_sources.iter().filter(|s| !s.id.is_empty()).count();
        self.opened_source(item)
            .map(|s| &s.media_streams)
            .filter(|s| versions > 1 || !s.is_empty())
            .unwrap_or(&item.media_streams)
    }

    /// Whether the settings show this fact about a title. They can hide some of an episode.
    pub(super) fn is_info_shown(ui: &jfc_core::store::Ui, item: &Item, label: &str) -> bool {
        item.kind != "Episode" || !ui.hidden_episode_info.iter().any(|v| v == label)
    }

    pub(super) fn credits(item: &Item) -> [(&'static str, String); 4] {
        let directors = item.people.iter().filter(|person| person.kind == "Director");
        let directors = directors.map(|person| person.name.as_str()).collect::<Vec<_>>();
        let studios = item.studios.iter().map(|studio| studio.name.as_str());
        [
            (texts!("Directors"), directors.join(", ")),
            (texts!("Studios"), studios.collect::<Vec<_>>().join(", ")),
            (texts!("Genres"), item.genres.join(", ")),
            (texts!("Tags"), item.tags.join(", ")),
        ]
    }

    pub(super) fn select_version(&mut self, id: String) {
        self.selected_source = Some(id);
        self.selected_audio = None;
        self.selected_subtitle = None;
    }

    /// Plays a title with the version and the tracks that are chosen on its page.
    pub(super) fn play_title(&mut self, item: &Item, restart: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !restart && browse::lacks_marks(item) {
            return self.with_marks(item.clone(), window, cx, |app, item, window, cx| {
                app.start_title(&item, false, window, cx);
            });
        }
        self.start_title(item, restart, window, cx);
    }

    fn start_title(&mut self, item: &Item, restart: bool, window: &mut Window, cx: &mut Context<Self>) {
        let versions = item.media_sources.iter().filter(|s| !s.id.is_empty()).count();
        let source = self.opened_source(item).filter(|_| versions > 1);
        let resumed = self.store.get().playback.resume_from(item.resume_position().max(0.));
        let options = PlayOptions {
            start: if restart { 0. } else { resumed },
            media_source_id: source.map(|s| s.id.clone()),
            audio_stream_index: self.selected_audio,
            subtitle_stream_index: self.selected_subtitle,
            sync_entry: None,
            paused: false,
        };
        self.play_queue(vec![item.clone()], options, window, cx)
    }

    /// The tracks of a kind, by the names that the server gives them.
    pub(super) fn track_choices(streams: &[jfc_core::api::MediaStream], kind: &str) -> Vec<(Option<i32>, String)> {
        let mut choices = vec![(None, t!("Auto").to_string())];
        if kind == "Subtitle" {
            choices.push((Some(jfc_core::session::NO_SUBTITLE), t!("Off").into()));
        }
        choices.extend(streams.iter().filter(|s| s.kind == kind).map(|s| {
            (
                Some(s.index),
                s.display_title
                    .clone()
                    .or_else(|| s.title.clone())
                    .unwrap_or_else(|| format!("{} {} · {}", s.language.as_deref().unwrap_or(kind), s.index, s.codec)),
            )
        }));
        choices
    }

    /// The title in its own language, as the settings want it.
    pub(super) fn original_title(&self, item: &Item) -> Option<String> {
        let original = item.original_title.as_deref().filter(|t| !t.is_empty())?;
        let roman = self
            .content
            .romaji
            .as_deref()
            .filter(|s| !s.is_empty() && *s != original);
        match (self.store.get().ui.original_title, roman) {
            (OriginalTitle::Hidden, _) => None,
            (OriginalTitle::Romaji, Some(text)) => Some(text.to_owned()),
            (OriginalTitle::Both, Some(text)) => Some(format!("{original} · {text}")),
            _ => Some(original.to_owned()),
        }
    }

    pub(super) fn media_selector<T: Clone + PartialEq + 'static>(
        label: &'static str,
        choices: Vec<(T, String)>,
        current: T,
        select: impl Fn(&mut Desktop, T) + Clone + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let name = choices
            .iter()
            .find(|(v, _)| *v == current)
            .map(|(_, s)| s.clone())
            .unwrap_or_default();
        Self::selector_line(label).child(Self::selector(label, name, choices, current, select, cx))
    }

    /// A list, or only the `name` of what is on if there is nothing else.
    fn selector<T: Clone + PartialEq + 'static>(
        label: &'static str,
        name: String,
        choices: Vec<(T, String)>,
        current: T,
        select: impl Fn(&mut Desktop, T) + Clone + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        if choices.len() == 1 {
            return div().min_w_0().truncate().child(name).into_any_element();
        }
        Self::dropdown(format!("selector-{label}"), choices, current, select, cx).into_any_element()
    }

    pub(super) fn dropdown<T: Clone + PartialEq + 'static>(
        id: String,
        choices: Vec<(T, String)>,
        current: T,
        select: impl Fn(&mut Desktop, T) + Clone + 'static,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let name = choices.iter().find(|(value, _)| *value == current);
        let name = name.map_or_else(|| tv::CUSTOM.into(), |(_, name)| name.clone());
        let choices = choices.into_iter().map(|(value, name)| (value, name, String::new()));
        Self::noted_dropdown(id, name, choices.collect(), current, select, cx)
    }

    /// A list with the `name` of what is chosen. Every line has a note at its right side.
    fn noted_dropdown<T: Clone + PartialEq + 'static>(
        id: String,
        name: String,
        choices: Vec<(T, String, String)>,
        current: T,
        select: impl Fn(&mut Desktop, T) + Clone + 'static,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let app = cx.weak_entity();
        let button = Part::Choice
            .on(Button::new(id))
            .label(name)
            .max_w(rems(31.))
            .min_w_0()
            .dropdown_caret(true)
            .dropdown_menu(move |menu, window, _| {
                let rem = window.rem_size();
                let widest = (rem * 31.25).min(window.viewport_size().width - rem);
                let mut menu = menu.scrollable(true).max_w(widest);
                for (value, label, note) in &choices {
                    let (app, select) = (app.clone(), select.clone());
                    let value = value.clone();
                    let item = if note.is_empty() {
                        PopupMenuItem::new(label.clone())
                    } else {
                        let (left, right) = (SharedString::from(label.clone()), SharedString::from(note.clone()));
                        let line = move |_: &mut Window, _: &mut App| {
                            let _menu = look::in_menu(true);
                            let name = div().flex_1().min_w_0().truncate().child(left.clone());
                            let note = div().flex_none().max_w(relative(0.5)).truncate();
                            let note = note.opacity(faint(0.72)).child(right.clone());
                            // Without a limit the line gets as long as the text. The menu needs some room of its own.
                            let line = div().w_full().max_w(widest - rem * 3.).flex().gap_4();
                            line.child(name).child(note)
                        };
                        PopupMenuItem::element(line).accessibility_label(format!("{label}, {note}"))
                    };
                    menu = menu.item(item.checked(value == current).on_click(move |_, _, cx| {
                        let _ = app.update(cx, |app, cx| {
                            select(app, value.clone());
                            cx.notify();
                        });
                    }));
                }
                menu
            });
        // Without room for a long name it gets shorter.
        div().min_w_0().child(button)
    }

    fn selector_line(label: &'static str) -> Div {
        // Its words can go to a second line, and what is chosen has only one. If that loses even a part of a pixel, it
        // ends with "...".
        let name = div().min_w_24().flex_shrink(1e9).text_sm().opacity(faint(0.8));
        div().flex().items_center().gap_2().child(name.child(label))
    }

    /// The name of a setting, and below it in gray what it does.
    fn setting_name(name: impl IntoElement, about: &'static str) -> Div {
        let about = div()
            .text_xs()
            .line_height(rems(1.06))
            .opacity(faint(0.62))
            .child(about);
        div().flex_1().min_w(relative(0.4)).child(name).child(about)
    }

    /// A setting with what changes it at its right side.
    fn setting_line(name: &'static str, about: &'static str, control: impl IntoElement) -> Div {
        let name = div()
            .text_sm()
            .line_height(rems(1.16))
            .opacity(faint(0.8))
            .child(t(name));
        let line = div().flex().items_center().gap_2().min_h(rems(2.35));
        line.child(Self::setting_name(name, about)).child(control)
    }

    /// The same for a setting that has no place in `settings.rs`.
    fn choice_line<T: Clone + PartialEq + 'static>(
        name: &'static str,
        about: &'static str,
        choices: Vec<(T, String)>,
        current: T,
        select: impl Fn(&mut Desktop, T) + Clone + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let list = Self::selector(name, String::new(), choices, current, select, cx);
        Self::setting_line(name, about, list)
    }

    fn setting(setting: settings::Setting, cx: &Context<Self>) -> Div {
        let choices = (setting.choices)();
        let names: Vec<_> = choices.iter().map(|choice| choice.name.clone()).enumerate().collect();
        let current = choices.iter().position(|choice| choice.is_on);
        let name = setting.value.unwrap_or_default();
        let changes: std::rc::Rc<[_]> = choices.into_iter().map(|choice| choice.change).collect();
        let select = move |app: &mut Self, n: usize| app.change_setting(&*changes[n]);
        let current = current.unwrap_or(usize::MAX);
        let list = Self::selector(setting.name, name, names, current, select, cx);
        Self::setting_line(setting.name, setting.about, list)
    }

    fn settings_panel(&self, panel: Div, groups: Vec<settings::Group>, cx: &Context<Self>) -> Div {
        groups.into_iter().fold(panel, |panel, group| {
            let title = group
                .title
                .map(|title| headed(Part::FormHeading, div().mt_5().mb_1().text_lg(), t(title)));
            let settings = group.settings.into_iter().map(|setting| Self::setting(setting, cx));
            let panel = panel.children(title).children(settings);
            if group.title != Some("Player controls") {
                return panel;
            }
            let playback = &self.store.get().playback;
            let mut controls = jfc_core::store::Playback::CONTROLS;
            let shown = playback.controls(&controls);
            let mut order = shown.clone();
            if playback.end_time_on_top {
                order.retain(|key| *key != "end_time");
            }
            controls.sort_by_key(|key| order.iter().position(|k| k == key).unwrap_or(order.len()));
            panel.children(controls.into_iter().enumerate().map(|(i, key)| {
                let visible = shown.contains(&key);
                let label = match key {
                    "space" => t!("Play or pause").into(),
                    "end_time" => t!("Ends at").into(),
                    _ => player::step_label(key, true, playback),
                };
                let arrows = [
                    ("up", IconName::ArrowUp, t!("Move up"), i.wrapping_sub(1)),
                    ("down", IconName::ArrowDown, t!("Move down"), i + 1),
                ];
                let arrows = arrows.map(|(id, icon, tip, index)| {
                    let other = order.get(index).copied().filter(|_| i < order.len());
                    Button::new(format!("control-{key}-{id}"))
                        .ghost()
                        .icon(Icon::new(icon))
                        .tooltip(tip)
                        .disabled(other.is_none())
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.store.update(|s| {
                                let keys = &mut s.playback.player_controls;
                                if let Some(other) = other
                                    && let Some(a) = keys.iter().position(|k| k == key)
                                    && let Some(b) = keys.iter().position(|k| k == other)
                                {
                                    keys.swap(a, b);
                                }
                            });
                            cx.notify();
                        }))
                });
                let toggle = Switch::new(format!("control-{key}"))
                    .checked(visible)
                    .on_click(cx.listener(move |app, checked, _, cx| {
                        app.store.update(|s| {
                            let keys = &mut s.playback.player_controls;
                            keys.retain(|k| k != key);
                            if *checked {
                                keys.push(key.into());
                            }
                        });
                        cx.notify();
                    }));
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().text_sm().when(!visible, |d| d.opacity(0.5)).child(label))
                    .children(arrows)
                    .child(toggle)
            }))
        })
    }

    /// Writes the lines below the card of an episode in one of the usual ways.
    pub(super) fn set_episode_lines(&mut self, preset: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (_, patterns) = browse::EPISODE_PRESETS[preset];
        for (field, pattern) in self.episode_lines.iter().zip(patterns) {
            field.update(cx, |input, cx| input.set_value(pattern, window, cx));
        }
        self.store
            .update(|s| s.ui.episode_format = (preset != 0).then(|| patterns.map(str::to_owned)));
    }

    /// Signs in the device that shows this code.
    pub(super) fn approve_device(&mut self, code: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let value = code.read(cx).value().trim().to_owned();
        let Some(client) = self.client.clone() else { return };
        if value.is_empty() {
            return;
        }
        code.update(cx, |state, cx| state.set_value("", window, cx));
        let profile = self.cache_dir.clone();
        let task = cx.background_spawn(async move { client.quick_connect_approve(&value) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if !Arc::ptr_eq(&profile, &app.cache_dir) {
                    return;
                }
                match result {
                    Ok(true) => app.tell(t!("Device approved")),
                    Ok(false) | Err(jfc_core::api::Error::NotFound) => {
                        app.notice = t!("Invalid or expired code").into();
                    }
                    Err(e) => app.notice = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The fields have the current password and two times the new one.
    pub(super) fn change_password(
        &mut self,
        fields: &[Entity<InputState>; 3],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving_profile {
            return;
        }
        let Some(client) = self.client.clone() else { return };
        let [current, new, confirm] = fields.each_ref().map(|f| f.read(cx).value().to_string());
        if new.is_empty() || new != confirm {
            self.notice = if new.is_empty() {
                t!("Enter a new password")
            } else {
                t!("New passwords do not match")
            }
            .into();
            cx.notify();
            return;
        }
        let fields = fields.clone();
        let clear = move |window: &mut Window, cx: &mut Context<Self>| {
            for field in &fields {
                field.update(cx, |input, cx| input.set_value("", window, cx));
            }
        };
        let account = self.cache_dir.clone();
        self.saving_profile = true;
        cx.notify();
        let task = cx.background_spawn(async move { client.change_password(&current, &new) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                if app.client.is_none() || !Arc::ptr_eq(&account, &app.cache_dir) {
                    return;
                }
                app.saving_profile = false;
                if result.is_ok() {
                    clear(window, cx);
                }
                match result {
                    Ok(()) => {
                        app.tell(t!("Password updated"));
                        app.phone_leave_password();
                    }
                    Err(jfc_core::api::Error::Forbidden) => {
                        app.notice = t!("Check your current password or account permissions").into();
                    }
                    Err(_) => {
                        app.notice = t!("Password update failed. Check your connection and password.").into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Lets the user choose another picture of the profile.
    pub(super) fn change_avatar(&mut self, cx: &mut Context<Self>) {
        if self.saving_profile {
            return;
        }
        let Some(client) = self.client.clone() else { return };
        let account = self.cache_dir.clone();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("Choose avatar").into()),
        });
        self.saving_profile = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let selection = picker.await;
            let task = cx.background_spawn(async move {
                let path = match selection {
                    Ok(Ok(Some(mut paths))) if !paths.is_empty() => Picked(paths.remove(0)),
                    Ok(Ok(_)) => return Ok(None),
                    _ => {
                        return Err(t!("Could not open the file picker").to_string());
                    }
                };
                let bytes = std::fs::read(&*path).map_err(|e| e.to_string())?;
                client.set_avatar(&bytes).map_err(|e| e.to_string())?;
                let url = client.me().ok().and_then(|user| client.user_image_url(&user));
                Ok(Some((url, art_image(bytes))))
            });
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.client.is_none() || !Arc::ptr_eq(&account, &app.cache_dir) {
                    return;
                }
                app.saving_profile = false;
                match result {
                    Ok(Some((url, image))) => {
                        let key = url.unwrap_or_else(|| "profile-avatar".into());
                        app.images.insert(key.clone(), image);
                        app.avatar = Some(key);
                        app.tell(t!("Avatar updated"));
                    }
                    Ok(None) => {}
                    Err(e) => app.notice = e,
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn show_info(&self, name: &str, is_shown: bool) {
        self.store.update(|s| {
            s.ui.hidden_episode_info.retain(|value| value != name);
            if !is_shown {
                s.ui.hidden_episode_info.push(name.into());
            }
        });
    }

    fn metadata_menu(mut menu: PopupMenu, app: WeakEntity<Self>, hidden: &[String]) -> PopupMenu {
        for name in EPISODE_INFO {
            let visible = !hidden.iter().any(|s| s == name);
            let app = app.clone();
            menu = menu.item(PopupMenuItem::new(t(name)).checked(visible).on_click(move |_, _, cx| {
                let _ = app.update(cx, |app, cx| {
                    app.show_info(name, !visible);
                    cx.notify();
                });
            }));
        }
        menu
    }

    fn details(&mut self, item: Item, window: &Window, cx: &mut Context<Self>) -> Div {
        // Until the server answers this is only what the list knew.
        let is_here = self.content.item.is_some();
        let settings = self.store.get();
        let ui = &settings.ui;
        let episode = item.kind == "Episode";
        let show = |label: &str| Self::is_info_shown(ui, &item, label);
        let mut meta = Vec::new();
        if episode
            && show("Season and episode")
            && let Some(n) = item.index_number
        {
            meta.push(match item.parent_index_number {
                Some(season) => t!("Season %{season} · Episode %{number}", season = season, number = n),
                None => t!("Episode %{number}", number = n),
            });
        }
        if show("Release date")
            && let Some(date) = browse::release_date(&item, &ui.date_format)
        {
            meta.push(date)
        }
        if show("Age rating")
            && let Some(rating) = &item.official_rating
        {
            meta.push(rating.clone())
        }
        let selected = self.opened_source(&item);
        if item.media_type != "Book"
            && let Some(duration) = selected
                .and_then(|s| s.run_time_ticks)
                .map(|v| v as f64 / 10_000_000.)
                .or_else(|| item.duration())
        {
            if show("Runtime") {
                meta.push(tv::length(duration))
            }
            if !item.is_folder
                && show("Ends at")
                && let Some(end) =
                    browse::end_time(clock_format(), &jiff::Zoned::now(), duration, item.resume_position())
            {
                meta.push(end);
            }
        }
        if show("Rating")
            && let Some(score) = item.community_rating
        {
            meta.push(format!("★ {}", number(score, 1)))
        }
        let video = selected.map_or_else(|| item.video(), |source| source.video());
        meta.extend(video.and_then(best_quality).map(str::to_owned));
        let scale = window.rem_size() / px(16.);
        let width = f32::from(phone::page_width(window)) / scale;
        let classic = ui.classic_details && matches!(item.kind.as_str(), "Movie" | "Series");
        let is_centered = self.styles.elegant || Part::Name.at(Place::Title).is_centered();
        let centered =
            !classic && is_centered && matches!(item.kind.as_str(), "Movie" | "Series" | "Episode" | "Season");
        let has_poster = classic || (!centered && window.viewport_size().width > px(720.) * scale);
        // The poster has the number.
        meta.extend(tv::unwatched(&item).filter(|_| !has_poster && Self::watched(&item).0.is_some()));
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .when(centered, |d| d.justify_center());
        let painted_action = |part: Part, label: &'static str, icon: IconName, tip: &'static str| {
            if ui.action_icons {
                let ground = div().id(label).rounded_full();
                part.dress(match part {
                    Part::Play => ground.bg(accent(0x007da5)).text_color(on_accent(0xffffff)),
                    _ => ground.bg(rgba(0x0c1017aa)),
                })
                .size_10()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |d| part.hover(d.bg(veil(0xffffff30))))
                .child(Icon::new(icon).size_5())
                .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(t(tip)).build(window, cx))
            } else {
                painted_button(part, label, t(label)).when(centered, |d| d.rounded_full())
            }
        };
        let action = |label, icon, tip| painted_action(Part::Button, label, icon, tip);
        let main_action = |label, icon| painted_action(Part::Play, label, icon, label);
        // On a TV the selection starts at the button that plays, and never at one that marks the title.
        let start_here =
            |control: Stateful<Div>, is_play: bool| control.when(is_tv(), |d| d.child(self.tv_start_here(is_play)));
        let mut selectors = Vec::new();
        if !item.is_folder && matches!(item.media_type.as_str(), "Audio" | "Video") {
            let start = item.resume_position().max(0.);
            let versions: Vec<_> = item.media_sources.iter().filter(|s| !s.id.is_empty()).collect();
            let streams = self.opened_streams(&item);
            for restart in [false, true] {
                if restart && start == 0. {
                    continue;
                }
                let media = item.clone();
                let label = if restart {
                    texts!("Start over")
                } else if start > 0. {
                    texts!("Resume")
                } else {
                    texts!("Play")
                };
                let control = if restart {
                    action(label, IconName::RotateCw, label)
                } else {
                    main_action(label, IconName::Play)
                };
                actions = actions.child(
                    start_here(control, !restart)
                        .on_click(cx.listener(move |app, _, window, cx| app.play_title(&media, restart, window, cx))),
                );
            }
            if versions.len() > 1
                && let Some(selected) = selected
            {
                let labels = version_labels(&item.media_sources).into_iter().zip(&item.media_sources);
                let labels = labels.filter(|(_, source)| !source.id.is_empty());
                let choices: Vec<_> = labels
                    .map(|(label, source)| (source.id.clone(), label, source.name.clone()))
                    .collect();
                let name = choices.iter().find(|(id, ..)| *id == selected.id);
                let name = name.map(|(_, label, _)| label.clone()).unwrap_or_default();
                let open = selected.id.clone();
                let select = Self::select_version;
                let list = Self::noted_dropdown("selector-Video".into(), name, choices, open, select, cx);
                selectors.push(Self::selector_line(t!("Video")).child(list));
            } else if let Some(video) = streams.iter().find(|s| s.kind == "Video") {
                let label = selected.filter(|source| source.video().is_some());
                let label = label.and_then(|source| version_labels(std::slice::from_ref(source)).pop());
                let label = label.or_else(|| video.display_title.clone());
                let name = label.unwrap_or_else(|| video.codec.to_uppercase());
                selectors.push(Self::media_selector(t!("Video"), vec![((), name)], (), |_, _| {}, cx));
            }
            for (kind, label) in [("Audio", texts!("Audio")), ("Subtitle", texts!("Subtitles"))] {
                let audio = kind == "Audio";
                if !streams.iter().any(|s| s.kind == kind) {
                    continue;
                }
                let choices = track_lines(streams, kind);
                let (current, other) = if audio {
                    (self.selected_audio, self.selected_subtitle)
                } else {
                    (self.selected_subtitle, self.selected_audio)
                };
                // What plays with this choice. Without the tracks of the version nobody knows.
                let has_tracks = selected.is_some_and(|source| !source.media_streams.is_empty());
                let plays = |choice| {
                    let index = if audio {
                        self.tracks_with(&item, choice, other).0
                    } else {
                        Some(self.tracks_with(&item, other, choice).1)
                    };
                    chosen_track(streams, kind, index).filter(|_| has_tracks)
                };
                let name = plays(current).or_else(|| {
                    let chosen = choices.iter().find(|(index, ..)| *index == current);
                    chosen.map(|(_, name, _)| name.clone())
                });
                let auto = plays(None).unwrap_or_default();
                let choices = choices.into_iter().map(|(index, name, kind)| match index {
                    Some(_) => (index, name, kind.to_owned()),
                    None => (index, name, auto.clone()),
                });
                let select = move |app: &mut Self, index| {
                    if audio {
                        app.selected_audio = index;
                    } else {
                        app.selected_subtitle = index;
                    }
                };
                let list = Self::noted_dropdown(
                    format!("selector-{label}"),
                    name.unwrap_or_default(),
                    choices.collect(),
                    current,
                    select,
                    cx,
                );
                selectors.push(Self::selector_line(t(label)).child(list));
            }
        }
        if matches!(item.kind.as_str(), "MusicAlbum" | "MusicArtist" | "Audio") && !self.is_away() {
            let media = item.clone();
            actions = actions.child(
                start_here(
                    action(texts!("Instant Mix"), IconName::ListMusic, texts!("Instant Mix")),
                    false,
                )
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.media_action("Instant Mix", vec![media.clone()], true, window, cx)
                })),
            );
        }
        let path = item.raw.get("Path").and_then(|path| path.as_str());
        if item.media_type == "Book" && path.is_none_or(jfc_books::can_read) {
            let started = item.resume_position() > 0.;
            for restart in [false, true] {
                if restart && !started {
                    continue;
                }
                let media = item.clone();
                let label = if restart {
                    texts!("Start over")
                } else if started {
                    texts!("Continue")
                } else {
                    texts!("Read")
                };
                let control = if restart {
                    action(label, IconName::RotateCw, label)
                } else {
                    main_action(label, IconName::BookOpen)
                };
                actions = actions.child(start_here(control, !restart).on_click(
                    cx.listener(move |app, _, window, cx| app.open_reader(media.clone(), restart, window, cx)),
                ));
            }
        }
        if item.kind == "Photo" {
            let media = item.clone();
            let view = start_here(action(texts!("View"), IconName::Image, texts!("View")), true);
            actions = actions.child(view.on_click(cx.listener(move |app, _, window, cx| {
                app.open_photos(vec![media.clone()], &media.id, false, window, cx)
            })));
        }
        if matches!(item.kind.as_str(), "Series" | "Season") {
            let label = tv::play_label(&item, self.tv_to_play());
            // The other buttons must not move when the server says which episode it is, so there is always room for a
            // long name.
            let room = div().h_0().whitespace_nowrap().invisible();
            let room = room.child(t!("Resume %{episode}", episode = "S88 E88"));
            let control = if ui.action_icons {
                let ground = div().id("play-next").rounded_full();
                Part::Play
                    .dress(ground.bg(accent(0x007da5)).text_color(on_accent(0xffffff)))
                    .h_10()
                    .pl(rems(0.95))
                    .pr(rems(1.15))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|d| Part::Play.hover(d.bg(veil(0xffffff30))))
                    // An upright phone has no room for the others next to it.
                    .when(width < 420., |d| d.w_full())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(rems(0.55))
                            .child(Icon::new(IconName::Play).size_5())
                            .child(label),
                    )
                    .child(room.pl(rems(1.8)))
            } else {
                let control = painted_button(Part::Play, "play-next", label).flex_col().child(room);
                control.when(centered, |d| d.rounded_full())
            };
            let media = item.clone();
            actions = actions.child(
                start_here(control, true)
                    .on_click(cx.listener(move |app, _, window, cx| app.play_next(media.clone(), window, cx))),
            );
        }
        if matches!(item.kind.as_str(), "Playlist" | "MusicAlbum" | "PhotoAlbum" | "BoxSet") {
            let label = texts!("Play All");
            let media = item.clone();
            let play = start_here(action(label, IconName::Play, label), true);
            actions =
                actions.child(play.on_click(cx.listener(move |app, _, window, cx| {
                    app.media_action(label, vec![media.clone()], true, window, cx)
                })));
        }
        if Self::has_trailer(&item) {
            let media = item.clone();
            let trailer = start_here(action(texts!("Trailer"), IconName::Film, texts!("Trailer")), false);
            actions = actions.child(trailer.on_click(cx.listener(move |app, _, window, cx| {
                if !app.has_moved_buttons() {
                    app.play_trailer(media.clone(), window, cx);
                }
            })));
        }
        for (favorite, active, label, icon, tip) in [
            (
                false,
                item.user_data.played,
                texts!("Watched"),
                IconName::Check,
                if item.user_data.played {
                    texts!("Mark unwatched")
                } else {
                    texts!("Mark watched")
                },
            ),
            (
                true,
                item.user_data.is_favorite,
                texts!("Favorite"),
                if item.user_data.is_favorite {
                    IconName::StarFill
                } else {
                    IconName::Star
                },
                if item.user_data.is_favorite {
                    texts!("Remove from favorites")
                } else {
                    texts!("Add to favorites")
                },
            ),
        ] {
            if !favorite && !tv::has_mark(&item) {
                continue;
            }
            let id = item.id.clone();
            actions = actions.child(
                action(label, icon, tip)
                    .when(active, |b| {
                        b.text_color(if favorite {
                            signal(0xffcf57)
                        } else {
                            accent_ink(0x00b4ed)
                        })
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if !app.has_moved_buttons() {
                            app.change_flag(id.clone(), favorite, !active, cx);
                        }
                    })),
            );
        }
        actions = actions.children(self.mark_button(&item, cx));
        let app = cx.weak_entity();
        let is_selected = self.selected_items.iter().any(|m| m.id == item.id);
        let offered = self.available(&item, Self::media_actions(&item, is_selected, true));
        let manage = self.manage_actions(std::slice::from_ref(&item), false);
        let title = item.id.clone();
        let more = div()
            .bg(rgba(0x0c1017aa))
            .when_else(ui.action_icons, |d| d.rounded_full(), |d| d.rounded_md());
        actions = actions.child(
            Part::More
                .on(more)
                .when(is_tv(), |d| d.child(self.tv_start_here(false)))
                .child(
                    Button::new("detail-more")
                        .custom(more_style(Part::More.at(Place::Title).ink(0xffffff), cx))
                        .when_else(
                            ui.action_icons,
                            |b| {
                                b.icon(gpui_kit::assets::IconName::EllipsisVertical)
                                    .rounded_full()
                                    .size_10()
                            },
                            |b| b.label(t!("More")),
                        )
                        .dropdown_menu(move |menu, window, _| {
                            let target = app.clone();
                            let menu = Self::media_menu(fitted(menu, window), app.clone(), &title, None, &offered);
                            let menu = Self::manage_menu(menu, app.clone(), &title, None, &manage);
                            menu.separator()
                                .item(PopupMenuItem::new(t!("Settings")).icon(IconName::Settings).on_click(
                                    move |_, _, cx| {
                                        let _ = target.update(cx, |app, cx| {
                                            app.section = SettingsSection::Details;
                                            app.go(Page::Settings, cx)
                                        });
                                    },
                                ))
                        }),
                ),
        );
        let wide = item.kind == "Episode";
        let backdrop = item.backdrop_image_tags.first().map(|tag| (&item.id, tag)).or_else(|| {
            item.parent_backdrop_item_id
                .as_ref()
                .zip(item.parent_backdrop_image_tags.first())
        });
        let backdrop = backdrop.filter(|_| settings.ui.backdrops);
        let logo = item.image_tags.get("Logo").map(|tag| (&item.id, tag)).or_else(|| {
            item.parent_logo_item_id
                .as_ref()
                .zip(item.parent_logo_image_tag.as_ref())
        });
        let side = margin(px(32.) * scale, TV_SIDE);
        let mut hero = div()
            .relative()
            .mx(-side)
            .px(side)
            .py_6()
            .flex()
            .items_end()
            .gap_6()
            .when(centered, |d| d.justify_center());
        if classic {
            hero = hero
                .items_start()
                .gap_8()
                .pt_10()
                .when(width < 640., |d| d.flex_col().items_center().gap_4());
        }
        if let Some((id, tag)) = backdrop {
            if !classic {
                hero = hero.min_h(px(
                    (f32::from(window.viewport_size().height) * 0.69).clamp(360. * scale, 760. * scale)
                ));
            }
            if let Some(image) = self
                .detail_url(id, tag, ImageKind::Backdrop, 1920)
                .and_then(|url| self.artwork(url))
            {
                let backdrop_layer = div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .when_else(classic, |d| d.h(rems(17.)), |d| d.h_full())
                    .child(
                        match self.theme.as_ref().and_then(|theme| theme.frame.clone()) {
                            Some(frame) => img(frame),
                            None => img(image),
                        }
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                    )
                    .child(div().absolute().inset_0().bg(linear_gradient(
                        180.,
                        linear_color_stop(look::shade(if classic { 0x030610a0 } else { 0x03061030 }), 0.),
                        linear_color_stop(look::now().page_at(Place::Title, 0.69, 0x08090a), 1.),
                    )));
                hero = hero.child(backdrop_layer);
            }
        }
        if classic {
            let poster = if width < 640. {
                (width * 0.42).min(180.)
            } else {
                (width * 0.24).min(320.)
            };
            hero = hero.child(
                div()
                    .flex_shrink_0()
                    .w(px(poster * scale))
                    .h(px(poster * 1.5 * scale))
                    .child(self.picture(&item, false, None)),
            );
        } else if has_poster {
            hero = hero.child(
                div()
                    .flex_shrink_0()
                    .w(px(if wide { 260. } else { 185. }) * scale)
                    .h(px(if wide { 146. } else { 278. }) * scale)
                    .child(self.picture(&item, wide, None)),
            );
        }
        let mut info = div()
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_3()
            .when(centered, |d| d.items_center().text_center());
        let logo = logo.filter(|_| !wide && !classic).and_then(|(id, tag)| {
            self.detail_url(id, tag, ImageKind::Logo, 720)
                .and_then(|url| self.artwork(url))
        });
        if let Some(image) = logo.clone() {
            info = info.child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .w(rems(22.5))
                    .max_w_full()
                    .h(rems(9.375))
                    .child(
                        img(image)
                            .absolute()
                            .inset_0()
                            .size_full()
                            .aspect_ratio(2.4)
                            .object_fit(ObjectFit::Contain),
                    ),
            );
        } else {
            if let Some(name) = &item.series_name {
                info = info.child(Self::series_link(div().child(name.clone()), &item, false, cx));
            }
            info = info.child(
                Part::Name
                    .on(div()
                        .text_3xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(Part::Name.words(item.name.clone())))
                    .when(!centered, |d| d.text_left()),
            );
        }
        let alternate = self.original_title(&item);
        if let Some(text) = alternate.filter(|s| logo.is_some() || s != &item.name) {
            info = info.child(div().opacity(faint(0.85)).child(text));
        }
        info = info
            .child(Self::facts_line(meta, item.official_rating.as_deref(), centered))
            .child(actions);
        let (layout, mut page) = if classic {
            (
                Some(hero),
                div()
                    .relative()
                    .min_w_0()
                    .when_else(width >= 640., |d| d.flex_1().pt_12(), |d| d.w_full())
                    .child(info.flex_none().w_full()),
            )
        } else {
            (None, div().child(hero.child(info)))
        };
        page = page
            .when(!selectors.is_empty(), |d| {
                let tracks = Part::TracksBox
                    .dress(div())
                    .mt_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(selectors);
                let tracks = tracks.when(Part::TracksBox.at(Place::Title).is_boxed(), |d| d.p_3());
                if centered {
                    d.child(div().flex().justify_center().child(tracks.max_w_full().min_w_0()))
                } else {
                    d.child(tracks)
                }
            })
            .when(classic, |d| {
                d.when_some(item.taglines.iter().find(|t| !t.trim().is_empty()), |d, t| {
                    d.child(Part::Tagline.on(div().mt_4().font_weight(FontWeight::MEDIUM).child(t.clone())))
                })
            })
            .when(is_here && show("Description"), |d| {
                let overview = item.overview.as_deref().map(str::trim).filter(|text| !text.is_empty());
                d.when(episode || overview.is_some(), |d| {
                    d.child(
                        Part::Plot
                            .on(div())
                            .mt_4()
                            .w_full()
                            .when(centered, |d| d.text_center())
                            .child(overview.unwrap_or(t!("No episode description available")).to_owned()),
                    )
                })
            })
            .children(is_here.then(|| self.plugins.slot("details", Some(&item), cx)));
        if show("Provider links") && has_browser() {
            let mut links = div()
                .mt_2()
                .flex()
                .flex_wrap()
                .gap_3()
                .when(centered, |d| d.justify_center());
            for (i, link) in item.external_urls.iter().enumerate() {
                if let Ok(url) = url::Url::parse(&link.url)
                    && matches!(url.scheme(), "https" | "http")
                {
                    links = links.child(
                        div()
                            .id(("provider", i))
                            .cursor_pointer()
                            .text_sm()
                            .opacity(faint(0.8))
                            .hover(|d| d.opacity(1.))
                            .child(link.name.clone())
                            .on_click(cx.listener(move |app, _, _, cx| app.open_link(url.as_str(), cx))),
                    );
                }
            }
            page = page.child(links);
        }
        let is_plain = look::now().is_plain();
        let mut credits = Part::Groups.dress(div()).flex().flex_col().gap_1().text_sm().mt_3();
        let facts = photos::facts(&item, &ui.date_format, clock_format());
        for (label, values) in facts.into_iter().chain(Self::credits(&item)) {
            if is_here && !values.is_empty() && show(label) {
                if Part::Groups.at(Place::Title).is_boxed() {
                    credits = credits.p_3();
                }
                credits = credits.child(
                    div()
                        .flex()
                        .gap_3()
                        .child(
                            Part::GroupName
                                .on(div())
                                .w_24()
                                .flex_shrink_0()
                                .when(is_plain, |d| d.opacity(0.72))
                                .child(t(label)),
                        )
                        .child(
                            Part::Link
                                .on(div().font_weight(FontWeight::MEDIUM))
                                .min_w_0()
                                .flex_1()
                                .child(values),
                        ),
                );
            }
        }
        page = page.child(
            div()
                .flex()
                .when(centered, |d| d.justify_center())
                .child(credits.max_w_full()),
        );
        match layout {
            Some(hero) => hero.child(page),
            None => page,
        }
    }
    /// Year, length and so on in one line. A theme can give each of them a box, or only the age rating.
    fn facts_line(facts: Vec<String>, rating: Option<&str>, centered: bool) -> Div {
        let (fact, tag) = (Part::Facts.at(Place::Title), Part::Rating.at(Place::Title));
        let line = div().text_color(ink(0xe0e5eb));
        let line = if fact.is_boxed() { line } else { fact.on(line) };
        if !fact.is_boxed() && !tag.is_boxed() {
            return line.child(facts.join("    "));
        }
        let facts = facts.into_iter().map(|text| {
            let is_rating = Some(text.as_str()) == rating;
            let part = if is_rating && tag.is_boxed() { tag } else { fact };
            let piece = div().child(text);
            if part.is_boxed() {
                part.dress(piece.rounded_sm()).px(rems(0.45))
            } else {
                piece
            }
        });
        let line = line.flex().flex_wrap().items_center().gap_x(rems(0.95)).gap_y_1();
        line.when(centered, |d| d.justify_center()).children(facts)
    }

    /// Opens a link in the browser of the device.
    pub(super) fn open_link(&mut self, url: &str, cx: &mut Context<Self>) {
        #[cfg(not(mobile))]
        cx.open_url(url);
        #[cfg(mobile)]
        if !mobile::open_url(url) {
            self.notice = t!("No app on this device opens the link").into();
            cx.notify();
        }
    }

    /// Opens what is behind a card. Its page shows what the list knows about the title until the server answers.
    pub(super) fn open_card(&mut self, row: usize, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((name, items)) = self.content.rows.get(row) else {
            return;
        };
        let Some(item) = items.get(n) else { return };
        let is_home = self.page == Page::Home;
        let is_library = is_home && row == 0;
        let is_live = self.page == Page::LiveTv || (is_home && name == "On Now");
        let (id, title) = (item.id.clone(), item.name.clone());
        let facet = match item.kind.as_str() {
            "Genre" | "MusicGenre" => Some(0),
            "Studio" => Some(4),
            _ => None,
        };
        if self.phone_is_choosing() && !is_library {
            self.toggle_item(Some((row, n)), cx);
        } else if phone::is_phone() && item.kind == "Audio" {
            self.tv_play_from(row, n, window, cx);
        } else if is_live {
            let channel = item.clone();
            self.play_queue(vec![channel], Default::default(), window, cx);
        } else if is_library {
            let options = browse::LibraryOptions {
                kind: item.collection_type.clone().unwrap_or_default(),
                ..Default::default()
            };
            self.go(Page::Library(id, title, options), cx)
        } else if let Some(facet) = facet
            && let Page::Library(id, name, options) = &self.page
        {
            let mut options = browse::LibraryOptions {
                kind: options.kind.clone(),
                opened: Some(facet),
                ..Default::default()
            };
            options.facets[facet] = title;
            self.go(Page::Library(id.clone(), name.clone(), options), cx)
        } else if item.kind == "Program" && self.is_on_phone() {
            let program = item.clone();
            self.phone_open_program(program, cx);
        } else if item.kind == "RemoteTrailer"
            && let Some(link) = item.external_urls.first()
        {
            let url = link.url.clone();
            self.open_link(&url, cx)
        } else if item.kind == "Extras"
            && let Page::Details(parent) = &self.page
        {
            self.go(Page::Extras(parent.clone(), title), cx)
        } else if item.kind == "Photo" {
            self.open_photos(items.clone(), &id, false, window, cx)
        } else {
            let is_other = match item.kind.as_str() {
                "Extras" | "RemoteTrailer" => true,
                // A list does not say whether the app can read it. On a TV the page needs to know that it is a book.
                "Book" => !is_tv(),
                _ => false,
            };
            let mut known = (!is_other).then(|| item.clone());
            if let Some(item) = &mut known {
                item.overview = item.overview.take().map(browse::overview_text);
            }
            self.open(id, cx);
            self.tv.known = known;
        }
    }

    /// Asks what the titles of the library can be filtered by.
    pub(super) fn load_filters(&mut self, cx: &mut Context<Self>, show: fn(&mut Self, media::FilterOptions)) {
        let Page::Library(id, _, options) = &self.page else {
            return;
        };
        let Some(client) = self.client.clone() else { return };
        let (id, kind) = (id.clone(), options.item_kind());
        let generation = self.generation.load(std::sync::atomic::Ordering::Relaxed);
        self.tv.facets_failed = false;
        let task = cx.background_spawn(async move { client.library_filters(&id, kind) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if generation != app.generation.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                match result {
                    Ok(options) => show(app, options.into()),
                    Err(e) => {
                        app.tv.facets_failed = true;
                        app.notice = e.to_string();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// With another width the page has other cards in a row. The one at the top stays there.
    fn keep_place(&mut self, row: usize, cards: &[Bounds<Pixels>], window: &mut Window) {
        let (top, offset) = (self.scroll.bounds().top(), self.scroll.offset());
        let (width, kept) = (window.viewport_size().width, &mut self.top_card);
        if kept.width != width {
            let at = kept.at.filter(|at| at.0 < self.content.rows.len());
            if at.is_some_and(|at| at.0 != row) {
                return;
            }
            (kept.width, kept.offset) = (width, offset.y);
            if let Some(card) = at.and_then(|at| cards.get(at.1)) {
                kept.offset -= card.top() + card.size.height * kept.hidden - top;
                self.scroll.set_offset(point(offset.x, kept.offset));
                window.request_animation_frame();
            }
        } else if kept.offset != offset.y && cards.last().is_some_and(|card| card.bottom() > top) {
            let found = top_card(cards, top).filter(|_| offset.y != px(0.));
            kept.at = found.map(|(n, _)| (row, n));
            (kept.hidden, kept.offset) = (found.map_or(0., |(_, hidden)| hidden), offset.y);
        }
    }

    fn library(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut index_bar = None;
        let mut view = div()
            .id(("body", self.generation.load(std::sync::atomic::Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .restrict_scroll_to_axis()
            .px(margin(window.rem_size() * 2., TV_SIDE))
            .pt(self.phone_room(window))
            .pb_8();
        if let Page::Library(_, _, options) = &self.page {
            let tab = options.tab();
            if !tab.is_empty() {
                let mut tabs = div().flex().flex_wrap().gap_2().pt_3();
                for (i, &label) in options.tabs().iter().enumerate() {
                    tabs = tabs.child(
                        tab_button(("section-tab", i), t(label), options.tab == i)
                            .h_8()
                            .text_sm()
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if let Page::Library(_, _, options) = &mut app.page {
                                    *options = browse::LibraryOptions {
                                        kind: std::mem::take(&mut options.kind),
                                        tab: i,
                                        ..Default::default()
                                    };
                                    app.offset = 0;
                                    app.reload(cx);
                                }
                            })),
                    );
                }
                view = view.child(tabs);
            }
            let playable = options.kind != "books" && !matches!(tab, "Suggestions" | "Upcoming" | "Genres" | "Studios");
            let mut toolbar = div().flex().flex_wrap().items_center().gap_2().pt_3();
            let total = self.tv_total();
            let size = self.content.rows.iter().map(|r| r.1.len()).sum::<usize>();
            let count = plural!("%{count} title", "%{count} titles", count = total);
            let count = count.replace(&total.to_string(), &grouped(total));
            let label = texts!("Play All");
            let command = "Play library";
            let play = div()
                .flex()
                .rounded_md()
                .overflow_hidden()
                .map(|d| Part::Play.dress(d.bg(accent(0x007ea5))))
                .child(
                    div()
                        .id(command)
                        .h_9()
                        .px_3()
                        .flex()
                        .gap_2()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .text_color(Part::Play.at(Place::Title).ink(0xffffff))
                        .child(Icon::new(IconName::Play).size_4())
                        .child(t(label))
                        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(t(label)).build(w, cx))
                        .when_else(
                            size > 0,
                            |d| {
                                d.cursor_pointer()
                                    .hover(|d| d.bg(veil(0xffffff24)))
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        if let Some(first) = app.content.rows.first().and_then(|r| r.1.first()).cloned()
                                        {
                                            app.media_action(command, vec![first], false, window, cx);
                                        }
                                    }))
                            },
                            |d| d.opacity(0.45),
                        ),
                );
            let count = div()
                .rounded_full()
                .bg(veil(0xffffff16))
                .px_3()
                .py_1()
                .text_sm()
                .child(count);
            toolbar = toolbar
                .child(count)
                .child(div().flex_1())
                .children(playable.then_some(play));
            for (name, icon, choices, selected) in [
                (
                    texts!("Filter"),
                    IconName::Funnel,
                    browse::FILTERS
                        .iter()
                        .map(|v| v.0)
                        .chain([texts!("More filters")])
                        .collect::<Vec<_>>(),
                    options.filter,
                ),
                (
                    texts!("Sort"),
                    IconName::ArrowDownAZ,
                    browse::SORTS
                        .iter()
                        .map(|v| v.0)
                        .chain([texts!("Ascending"), texts!("Descending")])
                        .collect(),
                    options.sort,
                ),
                (
                    texts!("View"),
                    if options.list {
                        IconName::List
                    } else {
                        IconName::Grid2x2
                    },
                    vec![texts!("Grid"), texts!("List")],
                    usize::from(options.list),
                ),
            ]
            .into_iter()
            .filter(|_| playable)
            {
                let app = cx.weak_entity();
                let descending = options.descending;
                let facets = options.facets.iter().filter(|value| !value.is_empty()).count();
                toolbar = toolbar.child(
                    Button::new(name)
                        .icon(icon)
                        .tooltip(if name == "View" {
                            t!("View", context = "noun")
                        } else {
                            t(name)
                        })
                        .when(name == "Filter" && (selected != 0 || facets > 0), |b| {
                            b.label(match (selected, facets) {
                                (0, _) => t!("Filtered").to_owned(),
                                (_, 0) => t(choices[selected]).to_owned(),
                                _ => format!("{} +{facets}", t(choices[selected])),
                            })
                        })
                        .dropdown_menu(move |mut menu, _, _| {
                            for (i, &label) in choices.iter().enumerate() {
                                let direction = name == "Sort" && i >= browse::SORTS.len();
                                if direction && i == browse::SORTS.len() {
                                    menu = menu.separator();
                                }
                                let checked = if direction {
                                    descending == (label == "Descending")
                                } else {
                                    i == selected
                                };
                                let app = app.clone();
                                menu = menu.item(PopupMenuItem::new(t(label)).checked(checked).on_click(
                                    move |_, _, cx| {
                                        if checked {
                                            return;
                                        }
                                        let _ = app.update(cx, |app, cx| {
                                            if label == "More filters" {
                                                app.load_filters(cx, |app, options| {
                                                    if let Page::Library(_, _, view) = &app.page {
                                                        let facets = view.facets.clone();
                                                        app.media_dialog =
                                                            Some(media::Dialog::Filters(options, facets));
                                                    }
                                                });
                                                return;
                                            }
                                            app.change_view(cx, |options| match name {
                                                "View" => options.list = i == 1,
                                                "Filter" => options.filter = i,
                                                _ if direction => options.descending = label == "Descending",
                                                _ => options.sort = i,
                                            });
                                        });
                                    },
                                ));
                            }
                            menu
                        }),
                );
            }
            if tab != "Suggestions" {
                view = view.child(toolbar);
            }
            let mut bar = div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .min_h_full()
                .py_1();
            // In the order of the names a letter leads to its titles. In another order it hides the ones without it.
            let jumps = options.sort == 0;
            let shown = if jumps { self.lines.letter } else { options.letter };
            for (i, letter) in [None, Some('#')].into_iter().chain(('A'..='Z').map(Some)).enumerate() {
                let label = letter.map_or_else(|| t!("All", context = "letters").to_owned(), |c| c.to_string());
                bar = bar.child(
                    letter_button(("letter", i), label, shown == letter)
                        .flex_shrink_0()
                        .w_9()
                        .px_0()
                        .h_6()
                        .text_sm()
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if jumps {
                                app.go_to_letter(letter, cx);
                            } else if let Page::Library(_, _, options) = &mut app.page {
                                options.letter = letter;
                                app.offset = 0;
                                app.reload(cx);
                            }
                        })),
                );
            }
            if !matches!(tab, "Suggestions" | "Upcoming" | "Episodes" | "Songs") {
                index_bar = Some(
                    div()
                        .id("alphabet")
                        .mr(margin(px(0.), TV_SIDE))
                        .pt(self.phone_room(window))
                        .w_12()
                        .h_full()
                        .flex_shrink_0()
                        .overflow_y_scroll()
                        .child(bar),
                );
            }
        }
        if self.page == Page::LiveTv {
            view = view.child(
                div()
                    .mt_4()
                    .flex()
                    .gap_2()
                    .child(
                        button("tv-guide", t!("TV Guide")).on_click(cx.listener(|app, _, _, cx| {
                            app.go(
                                Page::Guide(jiff::Timestamp::now().as_second().div_euclid(1800) * 1800),
                                cx,
                            )
                        })),
                    )
                    .child(
                        button("recordings", t!("Recordings"))
                            .on_click(cx.listener(|app, _, _, cx| app.go(Page::Recordings, cx))),
                    )
                    .when(self.policy.enable_live_tv_management, |d| {
                        d.child(
                            button("tv-schedule", t!("Schedule"))
                                .on_click(cx.listener(|app, _, _, cx| app.go(Page::Timers(false), cx))),
                        )
                    })
                    .child(button("tv-reload", t!("Refresh")).on_click(cx.listener(|app, _, _, cx| app.reload(cx)))),
            );
        }
        if self.page == Page::Home {
            view = view.child(self.plugins.slot("home", None, cx))
        }
        let is_search = matches!(self.page, Page::Search(_));
        if is_search {
            self.tv_more_results(cx);
            view = view.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_4()
                    .child(div().flex_1().child(Part::Search.on(Input::new(&self.search)))),
            );
        }
        if let Some(item) = self.tv_opened().cloned() {
            view = view.child(self.details(item, window, cx))
        }
        let mut cast_section = None;
        if let Some(item) = self.content.item.as_ref().filter(|item| !item.people.is_empty()) {
            let mut cast = div()
                .id("cast")
                .flex()
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .gap_4()
                .py_3();
            for (index, person) in item.people.iter().enumerate() {
                let mut face = div()
                    .size(rems(6.5))
                    .rounded_full()
                    .bg(veil(0xffffff15))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_2xl();
                let portrait = person
                    .primary_image_tag
                    .as_ref()
                    .and_then(|tag| self.detail_url(&person.id, tag, ImageKind::Primary, 220));
                if let Some(url) = portrait
                    && !matches!(self.images.get(&url), Some(None))
                {
                    face = self.image_frame(face.relative(), url, true);
                } else {
                    face = face.child(person.name.chars().take(1).collect::<String>());
                }
                let person_id = person.id.clone();
                let whole = Part::PersonBox.at(Place::Title);
                let whole = if whole.is_boxed() {
                    let words = Part::PersonText.at(Place::Title).ink(0xf6f6f6);
                    whole.dress(div()).text_color(words).py_2().px_1()
                } else {
                    div()
                };
                cast = cast.child(
                    whole
                        .id(("person", index))
                        .when(!person_id.is_empty() && !self.is_away(), |d| {
                            d.cursor_pointer()
                                .hover(|d| d.text_color(ink(0xffffff)))
                                .on_click(cx.listener(move |app, _, _, cx| app.open(person_id.clone(), cx)))
                        })
                        .w(rems(7.75))
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .child(face)
                        .child(
                            Part::PersonText
                                .on(div())
                                .max_w_full()
                                .text_ellipsis()
                                .text_sm()
                                .child(person.name.clone()),
                        )
                        .child(
                            div().max_w_full().text_ellipsis().text_xs().opacity(faint(0.7)).child(
                                person
                                    .role
                                    .clone()
                                    .unwrap_or_else(|| language::server_word(&person.kind)),
                            ),
                        ),
                );
            }
            cast_section = Some(
                div()
                    .child({
                        let spot = Part::Heading.at(Place::Title);
                        spot.on(div().mt_6().text_xl().child(spot.words(t!("Cast & Crew"))))
                    })
                    .child(cast),
            );
        }
        let next = self.tv_next().map(|next| next.id.clone());
        let (is_grid, total) = (self.is_grid(), self.tv_total());
        // Where the titles that are here start in the list, and the ones that the window needs.
        let start = if is_grid { self.offset } else { 0 };
        let mut shown = None;
        let rows = std::mem::take(&mut self.content.rows);
        let settings = self.store.get();
        let first = self.scroll.children_count().saturating_sub(self.live.drawn.len());
        let mut drawn = Vec::new();
        let previous_rows = self.shelves.len();
        self.shelves.resize_with(rows.len(), ScrollHandle::new);
        let mut order: Vec<_> = rows.iter().enumerate().collect();
        if self.content.is_from_disk {
            order.retain(|(_, (_, items))| !items.is_empty());
        } else if self.page == Page::Home {
            let place = |name: &str| browse::home_place(name, &settings.ui.home_sections);
            order.retain(|(_, (name, _))| place(name).is_some());
            order.sort_by_key(|(_, (name, _))| place(name));
        }
        if let Page::Search(term) = &self.page {
            order.retain(|(_, (_, items))| !items.is_empty());
            if order.is_empty() && self.tv.is_complete && !self.tv_has_old_results() {
                view = view.child(t!("Nothing found for \"%{term}\"", term = term));
            }
        }
        let tab = match &self.page {
            Page::Library(_, _, options) => options.tab(),
            _ => "",
        };
        // The season on the page of a show has the next episode too.
        let is_show = self.content.item.as_ref().is_some_and(|item| item.kind == "Series");
        let has_season = is_show && has_season(&rows, next.as_ref());
        order.retain(|(_, (name, _))| !has_season || name != "Next Up");
        for (index, (name, items)) in order {
            let recommendations =
                matches!(name.as_str(), "More Like This" | "Collections") && self.content.item.is_some();
            if recommendations {
                drawn.extend(cast_section.is_some().then_some(None));
                view = view.children(cast_section.take());
            }
            let home = self.page == Page::Home;
            let library = home && index == 0 && !self.content.is_from_disk;
            let season_row = (is_show && name == "Episodes")
                || (name.starts_with("More from ")
                    && self.content.item.as_ref().is_some_and(|item| item.kind == "Episode"));
            let live = self.page == Page::LiveTv || (home && name == "On Now");
            let wide = live
                || library
                || season_row
                || matches!(tab, "Upcoming" | "Studios" | "Episodes")
                || (is_search && tv::WIDE.contains(&name.as_str()))
                || matches!(
                    name.as_str(),
                    "Continue Watching" | "Next Up" | "Episodes" | "Extras" | "Trailers" | "Special Features"
                );
            if season_row
                && !is_show
                && index >= previous_rows
                && let Some(current) = self.content.item.as_ref()
                && let Some(position) = items.iter().position(|ep| ep.id == current.id)
            {
                self.shelves[index].scroll_to_item(position);
            }
            let scale = window.rem_size() / px(16.);
            let hidden = (margin(px(32.) * scale, TV_SIDE) - px(32.) * scale) * 2.;
            let hidden = f32::from(hidden + index_bar.as_ref().map_or(px(0.), |_| margin(px(0.), TV_SIDE))) / scale;
            let area = f32::from(phone::page_width(window)) / scale - if index_bar.is_some() { 112. } else { 64. };
            let area = area - hidden - if is_tv() { tv::INSIDE * 16. } else { 0. };
            let list = match &self.page {
                Page::Library(_, _, options) => options.list,
                _ => name == "Tracks" || (name == "Episodes" && settings.ui.episode_list && !is_search && !is_show),
            };
            let shelf = home || is_search || season_row || recommendations || tab == "Suggestions";
            // A theme that sets the margins of a card means the whole space between two of them.
            let place = self.place();
            let (gap, below) = look::now().space(place).unwrap_or((14., 14.));
            let columns = settings.ui.media_columns;
            let cols = match (library, columns) {
                (true, Some(n)) => {
                    let count = if n == 0 { items.len() } else { n };
                    (count as f32).min(((area + gap - 14.) / (98. + gap)).floor()).max(1.)
                }
                _ => ((area + gap - 14.) / (gap + if wide { 241. } else { 150. }))
                    .floor()
                    .max(1.),
            };
            let width = ((area + gap) / cols - gap).floor();
            if is_show && season_row && self.shelves[index].children_count() == 0 {
                // It starts at the next episode.
                let place = items.iter().position(|episode| Some(&episode.id) == next.as_ref());
                let x = place.unwrap_or(0) as f32 * scale * (width + gap);
                self.shelves[index].set_offset(point(px(-x), px(0.)));
            }
            let image_width = if list {
                (area * 0.34).clamp(80., if wide { 320. } else { 128. })
            } else {
                width
            };
            let is_square = |item: &Item| {
                matches!(
                    item.kind.as_str(),
                    "Audio" | "MusicAlbum" | "MusicArtist" | "Genre" | "MusicGenre" | "Photo" | "PhotoAlbum"
                )
            };
            let image_height = |item: &Item, width: f32| {
                width
                    * scale
                    * if wide {
                        0.5625
                    } else if is_square(item) {
                        1.
                    } else {
                        1.5
                    }
            };
            if let Some(first) = items.first() {
                let lines = window.viewport_size().height / px(image_height(first, image_width));
                self.fits = (lines.ceil() as usize * if list { 1 } else { cols as usize }, wide);
            }
            if let Some(first) = items.first().filter(|_| is_grid) {
                let (across, high) = ((width + gap) * scale, image_height(first, image_width));
                self.lines
                    .set_look(if list { 1 } else { cols as usize }, px(width * scale), list);
                let usual = px(high) + window.rem_size() * 4.5;
                shown = Some((self.lines_here(total, px(across), usual, window), wide));
            }
            let lines = shown.as_ref().map(|(lines, _)| lines);
            let (app, shelf_cards) = (cx.weak_entity(), shelf.then(|| self.shelves[index].clone()));
            let row = div().when(!is_grid, |row| {
                row.on_children_prepainted(move |cards, window, cx| {
                    // A row that scrolls keeps the places of its cards itself.
                    let first = shelf_cards.as_ref().and_then(|shelf| shelf.bounds_for_item(0));
                    let cards = first.map_or(cards, |first| vec![first]);
                    let _ = app.update(cx, |app, _| app.keep_place(index, &cards, window));
                })
            });
            let row = row
                .id(("row", index))
                .flex()
                .gap_x(rems(gap / 16.))
                .gap_y(rems(below / 16.));
            let mut row = row.py_2().when_else(
                shelf,
                |d| {
                    d.overflow_x_scroll()
                        .restrict_scroll_to_axis()
                        .track_scroll(&self.shelves[index])
                },
                |d| d.flex_wrap(),
            );
            if items.is_empty() {
                row = row.child(t!("No results"))
            }
            let (whole, words) = if library {
                (Part::LibraryBox.at(place), Part::LibraryText.at(place))
            } else {
                (Part::CardBox.at(place), Part::CardText.at(place))
            };
            // Words in a box of the theme do not touch its border.
            let inside = |text: Div| text.when(whole.is_boxed(), |d| d.px(rems(0.6)));
            // A season can have hundreds of episodes, and a search can find more. The ones that are far away only have a
            // place, so the row has to stay as high as its highest card so far.
            let is_long = season_row || is_search;
            let (handle, screen) = (self.shelves[index].clone(), window.viewport_size().width);
            let is_same = |card: Bounds<Pixels>| (card.size.width - px(width * scale)).abs() < px(1.);
            if is_long && handle.bounds_for_item(0).is_some_and(is_same) {
                row = row.min_h(handle.bounds().size.height);
            }
            let has_news = self.has_news(name, items);
            let mut cards = Vec::new();
            for at in lines.map_or(0..items.len(), |lines| lines.before.start..lines.here.end) {
                let Some((n, item)) = at.checked_sub(start).and_then(|n| Some((n, items.get(n)?))) else {
                    // The server has not sent it yet.
                    let image = div().w(px(image_width * scale)).rounded_md().bg(raise(0x252a31));
                    let image = image.when(self.styles.elegant, |d| d.rounded_xl());
                    let image = Part::CardImage.at(place).round(image);
                    let image = image.h(px(items.first().map_or(0., |first| image_height(first, image_width))));
                    let card = div().flex_shrink_0().child(image);
                    let card = card.when_else(list, |d| d.w_full(), |d| d.w(px(width * scale)));
                    cards.push(card.into_any_element());
                    continue;
                };
                let card = handle.bounds_for_item(n).filter(|_| is_long);
                if card.is_some_and(|card| is_far(card, handle.offset().x, handle.bounds(), screen)) {
                    let card = div().flex_shrink_0().w(px(width * scale));
                    cards.push(card.into_any_element());
                    continue;
                }
                let title = browse::card_name(item);
                // The line is there before its words, so that the page does not move then.
                let filled = |words: String| if words.is_empty() { "\u{a0}".into() } else { words };
                let news = (has_news && item.kind == "Series").then(|| filled(self.news_of(&item.id)));
                let (caption, sub) = if live {
                    (
                        (title.clone(), vec![]),
                        item.current_program.as_ref().map(|show| (show.name.clone(), vec![])),
                    )
                } else if item.kind == "Episode" {
                    let series = item.series_name.as_deref().unwrap_or_default();
                    let mut lines = settings
                        .ui
                        .episode_format
                        .as_ref()
                        .map_or(browse::EPISODE_PRESETS[0].1, |lines| {
                            lines.each_ref().map(String::as_str)
                        });
                    if !wide && settings.ui.episode_format.is_none() && !series.is_empty() {
                        lines.swap(0, 1);
                    }
                    let [mut first, mut second] = lines.map(|pattern| {
                        browse::episode_label(
                            pattern,
                            &title,
                            series,
                            item.parent_index_number.unwrap_or_default(),
                            item.index_number.unwrap_or_default(),
                        )
                    });
                    if first.0.trim().is_empty() {
                        std::mem::swap(&mut first, &mut second);
                    }
                    if first.0.trim().is_empty() {
                        first.0 = title.clone();
                    }
                    (first, (!second.0.trim().is_empty()).then_some(second))
                } else {
                    let detail = news.or_else(|| detail(item, tab, is_show));
                    ((title.clone(), Vec::new()), detail.map(|detail| (detail, Vec::new())))
                };
                let left = tv::time_left(item).filter(|_| !live);
                let weak = cx.weak_entity();
                let caption_text = |(text, links): (String, Vec<std::ops::Range<usize>>), line: usize| {
                    let Some(series) = item
                        .series_id
                        .clone()
                        .filter(|id| !links.is_empty() && !id.is_empty() && id != &item.id)
                    else {
                        let spot = if line == 0 { words } else { Part::CardMore.at(place) };
                        return spot.words(text).into_any_element();
                    };
                    let app = weak.clone();
                    InteractiveText::new(("series-caption", line), StyledText::new(text))
                        .on_click(links, move |_, _, cx| {
                            cx.stop_propagation();
                            let _ = app.update(cx, |app, cx| app.open(series.clone(), cx));
                        })
                        .into_any_element()
                };
                // Without the server everything on the page is here.
                let mark = self.mark_of(&item.id).filter(|_| !self.is_away());
                let image_width = if is_square(item) && list { 72. } else { image_width };
                let (app, asker) = (cx.weak_entity(), cx.weak_entity());
                let picture = near(
                    move |is_visible, cx| {
                        let picture = app.update(cx, |app, cx| {
                            let item = app.content.rows.get(index)?.1.get(n)?.clone();
                            Some(app.picture(&item, wide, is_visible.then_some((index, n, cx))))
                        });
                        picture.ok().flatten().unwrap_or_else(div).into_any_element()
                    },
                    move |distance, cx| {
                        let _ = asker.update(cx, |app, _| app.ask_for((index, n), wide, distance));
                    },
                );
                let card = whole
                    .dress(div().rounded_md())
                    .id(("card", at))
                    .group("media-card")
                    .flex_shrink_0()
                    .cursor_pointer()
                    .when_else(
                        list,
                        |d| d.w_full().flex().items_start().gap_4(),
                        |d| d.w(px(width * scale)),
                    )
                    .hover(|s| whole.touched(Touch::Hover).on(s))
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(image_width * scale))
                            .h(px(image_height(item, image_width)))
                            .child(picture),
                    )
                    .child(
                        inside(div())
                            .when(whole.is_boxed(), |d| d.pb(rems(0.45)))
                            .when(list, |d| d.flex_1().min_w_0())
                            .when(!words.is_hidden() || list, |d| {
                                d.child({
                                    words.on(div()
                                        .mt_1()
                                        .when_else(
                                            list,
                                            |d| d.text_lg().font_weight(FontWeight::MEDIUM),
                                            |d| if is_grid { d.truncate() } else { d.text_ellipsis() },
                                        )
                                        .child(caption_text(caption, 0)))
                                })
                            })
                            .when(sub.is_some() || left.is_some() || mark.is_some(), |el| {
                                // The sign of a download needs a line, also without words.
                                let empty = || mark.filter(|_| left.is_none()).map(|_| Default::default());
                                let sub = sub.or_else(empty);
                                let has_name = sub.is_some();
                                let name = sub.map(|subtitle| caption_text(subtitle, 1));
                                let line = div().text_sm().text_color(dim(0xa9a9a9));
                                let line = match left {
                                    None if is_grid => line.truncate().children(name),
                                    None => line.text_ellipsis().children(name),
                                    // Without enough room the name gets shorter, and never the time.
                                    Some(left) => line
                                        .flex()
                                        .children(name.map(|name| div().min_w_0().truncate().child(name)))
                                        .child(div().flex_none().child(if has_name {
                                            format!(" \u{b7} {left}")
                                        } else {
                                            left
                                        })),
                                };
                                let line = line.when_some(mark, |line, mark| {
                                    let place = div().absolute().left_0().top_0().h_full();
                                    let mark = place.flex().items_center().child(downloads::small(mark));
                                    line.relative().pl(rems(1.25)).child(mark)
                                });
                                let label = Part::CardMore.at(place).on(line);
                                let mut label = if item.kind != "Episode" && !live {
                                    match settings.ui.year_alignment.as_str() {
                                        "Center" => label.text_center(),
                                        "Right" => label.text_right(),
                                        _ => label.text_left(),
                                    }
                                } else {
                                    label
                                };
                                el.child(match label.style().text.text_align {
                                    Some(TextAlign::Center) => label.justify_center(),
                                    Some(TextAlign::Right) => label.justify_end(),
                                    _ => label,
                                })
                            })
                            .when(list, |d| {
                                d.when_some(item.overview.clone(), |d, text| {
                                    d.child(div().mt_2().text_sm().opacity(faint(0.85)).child(text))
                                })
                            }),
                    )
                    .on_click(cx.listener(move |app, _, window, cx| {
                        // More titles can have come before it.
                        let n = if is_grid { at.saturating_sub(app.offset) } else { n };
                        app.open_card(index, n, window, cx)
                    }));
                // A finger cannot point at the buttons on the card, so a long press opens the menu.
                cards.push(if Self::has_card_menu(item) && self.is_on_phone() {
                    self.phone_card_menu(card, (index, n), cx).into_any_element()
                } else if Self::has_card_menu(item) {
                    let app = cx.weak_entity();
                    card.context_menu(move |menu, window, cx| {
                        Self::card_menu(fitted(menu, window), &app, (index, n), true, cx)
                    })
                    .occlude(true)
                    .into_any_element()
                } else {
                    card.into_any_element()
                });
            }
            // Without a tab the row has the name of its library.
            let title = match &self.page {
                _ if is_show && season_row => browse::season_title(items).unwrap_or_else(|| browse::row_title(name)),
                Page::Library(_, _, options) if options.tab == 0 => name.clone(),
                Page::Search(_) => known(name),
                _ if self.content.is_from_disk => known(name),
                _ => browse::row_title(name),
            };
            let heading_part = Part::Heading.at(place);
            let mut heading = div().id(("heading", index)).mt_5().flex().items_center().child(
                heading_part.on(div()
                    .flex_1()
                    .min_w_0()
                    .text_xl()
                    .font_weight(FontWeight::MEDIUM)
                    .child(heading_part.words(title))),
            );
            if !cfg!(mobile) && shelf && items.len() > cols as usize {
                for (id, glyph, direction) in [("previous", "\u{e76b}", 1.), ("next", "\u{e76c}", -1.)] {
                    let handle = self.shelves[index].clone();
                    heading = heading.child(icon(Part::Arrow, id, glyph).h_8().on_click(cx.listener(
                        move |_, _, _, cx| {
                            let x = handle.offset().x + px(direction * scale * cols * (width + gap));
                            handle.set_offset(point(x.clamp(-handle.max_offset().x, px(0.)), px(0.)));
                            cx.notify();
                        },
                    )));
                }
            }
            let nth = rows[..index].iter().filter(|(other, _)| other == name).count();
            let label = (name.clone(), nth);
            let anchor = self.live.anchor.take_if(|(row, _)| *row == label);
            drawn.push(Some(label));
            let anchor = anchor.map(|(_, end)| {
                self.scroll.scroll_to_top_of_item(first + drawn.len());
                drawn.push(None);
                div().relative().top(-end)
            });
            drawn.push(None);
            view = view.child(heading).children(anchor).child(match lines {
                Some(lines) => self.place_lines(row, lines, start..start + items.len(), cards, cx),
                None => row.children(cards),
            });
        }
        drawn.extend(cast_section.is_some().then_some(None));
        view = view.children(cast_section);
        self.live.anchor = None;
        self.content.rows = rows;
        if let Some((lines, wide)) = shown {
            self.look_around(&lines, wide, cx);
        }
        if !is_grid && !matches!(self.page, Page::Library(..)) && (self.offset > 0 || self.content.more) {
            let mut pager = div().flex().gap_3().mt_4();
            for (label, next) in [(texts!("Previous"), false), (texts!("Next"), true)] {
                if if next { self.content.more } else { self.offset > 0 } {
                    pager = pager.child(button(label, t(label)).on_click(cx.listener(move |app, _, _, cx| {
                        app.turn(next, cx);
                    })));
                }
            }
            drawn.push(None);
            view = view.child(pager);
        }
        if self.loading {
            drawn.push(None);
            view = view.child(div().py_4().text_color(dim(0xaaaaaa)).child(t!("Loading...")))
        }
        self.live.drawn = drawn;
        div()
            .size_full()
            .flex()
            .child(view.flex_1().min_w_0())
            .children(index_bar)
            .into_any_element()
    }
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.styles.frame(window, cx);
        if self.is_covered() && !self.phone_wants_pictures() {
            self.stop_loading();
        }
        {
            let mut requests = self.requests.borrow_mut();
            requests.visible.clear();
            requests.nearby.clear();
            requests.built.clear();
        }
        let mut root = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .when(cfg!(windows), |d| d.font_family("Segoe UI"))
            .text_color(ink(0xf6f6f6))
            .map(|d| Part::Page.font(d))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|app, event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.control {
                    let step = match event.keystroke.key.as_str() {
                        "=" | "+" => Some(10),
                        "-" => Some(-10),
                        "0" => Some(0),
                        _ => None,
                    };
                    if let Some(delta) = step {
                        app.change_scale(delta, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                // Enter gives the answer that changes nothing, if no dialog of a plugin lies over the question.
                let is_asked = matches!(app.media_dialog, Some(media::Dialog::Ask(_))) && !app.plugins.has_dialog();
                let is_no = event.keystroke.key == "escape" || (is_asked && event.keystroke.key == "enter");
                if is_no && app.close_dialog() {
                    // A field of the dialog would keep the keys.
                    app.focus.focus(window, cx);
                    cx.stop_propagation();
                    return cx.notify();
                }
                if event.keystroke.key == "escape" && app.stop_sign_in(cx) {
                    return cx.stop_propagation();
                }
                if app.client.is_some() && app.focus.is_focused(window) {
                    app.plugins.key(&event.keystroke);
                }
                // A field over the player gets the letters.
                let is_typing = window.has_focused_input(cx);
                if let Some(video) = app.video.as_mut().filter(|v| !v.minimized && !is_typing) {
                    match event.keystroke.key.as_str() {
                        key @ ("i" | "enter" | "space") if event.is_held || !video.is_new_press(key, LET_GO) => {}
                        "enter" | "space" => video.confirm(window),
                        key @ ("left" | "right" | "j" | "l") => app.seek_by_key(key, matches!(key, "left" | "j")),
                        key => video.key(key, window),
                    }
                    cx.stop_propagation();
                    cx.notify()
                } else if app.photos.is_some() {
                    cx.stop_propagation();
                    // It would start and stop the slideshow all the time.
                    if !(event.is_held && event.keystroke.key == "space") {
                        app.photo_key(&event.keystroke.key, window, cx);
                    }
                } else if app.reader.is_some() {
                    cx.stop_propagation();
                    app.reader_key(&event.keystroke.key, window, cx);
                } else if event.keystroke.key == "f11" || (event.keystroke.key == "escape" && window.is_fullscreen()) {
                    window.toggle_fullscreen();
                    cx.notify();
                } else if event.keystroke.key == "escape" && !app.history.is_empty() {
                    cx.stop_propagation();
                    // The field of this page would keep the keys.
                    app.focus.focus(window, cx);
                    app.back(cx)
                }
            }))
            .on_key_up(cx.listener(|app, event: &KeyUpEvent, window, cx| {
                app.tv_release(&event.keystroke.key, window, cx);
            }))
            .child(screensaver::mouse(cx))
            .child(live::follow_scrolls(cx));
        let controls = (is_tv() && self.watching()).then(|| self.tv_player(window, cx));
        let controls = controls.or_else(|| self.phone_player(window, cx));
        if let Some(video) = self.video.as_ref().filter(|v| !v.minimized) {
            let slot = controls.unwrap_or_else(|| {
                let now = video.session.as_ref().and_then(|session| session.now_playing());
                self.plugins.slot("player", now.as_ref().map(|n| &n.item), cx)
            });
            root = root.child(video.view(window, cx, slot));
        } else {
            root = look::now().page(self.place(), root.bg(look::page(0x101010)));
            let is_framed = is_tv() && self.client.is_some();
            let is_on_phone = self.is_on_phone();
            if self.client.is_some() && !is_framed && !is_on_phone {
                let width = window.viewport_size().width / window.rem_size() * 16.;
                let compact = width < 830.;
                let settings = self.store.get();
                let pins = settings
                    .ui
                    .pinned_libraries
                    .get(self.library_profile())
                    .into_iter()
                    .flatten()
                    .filter_map(|id| self.libraries.iter().find(|(key, ..)| key == id))
                    .collect::<Vec<_>>();
                let shortcuts: Vec<_> = SHORTCUTS
                    .iter()
                    .map(|&(label, glyph, default)| (label, glyph, placement(&settings.ui, label, default)))
                    .collect();
                let shortcuts = if self.is_away() {
                    offline::SHORTCUTS.to_vec()
                } else {
                    shortcuts
                };
                let right_count = shortcuts
                    .iter()
                    .filter(|(label, _, pos)| {
                        *pos == Placement::BesideAvatar || (*label == "Settings" && *pos == Placement::Menu)
                    })
                    .count();
                #[cfg(any(windows, target_os = "linux"))]
                let right_count = right_count + usize::from(self.update.is_some());
                let center_width: usize = shortcuts
                    .iter()
                    .map(|(label, _, pos)| match pos {
                        Placement::Text => 48 + letters(t(label)) * 9,
                        Placement::Icon => 56,
                        _ => 0,
                    })
                    .sum();
                let stacked = width < (center_width + 180 * pins.len() + 2 * (100 + 48 * right_count).max(210)) as f32;
                let (side, above) = look::now().header_gap();
                let mut header = Part::Header
                    .dress(div().bg(panel(0x080808)))
                    .mx(rems(side / 16.))
                    .mt(rems(above / 16.))
                    .flex()
                    .items_center()
                    .h_16()
                    .flex_shrink_0()
                    .px_5();
                let left = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .when(!self.history.is_empty(), |d| {
                        d.child(
                            icon(Part::HeaderButton, "back", "\u{e72b}")
                                .on_click(cx.listener(|app, _, _, cx| app.back(cx))),
                        )
                    })
                    .children((!Part::Logo.is_hidden()).then(|| {
                        let name = settings.active().map(|s| s.name.trim());
                        let brand = brand(window, cx, name.filter(|n| !n.is_empty()).unwrap_or("Kasafin"));
                        Part::HeaderTitle
                            .on(brand)
                            .id("brand-home")
                            .cursor_pointer()
                            .on_click(cx.listener(|app, _, _, cx| app.go(Page::Home, cx)))
                    }));
                let mut tabs = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(stacked, |d| d.w_full().flex_wrap().justify_center());
                let mut right = div()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .justify_end()
                    .flex()
                    .gap_1()
                    .when(stacked, |d| d.flex_none().max_w(relative(0.8)).flex_wrap());
                let elegant = self.styles.elegant;
                let style_tab = |tab: Stateful<Div>, active: bool| {
                    let part = if active { Part::TabOn } else { Part::Tab };
                    let tab = tab
                        .max_w(rems(11.))
                        .truncate()
                        .px_3()
                        .bg(transparent_black())
                        .when(active, |d| d.bg(raise_more(0x404040)).text_color(ink(0xffffff)))
                        .when(elegant, |d| d.rounded_full().border_0().h_8().text_sm().px_5());
                    part.on(tab)
                        .hover(move |s| part.hover(s.bg(raise_more(0x404040)).text_color(ink(0xffffff))))
                        .when(compact, |d| d.px_2().text_sm())
                };
                let mut entries = vec![Some((texts!("Profile"), IconName::CircleUser))];
                if self.policy.sync_play_access != "None" {
                    entries.push(Some(("SyncPlay", IconName::Users)));
                }
                if self.policy.enable_live_tv_access {
                    entries.push(Some((texts!("Live TV"), IconName::Tv)));
                }
                if self.policy.is_administrator {
                    entries.push(Some((texts!("Admin Panel"), IconName::Server)));
                }
                #[cfg(any(windows, target_os = "linux"))]
                if let Some(version) = self.update.as_ref().map(|update| update.version.to_string()) {
                    let (glyph, tip) = if self.downloading {
                        (IconName::LoaderCircle, t!("Updating to %{version}", version = version))
                    } else {
                        (
                            IconName::Download,
                            t!("Restart and install %{version}", version = version),
                        )
                    };
                    right = right.child(
                        round_button(Part::HeaderButton, "update")
                            .size_9()
                            .child(Icon::new(glyph).size_5())
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                            })
                            .on_click(cx.listener(|app, _, _, cx| {
                                if app.downloading {
                                    return;
                                }
                                let Some(update) = app.update.clone() else { return };
                                app.downloading = true;
                                let cached = app.installer.take();
                                let download = cx.background_spawn(async move {
                                    match cached {
                                        Some(installer) => Ok(installer),
                                        None => update.download().map_err(|e| e.to_string()),
                                    }
                                });
                                cx.spawn(async move |this, cx| {
                                    let result = download.await;
                                    let Ok(Some(task)) = this.update(cx, |app, cx| {
                                        let installer = match result {
                                            Ok(installer) => installer,
                                            Err(e) => {
                                                app.downloading = false;
                                                app.notice = t!("Update failed. %{error}", error = e);
                                                cx.notify();
                                                return None;
                                            }
                                        };
                                        if let Err(e) = app.store.flush() {
                                            app.downloading = false;
                                            app.notice = e.to_string();
                                            app.installer = Some(installer);
                                            cx.notify();
                                            return None;
                                        }
                                        Some(cx.background_spawn(async move {
                                            let result = installer.install().map_err(|e| e.to_string());
                                            (installer, result)
                                        }))
                                    }) else {
                                        return;
                                    };
                                    let (installer, result) = task.await;
                                    let _ = this.update(cx, |app, cx| {
                                        app.downloading = false;
                                        app.installer = Some(installer);
                                        match result {
                                            #[cfg(windows)]
                                            Ok(()) => cx.quit(),
                                            #[cfg(target_os = "linux")]
                                            Ok(()) => {
                                                cx.set_restart_path(super::update::INSTALLED.into());
                                                cx.restart()
                                            }
                                            Err(e) => app.notice = t!("Update failed. %{error}", error = e),
                                        }
                                        cx.notify();
                                    });
                                })
                                .detach();
                                cx.notify();
                            })),
                    );
                }
                if !self.is_away() {
                    right = right.children(self.downloads_button(cx));
                }
                for &(label, glyph, pos) in &shortcuts {
                    if label == "Themes" {
                        for (i, (id, name, kind)) in pins.iter().enumerate() {
                            let active = matches!(&self.page, Page::Library(key, ..) if key == id);
                            let options = browse::LibraryOptions {
                                kind: kind.clone(),
                                ..Default::default()
                            };
                            let page = Page::Library(id.clone(), name.clone(), options);
                            tabs = tabs.child(
                                style_tab(
                                    bare_button(("library-tab", i)).child(Part::Tab.words(name.clone())),
                                    active,
                                )
                                .on_click(cx.listener(move |app, _, _, cx| app.go(page.clone(), cx))),
                            );
                        }
                    }
                    if pos == Placement::Menu {
                        entries.push(Some((label, glyph)));
                    }
                    if pos == Placement::BesideAvatar || (label == "Settings" && pos == Placement::Menu) {
                        right = right.child(
                            round_button(Part::HeaderButton, label)
                                .size_9()
                                .child(Icon::new(glyph).size_5())
                                .tooltip(move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(t(label)).build(window, cx)
                                })
                                .on_click(cx.listener(move |app, _, window, cx| app.shortcut(label, window, cx))),
                        );
                    }
                    if !matches!(pos, Placement::Text | Placement::Icon) {
                        continue;
                    }
                    // Some themes have no tabs at all, but a menu at the side that the app does not have.
                    if label == "Favorites" && Part::Tab.is_hidden() && !Part::TabOn.is_hidden() {
                        continue;
                    }
                    let active = match self.page {
                        Page::Home => label == "Home",
                        Page::Favorites => label == "Favorites",
                        Page::Playlists => label == "Playlists",
                        Page::Themes => label == "Themes",
                        Page::Plugins => label == "Plugins",
                        Page::Settings => label == "Settings",
                        Page::Downloads(_) => label == "Downloads",
                        Page::Search(_) => label == "Search",
                        _ => false,
                    };
                    let tab = if pos == Placement::Icon {
                        bare_button(label)
                            .child(Icon::new(glyph).size_5())
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(t(label)).build(window, cx)
                            })
                    } else {
                        bare_button(label).child(Part::Tab.words(t(label)))
                    };
                    tabs = tabs.child(
                        style_tab(tab, active)
                            .on_click(cx.listener(move |app, _, window, cx| app.shortcut(label, window, cx))),
                    );
                }
                let pages = self.plugins.pages();
                let pages: Vec<_> = pages.map(|(name, route)| (name.to_owned(), route.to_owned())).collect();
                let own = entries.len();
                entries.extend([
                    None,
                    Some((texts!("Select Server"), IconName::Server)),
                    Some((texts!("Sign Out"), IconName::LogOut)),
                    None,
                    Some((texts!("Exit Application"), IconName::Power)),
                ]);
                let target = cx.weak_entity();
                let username = settings.active().map(|s| s.user_name.clone()).unwrap_or_default();
                let avatar = self.avatar.clone().and_then(|url| self.artwork(url));
                let face = match avatar {
                    Some(image) => img(image)
                        .size_9()
                        .rounded_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    None => div()
                        .size_9()
                        .rounded_full()
                        .map(|d| look::faced(d, 0x405166))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(username.chars().next().unwrap_or('?').to_uppercase().to_string())
                        .into_any_element(),
                };
                right = right.child(
                    Button::new("account")
                        .ghost()
                        .size_10()
                        .p_0()
                        .rounded_full()
                        .tooltip(username)
                        .child(face)
                        .dropdown_menu(move |mut menu, _, _| {
                            for (n, entry) in entries.iter().enumerate() {
                                for (name, route) in pages.iter().filter(|_| n == own) {
                                    let (target, route) = (target.clone(), route.clone());
                                    menu = menu.item(PopupMenuItem::new(name.clone()).icon(IconName::Puzzle).on_click(
                                        move |_, _, cx| {
                                            let _ = target.update(cx, |app, cx| {
                                                // The plugin can be off since the menu is open.
                                                if app.plugins.pages().any(|(_, known)| known == route) {
                                                    app.go(Page::Custom(route.clone()), cx);
                                                }
                                            });
                                        },
                                    ));
                                }
                                if let Some((label, glyph)) = *entry {
                                    let target = target.clone();
                                    menu = menu.item(PopupMenuItem::new(t(label)).icon(glyph).on_click(
                                        move |_, window, cx| {
                                            let _ = target.update(cx, |app, cx| match label {
                                                "Sign Out" => app.ask_to_sign_out(),
                                                _ => app.shortcut(label, window, cx),
                                            });
                                        },
                                    ));
                                } else {
                                    menu = menu.separator();
                                }
                            }
                            menu
                        }),
                );
                // A theme can put all tabs, and all buttons at the right, on one ground.
                if Part::Tabs.at(Place::Home).is_boxed() {
                    tabs = Part::Tabs.dress(div()).p_1().child(tabs);
                }
                if Part::HeaderButtons.at(Place::Home).is_boxed() {
                    let group = Part::HeaderButtons.dress(div()).px_2().py_1().child(right.flex_none());
                    right = div().flex_1().min_w_0().flex().justify_end().child(group);
                }
                header = if stacked {
                    header
                        .flex_col()
                        .h_auto()
                        .px_2()
                        .py_1()
                        .child(div().w_full().flex().items_center().child(left).child(right))
                        .child(tabs)
                } else {
                    header.child(left).child(tabs).child(right)
                };
                root = root.child(header);
            }
            if let Some(group) = &self.group
                && self.page != Page::SyncPlay
                && !is_framed
                && !is_on_phone
            {
                root = root.child(
                    div().flex().justify_center().child(
                        button("current-group", format!("SyncPlay | {}", group.name))
                            .on_click(cx.listener(|app, _, _, cx| app.go(Page::SyncPlay, cx))),
                    ),
                );
            }
            root = root.children(self.away_strip(window, cx).filter(|_| !is_framed));
            if !is_on_phone {
                root = root.children(self.media_bar(cx));
            }
            if !self.notice.is_empty() && !is_tv() && !phone::is_phone() {
                root = root.child(
                    div()
                        .id("notice")
                        .mx(margin(window.rem_size() * 2., TV_SIDE))
                        .my_2()
                        .p_3()
                        .rounded_md()
                        .border_1()
                        .border_color(line(0x565656))
                        .bg(raise(0x292929))
                        .map(|d| Part::Message.on(d))
                        .cursor_pointer()
                        .child(self.notice.clone())
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.notice.clear();
                            cx.notify()
                        })),
                );
            }
            let tv_page = self.tv_page(window, cx);
            let is_old = is_framed && tv_page.is_none();
            let mut phone_line = None;
            let content = if let Some(page) = tv_page {
                page
            } else if let Some(page) = self.phone_page(window, cx) {
                phone_line = Some(page.line);
                page.content
            } else if let Some(page) = self.phone_sign_in(window, cx) {
                page
            } else if let Some(name) = &self.signing_in {
                let stop = cx.listener(|app, _, _, cx| {
                    app.stop_sign_in(cx);
                });
                let form = div()
                    .flex()
                    .flex_col()
                    .w(rems(22.1875))
                    .max_w_full()
                    .gap_4()
                    .child(div().flex().justify_center().mb_5().child(brand(window, cx, "Kasafin")))
                    .child(div().text_center().child(t!("Connecting to %{server}", server = name)))
                    .child(button("stop-sign-in", t!("Cancel")).on_click(stop));
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(form)
                    .into_any_element()
            } else if self.client.is_none() {
                let mut form = div()
                    .flex()
                    .flex_col()
                    .w(rems(22.1875))
                    .max_w_full()
                    .gap_4()
                    .child(div().flex().justify_center().mb_5().child(brand(window, cx, "Kasafin")));
                let saved = &self.store.get().servers;
                for (i, server) in saved.iter().enumerate().filter(|_| self.reset.is_none()) {
                    let server = server.clone();
                    form = form.child(
                        button(("server", i), format!("{} · {}", server.name, server.user_name))
                            .truncate()
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.tv_stop_sign_in(cx);
                                app.login(Some(server.clone()), false, window, cx)
                            })),
                    );
                }
                if let Some((_, file)) = &self.reset {
                    form = form
                        .child(t!("Enter the PIN from this file on the server:"))
                        .child(div().text_sm().text_color(dim(0xcacaca)).child(file.clone()));
                }
                let fields = [
                    (texts!("Server"), &self.address),
                    (texts!("Username"), &self.username),
                    (
                        if self.reset.is_some() {
                            texts!("PIN")
                        } else {
                            texts!("Password")
                        },
                        &self.password,
                    ),
                ];
                for (label, input) in fields.into_iter().skip(if self.reset.is_some() { 2 } else { 0 }) {
                    form = form.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_sm().text_color(dim(0xcacaca)).child(t(label)))
                            .child(Part::SignInField.on(Input::new(input))),
                    );
                    if label != "Server" {
                        continue;
                    }
                    for (i, server) in self.found.iter().enumerate() {
                        if saved.iter().any(|known| known.id == server.id) {
                            continue;
                        }
                        let address = server.address.clone();
                        form = form.child(
                            button(("found", i), server.name.clone())
                                .flex_col()
                                .h_auto()
                                .py_2()
                                .child(div().text_sm().text_color(dim(0xcacaca)).child(address.clone()))
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.leave_server(window, cx);
                                    app.address
                                        .update(cx, |input, cx| input.set_value(address.clone(), window, cx));
                                    app.username.read(cx).focus_handle(cx).focus(window, cx);
                                })),
                        );
                    }
                }
                if let Some(code) = &self.quick_code {
                    form = form
                        .child(div().mt_3().text_center().child(t!("Quick Connect")))
                        .child(div().text_3xl().text_center().child(if code.is_empty() {
                            t!("Connecting...").into()
                        } else {
                            code.clone()
                        }))
                        .children(self.quick_url.clone().filter(|_| has_browser()).map(|url| {
                            button("quick-browser", t!("Open Browser"))
                                .on_click(cx.listener(move |app, _, _, cx| app.open_link(&url, cx)))
                        }))
                        .child(
                            button("cancel-quick", t!("Cancel")).on_click(cx.listener(|app, _, _, cx| {
                                app.request = None;
                                app.quick_code = None;
                                app.loading = false;
                                cx.notify();
                            })),
                        );
                } else if self.reset.is_some() {
                    form = form
                        .child(
                            sign_in_button(
                                "redeem",
                                if self.loading {
                                    t!("Connecting...")
                                } else {
                                    t!("Reset Password")
                                },
                            )
                            .on_click(cx.listener(|app, _, window, cx| app.redeem_pin(window, cx))),
                        )
                        .child(
                            button("cancel-reset", t!("Cancel")).on_click(cx.listener(|app, _, window, cx| {
                                app.request = None;
                                app.reset = None;
                                app.loading = false;
                                app.password.update(cx, |input, cx| {
                                    input.set_value("", window, cx);
                                    input.set_masked(true, window, cx);
                                });
                                cx.notify();
                            })),
                        );
                } else {
                    form = form
                        .child(
                            sign_in_button(
                                "login",
                                if self.loading {
                                    t!("Connecting...")
                                } else {
                                    t!("Sign In")
                                },
                            )
                            .on_click(cx.listener(|app, _, window, cx| app.login(None, false, window, cx))),
                        )
                        .child(if self.loading {
                            button("stop-sign-in", t!("Cancel")).on_click(cx.listener(|app, _, _, cx| {
                                app.stop_sign_in(cx);
                            }))
                        } else {
                            button("quick", t!("Quick Connect")).on_click(cx.listener(|app, _, window, cx| {
                                app.quick_browser = false;
                                app.login(None, true, window, cx)
                            }))
                        })
                        .when(has_browser(), |form| {
                            form.child(button("browser", t!("Sign In with Browser")).on_click(cx.listener(
                                |app, _, window, cx| {
                                    app.quick_browser = true;
                                    app.login(None, true, window, cx)
                                },
                            )))
                        })
                        .child(
                            button("forgot", t!("Forgot Password"))
                                .on_click(cx.listener(|app, _, window, cx| app.forgot_password(window, cx))),
                        );
                }
                div()
                    .size_full()
                    .flex()
                    .justify_center()
                    .when_else(
                        !is_tv() && window.viewport_size().height / window.rem_size() > 27.,
                        |d| d.items_center(),
                        |d| d.items_start().py(margin(window.rem_size(), TV_END)),
                    )
                    .id("login-scroll")
                    .overflow_y_scroll()
                    .child(
                        Part::SignIn
                            .dress(form.flex_shrink_0())
                            .when(Part::SignIn.at(Place::Home).is_boxed(), |d| d.p_5()),
                    )
                    .into_any_element()
            } else {
                use SettingsSection::*;
                let in_settings = self.page == Page::Settings;
                let narrow = phone::page_width(window) / window.rem_size() < 43.;
                let sidebar_width = if in_settings && !narrow { 12. } else { 0. };
                // Those pages keep 24 or more to the edge themselves, a library keeps the whole margin.
                let mut rest = margin(window.rem_size() * 1.5, TV_SIDE) - window.rem_size() * 1.5;
                let view = match (&self.page, self.section) {
                    (Page::Themes, _) | (Page::Settings, Themes) => self.themes_page(window, cx),
                    (Page::Plugins, _) | (Page::Settings, Plugins) => div()
                        .id("plugins-page")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .px_8()
                        .py_4()
                        .child(self.plugins.view(window, sidebar_width, cx))
                        .into_any_element(),
                    (Page::Settings, section) => {
                        let settings = self.store.get();
                        let patterns = self
                            .episode_lines
                            .each_ref()
                            .map(|line| line.read(cx).value().to_string());
                        let selected = browse::EPISODE_PRESETS
                            .iter()
                            .position(|(_, preset)| patterns == *preset);
                        let app = cx.weak_entity();
                        let presets = Button::new("episode-preset")
                            .label(selected.map_or(t!("Custom"), |i| t(browse::EPISODE_PRESETS[i].0)))
                            .dropdown_caret(true)
                            .dropdown_menu(move |mut menu, _, _| {
                                for (i, &(name, _)) in browse::EPISODE_PRESETS.iter().enumerate() {
                                    let app = app.clone();
                                    menu =
                                        menu.item(PopupMenuItem::new(t(name)).checked(selected == Some(i)).on_click(
                                            move |_, window, cx| {
                                                let _ = app.update(cx, |app, cx| {
                                                    app.set_episode_lines(i, window, cx);
                                                    cx.notify();
                                                });
                                            },
                                        ));
                                }
                                menu
                            });
                        let example = patterns
                            .map(|pattern| browse::episode_label(&pattern, "Ghost Hunt", "Example Series", 2, 3).0);
                        let app = cx.weak_entity();
                        let hidden = settings.ui.hidden_episode_info.clone();
                        let mut monitors = vec![(String::new(), t!("Where the window is").to_owned())];
                        if section == Playback {
                            let connected = window.monitors().into_iter();
                            monitors.extend(connected.map(|(name, size)| {
                                let label = format!("{name}, {}x{}", size.width.0, size.height.0);
                                (name, label)
                            }));
                            let chosen = &settings.playback.fullscreen_monitor;
                            if !monitors.iter().any(|(name, _)| name == chosen) {
                                monitors.push((chosen.clone(), t!("%{monitor}, not connected", monitor = chosen)));
                            }
                        }
                        let groups = self.settings_of(section, monitors);
                        let panel = div().w_full().max_w(rems(42.)).flex().flex_col().gap_2();
                        let panel = match section {
                            SettingsSection::Home => {
                                let shown = &settings.ui.home_sections;
                                let mut sections = browse::HOME_SECTIONS.to_vec();
                                sections
                                    .sort_by_key(|(key, _)| shown.iter().position(|s| s == key).unwrap_or(shown.len()));
                                let order: Vec<_> = sections.iter().take(shown.len()).map(|(key, _)| *key).collect();
                                let panel = panel
                                    .child(headed(Part::FormHeading, div().text_2xl().mb_3(), t!("Home")))
                                    .children(sections.into_iter().enumerate().map(|(i, (key, label))| {
                                        let visible = i < shown.len();
                                        let row = div().flex().items_center().gap_2().child(
                                            Self::setting_name(browse::row_title(label), section_about(key))
                                                .when(!visible, |d| d.opacity(0.5)),
                                        );
                                        row.children(
                                            [
                                                ("up", IconName::ArrowUp, order.iter().take(i).next_back()),
                                                ("down", IconName::ArrowDown, order.get(i + 1)),
                                            ]
                                            .map(|(name, glyph, other)| {
                                                let other = other.copied().filter(|_| visible);
                                                Button::new(format!("{key}-{name}"))
                                                    .ghost()
                                                    .icon(Icon::new(glyph))
                                                    .disabled(other.is_none())
                                                    .on_click(cx.listener(move |app, _, _, cx| {
                                                        let edit = other.map(|other| HomeEdit::Swap(key, other));
                                                        app.sync_home(edit.map(ProfileEdit::Section), cx);
                                                    }))
                                            }),
                                        )
                                        .child(
                                            Switch::new(key).checked(visible).on_click(cx.listener(
                                                move |app, checked, _, cx| {
                                                    let edit = if *checked { HomeEdit::Show } else { HomeEdit::Hide };
                                                    app.sync_home(Some(ProfileEdit::Section(edit(key))), cx);
                                                },
                                            )),
                                        )
                                    }));
                                let panel =
                                    panel.when(!self.home.libraries.is_empty(), |d| d.child(self.library_settings(cx)));
                                Self::settings_panel(self, panel, groups, cx)
                            }
                            Details => Self::settings_panel(
                                self,
                                panel.child(headed(Part::FormHeading, div().text_2xl().mb_3(), t!("Details"))),
                                groups,
                                cx,
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(Self::setting_name(
                                        t!("Episode metadata"),
                                        t!("What stands on the page of an episode."),
                                    ))
                                    .child(
                                        Button::new("metadata")
                                            .label(t!("Visible fields"))
                                            .dropdown_caret(true)
                                            .dropdown_menu(move |menu, _, _| {
                                                Self::metadata_menu(menu, app.clone(), &hidden)
                                            }),
                                    ),
                            ),
                            Media => Self::settings_panel(
                                self,
                                panel.child(headed(Part::FormHeading, div().text_2xl().mb_3(), t!("My Media"))),
                                groups,
                                cx,
                            )
                            .child(Self::setting_line(
                                texts!("Episode format"),
                                t!("The two lines below the card of an episode."),
                                presets,
                            ))
                            .child(
                                div()
                                    .text_sm()
                                    .opacity(faint(0.75))
                                    .child("{series}   {title}   {season}   {episode}   {season:02}   {episode:02}"),
                            )
                            .child(Part::Field.on(Input::new(&self.episode_lines[0])))
                            .child(Part::Field.on(Input::new(&self.episode_lines[1])))
                            .child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .rounded_md()
                                    .bg(veil(0xffffff0c))
                                    .child(example[0].clone())
                                    .child(div().text_sm().opacity(faint(0.75)).child(example[1].clone())),
                            ),
                            Profile => {
                                let mut profile =
                                    panel.child(headed(Part::FormHeading, div().text_2xl().mb_3(), t!("Profile")));
                                if let Some(server) = settings.active() {
                                    if let Some(image) = self.avatar.clone().and_then(|url| self.artwork(url)) {
                                        profile = profile
                                            .child(img(image).size_24().rounded_full().object_fit(ObjectFit::Cover));
                                    }
                                    profile = profile
                                        .child(div().text_xl().child(server.user_name.clone()))
                                        .child(server.name.clone())
                                        .child(div().text_sm().opacity(faint(0.75)).child(server.address.clone()));
                                }
                                let code = window.use_keyed_state("quick-connect-code", cx, |window, cx| {
                                    InputState::new(window, cx).placeholder(t!("Device code"))
                                });
                                profile = profile
                                    .child(headed(Part::FormHeading, div().mt_4().text_lg(), t!("Quick Connect")))
                                    .child(
                                        div()
                                            .text_sm()
                                            .opacity(faint(0.8))
                                            .child(t!("Only enter a code from a device you want to sign in.")),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap_2()
                                            .items_center()
                                            .child(Part::Field.on(Input::new(&code)))
                                            .child(button("authorize", t!("Approve device")).on_click(cx.listener(
                                                move |app, _, window, cx| app.approve_device(&code, window, cx),
                                            ))),
                                    );
                                let inputs = window.use_keyed_state("profile-passwords", cx, |window, cx| {
                                    [t!("Current password"), t!("New password"), t!("Confirm new password")].map(
                                        |label| {
                                            cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(label))
                                        },
                                    )
                                });
                                let fields = inputs.read(cx).clone();
                                profile
                                    .child(
                                        button("avatar-upload", t!("Change avatar"))
                                            .mt_2()
                                            .on_click(cx.listener(|app, _, _, cx| app.change_avatar(cx))),
                                    )
                                    .child(headed(
                                        Part::FormHeading,
                                        div().mt_5().mb_1().text_lg(),
                                        t!("Change password"),
                                    ))
                                    .children(fields.iter().map(|field| Part::Field.on(Input::new(field))))
                                    .child(
                                        button(
                                            "change-password",
                                            if self.saving_profile {
                                                t!("Saving...")
                                            } else {
                                                t!("Update password")
                                            },
                                        )
                                        .on_click(cx.listener(
                                            move |app, _, window, cx| app.change_password(&fields, window, cx),
                                        )),
                                    )
                            }
                            Playback => Self::settings_panel(
                                self,
                                panel.child(headed(Part::FormHeading, div().text_2xl().mb_3(), t!("Playback"))),
                                groups,
                                cx,
                            )
                            .when(settings.playback.use_mpv_config && !cfg!(mobile), |d| {
                                d.child(div().flex().justify_end().child(
                                    button("mpv-folder", t!("Open mpv folder")).on_click(cx.listener(
                                        |app, _, _, cx| {
                                            let dir = app.store.dir().join("mpv");
                                            match std::fs::create_dir_all(&dir) {
                                                Ok(()) => cx.open_with_system(&dir),
                                                Err(e) => {
                                                    app.notice = t!(
                                                        "%{dir} could not be created: %{error}",
                                                        dir = dir.display(),
                                                        error = e
                                                    )
                                                }
                                            }
                                            cx.notify();
                                        },
                                    )),
                                ))
                            }),
                            Keys => panel.child(self.key_settings(cx)),
                            Display => {
                                let panel =
                                    panel.child(headed(Part::FormHeading, div().text_2xl().mb_3(), t!("Display")));
                                #[cfg(not(mobile))]
                                let panel = panel.when(super::window::can_control(window), |d| {
                                    let (name, about) = if cfg!(target_os = "macos") {
                                        (
                                            texts!("Close to menu bar"),
                                            t!("The app stays in the menu bar when you close the window."),
                                        )
                                    } else {
                                        (
                                            texts!("Close to tray"),
                                            t!("The app stays in the tray when you close the window."),
                                        )
                                    };
                                    d.child(Self::choice_line(
                                        name,
                                        about,
                                        vec![(true, t!("On").into()), (false, t!("Off").into())],
                                        settings.ui.close_to_tray,
                                        |app, on| app.store.update(|s| s.ui.close_to_tray = on),
                                        cx,
                                    ))
                                    .child(Self::choice_line(
                                        texts!("Always on top"),
                                        t!("The window stays above the ones of other apps."),
                                        vec![(true, t!("On").into()), (false, t!("Off").into())],
                                        settings.ui.always_on_top,
                                        |app, on| app.store.update(|s| s.ui.always_on_top = on),
                                        cx,
                                    ))
                                });
                                let name = Self::setting_line(
                                    texts!("Device name"),
                                    t!("The server and your other devices show this name."),
                                    div().w(px(240.)).child(Part::Field.on(Input::new(&self.device_name))),
                                );
                                Self::settings_panel(self, panel.child(name), groups, cx)
                            }
                            Header => {
                                let mut panel =
                                    panel.child(headed(Part::FormHeading, div().text_2xl().mb_3(), t!("Header")));
                                for &(label, glyph, default) in SHORTCUTS {
                                    let selected = placement(&settings.ui, label, default);
                                    let options = [
                                        (Placement::Text, t!("Text")),
                                        (Placement::Icon, t!("Icon")),
                                        (Placement::BesideAvatar, t!("Beside avatar")),
                                        (
                                            Placement::Menu,
                                            if label == "Settings" {
                                                t!("Menu + gear")
                                            } else {
                                                t!("User menu")
                                            },
                                        ),
                                        (Placement::Hidden, t!("Hidden")),
                                    ];
                                    let choices = options
                                        .into_iter()
                                        .filter(|(pos, _)| match label {
                                            "Home" => matches!(pos, Placement::Text | Placement::Icon),
                                            "Settings" => *pos != Placement::Hidden,
                                            _ => true,
                                        })
                                        .map(|(pos, name)| (pos, name.to_owned()))
                                        .collect();
                                    panel = panel.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_3()
                                            .child(Icon::new(glyph).size_4())
                                            .child(
                                                Self::choice_line(
                                                    label,
                                                    shortcut_about(label),
                                                    choices,
                                                    selected,
                                                    move |app, value| {
                                                        app.store.update(|s| {
                                                            s.ui.header.insert(label.into(), value);
                                                        });
                                                    },
                                                    cx,
                                                )
                                                .flex_1(),
                                            ),
                                    );
                                }
                                panel = panel.child(headed(
                                    Part::FormHeading,
                                    div().mt_5().mb_1().text_lg(),
                                    t!("Pin to header"),
                                ));
                                if self.loading {
                                    panel = panel.child(t!("Loading..."));
                                }
                                for (i, (id, name, _)) in self.libraries.iter().enumerate() {
                                    let pinned = settings
                                        .ui
                                        .pinned_libraries
                                        .get(self.library_profile())
                                        .is_some_and(|pins| pins.contains(id));
                                    let id = id.clone();
                                    panel = panel.child(
                                        button(("pin", i), name.clone())
                                            .justify_between()
                                            .child(if pinned { "✓" } else { "+" })
                                            .when(pinned, |d| accented(d, 0x007da5))
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                app.store.update(|s| {
                                                    let pins =
                                                        s.ui.pinned_libraries
                                                            .entry(app.library_profile().to_owned())
                                                            .or_default();
                                                    if pins.contains(&id) {
                                                        pins.retain(|v| v != &id);
                                                    } else {
                                                        pins.push(id.clone());
                                                    }
                                                });
                                                cx.notify();
                                            })),
                                    );
                                }
                                panel
                            }
                            SettingsSection::Downloads => {
                                let title = headed(Part::FormHeading, div().text_2xl().mb_3(), t!("Downloads"));
                                self.download_settings(panel.child(title), groups, cx)
                            }
                            Themes | Plugins => unreachable!(),
                        };
                        div()
                            .id(("settings", section as usize))
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .p_8()
                            .child(div().flex().justify_center().child(panel))
                            .into_any_element()
                    }
                    (Page::Downloads(open), _) => {
                        rest = px(0.);
                        self.downloads_page(open.clone(), window, cx)
                    }
                    (Page::SyncPlay, _) => self.sync_picker(window, cx),
                    (Page::Editor(editor, name), _) => self.admin_editor(editor, name, window, cx),
                    (Page::Metadata(id), _) => self.metadata_editor(id, window, cx),
                    (Page::Images(id), _) => self.image_editor(id, cx),
                    (Page::Subtitles(id), _) => self.subtitle_editor(id, cx),
                    (Page::Lyrics(id), _) => self.lyric_editor(id, cx),
                    (Page::Admin(section), _) => self.admin(section, window, cx),
                    (Page::Timers(series), _) => self.schedule(*series, cx),
                    (Page::Guide(time), _) => self.guide(*time, cx),
                    (Page::Custom(route), _) => div()
                        .id("custom-page")
                        .size_full()
                        .overflow_y_scroll()
                        .px_8()
                        .py_4()
                        .child(self.plugins.slot(&format!("page/{route}"), None, cx))
                        .into_any_element(),
                    _ => {
                        rest = px(0.);
                        self.library(window, cx)
                    }
                };
                let view = if in_settings {
                    let mut nav = div()
                        .id("sections")
                        .flex()
                        .gap_1()
                        .p_3()
                        .flex_shrink_0()
                        .bg(panel_veil(0x80808012))
                        .map(|d| Part::Drawer.on(d))
                        .when(narrow, |d| d.w_full().overflow_x_scroll())
                        .when(!narrow, |d| d.flex_col().w(rems(sidebar_width)).overflow_y_scroll());
                    for (section, label) in [
                        (Profile, texts!("Profile")),
                        (Display, texts!("Display")),
                        (Header, texts!("Header")),
                        (Playback, texts!("Playback")),
                        (SettingsSection::Downloads, texts!("Downloads")),
                        (SettingsSection::Home, texts!("Home")),
                        (Details, texts!("Details")),
                        (Media, texts!("My Media")),
                        (Themes, texts!("Themes")),
                        (Plugins, texts!("Plugins")),
                        (Keys, super::keys::KEYS),
                    ]
                    .into_iter()
                    // A phone has no header.
                    .filter(|(section, _)| *section != Header || !phone::is_phone())
                    {
                        nav = nav.child(
                            section_button(("section", section as usize), t(label), self.section == section)
                                .flex_shrink_0()
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.section = section;
                                    app.scroll = Default::default();
                                    if section == SettingsSection::Playback {
                                        app.load_audio_devices(cx);
                                    }
                                    cx.notify();
                                })),
                        );
                    }
                    // As high as a button, so that it is one more line of the list.
                    let version = concat!("Kasafin ", env!("CARGO_PKG_VERSION"));
                    let version = div().text_xs().opacity(faint(0.62)).child(version);
                    let nav = nav.child(div().h_10().px_4().flex_shrink_0().flex().items_center().child(version));
                    div()
                        .size_full()
                        .flex()
                        .when(narrow, |d| d.flex_col())
                        .child(nav)
                        .child(div().flex_1().min_w_0().min_h_0().child(view))
                        .into_any_element()
                } else {
                    view
                };
                if rest > px(0.) {
                    div().size_full().px(rest).child(view).into_any_element()
                } else {
                    view
                }
            };
            let mut page = div().flex_1().min_h_0().child(content);
            if is_old {
                let is_title = matches!(self.page, Page::Details(_));
                page = page.pl(rems(tv::INSIDE)).when(!is_title, |d| d.pt(rems(tv::ABOVE)));
            }
            let app = cx.weak_entity();
            page = page.on_children_prepainted(move |_, _, cx| {
                let _ = app.update(cx, |app, cx| app.load_ahead(cx));
            });
            if is_framed {
                page = page.relative().children(self.tv_frame(window, cx));
            }
            root = if is_on_phone {
                root.child(self.phone_frame(page, phone_line, window, cx))
            } else {
                root.child(page)
            };
        }
        // A TV has them next to the clock and in the menu, and on a phone they stand above the places.
        let has_bars = !is_tv() && !self.is_on_phone();
        let bar = self.video.as_ref().filter(|v| v.minimized && has_bars);
        let bar = bar.map(|v| v.bar(window, cx));
        let is_shown = has_bars && !self.watching();
        let target = is_shown.then(|| self.target_bar(window, cx)).flatten();
        let root = root
            .children(bar)
            .children(target)
            .children(self.photo_view(window, cx))
            .children(self.reader_view(window, cx))
            .children(self.media_overlay(window, cx))
            // On a page of a TV it is a list at the side.
            .children(
                self.plugins
                    .dialog(cx)
                    .filter(|_| !self.is_on_phone() && (!is_tv() || self.tv_is_covered())),
            );
        let root = root.child(self.ring(cx));
        // The keyboard opens after this frame, and here the field is known.
        #[cfg(target_os = "android")]
        let root = {
            let app = cx.weak_entity();
            root.child(canvas(
                |_, _, _| (),
                move |_, _, window, cx| {
                    let typing = app.update(cx, |app, cx| app.typing(window, cx));
                    if let Ok(Some(typing)) = typing {
                        mobile::set_keyboard(typing);
                    }
                },
            ))
        };
        self.styles.draw_grounds(cx);
        root.children(self.screensaver_view(window))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AssetSource, Bounds, ClientAssets, Item, Placement, SHORTCUTS, best_quality, detail, distance, has_season,
        is_far, placement, point, px, section_about, shortcut_about, size, top_card,
    };

    #[test]
    fn a_season_names_its_show() {
        let item = |kind: &str| -> Item {
            serde_json::from_value(
                serde_json::json!({"Type": kind, "Name": "Season 1", "SeriesName": "A show", "ProductionYear": 2012}),
            )
            .unwrap()
        };
        assert_eq!(detail(&item("Season"), "", false).as_deref(), Some("A show"));
        assert_eq!(detail(&item("Season"), "", true).as_deref(), Some("2012"));
        assert_eq!(detail(&item("Movie"), "", false).as_deref(), Some("2012"));
    }

    #[test]
    fn the_next_screen_is_below_and_to_the_right() {
        let place = |x: f32, y: f32| {
            let card = Bounds::new(point(px(x), px(y)), size(px(100.), px(100.)));
            distance(card, size(px(1000.), px(500.)), px(80.))
        };
        assert_eq!(place(0., 450.), Some(0.));
        assert_eq!(place(0., 600.), Some(0.2));
        assert_eq!(place(0., 950.), Some(0.9));
        assert_eq!(place(0., 1001.), None);
        assert_eq!(place(1900., 0.), Some(0.9));
        assert_eq!(place(2001., 0.), None);
        assert_eq!(place(1200., 700.), Some(0.2 + 0.4));
        assert_eq!(place(0., -150.), Some(0.1));
        assert_eq!(place(0., -190.), None);
        assert_eq!(place(-190., 0.), None);
    }

    #[test]
    fn next_up_stays_when_the_season_does_not_have_the_next_episode() {
        let row = |name: &str, ids: &[&str]| {
            let episodes = ids.iter().map(|id| serde_json::json!({"Id": id}));
            let episodes = episodes.map(|episode| serde_json::from_value::<Item>(episode).unwrap());
            (name.to_owned(), episodes.collect())
        };
        let rows = [row("Next Up", &["c"]), row("Episodes", &["a", "b"])];
        assert!(!has_season(&rows, Some(&"c".into())));
        assert!(has_season(&rows, Some(&"b".into())));
        // Everything is watched.
        assert!(has_season(&rows, None));
        assert!(!has_season(&rows[..1], None));
    }

    #[test]
    fn a_row_builds_the_cards_of_this_screen_and_the_next_one() {
        // Cards of 250 and 14 between them in a row that starts at 50, in a window of 1000.
        let card = |n: usize| Bounds::new(point(px(50. + 264. * n as f32), px(0.)), size(px(250.), px(200.)));
        let view = Bounds::new(point(px(50.), px(0.)), size(px(900.), px(200.)));
        let built = |offset: f32| {
            let is_near = |n: &usize| !is_far(card(*n), px(offset), view, px(1000.));
            (0..500).filter(is_near).collect::<Vec<_>>()
        };
        assert_eq!(built(0.), (0..8).collect::<Vec<_>>());
        assert_eq!(built(-264. * 100.), (99..108).collect::<Vec<_>>());
        assert_eq!(built(-264. * 496.), (495..500).collect::<Vec<_>>());
    }

    #[test]
    fn every_setting_of_the_desktop_says_what_it_does() {
        assert!(SHORTCUTS.iter().all(|(label, ..)| !shortcut_about(label).is_empty()));
        let mut rows = crate::browse::HOME_SECTIONS.iter();
        assert!(rows.all(|(key, _)| !section_about(key).is_empty()));
    }

    #[test]
    fn only_a_large_or_a_bright_video_has_a_quality() {
        let video = |width: i32, height: i32, range: &str| {
            let video = serde_json::json!({"Type": "Video", "Width": width, "Height": height, "VideoRange": range});
            best_quality(&serde_json::from_value(video).unwrap())
        };
        assert_eq!(video(3840, 1600, "HDR"), Some("4K HDR"));
        assert_eq!(video(3840, 2160, "SDR"), Some("4K"));
        assert_eq!(video(1920, 1080, "HDR"), Some("HDR"));
        assert_eq!(video(1920, 1080, "SDR"), None);
        assert_eq!(best_quality(&Default::default()), None);
    }

    #[test]
    fn the_page_keeps_the_card_at_its_top() {
        // Two in a row, 200 high, with 20 between the rows. The page starts at 80 and is scrolled by `y`.
        let card = |n: i32, y: f32| {
            let place = point(px((n % 2) as f32 * 110.), px(80. + (n / 2) as f32 * 220. - y));
            Bounds::new(place, size(px(100.), px(200.)))
        };
        let top = |y| top_card(&[0, 1, 2, 3].map(|n| card(n, y)), px(80.));
        assert_eq!(top(50.), Some((0, 0.25)));
        assert_eq!(top(320.), Some((2, 0.5)));
        // Between two rows it is the next one.
        assert_eq!(top(210.), Some((2, -0.05)));
        assert_eq!(top(500.), None);
        // The picture and the text of a title are at the top.
        assert_eq!(top(-300.), None);
    }

    #[test]
    fn required_tabs_stay_accessible() {
        let mut ui = jfc_core::store::Ui::default();
        for &(label, icon, default) in SHORTCUTS {
            assert!(ClientAssets.load(&icon.path()).unwrap().is_some(), "{label}");
            assert_eq!(placement(&ui, label, default), default);
            ui.header.insert(label.to_owned(), Placement::Hidden);
            let expected = if matches!(label, "Home" | "Settings") {
                Placement::Icon
            } else {
                Placement::Hidden
            };
            assert_eq!(placement(&ui, label, default), expected);
        }
    }
}
