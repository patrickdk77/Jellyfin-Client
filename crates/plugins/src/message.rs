use std::{collections::BTreeMap, sync::mpsc::Sender};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::{manifest::Manifest, net::NetRule, worker::Input};

pub trait Host: Send + Sync + 'static {
    fn request(&self, plugin: &str, request: HostRequest, done: Completion);
    fn command(&self, plugin: &str, command: HostCommand);
    fn wake(&self) {}
}

pub enum Content {
    Empty,
    Json(String),
    Http(HttpResponse),
}

pub struct Completion {
    pub(crate) input: Sender<Input>,
    pub(crate) instance: u32,
    pub(crate) request: u32,
    pub(crate) max_bytes: usize,
    pub(crate) done: bool,
}

impl Completion {
    pub fn resolve(self, content: Content) {
        let size = match &content {
            Content::Empty => 0,
            Content::Json(text) => text.len(),
            Content::Http(response) => response.body.len(),
        };
        if size > self.max_bytes {
            let limit = self.max_bytes / (1024 * 1024);
            return self.reject(format!("The response is larger than {limit} MiB"));
        }
        self.finish(Ok(content));
    }

    pub fn reject(self, message: impl Into<String>) {
        self.finish(Err(message.into()));
    }

    fn finish(mut self, result: Result<Content, String>) {
        self.done = true;
        let _ = self.input.send(Input::Settled {
            instance: self.instance,
            request: self.request,
            result,
        });
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        if !self.done {
            let result = Err("The app did not answer this request".into());
            let _ = self.input.send(Input::Settled {
                instance: self.instance,
                request: self.request,
                result,
            });
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum HostRequest {
    Api(ApiRequest),
    Http(HttpRequest),
    Queue,
    Dialog {
        title: String,
        text: Option<String>,
        body: Option<Box<Node>>,
        buttons: Vec<DialogButton>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiRequest {
    pub method: Method,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub body: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRequest {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub timeout_ms: u64,
    pub max_bytes: usize,
    #[serde(skip)]
    pub allowed: Vec<NetRule>,
}

impl HttpRequest {
    pub fn allows(&self, url: &str) -> bool {
        Url::parse(url).is_ok_and(|url| self.allowed.iter().any(|rule| rule.allows(&url)))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct DialogButton {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub primary: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum HostCommand {
    Player {
        command: PlayerCommand,
    },
    Notify {
        title: String,
        body: String,
    },
    Discord {
        client_id: String,
        activity: Option<Activity>,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PlayerCommand {
    Play {
        item_id: String,
        start_ms: Option<u64>,
        media_source_id: Option<String>,
        audio_track: Option<i64>,
        subtitle_track: Option<i64>,
        #[serde(default)]
        queue: Vec<String>,
    },
    Pause,
    Resume,
    Toggle,
    Stop,
    Next,
    Previous,
    Seek {
        ms: u64,
    },
    SeekBy {
        ms: i64,
    },
    SetVolume {
        volume: f64,
    },
    SetRate {
        rate: f64,
    },
    SetAudioTrack {
        index: Option<i64>,
    },
    SetSubtitleTrack {
        index: Option<i64>,
    },
    SetProperty {
        name: String,
        value: Value,
    },
    SetSkipSegments {
        segments: Vec<SkipSegment>,
    },
}

const PROPERTIES: [&str; 24] = [
    "audio-delay",
    "deband",
    "deband-grain",
    "deband-iterations",
    "deband-range",
    "deband-threshold",
    "speed",
    "sub-ass-override",
    "sub-back-color",
    "sub-bold",
    "sub-border-color",
    "sub-border-size",
    "sub-color",
    "sub-delay",
    "sub-font",
    "sub-font-size",
    "sub-margin-y",
    "sub-outline-color",
    "sub-outline-size",
    "sub-pos",
    "sub-scale",
    "sub-shadow-offset",
    "video-aspect-override",
    "volume-gain",
];

impl PlayerCommand {
    pub(crate) fn check(&self) -> Result<(), String> {
        let problem = match self {
            Self::SetVolume { volume } if !(0.0..=100.0).contains(volume) => "The volume must be from 0 to 100",
            Self::SetRate { rate } if !(0.25..=4.0).contains(rate) => "The rate must be from 0.25 to 4",
            Self::SetProperty { name, .. } if !PROPERTIES.contains(&name.as_str()) => {
                return Err(format!("Plugins cannot set the player property \"{name}\""));
            }
            Self::SetProperty { value, .. }
                if !(value.is_boolean()
                    || value.is_number()
                    || value.as_str().is_some_and(|text| text.len() <= 128)) =>
            {
                "A player property must be a short text, a number or a boolean"
            }
            Self::SetSkipSegments { segments } if segments.len() > 500 => "At most 500 skip segments are allowed",
            Self::SetSkipSegments { segments } if segments.iter().any(|segment| segment.end_ms <= segment.start_ms) => {
                "A skip segment must end after it starts"
            }
            Self::Play { queue, .. } if queue.len() > 5000 => "At most 5000 items can be queued",
            _ => return Ok(()),
        };
        Err(problem.into())
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    #[serde(rename = "type")]
    pub kind: String,
    pub label: Option<String>,
    #[serde(default)]
    pub auto: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Activity {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub name: Option<String>,
    pub details: Option<String>,
    pub state: Option<String>,
    pub start_ms: Option<u64>,
    pub end_ms: Option<u64>,
    pub large_image: Option<String>,
    pub large_text: Option<String>,
    pub small_image: Option<String>,
    pub small_text: Option<String>,
    pub buttons: Vec<ActivityButton>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct ActivityButton {
    pub label: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Session {
    pub user: Option<User>,
    pub server: Option<Server>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub name: String,
    pub is_admin: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub version: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "name", content = "data", rename_all_fields = "camelCase")]
pub enum Event {
    #[serde(rename = "navigate")]
    Navigate { route: String, item_id: Option<String> },
    #[serde(rename = "playback.start")]
    PlaybackStart { item: Value, media_source: Value },
    #[serde(rename = "playback.progress")]
    PlaybackProgress {
        position_ms: u64,
        duration_ms: u64,
        paused: bool,
    },
    #[serde(rename = "playback.pause")]
    PlaybackPause { position_ms: u64 },
    #[serde(rename = "playback.resume")]
    PlaybackResume { position_ms: u64 },
    #[serde(rename = "playback.seek")]
    PlaybackSeek { position_ms: u64 },
    #[serde(rename = "playback.stop")]
    PlaybackStop {
        item: Value,
        position_ms: u64,
        completed: bool,
    },
    #[serde(rename = "playback.change")]
    PlaybackChange {
        volume: f64,
        muted: bool,
        rate: f64,
        audio_track: Option<i64>,
        subtitle_track: Option<i64>,
    },
    #[serde(rename = "item.view")]
    ItemView { item: Value },
    #[serde(rename = "library.changed")]
    LibraryChanged,
    #[serde(rename = "theme.changed")]
    ThemeChanged { tokens: BTreeMap<String, String> },
    #[serde(rename = "window.focus")]
    WindowFocus,
    #[serde(rename = "window.blur")]
    WindowBlur,
}

pub(crate) const EVENTS: [&str; 15] = [
    "ready",
    "navigate",
    "playback.start",
    "playback.progress",
    "playback.pause",
    "playback.resume",
    "playback.seek",
    "playback.stop",
    "playback.change",
    "item.view",
    "library.changed",
    "theme.changed",
    "window.focus",
    "window.blur",
    "settings.changed",
];

impl Event {
    pub(crate) fn name(&self) -> &'static str {
        EVENTS[match self {
            Self::Navigate { .. } => 1,
            Self::PlaybackStart { .. } => 2,
            Self::PlaybackProgress { .. } => 3,
            Self::PlaybackPause { .. } => 4,
            Self::PlaybackResume { .. } => 5,
            Self::PlaybackSeek { .. } => 6,
            Self::PlaybackStop { .. } => 7,
            Self::PlaybackChange { .. } => 8,
            Self::ItemView { .. } => 9,
            Self::LibraryChanged => 10,
            Self::ThemeChanged { .. } => 11,
            Self::WindowFocus => 12,
            Self::WindowBlur => 13,
        }]
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Element {
    pub key: String,
    pub tag: String,
    pub id: String,
    pub classes: Vec<String>,
    pub item_id: Option<String>,
    pub item_type: Option<String>,
    pub text: String,
    pub attrs: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Node {
    pub tag: String,
    pub id: Option<String>,
    pub class: String,
    pub text: Option<String>,
    pub icon: Option<String>,
    pub image: Option<Image>,
    pub attrs: BTreeMap<String, String>,
    pub style: BTreeMap<String, String>,
    pub children: Vec<Node>,
    pub on_click: Option<u64>,
    pub on_hover: Option<u64>,
    pub on_change: Option<u64>,
    pub on_key: Option<u64>,
    pub navigate: Option<String>,
    pub item_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum Image {
    Item {
        item_id: String,
        #[serde(rename = "type")]
        kind: String,
        width: Option<u32>,
    },
    Url {
        url: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Position {
    Before,
    After,
    Prepend,
    Append,
    Replace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MenuPlace {
    Item,
    Player,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Registration {
    Insert {
        selector: String,
        position: Position,
        node: Box<Node>,
    },
    Decorate {
        selector: String,
        position: Position,
        key: Option<String>,
    },
    Listen {
        selector: String,
        on_click: Option<u64>,
        on_hover: Option<u64>,
    },
    Hide {
        selector: String,
    },
    Class {
        selector: String,
        class: String,
    },
    HomeSection {
        name: String,
        title: String,
        position: Option<i32>,
        items: Option<Vec<Value>>,
        render: bool,
    },
    Page {
        route: String,
        title: String,
    },
    NavItem {
        title: String,
        icon: Option<String>,
        route: String,
    },
    MenuItem {
        place: MenuPlace,
        title: String,
        icon: Option<String>,
        types: Option<Vec<String>>,
        conditional: bool,
        on_click: u64,
    },
    Key {
        combo: String,
        label: String,
        on_press: u64,
    },
    Style {
        css: String,
    },
    Filter {
        name: String,
    },
    Overlay {
        effect: String,
        density: f64,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum View {
    Node(Box<Node>),
    Items(Vec<Value>),
    Css(String),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Message {
    Enabled {
        plugin: String,
        manifest: Box<Manifest>,
    },
    Disabled {
        plugin: String,
        reason: Option<String>,
    },
    Error {
        plugin: String,
        message: String,
    },
    Log {
        plugin: String,
        level: LogLevel,
        text: String,
    },
    Register {
        plugin: String,
        id: u64,
        registration: Registration,
    },
    Update {
        plugin: String,
        id: u64,
        view: View,
    },
    Refresh {
        plugin: String,
        id: u64,
    },
    Remove {
        plugin: String,
        id: u64,
    },
    Decorated {
        plugin: String,
        id: u64,
        key: String,
        node: Option<Box<Node>>,
    },
    Rendered {
        plugin: String,
        id: u64,
        view: Option<View>,
    },
    MenuVisible {
        plugin: String,
        id: u64,
        item_id: String,
        visible: bool,
    },
    Filtered {
        name: String,
        token: u64,
        data: Value,
    },
    SettingChanged {
        plugin: String,
        key: String,
        value: Value,
    },
    Toast {
        plugin: String,
        text: String,
        tone: Tone,
    },
    Navigate {
        plugin: String,
        route: String,
    },
}
