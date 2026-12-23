use android_activity::AndroidApp;
use gpui_kit::Application;
use gpui_mobile::android::jni;
use std::ffi::{c_int, c_void};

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
