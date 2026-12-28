pub mod catalog;
mod options;
mod sheets;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, ErrorKind};
use std::panic::catch_unwind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use arc_swap::ArcSwap;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flume::{Receiver, RecvTimeoutError, Sender};
use jfc_text::t;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ureq::{Agent, ResponseExt};
use url::Url;

pub use options::{Parameter, ParameterKind, ThemeInfo, theme_info};
pub use sheets::{MAX_CSS_BYTES, Origin, Sheet, normalize_link};

use crate::api::{USER_AGENT, tls_config};
use crate::store::{ThemeSettings, write_atomic};
use sheets::{Builder, Loaded};

const POLL: Duration = Duration::from_secs(1);
const FRESH: Duration = Duration::from_secs(3600);
const RETRY: Duration = Duration::from_secs(300);
const FETCHERS: usize = 4;
const MAX_FONTS: usize = 64;
const MAX_FONT_BYTES: u64 = 16 << 20;
const MAX_DECODED_FONT: u32 = 48 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Font {
    pub family: String,
    pub file_family: String,
    pub weight: String,
    pub style: String,
    pub unicode_range: Option<String>,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub source: String,
    pub message: String,
}

#[derive(Clone, Debug, Default)]
pub struct Styles {
    pub sheets: Vec<Sheet>,
    pub fonts: Vec<Font>,
    pub themes: Vec<ThemeInfo>,
    pub problems: Vec<Problem>,
    pub loading: bool,
    pub fingerprint: u64,
}

#[derive(Serialize, Deserialize)]
struct CachedSheet {
    url: String,
    css: String,
}

enum Event {
    Changed,
    Refresh,
    Fetched(String, Result<(), String>),
    Stop,
}

struct Job {
    url: String,
    font: bool,
}

struct Shared {
    dir: PathBuf,
    config: Mutex<ThemeSettings>,
    styles: ArcSwap<Styles>,
    listeners: Mutex<Vec<Sender<()>>>,
}

struct Handle {
    events: Sender<Event>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Stop);
    }
}

#[derive(Clone)]
pub struct ThemeStore {
    shared: Arc<Shared>,
    handle: Arc<Handle>,
}

fn valid_name(name: &str) -> bool {
    name.strip_suffix(".css").is_some_and(|stem| !stem.is_empty())
        && !name.starts_with('.')
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name.contains("..")
        && !name.chars().any(char::is_control)
}

fn read_css(path: &Path) -> io::Result<String> {
    if fs::metadata(path)?.len() > MAX_CSS_BYTES as u64 {
        return Err(io::Error::new(
            ErrorKind::FileTooLarge,
            t!("The file is larger than 2 MB."),
        ));
    }
    fs::read(path).map(|data| String::from_utf8_lossy(&data).trim_start_matches('\u{feff}').to_owned())
}

impl ThemeStore {
    pub fn open(dir: &Path, settings: ThemeSettings) -> io::Result<Self> {
        fs::create_dir_all(dir.join("themes").join("cache"))?;
        let shared = Arc::new(Shared {
            dir: dir.to_owned(),
            config: Mutex::new(settings),
            styles: ArcSwap::default(),
            listeners: Mutex::default(),
        });
        let (events, inbox) = flume::unbounded();
        let (jobs, work) = flume::unbounded::<Job>();
        let agent = agent();
        for _ in 0..FETCHERS {
            let (work, results, agent, cache) = (work.clone(), events.clone(), agent.clone(), shared.cache());
            thread::spawn(move || {
                lower_priority();
                for Job { url, font } in work {
                    let result = if font {
                        store_font(&agent, &cache, &url)
                    } else {
                        store_sheet(&agent, &cache, &url)
                    };
                    let _ = results.send(Event::Fetched(url, result));
                }
            });
        }
        let mut worker = Worker {
            shared: shared.clone(),
            jobs,
            states: HashMap::new(),
        };
        worker.build();
        thread::spawn(move || {
            lower_priority();
            worker.run(&inbox);
        });
        Ok(Self {
            shared,
            handle: Arc::new(Handle { events }),
        })
    }

    pub fn styles(&self) -> Arc<Styles> {
        self.shared.styles.load_full()
    }

    pub fn subscribe(&self) -> Receiver<()> {
        let (sender, receiver) = flume::bounded(1);
        self.shared
            .listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(sender);
        receiver
    }

    pub fn configure(&self, settings: ThemeSettings) {
        *self.shared.config.lock().unwrap_or_else(PoisonError::into_inner) = settings;
        let _ = self.handle.events.send(Event::Changed);
    }

    pub fn refresh(&self) {
        let _ = self.handle.events.send(Event::Refresh);
    }

    pub fn themes_dir(&self) -> PathBuf {
        self.shared.dir.join("themes")
    }

    pub fn local_themes(&self) -> Vec<ThemeInfo> {
        let mut names: Vec<_> = fs::read_dir(self.themes_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| valid_name(name))
            .collect();
        names.sort_unstable_by_key(|name| name.to_lowercase());
        names
            .into_iter()
            .filter_map(|name| Some(theme_info(&name, &read_css(&self.themes_dir().join(&name)).ok()?)))
            .collect()
    }

    pub fn save_local(&self, name: &str, css: &str) -> io::Result<()> {
        self.write_css(&self.local_path(name)?, css)
    }

    pub fn read_local(&self, name: &str) -> io::Result<String> {
        read_css(&self.local_path(name)?)
    }

    pub fn remove_local(&self, name: &str) -> io::Result<()> {
        fs::remove_file(self.local_path(name)?)?;
        let _ = self.handle.events.send(Event::Changed);
        Ok(())
    }

    fn local_path(&self, name: &str) -> io::Result<PathBuf> {
        if valid_name(name) {
            return Ok(self.themes_dir().join(name));
        }
        let message = t!(
            "\"%{name}\" is not a valid theme file name. Use a plain name that ends in .css.",
            name = name
        );
        Err(io::Error::new(ErrorKind::InvalidInput, message))
    }

    pub fn quick_css(&self) -> String {
        read_css(&self.shared.dir.join("quick.css")).unwrap_or_default()
    }

    pub fn set_quick_css(&self, css: &str) -> io::Result<()> {
        self.write_css(&self.shared.dir.join("quick.css"), css)
    }

    fn write_css(&self, path: &Path, css: &str) -> io::Result<()> {
        if css.len() > MAX_CSS_BYTES {
            return Err(io::Error::new(
                ErrorKind::FileTooLarge,
                t!("The style sheet is larger than 2 MB."),
            ));
        }
        write_atomic(path, css.as_bytes())?;
        let _ = self.handle.events.send(Event::Changed);
        Ok(())
    }
}

impl Shared {
    fn cache(&self) -> PathBuf {
        self.dir.join("themes").join("cache")
    }

    fn stamps(&self) -> Vec<(PathBuf, u64, Option<SystemTime>)> {
        let themes = fs::read_dir(self.dir.join("themes"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path());
        let mut stamps: Vec<_> = themes
            .filter(|path| path.extension().is_some_and(|extension| extension == "css"))
            .chain([self.dir.join("quick.css")])
            .filter_map(|path| {
                let data = fs::metadata(&path).ok()?;
                Some((path, data.len(), data.modified().ok()))
            })
            .collect();
        stamps.sort_unstable();
        stamps
    }
}

enum State {
    Pending,
    Done(Instant),
    Failed(Instant, String),
}

struct Worker {
    shared: Arc<Shared>,
    jobs: Sender<Job>,
    states: HashMap<String, State>,
}

impl Worker {
    fn run(&mut self, inbox: &Receiver<Event>) {
        let mut stamps = self.shared.stamps();
        let mut last_build = Instant::now();
        loop {
            let mut changed = match inbox.recv_timeout(POLL) {
                Ok(event) => {
                    for event in [event].into_iter().chain(inbox.drain()) {
                        match event {
                            Event::Stop => return,
                            Event::Changed => {}
                            Event::Refresh => self.states.retain(|_, state| matches!(state, State::Pending)),
                            Event::Fetched(url, Ok(())) => drop(self.states.insert(url, State::Done(Instant::now()))),
                            Event::Fetched(url, Err(message)) => {
                                self.states.insert(url, State::Failed(Instant::now(), message));
                            }
                        }
                    }
                    true
                }
                Err(RecvTimeoutError::Timeout) => last_build.elapsed() > RETRY,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let now = self.shared.stamps();
            changed |= now != stamps;
            stamps = now;
            if changed {
                last_build = Instant::now();
                self.build();
            }
        }
    }

    fn request(&mut self, url: &str, font: bool, cached: Option<&Path>) {
        let due = match self.states.get(url) {
            Some(State::Pending) => false,
            Some(State::Done(at)) => !font && at.elapsed() > FRESH,
            Some(State::Failed(at, _)) => at.elapsed() > RETRY,
            None => cached.is_none_or(|path| {
                let age = fs::metadata(path)
                    .and_then(|data| data.modified())
                    .ok()
                    .and_then(|at| at.elapsed().ok());
                !font && age.is_none_or(|age| age > FRESH)
            }),
        };
        if due {
            self.states.insert(url.to_owned(), State::Pending);
            let _ = self.jobs.send(Job {
                url: url.to_owned(),
                font,
            });
        }
    }

    fn build(&mut self) {
        let shared = self.shared.clone();
        let settings = shared.config.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let cache = shared.cache();
        let themes_dir = shared.dir.join("themes");
        let mut requested: Vec<(String, bool)> = Vec::new();
        let mut read: HashMap<String, Option<CachedSheet>> = HashMap::new();
        let mut load = |url: &str| -> Option<Loaded> {
            let sheet = read.entry(url.to_owned()).or_insert_with(|| {
                let sheet = fs::read(cache.join(cache_name(url, "json"))).ok();
                let sheet = sheet.and_then(|data| serde_json::from_slice::<CachedSheet>(&data).ok());
                requested.push((url.to_owned(), sheet.is_some()));
                sheet
            });
            sheet.as_ref().map(|sheet| Loaded {
                url: sheet.url.clone(),
                css: sheet.css.clone(),
            })
        };
        let mut problems: Vec<Problem> = Vec::new();
        let mut themes = Vec::new();
        let mut roots = Vec::new();
        let mut enabled = HashSet::new();
        for source in settings.enabled.iter().filter(|source| enabled.insert(source.as_str())) {
            let missing = |message: &str| Problem {
                source: source.clone(),
                message: message.to_owned(),
            };
            if valid_name(source) {
                let path = themes_dir.join(source);
                match (read_css(&path), Url::from_file_path(&path)) {
                    (Ok(css), Ok(base)) => {
                        themes.push(theme_info(source, &css));
                        roots.push((source, css, base));
                    }
                    (Err(e), _) if e.kind() != ErrorKind::NotFound => {
                        problems.push(missing(&t!("The theme file could not be read: %{error}", error = e)));
                    }
                    _ => problems.push(missing(t!("The theme file no longer exists."))),
                }
                continue;
            }
            let listed = catalog::find(source);
            let urls = match listed {
                Some((_, variant)) => variant.urls.clone(),
                None => vec![source.clone()],
            };
            let mut info: Option<ThemeInfo> = None;
            for url in urls {
                let Some(url) = normalize_link(&url) else {
                    problems.push(missing(t!("This is not a theme file, a known theme or an https link.")));
                    continue;
                };
                let Some(loaded) = load(&url) else { continue };
                let Ok(base) = Url::parse(&loaded.url) else { continue };
                let found = theme_info(source, &loaded.css);
                match &mut info {
                    Some(info) => info.parameters.extend(found.parameters),
                    None => info = Some(found),
                }
                roots.push((source, loaded.css, base));
            }
            if let (Some(info), Some((theme, variant))) = (&mut info, listed) {
                info.name = format!("{} ({})", theme.name, variant.name);
                info.author = theme.author.clone();
                info.description = theme.description.clone();
                info.website = theme.homepage.clone();
            }
            themes.extend(info);
        }
        let mut builder = Builder::new(&mut load);
        for (source, css, base) in roots {
            let first = builder.sheets.len();
            builder.add(&css, &base, &Origin::Theme(source.clone()));
            if let Some(info) = themes.iter().find(|info| info.source == *source) {
                for sheet in &mut builder.sheets[first..] {
                    sheet.css = options::apply(&sheet.css, &info.parameters, settings.options.get(source));
                }
            }
        }
        let quick = shared.dir.join("quick.css");
        if let (Ok(css), Ok(base)) = (read_css(&quick), Url::from_file_path(&quick)) {
            builder.add(&css, &base, &Origin::QuickCss);
        }
        let Builder {
            sheets,
            fonts: mut faces,
            problems: found,
            ..
        } = builder;
        problems.extend(found.into_iter().map(|(source, message)| Problem { source, message }));

        for (url, cached) in &requested {
            let path = cached.then(|| cache.join(cache_name(url, "json")));
            self.request(url, false, path.as_deref());
        }
        faces.sort_by_key(|face| face.unicode_range.as_ref().is_some_and(|range| !covers_latin(range)));
        faces.truncate(MAX_FONTS);
        let mut wanted: HashSet<String> = requested.into_iter().map(|(url, _)| url).collect();
        let mut fonts = Vec::new();
        for face in faces {
            for source in face.sources {
                let path = cache.join(cache_name(&source, "ttf"));
                let file_family = fs::read(&path).ok().and_then(|data| family_name(&data));
                self.request(&source, true, file_family.is_some().then_some(path.as_path()));
                wanted.insert(source.clone());
                if let Some(file_family) = file_family {
                    let (family, weight, style) = (face.family, face.weight, face.style);
                    fonts.push(Font {
                        family,
                        file_family,
                        weight,
                        style,
                        unicode_range: face.unicode_range,
                        path,
                    });
                    break;
                }
                if !matches!(self.states.get(&source), Some(State::Failed(..))) {
                    break;
                }
            }
        }
        self.states
            .retain(|url, state| wanted.contains(url) || matches!(state, State::Pending));
        let mut loading = false;
        for (url, state) in &self.states {
            match state {
                State::Pending => loading |= wanted.contains(url),
                State::Done(_) => {}
                State::Failed(_, message) => {
                    let source = if url.starts_with("data:") {
                        t!("An embedded font").to_owned()
                    } else {
                        url.clone()
                    };
                    problems.push(Problem {
                        source,
                        message: message.clone(),
                    });
                }
            }
        }
        problems.sort_by(|a, b| a.source.cmp(&b.source));

        let mut hasher = DefaultHasher::new();
        (&sheets, &fonts).hash(&mut hasher);
        let fingerprint = hasher.finish();
        let styles = Styles {
            sheets,
            fonts,
            themes,
            problems,
            loading,
            fingerprint,
        };
        let old = shared.styles.swap(Arc::new(styles));
        let new = shared.styles.load();
        if old.fingerprint != new.fingerprint
            || old.problems != new.problems
            || old.themes != new.themes
            || old.loading != new.loading
        {
            let mut listeners = shared.listeners.lock().unwrap_or_else(PoisonError::into_inner);
            listeners.retain(|listener| !listener.is_disconnected());
            for listener in listeners.iter() {
                let _ = listener.try_send(());
            }
        }
    }
}

fn covers_latin(range: &str) -> bool {
    range.split(',').any(|part| {
        let part = part.trim().trim_start_matches(['U', 'u', '+']);
        let (from, to) = part.split_once('-').unwrap_or((part, part));
        let bound = |text: &str, wildcard| u32::from_str_radix(&text.replace('?', wildcard), 16).ok();
        bound(from, "0")
            .zip(bound(to, "F"))
            .is_some_and(|(from, to)| (from..=to).contains(&0x61))
    })
}

fn cache_name(url: &str, extension: &str) -> String {
    let hash: String = Sha256::digest(url)
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{hash}.{extension}")
}

fn lower_priority() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

fn agent() -> Agent {
    Agent::config_builder()
        .user_agent(USER_AGENT)
        .tls_config(tls_config())
        .https_only(true)
        .max_redirects(5)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .new_agent()
}

fn download(agent: &Agent, url: &str, limit: u64) -> Result<(String, Vec<u8>), String> {
    let mut response = agent.get(url).call().map_err(|error| match error {
        ureq::Error::StatusCode(404) => t!("The link does not exist any more.").to_owned(),
        ureq::Error::StatusCode(status) => t!("The site answered with error %{status}.", status = status),
        error => t!("The download failed: %{error}", error = error),
    })?;
    let final_url = response.get_uri().to_string();
    let data = response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|error| match error {
            ureq::Error::BodyExceedsLimit(_) => t!("The file is larger than %{size} MB.", size = limit >> 20),
            error => t!("The download failed: %{error}", error = error),
        })?;
    Ok((final_url, data))
}

fn fetch_css(agent: &Agent, url: &str) -> Result<Loaded, String> {
    let (url, data) = download(agent, url, MAX_CSS_BYTES as u64)?;
    let css = String::from_utf8_lossy(&data).trim_start_matches('\u{feff}').to_owned();
    let start = css.trim_start().get(..9).unwrap_or_default().to_ascii_lowercase();
    if start.starts_with("<!doctype") || start.starts_with("<html") {
        return Err(t!("The link leads to a web page, not to a style sheet.").to_owned());
    }
    Ok(Loaded { url, css })
}

fn store_sheet(agent: &Agent, cache: &Path, url: &str) -> Result<(), String> {
    let Loaded { url: base, css } = fetch_css(agent, url)?;
    serde_json::to_vec(&CachedSheet { url: base, css })
        .map_err(io::Error::from)
        .and_then(|data| write_atomic(&cache.join(cache_name(url, "json")), &data))
        .map_err(|e| t!("The style sheet could not be saved: %{error}", error = e))
}

fn store_font(agent: &Agent, cache: &Path, url: &str) -> Result<(), String> {
    let data = match url.strip_prefix("data:") {
        Some(data) => {
            let encoded = data
                .split_once(";base64,")
                .map(|(_, encoded)| encoded.replace("%2B", "+").replace("%2F", "/"));
            let decoded = encoded.and_then(|encoded| STANDARD.decode(encoded.replace("%3D", "=")).ok());
            decoded.ok_or(t!("The font is damaged."))?
        }
        None => download(agent, url, MAX_FONT_BYTES)?.1,
    };
    write_atomic(&cache.join(cache_name(url, "ttf")), &decode_font(data)?)
        .map_err(|e| t!("The font could not be saved: %{error}", error = e))
}

fn decode_font(data: Vec<u8>) -> Result<Vec<u8>, String> {
    let damaged = || t!("The font is damaged or has an unknown format.").to_owned();
    let decoder = match data.get(..4) {
        Some(b"wOF2") => wuff::decompress_woff2,
        Some(b"wOFF") => wuff::decompress_woff1,
        _ => return family_name(&data).map(|_| data).ok_or_else(damaged),
    };
    let size = data
        .get(16..20)
        .and_then(|bytes| bytes.try_into().ok())
        .map_or(0, u32::from_be_bytes);
    if size > MAX_DECODED_FONT {
        return Err(t!("The font is too large.").to_owned());
    }
    let font = catch_unwind(|| decoder(&data))
        .ok()
        .and_then(Result::ok)
        .ok_or_else(damaged)?;
    family_name(&font).map(|_| font).ok_or_else(damaged)
}

fn family_name(font: &[u8]) -> Option<String> {
    let face = ttf_parser::Face::parse(font, 0).ok()?;
    let name = |id| {
        face.names()
            .into_iter()
            .filter(|name| name.name_id == id)
            .find_map(|name| name.to_string())
    };
    Some(
        name(ttf_parser::name_id::TYPOGRAPHIC_FAMILY)
            .or_else(|| name(ttf_parser::name_id::FAMILY))
            .unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(store: &ThemeStore, seconds: u64, ready: impl Fn(&Styles) -> bool) -> Arc<Styles> {
        let end = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < end && !ready(&store.styles()) {
            thread::sleep(Duration::from_millis(20));
        }
        let styles = store.styles();
        assert!(ready(&styles), "{:?}", styles.problems);
        styles
    }

    fn settings(enabled: &[&str]) -> ThemeSettings {
        ThemeSettings {
            enabled: enabled.iter().map(|s| (*s).to_owned()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn local_themes_are_ordered_watched_and_filled() {
        let dir = tempfile::tempdir().unwrap();
        let store = ThemeStore::open(dir.path(), settings(&["b.css", "a.css", "gone.css", "b.css"])).unwrap();
        let changes = store.subscribe();
        store
            .save_local(
                "a.css",
                "/* @name A\n@param w number 2 1..9 Width */a{b:var(--param-w)}",
            )
            .unwrap();
        store.save_local("b.css", "b{}").unwrap();
        store.set_quick_css("q{}").unwrap();
        let styles = wait(&store, 5, |s| s.sheets.len() == 3);
        let origins: Vec<_> = styles.sheets.iter().map(|s| s.origin.clone()).collect();
        assert_eq!(
            origins,
            [
                Origin::Theme("b.css".into()),
                Origin::Theme("a.css".into()),
                Origin::QuickCss
            ]
        );
        assert!(
            styles.sheets[1].css.ends_with("a{b:2}")
                && styles.sheets[1].base_url.as_ref().unwrap().starts_with("file:")
        );
        assert_eq!(styles.problems.len(), 1);
        assert!(changes.recv_timeout(Duration::from_secs(1)).is_ok());

        let mut chosen = settings(&["a.css"]);
        chosen
            .options
            .entry("a.css".into())
            .or_default()
            .insert("w".into(), "7".into());
        store.configure(chosen);
        let before = wait(&store, 5, |s| {
            s.sheets.len() == 2 && s.sheets[0].css.ends_with("a{b:7}")
        })
        .fingerprint;
        fs::write(dir.path().join("quick.css"), "edited{}").unwrap();
        let after = wait(&store, 5, |s| {
            s.sheets.last().is_some_and(|sheet| sheet.css == "edited{}")
        });
        assert_ne!(before, after.fingerprint);
        let names: Vec<_> = store.local_themes().into_iter().map(|info| info.name).collect();
        assert_eq!(names, ["A", "b"]);
    }

    #[test]
    fn theme_names_stay_in_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let store = ThemeStore::open(dir.path(), settings(&["../x.css", "http://x.example/a.css"])).unwrap();
        for bad in ["../x.css", "a/b.css", "a\\b.css", "c:x.css", ".css", "x.txt", "a\n.css"] {
            assert!(
                store.save_local(bad, "").is_err() && store.read_local(bad).is_err(),
                "{bad}"
            );
        }
        assert_eq!(store.styles().problems.len(), 2);
    }

    #[test]
    fn cached_sheets_are_used_first() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("themes").join("cache");
        fs::create_dir_all(&cache).unwrap();
        let put = |url: &str, css: &str| {
            let sheet = CachedSheet {
                url: url.to_owned(),
                css: css.to_owned(),
            };
            fs::write(cache.join(cache_name(url, "json")), serde_json::to_vec(&sheet).unwrap()).unwrap();
        };
        put("https://t.invalid/a.css", "@import 'b.css';a{}");
        put("https://t.invalid/b.css", "b{}");
        let store = ThemeStore::open(dir.path(), settings(&["https://t.invalid/a.css"])).unwrap();
        let styles = store.styles();
        assert_eq!(
            styles.sheets.iter().map(|s| s.css.as_str()).collect::<Vec<_>>(),
            ["b{}", "a{}"]
        );
        assert_eq!(styles.sheets[0].base_url.as_deref(), Some("https://t.invalid/b.css"));
        assert!(!styles.loading);
    }

    #[test]
    fn damaged_fonts_are_refused() {
        for data in [
            &b"wOF2"[..],
            b"wOFF\0\0\0\0",
            b"",
            b"<svg>",
            &[b'w', b'O', b'F', b'2', 255, 255, 255, 255, 9, 9],
        ] {
            assert!(decode_font(data.to_vec()).is_err());
        }
        let mut huge = b"wOF2".to_vec();
        huge.extend([0xff; 60]);
        assert_eq!(decode_font(huge).unwrap_err(), "The font is too large.");
    }

    #[test]
    fn latin_subsets_are_recognized() {
        assert!(covers_latin("U+0000-00FF, U+0131") && covers_latin("U+00??"));
        assert!(!covers_latin("U+0400-045F, U+0490"));
    }

    #[test]
    #[ignore = "network"]
    fn online_theme_loads_with_fonts() {
        let dir = tempfile::tempdir().unwrap();
        let sources: Vec<_> = catalog::themes()
            .iter()
            .filter(|theme| !theme.outdated)
            .filter_map(|theme| theme.variants.first().map(|variant| theme.source(variant)))
            .collect();
        for source in &sources {
            let store = ThemeStore::open(dir.path(), settings(&[source])).unwrap();
            let styles = wait(&store, 90, |s| !s.loading);
            println!("{source}: {} sheets, {} fonts", styles.sheets.len(), styles.fonts.len());
            for font in &styles.fonts {
                println!("  {} = {} {}", font.family, font.file_family, font.weight);
            }
            for problem in &styles.problems {
                println!("  problem {}: {}", problem.source, problem.message);
            }
            assert!(!styles.sheets.is_empty());
        }
    }
}
