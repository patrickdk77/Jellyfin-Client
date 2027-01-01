//! The media controls of the system. They show what plays, and they bring the media keys of a keyboard or a headset. The
//! player has them, or the device that the app controls while nothing plays here. The system knows the app by one name,
//! so the old ones have to go before there are new ones.

use super::{Arc, Client, Duration, Instant, Item, Window, cache};
use gpui_kit::Image;
#[cfg(windows)]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection,
};
use std::path::{Path, PathBuf};

/// The name on the bus of Linux.
const NAME: &str = "jellyfin-client";

pub(super) struct MediaKeys {
    controls: Option<MediaControls>,
    pub(super) events: flume::Receiver<MediaControlEvent>,
    reported: Option<(Instant, bool)>,
}

impl MediaKeys {
    pub(super) fn new(_window: &Window) -> Self {
        let (tx, events) = flume::unbounded();
        #[cfg(target_os = "android")]
        super::mobile::listen_to_media_keys(tx.clone());
        #[cfg(target_os = "linux")]
        let name = free_name();
        #[cfg(not(target_os = "linux"))]
        let name = Some(NAME.to_owned());
        let controls = name.and_then(|name| {
            let mut controls = MediaControls::new(PlatformConfig {
                display_name: "Kasafin",
                dbus_name: &name,
                #[cfg(windows)]
                hwnd: match HasWindowHandle::window_handle(_window).map(|handle| handle.as_raw()) {
                    Ok(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get() as _),
                    _ => None,
                },
                #[cfg(not(windows))]
                hwnd: None,
            })
            .ok()?;
            let send = move |event| {
                let _ = tx.send(event);
            };
            controls.attach(send).ok()?;
            Some(controls)
        });
        Self {
            controls,
            events,
            reported: None,
        }
    }

    pub(super) fn show_title(&mut self, item: &Item, picture: &Path) {
        let Some(controls) = &mut self.controls else { return };
        let picture = if cfg!(windows) {
            Some(format!("file://{}", picture.display()))
        } else {
            url::Url::from_file_path(picture).ok().map(String::from)
        };
        let _ = controls.set_metadata(MediaMetadata {
            title: Some(&item.name),
            album: Some(item.album.as_deref().unwrap_or_default()),
            artist: Some(&match &item.series_name {
                Some(series) => series.clone(),
                None => item.artists.join(", "),
            }),
            cover_url: picture.as_deref(),
            duration: item.run_time_ticks.map(|t| Duration::from_micros(t.max(0) as u64 / 10)),
        });
    }

    /// Says how far it is, once a second. The `volume` goes up to 100.
    pub(super) fn show_position(&mut self, position: f64, is_paused: bool, _volume: f64) {
        let is_known = |(at, was_paused): (Instant, bool)| was_paused == is_paused && at.elapsed().as_secs() < 1;
        let Some(controls) = self.controls.as_mut().filter(|_| !self.reported.is_some_and(is_known)) else {
            return;
        };
        self.reported = Some((Instant::now(), is_paused));
        let progress = Some(MediaPosition(Duration::from_secs_f64(position.max(0.))));
        let _ = controls.set_playback(if is_paused {
            MediaPlayback::Paused { progress }
        } else {
            MediaPlayback::Playing { progress }
        });
        #[cfg(target_os = "linux")]
        let _ = controls.set_volume(_volume / 100.);
    }
}

impl Drop for MediaKeys {
    fn drop(&mut self) {
        // On macOS `souvlaki` only gives the keys back and leaves the title there.
        if let Some(controls) = &mut self.controls {
            let _ = controls.set_playback(MediaPlayback::Stopped);
        }
    }
}

/// The name for the controls on the bus. `souvlaki` would take the usual one away from another window of the app, so this
/// one adds its process then, as the MPRIS specification asks for. `None` without a bus, or if it does not answer.
#[cfg(target_os = "linux")]
fn free_name() -> Option<String> {
    use zbus::{blocking::Connection, blocking::fdo::DBusProxy, names::BusName};
    let (tx, answer) = flume::bounded(1);
    std::thread::spawn(move || {
        let ask = || -> zbus::Result<bool> {
            let bus = DBusProxy::new(&Connection::session()?)?;
            let name = BusName::try_from(format!("org.mpris.MediaPlayer2.{NAME}"))?;
            let owner = || bus.get_connection_unix_process_id(name.clone()).ok();
            let own = Some(std::process::id());
            // Controls of this window that have just gone can still have it for a moment.
            for _ in 0..20 {
                if owner() != own {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(owner().is_some())
        };
        let _ = tx.send(ask());
    });
    let is_taken = answer.recv_timeout(Duration::from_millis(300)).ok()?.ok()?;
    Some(if is_taken {
        format!("{NAME}.instance{}", std::process::id())
    } else {
        NAME.to_owned()
    })
}

/// The key of the player that does the same.
pub(super) fn key_of(event: &MediaControlEvent, is_paused: bool) -> Option<&'static str> {
    match event {
        MediaControlEvent::Play if is_paused => Some("space"),
        MediaControlEvent::Pause if !is_paused => Some("space"),
        MediaControlEvent::Toggle => Some("space"),
        MediaControlEvent::Next => Some("next"),
        MediaControlEvent::Previous => Some("previous"),
        MediaControlEvent::Stop => Some("stop"),
        MediaControlEvent::Seek(SeekDirection::Forward) => Some("right"),
        MediaControlEvent::Seek(SeekDirection::Backward) => Some("left"),
        _ => None,
    }
}

/// The picture of a title and its file, or the file with the icon of the app.
pub(super) fn picture(cache: &Path, client: &Client, url: Option<String>) -> (Option<Arc<Image>>, PathBuf) {
    let image = url.as_ref().and_then(|url| cache::artwork(cache, client, url));
    let path = match url {
        Some(url) if image.is_some() => cache::artwork_path(cache, &url),
        _ => icon(cache),
    };
    (image, path)
}

/// The file with the icon of the app.
pub(super) fn icon(cache: &Path) -> PathBuf {
    let path = cache.join("kasafin.png");
    if !path.exists() {
        let _ = cache::write(&path, include_bytes!("../assets/kasafin.png"));
    }
    path
}
