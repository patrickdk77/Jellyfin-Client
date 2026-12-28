use super::*;

const ICON: &[u8] = include_bytes!("../assets/kasafin.png");

pub(super) enum Event {
    Show,
    Play,
    Exit,
    #[cfg(target_os = "linux")]
    Available(bool),
}

pub(super) struct Hidden {
    lock: std::fs::File,
    quiet: bool,
}

pub(super) fn show_running(dir: &std::path::Path) -> bool {
    let path = dir.join("hidden");
    std::fs::File::open(&path).is_ok_and(|file| matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
        && std::fs::remove_file(path).is_ok()
}

#[cfg(target_os = "macos")]
pub(super) static REOPENED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(not(target_os = "linux"))]
pub(super) struct Tray {
    _icon: tray_icon::TrayIcon,
    show: tray_icon::menu::MenuItem,
    play: tray_icon::menu::MenuItem,
    exit: tray_icon::menu::MenuItem,
    paused: Option<bool>,
    available: bool,
}

#[cfg(not(target_os = "linux"))]
impl Tray {
    fn new(window: &Window) -> Result<Self, Box<dyn std::error::Error>> {
        use tray_icon::{
            Icon, TrayIconBuilder,
            menu::{Menu, MenuItem},
        };
        let side = if cfg!(windows) {
            (16. * window.scale_factor()).round() as u32
        } else {
            64
        };
        let image = ::image::load_from_memory(ICON)?.resize(side, side, ::image::imageops::FilterType::Lanczos3);
        let show = MenuItem::new(t!("Show"), true, None);
        let play = MenuItem::new(t!("Play"), false, None);
        let exit = MenuItem::new(t!("Exit"), true, None);
        let icon = TrayIconBuilder::new()
            .with_tooltip("Kasafin")
            .with_icon(Icon::from_rgba(image.into_rgba8().into_raw(), side, side)?)
            .with_menu(Box::new(Menu::with_items(&[&show, &play, &exit])?))
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .build()?;
        Ok(Self {
            _icon: icon,
            show,
            play,
            exit,
            paused: None,
            available: true,
        })
    }

    fn events(&self) -> Vec<Event> {
        use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent, menu::MenuEvent};
        let mut events = Vec::new();
        for event in TrayIconEvent::receiver().try_iter() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
                && cfg!(windows)
            {
                events.push(Event::Show);
            }
        }
        for event in MenuEvent::receiver().try_iter() {
            if event.id == self.show.id() {
                events.push(Event::Show);
            } else if event.id == self.play.id() {
                events.push(Event::Play);
            } else if event.id == self.exit.id() {
                events.push(Event::Exit);
            }
        }
        #[cfg(target_os = "macos")]
        if REOPENED.swap(false, std::sync::atomic::Ordering::Relaxed) {
            events.push(Event::Show);
        }
        events
    }

    fn update(&mut self, paused: Option<bool>) {
        if self.paused != paused {
            self.paused = paused;
            self.play
                .set_text(if paused == Some(false) { t!("Pause") } else { t!("Play") });
            self.play.set_enabled(paused.is_some());
        }
    }
}

#[cfg(target_os = "linux")]
struct Item {
    icon: ksni::Icon,
    paused: Option<bool>,
    events: flume::Sender<Event>,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for Item {
    fn id(&self) -> String {
        "jellyfin-client".into()
    }

    fn title(&self) -> String {
        "Kasafin".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.icon.clone()]
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.events.send(Event::Show);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: t!("Show").into(),
                activate: Box::new(|item: &mut Self| drop(item.events.send(Event::Show))),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: if self.paused == Some(false) {
                    t!("Pause")
                } else {
                    t!("Play")
                }
                .into(),
                enabled: self.paused.is_some(),
                activate: Box::new(|item: &mut Self| drop(item.events.send(Event::Play))),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: t!("Exit").into(),
                activate: Box::new(|item: &mut Self| drop(item.events.send(Event::Exit))),
                ..Default::default()
            }
            .into(),
        ]
    }

    fn watcher_online(&self) {
        let _ = self.events.send(Event::Available(true));
    }

    fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
        self.events.send(Event::Available(false)).is_ok()
    }
}

#[cfg(target_os = "linux")]
pub(super) struct Tray {
    handle: ksni::blocking::Handle<Item>,
    events: flume::Receiver<Event>,
    paused: Option<bool>,
    available: bool,
}

#[cfg(target_os = "linux")]
impl Tray {
    fn new(_window: &Window) -> Result<Self, Box<dyn std::error::Error>> {
        use ksni::blocking::TrayMethods;
        let image = ::image::load_from_memory(ICON)?.resize(64, 64, ::image::imageops::FilterType::Lanczos3);
        let mut data = image.into_rgba8().into_raw();
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel.rotate_right(1);
        }
        let (sender, events) = flume::unbounded();
        let item = Item {
            icon: ksni::Icon {
                width: 64,
                height: 64,
                data,
            },
            paused: None,
            events: sender,
        };
        Ok(Self {
            handle: item
                .assume_sni_available(true)
                .disable_dbus_name(std::path::Path::new("/.flatpak-info").exists())
                .spawn()?,
            events,
            paused: None,
            available: true,
        })
    }

    fn events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    fn update(&mut self, paused: Option<bool>) {
        if self.paused != paused {
            self.paused = paused;
            self.handle.update(|item| item.paused = paused);
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for Tray {
    fn drop(&mut self) {
        self.handle.shutdown().wait();
    }
}

impl Desktop {
    pub(super) fn close_to_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.tray.as_ref().is_some_and(|tray| tray.available) {
            return false;
        }
        let Ok(lock) = std::fs::File::create(self.store.dir().join("hidden")) else {
            return false;
        };
        let _ = lock.try_lock();
        if let Some(video) = self.video.as_mut().filter(|video| video.showing_video()) {
            video.key("space", window);
        }
        self.maximize = window.is_maximized();
        self.hidden = Some(Hidden { lock, quiet: false });
        window::set_shown(window, false, cx);
        true
    }

    pub(super) fn show_from_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(hidden) = self.hidden.take() {
            drop(hidden.lock);
            let _ = std::fs::remove_file(self.store.dir().join("hidden"));
            window::set_shown(window, true, cx);
            self.bounds = None;
            self.on_top = false;
        }
        cx.activate(true);
        window.activate_window();
        cx.notify();
    }

    pub(super) fn tray_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on = self.store.get().ui.close_to_tray && window::can_control(window);
        if on != self.tray.is_some() {
            self.tray = None;
            if on {
                match Tray::new(window) {
                    Ok(tray) => self.tray = Some(tray),
                    Err(e) => {
                        self.store.update(|s| s.ui.close_to_tray = false);
                        self.notice = t!("The tray icon could not be added: %{error}", error = e);
                        cx.notify();
                    }
                }
            }
        }
        let Some(tray) = &mut self.tray else { return };
        tray.update(self.video.as_ref().and_then(|video| {
            let state = video.player.state();
            state.loaded.then_some(state.paused)
        }));
        for event in tray.events() {
            match event {
                Event::Show => self.show_from_tray(window, cx),
                Event::Play => {
                    if let Some(video) = &mut self.video {
                        video.key("space", window);
                        cx.notify();
                    }
                }
                Event::Exit => window.remove_window(),
                #[cfg(target_os = "linux")]
                Event::Available(available) => {
                    if let Some(tray) = &mut self.tray {
                        tray.available = available;
                    }
                    if !available {
                        self.notice = t!("This desktop has no system tray").into();
                        if self.hidden.is_some() {
                            self.show_from_tray(window, cx);
                        }
                        cx.notify();
                    }
                }
            }
        }
        let showing = self
            .video
            .as_ref()
            .is_some_and(|video| video.showing_video() && video.player.state().loaded);
        if let Some(hidden) = &mut self.hidden {
            hidden.quiet |= !showing;
            if showing && hidden.quiet || !self.store.dir().join("hidden").exists() {
                self.show_from_tray(window, cx);
            }
        }
    }
}
