#[macro_use]
mod ffi;
#[cfg(target_os = "linux")]
mod gpu;
mod render;
#[cfg(target_os = "linux")]
pub use gpu::{DmaBuf, Frame, GpuVideo};
pub use render::SoftwareVideo;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{fmt, ptr, thread};

use arc_swap::ArcSwap;
use base64::{Engine, engine::general_purpose::STANDARD};
use flume::{Receiver, Sender};
use jfc_text::t;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::skip::{Segment, SkipAction, Skipper};
use crate::store::{Playback, write_atomic};
use ffi::{Api, Handle, text};

const POSITION_INTERVAL: Duration = Duration::from_millis(250);
const MAX_WAITING_POSITIONS: usize = 32;
const VIDEO_CHECK: u64 = 1 << 31;
/// The first subtitle. The second one has the number after it.
const SUBTITLE_PICTURES: u64 = 1 << 30;

const OBSERVED: &[(&str, i32)] = &[
    ("time-pos", ffi::FORMAT_DOUBLE),
    ("duration", ffi::FORMAT_DOUBLE),
    ("pause", ffi::FORMAT_FLAG),
    ("paused-for-cache", ffi::FORMAT_FLAG),
    ("cache-buffering-state", ffi::FORMAT_INT64),
    ("demuxer-cache-time", ffi::FORMAT_DOUBLE),
    ("seeking", ffi::FORMAT_FLAG),
    ("eof-reached", ffi::FORMAT_FLAG),
    ("volume", ffi::FORMAT_DOUBLE),
    ("mute", ffi::FORMAT_FLAG),
    ("speed", ffi::FORMAT_DOUBLE),
    ("audio-delay", ffi::FORMAT_DOUBLE),
    ("sub-delay", ffi::FORMAT_DOUBLE),
    ("track-list", ffi::FORMAT_NODE),
    ("chapter-list", ffi::FORMAT_NODE),
    ("chapter", ffi::FORMAT_INT64),
    ("dwidth", ffi::FORMAT_INT64),
    ("dheight", ffi::FORMAT_INT64),
    ("keepaspect", ffi::FORMAT_FLAG),
    ("panscan", ffi::FORMAT_DOUBLE),
    ("video-zoom", ffi::FORMAT_DOUBLE),
    ("video-pan-x", ffi::FORMAT_DOUBLE),
    ("video-pan-y", ffi::FORMAT_DOUBLE),
    ("video-align-x", ffi::FORMAT_DOUBLE),
    ("video-align-y", ffi::FORMAT_DOUBLE),
    ("video-rotate", ffi::FORMAT_INT64),
    ("video-scale-x", ffi::FORMAT_DOUBLE),
    ("video-scale-y", ffi::FORMAT_DOUBLE),
    ("video-margin-ratio-left", ffi::FORMAT_DOUBLE),
    ("video-margin-ratio-right", ffi::FORMAT_DOUBLE),
    ("video-margin-ratio-top", ffi::FORMAT_DOUBLE),
    ("video-margin-ratio-bottom", ffi::FORMAT_DOUBLE),
    ("video-unscaled", ffi::FORMAT_STRING),
    ("stretch-image-subs-to-screen", ffi::FORMAT_FLAG),
    ("container-fps", ffi::FORMAT_DOUBLE),
    ("video-bitrate", ffi::FORMAT_DOUBLE),
    ("audio-bitrate", ffi::FORMAT_DOUBLE),
    ("video-params", ffi::FORMAT_NODE),
    ("audio-params", ffi::FORMAT_NODE),
    ("hwdec-current", ffi::FORMAT_STRING),
    ("current-vo", ffi::FORMAT_STRING),
    ("frame-drop-count", ffi::FORMAT_INT64),
    ("decoder-frame-drop-count", ffi::FORMAT_INT64),
    #[cfg(target_os = "android")]
    ("sub-text/ass", ffi::FORMAT_STRING),
    #[cfg(target_os = "android")]
    ("secondary-sub-text/ass", ffi::FORMAT_STRING),
    #[cfg(target_os = "android")]
    ("sub-start", ffi::FORMAT_DOUBLE),
    #[cfg(target_os = "android")]
    ("secondary-sub-start", ffi::FORMAT_DOUBLE),
];

/// These move the video away from the middle or change its size, unless they have this value.
const SHIFTS: [(&str, f64); 13] = [
    ("video-zoom", 0.),
    ("video-pan-x", 0.),
    ("video-pan-y", 0.),
    ("video-align-x", 0.),
    ("video-align-y", 0.),
    ("video-rotate", 0.),
    ("video-scale-x", 1.),
    ("video-scale-y", 1.),
    ("video-margin-ratio-left", 0.),
    ("video-margin-ratio-right", 0.),
    ("video-margin-ratio-top", 0.),
    ("video-margin-ratio-bottom", 0.),
    ("video-unscaled", 0.),
];

pub const PLUGIN_WRITABLE: &[&str] = &[
    "ab-loop-a",
    "ab-loop-b",
    "aid",
    "audio-delay",
    "audio-pitch-correction",
    "brightness",
    "chapter",
    "contrast",
    "cscale",
    "deband",
    "deband-grain",
    "deband-iterations",
    "deband-range",
    "deband-threshold",
    "dscale",
    "gamma",
    "hdr-compute-peak",
    "hue",
    "interpolation",
    "keepaspect",
    "loop-file",
    "mute",
    "panscan",
    "pause",
    "saturation",
    "scale",
    "secondary-sid",
    "secondary-sub-visibility",
    "sid",
    "speed",
    "sub-delay",
    "sub-pos",
    "sub-scale",
    "sub-visibility",
    "target-peak",
    "tone-mapping",
    "tscale",
    "video-align-x",
    "video-align-y",
    "video-aspect-override",
    "video-pan-x",
    "video-pan-y",
    "video-rotate",
    "video-sync",
    "video-zoom",
    "volume",
];

pub const PLUGIN_READABLE: &[&str] = &[
    "audio-bitrate",
    "audio-codec-name",
    "audio-params",
    "avsync",
    "cache-buffering-state",
    "chapter-list",
    "container-fps",
    "current-ao",
    "current-vo",
    "decoder-frame-drop-count",
    "demuxer-cache-duration",
    "demuxer-cache-time",
    "duration",
    "eof-reached",
    "estimated-vf-fps",
    "file-format",
    "frame-drop-count",
    "height",
    "hwdec-current",
    "paused-for-cache",
    "percent-pos",
    "seeking",
    "sub-text",
    "time-pos",
    "time-remaining",
    "video-bitrate",
    "video-codec",
    "video-params",
    "width",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Missing,
    Unusable(String),
    Setup(String),
    NotAllowed(String),
    NoAnswer,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str(t!("Install libmpv or set JELLYFIN_CLIENT_MPV to the library file.")),
            Self::Unusable(reason) => f.write_str(&t!("The mpv library could not be used. %{reason}", reason = reason)),
            Self::Setup(reason) => f.write_str(&t!("The video player could not start: %{reason}.", reason = reason)),
            Self::NotAllowed(name) => write!(f, "Plugins cannot use the player property \"{name}\"."),
            Self::NoAnswer => f.write_str(t!("The player has no value for this property right now.")),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Debug)]
pub struct PlayerOptions {
    pub video_output: String,
    pub audio_output: String,
    pub hwdec: String,
    pub volume: f64,
    pub muted: bool,
    pub config_dir: Option<PathBuf>,
    pub extra: Vec<(String, String)>,
}

impl Default for PlayerOptions {
    fn default() -> Self {
        Self {
            video_output: "gpu-next,gpu".to_owned(),
            audio_output: String::new(),
            hwdec: "auto-safe".to_owned(),
            volume: 100.0,
            muted: false,
            config_dir: None,
            extra: Vec::new(),
        }
    }
}

impl PlayerOptions {
    pub fn from_settings(playback: &Playback, data_dir: &Path) -> Self {
        let mut extra = live_options(playback);
        let roots: String = rustls_native_certs::load_native_certs()
            .certs
            .iter()
            .map(|cert| {
                let encoded = STANDARD.encode(cert);
                format!("-----BEGIN CERTIFICATE-----\n{encoded}\n-----END CERTIFICATE-----\n")
            })
            .collect();
        let file = data_dir.join("certificates.pem");
        if !roots.is_empty() && write_atomic(&file, roots.as_bytes()).is_ok() {
            extra.push(("tls-ca-file".to_owned(), file.to_string_lossy().into_owned()));
        }
        Self {
            hwdec: playback.hwdec.clone(),
            volume: playback.volume,
            muted: playback.muted,
            config_dir: playback.use_mpv_config.then(|| data_dir.join("mpv")),
            extra,
            ..Self::default()
        }
    }
}

/// Makes speech louder and loud scenes quieter.
const NIGHT_MODE: &str = "@night:lavfi=[acompressor=threshold=-30dB:ratio=4:attack=10:release=300:makeup=12dB,\
     alimiter=limit=0.9:level=disabled]";

/// The formats that go to the receiver as they are. It would play them without night mode. The FFmpeg of the app for
/// Android cannot pack them, and a film would stop at its first picture.
fn passthrough(playback: &Playback) -> String {
    if playback.audio_night_mode || cfg!(target_os = "android") {
        String::new()
    } else {
        playback.audio_passthrough.clone()
    }
}

fn live_options(playback: &Playback) -> Vec<(String, String)> {
    let style = &playback.subtitle_style;
    [
        ("sub-font", style.font.clone()),
        ("sub-font-size", style.size.to_string()),
        ("sub-color", style.color.clone()),
        ("sub-border-color", style.outline_color.clone()),
        ("sub-border-size", style.outline_size.to_string()),
        ("sub-back-color", style.background_color.clone()),
        (
            "sub-border-style",
            if style.background_color.starts_with("#00") {
                "outline-and-shadow"
            } else {
                "background-box"
            }
            .to_owned(),
        ),
        ("sub-bold", if style.bold { "yes" } else { "no" }.to_owned()),
        ("sub-pos", style.position.to_string()),
        (
            "sub-ass-override",
            if style.override_styled { "force" } else { "yes" }.to_owned(),
        ),
        ("audio-device", playback.audio_device.clone()),
        ("audio-channels", playback.audio_channels.clone()),
        (
            "audio-exclusive",
            if playback.audio_exclusive { "yes" } else { "no" }.to_owned(),
        ),
        ("audio-spdif", passthrough(playback)),
        ("deinterlace", playback.deinterlace.clone()),
        ("demuxer-max-bytes", format!("{}MiB", playback.cache_mib)),
    ]
    .map(|(name, value)| (name.to_owned(), value))
    .to_vec()
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AudioDevice {
    pub name: String,
    pub description: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrackChoice {
    #[default]
    Auto,
    Off,
    Id(i64),
}

impl TrackChoice {
    fn value(self) -> String {
        match self {
            Self::Auto => "auto".to_owned(),
            Self::Off => "no".to_owned(),
            Self::Id(id) => id.to_string(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubtitleFile {
    pub url: String,
    pub title: String,
    pub language: String,
    pub selected: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Load {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub start: f64,
    pub gain: f64,
    pub paused: bool,
    pub audio: TrackChoice,
    pub subtitle: TrackChoice,
    pub subtitle_files: Vec<SubtitleFile>,
    pub segments: Vec<Segment>,
    /// Whether the video that mpv shows now has other colors, or can have them.
    pub has_other_colors: bool,
    /// The server converts it, see `starts_again`.
    pub is_converted: bool,
}

/// How long before its end a converted video can start again.
const LAST: f64 = 10.;

/// Whether a converted video has come to its end and starts again before it. The list of the server goes on to the end of
/// the longest track. If that is behind the last picture, the server has no piece for the rest and sends an earlier one.
/// `passed` is where the video was, without a seek since then.
fn starts_again(passed: f64, position: f64, duration: Option<f64>) -> bool {
    duration.is_some_and(|duration| passed > duration - LAST && position < passed - 1.)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all(deserialize = "kebab-case"))]
pub struct Track {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub lang: String,
    pub codec: String,
    pub selected: bool,
    pub default: bool,
    pub forced: bool,
    pub external: bool,
    pub external_filename: String,
    pub demux_channel_count: i64,
    pub demux_w: i64,
    pub demux_h: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerChapter {
    pub title: String,
    pub time: f64,
}

/// Where mpv puts the video and picture subtitles. The menu, a plugin or mpv.conf can change it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placement {
    pub keeps_shape: bool,
    pub panscan: f64,
    pub shifts: [bool; SHIFTS.len()],
    /// Whether picture subtitles take the whole output instead of the video.
    pub subtitles_on_bars: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub id: u64,
    pub loaded: bool,
    pub ended: bool,
    pub position: f64,
    pub duration: Option<f64>,
    pub paused: bool,
    pub buffering: bool,
    pub buffer_percent: i64,
    pub cached_until: Option<f64>,
    pub seeking: bool,
    pub volume: f64,
    pub muted: bool,
    pub rate: f64,
    pub audio_delay: f64,
    pub subtitle_delay: f64,
    pub tracks: Arc<Vec<Track>>,
    pub chapters: Arc<Vec<PlayerChapter>>,
    pub chapter: Option<i64>,
    pub width: i64,
    pub height: i64,
    pub placement: Placement,
    pub fps: Option<f64>,
    pub video_bitrate: Option<f64>,
    pub audio_bitrate: Option<f64>,
    pub pixel_format: Option<String>,
    pub transfer: Option<String>,
    /// Of an HDR video only.
    pub light: Option<Light>,
    pub audio_layout: Option<String>,
    pub sample_rate: Option<i64>,
    pub hwdec: Option<String>,
    pub video_output: Option<String>,
    pub dropped_frames: i64,
    pub decoder_dropped_frames: i64,
    /// The text subtitles of this moment with their ASS tags, on Android only.
    pub subtitle: String,
    pub second_subtitle: String,
    /// The picture subtitles of this moment, for the area from `set_subtitle_area`.
    pub subtitle_pictures: [Arc<Vec<SubtitlePicture>>; 2],
}

/// How bright an HDR video is, in nits. What the file does not say is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light {
    /// The darkest and the brightest point that the screen of the makers could show.
    pub min: f64,
    pub max: f64,
    /// The brightest point of the video, and its brightest picture on average.
    pub peak: f64,
    pub average: f64,
    /// x and y of red, green, blue and white on the screen of the makers.
    pub primaries: Option<[f64; 8]>,
}

impl Light {
    /// Reads mpv's `video-params`.
    fn read(params: &Value) -> Option<Self> {
        if !matches!(params["gamma"].as_str(), Some("pq" | "hlg")) {
            return None;
        }
        let number = |name: &str| params[name].as_f64().unwrap_or_default();
        let primaries = [
            "prim-red-x",
            "prim-red-y",
            "prim-green-x",
            "prim-green-y",
            "prim-blue-x",
            "prim-blue-y",
            "prim-white-x",
            "prim-white-y",
        ];
        let primaries = primaries.map(number);
        Some(Self {
            min: number("min-luma"),
            max: number("max-luma"),
            peak: number("max-cll"),
            average: number("max-fall"),
            primaries: Some(primaries).filter(|values| values.iter().all(|value| *value > 0.)),
        })
    }
}

/// A part of a picture subtitle. The place and the shown size are pixels of the subtitle area.
#[derive(Clone, Debug, PartialEq)]
pub struct SubtitlePicture {
    pub left: i32,
    pub top: i32,
    pub shown_width: i32,
    pub shown_height: i32,
    pub width: u32,
    pub height: u32,
    /// BGRA, already multiplied by the opacity.
    pub pixels: Vec<u8>,
}

/// Where the app draws picture subtitles, in pixels: the size of the window and the width of the black bars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubtitleArea {
    pub width: i32,
    pub height: i32,
    pub side_bars: i32,
    pub upper_bar: i32,
}

/// The size of the first subtitle next to the one in the settings. mpv has a single number for these two.
struct SubtitleScale {
    /// What the app needs for the place where the words are.
    own: f64,
    /// What a plugin has chosen.
    chosen: f64,
}

impl Default for SubtitleScale {
    fn default() -> Self {
        Self { own: 1., chosen: 1. }
    }
}

impl SubtitleScale {
    fn value(&self) -> Value {
        json!(self.own * self.chosen)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Loaded { id: u64 },
    Started { id: u64 },
    Position { id: u64, position: f64 },
    Paused(bool),
    Seeked { id: u64 },
    TracksChanged,
    VolumeChanged,
    Ended { id: u64 },
    Failed { id: u64, message: String },
    WindowFailed,
    SkipOffered(Segment),
    SkipWithdrawn,
    Skipped(Segment),
    Log(String),
    Closed,
}

struct Shared {
    state: ArcSwap<State>,
    skipper: Mutex<Skipper>,
    listeners: Mutex<Vec<Sender<Event>>>,
    chosen_tracks: Mutex<[TrackChoice; 2]>,
    subtitle_files: Mutex<Vec<SubtitleFile>>,
    subtitle_area: Mutex<Option<SubtitleArea>>,
    subtitle_scale: Mutex<SubtitleScale>,
    secrets: Mutex<Vec<String>>,
    answers: Mutex<HashMap<u64, Sender<Value>>>,
    requested: AtomicU64,
    ids: AtomicU64,
    in_window: AtomicBool,
    is_converted: AtomicBool,
    /// What mpv plays by itself after this file. The lock also covers `requested` and the id in `state`.
    next: Mutex<Option<(u64, Load)>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Load {
    fn command(&self, flags: &str) -> Value {
        let mut options = json!({
            "start": format!("{:.3}", self.start.max(0.0)),
            "aid": self.audio.value(),
            "sid": self.subtitle.value(),
        });
        // Older versions of mpv do not have it.
        if self.gain != 0.0 {
            options["volume-gain"] = json!(self.gain.to_string());
        }
        if self.url.contains(".m3u8") {
            // FFmpeg goes to the HLS segment after the wanted time. Converted video has segments of 3 seconds.
            options["hr-seek-demuxer-offset"] = json!("3");
        }
        json!({ "name": "loadfile", "url": self.url, "flags": flags, "options": options })
    }
}

impl Shared {
    fn new_id(&self) -> u64 {
        self.ids.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn begin(&self, load: &Load) {
        {
            let mut skipper = lock(&self.skipper);
            skipper.reset();
            skipper.set(load.segments.clone());
        }
        *lock(&self.chosen_tracks) = [load.audio, load.subtitle];
        self.is_converted.store(load.is_converted, Ordering::Relaxed);
        *lock(&self.subtitle_files) = load.subtitle_files.clone();
        *lock(&self.secrets) = load.headers.iter().map(|(_, value)| value.clone()).collect();
    }

    fn update(&self, change: impl Fn(&mut State)) {
        self.state.rcu(|state| {
            let mut state = State::clone(state);
            change(&mut state);
            state
        });
    }

    fn emit(&self, event: &Event) {
        let droppable = matches!(event, Event::Position { .. });
        lock(&self.listeners).retain(|listener| {
            if droppable && listener.len() >= MAX_WAITING_POSITIONS {
                return !listener.is_disconnected();
            }
            listener.send(event.clone()).is_ok()
        });
    }
}

#[derive(Clone, Copy)]
struct Core {
    api: &'static Api,
    handle: *mut Handle,
}

// The mpv client API may be called from any thread.
unsafe impl Send for Core {}
unsafe impl Sync for Core {}

impl Core {
    fn command(self, id: u64, arguments: &[&str]) {
        let arguments: Vec<_> = arguments.iter().map(|argument| text(argument)).collect();
        let mut pointers: Vec<_> = arguments.iter().map(|argument| argument.as_ptr()).collect();
        pointers.push(ptr::null());
        unsafe { (self.api.mpv_command_async)(self.handle, id, pointers.as_ptr()) };
    }

    fn command_node(self, id: u64, command: &Value) {
        let mut arena = ffi::Arena::default();
        let mut node = arena.node(command);
        unsafe { (self.api.mpv_command_node_async)(self.handle, id, &raw mut node) };
    }

    fn set(self, name: &str, value: &Value) {
        let mut arena = ffi::Arena::default();
        let mut node = arena.node(value);
        let name = text(name);
        let data = (&raw mut node).cast();
        unsafe { (self.api.mpv_set_property_async)(self.handle, 0, name.as_ptr(), ffi::FORMAT_NODE, data) };
    }

    /// The answer comes with the id `SUBTITLE_PICTURES` plus `track`.
    fn request_subtitle_pictures(self, track: usize, area: SubtitleArea) {
        let name = ["primary", "secondary"][track];
        let command = json!([
            "sub-image",
            name,
            area.width,
            area.height,
            area.side_bars,
            area.upper_bar
        ]);
        self.command_node(SUBTITLE_PICTURES + track as u64, &command);
    }

    /// mpv turns the video track off when the output or the decoder cannot show it.
    fn check_video(self) {
        let name = c"vid".as_ptr();
        unsafe { (self.api.mpv_get_property_async)(self.handle, VIDEO_CHECK, name, ffi::FORMAT_NODE) };
    }

    fn error(self, code: i32) -> String {
        unsafe { ffi::string((self.api.mpv_error_string)(code)) }
    }
}

struct Inner {
    core: Core,
    shared: Arc<Shared>,
    load: Mutex<()>,
    next_request: AtomicU64,
    finished: Receiver<()>,
    alive: Option<Sender<()>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.core.command(0, &["quit"]);
        self.alive.take();
    }
}

#[derive(Clone)]
pub struct Player {
    inner: Arc<Inner>,
}

impl Player {
    pub fn new(window: Option<isize>, options: PlayerOptions) -> Result<Self, Error> {
        let api = ffi::api()?;
        let handle = unsafe { (api.mpv_create)() };
        if handle.is_null() {
            return Err(Error::Setup(t!("mpv could not be created").to_owned()));
        }
        let core = Core { api, handle };
        let use_config = if options.config_dir.is_some() { "yes" } else { "no" };
        let mut settings = vec![
            ("config", use_config.to_owned()),
            ("load-scripts", use_config.to_owned()),
            ("hwdec", options.hwdec),
            ("volume", options.volume.to_string()),
            ("mute", if options.muted { "yes" } else { "no" }.to_owned()),
        ];
        for (name, value) in [
            ("terminal", "no"),
            ("idle", "yes"),
            ("keep-open", "yes"),
            ("force-window", "no"),
            ("osc", "no"),
            ("osd-level", "0"),
            ("ytdl", "no"),
            ("input-default-bindings", "no"),
            ("input-builtin-bindings", "no"),
            ("input-vo-keyboard", "no"),
            ("input-cursor", "no"),
            ("input-media-keys", "no"),
            ("audio-client-name", "Kasafin"),
            ("audio-display", "no"),
            ("hr-seek", "yes"),
            ("tls-verify", "yes"),
            ("user-agent", "kasafin"),
            ("resume-playback", "no"),
            ("save-position-on-quit", "no"),
            ("sub-auto", "no"),
            ("audio-file-auto", "no"),
            ("prefetch-playlist", "yes"),
        ] {
            settings.push((name, value.to_owned()));
        }
        if let Some(dir) = &options.config_dir {
            settings.push(("config-dir", dir.to_string_lossy().into_owned()));
        }
        match window {
            Some(window) => {
                settings.extend([("wid", window.to_string()), ("vo", options.video_output)]);
            }
            None => settings.push(("vo", "null".to_owned())),
        }
        if !options.audio_output.is_empty() {
            settings.push(("ao", options.audio_output));
        }
        for (name, value) in settings
            .iter()
            .map(|(n, v)| (*n, v))
            .chain(options.extra.iter().map(|(n, v)| (n.as_str(), v)))
        {
            unsafe { (api.mpv_set_option_string)(handle, text(name).as_ptr(), text(value).as_ptr()) };
        }
        let code = unsafe { (api.mpv_initialize)(handle) };
        if code < 0 {
            let reason = core.error(code);
            unsafe { (api.mpv_terminate_destroy)(handle) };
            return Err(Error::Setup(reason));
        }
        unsafe { (api.mpv_request_log_messages)(handle, text("error").as_ptr()) };
        for (id, (name, format)) in OBSERVED.iter().enumerate() {
            unsafe { (api.mpv_observe_property)(handle, id as u64, text(name).as_ptr(), *format) };
        }

        let state = State {
            volume: options.volume,
            muted: options.muted,
            rate: 1.0,
            ..Default::default()
        };
        let shared = Arc::new(Shared {
            state: ArcSwap::from_pointee(state),
            skipper: Mutex::default(),
            listeners: Mutex::default(),
            chosen_tracks: Mutex::default(),
            subtitle_files: Mutex::default(),
            subtitle_area: Mutex::default(),
            subtitle_scale: Mutex::default(),
            secrets: Mutex::default(),
            answers: Mutex::default(),
            requested: AtomicU64::new(0),
            ids: AtomicU64::new(0),
            in_window: AtomicBool::new(false),
            is_converted: AtomicBool::new(false),
            next: Mutex::default(),
        });
        let (alive, released) = flume::bounded::<()>(0);
        let (done, finished) = flume::bounded::<()>(1);
        let events = EventLoop {
            core,
            shared: shared.clone(),
            replied: 0,
            active: false,
            started: false,
            seeked: false,
            ended: false,
            last_position: None,
            passed: 0.,
        };
        thread::spawn(move || {
            let core = events.core;
            events.run();
            let _ = released.recv();
            unsafe { (core.api.mpv_terminate_destroy)(core.handle) };
            let _ = done.send(());
        });
        let inner = Inner {
            core,
            shared,
            load: Mutex::new(()),
            next_request: AtomicU64::new(1 << 32),
            finished,
            alive: Some(alive),
        };
        Ok(Self { inner: Arc::new(inner) })
    }

    /// Shows the video in this window with this video output, or takes it out of the last one.
    /// mpv no longer uses the last window when this returns. `Event::WindowFailed` follows if mpv
    /// cannot show the video in the new one.
    pub fn set_window(&self, window: Option<(isize, &str)>) {
        let (Core { api, handle }, shared) = (self.inner.core, &self.inner.shared);
        let set = |name: &str, value: &str| unsafe {
            (api.mpv_set_option_string)(handle, text(name).as_ptr(), text(value).as_ptr());
        };
        shared.in_window.store(false, Ordering::SeqCst);
        // Without a window nothing has to be decoded. A film without sound would be over then.
        let state = self.state();
        if state.tracks.iter().any(|t| t.kind == "audio" && t.selected) {
            set("vid", "no");
        }
        set("vo", "null");
        if let Some((window, output)) = window {
            set("wid", &window.to_string());
            set("vo", output);
            set("vid", "auto");
            shared.in_window.store(true, Ordering::SeqCst);
            self.inner.core.check_video();
        }
    }

    /// Android has changed the size of the window that mpv draws into. mpv does not see it.
    pub fn set_window_size(&self, width: i32, height: i32) {
        let size = json!(format!("{width}x{height}"));
        self.inner.core.set("android-surface-size", &size);
    }

    pub fn events(&self) -> Receiver<Event> {
        let (sender, receiver) = flume::unbounded();
        lock(&self.inner.shared.listeners).push(sender);
        receiver
    }

    pub fn state(&self) -> Arc<State> {
        self.inner.shared.state.load_full()
    }

    pub fn load(&self, load: Load) -> u64 {
        #[cfg(target_os = "linux")]
        if load.has_other_colors {
            self.end_output();
        }
        let (core, shared) = (self.inner.core, &self.inner.shared);
        let _guard = lock(&self.inner.load);
        let mut next = lock(&shared.next);
        *next = None;
        let id = shared.new_id();
        shared.requested.store(id, Ordering::SeqCst);
        shared.begin(&load);
        shared.update(|state| {
            *state = State {
                id,
                position: load.start.max(0.0),
                paused: load.paused,
                buffering: true,
                volume: state.volume,
                muted: state.muted,
                rate: state.rate,
                width: state.width,
                height: state.height,
                placement: state.placement,
                video_output: state.video_output.clone(),
                ..Default::default()
            };
        });
        drop(next);
        let headers: Vec<_> = load
            .headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}"))
            .collect();
        core.set("http-header-fields", &json!(headers));
        core.set("pause", &json!(load.paused));
        core.command_node(id, &load.command("replace"));
        id
    }

    /// Before 0.38, mpv shows a video in the colors of the one before if both have the same size. A new output has its own.
    /// `loadfile` takes the place of a `stop` that mpv has not come to yet, so this waits until the output is gone.
    #[cfg(target_os = "linux")]
    fn end_output(&self) {
        let core = self.inner.core;
        if unsafe { (core.api.mpv_client_api_version)() } >= (2 << 16 | 3) {
            return;
        }
        core.command(0, &["stop"]);
        let end = Instant::now() + Duration::from_secs(1);
        while self.get("current-vo").is_ok() && Instant::now() < end {
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// mpv plays this after the file of now, without a gap between two songs. The next `load` or `stop` forgets it.
    pub fn load_next(&self, load: Load) -> u64 {
        let shared = &self.inner.shared;
        let mut next = lock(&shared.next);
        let id = shared.new_id();
        if next.is_some() {
            self.inner.core.command(0, &["playlist-clear"]);
        }
        self.inner.core.command_node(0, &load.command("append"));
        *next = Some((id, load));
        id
    }

    pub fn forget_next(&self) {
        if lock(&self.inner.shared.next).take().is_some() {
            self.inner.core.command(0, &["playlist-clear"]);
        }
    }

    pub fn stop(&self) {
        let shared = &self.inner.shared;
        let _guard = lock(&self.inner.load);
        let mut next = lock(&shared.next);
        *next = None;
        let id = shared.new_id();
        shared.requested.store(id, Ordering::SeqCst);
        lock(&shared.skipper).reset();
        shared.update(|state| {
            let (paused, volume, muted, rate) = (state.paused, state.volume, state.muted, state.rate);
            let placement = state.placement;
            *state = State {
                id,
                placement,
                paused,
                volume,
                muted,
                rate,
                ..Default::default()
            };
        });
        self.inner.core.command(id, &["stop"]);
    }

    pub fn set_paused(&self, paused: bool) {
        self.inner.core.set("pause", &json!(paused));
    }

    pub fn set_hwdec(&self, mode: &str) {
        self.inner.core.set("hwdec", &json!(mode));
    }

    pub fn set_deinterlace(&self, mode: &str) {
        self.inner.core.set("deinterlace", &json!(mode));
    }

    pub fn seek(&self, seconds: f64) {
        self.inner
            .core
            .command(0, &["seek", &format!("{:.3}", seconds.max(0.0)), "absolute+exact"]);
    }

    pub fn seek_by(&self, seconds: f64) {
        self.inner
            .core
            .command(0, &["seek", &format!("{seconds:.3}"), "relative+exact"]);
    }

    pub fn frame_step(&self, forward: bool) {
        self.inner
            .core
            .command(0, &[if forward { "frame-step" } else { "frame-back-step" }]);
    }

    pub fn set_volume(&self, volume: f64) {
        self.inner.core.set("volume", &json!(volume.clamp(0.0, 130.0)));
    }

    pub fn set_muted(&self, muted: bool) {
        self.inner.core.set("mute", &json!(muted));
    }

    pub fn set_rate(&self, rate: f64) {
        self.inner.core.set("speed", &json!(rate.clamp(0.1, 8.0)));
    }

    pub fn set_audio_delay(&self, seconds: f64) {
        self.inner.core.set("audio-delay", &json!(seconds));
    }

    pub fn set_subtitle_delay(&self, seconds: f64) {
        self.inner.core.set("sub-delay", &json!(seconds));
    }

    pub fn set_subtitle_size(&self, size: f64) {
        self.inner.core.set("sub-font-size", &json!(size));
    }

    /// Where mpv puts the two subtitles: 100 is the bottom of the screen and 0 the top.
    pub fn set_subtitle_places(&self, first: i64, second: i64) {
        self.inner.core.set("sub-pos", &json!(first));
        self.inner.core.set("secondary-sub-pos", &json!(second));
    }

    /// Which of the two subtitles mpv draws, and how large each of them is next to the size in the settings.
    pub fn set_subtitles_drawn(&self, drawn: [bool; 2], sizes: [f64; 2]) {
        self.inner.core.set("sub-visibility", &json!(drawn[0]));
        self.inner.core.set("secondary-sub-visibility", &json!(drawn[1]));
        let mut scale = lock(&self.inner.shared.subtitle_scale);
        scale.own = sizes[0];
        self.inner.core.set("sub-scale", &scale.value());
        self.inner.core.set("secondary-sub-scale", &json!(sizes[1]));
    }

    /// How large a plugin wants the first subtitle.
    pub fn chosen_subtitle_scale(&self) -> f64 {
        lock(&self.inner.shared.subtitle_scale).chosen
    }

    pub fn set_fit(&self, stretch: bool, crop: bool) {
        self.inner.core.set("keepaspect", &json!(!stretch));
        self.inner.core.set("panscan", &json!(if crop { 1.0 } else { 0.0 }));
    }

    /// Whether picture subtitles take the whole output instead of the video.
    pub fn set_subtitles_on_bars(&self, wanted: bool) {
        self.inner.core.set("stretch-image-subs-to-screen", &json!(wanted));
    }

    pub fn select_audio(&self, track: TrackChoice) {
        self.inner.core.set("aid", &json!(track.value()));
    }

    pub fn select_subtitle(&self, track: TrackChoice) {
        self.inner.core.set("sid", &json!(track.value()));
    }

    pub fn select_second_subtitle(&self, track: TrackChoice) {
        self.inner.core.set("secondary-sid", &json!(track.value()));
    }

    pub fn add_subtitle(&self, file: &SubtitleFile) {
        let flag = if file.selected { "select" } else { "auto" };
        self.inner
            .core
            .command(0, &["sub-add", &file.url, flag, &file.title, &file.language]);
    }

    pub fn set_night_mode(&self, playback: &Playback) {
        let change = if playback.audio_night_mode {
            ["af", "add", NIGHT_MODE]
        } else {
            ["af", "remove", "@night"]
        };
        self.inner.core.set("audio-spdif", &json!(passthrough(playback)));
        self.inner.core.command(0, &change);
    }

    pub fn apply_settings(&self, playback: &Playback) {
        if playback.use_mpv_config {
            return;
        }
        for (name, value) in live_options(playback) {
            self.inner.core.set(&name, &json!(value));
        }
    }

    pub fn screenshot(&self, file: &Path, with_subtitles: bool) {
        let mode = if with_subtitles { "subtitles" } else { "video" };
        self.inner
            .core
            .command(0, &["screenshot-to-file", &file.to_string_lossy(), mode]);
    }

    pub fn set_segments(&self, segments: Vec<Segment>) {
        lock(&self.inner.shared.skipper).set(segments);
    }

    pub fn accept_skip(&self) -> bool {
        let Some(segment) = lock(&self.inner.shared.skipper).accept() else {
            return false;
        };
        let end = self
            .state()
            .duration
            .map_or(segment.end, |duration| segment.end.min(duration));
        self.seek(end);
        self.inner.shared.emit(&Event::Skipped(segment));
        true
    }

    /// Asks for picture subtitles in `State::subtitle_pictures`, for a video output that does not draw them.
    /// mpv needs the command `sub-image` for that, see `android/libmpv`.
    pub fn set_subtitle_area(&self, area: Option<SubtitleArea>) {
        let shared = &self.inner.shared;
        if std::mem::replace(&mut *lock(&shared.subtitle_area), area) == area {
            return;
        }
        match area {
            Some(area) => [0, 1].map(|track| self.inner.core.request_subtitle_pictures(track, area)),
            None => [0, 1].map(|track| shared.update(|state| state.subtitle_pictures[track] = Default::default())),
        };
    }

    pub fn plugin_set(&self, name: &str, value: &Value) -> Result<(), Error> {
        let scalar = matches!(value, Value::Bool(_) | Value::Number(_) | Value::String(_));
        if !scalar || !PLUGIN_WRITABLE.contains(&name) {
            return Err(Error::NotAllowed(name.to_owned()));
        }
        let number = value.as_f64().or_else(|| value.as_str()?.parse().ok());
        if let Some(number) = number.filter(|_| name == "sub-scale") {
            let mut scale = lock(&self.inner.shared.subtitle_scale);
            scale.chosen = number;
            self.inner.core.set(name, &scale.value());
            return Ok(());
        }
        self.inner.core.set(name, value);
        Ok(())
    }

    pub fn plugin_get(&self, name: &str) -> Result<Value, Error> {
        if !PLUGIN_WRITABLE.contains(&name) && !PLUGIN_READABLE.contains(&name) {
            return Err(Error::NotAllowed(name.to_owned()));
        }
        self.get(name)
    }

    pub fn audio_devices(&self) -> Result<Vec<AudioDevice>, Error> {
        let devices = self.get("audio-device-list")?;
        Ok(serde_json::from_value(devices).unwrap_or_default())
    }

    fn get(&self, name: &str) -> Result<Value, Error> {
        let (core, answers) = (self.inner.core, &self.inner.shared.answers);
        let id = self.inner.next_request.fetch_add(1, Ordering::Relaxed);
        let (sender, answer) = flume::bounded(1);
        lock(answers).insert(id, sender);
        unsafe { (core.api.mpv_get_property_async)(core.handle, id, text(name).as_ptr(), ffi::FORMAT_NODE) };
        let value = answer.recv_timeout(Duration::from_secs(2)).map_err(|_| Error::NoAnswer);
        lock(answers).remove(&id);
        value
    }

    pub fn shutdown(self, timeout: Duration) -> bool {
        let finished = self.inner.finished.clone();
        drop(self);
        finished.recv_timeout(timeout).is_ok()
    }
}

struct EventLoop {
    core: Core,
    shared: Arc<Shared>,
    replied: u64,
    active: bool,
    started: bool,
    seeked: bool,
    ended: bool,
    last_position: Option<Instant>,
    /// The furthest position since the last seek.
    passed: f64,
}

impl EventLoop {
    fn run(mut self) {
        loop {
            let event = unsafe { &*(self.core.api.mpv_wait_event)(self.core.handle, -1.0) };
            let id = self.shared.requested.load(Ordering::SeqCst);
            match event.event_id {
                ffi::EVENT_SHUTDOWN => {
                    self.shared.emit(&Event::Closed);
                    lock(&self.shared.listeners).clear();
                    return;
                }
                ffi::EVENT_LOG_MESSAGE => {
                    let message = unsafe { &*event.data.cast::<ffi::EventLogMessage>() };
                    let (prefix, line) = unsafe { (ffi::string(message.prefix), ffi::string(message.text)) };
                    let line = lock(&self.shared.secrets)
                        .iter()
                        .fold(line, |line, secret| line.replace(secret, "..."));
                    self.shared.emit(&Event::Log(format!("{prefix}: {}", line.trim())));
                }
                ffi::EVENT_GET_PROPERTY_REPLY if event.reply_userdata == VIDEO_CHECK => {
                    if event.error >= 0 && self.shared.in_window.load(Ordering::SeqCst) {
                        let property = unsafe { &*event.data.cast::<ffi::EventProperty>() };
                        if unsafe { ffi::read(property.format, property.data) } == Value::Bool(false) {
                            self.shared.emit(&Event::WindowFailed);
                        }
                    }
                }
                ffi::EVENT_GET_PROPERTY_REPLY => {
                    let answer = lock(&self.shared.answers).remove(&event.reply_userdata);
                    if let Some(answer) = answer.filter(|_| event.error >= 0) {
                        let property = unsafe { &*event.data.cast::<ffi::EventProperty>() };
                        let _ = answer.try_send(unsafe { ffi::read(property.format, property.data) });
                    }
                }
                ffi::EVENT_COMMAND_REPLY
                    if (SUBTITLE_PICTURES..SUBTITLE_PICTURES + 2).contains(&event.reply_userdata) =>
                {
                    let track = (event.reply_userdata - SUBTITLE_PICTURES) as usize;
                    let is_wanted = event.error >= 0 && lock(&self.shared.subtitle_area).is_some();
                    let pictures = if is_wanted && !event.data.is_null() {
                        unsafe { ffi::pictures(&*event.data.cast()) }
                    } else {
                        Vec::new()
                    };
                    let pictures = Arc::new(pictures);
                    self.shared
                        .update(|state| state.subtitle_pictures[track] = pictures.clone());
                }
                ffi::EVENT_COMMAND_REPLY if event.reply_userdata > 0 => {
                    self.replied = event.reply_userdata;
                    if event.error < 0 && self.replied == id {
                        self.fail(id, event.error);
                    }
                }
                ffi::EVENT_COMMAND_REPLY | ffi::EVENT_SET_PROPERTY_REPLY if event.error < 0 => {
                    let message = self.core.error(event.error);
                    self.shared
                        .emit(&Event::Log(format!("A player command failed: {message}")));
                }
                ffi::EVENT_START_FILE => {
                    self.active = self.replied == id;
                    (self.started, self.seeked, self.ended, self.last_position) = (false, false, false, None);
                    self.passed = 0.;
                }
                ffi::EVENT_FILE_LOADED if self.active => {
                    self.shared.update(|state| state.loaded = true);
                    // mpv ignores aid and sid from loadfile when the file before had other tracks.
                    for (name, track) in ["aid", "sid"].into_iter().zip(*lock(&self.shared.chosen_tracks)) {
                        if let TrackChoice::Id(id) = track {
                            self.core.set(name, &json!(id));
                        }
                    }
                    for file in std::mem::take(&mut *lock(&self.shared.subtitle_files)) {
                        let flag = if file.selected { "select" } else { "auto" };
                        self.core
                            .command(0, &["sub-add", &file.url, flag, &file.title, &file.language]);
                    }
                    self.shared.emit(&Event::Loaded { id });
                }
                ffi::EVENT_END_FILE => {
                    let end = unsafe { &*event.data.cast::<ffi::EventEndFile>() };
                    if std::mem::take(&mut self.active) && self.replied == id {
                        match end.reason {
                            ffi::END_FILE_ERROR if self.window_failed(end.error) => {
                                self.shared.emit(&Event::WindowFailed);
                            }
                            ffi::END_FILE_ERROR => self.fail(id, end.error),
                            ffi::END_FILE_EOF => {
                                self.end(id);
                                self.go_on();
                            }
                            _ => {}
                        }
                    }
                }
                ffi::EVENT_SEEK if self.active => {
                    self.seeked = true;
                    self.passed = 0.;
                    lock(&self.shared.skipper).seeked();
                }
                ffi::EVENT_PLAYBACK_RESTART if self.active => {
                    if !std::mem::replace(&mut self.started, true) {
                        self.shared.update(|state| state.buffering = false);
                        self.shared.emit(&Event::Started { id });
                    } else if self.seeked {
                        self.shared.emit(&Event::Seeked { id });
                    }
                    self.seeked = false;
                }
                ffi::EVENT_PROPERTY_CHANGE => {
                    let property = unsafe { &*event.data.cast::<ffi::EventProperty>() };
                    let value = unsafe { ffi::read(property.format, property.data) };
                    if let Some((name, _)) = OBSERVED.get(event.reply_userdata as usize) {
                        self.property(id, name, value);
                    }
                }
                _ => {}
            }
        }
    }

    /// The errors that a file ends with when its video cannot be shown and it plays no sound yet.
    fn window_failed(&self, code: i32) -> bool {
        self.shared.in_window.load(Ordering::SeqCst)
            && matches!(
                code,
                ffi::ERROR_VO_INIT_FAILED | ffi::ERROR_NOTHING_TO_PLAY | ffi::ERROR_GENERIC
            )
    }

    fn fail(&self, id: u64, code: i32) {
        let message = self.core.error(code);
        self.shared.update(|state| state.buffering = false);
        self.shared.emit(&Event::Failed { id, message });
    }

    fn end(&mut self, id: u64) {
        if !std::mem::replace(&mut self.ended, true) {
            self.shared.update(|state| state.ended = true);
            self.shared.emit(&Event::Ended { id });
        }
    }

    /// mpv goes on with the next file, so its events belong to that one now.
    fn go_on(&mut self) {
        let mut next = lock(&self.shared.next);
        if self.shared.requested.load(Ordering::SeqCst) == self.replied
            && let Some((id, load)) = next.take()
        {
            self.shared.requested.store(id, Ordering::SeqCst);
            self.shared.begin(&load);
            // The rest stays. mpv reports only what is different in the new file, and two songs can have the same length.
            self.shared.update(|state| {
                (state.id, state.position) = (id, load.start.max(0.0));
                (state.loaded, state.ended) = (false, false);
            });
            self.replied = id;
        }
    }

    fn property(&mut self, id: u64, name: &str, value: Value) {
        let shared = self.shared.clone();
        let flag = value.as_bool().unwrap_or_default();
        let number = value.as_f64();
        let integer = value.as_i64();
        match name {
            "volume" => {
                shared.update(|state| state.volume = number.unwrap_or(state.volume));
                shared.emit(&Event::VolumeChanged);
            }
            "mute" => {
                shared.update(|state| state.muted = flag);
                shared.emit(&Event::VolumeChanged);
            }
            "speed" => shared.update(|state| state.rate = number.unwrap_or(1.0)),
            "audio-delay" => shared.update(|state| state.audio_delay = number.unwrap_or_default()),
            "sub-delay" => shared.update(|state| state.subtitle_delay = number.unwrap_or_default()),
            "current-vo" => shared.update(|state| state.video_output = value.as_str().map(str::to_owned)),
            "dwidth" => shared.update(|state| state.width = integer.unwrap_or_default()),
            "dheight" => shared.update(|state| state.height = integer.unwrap_or_default()),
            "keepaspect" => shared.update(|state| state.placement.keeps_shape = flag),
            "panscan" => shared.update(|state| state.placement.panscan = number.unwrap_or_default()),
            "stretch-image-subs-to-screen" => {
                shared.update(|state| state.placement.subtitles_on_bars = value.as_bool());
            }
            _ if let Some(at) = SHIFTS.iter().position(|(shift, _)| *shift == name) => {
                let is_shifted = match value.as_str() {
                    Some(text) => text != "no",
                    None => number.is_some_and(|number| number != SHIFTS[at].1),
                };
                shared.update(|state| state.placement.shifts[at] = is_shifted);
            }
            "sub-start" | "secondary-sub-start" => {
                if let Some(area) = *lock(&shared.subtitle_area) {
                    let track = usize::from(name == "secondary-sub-start");
                    self.core.request_subtitle_pictures(track, area);
                }
            }
            _ if !self.active => {}
            "time-pos" => {
                let Some(position) = number else { return };
                let is_over = shared.is_converted.load(Ordering::Relaxed)
                    && !self.seeked
                    && starts_again(self.passed, position, shared.state.load().duration);
                if is_over {
                    self.core.set("pause", &json!(true));
                    return self.end(id);
                }
                self.passed = self.passed.max(position);
                shared.update(|state| state.position = position);
                let duration = shared.state.load().duration;
                let action = lock(&shared.skipper).advance(position, duration);
                match action {
                    Some(SkipAction::Seek { to, segment }) => {
                        self.core.command(0, &["seek", &format!("{to:.3}"), "absolute+exact"]);
                        shared.emit(&Event::Skipped(segment));
                    }
                    Some(SkipAction::Offer(segment)) => shared.emit(&Event::SkipOffered(segment)),
                    Some(SkipAction::Withdraw) => shared.emit(&Event::SkipWithdrawn),
                    None => {}
                }
                if self.last_position.is_none_or(|at| at.elapsed() >= POSITION_INTERVAL) {
                    self.last_position = Some(Instant::now());
                    shared.emit(&Event::Position { id, position });
                }
            }
            "duration" => shared.update(|state| state.duration = number),
            "pause" => {
                shared.update(|state| state.paused = flag);
                shared.emit(&Event::Paused(flag));
            }
            "paused-for-cache" => shared.update(|state| state.buffering = flag),
            "cache-buffering-state" => shared.update(|state| state.buffer_percent = integer.unwrap_or_default()),
            "demuxer-cache-time" => shared.update(|state| state.cached_until = number),
            "seeking" => shared.update(|state| state.seeking = flag),
            "eof-reached" if flag => self.end(id),
            "eof-reached" => {
                self.ended = false;
                shared.update(|state| state.ended = false);
            }
            "track-list" => {
                if shared.in_window.load(Ordering::SeqCst) {
                    self.core.check_video();
                }
                let tracks = Arc::new(serde_json::from_value::<Vec<Track>>(value).unwrap_or_default());
                shared.update(|state| state.tracks = tracks.clone());
                shared.emit(&Event::TracksChanged);
            }
            "chapter-list" => {
                let chapters = Arc::new(serde_json::from_value::<Vec<PlayerChapter>>(value).unwrap_or_default());
                shared.update(|state| state.chapters = chapters.clone());
            }
            "chapter" => shared.update(|state| state.chapter = integer),
            "container-fps" => shared.update(|state| state.fps = number),
            "video-bitrate" => shared.update(|state| state.video_bitrate = number.filter(|n| *n > 0.)),
            "audio-bitrate" => shared.update(|state| state.audio_bitrate = number.filter(|n| *n > 0.)),
            "video-params" => shared.update(|state| {
                state.pixel_format = value["pixelformat"].as_str().map(str::to_owned);
                state.transfer = value["gamma"].as_str().map(str::to_owned);
                state.light = Light::read(&value);
            }),
            "audio-params" => shared.update(|state| {
                state.audio_layout = value["hr-channels"]
                    .as_str()
                    .or_else(|| value["channels"].as_str())
                    .map(str::to_owned);
                state.sample_rate = value["samplerate"].as_i64();
            }),
            "hwdec-current" => {
                let hwdec = value
                    .as_str()
                    .filter(|name| !matches!(*name, "" | "no"))
                    .map(str::to_owned);
                shared.update(|state| state.hwdec = hwdec.clone());
            }
            "frame-drop-count" => shared.update(|state| state.dropped_frames = integer.unwrap_or_default()),
            "decoder-frame-drop-count" => {
                shared.update(|state| state.decoder_dropped_frames = integer.unwrap_or_default());
            }
            "sub-text/ass" => shared.update(|state| state.subtitle = value.as_str().unwrap_or_default().to_owned()),
            "secondary-sub-text/ass" => {
                shared.update(|state| state.second_subtitle = value.as_str().unwrap_or_default().to_owned());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
