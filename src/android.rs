use super::{keys::Typing, playback::Song, sound::News};
use ::jni::{
    jni_sig, jni_str,
    objects::{Global, JObject, JValue, JValueOwned},
    signature::MethodSignature,
    strings::JNIStr,
};
use android_activity::ndk::configuration::UiModeType;
use android_activity::{AndroidApp, WindowManagerFlags};
use gpui_kit::{
    App, Application, Pixels, Size, Window, component::Theme, component::theme::ThemeToken, px, transparent_black,
};
use gpui_mobile::{
    android::{
        jni,
        window::{set_hidden_without_focus, set_logical_width},
    },
    packages::url_launcher,
};
use jfc_core::mpv::Player;
use jfc_text::t;
use souvlaki::{MediaControlEvent, MediaPosition};
use std::collections::VecDeque;
use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("jellyfin-client"),
    );
    jni::install_panic_hook();
    jni::init_platform(&app);
    if is_tv() {
        // More than the 960 that Android gives a TV, because its viewers want to see more at once.
        set_logical_width(1130.);
        // A TV shows one app at a time, so what takes the focus is in front of the video.
        set_hidden_without_focus();
    }
    let files = app.internal_data_path();
    if let Some(dir) = &files {
        unsafe { std::env::set_var("JELLYFIN_CLIENT_DIR", dir) };
    }
    unsafe { std::env::set_var("SSL_CERT_DIR", "/system/etc/security/cacerts") };
    if let Err(error) = jni::with_env(|env| {
        let activity = jni::activity(env)?;
        rustls_platform_verifier::android::init_with_env(env, activity).map_err(|e| e.to_string())
    }) {
        log::error!("Secure connections are unavailable: {error}");
    }
    let hardware = unsafe {
        libloading::Library::new("libavcodec.so").and_then(|codec| {
            let set = codec.get::<unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int>(b"av_jni_set_java_vm")?;
            set(jni::java_vm(), std::ptr::null_mut());
            std::mem::forget(codec);
            Ok(())
        })
    };
    if let Err(error) = hardware {
        log::error!("Hardware decoding is unavailable: {error}");
    }
    // Android has both folders next to each other.
    if let Some(cache) = files.map(|dir| dir.with_file_name("cache")) {
        std::thread::spawn(move || super::manage::forget_picked(&cache));
    }
    let platform = jni::shared_platform().expect("the platform was just set up");
    super::run(Application::with_platform(platform.into_rc()));
}

/// Android TV reports the UI mode of a television. Amazon names the feature of Fire TV as the way to tell.
pub(super) fn is_tv() -> bool {
    static IS_TV: LazyLock<bool> = LazyLock::new(|| {
        jni::android_app().is_some_and(|app| app.config().ui_mode_type() == UiModeType::Television)
            || jni::has_system_feature("amazon.hardware.fire_tv")
    });
    *IS_TV
}

/// The button of the keyboard that goes on arrives as the key "enter".
pub(super) fn set_keyboard(typing: Typing) {
    use gpui_mobile::KeyboardType;
    let keyboard = if typing.is_address {
        KeyboardType::URL
    } else {
        KeyboardType::Default
    };
    gpui_mobile::set_keyboard_input(keyboard, typing.is_secret, typing.action);
}

/// Whether the link is open now.
pub(super) fn open_url(url: &str) -> bool {
    url_launcher::launch_url(url).unwrap_or(false)
}

static HAS_BROWSER: AtomicBool = AtomicBool::new(false);
static HAS_24_HOURS: AtomicBool = AtomicBool::new(true);

/// Asks for what the user can change while the app is away.
pub(super) fn ask_system() {
    let has_browser = url_launcher::can_launch_url("https://example.com").unwrap_or(false);
    HAS_BROWSER.store(has_browser, Ordering::Relaxed);
    let has_24_hours = jni::with_env(|env| {
        let activity = jni::activity(env)?;
        let answer = env.call_static_method(
            jni_str!("android/text/format/DateFormat"),
            jni_str!("is24HourFormat"),
            jni_sig!("(Landroid/content/Context;)Z"),
            &[JValue::Object(&activity)],
        );
        answer.and_then(|answer| answer.z()).map_err(|error| {
            env.exception_clear();
            error.to_string()
        })
    });
    HAS_24_HOURS.store(has_24_hours.unwrap_or(true), Ordering::Relaxed);
    find_places();
}

/// The user can have chosen another language.
static IS_CONFIGURED: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
extern "C" fn Java_io_github_thororen1234_jellyfin_MainActivity_configurationChanged(_: *mut c_void, _: *mut c_void) {
    IS_CONFIGURED.store(true, Ordering::Relaxed);
}

/// Whether the configuration of Android is another one since the last call.
pub(super) fn is_configured() -> bool {
    IS_CONFIGURED.swap(false, Ordering::Relaxed)
}

/// The languages of the device, or the one that the user has chosen for this app in the settings of Android.
pub(super) fn languages() -> Vec<String> {
    let tags = jni::with_env(|env| {
        let list = env.call_static_method(
            jni_str!("android/os/LocaleList"),
            jni_str!("getAdjustedDefault"),
            jni_sig!("()Landroid/os/LocaleList;"),
            &[],
        );
        let tags = list.and_then(|list| list.l()).and_then(|list| {
            let name = jni_str!("toLanguageTags");
            env.call_method(&list, name, jni_sig!("()Ljava/lang/String;"), &[])?.l()
        });
        tags.map(|tags| jni::get_string(env, &tags)).map_err(|error| {
            env.exception_clear();
            error.to_string()
        })
    });
    tags.unwrap_or_default().split(',').map(str::to_owned).collect()
}

/// Most TVs have no browser.
pub(super) fn has_browser() -> bool {
    HAS_BROWSER.load(Ordering::Relaxed)
}

/// Gives a file to the download manager of Android, which saves it in the public folder Downloads and shows how far
/// it is. False if it has the file already. `authorization` is empty for another host than the server.
pub(super) fn download(address: &str, authorization: &str, name: &str) -> Result<bool, String> {
    jni::with_env(|env| {
        let activity = jni::activity(env)?;
        let started = [address, authorization, name]
            .into_iter()
            .map(|text| env.new_string(text))
            .collect::<Result<Vec<_>, _>>()
            .and_then(|texts| {
                let texts: Vec<_> = texts.iter().map(|text| JValue::Object(text)).collect();
                env.call_method(
                    &activity,
                    jni_str!("download"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Z"),
                    &texts,
                )
            });
        started.and_then(|started| started.z()).map_err(|error| {
            env.exception_clear();
            error.to_string()
        })
    })
}

/// Before Android 10 an app needs a permission to save a file in the public folder.
pub(super) fn can_download() -> bool {
    !is_tv() && AndroidApp::sdk_version() >= 29
}

/// Whether the network costs money. None without one.
pub(super) fn has_free_network() -> Option<bool> {
    let cost = ask(jni_str!("networkCost"), jni_sig!("()I"), &[], |cost| cost.i())?;
    (cost >= 0).then_some(cost == 0)
}

static PLACES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// The disks where downloads can be besides the device itself, by the folder of the app on them.
pub(super) fn download_places() -> Vec<(String, String)> {
    PLACES.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn find_places() {
    let text = jni::with_env(|env| {
        let activity = jni::activity(env)?;
        let signature = jni_sig!("()Ljava/lang/String;");
        let text = env.call_method(&activity, jni_str!("downloadPlaces"), signature, &[]);
        let text = text.and_then(|text| {
            let text = text.l()?;
            env.cast_local::<::jni::objects::JString>(text)?.try_to_string(env)
        });
        text.map_err(|error| {
            env.exception_clear();
            error.to_string()
        })
    });
    let text = text.unwrap_or_default();
    let lines: Vec<_> = text.lines().collect();
    let (places, _) = lines.as_chunks();
    let places = places
        .iter()
        .map(|[folder, name]| ((*folder).to_owned(), (*name).to_owned()));
    *PLACES.lock().unwrap_or_else(PoisonError::into_inner) = places.collect();
}

/// Android asks the user once whether the app may show notifications.
pub(super) fn ask_for_notices() {
    call(jni_str!("askForNotices"), jni_sig!("()V"), &[]);
}

fn with_texts(name: &JNIStr, signature: MethodSignature, texts: &[&str], more: &[JValue]) {
    let done = jni::with_env(|env| {
        let activity = jni::activity(env)?;
        let texts = texts
            .iter()
            .map(|text| env.new_string(text))
            .collect::<Result<Vec<_>, _>>();
        let done = texts.and_then(|texts| {
            let mut all: Vec<_> = texts.iter().map(|text| JValue::Object(text)).collect();
            all.extend_from_slice(more);
            env.call_method(&activity, name, signature, &all).map(drop)
        });
        done.map_err(|error| {
            env.exception_clear();
            error.to_string()
        })
    });
    if let Err(error) = done {
        log::error!("The activity could not do that: {error}");
    }
}

/// Shows how far the downloads are, and keeps the app running for them. `percent` is -1 if nobody knows.
pub(super) fn show_downloads(title: &str, text: &str, percent: i32, only_free: bool) {
    with_texts(
        jni_str!("showDownloads"),
        jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;IZ)V"),
        &[t!("Downloads"), title, text, t!("Stop")],
        &[JValue::Int(percent), JValue::Bool(only_free)],
    );
}

/// Nothing loads any more. An empty title shows nothing.
pub(super) fn end_downloads(title: &str, text: &str) {
    with_texts(
        jni_str!("endDownloads"),
        jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
        &[title, text],
        &[],
    );
}

/// The user has pressed "Stop" in the notification.
pub(super) static IS_STOPPED: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
unsafe extern "C" fn Java_io_github_thororen1234_jellyfin_DownloadJob_stopDownloads(
    _env: *mut c_void,
    _class: *mut c_void,
) {
    IS_STOPPED.store(true, Ordering::Release);
}

/// Whether the clock of the device shows 20:42 and not 8:42 PM.
pub(super) fn has_24_hours() -> bool {
    HAS_24_HOURS.load(Ordering::Relaxed)
}

/// The screen stays on as long as one of these exists.
pub(super) struct Awake;

static AWAKE: AtomicUsize = AtomicUsize::new(0);

impl Drop for Awake {
    fn drop(&mut self) {
        if AWAKE.fetch_sub(1, Ordering::Relaxed) == 1
            && let Some(app) = jni::android_app()
        {
            app.set_window_flags(WindowManagerFlags::empty(), WindowManagerFlags::KEEP_SCREEN_ON);
        }
    }
}

pub(super) fn stay_awake(_: bool) -> Awake {
    if AWAKE.fetch_add(1, Ordering::Relaxed) == 0
        && let Some(app) = jni::android_app()
    {
        app.set_window_flags(WindowManagerFlags::KEEP_SCREEN_ON, WindowManagerFlags::empty());
    }
    Awake
}

/// What Android has said about the sound since the app has asked for it.
static NEWS: Mutex<VecDeque<News>> = Mutex::new(VecDeque::new());

fn news() -> MutexGuard<'static, VecDeque<News>> {
    NEWS.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn sound_news() -> Option<News> {
    news().pop_front()
}

/// Asks the other apps to be quiet, or lets them play again. After a short sound they go on by themselves.
pub(super) fn take_sound(wanted: bool, is_short: bool) {
    news().clear();
    let wanted = [JValue::Bool(wanted), JValue::Bool(is_short)];
    call(jni_str!("takeSound"), jni_sig!("(ZZ)V"), &wanted);
}

#[unsafe(no_mangle)]
unsafe extern "C" fn Java_io_github_thororen1234_jellyfin_MainActivity_soundChanged(
    _env: *mut c_void,
    _class: *mut c_void,
    change: c_int,
) {
    // The other values are messages for which Android makes the sound of the app quieter by itself.
    let change = match change {
        1 => News::Back,
        -1 => News::Gone,
        -2 => News::Lent,
        _ => return,
    };
    news().push_back(change);
}

/// Where the keys of the notification, the lock screen and a headset go.
static MEDIA_KEYS: Mutex<Option<flume::Sender<MediaControlEvent>>> = Mutex::new(None);

pub(super) fn listen_to_media_keys(keys: flume::Sender<MediaControlEvent>) {
    *MEDIA_KEYS.lock().unwrap_or_else(PoisonError::into_inner) = Some(keys);
}

/// `key` is one of the numbers in `PlaybackService`, and `position` is in milliseconds.
#[unsafe(no_mangle)]
unsafe extern "C" fn Java_io_github_thororen1234_jellyfin_PlaybackService_pressed(
    _env: *mut c_void,
    _class: *mut c_void,
    key: c_int,
    position: i64,
) {
    let position = std::time::Duration::from_millis(position.max(0) as u64);
    let key = match key {
        0 => MediaControlEvent::Play,
        1 => MediaControlEvent::Pause,
        2 => MediaControlEvent::Next,
        3 => MediaControlEvent::Previous,
        4 => MediaControlEvent::Stop,
        _ => MediaControlEvent::SetPosition(MediaPosition(position)),
    };
    if let Some(keys) = &*MEDIA_KEYS.lock().unwrap_or_else(PoisonError::into_inner) {
        let _ = keys.send(key);
    }
}

/// Shows a song in the notification and on the lock screen, and keeps the app running for it. False if Android does not
/// allow that now.
pub(super) fn show_playback(song: &Song, position: f64) -> bool {
    let Song {
        title,
        artist,
        album,
        cover,
        ..
    } = song;
    let names = [t!("Playback"), t!("Previous"), t!("Pause"), t!("Play"), t!("Next")];
    let texts: Vec<_> = [title, artist, album, cover]
        .into_iter()
        .map(String::as_str)
        .chain(names)
        .collect();
    let shown = jni::with_env(|env| {
        let activity = jni::activity(env)?;
        let texts = texts
            .iter()
            .map(|text| env.new_string(text))
            .collect::<Result<Vec<_>, _>>();
        let shown = texts.and_then(|texts| {
            let mut all: Vec<_> = texts.iter().map(|text| JValue::Object(text)).collect();
            all.extend([
                JValue::Long((song.length * 1000.) as i64),
                JValue::Long((position * 1000.) as i64),
                JValue::Float(song.speed as f32),
                JValue::Bool(song.is_playing),
                JValue::Bool(song.has_previous),
                JValue::Bool(song.has_next),
            ]);
            let signature = jni_sig!(
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;JJFZZZ)Z"
            );
            env.call_method(&activity, jni_str!("showPlayback"), signature, &all)?.z()
        });
        shown.map_err(|error| {
            env.exception_clear();
            error.to_string()
        })
    });
    shown
        .inspect_err(|error| log::error!("The song is not shown: {error}"))
        .unwrap_or(false)
}

pub(super) fn end_playback() {
    call(jni_str!("endPlayback"), jni_sig!("()V"), &[]);
}

/// The names that Android has for `ActivityInfo.screenOrientation`.
const ORIENTATION_UNSPECIFIED: c_int = -1;
const ORIENTATION_PORTRAIT: c_int = 1;
const ORIENTATION_SENSOR_LANDSCAPE: c_int = 6;

/// What the surface behind the window belongs to.
struct Layer {
    player: Player,
    surface: Global<JObject<'static>>,
    /// The video output of mpv that draws into it.
    output: &'static str,
}

static LAYER: Mutex<Option<Layer>> = Mutex::new(None);

fn layer() -> MutexGuard<'static, Option<Layer>> {
    LAYER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The hardware decoder writes into the surface. mpv draws nothing on it.
pub(super) const DIRECT: &str = "mediacodec_embed";
/// mpv draws on the surface with OpenGL ES.
pub(super) const DRAWN: &str = "gpu";

/// The size of the surface and how far its middle is below the one of the window, in pixels.
#[derive(Clone, Copy, PartialEq)]
struct Place {
    size: Size<i32>,
    shift: i32,
}

/// A surface behind the window that shows the video.
pub(super) struct VideoLayer {
    shown: Option<(Place, ThemeToken)>,
}

impl VideoLayer {
    /// Asks for the surface at once, so that it is there before the first frame.
    pub(super) fn new(player: &Player, window: &Window, cx: &mut App) -> Self {
        *layer() = Some(Layer {
            player: player.clone(),
            surface: Global::null(),
            output: DIRECT,
        });
        set_high_frame_rate(false);
        let mut layer = Self { shown: None };
        layer.show(window.viewport_size(), px(0.), window, cx);
        layer
    }

    pub(super) fn output(&self) -> &'static str {
        layer().as_ref().map_or(DIRECT, |layer| layer.output)
    }

    /// A decoder cannot take over a surface that OpenGL ES has used, so the new output gets a new one.
    pub(super) fn set_output(&mut self, output: &'static str) {
        if self.output() == output {
            return;
        }
        if let Some(layer) = layer().as_mut() {
            layer.output = output;
        }
        if let Some((place, _)) = &self.shown {
            call(jni_str!("hideVideo"), jni_sig!("()V"), &[]);
            show_video(*place);
        }
    }

    pub(super) fn show(&mut self, size: Size<Pixels>, shift: Pixels, window: &Window, cx: &mut App) {
        let pixels = |side: Pixels| (f32::from(side) * window.scale_factor()).round() as i32;
        let place = Place {
            size: size.map(pixels),
            shift: pixels(shift),
        };
        let background = match &self.shown {
            Some((shown, _)) if *shown == place => return,
            Some((_, background)) => *background,
            None => {
                let window = &mut Theme::global_mut(cx).tokens.background;
                std::mem::replace(window, transparent_black().into())
            }
        };
        self.shown = Some((place, background));
        show_video(place);
    }

    pub(super) fn hide(&mut self, cx: &mut App) {
        if let Some((_, background)) = self.shown.take() {
            Theme::global_mut(cx).tokens.background = background;
            call(jni_str!("hideVideo"), jni_sig!("()V"), &[]);
        }
    }
}

impl Drop for VideoLayer {
    fn drop(&mut self) {
        if let Some(Layer {
            player,
            surface: _surface,
            ..
        }) = layer().take()
        {
            player.set_window(None);
        }
        set_high_frame_rate(true);
    }
}

fn set_high_frame_rate(wanted: bool) {
    if let Some(window) = jni::platform().and_then(|platform| platform.primary_window()) {
        window.set_high_frame_rate(wanted);
    }
}

fn show_video(place: Place) {
    let place = [place.size.width, place.size.height, place.shift].map(JValue::Int);
    call(jni_str!("showVideo"), jni_sig!("(III)V"), &place);
}

/// Calls a method of the activity.
fn ask<T>(
    name: &JNIStr,
    signature: MethodSignature,
    arguments: &[JValue],
    answer: impl FnOnce(JValueOwned) -> ::jni::errors::Result<T>,
) -> Option<T> {
    let done = jni::with_env(|env| {
        let activity = jni::activity(env)?;
        let done = env.call_method(&activity, name, signature, arguments).and_then(answer);
        done.map_err(|error| {
            env.exception_clear();
            error.to_string()
        })
    });
    done.inspect_err(|error| log::error!("{name:?} does not work: {error}"))
        .ok()
}

fn call(name: &JNIStr, signature: MethodSignature, arguments: &[JValue]) {
    let _ = ask(name, signature, arguments, |_| Ok(()));
}

/// The brightness that the screen has without `set_brightness`, from 0 to 1.
pub(super) fn brightness() -> Option<f32> {
    ask(jni_str!("brightness"), jni_sig!("()F"), &[], |answer| answer.f())
}

/// Changes the brightness as long as the app is in front. `None` gives it back to the system.
pub(super) fn set_brightness(level: Option<f32>) {
    let level = [JValue::Float(level.unwrap_or(-1.))];
    call(jni_str!("setBrightness"), jni_sig!("(F)V"), &level);
}

/// The volume of the phone for videos and music, from 0 to 1.
pub(super) fn volume() -> Option<f32> {
    ask(jni_str!("volume"), jni_sig!("()F"), &[], |answer| answer.f())
}

pub(super) fn set_volume(level: f32) {
    call(jni_str!("setVolume"), jni_sig!("(F)V"), &[JValue::Float(level)]);
}

/// Whether the screen stays as it is when the user turns the phone, and `turn` can change that.
pub(super) fn is_rotation_locked() -> bool {
    ask(jni_str!("isRotationLocked"), jni_sig!("()Z"), &[], |answer| answer.z()).unwrap_or(false)
}

/// Whether somebody has connected a keyboard or a gamepad.
pub(super) fn has_keys() -> bool {
    ask(jni_str!("hasKeys"), jni_sig!("()Z"), &[], |answer| answer.z()).unwrap_or(false)
}

/// Turns the screen, whatever the phone says. `None` gives the rotation back to the system.
pub(super) fn turn(is_upright: Option<bool>) {
    let orientation = match is_upright {
        Some(true) => ORIENTATION_PORTRAIT,
        Some(false) => ORIENTATION_SENSOR_LANDSCAPE,
        None => ORIENTATION_UNSPECIFIED,
    };
    let orientation = [JValue::Int(orientation)];
    call(jni_str!("turn"), jni_sig!("(I)V"), &orientation);
}

/// Shows the status bar and the line of the system at the bottom, each on its own, with dark signs over a light page.
pub(super) fn show_bars(bars: [bool; 3]) {
    call(jni_str!("showBars"), jni_sig!("(ZZZ)V"), &bars.map(JValue::Bool));
}

/// A bar of the system or the keyboard has come or gone.
#[unsafe(no_mangle)]
unsafe extern "C" fn Java_io_github_thororen1234_jellyfin_MainActivity_insetsChanged(
    _env: *mut c_void,
    _class: *mut c_void,
) {
    jni::insets_changed();
}

/// Android made the surface of the video layer, or takes it away when this returns.
#[unsafe(no_mangle)]
unsafe extern "C" fn Java_io_github_thororen1234_jellyfin_MainActivity_videoSurface(
    _env: *mut c_void,
    _class: *mut c_void,
    surface: *mut c_void,
) {
    let mut layer = layer();
    let Some(layer) = layer.as_mut() else {
        return;
    };
    let surface = jni::with_env(|env| {
        let surface = unsafe { JObject::from_raw(env, surface.cast()) };
        env.new_global_ref(surface).map_err(|error| error.to_string())
    })
    .unwrap_or_default();
    let window = (!surface.is_null()).then(|| (surface.as_raw() as isize, layer.output));
    layer.player.set_window(window);
    layer.surface = surface;
}

/// The phone was turned, or the TV has another mode.
#[unsafe(no_mangle)]
unsafe extern "C" fn Java_io_github_thororen1234_jellyfin_MainActivity_videoSize(
    _env: *mut c_void,
    _class: *mut c_void,
    width: c_int,
    height: c_int,
) {
    if let Some(layer) = layer().as_ref() {
        layer.player.set_window_size(width, height);
    }
}
