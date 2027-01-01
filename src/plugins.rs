use super::{
    Desktop, Page,
    look::{Part, accent_ink, accented, dim, faint, headed, panel, veil},
};
use gpui_kit::{
    component::{
        input::{Input, InputEvent, InputState},
        slider::{Slider, SliderEvent, SliderState},
    },
    prelude::*,
    *,
};
use jfc_core::{
    api::{Client, ItemsQuery},
    discord,
    session::PlayOptions,
};
use jfc_plugins::{
    Completion, Content, Engine, Host, HostCommand, HostRequest, HttpResponse, MenuPlace, Message, Node, PlayerCommand,
    PluginInfo, Registration, Server, Session, Setting, SettingKind, User, View as PluginView,
};
use jfc_text::t;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

enum Action {
    Request(HostRequest, Completion),
    Command(HostCommand),
}

struct Bridge(flume::Sender<(String, Action)>);

impl Host for Bridge {
    fn request(&self, plugin: &str, request: HostRequest, done: Completion) {
        let _ = self.0.try_send((plugin.into(), Action::Request(request, done)));
    }
    fn command(&self, plugin: &str, command: HostCommand) {
        let _ = self.0.try_send((plugin.into(), Action::Command(command)));
    }
}

pub struct Plugins {
    pub engine: Engine,
    actions: flume::Receiver<(String, Action)>,
    dir: PathBuf,
    installed: Vec<PluginInfo>,
    inputs: HashMap<(String, String), Entity<InputState>>,
    sliders: HashMap<(String, String), Entity<SliderState>>,
    errors: Vec<String>,
    registrations: BTreeMap<u64, (String, Registration)>,
    views: HashMap<u64, PluginView>,
    menus: HashMap<u64, (String, bool)>,
    presence: HashMap<String, (String, discord::Discord)>,
    dialog: Option<(String, HostRequest, Completion)>,
    initialized: bool,
    generation: u64,
}

/// Whether a plugin of the app can do anything on this device. No app on Android can reach the one of Discord.
fn works_here(id: &str, is_android: bool) -> bool {
    !is_android || id != "discord"
}

impl Plugins {
    pub fn new(dir: &Path) -> Self {
        let dir = dir.join("plugins");
        let (tx, rx) = flume::bounded(128);
        let engine = Engine::new(Arc::new(Bridge(tx)), Default::default());
        let mut plugins = Self {
            engine,
            actions: rx,
            dir,
            installed: vec![],
            inputs: HashMap::new(),
            sliders: HashMap::new(),
            errors: vec![],
            registrations: BTreeMap::new(),
            views: HashMap::new(),
            menus: HashMap::new(),
            presence: HashMap::new(),
            dialog: None,
            initialized: false,
            generation: 0,
        };
        macro_rules! bundle {
            ($($name:literal),*) => {
                [$((
                    $name,
                    include_str!(concat!("../plugins/", $name, "/index.ts")),
                    include_str!(concat!("../plugins/", $name, "/manifest.json")),
                )),*]
            };
        }
        for (name, script, manifest) in bundle!(
            "jellysleep",
            "intro-skipper",
            "home-sections",
            "media-bar",
            "episode-preview",
            "enhanced",
            "discord",
            "listenbrainz"
        ) {
            let folder = plugins.dir.join(name);
            if !folder.exists()
                && let Err(error) = fs::create_dir_all(&folder)
                    .and_then(|_| fs::write(folder.join("index.ts"), script))
                    .and_then(|_| fs::write(folder.join("manifest.json"), manifest))
            {
                plugins.errors.push(format!("{name}: {error}"));
            }
        }
        plugins.scan();
        plugins
    }

    fn scan(&mut self) {
        self.installed.clear();
        self.inputs.clear();
        self.sliders.clear();
        for result in self.engine.scan(&self.dir) {
            match result {
                Ok(info) if !works_here(&info.manifest.id, cfg!(target_os = "android")) => {}
                Ok(info) => self.installed.push(info),
                Err(e) => self.errors.push(format!("{}: {}", e.folder, e.message)),
            }
        }
    }

    pub fn session(&mut self, client: Option<&Client>) {
        self.generation += 1;
        self.dialog = None;
        self.presence.clear();
        self.views.clear();
        self.menus.clear();
        self.engine.set_session(Session {
            user: client.and_then(Client::session).map(|s| User {
                id: s.user_id.clone(),
                name: s.user_name.clone(),
                is_admin: false,
            }),
            server: client.map(|c| Server {
                url: c.base_url().to_string(),
                name: c.base_url().host_str().unwrap_or_default().into(),
                id: String::new(),
                version: String::new(),
            }),
        });
    }

    pub fn tick(app: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>) {
        let plugins = &mut app.plugins;
        if !plugins.initialized {
            plugins.initialized = true;
            let settings = app.store.get();
            for info in &plugins.installed {
                let id = &info.manifest.id;
                if settings.plugins.get(id).is_some_and(|s| {
                    s.enabled && s.settings.get("permissions") == Some(&json!(info.manifest.permissions))
                }) && let Err(e) = plugins.engine.enable(id)
                {
                    plugins.errors.push(e.to_string());
                }
            }
        }
        if let Some(video) = &mut app.video {
            video.post(&plugins.engine);
        }
        let messages = plugins.engine.drain();
        let mut css = false;
        if !messages.is_empty() {
            cx.notify();
        }
        for msg in messages {
            let plugins = &mut app.plugins;
            match msg {
                Message::Enabled { plugin, .. } => {
                    if let Some(p) = plugins.installed.iter_mut().find(|p| p.manifest.id == plugin) {
                        p.enabled = true;
                    }
                }
                Message::Disabled { plugin, reason } => {
                    if let Some(p) = plugins.installed.iter_mut().find(|p| p.manifest.id == plugin) {
                        p.enabled = false;
                    }
                    if let Some(reason) = reason {
                        app.notice = format!("{plugin}: {reason}");
                        app.store
                            .update(|s| s.plugins.entry(plugin.clone()).or_default().enabled = false);
                    }
                    plugins.registrations.retain(|_, (owner, _)| *owner != plugin);
                    plugins.views.retain(|id, _| plugins.registrations.contains_key(id));
                    plugins.presence.remove(&plugin);
                    if plugins.dialog.as_ref().is_some_and(|(owner, _, _)| owner == &plugin) {
                        plugins.dialog = None;
                    }
                    if let Some(video) = &mut app.video {
                        video.command(&plugin, PlayerCommand::SetSkipSegments { segments: vec![] });
                    }
                    css = true;
                }
                Message::Error { plugin, message } => app.notice = format!("{plugin}: {message}"),
                Message::Toast { text, .. } => app.notice = text,
                Message::Log { plugin, text, .. } => eprintln!("{plugin}: {text}"),
                Message::Register {
                    plugin,
                    id,
                    registration,
                } => {
                    css |= matches!(registration, Registration::Style { .. });
                    if matches!(registration, Registration::HomeSection { render: true, .. }) {
                        plugins.engine.request_render(id, Value::Null);
                    }
                    plugins.registrations.insert(id, (plugin, registration));
                }
                Message::Update { id, view, .. }
                | Message::Rendered {
                    id, view: Some(view), ..
                } => {
                    if plugins.registrations.contains_key(&id) {
                        css |= matches!(view, PluginView::Css(_));
                        plugins.views.insert(id, view);
                    }
                }
                Message::Refresh { id, .. } => {
                    plugins.engine.request_render(id, Value::Null);
                }
                Message::Remove { id, .. } => {
                    css |= matches!(plugins.registrations.remove(&id), Some((_, Registration::Style { .. })));
                    plugins.views.remove(&id);
                }
                Message::Rendered { id, view: None, .. } => {
                    plugins.views.remove(&id);
                }
                Message::MenuVisible {
                    id, item_id, visible, ..
                } => {
                    if let Some((current, shown)) = plugins.menus.get_mut(&id)
                        && *current == item_id
                    {
                        *shown = visible;
                    }
                }
                Message::Navigate { route, .. } if app.client.is_some() => match route.as_str() {
                    "home" => app.go(Page::Home, cx),
                    "favorites" => app.go(Page::Favorites, cx),
                    "themes" => app.go(Page::Themes, cx),
                    "plugins" => app.go(Page::Plugins, cx),
                    _ => {
                        if let Some(id) = route.strip_prefix("item/") {
                            app.open(id.into(), cx);
                        } else if plugins
                            .registrations
                            .values()
                            .any(|(_, reg)| matches!(reg, Registration::Page { route: r, .. } if *r == route))
                        {
                            app.go(Page::Custom(route), cx);
                        }
                    }
                },
                _ => {}
            }
        }
        let plugins = &mut app.plugins;
        let playing = app.video.as_ref().and_then(|v| v.session.as_ref()?.now_playing());
        plugins.menus.retain(|id, _| plugins.registrations.contains_key(id));
        for (&id, (_, reg)) in &plugins.registrations {
            let Registration::MenuItem {
                place,
                conditional: true,
                ..
            } = reg
            else {
                continue;
            };
            let item = match place {
                MenuPlace::Player => playing.as_ref().map(|now| &now.item),
                MenuPlace::Item => app.content.item.as_ref(),
            };
            if let Some(item) = item
                && plugins.menus.get(&id).is_none_or(|(old, _)| old != &item.id)
                && plugins.engine.request_menu(id, (*item.raw).clone())
            {
                plugins.menus.insert(id, (item.id.clone(), false));
            }
        }
        if css {
            app.styles.set_plugins(
                plugins
                    .registrations
                    .iter()
                    .filter_map(|(id, (_, reg))| match reg {
                        Registration::Style { css } => Some(
                            match plugins.views.get(id) {
                                Some(PluginView::Css(value)) => value,
                                _ => css,
                            }
                            .clone(),
                        ),
                        _ => None,
                    })
                    .collect(),
            );
        }
        for (plugin, action) in plugins.actions.try_iter().take(16) {
            if !plugins.installed.iter().any(|p| p.enabled && p.manifest.id == plugin) {
                continue;
            }
            match action {
                Action::Request(HostRequest::Queue, done) => done.resolve(Content::Json(
                    app.video.as_ref().map(|v| v.queue()).unwrap_or(json!([])).to_string(),
                )),
                Action::Request(request @ HostRequest::Dialog { .. }, done) => {
                    if plugins.dialog.is_some() {
                        done.reject("Another dialog is open");
                    } else {
                        plugins.dialog = Some((plugin, request, done));
                        cx.notify();
                    }
                }
                Action::Request(request, done) => {
                    let client = app.client.clone();
                    cx.background_executor()
                        .spawn(async move {
                            match fetch(request, client) {
                                Ok(content) => done.resolve(content),
                                Err(e) => done.reject(e.to_string()),
                            }
                        })
                        .detach();
                }
                Action::Command(HostCommand::Notify { title, body }) => {
                    app.notice = format!("{title} {body}");
                    cx.notify();
                }
                Action::Command(HostCommand::Discord { client_id, activity }) => {
                    if let Some(a) = activity {
                        if plugins.presence.get(&plugin).is_none_or(|(id, _)| id != &client_id) {
                            plugins
                                .presence
                                .insert(plugin.clone(), (client_id.clone(), discord::Discord::new(&client_id)));
                        }
                        plugins.presence[&plugin].1.set(discord::Activity {
                            details: a.details.or(a.name).unwrap_or_default(),
                            state: a.state.unwrap_or_default(),
                            large_image: a.large_image,
                            large_text: a.large_text,
                            small_image: a.small_image,
                            small_text: a.small_text,
                            listening: a.kind.as_deref() == Some("listening"),
                            start: a.start_ms.map(|x| x / 1000),
                            end: a.end_ms.map(|x| x / 1000),
                        });
                    } else {
                        plugins.presence.remove(&plugin);
                    }
                }
                Action::Command(HostCommand::Player {
                    command:
                        PlayerCommand::Play {
                            item_id,
                            start_ms,
                            media_source_id,
                            audio_track,
                            subtitle_track,
                            queue,
                        },
                }) => {
                    let Some(client) = app.client.clone() else {
                        continue;
                    };
                    let generation = plugins.generation;
                    let entity = cx.entity().downgrade();
                    window
                        .spawn(cx, async move |cx| {
                            let result = cx
                                .background_executor()
                                .spawn(async move {
                                    let mut items = vec![client.item(&item_id)?];
                                    for ids in queue.chunks(64) {
                                        let page = client.items(&ItemsQuery {
                                            ids: ids.to_vec(),
                                            ..Default::default()
                                        })?;
                                        let by_id: HashMap<_, _> =
                                            page.items.into_iter().map(|item| (item.id.clone(), item)).collect();
                                        items.extend(ids.iter().filter_map(|id| by_id.get(id).cloned()));
                                    }
                                    Ok::<_, jfc_core::api::Error>(items)
                                })
                                .await;
                            let _ = cx.update(|window, cx| {
                                entity.update(cx, |app, cx| {
                                    if app.plugins.generation != generation
                                        || !app
                                            .plugins
                                            .installed
                                            .iter()
                                            .any(|p| p.enabled && p.manifest.id == plugin)
                                    {
                                        return;
                                    }
                                    match result {
                                        Ok(items) => app.play_queue(
                                            items,
                                            PlayOptions {
                                                start: start_ms.unwrap_or_default() as f64 / 1000.,
                                                media_source_id,
                                                audio_stream_index: audio_track.and_then(|x| x.try_into().ok()),
                                                subtitle_stream_index: subtitle_track.and_then(|x| x.try_into().ok()),
                                                sync_entry: None,
                                                paused: false,
                                            },
                                            window,
                                            cx,
                                        ),
                                        Err(e) => {
                                            app.notice = e.to_string();
                                            cx.notify();
                                        }
                                    }
                                })
                            });
                        })
                        .detach();
                }
                Action::Command(HostCommand::Player { command }) => {
                    if let Some(video) = &mut app.video {
                        video.command(&plugin, command);
                    }
                }
            }
        }
    }

    pub fn key(&self, key: &Keystroke) {
        let modifiers = key.modifiers;
        let mut parts = Vec::new();
        for (held, name) in [
            (modifiers.control, "ctrl"),
            (modifiers.alt, "alt"),
            (modifiers.shift, "shift"),
            (modifiers.platform, "meta"),
            (modifiers.function, "fn"),
        ] {
            if held {
                parts.push(name);
            }
        }
        parts.push(&key.key);
        let pressed = parts.join("+");
        for (_, reg) in self.registrations.values() {
            if let Registration::Key { combo, on_press, .. } = reg
                && pressed.eq_ignore_ascii_case(combo)
            {
                self.engine.invoke(*on_press, json!({"combo":combo}));
            }
        }
    }

    pub fn view(&mut self, window: &mut Window, sidebar_width: f32, cx: &mut Context<Desktop>) -> AnyElement {
        let mut list = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .gap_3()
                    .when(!cfg!(mobile), |buttons| {
                        buttons
                            .child(button(t!("Open folder"), "plugins-folder").on_click(cx.listener(
                                |app, _, _, cx| {
                                    cx.open_with_system(&app.plugins.dir);
                                },
                            )))
                            .child(
                                button(t!("New plugin"), "plugins-new").on_click(cx.listener(|app, _, _, cx| {
                                    let dir = &app.plugins.dir;
                                    let id = (1..)
                                        .map(|n| format!("my-plugin-{n}"))
                                        .find(|id| !dir.join(id).exists())
                                        .unwrap();
                                    match jfc_plugins::create_plugin(dir, &id, &id) {
                                        Ok(path) => {
                                            cx.open_with_system(&path);
                                            app.plugins.scan();
                                        }
                                        Err(e) => app.notice = e.to_string(),
                                    }
                                    cx.notify();
                                })),
                            )
                    })
                    .child(
                        button(t!("Rescan"), "plugins-scan").on_click(cx.listener(|app, _, _, cx| {
                            app.plugins.rescan();
                            cx.notify();
                        })),
                    ),
            )
            .children(self.errors.clone());
        let mut links = div().flex().flex_wrap().gap_2();
        for (&id, (_, reg)) in &self.registrations {
            if let Registration::NavItem { title, route, .. } = reg {
                let route = route.clone();
                links = links.child(
                    button(title.clone(), format!("nav-{id}"))
                        .on_click(cx.listener(move |app, _, _, cx| app.go(Page::Custom(route.clone()), cx))),
                );
            }
        }
        list = list.child(links);
        let columns = (((crate::phone::page_width(window) / window.rem_size() - sidebar_width) * 16. - 52.) / 280.)
            .floor()
            .clamp(1., 4.) as u16;
        let mut grid = div().grid().grid_cols(columns).gap_3().w_full();
        for info in &self.installed {
            let m = &info.manifest;
            let id = m.id.clone();
            let enabled = info.enabled;
            let perms = m
                .permissions
                .iter()
                .cloned()
                .map(String::from)
                .collect::<Vec<_>>()
                .join(", ");
            let mut card = div()
                .flex()
                .flex_col()
                .gap_2()
                .p_4()
                .rounded_lg()
                .border_1()
                .border_color(veil(0xffffff13))
                .bg(veil(0xffffff0e))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(m.name.clone()),
                        )
                        .child(
                            button(
                                if enabled { t!("Disable") } else { t!("Enable") },
                                format!("toggle-{id}"),
                            )
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.enable_plugin(&id, !enabled);
                                cx.notify();
                            })),
                        ),
                )
                .child(div().text_sm().text_color(dim(0xcacacf)).child(m.description.clone()))
                .child(div().text_xs().opacity(faint(0.72)).child(perms));
            let settings = self.engine.settings(&m.id).unwrap_or_default();
            for setting in &m.settings {
                let value = settings.get(&setting.key).unwrap_or(&setting.default);
                let mut row = div().flex().items_center().gap_2();
                if matches!(setting.kind, SettingKind::Text | SettingKind::Secret) {
                    let id = m.id.clone();
                    let key = setting.key.clone();
                    let is_secret = setting.kind == SettingKind::Secret;
                    let text = value.as_str().unwrap_or_default().to_owned();
                    let field = Self::field(&mut self.inputs, &id, &key, is_secret, text, window, cx);
                    let label = setting.label.trim_end_matches(" (stored locally in plain text)");
                    let default = setting.default.clone();
                    card = card.child(div().text_sm().mt_1().child(label.to_owned()));
                    row = row
                        .child(div().flex_1().min_w_0().child(Part::Field.on(Input::new(&field))))
                        .child(button(t!("Reset"), format!("reset-{id}-{key}")).on_click(cx.listener(
                            move |app, _, window, cx| {
                                if let Err(e) = app.plugins.engine.set_setting(&id, &key, default.clone()) {
                                    app.notice = e.to_string();
                                } else {
                                    field.update(cx, |input, cx| {
                                        input.set_value(default.as_str().unwrap_or_default().to_owned(), window, cx)
                                    });
                                }
                                cx.notify();
                            },
                        )));
                    card = card.child(row);
                    continue;
                }
                if let Some(slider) = Self::slider(&mut self.sliders, &m.id, setting, value, cx) {
                    let id = m.id.clone();
                    let key = setting.key.clone();
                    let step = setting.step.filter(|s| *s > 0.).unwrap_or(1.) as f32;
                    let current = shown_number(&slider, cx);
                    card = card.child(
                        div()
                            .flex()
                            .justify_between()
                            .text_sm()
                            .child(setting.label.clone())
                            .child(div().text_color(accent_ink(0x62cef5)).child(current.to_string())),
                    );
                    for (label, delta) in [("-", -step), ("+", step)] {
                        if delta > 0. {
                            row = row.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Slider::new(&slider).accessibility_label(setting.label.clone())),
                            );
                        }
                        let state = slider.clone();
                        row = row.child(button(label, format!("step-{id}-{key}-{label}")).on_click(cx.listener(
                            move |_, _, window, cx| {
                                state.update(cx, |s, cx| s.step_thumb(false, delta, window, cx));
                            },
                        )));
                    }
                    card = card.child(row);
                    continue;
                }
                let shown = value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string());
                row = row.flex_wrap().child(format!("{}   {}", setting.label, shown));
                let choices = match setting.kind {
                    SettingKind::Boolean => {
                        vec![(t!("Toggle").to_string(), Some(json!(!value.as_bool().unwrap_or(false))))]
                    }
                    SettingKind::Number => [-1., 1.]
                        .into_iter()
                        .map(|direction| {
                            let n = value.as_f64().unwrap_or_default() + direction * setting.step.unwrap_or(1.);
                            (
                                (if direction < 0. { "-" } else { "+" }).into(),
                                Some(json!((n * 1e6).round() / 1e6)),
                            )
                        })
                        .collect(),
                    SettingKind::Select => setting
                        .options
                        .iter()
                        .map(|o| (o.label.clone(), Some(json!(o.value))))
                        .collect(),
                    _ => vec![
                        (t!("Paste").into(), None),
                        (t!("Reset").into(), Some(setting.default.clone())),
                    ],
                };
                for (i, (label, next)) in choices.into_iter().enumerate() {
                    let id = m.id.clone();
                    let key = setting.key.clone();
                    let list = setting.kind == SettingKind::List;
                    row = row.child(button(label, format!("setting-{id}-{key}-{i}")).on_click(cx.listener(
                        move |app, _, _, cx| {
                            let value = next.clone().unwrap_or_else(|| {
                                let text = cx
                                    .read_from_clipboard()
                                    .and_then(|data| data.text())
                                    .unwrap_or_default();
                                if list {
                                    json!(text.lines().collect::<Vec<_>>())
                                } else {
                                    json!(text.trim())
                                }
                            });
                            if let Err(e) = app.plugins.engine.set_setting(&id, &key, value) {
                                app.notice = e.to_string();
                            }
                            cx.notify();
                        },
                    )));
                }
                card = card.child(row);
            }
            grid = grid.child(card);
        }
        list.child(grid).into_any_element()
    }

    /// Reads the folder with the plugins again and starts the ones that are on.
    pub fn rescan(&mut self) {
        for plugin in self.installed.iter().filter(|plugin| plugin.enabled) {
            self.engine.disable(&plugin.manifest.id);
        }
        self.errors.clear();
        self.scan();
        self.initialized = false;
    }

    /// The slider for a setting that is a number between two others.
    fn slider(
        sliders: &mut HashMap<(String, String), Entity<SliderState>>,
        id: &str,
        setting: &Setting,
        value: &Value,
        cx: &mut Context<Desktop>,
    ) -> Option<Entity<SliderState>> {
        let (min, max) = setting.min.zip(setting.max).filter(|(min, max)| min < max)?;
        if setting.kind != SettingKind::Number {
            return None;
        }
        let (id, key) = (id.to_owned(), setting.key.clone());
        let slider = sliders.entry((id.clone(), key.clone())).or_insert_with(|| {
            let step = setting.step.filter(|s| *s > 0.).unwrap_or(1.) as f32;
            let state = cx.new(|_| {
                SliderState::new()
                    .min(min as f32)
                    .max(max as f32)
                    .step(step)
                    .default_value(value.as_f64().unwrap_or(min) as f32)
            });
            cx.subscribe(&state, move |app, _, event: &SliderEvent, cx| {
                if let SliderEvent::Release(value) = event {
                    let n = ((f64::from(value.start()) * 1e6).round() / 1e6).clamp(min, max);
                    if let Err(e) = app.plugins.engine.set_setting(&id, &key, json!(n)) {
                        app.notice = e.to_string();
                    }
                }
                cx.notify();
            })
            .detach();
            state
        });
        Some(slider.clone())
    }

    /// The slider of a setting with this value, for a page that has only one plugin.
    pub fn slider_of(
        &mut self,
        id: &str,
        setting: &Setting,
        value: &Value,
        cx: &mut Context<Desktop>,
    ) -> Option<Entity<SliderState>> {
        Self::slider(&mut self.sliders, id, setting, value, cx)
    }

    /// The sliders of a plugin start again with what the settings say.
    pub fn forget_sliders(&mut self, id: &str) {
        self.sliders.retain(|(plugin, _), _| plugin != id);
    }

    /// The field for a setting that is text.
    fn field(
        inputs: &mut HashMap<(String, String), Entity<InputState>>,
        id: &str,
        key: &str,
        is_secret: bool,
        text: String,
        window: &mut Window,
        cx: &mut Context<Desktop>,
    ) -> Entity<InputState> {
        let (id, key) = (id.to_owned(), key.to_owned());
        let field = inputs.entry((id.clone(), key.clone())).or_insert_with(|| {
            let input = cx.new(|cx| InputState::new(window, cx).masked(is_secret).default_value(text));
            cx.subscribe(&input, move |app, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value();
                    if let Err(e) = app.plugins.engine.set_setting(&id, &key, json!(text.as_ref())) {
                        app.notice = e.to_string();
                    }
                    cx.notify();
                }
            })
            .detach();
            input
        });
        field.clone()
    }

    /// Makes the fields for the settings of a plugin that are text.
    pub fn make_fields(&mut self, id: &str, window: &mut Window, cx: &mut Context<Desktop>) {
        let Some(plugin) = self.installed.iter().find(|plugin| plugin.manifest.id == id) else {
            return;
        };
        let values = self.engine.settings(id).unwrap_or_default();
        for setting in &plugin.manifest.settings {
            let is_secret = setting.kind == SettingKind::Secret;
            if is_secret || setting.kind == SettingKind::Text {
                let value = values.get(&setting.key).unwrap_or(&setting.default);
                let text = value.as_str().unwrap_or_default().to_owned();
                Self::field(&mut self.inputs, id, &setting.key, is_secret, text, window, cx);
            }
        }
    }

    pub fn input(&self, id: &str, key: &str) -> Option<&Entity<InputState>> {
        self.inputs.get(&(id.to_owned(), key.to_owned()))
    }

    pub fn installed(&self) -> &[PluginInfo] {
        &self.installed
    }

    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    pub fn render_page(&self, route: &str) {
        for (&id, (_, reg)) in &self.registrations {
            if matches!(reg,Registration::Page{route:r,..} if r == route) {
                self.engine.request_render(id, json!({"route":route}));
            }
        }
    }

    /// Name and route of every page that a plugin has put into the menu.
    pub fn pages(&self) -> impl Iterator<Item = (&str, &str)> {
        self.registrations.values().filter_map(|(_, reg)| match reg {
            Registration::NavItem { title, route, .. } => Some((title.as_str(), route.as_str())),
            _ => None,
        })
    }

    /// Whether `slot(name)` shows something besides buttons.
    pub fn has_blocks(&self, name: &str) -> bool {
        self.registrations.iter().any(|(id, (_, reg))| {
            let (items, node) = match reg {
                Registration::HomeSection { items, .. } if name == "home" => (items.as_ref(), None),
                Registration::Insert { selector, node, .. } if is_slot(selector, name) => (None, Some(node)),
                _ => return false,
            };
            match self.views.get(id) {
                Some(PluginView::Items(items)) => !items.is_empty(),
                Some(PluginView::Node(node)) => node.text.is_some() || !node.children.is_empty(),
                _ => {
                    items.is_some_and(|items| !items.is_empty())
                        || node.is_some_and(|node| node.text.is_some() || !node.children.is_empty())
                }
            }
        })
    }

    /// Whether the button of a plugin belongs into this slot for this title.
    fn has_button(&self, id: u64, name: &str, item: &jfc_core::api::Item) -> bool {
        let Some((
            _,
            Registration::MenuItem {
                place,
                types,
                conditional,
                ..
            },
        )) = self.registrations.get(&id)
        else {
            return false;
        };
        let is_visible = || {
            self.menus
                .get(&id)
                .is_some_and(|(key, visible)| *visible && *key == item.id)
        };
        matches!(
            (name, place),
            ("details", MenuPlace::Item) | ("player", MenuPlace::Player)
        ) && types.as_ref().is_none_or(|types| types.contains(&item.kind))
            && (!conditional || is_visible())
    }

    /// The number and the name of every button that plugins have in this slot for this title.
    pub fn buttons<'a>(&'a self, name: &'a str, item: &'a jfc_core::api::Item) -> impl Iterator<Item = (u64, &'a str)> {
        self.registrations.iter().filter_map(move |(&id, (_, reg))| match reg {
            Registration::MenuItem { title, .. } if self.has_button(id, name, item) => Some((id, title.as_str())),
            _ => None,
        })
    }

    pub fn press_button(&self, id: u64, item: &jfc_core::api::Item) {
        if let Some((_, Registration::MenuItem { on_click, .. })) = self.registrations.get(&id) {
            self.engine.invoke(*on_click, (*item.raw).clone());
        }
    }

    pub fn slot(&self, name: &str, item: Option<&jfc_core::api::Item>, cx: &mut Context<Desktop>) -> AnyElement {
        let mut container = div().flex().gap_2().when(name != "player", |v| v.flex_col());
        for (&id, (_, reg)) in &self.registrations {
            let initial = match reg {
                Registration::Insert { selector, node, .. } if is_slot(selector, name) => Some(node.as_ref()),
                Registration::HomeSection { .. } if name == "home" => None,
                Registration::Page { route, .. } if name.strip_prefix("page/") == Some(route.as_str()) => None,
                Registration::MenuItem { title, on_click, .. } => {
                    let Some(item) = item.filter(|item| self.has_button(id, name, item)) else {
                        continue;
                    };
                    let raw = item.raw.clone();
                    let handler = *on_click;
                    container = container.child(button(title.clone(), format!("menu-{id}")).on_click(cx.listener(
                        move |app, _, _, _| {
                            app.plugins.engine.invoke(handler, (*raw).clone());
                        },
                    )));
                    continue;
                }
                _ => continue,
            };
            let mut block = div().id(("plugin-slot", id as usize)).flex().flex_col().gap_2();
            let view = self.views.get(&id);
            if let Registration::HomeSection { title, .. } | Registration::Page { title, .. } = reg {
                if matches!(view,Some(PluginView::Items(items)) if items.is_empty()) {
                    continue;
                }
                block = block.child(title.clone());
            }
            if let Some(node) = match view {
                Some(PluginView::Node(n)) => Some(n.as_ref()),
                _ => initial,
            } {
                block = block.child(tree(node, id.to_string(), cx));
            }
            let items = match view {
                Some(PluginView::Items(items)) => Some(items),
                _ => {
                    if let Registration::HomeSection { items, .. } = reg {
                        items.as_ref()
                    } else {
                        None
                    }
                }
            };
            if let Some(items) = items {
                let mut row = div().flex().gap_2().flex_wrap();
                for (i, item) in items.iter().enumerate() {
                    let Some(item_id) = item["Id"].as_str().map(str::to_owned) else {
                        continue;
                    };
                    row = row.child(
                        button(
                            item["Name"].as_str().unwrap_or_default().to_owned(),
                            format!("plugin-item-{id}-{i}"),
                        )
                        .on_click(cx.listener(move |app, _, _, cx| app.open(item_id.clone(), cx))),
                    );
                }
                block = block.child(row);
            }
            container = container.child(block);
        }
        container.into_any_element()
    }

    pub fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn dialog_parts(&self) -> Option<DialogParts> {
        let Some((
            _,
            HostRequest::Dialog {
                title,
                text,
                body,
                buttons,
            },
            _,
        )) = &self.dialog
        else {
            return None;
        };
        let mut texts: Vec<_> = text.iter().cloned().collect();
        let mut pressed = Vec::new();
        if let Some(node) = body {
            read_node(node, &mut texts, &mut pressed);
        }
        let buttons = buttons.iter();
        pressed.extend(buttons.map(|button| (button.label.clone(), Pressed::Button(button.id.clone()))));
        Some(DialogParts {
            title: title.clone(),
            text: texts.join("\n"),
            pressed,
        })
    }

    /// Closes the dialog and tells the plugin which button it was.
    pub fn close_dialog(&mut self, button: Option<&str>) {
        if let Some((_, _, done)) = self.dialog.take() {
            done.resolve(match button {
                Some(id) => Content::Json(json!(id).to_string()),
                None => Content::Empty,
            });
        }
    }

    pub fn dialog(&self, cx: &mut Context<Desktop>) -> Option<AnyElement> {
        let panel = Part::Dialog
            .dress(div().rounded_lg().bg(panel(0x242424)))
            .id("plugin-dialog")
            .w(rems(30.))
            .max_w_full()
            .max_h(rems(30.))
            .overflow_y_scroll()
            .p_5()
            .flex()
            .flex_col()
            .gap_3();
        let overlay = div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x000000a0))
            .child(self.dialog_panel(panel, cx)?);
        Some(overlay.into_any_element())
    }

    /// Puts everything that the dialog has into the `panel`.
    pub fn dialog_panel(&self, panel: Stateful<Div>, cx: &mut Context<Desktop>) -> Option<Stateful<Div>> {
        let Some((
            _,
            HostRequest::Dialog {
                title,
                text,
                body,
                buttons,
            },
            _,
        )) = &self.dialog
        else {
            return None;
        };
        let mut panel = panel
            .child(headed(Part::DialogHeading, div(), title.clone()))
            .children(text.clone());
        if let Some(node) = body {
            panel = panel.child(tree(node, "dialog".into(), cx));
        }
        for choice in buttons {
            let id = choice.id.clone();
            panel = panel.child(
                button(choice.label.clone(), format!("dialog-{id}")).on_click(cx.listener(move |app, _, _, cx| {
                    app.plugins.close_dialog(Some(&id));
                    cx.notify();
                })),
            );
        }
        panel = panel.child(
            button(t!("Close"), "plugin-dialog-close").on_click(cx.listener(|app, _, _, cx| {
                app.plugins.close_dialog(None);
                cx.notify();
            })),
        );
        Some(panel)
    }
}

/// What a TV shows of the dialog of a plugin.
pub struct DialogParts {
    pub title: String,
    pub text: String,
    /// The names of what can be pressed besides "Close".
    pub pressed: Vec<(String, Pressed)>,
}

/// Something that can be pressed in a dialog.
#[derive(Clone)]
pub enum Pressed {
    /// The number of the handler and the title that it opens.
    Node(Option<u64>, Option<String>),
    Button(String),
}

fn opened_item(node: &Node) -> Option<String> {
    let route = || node.navigate.as_deref()?.strip_prefix("item/").map(str::to_owned);
    node.item_id.clone().or_else(route)
}

/// Collects the texts of a dialog and what can be pressed in it.
fn read_node(node: &Node, texts: &mut Vec<String>, pressed: &mut Vec<(String, Pressed)>) {
    let item = opened_item(node);
    if node.on_click.is_none() && item.is_none() {
        texts.extend(node.text.clone());
        for child in &node.children {
            read_node(child, texts, pressed);
        }
        return;
    }
    let mut own: Vec<_> = node.text.iter().cloned().collect();
    let mut inside = Vec::new();
    for child in &node.children {
        read_node(child, &mut own, &mut inside);
    }
    pressed.push((own.join(" "), Pressed::Node(node.on_click, item)));
    pressed.append(&mut inside);
}

/// Whether a plugin means this slot, by its name or by the element that Jellyfin Web has there.
fn is_slot(selector: &str, name: &str) -> bool {
    selector == name
        || matches!(
            (name, selector),
            ("home", "#homeTab") | ("details", ".detailPageContent") | ("player", ".videoOsdBottom")
        )
}

/// The number that a slider shows, without the noise of its small precision.
pub(super) fn shown_number(slider: &Entity<SliderState>, cx: &App) -> f64 {
    (f64::from(slider.read(cx).value().start()) * 1e6).round() / 1e6
}

fn button(label: impl Into<SharedString>, id: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex_none()
        .rounded_md()
        .bg(veil(0xffffff18))
        .hover(|v| accented(v, 0x0086b3))
        .cursor_pointer()
        .px_3()
        .py_1()
        .child(label.into())
}

fn tree(node: &Node, key: String, cx: &mut Context<Desktop>) -> AnyElement {
    let mut view = div()
        .id(SharedString::from(key.clone()))
        .flex_none()
        .flex()
        .gap_2()
        .when(node.tag != "row", |v| v.flex_col())
        .children(node.text.clone());
    let item = opened_item(node);
    let click = node.on_click;
    if click.is_some() || item.is_some() {
        view = view
            .rounded_md()
            .bg(veil(0xffffff18))
            .hover(|v| accented(v, 0x0086b3))
            .px_3()
            .py_1()
            .cursor_pointer()
            .on_click(cx.listener(move |app, _, _, cx| {
                cx.stop_propagation();
                if let Some(handler) = click {
                    app.plugins.engine.invoke(handler, Value::Null);
                }
                if let Some(item) = &item {
                    app.open(item.clone(), cx);
                }
            }));
    }
    for (i, child) in node.children.iter().enumerate() {
        view = view.child(tree(child, format!("{key}-{i}"), cx));
    }
    view.into_any_element()
}

fn fetch(request: HostRequest, client: Option<Client>) -> Result<Content, Box<dyn std::error::Error>> {
    match request {
        HostRequest::Api(api) => {
            let client = client.ok_or("Sign in to use the library")?;
            Ok(Content::Json(
                client
                    .request(
                        json!(api.method).as_str().unwrap(),
                        &api.path,
                        &api.query,
                        api.body.as_ref(),
                    )?
                    .to_string(),
            ))
        }
        HostRequest::Http(http) => {
            if !http.allows(&http.url) {
                return Err("Host is not allowed".into());
            }
            let agent = ureq::Agent::config_builder()
                .tls_config(jfc_core::api::tls_config())
                .timeout_global(Some(Duration::from_millis(http.timeout_ms)))
                .http_status_as_error(false)
                .max_redirects(0)
                .build()
                .new_agent();
            let mut request = ureq::http::Request::builder()
                .uri(&http.url)
                .method(json!(http.method).as_str().unwrap());
            for (key, value) in http.headers {
                if ![
                    "host",
                    "content-length",
                    "transfer-encoding",
                    "connection",
                    "proxy-authorization",
                ]
                .iter()
                .any(|name| key.eq_ignore_ascii_case(name))
                {
                    request = request.header(key, value);
                }
            }
            let mut response = agent.run(request.body(http.body.unwrap_or_default())?)?;
            let headers = response
                .headers()
                .iter()
                .filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.into())))
                .collect();
            Ok(Content::Http(HttpResponse {
                status: response.status().as_u16(),
                headers,
                body: response
                    .body_mut()
                    .with_config()
                    .limit(http.max_bytes as u64)
                    .read_to_vec()?,
            }))
        }
        _ => Err("Unsupported request".into()),
    }
}

impl Desktop {
    pub(super) fn press_in_dialog(&mut self, pressed: &Pressed, cx: &mut Context<Self>) {
        match pressed {
            Pressed::Button(id) => self.plugins.close_dialog(Some(id)),
            Pressed::Node(handler, item) => {
                if let Some(handler) = handler {
                    self.plugins.engine.invoke(*handler, Value::Null);
                }
                if let Some(item) = item {
                    self.plugins.close_dialog(None);
                    self.open(item.clone(), cx);
                }
            }
        }
    }

    /// Starts or stops a plugin and remembers it, with the permissions that the user has seen.
    pub(super) fn enable_plugin(&mut self, id: &str, is_on: bool) {
        if !is_on {
            self.plugins.engine.disable(id);
        } else if let Err(e) = self.plugins.engine.enable(id) {
            self.notice = e.to_string();
            return;
        }
        let info = self.plugins.installed.iter().find(|p| p.manifest.id == id);
        let permissions = info.map(|p| json!(p.manifest.permissions));
        self.store.update(|s| {
            let record = s.plugins.entry(id.to_owned()).or_default();
            record.enabled = is_on;
            record
                .settings
                .extend(permissions.map(|list| ("permissions".to_owned(), list)));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Pressed, read_node, works_here};

    #[test]
    fn only_android_goes_without_the_plugin_for_discord() {
        assert!(works_here("discord", false) && !works_here("discord", true));
        assert!(works_here("jellysleep", true));
    }

    #[test]
    fn a_dialog_becomes_a_text_and_lines() {
        let node = serde_json::json!({
            "tag": "column", "children": [
                {"tag": "text", "text": "Two seasons"},
                {"tag": "row", "onClick": 7, "children": [{"tag": "text", "text": "Season"}, {"tag": "text", "text": "One"}]},
                {"tag": "row", "text": "The Ferry", "itemId": "abc"},
                {"tag": "row", "text": "Low Tide", "navigate": "item/def"},
                {"tag": "text", "text": "Nothing else"}
            ]
        });
        let (mut texts, mut pressed) = (Vec::new(), Vec::new());
        read_node(&serde_json::from_value(node).unwrap(), &mut texts, &mut pressed);
        assert_eq!(texts, ["Two seasons", "Nothing else"]);
        let shown = pressed.iter().map(|(name, pressed)| match pressed {
            Pressed::Node(handler, item) => format!("{name} {handler:?} {item:?}"),
            Pressed::Button(id) => id.clone(),
        });
        let expected = [
            "Season One Some(7) None",
            r#"The Ferry None Some("abc")"#,
            r#"Low Tide None Some("def")"#,
        ];
        assert_eq!(shown.collect::<Vec<_>>(), expected);
    }
}
