use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::{Arc, atomic::Ordering::Relaxed, mpsc::Sender},
    time::{Duration, Instant},
};

use serde::Deserialize;
use serde_json::{Value, json};
use url::{Url, quirks};

use crate::{
    engine::{Counters, Plugin, Shared},
    manifest::Permission,
    message::{
        Activity, ApiRequest, Completion, DialogButton, EVENTS, HostCommand, HostRequest, HttpRequest, Image, LogLevel,
        Message, Method, Node, PlayerCommand, Registration, Tone, View,
    },
    net::{api_path, redact},
    worker::Input,
};

const MAX_DEPTH: usize = 32;
const MAX_NODES: usize = 2000;
const MAX_REGISTRATIONS: usize = 1000;
const MAX_TIMERS: usize = 1000;
const MAX_REQUESTS: usize = 64;
const MAX_CALL: usize = 8 * 1024 * 1024;
const HTTP_LIMIT: usize = 4 * 1024 * 1024;
const API_LIMIT: usize = 16 * 1024 * 1024;
const SAVE_DELAY: Duration = Duration::from_secs(1);
const FILTERS: [&str; 6] = [
    "home.sections",
    "home.resume",
    "home.nextup",
    "home.latest",
    "library.views",
    "item.streams",
];

pub type Answers = Rc<RefCell<Vec<(u64, Option<Value>)>>>;

pub struct Timer {
    pub due: Instant,
    pub every: Option<Duration>,
}

pub enum Kept {
    Filter(String),
    View,
    Other,
}

pub struct Scope {
    pub instance: u32,
    pub slot: u32,
    pub plugin: Arc<Plugin>,
    pub counters: Arc<Counters>,
    pub shared: Arc<Shared>,
    pub input: Sender<Input>,
    pub loaded: Cell<bool>,
    pub events: Cell<u32>,
    pub seen_session: Cell<u64>,
    pub timers: RefCell<HashMap<u32, Timer>>,
    pub requests: RefCell<HashSet<u32>>,
    pub registrations: RefCell<HashMap<u32, Kept>>,
    pub answers: Answers,
    pub save_at: Cell<Option<Instant>>,
    pub set_segments: Cell<bool>,
    pub discord_client: RefCell<Option<String>>,
}

#[derive(Deserialize)]
#[serde(
    tag = "op",
    content = "args",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Op {
    Listen {
        event: String,
        on: bool,
    },
    Session,
    Plugin,
    Player,
    Route,
    Token {
        name: String,
    },
    Control(PlayerCommand),
    Api {
        id: u32,
        method: Method,
        path: String,
        query: Vec<(String, String)>,
        body: Option<Value>,
    },
    Fetch {
        id: u32,
        url: String,
        method: Method,
        headers: Vec<(String, String)>,
        body: Option<String>,
        timeout_ms: u64,
    },
    Queue {
        id: u32,
    },
    Dialog {
        id: u32,
        title: String,
        text: Option<String>,
        body: Option<Box<Node>>,
        buttons: Vec<DialogButton>,
    },
    Register {
        id: u32,
        item: Registration,
    },
    Update {
        id: u32,
        view: View,
    },
    Refresh {
        id: u32,
    },
    Remove {
        id: u32,
    },
    Decorated {
        id: u32,
        key: String,
        node: Option<Box<Node>>,
    },
    Rendered {
        id: u32,
        view: Option<View>,
    },
    MenuVisible {
        id: u32,
        item_id: String,
        visible: bool,
    },
    Filtered {
        run: u64,
        data: Option<Value>,
    },
    Toast {
        text: String,
        tone: Tone,
    },
    Navigate {
        route: String,
    },
    Notify {
        title: String,
        body: String,
    },
    Discord {
        client_id: String,
        activity: Option<Activity>,
    },
    Settings,
    SetSetting {
        key: String,
        value: Value,
    },
    StorageGet {
        key: String,
    },
    StorageSet {
        key: String,
        value: Value,
    },
    StorageDelete {
        key: String,
    },
    StorageKeys,
    Timer {
        id: u32,
        ms: u64,
        repeat: bool,
    },
    ClearTimer {
        id: u32,
    },
    Log {
        level: LogLevel,
        text: String,
    },
    Error {
        message: String,
    },
    Url {
        href: String,
        base: Option<String>,
        set: Option<(String, String)>,
    },
}

impl Scope {
    pub fn id(&self) -> String {
        self.plugin.manifest.id.clone()
    }

    pub fn global(&self, id: u32) -> u64 {
        u64::from(self.instance) << 32 | u64::from(id)
    }

    fn need(&self, permission: Permission) -> Result<(), String> {
        if self.plugin.manifest.permissions.contains(&permission) {
            return Ok(());
        }
        let name = String::from(permission);
        Err(format!(
            "This needs the \"{name}\" permission. Add it to permissions in manifest.json."
        ))
    }

    fn need_playback(&self) -> Result<(), String> {
        self.need(Permission::Player)
            .or_else(|_| self.need(Permission::Library))
    }

    fn request(&self, id: u32, max_bytes: usize, request: HostRequest) -> Result<(), String> {
        let mut requests = self.requests.borrow_mut();
        if requests.len() >= MAX_REQUESTS {
            return Err(format!("At most {MAX_REQUESTS} requests can wait at once"));
        }
        requests.insert(id);
        drop(requests);
        let done = Completion {
            input: self.input.clone(),
            instance: self.instance,
            request: id,
            max_bytes,
            done: false,
        };
        self.shared.host.request(&self.plugin.manifest.id, request, done);
        Ok(())
    }

    fn check_links(&self, text: &str) -> Result<(), String> {
        let lower = text.to_ascii_lowercase();
        for scheme in ["http://", "https://"] {
            for (start, _) in lower.match_indices(scheme) {
                let end = text[start..]
                    .find(['"', '\'', ')', ' ', ';', ','])
                    .map_or(text.len(), |len| start + len);
                self.check_image(&text[start..end])?;
            }
        }
        Ok(())
    }

    fn check_image(&self, url: &str) -> Result<(), String> {
        let server = self
            .shared
            .snapshot
            .load()
            .session
            .server
            .as_ref()
            .and_then(|server| Url::parse(&server.url).ok());
        let on_server = Url::parse(url).is_ok_and(|url| server.is_some_and(|server| server.origin() == url.origin()));
        if on_server || url.starts_with("data:image/") || self.plugin.manifest.allows_url(url) {
            return Ok(());
        }
        Err(format!("\"{url}\" needs a \"net:\" permission for its host"))
    }

    fn check_node(&self, node: &mut Node, depth: usize, count: &mut usize) -> Result<(), String> {
        *count += 1;
        if depth > MAX_DEPTH || *count > MAX_NODES {
            return Err(format!(
                "A UI tree is limited to {MAX_DEPTH} levels and {MAX_NODES} nodes"
            ));
        }
        if let Some(Image::Url { url }) = &node.image {
            self.check_image(url)?;
        }
        for value in node.style.values().chain(node.attrs.values()) {
            self.check_links(value)?;
        }
        for handler in [
            &mut node.on_click,
            &mut node.on_hover,
            &mut node.on_change,
            &mut node.on_key,
        ] {
            *handler = handler.map(|id| self.global(id as u32));
        }
        node.children
            .iter_mut()
            .try_for_each(|child| self.check_node(child, depth + 1, count))
    }

    fn check_view(&self, view: &mut View) -> Result<(), String> {
        match view {
            View::Node(node) => self.check_node(node, 1, &mut 0),
            View::Items(items) if items.len() > MAX_NODES => Err(format!("At most {MAX_NODES} items can be shown")),
            View::Items(_) => Ok(()),
            View::Css(css) => self.check_links(css),
        }
    }

    pub fn run(&self, op: Op, size: usize) -> Result<Option<String>, String> {
        if size > MAX_CALL {
            return Err("This call passes more than 8 MiB of data".into());
        }
        let plugin = self.id();
        let send = |message| self.shared.send(message, size, true).map(|()| None);
        match op {
            Op::Listen { event, on } => {
                let index = EVENTS
                    .iter()
                    .position(|name| *name == event)
                    .ok_or_else(|| format!("There is no event named \"{event}\""))?;
                if on && event.starts_with("playback.") {
                    self.need_playback()?;
                } else if on && matches!(event.as_str(), "item.view" | "library.changed") {
                    self.need(Permission::Library)?;
                }
                let bit = 1 << index;
                self.events.set(if on {
                    self.events.get() | bit
                } else {
                    self.events.get() & !bit
                });
                if self.loaded.get() {
                    self.counters.events.store(self.events.get(), Relaxed);
                }
            }
            Op::Session => {
                let snapshot = self.shared.snapshot.load();
                let session = &snapshot.session;
                let version = self.shared.config.app_version.to_string();
                let session = json!({ "user": session.user, "server": session.server, "appVersion": version });
                return Ok(Some(session.to_string()));
            }
            Op::Plugin => {
                let manifest = &self.plugin.manifest;
                let about = json!({ "id": manifest.id, "name": manifest.name, "version": manifest.version });
                return Ok(Some(about.to_string()));
            }
            Op::Player => {
                self.need_playback()?;
                return Ok(Some(redact(self.shared.player_state().to_string())));
            }
            Op::Route => return Ok(Some(json!(self.shared.snapshot.load().route).to_string())),
            Op::Token { name } => return Ok(Some(json!(self.shared.snapshot.load().tokens.get(&name)).to_string())),
            Op::Control(command) => {
                self.need(Permission::Player)?;
                command.check()?;
                if let PlayerCommand::SetSkipSegments { segments } = &command {
                    self.set_segments.set(!segments.is_empty());
                }
                self.shared.host.command(&plugin, HostCommand::Player { command });
            }
            Op::Api {
                id,
                method,
                path,
                query,
                body,
            } => {
                self.need(if method == Method::Get {
                    Permission::Library
                } else {
                    Permission::LibraryWrite
                })?;
                let secret =
                    |(name, _): &(String, String)| matches!(name.to_ascii_lowercase().as_str(), "api_key" | "apikey");
                if query.iter().any(secret) {
                    return Err("The app signs API requests itself. Remove the key from the query.".into());
                }
                let request = ApiRequest {
                    method,
                    path: api_path(&path)?,
                    query,
                    body,
                };
                self.request(id, API_LIMIT, HostRequest::Api(request))?;
            }
            Op::Fetch {
                id,
                url,
                method,
                headers,
                body,
                timeout_ms,
            } => {
                let request = HttpRequest {
                    method,
                    url,
                    headers,
                    body,
                    timeout_ms: timeout_ms.clamp(1, 120_000),
                    max_bytes: HTTP_LIMIT,
                    allowed: self.plugin.manifest.net_rules(),
                };
                if !request.allows(&request.url) {
                    let host = Url::parse(&request.url)
                        .ok()
                        .and_then(|url| url.host_str().map(str::to_owned));
                    let host = host.ok_or_else(|| format!("\"{}\" is not a web address", request.url))?;
                    return Err(format!(
                        "\"{}\" is not covered by a \"net:\" permission. Add \"net:{host}\" to manifest.json. Plain http needs \"net:http://{host}\".",
                        request.url
                    ));
                }
                for (name, value) in &request.headers {
                    let token =
                        !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c));
                    let reserved = matches!(
                        name.to_ascii_lowercase().as_str(),
                        "host" | "connection" | "content-length" | "transfer-encoding" | "upgrade"
                    );
                    if !token || reserved || value.contains(char::is_control) {
                        return Err(format!("The header \"{name}\" is not allowed"));
                    }
                }
                self.request(id, HTTP_LIMIT, HostRequest::Http(request))?;
            }
            Op::Queue { id } => {
                self.need_playback()?;
                self.request(id, API_LIMIT, HostRequest::Queue)?;
            }
            Op::Dialog {
                id,
                title,
                text,
                mut body,
                buttons,
            } => {
                self.need(Permission::Ui)?;
                if buttons.is_empty() || buttons.len() > 5 {
                    return Err("A dialog needs 1 to 5 buttons".into());
                }
                if let Some(node) = &mut body {
                    self.check_node(node, 1, &mut 0)?;
                }
                self.request(
                    id,
                    HTTP_LIMIT,
                    HostRequest::Dialog {
                        title,
                        text,
                        body,
                        buttons,
                    },
                )?;
            }
            Op::Register { id, mut item } => {
                self.need(match &item {
                    Registration::Style { .. } => Permission::Styles,
                    Registration::Filter { .. } => Permission::Library,
                    _ => Permission::Ui,
                })?;
                let mut kept = Kept::Other;
                match &mut item {
                    Registration::Insert { selector, .. }
                    | Registration::Decorate { selector, .. }
                    | Registration::Listen { selector, .. }
                    | Registration::Hide { selector }
                    | Registration::Class { selector, .. }
                        if selector.trim().is_empty() || selector.len() > 1000 =>
                    {
                        return Err("A selector must have 1 to 1000 characters".into());
                    }
                    Registration::Insert { node, .. } => {
                        self.check_node(node, 1, &mut 0)?;
                        kept = Kept::View;
                    }
                    Registration::Listen { on_click, on_hover, .. } => {
                        *on_click = on_click.map(|id| self.global(id as u32));
                        *on_hover = on_hover.map(|id| self.global(id as u32));
                    }
                    Registration::HomeSection { items, .. } => {
                        if items.as_ref().is_some_and(|items| items.len() > MAX_NODES) {
                            return Err(format!("At most {MAX_NODES} items can be shown"));
                        }
                        kept = Kept::View;
                    }
                    Registration::Page { route, .. } => {
                        if route.is_empty() || !route.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_/".contains(&c))
                        {
                            return Err(format!(
                                "The route \"{route}\" may only use letters, numbers, -, _ and /"
                            ));
                        }
                        kept = Kept::View;
                    }
                    Registration::MenuItem { on_click: handler, .. } | Registration::Key { on_press: handler, .. } => {
                        *handler = self.global(*handler as u32);
                    }
                    Registration::Style { css } => {
                        self.check_links(css)?;
                        kept = Kept::View;
                    }
                    Registration::Filter { name } => {
                        if !FILTERS.contains(&name.as_str()) {
                            return Err(format!(
                                "There is no filter named \"{name}\". Use one of {}",
                                FILTERS.join(", ")
                            ));
                        }
                        kept = Kept::Filter(name.clone());
                    }
                    Registration::Overlay { density, .. } => *density = density.clamp(0.0, 10.0),
                    _ => {}
                }
                let mut registrations = self.registrations.borrow_mut();
                if registrations.len() >= MAX_REGISTRATIONS {
                    return Err(format!(
                        "A plugin can register at most {MAX_REGISTRATIONS} things. Remove some first."
                    ));
                }
                send(Message::Register {
                    plugin,
                    id: self.global(id),
                    registration: item,
                })?;
                registrations.insert(id, kept);
            }
            Op::Update { id, mut view } => {
                if !matches!(self.registrations.borrow().get(&id), Some(Kept::View)) {
                    return Err("This cannot be updated".into());
                }
                self.check_view(&mut view)?;
                return send(Message::Update {
                    plugin,
                    id: self.global(id),
                    view,
                });
            }
            Op::Refresh { id } => {
                return send(Message::Refresh {
                    plugin,
                    id: self.global(id),
                });
            }
            Op::Remove { id } => {
                if self.registrations.borrow_mut().remove(&id).is_some() {
                    let _ = self.shared.send(
                        Message::Remove {
                            plugin,
                            id: self.global(id),
                        },
                        0,
                        false,
                    );
                }
            }
            Op::Decorated { id, key, mut node } => {
                if let Some(node) = &mut node {
                    self.check_node(node, 1, &mut 0)?;
                }
                return send(Message::Decorated {
                    plugin,
                    id: self.global(id),
                    key,
                    node,
                });
            }
            Op::Rendered { id, mut view } => {
                if let Some(view) = &mut view {
                    self.check_view(view)?;
                }
                return send(Message::Rendered {
                    plugin,
                    id: self.global(id),
                    view,
                });
            }
            Op::MenuVisible { id, item_id, visible } => {
                return send(Message::MenuVisible {
                    plugin,
                    id: self.global(id),
                    item_id,
                    visible,
                });
            }
            Op::Filtered { run, data } => self.answers.borrow_mut().push((run, data)),
            Op::Toast { text, tone } => {
                self.need(Permission::Ui)?;
                return send(Message::Toast { plugin, text, tone });
            }
            Op::Navigate { route } => {
                self.need(Permission::Ui)?;
                if route.contains("://") || route.contains(char::is_control) {
                    return Err(format!("\"{route}\" is not a route in the app"));
                }
                return send(Message::Navigate { plugin, route });
            }
            Op::Notify { title, body } => {
                self.need(Permission::Notifications)?;
                self.shared.host.command(&plugin, HostCommand::Notify { title, body });
            }
            Op::Discord { client_id, activity } => {
                self.need(Permission::Discord)?;
                if !(15..=22).contains(&client_id.len()) || !client_id.bytes().all(|c| c.is_ascii_digit()) {
                    return Err("The Discord client id must be the number of your Discord application".into());
                }
                *self.discord_client.borrow_mut() = activity.is_some().then(|| client_id.clone());
                self.shared
                    .host
                    .command(&plugin, HostCommand::Discord { client_id, activity });
            }
            Op::Settings => {
                let settings = self.plugin.store.lock().all_settings(&self.plugin.manifest);
                return Ok(Some(Value::Object(settings).to_string()));
            }
            Op::SetSetting { key, value } => {
                if self
                    .plugin
                    .store
                    .lock()
                    .set_setting(&self.plugin.manifest, &key, &value)?
                {
                    self.save_soon();
                    let _ = self.input.send(Input::Setting {
                        instance: self.instance,
                        key: key.clone(),
                        value: value.clone(),
                    });
                    return send(Message::SettingChanged { plugin, key, value });
                }
            }
            Op::StorageGet { key } => {
                return Ok(self
                    .plugin
                    .store
                    .lock()
                    .storage
                    .get(&key)
                    .map(|raw| raw.get().to_owned()));
            }
            Op::StorageSet { key, value } => {
                self.plugin.store.lock().set_storage(&key, Some(&value))?;
                self.save_soon();
            }
            Op::StorageDelete { key } => {
                self.plugin.store.lock().set_storage(&key, None)?;
                self.save_soon();
            }
            Op::StorageKeys => {
                let data = self.plugin.store.lock();
                return Ok(Some(json!(data.storage.keys().collect::<Vec<_>>()).to_string()));
            }
            Op::Timer { id, ms, repeat } => {
                let mut timers = self.timers.borrow_mut();
                if timers.len() >= MAX_TIMERS {
                    return Err(format!("A plugin can have at most {MAX_TIMERS} timers"));
                }
                let delay = Duration::from_millis(ms);
                timers.insert(
                    id,
                    Timer {
                        due: Instant::now() + delay,
                        every: repeat.then_some(delay),
                    },
                );
            }
            Op::ClearTimer { id } => {
                self.timers.borrow_mut().remove(&id);
            }
            Op::Log { level, text } => {
                let text = text.chars().take(8000).collect();
                let _ = self
                    .shared
                    .send(Message::Log { plugin, level, text }, size.min(32_000), true);
            }
            Op::Error { message } => self.shared.report(&plugin, message),
            Op::Url { href, base, set } => {
                let base = base.map(|base| Url::parse(&base)).transpose();
                let parsed = base.and_then(|base| Url::options().base_url(base.as_ref()).parse(&href));
                let mut url = parsed.map_err(|_| format!("\"{href}\" is not a valid URL"))?;
                if let Some((name, value)) = &set {
                    let _ = match name.as_str() {
                        "href" => quirks::set_href(&mut url, value).map_err(|_| ()),
                        "protocol" => quirks::set_protocol(&mut url, value),
                        "username" => quirks::set_username(&mut url, value),
                        "password" => quirks::set_password(&mut url, value),
                        "host" => quirks::set_host(&mut url, value),
                        "hostname" => quirks::set_hostname(&mut url, value),
                        "port" => quirks::set_port(&mut url, value),
                        "pathname" => {
                            quirks::set_pathname(&mut url, value);
                            Ok(())
                        }
                        "search" => {
                            quirks::set_search(&mut url, value);
                            Ok(())
                        }
                        _ => {
                            quirks::set_hash(&mut url, value);
                            Ok(())
                        }
                    };
                }
                let parts = json!({
                    "href": quirks::href(&url),
                    "origin": quirks::origin(&url),
                    "protocol": quirks::protocol(&url),
                    "username": quirks::username(&url),
                    "password": quirks::password(&url),
                    "host": quirks::host(&url),
                    "hostname": quirks::hostname(&url),
                    "port": quirks::port(&url),
                    "pathname": quirks::pathname(&url),
                    "search": quirks::search(&url),
                    "hash": quirks::hash(&url),
                });
                return Ok(Some(parts.to_string()));
            }
        }
        Ok(None)
    }

    pub fn save_soon(&self) {
        if self.save_at.get().is_none() {
            self.save_at.set(Some(Instant::now() + SAVE_DELAY));
        }
    }
}
