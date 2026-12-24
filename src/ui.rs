use super::*;
use browse::{HomeEdit, ProfileEdit};
use gpui_kit::component::{
    Disableable, Icon,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    input::Input,
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    switch::Switch,
};
use jfc_core::api::{ImageKind, ImageOptions};
use jfc_core::skip::SkipMode;
use jfc_core::store::{
    ChannelOrder, EpisodeArtwork, Normalization, OriginalTitle, Placement, Screensaver, SubtitleMode,
};

use gpui_kit::assets::IconName;

/// How far outside the window cards are built and their pictures loaded, in rems.
const NEARBY: f32 = 19.;
const SHORTCUTS: &[(&str, IconName, Placement)] = &[
    ("Home", IconName::House, Placement::Text),
    ("Favorites", IconName::Star, Placement::Text),
    ("Playlists", IconName::ListMusic, Placement::Menu),
    ("Themes", IconName::Palette, Placement::Text),
    ("Plugins", IconName::Puzzle, Placement::Text),
    ("Settings", IconName::Settings, Placement::Text),
    ("Client Settings", IconName::MonitorCog, Placement::Menu),
    ("Play on", IconName::Cast, Placement::BesideAvatar),
    ("Fullscreen", IconName::Maximize, Placement::BesideAvatar),
    ("Search", IconName::Search, Placement::BesideAvatar),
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
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h_10()
        .px_4()
        .rounded_md()
        .bg(rgb(0x292929))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x404040)).text_color(white()))
        .child(label.into())
}

fn more_style(cx: &App) -> ButtonCustomVariant {
    let highlight = rgba(0xffffff29).into();
    ButtonCustomVariant::new(cx)
        .foreground(white())
        .hover(highlight)
        .active(highlight)
}

fn icon(id: &'static str, glyph: &'static str) -> Stateful<Div> {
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
    button(id, symbol)
        .when(cfg!(windows), |d| d.font_family("Segoe MDL2 Assets"))
        .text_lg()
        .rounded_full()
        .w_10()
        .px_0()
        .bg(transparent_black())
}

fn brand(window: &mut Window, cx: &mut App, name: &str) -> Div {
    let side = (f32::from(window.rem_size()) * 2.25 * window.scale_factor()).round() as i32;
    let logo = window.use_keyed_state(("brand", side as usize), cx, move |_, cx| {
        let renderer = cx.svg_renderer();
        let svg = renderer
            .parse_svg(include_bytes!("../assets/jellyfin.svg"))
            .expect("Jellyfin SVG");
        renderer
            .render_parsed(&svg, SvgSize::ExactSize(size(DevicePixels(side), DevicePixels(side))))
            .expect("Jellyfin icon")
    });
    div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(img(logo.read(cx).clone()).size_9().flex_shrink_0())
        .child(div().min_w_0().truncate().child(name.to_owned()))
        .text_lg()
        .font_weight(FontWeight::SEMIBOLD)
}

/// Builds its content only for the visible part of the window and what is close to it, because a page can have
/// hundreds of cards. The content learns whether it is visible.
fn near(build: impl FnOnce(bool, &mut App) -> AnyElement + 'static) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let view = Bounds::new(Point::default(), window.viewport_size());
            if !view.dilate(window.rem_size() * NEARBY).intersects(&bounds) {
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

impl Desktop {
    pub(super) fn shortcut(&mut self, label: &str, window: &mut Window, cx: &mut Context<Self>) {
        match label {
            "Home" => self.go(Page::Home, cx),
            "Admin Panel" if self.policy.is_administrator => self.go(Page::Admin("Overview"), cx),
            "SyncPlay" if self.policy.sync_play_access != "None" => self.go(Page::SyncPlay, cx),
            "Live TV" if self.policy.enable_live_tv_access => self.go(Page::LiveTv, cx),
            "Favorites" => self.go(Page::Favorites, cx),
            "Playlists" => self.go(Page::Playlists, cx),
            "Themes" => self.go(Page::Themes, cx),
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
                self.search.read(cx).focus_handle(cx).focus(window, cx);
            }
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
                let logout = label == "Sign Out";
                let sync = self.home_sync.take();
                if let Some(client) = self.client.take() {
                    cx.background_spawn(async move {
                        if let Some(sync) = sync {
                            sync.await;
                        }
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
        let list = list.child(div().mt_5().mb_1().text_lg().child("Libraries"));
        let rows = libraries.iter().enumerate().map(|(i, library)| {
            let name = div().flex_1().min_w_0().truncate().child(library.name.clone());
            let id = library.id.clone();
            let my_media = Switch::new(format!("{id}-my-media"))
                .label("My Media")
                .checked(library.my_media)
                .on_click(cx.listener(move |app, shown, _, cx| {
                    app.sync_home(Some(ProfileEdit::MyMedia(id.clone(), *shown)), cx);
                }));
            let id = library.id.clone();
            let latest = Switch::new(format!("{id}-latest"))
                .label("Latest")
                .checked(library.latest == Some(true))
                .disabled(!library.my_media || library.latest.is_none())
                .on_click(cx.listener(move |app, shown, _, cx| {
                    app.sync_home(Some(ProfileEdit::Latest(id.clone(), *shown)), cx);
                }));
            let row = div().flex().items_center().gap_2();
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
                .child(my_media)
                .child(div().when(library.latest.is_none(), |d| d.invisible()).child(latest))
        });
        let hide = Switch::new("hide-watched").checked(self.home.hide_watched);
        let hide = hide.on_click(cx.listener(|app, hide, _, cx| {
            app.sync_home(Some(ProfileEdit::HideWatched(*hide)), cx);
        }));
        list.children(rows).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child("Hide watched items in Latest")
                .child(hide),
        )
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
            .hover(move |d| d.text_color(rgb(if secondary { 0xd3d3d3 } else { 0xffffff })))
            .on_click(cx.listener(move |app, _, _, cx| {
                cx.stop_propagation();
                app.open(id.clone(), cx);
            }))
            .into_any_element()
    }

    pub(super) fn change_scale(&mut self, delta: i16, cx: &mut Context<Self>) {
        let current = self.store.get().ui.scale.clamp(75, 200);
        let next = if delta == 0 {
            100
        } else {
            current.saturating_add_signed(delta).clamp(75, 200)
        };
        self.store.update(|s| s.ui.scale = next);
        Theme::update(cx, |theme| theme.font_size = px(0.16 * f32::from(next)));
        cx.refresh_windows();
    }

    pub(super) fn artwork(&self, url: String) -> Option<Arc<Image>> {
        if let Some(image) = self.images.get(&url) {
            return image.clone();
        }
        self.requests.borrow_mut().visible.push(url);
        None
    }

    fn image_frame(&self, frame: Div, url: String, round: bool) -> Div {
        match self.images.get(&url) {
            Some(Some(image)) => frame.bg(transparent_black()).child(
                img(image.clone())
                    .size_full()
                    .rounded_md()
                    .when(self.styles.elegant, |i| i.rounded_xl())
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
                            } else if viewport.dilate(window.rem_size() * NEARBY).intersects(&bounds) {
                                requests.borrow_mut().nearby.push(url);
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

    fn detail_url(&self, id: &str, tag: &str, kind: ImageKind, width: u32) -> Option<String> {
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

    pub(super) fn change_flag(&mut self, id: String, favorite: bool, value: bool, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let target = id.clone();
        let profile = self.cache_dir.clone();
        let task = cx.background_spawn(async move {
            if favorite {
                client.set_favorite(&target, value)
            } else {
                client.set_played(&target, value)
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.client.is_none() || !Arc::ptr_eq(&profile, &app.cache_dir) {
                    return;
                }
                match result {
                    Ok(data) => {
                        let content = &mut app.content;
                        for item in content
                            .item
                            .iter_mut()
                            .chain(content.rows.iter_mut().flat_map(|(_, items)| items))
                            .chain(app.photos.iter_mut().flat_map(|photos| &mut photos.items))
                        {
                            if item.id == id {
                                item.user_data = data.clone();
                            }
                        }
                        if !favorite
                            && content
                                .item
                                .as_ref()
                                .is_some_and(|i| i.id == id && matches!(i.kind.as_str(), "Season" | "Series"))
                        {
                            app.reload(cx);
                        }
                    }
                    Err(e) => app.notice = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn picture(&mut self, item: &Item, wide: bool, card: Option<(usize, usize, &mut Context<Self>)>) -> Div {
        let mut frame = div()
            .relative()
            .size_full()
            .bg(rgb(0x252a31))
            .overflow_hidden()
            .rounded_md()
            .when(self.styles.elegant, |d| d.rounded_xl());

        let preference = self.store.get().ui.episode_artwork;
        if let Some(client) = &self.client
            && let Some(url) = [preference, EpisodeArtwork::Still]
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
        {
            frame = self.image_frame(frame, url, false);
        }
        let eligible = item.kind != "Program"
            && (matches!(item.kind.as_str(), "Season" | "Series" | "BoxSet" | "Folder")
                || item.media_type == "Book"
                || (item.media_type == "Video" && item.kind != "TvChannel")
                || (item.media_type == "Audio" && item.kind == "AudioBook"));
        let count = item.user_data.unplayed_item_count.filter(|n| eligible && *n > 0);
        let played = eligible
            && count.is_none()
            && (item.user_data.played || item.user_data.played_percentage.is_some_and(|p| p >= 100.));
        if card.is_some() {
            frame = frame.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_md()
                    .when(self.styles.elegant, |d| d.rounded_xl())
                    .group_hover("media-card", |d| d.bg(rgba(0xffffff12))),
            );
        }
        if let Some((row, column, cx)) = card
            && (item.playlist_item_id.is_some()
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
                ))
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
                            .cursor_pointer()
                            .invisible()
                            .group_hover("media-card", |d| d.visible())
                            .hover(|d| d.bg(rgb(0x007da5)))
                            .child(svg().size_6().text_color(white()).data(
                                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M7 4L22 12L7 20Z"/></svg>"#,
                            ))
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(if resume { "Resume" } else { "Play" })
                                    .build(window, cx)
                            })
                            .on_click(cx.listener(move |app, _, window, cx| {
                                cx.stop_propagation();
                                if let Some(media) = app
                                    .content
                                    .rows
                                    .iter()
                                    .flat_map(|(_, items)| items)
                                    .find(|i| i.id == id)
                                    .cloned()
                                {
                                    let playback = &app.store.get().playback;
                                    let start = if resume {
                                        playback.resume_from(media.resume_position())
                                    } else {
                                        0.
                                    };
                                    app.play_queue(
                                        vec![media],
                                        PlayOptions {
                                            start,
                                            ..Default::default()
                                        },
                                        window,
                                        cx,
                                    );
                                }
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
                .invisible()
                .group_hover("media-card", |d| d.visible());
            for (key, active, glyph, tip) in [
                (
                    "favorite",
                    favorite,
                    Icon::new(if favorite { IconName::StarFill } else { IconName::Star }),
                    if favorite {
                        "Remove from favorites"
                    } else {
                        "Add to favorites"
                    },
                ),
                (
                    "watched",
                    played,
                    Icon::default().data(
                        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 12L10 18L20 6" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
                    ),
                    if played { "Mark unwatched" } else { "Mark watched" },
                ),
            ] {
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
                        .text_color(if active {
                            rgb(if key == "favorite" { 0xffcf57 } else { 0x00b4ed })
                        } else {
                            rgb(0xffffff)
                        })
                        .hover(|d| d.bg(rgba(0xffffff29)))
                        .child(glyph.size_4())
                        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            cx.stop_propagation();
                            app.change_flag(id.clone(), key == "favorite", !active, cx);
                        })),
                );
            }
            let app = cx.weak_entity();
            let folder = matches!(item.kind.as_str(), "Season" | "Series" | "Playlist" | "MusicAlbum");
            let entry = self
                .content
                .item
                .as_ref()
                .filter(|v| v.kind == "Playlist")
                .zip(item.playlist_item_id.as_ref())
                .map(|(p, e)| (p.id.clone(), e.clone()));
            let stream_info = matches!(item.kind.as_str(), "Movie" | "Episode");
            let manage = self.manage_actions(std::slice::from_ref(item), true);
            let selected = self.selected_items.iter().any(|m| m.id == item.id);
            if selected {
                frame = frame.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_2()
                        .rounded_md()
                        .border_color(rgb(0x00b4ed))
                        .bg(rgba(0x00b4ed22))
                        .child(
                            div()
                                .absolute()
                                .top_2()
                                .left_2()
                                .size_6()
                                .rounded_full()
                                .bg(rgb(0x007da5))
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
                                .custom(more_style(cx))
                                .rounded_full()
                                .size_8()
                                .p_0()
                                .child(Icon::new(IconName::EllipsisVertical).size_4())
                                .dropdown_menu(move |menu, _, _| {
                                    let mut menu = Self::media_menu(
                                        menu,
                                        app.clone(),
                                        Some((row, column)),
                                        folder,
                                        selected,
                                        false,
                                        stream_info,
                                    );
                                    menu = Self::manage_menu(menu, app.clone(), Some((row, column)), &manage);
                                    if let Some((playlist, entry)) = &entry {
                                        menu = menu.separator();
                                        for (label, direction) in
                                            [("Move up", -1), ("Move down", 1), ("Remove from playlist", 0)]
                                        {
                                            if column == 0 && direction < 0 {
                                                continue;
                                            }
                                            let app = app.clone();
                                            let playlist = playlist.clone();
                                            let entry = entry.clone();
                                            menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                                                let _ = app.update(cx, |app, cx| {
                                                    if let Some(client) = app.client.clone()
                                                        && let Some((_, items)) = app.content.rows.get(row)
                                                    {
                                                        let index = column.saturating_add_signed(direction);
                                                        if index >= items.len() {
                                                            return;
                                                        }
                                                        let playlist = playlist.clone();
                                                        let entry = entry.clone();
                                                        let page = app.page.clone();
                                                        let profile = app.cache_dir.clone();
                                                        let task = cx.background_spawn(async move {
                                                            if direction == 0 {
                                                                client.remove_from_playlist(&playlist, &[entry])
                                                            } else {
                                                                client.move_playlist_entry(&playlist, &entry, index)
                                                            }
                                                        });
                                                        cx.spawn(async move |this, cx| {
                                                            let result = task.await;
                                                            let _ = this.update(cx, |app, cx| {
                                                                if app.page == page
                                                                    && Arc::ptr_eq(&profile, &app.cache_dir)
                                                                {
                                                                    match result {
                                                                        Ok(()) => app.reload(cx),
                                                                        Err(e) => app.notice = e.to_string(),
                                                                    }
                                                                    cx.notify();
                                                                }
                                                            });
                                                        })
                                                        .detach();
                                                    }
                                                });
                                            }));
                                        }
                                    }
                                    menu
                                }),
                        ),
                ),
            );
        }
        if (count.is_some() && self.page != Page::Home) || played {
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
                    .bg(self.styles.custom_color("accent").unwrap_or(rgb(0x00a4dc)))
                    .text_xs()
                    .text_color(white())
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
        if !played && let Some(progress) = item.user_data.played_percentage {
            frame = frame.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .h_1()
                    .w(relative((progress as f32 / 100.).clamp(0., 1.)))
                    .bg(self.styles.custom_color("accent").unwrap_or(rgb(0x00a4dc))),
            );
        }
        self.styles
            .apply(frame, "card > cardBox > cardScalable > cardImageContainer")
    }

    pub(super) fn media_selector<T: Clone + PartialEq + 'static>(
        label: &'static str,
        choices: Vec<(T, String)>,
        current: T,
        select: impl Fn(&mut Desktop, T) + Copy + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let name = choices
            .iter()
            .find(|(v, _)| *v == current)
            .map(|(_, s)| s.clone())
            .unwrap_or_default();
        let row = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().min_w_24().flex_shrink_0().text_sm().opacity(0.8).child(label));
        if choices.len() == 1 {
            return row.child(div().min_w_0().truncate().child(name));
        }
        row.child(Self::dropdown(
            format!("selector-{label}"),
            choices,
            current,
            select,
            cx,
        ))
    }

    pub(super) fn dropdown<T: Clone + PartialEq + 'static>(
        id: String,
        choices: Vec<(T, String)>,
        current: T,
        select: impl Fn(&mut Desktop, T) + Copy + 'static,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let name = choices
            .iter()
            .find(|(v, _)| *v == current)
            .map(|(_, s)| s.clone())
            .unwrap_or_default();
        let app = cx.weak_entity();
        Button::new(id)
            .label(name)
            .max_w(rems(31.))
            .min_w_0()
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu.scrollable(true);
                for (value, label) in &choices {
                    let app = app.clone();
                    let value = value.clone();
                    menu = menu.item(PopupMenuItem::new(label.clone()).checked(value == current).on_click(
                        move |_, _, cx| {
                            let _ = app.update(cx, |app, cx| {
                                select(app, value.clone());
                                cx.notify();
                            });
                        },
                    ));
                }
                menu
            })
    }

    fn metadata_menu(mut menu: PopupMenu, app: WeakEntity<Self>, hidden: &[String]) -> PopupMenu {
        for name in [
            "Season and episode",
            "Release date",
            "Runtime",
            "Ends at",
            "Age rating",
            "Rating",
            "Directors",
            "Studios",
            "Tags",
            "Genres",
            "Description",
            "Provider links",
        ] {
            let visible = !hidden.iter().any(|s| s == name);
            let app = app.clone();
            menu = menu.item(PopupMenuItem::new(name).checked(visible).on_click(move |_, _, cx| {
                let _ = app.update(cx, |app, cx| {
                    app.store.update(|s| {
                        s.ui.hidden_episode_info.retain(|value| value != name);
                        if visible {
                            s.ui.hidden_episode_info.push(name.into());
                        }
                    });
                    cx.notify();
                });
            }));
        }
        menu
    }

    fn details(&mut self, item: Item, window: &Window, cx: &mut Context<Self>) -> Div {
        let settings = self.store.get();
        let ui = &settings.ui;
        let episode = item.kind == "Episode";
        let show = |label: &str| !episode || !ui.hidden_episode_info.iter().any(|v| v == label);
        let mut meta = Vec::new();
        if episode
            && show("Season and episode")
            && let Some(n) = item.index_number
        {
            meta.push(match item.parent_index_number {
                Some(season) => format!("Season {season} · Episode {n}"),
                None => format!("Episode {n}"),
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
        let selected = self
            .selected_source
            .as_ref()
            .and_then(|id| item.media_sources.iter().find(|s| s.id == *id))
            .or_else(|| item.media_sources.first());
        if item.media_type != "Book"
            && let Some(duration) = selected
                .and_then(|s| s.run_time_ticks)
                .map(|v| v as f64 / 10_000_000.)
                .or_else(|| item.duration())
        {
            if show("Runtime") {
                meta.push(format!("{} min", (duration / 60.).round() as u64))
            }
            if !item.is_folder
                && show("Ends at")
                && let Some(end) = browse::end_time(&jiff::Zoned::now(), duration, item.resume_position())
            {
                meta.push(end);
            }
        }
        if show("Rating")
            && let Some(score) = item.community_rating
        {
            meta.push(format!("★ {score:.1}"))
        }
        let scale = window.rem_size() / px(16.);
        let width = f32::from(window.viewport_size().width) / scale;
        let classic = ui.classic_details && matches!(item.kind.as_str(), "Movie" | "Series");
        let centered =
            !classic && self.styles.elegant && matches!(item.kind.as_str(), "Movie" | "Series" | "Episode" | "Season");
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .when(centered, |d| d.justify_center());
        let action = |label: &'static str, icon: IconName, tip: &'static str| {
            if ui.action_icons {
                div()
                    .id(label)
                    .size_10()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgba(0x0c1017aa))
                    .cursor_pointer()
                    .hover(|d| d.bg(rgba(0xffffff30)))
                    .child(Icon::new(icon).size_5())
                    .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx))
            } else {
                button(label, label).when(centered, |d| d.rounded_full())
            }
        };
        let mut selectors = Vec::new();
        if !item.is_folder && matches!(item.media_type.as_str(), "Audio" | "Video") {
            let start = item.resume_position().max(0.);
            let versions: Vec<_> = item.media_sources.iter().filter(|s| !s.id.is_empty()).collect();
            let streams = selected
                .map(|s| &s.media_streams)
                .filter(|s| versions.len() > 1 || !s.is_empty())
                .unwrap_or(&item.media_streams);
            for restart in [false, true] {
                if restart && start == 0. {
                    continue;
                }
                let media = item.clone();
                let source = selected.filter(|_| versions.len() > 1).map(|s| s.id.clone());
                let label = if restart {
                    "Start over"
                } else if start > 0. {
                    "Resume"
                } else {
                    "Play"
                };
                let control = action(label, if restart { IconName::RotateCw } else { IconName::Play }, label);
                actions = actions.child(
                    control
                        .when(!restart, |d| {
                            self.styles.accent(d.bg(rgb(0x007da5)).text_color(white()))
                        })
                        .on_click(cx.listener(move |app, _, window, cx| {
                            let resumed = app.store.get().playback.resume_from(start);
                            app.play_queue(
                                vec![media.clone()],
                                PlayOptions {
                                    start: if restart { 0. } else { resumed },
                                    media_source_id: source.clone(),
                                    audio_stream_index: app.selected_audio,
                                    subtitle_stream_index: app.selected_subtitle,
                                    sync_entry: None,
                                    paused: false,
                                },
                                window,
                                cx,
                            )
                        })),
                );
            }
            if versions.len() > 1
                && let Some(selected) = selected
            {
                let choices = versions
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        let label =
                            if s.name.trim().is_empty() || versions.iter().any(|v| v.id != s.id && v.name == s.name) {
                                format!("Version {} {}", i + 1, s.container)
                            } else {
                                s.name.clone()
                            };
                        (s.id.clone(), label)
                    })
                    .collect();
                selectors.push(Self::media_selector(
                    "Video",
                    choices,
                    selected.id.clone(),
                    |app, id| {
                        app.selected_source = Some(id);
                        app.selected_audio = None;
                        app.selected_subtitle = None;
                    },
                    cx,
                ));
            } else if let Some(video) = streams.iter().find(|s| s.kind == "Video") {
                let name = video
                    .display_title
                    .clone()
                    .unwrap_or_else(|| video.codec.to_uppercase());
                selectors.push(Self::media_selector("Video", vec![((), name)], (), |_, _| {}, cx));
            }
            for (kind, label) in [("Audio", "Audio"), ("Subtitle", "Subtitles")] {
                let mut choices = vec![(None, "Auto".to_string())];
                let audio = kind == "Audio";
                if !audio {
                    choices.push((Some(jfc_core::session::NO_SUBTITLE), "Off".into()));
                }
                if !streams.iter().any(|s| s.kind == kind) {
                    continue;
                }
                choices.extend(streams.iter().filter(|s| s.kind == kind).map(|s| {
                    (
                        Some(s.index),
                        s.display_title.clone().or_else(|| s.title.clone()).unwrap_or_else(|| {
                            format!("{} {} · {}", s.language.as_deref().unwrap_or(kind), s.index, s.codec)
                        }),
                    )
                }));
                let current = if audio {
                    self.selected_audio
                } else {
                    self.selected_subtitle
                };
                selectors.push(Self::media_selector(
                    label,
                    choices,
                    current,
                    move |app, index| {
                        if audio {
                            app.selected_audio = index;
                        } else {
                            app.selected_subtitle = index;
                        }
                    },
                    cx,
                ));
            }
        }
        if matches!(item.kind.as_str(), "MusicAlbum" | "MusicArtist" | "Audio") {
            let media = item.clone();
            actions = actions.child(
                action("Instant Mix", IconName::ListMusic, "Instant Mix").on_click(cx.listener(
                    move |app, _, window, cx| app.media_action("Instant Mix", vec![media.clone()], true, window, cx),
                )),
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
                    "Start over"
                } else if started {
                    "Continue"
                } else {
                    "Read"
                };
                let icon = if restart {
                    IconName::RotateCw
                } else {
                    IconName::BookOpen
                };
                actions = actions.child(
                    action(label, icon, label)
                        .when(!restart, |d| {
                            self.styles.accent(d.bg(rgb(0x007da5)).text_color(white()))
                        })
                        .on_click(
                            cx.listener(move |app, _, window, cx| app.open_reader(media.clone(), restart, window, cx)),
                        ),
                );
            }
        }
        if item.kind == "Photo" {
            let media = item.clone();
            actions = actions.child(action("View", IconName::Image, "View").on_click(cx.listener(
                move |app, _, window, cx| app.open_photos(vec![media.clone()], &media.id, false, window, cx),
            )));
        }
        if matches!(
            item.kind.as_str(),
            "Series" | "Season" | "Playlist" | "MusicAlbum" | "PhotoAlbum"
        ) {
            for (label, icon) in [("Play All", IconName::Play), ("Shuffle", IconName::Shuffle)] {
                let media = item.clone();
                actions = actions.child(
                    action(label, icon, label).on_click(cx.listener(move |app, _, window, cx| {
                        app.media_action(label, vec![media.clone()], true, window, cx)
                    })),
                );
            }
        }
        for (favorite, active, label, icon, tip) in [
            (
                false,
                item.user_data.played,
                "Watched",
                IconName::Check,
                if item.user_data.played {
                    "Mark unwatched"
                } else {
                    "Mark watched"
                },
            ),
            (
                true,
                item.user_data.is_favorite,
                "Favorite",
                if item.user_data.is_favorite {
                    IconName::StarFill
                } else {
                    IconName::Star
                },
                if item.user_data.is_favorite {
                    "Remove from favorites"
                } else {
                    "Add to favorites"
                },
            ),
        ] {
            let id = item.id.clone();
            actions = actions.child(
                action(label, icon, tip)
                    .when(active, |b| {
                        b.text_color(rgb(if favorite { 0xffcf57 } else { 0x00b4ed }))
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.change_flag(id.clone(), favorite, !active, cx);
                    })),
            );
        }
        let app = cx.weak_entity();
        let folder = matches!(item.kind.as_str(), "Season" | "Series" | "Playlist" | "MusicAlbum");
        let stream_info = matches!(item.kind.as_str(), "Movie" | "Episode");
        let book = (item.media_type == "Book").then(|| item.clone());
        let playable =
            stream_info || folder || matches!(item.kind.as_str(), "Audio" | "Video" | "MusicVideo" | "Trailer");
        let is_selected = self.selected_items.iter().any(|m| m.id == item.id);
        let manage = self.manage_actions(std::slice::from_ref(&item), false);
        actions = actions.child(
            div()
                .bg(rgba(0x0c1017aa))
                .when_else(ui.action_icons, |d| d.rounded_full(), |d| d.rounded_md())
                .child(
                    Button::new("detail-more")
                        .custom(more_style(cx))
                        .when_else(
                            ui.action_icons,
                            |b| {
                                b.icon(gpui_kit::assets::IconName::EllipsisVertical)
                                    .rounded_full()
                                    .size_10()
                            },
                            |b| b.label("More"),
                        )
                        .dropdown_menu(move |menu, _, _| {
                            let target = app.clone();
                            let menu = if playable {
                                Self::media_menu(menu, app.clone(), None, folder, is_selected, episode, stream_info)
                            } else if let Some(book) = book.clone() {
                                let app = app.clone();
                                menu.item(PopupMenuItem::new("Download").icon(IconName::Download).on_click(
                                    move |_, window, cx| {
                                        let _ = app.update(cx, |app, cx| {
                                            app.media_action("Download", vec![book.clone()], true, window, cx)
                                        });
                                    },
                                ))
                            } else {
                                menu
                            };
                            let menu = Self::manage_menu(menu, app.clone(), None, &manage);
                            menu.separator()
                                .item(PopupMenuItem::new("Settings").icon(IconName::Settings).on_click(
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
                    .child(
                        div().absolute().inset_0().bg(linear_gradient(
                            180.,
                            linear_color_stop(rgba(if classic { 0x030610a0 } else { 0x03061030 }), 0.),
                            linear_color_stop(
                                self.styles
                                    .custom_color("background")
                                    .unwrap_or(rgba(if self.styles.elegant { 0x111827ff } else { 0x08090aff })),
                                1.,
                            ),
                        )),
                    );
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
        } else if !centered && window.viewport_size().width > px(720.) * scale {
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
                self.styles.apply(
                    div()
                        .text_3xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(item.name.clone()),
                    "#itemDetailPage > detailPagePrimaryContainer > itemName",
                ),
            );
        }
        if let Some(original) = item.original_title.as_deref().filter(|t| !t.is_empty()) {
            let roman = self
                .content
                .romaji
                .as_deref()
                .filter(|s| !s.is_empty() && *s != original);
            let alternate = match (ui.original_title, roman) {
                (OriginalTitle::Hidden, _) => None,
                (OriginalTitle::Romaji, Some(text)) => Some(text.to_owned()),
                (OriginalTitle::Both, Some(text)) => Some(format!("{original} · {text}")),
                _ => Some(original.to_owned()),
            };
            if let Some(text) = alternate.filter(|s| logo.is_some() || s != &item.name) {
                info = info.child(div().opacity(0.85).child(text));
            }
        }
        info = info
            .child(div().text_color(rgb(0xe0e5eb)).child(meta.join("    ")))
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
                let tracks = div().mt_4().flex().flex_col().gap_2().children(selectors);
                if centered {
                    d.child(div().flex().justify_center().child(tracks.max_w_full().min_w_0()))
                } else {
                    d.child(tracks)
                }
            })
            .when(classic, |d| {
                d.when_some(item.taglines.iter().find(|t| !t.trim().is_empty()), |d, t| {
                    d.child(div().mt_4().font_weight(FontWeight::MEDIUM).child(t.clone()))
                })
            })
            .when(show("Description"), |d| {
                let overview = item.overview.as_deref().map(str::trim).filter(|text| !text.is_empty());
                d.when(episode || overview.is_some(), |d| {
                    d.child(
                        self.styles.apply(
                            div()
                                .mt_4()
                                .w_full()
                                .when(centered, |d| d.text_center())
                                .child(overview.unwrap_or("No episode description available").to_owned()),
                            "#itemDetailPage > detailPageContent > overview",
                        ),
                    )
                })
            })
            .child(self.plugins.slot("details", Some(&item), cx));
        if show("Provider links") {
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
                            .opacity(0.8)
                            .hover(|d| d.opacity(1.))
                            .child(link.name.clone())
                            .on_click(move |_, _, cx| cx.open_url(url.as_str())),
                    );
                }
            }
            page = page.child(links);
        }
        let mut credits = div().flex().flex_col().gap_1().text_sm().mt_3();
        for (label, values) in [
            (
                "Directors",
                item.people
                    .iter()
                    .filter(|person| person.kind == "Director")
                    .map(|person| person.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            (
                "Studios",
                item.studios
                    .iter()
                    .map(|studio| studio.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            ("Genres", item.genres.join(", ")),
            ("Tags", item.tags.join(", ")),
        ] {
            if !values.is_empty() && show(label) {
                credits = credits.child(
                    div()
                        .flex()
                        .gap_3()
                        .child(div().w_24().flex_shrink_0().opacity(0.72).child(label))
                        .child(div().min_w_0().flex_1().font_weight(FontWeight::MEDIUM).child(values)),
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
    fn library(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut index_bar = None;
        let mut view = div()
            .id(("body", self.generation.load(std::sync::atomic::Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .restrict_scroll_to_axis()
            .px(margin(window.rem_size() * 2., TV_SIDE))
            .pb_8();
        if let Page::Library(_, _, options) = &self.page {
            let tab = options.tab();
            if !tab.is_empty() {
                let mut tabs = div().flex().flex_wrap().gap_2().pt_3();
                for (i, &label) in options.tabs().iter().enumerate() {
                    tabs = tabs.child(
                        button(("section-tab", i), label)
                            .h_8()
                            .text_sm()
                            .rounded_full()
                            .bg(transparent_black())
                            .when(options.tab == i, |d| self.styles.accent(d.bg(rgb(0x007da5))))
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
            let total = self.content.total;
            let size = self.content.rows.iter().map(|r| r.1.len()).sum::<usize>();
            let number = |n: usize| {
                let mut text = n.to_string();
                for index in (1..=text.len().saturating_sub(3)).rev().step_by(3) {
                    text.insert(index, ',');
                }
                text
            };
            let range = if size == 0 {
                "0".into()
            } else {
                format!("{}-{}", number(self.offset + 1), number(self.offset + size))
            };
            let mut play = div()
                .flex()
                .rounded_md()
                .overflow_hidden()
                .bg(self.styles.custom_color("accent").unwrap_or(rgb(0x007ea5)));
            for (label, icon, command) in [
                ("Play All", IconName::Play, "Play library"),
                ("Shuffle", IconName::Shuffle, "Shuffle library"),
            ] {
                play = play.child(
                    div()
                        .id(command)
                        .h_9()
                        .px_3()
                        .flex()
                        .gap_2()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .text_color(white())
                        .child(Icon::new(icon).size_4())
                        .when(label == "Play All", |d| {
                            d.child(label).border_r_1().border_color(rgba(0x00000044))
                        })
                        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx))
                        .when_else(
                            size > 0,
                            |d| {
                                d.cursor_pointer()
                                    .hover(|d| d.bg(rgba(0xffffff24)))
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
            }
            let count = div()
                .rounded_full()
                .bg(rgba(0xffffff16))
                .px_3()
                .py_1()
                .text_sm()
                .child(format!("{range} of {}", number(total)));
            toolbar = toolbar
                .child(count)
                .child(div().flex_1())
                .children(playable.then_some(play));
            for (name, icon, choices, selected) in [
                (
                    "Filter",
                    IconName::Funnel,
                    browse::FILTERS
                        .iter()
                        .map(|v| v.0)
                        .chain(["More filters"])
                        .collect::<Vec<_>>(),
                    options.filter,
                ),
                (
                    "Sort",
                    IconName::ArrowDownAZ,
                    browse::SORTS
                        .iter()
                        .map(|v| v.0)
                        .chain(["Ascending", "Descending"])
                        .collect(),
                    options.sort,
                ),
                (
                    "View",
                    if options.list {
                        IconName::List
                    } else {
                        IconName::Grid2x2
                    },
                    vec!["Grid", "List"],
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
                        .tooltip(name)
                        .when(name == "Filter" && (selected != 0 || facets > 0), |b| {
                            b.label(match (selected, facets) {
                                (0, _) => "Filtered".to_owned(),
                                (_, 0) => choices[selected].to_owned(),
                                _ => format!("{} +{facets}", choices[selected]),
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
                                menu =
                                    menu.item(PopupMenuItem::new(label).checked(checked).on_click(move |_, _, cx| {
                                        if checked {
                                            return;
                                        }
                                        let _ = app.update(cx, |app, cx| {
                                            if label == "More filters"
                                                && let Page::Library(id, _, options) = &app.page
                                                && let Some(client) = app.client.clone()
                                            {
                                                let (id, kind) = (id.clone(), options.item_kind());
                                                let facets = options.facets.clone();
                                                let generation =
                                                    app.generation.load(std::sync::atomic::Ordering::Relaxed);
                                                let task = cx
                                                    .background_spawn(async move { client.library_filters(&id, kind) });
                                                cx.spawn(async move |this, cx| {
                                                    let result = task.await;
                                                    let _ = this.update(cx, |app, cx| {
                                                        if generation
                                                            != app.generation.load(std::sync::atomic::Ordering::Relaxed)
                                                        {
                                                            return;
                                                        }
                                                        match result {
                                                            Ok(options) => {
                                                                app.media_dialog =
                                                                    Some(media::Dialog::Filters(options.into(), facets))
                                                            }
                                                            Err(e) => app.notice = e.to_string(),
                                                        }
                                                        cx.notify();
                                                    });
                                                })
                                                .detach();
                                                return;
                                            }
                                            app.change_view(cx, |options| match name {
                                                "View" => options.list = i == 1,
                                                "Filter" => options.filter = i,
                                                _ if direction => options.descending = label == "Descending",
                                                _ => options.sort = i,
                                            });
                                        });
                                    }));
                            }
                            menu
                        }),
                );
            }
            for (label, icon, enabled) in [
                ("Previous", IconName::ChevronLeft, self.offset > 0),
                ("Next", IconName::ChevronRight, self.content.more),
            ] {
                toolbar = toolbar.child(Button::new(label).icon(icon).tooltip(label).when_else(
                    enabled,
                    |b| {
                        b.on_click(cx.listener(move |app, _, _, cx| {
                            app.offset = if label == "Next" {
                                app.offset + browse::PAGE_SIZE
                            } else {
                                app.offset.saturating_sub(browse::PAGE_SIZE)
                            };
                            app.reload(cx);
                        }))
                    },
                    |b| b.opacity(0.4),
                ));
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
            for (i, letter) in [None, Some('#')].into_iter().chain(('A'..='Z').map(Some)).enumerate() {
                let label = letter.map_or_else(|| "All".to_owned(), |c| c.to_string());
                bar = bar.child(
                    button(("letter", i), label)
                        .flex_shrink_0()
                        .w_9()
                        .px_0()
                        .h_6()
                        .text_sm()
                        .rounded_full()
                        .bg(transparent_black())
                        .when(options.letter == letter, |d| self.styles.accent(d.bg(rgb(0x007da5))))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Page::Library(_, _, options) = &mut app.page {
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
                    .child(button("tv-guide", "TV Guide").on_click(cx.listener(|app, _, _, cx| {
                        app.go(
                            Page::Guide(jiff::Timestamp::now().as_second().div_euclid(1800) * 1800),
                            cx,
                        )
                    })))
                    .child(
                        button("recordings", "Recordings")
                            .on_click(cx.listener(|app, _, _, cx| app.go(Page::Recordings, cx))),
                    )
                    .when(self.policy.enable_live_tv_management, |d| {
                        d.child(
                            button("tv-schedule", "Schedule")
                                .on_click(cx.listener(|app, _, _, cx| app.go(Page::Timers(false), cx))),
                        )
                    })
                    .child(button("tv-reload", "Refresh").on_click(cx.listener(|app, _, _, cx| app.reload(cx)))),
            );
        }
        if self.page == Page::Home {
            view = view.child(self.plugins.slot("home", None, cx))
        }
        if let Page::Search(_) = self.page {
            view = view.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_4()
                    .child(div().flex_1().child(Input::new(&self.search))),
            );
        }
        if let Some(item) = self.content.item.clone() {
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
                    .bg(rgba(0xffffff15))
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
                cast = cast.child(
                    div()
                        .id(("person", index))
                        .when(!person_id.is_empty(), |d| {
                            d.cursor_pointer()
                                .hover(|d| d.text_color(white()))
                                .on_click(cx.listener(move |app, _, _, cx| app.open(person_id.clone(), cx)))
                        })
                        .w(rems(7.75))
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .child(face)
                        .child(div().max_w_full().text_ellipsis().text_sm().child(person.name.clone()))
                        .child(
                            div()
                                .max_w_full()
                                .text_ellipsis()
                                .text_xs()
                                .opacity(0.7)
                                .child(person.role.clone().unwrap_or_else(|| person.kind.clone())),
                        ),
                );
            }
            cast_section = Some(
                div()
                    .child(
                        self.styles
                            .apply(div().mt_6().text_xl().child("Cast & Crew"), "sectionTitle"),
                    )
                    .child(cast),
            );
        }
        let rows = std::mem::take(&mut self.content.rows);
        let settings = self.store.get();
        let previous_rows = self.shelves.len();
        self.shelves.resize_with(rows.len(), ScrollHandle::new);
        let mut order: Vec<_> = rows.iter().enumerate().collect();
        if self.page == Page::Home {
            let place = |name: &str| {
                let name = if name.starts_with("Latest ") { "Latest" } else { name };
                let section = browse::HOME_SECTIONS.iter().find(|(_, label)| *label == name)?.0;
                settings.ui.home_sections.iter().position(|s| s == section)
            };
            order.retain(|(_, (name, _))| place(name).is_some());
            order.sort_by_key(|(_, (name, _))| place(name));
        }
        let tab = match &self.page {
            Page::Library(_, _, options) => options.tab(),
            _ => "",
        };
        for (index, (name, items)) in order {
            let recommendations =
                matches!(name.as_str(), "More Like This" | "Collections") && self.content.item.is_some();
            if recommendations {
                view = view.children(cast_section.take());
            }
            let home = self.page == Page::Home;
            let library = home && index == 0;
            let season_row =
                name.starts_with("More from ") && self.content.item.as_ref().is_some_and(|item| item.kind == "Episode");
            let live = self.page == Page::LiveTv || (home && name == "On Now");
            let wide = live
                || library
                || season_row
                || matches!(tab, "Upcoming" | "Studios")
                || matches!(
                    name.as_str(),
                    "Continue Watching" | "Next Up" | "Episodes" | "Extras" | "Trailers" | "Special Features"
                );
            if season_row
                && index >= previous_rows
                && let Some(current) = self.content.item.as_ref()
                && let Some(position) = items.iter().position(|ep| ep.id == current.id)
            {
                self.shelves[index].scroll_to_item(position);
            }
            let scale = window.rem_size() / px(16.);
            let hidden = (margin(px(32.) * scale, TV_SIDE) - px(32.) * scale) * 2.;
            let hidden = f32::from(hidden + index_bar.as_ref().map_or(px(0.), |_| margin(px(0.), TV_SIDE))) / scale;
            let area = f32::from(window.viewport_size().width) / scale - if index_bar.is_some() { 112. } else { 64. };
            let area = area - hidden;
            let list = match &self.page {
                Page::Library(_, _, options) => options.list,
                _ => name == "Tracks" || (name == "Episodes" && settings.ui.episode_list),
            };
            let shelf = home || season_row || recommendations || tab == "Suggestions";
            let columns = settings.ui.media_columns;
            let cols = match (library, columns) {
                (true, Some(n)) => {
                    let count = if n == 0 { items.len() } else { n };
                    (count as f32).min((area / 112.).floor()).max(1.)
                }
                _ => (area / if wide { 255. } else { 164. }).floor().max(1.),
            };
            let width = ((area + 14.) / cols - 14.).floor();
            let image_width = if list {
                (area * 0.34).clamp(80., if wide { 320. } else { 128. })
            } else {
                width
            };
            let mut row = div().id(("row", index)).flex().gap(rems(0.875)).py_2().when_else(
                shelf,
                |d| {
                    d.overflow_x_scroll()
                        .restrict_scroll_to_axis()
                        .track_scroll(&self.shelves[index])
                },
                |d| d.flex_wrap(),
            );
            if items.is_empty() {
                row = row.child("No results")
            }
            for (n, item) in items.iter().enumerate() {
                let id = item.id.clone();
                let title = item.name.clone();
                let photo = item.kind == "Photo";
                let kind = item.collection_type.clone().unwrap_or_default();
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
                    let years = if matches!(tab, "Songs" | "Albums") && item.album_artist.is_some() {
                        item.album_artist.clone()
                    } else if item.kind == "Series" {
                        browse::series_caption(item, home && name.starts_with("Latest ") && !settings.ui.hide_updated)
                    } else {
                        item.production_year.map(|v| v.to_string())
                    };
                    ((title.clone(), Vec::new()), years.map(|y| (y, Vec::new())))
                };
                let weak = cx.weak_entity();
                let caption_text = |(text, links): (String, Vec<std::ops::Range<usize>>), line: usize| {
                    let Some(series) = item
                        .series_id
                        .clone()
                        .filter(|id| !links.is_empty() && !id.is_empty() && id != &item.id)
                    else {
                        return text.into_any_element();
                    };
                    let app = weak.clone();
                    InteractiveText::new(("series-caption", line), StyledText::new(text))
                        .on_click(links, move |_, _, cx| {
                            cx.stop_propagation();
                            let _ = app.update(cx, |app, cx| app.open(series.clone(), cx));
                        })
                        .into_any_element()
                };
                let extras = item.kind == "Extras";
                let trailer = item
                    .external_urls
                    .first()
                    .filter(|_| item.kind == "RemoteTrailer")
                    .map(|link| link.url.clone());
                let square = matches!(
                    item.kind.as_str(),
                    "Audio" | "MusicAlbum" | "MusicArtist" | "Genre" | "MusicGenre" | "Photo" | "PhotoAlbum"
                );
                let facet = match item.kind.as_str() {
                    "Genre" | "MusicGenre" => Some(0),
                    "Studio" => Some(4),
                    _ => None,
                };
                let image_width = if square && list { 72. } else { image_width };
                let app = cx.weak_entity();
                let picture = near(move |is_visible, cx| {
                    let picture = app.update(cx, |app, cx| {
                        let item = app.content.rows.get(index)?.1.get(n)?.clone();
                        Some(app.picture(&item, wide, is_visible.then_some((index, n, cx))))
                    });
                    picture.ok().flatten().unwrap_or_else(div).into_any_element()
                });
                let path = if wide {
                    "card overflowBackdropCard"
                } else {
                    "card portraitCard"
                };
                let card = div()
                    .id(("card", n))
                    .group("media-card")
                    .flex_shrink_0()
                    .cursor_pointer()
                    .when_else(
                        list,
                        |d| d.w_full().flex().items_start().gap_4(),
                        |d| d.w(px(width * scale)),
                    )
                    .rounded_md()
                    .hover(|s| {
                        self.styles.apply_state(
                            s,
                            path,
                            jfc_css::State {
                                hover: true,
                                ..Default::default()
                            },
                        )
                    })
                    .active(|s| {
                        self.styles.apply_state(
                            s,
                            path,
                            jfc_css::State {
                                hover: true,
                                active: true,
                                ..Default::default()
                            },
                        )
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(image_width * scale))
                            .h(px(image_width
                                * scale
                                * if wide {
                                    0.5625
                                } else if square {
                                    1.
                                } else {
                                    1.5
                                }))
                            .child(picture),
                    )
                    .child(
                        div()
                            .when(list, |d| d.flex_1().min_w_0())
                            .child({
                                self.styles.apply(
                                    div()
                                        .mt_1()
                                        .when_else(
                                            list,
                                            |d| d.text_lg().font_weight(FontWeight::MEDIUM),
                                            |d| d.text_ellipsis(),
                                        )
                                        .child(caption_text(caption, 0)),
                                    "card > cardBox > cardText",
                                )
                            })
                            .when_some(sub, |el, subtitle| {
                                let label = self.styles.apply(
                                    div()
                                        .text_sm()
                                        .text_ellipsis()
                                        .text_color(rgb(0xa9a9a9))
                                        .child(caption_text(subtitle, 1)),
                                    "card > cardBox > cardText cardText-secondary",
                                );
                                el.child(if item.kind != "Episode" && !live {
                                    match settings.ui.year_alignment.as_str() {
                                        "Center" => label.text_center(),
                                        "Right" => label.text_right(),
                                        _ => label.text_left(),
                                    }
                                } else {
                                    label
                                })
                            })
                            .when(list, |d| {
                                d.when_some(item.overview.clone(), |d, text| {
                                    d.child(div().mt_2().text_sm().opacity(0.85).child(text))
                                })
                            }),
                    )
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if !app.selected_items.is_empty() && !library {
                            app.toggle_item(Some((index, n)), cx);
                        } else if live {
                            if let Some(channel) = app.content.rows.get(index).and_then(|r| r.1.get(n)).cloned() {
                                app.play_queue(vec![channel], Default::default(), window, cx);
                            }
                        } else if library {
                            let options = browse::LibraryOptions {
                                kind: kind.clone(),
                                ..Default::default()
                            };
                            app.go(Page::Library(id.clone(), title.clone(), options), cx)
                        } else if let Some(facet) = facet
                            && let Page::Library(id, name, options) = &app.page
                        {
                            let mut options = browse::LibraryOptions {
                                kind: options.kind.clone(),
                                opened: Some(facet),
                                ..Default::default()
                            };
                            options.facets[facet] = title.clone();
                            app.go(Page::Library(id.clone(), name.clone(), options), cx)
                        } else if let Some(url) = &trailer {
                            cx.open_url(url)
                        } else if extras && let Page::Details(parent) = &app.page {
                            app.go(Page::Extras(parent.clone(), title.clone()), cx)
                        } else if photo && let Some((_, items)) = app.content.rows.get(index) {
                            app.open_photos(items.clone(), &id, false, window, cx)
                        } else {
                            app.open(id.clone(), cx)
                        }
                    }));
                row = row.child(self.styles.apply(card, path));
            }
            let mut heading = div().id(("heading", index)).mt_5().flex().items_center().child(
                self.styles.apply(
                    div()
                        .flex_1()
                        .text_xl()
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.clone()),
                    "sectionTitle",
                ),
            );
            if !cfg!(mobile) && shelf && items.len() > cols as usize {
                for (id, glyph, direction) in [("previous", "\u{e76b}", 1.), ("next", "\u{e76c}", -1.)] {
                    let handle = self.shelves[index].clone();
                    heading = heading.child(icon(id, glyph).h_8().on_click(cx.listener(move |_, _, _, cx| {
                        let x = handle.offset().x + px(direction * scale * cols * (width + 14.));
                        handle.set_offset(point(x.clamp(-handle.max_offset().x, px(0.)), px(0.)));
                        cx.notify();
                    })));
                }
            }
            view = view
                .child(heading)
                .child(self.styles.apply(row, "verticalSection > itemsContainer"));
        }
        view = view.children(cast_section);
        self.content.rows = rows;
        if !matches!(self.page, Page::Library(..)) && (self.offset > 0 || self.content.more) {
            let mut pager = div().flex().gap_3().mt_4();
            for (label, next) in [("Previous", false), ("Next", true)] {
                if if next { self.content.more } else { self.offset > 0 } {
                    pager = pager.child(button(label, label).on_click(cx.listener(move |app, _, _, cx| {
                        app.offset = if next {
                            app.offset + 60
                        } else {
                            app.offset.saturating_sub(60)
                        };
                        app.reload(cx);
                    })));
                }
            }
            view = view.child(pager);
        }
        if self.loading {
            view = view.child(div().py_4().text_color(rgb(0xaaaaaa)).child("Loading..."))
        }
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
        let mut root = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .when(cfg!(windows), |d| d.font_family("Segoe UI"))
            .text_color(rgb(0xf6f6f6))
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
                        app.change_scale(delta, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                if app.client.is_some() && app.focus.is_focused(window) {
                    app.plugins.key(&event.keystroke);
                }
                if let Some(video) = app.video.as_mut().filter(|v| !v.minimized) {
                    if event.keystroke.key != "i" || !event.is_held {
                        video.key(&event.keystroke.key, window);
                    }
                    cx.stop_propagation();
                    cx.notify()
                } else if app.photos.is_some() {
                    cx.stop_propagation();
                    app.photo_key(&event.keystroke.key, window, cx);
                } else if app.reader.is_some() {
                    cx.stop_propagation();
                    app.reader_key(&event.keystroke.key, window, cx);
                } else if event.keystroke.key == "f11" || (event.keystroke.key == "escape" && window.is_fullscreen()) {
                    window.toggle_fullscreen();
                    cx.notify();
                } else if event.keystroke.key == "escape" && !app.history.is_empty() {
                    cx.stop_propagation();
                    app.back(cx)
                }
            }))
            .child(screensaver::mouse(cx));
        if let Some(video) = self.video.as_ref().filter(|v| !v.minimized) {
            let now = video.session.as_ref().and_then(|session| session.now_playing());
            let slot = self.plugins.slot("player", now.as_ref().map(|n| &n.item), cx);
            root = root.child(video.view(window, cx, slot, &self.styles));
        } else {
            root = self
                .styles
                .apply(root.bg(rgb(0x101010)), "backgroundContainer")
                .when_some(self.styles.custom_color("background"), |d, c| d.bg(c))
                .when_some(self.styles.custom_color("text"), |d, c| d.text_color(c));
            if self.client.is_some() {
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
                        Placement::Text => 48 + label.len() * 9,
                        Placement::Icon => 56,
                        _ => 0,
                    })
                    .sum();
                let stacked = width < (center_width + 180 * pins.len() + 2 * (100 + 48 * right_count).max(210)) as f32;
                let mut header = div()
                    .flex()
                    .items_center()
                    .h_16()
                    .flex_shrink_0()
                    .px_5()
                    .bg(rgb(if self.styles.elegant { 0x1b2433 } else { 0x080808 }));
                let left = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .when(!self.history.is_empty(), |d| {
                        d.child(icon("back", "\u{e72b}").on_click(cx.listener(|app, _, _, cx| app.back(cx))))
                    })
                    .child(
                        brand(
                            window,
                            cx,
                            settings
                                .active()
                                .map(|s| s.name.trim())
                                .filter(|n| !n.is_empty())
                                .unwrap_or("Jellyfin"),
                        )
                        .id("brand-home")
                        .cursor_pointer()
                        .on_click(cx.listener(|app, _, _, cx| app.go(Page::Home, cx))),
                    );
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
                let style_tab = |tab: Stateful<Div>, active: bool| {
                    self.styles
                        .apply(
                            tab.max_w(rems(11.))
                                .truncate()
                                .px_3()
                                .bg(transparent_black())
                                .when(active, |d| d.bg(rgb(0x404040)).text_color(white()))
                                .when(self.styles.elegant, |d| {
                                    d.rounded_full()
                                        .border_0()
                                        .h_8()
                                        .text_sm()
                                        .px_5()
                                        .bg(rgb(if active { 0xe0e6ed } else { 0x101726 }))
                                        .text_color(rgb(if active { 0x121926 } else { 0xe0e6ed }))
                                }),
                            if active {
                                "skinHeader > headerTabs > emby-tabs > emby-tab-button emby-tab-button-active"
                            } else {
                                "skinHeader > headerTabs > emby-tabs > emby-tab-button"
                            },
                        )
                        .when(active, |d| self.styles.accent(d))
                        .when(compact, |d| d.px_2().text_sm())
                };
                let mut entries = vec![Some(("Profile", IconName::CircleUser))];
                if self.policy.sync_play_access != "None" {
                    entries.push(Some(("SyncPlay", IconName::Users)));
                }
                if self.policy.enable_live_tv_access {
                    entries.push(Some(("Live TV", IconName::Tv)));
                }
                if self.policy.is_administrator {
                    entries.push(Some(("Admin Panel", IconName::Server)));
                }
                #[cfg(any(windows, target_os = "linux"))]
                if let Some(version) = self.update.as_ref().map(|update| update.version.to_string()) {
                    let (glyph, tip) = if self.downloading {
                        (IconName::LoaderCircle, format!("Updating to {version}"))
                    } else if self.installer.is_some() {
                        (IconName::RotateCw, format!("Restart and install {version}"))
                    } else {
                        (IconName::Download, format!("Download {version}"))
                    };
                    right = right.child(
                        button("update", "")
                            .size_9()
                            .px_0()
                            .rounded_full()
                            .bg(transparent_black())
                            .child(Icon::new(glyph).size_5())
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                            })
                            .on_click(cx.listener(|app, _, _, cx| {
                                if app.downloading {
                                    return;
                                }
                                if let Some(installer) = app.installer.take() {
                                    if let Err(e) = app.store.flush() {
                                        app.notice = e.to_string();
                                        app.installer = Some(installer);
                                        return cx.notify();
                                    }
                                    app.downloading = true;
                                    let task = cx.background_spawn(async move {
                                        let result = installer.install().map_err(|e| e.to_string());
                                        (installer, result)
                                    });
                                    cx.spawn(async move |this, cx| {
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
                                                Err(e) => app.notice = format!("Update failed. {e}"),
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                } else if let Some(update) = app.update.clone() {
                                    app.downloading = true;
                                    let task = cx
                                        .background_spawn(async move { update.download().map_err(|e| e.to_string()) });
                                    cx.spawn(async move |this, cx| {
                                        let result = task.await;
                                        let _ = this.update(cx, |app, cx| {
                                            app.downloading = false;
                                            match result {
                                                Ok(installer) => app.installer = Some(installer),
                                                Err(e) => app.notice = format!("Update failed. {e}"),
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                }
                                cx.notify();
                            })),
                    );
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
                                style_tab(button(("library-tab", i), name.clone()), active)
                                    .on_click(cx.listener(move |app, _, _, cx| app.go(page.clone(), cx))),
                            );
                        }
                    }
                    if pos == Placement::Menu {
                        entries.push(Some((label, glyph)));
                    }
                    if pos == Placement::BesideAvatar || (label == "Settings" && pos == Placement::Menu) {
                        right = right.child(
                            button(label, "")
                                .size_9()
                                .px_0()
                                .rounded_full()
                                .bg(transparent_black())
                                .child(Icon::new(glyph).size_5())
                                .tooltip(move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
                                })
                                .on_click(cx.listener(move |app, _, window, cx| app.shortcut(label, window, cx))),
                        );
                    }
                    if !matches!(pos, Placement::Text | Placement::Icon) {
                        continue;
                    }
                    let active = match self.page {
                        Page::Home => label == "Home",
                        Page::Favorites => label == "Favorites",
                        Page::Playlists => label == "Playlists",
                        Page::Themes => label == "Themes",
                        Page::Plugins => label == "Plugins",
                        Page::Settings => label == "Settings",
                        Page::Search(_) => label == "Search",
                        _ => false,
                    };
                    let tab = if pos == Placement::Icon {
                        button(label, "")
                            .child(Icon::new(glyph).size_5())
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
                            })
                    } else {
                        button(label, label)
                    };
                    tabs = tabs.child(
                        style_tab(tab, active)
                            .on_click(cx.listener(move |app, _, window, cx| app.shortcut(label, window, cx))),
                    );
                }
                entries.extend([
                    None,
                    Some(("Select Server", IconName::Server)),
                    Some(("Sign Out", IconName::LogOut)),
                    None,
                    Some(("Exit Application", IconName::Power)),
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
                        .bg(rgb(0x405166))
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
                            for entry in &entries {
                                if let Some((label, glyph)) = *entry {
                                    let target = target.clone();
                                    menu = menu.item(PopupMenuItem::new(label).icon(glyph).on_click(
                                        move |_, window, cx| {
                                            let _ = target.update(cx, |app, cx| app.shortcut(label, window, cx));
                                        },
                                    ));
                                } else {
                                    menu = menu.separator();
                                }
                            }
                            menu
                        }),
                );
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
                if is_tv() {
                    header = header.h_auto().px(px(TV_SIDE)).pt(px(TV_END)).pb_2();
                }
                root = root.child(
                    self.styles.apply(header, "skinHeader").when_some(
                        self.styles
                            .custom_color("header")
                            .or_else(|| self.styles.custom_color("background")),
                        |d, c| d.bg(c),
                    ),
                );
            }
            if let Some(group) = &self.group
                && self.page != Page::SyncPlay
            {
                root = root.child(
                    div().flex().justify_center().child(
                        button("current-group", format!("SyncPlay | {}", group.name))
                            .on_click(cx.listener(|app, _, _, cx| app.go(Page::SyncPlay, cx))),
                    ),
                );
            }
            root = root.children(self.media_bar(cx));
            if !self.notice.is_empty() {
                root = root.child(
                    div()
                        .id("notice")
                        .mx(margin(window.rem_size() * 2., TV_SIDE))
                        .my_2()
                        .p_3()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(0x565656))
                        .bg(rgb(0x292929))
                        .cursor_pointer()
                        .child(self.notice.clone())
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.notice.clear();
                            cx.notify()
                        })),
                );
            }
            let content = if self.client.is_none() {
                let mut form = div().flex().flex_col().w(rems(22.1875)).max_w_full().gap_4().child(
                    div()
                        .flex()
                        .justify_center()
                        .mb_5()
                        .child(brand(window, cx, "Jellyfin")),
                );
                let saved = &self.store.get().servers;
                for (i, server) in saved.iter().enumerate().filter(|_| self.reset.is_none()) {
                    let server = server.clone();
                    form = form.child(
                        button(("server", i), format!("{} · {}", server.name, server.user_name))
                            .truncate()
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.login(Some(server.clone()), false, window, cx)
                            })),
                    );
                }
                if let Some((_, file)) = &self.reset {
                    form = form
                        .child("Enter the PIN from this file on the server:")
                        .child(div().text_sm().text_color(rgb(0xcacaca)).child(file.clone()));
                }
                let fields = [
                    ("Server", &self.address),
                    ("Username", &self.username),
                    (if self.reset.is_some() { "PIN" } else { "Password" }, &self.password),
                ];
                for (label, input) in fields.into_iter().skip(if self.reset.is_some() { 2 } else { 0 }) {
                    form = form.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_sm().text_color(rgb(0xcacaca)).child(label))
                            .child(Input::new(input)),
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
                                .child(div().text_sm().text_color(rgb(0xcacaca)).child(address.clone()))
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.address
                                        .update(cx, |input, cx| input.set_value(address.clone(), window, cx));
                                    app.username.read(cx).focus_handle(cx).focus(window, cx);
                                })),
                        );
                    }
                }
                if let Some(code) = &self.quick_code {
                    form = form
                        .child(div().mt_3().text_center().child("Quick Connect"))
                        .child(div().text_3xl().text_center().child(if code.is_empty() {
                            "Connecting...".into()
                        } else {
                            code.clone()
                        }))
                        .children(self.quick_url.clone().map(|url| {
                            button("quick-browser", "Open Browser").on_click(move |_, _, cx| cx.open_url(&url))
                        }))
                        .child(button("cancel-quick", "Cancel").on_click(cx.listener(|app, _, _, cx| {
                            app.request = None;
                            app.quick_code = None;
                            app.loading = false;
                            cx.notify();
                        })));
                } else if self.reset.is_some() {
                    form = form
                        .child(
                            self.styles
                                .apply(
                                    button(
                                        "redeem",
                                        if self.loading {
                                            "Connecting..."
                                        } else {
                                            "Reset Password"
                                        },
                                    )
                                    .mt_3()
                                    .bg(rgb(0x008cbf)),
                                    "button-submit",
                                )
                                .on_click(cx.listener(|app, _, window, cx| app.redeem_pin(window, cx))),
                        )
                        .child(
                            button("cancel-reset", "Cancel").on_click(cx.listener(|app, _, window, cx| {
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
                            self.styles
                                .apply(
                                    button("login", if self.loading { "Connecting..." } else { "Sign In" })
                                        .mt_3()
                                        .bg(rgb(0x008cbf)),
                                    "button-submit",
                                )
                                .on_click(cx.listener(|app, _, window, cx| app.login(None, false, window, cx))),
                        )
                        .child(
                            button("quick", "Quick Connect").on_click(cx.listener(|app, _, window, cx| {
                                app.quick_browser = false;
                                app.login(None, true, window, cx)
                            })),
                        )
                        .child(
                            button("browser", "Sign In with Browser").on_click(cx.listener(|app, _, window, cx| {
                                app.quick_browser = true;
                                app.login(None, true, window, cx)
                            })),
                        )
                        .child(
                            button("forgot", "Forgot Password")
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
                    .child(self.styles.apply(form.flex_shrink_0(), "readOnlyContent loginPage"))
                    .into_any_element()
            } else {
                use SettingsSection::*;
                let in_settings = self.page == Page::Settings;
                let narrow = window.viewport_size().width / window.rem_size() < 43.;
                let sidebar_width = if in_settings && !narrow { 12. } else { 0. };
                // Those pages keep 24 or more to the edge themselves, a library keeps the whole margin.
                let mut rest = margin(window.rem_size() * 1.5, TV_SIDE) - window.rem_size() * 1.5;
                let view = match (&self.page, self.section) {
                    (Page::Themes, _) | (Page::Settings, Themes) => self.styles.view(window, cx),
                    (Page::Plugins, _) | (Page::Settings, Plugins) => div()
                        .id("plugins-page")
                        .size_full()
                        .overflow_y_scroll()
                        .px_8()
                        .py_4()
                        .child(self.plugins.view(window, sidebar_width, cx))
                        .into_any_element(),
                    (Page::Settings, section) => {
                        let settings = self.store.get();
                        let columns = settings.ui.media_columns;
                        let selected = match columns {
                            None => "Auto".to_owned(),
                            Some(0) => "Fit row".to_owned(),
                            Some(n) => n.to_string(),
                        };
                        let app = cx.weak_entity();
                        let layout = Button::new("media-layout")
                            .label(selected)
                            .dropdown_caret(true)
                            .dropdown_menu(move |menu, _, _| {
                                let mut menu = menu.scrollable(true);
                                for (value, label) in [(None, "Auto".to_owned()), (Some(0), "Fit row".to_owned())]
                                    .into_iter()
                                    .chain((2..=16).map(|n| (Some(n), n.to_string())))
                                {
                                    let app = app.clone();
                                    menu = menu.item(PopupMenuItem::new(label).checked(value == columns).on_click(
                                        move |_, _, cx| {
                                            let _ = app.update(cx, |app, cx| {
                                                app.store.update(|s| s.ui.media_columns = value);
                                                cx.notify();
                                            });
                                        },
                                    ));
                                }
                                menu
                            });
                        let patterns = self
                            .episode_lines
                            .each_ref()
                            .map(|line| line.read(cx).value().to_string());
                        let selected = browse::EPISODE_PRESETS
                            .iter()
                            .position(|(_, preset)| patterns == *preset);
                        let app = cx.weak_entity();
                        let presets = Button::new("episode-preset")
                            .label(selected.map_or("Custom", |i| browse::EPISODE_PRESETS[i].0))
                            .dropdown_caret(true)
                            .dropdown_menu(move |mut menu, _, _| {
                                for (i, &(name, patterns)) in browse::EPISODE_PRESETS.iter().enumerate() {
                                    let app = app.clone();
                                    menu = menu.item(PopupMenuItem::new(name).checked(selected == Some(i)).on_click(
                                        move |_, window, cx| {
                                            let _ = app.update(cx, |app, cx| {
                                                for (field, pattern) in app.episode_lines.iter().zip(patterns) {
                                                    field.update(cx, |input, cx| input.set_value(pattern, window, cx));
                                                }
                                                app.store.update(|s| {
                                                    s.ui.episode_format = (i != 0).then(|| patterns.map(str::to_owned))
                                                });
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
                        let example_date = jiff::civil::date(2026, 4, 17);
                        let style = &settings.playback.subtitle_style;
                        let mut devices: Vec<_> = [("auto".to_owned(), "Auto".to_owned())]
                            .into_iter()
                            .chain(
                                self.audio_devices
                                    .iter()
                                    .filter(|device| device.name != "auto")
                                    .map(|device| (device.name.clone(), device.description.clone())),
                            )
                            .collect();
                        if !devices.iter().any(|(name, _)| *name == settings.playback.audio_device) {
                            devices.push((settings.playback.audio_device.clone(), "Not connected".into()));
                        }
                        let mut monitors = vec![(String::new(), "Where the window is".to_owned())];
                        if section == Playback {
                            let connected = window.monitors().into_iter();
                            monitors.extend(connected.map(|(name, size)| {
                                let label = format!("{name}, {}x{}", size.width.0, size.height.0);
                                (name, label)
                            }));
                            let chosen = &settings.playback.fullscreen_monitor;
                            if !monitors.iter().any(|(name, _)| name == chosen) {
                                monitors.push((chosen.clone(), format!("{chosen}, not connected")));
                            }
                        }
                        let panel = div().w_full().max_w(rems(42.)).flex().flex_col().gap_2();
                        let panel = match section {
                            SettingsSection::Home => {
                                let shown = &settings.ui.home_sections;
                                let mut sections = browse::HOME_SECTIONS.to_vec();
                                sections
                                    .sort_by_key(|(key, _)| shown.iter().position(|s| s == key).unwrap_or(shown.len()));
                                let order: Vec<_> = sections.iter().take(shown.len()).map(|(key, _)| *key).collect();
                                let panel = panel.child(div().text_2xl().mb_3().child("Home")).children(
                                    sections.into_iter().enumerate().map(|(i, (key, label))| {
                                        let visible = i < shown.len();
                                        let row = div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(div().flex_1().when(!visible, |d| d.opacity(0.5)).child(label));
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
                                    }),
                                );
                                panel
                                    .when(!self.home.libraries.is_empty(), |d| d.child(self.library_settings(cx)))
                                    .child(div().mt_5().mb_1().text_lg().child("Next Up"))
                                    .child(
                                        Self::media_selector(
                                            "Keep shows you stopped watching",
                                            [
                                                (0, "Always"),
                                                (30, "30 days"),
                                                (90, "90 days"),
                                                (180, "180 days"),
                                                (365, "1 year"),
                                                (730, "2 years"),
                                            ]
                                            .map(|(days, name)| (days, name.to_owned()))
                                            .to_vec(),
                                            settings.ui.max_days_for_next_up,
                                            |app, days| app.store.update(|s| s.ui.max_days_for_next_up = days),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                                    .child(
                                        Self::media_selector(
                                            "Include shows you watch again",
                                            vec![(true, "On".into()), (false, "Off".into())],
                                            settings.ui.rewatching_in_next_up,
                                            |app, on| app.store.update(|s| s.ui.rewatching_in_next_up = on),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                            }
                            Details => panel
                                .child(div().text_2xl().mb_3().child("Details"))
                                .child(
                                    Self::media_selector(
                                        "Backdrops",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        settings.ui.backdrops,
                                        |app, enabled| app.store.update(|s| s.ui.backdrops = enabled),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Theme songs",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        settings.ui.theme_songs,
                                        |app, enabled| app.store.update(|s| s.ui.theme_songs = enabled),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Theme videos",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        settings.ui.theme_videos,
                                        |app, enabled| app.store.update(|s| s.ui.theme_videos = enabled),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .when(settings.ui.theme_songs || settings.ui.theme_videos, |d| {
                                    d.child(
                                        Self::media_selector(
                                            "Theme volume",
                                            [10., 20., 30., 40., 50., 60., 70., 80., 90., 100.]
                                                .into_iter()
                                                .map(|volume| (volume, format!("{volume}%")))
                                                .collect(),
                                            settings.ui.theme_song_volume,
                                            |app, volume| app.store.update(|s| s.ui.theme_song_volume = volume),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                                })
                                .child(
                                    Self::media_selector(
                                        "Movie and show layout",
                                        vec![(false, "Theme default".into()), (true, "Classic poster".into())],
                                        settings.ui.classic_details,
                                        |app, classic| app.store.update(|s| s.ui.classic_details = classic),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Actions",
                                        vec![(true, "Icons".into()), (false, "Text".into())],
                                        settings.ui.action_icons,
                                        |app, icons| app.store.update(|s| s.ui.action_icons = icons),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Original title",
                                        vec![
                                            (OriginalTitle::Original, "Original".into()),
                                            (OriginalTitle::Romaji, "Romaji".into()),
                                            (OriginalTitle::Both, "Original and romaji".into()),
                                            (OriginalTitle::Hidden, "Hidden".into()),
                                        ],
                                        settings.ui.original_title,
                                        |app, mode| app.store.update(|s| s.ui.original_title = mode),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Date format",
                                        browse::DATE_FORMATS
                                            .iter()
                                            .map(|&format| {
                                                (format.to_owned(), example_date.strftime(format).to_string())
                                            })
                                            .collect(),
                                        settings.ui.date_format.clone(),
                                        |app, format| app.store.update(|s| s.ui.date_format = format),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child("Episode metadata")
                                        .child(
                                            Button::new("metadata")
                                                .label("Visible fields")
                                                .dropdown_caret(true)
                                                .dropdown_menu(move |menu, _, _| {
                                                    Self::metadata_menu(menu, app.clone(), &hidden)
                                                }),
                                        ),
                                ),
                            Media => {
                                panel
                                    .child(div().text_2xl().mb_3().child("My Media"))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(div().text_sm().opacity(0.8).child("Cards per row"))
                                            .child(layout),
                                    )
                                    .child(
                                        Self::media_selector(
                                            "Latest shows",
                                            vec![(false, "Updated · Years".into()), (true, "Years only".into())],
                                            settings.ui.hide_updated,
                                            |app, hide| app.store.update(|s| s.ui.hide_updated = hide),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                                    .child(
                                        Self::media_selector(
                                            "Year alignment",
                                            ["Left", "Center", "Right"]
                                                .into_iter()
                                                .map(|v| (v.to_owned(), v.to_owned()))
                                                .collect(),
                                            settings.ui.year_alignment.clone(),
                                            |app, value| app.store.update(|s| s.ui.year_alignment = value),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                                    .child(
                                        Self::media_selector(
                                            "Episode layout",
                                            vec![(false, "Grid".into()), (true, "List".into())],
                                            settings.ui.episode_list,
                                            |app, list| app.store.update(|s| s.ui.episode_list = list),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                                    .child(
                                        Self::media_selector(
                                            "Episode artwork",
                                            vec![
                                                (EpisodeArtwork::Still, "Episode still".into()),
                                                (EpisodeArtwork::Backdrop, "Series backdrop".into()),
                                                (EpisodeArtwork::Thumb, "Series thumb".into()),
                                            ],
                                            settings.ui.episode_artwork,
                                            |app, art| app.store.update(|s| s.ui.episode_artwork = art),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                                    .child(
                                        Self::media_selector(
                                            "Quick play",
                                            vec![(true, "Resume".into()), (false, "Start from beginning".into())],
                                            settings.ui.resume_quick_play,
                                            |app, resume| app.store.update(|s| s.ui.resume_quick_play = resume),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(div().text_sm().opacity(0.8).child("Episode format"))
                                            .child(presets),
                                    )
                                    .child(div().text_sm().opacity(0.75).child(
                                        "{series}   {title}   {season}   {episode}   {season:02}   {episode:02}",
                                    ))
                                    .child(Input::new(&self.episode_lines[0]))
                                    .child(Input::new(&self.episode_lines[1]))
                                    .child(
                                        div()
                                            .px_3()
                                            .py_2()
                                            .rounded_md()
                                            .bg(rgba(0xffffff0c))
                                            .child(example[0].clone())
                                            .child(div().text_sm().opacity(0.75).child(example[1].clone())),
                                    )
                            }
                            Profile => {
                                let mut profile = panel.child(div().text_2xl().mb_3().child("Profile"));
                                if let Some(server) = settings.active() {
                                    if let Some(image) = self.avatar.clone().and_then(|url| self.artwork(url)) {
                                        profile = profile
                                            .child(img(image).size_24().rounded_full().object_fit(ObjectFit::Cover));
                                    }
                                    profile = profile
                                        .child(div().text_xl().child(server.user_name.clone()))
                                        .child(server.name.clone())
                                        .child(div().text_sm().opacity(0.75).child(server.address.clone()));
                                }
                                let code = window.use_keyed_state("quick-connect-code", cx, |window, cx| {
                                    InputState::new(window, cx).placeholder("Device code")
                                });
                                profile = profile
                                    .child(div().mt_4().text_lg().child("Quick Connect"))
                                    .child(
                                        div()
                                            .text_sm()
                                            .opacity(0.8)
                                            .child("Only enter a code from a device you want to sign in."),
                                    )
                                    .child(div().flex().gap_2().items_center().child(Input::new(&code)).child(
                                        button("authorize", "Approve device").on_click(cx.listener(
                                            move |app, _, window, cx| {
                                                let value = code.read(cx).value().trim().to_owned();
                                                let Some(client) = app.client.clone() else { return };
                                                if value.is_empty() {
                                                    return;
                                                }
                                                code.update(cx, |state, cx| state.set_value("", window, cx));
                                                let profile = app.cache_dir.clone();
                                                let task =
                                                    cx.background_spawn(
                                                        async move { client.quick_connect_approve(&value) },
                                                    );
                                                cx.spawn(async move |this, cx| {
                                                    let result = task.await;
                                                    let _ = this.update(cx, |app, cx| {
                                                        if !Arc::ptr_eq(&profile, &app.cache_dir) {
                                                            return;
                                                        }
                                                        app.notice = match result {
                                                            Ok(true) => "Device approved".into(),
                                                            Ok(false) => "Invalid or expired code".into(),
                                                            Err(e) => e.to_string(),
                                                        };
                                                        cx.notify();
                                                    });
                                                })
                                                .detach();
                                            },
                                        )),
                                    ));
                                let inputs = window.use_keyed_state("profile-passwords", cx, |window, cx| {
                                    ["Current password", "New password", "Confirm new password"].map(|label| {
                                        cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(label))
                                    })
                                });
                                let fields = inputs.read(cx).clone();
                                profile.child(button("avatar-upload","Change avatar").mt_2().on_click(cx.listener(|app, _, _, cx| {
                                    if app.saving_profile { return; }
                                    let Some(client) = app.client.clone() else { return };
                                    let account = app.cache_dir.clone();
                                    let picker = cx.prompt_for_paths(PathPromptOptions { files:true, directories:false, multiple:false, prompt:Some("Choose avatar".into()) });
                                    app.saving_profile = true;
                                    cx.notify();
                                    cx.spawn(async move |this, cx| {
                                        let selection = picker.await;
                                        let task = cx.background_spawn(async move {
                                            let path = match selection {
                                                Ok(Ok(Some(mut paths))) if !paths.is_empty() => paths.remove(0),
                                                Ok(Ok(_)) => return Ok(None),
                                                _ => return Err("Could not open the file picker".to_string()),
                                            };
                                            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                                            client.set_avatar(&bytes).map_err(|e| e.to_string())?;
                                            let url = client.me().ok().and_then(|user| client.user_image_url(&user));
                                            Ok(Some((url, art_image(bytes))))
                                        });
                                        let result = task.await;
                                        let _ = this.update(cx, |app, cx| {
                                            if app.client.is_none() || !Arc::ptr_eq(&account, &app.cache_dir) { return; }
                                            app.saving_profile = false;
                                            match result {
                                                Ok(Some((url, image))) => {
                                                    let key = url.unwrap_or_else(|| "profile-avatar".into());
                                                    app.images.insert(key.clone(), image);
                                                    app.avatar = Some(key);
                                                    app.notice = "Avatar updated".into();
                                                }
                                                Ok(None) => {}
                                                Err(e) => app.notice = e,
                                            }
                                            cx.notify();
                                        });
                                    }).detach();
                                })))
                                .child(div().mt_5().mb_1().text_lg().child("Change password"))
                                .children(fields.iter().map(Input::new))
                                .child(button("change-password", if self.saving_profile { "Saving..." } else { "Update password" })
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        if app.saving_profile { return; }
                                        let Some(client) = app.client.clone() else { return };
                                        let [current, new, confirm] = fields.each_ref().map(|f| f.read(cx).value().to_string());
                                        if new.is_empty() || new != confirm {
                                            app.notice = if new.is_empty() { "Enter a new password" } else { "New passwords do not match" }.into();
                                            cx.notify();
                                            return;
                                        }
                                        for field in &fields { field.update(cx, |input, cx| input.set_value("", window, cx)); }
                                        let account = app.cache_dir.clone();
                                        app.saving_profile = true;
                                        cx.notify();
                                        let task = cx.background_spawn(async move { client.change_password(&current, &new) });
                                        cx.spawn(async move |this, cx| {
                                            let result = task.await;
                                            let _ = this.update(cx, |app, cx| {
                                                if app.client.is_none() || !Arc::ptr_eq(&account, &app.cache_dir) { return; }
                                                app.saving_profile = false;
                                                app.notice = match result {
                                                    Ok(()) => "Password updated".into(),
                                                    Err(jfc_core::api::Error::Forbidden) => "Check your current password or account permissions".into(),
                                                    Err(_) => "Password update failed. Check your connection and password.".into(),
                                                };
                                                cx.notify();
                                            });
                                        }).detach();
                                    })))
                            }
                            Playback => panel
                                .child(div().text_2xl().mb_3().child("Playback"))
                                .children(
                                    [
                                        ("Seek backward", settings.playback.seek_back),
                                        ("Seek forward", settings.playback.seek_forward),
                                    ]
                                    .map(|(label, current)| {
                                        let mut choices = vec![5., 10., 15., 20., 30., 45., 60., 90., 120.];
                                        if !choices.contains(&current) {
                                            choices.push(current);
                                        }
                                        Self::media_selector(
                                            label,
                                            choices.into_iter().map(|n| (n, format!("{n} seconds"))).collect(),
                                            current,
                                            move |app, value| {
                                                app.store.update(|s| {
                                                    if label == "Seek backward" {
                                                        s.playback.seek_back = value
                                                    } else {
                                                        s.playback.seek_forward = value
                                                    }
                                                })
                                            },
                                            cx,
                                        )
                                        .justify_between()
                                    }),
                                )
                                .child(
                                    Self::media_selector(
                                        "Resume earlier",
                                        [0, 3, 5, 7, 10, 20, 30, 60, 120, 300]
                                            .map(|seconds| {
                                                let name = match seconds {
                                                    0 => "Off".into(),
                                                    60 => "1 minute".into(),
                                                    61.. => format!("{} minutes", seconds / 60),
                                                    _ => format!("{seconds} seconds"),
                                                };
                                                (seconds, name)
                                            })
                                            .to_vec(),
                                        settings.playback.resume_preroll,
                                        |app, seconds| app.store.update(|s| s.playback.resume_preroll = seconds),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .children(
                                    [
                                        ("Audio language", &settings.playback.audio_language),
                                        ("Subtitle language", &settings.playback.subtitle_language),
                                    ]
                                    .map(|(label, current)| {
                                        let languages = jfc_core::session::LANGUAGES;
                                        let known =
                                            languages.iter().find(|(_, codes)| codes.contains(&current.as_str()));
                                        let current = known.map_or(current.clone(), |(_, codes)| codes[0].to_string());
                                        let mut choices = vec![(String::new(), "Any language".to_string())];
                                        choices.extend(
                                            languages
                                                .iter()
                                                .map(|(name, codes)| (codes[0].to_string(), name.to_string())),
                                        );
                                        if !choices.iter().any(|(code, _)| *code == current) {
                                            choices.push((current.clone(), current.clone()));
                                        }
                                        Self::media_selector(
                                            label,
                                            choices,
                                            current,
                                            move |app, value| {
                                                app.store.update(|s| {
                                                    if label == "Audio language" {
                                                        s.playback.audio_language = value;
                                                    } else {
                                                        s.playback.subtitle_language = value;
                                                    }
                                                })
                                            },
                                            cx,
                                        )
                                        .justify_between()
                                    }),
                                )
                                .child(
                                    Self::media_selector(
                                        "Play default audio track regardless of language",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        settings.playback.play_default_audio,
                                        |app, v| app.store.update(|s| s.playback.play_default_audio = v),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .children(cfg!(target_os = "android").then(|| {
                                    Self::media_selector(
                                        "Video output",
                                        [
                                            ("", "Automatic"),
                                            ("direct", "Straight to the screen"),
                                            ("gpu", "Graphics chip (no HDR)"),
                                            ("copy", "Processor (slow)"),
                                        ]
                                        .map(|(output, name)| (output.to_owned(), name.to_owned()))
                                        .to_vec(),
                                        settings.playback.video_output.clone(),
                                        |app, output| app.store.update(|s| s.playback.video_output = output),
                                        cx,
                                    )
                                    .justify_between()
                                }))
                                .child(
                                    Self::media_selector(
                                        "Remember audio track",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        settings.playback.remember_audio,
                                        |app, v| app.store.update(|s| s.playback.remember_audio = v),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Remember subtitle track",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        settings.playback.remember_subtitles,
                                        |app, v| app.store.update(|s| s.playback.remember_subtitles = v),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Video quality",
                                        std::iter::once((None, "Automatic".into()))
                                            .chain(
                                                [1, 2, 4, 8, 10, 15, 20, 40, 60, 80, 120]
                                                    .into_iter()
                                                    .map(|rate| (Some(rate * 1_000_000), format!("{rate} Mbps"))),
                                            )
                                            .collect(),
                                        settings.playback.max_bitrate,
                                        |app, rate| app.store.update(|s| s.playback.max_bitrate = rate),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Video decoding",
                                        vec![(false, "GPU (automatic)".into()), (true, "CPU".into())],
                                        settings.playback.hwdec == "no",
                                        |app, cpu| {
                                            app.store.update(|s| {
                                                s.playback.hwdec = if cpu { "no" } else { "auto-safe" }.into()
                                            })
                                        },
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .when(monitors.len() > 2, |d| {
                                    d.child(
                                        Self::media_selector(
                                            "Monitor for fullscreen",
                                            monitors,
                                            settings.playback.fullscreen_monitor.clone(),
                                            |app, name| app.store.update(|s| s.playback.fullscreen_monitor = name),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                                })
                                .child(
                                    Self::media_selector(
                                        "Cinema mode",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        settings.playback.cinema_mode,
                                        |app, enabled| app.store.update(|s| s.playback.cinema_mode = enabled),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Allow remote playback control",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        settings.playback.remote_control,
                                        |app, v| {
                                            app.store.update(|s| s.playback.remote_control = v);
                                            app.remote = app.client.clone().filter(|_| v).map(remote::Remote::new);
                                        },
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Autoplay next episode",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        settings.playback.auto_play_next,
                                        |app, v| app.store.update(|s| s.playback.auto_play_next = v),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Next episode popup",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        settings.playback.next_episode_popup,
                                        |app, v| app.store.update(|s| s.playback.next_episode_popup = v),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Ask if still watching",
                                        vec![
                                            (0, "Never".into()),
                                            (2, "After 2 episodes".into()),
                                            (3, "After 3 episodes".into()),
                                            (5, "After 5 episodes".into()),
                                        ],
                                        settings.playback.ask_after_episodes,
                                        |app, v| app.store.update(|s| s.playback.ask_after_episodes = v),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Subtitles",
                                        vec![
                                            (SubtitleMode::Default, "Default".into()),
                                            (SubtitleMode::Always, "Always".into()),
                                            (SubtitleMode::OnlyForced, "Forced only".into()),
                                            (SubtitleMode::Smart, "Smart".into()),
                                            (SubtitleMode::None, "Off".into()),
                                        ],
                                        settings.playback.subtitle_mode,
                                        |app, v| app.store.update(|s| s.playback.subtitle_mode = v),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(div().mt_5().mb_1().text_lg().child("Subtitle style"))
                                .child(
                                    Self::media_selector(
                                        "Subtitle size",
                                        [24., 32., 38., 45., 54., 64., 72., 90.]
                                            .into_iter()
                                            .map(|size| (size, format!("{size}")))
                                            .collect(),
                                        style.size,
                                        |app, size| app.store.update(|s| s.playback.subtitle_style.size = size),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Override styled subtitles",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        style.override_styled,
                                        |app, enabled| {
                                            app.store
                                                .update(|s| s.playback.subtitle_style.override_styled = enabled)
                                        },
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Subtitle font",
                                        ["sans-serif", "serif", "monospace", "cursive"]
                                            .into_iter()
                                            .filter(|font| *font != style.font)
                                            .chain([style.font.as_str()])
                                            .map(|font| (font.to_owned(), font.to_owned()))
                                            .collect(),
                                        style.font.clone(),
                                        |app, font| app.store.update(|s| s.playback.subtitle_style.font = font),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .children(
                                    [
                                        ("Subtitle color", &style.color),
                                        ("Outline color", &style.outline_color),
                                        ("Background", &style.background_color),
                                    ]
                                    .map(|(label, current)| {
                                        let mut choices = if label == "Background" {
                                            vec![
                                                ("#00000000", "None"),
                                                ("#80000000", "Translucent black"),
                                                ("#FF000000", "Black"),
                                                ("#FFFFFFFF", "White"),
                                            ]
                                        } else {
                                            vec![
                                                ("#FFFFFFFF", "White"),
                                                ("#FFC0C0C0", "Gray"),
                                                ("#FF000000", "Black"),
                                                ("#FFFFFF00", "Yellow"),
                                                ("#FF00FF00", "Green"),
                                                ("#FF00FFFF", "Cyan"),
                                                ("#FF0000FF", "Blue"),
                                                ("#FFFF00FF", "Magenta"),
                                                ("#FFFF0000", "Red"),
                                            ]
                                        };
                                        if !choices.iter().any(|(color, _)| color == current) {
                                            choices.push((current, current));
                                        }
                                        Self::media_selector(
                                            label,
                                            choices
                                                .into_iter()
                                                .map(|(color, name)| (color.to_owned(), name.to_owned()))
                                                .collect(),
                                            current.clone(),
                                            move |app, color| {
                                                app.store.update(|s| {
                                                    let style = &mut s.playback.subtitle_style;
                                                    match label {
                                                        "Subtitle color" => style.color = color,
                                                        "Outline color" => style.outline_color = color,
                                                        _ => style.background_color = color,
                                                    }
                                                })
                                            },
                                            cx,
                                        )
                                        .justify_between()
                                    }),
                                )
                                .child(
                                    Self::media_selector(
                                        "Outline size",
                                        [0., 1., 2., 3., 4., 5., 6.]
                                            .into_iter()
                                            .map(|size| {
                                                (size, if size == 0. { "None".into() } else { size.to_string() })
                                            })
                                            .collect(),
                                        style.outline_size,
                                        |app, size| app.store.update(|s| s.playback.subtitle_style.outline_size = size),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Bold",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        style.bold,
                                        |app, bold| app.store.update(|s| s.playback.subtitle_style.bold = bold),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Vertical position",
                                        [
                                            (100, "Bottom"),
                                            (95, "95%"),
                                            (90, "90%"),
                                            (80, "80%"),
                                            (50, "Middle"),
                                            (10, "Top"),
                                        ]
                                        .map(|(position, name)| (position, name.to_owned()))
                                        .to_vec(),
                                        style.position,
                                        |app, position| {
                                            app.store.update(|s| s.playback.subtitle_style.position = position)
                                        },
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(div().mt_5().mb_1().text_lg().child("Skip segments"))
                                .children(["Intro", "Recap", "Outro"].map(|kind| {
                                    Self::media_selector(
                                        kind,
                                        vec![
                                            (SkipMode::Ask, "Show button".into()),
                                            (SkipMode::Auto, "Skip".into()),
                                            (SkipMode::Off, "Off".into()),
                                        ],
                                        settings.playback.skip.get(kind).copied().unwrap_or_default(),
                                        move |app, mode| {
                                            app.store.update(|s| {
                                                s.playback.skip.insert(kind.into(), mode);
                                            })
                                        },
                                        cx,
                                    )
                                    .justify_between()
                                }))
                                .child(div().mt_5().mb_1().text_lg().child("Audio"))
                                .child(
                                    Self::media_selector(
                                        "Output device",
                                        devices,
                                        settings.playback.audio_device.clone(),
                                        |app, device| app.store.update(|s| s.playback.audio_device = device),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Speakers",
                                        [
                                            ("auto-safe", "Auto"),
                                            ("stereo", "Stereo"),
                                            ("5.1", "5.1"),
                                            ("7.1", "7.1"),
                                        ]
                                        .map(|(layout, name)| (layout.to_owned(), name.to_owned()))
                                        .to_vec(),
                                        settings.playback.audio_channels.clone(),
                                        |app, layout| app.store.update(|s| s.playback.audio_channels = layout),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Exclusive mode",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        settings.playback.audio_exclusive,
                                        |app, exclusive| app.store.update(|s| s.playback.audio_exclusive = exclusive),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Passthrough",
                                        vec![
                                            (String::new(), "Off".into()),
                                            ("ac3,dts".into(), "Dolby Digital, DTS".into()),
                                            ("ac3,eac3,dts-hd,truehd".into(), "All formats".into()),
                                        ],
                                        settings.playback.audio_passthrough.clone(),
                                        |app, formats| app.store.update(|s| s.playback.audio_passthrough = formats),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Volume normalization",
                                        vec![
                                            (Normalization::Off, "Off".into()),
                                            (Normalization::Track, "Track".into()),
                                            (Normalization::Album, "Album".into()),
                                        ],
                                        settings.playback.normalization,
                                        |app, mode| app.store.update(|s| s.playback.normalization = mode),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Night mode, quieter effects and louder speech",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        settings.playback.audio_night_mode,
                                        |app, on| app.store.update(|s| s.playback.audio_night_mode = on),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(div().mt_5().mb_1().text_lg().child("Always transcode"))
                                .children(
                                    [
                                        ("hevc", "HEVC"),
                                        ("av1", "AV1"),
                                        ("h264-10bit", "10-bit H.264"),
                                        ("hdr", "HDR"),
                                        ("dolby-vision", "Dolby Vision"),
                                        ("1080p", "Above 1080p"),
                                    ]
                                    .map(|(rule, name)| {
                                        Self::media_selector(
                                            name,
                                            vec![(true, "On".into()), (false, "Off".into())],
                                            settings.playback.transcode.contains(rule),
                                            move |app, on| {
                                                app.store.update(|s| {
                                                    if on {
                                                        s.playback.transcode.insert(rule.into());
                                                    } else {
                                                        s.playback.transcode.remove(rule);
                                                    }
                                                })
                                            },
                                            cx,
                                        )
                                        .justify_between()
                                    }),
                                )
                                .child(div().mt_5().mb_1().text_lg().child("Advanced"))
                                .child(
                                    Self::media_selector(
                                        "Deinterlacing",
                                        [("no", "Off"), ("auto", "Auto"), ("yes", "On")]
                                            .map(|(mode, name)| (mode.to_owned(), name.to_owned()))
                                            .to_vec(),
                                        settings.playback.deinterlace.clone(),
                                        |app, mode| app.store.update(|s| s.playback.deinterlace = mode),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .when(cfg!(windows), |d| {
                                    d.child(
                                        Self::media_selector(
                                            "Match refresh rate in fullscreen",
                                            vec![(true, "On".into()), (false, "Off".into())],
                                            settings.playback.match_refresh_rate,
                                            |app, v| app.store.update(|s| s.playback.match_refresh_rate = v),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                                })
                                .child(
                                    Self::media_selector(
                                        "Cache size",
                                        [50, 150, 500, 1000, 2000]
                                            .map(|size| (size, format!("{size} MB")))
                                            .to_vec(),
                                        settings.playback.cache_mib,
                                        |app, size| app.store.update(|s| s.playback.cache_mib = size),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .child(
                                    Self::media_selector(
                                        "Use mpv.conf",
                                        vec![(true, "On".into()), (false, "Off".into())],
                                        settings.playback.use_mpv_config,
                                        |app, enabled| app.store.update(|s| s.playback.use_mpv_config = enabled),
                                        cx,
                                    )
                                    .justify_between(),
                                )
                                .when(settings.playback.use_mpv_config, |d| {
                                    d.child(div().flex().justify_end().child(
                                        button("mpv-folder", "Open mpv folder").on_click(cx.listener(
                                            |app, _, _, cx| {
                                                let dir = app.store.dir().join("mpv");
                                                match std::fs::create_dir_all(&dir) {
                                                    Ok(()) => cx.open_with_system(&dir),
                                                    Err(e) => {
                                                        app.notice =
                                                            format!("{} could not be created: {e}", dir.display())
                                                    }
                                                }
                                                cx.notify();
                                            },
                                        )),
                                    ))
                                }),
                            Keys => panel.child(self.key_settings(cx)),
                            Display => {
                                let panel = panel.child(div().text_2xl().mb_3().child("Display"));
                                #[cfg(not(mobile))]
                                let panel = panel.when(super::window::can_control(window), |d| {
                                    d.child(
                                        Self::media_selector(
                                            if cfg!(target_os = "macos") {
                                                "Close to menu bar"
                                            } else {
                                                "Close to tray"
                                            },
                                            vec![(true, "On".into()), (false, "Off".into())],
                                            settings.ui.close_to_tray,
                                            |app, on| app.store.update(|s| s.ui.close_to_tray = on),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                                    .child(
                                        Self::media_selector(
                                            "Always on top",
                                            vec![(true, "On".into()), (false, "Off".into())],
                                            settings.ui.always_on_top,
                                            |app, on| app.store.update(|s| s.ui.always_on_top = on),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                                });
                                panel
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(div().text_sm().opacity(0.8).child("Device name"))
                                            .child(div().w(px(240.)).child(Input::new(&self.device_name))),
                                    )
                                    .child(
                                        Self::media_selector(
                                            "Screensaver",
                                            vec![
                                                (Screensaver::None, "None".into()),
                                                (Screensaver::Backdrops, "Backdrops".into()),
                                                (Screensaver::Logo, "Logo".into()),
                                            ],
                                            settings.ui.screensaver,
                                            |app, value| app.store.update(|s| s.ui.screensaver = value),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                                    .when(is_tv() && settings.ui.screensaver != Screensaver::None, |d| {
                                        d.child(
                                            Self::media_selector(
                                                "When the remote is not used",
                                                vec![
                                                    (true, "Stay on and show the screensaver".into()),
                                                    (false, "Sleep as set on the TV".into()),
                                                ],
                                                settings.ui.keep_tv_on,
                                                |app, on| app.store.update(|s| s.ui.keep_tv_on = on),
                                                cx,
                                            )
                                            .justify_between(),
                                        )
                                    })
                                    .when(settings.ui.screensaver != Screensaver::None, |d| {
                                        d.child(
                                            Self::media_selector(
                                                "Start screensaver after",
                                                [1, 3, 5, 10, 15, 30]
                                                    .map(|n| {
                                                        (n * 60, format!("{n} minute{}", if n == 1 { "" } else { "s" }))
                                                    })
                                                    .to_vec(),
                                                settings.ui.screensaver_time,
                                                |app, value| app.store.update(|s| s.ui.screensaver_time = value),
                                                cx,
                                            )
                                            .justify_between(),
                                        )
                                    })
                                    .when(settings.ui.screensaver == Screensaver::Backdrops, |d| {
                                        d.child(
                                            Self::media_selector(
                                                "Change picture every",
                                                [5, 10, 15, 30, 60].map(|n| (n, format!("{n} seconds"))).to_vec(),
                                                settings.ui.backdrop_screensaver_interval,
                                                |app, value| {
                                                    app.store.update(|s| s.ui.backdrop_screensaver_interval = value)
                                                },
                                                cx,
                                            )
                                            .justify_between(),
                                        )
                                    })
                                    .when(settings.ui.screensaver == Screensaver::Backdrops, |d| {
                                        self.screensaver_settings(d, cx)
                                    })
                                    .child(div().mt_5().mb_1().text_lg().child("Live TV"))
                                    .child(
                                        Self::media_selector(
                                            "Favorite channels first",
                                            vec![(true, "On".into()), (false, "Off".into())],
                                            settings.ui.favorite_channels_first,
                                            |app, on| app.store.update(|s| s.ui.favorite_channels_first = on),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                                    .child(
                                        Self::media_selector(
                                            "Order of channels",
                                            vec![
                                                (ChannelOrder::Number, "Number".into()),
                                                (ChannelOrder::DatePlayed, "Last watched first".into()),
                                            ],
                                            settings.ui.channel_order,
                                            |app, order| app.store.update(|s| s.ui.channel_order = order),
                                            cx,
                                        )
                                        .justify_between(),
                                    )
                            }
                            Header => {
                                let mut panel = panel.child(div().text_2xl().mb_3().child("Header"));
                                for &(label, glyph, default) in SHORTCUTS {
                                    let selected = placement(&settings.ui, label, default);
                                    let options = [
                                        (Placement::Text, "Text"),
                                        (Placement::Icon, "Icon"),
                                        (Placement::BesideAvatar, "Beside avatar"),
                                        (
                                            Placement::Menu,
                                            if label == "Settings" {
                                                "Menu + gear"
                                            } else {
                                                "User menu"
                                            },
                                        ),
                                        (Placement::Hidden, "Hidden"),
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
                                                Self::media_selector(
                                                    label,
                                                    choices,
                                                    selected,
                                                    move |app, value| {
                                                        app.store.update(|s| {
                                                            s.ui.header.insert(label.into(), value);
                                                        });
                                                    },
                                                    cx,
                                                )
                                                .flex_1()
                                                .justify_between(),
                                            ),
                                    );
                                }
                                panel = panel.child(div().mt_5().mb_1().text_lg().child("Pin to header"));
                                if self.loading {
                                    panel = panel.child("Loading...");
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
                                            .when(pinned, |d| self.styles.accent(d.bg(rgb(0x007da5))))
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
                            Themes | Plugins => unreachable!(),
                        };
                        div()
                            .id(("settings", section as usize))
                            .size_full()
                            .overflow_y_scroll()
                            .p_8()
                            .child(div().flex().justify_center().child(panel))
                            .into_any_element()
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
                        .bg(rgba(0x80808012))
                        .when(narrow, |d| d.w_full().overflow_x_scroll())
                        .when(!narrow, |d| d.flex_col().w(rems(sidebar_width)).overflow_y_scroll());
                    for (section, label) in [
                        (Profile, "Profile"),
                        (Display, "Display"),
                        (Header, "Header"),
                        (Playback, "Playback"),
                        (SettingsSection::Home, "Home"),
                        (Details, "Details"),
                        (Media, "My Media"),
                        (Themes, "Themes"),
                        (Plugins, "Plugins"),
                        (Keys, super::keys::KEYS),
                    ] {
                        nav = nav.child(
                            button(("section", section as usize), label)
                                .flex_shrink_0()
                                .justify_start()
                                .bg(if self.section == section {
                                    rgba(0x88888844)
                                } else {
                                    rgba(0)
                                })
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.section = section;
                                    if section == SettingsSection::Playback {
                                        app.load_audio_devices(cx);
                                    }
                                    cx.notify();
                                })),
                        );
                    }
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
            if let Some(client) = self.client.clone() {
                let requests = self.requests.clone();
                let art = self.art.clone();
                let dir = self.cache_dir.clone();
                let epoch = self.generation.load(std::sync::atomic::Ordering::Relaxed);
                page = page.on_children_prepainted(move |_, _, _| {
                    let mut batch = requests.borrow_mut();
                    let Requests {
                        visible,
                        nearby,
                        pending,
                    } = &mut *batch;
                    for url in visible.drain(..).chain(nearby.drain(..)) {
                        if pending.contains(&url) {
                            continue;
                        }
                        if art
                            .try_send(Artwork {
                                client: client.clone(),
                                url: url.clone(),
                                dir: dir.clone(),
                                epoch,
                            })
                            .is_err()
                        {
                            break;
                        }
                        pending.insert(url);
                    }
                });
            }
            root = root.child(page);
        }
        let bar = self.video.as_ref().filter(|v| v.minimized).map(|v| v.bar(window, cx));
        let root = root
            .children(bar)
            .children(self.target_bar(window, cx).filter(|_| !self.watching()))
            .children(self.photo_view(window, cx))
            .children(self.reader_view(window, cx))
            .children(self.media_overlay(window, cx))
            .children(self.plugins.dialog(cx));
        let root = root.child(self.ring(cx));
        root.children(self.screensaver_view(window))
    }
}

#[cfg(test)]
mod tests {
    use super::{AssetSource, ClientAssets, Placement, SHORTCUTS, placement};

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
