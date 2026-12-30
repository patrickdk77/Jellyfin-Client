use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use flume::{RecvTimeoutError, Sender};
pub use jfc_secret::Secret;
use jfc_text::t;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};

use crate::quality::Quality;
use crate::skip::SkipMode;

const SAVE_DELAY: Duration = Duration::from_millis(500);
const SAVE_DEADLINE: Duration = Duration::from_secs(5);

// Every setting is in one of these three lists, by its name in `settings.json`. docs/architecture.md says which one.

/// Settings of the Jellyfin profile that Jellyfin or Jellyfin Web has a field for.
pub const JELLYFIN_SETTINGS: [(&str, &str); 12] = [
    ("audio_language", "AudioLanguagePreference"),
    ("subtitle_language", "SubtitleLanguagePreference"),
    ("subtitle_mode", "SubtitleMode"),
    ("play_default_audio", "PlayDefaultAudioTrack"),
    ("remember_audio", "RememberAudioSelections"),
    ("remember_subtitles", "RememberSubtitleSelections"),
    ("auto_play_next", "EnableNextEpisodeAutoPlay"),
    ("seek_backward", "skipBackLength"),
    ("seek_forward", "skipForwardLength"),
    ("favorite_channels_first", "livetv-favoritechannelsattop"),
    ("channel_order", "livetv-channelorder"),
    ("home_sections", "homesection0"), // to homesection9, one per slot
];
/// Settings of the Jellyfin profile that only this app has.
pub const APP_SETTINGS: [&str; 41] = [
    "subtitle_style",
    "normalization",
    "audio_night_mode",
    "remote_control",
    "next_episode_popup",
    "ask_after_episodes",
    "resume_preroll",
    "times_on_seek_bar",
    "player_controls",
    "end_time_on_top",
    "cinema_mode",
    "skip",
    "episode_list",
    "year_alignment",
    "hide_updated",
    "episode_artwork",
    "resume_quick_play",
    "header",
    "action_icons",
    "classic_details",
    "original_title",
    "date_format",
    "hidden_episode_info",
    "episode_format",
    "pinned_libraries",
    "library_views",
    "max_days_for_next_up",
    "rewatching_in_next_up",
    "guide_categories",
    "theme_colors",
    "backdrops",
    "theme_songs",
    "theme_videos",
    "theme_song_volume",
    "reader_theme",
    "reader_font_size",
    "screensaver",
    "screensaver_time",
    "backdrop_screensaver_interval",
    "screensaver_agerating_max",
    "screensaver_library",
];
/// Settings that stay on this computer.
pub const LOCAL_SETTINGS: [&str; 37] = [
    "device_id",
    "device_name",
    "language",
    "servers",
    "active_server",
    "themes",
    "plugins",
    "max_bitrate",
    "transcode",
    "hwdec",
    "video_output",
    "audio_device",
    "audio_channels",
    "audio_exclusive",
    "audio_passthrough",
    "deinterlace",
    "match_refresh_rate",
    "fullscreen_monitor",
    "cache_mib",
    "volume",
    "muted",
    "use_mpv_config",
    "discord_presence",
    "download_folder",
    "download_folders_before",
    "download_limit",
    "download_quality",
    "downloads_stopped",
    "download_on_wifi_only",
    "auto_scale",
    "scale",
    "media_columns",
    "window",
    "always_on_top",
    "close_to_tray",
    "keep_tv_on",
    "keys",
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub device_id: String,
    pub device_name: String,
    pub servers: Vec<Server>,
    pub active_server: Option<String>,
    pub themes: ThemeSettings,
    pub plugins: BTreeMap<String, PluginSettings>,
    pub playback: Playback,
    pub ui: Ui,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub address: String,
    pub user_id: String,
    pub user_name: String,
    pub token: Secret,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeSettings {
    pub enabled: Vec<String>,
    pub options: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginSettings {
    pub enabled: bool,
    pub settings: Map<String, Value>,
    pub secrets: BTreeMap<String, Secret>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubtitleMode {
    #[default]
    Default,
    Always,
    OnlyForced,
    Smart,
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleStyle {
    pub font: String,
    pub size: f64,
    pub color: String,
    pub outline_color: String,
    pub outline_size: f64,
    pub background_color: String,
    pub bold: bool,
    pub position: i64,
    pub override_styled: bool,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            font: "sans-serif".to_owned(),
            size: 45.0,
            color: "#FFFFFFFF".to_owned(),
            outline_color: "#FF000000".to_owned(),
            outline_size: 3.0,
            background_color: "#00000000".to_owned(),
            bold: false,
            position: 100,
            override_styled: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Normalization {
    #[default]
    Off,
    Track,
    Album,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Playback {
    pub audio_language: String,
    pub subtitle_language: String,
    pub subtitle_mode: SubtitleMode,
    pub play_default_audio: bool,
    pub remember_audio: bool,
    pub remember_subtitles: bool,
    pub subtitle_style: SubtitleStyle,
    pub max_bitrate: Option<u64>,
    pub transcode: BTreeSet<String>,
    pub hwdec: String,
    /// How Android shows video: "direct", "gpu" or "copy". Empty picks the best one for the video.
    /// On Linux "gpu" means no HDR.
    pub video_output: String,
    pub audio_device: String,
    pub audio_channels: String,
    pub audio_exclusive: bool,
    pub audio_passthrough: String,
    pub normalization: Normalization,
    pub audio_night_mode: bool,
    pub deinterlace: String,
    pub match_refresh_rate: bool,
    /// The name of the monitor. Empty is the one the window is on.
    pub fullscreen_monitor: String,
    pub cache_mib: u32,
    pub volume: f64,
    pub muted: bool,
    pub remote_control: bool,
    pub auto_play_next: bool,
    pub next_episode_popup: bool,
    pub ask_after_episodes: u32,
    /// Seconds that a video, song or audiobook starts before the saved position.
    pub resume_preroll: u32,
    pub cinema_mode: bool,
    pub skip: BTreeMap<String, SkipMode>,
    #[serde(rename = "seek_backward")]
    pub seek_back: f64,
    pub seek_forward: f64,
    pub times_on_seek_bar: bool,
    pub player_controls: Vec<String>,
    pub end_time_on_top: bool,
    pub use_mpv_config: bool,
    pub discord_presence: bool,
    /// The folder of the downloads. Empty is `download_dir()`.
    pub download_folder: String,
    /// The folders that they have to move out of, the last one at the end. One stays here until everything in it has moved.
    pub download_folders_before: Vec<String>,
    /// The most that they may take, in bytes.
    pub download_limit: Option<u64>,
    /// What the dialog suggests. None is the original.
    pub download_quality: Option<Quality>,
    pub downloads_stopped: bool,
    /// Whether a phone waits for a network that costs nothing.
    pub download_on_wifi_only: bool,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Playback {
    pub const CONTROLS: [&'static str; 8] = [
        "previous", "pagedown", "space", "left", "right", "pageup", "next", "end_time",
    ];

    pub fn controls(&self, available: &[&'static str]) -> Vec<&'static str> {
        let mut controls = Vec::new();
        for key in &self.player_controls {
            if let Some(&name) = available.iter().find(|&&name| name == key)
                && !controls.contains(&name)
            {
                controls.push(name);
            }
        }
        controls
    }

    pub fn resume_from(&self, position: f64) -> f64 {
        (position - f64::from(self.resume_preroll)).max(0.)
    }
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            audio_language: String::new(),
            subtitle_language: String::new(),
            subtitle_mode: SubtitleMode::Default,
            play_default_audio: true,
            remember_audio: true,
            remember_subtitles: true,
            subtitle_style: SubtitleStyle::default(),
            max_bitrate: None,
            transcode: BTreeSet::new(),
            hwdec: "auto-safe".to_owned(),
            video_output: String::new(),
            audio_device: "auto".to_owned(),
            audio_channels: "auto-safe".to_owned(),
            audio_exclusive: false,
            audio_passthrough: String::new(),
            normalization: Normalization::Off,
            audio_night_mode: false,
            deinterlace: "no".to_owned(),
            match_refresh_rate: false,
            fullscreen_monitor: String::new(),
            cache_mib: 150,
            volume: 100.0,
            muted: false,
            remote_control: false,
            auto_play_next: true,
            next_episode_popup: true,
            ask_after_episodes: 0,
            resume_preroll: 0,
            cinema_mode: false,
            skip: [
                ("Intro", SkipMode::Ask),
                ("Outro", SkipMode::Ask),
                ("Recap", SkipMode::Ask),
            ]
            .map(|(kind, mode)| (kind.to_owned(), mode))
            .into(),
            seek_back: 30.0,
            seek_forward: 30.0,
            times_on_seek_bar: true,
            player_controls: Self::CONTROLS.map(str::to_owned).into(),
            end_time_on_top: true,
            use_mpv_config: false,
            discord_presence: false,
            download_folder: String::new(),
            download_folders_before: Vec::new(),
            download_limit: None,
            download_quality: None,
            downloads_stopped: false,
            download_on_wifi_only: true,
            other: Map::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowBounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

/// How the user looks at one tab of a library. An empty text is the default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryView {
    pub sort: String,
    pub descending: bool,
    pub filter: String,
    pub facets: BTreeMap<String, String>,
    pub list: bool,
    /// A TV shows songs as a grid with covers. The usual form is one line for each.
    pub covers: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EpisodeArtwork {
    #[default]
    Still,
    Backdrop,
    Thumb,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Screensaver {
    None,
    #[default]
    Backdrops,
    Logo,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChannelOrder {
    #[default]
    Number,
    DatePlayed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OriginalTitle {
    #[default]
    Original,
    Romaji,
    Both,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Placement {
    Text,
    Icon,
    BesideAvatar,
    Menu,
    Hidden,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ui {
    /// The language of the app, like "pt-BR". Empty is the one of the device.
    pub language: String,
    pub auto_scale: bool,
    pub scale: u16,
    pub episode_list: bool,
    pub year_alignment: String,
    pub hide_updated: bool,
    pub episode_artwork: EpisodeArtwork,
    pub resume_quick_play: bool,
    pub header: BTreeMap<String, Placement>,
    pub action_icons: bool,
    pub classic_details: bool,
    pub original_title: OriginalTitle,
    /// For `strftime`. Empty is the usual one in the language of the app.
    pub date_format: String,
    pub hidden_episode_info: Vec<String>,
    pub episode_format: Option<[String; 2]>,
    pub media_columns: Option<usize>,
    pub pinned_libraries: BTreeMap<String, Vec<String>>,
    /// By account, library and tab.
    pub library_views: BTreeMap<String, BTreeMap<String, BTreeMap<String, LibraryView>>>,
    pub theme_colors: BTreeMap<String, BTreeMap<String, u32>>,
    pub home_sections: Vec<String>,
    /// How many days a show stays in Next Up after its last episode was watched. 0 is no limit.
    pub max_days_for_next_up: u32,
    pub rewatching_in_next_up: bool,
    pub favorite_channels_first: bool,
    pub channel_order: ChannelOrder,
    /// The kinds of programs that the guide shows. Empty is all.
    pub guide_categories: Vec<String>,
    pub backdrops: bool,
    pub theme_songs: bool,
    pub theme_videos: bool,
    pub theme_song_volume: f64,
    pub reader_theme: String,
    pub reader_font_size: u16,
    pub window: Option<WindowBounds>,
    pub always_on_top: bool,
    pub close_to_tray: bool,
    /// Keeps a TV on, so that it shows the screensaver of the app and does not go to sleep.
    pub keep_tv_on: bool,
    pub screensaver: Screensaver,
    pub screensaver_time: u64,
    pub backdrop_screensaver_interval: u64,
    pub screensaver_agerating_max: i64,
    /// Empty for the library of what is open, "all", or the id of a library.
    pub screensaver_library: String,
    pub keys: BTreeMap<String, String>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            language: String::new(),
            auto_scale: true,
            scale: 100,
            episode_list: false,
            year_alignment: "Left".into(),
            hide_updated: false,
            episode_artwork: EpisodeArtwork::Still,
            resume_quick_play: true,
            header: BTreeMap::new(),
            action_icons: true,
            classic_details: false,
            original_title: OriginalTitle::Original,
            date_format: String::new(),
            hidden_episode_info: Vec::new(),
            episode_format: None,
            media_columns: None,
            pinned_libraries: BTreeMap::new(),
            library_views: BTreeMap::new(),
            theme_colors: BTreeMap::new(),
            home_sections: ["views", "resume", "resume_audio", "live_tv", "next_up", "latest"]
                .map(str::to_owned)
                .to_vec(),
            max_days_for_next_up: 0,
            rewatching_in_next_up: false,
            favorite_channels_first: true,
            channel_order: ChannelOrder::Number,
            guide_categories: Vec::new(),
            backdrops: true,
            theme_songs: false,
            theme_videos: false,
            theme_song_volume: 30.0,
            reader_theme: "Dark".into(),
            reader_font_size: 18,
            window: None,
            always_on_top: false,
            close_to_tray: false,
            keep_tv_on: true,
            screensaver: Screensaver::Backdrops,
            screensaver_time: 1800,
            backdrop_screensaver_interval: 30,
            screensaver_agerating_max: 10,
            screensaver_library: String::new(),
            keys: BTreeMap::new(),
            other: Map::new(),
        }
    }
}

impl Settings {
    pub fn active(&self) -> Option<&Server> {
        let id = self.active_server.as_deref()?;
        self.servers.iter().find(|server| server.id == id)
    }

    /// The settings of the Jellyfin profile.
    pub fn shared(&self) -> Map<String, Value> {
        let mut fields = [json!(self.playback), json!(self.ui)];
        let names = JELLYFIN_SETTINGS.iter().map(|(name, _)| name).chain(&APP_SETTINGS);
        names
            .filter_map(|name| {
                let value = fields.iter_mut().find_map(|fields| fields.get_mut(name))?;
                Some(((*name).to_owned(), value.take()))
            })
            .collect()
    }

    /// Takes over the values that this version can read.
    pub fn keep_shared(&mut self, values: &Map<String, Value>) {
        fn set<T: Serialize + DeserializeOwned>(fields: &mut T, name: &str, new: &Value) {
            let mut changed = json!(fields);
            if let Some(value) = changed.get_mut(name).filter(|value| *value != new) {
                value.clone_from(new);
                if let Ok(changed) = serde_json::from_value(changed) {
                    *fields = changed;
                }
            }
        }
        for (name, value) in values {
            set(&mut self.playback, name, value);
            set(&mut self.ui, name, value);
        }
    }
}

struct Shared {
    dir: PathBuf,
    settings: ArcSwap<Settings>,
    update: Mutex<()>,
    write: Mutex<()>,
    save_error: Mutex<Option<String>>,
    backup: Option<PathBuf>,
}

struct Saver {
    changed: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.changed.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Clone)]
pub struct Store {
    shared: Arc<Shared>,
    saver: Arc<Saver>,
}

pub fn data_dir() -> io::Result<PathBuf> {
    if let Some(dir) = env::var_os("JELLYFIN_CLIENT_DIR").filter(|dir| !dir.is_empty()) {
        return Ok(dir.into());
    }
    let base = if cfg!(windows) {
        env::var_os("APPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| Path::new(&home).join(".config")))
    };
    let missing = t!("No settings folder was found. Set JELLYFIN_CLIENT_DIR to a folder to use.");
    base.map(|base| base.join("jellyfin-client"))
        .ok_or_else(|| io::Error::new(ErrorKind::NotFound, missing))
}

/// Where the downloads are if the user has not chosen a folder. It is not the one of the settings, which some networks
/// copy to every computer of the user.
pub fn download_dir() -> io::Result<PathBuf> {
    let has_own = env::var_os("JELLYFIN_CLIENT_DIR").is_some_and(|dir| !dir.is_empty());
    let home = |inside: &str| env::var_os("HOME").map(|home| Path::new(&home).join(inside));
    let base = match has_own {
        true => None,
        false if cfg!(windows) => env::var_os("LOCALAPPDATA").map(PathBuf::from),
        false if cfg!(target_os = "macos") => home("Library/Application Support"),
        false if cfg!(target_os = "linux") => {
            let data = env::var_os("XDG_DATA_HOME").filter(|dir| !dir.is_empty());
            data.map(PathBuf::from).or_else(|| home(".local/share"))
        }
        false => None,
    };
    let dir = base.map_or_else(data_dir, |base| Ok(base.join("jellyfin-client")))?;
    Ok(dir.join("downloads"))
}

pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut temp = path.as_os_str().to_owned();
    temp.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let result = options
        .open(&temp)
        .and_then(|mut file| file.write_all(data).and_then(|()| file.sync_all()))
        .and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub(crate) fn random_hex() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the system has no random numbers");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn overlay(root: &mut Value, pointer: &str, incoming: Value) -> bool {
    let Some(slot) = root.pointer_mut(pointer) else {
        return false;
    };
    let before = std::mem::replace(slot, incoming.clone());
    if Settings::deserialize(&*root).is_ok() {
        return true;
    }
    let Some(slot) = root.pointer_mut(pointer) else {
        return false;
    };
    match incoming {
        Value::Object(fields) => {
            *slot = if before.is_object() { before } else { json!({}) };
            for (key, value) in fields {
                let child = format!("{pointer}/{}", key.replace('~', "~0").replace('/', "~1"));
                let Some(Value::Object(object)) = root.pointer_mut(pointer) else {
                    return false;
                };
                let added = !object.contains_key(&key);
                object.entry(key.clone()).or_insert(Value::Null);
                if !overlay(root, &child, value)
                    && added
                    && let Some(Value::Object(object)) = root.pointer_mut(pointer)
                {
                    object.remove(&key);
                }
            }
        }
        Value::Array(values) if before.is_array() => {
            *slot = json!([]);
            for value in values {
                let Some(Value::Array(array)) = root.pointer_mut(pointer) else {
                    return false;
                };
                array.push(value);
                if Settings::deserialize(&*root).is_err()
                    && let Some(Value::Array(array)) = root.pointer_mut(pointer)
                {
                    array.pop();
                }
            }
        }
        _ => *slot = before,
    }
    Settings::deserialize(&*root).is_ok()
}

fn parse(text: &str) -> Option<(Settings, bool)> {
    let mut value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    if !value.is_object() {
        return None;
    }
    if let Some(playback) = value.get_mut("playback").and_then(Value::as_object_mut)
        && let Some(back) = playback.remove("seek_back")
        && (back.as_f64() != Some(10.) || playback.get("seek_forward").and_then(Value::as_f64) != Some(30.))
    {
        playback.entry("seek_backward").or_insert(back);
    }
    if let Some(ui) = value.get_mut("ui").and_then(Value::as_object_mut) {
        if let Some(scale) = ui.get("scale").and_then(Value::as_u64) {
            ui.entry("auto_scale").or_insert(Value::Bool(scale == 100));
        }
        // Before the app had languages this was the default, and it was in every file.
        if !ui.contains_key("language") && ui.get("date_format").and_then(Value::as_str) == Some("%m/%d/%Y") {
            ui.remove("date_format");
        }
    }
    if let Ok(settings) = Settings::deserialize(&value) {
        return Some((settings, false));
    }
    let mut root = serde_json::to_value(Settings::default()).ok()?;
    overlay(&mut root, "", value);
    Some((serde_json::from_value(root).unwrap_or_default(), true))
}

impl Store {
    pub fn open() -> io::Result<Self> {
        Self::open_at(data_dir()?)
    }

    pub fn open_at(dir: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let path = dir.join("settings.json");
        let mut backup = None;
        let mut settings = match fs::read(&path) {
            Ok(data) => {
                let parsed = str::from_utf8(&data).ok().and_then(parse);
                if !matches!(parsed, Some((_, false))) {
                    let kept = dir.join("settings.json.bak");
                    if parsed.is_some() {
                        fs::copy(&path, &kept).map(drop)?
                    } else {
                        fs::rename(&path, &kept)?
                    }
                    backup = Some(kept);
                }
                parsed.map(|(settings, _)| settings).unwrap_or_default()
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Settings::default(),
            Err(e) => return Err(e),
        };
        let first_run = settings.device_id.is_empty();
        if first_run {
            settings.device_id = random_hex();
        }
        let shared = Arc::new(Shared {
            dir,
            settings: ArcSwap::from_pointee(settings),
            update: Mutex::new(()),
            write: Mutex::new(()),
            save_error: Mutex::new(None),
            backup,
        });
        if first_run {
            shared.save()?;
        }
        let (changed, changes) = flume::unbounded::<()>();
        let worker = shared.clone();
        let thread = thread::spawn(move || {
            while changes.recv().is_ok() {
                let first = Instant::now();
                while first.elapsed() < SAVE_DEADLINE {
                    if matches!(changes.recv_timeout(SAVE_DELAY), Err(RecvTimeoutError::Timeout)) {
                        break;
                    }
                    if changes.is_disconnected() && changes.is_empty() {
                        break;
                    }
                }
                let _ = worker.save();
            }
        });
        Ok(Self {
            shared,
            saver: Arc::new(Saver {
                changed: Some(changed),
                thread: Some(thread),
            }),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.shared.dir
    }

    pub fn get(&self) -> Arc<Settings> {
        self.shared.settings.load_full()
    }

    pub fn update(&self, change: impl FnOnce(&mut Settings)) {
        let guard = self.shared.update.lock().unwrap_or_else(PoisonError::into_inner);
        let mut settings = Settings::clone(&self.shared.settings.load());
        change(&mut settings);
        self.shared.settings.store(Arc::new(settings));
        drop(guard);
        if let Some(changed) = &self.saver.changed {
            let _ = changed.send(());
        }
    }

    pub fn flush(&self) -> io::Result<()> {
        self.shared.save()
    }

    pub fn save_error(&self) -> Option<String> {
        self.shared
            .save_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn recovered_backup(&self) -> Option<&Path> {
        self.shared.backup.as_deref()
    }
}

impl Shared {
    fn save(&self) -> io::Result<()> {
        let _guard = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let settings = self.settings.load_full();
        let result = serde_json::to_vec_pretty(&*settings)
            .map_err(io::Error::from)
            .and_then(|data| write_atomic(&self.dir.join("settings.json"), &data));
        *self.save_error.lock().unwrap_or_else(PoisonError::into_inner) = result
            .as_ref()
            .err()
            .map(|e| t!("Your settings could not be saved: %{error}", error = e));
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(dir: &Path) -> Store {
        Store::open_at(dir.to_owned()).unwrap()
    }

    #[test]
    fn resuming_starts_earlier() {
        let mut playback = Playback::default();
        assert_eq!(playback.resume_from(90.), 90.);
        playback.resume_preroll = 30;
        assert_eq!((playback.resume_from(90.), playback.resume_from(10.)), (60., 0.));
    }

    #[test]
    fn every_setting_has_one_place() {
        let settings = json!(Settings::default());
        let (groups, single): (Vec<_>, Vec<_>) = settings
            .as_object()
            .unwrap()
            .iter()
            .partition(|(name, _)| ["playback", "ui"].contains(&name.as_str()));
        let names = groups.iter().flat_map(|(_, fields)| fields.as_object().unwrap().keys());
        let names: Vec<_> = names.chain(single.iter().map(|(name, _)| *name)).collect();
        let jellyfin = JELLYFIN_SETTINGS.map(|(name, _)| name);
        let listed = [&jellyfin[..], &APP_SETTINGS, &LOCAL_SETTINGS].concat();
        for name in &names {
            let places = listed.iter().filter(|listed| *listed == name).count();
            assert_eq!(
                places, 1,
                "the setting {name} has to be in one of JELLYFIN_SETTINGS, APP_SETTINGS and LOCAL_SETTINGS. \
                 docs/architecture.md says which one"
            );
        }
        for listed in listed {
            let settings = names.iter().filter(|name| **name == listed).count();
            assert_eq!(
                settings, 1,
                "{listed} has to be the name of one setting, see docs/architecture.md"
            );
        }
    }

    #[test]
    fn automatic_scale_preserves_manual_choices() {
        let (default, _) = parse(r#"{"ui":{"scale":100}}"#).unwrap();
        assert!(default.ui.auto_scale);
        let (mut custom, _) = parse(r#"{"ui":{"scale":130}}"#).unwrap();
        assert!(!custom.ui.auto_scale);
        custom.ui.auto_scale = true;
        let (saved, _) = parse(&serde_json::to_string(&custom).unwrap()).unwrap();
        assert!(saved.ui.auto_scale);
        assert_eq!(saved.ui.scale, 130);
    }

    #[test]
    fn seek_defaults_migrate_once() {
        let (mut settings, _) = super::parse(r#"{"playback":{"seek_back":10,"seek_forward":30}}"#).unwrap();
        assert_eq!(settings.playback.seek_back, 30.);
        settings.playback.seek_back = 10.;
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(super::parse(&text).unwrap().0.playback.seek_back, 10.);
        assert_eq!(
            super::parse(r#"{"playback":{"seek_back":15}}"#)
                .unwrap()
                .0
                .playback
                .seek_back,
            15.
        );
    }

    #[test]
    fn an_american_date_that_nobody_chose_follows_the_language() {
        let format = |text: &str| super::parse(text).unwrap().0.ui.date_format;
        assert_eq!(format(r#"{"ui":{"date_format":"%m/%d/%Y"}}"#), "");
        assert_eq!(format(r#"{"ui":{"date_format":"%Y-%m-%d"}}"#), "%Y-%m-%d");
        let mut settings = super::Settings::default();
        settings.ui.date_format = "%m/%d/%Y".into();
        assert_eq!(format(&serde_json::to_string(&settings).unwrap()), "%m/%d/%Y");
    }

    #[test]
    fn settings_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        assert_eq!(store.get().device_id.len(), 32);
        for n in 0..20 {
            store.update(|s| s.playback.volume = f64::from(n));
        }
        store.update(|s| s.themes.enabled = vec!["b".into(), "a".into()]);
        store.update(|s| {
            s.ui.header.insert("Settings".into(), Placement::Icon);
            s.ui.header.insert("Plugins".into(), Placement::Menu);
        });
        let before = store.get();
        drop(store);
        let after = open(dir.path());
        assert_eq!(before, after.get());
        assert!(after.recovered_backup().is_none());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn secrets_are_not_readable_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        store.update(|s| {
            s.servers.push(Server {
                id: "s".into(),
                token: Secret("token-value".into()),
                ..Default::default()
            });
            s.plugins
                .entry("p".into())
                .or_default()
                .secrets
                .insert("key".into(), Secret("plugin-value".into()));
            s.active_server = Some("s".into());
        });
        store.flush().unwrap();
        let text = fs::read_to_string(dir.path().join("settings.json")).unwrap();
        assert!(!format!("{:?}", store.get()).contains("-value"));
        if cfg!(windows) {
            assert!(!text.contains("-value") && text.contains("dpapi:"));
        }
        let again = open(dir.path()).get();
        assert_eq!(again.active().unwrap().token.0, "token-value");
        assert_eq!(again.plugins["p"].secrets["key"].0, "plugin-value");
        fs::write(
            dir.path().join("settings.json"),
            r#"{"servers":[{"id":"s","token":"dpapi:AAAA"}]}"#,
        )
        .unwrap();
        if cfg!(windows) {
            assert!(open(dir.path()).get().servers[0].token.0.is_empty());
        }
    }

    #[test]
    fn a_corrupt_file_becomes_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        for corrupt in ["{\"ui\": ", "[]", ""] {
            fs::write(dir.path().join("settings.json"), corrupt).unwrap();
            let store = open(dir.path());
            assert_eq!(store.get().ui, Ui::default());
            assert_eq!(fs::read_to_string(store.recovered_backup().unwrap()).unwrap(), corrupt);
        }
    }

    #[test]
    fn only_broken_fields_are_reset() {
        let dir = tempfile::tempdir().unwrap();
        let text = r#"{
            "device_id": "d", "future": {"x": 1}, "active_server": 7,
            "servers": [{"id": "a", "name": "A"}, 5, {"id": "b"}],
            "playback": {"volume": "loud", "hwdec": "no", "skip": {"Intro": "Auto", "Outro": 3}, "new": true},
            "plugins": {"good": {"enabled": true, "settings": {"n": 1}}, "bad": []},
            "ui": 4
        }"#;
        fs::write(dir.path().join("settings.json"), text).unwrap();
        let store = open(dir.path());
        let s = store.get();
        assert_eq!((s.device_id.as_str(), s.active_server.as_ref()), ("d", None));
        assert_eq!(s.servers.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!((s.playback.volume, s.playback.hwdec.as_str()), (100.0, "no"));
        assert_eq!(s.playback.skip["Intro"], SkipMode::Auto);
        assert_eq!(s.playback.other["new"], true);
        assert!(s.plugins["good"].enabled);
        assert_eq!((s.ui.clone(), &s.other["future"]["x"]), (Ui::default(), &json!(1)));
        assert_eq!(fs::read_to_string(store.recovered_backup().unwrap()).unwrap(), text);
    }

    #[test]
    fn changes_are_saved_after_a_pause() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        let start = Instant::now();
        store.update(|s| s.ui.theme_songs = true);
        let saved = || {
            fs::read_to_string(dir.path().join("settings.json"))
                .unwrap()
                .contains("\"theme_songs\": true")
        };
        // A computer with other work to do can take longer than the pause to get here.
        assert!(!saved() || start.elapsed() >= SAVE_DELAY);
        while !saved() {
            assert!(start.elapsed() < Duration::from_secs(20), "nothing is saved");
            thread::sleep(SAVE_DELAY / 4);
        }
        assert!(store.save_error().is_none());
    }
}
