use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use std::{env, fmt};

use arc_swap::ArcSwap;
use flume::{RecvTimeoutError, Sender};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value, json};

use crate::skip::SkipMode;

const SAVE_DELAY: Duration = Duration::from_millis(500);
const SAVE_DEADLINE: Duration = Duration::from_secs(5);

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_empty() {
            "Secret(empty)"
        } else {
            "Secret(hidden)"
        })
    }
}

impl Serialize for Secret {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.0.is_empty() {
            return s.serialize_str("");
        }
        s.serialize_str(&protection::protect(&self.0).map_err(serde::ser::Error::custom)?)
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self(protection::unprotect(String::deserialize(d)?)))
    }
}

#[cfg(windows)]
mod protection {
    use std::{io, ptr, slice};

    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    const PREFIX: &str = "dpapi:";

    fn convert(data: &[u8], protect: bool) -> io::Result<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        unsafe {
            let (none, flags) = (ptr::null(), CRYPTPROTECT_UI_FORBIDDEN);
            let ok = if protect {
                CryptProtectData(&input, ptr::null(), none, ptr::null(), ptr::null(), flags, &mut output)
            } else {
                CryptUnprotectData(
                    &input,
                    ptr::null_mut(),
                    none,
                    ptr::null(),
                    ptr::null(),
                    flags,
                    &mut output,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            let result = slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(output.pbData.cast());
            Ok(result)
        }
    }

    pub fn protect(text: &str) -> io::Result<String> {
        Ok(format!("{PREFIX}{}", STANDARD.encode(convert(text.as_bytes(), true)?)))
    }

    pub fn unprotect(stored: String) -> String {
        let Some(encoded) = stored.strip_prefix(PREFIX) else {
            return stored;
        };
        STANDARD
            .decode(encoded)
            .ok()
            .and_then(|data| convert(&data, false).ok())
            .and_then(|data| String::from_utf8(data).ok())
            .unwrap_or_default()
    }
}

#[cfg(not(windows))]
mod protection {
    pub fn protect(text: &str) -> std::io::Result<String> {
        Ok(text.to_owned())
    }

    pub fn unprotect(stored: String) -> String {
        stored
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub device_id: String,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Playback {
    pub audio_language: String,
    pub subtitle_language: String,
    pub subtitle_mode: SubtitleMode,
    pub subtitle_style: SubtitleStyle,
    pub max_bitrate: Option<u64>,
    pub hwdec: String,
    pub audio_passthrough: String,
    pub volume: f64,
    pub muted: bool,
    pub auto_play_next: bool,
    pub cinema_mode: bool,
    pub skip: BTreeMap<String, SkipMode>,
    pub seek_back: f64,
    pub seek_forward: f64,
    pub use_mpv_config: bool,
    pub discord_presence: bool,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            audio_language: String::new(),
            subtitle_language: String::new(),
            subtitle_mode: SubtitleMode::Default,
            subtitle_style: SubtitleStyle::default(),
            max_bitrate: None,
            hwdec: "auto-safe".to_owned(),
            audio_passthrough: String::new(),
            volume: 100.0,
            muted: false,
            auto_play_next: true,
            cinema_mode: false,
            skip: [
                ("Intro", SkipMode::Ask),
                ("Outro", SkipMode::Ask),
                ("Recap", SkipMode::Ask),
            ]
            .map(|(kind, mode)| (kind.to_owned(), mode))
            .into(),
            seek_back: 10.0,
            seek_forward: 30.0,
            use_mpv_config: false,
            discord_presence: false,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ui {
    pub home_sections: Vec<String>,
    pub backdrops: bool,
    pub theme_songs: bool,
    pub theme_song_volume: f64,
    pub window: Option<WindowBounds>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            home_sections: ["views", "resume", "resume_audio", "live_tv", "next_up", "latest"]
                .map(str::to_owned)
                .to_vec(),
            backdrops: true,
            theme_songs: false,
            theme_song_volume: 30.0,
            window: None,
            other: Map::new(),
        }
    }
}

impl Settings {
    pub fn active(&self) -> Option<&Server> {
        let id = self.active_server.as_deref()?;
        self.servers.iter().find(|server| server.id == id)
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
    let missing = "No settings folder was found. Set JELLYFIN_CLIENT_DIR to a folder to use.";
    base.map(|base| base.join("jellyfin-client"))
        .ok_or_else(|| io::Error::new(ErrorKind::NotFound, missing))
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
    let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    if !value.is_object() {
        return None;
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
            .map(|e| format!("Your settings could not be saved: {e}"));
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
    fn settings_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        assert_eq!(store.get().device_id.len(), 32);
        for n in 0..20 {
            store.update(|s| s.playback.volume = f64::from(n));
        }
        store.update(|s| s.themes.enabled = vec!["b".into(), "a".into()]);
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
        store.update(|s| s.ui.theme_songs = true);
        let saved = || {
            fs::read_to_string(dir.path().join("settings.json"))
                .unwrap()
                .contains("\"theme_songs\": true")
        };
        assert!(!saved());
        thread::sleep(SAVE_DELAY * 3);
        assert!(saved() && store.save_error().is_none());
    }
}
