use android_activity::ndk::configuration::UiModeType;
use android_activity::{AndroidApp, WindowManagerFlags};
use gpui_kit::Application;
use gpui_mobile::android::jni;
use std::ffi::{c_int, c_void};
use std::sync::LazyLock;

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("jellyfin-client"),
    );
    jni::install_panic_hook();
    jni::init_platform(&app);
    if let Some(dir) = app.internal_data_path() {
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

pub(super) struct Awake;

impl Drop for Awake {
    fn drop(&mut self) {
        if let Some(app) = jni::android_app() {
            app.set_window_flags(WindowManagerFlags::empty(), WindowManagerFlags::KEEP_SCREEN_ON);
        }
    }
}

pub(super) fn stay_awake(_: bool) -> Awake {
    if let Some(app) = jni::android_app() {
        app.set_window_flags(WindowManagerFlags::KEEP_SCREEN_ON, WindowManagerFlags::empty());
    }
    Awake
}
