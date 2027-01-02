mod admin;
mod ahead;
#[cfg(target_os = "android")]
mod android;
mod browse;
mod cache;
#[cfg(windows)]
mod display;
mod downloads;
mod egg;
#[cfg(not(mobile))]
mod gamepad;
mod grid;
mod guide;
#[cfg(target_os = "linux")]
mod hdr;
mod holidays;
mod images;
#[cfg(any(target_os = "android", test))]
mod keeper;
mod keys;
mod language;
mod live;
mod look;
mod lyrics;
mod manage;
mod media;
mod media_keys;
mod metadata;
mod news;
mod offline;
mod on_now;
mod orders;
mod phone;
mod photos;
#[cfg(any(test, target_os = "android"))]
mod playback;
mod player;
mod plugins;
mod preview;
mod reader;
mod remote;
mod screensaver;
mod settings;
mod small_pages;
#[cfg(any(mobile, test))]
mod sound;
mod styles;
mod subtitles;
mod syncplay;
#[cfg(windows)]
mod taskbar;
mod theme_page;
#[cfg(not(mobile))]
mod tray;
mod tv;
mod ui;
#[cfg(any(windows, target_os = "linux"))]
mod update;
#[cfg(not(mobile))]
mod window;
#[cfg(any(test, target_os = "android"))]
mod words;

use ahead::{Artwork, NextPart, Requests, THREADS};
#[cfg(target_os = "android")]
use android as mobile;
use browse::{Content, Page};
use gpui_kit::{
    component::{
        Theme, ThemeMode,
        input::{InputEvent, InputState},
    },
    prelude::*,
    *,
};
use jfc_core::{
    api::{Client, FoundServer, Item, Relay, Session, UserData},
    mpv::{AudioDevice, Load, Player, PlayerOptions, SoftwareVideo},
    session::{LastPlayed, PlayOptions},
    store::{Secret, Server, Settings, Store, Ui},
};
use jfc_plugins::Event;
use jfc_text::{decimal, grouped, known, letters, number, percent, plural, t, texts};
use look::{
    Part, Place, Touch, accent, accent_ink, accent_veil, accented, chosen, dim, faint, headed, ink, line, on_accent,
    panel, panel_veil, raise, raise_more, signal, veil,
};
#[cfg(mobile)]
use mobile::{can_download, download_places, has_24_hours, has_browser, is_tv};
use player::Video;
use plugins::Plugins;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use styles::Styles;
#[cfg(windows)]
use taskbar::has_24_hours;

type SavedWindow = jfc_core::store::WindowBounds;

/// How many pages behind this one stay complete, so that going back shows them at once.
const KEPT_PAGES: usize = 8;
const REPORT_WAIT: Duration = Duration::from_secs(5);
const SETTINGS_DELAY: Duration = Duration::from_secs(1);
const RENAME_WAIT: Duration = Duration::from_secs(2);
const BOUNDS_WAIT: Duration = Duration::from_millis(300);
const MIN_WIDTH: f32 = 620.;
const MIN_HEIGHT: f32 = 460.;

/// A page in the history.
struct Visited {
    page: Page,
    offset: usize,
    view: Option<View>,
}

/// What a page shows, and where the user was on it.
#[derive(Default)]
struct View {
    content: Content,
    shelves: Vec<ScrollHandle>,
    scroll: ScrollHandle,
    top_card: ui::TopCard,
    lines: grid::Lines,
    aimed: Point<Pixels>,
    place: tv::Place,
    kept: phone::Kept,
    known: Option<Item>,
    is_complete: bool,
    /// The open section of the settings.
    section: SettingsSection,
    /// What a phone has open there.
    opened: phone::Opened,
    spot: phone::Spot,
}

fn follow_monitor(window: &Window, settings: &Settings) {
    let monitor = Some(settings.playback.fullscreen_monitor.clone());
    window.set_fullscreen_monitor(monitor.filter(|name| !name.is_empty()));
}

fn interface_scale(ui: &Ui, viewport: Size<Pixels>) -> u16 {
    if !ui.auto_scale {
        return ui.scale.clamp(75, 200);
    }
    let fit = (viewport.width / px(1600.)).min(viewport.height / px(720.));
    (fit.clamp(1., 2.) * 10.).round() as u16 * 10
}

fn apply_scale(ui: &Ui, window: &Window, cx: &mut App) {
    let font_size = px(0.16 * f32::from(interface_scale(ui, window.viewport_size())));
    if Theme::global(cx).font_size != font_size {
        Theme::update(cx, |theme| theme.font_size = font_size);
    }
}

fn art_image(bytes: Vec<u8>) -> Option<Arc<Image>> {
    let format = if bytes.starts_with(b"\x89PNG") {
        ImageFormat::Png
    } else if bytes.starts_with(b"\xff\xd8") {
        ImageFormat::Jpeg
    } else if bytes.get(8..12) == Some(b"WEBP") {
        ImageFormat::Webp
    } else {
        return None;
    };
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

#[derive(Clone, Copy, Default, PartialEq)]
enum SettingsSection {
    Profile,
    #[default]
    Playback,
    Downloads,
    Header,
    Details,
    Media,
    Themes,
    Plugins,
    Home,
    Display,
    Keys,
}

/// The theme song or theme video of the title that is open.
struct ThemeMedia {
    id: String,
    player: Player,
    picture: Option<SoftwareVideo>,
    frame: Option<Arc<RenderImage>>,
    #[cfg(mobile)]
    sound: sound::Sound,
    /// Another app plays now. It stays here, so that a refresh of the page does not start it again.
    #[cfg(mobile)]
    is_over: bool,
    _relay: Relay,
}

struct Desktop {
    store: Store,
    styles: Styles,
    plugins: Plugins,
    client: Option<Client>,
    loader: Option<Client>,
    /// The connections of the last search, for the next one.
    finder: Option<Client>,
    searching: Option<ahead::Search>,
    marks: ahead::Marks,
    remote: Option<remote::Remote>,
    live: live::Live,
    news: news::News,
    on_now: on_now::OnNow,
    target: Option<remote::Target>,
    group: Option<syncplay::Group>,
    avatar: Option<String>,
    policy: jfc_core::api::UserPolicy,
    saving_profile: bool,
    selected_items: Vec<Item>,
    media_dialog: Option<media::Dialog>,
    download: Option<media::Download>,
    downloads: offline::Downloads,
    video: Option<Video>,
    photos: Option<photos::Photos>,
    reader: Option<reader::Reader>,
    theme: Option<ThemeMedia>,
    home_sync: Option<Task<()>>,
    home_serial: usize,
    home_edited: bool,
    home: browse::Profile,
    home_saved: browse::Profile,
    settings: Arc<Settings>,
    settings_changed: Option<Instant>,
    address: Entity<InputState>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    search: Entity<InputState>,
    episode_lines: [Entity<InputState>; 2],
    device_name: Entity<InputState>,
    rename: Option<Task<()>>,
    focus: FocusHandle,
    steer: bool,
    /// Where the arrow keys have put the pointer.
    aimed: Point<Pixels>,
    binding: Option<&'static str>,
    notice: String,
    #[cfg(any(windows, target_os = "linux"))]
    update: Option<update::Update>,
    #[cfg(any(windows, target_os = "linux"))]
    downloading: bool,
    #[cfg(any(windows, target_os = "linux"))]
    installer: Option<update::Installer>,
    section: SettingsSection,
    audio_devices: Vec<AudioDevice>,
    page: Page,
    history: Vec<Visited>,
    /// How far the page is scrolled.
    scroll: ScrollHandle,
    top_card: ui::TopCard,
    lines: grid::Lines,
    /// Where the selection goes on a page that the user comes back to.
    aim_at: Option<Point<Pixels>>,
    /// Where the selection was when a video started.
    left_at: Point<Pixels>,
    tv: tv::Tv,
    phone: phone::Frame,
    offset: usize,
    last_played: Arc<LastPlayed>,
    selected_source: Option<String>,
    selected_audio: Option<i32>,
    selected_subtitle: Option<i32>,
    libraries: Vec<(String, String, String)>,
    content: Content,
    loading: bool,
    /// When the button for the trailer came into the row of the open title.
    trailer_came: Option<Instant>,
    /// The server where the app signs in with what it has saved. A TV has its own page for that.
    signing_in: Option<String>,
    /// The address to which the app has sent the name and the password, or the request for a code.
    asked: Option<String>,
    quick_code: Option<String>,
    quick_url: Option<String>,
    quick_browser: bool,
    reset: Option<(Client, String)>,
    found: Vec<FoundServer>,
    finding: Option<Task<()>>,
    request: Option<Task<()>>,
    /// The place of an order is the folder of the account and the page.
    orders: orders::Orders<(Arc<std::path::PathBuf>, Page)>,
    reported: Option<flume::Receiver<()>>,
    scan_task: Option<Task<()>>,
    scanning: bool,
    scan_progress: Option<f32>,
    shelves: Vec<ScrollHandle>,
    cache_dir: Arc<std::path::PathBuf>,
    images: HashMap<String, Option<Arc<Image>>>,
    /// Titles of Home for the small pages of a theme.
    sample: preview::Sample,
    art: flume::Sender<Artwork>,
    queued_art: flume::Receiver<Artwork>,
    requests: std::rc::Rc<std::cell::RefCell<Requests>>,
    next: Option<NextPart>,
    /// How many cards fill the screen, and whether they are wide.
    fits: (usize, bool),
    generation: Arc<std::sync::atomic::AtomicUsize>,
    bounds: Option<(std::time::Instant, WindowBounds)>,
    maximize: bool,
    screensaver: screensaver::Screensaver,
    #[cfg(windows)]
    taskbar: Option<Option<taskbar::Taskbar>>,
    #[cfg(mobile)]
    awake: Option<player::Awake>,
    #[cfg(not(mobile))]
    on_top: bool,
    #[cfg(not(mobile))]
    tray: Option<tray::Tray>,
    #[cfg(not(mobile))]
    hidden: Option<tray::Hidden>,
}

impl Desktop {
    fn new(store: Store, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = store.get();
        apply_scale(&settings.ui, window, cx);
        cx.observe_window_bounds(window, |app, window, cx| {
            apply_scale(&app.store.get().ui, window, cx);
            Self::close_menu(window, cx);
        })
        .detach();
        follow_monitor(window, &settings);
        let active = settings.active().cloned();
        let address = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://jellyfin.example.com")
                .default_value(active.as_ref().map(|s| s.address.clone()).unwrap_or_default())
                .input_action(if phone::is_phone() {
                    TextInputAction::Go
                } else {
                    TextInputAction::Next
                })
        });
        let username = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(active.as_ref().map(|s| s.user_name.clone()).unwrap_or_default())
                .input_action(TextInputAction::Next)
        });
        let password = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .input_action(TextInputAction::Go)
        });
        for (field, next) in [(&address, &username), (&username, &password)] {
            let next = next.clone();
            cx.subscribe_in(field, window, move |app, field, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::PressEnter { .. }) {
                    return;
                }
                if phone::is_phone() && *field == app.address {
                    // The page with the other two comes when the server has answered.
                    app.phone_connect(window, cx);
                } else {
                    next.read(cx).focus_handle(cx).focus(window, cx);
                }
            })
            .detach();
        }
        if !is_tv() {
            // Some keyboards on the screen report no change until a word is closed.
            cx.observe_in(&address, window, |app, field, window, cx| {
                let address = field.read(cx).value();
                if app.asked.as_ref().is_some_and(|asked| asked != address.trim()) {
                    app.leave_server(window, cx);
                }
            })
            .detach();
        }
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(if phone::is_phone() {
                    t!("Movies, shows, music, people")
                } else {
                    t!("Search movies, shows, music")
                })
                .input_action(TextInputAction::Search)
        });
        let episode_lines = std::array::from_fn(|i| {
            let value = settings
                .ui
                .episode_format
                .as_ref()
                .map_or(browse::EPISODE_PRESETS[0].1[i], |lines| &lines[i]);
            let input = cx.new(|cx| InputState::new(window, cx).default_value(value.to_owned()));
            cx.subscribe(&input, |app, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    app.keep_episode_lines(cx);
                }
            })
            .detach();
            input
        });
        let device_name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(jfc_core::api::COMPUTER_NAME.as_str())
                .default_value(settings.device_name.clone())
        });
        cx.subscribe(&device_name, |app, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let name = input.read(cx).value().trim().to_owned();
                app.rename_device(name, cx);
            }
        })
        .detach();
        cx.subscribe_in(&password, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                if this.reset.is_some() {
                    this.redeem_pin(window, cx)
                } else {
                    this.login(None, false, window, cx)
                }
            }
        })
        .detach();
        cx.subscribe(&search, |this, field, event: &InputEvent, cx| {
            let Page::Search(term) = &mut this.page else { return };
            let value = field.read(cx).value().trim().to_owned();
            match event {
                InputEvent::Change => this.search_for(value, cx),
                InputEvent::PressEnter { .. } => {
                    *term = value;
                    this.offset = 0;
                    this.refresh(cx);
                }
                _ => {}
            }
        })
        .detach();
        if cfg!(mobile) || is_tv() {
            // The keyboard on the screen keeps a word open until it is closed, and the field reports no change until
            // then.
            let follow = |app: &mut Self, field: Entity<InputState>, cx: &mut Context<Self>| {
                let value = field.read(cx).value().trim().to_owned();
                app.search_for(value, cx);
            };
            cx.observe(&search, follow).detach();
        }
        let generation = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (art, requests) = flume::unbounded::<Artwork>();
        let (tx, rx) = flume::bounded(12);
        for _ in 0..THREADS {
            let requests = requests.clone();
            let tx = tx.clone();
            std::thread::spawn(move || {
                while let Ok(Artwork { client, url, dir }) = requests.recv() {
                    let image = cache::artwork(&dir, &client, &url);
                    if tx.send((url, image, client)).is_err() {
                        break;
                    }
                }
            });
        }
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(first) = rx.recv_async().await {
                if this
                    .update_in(cx, |app, window, cx| {
                        let mut is_shown = false;
                        for (url, image, client) in std::iter::once(first).chain(rx.drain()) {
                            if !client.is_closed() {
                                is_shown |= app.tv_waits_for(&url, image.as_ref(), window, cx);
                                app.requests.borrow_mut().pending.remove(&url);
                                app.images.insert(url, image);
                            }
                        }
                        if is_shown {
                            cx.notify();
                        }
                        app.load_ahead(cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let mut delay = 100;
            let mut watching = false;
            let mut minute = jiff::Timestamp::now().as_second() / 60;
            loop {
                cx.background_executor().timer(Duration::from_millis(delay)).await;
                if this
                    .update_in(cx, |app, window, cx| {
                        let finished = app
                            .video
                            .as_mut()
                            .is_some_and(|v| !v.tick(app.client.as_ref(), &app.cache_dir, window, cx));
                        Plugins::tick(app, window, cx);
                        app.live_tick(window, cx);
                        app.news_tick(cx);
                        app.follow_watched(cx);
                        app.offline_tick(window, cx);
                        app.remote_events(window, cx);
                        app.target_events(window, cx);
                        app.target_media_keys(window, cx);
                        let current = jiff::Timestamp::now().as_second() / 60;
                        if current != minute {
                            app.follow_guide(minute * 60, window);
                            app.follow_recordings(minute * 60);
                            minute = current;
                            app.follow_programs(window, cx);
                            let shows_time = match app.video.as_ref().filter(|video| !video.minimized) {
                                Some(video) => video.controls_visible,
                                None => {
                                    let is_live = matches!(app.page, Page::Guide(_)) || app.phone_shows_time();
                                    is_tv() || app.content.item.is_some() || is_live
                                }
                            };
                            if shows_time {
                                cx.notify();
                            }
                        }
                        if finished && let Some(mut video) = app.video.take() {
                            if video.sync.is_some() && video.error.is_some() {
                                app.group = None;
                            }
                            app.reported = video.session.map(|session| session.shutdown_in_background(REPORT_WAIT));
                            if video.minimized {
                                cx.notify();
                            } else {
                                app.aimed = app.left_at;
                                app.live.watched(video.item.as_ref().map(|item| item.id.clone()));
                                if is_tv() && matches!(app.page, Page::Guide(_) | Page::LiveTv) {
                                    // The channel can have another place in the list now, and only this looks for it.
                                    app.live_soon();
                                } else {
                                    app.refresh(cx);
                                }
                                if let Page::Details(id) = &app.page {
                                    app.selected_source = video.versions.remove(id);
                                }
                            }
                            if let Some(error) = video.error {
                                app.notice = error;
                            }
                        }
                        app.tv_player_tick(window, cx);
                        app.phone_tick(window, cx);
                        app.sync_events(window, cx);
                        app.remember_window(window);
                        #[cfg(not(mobile))]
                        app.tray_tick(window, cx);
                        app.screensaver_tick(window, cx);
                        app.theme_tick(window, cx);
                        #[cfg(windows)]
                        app.taskbar_tick(window, cx);
                        if app.watching() && !watching {
                            app.focus.focus(window, cx);
                        }
                        watching = app.watching();
                        // Nobody sees the page of a song while the app is not on the screen. The song plays without it.
                        let is_only_heard = cfg!(mobile) && !window.is_visible();
                        let is_still = app
                            .video
                            .as_ref()
                            .is_some_and(|video| video.is_still() || (is_only_heard && video.track.is_some()));
                        delay = if watching && !is_still {
                            if cfg!(windows) { 33 } else { 16 }
                        } else if app.theme.as_ref().is_some_and(|theme| theme.picture.is_some()) {
                            33
                        } else {
                            100
                        };
                        app.settings_tick(window, cx);
                        app.aim(window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.on_release(|app, cx| {
            let mut reports = Vec::from_iter(app.reported.take());
            reports.extend(app.reader.take().and_then(reader::Reader::finish));
            let video = app.video.take();
            if let Some(video) = &video {
                video.hide();
                let session = video.session.clone();
                reports.extend(session.map(|session| session.shutdown_in_background(REPORT_WAIT)));
            }
            let sync = app.home_sync.take();
            let unsent = app.client.clone().zip(app.home.unsent(&app.store.get()));
            let home = cx.background_spawn(async move {
                if let Some(sync) = sync {
                    sync.await;
                }
                if let Some((client, edit)) = unsent {
                    let _ = edit.save(&client);
                }
            });
            let home = home.with_timeout(REPORT_WAIT, cx.background_executor());
            cx.spawn(async move |cx| {
                for reported in reports {
                    let reported = reported.recv_async();
                    let _ = reported.with_timeout(REPORT_WAIT, cx.background_executor()).await;
                }
                let _ = home.await;
                cx.update(|cx| cx.quit());
                drop(video);
            })
            .detach();
        })
        .detach();
        #[cfg(target_os = "linux")]
        if let Some(layer) = hdr::Layer::new(window) {
            cx.set_global(layer);
        }
        let mut app = Self {
            styles: Styles::new(store.clone(), window, cx).expect("Open themes"),
            plugins: Plugins::new(store.dir()),
            store,
            client: None,
            loader: None,
            finder: None,
            searching: None,
            marks: Default::default(),
            remote: None,
            live: Default::default(),
            news: Default::default(),
            on_now: Default::default(),
            target: None,
            group: None,
            avatar: None,
            policy: Default::default(),
            saving_profile: false,
            selected_items: Vec::new(),
            media_dialog: None,
            download: None,
            downloads: Default::default(),
            video: None,
            photos: None,
            reader: None,
            theme: None,
            home_sync: None,
            home_serial: 0,
            home_edited: false,
            home: browse::Profile {
                sections: settings.ui.home_sections.clone(),
                settings: settings.shared(),
                ..Default::default()
            },
            home_saved: Default::default(),
            settings: settings.clone(),
            settings_changed: None,
            address,
            username,
            password,
            search,
            episode_lines,
            device_name,
            rename: None,
            focus: cx.focus_handle(),
            #[cfg(mobile)]
            steer: is_tv(),
            #[cfg(not(mobile))]
            steer: false,
            aimed: Default::default(),
            binding: None,
            notice: String::new(),
            #[cfg(any(windows, target_os = "linux"))]
            update: None,
            #[cfg(any(windows, target_os = "linux"))]
            downloading: false,
            #[cfg(any(windows, target_os = "linux"))]
            installer: None,
            section: SettingsSection::Header,
            audio_devices: Vec::new(),
            page: Page::Home,
            history: vec![],
            scroll: ScrollHandle::new(),
            top_card: Default::default(),
            lines: Default::default(),
            aim_at: None,
            left_at: Default::default(),
            tv: Default::default(),
            phone: Default::default(),
            offset: 0,
            last_played: Default::default(),
            selected_source: None,
            selected_audio: None,
            selected_subtitle: None,
            libraries: Vec::new(),
            content: Content::default(),
            loading: false,
            trailer_came: None,
            signing_in: None,
            asked: None,
            quick_code: None,
            quick_url: None,
            quick_browser: false,
            reset: None,
            found: Vec::new(),
            finding: None,
            request: None,
            orders: Default::default(),
            reported: None,
            scan_task: None,
            scanning: false,
            scan_progress: None,
            shelves: Vec::new(),
            cache_dir: Default::default(),
            images: HashMap::new(),
            sample: Default::default(),
            art,
            queued_art: requests,
            requests: Default::default(),
            next: None,
            fits: Default::default(),
            generation,
            bounds: None,
            maximize: settings.ui.window.is_some_and(|window| window.maximized),
            screensaver: screensaver::Screensaver::new(),
            #[cfg(windows)]
            taskbar: None,
            #[cfg(mobile)]
            awake: None,
            #[cfg(not(mobile))]
            on_top: false,
            #[cfg(not(mobile))]
            tray: None,
            #[cfg(not(mobile))]
            hidden: None,
        };
        #[cfg(not(mobile))]
        {
            let this = cx.weak_entity();
            window.on_window_should_close(cx, move |window, cx| {
                this.update(cx, |app, cx| !app.close_to_tray(window, cx))
                    .unwrap_or(true)
            });
        }
        #[cfg(mobile)]
        {
            mobile::ask_system();
            let this = cx.weak_entity();
            let leave = move |visibility: WindowVisibility, _: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |app, cx| {
                    app.live_leave(!visibility.is_visible(), cx);
                    if visibility.is_visible() {
                        mobile::ask_system();
                        cx.notify();
                    } else if let Some(video) = &app.video
                        && video.showing_video()
                    {
                        video.hide();
                    }
                });
            };
            window.observe_window_visibility(leave).detach();
        }
        let this = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            let key = screensaver::Input::Key(event.keystroke.key.clone());
            let _held_back = screensaver::input(&this, key, window, cx);
            #[cfg(mobile)]
            if !_held_back {
                let _ = this.update(cx, |app, cx| app.press(&event.keystroke.key, true, window, cx));
            }
        })
        .detach();
        #[cfg(not(mobile))]
        {
            let pressed = gamepad::listen();
            cx.spawn_in(window, async move |this, cx| {
                while let Ok((key, is_down)) = pressed.recv_async().await {
                    if !is_down {
                        let _ = cx.update(|window, cx| this.update(cx, |app, cx| app.tv_release(key, window, cx)));
                        continue;
                    }
                    let shown = cx.update(|window, cx| {
                        let input = screensaver::Input::Key(key.to_owned());
                        if window.is_window_active() && !screensaver::input(&this, input, window, cx) {
                            let _ = this.update(cx, |app, cx| app.press(key, false, window, cx));
                        }
                    });
                    if shown.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        #[cfg(any(windows, target_os = "linux"))]
        if update::KEY.is_some_and(|key| !key.is_empty()) {
            let check = cx.background_spawn(async { update::Update::check().ok().flatten() });
            cx.spawn(async move |this, cx| {
                if let Some(update) = check.await {
                    let _ = this.update(cx, |app, cx| {
                        app.update = Some(update);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        // Without it the keys would do nothing before the first click.
        app.focus.focus(window, cx);
        if active.is_some() {
            app.login(active, false, window, cx)
        } else {
            app.find_servers(cx)
        }
        app
    }

    /// Keeps what the two fields say about the lines below the card of an episode.
    fn keep_episode_lines(&mut self, cx: &mut Context<Self>) {
        let lines = self
            .episode_lines
            .each_ref()
            .map(|line| line.read(cx).value().to_string());
        self.store
            .update(|s| s.ui.episode_format = (lines != browse::EPISODE_PRESETS[0].1).then_some(lines));
        cx.notify();
    }

    fn rename_device(&mut self, name: String, cx: &mut Context<Self>) {
        if let Some(client) = &self.client {
            client.set_device_name(&name);
        }
        self.store.update(|s| s.device_name = name);
        // The server shows a new name only after the old connection is gone.
        if self.video.is_none() && self.group.is_none() {
            self.rename = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(RENAME_WAIT).await;
                let _ = this.update(cx, |app, _| app.rename = None);
            }));
        }
    }

    fn forgot_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let address = self.address.read(cx).value().trim().to_owned();
        let user = self.username.read(cx).value().trim().to_owned();
        if address.is_empty() || user.is_empty() {
            self.notice = t!("Enter the server and your username first.").into();
            cx.notify();
            return;
        }
        let settings = self.store.get();
        self.loading = true;
        self.notice.clear();
        cx.notify();
        let task = cx.background_spawn(async move {
            let (client, _) = Client::connect(&address, &settings.device_id)?;
            client.set_device_name(&settings.device_name);
            let answer = client.forgot_password(&user)?;
            jfc_core::api::Result::Ok((client, answer))
        });
        self.request = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.loading = false;
                match result {
                    Ok((client, answer)) if answer.action == "PinCode" => {
                        app.reset = Some((client, answer.pin_file));
                        app.password.update(cx, |input, cx| {
                            input.set_value("", window, cx);
                            input.set_masked(false, window, cx);
                        });
                        if is_tv() {
                            app.tv_follow_reset(window, cx);
                        } else {
                            app.password.read(cx).focus_handle(cx).focus(window, cx);
                        }
                    }
                    Ok(_) => {
                        app.notice =
                            t!("The server refused. Check the username, and that you are on the server's home network.")
                                .into()
                    }
                    Err(e) => app.notice = e.to_string(),
                }
                cx.notify();
            });
        }));
    }

    fn redeem_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pin = self.password.read(cx).value().trim().to_owned();
        let Some((client, _)) = self.reset.clone().filter(|_| !self.loading && !pin.is_empty()) else {
            return;
        };
        self.loading = true;
        self.notice.clear();
        cx.notify();
        let task = cx.background_spawn(async move { client.redeem_password_pin(&pin).map(|_| pin) });
        self.request = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.loading = false;
                match result {
                    Ok(pin) => {
                        app.reset = None;
                        app.password.update(cx, |input, cx| {
                            input.set_value(pin, window, cx);
                            input.set_masked(true, window, cx);
                        });
                        app.notice = t(PIN_TAKEN).into();
                        if is_tv() {
                            app.tv_follow_reset(window, cx);
                        }
                    }
                    Err(jfc_core::api::Error::NotFound) => app.notice = t!("The PIN is wrong or has expired.").into(),
                    Err(e) => app.notice = e.to_string(),
                }
                cx.notify();
            });
        }));
    }

    fn find_servers(&mut self, cx: &mut Context<Self>) {
        self.finding = Some(cx.spawn(async move |this, cx| {
            loop {
                let answers = cx
                    .background_spawn(async {
                        jfc_core::api::find_servers("255.255.255.255:7359", Duration::from_secs(2)).unwrap_or_default()
                    })
                    .await;
                let searching = this.update(cx, |app, cx| {
                    for server in answers {
                        match app.found.iter_mut().find(|known| known.id == server.id) {
                            Some(known) => *known = server,
                            None => app.found.push(server),
                        }
                    }
                    cx.notify();
                    app.client.is_none()
                });
                if !searching.unwrap_or(false) {
                    return;
                }
                cx.background_executor().timer(Duration::from_secs(10)).await;
            }
        }));
    }

    fn login(&mut self, saved: Option<Server>, quick: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let address = self.address.read(cx).value().trim().to_owned();
        let user = self.username.read(cx).value().to_string();
        let password = self.password.read(cx).value().to_string();
        let is_typed = saved.is_none() && !quick;
        if saved.is_none() {
            self.asked = Some(address.clone());
        }
        self.signing_in = saved.as_ref().map(|server| server.name.clone()).filter(|_| !is_tv());
        let account = saved.clone().filter(|_| phone::is_phone());
        let settings = self.store.get();
        self.loading = true;
        self.notice.clear();
        cx.notify();
        let (codes, receiver) = flume::bounded(1);
        self.quick_code = quick.then(String::new);
        self.quick_url = None;
        let (store, closing) = (self.store.clone(), self.downloads.closing.take());
        let task = cx.background_spawn(async move {
            if let Some(server) = saved {
                let client = Client::new(&server.address, &settings.device_id)?;
                client.set_device_name(&settings.device_name);
                let session = Session {
                    user_id: server.user_id.clone(),
                    user_name: server.user_name.clone(),
                    token: server.token.0.clone(),
                };
                let answer = client.restore(session.clone());
                let offline = offline::open(&store, &server, closing, offline::Moves::Later, &|_, _| {});
                let user = match (answer, offline.store()) {
                    (Err(error), Some(here)) if here.has_lost(&client, &error) => {
                        client.set_session(Some(session));
                        client.set_away(true);
                        here.account().user
                    }
                    (answer, _) => answer?,
                };
                return jfc_core::api::Result::Ok((client, server, user, offline));
            }
            let (client, info) = Client::connect(&address, &settings.device_id)?;
            client.set_device_name(&settings.device_name);
            let user = if quick {
                use jfc_core::api::Error;
                if !client.quick_connect_enabled()? {
                    return Err(Error::Refused(t!("Quick Connect is disabled on this server").into()));
                }
                let pending = client.quick_connect_start()?;
                if pending.secret.is_empty() || pending.code.is_empty() {
                    return Err(Error::Unreadable(t!("Missing Quick Connect code").into()));
                }
                let _ = codes.send((client.quick_connect_url(&pending.code), pending.code));
                let start = std::time::Instant::now();
                loop {
                    std::thread::sleep(Duration::from_secs(3));
                    if codes.is_disconnected() || start.elapsed() >= Duration::from_secs(300) {
                        return Err(Error::Refused(t!("Quick Connect expired").into()));
                    }
                    match client.quick_connect_poll(&pending.secret) {
                        Ok(answer) if answer.authenticated && !codes.is_disconnected() => {
                            break client.quick_connect_login(&pending.secret)?;
                        }
                        // Android takes the network away while the user is in the browser.
                        Ok(_) | Err(Error::Unreachable { .. }) => {}
                        Err(e) => return Err(e),
                    }
                }
            } else if codes.is_disconnected() {
                // The user does not wait for this server any more, so it does not get the password.
                return Err(jfc_core::api::Error::Refused(String::new()));
            } else {
                client.login(&user, &password)?
            };
            let session = client.session().unwrap();
            let server = Server {
                id: info.id,
                name: info.server_name,
                address: client.base_url().to_string(),
                user_id: user.id.clone(),
                user_name: user.name.clone(),
                token: Secret(session.token.clone()),
            };
            let offline = offline::open(&store, &server, closing, offline::Moves::Later, &|_, _| {});
            Ok((client, server, user, offline))
        });
        self.request = Some(cx.spawn_in(window, async move |this, cx| {
            if let Ok((url, code)) = receiver.recv_async().await {
                let _ = this.update(cx, |app, cx| {
                    if app.quick_browser {
                        app.open_link(&url, cx);
                    }
                    app.quick_url = Some(url);
                    app.quick_code = Some(code);
                    cx.notify();
                });
            }
            let result = task.await;
            drop(receiver);
            let _ = this.update_in(cx, |app, window, cx| {
                app.quick_code = None;
                app.signing_in = None;
                app.loading = false;
                match result {
                    Ok((client, server, user, offline)) => {
                        app.password.update(cx, |input, cx| input.set_value("", window, cx));
                        app.avatar = client.user_image_url(&user);
                        app.policy = user.policy;
                        app.open_downloads(&client, offline, client.is_away());
                        app.saving_profile = false;
                        app.cache_dir = Arc::new(cache::directory(
                            app.store.dir(),
                            &server.id,
                            &server.user_id,
                            client.base_url().as_str(),
                        ));
                        app.free_pictures(cx);
                        app.images.clear();
                        app.libraries.clear();
                        app.last_played = Default::default();
                        app.store.update(|s| {
                            s.servers.retain(|v| v.id != server.id);
                            s.active_server = Some(server.id.clone());
                            s.servers.push(server);
                        });
                        app.plugins.session(Some(&client));
                        app.remote = None;
                        app.live.sign_in();
                        app.news = Default::default();
                        app.sample = Default::default();
                        app.phone.leave_playlist();
                        app.client = Some(client);
                        app.go(Page::Home, cx);
                        app.begin_downloads(cx);
                    }
                    Err(jfc_core::api::Error::Unauthorized) if is_typed => {
                        app.notice = t!("The name or the password is wrong.").into();
                        app.find_servers(cx);
                    }
                    Err(e) => {
                        if let Some(account) = account.filter(|_| e == jfc_core::api::Error::Unauthorized) {
                            app.phone_asks_again(account, window, cx);
                        }
                        app.notice = e.to_string();
                        app.find_servers(cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    /// The user goes to another server. The password was typed for the one before, and what still runs is for that one.
    fn leave_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.asked = None;
        self.tv_stop_sign_in(cx);
        self.password.update(cx, |input, cx| input.set_value("", window, cx));
        self.notice.clear();
    }

    /// Stops signing in or asking for a new password, if the app is doing that.
    fn stop_sign_in(&mut self, cx: &mut Context<Self>) -> bool {
        let is_waiting = self.client.is_none() && self.loading;
        if is_tv() || !can_stop(is_waiting, self.quick_code.is_some(), self.reset.is_some()) {
            return false;
        }
        self.signing_in = None;
        self.request = None;
        self.loading = false;
        self.find_servers(cx);
        cx.notify();
        true
    }

    /// Searches when the user has stopped typing for a moment.
    fn search_for(&mut self, value: String, cx: &mut Context<Self>) {
        let Page::Search(term) = &mut self.page else { return };
        if *term == value {
            return;
        }
        *term = value;
        self.searching = None;
        self.offset = 0;
        if term.is_empty() {
            self.reload(cx);
            return;
        }
        self.request = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(180)).await;
            let _ = this.update(cx, |app, cx| app.refresh(cx));
        }));
    }

    fn remember_window(&mut self, window: &Window) {
        #[cfg(not(mobile))]
        if self.hidden.is_some() {
            return;
        }
        let bounds = window.window_bounds();
        if window.is_fullscreen() || self.bounds.is_none_or(|(_, last)| last != bounds) {
            self.bounds = Some((std::time::Instant::now(), bounds));
            return;
        }
        if self.bounds.is_none_or(|(at, _)| at.elapsed() < BOUNDS_WAIT) {
            return;
        }
        // X11 ignores the maximized state of a window that is not on the screen yet.
        if std::mem::take(&mut self.maximize) && !window.is_maximized() {
            window.zoom_window();
            self.bounds = None;
            return;
        }
        #[cfg(not(mobile))]
        if self.on_top != self.store.get().ui.always_on_top {
            self.on_top = !self.on_top;
            window::stay_on_top(window, self.on_top);
        }
        let old = self.store.get().ui.window;
        let new = saved_window(bounds, old);
        if new != old {
            self.store.update(|s| s.ui.window = new);
        }
    }

    /// Shows a library the way the user has left it.
    fn with_view(&self, mut page: Page) -> Page {
        if let Page::Library(id, _, options) = &mut page {
            let settings = self.store.get();
            let views = settings.ui.library_views.get(self.library_profile());
            let view = views.and_then(|libraries| libraries.get(id)?.get(options.view_name()));
            options.show(&view.cloned().unwrap_or_default());
        }
        page
    }

    fn change_view(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut browse::LibraryOptions)) {
        let account = self.library_profile().to_owned();
        let Page::Library(id, _, options) = &mut self.page else {
            return;
        };
        let form = (options.list, options.covers);
        self.store.update(|s| {
            let libraries = s.ui.library_views.entry(account).or_default();
            let tabs = libraries.entry(id.clone()).or_default();
            options.change(tabs.entry(options.view_name().into()).or_default(), change);
        });
        if (options.list, options.covers) != form {
            cx.notify();
            return;
        }
        self.offset = 0;
        self.reload(cx);
    }

    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.phone_asks_before(&page, cx) {
            return;
        }
        self.close_photos(cx);
        self.close_reader(cx);
        self.tv.close();
        if is_tv() && page == Page::SyncPlay {
            return self.tv_show_groups(cx);
        }
        let page = match page {
            Page::Library(_, _, options) if options.kind == "livetv" => live_page(),
            page => self.with_view(page),
        };
        // The guide has the time in its page, and it is the same one at another time.
        let is_guide = matches!((&self.page, &page), (Page::Guide(_), Page::Guide(_)));
        if self.phone_goes_to_place(&page, cx) {
            return;
        }
        self.keep_sample();
        self.phone_closes_user(cx);
        if page == Page::Home {
            self.history.clear()
        } else if self.page != page && !is_guide {
            let view = self.take_view();
            self.history.push(Visited {
                page: self.page.clone(),
                offset: self.offset,
                view,
            });
            if let Some(old) = self.history.len().checked_sub(KEPT_PAGES + 1) {
                self.history[old].view = None;
            }
        }
        self.page = page;
        self.offset = 0;
        self.reload(cx);
        self.show_word(cx);
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self.close_photos(cx);
        self.close_reader(cx);
        self.tv.close();
        if self.history.is_empty() && self.phone_leaves_place(cx) {
            return;
        }
        let last = self.history.pop().unwrap_or(Visited {
            page: Page::Home,
            offset: 0,
            view: None,
        });
        self.page = self.with_view(last.page.clone());
        let is_same = self.page == last.page;
        let view = last.view.filter(|_| is_same);
        // A list whose titles are gone starts at the top.
        let has_place = is_same && (view.is_some() || !self.is_grid());
        self.offset = if has_place { last.offset } else { 0 };
        self.load(view, cx);
        self.show_word(cx);
    }

    /// Puts the word of the search that was just opened into the field, which can have a newer one.
    fn show_word(&self, cx: &mut Context<Self>) {
        let Page::Search(term) = &self.page else { return };
        if self.search.read(cx).value().trim() == term {
            return;
        }
        let (field, term, id) = (self.search.clone(), term.clone(), cx.entity_id());
        cx.defer(move |cx| {
            cx.with_window(id, |window, cx| {
                field.update(cx, |field, cx| field.set_value(term, window, cx));
            });
        });
    }

    /// Takes the page away, to show it again later. One that still loads has to be a page for a TV with something to
    /// select on it.
    fn take_view(&mut self) -> Option<View> {
        let is_list = matches!(
            self.page,
            Page::Home
                | Page::Libraries
                | Page::Favorites
                | Page::Playlists
                | Page::Library(..)
                | Page::Details(_)
                | Page::Extras(..)
                | Page::Search(_)
        );
        // On a phone it is a place that the user leaves and comes back to.
        let is_live = matches!(
            self.page,
            Page::LiveTv | Page::Guide(_) | Page::Recordings | Page::Timers(_)
        );
        let is_live = phone::is_phone() && is_live;
        let is_list = is_list || is_live || self.tv_form().is_some();
        // They are not in the content.
        let is_settings = matches!(
            self.page,
            Page::Settings | Page::Themes | Page::Plugins | Page::Downloads(_) | Page::Account
        );
        // On a phone what is there stays while the server is asked again.
        let is_server = matches!(self.page, Page::Admin(_) | Page::Editor(..) | Page::Metadata(_));
        let is_server = phone::is_phone() && is_server && !self.content.server_data.is_null();
        let is_empty = self.content.rows.is_empty() && self.content.item.is_none();
        // The results of a search come one kind after the other.
        let is_loading = self.loading && !matches!(self.page, Page::Search(_));
        // The rows at the end of a title take a slow server long, and the user goes on from the first ones.
        let has_rows = matches!(self.page, Page::Details(_)) && !self.content.rows.is_empty();
        let is_ready = (!is_empty && (!is_loading || has_rows)) || self.tv_is_usable();
        (is_settings || is_server || (is_list && is_ready)).then(|| {
            self.tv_come_back();
            View {
                content: std::mem::take(&mut self.content),
                shelves: std::mem::take(&mut self.shelves),
                scroll: std::mem::take(&mut self.scroll),
                top_card: std::mem::take(&mut self.top_card),
                lines: std::mem::take(&mut self.lines),
                aimed: self.aimed,
                place: std::mem::take(&mut self.tv.place),
                kept: std::mem::take(&mut self.phone.kept),
                known: self.tv.known.take(),
                is_complete: self.tv.is_complete,
                section: self.section,
                opened: std::mem::take(&mut self.phone.opened),
                spot: std::mem::take(&mut self.phone.spot),
            }
        })
    }

    /// Asks the server for the page again and shows what is there until the answer comes.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let view = self.take_view();
        self.load(view, cx);
    }

    /// Loads the page again after an order. The app can ask about the next one by now, and that stays.
    fn refresh_behind(&mut self, cx: &mut Context<Self>) {
        let dialog = self.media_dialog.take();
        self.refresh(cx);
        self.media_dialog = dialog;
    }

    fn open(&mut self, id: String, cx: &mut Context<Self>) {
        self.go(Page::Details(id), cx)
    }

    /// Opens what another device shows. It takes the place of the title before if that one has not come yet.
    fn open_shown(&mut self, id: String, cx: &mut Context<Self>) {
        let is_empty = matches!(self.page, Page::Details(_)) && self.content.item.is_none();
        let before = self.history.len();
        self.open(id, cx);
        if is_empty && self.history.len() > before {
            self.history.pop();
        }
    }

    /// Sends an order to the server, also while the page still loads or another order is on its way.
    fn server_action(
        &mut self,
        cx: &mut Context<Self>,
        run: impl FnOnce(Client) -> jfc_core::api::Result<()> + Send + 'static,
    ) {
        let Some(client) = self.client.clone() else { return };
        self.loading = true;
        self.notice.clear();
        cx.notify();
        let (profile, page) = (self.cache_dir.clone(), self.page.clone());
        let place = (profile.clone(), page.clone());
        let answer = self.orders.send(place, move || run(client));
        cx.spawn(async move |this, cx| {
            if let Ok(result) = answer.recv_async().await {
                let _ = this.update(cx, |app, cx| {
                    if app.client.is_none() || !Arc::ptr_eq(&profile, &app.cache_dir) {
                        return;
                    }
                    let is_guide = matches!((&app.page, &page), (Page::Guide(_), Page::Guide(_)));
                    let is_here = app.page == page || is_guide;
                    if is_here {
                        app.loading = !app.tv.is_complete && !app.tv.has_failed;
                    }
                    let done = app.phone_done(is_here && result.is_ok());
                    match result {
                        Ok(()) if !is_here => {}
                        Ok(()) if matches!(app.page, Page::Editor(jfc_core::api::AdminEditor::Backup(_), _)) => {
                            app.history.pop();
                            app.page = Page::Admin("Backups");
                            app.content = Content::default();
                            // The server needs a minute, so the page does not ask by itself.
                            app.tv.has_failed = true;
                            cx.notify();
                            app.tell(t!("Restore requested. The server will restart."));
                        }
                        Ok(()) if app.page == Page::Admin("Overview") && done.is_none() => {
                            app.tell(t!("Server power request accepted"));
                            cx.notify();
                        }
                        // Something was changed after the order was sent.
                        Ok(()) if app.phone_form_is_changed(cx) => app.refresh(cx),
                        Ok(()) if matches!(app.page, Page::Editor(..) | Page::Metadata(_)) => app.back(cx),
                        Ok(()) => {
                            app.phone_leaves_user(cx);
                            app.refresh(cx);
                        }
                        Err(e) => {
                            if is_here {
                                app.phone_sends_form(false, cx);
                            }
                            app.notice = e.to_string();
                            cx.notify();
                        }
                    }
                    if let Some(done) = done {
                        app.tell(done);
                    }
                });
            }
        })
        .detach();
    }

    /// gpui keeps the decoded form of every picture until it is told to drop it. `images` has the small compressed one.
    fn free_pictures(&self, cx: &mut Context<Self>) {
        let avatar = self.avatar.as_ref();
        for (_, image) in self.images.iter().filter(|(url, _)| Some(*url) != avatar) {
            if let Some(image) = image.clone() {
                image.release_asset(cx);
            }
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.load(None, cx);
    }

    fn load(&mut self, mut view: Option<View>, cx: &mut Context<Self>) {
        self.phone_end_choice();
        self.media_dialog = None;
        if self.client.is_none() {
            self.download = None;
            self.close_photos(cx);
            self.close_reader(cx);
        }
        self.selected_source = None;
        self.selected_audio = None;
        self.selected_subtitle = None;
        (self.request, self.searching) = (None, None);
        if !matches!(self.page, Page::Details(_)) {
            self.stop_theme(cx);
        }
        self.scan_task = None;
        self.scanning = false;
        self.scan_progress = None;
        self.generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.free_pictures(cx);
        self.tv_free_small(cx);
        if self.client.is_none()
            || self.images.len() > 300
            || self
                .images
                .values()
                .flatten()
                .map(|image| image.bytes.len())
                .sum::<usize>()
                > 64 * 1024 * 1024
        {
            // "Next" shows the ones that were loaded for it at once.
            let next = self.next.iter().filter(|_| self.client.is_some());
            let ahead: Vec<_> = next.flat_map(|next| &next.pictures).collect();
            // The user can come back to the titles that are on the screen.
            let near = self.tv.decoded.iter().filter(|_| self.client.is_some());
            let near: Vec<&str> = near.map(|url| &**url).collect();
            let is_kept = |url: &String| ahead.contains(&url) || near.contains(&url.as_str());
            self.images.retain(|url, image| image.is_some() && is_kept(url));
        } else {
            self.images.retain(|url, image| image.is_some() && url.contains("tag="));
        }
        self.stop_loading();
        self.next = None;
        self.marks = Default::default();
        self.fits = Default::default();
        let has_content = |view: &View| view.content.item.is_some() || !view.content.rows.is_empty();
        let is_shown = view.as_ref().is_some_and(has_content);
        self.aim_at = view.as_ref().map(|view| view.aimed).filter(|_| self.steer);
        self.section = view.as_ref().map_or(self.section, |view| view.section);
        let opened = view.as_mut().map(|view| std::mem::take(&mut view.opened));
        self.phone_start_settings(opened);
        self.tv.load();
        View {
            content: self.content,
            shelves: self.shelves,
            scroll: self.scroll,
            top_card: self.top_card,
            lines: self.lines,
            place: self.tv.place,
            kept: self.phone.kept,
            known: self.tv.known,
            is_complete: self.tv.is_complete,
            spot: self.phone.spot,
            ..
        } = view.unwrap_or_default();
        self.tv_start_page(is_shown);
        let is_old = self.tv_has_old_results();
        self.tv.is_complete &= !is_old;
        let is_known = is_shown && !is_old;
        // The user has left the page before all of its rows were here.
        let has_rows = matches!(self.page, Page::Details(_) | Page::Library(..) | Page::Favorites) && !self.is_grid();
        let goes_on = is_known && !self.tv.is_complete && has_rows;
        // The app asks for the marks that are missing, and not for all of them at once.
        let is_light = !is_known || !self.tv.is_complete || self.content.unmarked().next().is_some();
        self.await_marks();
        self.notice.clear();
        self.loading = false;
        cx.notify();
        self.page = self.with_view(self.page.clone());
        let page = self.page.clone();
        self.plugins.engine.post(Event::Navigate {
            route: page.route().into(),
            item_id: match &page {
                Page::Details(id) => Some(id.clone()),
                _ => None,
            },
        });
        let Some(client) = self.client.clone() else { return };
        if let Page::Custom(route) = &page {
            self.plugins.render_page(route);
            return;
        }
        if matches!(page, Page::Downloads(_)) || self.phone_shows_downloads() {
            self.look_at_downloads();
            return;
        }
        let is_catalog = matches!(page, Page::Themes | Page::Plugins);
        // On a TV the three are one page.
        if page == Page::Settings || (is_tv() && is_catalog) {
            self.sync_home(None, cx);
        }
        if is_catalog
            || page == Page::Account
            || (page == Page::Settings && !self.libraries.is_empty())
            || matches!(&page, Page::Search(term) if term.is_empty() && !self.phone_suggests(is_known))
        {
            return;
        }
        let client = self.start_page(&client);
        let (offset, is_grid) = (self.tv_start().unwrap_or(self.offset), self.is_grid());
        let seen = self.seen();
        if let Some(item) = self.content.item.clone() {
            self.opened(&item, cx);
        }
        let dir = self.cache_dir.clone();
        let settings = self.store.get();
        let limits = browse::next_up_limits(&settings.ui);
        let reported = self.reported.clone();
        let serial = self.home_sync.is_none().then_some(self.home_serial);
        let asked = Instant::now();
        let offline = self.away_store();
        let downloads = self.downloads.store.as_ref().map(|store| store.watch());
        self.live.load();
        if !self.live.has_connected() {
            self.news.forget();
        }
        self.loading = !is_shown;
        let is_home = page == Page::Home;
        let (tx, rx) = flume::unbounded();
        std::thread::spawn(move || {
            let snapshot = if is_known || offline.is_some() {
                None
            } else {
                cache::page(&dir, &page, offset)
            };
            let cached = is_known || snapshot.is_some();
            if let Some(content) = snapshot
                && tx.send((Ok(content), false, false)).is_err()
            {
                return;
            }
            if let Some(reported) = reported {
                let _ = reported.recv_timeout(REPORT_WAIT);
            }
            let here = offline.and_then(|offline| offline::page(&offline, &page, &settings.ui.home_sections));
            if let Some(content) = here {
                let _ = tx.send((Ok(content), true, false));
                return;
            }
            let mut result = page.load_as(&client, offset, &settings.ui, is_light, |content| {
                if !cached || goes_on {
                    tx.send((Ok(content.without_gaps()), false, false)).is_ok()
                } else if content.has_gaps {
                    // Every row of Home takes the place of its old one when it is here.
                    tx.send((Ok(content.clone()), false, false)).is_ok()
                } else {
                    !tx.is_disconnected()
                }
            });
            if tx.is_disconnected() {
                return;
            }
            // A part from the middle of a list without pages is only there to refresh it.
            if let Ok(content) = &result
                && (offset == 0 || !is_grid)
                // `save_marked` does it when the marks are here.
                && !(browse::marks_come_later(&page, None) && content.unmarked().next().is_some())
            {
                cache::save_page(&dir, &page, offset, content);
            }
            if let (Some(seen), Ok(content)) = (seen, &mut result) {
                seen.load(&client, &page, &settings.ui, offset, content, || !tx.is_disconnected());
            }
            let store = downloads.and_then(|downloads| downloads.store());
            let has_lost = |error| store.is_some_and(|store| store.has_lost(&client, error));
            let is_lost = result.as_ref().err().is_some_and(has_lost);
            let _ = tx.send((result, true, is_lost));
        });
        self.request = Some(cx.spawn(async move |this, cx| {
            while let Ok((result, done, is_lost)) = rx.recv_async().await {
                if is_home {
                    live::rests(&this, cx).await;
                    // The open menu belongs to a card, and a new row would move that. The next answer has this row too.
                    let has_menu = |_: &mut Self, cx: &mut Context<Self>| {
                        cx.with_window(cx.entity_id(), |window, _| live::has_menu(window))
                    };
                    let mut is_open = false;
                    while this.update(cx, has_menu).ok().flatten().unwrap_or(false) {
                        is_open = true;
                        if !done {
                            break;
                        }
                        cx.background_executor().timer(Duration::from_millis(200)).await;
                    }
                    if is_open && !done {
                        continue;
                    }
                }
                if this
                    .update(cx, |app, cx| {
                        app.loading = !done && !cache::keeps(&app.page) && !is_shown;
                        if let Some(search) = &mut app.searching {
                            search.is_done = done;
                        }
                        match result {
                            Ok(content) if goes_on && !done && !content.has_rows_of(&app.content) => return,
                            Ok(mut content) => {
                                if content.has_gaps {
                                    content.keep_lost(&app.content);
                                } else if done && !app.tv_has_old_results() {
                                    app.keep_lost(&mut content, true);
                                }
                                if browse::marks_come_later(&app.page, content.item.as_ref()) {
                                    // Until then the titles keep the ones from the disk.
                                    let ids = content.unmarked().map(|item| item.id.clone());
                                    app.marks.left.extend(ids);
                                }
                                content.take_marks(&app.content);
                                app.phone_fill_title(&mut content);
                                if !app.tv_has_old_results() {
                                    app.keep_shelves(&content);
                                }
                                app.take(content, serial, (offset, asked), done, cx);
                                app.await_marks();
                                // The profile had other limits than this computer.
                                if done
                                    && app.page == Page::Home
                                    && browse::next_up_limits(&app.store.get().ui) != limits
                                {
                                    app.refresh(cx);
                                    return;
                                }
                                if done && app.page == Page::Admin("Libraries") {
                                    app.library_scan(false, cx);
                                }
                            }
                            Err(_) if is_lost && app.goes_on_here(cx) => return,
                            Err(e) => {
                                app.tv.has_failed = true;
                                if app.tv_has_old_results() {
                                    app.content.rows.clear();
                                }
                                if !app.content.rows.is_empty() {
                                    // Only the rest is missing.
                                    app.live.fail(Instant::now());
                                    app.await_marks();
                                }
                                app.notice = if app.tv_lacks_results() {
                                    t!("Some results are missing. %{error}", error = e)
                                } else {
                                    e.to_string()
                                };
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    /// Shows an answer of the server. `from` says where it starts in a long list, and when the server was asked for it.
    fn take(
        &mut self,
        mut content: Content,
        serial: Option<usize>,
        from: (usize, Instant),
        is_complete: bool,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.page, Page::Guide(_)) {
            // The program whose details are open.
            content.item = self.content.item.clone();
        }
        if matches!(self.page, Page::Timers(_)) {
            // The recording that the desktop asks about.
            let asked = self.content.item.clone();
            content.item = asked.filter(|asked| content.programs.iter().any(|timer| timer.id == asked.id));
        }
        self.live.keep_edited(&mut content, &self.content, from.1);
        // What leads here is a command with nothing but the id.
        if (is_tv() || self.is_on_phone())
            && matches!(self.page, Page::Details(_))
            && let Some(item) = content.item.take_if(|item| has_other_place(&item.kind, is_tv()))
        {
            self.back(cx);
            // A film can have started since the command came.
            if !self.watching() {
                self.open_in_place(item, cx);
            }
            return;
        }
        if serial == Some(self.home_serial)
            && let Some(sections) = &content.sections
        {
            let mut profile = self.home.clone();
            profile.update(browse::Profile {
                sections: sections.clone(),
                settings: content.settings.clone(),
                ..self.home.clone()
            });
            self.keep_home(profile);
            self.share_missing(&content, cx);
        }
        if matches!(self.page, Page::Home | Page::Libraries | Page::Settings)
            && let Some((_, views)) = content.rows.first()
        {
            self.libraries = views
                .iter()
                .map(|v| {
                    let kind = v.collection_type.clone().unwrap_or_default();
                    (v.id.clone(), v.name.clone(), kind)
                })
                .collect();
        }
        if self.content.item.is_none()
            && let Some(item) = &content.item
        {
            self.opened(item, cx);
        }
        // A list does not know the trailers.
        let has_trailer = |item: Option<&Item>| item.map(Self::has_trailer);
        if has_trailer(self.tv_opened()) == Some(false) && has_trailer(content.item.as_ref()) == Some(true) {
            self.trailer_came = Some(Instant::now());
        }
        let next = self.tv_next().map(|next| next.id.clone());
        let mut content = self.tv_take(content, from, is_complete);
        if !self.content.keeps_places(&content) {
            let id = cx.entity_id();
            cx.with_window(id, Self::close_menu);
        }
        let known = std::mem::take(&mut content.news);
        let old = std::mem::replace(&mut self.content, content);
        self.phone_new_form(old, cx);
        self.news_rows(known);
        self.show_next(next);
        self.requests.borrow_mut().done.clear();
        self.tv_load_season(cx);
        self.tv_search_first(cx);
        self.phone_load_season(is_complete, cx);
        if self.selected_source.is_none()
            && let Some(item) = &self.content.item
        {
            self.selected_source = self.version_here(&item.id).or_else(|| self.last_played.version(item));
        }
        if (is_tv() || phone::is_phone()) && self.page == Page::Admin("Overview") {
            self.library_scan(false, cx);
        }
    }

    /// Opens a title that has no page of its own over the page from before, in the viewer, a list or a sheet. A library
    /// opens as one.
    fn open_in_place(&mut self, item: Item, cx: &mut Context<Self>) {
        match item.kind.as_str() {
            "Photo" => {
                let (app, id) = (cx.entity(), cx.entity_id());
                cx.defer(move |cx| {
                    cx.with_window(id, |window, cx| {
                        app.update(cx, |app, cx| {
                            let id = item.id.clone();
                            app.open_photos(vec![item], &id, true, window, cx);
                        });
                    });
                });
            }
            "Program" | "TvChannel" if is_tv() => self.tv_open_found(item, cx),
            "Program" => self.phone_open_program(item, cx),
            "TvChannel" => self.phone_open_day(item, cx),
            _ => {
                let options = browse::LibraryOptions {
                    kind: item.collection_type.clone().unwrap_or_default(),
                    ..Default::default()
                };
                self.go(Page::Library(item.id.clone(), item.name.clone(), options), cx);
            }
        }
    }

    /// When another episode comes next than `before`, the row on the page of a show has to have it in view.
    fn show_next(&self, before: Option<String>) {
        let next = self.tv_next().map(|next| &next.id);
        let mut rows = self.content.rows.iter().zip(&self.shelves);
        if let Some(((_, episodes), shelf)) = rows.find(|((name, _), _)| name == "Episodes")
            && let Some(place) = next_place(before.as_ref(), next, episodes)
        {
            shelf.scroll_to_item(place);
        }
    }

    fn opened(&mut self, item: &Item, cx: &mut Context<Self>) {
        self.plugins.engine.post(Event::ItemView {
            item: (*item.raw).clone(),
        });
        self.play_theme(item, cx);
    }

    fn keep_home(&mut self, mut profile: browse::Profile) {
        let before = self.store.get();
        let mut settings = Settings::clone(&before);
        profile.apply(self.home.unsent(&before), &mut settings);
        if settings != *before {
            if settings.ui.theme_colors != before.ui.theme_colors {
                self.styles.pickers.clear();
            }
            self.store.update(|s| *s = settings);
        }
        if !profile.libraries.is_empty() {
            let shown = profile.libraries.iter().filter(|library| library.my_media);
            self.libraries = shown.map(|v| (v.id.clone(), v.name.clone(), v.kind.clone())).collect();
        }
        self.home = profile;
    }

    fn share_missing(&mut self, content: &Content, cx: &mut Context<Self>) {
        let Some(stored) = &content.app_preferences else {
            return;
        };
        let mut local = self.store.get().shared();
        for name in ["pinned_libraries", "library_views"] {
            if let Some(accounts) = local.get_mut(name).and_then(|accounts| accounts.as_object_mut()) {
                accounts.retain(|account, _| account == self.library_profile());
            }
        }
        if !browse::missing(|name| stored.get(name)?.as_deref(), &local).is_empty() {
            self.sync_home(Some(browse::ProfileEdit::Missing(local)), cx);
        }
    }

    fn settings_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.store.get();
        #[cfg(target_os = "android")]
        if mobile::is_configured() {
            self.follow_language(window, cx);
        }
        if !Arc::ptr_eq(&settings, &self.settings) {
            self.follow_language(window, cx);
            follow_monitor(window, &settings);
            if let Some(store) = &self.downloads.store {
                store.set_limit(settings.playback.download_limit);
            }
            let lines = settings.ui.episode_format.clone();
            let lines = lines.unwrap_or(browse::EPISODE_PRESETS[0].1.map(str::to_owned));
            for (input, line) in self.episode_lines.iter().zip(lines) {
                if input.read(cx).value() != line {
                    input.update(cx, |input, cx| input.set_value(line, window, cx));
                }
            }
            self.settings = settings;
            self.settings_changed = Some(Instant::now());
        } else if self.settings_changed.is_some_and(|at| at.elapsed() >= SETTINGS_DELAY) && !self.is_away() {
            self.settings_changed = None;
            self.send_settings(cx);
        }
    }

    fn send_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.home.unsent(&self.store.get()) {
            self.sync_home(Some(edit), cx);
        }
    }

    fn sync_home(&mut self, edit: Option<browse::ProfileEdit>, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let previous = self.home_sync.take();
        if previous.is_none() {
            self.home_saved = self.home.clone();
        }
        if let Some(edit) = edit.clone() {
            self.home_edited |= !matches!(
                edit,
                browse::ProfileEdit::Settings(..) | browse::ProfileEdit::Missing(_)
            );
            let mut profile = self.home.clone();
            edit.preview(&mut profile);
            self.keep_home(profile);
            cx.notify();
        }
        self.home_serial += 1;
        let serial = self.home_serial;
        let account = self.cache_dir.clone();
        self.home_sync = Some(cx.spawn(async move |this, cx| {
            if let Some(previous) = previous {
                previous.await;
            }
            let task = cx.background_spawn(async move {
                let error = edit.and_then(|edit| edit.save(&client).err());
                (browse::Profile::load(&client).ok(), error)
            });
            let (profile, error) = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.client.is_none() || !Arc::ptr_eq(&account, &app.cache_dir) {
                    return;
                }
                if let Some(profile) = profile {
                    app.home_saved.update(profile);
                }
                if app.home_serial == serial {
                    app.keep_home(app.home_saved.clone());
                    app.home_sync = None;
                    if std::mem::take(&mut app.home_edited) && app.page == Page::Home {
                        app.refresh(cx);
                    }
                }
                if let Some(error) = error {
                    app.notice = error.to_string();
                }
                cx.notify();
            });
        }));
    }

    fn stop_theme(&mut self, cx: &mut Context<Self>) {
        if let Some(frame) = self.theme.take().and_then(|theme| theme.frame) {
            cx.drop_image(frame, None);
        }
    }

    fn play_theme(&mut self, item: &Item, cx: &mut Context<Self>) {
        let settings = self.store.get();
        let videos = settings.ui.theme_videos && settings.ui.backdrops;
        if !(settings.ui.theme_songs || videos)
            || self.video.is_some()
            || self.target.is_some()
            || !matches!(item.kind.as_str(), "Movie" | "Series" | "Season" | "Episode")
        {
            self.stop_theme(cx);
            return;
        }
        let Some(client) = self.client.clone() else { return };
        let (id, dir) = (item.id.clone(), self.store.dir().to_owned());
        let current = self.theme.as_ref().map(|theme| theme.id.clone());
        let task = cx.background_spawn(async move {
            let first = |items: jfc_core::api::Result<Vec<Item>>| Some(items.ok()?.first()?.id.clone());
            let video = videos.then(|| first(client.theme_videos(&id))).flatten();
            let is_video = video.is_some();
            let id = video.or_else(|| first(client.theme_songs(&id)).filter(|_| settings.ui.theme_songs))?;
            if Some(&id) == current.as_ref() {
                return Some(None);
            }
            let relay = client.open_relay().ok()?;
            let kind = if is_video { "Videos" } else { "Audio" };
            let url = client
                .base_url()
                .join(&format!("{kind}/{id}/stream?static=true"))
                .ok()?;
            let options = PlayerOptions {
                volume: settings.ui.theme_song_volume,
                ..PlayerOptions::from_settings(&settings.playback, &dir)
            };
            let (picture, player) = if is_video {
                let (picture, player) = SoftwareVideo::new(options).ok()?;
                (Some(picture), player)
            } else {
                (None, Player::new(None, options).ok()?)
            };
            player.load(Load {
                url: relay.url(url.as_str())?,
                ..Default::default()
            });
            Some(Some(ThemeMedia {
                id,
                player,
                picture,
                frame: None,
                #[cfg(mobile)]
                sound: Default::default(),
                #[cfg(mobile)]
                is_over: false,
                _relay: relay,
            }))
        });
        let page = self.page.clone();
        cx.spawn(async move |this, cx| {
            let theme = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.page != page || app.video.is_some() {
                    return;
                }
                match theme {
                    Some(Some(theme)) => {
                        app.stop_theme(cx);
                        app.theme = Some(theme);
                    }
                    Some(None) => {}
                    None => app.stop_theme(cx),
                }
            });
        })
        .detach();
    }

    fn theme_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(theme) = &mut self.theme else { return };
        let state = theme.player.state();
        #[cfg(mobile)]
        {
            use sound::Step;
            if theme.is_over {
                return;
            }
            let is_heard = !state.muted && state.tracks.iter().any(|track| track.kind == "audio");
            let plays = state.loaded && !state.ended && !state.paused && is_heard;
            let news = mobile::sound_news();
            let (step, is_over) = theme.sound.theme_step(news, (plays, state.paused), window.is_visible());
            match step {
                Some(Step::Take) => mobile::take_sound(true, true),
                Some(Step::GiveBack) => mobile::take_sound(false, true),
                Some(Step::Pause) => theme.player.set_paused(true),
                Some(Step::GoOn) => theme.player.set_paused(false),
                None => {}
            }
            if is_over {
                (theme.is_over, theme.picture) = (true, None);
                if let Some(frame) = theme.frame.take() {
                    cx.drop_image(frame, None);
                }
                return cx.notify();
            }
        }
        let Some(picture) = &mut theme.picture else { return };
        if state.ended {
            self.stop_theme(cx);
            cx.notify();
            return;
        }
        let (Ok(width @ 1..), Ok(height @ 1..)) = (u32::try_from(state.width), u32::try_from(state.height)) else {
            return;
        };
        let wide = (f32::from(window.viewport_size().width) * window.scale_factor()).min(1280.) as u32;
        let wide = wide.min(width);
        if let Some((width, height, bytes)) = picture.frame(wide, (wide * height).div_ceil(width))
            && let Some(frame) = player::software_frame(width, height, bytes)
        {
            if let Some(old) = theme.frame.replace(frame) {
                let _ = window.drop_image(old);
            }
            cx.notify();
        }
    }

    fn load_audio_devices(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async { Player::new(None, PlayerOptions::default())?.audio_devices() });
        cx.spawn(async move |this, cx| {
            let devices = task.await;
            let _ = this.update(cx, |app, cx| {
                app.audio_devices = devices.unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
    }

    fn watching(&self) -> bool {
        self.video.as_ref().is_some_and(|v| !v.minimized)
    }

    /// Moves in the video, farther the longer the key is down.
    fn seek_by_key(&mut self, key: &str, is_back: bool) {
        if let Some(video) = &mut self.video {
            video.touch();
            video.hold(key, is_back);
        }
        self.tv_show_position();
    }

    fn play_queue(&mut self, items: Vec<Item>, options: PlayOptions, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_opening();
        if let Some(group) = &self.group {
            if group.joined {
                group.control.send(
                    "SetNewQueue",
                    serde_json::json!({
                        "PlayingQueue":items.iter().map(|i|&i.id).collect::<Vec<_>>(),
                        "PlayingItemPosition":0,
                        "StartPositionTicks":(options.start*10_000_000.) as i64
                    }),
                );
            } else {
                self.notice = t!("Waiting for SyncPlay").into();
                cx.notify();
            }
            return;
        }
        if let Some(target) = &self.target {
            if let Some(notice) = target.play(&items, options) {
                self.notice = notice;
            }
            return cx.notify();
        }
        self.play_from(items, 0, options, window, cx);
    }

    fn play_from(
        &mut self,
        items: Vec<Item>,
        index: usize,
        options: PlayOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else { return };
        self.stop_opening();
        self.stop_loading();
        self.stop_theme(cx);
        self.close_photos(cx);
        self.close_reader(cx);
        if self.video.is_none() {
            if let Some(target) = &mut self.target {
                // The player gets its own.
                target.media_keys = None;
            }
            match Video::new(window, self.store.clone(), cx) {
                Ok(video) => {
                    self.video = Some(video);
                    self.left_at = self.aimed;
                }
                Err(err) => {
                    self.notice = err;
                    cx.notify();
                    return;
                }
            }
        }
        self.focus.focus(window, cx);
        let last = self.last_played.clone();
        let video = self.video.as_mut().unwrap();
        video.use_downloads(self.downloads.watch());
        video.play_queue(client, last, items, index, options);
        cx.notify();
    }
}

gpui_kit::assets::icon_assets!(
    HeaderIcons,
    [
        House,
        Cast,
        Puzzle,
        Clapperboard,
        Music,
        Radio,
        CircleDot,
        ArrowDownUp,
        LogOut,
        Power,
        Server,
        MonitorCog,
        Shuffle,
        ListMusic,
        ArrowDownAZ,
        Funnel,
        Grid2x2,
        List,
        ChevronLeft,
        ChevronRight,
        ListStart,
        ListPlus,
        SquareCheck,
        Download,
        Copy,
        Info,
        Pause,
        SkipBack,
        SkipForward,
        Gauge,
        Users,
        Tv,
        Globe,
        BookOpen,
        ListVideo,
        RotateCcw,
        AudioLines,
        Captions,
        Volume2,
        VolumeX,
        Minimize,
        ChartColumn,
        Cpu,
        Proportions,
        Minus,
        Plus,
        Layers,
        SlidersHorizontal,
        ChevronFirst,
        ChevronLast,
        FolderPlus,
        FolderMinus,
        Trash,
        RefreshCw,
        Pencil,
        FileSearch,
        Image,
        Images,
        Upload,
        MicVocal,
        ArrowLeftRight,
        Columns2,
        TableOfContents,
        AArrowDown,
        AArrowUp,
        Film,
        CloudOff,
        Ellipsis,
        Repeat,
        Repeat1,
        EllipsisVertical,
        ArrowDownToLine,
        CirclePause,
        Wifi,
        CircleArrowDown,
        ArrowUpToLine,
        Clock,
        TriangleAlert,
        Unplug,
        X,
        Play,
        Disc3,
        ZoomIn,
        ChevronsLeft,
        ChevronsRight,
        Volume1,
        Redo2,
        Square,
        CirclePlay,
        CalendarClock,
        Activity,
        Languages,
        LibraryBig,
        ListFilter,
        ListOrdered,
        Circle,
        RadioTower,
        ServerCog,
        Smartphone,
        LayoutGrid,
        Grid3x3,
        CircleMinus,
        GripHorizontal,
        KeyRound,
        LifeBuoy,
        SearchX,
        ClipboardPaste,
        Archive,
        FileUp,
        FolderSync,
        Images,
        Lock,
        Monitor,
        MonitorSmartphone,
        Package,
        SatelliteDish,
        ScrollText,
        Tags
    ]
);

struct ClientAssets;

impl AssetSource for ClientAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        match HeaderIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(HeaderIcons.list(path)?);
        Ok(paths)
    }
}

fn saved_window(bounds: WindowBounds, old: Option<SavedWindow>) -> Option<SavedWindow> {
    match bounds {
        WindowBounds::Windowed(bounds) => Some(SavedWindow {
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            maximized: false,
        }),
        WindowBounds::Maximized(_) => old.map(|old| SavedWindow { maximized: true, ..old }),
        WindowBounds::Fullscreen(_) => old,
    }
}

fn first_bounds(saved: Option<SavedWindow>, displays: &[Bounds<Pixels>], keep_place: bool) -> Option<WindowBounds> {
    let saved = saved?;
    let size = size(px(saved.width.max(MIN_WIDTH)), px(saved.height.max(MIN_HEIGHT)));
    let mut bounds = Bounds::new(point(px(saved.x), px(saved.y)), size);
    if !keep_place || !displays.iter().any(|display| display.contains(&bounds.center())) {
        bounds = Bounds::centered_at(displays.first()?.center(), size);
    }
    Some(if saved.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    })
}

#[cfg(not(mobile))]
fn is_tv() -> bool {
    false
}

/// Whether the region of the user writes 20:42 and not 8:42 PM.
#[cfg(target_os = "linux")]
fn has_24_hours() -> bool {
    static HAS_24_HOURS: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        // Not with setlocale, which changes the numbers of the whole process. mpv does not start then.
        let format = unsafe {
            let locale = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
            if locale.is_null() {
                return true;
            }
            let format = std::ffi::CStr::from_ptr(libc::nl_langinfo_l(libc::T_FMT, locale)).to_owned();
            libc::freelocale(locale);
            format
        };
        counts_to_24(&format.to_string_lossy())
    });
    *HAS_24_HOURS
}

/// Reads a time format of the C library. Its hours can have a flag, like in `%OH` or `%-I`.
#[cfg(any(target_os = "linux", test))]
fn counts_to_24(format: &str) -> bool {
    let codes = format.split('%').skip(1);
    let mut codes = codes.filter_map(|code| {
        code.trim_start_matches(['E', 'O', '-', '_', '0', '^', '#'])
            .chars()
            .next()
    });
    let hours = codes.find(|code| "TRHkrIl".contains(*code));
    hours.is_none_or(|code| "TRHk".contains(code))
}

/// Whether the region of the user writes 20:42 and not 8:42 PM.
#[cfg(target_os = "macos")]
fn has_24_hours() -> bool {
    static HAS_24_HOURS: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        use objc2_foundation::{NSDateFormatter, NSLocale, ns_string};
        let locale = NSLocale::currentLocale();
        let pattern = NSDateFormatter::dateFormatFromTemplate_options_locale(ns_string!("j"), 0, Some(&locale));
        pattern.is_none_or(|pattern| pattern_counts_to_24(&pattern.to_string()))
    });
    *HAS_24_HOURS
}

/// Reads a time format of macOS, like `h a` or `HH 'Uhr'`. What is between quotes is only text.
#[cfg(any(target_os = "macos", test))]
fn pattern_counts_to_24(pattern: &str) -> bool {
    pattern.split('\'').step_by(2).any(|part| part.contains(['H', 'k']))
}

/// Whether a TV or a phone shows a title of this kind somewhere else than on a page of its own.
fn has_other_place(kind: &str, is_tv: bool) -> bool {
    match kind {
        "Photo" => is_tv,
        "Program" | "TvChannel" | "CollectionFolder" | "UserView" => true,
        _ => false,
    }
}

/// Where "Live TV" leads.
fn live_page() -> Page {
    if is_tv() {
        Page::Guide(jiff::Timestamp::now().as_second().div_euclid(1800) * 1800)
    } else {
        Page::LiveTv
    }
}

/// Whether the guide asks for its programs in parts for the rows on the screen. The desktop has a guide in pages.
fn has_long_guide() -> bool {
    is_tv() || phone::is_phone()
}

/// How every page writes the time of day.
fn clock_format() -> &'static str {
    if has_24_hours() { "%H:%M" } else { "%-I:%M %p" }
}

#[cfg(not(mobile))]
fn has_browser() -> bool {
    true
}

#[cfg(not(mobile))]
fn can_download() -> bool {
    true
}

/// Only Android has disks that an app can choose from. A desktop takes any folder.
#[cfg(not(mobile))]
fn download_places() -> Vec<(String, String)> {
    Vec::new()
}

const PIN_TAKEN: &str = texts!("The PIN is now your password. Change it in your profile after you sign in.");

/// Whether Escape and "Cancel" on the page to sign in stop what waits for the server. Quick Connect and a new password
/// have buttons of their own.
fn can_stop(is_waiting: bool, has_code: bool, has_reset: bool) -> bool {
    is_waiting && !has_code && !has_reset
}

/// The episode that has to be in view when another one comes next than `before`. After the last one it is the first.
fn next_place(before: Option<&String>, next: Option<&String>, episodes: &[Item]) -> Option<usize> {
    let place = || episodes.iter().position(|episode| Some(&episode.id) == next);
    (next != before).then(|| place().unwrap_or(0))
}

/// The frame of a TV may hide 48 dp at the sides and 27 dp at the top and bottom.
const TV_SIDE: f32 = 48.;
const TV_END: f32 = 27.;

/// The space to an edge of the window, on a TV at least what its frame may hide.
fn margin(own: Pixels, hidden: f32) -> Pixels {
    if is_tv() { own.max(px(hidden)) } else { own }
}

fn clear_top(bar: Div) -> Div {
    bar.when(is_tv(), |d| d.px(px(TV_SIDE)).pt(px(TV_END)))
}

fn clear_bottom(bar: Div) -> Div {
    bar.when(is_tv(), |d| d.px(px(TV_SIDE)).pb(px(TV_END)))
}

pub fn run(app: Application) {
    #[cfg(not(mobile))]
    if jfc_core::store::data_dir().is_ok_and(|dir| tray::show_running(&dir)) {
        return;
    }
    #[cfg(target_os = "macos")]
    app.on_reopen(|_| tray::REOPENED.store(true, std::sync::atomic::Ordering::Relaxed));
    app.with_assets(ClientAssets).run(|cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        let store = Store::open().expect("Open settings");
        gpui_kit::component::_rust_i18n_extend(jfc_text::component_texts(), "gpui_component");
        language::choose(&store.get().ui, cx);
        // Older versions set this on every new TV. The buttons of the setting do not lead there from 100.
        if is_tv() && store.get().ui.scale == 115 {
            store.update(|s| s.ui.scale = 100);
        }
        cx.set_quit_mode(QuitMode::Explicit);
        let displays = cx.primary_display().into_iter().chain(cx.displays());
        let displays: Vec<_> = displays.map(|display| display.bounds()).collect();
        let bounds = first_bounds(store.get().ui.window, &displays, !cfg!(target_os = "linux"))
            .unwrap_or_else(|| WindowBounds::centered(None, size(px(1180.), px(760.)), cx));
        gpui_kit::open_window(
            WindowOptions {
                app_id: Some("jellyfin-client".into()),
                icon: Some(Arc::new(
                    ::image::load_from_memory(include_bytes!("../assets/kasafin.png"))
                        .expect("Kasafin icon")
                        .into_rgba8(),
                )),
                window_bounds: Some(bounds),
                window_min_size: Some(size(px(MIN_WIDTH), px(MIN_HEIGHT))),
                window_background: if cfg!(windows) {
                    WindowBackgroundAppearance::Transparent
                } else {
                    WindowBackgroundAppearance::Opaque
                },
                titlebar: Some(TitlebarOptions {
                    title: Some("Kasafin".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            cx,
            move |window, cx| cx.new(|cx| Desktop::new(store, window, cx)),
        )
        .detach_and_log_err(cx);
    });
}

#[cfg(test)]
mod tests {
    use super::{
        Bounds, Item, Pixels, Ui, WindowBounds, can_stop, first_bounds, interface_scale, next_place, point, px,
        saved_window, size,
    };

    fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn the_row_of_a_show_goes_to_the_next_episode() {
        let episode = |id: &str| serde_json::from_value::<Item>(serde_json::json!({"Id": id})).unwrap();
        let episodes = ["a", "b", "c"].map(episode);
        let [b, c, gone] = ["b", "c", "gone"].map(str::to_owned);
        assert_eq!(next_place(Some(&b), Some(&c), &episodes), Some(2));
        assert_eq!(next_place(Some(&b), Some(&b), &episodes), None);
        // The last one was watched, and then everything is marked as unwatched.
        assert_eq!(next_place(Some(&gone), None, &episodes), Some(0));
        assert_eq!(next_place(None, Some(&b), &episodes), Some(1));
        assert_eq!(next_place(None, None, &episodes), None);
    }

    #[test]
    fn a_sign_in_with_a_typed_address_can_be_stopped() {
        assert!(can_stop(true, false, false));
        assert!(!can_stop(false, false, false) && !can_stop(true, true, false) && !can_stop(true, false, true));
    }

    #[test]
    fn the_clock_follows_the_region() {
        // All forms that glibc has.
        for format in [
            "%T",
            "%R",
            "%H:%M:%S",
            "%k:%M:%S",
            "%OH:%OM:%OS",
            "%OH:%OM:%OS %p",
            "%-H.%M",
            "",
        ] {
            assert!(super::counts_to_24(format), "{format}");
        }
        for format in ["%r", "%I:%M:%S %p %Z", "%l:%M:%S %p", "%OI:%OM:%OS %p", "%p%I.%M.%S %Z"] {
            assert!(!super::counts_to_24(format), "{format}");
        }
        for (pattern, is_24) in [
            ("HH", true),
            ("k 'h'", true),
            ("h a", false),
            ("Bh", false),
            ("h 'Hour' a", false),
        ] {
            assert_eq!(super::pattern_counts_to_24(pattern), is_24, "{pattern}");
        }
        let times = [0, 9 * 60 + 5, 22 * 60, 24 * 60].map(|time| super::admin::time_of_day(time, "%-I:%M %p"));
        assert_eq!(times, ["12:00 AM", "9:05 AM", "10:00 PM", "24:00"]);
        assert_eq!(super::admin::time_of_day(22 * 60, "%H:%M"), "22:00");
    }

    #[test]
    fn interface_scale_fits_the_window_until_set_manually() {
        let mut ui = Ui::default();
        for (width, height, scale) in [
            (390., 844., 100),
            (1180., 760., 100),
            (1920., 1080., 120),
            (2560., 1440., 160),
            (3440., 1080., 150),
            (3840., 2160., 200),
        ] {
            assert_eq!(interface_scale(&ui, size(px(width), px(height))), scale);
        }
        ui.auto_scale = false;
        ui.scale = 90;
        assert_eq!(interface_scale(&ui, size(px(3840.), px(2160.))), 90);
    }

    #[test]
    fn the_window_opens_as_it_was_closed() {
        let displays = [bounds(0., 0., 1920., 1080.), bounds(1920., 0., 1280., 1024.)];
        let first = WindowBounds::Windowed(bounds(2000., 50., 900., 700.));
        let saved = saved_window(first, None);
        assert_eq!(first_bounds(saved, &displays, true), Some(first));

        let screen = bounds(1920., 0., 1280., 1024.);
        let maximized = saved_window(WindowBounds::Maximized(screen), saved);
        let expected = WindowBounds::Maximized(first.get_bounds());
        assert_eq!(first_bounds(maximized, &displays, true), Some(expected));
        assert_eq!(saved_window(WindowBounds::Fullscreen(screen), saved), saved);
        assert_eq!(first_bounds(None, &displays, true), None);
    }

    #[test]
    fn a_window_from_a_missing_display_is_centered() {
        let display = [bounds(0., 0., 1920., 1080.)];
        let saved = saved_window(WindowBounds::Windowed(bounds(2000., 50., 900., 700.)), None);
        let expected = WindowBounds::Windowed(bounds(510., 190., 900., 700.));
        assert_eq!(first_bounds(saved, &display, true), Some(expected));
        let near = saved_window(WindowBounds::Windowed(bounds(10., 10., 900., 700.)), None);
        assert_eq!(first_bounds(near, &display, false), Some(expected));
        let tiny = saved_window(WindowBounds::Windowed(bounds(0., 0., 10., 10.)), None);
        assert_eq!(
            first_bounds(tiny, &display, true).unwrap().get_bounds().size,
            size(px(620.), px(460.))
        );
    }
}
