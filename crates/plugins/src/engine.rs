use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{
            AtomicBool, AtomicU32, AtomicU64, AtomicUsize,
            Ordering::{Relaxed, SeqCst},
        },
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use arc_swap::{ArcSwap, ArcSwapOption};
use jfc_text::t;
use semver::Version;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::{
    manifest::{Manifest, valid_id},
    message::{EVENTS, Element, Event, Host, Message, Session},
    store::Store,
    worker::{Input, Worker},
};

const MESSAGE_BYTES: usize = 16 * 1024 * 1024;
const STOP_WAIT: Duration = Duration::from_secs(1);
const RESTART_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub app_version: Version,
    pub cache_dir: Option<PathBuf>,
    pub memory_limit: usize,
    pub stack_limit: usize,
    pub event_budget: Duration,
    pub load_budget: Duration,
    pub max_violations: u32,
    pub queue_limit: usize,
    pub message_limit: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            app_version: Version::new(0, 1, 0),
            cache_dir: None,
            memory_limit: 64 * 1024 * 1024,
            stack_limit: 512 * 1024,
            event_budget: Duration::from_millis(250),
            load_budget: Duration::from_secs(2),
            max_violations: 3,
            queue_limit: 1024,
            message_limit: 4096,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", t!("There is no plugin named \"%{name}\". Scan the plugin folder again.", name = .0))]
    Unknown(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{}", t!("Cannot start the plugin thread: %{error}", error = .0))]
    Thread(std::io::Error),
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{}", t!("Plugin \"%{folder}\" cannot be used: %{message}", folder = .folder, message = .message))]
pub struct ScanError {
    pub folder: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PluginInfo {
    pub manifest: Manifest,
    pub path: PathBuf,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub running: bool,
    pub heap_bytes: usize,
    pub queued_events: usize,
    pub dropped_events: u64,
    pub busy_ms: u64,
    pub plugins: BTreeMap<String, PluginStats>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginStats {
    pub heap_bytes: usize,
    pub calls: u64,
    pub js_time_us: u64,
    pub dropped_events: u64,
    pub violations: u32,
    pub handlers: usize,
    pub timers: usize,
    pub requests: usize,
}

#[derive(Default)]
pub struct Counters {
    pub alive: AtomicBool,
    pub cancelled: AtomicBool,
    pub events: AtomicU32,
    pub violations: AtomicU32,
    pub heap: AtomicUsize,
    pub calls: AtomicU64,
    pub micros: AtomicU64,
    pub dropped: AtomicU64,
    pub handlers: AtomicUsize,
    pub timers: AtomicUsize,
    pub requests: AtomicUsize,
}

pub struct Plugin {
    pub manifest: Manifest,
    pub dir: PathBuf,
    pub store: Arc<Store>,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub session: Session,
    pub session_version: u64,
    pub tokens: Arc<BTreeMap<String, String>>,
    pub route: String,
}

#[derive(Clone)]
struct Playback {
    playing: bool,
    volume: f64,
    muted: bool,
    rate: f64,
    audio_track: Option<i64>,
    subtitle_track: Option<i64>,
    item: Arc<Value>,
    media_source: Arc<Value>,
}

pub struct Shared {
    pub host: Arc<dyn Host>,
    pub config: EngineConfig,
    pub epoch: Instant,
    pub snapshot: ArcSwap<Snapshot>,
    pub busy_since: AtomicU64,
    pub heap_bytes: AtomicUsize,
    pub progress_waiting: AtomicBool,
    playback: ArcSwap<Playback>,
    position: AtomicU64,
    duration: AtomicU64,
    paused: AtomicBool,
    dropped: AtomicU64,
    outbox: Sender<(usize, Message)>,
    waiting: AtomicUsize,
    waiting_bytes: AtomicUsize,
    woken: AtomicBool,
}

struct Active {
    input: Sender<Input>,
    queued: Arc<AtomicUsize>,
    plugins: Vec<Arc<Counters>>,
}

struct Enabled {
    instance: u32,
    counters: Arc<Counters>,
}

struct Running {
    input: Sender<Input>,
    queued: Arc<AtomicUsize>,
    stopped: Receiver<()>,
}

#[derive(Default)]
struct State {
    plugins: HashMap<String, Arc<Plugin>>,
    enabled: HashMap<String, Enabled>,
    running: Option<Running>,
    stopping: Option<Receiver<()>>,
    last_instance: u32,
}

pub struct Engine {
    shared: Arc<Shared>,
    messages: Mutex<Receiver<(usize, Message)>>,
    active: ArcSwapOption<Active>,
    state: Mutex<State>,
}

impl Shared {
    pub fn bit(event: &str) -> u32 {
        EVENTS
            .iter()
            .position(|name| *name == event)
            .map_or(0, |index| 1 << index)
    }

    pub fn send(&self, message: Message, size: usize, limited: bool) -> Result<(), String> {
        let full = self.waiting.load(Relaxed) >= self.config.message_limit
            || self.waiting_bytes.load(Relaxed) + size > MESSAGE_BYTES;
        if limited && full {
            return Err("The app is still busy with earlier plugin updates. Send fewer updates or wait.".into());
        }
        self.waiting.fetch_add(1, Relaxed);
        self.waiting_bytes.fetch_add(size, Relaxed);
        let _ = self.outbox.send((size, message));
        if !self.woken.swap(true, SeqCst) {
            self.host.wake();
        }
        Ok(())
    }

    pub fn report(&self, plugin: &str, message: String) {
        let _ = self.send(
            Message::Error {
                plugin: plugin.into(),
                message,
            },
            0,
            true,
        );
    }

    pub fn announce_disabled(&self, plugin: &str, reason: Option<String>) {
        let _ = self.send(
            Message::Disabled {
                plugin: plugin.into(),
                reason,
            },
            0,
            false,
        );
    }

    pub fn progress(&self) -> Option<Event> {
        self.playback.load().playing.then(|| Event::PlaybackProgress {
            position_ms: self.position.load(Relaxed),
            duration_ms: self.duration.load(Relaxed),
            paused: self.paused.load(Relaxed),
        })
    }

    pub fn player_state(&self) -> Value {
        let now = self.playback.load();
        json!({
            "playing": now.playing,
            "paused": self.paused.load(Relaxed),
            "positionMs": self.position.load(Relaxed),
            "durationMs": self.duration.load(Relaxed),
            "volume": now.volume,
            "muted": now.muted,
            "rate": now.rate,
            "audioTrack": now.audio_track,
            "subtitleTrack": now.subtitle_track,
            "item": *now.item,
            "mediaSource": *now.media_source,
        })
    }
}

impl Engine {
    pub fn new(host: Arc<dyn Host>, config: EngineConfig) -> Self {
        let (outbox, messages) = mpsc::channel();
        let playback = Playback {
            playing: false,
            volume: 100.0,
            muted: false,
            rate: 1.0,
            audio_track: None,
            subtitle_track: None,
            item: Arc::default(),
            media_source: Arc::default(),
        };
        let shared = Shared {
            host,
            config,
            epoch: Instant::now(),
            snapshot: ArcSwap::default(),
            busy_since: AtomicU64::default(),
            heap_bytes: AtomicUsize::default(),
            progress_waiting: AtomicBool::default(),
            playback: ArcSwap::from_pointee(playback),
            position: AtomicU64::default(),
            duration: AtomicU64::default(),
            paused: AtomicBool::default(),
            dropped: AtomicU64::default(),
            outbox,
            waiting: AtomicUsize::default(),
            waiting_bytes: AtomicUsize::default(),
            woken: AtomicBool::default(),
        };
        Self {
            shared: Arc::new(shared),
            messages: Mutex::new(messages),
            active: ArcSwapOption::empty(),
            state: Mutex::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, state: &mut State) {
        state.enabled.retain(|_, enabled| enabled.counters.alive.load(Relaxed));
        if state.enabled.is_empty()
            && let Some(running) = state.running.take()
        {
            let _ = running.input.send(Input::Stop);
            state.stopping = Some(running.stopped);
        }
        let active = state.running.as_ref().map(|running| Active {
            input: running.input.clone(),
            queued: running.queued.clone(),
            plugins: state.enabled.values().map(|enabled| enabled.counters.clone()).collect(),
        });
        self.active.store(active.map(Arc::new));
    }

    pub fn scan(&self, dir: &Path) -> Vec<Result<PluginInfo, ScanError>> {
        let mut folders: Vec<_> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        folders.sort();
        let mut found = HashMap::new();
        let mut results = Vec::new();
        for path in folders {
            let folder = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if folder.starts_with('.') {
                continue;
            }
            let loaded = Manifest::load(&path).and_then(|manifest| {
                Ok((
                    manifest,
                    path.canonicalize().map_err(|e| format!("Cannot open it: {e}"))?,
                ))
            });
            results.push(match loaded {
                Ok((manifest, dir)) => {
                    let known = self
                        .state()
                        .plugins
                        .get(&folder)
                        .filter(|known| known.dir == dir)
                        .cloned();
                    let store =
                        known.map_or_else(|| Arc::new(Store::open(&dir, &manifest)), |known| known.store.clone());
                    found.insert(
                        folder,
                        Arc::new(Plugin {
                            manifest: manifest.clone(),
                            dir,
                            store,
                        }),
                    );
                    Ok(PluginInfo {
                        manifest,
                        path,
                        enabled: false,
                    })
                }
                Err(message) => Err(ScanError { folder, message }),
            });
        }
        let mut state = self.state();
        for info in results.iter_mut().flatten() {
            let enabled = state.enabled.get(&info.manifest.id);
            info.enabled = enabled.is_some_and(|enabled| enabled.counters.alive.load(Relaxed));
        }
        state.plugins = found;
        results
    }

    pub fn enable(&self, id: &str) -> Result<(), Error> {
        let mut state = self.state();
        let plugin = state
            .plugins
            .get(id)
            .cloned()
            .ok_or_else(|| Error::Unknown(id.into()))?;
        if state
            .enabled
            .get(id)
            .is_some_and(|enabled| enabled.counters.alive.load(Relaxed))
        {
            return Ok(());
        }
        if let Some(needed) = &plugin.manifest.min_app_version
            && *needed > self.shared.config.app_version
        {
            let name = &plugin.manifest.name;
            return Err(Error::Invalid(t!(
                "%{plugin} needs version %{version} of the app or newer",
                plugin = name,
                version = needed
            )));
        }
        if state.running.is_none() {
            let (input, received) = mpsc::channel();
            let (stopping, stopped) = mpsc::channel();
            let (shared, own_input) = (self.shared.clone(), input.clone());
            let queued = Arc::new(AtomicUsize::default());
            let own_queued = queued.clone();
            let previous = state.stopping.take();
            self.shared.progress_waiting.store(false, SeqCst);
            thread::Builder::new()
                .name("plugins".into())
                .stack_size(4 * 1024 * 1024)
                .spawn(move || {
                    let _stopping = stopping;
                    if let Some(previous) = previous {
                        let _ = previous.recv_timeout(RESTART_WAIT);
                    }
                    #[cfg(windows)]
                    unsafe {
                        use windows_sys::Win32::System::Threading::{
                            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                        };
                        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                    }
                    match Worker::new(shared.clone(), own_input, own_queued) {
                        Ok(worker) => worker.run(&received),
                        Err(error) => {
                            for message in received {
                                match message {
                                    Input::Load { plugin, counters, .. } => {
                                        counters.alive.store(false, Relaxed);
                                        let reason = t!("The plugin engine could not start: %{error}", error = error);
                                        shared.announce_disabled(&plugin.manifest.id, Some(reason));
                                    }
                                    Input::Stop => break,
                                    _ => {}
                                }
                            }
                        }
                    }
                })
                .map_err(Error::Thread)?;
            state.running = Some(Running { input, queued, stopped });
        }
        self.load(&mut state, plugin);
        self.publish(&mut state);
        Ok(())
    }

    fn load(&self, state: &mut State, plugin: Arc<Plugin>) {
        state.last_instance += 1;
        let instance = state.last_instance;
        let counters = Arc::new(Counters {
            alive: AtomicBool::new(true),
            events: AtomicU32::new(u32::MAX),
            ..Counters::default()
        });
        state.enabled.insert(
            plugin.manifest.id.clone(),
            Enabled {
                instance,
                counters: counters.clone(),
            },
        );
        if let Some(running) = &state.running {
            let _ = running.input.send(Input::Load {
                instance,
                plugin,
                counters,
            });
        }
    }

    pub fn disable(&self, id: &str) {
        let mut state = self.state();
        if let Some(enabled) = state.enabled.remove(id) {
            enabled.counters.cancelled.store(true, Relaxed);
            if let Some(running) = &state.running {
                let _ = running.input.send(Input::Unload {
                    instance: enabled.instance,
                });
            }
        }
        self.publish(&mut state);
    }

    pub fn reload(&self, id: &str) -> Result<PluginInfo, Error> {
        let known = self
            .state()
            .plugins
            .get(id)
            .cloned()
            .ok_or_else(|| Error::Unknown(id.into()))?;
        let manifest = Manifest::load(&known.dir).map_err(Error::Invalid)?;
        let plugin = Arc::new(Plugin {
            manifest,
            dir: known.dir.clone(),
            store: known.store.clone(),
        });
        let mut state = self.state();
        state.plugins.insert(id.into(), plugin.clone());
        let enabled = state
            .enabled
            .get(id)
            .is_some_and(|enabled| enabled.counters.alive.load(Relaxed));
        if enabled {
            if let (Some(old), Some(running)) = (state.enabled.remove(id), &state.running) {
                old.counters.cancelled.store(true, Relaxed);
                let _ = running.input.send(Input::Unload { instance: old.instance });
            }
            self.load(&mut state, plugin.clone());
            self.publish(&mut state);
        }
        Ok(PluginInfo {
            manifest: plugin.manifest.clone(),
            path: plugin.dir.clone(),
            enabled,
        })
    }

    pub fn set_session(&self, session: Session) {
        self.shared.snapshot.rcu(|old| Snapshot {
            session: session.clone(),
            session_version: old.session_version + 1,
            ..Snapshot::clone(old)
        });
        if let Some(active) = &*self.active.load() {
            let _ = active.input.send(Input::Ready);
        }
    }

    pub fn post(&self, event: Event) -> bool {
        let shared = &self.shared;
        let update = |change: &dyn Fn(&mut Playback)| {
            shared.playback.rcu(|old| {
                let mut new = Playback::clone(old);
                change(&mut new);
                new
            });
        };
        match &event {
            Event::Navigate { route, .. } => {
                shared.snapshot.rcu(|old| Snapshot {
                    route: route.clone(),
                    ..Snapshot::clone(old)
                });
            }
            Event::ThemeChanged { tokens } => {
                let tokens = Arc::new(tokens.clone());
                shared.snapshot.rcu(|old| Snapshot {
                    tokens: tokens.clone(),
                    ..Snapshot::clone(old)
                });
            }
            Event::PlaybackStart { item, media_source } => {
                shared.position.store(0, Relaxed);
                shared.duration.store(0, Relaxed);
                shared.paused.store(false, Relaxed);
                let (item, media_source) = (Arc::new(item.clone()), Arc::new(media_source.clone()));
                update(&|playback| {
                    playback.playing = true;
                    playback.item = item.clone();
                    playback.media_source = media_source.clone();
                });
            }
            Event::PlaybackProgress {
                position_ms,
                duration_ms,
                paused,
            } => {
                shared.position.store(*position_ms, Relaxed);
                shared.duration.store(*duration_ms, Relaxed);
                shared.paused.store(*paused, Relaxed);
            }
            Event::PlaybackPause { position_ms } => {
                shared.position.store(*position_ms, Relaxed);
                shared.paused.store(true, Relaxed);
            }
            Event::PlaybackResume { position_ms } => {
                shared.position.store(*position_ms, Relaxed);
                shared.paused.store(false, Relaxed);
            }
            Event::PlaybackSeek { position_ms } => shared.position.store(*position_ms, Relaxed),
            Event::PlaybackStop { .. } => {
                shared.position.store(0, Relaxed);
                shared.duration.store(0, Relaxed);
                shared.paused.store(false, Relaxed);
                update(&|playback| {
                    playback.playing = false;
                    playback.item = Arc::default();
                    playback.media_source = Arc::default();
                });
            }
            Event::PlaybackChange {
                volume,
                muted,
                rate,
                audio_track,
                subtitle_track,
            } => update(&|playback| {
                playback.volume = *volume;
                playback.muted = *muted;
                playback.rate = *rate;
                playback.audio_track = *audio_track;
                playback.subtitle_track = *subtitle_track;
            }),
            _ => {}
        }

        let active = self.active.load();
        let Some(active) = &*active else { return true };
        let bit = Shared::bit(event.name());
        if !active
            .plugins
            .iter()
            .any(|plugin| plugin.events.load(Relaxed) & bit != 0)
        {
            return true;
        }
        if matches!(event, Event::PlaybackProgress { .. }) {
            if !shared.progress_waiting.swap(true, SeqCst) {
                let _ = active.input.send(Input::Progress);
            }
            return true;
        }
        let sent = self.enqueue(active, Input::Post(event));
        if !sent {
            for plugin in active
                .plugins
                .iter()
                .filter(|plugin| plugin.events.load(Relaxed) & bit != 0)
            {
                plugin.dropped.fetch_add(1, Relaxed);
            }
        }
        sent
    }

    fn enqueue(&self, active: &Active, input: Input) -> bool {
        if active.queued.fetch_add(1, Relaxed) >= self.shared.config.queue_limit {
            active.queued.fetch_sub(1, Relaxed);
            self.shared.dropped.fetch_add(1, Relaxed);
            return false;
        }
        active.input.send(input).is_ok()
    }

    fn ask(&self, id: u64, kind: &'static str, payload: Value) -> bool {
        let input = Input::Call {
            instance: (id >> 32) as u32,
            kind,
            id: id as u32,
            payload,
        };
        self.active
            .load()
            .as_ref()
            .is_some_and(|active| self.enqueue(active, input))
    }

    pub fn invoke(&self, handler: u64, payload: Value) -> bool {
        self.ask(handler, "invoke", payload)
    }

    pub fn request_decoration(&self, id: u64, element: &Element) -> bool {
        self.ask(id, "decorate", json!(element))
    }

    pub fn release_decoration(&self, id: u64, key: &str) -> bool {
        self.ask(id, "release", json!(key))
    }

    pub fn request_render(&self, id: u64, data: Value) -> bool {
        self.ask(id, "render", data)
    }

    pub fn request_menu(&self, id: u64, item: Value) -> bool {
        self.ask(id, "menu", item)
    }

    pub fn request_filter(&self, name: &str, token: u64, data: Value) -> bool {
        let input = Input::Filter {
            name: name.into(),
            token,
            data,
        };
        self.active
            .load()
            .as_ref()
            .is_some_and(|active| self.enqueue(active, input))
    }

    pub fn drain(&self) -> Vec<Message> {
        let limit = self.shared.config.message_limit;
        let messages: Vec<_> = {
            let receiver = self.messages.lock().unwrap_or_else(PoisonError::into_inner);
            self.shared.woken.store(false, SeqCst);
            receiver.try_iter().take(limit).collect()
        };
        let bytes = messages.iter().map(|(size, _)| size).sum();
        self.shared.waiting.fetch_sub(messages.len(), Relaxed);
        self.shared.waiting_bytes.fetch_sub(bytes, Relaxed);
        if messages.len() == limit && !self.shared.woken.swap(true, SeqCst) {
            self.shared.host.wake();
        }
        if messages
            .iter()
            .any(|(_, message)| matches!(message, Message::Disabled { .. }))
        {
            self.publish(&mut self.state());
        }
        messages.into_iter().map(|(_, message)| message).collect()
    }

    pub fn settings(&self, id: &str) -> Result<Map<String, Value>, Error> {
        let plugin = self
            .state()
            .plugins
            .get(id)
            .cloned()
            .ok_or_else(|| Error::Unknown(id.into()))?;
        let settings = plugin.store.lock().all_settings(&plugin.manifest);
        Ok(settings)
    }

    pub fn set_setting(&self, id: &str, key: &str, value: Value) -> Result<(), Error> {
        let state = self.state();
        let plugin = state
            .plugins
            .get(id)
            .cloned()
            .ok_or_else(|| Error::Unknown(id.into()))?;
        if !plugin
            .store
            .lock()
            .set_setting(&plugin.manifest, key, &value)
            .map_err(Error::Invalid)?
        {
            return Ok(());
        }
        if let (Some(enabled), Some(running)) = (state.enabled.get(id), &state.running) {
            let _ = running.input.send(Input::Setting {
                instance: enabled.instance,
                key: key.into(),
                value,
            });
            return Ok(());
        }
        drop(state);
        plugin.store.save().map_err(Error::Invalid)
    }

    pub fn set_storage(&self, id: &str, key: &str, value: Option<Value>) -> Result<(), Error> {
        let state = self.state();
        let plugin = state
            .plugins
            .get(id)
            .cloned()
            .ok_or_else(|| Error::Unknown(id.into()))?;
        plugin
            .store
            .lock()
            .set_storage(key, value.as_ref())
            .map_err(Error::Invalid)?;
        if let (Some(enabled), Some(running)) = (state.enabled.get(id), &state.running) {
            let _ = running.input.send(Input::Save {
                instance: enabled.instance,
            });
            return Ok(());
        }
        drop(state);
        plugin.store.save().map_err(Error::Invalid)
    }

    pub fn stats(&self) -> Stats {
        let state = self.state();
        let shared = &self.shared;
        let busy_since = shared.busy_since.load(Relaxed);
        let now = shared.epoch.elapsed().as_millis() as u64 + 1;
        let running = state.running.is_some();
        let queued = state.running.as_ref().map_or(0, |running| running.queued.load(Relaxed));
        Stats {
            running,
            heap_bytes: if running { shared.heap_bytes.load(Relaxed) } else { 0 },
            queued_events: queued,
            dropped_events: shared.dropped.load(Relaxed),
            busy_ms: if busy_since == 0 {
                0
            } else {
                now.saturating_sub(busy_since)
            },
            plugins: state
                .enabled
                .iter()
                .filter(|(_, enabled)| enabled.counters.alive.load(Relaxed))
                .map(|(id, Enabled { counters, .. })| {
                    let stats = PluginStats {
                        heap_bytes: counters.heap.load(Relaxed),
                        calls: counters.calls.load(Relaxed),
                        js_time_us: counters.micros.load(Relaxed),
                        dropped_events: counters.dropped.load(Relaxed),
                        violations: counters.violations.load(Relaxed),
                        handlers: counters.handlers.load(Relaxed),
                        timers: counters.timers.load(Relaxed),
                        requests: counters.requests.load(Relaxed),
                    };
                    (id.clone(), stats)
                })
                .collect(),
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let mut state = self.state();
        for enabled in state.enabled.values() {
            enabled.counters.cancelled.store(true, Relaxed);
        }
        if let Some(running) = state.running.take() {
            let _ = running.input.send(Input::Stop);
            state.stopping = Some(running.stopped);
        }
        if let Some(stopping) = state.stopping.take() {
            let _ = stopping.recv_timeout(STOP_WAIT);
        }
        for plugin in state.plugins.values() {
            let _ = plugin.store.save();
        }
    }
}

pub fn create_plugin(dir: &Path, id: &str, name: &str) -> Result<PathBuf, Error> {
    if !valid_id(id) {
        return Err(Error::Invalid(
            t!("The id may only use a-z, 0-9 and -, up to 64 characters").into(),
        ));
    }
    let folder = dir.join(id);
    if folder.exists() {
        return Err(Error::Invalid(t!(
            "%{folder} already exists. Pick another id.",
            folder = folder.display()
        )));
    }
    let manifest = json!({
        "id": id,
        "name": name,
        "version": "1.0.0",
        "author": "",
        "description": "",
        "main": "index.ts",
        "permissions": ["ui"],
        "settings": [{ "key": "greeting", "type": "text", "label": "Greeting", "default": "Hello" }],
    });
    let write = || {
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("manifest.json"), format!("{manifest:#}\n"))?;
        fs::write(folder.join("index.ts"), include_str!("../template/index.ts"))?;
        fs::write(folder.join("tsconfig.json"), include_str!("../template/tsconfig.json"))?;
        fs::write(folder.join("jellyfin.d.ts"), include_str!("../api/jellyfin.d.ts"))
    };
    write().map_err(|e: std::io::Error| {
        Error::Invalid(t!(
            "Cannot create %{path}: %{error}",
            path = folder.display(),
            error = e
        ))
    })?;
    Ok(folder)
}
