#[cfg(target_os = "android")]
use super::android::{DIRECT, DRAWN, VideoLayer};
#[cfg(mobile)]
pub(super) use super::mobile::{Awake, stay_awake};
use super::phone::{Screen, is_phone};
#[cfg(target_os = "android")]
use super::words::Words;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
#[cfg(not(windows))]
use jfc_core::mpv::SoftwareVideo;
#[cfg(target_os = "linux")]
use jfc_core::mpv::{DmaBuf, Error, GpuVideo, Light};
#[cfg(target_os = "android")]
use jfc_core::mpv::{SubtitleArea, SubtitlePicture};
use jfc_core::{
    api::{
        Client, Item, MediaSource, MediaStream, SessionInfo, TranscodingInfo, TrickplayInfo, TrickplayTile, UserData,
    },
    mpv::{Event as MpvEvent, Player, PlayerOptions},
    offline::Watch,
    quality::{self, Quality},
    queue::Repeat,
    session::{LastPlayed, NO_SUBTITLE, NowPlaying, PlayOptions, PlaybackSession, SessionEvent},
    skip::Segment,
    store::Store,
};
use jfc_plugins::{Engine, Event, PlayerCommand};
use jfc_text::{decimal, number, percent, plural, t, texts};
#[cfg(windows)]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::{Value, json};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection,
};
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    cell::{Cell, OnceCell},
    collections::{BTreeMap, HashMap},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{BLACK_BRUSH, GetStockObject, MapWindowPoints},
    UI::WindowsAndMessaging::*,
};

#[cfg(windows)]
struct Surface {
    host: HWND,
    backdrop: HWND,
    top: HWND,
    background: component::theme::ThemeToken,
    refresh: (Option<f64>, flume::Sender<Option<f64>>),
}

#[cfg(windows)]
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.host);
            DestroyWindow(self.backdrop);
        }
    }
}

#[cfg(not(mobile))]
pub(super) type Awake = flume::Sender<()>;

#[cfg(not(mobile))]
pub(super) fn stay_awake(display: bool) -> Awake {
    let (tx, rx) = flume::bounded(0);
    std::thread::spawn(move || {
        let mut options = keepawake::Builder::default();
        options
            .display(display)
            .idle(true)
            .reason(t!("Playing media"))
            .app_name("Kasafin")
            .app_reverse_domain("io.github.thororen1234.jellyfin-client");
        let _guard = options.create().or_else(|_| options.display(false).create());
        let _ = rx.recv();
    });
    tx
}

#[cfg(target_os = "linux")]
static SOFTWARE_ONLY: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "linux")]
struct GpuSurface {
    video: GpuVideo,
    frame: Option<Arc<DmaBufFrame>>,
    /// The last frame, if it is in HDR. The window does not draw these.
    hdr_frame: Option<Arc<DmaBufFrame>>,
    /// The light of the video if it is HDR.
    light: Option<Light>,
    error: Option<String>,
    _frames: Task<()>,
}

#[cfg(target_os = "linux")]
impl GpuSurface {
    fn new(window: &Window, options: PlayerOptions, cx: &mut Context<super::Desktop>) -> Result<(Self, Player), Error> {
        let support = window
            .gpu_specs()
            .and_then(|specs| specs.dma_buf)
            .ok_or_else(|| Error::Setup(t!("the graphics driver cannot share video memory").into()))?;
        let share = |buffer: DmaBuf| DmaBufFrame {
            size: size((buffer.width as i32).into(), (buffer.height as i32).into()),
            fd: buffer.fd,
            stride: buffer.stride,
            offset: buffer.offset,
            modifier: buffer.modifier,
            rgb10: buffer.rgb10,
            import_error: Default::default(),
        };
        let (video, player, frames) = GpuVideo::new(
            options,
            support.render_node,
            support.modifiers,
            support.rgb10_modifiers,
            share,
        )?;
        let task = cx.spawn(async move |this, cx| {
            while let Ok(frame) = frames.recv_async().await {
                let frame = frames.drain().last().unwrap_or(frame);
                let shown = this.update(cx, |app, cx| {
                    if let Some(gpu) = app.video.as_mut().and_then(|video| video.gpu.as_mut()) {
                        match frame {
                            Ok(frame) if frame.is_hdr => {
                                let layer = cx.global_mut::<super::hdr::Layer>();
                                if !layer.takes(&frame.image) {
                                    return;
                                }
                                let is_shown = layer.show(&frame.image);
                                gpu.hdr_frame = Some(frame.image);
                                if is_shown {
                                    return;
                                }
                            }
                            Ok(frame) => (gpu.frame, gpu.hdr_frame) = (Some(frame.image), None),
                            Err(Error::Setup(reason)) => gpu.error = Some(reason),
                            Err(e) => gpu.error = Some(e.to_string()),
                        }
                        cx.notify();
                    }
                });
                if shown.is_err() {
                    break;
                }
            }
        });
        let surface = Self {
            video,
            frame: None,
            hdr_frame: None,
            light: None,
            error: None,
            _frames: task,
        };
        Ok((surface, player))
    }

    fn error(&self) -> Option<&String> {
        self.error.as_ref().or_else(|| self.frame.as_ref()?.import_error.get())
    }
}

/// A hole in the window for the video below it, with black bars around it.
#[cfg(target_os = "linux")]
fn hdr_video(frame: Arc<DmaBufFrame>) -> impl IntoElement {
    let paint = move |area: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
        let video = ObjectFit::Contain.get_bounds(area, frame.size);
        for bar in [
            Bounds::from_corners(area.origin, point(area.right(), video.top())),
            Bounds::from_corners(point(area.left(), video.bottom()), area.bottom_right()),
            Bounds::from_corners(area.origin, point(video.left(), area.bottom())),
            Bounds::from_corners(point(video.right(), area.top()), area.bottom_right()),
        ] {
            window.paint_quad(fill(bar, black()));
        }
        cx.global_mut::<super::hdr::Layer>().place(&frame, video);
    };
    canvas(|_, _, _| (), paint).absolute().inset_0().size_full()
}

#[cfg(target_os = "linux")]
fn use_software(reason: &str, from_now_on: bool) {
    eprintln!("Video is drawn in software: {reason}");
    if from_now_on {
        SOFTWARE_ONLY.store(true, Ordering::Relaxed);
        super::hdr::withdraw();
    }
}

/// The sizes of subtitles in the settings, and what a TV calls them.
pub(super) const SUBTITLE_SIZES: [(f64, &str); 8] = [
    (24., texts!("Tiny")),
    (32., texts!("Smaller")),
    (38., texts!("Small")),
    (45., texts!("Normal")),
    (54., texts!("Large")),
    (64., texts!("Larger")),
    (72., texts!("Very large")),
    (90., texts!("Huge")),
];

/// How wide the cover on the page of a song is on a phone, in pixels.
const COVER: u32 = 1000;
const ANSWER_LIFETIME: Duration = Duration::from_secs(5);
const NOTICE_LIFETIME: Duration = Duration::from_secs(8);
/// How long after the last key or movement of the mouse a paused video counts as still.
const STILL: Duration = Duration::from_secs(1);
/// How long the app waits for the next press of a key before it moves the video, while the key is down and after it.
const WAIT: [Duration; 2] = [Duration::from_millis(500), Duration::from_millis(250)];
/// A key that is down for longer than this moves the position on by itself.
const TAP: Duration = Duration::from_millis(300);
/// How much later a repeat can come.
const LATE: Duration = Duration::from_millis(80);
/// The video does not have to be exactly where the user wanted it to be.
const CLOSE: f64 = 3.;
const LOST: Duration = Duration::from_secs(10);
/// A press that comes so soon after a change belongs to what was there before.
pub(super) const QUICK: Duration = Duration::from_millis(700);
/// A key that has not come again for so long was let go while the app could not see it.
pub(super) const LET_GO: Duration = Duration::from_millis(1200);

struct ServerStats {
    answers: flume::Receiver<jfc_core::api::Result<Vec<SessionInfo>>>,
    latest: Option<(Instant, Vec<SessionInfo>)>,
}

impl ServerStats {
    fn new(client: Client) -> Self {
        let (sender, answers) = flume::bounded(1);
        std::thread::spawn(move || {
            while !sender.is_disconnected() && sender.send(client.sessions()).is_ok() {
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        Self { answers, latest: None }
    }

    fn update(&mut self) {
        if let Some(Ok(sessions)) = self.answers.try_iter().last() {
            self.latest = Some((Instant::now(), sessions));
        }
    }

    fn transcoding(&self, now: &NowPlaying) -> Option<&TranscodingInfo> {
        let latest = self.latest.as_ref().filter(|(at, _)| at.elapsed() < ANSWER_LIFETIME);
        let mut sessions = latest?.1.iter();
        let session = sessions.find(|s| s.play_state.media_source_id.as_ref() == Some(&now.source.id))?;
        session.transcoding_info.as_ref()
    }
}

#[derive(Default)]
pub(super) struct TrackInfo {
    item: Option<Item>,
    art: Option<std::path::PathBuf>,
    pub(super) cover: Option<Arc<Image>>,
    pub(super) lyrics: jfc_core::api::Lyrics,
}

impl TrackInfo {
    /// gpui keeps the decoded cover until it is told to drop it.
    fn replace(&mut self, new: Self, cx: &mut App) {
        if let Some(cover) = &new.cover {
            cover.claim_asset(cx);
        }
        if let Some(old) = std::mem::replace(self, new).cover {
            old.release_asset(cx);
        }
    }
}

/// What appears without a key press.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Offer {
    Skip,
    PlayNext,
    Hide,
}

/// Where the user wants to go in the video.
pub(super) struct Target {
    entry: u64,
    pub(super) position: f64,
    pressed: Instant,
    pub(super) is_down: bool,
    /// Whether a key moves it. The preview picture follows it then.
    is_aimed: bool,
    sent: Option<Instant>,
}

/// A key that is down. Not every system says that a key only comes again because it is held.
pub(super) struct Held {
    key: String,
    pressed: Instant,
    /// When it came the last time.
    seen: Instant,
    /// How long it is down after that, if nothing says that it was let go.
    lasts: Duration,
    /// Where the first press has moved the position, and whether the key goes back.
    from: Option<(f64, bool)>,
}

impl Held {
    fn new(key: &str, now: Instant, lasts: Duration) -> Self {
        Self {
            key: key.to_owned(),
            pressed: now,
            seen: now,
            lasts,
            from: None,
        }
    }

    /// Notes a press in the key that is `held`. Says whether it is a new one.
    pub(super) fn follow(held: &mut Option<Self>, key: &str, lasts: Duration) -> bool {
        let now = Instant::now();
        let is_new = !held.as_mut().is_some_and(|held| held.comes_again(key, now));
        if is_new {
            *held = Some(Self::new(key, now, lasts));
        }
        is_new
    }

    /// Whether this press is still the same one.
    fn comes_again(&mut self, key: &str, now: Instant) -> bool {
        let is_same = self.key == key && now - self.seen < self.lasts + LATE;
        if is_same {
            self.seen = now;
        }
        is_same
    }

    /// How far the key has moved the position by itself.
    fn way(&self, now: Instant, total: f64) -> f64 {
        let end = now.min(self.seen + self.lasts);
        reach((end - self.pressed).saturating_sub(TAP).as_secs_f64(), total)
    }
}

pub struct Video {
    pub sync: Option<super::syncplay::Control>,
    /// What is opened or played.
    pub(super) item: Option<Item>,
    /// The same for a song.
    pub(super) track: Option<Item>,
    /// The titles that got another mark after the queue was made.
    marks: HashMap<String, UserData>,
    pub(super) track_info: TrackInfo,
    track_request: Option<flume::Receiver<TrackInfo>>,
    #[cfg(windows)]
    surface: Surface,
    #[cfg(target_os = "linux")]
    gpu: Option<GpuSurface>,
    /// The background of the window from before, while the video is below it in HDR.
    #[cfg(target_os = "linux")]
    hdr: Option<component::theme::ThemeToken>,
    #[cfg(target_os = "android")]
    layer: Option<VideoLayer>,
    /// The title that the decoder could not write straight to the screen.
    #[cfg(target_os = "android")]
    refused: Option<String>,
    /// The decoder copies its frames into memory, where mpv removes their lines.
    #[cfg(target_os = "android")]
    is_copied: bool,
    /// What mpv does about the lines of this video.
    #[cfg(target_os = "android")]
    deinterlace: Option<&'static str>,
    /// The subtitles that the app draws itself.
    #[cfg(target_os = "android")]
    subtitles: [String; 2],
    #[cfg(target_os = "android")]
    subtitle_pictures: [SubtitlePictures; 2],
    #[cfg(not(windows))]
    surface: Option<SoftwareVideo>,
    #[cfg(not(windows))]
    frame: Option<Arc<RenderImage>>,
    /// Which of the two subtitles mpv draws, and how large.
    #[cfg(target_os = "android")]
    words_drawn: ([bool; 2], [f64; 2]),
    pub(super) store: Store,
    volume: Entity<SliderState>,
    adjusting_volume: bool,
    pub player: Arc<Player>,
    pub session: Option<PlaybackSession>,
    /// The downloads, for what the player shows of a title that is here.
    downloads: Option<Watch>,
    events: Option<flume::Receiver<SessionEvent>>,
    playback: flume::Receiver<MpvEvent>,
    pub error: Option<String>,
    pub versions: HashMap<String, String>,
    pub(super) notice: Option<(Instant, String)>,
    pub(super) title: String,
    closing: bool,
    pub minimized: bool,
    fullscreen: bool,
    pub(super) active: Instant,
    pub(super) controls_visible: bool,
    /// The upper bar, the lower one, and what stands above the seek bar.
    bars: Rc<Cell<[Bounds<Pixels>; 3]>>,
    /// How much of the window the controls cover at the top and at the bottom.
    covered: [f32; 2],
    /// Where mpv has the two subtitles.
    subtitle_places: [i64; 2],
    has_pointer: bool,
    last_controls: Option<(Instant, Arc<jfc_core::mpv::State>)>,
    pub(super) stats: bool,
    server_stats: Option<ServerStats>,
    pub(super) seek_hover: Option<f32>,
    /// Whether `seek_hover` follows a key and not the pointer.
    is_aiming: bool,
    pub(super) preview: Option<TrickplayTile>,
    sheet: Option<(String, Option<Arc<Image>>)>,
    sheet_request: Option<flume::Receiver<(String, Option<Arc<Image>>)>>,
    /// The sizes of the preview pictures for every version of the title.
    previews: Previews,
    previews_request: Option<flume::Receiver<Previews>>,
    pub(super) mouse: Point<Pixels>,
    pub(super) skip: Option<Segment>,
    pub(super) next: Option<Item>,
    /// When something was offered the last time.
    offered: Option<Instant>,
    /// When an offer was taken.
    taken: Option<Instant>,
    pub(super) next_dismissed: bool,
    pub(super) target: Option<Target>,
    held: Option<Held>,
    pub(super) unattended: u32,
    pub(super) asking: bool,
    pub(super) menu: Option<&'static str>,
    pub(super) menu_scroll: ScrollHandle,
    pub(super) fit: &'static str,
    /// The size that mpv draws in, in pixels, while picture subtitles need the shape of the disc.
    output: Option<Size<i32>>,
    /// Whether the app let picture subtitles onto the black bars.
    subtitles_on_bars: bool,
    night_mode: bool,
    sleep: Option<Sleep>,
    listed: OnceCell<Listed>,
    /// What only a TV needs.
    pub(super) osd: super::tv::Osd,
    /// What only a phone needs.
    pub(super) phone: super::phone::Controls,
    started: Option<Arc<NowPlaying>>,
    change: Option<Event>,
    progress: Option<Instant>,
    position_ms: u64,
    completed: bool,
    seeked: bool,
    paused: bool,
    #[cfg(not(mobile))]
    awake: Option<(bool, Awake)>,
    #[cfg(mobile)]
    awake: Option<Awake>,
    #[cfg(mobile)]
    sound: super::sound::Sound,
    /// What Android shows about a song while the app is not on the screen.
    #[cfg(target_os = "android")]
    system: super::playback::Notice,
    controls: Option<MediaControls>,
    control_events: flume::Receiver<MediaControlEvent>,
    reported: Option<(Instant, bool)>,
}

impl Video {
    pub fn new(window: &Window, store: Store, cx: &mut Context<super::Desktop>) -> Result<Self, String> {
        if cfg!(mobile) {
            // Only the device itself changes the volume there. A phone has no button for the sound either.
            store.update(|s| {
                s.playback.volume = 100.;
                s.playback.muted &= super::is_tv();
            });
        }
        let options = PlayerOptions::from_settings(&store.get().playback, store.dir());
        #[cfg(windows)]
        let (surface, player) = {
            let handle = HasWindowHandle::window_handle(window).map_err(|e| e.to_string())?;
            let RawWindowHandle::Win32(h) = handle.as_raw() else {
                return Err(t!("Playback requires Windows").into());
            };
            let top = h.hwnd.get() as HWND;
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let host = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    std::ptr::null(),
                    WS_CHILD | WS_DISABLED | WS_CLIPCHILDREN,
                    0,
                    0,
                    10,
                    10,
                    top,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            };
            if host.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let class: Vec<u16> = "KasafinBackdrop\0".encode_utf16().collect();
            // The app window has no bitmap, so the desktop shows until mpv draws. Only a layered child can be black there.
            let backdrop = unsafe {
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(DefWindowProcW),
                    hbrBackground: GetStockObject(BLACK_BRUSH),
                    lpszClassName: class.as_ptr(),
                    ..Default::default()
                });
                let backdrop = CreateWindowExW(
                    WS_EX_LAYERED,
                    class.as_ptr(),
                    std::ptr::null(),
                    WS_CHILD | WS_DISABLED,
                    0,
                    0,
                    0,
                    0,
                    top,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                );
                SetLayeredWindowAttributes(backdrop, 0, 255, LWA_ALPHA);
                let mut r = RECT::default();
                GetClientRect(top, &mut r);
                let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
                SetWindowPos(backdrop, HWND_BOTTOM, 0, 0, r.right, r.bottom, flags);
                backdrop
            };
            let surface = Surface {
                host,
                backdrop,
                top,
                background: component::Theme::global(cx).tokens.background,
                refresh: (None, super::display::matcher(h.hwnd.get())),
            };
            let player = Player::new(Some(host as isize), options).map_err(|e| e.to_string())?;
            component::Theme::global_mut(cx).tokens.background = transparent_black().into();
            (surface, player)
        };
        #[cfg(target_os = "linux")]
        let gpu = if SOFTWARE_ONLY.load(Ordering::Relaxed) {
            None
        } else {
            match GpuSurface::new(window, options.clone(), cx) {
                Ok(gpu) => Some(gpu),
                Err(Error::Setup(reason)) => {
                    use_software(&reason, true);
                    None
                }
                Err(e) => return Err(e.to_string()),
            }
        };
        #[cfg(target_os = "linux")]
        let (gpu, player) = gpu.unzip();
        #[cfg(target_os = "android")]
        let player = {
            let playback = &store.get().playback;
            let has_layer = match playback.video_output.as_str() {
                "" => super::is_tv(),
                output => output != "copy",
            };
            let mut options = options.clone();
            if playback.hwdec == "auto-safe" {
                options.hwdec = "mediacodec".into();
            }
            for (name, value) in [("gpu-context", "android"), ("opengl-es", "yes"), ("profile", "fast")] {
                options.extra.push((name.into(), value.into()));
            }
            let player = has_layer.then(|| Player::new(None, options)).transpose();
            player.map_err(|e| e.to_string())?
        };
        #[cfg(target_os = "android")]
        let layer = player.as_ref().map(|player| VideoLayer::new(player, window, cx));
        #[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
        let player = None;
        #[cfg(not(windows))]
        let (surface, player) = match player {
            Some(player) => (None, player),
            None => {
                let (surface, player) = SoftwareVideo::new(options).map_err(|e| e.to_string())?;
                (Some(surface), player)
            }
        };
        let player = Arc::new(player);
        let (tx, control_events) = flume::unbounded();
        #[cfg(target_os = "android")]
        super::mobile::listen_to_media_keys(tx.clone());
        let controls = MediaControls::new(PlatformConfig {
            display_name: "Kasafin",
            dbus_name: "jellyfin-client",
            #[cfg(windows)]
            hwnd: Some(surface.top.cast()),
            #[cfg(not(windows))]
            hwnd: None,
        })
        .and_then(|mut controls| {
            controls.attach(move |event| {
                let _ = tx.send(event);
            })?;
            Ok(controls)
        })
        .ok();
        let volume = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(130.)
                .step(1.)
                .default_value(store.get().playback.volume as f32)
        });
        cx.subscribe(&volume, |app, _, event: &SliderEvent, cx| {
            if let Some(video) = app.video.as_mut() {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                video.adjusting_volume = matches!(event, SliderEvent::Change(_));
                video.player.set_volume(f64::from(value.start()));
                video.active = Instant::now();
                cx.notify();
            }
        })
        .detach();
        let subtitle_places = [store.get().playback.subtitle_style.position, 0];
        Ok(Self {
            volume,
            adjusting_volume: false,
            sync: None,
            item: None,
            track: None,
            marks: HashMap::new(),
            track_info: Default::default(),
            track_request: None,
            surface,
            #[cfg(target_os = "linux")]
            gpu,
            #[cfg(target_os = "linux")]
            hdr: None,
            #[cfg(target_os = "android")]
            layer,
            #[cfg(target_os = "android")]
            refused: None,
            #[cfg(target_os = "android")]
            is_copied: false,
            #[cfg(target_os = "android")]
            deinterlace: None,
            #[cfg(target_os = "android")]
            subtitles: Default::default(),
            #[cfg(target_os = "android")]
            subtitle_pictures: Default::default(),
            #[cfg(target_os = "android")]
            words_drawn: ([true; 2], [1.; 2]),
            #[cfg(not(windows))]
            frame: None,
            store,
            playback: player.events(),
            player,
            session: None,
            downloads: None,
            events: None,
            error: None,
            versions: HashMap::new(),
            notice: None,
            title: String::new(),
            closing: false,
            minimized: false,
            fullscreen: window.is_fullscreen(),
            active: Instant::now(),
            controls_visible: true,
            bars: Default::default(),
            covered: Default::default(),
            subtitle_places,
            has_pointer: false,
            last_controls: None,
            stats: false,
            server_stats: None,
            seek_hover: None,
            is_aiming: false,
            preview: None,
            sheet: None,
            sheet_request: None,
            previews: Default::default(),
            previews_request: None,
            mouse: window.mouse_position(),
            skip: None,
            next: None,
            offered: None,
            taken: None,
            next_dismissed: false,
            target: None,
            held: None,
            unattended: 0,
            asking: false,
            menu: None,
            menu_scroll: ScrollHandle::new(),
            fit: "Auto",
            output: None,
            subtitles_on_bars: false,
            night_mode: false,
            sleep: None,
            listed: Default::default(),
            osd: super::tv::Osd::new(),
            phone: Default::default(),
            started: None,
            change: None,
            progress: None,
            position_ms: 0,
            completed: false,
            seeked: false,
            paused: false,
            awake: None,
            #[cfg(mobile)]
            sound: Default::default(),
            #[cfg(target_os = "android")]
            system: Default::default(),
            controls,
            control_events,
            reported: None,
        })
    }

    pub fn use_downloads(&mut self, downloads: Option<Watch>) {
        if let Some(session) = &self.session {
            session.use_downloads(downloads.clone());
        }
        self.downloads = downloads;
    }

    pub fn play_queue(
        &mut self,
        client: Client,
        last: Arc<LastPlayed>,
        items: Vec<Item>,
        index: usize,
        options: PlayOptions,
    ) {
        let session = self
            .session
            .get_or_insert_with(|| PlaybackSession::new(client, self.store.clone(), self.player.clone(), last));
        session.use_downloads(self.downloads.clone());
        self.events = Some(session.events());
        self.marks.clear();
        let playback = &self.store.get().playback;
        self.player.apply_settings(playback);
        #[cfg(target_os = "android")]
        {
            // mpv has the one of the settings again.
            self.deinterlace = None;
        }
        self.subtitle_places[0] = playback.subtitle_style.position;
        session.play(items, index, options);
    }

    fn follow_night_mode(&mut self) {
        let playback = &self.store.get().playback;
        if playback.audio_night_mode != self.night_mode {
            self.night_mode = playback.audio_night_mode;
            self.player.set_night_mode(playback);
        }
    }

    pub fn queue(&self) -> Value {
        self.session.as_ref().map_or_else(
            || json!([]),
            |s| Value::Array(s.queue().entries().iter().map(|e| (*e.item.raw).clone()).collect()),
        )
    }

    pub fn command(&mut self, plugin: &str, command: PlayerCommand) {
        let Some(s) = &self.session else { return };
        use PlayerCommand::*;
        match command {
            Play { .. } => (),
            Stop => self.closing = true,
            Next => s.next(),
            Previous => s.previous(),
            Pause => self.pause(),
            Resume => self.player.set_paused(false),
            Toggle => self.player.set_paused(!self.player.state().paused),
            Seek { ms } => {
                self.target = None;
                self.player.seek(ms as f64 / 1000.);
            }
            SeekBy { ms } => {
                self.target = None;
                self.player.seek_by(ms as f64 / 1000.);
            }
            SetVolume { volume } => self.player.set_volume(volume),
            SetRate { rate } => self.player.set_rate(rate),
            SetAudioTrack { index } => {
                if let Some(i) = index.and_then(|i| i.try_into().ok()) {
                    s.select_audio(i)
                }
            }
            SetSubtitleTrack { index } => {
                s.select_subtitle(index.and_then(|i| i.try_into().ok()).unwrap_or(NO_SUBTITLE))
            }
            SetProperty { name, value } => {
                let _ = self.player.plugin_set(&name, &value);
            }
            SetSkipSegments { segments } => {
                if let Some(now) = s.now_playing() {
                    s.set_plugin_segments(
                        plugin,
                        &now.item.id,
                        segments
                            .into_iter()
                            .map(|seg| Segment {
                                start: seg.start_ms as f64 / 1000.,
                                end: seg.end_ms as f64 / 1000.,
                                kind: seg.kind,
                                label: seg.label.unwrap_or_default(),
                                auto: seg.auto,
                            })
                            .collect(),
                    )
                }
            }
        }
    }

    pub fn post(&mut self, engine: &Engine) {
        let now = self.session.as_ref().and_then(PlaybackSession::now_playing);
        let state = self.player.state();
        if self.closing || self.started.as_ref().map(|n| n.entry_id) != now.as_ref().map(|n| n.entry_id) {
            if let Some(old) = self.started.take() {
                engine.post(Event::PlaybackStop {
                    item: (*old.item.raw).clone(),
                    position_ms: self.position_ms,
                    completed: self.completed || state.ended,
                });
            }
            self.change = None;
            self.progress = None;
            self.completed = false;
            self.paused = false;
        }
        let Some(now) = now else { return };
        if self.closing || !state.loaded {
            return;
        }
        if self.started.is_none() {
            engine.post(Event::PlaybackStart {
                item: (*now.item.raw).clone(),
                media_source: json!(now.source),
            });
            self.started = Some(now.clone());
        }
        let position_ms = (state.position * 1000.) as u64;
        self.position_ms = position_ms;
        if self.paused != state.paused {
            self.paused = state.paused;
            engine.post(if self.paused {
                Event::PlaybackPause { position_ms }
            } else {
                Event::PlaybackResume { position_ms }
            });
        }
        if std::mem::take(&mut self.seeked) {
            engine.post(Event::PlaybackSeek { position_ms });
        }
        let change = Event::PlaybackChange {
            volume: state.volume,
            muted: state.muted,
            rate: state.rate,
            audio_track: now.audio_stream_index.map(Into::into),
            subtitle_track: (now.subtitle_stream_index >= 0).then_some(now.subtitle_stream_index.into()),
        };
        if self.change.as_ref() != Some(&change) {
            engine.post(change.clone());
            self.change = Some(change);
        }
        if self.progress.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
            engine.post(Event::PlaybackProgress {
                position_ms,
                duration_ms: (state.duration.unwrap_or_default() * 1000.) as u64,
                paused: state.paused,
            });
            self.progress = Some(Instant::now());
        }
    }

    pub fn showing_video(&self) -> bool {
        self.track.is_none() && !self.player.state().paused
    }

    /// Whether the video is paused and nobody does anything. The app looks at it less often then.
    pub(super) fn is_still(&self) -> bool {
        let state = self.player.state();
        let is_paused = state.loaded && state.paused && !state.seeking && !state.buffering;
        let is_used = self.target.is_some() || self.seek_hover.is_some() || self.active.elapsed() < STILL;
        // A group can go on at any time. On Windows the video has a window of its own, which follows this one.
        is_paused && !is_used && self.sync.is_none() && !cfg!(windows)
    }

    /// Pauses for good. The end of a call does not undo it.
    pub(super) fn pause(&mut self) {
        self.player.set_paused(true);
        #[cfg(mobile)]
        {
            self.sound.stay_paused();
            self.sound.pauses_next(true, self.player.state().ended);
        }
    }

    /// Whether a call or another player has the sound that the video wants.
    pub(super) fn is_silenced(&self) -> bool {
        #[cfg(mobile)]
        let is_lent = self.sound.is_lent();
        #[cfg(not(mobile))]
        let is_lent = false;
        is_lent
    }

    pub fn hide(&self) {
        self.player.set_paused(true);
        #[cfg(windows)]
        unsafe {
            ShowWindow(self.surface.host, SW_HIDE);
        }
    }

    pub fn tick(
        &mut self,
        client: Option<&Client>,
        cache: &Arc<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<super::Desktop>,
    ) -> bool {
        let mut started = false;
        // The next title loads after the end of the one before, so this is what has ended.
        let was_heard = self.track.is_some();
        if let Some(events) = &self.events {
            for event in events.try_iter() {
                self.listed.take();
                match event {
                    SessionEvent::Loading(item) => {
                        #[cfg(mobile)]
                        self.sound.load();
                        self.title = item.name.clone();
                        self.item = Some(item.clone());
                        self.track_request = None;
                        self.track_info.replace(Default::default(), cx);
                        self.track = (item.media_type == "Audio").then(|| item.clone());
                        if let Some((track, mark)) = self.track.as_mut().zip(self.marks.get(&item.id)) {
                            track.user_data = mark.clone();
                        }
                        self.minimized &= self.track.is_some();
                        self.next_dismissed = false;
                        self.previews = item.trickplay.clone();
                        self.previews_request = None;
                        if let Some(client) = client.cloned()
                            && item.media_type == "Video"
                            && item.trickplay.is_empty()
                        {
                            let (tx, rx) = flume::bounded(1);
                            self.previews_request = Some(rx);
                            let id = item.id.clone();
                            cx.background_spawn(async move {
                                if let Ok(item) = client.item(&id) {
                                    let _ = tx.send(item.trickplay.clone());
                                }
                            })
                            .detach();
                        }
                        #[cfg(windows)]
                        {
                            component::Theme::global_mut(cx).tokens.background = if self.track.is_some() {
                                self.surface.background
                            } else {
                                transparent_black().into()
                            };
                        }
                        if let Some(client) = client.cloned() {
                            let (tx, rx) = flume::bounded(1);
                            self.track_request = Some(rx);
                            let cache = cache.clone();
                            let here = self
                                .downloads
                                .as_ref()
                                .and_then(|downloads| downloads.store()?.title(&item.id));
                            cx.background_spawn(async move {
                                let still = jfc_core::store::EpisodeArtwork::Still;
                                let url = if is_phone() {
                                    // The cover is as wide as the screen there.
                                    super::browse::sized_artwork(&client, &item, false, still, COVER)
                                } else {
                                    super::browse::artwork(&client, &item, false, still)
                                };
                                let cover = url.as_ref().and_then(|url| super::cache::artwork(&cache, &client, url));
                                let art = match url {
                                    Some(url) if cover.is_some() => super::cache::artwork_path(&cache, &url),
                                    _ => {
                                        let path = cache.join("kasafin.png");
                                        let _ = super::cache::write(&path, include_bytes!("../assets/kasafin.png"));
                                        path
                                    }
                                };
                                let known = here.map(|title| title.lyrics.clone());
                                let known = known.filter(|lyrics| !lyrics.lyrics.is_empty());
                                let lyrics = if let Some(known) = known {
                                    known
                                } else if item.has_lyrics || item.kind == "Audio" {
                                    client.lyrics(&item.id).unwrap_or_default()
                                } else {
                                    Default::default()
                                };
                                let _ = tx.send(TrackInfo {
                                    item: Some(item),
                                    art: Some(art),
                                    cover,
                                    lyrics,
                                });
                            })
                            .detach();
                        }
                        self.skip = None;
                        self.player.set_subtitle_delay(0.);
                    }
                    SessionEvent::Playing(now) => {
                        started = true;
                        if now.item.media_sources.len() > 1 {
                            self.versions.insert(now.item.id.clone(), now.source.id.clone());
                        }
                    }
                    SessionEvent::Failed { message, .. } => {
                        self.error = Some(message);
                        self.closing = true;
                    }
                    SessionEvent::Notice(message) => self.notice = Some((Instant::now(), message)),
                    SessionEvent::Stopped => self.closing = true,
                    // A paused video draws nothing by itself, and there can be a title before or after it now.
                    SessionEvent::QueueChanged => cx.notify(),
                }
            }
        }
        #[cfg(target_os = "android")]
        let mut layer_failed = false;
        for event in self.playback.try_iter() {
            match event {
                #[cfg(target_os = "android")]
                MpvEvent::WindowFailed => layer_failed = true,
                MpvEvent::SkipOffered(seg) => {
                    self.skip = Some(seg);
                    self.offered = Some(Instant::now());
                }
                MpvEvent::SkipWithdrawn => self.skip = None,
                MpvEvent::Skipped(_) => {
                    self.skip = None;
                    // The video has gone on from where the user sent it.
                    self.target.take_if(|target| target.sent.is_some());
                }
                MpvEvent::Seeked { .. } => self.seeked = true,
                MpvEvent::Ended { .. } => {
                    if let Some(sync) = &self.sync {
                        sync.send("NextItem", json!({"PlaylistItemId":sync.entry}));
                    }
                    self.completed = true;
                    self.unattended += u32::from(!was_heard);
                }
                MpvEvent::Closed => self.closing = true,
                _ => (),
            }
        }
        self.follow_night_mode();
        if let Some(Sleep::At(at)) = self.sleep.filter(|_| self.sync.is_none())
            && at <= Instant::now()
        {
            self.sleep = None;
            self.pause();
            self.notice = Some((Instant::now(), t!("Paused by the sleep timer").into()));
        }
        #[cfg(target_os = "android")]
        {
            self.follow_lines();
            self.choose_output(layer_failed && self.track.is_none(), cx);
        }
        // A call has come while the server was asked for this title.
        #[cfg(mobile)]
        if started && self.sound.start() {
            self.player.set_paused(true);
        }
        // The user left the app while the video was loading.
        if cfg!(mobile) && started && self.track.is_none() && !window.is_visible() {
            self.player.set_paused(true);
        }
        // The setting counts episodes. Songs and the parts of an audiobook go on.
        let limit = self.store.get().playback.ask_after_episodes;
        if started && limit > 0 && self.unattended >= limit && self.sync.is_none() && self.track.is_none() {
            self.asking = true;
            self.pause();
        }
        for event in self.control_events.try_iter().collect::<Vec<_>>() {
            let state = self.player.state();
            #[cfg(mobile)]
            if self.sync.is_none() && self.sound.pauses_next(event == MediaControlEvent::Pause, state.ended) {
                continue;
            }
            let position = match event {
                MediaControlEvent::SetPosition(MediaPosition(position)) => position.as_secs_f64(),
                MediaControlEvent::SeekBy(SeekDirection::Forward, by) => state.position + by.as_secs_f64(),
                MediaControlEvent::SeekBy(SeekDirection::Backward, by) => state.position - by.as_secs_f64(),
                MediaControlEvent::SetVolume(volume) => {
                    self.player.set_volume(volume * 100.);
                    continue;
                }
                MediaControlEvent::Raise => {
                    #[cfg(not(mobile))]
                    cx.defer_in(window, |app, window, cx| app.show_from_tray(window, cx));
                    continue;
                }
                MediaControlEvent::Quit => {
                    window.remove_window();
                    continue;
                }
                event => {
                    self.key(
                        match event {
                            MediaControlEvent::Play if state.paused => "space",
                            MediaControlEvent::Pause if !state.paused => "space",
                            MediaControlEvent::Toggle => "space",
                            MediaControlEvent::Next => "next",
                            MediaControlEvent::Previous => "previous",
                            MediaControlEvent::Stop => "stop",
                            MediaControlEvent::Seek(SeekDirection::Forward) => "right",
                            MediaControlEvent::Seek(SeekDirection::Backward) => "left",
                            _ => continue,
                        },
                        window,
                    );
                    continue;
                }
            };
            self.seek(position);
        }
        if self.closing {
            #[cfg(windows)]
            {
                component::Theme::global_mut(cx).tokens.background = self.surface.background;
            }
            #[cfg(target_os = "linux")]
            self.show_hdr(false, window, cx);
            #[cfg(target_os = "android")]
            {
                if let Some(layer) = &mut self.layer {
                    layer.hide(cx);
                }
                self.show_subtitle_pictures(None, &Default::default(), window, cx);
            }
            #[cfg(not(windows))]
            if let Some(old) = self.frame.take() {
                let _ = window.drop_image(old);
            }
            if let Some((_, Some(sheet))) = self.sheet.take() {
                sheet.remove_asset(cx);
            }
            self.track_info.replace(Default::default(), cx);
            if !self.minimized && window.is_fullscreen() != self.fullscreen {
                window.toggle_fullscreen();
            }
            if let Some(session) = &self.session {
                self.player.set_paused(true);
                session.stop()
            }
            let state = self.player.state();
            if state.loaded {
                self.store.update(|s| {
                    s.playback.volume = state.volume;
                    s.playback.muted = state.muted;
                });
            }
            return false;
        }
        if window.mouse_position() != self.mouse {
            self.mouse = window.mouse_position();
            self.has_pointer = !cfg!(mobile);
            // A tap decides on a phone, and not where the last one was.
            if !self.is_on_phone() {
                self.active = Instant::now();
            }
            self.unattended = 0;
        }
        let state = self.player.state();
        if state.loaded
            && self
                .reported
                .is_none_or(|(at, paused)| paused != state.paused || at.elapsed() >= Duration::from_secs(1))
            && let Some(controls) = &mut self.controls
        {
            self.reported = Some((Instant::now(), state.paused));
            let progress = Some(MediaPosition(Duration::from_secs_f64(state.position.max(0.))));
            let _ = controls.set_playback(if state.paused {
                MediaPlayback::Paused { progress }
            } else {
                MediaPlayback::Playing { progress }
            });
            #[cfg(target_os = "linux")]
            let _ = controls.set_volume(state.volume / 100.);
        }
        #[cfg(target_os = "android")]
        self.show_to_system(&state);
        let awake = (state.loaded && !state.paused).then_some(self.track.is_none());
        #[cfg(not(mobile))]
        if self.awake.as_ref().map(|(display, _)| *display) != awake {
            self.awake = awake.map(|display| (display, stay_awake(display)));
        }
        #[cfg(mobile)]
        if self.awake.is_some() != (awake == Some(true)) {
            self.awake = (awake == Some(true)).then(|| stay_awake(true));
        }
        #[cfg(mobile)]
        {
            use super::{mobile, sound::Step};
            let plays = self
                .sound
                .plays(state.loaded && !state.ended, state.paused, state.muted);
            let may_play = self.track.is_some() || window.is_visible();
            match self.sound.step(mobile::sound_news(), plays, may_play) {
                Some(Step::Take) => mobile::take_sound(true, false),
                Some(Step::GiveBack) => mobile::take_sound(false, false),
                Some(Step::Pause) => self.player.set_paused(true),
                // The group has gone on without this video. "Play" gets its place from the server.
                Some(Step::GoOn) if self.sync.is_some() => self.sound.stay_paused(),
                Some(Step::GoOn) => self.player.set_paused(false),
                None => {}
            }
        }
        #[cfg(windows)]
        {
            let (current, display) = &mut self.surface.refresh;
            let wanted = if self.store.get().playback.match_refresh_rate
                && self.track.is_none()
                && !self.minimized
                && window.is_fullscreen()
            {
                state.fps.filter(|_| state.loaded).or(*current)
            } else {
                None
            };
            if *current != wanted {
                *current = wanted;
                let _ = display.send(wanted);
            }
        }
        if !self.adjusting_volume
            && state.loaded
            && (self.volume.read(cx).value().start() - state.volume as f32).abs() >= 0.5
        {
            self.volume
                .update(cx, |slider, cx| slider.set_value(state.volume as f32, window, cx));
        }
        if let Some(rx) = &self.track_request
            && let Ok(info) = rx.try_recv()
        {
            self.track_info.replace(info, cx);
            if let (Some(controls), Some(item), Some(art)) =
                (&mut self.controls, &self.track_info.item, &self.track_info.art)
            {
                let art = if cfg!(windows) {
                    Some(format!("file://{}", art.display()))
                } else {
                    url::Url::from_file_path(art).ok().map(String::from)
                };
                let _ = controls.set_metadata(MediaMetadata {
                    title: Some(&item.name),
                    album: Some(item.album.as_deref().unwrap_or_default()),
                    artist: Some(&match &item.series_name {
                        Some(series) => series.clone(),
                        None => item.artists.join(", "),
                    }),
                    cover_url: art.as_deref(),
                    duration: item.run_time_ticks.map(|t| Duration::from_micros(t.max(0) as u64 / 10)),
                });
            }
            cx.notify();
            self.track_request = None;
        }
        if !self.stats {
            self.server_stats = None;
        } else if let Some(stats) = &mut self.server_stats {
            stats.update();
        } else {
            self.server_stats = client.cloned().map(ServerStats::new);
        }
        self.notice.take_if(|(at, _)| at.elapsed() >= NOTICE_LIFETIME);
        if let Some(rx) = &self.sheet_request
            && let Ok(sheet) = rx.try_recv()
        {
            if let Some((_, Some(old))) = self.sheet.replace(sheet) {
                old.remove_asset(cx);
            }
            cx.notify();
            self.sheet_request = None;
        }
        let now = self.session.as_ref().and_then(PlaybackSession::now_playing);
        let playback = &self.store.get().playback;
        let ending = state.loaded && state.duration.is_some_and(|total| total - state.position <= 30.);
        let next = now
            .as_ref()
            .filter(|now| {
                ending
                    && playback.next_episode_popup
                    && playback.auto_play_next
                    && !self.next_dismissed
                    && self.sync.is_none()
                    && now.item.kind == "Episode"
            })
            .and_then(|_| self.session.as_ref()?.up_next());
        if self.next.as_ref().map(|item| &item.id) != next.as_ref().map(|item| &item.id) {
            self.offered = next.as_ref().map(|_| Instant::now()).or(self.offered);
            self.next = next;
            cx.notify();
        }
        self.follow_target(&state, now.as_ref().map(|now| now.entry_id), cx);
        if let Some(rx) = &self.previews_request
            && let Ok(previews) = rx.try_recv()
        {
            self.previews = previews;
            self.previews_request = None;
        }
        let preview = client.and_then(|client| self.preview_tile(client, &state, window));
        if self.preview != preview {
            self.preview = preview;
            cx.notify();
        }
        if let (Some(tile), Some(client)) = (&self.preview, client)
            && self.sheet_request.is_none()
            && self.sheet.as_ref().is_none_or(|(url, _)| *url != tile.url)
        {
            let (tx, rx) = flume::bounded(1);
            self.sheet_request = Some(rx);
            let (url, client, cache) = (tile.url.clone(), client.clone(), cache.clone());
            cx.background_spawn(async move {
                let sheet = super::cache::artwork(&cache, &client, &url);
                let _ = tx.send((url, sheet));
            })
            .detach();
        }
        if !super::is_tv() || self.minimized {
            self.show_controls(state, window, cx);
        }
        #[cfg(windows)]
        let before = self.output;
        let output = self.output_size(window, cx);
        #[cfg(target_os = "linux")]
        if let Some(gpu) = &mut self.gpu {
            if gpu.error().is_some() {
                self.continue_in_software();
            } else {
                gpu.video.resize(output.width as u32, output.height as u32);
            }
            self.choose_colors(window, cx);
        }
        #[cfg(not(windows))]
        if let Some(surface) = &mut self.surface
            && let Some((width, height, bytes)) = surface.frame(output.width as u32, output.height as u32)
            && let Some(frame) = software_frame(width, height, bytes)
        {
            if let Some(old) = self.frame.replace(frame) {
                let _ = window.drop_image(old);
            }
            cx.notify();
        }
        #[cfg(target_os = "android")]
        self.place_words(window, cx);
        #[cfg(target_os = "android")]
        let ([width, height], stage) = (self.shape(), self.stage(window));
        #[cfg(target_os = "android")]
        if let Some(layer) = &mut self.layer {
            if self.track.is_some() {
                layer.hide(cx);
            } else {
                let state = self.player.state();
                let view = Bounds::new(Point::default(), window.viewport_size());
                let fit = if self.fit == "Fill" {
                    ObjectFit::Fill
                } else {
                    ObjectFit::Contain
                };
                let shown = fit.get_bounds(view, size((width as i32).into(), (height as i32).into()));
                // mpv draws the bars itself, or cuts the edges off. Subtitles may stand on the bars.
                let is_drawn = layer.output() == DRAWN;
                let pixels = |length: Pixels| (f32::from(length) * window.scale_factor()).round() as i32;
                let area = (!is_drawn).then(|| SubtitleArea {
                    width: pixels(view.size.width),
                    height: pixels(view.size.height),
                    side_bars: pixels(shown.left()),
                    upper_bar: pixels(shown.top()),
                });
                let shift = stage.map_or(px(0.), |stage| stage.center().y - view.center().y);
                let own = stage.map_or(view.size, |stage| stage.size);
                layer.show(if is_drawn { own } else { shown.size }, shift, window, cx);
                self.show_subtitle_pictures(area, &state.subtitle_pictures, window, cx);
            }
        }
        #[cfg(windows)]
        unsafe {
            let Surface {
                host, backdrop, top, ..
            } = self.surface;
            if self.track.is_some() || IsIconic(top) != 0 || IsWindowVisible(top) == 0 {
                ShowWindow(host, SW_HIDE);
            } else if self.output.is_none() || before.is_some() {
                let mut r = RECT::default();
                GetClientRect(top, &mut r);
                let mut covered = RECT::default();
                GetClientRect(backdrop, &mut covered);
                if covered.right != r.right || covered.bottom != r.bottom {
                    let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE;
                    SetWindowPos(backdrop, std::ptr::null_mut(), 0, 0, r.right, r.bottom, flags);
                }
                let x = (r.right - output.width) / 2;
                let y = (r.bottom - output.height) / 2;
                let mut old = RECT::default();
                GetWindowRect(host, &mut old);
                MapWindowPoints(std::ptr::null_mut(), top, (&raw mut old).cast(), 2);
                if old.left != x
                    || old.top != y
                    || old.right - old.left != output.width
                    || old.bottom - old.top != output.height
                    || IsWindowVisible(host) == 0
                {
                    let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW;
                    SetWindowPos(host, std::ptr::null_mut(), x, y, output.width, output.height, flags);
                }
            }
        }
        true
    }

    /// Tells Android which song is on. A video pauses when the app is not on the screen, so it has nothing there.
    #[cfg(target_os = "android")]
    fn show_to_system(&mut self, state: &jfc_core::mpv::State) {
        let Some(track) = &self.track else {
            if self.system.end() {
                super::mobile::end_playback();
            }
            return;
        };
        // Between two songs the one before stays.
        if !state.loaded || state.ended {
            return;
        }
        let artists = track.artists.join(", ");
        let is_group = self.sync.is_some();
        let listed = self.listed();
        let cover = self.track_info.art.as_ref().filter(|_| self.track_info.cover.is_some());
        let song = super::playback::Song {
            title: track.name.clone(),
            artist: if artists.is_empty() {
                track.album_artist.clone().unwrap_or_default()
            } else {
                artists
            },
            album: track.album.clone().unwrap_or_default(),
            cover: cover.map(|path| path.display().to_string()).unwrap_or_default(),
            length: state.duration.unwrap_or_default(),
            speed: state.rate,
            is_playing: !state.paused,
            has_previous: is_group || listed.has_previous,
            has_next: is_group || listed.has_next,
        };
        let position = state.position;
        self.system
            .follow(song, position, Instant::now(), super::mobile::show_playback);
    }

    /// The preview picture of the place that the user points at.
    pub(super) fn preview_tile(
        &self,
        client: &Client,
        state: &jfc_core::mpv::State,
        window: &Window,
    ) -> Option<TrickplayTile> {
        let limit = (f32::from(window.rem_size() * 16.) * window.scale_factor()) as u32;
        let ratio = self.seek_hover?;
        let now = self.session.as_ref()?.now_playing()?;
        let sizes = self.previews.get(&now.source.id)?.values();
        let info = sizes
            .clone()
            .filter(|i| i.width >= limit)
            .min_by_key(|i| i.width)
            .or(sizes.max_by_key(|i| i.width))?;
        let time = state.duration.unwrap_or_default() * f64::from(ratio);
        client.trickplay_tile(&now.item.id, &now.source.id, info, time)
    }

    /// Shows the controls or hides them, and draws them again when they show something else.
    fn show_controls(&mut self, state: Arc<jfc_core::mpv::State>, window: &Window, cx: &mut Context<super::Desktop>) {
        let interval = Duration::from_millis(if self.minimized { 1000 } else { 100 });
        let is_on_bar =
            self.controls_visible && self.has_pointer && window.is_window_hovered() && self.is_on_bar(self.mouse);
        let visible = if self.is_on_phone() {
            self.phone_is_open(&state)
        } else {
            self.track.is_some()
                || is_on_bar
                || self.adjusting_volume
                || self.menu.is_some()
                || self.notice.is_some()
                || self.active.elapsed() < Duration::from_secs(3)
                || self.target.is_some()
                || state.paused
                || state.buffering
                || !state.loaded
                || self.skip.is_some()
        };
        if visible != self.controls_visible
            || ((visible || self.stats || self.next.is_some())
                && self.last_controls.as_ref().is_none_or(|(at, previous)| {
                    state.paused != previous.paused
                        || state.loaded != previous.loaded
                        || (at.elapsed() >= interval && !Arc::ptr_eq(previous, &state))
                }))
        {
            self.last_controls = Some((Instant::now(), state));
            cx.notify();
        }
        self.controls_visible = visible;
        if !visible {
            self.seek_hover = None;
        }
        let aimed = self.target.as_ref().filter(|target| target.is_aimed);
        let aimed = aimed.zip(self.osd_total(&self.player.state()));
        let aimed = aimed.map(|(target, total)| (target.position / total) as f32);
        if self.is_aiming || aimed.is_some() {
            self.seek_hover = aimed;
            self.is_aiming = aimed.is_some();
        }
        if self.is_on_phone() {
            let screen = Screen::of(window);
            return self.cover(self.phone_covers(&screen), window, cx);
        }
        let height = window.viewport_size().height;
        let [above, below, hint] = self.bars.get();
        let covered = if visible && self.track.is_none() && !below.is_empty() {
            let top = if hint.is_empty() { below.top() } else { hint.top() };
            // Some letters go below the line.
            [above.bottom() / height, (height - top + window.rem_size()) / height]
        } else {
            [0.; 2]
        };
        self.cover(covered, window, cx);
    }

    /// Moves the subtitles away from what the controls cover, and back.
    pub(super) fn cover(&mut self, covered: [f32; 2], window: &Window, cx: &mut Context<super::Desktop>) {
        if self.covered != covered {
            self.covered = covered;
            cx.notify();
        }
        let playback = &self.store.get().playback;
        if !self.draws_subtitles() || playback.use_mpv_config {
            return;
        }
        let height = f32::from(window.viewport_size().height) * window.scale_factor();
        let output = self.output.map(|output| output.height as f32);
        let output = output.map(|output| [(height - output) / 2., output]);
        let stage = self.stage(window);
        let stage =
            stage.map(|stage| [stage.top(), stage.size.height].map(|side| f32::from(side) * window.scale_factor()));
        let covered = output
            .or(stage)
            .map_or(covered, |drawn| covered_there(covered, height, drawn));
        let places = subtitle_places(playback.subtitle_style.position, covered);
        if self.subtitle_places != places {
            self.subtitle_places = places;
            self.player.set_subtitle_places(places[0], places[1]);
        }
    }

    /// Whether mpv puts the subtitles on the video, and not the app.
    pub(super) fn draws_subtitles(&self) -> bool {
        #[cfg(target_os = "android")]
        return self.layer.as_ref().is_none_or(|layer| layer.output() == DRAWN);
        #[cfg(not(target_os = "android"))]
        true
    }

    pub(super) fn seek(&mut self, seconds: f64) {
        self.target = None;
        match &self.sync {
            Some(sync) => sync.seek(seconds),
            None => self.player.seek(seconds),
        }
    }

    /// The position on the seek bar. The video itself follows a little later.
    pub(super) fn osd_position(&self, state: &jfc_core::mpv::State) -> f64 {
        self.target.as_ref().map_or(state.position, |target| target.position)
    }

    pub(super) fn osd_total(&self, state: &jfc_core::mpv::State) -> Option<f64> {
        state.duration.filter(|total| state.loaded && *total > 0.)
    }

    /// Goes back or forward by as much as the settings say.
    pub(super) fn osd_seek(&mut self, is_back: bool, is_down: bool) {
        let state = self.player.state();
        let playback = &self.store.get().playback;
        let by = if is_back {
            -playback.seek_back
        } else {
            playback.seek_forward
        };
        match self.osd_total(&state) {
            Some(total) => self.osd_go(moved(self.osd_position(&state), by, total), is_down),
            // A channel without an end has no seek bar.
            None if self.sync.is_some() => self.seek(state.position + by),
            None => self.player.seek_by(by),
        }
    }

    /// Shows the position at once. The video follows when no other press comes.
    pub(super) fn osd_go(&mut self, position: f64, is_down: bool) {
        let now = self.session.as_ref().and_then(PlaybackSession::now_playing);
        self.target = now.map(|now| Target {
            entry: now.entry_id,
            position,
            pressed: Instant::now(),
            is_down,
            is_aimed: is_down,
            sent: None,
        });
    }

    /// Moves the video to where the user wants it, if it is not on its way yet.
    pub(super) fn osd_send(&mut self) -> bool {
        let Some(target) = self.target.take_if(|target| target.sent.is_none()) else {
            return false;
        };
        self.seek(target.position);
        self.target = Some(Target {
            sent: Some(Instant::now()),
            ..target
        });
        true
    }

    /// Sends the video to its target when no other press has come, and forgets the target when the video is there.
    fn follow_target(&mut self, state: &jfc_core::mpv::State, entry: Option<u64>, cx: &mut Context<super::Desktop>) {
        let old = self.target.take_if(|target| {
            let is_there = !state.seeking && (state.position - target.position).abs() < CLOSE;
            let is_done = |at: Instant| at.elapsed() > LOST || (is_there && at.elapsed() > WAIT[1]);
            Some(target.entry) != entry || target.sent.is_some_and(is_done)
        });
        if old.is_some() {
            cx.notify();
        }
        self.follow_key(state, cx);
        let is_due = |target: &Target| target.pressed.elapsed() >= WAIT[usize::from(!target.is_down)];
        if self.target.as_ref().is_some_and(is_due) {
            self.osd_send();
        }
    }

    pub(super) fn offers(&self) -> Vec<Offer> {
        let next = self.next.iter().flat_map(|_| [Offer::PlayNext, Offer::Hide]);
        self.skip_label().map(|_| Offer::Skip).into_iter().chain(next).collect()
    }

    pub(super) fn take_offer(&mut self, offer: Offer, window: &mut Window) {
        self.taken = Some(Instant::now());
        match offer {
            Offer::Skip => self.key("skip", window),
            Offer::PlayNext => self.key("next", window),
            Offer::Hide => self.next_dismissed = true,
        }
    }

    /// Somebody who presses OK just when something is offered wants to pause.
    pub(super) fn has_new_offer(&self) -> bool {
        self.offered.is_some_and(|at| at.elapsed() < QUICK)
    }

    /// What Enter, the space bar and OK of a gamepad do: they take what the video offers, or pause it.
    pub(super) fn confirm(&mut self, window: &mut Window) {
        if self.taken.is_some_and(|at| at.elapsed() < QUICK) {
            return;
        }
        // After a pause the user wants to go on.
        let is_free = !self.asking && !self.player.state().paused && !self.has_new_offer();
        match self.offers().first() {
            Some(offer) if is_free => self.take_offer(*offer, window),
            _ => self.key("space", window),
        }
    }

    pub(super) fn chapters(&self) -> Vec<(f64, String)> {
        let mut chapters: Vec<_> = match self.session.as_ref().and_then(PlaybackSession::now_playing) {
            Some(now) if !now.item.chapters.is_empty() => now
                .item
                .chapters
                .iter()
                .map(|c| (c.start_position_ticks as f64 / 10_000_000., c.name.clone()))
                .collect(),
            _ => self
                .player
                .state()
                .chapters
                .iter()
                .map(|c| (c.time, c.title.clone()))
                .collect(),
        };
        for (i, (_, name)) in chapters.iter_mut().enumerate().filter(|(_, (_, name))| name.is_empty()) {
            *name = t!("Chapter %{number}", number = i + 1);
        }
        chapters
    }

    /// HDR if the video has it and the screen shows it, whatever the user moves or switches in the meantime.
    #[cfg(target_os = "linux")]
    fn choose_colors(&mut self, window: &Window, cx: &mut Context<super::Desktop>) {
        if !cx.has_global::<super::hdr::Layer>() {
            return;
        }
        let is_wanted = self.track.is_none() && self.store.get().playback.video_output != "gpu";
        let state = self.player.state();
        if let Some(gpu) = &mut self.gpu {
            // While the next video loads, nothing is known. Then it stays as it was, or two HDR videos would have SDR between them.
            if state.transfer.is_some() {
                gpu.light = state.light;
            }
            let light = gpu.light.filter(|_| is_wanted);
            gpu.video.set_hdr(cx.global_mut::<super::hdr::Layer>().modifiers(light));
        }
        let has_frame = self.gpu.as_ref().is_some_and(|gpu| gpu.hdr_frame.is_some());
        self.show_hdr(has_frame && !self.minimized, window, cx);
        cx.global_mut::<super::hdr::Layer>()
            .raise(window.is_fullscreen() && window.is_blank());
    }

    /// Makes the window transparent, with the video below it, or draws the video in the window again.
    #[cfg(target_os = "linux")]
    fn show_hdr(&mut self, is_on: bool, window: &Window, cx: &mut Context<super::Desktop>) {
        if is_on == self.hdr.is_some() {
            return;
        }
        let background = &mut component::Theme::global_mut(cx).tokens.background;
        if let Some(before) = self.hdr.take() {
            *background = before;
            cx.global_mut::<super::hdr::Layer>().hide();
            window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        } else {
            self.hdr = Some(std::mem::replace(background, transparent_black().into()));
            if let Some(gpu) = &mut self.gpu {
                gpu.frame = None;
            }
            window.set_background_appearance(WindowBackgroundAppearance::Transparent);
        }
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    fn continue_in_software(&mut self) {
        let Some(gpu) = self.gpu.take() else { return };
        let is_unsupported = gpu.error.is_none() || (gpu.frame.is_none() && gpu.hdr_frame.is_none());
        use_software(gpu.error().map_or("", String::as_str), is_unsupported);
        self.player.stop();
        drop(gpu);
        self.attach_software();
    }

    /// The decoders of Android do not say that a frame is interlaced, so mpv gets to know it from the server.
    #[cfg(target_os = "android")]
    fn follow_lines(&mut self) {
        let Some(now) = self.session.as_ref().and_then(PlaybackSession::now_playing) else {
            return;
        };
        let playback = &self.store.get().playback;
        let mode = deinterlace(&now, &playback.deinterlace);
        if self.deinterlace != Some(mode) {
            self.deinterlace = Some(mode);
            // The file of the user for mpv decides alone.
            if !playback.use_mpv_config {
                self.player.set_deinterlace(mode);
            }
        }
    }

    /// Picks how the video reaches the screen, and another way if the last one `failed`.
    #[cfg(target_os = "android")]
    fn choose_output(&mut self, failed: bool, cx: &mut App) {
        let (Some(session), Some(layer)) = (&self.session, &mut self.layer) else {
            return;
        };
        let Some(now) = session.now_playing() else { return };
        if failed && layer.output() == DRAWN {
            layer.hide(cx);
            self.player.stop();
            self.player.set_subtitle_area(None);
            self.layer = None;
            self.attach_software();
            let message = t!("The graphics chip cannot show this video. The processor draws it, which is slow.");
            self.notice = Some((Instant::now(), message.into()));
            return;
        }
        if failed {
            self.player.stop();
            self.refused = Some(now.item.id.clone());
        }
        let playback = &self.store.get().playback;
        let has_lines = self.deinterlace == Some("yes");
        let is_direct = playback.hwdec == "auto-safe"
            && self.refused.as_ref() != Some(&now.item.id)
            // Some TVs show nothing if the layer is larger than the screen.
            && self.fit != "Cover"
            && match playback.video_output.as_str() {
                "direct" => true,
                "gpu" => false,
                _ => !has_lines && fits_direct(&now),
            };
        // The graphics chip shows the frames of "mediacodec", and mpv cannot change them.
        let is_copied = !is_direct && playback.hwdec == "auto-safe" && has_lines;
        if self.is_copied != is_copied {
            self.is_copied = is_copied;
            self.player
                .set_hwdec(if is_copied { "mediacodec-copy" } else { "mediacodec" });
        }
        layer.set_output(if is_direct { DIRECT } else { DRAWN });
        if failed {
            session.restart();
        }
    }

    #[cfg(target_os = "android")]
    fn show_subtitle_pictures(
        &mut self,
        area: Option<SubtitleArea>,
        pictures: &[Arc<Vec<SubtitlePicture>>; 2],
        window: &mut Window,
        cx: &mut Context<super::Desktop>,
    ) {
        self.player.set_subtitle_area(area);
        for (old, new) in self.subtitle_pictures.iter_mut().zip(pictures) {
            if !Arc::ptr_eq(&old.source, new) {
                let pictures = SubtitlePictures::new(new.clone());
                for (_, image) in std::mem::replace(old, pictures).images {
                    let _ = window.drop_image(image);
                }
                cx.notify();
            }
        }
    }

    /// The size that mpv draws in, in pixels. It stands in the middle of the window.
    /// mpv squeezes picture subtitles into the video, or gives them its whole output. Many copies of a film leave out
    /// its black bars, and then only an output with the shape of the disc puts them where they belong.
    fn output_size(&mut self, window: &Window, cx: &mut Context<super::Desktop>) -> Size<i32> {
        let scale = window.scale_factor();
        if let Some(stage) = self.stage(window) {
            return stage.size.map(|side| (f32::from(side) * scale).round() as i32);
        }
        let view = window
            .viewport_size()
            .map(|side| (f32::from(side) * scale).round() as i32);
        let state = self.player.state();
        let place = state.placement;
        // The libmpv for Android does all this itself, see `android/libmpv`.
        let has_shape = !cfg!(target_os = "android")
            && place.keeps_shape
            && !place.shifts.contains(&true)
            // `panscan` can also hide a part of the bars only.
            && [0., 1.].contains(&place.panscan)
            && state.width > 0
            && state.height > 0;
        let video = state.width as f32 / state.height as f32;
        let now = self.session.as_ref().and_then(PlaybackSession::now_playing);
        let disc = now.filter(|_| has_shape).and_then(|now| disc_shape(&now, video));
        let output = disc.map(|disc| match place.panscan > 0. {
            true => view,
            false => disc_area(view, video, disc),
        });
        if output.is_some() && place.subtitles_on_bars == Some(false) {
            self.player.set_subtitles_on_bars(true);
            self.subtitles_on_bars = true;
        } else if output.is_none() && std::mem::take(&mut self.subtitles_on_bars) {
            self.player.set_subtitles_on_bars(false);
        }
        if self.output != output {
            self.output = output;
            cx.notify();
        }
        output.unwrap_or(view)
    }

    /// The width and the height of the video, or of a usual one as long as nobody knows.
    pub(super) fn shape(&self) -> [i64; 2] {
        let state = self.player.state();
        let demuxed = state.tracks.iter().find(|t| t.kind == "video" && t.demux_w > 0);
        match demuxed {
            _ if state.width > 0 => [state.width, state.height],
            Some(track) => [track.demux_w, track.demux_h],
            None => [16, 9],
        }
    }

    /// The part of the window that mpv draws, if it is not the whole one. On an upright phone the video needs less than
    /// a third of it, and the app moves it up to make room for a list.
    fn stage(&self, window: &Window) -> Option<Bounds<Pixels>> {
        let screen = Screen::of(window);
        if !self.is_on_phone() || !screen.is_upright() || self.fit != "Auto" {
            return None;
        }
        let picture = self.phone_picture(&screen);
        let video = picture.size.width / picture.size.height;
        let now = self.session.as_ref().and_then(PlaybackSession::now_playing);
        let disc = now.and_then(|now| disc_shape(&now, video));
        let scale = window.scale_factor();
        let whole = |side: Pixels| (f32::from(side) * scale).round();
        let view = window.viewport_size().map(|side| whole(side) as i32);
        let height = disc.map_or(whole(picture.size.height), |disc| {
            disc_area(view, video, disc).height as f32
        });
        // Between two pixels the picture would not be sharp.
        let top = (whole(picture.center().y) - height / 2.).round();
        Some(Bounds::new(
            point(px(0.), px(top / scale)),
            size(window.viewport_size().width, px(height / scale)),
        ))
    }

    /// mpv only draws on the picture, which is small on an upright phone, and it cannot draw over the controls. So the
    /// app draws the words of an upright video, and the ones that stand above the controls. Styled text belongs to its
    /// place on the picture, and so do pictures. All of them go away while a finger moves the position.
    #[cfg(target_os = "android")]
    fn place_words(&mut self, window: &Window, cx: &mut Context<super::Desktop>) {
        let state = self.player.state();
        let screen = Screen::of(window);
        let is_drawn = self.draws_subtitles();
        let playback = &self.store.get().playback;
        let is_ours = self.is_on_phone() && !playback.use_mpv_config;
        let is_seeking = is_ours && self.phone_is_seeking();
        let now = self.session.as_ref().and_then(PlaybackSession::now_playing);
        let is_own = is_ours && (screen.is_upright() || self.controls_visible);
        let streams = now.as_ref().map_or([None; 2], |now| {
            [now.subtitle_stream_index, now.second_subtitle_index].map(|index| {
                let mut streams = now.source.media_streams.iter();
                streams.find(|stream| stream.kind == "Subtitle" && stream.index == index)
            })
        });
        let has_words = |stream| has_plain_words(stream, playback.subtitle_style.override_styled);
        let own = streams.map(|stream| is_own && stream.is_some_and(has_words));
        let scale = if is_ours && !screen.is_upright() {
            f64::from(screen.words() / window.viewport_size().height) * LIKE_OURS
        } else {
            1.
        };
        let sizes = streams.map(|stream| size_in_mpv(stream, scale));
        let drawn = own.map(|own| !own && !is_seeking);
        if self.words_drawn != (drawn, sizes) {
            self.words_drawn = (drawn, sizes);
            self.player.set_subtitles_drawn(drawn, sizes);
            cx.notify();
        }
        let words = [&state.subtitle, &state.second_subtitle];
        let mut subtitles = [0, 1].map(|n| {
            if !is_drawn || own[n] {
                words[n].clone()
            } else {
                String::new()
            }
        });
        if self.track.is_some() || is_seeking {
            subtitles = Default::default();
        }
        if self.subtitles != subtitles {
            self.subtitles = subtitles;
            cx.notify();
        }
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn attach_software(&mut self) {
        match SoftwareVideo::attach((*self.player).clone()) {
            Ok(surface) => {
                self.surface = Some(surface);
                if self.store.get().playback.hwdec == "auto-safe" {
                    self.player.set_hwdec("auto-copy");
                }
                if let Some(session) = &self.session {
                    session.restart();
                }
            }
            Err(e) => {
                self.error = Some(e.to_string());
                self.closing = true;
            }
        }
    }

    /// Scrolls the menu that opens to what is on.
    fn show_choice(&mut self, state: &jfc_core::mpv::State) {
        self.menu_scroll = ScrollHandle::new();
        let now = self.session.as_ref().and_then(PlaybackSession::now_playing);
        let Some((kind, now)) = self.menu.zip(now) else { return };
        let mut choices = self.choices(kind, &now, state).into_iter();
        let above = self.steppers(kind, &now, state).len();
        let at = choices.position(|entry| entry.is_on && !entry.choice.is_switch());
        // The first lines can be seen without that.
        if let Some(at) = at.map(|at| at + above).filter(|at| *at > 4) {
            // The entries before it show that the list goes on there.
            self.menu_scroll.scroll_to_top_of_item(at - 2);
        }
    }

    /// The lines of a menu for the delay and the size.
    pub(super) fn steppers(&self, kind: &str, now: &NowPlaying, state: &jfc_core::mpv::State) -> Vec<Stepper> {
        let is_shown = kind == "Subtitle" && now.subtitle_stream_index != NO_SUBTITLE;
        let has_size = kind == "Subtitle" && self.has_subtitle_size(now);
        let delay = |delay: f64, set: fn(&Self, f64)| Stepper {
            label: t!("Delay"),
            value: t!("%{time} ms", time = (delay * 1000.).round() as i64),
            steps: [Some(delay - 0.05), Some(0.), Some(delay + 0.05)],
            set,
        };
        let mut steppers = Vec::new();
        if kind == "Audio" {
            steppers.push(delay(state.audio_delay, |video, delay| {
                video.player.set_audio_delay(delay);
            }));
        } else if is_shown {
            steppers.push(delay(state.subtitle_delay, |video, delay| {
                video.player.set_subtitle_delay(delay);
            }));
        }
        if has_size {
            let size = self.store.get().playback.subtitle_style.size;
            let mut sizes = SUBTITLE_SIZES.iter().map(|(size, _)| *size);
            steppers.push(Stepper {
                label: t!("Size"),
                value: size_label(size),
                steps: [
                    sizes.clone().rfind(|other| *other < size),
                    None,
                    sizes.find(|other| *other > size),
                ],
                set: Self::set_subtitle_size,
            });
        }
        steppers
    }

    /// Keeps the marks that have changed.
    pub(super) fn set_marks(&mut self, marks: &[UserData]) {
        let marks = marks.iter().map(|mark| (mark.item_id.clone(), mark.clone()));
        self.marks.extend(marks);
        if let Some(track) = &mut self.track
            && let Some(mark) = self.marks.get(&track.id)
        {
            track.user_data = mark.clone();
        }
    }

    /// Whether what plays is a song, and if it is a favorite. An audiobook has a page for that.
    pub(super) fn is_favorite_song(&self) -> Option<bool> {
        let song = self.track.as_ref().filter(|track| track.kind == "Audio")?;
        Some(song.user_data.is_favorite)
    }

    /// Remembers that somebody is there.
    pub(super) fn touch(&mut self) {
        self.active = Instant::now();
        self.unattended = 0;
        self.asking = false;
    }

    /// Whether a key was pressed, and does not only come again while it is down.
    pub(super) fn is_new_press(&mut self, key: &str, lasts: Duration) -> bool {
        Held::follow(&mut self.held, key, lasts)
    }

    /// A key that goes back or forward is down. The first press moves its own distance, and `follow_key` goes on.
    pub(super) fn hold(&mut self, key: &str, is_back: bool) {
        if self.is_new_press(key, LET_GO) {
            self.osd_seek(is_back, true);
            let from = self.target.as_ref().map(|target| (target.position, is_back));
            if let Some(held) = &mut self.held {
                held.from = from;
            }
        }
    }

    /// Moves the position while a key is down. The pace depends on the time only, because every system repeats a key at
    /// another speed.
    fn follow_key(&mut self, state: &jfc_core::mpv::State, cx: &mut Context<super::Desktop>) {
        let total = self.osd_total(state);
        let target = self
            .target
            .as_mut()
            .filter(|target| target.is_down && target.sent.is_none());
        let Some(((held, target), total)) = self.held.as_ref().zip(target).zip(total) else {
            return;
        };
        let now = Instant::now();
        let way = held.way(now, total);
        let Some((from, is_back)) = held.from.filter(|_| way > 0.) else {
            return;
        };
        let position = moved(from, if is_back { -way } else { way }, total);
        target.pressed = now.min(held.seen + held.lasts);
        if target.position != position {
            target.position = position;
            cx.notify();
        }
    }

    /// A key was let go.
    pub(super) fn release(&mut self, key: &str) {
        let held = self.held.take_if(|held| held.key == key);
        let is_seek = held.is_some_and(|held| held.from.is_some());
        if let Some(target) = self.target.as_mut().filter(|_| is_seek) {
            target.is_down = false;
        }
    }

    pub fn key(&mut self, key: &str, window: &mut Window) {
        let state = self.player.state();
        let settings = self.store.get();
        self.touch();
        let key = match key {
            "n" => "next",
            "p" => "previous",
            key => key,
        };
        let percent = key.parse::<u8>().ok().filter(|n| *n < 10);
        #[cfg(mobile)]
        if matches!(key, "space" | "k" | "next" | "previous") {
            self.sound.pauses_next(false, false);
        }
        match key {
            "escape" if self.menu.is_some() => self.menu = None,
            "escape" if self.stats && self.has_phone_form() => self.stats = false,
            "escape" if self.next.is_some() => self.next_dismissed = true,
            "escape" if window.is_fullscreen() => window.toggle_fullscreen(),
            "escape" | "back" if self.track.is_some() && self.sync.is_none() => self.minimized = true,
            "escape" | "back" | "stop" => {
                if let Some(sync) = &self.sync {
                    sync.send("Stop", Value::Null);
                }
                self.closing = true;
            }
            "space" | "k" | "next" | "previous" if self.sync.is_some() => {
                let sync = self.sync.as_ref().unwrap();
                match key {
                    "space" | "k" => sync.send(if state.paused { "Unpause" } else { "Pause" }, Value::Null),
                    "next" => sync.send("NextItem", json!({"PlaylistItemId":sync.entry})),
                    _ => sync.send("PreviousItem", json!({"PlaylistItemId":sync.entry})),
                }
            }
            "home" => self.seek(0.),
            "end" => self.seek(state.duration.unwrap_or(state.position)),
            "pageup" | "pagedown" => {
                let position = self.osd_position(&state);
                if let Some(start) = chapter_near(&self.chapters(), position, state.duration, key == "pageup") {
                    self.osd_go(start, false);
                }
            }
            _ if percent.is_some() => {
                if let Some(total) = state.duration {
                    self.seek(total * f64::from(percent.unwrap()) / 10.);
                }
            }
            "backspace" if self.sync.is_none() => {
                if let Some(session) = &self.session
                    && let Some(channel) = session.last_channel()
                {
                    session.play(vec![channel], 0, Default::default());
                }
            }
            "," | "." if self.sync.is_none() && self.track.is_none() => self.player.frame_step(key == "."),
            "f" | "f11" => window.toggle_fullscreen(),
            "i" => self.stats = !self.stats,
            "decoder" => {
                let gpu = settings.playback.hwdec == "no";
                self.store
                    .update(|s| s.playback.hwdec = if gpu { "auto-safe" } else { "no" }.into());
                #[cfg(windows)]
                let copies = false;
                #[cfg(not(windows))]
                let copies = self.surface.is_some();
                #[cfg(target_os = "android")]
                {
                    self.refused = None;
                    self.is_copied = false;
                }
                self.player.set_hwdec(match (gpu, copies) {
                    (false, _) => "no",
                    (true, false) if cfg!(target_os = "android") => "mediacodec",
                    (true, false) => "auto-safe",
                    (true, true) => "auto-copy",
                });
            }
            "space" | "k" => self.player.set_paused(!state.paused),
            "m" => self.player.set_muted(!state.muted),
            "up" => self.player.set_volume(state.volume + 5.),
            "down" => self.player.set_volume(state.volume - 5.),
            "left" | "j" => self.osd_seek(true, false),
            "right" | "l" => self.osd_seek(false, false),
            "Version" | "Quality" | "Audio" | "Subtitle" | "Chapters" | "Speed" | "Queue" | "Aspect" | "Sleep"
            | MORE => {
                let mut menus = MENUS.into_iter().chain([MORE]);
                self.menu = menus.find(|v| *v == key && self.menu != Some(*v));
                if self.has_phone_form() {
                    self.phone_show_choice(&Screen::of(window));
                } else {
                    self.show_choice(&state);
                }
            }
            "skip" => {
                self.target = None;
                self.player.accept_skip();
            }
            "next" => {
                if let Some(s) = &self.session {
                    s.next()
                }
            }
            "previous" => {
                if let Some(s) = &self.session {
                    s.previous()
                }
            }
            _ => (),
        }
    }
}

/// The menus of the player, in the order that they have behind the three dots. A TV has the same ones.
pub(super) const MENUS: [&str; 9] = [
    "Quality", "Speed", "Queue", "Aspect", "Sleep", "Version", "Audio", "Subtitle", "Chapters",
];
/// The three dots.
pub(super) const MORE: &str = "More";

/// The name of a menu and its icon.
pub(super) fn menu_face(kind: &str) -> (&'static str, IconName) {
    match kind {
        "Version" => (t!("Version"), IconName::Layers),
        "Quality" => (t!("Quality"), IconName::SlidersHorizontal),
        "Audio" => (t!("Audio"), IconName::AudioLines),
        "Subtitle" => (t!("Subtitles"), IconName::Captions),
        "Chapters" => (t!("Chapters"), IconName::BookOpen),
        "Speed" => (t!("Playback speed"), IconName::Gauge),
        "Queue" => (t!("Play queue"), IconName::ListVideo),
        "Aspect" => (t!("Aspect ratio"), IconName::Proportions),
        "Sleep" => (t!("Sleep timer"), IconName::Moon),
        _ => (t!("More"), IconName::Ellipsis),
    }
}

/// The page of a song on the desktop.
const SONG_PAGE: u32 = 0x101319;

/// The width of a button, and of the slider for the volume with its number, in rem.
const BUTTON: f32 = 2.5;
const VOLUME: f32 = 9.;

/// The buttons at the right side of the bar, in their order. "m" also has the volume.
pub(super) const BUTTONS: [&str; 13] = [
    "favorite",
    "m",
    "Speed",
    "backspace",
    "Chapters",
    "Queue",
    "Sleep",
    "Aspect",
    "Version",
    "Quality",
    "Audio",
    "Subtitle",
    "f",
];

/// What a phone does not have. It has its own keys for the volume, and nobody falls asleep in front of it.
pub(super) const NOT_ON_PHONES: [&str; 2] = ["m", "Sleep"];

/// Whether there is such a button or menu at all.
fn is_known(key: &str, is_phone: bool) -> bool {
    !is_phone || !NOT_ON_PHONES.contains(&key)
}

/// Whether "Stop" stands in a list on the page of a song. Back only makes the song small, and the small bar of a phone has
/// no button for it.
fn stops_in_list(is_phone: bool, is_song: bool) -> bool {
    is_phone && is_song
}

/// Parts these buttons into the ones of the row and the ones behind the three dots. When the row has no room for all of
/// them, only what people use all the time stays there, and what is `on`. The sizes are in rem.
fn fit_buttons(
    buttons: Vec<&'static str>,
    on: &[&str],
    steps: usize,
    times: f32,
    width: f32,
) -> (Vec<&'static str>, Vec<&'static str>) {
    let size = |key: &&str| if *key == "m" { BUTTON + VOLUME } else { BUTTON };
    let taken = steps as f32 * BUTTON + times + buttons.iter().map(size).sum::<f32>();
    if taken <= width {
        return (buttons, Vec::new());
    }
    let stays = |key: &&str| matches!(*key, "favorite" | "Audio" | "Subtitle" | "backspace") || on.contains(key);
    buttons.into_iter().partition(stays)
}

/// How far a key moves the position after `held` seconds: a minute of the video in a second at first, twice as fast with
/// every further second, and never more than a tenth of the video in a second.
fn reach(held: f64, total: f64) -> f64 {
    let most = total / 10.;
    let first = most.min(60.);
    let growing = held.min((most / first).log2());
    first * (growing.exp2() - 1.) / std::f64::consts::LN_2 + most * (held - growing)
}

/// The position after a press. The end is not in reach, because the video would be over.
pub(super) fn moved(from: f64, by: f64, total: f64) -> f64 {
    let end = total - (total * 0.01).clamp(0.5, 5.);
    (from + by).clamp(0., end.max(from))
}

/// How much of the part that mpv draws is covered, when `covered` counts for the whole `window`. This part has its upper
/// edge and its height. Some of the controls can lie next to it.
fn covered_there([above, below]: [f32; 2], window: f32, [top, height]: [f32; 2]) -> [f32; 2] {
    let under = window - top - height;
    [(above * window - top) / height, (below * window - under) / height]
}

/// Where mpv puts the two subtitles when the controls have `covered` these parts of its output.
fn subtitle_places(own: i64, covered: [f32; 2]) -> [i64; 2] {
    // mpv leaves some room to the edge itself.
    let [above, below] = covered.map(|part| (part * 100. - 4.).max(0.).ceil() as i64);
    [own.min(100 - below).max(above), above]
}

/// The buttons that move in the video or to another one, on the desktop and on a TV. Each name is the key that does it.
pub(super) fn steps(has_previous: bool, has_chapters: bool, has_next: bool) -> Vec<&'static str> {
    let steps = [
        ("previous", has_previous),
        ("pagedown", has_chapters),
        ("space", true),
        ("left", true),
        ("right", true),
        ("pageup", has_chapters),
        ("next", has_next),
    ];
    let steps = steps.into_iter().filter(|(_, is_shown)| *is_shown);
    steps.map(|(key, _)| key).collect()
}

/// The width of the times in rem. It must not change while the video plays, because the row would get another form.
fn times_width(position: f64, total: f64) -> f32 {
    // A digit is about half as wide as a line of text is high, and there is some room at both sides.
    let longest = [position, total].map(|time| timestamp(time).len()).into_iter().max();
    (longest.unwrap_or_default() * 2 + 3) as f32 * 0.5 + 1.
}

/// How the buttons of the bar fit into the window.
struct Row {
    steps: Vec<&'static str>,
    clock: [String; 2],
    times_on_seek_bar: bool,
    /// The ones of `BUTTONS` that are not behind the three dots.
    buttons: Vec<&'static str>,
    has_dots: bool,
    has_two_lines: bool,
}

pub(super) fn step_icon(key: &str, is_paused: bool) -> IconName {
    match key {
        "previous" => IconName::SkipBack,
        "pagedown" => IconName::ChevronFirst,
        "space" if is_paused => IconName::Play,
        "space" => IconName::Pause,
        "left" => IconName::RotateCcw,
        "right" => IconName::RotateCw,
        "pageup" => IconName::ChevronLast,
        _ => IconName::SkipForward,
    }
}

/// A circle arrow with the seconds that it moves. The `side` is in rem.
pub(super) fn jump_icon(icon: IconName, seconds: f64, side: f32) -> Div {
    let number = seconds.to_string();
    let size = side * if number.len() < 3 { 0.36 } else { 0.27 };
    let arrow: &[u8] = match icon {
        IconName::RotateCcw => include_bytes!("../assets/jump-back.svg"),
        _ => include_bytes!("../assets/jump-forward.svg"),
    };
    div()
        .relative()
        .flex_none()
        .size(rems(side))
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::default().data(arrow).absolute().top_0().left_0().size(rems(side)))
        .child(
            div()
                .relative()
                // The middle of the circle.
                .top(rems(side / 24.))
                .text_size(rems(size))
                .line_height(rems(size))
                .font_weight(FontWeight::BOLD)
                .child(number),
        )
}

pub(super) fn step_label(key: &str, is_paused: bool, playback: &jfc_core::store::Playback) -> String {
    match key {
        "previous" => t!("Previous").into(),
        "pagedown" => t!("Previous chapter").into(),
        "space" if is_paused => t!("Play").into(),
        "space" => t!("Pause").into(),
        "left" => plural!(
            "Back %{count} second",
            "Back %{count} seconds",
            count = playback.seek_back
        ),
        "right" => plural!(
            "Forward %{count} second",
            "Forward %{count} seconds",
            count = playback.seek_forward
        ),
        "pageup" => t!("Next chapter").into(),
        _ => t!("Next").into(),
    }
}

/// Where the chapter after the `position` starts, or the one before it. There is none after the last one.
pub(super) fn chapter_near(
    chapters: &[(f64, String)],
    position: f64,
    total: Option<f64>,
    is_next: bool,
) -> Option<f64> {
    let mut starts = chapters.iter().map(|(start, _)| *start);
    if is_next {
        // A video can stop a little before the start, and chapters of another version can be after the end.
        let is_later = |start: &f64| *start > position + 0.1 && total.is_none_or(|total| *start < total);
        starts.find(is_later)
    } else {
        starts.rfind(|start| *start < position - 3.).or(Some(0.))
    }
}

/// Whether the decoder may write the video straight to the screen. The app draws the subtitles on top.
/// Only mpv has the look of styled text, but HDR and 4K are worth more than that look.
#[cfg(any(test, target_os = "android"))]
fn fits_direct(now: &NowPlaying) -> bool {
    let shown = [now.subtitle_stream_index, now.second_subtitle_index];
    let streams = now.source.media_streams.iter();
    let mut subtitles = streams.filter(|s| s.kind == "Subtitle" && shown.contains(&s.index));
    is_better(now) || !subtitles.any(|s| matches!(s.codec.as_str(), "ass" | "ssa"))
}

/// Whether the video is HDR or larger than 1080p.
#[cfg(any(test, target_os = "android"))]
fn is_better(now: &NowPlaying) -> bool {
    now.source.video().is_some_and(|video| {
        let (width, height) = (video.width.unwrap_or_default(), video.height.unwrap_or_default());
        quality::range(video).is_some() || width > 1920 || height > 1080
    })
}

/// What mpv has to do about the lines of an interlaced picture when the user has set this `mode`. No such video is
/// `is_better`. "auto" leaves it to the frames.
#[cfg(any(test, target_os = "android"))]
fn deinterlace(now: &NowPlaying, mode: &str) -> &'static str {
    match mode {
        "yes" if !is_better(now) => "yes",
        "auto" if now.source.video().is_some_and(|video| video.is_interlaced) => "yes",
        "yes" | "auto" => "auto",
        _ => "no",
    }
}

/// The width of the disc divided by its height, if picture subtitles are on and the `video` has another shape.
fn disc_shape(now: &NowPlaying, video: f32) -> Option<f32> {
    let mut streams = now.source.media_streams.iter();
    let subtitle = streams.find(|s| s.kind == "Subtitle" && s.index == now.subtitle_stream_index)?;
    let video_size = now.source.video().map(|video| (video.width, video.height));
    let is_whole = subtitle.width.is_some() && video_size == Some((subtitle.width, subtitle.height));
    if subtitle.is_text_subtitle_stream || is_whole || !now.has_subtitle(subtitle.index) {
        return None;
    }
    let disc = match (subtitle.width, subtitle.height) {
        (Some(width), Some(height)) if width > 720 && height > 0 => width as f32 / height as f32,
        // The pixels of SD discs are not square, and the subtitles do not say it.
        _ if video > 1.5 => 16. / 9.,
        _ => 4. / 3.,
    };
    ((video / disc - 1.).abs() > 0.01).then_some(disc)
}

/// The part of `view` that the `disc` takes when the video is as large as possible.
fn disc_area(view: Size<i32>, video: f32, disc: f32) -> Size<i32> {
    let (width, height) = (view.width as f32, view.height as f32);
    let shown = size(width.min(height * video), height.min(width / video));
    // An odd rest would put the picture between two pixels.
    let even = |side: f32, whole: i32| {
        let side = side.round() as i32;
        side + (whole - side) % 2
    };
    // mpv rounds the size of the video, so without some room it could lose a row.
    let least = size((shown.width + 2. * video).min(width), (shown.height + 2.).min(height));
    size(
        even((shown.height * disc).clamp(least.width, width), view.width),
        even((shown.width / disc).clamp(least.height, height), view.height),
    )
}

/// Picture subtitles and where they stand on the screen, in its pixels.
#[cfg(target_os = "android")]
#[derive(Default)]
struct SubtitlePictures {
    source: Arc<Vec<SubtitlePicture>>,
    images: Vec<(Bounds<i32>, Arc<RenderImage>)>,
}

#[cfg(target_os = "android")]
impl SubtitlePictures {
    fn new(source: Arc<Vec<SubtitlePicture>>) -> Self {
        let images = source.iter().filter_map(|picture| {
            let place = Bounds::new(
                point(picture.left, picture.top),
                size(picture.shown_width, picture.shown_height),
            );
            let pixels = without_opacity(&picture.pixels);
            Some((place, software_frame(picture.width, picture.height, pixels)?))
        });
        let images = images.collect();
        Self { source, images }
    }
}

/// mpv multiplies the colors by the opacity. The renderer does that itself.
#[cfg(any(test, target_os = "android"))]
fn without_opacity(pixels: &[u8]) -> Vec<u8> {
    let divide = |pixel: &[u8; 4]| {
        let [colors @ .., alpha] = *pixel;
        let alpha = u32::from(alpha);
        let [b, g, r] = colors.map(|c| {
            (u32::from(c) * 255 + alpha / 2)
                .checked_div(alpha)
                .unwrap_or(0)
                .min(255) as u8
        });
        [b, g, r, alpha as u8]
    };
    pixels.as_chunks().0.iter().flat_map(divide).collect()
}

/// Where the app puts the words of a subtitle.
#[cfg(any(test, target_os = "android"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum WordsAt {
    /// Over the video as mpv does it: 100 is the bottom and 0 the top. They keep away from what the controls have
    /// covered at the top and at the bottom.
    #[cfg(target_os = "android")]
    Video(i64, [Pixels; 2]),
    /// Below this line, or above the other one.
    Below(Pixels),
    Above(Pixels),
}

/// Draws the lines of a subtitle as mpv does. The sizes are for a window with 720 of these `unit`s.
#[cfg(target_os = "android")]
fn subtitle(lines: Vec<Words>, style: &jfc_core::store::SubtitleStyle, unit: Pixels) -> Option<Div> {
    let words = Words::joined(lines);
    if words.text.is_empty() {
        return None;
    }
    let color = |name: &str| {
        let argb = u32::from_str_radix(name.trim_start_matches('#'), 16).unwrap_or(0xffffffff);
        rgba(argb.rotate_left(8))
    };
    let text = SharedString::from(words.text.clone());
    let line = |color: Rgba, is_outline: bool| {
        let styles = words.styles(unit * style.size as f32 / 20., is_outline);
        let text = StyledText::new(text.clone()).with_highlights(styles);
        div().w_full().text_center().text_color(color).child(text)
    };
    let reach = unit * style.outline_size as f32;
    let outline = [
        (-1., 0.),
        (1., 0.),
        (0., -1.),
        (0., 1.),
        (-0.7, -0.7),
        (0.7, -0.7),
        (-0.7, 0.7),
        (0.7, 0.7),
    ];
    let background = color(&style.background_color);
    let block = div()
        .relative()
        .max_w(relative(0.9))
        // libass takes the size as the height of a line, not as the size of the font.
        .text_size(unit * style.size as f32 / 1.17)
        .line_height(unit * style.size as f32)
        .when(style.font != "sans-serif", |d| d.font_family(style.font.clone()))
        .when(style.bold, |d| d.font_weight(FontWeight::BOLD))
        .map(|d| {
            if background.a > 0. {
                d.px(unit * 8.).bg(background)
            } else {
                let outline = outline.map(|(x, y)| {
                    let copy = line(color(&style.outline_color), true);
                    copy.absolute().left(reach * x).top(reach * y)
                });
                d.children(outline)
            }
        })
        .child(line(color(&style.color), false).relative());
    Some(block)
}

#[cfg(target_os = "android")]
fn subtitle_area(blocks: impl IntoIterator<Item = Div>, place: WordsAt, unit: Pixels, height: Pixels) -> Div {
    let area = div().absolute().inset_0().flex().flex_col().items_center();
    let area = match place {
        WordsAt::Video(0, covered) => area.justify_start().pt((unit * 34.).max(covered[0])),
        WordsAt::Video(position, covered) => {
            let below = unit * 34. + height * ((100 - position).clamp(0, 100) as f32 / 100.);
            area.justify_end().pb(below.max(covered[1]))
        }
        WordsAt::Below(top) => area.justify_start().pt(top),
        WordsAt::Above(bottom) => area.justify_end().pb(height - bottom),
    };
    area.children(blocks)
}

/// libass takes a font of Android a little smaller than the app does, and the words would jump when the controls go.
#[cfg(target_os = "android")]
const LIKE_OURS: f64 = 1.13;

/// Whether the app can draw these subtitles as well as mpv.
#[cfg(any(test, target_os = "android"))]
fn has_plain_words(stream: &MediaStream, loses_style: bool) -> bool {
    stream.is_text_subtitle_stream && (loses_style || !matches!(stream.codec.as_str(), "ass" | "ssa"))
}

/// How large mpv draws a subtitle, when this is the size of `words`. A picture has the size that the disc gives it.
#[cfg(any(test, target_os = "android"))]
fn size_in_mpv(stream: Option<&MediaStream>, words: f64) -> f64 {
    let stream = stream.filter(|stream| stream.is_text_subtitle_stream);
    stream.map_or(1., |_| words)
}

type Previews = BTreeMap<String, BTreeMap<String, TrickplayInfo>>;

/// When the sleep timer stops playback.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Sleep {
    At(Instant),
    End,
}

pub(super) fn software_frame(width: u32, height: u32, bytes: Vec<u8>) -> Option<Arc<RenderImage>> {
    let pixels = ::image::RgbaImage::from_raw(width, height, bytes)?;
    let mut image = RenderImage::new([::image::Frame::new(pixels)]);
    if cfg!(target_os = "linux") {
        image.id.0 |= RGB10_IMAGE;
    }
    Some(Arc::new(image))
}

fn subtitle_conversion(now: &NowPlaying) -> Option<(String, String)> {
    let index = now.subtitle_stream_index;
    let mut streams = now.source.media_streams.iter();
    let stream = streams.find(|s| s.kind == "Subtitle" && s.index == index)?;
    let file = now.external_subtitles.iter().find(|file| file.index == index)?;
    let [from, to] = [stream.codec.as_str(), file.url.rsplit('.').next()?].map(|format| match format {
        "subrip" => "SRT".to_owned(),
        "webvtt" => "VTT".to_owned(),
        format => format.to_uppercase(),
    });
    (from != to).then_some((from, to))
}

fn words(name: &str) -> String {
    let mut words = String::new();
    for letter in name.chars() {
        if letter.is_ascii_uppercase() && !words.is_empty() {
            words.push(' ');
            words.push(letter.to_ascii_lowercase());
        } else {
            words.push(letter);
        }
    }
    words
}

fn playback_stats(
    state: &jfc_core::mpv::State,
    now: Option<&NowPlaying>,
    transcoding: Option<&TranscodingInfo>,
) -> Vec<(&'static str, String)> {
    use jfc_core::api::PlayMethod;
    let converts = |now: &NowPlaying| now.method != PlayMethod::DirectPlay && now.source.transcoding_url.is_some();
    let transcoding = transcoding.filter(|_| now.is_some_and(converts));
    let mut lines = vec![(t!("Player"), String::new())];
    let mut server = Vec::new();
    let mut query = Vec::new();
    if let Some(now) = now {
        let method = match (now.method, transcoding) {
            (_, Some(info)) if info.is_video_direct => t!("Direct stream"),
            (_, Some(_)) => t!("Transcoding"),
            (PlayMethod::DirectPlay, _) => t!("Direct play"),
            (PlayMethod::DirectStream, _) => t!("Direct stream"),
            (PlayMethod::Transcode, _) => t!("Transcoding"),
        };
        server.push((t!("Server"), String::new()));
        server.push((t!("Method"), method.into()));
        if now.method != PlayMethod::DirectPlay
            && let Some((_, params)) = now
                .source
                .transcoding_url
                .as_deref()
                .and_then(|url| url.split_once('?'))
        {
            query.extend(url::form_urlencoded::parse(params.as_bytes()));
        }
    }
    for (kind, label, bitrate) in [
        ("video", texts!("Video"), state.video_bitrate),
        ("audio", texts!("Audio"), state.audio_bitrate),
        ("sub", texts!("Subtitles"), None),
    ] {
        let Some(track) = state.tracks.iter().find(|t| t.selected && t.kind == kind) else {
            if kind == "sub"
                && let Some(now) = now
            {
                let burned = now.subtitle_stream_index != NO_SUBTITLE
                    && query
                        .iter()
                        .any(|(k, v)| k.eq_ignore_ascii_case("SubtitleMethod") && v.eq_ignore_ascii_case("Encode"));
                server.push((t(label), if burned { t!("Burned in") } else { t!("Off") }.into()));
            }
            continue;
        };
        let mut parts = vec![track.codec.to_uppercase(), track.lang.clone()];
        let mut source = None;
        if let Some(now) = now {
            let key = format!("{label}Codec");
            let target = query
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(&key))
                .map(|(_, v)| v.as_ref());
            let direct = now.method == PlayMethod::DirectPlay
                || (now.method == PlayMethod::DirectStream && now.source.transcoding_url.is_none());
            let answer = transcoding.and_then(|info| match kind {
                "video" => Some((info.is_video_direct, &info.video_codec)),
                "audio" => Some((info.is_audio_direct, &info.audio_codec)),
                _ => None,
            });
            let copy = direct
                || answer.map_or_else(
                    || target.is_some_and(|v| v.eq_ignore_ascii_case("copy")),
                    |(copied, _)| copied,
                );
            let streams = now
                .source
                .media_streams
                .iter()
                .filter(|s| s.kind == label && !s.is_external);
            let original = if direct {
                streams.clone().nth(track.id.saturating_sub(1) as usize)
            } else {
                streams
                    .into_iter()
                    .find(|s| kind == "video" || Some(s.index) == now.audio_stream_index)
            };
            if copy {
                source = original;
            }
            let codec = original
                .map(|s| s.codec.to_uppercase())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    if copy {
                        track.codec.to_uppercase()
                    } else {
                        t!("Unknown").into()
                    }
                });
            let desc = if kind == "sub"
                && track.external
                && let Some((from, to)) = subtitle_conversion(now)
            {
                t!("Transcoded, %{from} to %{to}", from = from, to = to)
            } else if kind == "sub" {
                format!(
                    "{} {}",
                    if track.external { t!("External") } else { t!("Embedded") },
                    track.codec.to_uppercase()
                )
            } else if copy {
                t!("Direct, %{format}", format = codec)
            } else if let Some((_, to)) = answer {
                t!("Transcoded, %{from} to %{to}", from = codec, to = to.to_uppercase())
            } else if target.is_some() {
                t!(
                    "Transcoded, %{from} to %{to}",
                    from = codec,
                    to = track.codec.to_uppercase()
                )
            } else {
                t!("Source, %{format}", format = codec)
            };
            server.push((t(label), desc));
        }
        if kind == "video" {
            if state.width > 0 {
                parts.push(format!("{} × {}", state.width, state.height));
            }
            if let Some(depth) = source.and_then(|s| s.bit_depth) {
                parts.push(t!("%{depth}-bit", depth = depth));
            }
            if let Some(range) = source.and_then(|s| s.video_range_type.as_ref().or(s.video_range.as_ref())) {
                parts.push(range.clone());
            } else if let Some(transfer) = &state.transfer {
                parts.push(transfer.to_uppercase());
            }
            if let Some(fps) = state.fps {
                parts.push(t!("%{rate} fps", rate = number(fps, 3)));
            }
        } else if kind == "audio" {
            if let Some(layout) = state
                .audio_layout
                .as_ref()
                .or_else(|| source.and_then(|s| s.channel_layout.as_ref()))
            {
                parts.push(layout.clone());
            } else if track.demux_channel_count > 0 {
                parts.push(t!("%{count} ch", count = track.demux_channel_count));
            }
            if let Some(rate) = state
                .sample_rate
                .or_else(|| source.and_then(|s| s.sample_rate.map(i64::from)))
            {
                parts.push(t!("%{rate} Hz", rate = rate));
            }
        }
        if let Some(rate) = bitrate
            .or_else(|| source.and_then(|s| s.bit_rate).map(|n| n as f64))
            .filter(|n| *n > 0.)
        {
            parts.push(if rate >= 1e6 {
                t!("%{rate} Mbps", rate = number(rate / 1e6, 2))
            } else {
                t!("%{rate} kbps", rate = number(rate / 1e3, 0))
            });
        }
        parts.retain(|p| !p.is_empty());
        if !parts.is_empty() {
            lines.push((t(label), parts.join(", ")));
        }
    }
    if let Some(format) = &state.pixel_format {
        lines.push((t!("Pixel format"), format.clone()));
    }
    lines.push((
        t!("Decoder"),
        state
            .hwdec
            .as_ref()
            .map_or_else(|| "CPU".into(), |hw| format!("GPU ({hw})")),
    ));
    if let Some(vo) = &state.video_output {
        lines.push((t!("Video output"), vo.clone()));
    }
    lines.push((
        t!("Dropped frames"),
        t!(
            "%{decoder} by decoder, %{output} by output",
            decoder = state.decoder_dropped_frames,
            output = state.dropped_frames
        ),
    ));
    lines.push((t!("Speed"), format!("{}×", decimal(state.rate))));
    if let Some(end) = state.cached_until {
        lines.push((
            t!("Buffered"),
            t!("%{time} s", time = number((end - state.position).max(0.), 1)),
        ));
    }
    if let Some(now) = now {
        let container = now.source.container.to_uppercase();
        if !container.is_empty() {
            let out = transcoding.map(|info| &info.container);
            let value = match out.or(now.source.transcoding_container.as_ref()) {
                _ if now.method == PlayMethod::DirectPlay => t!("Direct, %{format}", format = container),
                Some(out) if !out.is_empty() => t!("%{from} to %{to}", from = container, to = out.to_uppercase()),
                _ => container,
            };
            server.push((t!("Container"), value));
        }
        if let Some(rate) = now.source.bitrate {
            server.push((
                t!("Source bitrate"),
                t!("%{rate} Mbps", rate = number(rate as f64 / 1e6, 2)),
            ));
        }
    }
    if let Some(info) = transcoding {
        let hardware = info.hardware_acceleration_type.as_deref().unwrap_or("none");
        if !info.is_video_direct && hardware != "none" {
            server.push((t!("Acceleration"), hardware.to_owned()));
        }
        if !info.transcode_reasons.is_empty() {
            let reasons: Vec<_> = info
                .transcode_reasons
                .iter()
                .map(|reason| super::language::server_word(&words(reason)))
                .collect();
            server.push((t!("Reasons"), reasons.join(", ")));
        }
    }
    lines.extend(server);
    lines
}

pub(super) fn timestamp(seconds: f64) -> String {
    let s = seconds as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// The tracks as the lists show them. Behind the name of a subtitle is its kind, so the codec is not in the name.
pub(super) fn track_lines(streams: &[MediaStream], kind: &str) -> Vec<(Option<i32>, String, &'static str)> {
    let choices = super::Desktop::track_choices(streams, kind);
    let short = |(index, title): &(Option<i32>, String)| {
        let mut subtitles = streams.iter().filter(|stream| stream.kind == "Subtitle");
        let Some(stream) = subtitles.find(|stream| Some(stream.index) == *index) else {
            return (*index, title.clone(), "");
        };
        let parts = title.split(" - ");
        let parts = parts.filter(|part| !part.eq_ignore_ascii_case(&stream.codec));
        let is_text = stream.is_text_subtitle_stream;
        let value = if is_text { t!("Text") } else { t!("Picture") };
        (*index, parts.collect::<Vec<_>>().join(", "), value)
    };
    let lines: Vec<_> = choices.iter().map(short).collect();
    let is_clear = |(_, name, value): &(Option<i32>, String, &str)| {
        let same = lines.iter().filter(|(_, other, kind)| other == name && kind == value);
        !name.is_empty() && same.count() == 1
    };
    let names = lines.iter().zip(&choices);
    let names = names.map(|(line, (_, title))| if is_clear(line) { &line.1 } else { title });
    lines
        .iter()
        .zip(names)
        .map(|((index, _, value), name)| (*index, name.clone(), *value))
        .collect()
}

/// The name of the chapter as the video has it.
pub(super) fn chapter_name(chapters: &[(f64, String)], position: f64) -> Option<String> {
    let (_, name) = chapters.iter().rfind(|(start, _)| *start <= position)?;
    Some(name.replace('\n', " "))
}

/// "Chapter 7, The Second Lamp", or only the name if it has the number already.
pub(super) fn chapter_label(chapters: &[(f64, String)], position: f64) -> Option<String> {
    let at = chapters.iter().rposition(|(start, _)| *start <= position)?;
    let name = chapters[at].1.replace('\n', " ");
    let number = (at + 1).to_string();
    let mut words = name.split(|letter: char| !letter.is_alphanumeric());
    let has_number = words.any(|word| word == number);
    Some(if has_number {
        name
    } else {
        t!("Chapter %{number}, %{name}", number = number, name = name)
    })
}

/// "Normal", or the number of a size that is not in the list.
pub(super) fn size_label(size: f64) -> String {
    let known = SUBTITLE_SIZES.iter().find(|(other, _)| *other == size);
    known.map_or_else(|| size.to_string(), |(_, name)| t(name).to_owned())
}

/// What stands next to a title in the queue: the number of an episode, or how long a song is.
fn queue_note(item: &Item) -> Option<String> {
    match item.kind.as_str() {
        "Episode" => super::tv::episode_number(item),
        "Audio" | "AudioBook" => item.duration().map(timestamp),
        _ => None,
    }
}

/// "S3 E1, The Ferry"
pub(super) fn episode_title(item: &Item) -> String {
    let words = [super::tv::episode_number(item), Some(item.name.clone())];
    words.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// What is on a channel. The item is as old as the list that the user opened it from, so the program can be over.
fn program_name(channel: &Item, now: jiff::Timestamp) -> Option<String> {
    let program = channel.current_program.as_ref()?;
    let end = program
        .end_date
        .as_ref()
        .and_then(|end| end.parse::<jiff::Timestamp>().ok());
    end.is_none_or(|end| end > now).then(|| program.name.clone())
}

/// A line behind the three dots. Its `key` opens a menu or does something at once.
pub(super) struct Hidden {
    pub(super) key: &'static str,
    pub(super) icon: IconName,
    pub(super) name: &'static str,
    pub(super) value: String,
}

/// "English 5.1"
fn track_name(stream: &MediaStream) -> String {
    let title = stream.display_title.as_ref().or(stream.title.as_ref());
    let name = title.and_then(|title| title.split(" - ").next());
    let name = name.or(stream.language.as_deref()).unwrap_or(&stream.codec);
    let layout = stream
        .channel_layout
        .as_deref()
        .and_then(|layout| layout.split('(').next());
    match layout.filter(|layout| stream.kind == "Audio" && !name.contains(layout)) {
        Some(layout) => format!("{name} {layout}"),
        None => name.to_owned(),
    }
}

/// "English 5.1" and "Dolby Digital", or the whole name if this does not tell the tracks apart. The server puts the
/// format in front of the channels.
pub(super) fn audio_lines(streams: &[MediaStream]) -> Vec<(i32, String, String)> {
    let line = |stream: &MediaStream| {
        let title = stream.display_title.as_deref()?;
        let parts: Vec<_> = title.split(" - ").collect();
        let layout = stream.channel_layout.as_deref()?.split('(').next()?;
        let at = parts.iter().position(|part| part.eq_ignore_ascii_case(layout))?;
        let (format, name) = parts[..at].split_last().filter(|(_, name)| !name.is_empty())?;
        let (name, layout) = (name.join(", "), layout.to_lowercase());
        let is_number = layout.starts_with(|letter: char| letter.is_ascii_digit());
        let name = if is_number {
            format!("{name} {layout}")
        } else {
            format!("{name}, {layout}")
        };
        Some((name, (*format).to_owned()))
    };
    let streams: Vec<_> = streams.iter().filter(|stream| stream.kind == "Audio").collect();
    let short: Vec<_> = streams.iter().map(|stream| line(stream)).collect();
    let lines = streams.iter().zip(&short).map(|(stream, own)| {
        let is_clear = short.iter().filter(|other| *other == own).count() == 1;
        let (name, format) = own.clone().filter(|_| is_clear).unwrap_or_else(|| {
            let title = stream.display_title.clone();
            (title.unwrap_or_else(|| track_name(stream)), String::new())
        });
        (stream.index, name, format)
    });
    lines.collect()
}

/// What a button says about the track that is chosen. For a subtitle it is the name from the list, because the forced ones
/// have the same language.
pub(super) fn chosen_track(streams: &[MediaStream], kind: &str, index: Option<i32>) -> Option<String> {
    if kind == "Audio" {
        // The streams of a channel can all have the same index.
        let mut streams = streams.iter().filter(|stream| stream.kind == kind);
        return streams.find(|stream| Some(stream.index) == index).map(track_name);
    }
    let mut lines = track_lines(streams, kind).into_iter();
    lines.find(|(other, ..)| *other == index).map(|(_, name, _)| name)
}

/// What can be chosen in the menus.
#[derive(Clone)]
pub(super) enum Choice {
    Version(String),
    AutomaticQuality,
    Quality(Option<Quality>),
    Audio(i32),
    Subtitle(i32),
    SecondSubtitle(i32),
    Seek(f64),
    Speed(f64),
    Queue(u64),
    Shuffle,
    Repeat,
    Fit(&'static str),
    NightMode,
    Sleep(Option<Sleep>),
}

/// The queue as the menus need it. A copy of a long one takes a while.
pub(super) struct Listed {
    /// The id, the name and what `queue_note` says.
    pub(super) entries: Vec<(u64, SharedString, Option<SharedString>)>,
    /// The titles themselves. Only a phone shows their pictures.
    pub(super) items: Vec<Item>,
    pub(super) is_shuffled: bool,
    /// Films and episodes play in their order.
    pub(super) can_shuffle: bool,
    pub(super) repeat: Repeat,
    pub(super) has_previous: bool,
    pub(super) has_next: bool,
}

/// A line of a menu with a value that goes up and down.
pub(super) struct Stepper {
    pub(super) label: &'static str,
    pub(super) value: String,
    /// The value before, the one that a click on the number sets, and the one after it.
    pub(super) steps: [Option<f64>; 3],
    pub(super) set: fn(&Video, f64),
}

/// An entry of a menu. The `value` stands at its right side.
pub(super) struct Entry {
    pub(super) choice: Choice,
    pub(super) name: SharedString,
    pub(super) value: SharedString,
    pub(super) is_on: bool,
}

impl Entry {
    fn new(choice: Choice, name: impl Into<SharedString>, value: impl Into<SharedString>, is_on: bool) -> Self {
        let (name, value) = (name.into(), value.into());
        Self {
            choice,
            name,
            value,
            is_on,
        }
    }
}

impl Choice {
    /// Whether it turns something on or off. The menu stays open then.
    pub(super) fn is_switch(&self) -> bool {
        matches!(self, Self::Shuffle | Self::Repeat | Self::NightMode)
    }
}

impl Video {
    /// A channel goes on after the part that is here.
    pub(super) fn osd_is_live(&self) -> bool {
        self.item.as_ref().is_some_and(|item| item.kind == "TvChannel")
    }

    /// The two lines at the top.
    pub(super) fn osd_words(&self) -> [String; 2] {
        let Some(item) = &self.item else {
            return [self.title.clone(), String::new()];
        };
        if item.kind != "Episode" {
            let program = program_name(item, jiff::Timestamp::now());
            return [item.name.clone(), program.unwrap_or_default()];
        }
        [
            item.series_name.clone().unwrap_or_else(|| item.name.clone()),
            episode_title(item),
        ]
    }

    /// The time of day, and when this ends.
    pub(super) fn osd_clock(&self, state: &jfc_core::mpv::State) -> [String; 2] {
        let now = jiff::Zoned::now();
        let format = super::clock_format();
        let left = self
            .osd_total(state)
            .filter(|_| self.track.is_none() && !self.osd_is_live());
        let end = left.and_then(|total| {
            let left = (total - self.osd_position(state)) / state.rate.max(0.1);
            super::browse::end_time(format, &now, left, 0.)
        });
        [now.strftime(format).to_string(), end.unwrap_or_default()]
    }

    pub(super) fn listed(&self) -> &Listed {
        self.listed.get_or_init(|| {
            let queue = self.session.as_ref().map(PlaybackSession::queue).unwrap_or_default();
            let entries = queue.entries().into_iter();
            let is_music = entries.clone().all(|entry| entry.item.kind == "Audio");
            let items = entries.clone().filter(|_| is_phone()).map(|entry| entry.item.clone());
            let items = items.collect();
            let entries = entries.map(|entry| {
                let note = queue_note(&entry.item).map(SharedString::from);
                (entry.id, entry.item.name.clone().into(), note)
            });
            Listed {
                entries: entries.collect(),
                items,
                is_shuffled: queue.is_shuffled(),
                can_shuffle: is_music || queue.is_shuffled(),
                repeat: queue.repeat,
                has_previous: queue.has_previous(),
                has_next: queue.peek_next().is_some(),
            }
        })
    }

    /// Whether the menu has something to choose for what plays. The one for audio also has the delay and night mode.
    pub(super) fn has_menu(&self, kind: &str, now: Option<&NowPlaying>, state: &jfc_core::mpv::State) -> bool {
        if !is_known(kind, is_phone()) {
            return false;
        }
        let is_alone = self.sync.is_none();
        let video = now.filter(|now| is_alone && now.source.video().is_some());
        let has_stream = |kind: &str| now.is_some_and(|now| now.source.media_streams.iter().any(|s| s.kind == kind));
        match kind {
            "Audio" => has_stream(kind) || state.tracks.iter().any(|track| track.kind == "audio"),
            "Subtitle" => has_stream(kind),
            "Version" => video.is_some_and(|now| now.item.media_sources.len() > 1),
            "Quality" => video.is_some(),
            "Speed" | "Queue" | "Sleep" => is_alone,
            // The bar asks for this in every frame, so nothing copies the names.
            "Chapters" => {
                let own = now.map_or(0, |now| now.item.chapters.len());
                let count = if own > 0 { own } else { state.chapters.len() };
                count > 1
            }
            "Aspect" => self.track.is_none(),
            _ => true,
        }
    }

    /// The buttons that go somewhere for what plays, see `steps`.
    pub(super) fn osd_steps(&self, now: Option<&NowPlaying>, state: &jfc_core::mpv::State) -> Vec<&'static str> {
        let is_group = self.sync.is_some();
        let listed = self.listed();
        steps(
            is_group || listed.has_previous,
            self.has_menu("Chapters", now, state),
            is_group || listed.has_next,
        )
    }

    pub(super) fn last_channel(&self) -> Option<Item> {
        let session = self.session.as_ref().filter(|_| self.sync.is_none());
        session.and_then(PlaybackSession::last_channel)
    }

    /// The buttons of `BUTTONS` that can do something.
    fn buttons(&self, now: Option<&NowPlaying>, state: &jfc_core::mpv::State) -> Vec<&'static str> {
        let is_there = |key: &&str| match *key {
            // A TV has its own row.
            "favorite" => is_phone() && self.is_favorite_song().is_some(),
            "m" => is_known(key, is_phone()),
            // Android has no windows.
            "f" => !cfg!(mobile),
            "backspace" => self.last_channel().is_some(),
            menu => self.has_menu(menu, now, state),
        };
        BUTTONS.into_iter().filter(is_there).collect()
    }

    /// What a menu has on.
    pub(super) fn menu_value(&self, kind: &str, now: &NowPlaying, state: &jfc_core::mpv::State) -> String {
        let chosen = || {
            let mut choices = self.choices(kind, now, state).into_iter();
            choices.find(|entry| entry.is_on).map(|entry| entry.name.to_string())
        };
        let streams = &now.source.media_streams;
        let value = match kind {
            "Audio" => chosen_track(streams, kind, now.audio_stream_index),
            "Subtitle" => chosen_track(streams, kind, Some(now.subtitle_stream_index)),
            "Queue" => {
                let entries = &self.listed().entries;
                let at = entries.iter().position(|(id, ..)| *id == now.entry_id);
                at.map(|at| t!("%{number} of %{count}", number = at + 1, count = entries.len()))
            }
            "Sleep" => self.sleep_label().or(Some(t!("Off").into())),
            "Quality" | "Version" | "Speed" | "Aspect" => chosen(),
            _ => None,
        };
        value.unwrap_or_default()
    }

    /// What is behind the three dots: everything that is not `shown` elsewhere.
    pub(super) fn hidden(&self, shown: &[&str], now: &NowPlaying, state: &jfc_core::mpv::State) -> Vec<Hidden> {
        let on = |is_on: bool| if is_on { t!("On") } else { t!("Off") }.to_owned();
        let menus = MENUS.into_iter().filter(|kind| !shown.contains(kind));
        let menus = menus.filter(|kind| self.has_menu(kind, Some(now), state)).map(|key| {
            let (name, icon) = menu_face(key);
            let value = self.menu_value(key, now, state);
            Hidden { key, icon, name, value }
        });
        let line = |key, icon, name, value| Hidden { key, icon, name, value };
        let sound = if state.muted {
            IconName::VolumeX
        } else {
            IconName::Volume2
        };
        let channel = self.last_channel().map(|channel| channel.name.clone());
        let others = [
            channel.map(|name| line("backspace", IconName::Undo2, t!("Last channel"), name)),
            is_known("m", is_phone()).then(|| line("m", sound, t!("Mute"), on(state.muted))),
            (state.width > 0).then(|| line("decoder", IconName::Cpu, t!("Decoder"), self.decoder_label(state))),
            Some(line("i", IconName::ChartColumn, t!("Statistics"), on(self.stats))),
            (!cfg!(mobile)).then(|| line("f", IconName::Maximize, t!("Fullscreen"), String::new())),
            stops_in_list(is_phone(), self.track.is_some())
                .then(|| line("stop", IconName::Square, t!("Stop"), String::new())),
        ];
        let others = others.into_iter().flatten();
        menus.chain(others.filter(|line| !shown.contains(&line.key))).collect()
    }

    /// The entries of a menu.
    pub(super) fn choices(&self, kind: &str, now: &NowPlaying, state: &jfc_core::mpv::State) -> Vec<Entry> {
        let entry = |choice: Choice, name: String, is_on: bool| Entry::new(choice, name, "", is_on);
        let on = |is_on: bool| if is_on { t!("On") } else { t!("Off") };
        match kind {
            "Version" if self.sync.is_none() => {
                let sources = &now.item.media_sources;
                let labels = quality::version_labels(sources).into_iter().zip(sources);
                let version = |(label, source): (String, &MediaSource)| {
                    let choice = Choice::Version(source.id.clone());
                    Entry::new(choice, label, source.name.clone(), source.id == now.source.id)
                };
                labels.map(version).collect()
            }
            "Quality" if self.sync.is_none() => {
                let limit = self.store.get().playback.max_bitrate;
                let steps = self.session.as_ref().unwrap().qualities(limit);
                // Without a lower speed there is only the original.
                let is_automatic = now.is_automatic && !steps.is_empty();
                let is_on = |step| !is_automatic && now.quality == step;
                let automatic = (!steps.is_empty()).then(|| {
                    let name = if is_automatic {
                        quality::automatic_label(&now.source, self.shown_limit(), now.quality)
                    } else {
                        t!("Automatic").to_owned()
                    };
                    entry(Choice::AutomaticQuality, name, is_automatic)
                });
                let original = entry(Choice::Quality(None), self.original_label(now), is_on(None));
                let steps = steps.into_iter();
                let steps = steps.map(|step| entry(Choice::Quality(Some(step)), step.label(), is_on(Some(step))));
                automatic.into_iter().chain([original]).chain(steps).collect()
            }
            "Speed" => {
                let speed = |rate: f64| {
                    let is_on = (state.rate - rate).abs() < 0.001;
                    entry(Choice::Speed(rate), format!("{}×", decimal(rate)), is_on)
                };
                [0.5, 0.75, 1., 1.25, 1.5, 1.75, 2., 2.5, 3.].map(speed).into()
            }
            "Sleep" => {
                let mut choices = Vec::new();
                if let Some(Sleep::At(_)) = self.sleep {
                    // No other line stands for a timer that runs. This one changes nothing.
                    let left = self.sleep_label().unwrap_or_default();
                    choices.push(entry(Choice::Sleep(self.sleep), left, true));
                }
                choices.push(entry(Choice::Sleep(None), t!("Off").into(), self.sleep.is_none()));
                if state.duration.is_some() {
                    let end = Some(Sleep::End);
                    choices.push(entry(
                        Choice::Sleep(end),
                        t!("When this ends").into(),
                        self.sleep == end,
                    ));
                }
                let now = Instant::now();
                let after = |minutes: u64| {
                    let at = Sleep::At(now + Duration::from_secs(minutes * 60));
                    entry(
                        Choice::Sleep(Some(at)),
                        plural!("%{count} minute", "%{count} minutes", count = minutes),
                        false,
                    )
                };
                choices.extend([15, 30, 45, 60, 90, 120].map(after));
                choices
            }
            "Aspect" => texts!(["Auto", "Cover", "Fill"])
                .map(|fit| entry(Choice::Fit(fit), t(fit).into(), self.fit == fit))
                .into(),
            "Chapters" => {
                let chapters = self.chapters();
                let current = chapters.iter().rposition(|(start, _)| *start <= state.position);
                let chapter = |(n, (start, name)): (usize, (f64, String))| {
                    let name = name.replace('\n', " ");
                    Entry::new(Choice::Seek(start), name, timestamp(start), current == Some(n))
                };
                chapters.into_iter().enumerate().map(chapter).collect()
            }
            "Queue" => {
                // It can have hundreds of entries.
                let queue = self.listed();
                let repeat = match queue.repeat {
                    Repeat::Off => t!("Off"),
                    Repeat::All => t!("All"),
                    Repeat::One => t!("One"),
                };
                let is_on = queue.repeat != Repeat::Off;
                let shuffle = Entry::new(Choice::Shuffle, t!("Shuffle"), on(queue.is_shuffled), queue.is_shuffled);
                let mut choices: Vec<_> = queue.can_shuffle.then_some(shuffle).into_iter().collect();
                choices.push(Entry::new(Choice::Repeat, t!("Repeat"), repeat, is_on));
                choices.extend(queue.entries.iter().map(|(id, name, note)| {
                    let note = note.clone().unwrap_or_default();
                    Entry::new(Choice::Queue(*id), name.clone(), note, *id == now.entry_id)
                }));
                choices
            }
            "Audio" => {
                let is_on = self.store.get().playback.audio_night_mode;
                let night = Entry::new(Choice::NightMode, t!("Night mode"), on(is_on), is_on);
                let tracks = track_lines(&now.source.media_streams, kind).into_iter();
                let tracks = tracks.filter_map(|(index, name, value)| {
                    let index = index?;
                    let is_on = now.audio_stream_index == Some(index);
                    Some(Entry::new(Choice::Audio(index), name, value, is_on))
                });
                std::iter::once(night).chain(tracks).collect()
            }
            "Subtitle" => {
                let tracks = track_lines(&now.source.media_streams, kind);
                let first = tracks.iter().filter_map(|(index, name, value)| {
                    let index = (*index)?;
                    let is_on = now.subtitle_stream_index == index;
                    Some(Entry::new(Choice::Subtitle(index), name.clone(), *value, is_on))
                });
                let others: Vec<_> = now.second_subtitles().map(|stream| stream.index).collect();
                let is_second = |index: i32| index == NO_SUBTITLE || others.contains(&index);
                let second = tracks.iter().filter_map(|(index, name, value)| {
                    let index = index.filter(|index| !others.is_empty() && is_second(*index))?;
                    let is_on = now.second_subtitle_index == index;
                    Some(Entry::new(Choice::SecondSubtitle(index), name.clone(), *value, is_on))
                });
                first.chain(second).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Whether another size changes the subtitles of this title. Styled text and pictures have their own, and so does
    /// everything if a file of mpv decides.
    pub(super) fn has_subtitle_size(&self, now: &NowPlaying) -> bool {
        let playback = &self.store.get().playback;
        let is_plain = |codec: &str| playback.subtitle_style.override_styled || !matches!(codec, "ass" | "ssa");
        let mut subtitles = now
            .source
            .media_streams
            .iter()
            .filter(|stream| stream.kind == "Subtitle");
        !playback.use_mpv_config && subtitles.any(|s| s.is_text_subtitle_stream && is_plain(&s.codec))
    }

    pub(super) fn set_subtitle_size(&self, size: f64) {
        self.store.update(|s| s.playback.subtitle_style.size = size);
        self.player.set_subtitle_size(size);
    }

    pub(super) fn choose(&mut self, choice: &Choice) {
        let Some(session) = &self.session else { return };
        match choice {
            Choice::Version(id) => session.select_version(id.clone()),
            Choice::AutomaticQuality => session.select_automatic_quality(),
            Choice::Quality(quality) => session.select_quality(*quality),
            Choice::Audio(index) => session.select_audio(*index),
            Choice::Subtitle(index) => session.select_subtitle(*index),
            Choice::SecondSubtitle(index) => session.select_second_subtitle(*index),
            Choice::Seek(time) => self.seek(*time),
            Choice::Fit(fit) => {
                self.player.set_fit(*fit == "Fill", *fit == "Cover");
                self.fit = fit;
            }
            Choice::Speed(rate) => self.player.set_rate(*rate),
            Choice::Sleep(sleep) => {
                session.stop_after_current(*sleep == Some(Sleep::End));
                self.sleep = *sleep;
            }
            Choice::NightMode => self.store.update(|s| {
                s.playback.audio_night_mode = !s.playback.audio_night_mode;
            }),
            Choice::Queue(id) => session.edit_queue(|q| {
                q.jump(*id);
            }),
            Choice::Shuffle => session.edit_queue(|q| q.shuffle(!q.is_shuffled())),
            Choice::Repeat => session.edit_queue(|q| {
                q.repeat = match q.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                }
            }),
        }
        self.listed.take();
        if !choice.is_switch() {
            self.menu = None;
        }
        self.active = Instant::now();
    }

    pub(super) fn decoder_label(&self, state: &jfc_core::mpv::State) -> String {
        if self.store.get().playback.hwdec == "no" {
            "CPU".to_owned()
        } else if let Some(hw) = &state.hwdec {
            format!("GPU ({hw})")
        } else {
            t!("GPU auto (CPU fallback)").to_owned()
        }
    }

    /// When the sleep timer stops playback, if it is on.
    pub(super) fn sleep_label(&self) -> Option<String> {
        self.sleep?;
        Some(match self.sleep_minutes() {
            None => t!("when this ends").into(),
            Some(left) => t!("%{minutes} min left", minutes = left),
        })
    }

    /// How many minutes the sleep timer has left. One that waits for the end has none.
    pub(super) fn sleep_minutes(&self) -> Option<u64> {
        match self.sleep? {
            Sleep::End => None,
            Sleep::At(at) => Some(at.saturating_duration_since(Instant::now()).as_secs().div_ceil(60)),
        }
    }

    /// What the skip button says. In a group nobody skips alone.
    pub(super) fn skip_label(&self) -> Option<String> {
        let skip = self.skip.as_ref().filter(|_| self.sync.is_none())?;
        Some(if skip.label.is_empty() {
            match skip.kind.as_str() {
                "Intro" => t!("Skip Intro").into(),
                "Outro" => t!("Skip Outro").into(),
                "Recap" => t!("Skip Recap").into(),
                "Preview" => t!("Skip Preview").into(),
                "Commercial" => t!("Skip Commercial").into(),
                kind => t!("Skip %{part}", part = kind),
            }
        } else {
            skip.label.clone()
        })
    }

    pub(super) fn status(&self, state: &jfc_core::mpv::State) -> String {
        if !state.loaded {
            t!("Loading").into()
        } else if state.buffering {
            t!("Buffering %{percent}", percent = percent(state.buffer_percent))
        } else {
            String::new()
        }
    }

    pub(super) fn stats_lines(&self, state: &jfc_core::mpv::State) -> Vec<(&'static str, String)> {
        let now = self.session.as_ref().and_then(PlaybackSession::now_playing);
        let transcoding = self
            .server_stats
            .as_ref()
            .and_then(|stats| stats.transcoding(now.as_ref()?));
        #[cfg_attr(not(target_os = "linux"), expect(unused_mut))]
        let mut lines = playback_stats(state, now.as_deref(), transcoding);
        #[cfg(target_os = "linux")]
        if let Some((_, output)) = lines.iter_mut().find(|(name, _)| *name == t!("Video output")) {
            output.push_str(if self.hdr.is_some() {
                ", HDR (PQ, BT.2020)"
            } else {
                ", SDR"
            });
        }
        lines
    }

    /// The sheet with the preview picture and its size, as soon as it is here and decoded.
    pub(super) fn preview_sheet(&self, window: &mut Window, cx: &mut App) -> Option<(Arc<Image>, Size<DevicePixels>)> {
        let tile = self.preview.as_ref()?;
        let (_, sheet) = self.sheet.as_ref().filter(|(url, _)| *url == tile.url)?;
        let sheet = sheet.clone()?;
        let size = sheet.clone().get_render_image(window, cx)?.size(0);
        Some((sheet, size))
    }

    /// The preview picture for the place that the user points at, as soon as it is here.
    pub(super) fn preview_picture(&self, width: Pixels, window: &mut Window, cx: &mut App) -> Option<Div> {
        let tile = self.preview.as_ref()?;
        let (sheet, size) = self.preview_sheet(window, cx)?;
        let scale = width / tile.width as f32;
        Some(
            div()
                .relative()
                .w_full()
                .h(scale * tile.height as f32)
                .overflow_hidden()
                .child(
                    img(sheet)
                        .absolute()
                        .left(scale * -(tile.x as f32))
                        .top(scale * -(tile.y as f32))
                        .w(scale * size.width.0 as f32)
                        .h(scale * size.height.0 as f32)
                        .object_fit(ObjectFit::Fill),
                ),
        )
    }

    fn button(
        &self,
        key: &'static str,
        icon: IconName,
        label: impl Into<SharedString>,
        cx: &mut Context<super::Desktop>,
    ) -> AnyElement {
        let label = label.into();
        div()
            .id(key)
            .role(Role::Button)
            .aria_label(label.clone())
            .size_10()
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(key == "Sleep" && self.sleep.is_some(), |d| d.text_color(rgb(0x00a4dc)))
            .when(key == "favorite" && self.is_favorite_song() == Some(true), |d| {
                d.text_color(rgb(0x00a4dc))
            })
            .when(self.menu == Some(key) || (key == "i" && self.stats), |d| {
                d.bg(rgba(0xffffff26))
            })
            .hover(|s| s.bg(rgba(0xffffff30)))
            .child(match key {
                "left" => jump_icon(icon, self.store.get().playback.seek_back, 2.).into_any_element(),
                "right" => jump_icon(icon, self.store.get().playback.seek_forward, 2.).into_any_element(),
                _ => Icon::new(icon).size_5().into_any_element(),
            })
            .tooltip(move |window, cx| component::tooltip::Tooltip::new(label.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                if key == "favorite" {
                    this.change_favorite_song(cx);
                } else if let Some(video) = this.video.as_mut() {
                    video.key(key, window);
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    fn step_button(
        &self,
        key: &'static str,
        state: &jfc_core::mpv::State,
        cx: &mut Context<super::Desktop>,
    ) -> AnyElement {
        let label = step_label(key, state.paused, &self.store.get().playback);
        self.button(key, step_icon(key, state.paused), label, cx)
    }

    fn row(&self, now: Option<&NowPlaying>, state: &jfc_core::mpv::State, window: &Window) -> Row {
        let width = window.viewport_size().width / window.rem_size() - 1.5;
        let playback = &self.store.get().playback;
        let mut clock = self.osd_clock(state);
        if !playback.player_controls.iter().any(|key| key == "end_time") {
            clock[1].clear();
        }
        let mut available = self.osd_steps(now, state);
        if !playback.end_time_on_top && !clock[1].is_empty() {
            available.push("end_time");
        }
        let steps = playback.controls(&available);
        let times_on_seek_bar = playback.times_on_seek_bar;
        let mut times = if times_on_seek_bar {
            0.
        } else {
            times_width(self.osd_position(state), state.duration.unwrap_or_default())
        };
        let has_end = steps.contains(&"end_time");
        let count = steps.len() - usize::from(has_end);
        if has_end {
            let run = window.text_style().to_run(clock[1].len());
            let label =
                window
                    .text_system()
                    .shape_line(clock[1].clone().into(), window.rem_size() * 0.875, &[run], None);
            times += label.width / window.rem_size() + 1.;
        }
        // The dots stay as long as their list is open.
        let room = if self.menu == Some(MORE) { 0. } else { width };
        // Nobody should have to look for the reason why there is no sound, or why the video will stop.
        let on = [("m", state.muted), ("Sleep", self.sleep.is_some())];
        let on: Vec<_> = on.into_iter().filter(|(_, is_on)| *is_on).map(|(key, _)| key).collect();
        let (buttons, others) = fit_buttons(self.buttons(now, state), &on, count, times, room);
        let has_dots = !others.is_empty();
        let taken = (count + buttons.len() + 1) as f32 * BUTTON + times;
        Row {
            steps,
            clock,
            times_on_seek_bar,
            buttons,
            has_dots,
            has_two_lines: has_dots && taken > width,
        }
    }

    /// One of `BUTTONS`.
    fn bar_button(
        &self,
        key: &'static str,
        state: &jfc_core::mpv::State,
        window: &Window,
        cx: &mut Context<super::Desktop>,
    ) -> AnyElement {
        let now = self.session.as_ref().and_then(PlaybackSession::now_playing);
        let now = now.as_deref();
        let (name, icon) = menu_face(key);
        let (icon, label) = match key {
            "favorite" if self.is_favorite_song() == Some(true) => {
                (IconName::StarFill, t!("Remove from favorites").into())
            }
            "favorite" => (IconName::Star, t!("Add to favorites").into()),
            "m" if state.muted => (IconName::VolumeX, t!("Unmute").into()),
            "m" => (IconName::Volume2, t!("Mute").into()),
            "f" if window.is_fullscreen() => (IconName::Minimize, t!("Exit fullscreen").into()),
            "f" => (IconName::Maximize, t!("Fullscreen").into()),
            "backspace" => {
                let channel = self.last_channel().map(|channel| channel.name.clone());
                let label = t!("Last channel: %{name}", name = channel.unwrap_or_default());
                (IconName::Undo2, label)
            }
            "Sleep" => {
                let left = self.sleep_label().map(|left| format!("{name}: {left}"));
                (icon, left.unwrap_or_else(|| name.into()))
            }
            "Version" => {
                let version = now.map(|now| format!("{name}: {}", quality::format_label(&now.source)));
                (icon, version.unwrap_or_else(|| name.into()))
            }
            "Quality" => {
                let quality = now.map(|now| format!("{name}: {}", self.menu_value(key, now, state)));
                (icon, quality.unwrap_or_else(|| name.into()))
            }
            "Audio" | "Subtitle" => {
                let track = now.map(|now| self.menu_value(key, now, state));
                let track = track.filter(|track| !track.is_empty());
                (
                    icon,
                    track.map_or_else(|| name.into(), |track| format!("{name}: {track}")),
                )
            }
            _ => (icon, name.to_owned()),
        };
        self.button(key, icon, label, cx)
    }

    fn volume(&self, state: &jfc_core::mpv::State) -> [Div; 2] {
        let slider = Slider::new(&self.volume).accessibility_label(t!("Volume"));
        let number = percent(state.volume.round());
        [div().w_24().child(slider), div().w_12().text_center().child(number)]
    }

    fn stepper(stepper: Stepper, cx: &mut Context<super::Desktop>) -> Div {
        let Stepper {
            label,
            value,
            steps,
            set,
        } = stepper;
        let value = div().w_16().text_center().child(value).into_any_element();
        let icon = |icon| Icon::new(icon).size_4().into_any_element();
        let pieces = [icon(IconName::Minus), value, icon(IconName::Plus)];
        let pieces = pieces.into_iter().zip(steps).enumerate().map(|(n, (piece, step))| {
            let piece = div().id((label, n)).px_2().py_2().rounded_md().child(piece);
            let Some(step) = step else {
                // At the end of the list there is nothing more to choose.
                return if n == 1 { piece } else { piece.invisible() };
            };
            let piece = piece.cursor_pointer().hover(|s| s.bg(rgba(0xffffff20)));
            piece.on_click(cx.listener(move |app, _, _, cx| {
                if let Some(video) = app.video.as_mut() {
                    set(video, step);
                    video.active = Instant::now();
                    cx.notify();
                }
            }))
        });
        let line = div().flex_none().flex().items_center().gap_1().pl_3();
        line.child(div().flex_1().child(label))
            .children(pieces.collect::<Vec<_>>())
    }

    /// The lines behind the three dots, for what is not in the `row`.
    fn dots(
        &self,
        row: &[&str],
        now: &NowPlaying,
        state: &jfc_core::mpv::State,
        cx: &mut Context<super::Desktop>,
    ) -> Vec<AnyElement> {
        let line = |line: Hidden| {
            let key = line.key;
            div()
                .id(key)
                .role(Role::Button)
                .aria_label(line.name)
                .flex()
                .items_center()
                .gap_3()
                .rounded_md()
                .px_3()
                .py_2()
                .cursor_pointer()
                .hover(|s| s.bg(rgba(0xffffff20)))
                .child(Icon::new(line.icon).size_5().flex_shrink_0())
                .child(div().flex_none().child(line.name))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_right()
                        .opacity(0.72)
                        .child(line.value),
                )
                .on_click(cx.listener(move |app, _, window, cx| {
                    if let Some(video) = app.video.as_mut() {
                        // The line shows what these change.
                        if !matches!(key, "m" | "decoder") {
                            video.menu = None;
                        }
                        video.key(key, window);
                        cx.notify();
                    }
                }))
                .into_any_element()
        };
        // The line for the sound stays while the list is open.
        let row: Vec<_> = row.iter().copied().filter(|key| *key != "m").collect();
        self.hidden(&row, now, state).into_iter().map(line).collect()
    }

    fn seek_bar(
        &self,
        state: &jfc_core::mpv::State,
        times_on_seek_bar: bool,
        window: &mut Window,
        cx: &mut Context<super::Desktop>,
    ) -> impl IntoElement + use<> {
        let total = state.duration.unwrap_or_default();
        let position = self.osd_position(state);
        let fraction = if total > 0. {
            (position / total).clamp(0., 1.)
        } else {
            0.
        };
        let rem = window.rem_size();
        let viewport = window.viewport_size().width;
        let inset = if times_on_seek_bar {
            (rem * times_width(position, total) * 0.5).min(viewport * 0.4)
        } else {
            px(0.)
        };
        let width = viewport - inset * 2.;
        let ratio_at = move |x: Pixels| ((x - inset) / width.max(px(1.))).clamp(0., 1.);
        let dot = rem * 0.75;
        let gap = rem * 0.1875;
        let chapters = Some(self.chapters()).filter(|chapters| total > 0. && chapters.len() > 1);
        let chapters = chapters.unwrap_or_default();
        // The whole name of the chapter, in more than one line if the window is narrower.
        let chapter = |time: f64, window: &Window| {
            // The video does not always stop exactly at the start of a chapter.
            let name = SharedString::from(chapter_name(&chapters, time + 0.05)?);
            let run = window.text_style().to_run(name.len());
            let line = window.text_system().shape_line(name.clone(), rem * 0.875, &[run], None);
            let long = line.width + rem;
            let name = div()
                .px_2()
                .text_center()
                .when(long <= width, |d| d.whitespace_nowrap())
                .child(name);
            Some((name, long.min(width)))
        };
        let is_free = self.track.is_none() && self.menu.is_none() && self.skip.is_none() && self.next.is_none();
        let playing = chapter(position, window).filter(|_| is_free && self.seek_hover.is_none());
        let marks: Vec<_> = chapters
            .iter()
            .filter(|(start, _)| (0. ..total).contains(start) && *start > 0.)
            .map(|(start, _)| {
                div()
                    .absolute()
                    .left(width * (start / total) as f32 - gap * 0.5)
                    .w(gap)
                    .h_1()
                    .bg(rgb(0x090b10))
            })
            .collect();
        let track = div()
            .id("seek")
            .relative()
            .w(width)
            .h_6()
            .flex()
            .items_center()
            .cursor_pointer()
            .child(
                div().w_full().h_1().rounded_full().bg(rgba(0xffffff55)).child(
                    div()
                        .h_full()
                        .rounded_full()
                        .w(relative(fraction as f32))
                        .bg(rgb(0x00a4dc)),
                ),
            )
            .children(marks)
            .when_some(playing, |d, (name, label)| {
                let x = width * fraction as f32;
                d.child(
                    div()
                        .absolute()
                        .bottom_7()
                        .left((x - label * 0.5).clamp(px(0.), (width - label).max(px(0.))))
                        .w(label)
                        .py_1()
                        .rounded_md()
                        .bg(rgba(0x090b10ee))
                        .child(name)
                        .child(self.bar_area(2)),
                )
            })
            .when(total > 0., |d| {
                d.child(
                    div()
                        .absolute()
                        .size(dot)
                        .left((width * fraction as f32 - dot * 0.5).clamp(px(0.), (width - dot).max(px(0.))))
                        .rounded_full()
                        .bg(rgb(0x00b4ed)),
                )
            })
            .when_some(self.seek_hover.filter(|_| total > 0.), |d, ratio| {
                let frame = self.preview_picture(rem * 16., window, cx);
                let hovered = chapter(total * f64::from(ratio), window);
                let label = hovered.as_ref().map_or(px(0.), |(_, label)| *label);
                let bubble = label.max(if frame.is_some() { rem * 16. } else { rem * 5.5 });
                let has_time = !self.is_aiming;
                let x = width * ratio;
                let left = (x - bubble * 0.5).clamp(px(0.), (width - bubble).max(px(0.)));
                let ground = rgba(0x090b10ee);
                let frame = frame.map(|frame| {
                    // A long name takes more room than the picture, which stays above the position.
                    let room = (bubble - rem * 16.).max(px(0.));
                    let before = (x - left - rem * 8.).clamp(px(0.), room);
                    div().ml(before).w(rem * 16.).bg(ground).child(frame)
                });
                let words = div()
                    .bg(ground)
                    .text_center()
                    .children(hovered.map(|(name, _)| name.pt_1().when(!has_time, |d| d.pb_1())))
                    .when(has_time, |d| {
                        d.child(div().py_1().child(timestamp(total * f64::from(ratio))))
                    });
                d.child(
                    div()
                        .absolute()
                        .size(dot)
                        .left((x - dot * 0.5).clamp(px(0.), (width - dot).max(px(0.))))
                        .rounded_full()
                        // The position is where the key moves it.
                        .when(has_time, |d| d.bg(white())),
                )
                .child(
                    div()
                        .absolute()
                        .bottom_7()
                        .left(left)
                        .w(bubble)
                        .overflow_hidden()
                        .rounded_md()
                        .children(frame)
                        .child(words)
                        .child(self.bar_area(2)),
                )
            })
            .on_mouse_move(cx.listener(move |app, event: &MouseMoveEvent, _, cx| {
                if !app.steer
                    && let Some(video) = app.video.as_mut()
                {
                    video.seek_hover = Some(ratio_at(event.position.x));
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|app, hovered: &bool, _, cx| {
                if !hovered && let Some(video) = app.video.as_mut() {
                    video.seek_hover = None;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, _| {
                if let Some(video) = &mut this.video
                    && total > 0.
                {
                    video.seek(total * f64::from(ratio_at(event.position().x)));
                }
            }));
        div()
            .flex()
            .items_center()
            .when(times_on_seek_bar, |d| {
                d.child(div().w(inset).text_center().child(timestamp(position)))
            })
            .child(track)
            .when(times_on_seek_bar && total > 0., |d| {
                d.child(
                    div()
                        .w(inset)
                        .text_center()
                        .child(format!("-{}", timestamp((total - position).max(0.)))),
                )
            })
    }

    pub fn bar(&self, window: &mut Window, cx: &mut Context<super::Desktop>) -> AnyElement {
        let state = self.player.state();
        let times_on_seek_bar = !is_phone() && self.store.get().playback.times_on_seek_bar;
        let track = self.track.as_ref();
        let now = self.session.as_ref().and_then(PlaybackSession::now_playing);
        let steps = self.osd_steps(now.as_deref(), &state).into_iter();
        div()
            .flex_shrink_0()
            .bg(rgb(0x101319))
            .text_color(rgb(0xffffff))
            .text_sm()
            .child(self.seek_bar(&state, times_on_seek_bar, window, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_3()
                    .pb_2()
                    .map(super::clear_bottom)
                    .child(
                        div()
                            .id("expand")
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_3()
                            .cursor_pointer()
                            .when_some(self.track_info.cover.clone(), |d, cover| {
                                d.child(
                                    img(cover)
                                        .size_10()
                                        .flex_shrink_0()
                                        .object_fit(ObjectFit::Cover)
                                        .rounded_md(),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().child(self.title.clone()))
                                    .child(
                                        div()
                                            .truncate()
                                            .opacity(0.7)
                                            .child(track.map(|t| t.artists.join(", ")).unwrap_or_default()),
                                    ),
                            )
                            .on_click(cx.listener(|app, _, _, cx| {
                                if let Some(video) = app.video.as_mut() {
                                    video.minimized = false;
                                    cx.notify();
                                }
                            })),
                    )
                    .children(
                        steps
                            .filter(|key| matches!(*key, "previous" | "space" | "next"))
                            .map(|key| self.step_button(key, &state, cx)),
                    )
                    .when(!times_on_seek_bar, |d| {
                        d.child(div().px_2().child(format!(
                            "{} / {}",
                            timestamp(self.osd_position(&state)),
                            timestamp(state.duration.unwrap_or_default())
                        )))
                    })
                    .when(is_known("m", is_phone()), |d| {
                        d.child(self.button(
                            "m",
                            if state.muted {
                                IconName::VolumeX
                            } else {
                                IconName::Volume2
                            },
                            if state.muted { t!("Unmute") } else { t!("Mute") },
                            cx,
                        ))
                    })
                    // A phone has its own keys for the volume.
                    .when(!is_phone(), |d| {
                        d.child(
                            div()
                                .w_24()
                                .child(Slider::new(&self.volume).accessibility_label(t!("Volume"))),
                        )
                    })
                    .child(self.button("stop", IconName::Close, t!("Stop"), cx)),
            )
            .into_any_element()
    }

    fn is_on_bar(&self, position: Point<Pixels>) -> bool {
        let [above, below, _] = self.bars.get();
        above.contains(&position) || below.contains(&position)
    }

    fn bar_area(&self, index: usize) -> impl IntoElement + use<> {
        let bars = self.bars.clone();
        let measure = move |bounds, _: &mut Window, _: &mut App| {
            let mut areas = bars.get();
            areas[index] = bounds;
            bars.set(areas);
        };
        canvas(measure, |_, _, _, _| ()).absolute().inset_0()
    }

    /// The limit in the settings, unless the account cannot have less than the original.
    fn shown_limit(&self) -> Option<u64> {
        let converts = self.session.as_ref().is_some_and(PlaybackSession::may_convert);
        self.store.get().playback.max_bitrate.filter(|_| converts)
    }

    fn original_label(&self, now: &NowPlaying) -> String {
        quality::original_label(&now.source, self.shown_limit())
    }

    /// The subtitles that the app draws. They keep away from the controls.
    #[cfg(target_os = "android")]
    pub(super) fn subtitles(&self, window: &Window) -> Vec<AnyElement> {
        let is_on_phone = self.is_on_phone();
        if (self.layer.is_none() && !is_on_phone) || self.phone_is_seeking() {
            return Vec::new();
        }
        let style = &self.store.get().playback.subtitle_style;
        let height = window.viewport_size().height;
        let covered = self.covered.map(|part| height * part);
        let scale = window.scale_factor();
        // mpv puts the pictures where the disc has them when the video is in the middle of the window.
        let moved = self
            .stage(window)
            .map_or(px(0.), |stage| stage.center().y - height / 2.);
        let pictures = self.subtitle_pictures.iter().flat_map(|pictures| &pictures.images);
        let pictures: Vec<_> = pictures
            .map(|(place, image)| (place.map(|pixels| px(pixels as f32 / scale)), image))
            .collect();
        let end = pictures
            .iter()
            .map(|(place, _)| place.bottom())
            .max()
            .unwrap_or_default();
        let shift = (end - (height - covered[1])).max(px(0.));
        let pictures = pictures.into_iter().map(|(place, image)| {
            let is_low = place.top() > height / 2.;
            img(image.clone())
                .absolute()
                .left(place.left())
                .top(place.top() + moved - if is_low { shift } else { px(0.) })
                .w(place.size.width)
                .h(place.size.height)
                .object_fit(ObjectFit::Fill)
                .into_any_element()
        });
        let screen = Screen::of(window);
        let unit = if is_on_phone { screen.words() } else { height } / 720.;
        let [first, second] = self.subtitles.each_ref().map(|text| Words::read(text));
        let block = |lines, unit| subtitle(lines, style, unit);
        let chosen = unit * self.player.chosen_subtitle_scale() as f32;
        let texts = if is_on_phone && self.phone_has_words_below(&screen) {
            let [below, above] = screen.words_next_to(self.phone_picture(&screen));
            [
                ([block(first, chosen), None], below),
                ([block(second, unit), None], above),
            ]
        } else {
            let (high, low) = first.into_iter().partition(|words| words.is_high);
            let above = [block(second, unit), block(high, chosen)];
            let below = WordsAt::Video(style.position, covered);
            [([block(low, chosen), None], below), (above, WordsAt::Video(0, covered))]
        };
        // Next to a list at the right side.
        let covered = if is_on_phone {
            self.phone_covers_right(&screen)
        } else {
            px(0.)
        };
        let texts = texts.map(|(blocks, place)| {
            let area = div().absolute().top_0().bottom_0().left_0().right(covered);
            let blocks = blocks.into_iter().flatten();
            area.child(subtitle_area(blocks, place, unit, height))
                .into_any_element()
        });
        pictures.chain(texts).collect()
    }

    /// On a TV and on a phone `slot` is everything that lies over the video.
    pub fn view(
        &self,
        window: &mut Window,
        cx: &mut Context<super::Desktop>,
        slot: AnyElement,
        styles: &super::styles::Styles,
    ) -> AnyElement {
        let state = self.player.state();
        let mut view = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_color(rgb(0xffffff))
            .text_sm()
            .bg(rgba(0x00000001));
        #[cfg(not(windows))]
        {
            view = view.relative().bg(black()).when_some(self.frame.clone(), |d, frame| {
                let frame = img(frame).absolute().object_fit(ObjectFit::Contain);
                d.child(match self.stage(window) {
                    Some(stage) => frame
                        .left(stage.left())
                        .top(stage.top())
                        .w(stage.size.width)
                        .h(stage.size.height),
                    None => frame.inset_0().size_full(),
                })
            });
        }
        #[cfg(windows)]
        if let Some(output) = self.output {
            let scale = window.scale_factor();
            let view_size = window.viewport_size();
            view = view.child(
                div()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .border_x((view_size.width - px(output.width as f32 / scale)) / 2.)
                    .border_y((view_size.height - px(output.height as f32 / scale)) / 2.)
                    .border_color(black()),
            );
        }
        #[cfg(target_os = "android")]
        if self.layer.is_some() {
            view = view.bg(rgba(0x00000001));
        }
        #[cfg(target_os = "linux")]
        if let Some(gpu) = &self.gpu {
            let hdr_frame = gpu.hdr_frame.clone().filter(|_| self.hdr.is_some());
            if let Some(frame) = hdr_frame {
                view = view.bg(transparent_black()).child(hdr_video(frame));
            } else if let Some(frame) = gpu.frame.clone() {
                view = view.child(surface(frame).absolute().inset_0().size_full());
            }
        }
        if super::is_tv() || self.has_phone_form() {
            return view.child(slot).into_any_element();
        }
        let is_song = self.track.is_some();
        if is_song {
            // An open list and a message have a row of their own below the song.
            view = view.child(div().absolute().inset_0().bg(rgb(SONG_PAGE)));
        }
        // Over a song the bars are as dark as over black.
        let bar_color = |color: u32, over_song: u32| if is_song { rgb(over_song) } else { rgba(color) };
        let mut areas = self.bars.get();
        areas[2] = Bounds::default();
        self.bars.set(areas);
        let now = self.session.as_ref().and_then(PlaybackSession::now_playing);
        let row = self.controls_visible.then(|| self.row(now.as_deref(), &state, window));
        if let Some(row) = &row {
            // The page of a song has its names already, but in a high window it has no room for them next to the lyrics.
            let view_size = window.viewport_size();
            let is_cut = !self.track_info.lyrics.lyrics.is_empty() && view_size.height > view_size.width;
            let [title, detail] = if self.track.is_some() && !is_cut {
                Default::default()
            } else {
                self.osd_words()
            };
            let [time, end] = &row.clock;
            let show_end = !end.is_empty() && !row.steps.contains(&"end_time");
            view = view.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .p_3()
                    .bg(bar_color(0x090b10cc, 0x07090d))
                    .child(self.bar_area(0))
                    .child(self.button("back", IconName::ArrowLeft, t!("Back"), cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_lg().child(title))
                            .when(!detail.is_empty(), |d| {
                                d.child(div().truncate().opacity(0.72).child(detail))
                            }),
                    )
                    .when(state.width > 0 && !row.has_dots, |d| {
                        let label = t!("Decoder: %{name}", name = self.decoder_label(&state));
                        d.child(self.button("decoder", IconName::Cpu, label, cx))
                    })
                    .when(!row.has_dots, |d| {
                        d.child(self.button("i", IconName::ChartColumn, t!("Stats for Nerds (I)"), cx))
                    })
                    .child(self.status(&state))
                    .child(
                        div()
                            .flex_none()
                            .max_w(relative(0.4))
                            .text_right()
                            .child(div().text_lg().child(time.clone()))
                            .when(show_end, |d| d.child(div().opacity(0.72).child(end.clone()))),
                    ),
            );
        }
        let mut screen = div().id("screen").flex_1().min_h_0();
        if let Some(track) = &self.track {
            let size = (window.viewport_size().height * 0.42)
                .min(window.viewport_size().width * 0.35)
                .min(px(420.));
            let mut album = div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .max_w(rems(30.))
                .when_some(self.track_info.cover.clone(), |d, cover| {
                    d.child(img(cover).size(size).object_fit(ObjectFit::Contain).rounded_lg())
                })
                .child(div().text_xl().child(track.name.clone()))
                .child(track.artists.join(", "));
            if let Some(title) = &track.album {
                album = album.child(div().opacity(0.7).child(title.clone()));
            }
            let chapters = self.chapters();
            let chapter = chapter_label(&chapters, self.osd_position(&state)).filter(|_| chapters.len() > 1);
            let most = window.viewport_size().width - window.rem_size() * 3.;
            let chapter = chapter.map(|chapter| div().max_w(most).text_center().opacity(0.7).child(chapter));
            album = album.children(chapter);
            screen = screen
                .flex()
                .items_center()
                .justify_center()
                .gap_6()
                .bg(rgb(SONG_PAGE))
                .p_6()
                .child(album);
            let lines = &self.track_info.lyrics.lyrics;
            if !lines.is_empty() {
                let timed = lines.iter().any(|line| line.start.is_some());
                let current = lines.iter().rposition(|line| {
                    line.start
                        .is_some_and(|start| start as f64 <= state.position * 10_000_000.)
                });
                let mut lyrics = div()
                    .id("lyrics")
                    .max_h_full()
                    .max_w(rems(34.))
                    .when(!timed, |d| d.overflow_y_scroll());
                let start = if timed {
                    current.unwrap_or(0).saturating_sub(2)
                } else {
                    0
                };
                for (i, line) in lines
                    .iter()
                    .enumerate()
                    .skip(start)
                    .take(if timed { 6 } else { usize::MAX })
                {
                    lyrics = lyrics.child(
                        div()
                            .py_1()
                            .text_lg()
                            .when(timed && current != Some(i), |d| d.opacity(0.55))
                            .child(line.text.clone()),
                    );
                }
                screen = screen.child(lyrics);
            }
        }
        view = view.child(screen.on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
            if let Some(video) = this.video.as_mut() {
                let is_touch = matches!(event, ClickEvent::Touch(_));
                if !video.controls_visible && (is_touch || video.is_on_bar(event.position())) {
                    video.active = Instant::now();
                } else {
                    video.key("space", window);
                }
                cx.notify();
            }
        })));
        if let Some((_, message)) = &self.notice {
            view = view.child(
                div().flex().justify_end().p_4().child(
                    div()
                        .rounded_lg()
                        .px_4()
                        .py_3()
                        .bg(rgba(0x0c1017f5))
                        .child(message.clone()),
                ),
            );
        }
        if let Some(label) = self.skip_label() {
            view =
                view.child(div().flex().justify_end().p_4().child(
                    div().rounded_lg().bg(rgb(0x007da9)).child(
                        super::ui::button("skip", label).bg(rgb(0x007da9)).on_click(cx.listener(
                            |app, _, window, cx| {
                                if let Some(video) = app.video.as_mut() {
                                    video.key("skip", window);
                                    cx.notify();
                                }
                            },
                        )),
                    ),
                ));
        }
        if let Some(next) = &self.next {
            let left = (state.duration.unwrap_or_default() - state.position).max(0.);
            view = view.child(
                div().flex().justify_end().p_4().child(
                    div()
                        .max_w(rems(26.))
                        .rounded_lg()
                        .bg(rgba(0x090b10eb))
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .opacity(0.8)
                                .child(t!("Next episode in %{seconds}s", seconds = left.round())),
                        )
                        .child(div().truncate().text_lg().child(episode_title(next)))
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    super::ui::button("play-next", t!("Play now"))
                                        .bg(rgb(0x007da9))
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            if let Some(video) = app.video.as_mut() {
                                                video.key("next", window);
                                                cx.notify();
                                            }
                                        })),
                                )
                                .child(super::ui::button("dismiss-next", t!("Hide")).on_click(cx.listener(
                                    |app, _, _, cx| {
                                        if let Some(video) = app.video.as_mut() {
                                            video.next_dismissed = true;
                                            cx.notify();
                                        }
                                    },
                                ))),
                        ),
                ),
            );
        }
        if self.asking {
            view = view.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(0x00000099))
                    .occlude()
                    .child(
                        div()
                            .rounded_lg()
                            .bg(rgb(0x090b10))
                            .p_6()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_4()
                            .child(div().text_xl().child(t!("Still watching?")))
                            .child(div().flex().gap_2().children(
                                [("space", t!("Continue")), ("stop", t!("Stop"))].map(|(key, label)| {
                                    super::ui::button(key, label)
                                        .when(key == "space", |d| d.bg(rgb(0x007da9)))
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            if let Some(video) = app.video.as_mut() {
                                                video.key(key, window);
                                                cx.notify();
                                            }
                                        }))
                                }),
                            )),
                    ),
            );
        }
        if self.stats {
            let lines = self.stats_lines(&state);
            let mut panel = div()
                .id("playback-stats")
                .absolute()
                .right_4()
                .top(rems(5.))
                .w(rems(34.))
                .max_w_full()
                .max_h((window.viewport_size().height - window.rem_size() * 10.).max(px(80.)))
                .overflow_y_scroll()
                .occlude()
                .rounded_lg()
                .bg(rgba(0x090b10eb))
                .p_4()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(t!("Stats for Nerds")))
                        .child(self.button("i", IconName::Close, t!("Close stats"), cx)),
                );
            for (label, value) in lines {
                if value.is_empty() {
                    panel = panel.child(
                        div()
                            .mt_1()
                            .text_color(rgb(0x56c9ed))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label),
                    );
                    continue;
                }
                panel = panel.child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .justify_between()
                        .gap_2()
                        .child(div().w(rems(8.)).flex_shrink_0().opacity(0.72).child(label))
                        .child(div().flex_1().min_w_0().child(value)),
                );
            }
            view = view.child(panel);
        }
        let Some(row) = row else {
            return view.into_any_element();
        };
        if let Some(kind) = self.menu
            && let Some(now) = &now
        {
            let mut list = div()
                .id(SharedString::from(format!("player-{kind}")))
                .min_h_0()
                .max_h(rems(15.625))
                .overflow_y_scroll()
                .track_scroll(&self.menu_scroll);
            let mut menu = div()
                .w(rems(21.875))
                .max_w_full()
                .p_2()
                .rounded_lg()
                .bg(rgba(0x0c1017f5))
                .flex()
                .flex_col();
            if kind == MORE {
                if is_known("m", is_phone()) {
                    let volume = div().flex().items_center().gap_1().pl_3().py_2();
                    let volume = volume.child(div().flex_1().child(t!("Volume")));
                    menu = menu.child(volume.children(self.volume(&state)));
                }
                list = list.children(self.dots(&row.buttons, now, &state, cx));
            }
            // These are in the part that scrolls, because a gamepad only gets to the lines there.
            for stepper in self.steppers(kind, now, &state) {
                list = list.child(Self::stepper(stepper, cx));
            }
            if kind == "Queue" && !row.has_dots && stops_in_list(is_phone(), self.track.is_some()) {
                // It is the last line of the dots, and without them this is the only list.
                let stop = self.dots(&row.buttons, now, &state, cx).pop();
                list = list.children(stop);
            }
            let choices = self.choices(kind, now, &state);
            if choices.is_empty() && kind != MORE {
                list = list.child(match kind {
                    "Audio" => t!("No audio available"),
                    "Chapters" => t!("No chapters available"),
                    "Quality" => t!("No quality available"),
                    "Queue" => t!("No queue available"),
                    "Subtitle" => t!("No subtitle available"),
                    _ => t!("No version available"),
                });
            }
            let is_second = |entry: &Entry| matches!(entry.choice, Choice::SecondSubtitle(_));
            let second = choices.iter().position(is_second);
            for (index, entry) in choices.into_iter().enumerate() {
                if Some(index) == second {
                    list = list.child(
                        div()
                            .px_3()
                            .pt_3()
                            .pb_1()
                            .text_sm()
                            .opacity(0.72)
                            .child(t!("Second subtitle, at the top")),
                    );
                }
                let Entry {
                    choice,
                    name,
                    value,
                    is_on,
                } = entry;
                let value = (!value.is_empty()).then(|| {
                    let value = div().flex_none().max_w(relative(0.5)).truncate().child(value);
                    value.when(!is_on, |d| d.opacity(0.72))
                });
                list = list.child(
                    div()
                        .id(("track", index as u32))
                        .flex()
                        .gap_3()
                        .rounded_md()
                        .px_3()
                        .py_2()
                        .cursor_pointer()
                        .when(is_on, |s| s.text_color(rgb(0x00a4dc)))
                        .hover(|s| s.bg(rgba(0xffffff20)))
                        .child(div().flex_1().min_w_0().child(name))
                        .children(value)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(video) = this.video.as_mut() {
                                video.choose(&choice);
                                cx.notify();
                            }
                        })),
                );
            }
            menu = menu.child(list);
            view = view.child(div().min_h_0().flex().justify_end().px_4().child(menu));
        }
        let line = || div().flex().items_center();
        let steps = row.steps.iter().map(|key| match *key {
            "end_time" => div().px_2().child(row.clock[1].clone()).into_any_element(),
            _ => self.step_button(key, &state, cx),
        });
        let steps: Vec<_> = steps.collect();
        let mut right = Vec::new();
        for key in &row.buttons {
            right.push(self.bar_button(key, &state, window, cx));
            if *key == "m" && !row.has_dots {
                right.extend(self.volume(&state).map(IntoElement::into_any_element));
            }
        }
        if row.has_dots {
            right.push(self.button(MORE, IconName::Ellipsis, t!("More"), cx));
        }
        let times = (!row.times_on_seek_bar).then(|| {
            let times = [self.osd_position(&state), state.duration.unwrap_or_default()].map(timestamp);
            div().px_2().child(times.join(" / "))
        });
        let bar = line().px_3().pb_3();
        let bar = if row.has_two_lines {
            // With a large scale even these need more room than there is.
            let above = line().flex_wrap().children(times).child(div().flex_1()).children(right);
            let below = line().flex_wrap().justify_center().children(steps);
            bar.flex_col().items_stretch().child(above).child(below)
        } else {
            bar.children(steps)
                .children(times)
                .child(div().flex_1())
                .children(right)
        };
        view.child(
            styles.apply(
                div()
                    .bg(bar_color(0x090b10dd, 0x08090e))
                    .child(self.bar_area(1))
                    .child(slot)
                    .child(self.seek_bar(&state, row.times_on_seek_bar, window, cx))
                    .child(bar),
                "videoOsdBottom",
            ),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ANSWER_LIFETIME, Arc, Instant, MediaStream, NO_SUBTITLE, NowPlaying, ServerStats, Value, chapter_label,
        deinterlace, disc_area, disc_shape, fits_direct, json, playback_stats, size, track_lines, track_name,
        without_opacity,
    };

    #[test]
    fn only_some_subtitles_need_the_graphics_chip() {
        let is_direct = |video: Value, codec: &str, is_text: bool| {
            let now = NowPlaying {
                entry_id: 1,
                sync_entry: None,
                quality: None,
                is_automatic: false,
                item: Default::default(),
                source: serde_json::from_value(json!({"MediaStreams": [
                    video,
                    {"Type": "Subtitle", "Index": 2, "Codec": codec, "IsTextSubtitleStream": is_text},
                    {"Type": "Subtitle", "Index": 3, "Codec": "pgssub", "IsTextSubtitleStream": false},
                ]}))
                .unwrap(),
                method: jfc_core::api::PlayMethod::DirectPlay,
                play_session_id: String::new(),
                audio_stream_index: None,
                subtitle_stream_index: if codec.is_empty() { NO_SUBTITLE } else { 2 },
                second_subtitle_index: NO_SUBTITLE,
                external_subtitles: Vec::new(),
                fell_back: false,
                is_on_disk: false,
            };
            fits_direct(&now)
        };
        let small = json!({"Type": "Video", "Width": 1920, "Height": 800, "VideoRangeType": "SDR"});
        let large = json!({"Type": "Video", "Width": 3840, "Height": 1600, "VideoRangeType": "SDR"});
        let hdr = json!({"Type": "Video", "Width": 1920, "Height": 1080, "VideoRangeType": "HDR10"});
        for video in [&small, &large, &hdr] {
            assert!(is_direct(video.clone(), "", false));
            assert!(is_direct(video.clone(), "subrip", true));
            assert!(is_direct(video.clone(), "pgssub", false));
        }
        assert!(!is_direct(small, "ass", true));
        assert!(is_direct(large, "ass", true));
        assert!(is_direct(hdr, "ass", true));
    }

    #[test]
    fn mpv_removes_the_lines_of_interlaced_videos() {
        let modes = |video: Value| {
            let now = NowPlaying {
                entry_id: 1,
                sync_entry: None,
                quality: None,
                is_automatic: false,
                item: Default::default(),
                source: serde_json::from_value(json!({"MediaStreams": [video]})).unwrap(),
                method: jfc_core::api::PlayMethod::DirectPlay,
                play_session_id: String::new(),
                audio_stream_index: None,
                subtitle_stream_index: NO_SUBTITLE,
                second_subtitle_index: NO_SUBTITLE,
                external_subtitles: Vec::new(),
                fell_back: false,
                is_on_disk: false,
            };
            ["no", "auto", "yes"].map(|mode| deinterlace(&now, mode))
        };
        let channel = json!({"Type": "Video", "Width": 1920, "Height": 1080, "IsInterlaced": true});
        assert_eq!(modes(channel), ["no", "yes", "yes"]);
        // Not every recording says that it is interlaced.
        let film = json!({"Type": "Video", "Width": 720, "Height": 576, "IsInterlaced": false});
        assert_eq!(modes(film), ["no", "auto", "yes"]);
        let large = json!({"Type": "Video", "Width": 3840, "Height": 2160, "VideoRangeType": "HDR10"});
        assert_eq!(modes(large), ["no", "auto", "auto"]);
    }

    #[test]
    fn the_app_draws_plain_words_only() {
        let stream = |codec: &str, is_text: bool| MediaStream {
            codec: codec.into(),
            is_text_subtitle_stream: is_text,
            ..Default::default()
        };
        assert!(super::has_plain_words(&stream("subrip", true), false));
        assert!(!super::has_plain_words(&stream("ass", true), false));
        assert!(super::has_plain_words(&stream("ass", true), true));
        assert!(!super::has_plain_words(&stream("PGSSUB", false), true));
        // The screen has another height for words when it lies on its side, but not for pictures.
        let size = |stream: &MediaStream| super::size_in_mpv(Some(stream), 0.7);
        assert_eq!([size(&stream("subrip", true)), size(&stream("ass", true))], [0.7; 2]);
        assert_eq!([size(&stream("PGSSUB", false)), super::size_in_mpv(None, 0.7)], [1.; 2]);
    }

    #[test]
    fn subtitles_keep_away_from_what_covers_the_part_with_the_video() {
        // The controls of the desktop, when the picture has the shape of the disc.
        let covered = super::covered_there([0.1, 0.25], 1000., [100., 800.]);
        assert_eq!(covered, [0., 0.1875]);
        // Half a screen. The seek bar begins just above the lower edge of the picture.
        let [above, below] = super::covered_there([48. / 384., 100. / 384.], 384., [91., 202.]);
        assert!(above < 0. && (0.04..0.05).contains(&below), "{above} {below}");
        assert_eq!(super::subtitle_places(100, [above, below]), [99, 0]);
        // A list has moved the picture up.
        let [_, below] = super::covered_there([0., 0.25], 800., [40., 200.]);
        assert_eq!(super::subtitle_places(100, [0., below]), [100, 0]);
    }

    #[test]
    fn picture_subtitles_know_the_shape_of_the_disc() {
        let shape_of = |video: f32, subtitle: Value, transcoding: Value| {
            let now = NowPlaying {
                entry_id: 1,
                sync_entry: None,
                quality: None,
                is_automatic: false,
                item: Default::default(),
                source: serde_json::from_value(json!({
                    "MediaStreams": [{"Type": "Video", "Width": 1440, "Height": 1080}, subtitle],
                    "TranscodingUrl": transcoding,
                }))
                .unwrap(),
                method: jfc_core::api::PlayMethod::DirectPlay,
                play_session_id: String::new(),
                audio_stream_index: None,
                subtitle_stream_index: 2,
                second_subtitle_index: NO_SUBTITLE,
                external_subtitles: Vec::new(),
                fell_back: false,
                is_on_disk: false,
            };
            disc_shape(&now, video)
        };
        let shape = |video: f32, subtitle: Value| shape_of(video, subtitle, Value::Null);
        let picture =
            |width: i32, height: i32| json!({"Type": "Subtitle", "Index": 2, "Width": width, "Height": height});
        let wide = Some(16. / 9.);
        assert_eq!(shape(2.4, picture(1920, 1080)), wide);
        assert_eq!(shape(2.4, picture(720, 480)), wide);
        assert_eq!(shape(2.4, json!({"Type": "Subtitle", "Index": 2})), wide);
        assert_eq!(shape(4. / 3., picture(1920, 1080)), wide);
        assert_eq!(shape(1.2, picture(720, 576)), Some(4. / 3.));
        // Nothing was cut off.
        assert_eq!(shape(16. / 9., picture(1920, 1080)), None);
        assert_eq!(shape(1920. / 1072., picture(1920, 1080)), None);
        assert_eq!(shape(4. / 3., picture(720, 576)), None);
        assert_eq!(shape(2.4, picture(1920, 800)), None);
        // The pixels of the video are not square, and those of the subtitles are the same.
        assert_eq!(shape(16. / 9., picture(1440, 1080)), None);
        // Other subtitles, and none.
        assert_eq!(
            shape(
                2.4,
                json!({"Type": "Subtitle", "Index": 2, "IsTextSubtitleStream": true})
            ),
            None
        );
        assert_eq!(shape(2.4, json!({"Type": "Subtitle", "Index": 3})), None);
        // The server has drawn it into the video.
        assert_eq!(shape_of(2.4, picture(1920, 1080), json!("/videos/1/main.m3u8")), None);
    }

    #[test]
    fn the_output_has_the_shape_of_the_disc() {
        let area = |width: i32, height: i32, video: f32| {
            let area = disc_area(size(width, height), video, 16. / 9.);
            assert_eq!([(width - area.width) % 2, (height - area.height) % 2], [0, 0]);
            (area.width, area.height)
        };
        assert_eq!(area(1920, 1080, 2.4), (1920, 1080));
        assert_eq!(area(1920, 1440, 2.4), (1920, 1080));
        assert_eq!(area(1984, 1421, 2.4), (1984, 1117));
        // The bars of the window are smaller than those of the disc.
        assert_eq!(area(1920, 1000, 2.4), (1920, 1000));
        assert_eq!(area(3440, 1000, 2.4), (2406, 1000));
        // The bars were at the sides.
        assert_eq!(area(1920, 1080, 4. / 3.), (1920, 1080));
        assert_eq!(area(2560, 1080, 4. / 3.), (1920, 1080));
        assert_eq!(area(1600, 1200, 4. / 3.), (1600, 1200));
    }

    #[test]
    fn subtitle_pictures_get_their_colors_back() {
        let pixels = [0, 0, 0, 0, 10, 20, 30, 255, 64, 32, 0, 128, 9, 0, 0, 3];
        let expected = [0, 0, 0, 0, 10, 20, 30, 255, 128, 64, 0, 128, 255, 0, 0, 3];
        assert_eq!(without_opacity(&pixels), expected);
    }

    #[test]
    fn playback_stats_distinguish_source_and_selected_tracks() {
        use jfc_core::api::PlayMethod;
        let mut now = NowPlaying {
            entry_id: 1,
            sync_entry: None,
            quality: None,
            is_automatic: false,
            item: Default::default(),
            source: serde_json::from_value(json!({
                "Container":"mkv",
                "MediaStreams":[
                    {"Type":"Video","Codec":"av1","BitDepth":10,"VideoRange":"SDR"},
                    {"Type":"Audio","Index":1,"Codec":"aac"},
                    {"Type":"Audio","Index":2,"Codec":"ac3"}
                ]
            }))
            .unwrap(),
            method: PlayMethod::DirectPlay,
            play_session_id: String::new(),
            audio_stream_index: Some(2),
            subtitle_stream_index: NO_SUBTITLE,
            second_subtitle_index: NO_SUBTITLE,
            external_subtitles: Vec::new(),
            fell_back: false,
            is_on_disk: false,
        };
        let state = jfc_core::mpv::State {
            tracks: Arc::new(
                serde_json::from_value(json!([
                    {"type":"video","id":1,"selected":true,"codec":"av1"},
                    {"type":"audio","id":1,"selected":true,"codec":"aac"}
                ]))
                .unwrap(),
            ),
            video_bitrate: Some(1_400_000.),
            audio_bitrate: Some(326_000.),
            audio_layout: Some("5.1".into()),
            ..Default::default()
        };
        let direct = playback_stats(&state, Some(&now), None);
        assert!(direct.contains(&("Video", "AV1, 10-bit, SDR, 1.40 Mbps".into())));
        assert!(direct.contains(&("Audio", "AAC, 5.1, 326 kbps".into())));
        assert!(direct.contains(&("Audio", "Direct, AAC".into())));
        assert!(direct.contains(&("Subtitles", "Off".into())));
        now.method = PlayMethod::Transcode;
        now.source.transcoding_url =
            Some("/stream?videoCodec=copy&AudioCodec=aac&SubtitleMethod=Encode&api_key=secret".into());
        let without_subtitle = playback_stats(&state, Some(&now), None);
        assert!(without_subtitle.contains(&("Subtitles", "Off".into())));
        now.subtitle_stream_index = 3;
        let mixed = playback_stats(&state, Some(&now), None);
        assert!(mixed.contains(&("Video", "Direct, AV1".into())));
        assert!(mixed.contains(&("Audio", "Transcoded, AC3 to AAC".into())));
        assert!(mixed.contains(&("Subtitles", "Burned in".into())));
        assert!(!mixed.iter().any(|(_, value)| value.contains("secret")));
    }

    #[test]
    fn playback_stats_follow_the_server() {
        use jfc_core::api::PlayMethod;
        let mut now = NowPlaying {
            entry_id: 1,
            sync_entry: None,
            quality: None,
            is_automatic: false,
            item: Default::default(),
            source: serde_json::from_value(json!({
                "Id": "s",
                "Container": "mkv",
                "TranscodingContainer": "ts",
                "TranscodingUrl": "/videos/i/master.m3u8?VideoCodec=hevc,h264&AudioCodec=aac",
                "MediaStreams": [
                    {"Type": "Video", "Index": 0, "Codec": "hevc"},
                    {"Type": "Audio", "Index": 1, "Codec": "truehd"},
                    {"Type": "Subtitle", "Index": 2, "Codec": "subrip"},
                    {"Type": "Subtitle", "Index": 3, "Codec": "mov_text"}
                ]
            }))
            .unwrap(),
            method: PlayMethod::Transcode,
            play_session_id: String::new(),
            audio_stream_index: Some(1),
            subtitle_stream_index: 2,
            second_subtitle_index: NO_SUBTITLE,
            external_subtitles: [(2, "subrip"), (3, "srt")]
                .map(|(index, format)| jfc_core::api::ExternalSubtitle {
                    index,
                    url: format!("https://media.example.com/Videos/i/s/Subtitles/{index}/0/Stream.{format}"),
                    title: String::new(),
                    language: String::new(),
                })
                .into(),
            fell_back: false,
            is_on_disk: false,
        };
        let state = jfc_core::mpv::State {
            tracks: Arc::new(
                serde_json::from_value(json!([
                    {"type": "video", "id": 1, "selected": true, "codec": "hevc"},
                    {"type": "audio", "id": 1, "selected": true, "codec": "aac"},
                    {"type": "sub", "id": 1, "selected": true, "external": true, "codec": "subrip"}
                ]))
                .unwrap(),
            ),
            ..Default::default()
        };
        let stats = |info: serde_json::Value| ServerStats {
            answers: flume::bounded(1).1,
            latest: Some((
                Instant::now(),
                serde_json::from_value(json!([
                    {"PlayState": {"MediaSourceId": "other"}, "TranscodingInfo": {"Container": "other"}},
                    {"PlayState": {"MediaSourceId": "s"}, "TranscodingInfo": info}
                ]))
                .unwrap(),
            )),
        };
        let server = |now: &NowPlaying, stats: &ServerStats| {
            let mut lines = playback_stats(&state, Some(now), stats.transcoding(now));
            lines.split_off(lines.iter().position(|(label, _)| *label == "Server").unwrap() + 1)
        };
        let remux = stats(json!({
            "VideoCodec": "hevc", "IsVideoDirect": true, "AudioCodec": "aac", "IsAudioDirect": false,
            "Container": "mp4", "HardwareAccelerationType": "vaapi", "TranscodeReasons": ["AudioCodecNotSupported"]
        }));
        let expected = [
            ("Method", "Direct stream"),
            ("Video", "Direct, HEVC"),
            ("Audio", "Transcoded, TRUEHD to AAC"),
            ("Subtitles", "External SUBRIP"),
            ("Container", "MKV to MP4"),
            ("Reasons", "Audio codec not supported"),
        ];
        assert_eq!(
            server(&now, &remux),
            expected.map(|(label, value)| (label, value.into()))
        );

        let without_answer = [
            ("Method", "Transcoding"),
            ("Video", "Transcoded, HEVC to HEVC"),
            ("Audio", "Transcoded, TRUEHD to AAC"),
            ("Subtitles", "External SUBRIP"),
            ("Container", "MKV to TS"),
        ]
        .map(|(label, value)| (label, value.into()));
        assert_eq!(server(&now, &stats(json!(null))), without_answer);
        let mut old = stats(json!({"Container": "mp4"}));
        old.latest.as_mut().unwrap().0 -= ANSWER_LIFETIME;
        assert_eq!(server(&now, &old), without_answer);

        now.subtitle_stream_index = 3;
        let full = stats(json!({
            "VideoCodec": "h264", "AudioCodec": "truehd", "IsAudioDirect": true, "Container": "ts",
            "HardwareAccelerationType": "vaapi",
            "TranscodeReasons": ["ContainerBitrateExceedsLimit", "VideoResolutionNotSupported"]
        }));
        let expected = [
            ("Method", "Transcoding"),
            ("Video", "Transcoded, HEVC to H264"),
            ("Audio", "Direct, TRUEHD"),
            ("Subtitles", "Transcoded, MOV_TEXT to SRT"),
            ("Container", "MKV to TS"),
            ("Acceleration", "vaapi"),
            (
                "Reasons",
                "Container bitrate exceeds limit, Video resolution not supported",
            ),
        ];
        assert_eq!(
            server(&now, &full),
            expected.map(|(label, value)| (label, value.into()))
        );

        now.method = PlayMethod::DirectPlay;
        now.source.transcoding_url = None;
        let direct = server(&now, &full);
        assert!(direct.contains(&("Method", "Direct play".into())));
        assert!(direct.contains(&("Video", "Direct, HEVC".into())));
        assert!(direct.contains(&("Container", "Direct, MKV".into())));
        assert_eq!(direct.len(), 5);
    }

    #[test]
    fn the_bar_has_every_button() {
        let all = ["previous", "pagedown", "space", "left", "right", "pageup", "next"];
        assert_eq!(super::steps(true, true, true), all);
        assert_eq!(
            super::steps(true, false, true),
            ["previous", "space", "left", "right", "next"]
        );
        assert_eq!(
            super::steps(false, true, false),
            ["pagedown", "space", "left", "right", "pageup"]
        );
        let menus = super::MENUS.iter();
        for key in menus.chain(&["favorite", "m", "backspace", "f"]) {
            assert!(super::BUTTONS.contains(key), "{key}");
        }
        assert_eq!(super::BUTTONS.len(), super::MENUS.len() + 4);
    }

    #[test]
    fn a_phone_has_neither_volume_nor_sleep_timer() {
        let missing = |is_phone: bool| {
            let all = super::BUTTONS.into_iter().chain(super::MENUS);
            all.filter(|key| !super::is_known(key, is_phone)).collect::<Vec<_>>()
        };
        assert_eq!(missing(true), ["m", "Sleep", "Sleep"]);
        assert!(missing(false).is_empty());
    }

    #[test]
    fn only_a_song_on_a_phone_stops_in_a_list() {
        let forms = [(true, true), (true, false), (false, true), (false, false)];
        let stops = forms.map(|(is_phone, is_song)| super::stops_in_list(is_phone, is_song));
        assert_eq!(stops, [true, false, false, false]);
    }

    #[test]
    fn the_player_keeps_the_order_of_available_controls() {
        let mut playback = jfc_core::store::Playback::default();
        let mut available = super::steps(false, false, true);
        assert_eq!(playback.controls(&available), ["space", "left", "right", "next"]);
        playback.player_controls = ["previous", "left", "space", "end_time", "right", "space"]
            .map(str::to_owned)
            .into();
        assert_eq!(playback.controls(&available), ["left", "space", "right"]);
        available.push("end_time");
        assert_eq!(playback.controls(&available), ["left", "space", "end_time", "right"]);
    }

    #[test]
    fn the_times_keep_their_width() {
        assert_eq!(
            [0., 599., 600., 3600.].map(|position| super::times_width(position, 7200.)),
            [9.5; 4]
        );
        // A channel without an end.
        assert_eq!(super::times_width(3600., 0.), 9.5);
    }

    #[test]
    fn a_held_key_is_one_press() {
        let start = Instant::now();
        let after = |ms: u64| start + super::Duration::from_millis(ms);
        let mut held = super::Held::new("enter", start, super::LET_GO);
        assert!(!held.comes_again("space", after(30)));
        assert!(held.comes_again("enter", after(660)) && held.comes_again("enter", after(690)));
        // The window can lose the focus before the key is let go.
        assert!(!held.comes_again("enter", after(2000)));
    }

    #[test]
    fn no_button_is_lost_when_the_row_is_narrow() {
        // The times of a film take 9.5 rem.
        let fit = |width: f32| super::fit_buttons(super::BUTTONS.to_vec(), &[], 7, 9.5, width);
        let all = 20. * 2.5 + 9. + 9.5;
        assert_eq!(fit(all), (super::BUTTONS.to_vec(), Vec::new()));
        for width in [all - 0.1, 47., 21.] {
            let (row, hidden) = fit(width);
            assert_eq!(row, ["favorite", "backspace", "Audio", "Subtitle"]);
            assert_eq!(row.len() + hidden.len(), super::BUTTONS.len());
        }
        let (row, _) = super::fit_buttons(super::BUTTONS.to_vec(), &["m", "Sleep"], 7, 9.5, 21.);
        assert_eq!(row, ["favorite", "m", "backspace", "Sleep", "Audio", "Subtitle"]);
        // A song has fewer of them.
        let song = vec!["m", "Speed", "Queue", "Sleep", "Audio"];
        assert_eq!(super::fit_buttons(song.clone(), &[], 5, 6., 40.), (song, Vec::new()));
    }

    #[test]
    fn the_queue_says_how_long_a_song_is() {
        let note = |kind: &str| {
            let item = json!({"Name": "Ropes", "Type": kind, "IndexNumber": 3, "RunTimeTicks": 1_680_000_000_i64});
            super::queue_note(&serde_json::from_value(item).unwrap())
        };
        assert_eq!(
            [note("Audio"), note("AudioBook")],
            [Some("2:48".into()), Some("2:48".into())]
        );
        // The number of a track or of a film in its box is not the one of an episode.
        assert_eq!([note("Episode"), note("Movie")], [Some("E3".into()), None]);
    }

    #[test]
    fn chapters_have_a_number_and_a_name() {
        let chapters = [
            (0., "The Coast"),
            (60., "Chapter 2"),
            (120., "2\nLamps"),
            (180., "Part 4: Fog"),
        ];
        let chapters = chapters.map(|(start, name)| (start, name.to_owned()));
        let label = |position| chapter_label(&chapters, position);
        assert_eq!(label(59.).unwrap(), "Chapter 1, The Coast");
        assert_eq!(label(60.).unwrap(), "Chapter 2");
        assert_eq!(label(179.).unwrap(), "Chapter 3, 2 Lamps");
        assert_eq!(label(500.).unwrap(), "Part 4: Fog");
        assert_eq!(chapter_label(&chapters[1..], 10.), None);
        // Above the seek bar.
        let name = |position| super::chapter_name(&chapters, position);
        assert_eq!(name(59.).unwrap(), "The Coast");
        assert_eq!(name(179.).unwrap(), "2 Lamps");
        assert_eq!(super::chapter_name(&chapters[1..], 10.), None);
        // Right after a jump to a chapter the video is not always past its start.
        let real = [(0., "One".to_owned()), (300.3003, "Two".to_owned())];
        assert_eq!(super::chapter_name(&real, 300.3 + 0.05).unwrap(), "Two");
    }

    #[test]
    fn tracks_have_short_names() {
        let name = |stream: Value| track_name(&serde_json::from_value::<MediaStream>(stream).unwrap());
        let title = "English - Dolby Digital - 5.1 - Default";
        let audio = json!({"Type": "Audio", "DisplayTitle": title, "ChannelLayout": "5.1"});
        assert_eq!(name(audio), "English 5.1");
        let side = json!({"Type": "Audio", "DisplayTitle": "French - DTS", "ChannelLayout": "5.1(side)"});
        assert_eq!(name(side), "French 5.1");
        let plain = json!({"Type": "Audio", "Codec": "aac", "ChannelLayout": "stereo"});
        assert_eq!(name(plain), "aac stereo");
        let text = json!({"Type": "Subtitle", "DisplayTitle": "German - SUBRIP"});
        assert_eq!(name(text), "German");
    }

    #[test]
    fn an_audio_track_says_its_format_at_the_end() {
        let track = |index: i32, title: &str, layout: Option<&str>| MediaStream {
            index,
            kind: "Audio".into(),
            display_title: Some(title.into()),
            channel_layout: layout.map(str::to_owned),
            ..Default::default()
        };
        let lines = |tracks: &[MediaStream]| {
            let lines = super::audio_lines(tracks).into_iter();
            lines
                .map(|(_, name, format)| format!("{name} | {format}"))
                .collect::<Vec<_>>()
        };
        let film = [
            track(1, "English - Dolby Digital Plus - 5.1 - Default", Some("5.1(side)")),
            track(2, "French - AAC - Stereo", Some("stereo")),
            track(3, "Commentary - English - AAC - Mono", Some("mono")),
        ];
        assert_eq!(
            lines(&film),
            [
                "English 5.1 | Dolby Digital Plus",
                "French, stereo | AAC",
                "Commentary, English, mono | AAC"
            ]
        );
        // Only the end tells these apart, and here nobody knows the channels.
        let titles = ["English - AAC - Stereo", "English - AAC - Stereo - Default"];
        let same = titles.map(|title| track(1, title, Some("stereo")));
        assert_eq!(lines(&same), titles.map(|title| format!("{title} | ")));
        assert_eq!(lines(&[track(1, "Radio", None)]), ["Radio | "]);
    }

    #[test]
    fn lists_say_what_kind_a_subtitle_is() {
        let subtitle = |index: i32, title: &str, codec: &str, is_text: bool| json!({"Type": "Subtitle", "Index": index, "DisplayTitle": title, "Codec": codec, "IsTextSubtitleStream": is_text});
        let streams = json!([
            {"Type": "Audio", "Index": 1, "DisplayTitle": "English - AAC - Stereo", "Codec": "aac"},
            subtitle(2, "English - Default - SUBRIP", "subrip", true),
            subtitle(3, "Japanese - PGSSUB", "pgssub", false),
            subtitle(4, "French - SUBRIP", "subrip", true),
            subtitle(5, "French - ASS", "ass", true),
            subtitle(6, "SUBRIP", "subrip", true),
        ]);
        let streams: Vec<MediaStream> = serde_json::from_value(streams).unwrap();
        let lines = track_lines(&streams, "Subtitle");
        let lines: Vec<_> = lines.iter().map(|(_, name, value)| (name.as_str(), *value)).collect();
        let expected = [
            ("Auto", ""),
            ("Off", ""),
            ("English, Default", "Text"),
            ("Japanese", "Picture"),
            // Without the codec nobody could tell these two apart.
            ("French - SUBRIP", "Text"),
            ("French - ASS", "Text"),
            ("SUBRIP", "Text"),
        ];
        assert_eq!(lines, expected);
        assert_eq!(track_lines(&streams, "Audio")[1].1, "English - AAC - Stereo");
    }

    #[test]
    fn an_episode_has_its_number_in_front() {
        let title = |item: Value| super::episode_title(&serde_json::from_value(item).unwrap());
        let episode = json!({"Name": "The Ferry", "Type": "Episode", "ParentIndexNumber": 3, "IndexNumber": 1});
        assert_eq!(title(episode), "S3 E1, The Ferry");
        assert_eq!(title(json!({"Name": "The Ferry", "Type": "Episode"})), "The Ferry");
    }

    #[test]
    fn a_held_key_moves_as_fast_on_every_system() {
        let start = Instant::now();
        let after = |ms: u64| start + super::Duration::from_millis(ms);
        // How far a key goes that comes again after `wait` and then `every` so many milliseconds.
        let way = |wait: usize, every: usize, held_for: u64, total: f64| {
            let mut held = super::Held::new("right", start, super::LET_GO);
            for ms in (wait as u64..=held_for).step_by(every) {
                assert!(held.comes_again("right", after(ms)));
            }
            held.way(after(held_for), total)
        };
        let film = 7200.;
        for (held_for, expected) in [(200, 0.), (1000, 54.), (2000, 195.), (5000, 1755.)] {
            // The last one is an arrow of a gamepad on the desktop.
            for (wait, every) in [(250, 30), (500, 30), (400, 50), (500, 100), (660, 100), (400, 120)] {
                let way = way(wait, every, held_for, film);
                assert!(
                    (way - expected).abs() < 1.,
                    "{way} after {held_for} ms, every {every} ms"
                );
            }
        }
        // Nobody has to hold a key for longer than this to get to the end.
        let seconds = |total: f64| (0..).find(|n| way(500, 50, n * 100, total) >= total).unwrap() / 10;
        assert_eq!([180., 1800., 7200., 14400.].map(seconds), [10, 11, 12, 13]);
        // The pace has a limit, and grows without a jump.
        for total in [20., 180., 1800., 14400.] {
            let steps: Vec<_> = (0..150).map(|n| way(500, 50, n * 100, total)).collect();
            let steps: Vec<_> = steps.windows(2).map(|pair| pair[1] - pair[0]).collect();
            assert!(steps.iter().all(|step| *step <= total / 100. + 1e-6), "{total}");
            assert!(steps[4..].is_sorted_by(|a, b| *a <= b + 1e-6), "{total}");
        }
    }

    #[test]
    fn a_program_is_shown_until_it_ends() {
        let channel = |end: Value| {
            serde_json::from_value(
                json!({"Name": "One", "Type": "TvChannel", "CurrentProgram": {"Name": "Evening News", "EndDate": end}}),
            )
            .unwrap()
        };
        let at = |time: &str| time.parse().unwrap();
        let news = channel(json!("2030-01-01T18:30:00.0000000Z"));
        let name = |time: &str| super::program_name(&news, at(time));
        assert_eq!(name("2030-01-01T18:29:59Z").unwrap(), "Evening News");
        assert_eq!(name("2030-01-01T18:30:00Z"), None);
        let endless = channel(Value::Null);
        assert!(super::program_name(&endless, at("2030-01-01T18:30:00Z")).is_some());
    }

    #[test]
    fn a_button_says_which_subtitle_is_on() {
        let subtitle = |index: i32, title: &str| json!({"Type": "Subtitle", "Index": index, "DisplayTitle": title, "Codec": "subrip", "IsTextSubtitleStream": true});
        let streams = json!([
            {"Type": "Audio", "Index": 1, "DisplayTitle": "English - AAC - Stereo", "ChannelLayout": "stereo"},
            subtitle(2, "English - SUBRIP"),
            subtitle(3, "English - Forced - SUBRIP"),
            subtitle(4, "English - Hearing Impaired - SUBRIP"),
        ]);
        let streams: Vec<MediaStream> = serde_json::from_value(streams).unwrap();
        let name = |index: i32| super::chosen_track(&streams, "Subtitle", Some(index)).unwrap();
        let names = [NO_SUBTITLE, 2, 3, 4].map(name);
        assert_eq!(
            names,
            ["Off", "English", "English, Forced", "English, Hearing Impaired"]
        );
        assert_eq!(
            super::chosen_track(&streams, "Audio", Some(1)).unwrap(),
            "English stereo"
        );
        assert_eq!(super::chosen_track(&streams, "Audio", None), None);
    }

    #[test]
    fn a_press_does_not_end_the_video() {
        assert_eq!(super::moved(100., 30., 7200.), 130.);
        // In a short video it is as far as in a long one.
        assert_eq!(super::moved(10., 30., 60.), 40.);
        assert_eq!(super::moved(5., -10., 7200.), 0.);
        assert_eq!(super::moved(7190., 30., 7200.), 7195.);
        // A press to the right never goes back.
        assert_eq!(super::moved(7198., 30., 7200.), 7198.);
    }

    #[test]
    fn subtitles_stand_above_the_bar() {
        assert_eq!(super::subtitle_places(100, [0.; 2]), [100, 0]);
        assert_eq!(super::subtitle_places(100, [0.065, 0.145]), [89, 3]);
        // They are higher already, or have to stay below the upper bar.
        assert_eq!(super::subtitle_places(80, [0.065, 0.145]), [80, 3]);
        assert_eq!(super::subtitle_places(0, [0.095, 0.095]), [6, 6]);
        // The controls lie next to a low picture.
        assert_eq!(super::subtitle_places(95, [-0.1, -0.05]), [95, 0]);
    }

    #[test]
    fn the_chapter_buttons_go_to_the_next_start() {
        let chapters = [0., 60., 120.].map(|start| (start, String::new()));
        let next = |position: f64, total: f64| super::chapter_near(&chapters, position, Some(total), true);
        assert_eq!(
            [0., 59., 60.].map(|position| next(position, 200.)),
            [Some(60.), Some(60.), Some(120.)]
        );
        // The video stands a little before the start.
        assert_eq!(next(59.95, 200.), Some(120.));
        assert_eq!((next(130., 200.), next(60., 100.)), (None, None));
        // Just after a start it goes to the one before, later to the start itself.
        let previous = |position: f64| super::chapter_near(&chapters, position, None, false);
        assert_eq!([1., 61., 70., 130.].map(previous), [0., 0., 60., 120.].map(Some));
    }
}
