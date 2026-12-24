use gpui_kit::{App, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub fn can_control(window: &Window) -> bool {
    !matches!(
        HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()),
        Err(_) | Ok(RawWindowHandle::Wayland(_))
    )
}

#[cfg(windows)]
pub fn stay_on_top(window: &Window, on: bool) {
    use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
    if let Ok(RawWindowHandle::Win32(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        unsafe {
            SetWindowPos(
                handle.hwnd.get() as HWND,
                if on { HWND_TOPMOST } else { HWND_NOTOPMOST },
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(target_os = "macos")]
pub fn stay_on_top(window: &Window, on: bool) {
    use objc2_app_kit::{NSFloatingWindowLevel, NSNormalWindowLevel, NSView};
    if let Ok(RawWindowHandle::AppKit(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw())
        && let Some(window) = unsafe { handle.ns_view.cast::<NSView>().as_ref() }.window()
    {
        window.setLevel(if on { NSFloatingWindowLevel } else { NSNormalWindowLevel });
    }
}

#[cfg(target_os = "linux")]
pub fn stay_on_top(window: &Window, on: bool) {
    use x11rb::{connection::Connection, protocol::xproto::*, wrapper::ConnectionExt as _};
    if let Ok(RawWindowHandle::Xcb(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        let _ = (|| -> Result<(), Box<dyn std::error::Error>> {
            let (connection, screen) = x11rb::connect(None)?;
            let state = connection.intern_atom(false, b"_NET_WM_STATE")?.reply()?.atom;
            let above = connection.intern_atom(false, b"_NET_WM_STATE_ABOVE")?.reply()?.atom;
            connection.send_event(
                false,
                connection.setup().roots[screen].root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                ClientMessageEvent::new(32, handle.window.get(), state, [u32::from(on), above, 0, 1, 0]),
            )?;
            connection.sync()?;
            Ok(())
        })();
    }
}

#[cfg(windows)]
pub fn set_shown(window: &Window, shown: bool, cx: &App) {
    use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
    if let Ok(RawWindowHandle::Win32(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        let handle = handle.hwnd.get();
        cx.spawn(async move |_| unsafe {
            ShowWindow(handle as HWND, if shown { SW_SHOW } else { SW_HIDE });
        })
        .detach();
    }
}

#[cfg(target_os = "macos")]
pub fn set_shown(window: &Window, shown: bool, cx: &App) {
    use objc2_app_kit::NSView;
    if let Ok(RawWindowHandle::AppKit(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw())
        && let Some(window) = unsafe { handle.ns_view.cast::<NSView>().as_ref() }.window()
    {
        cx.spawn(async move |_| {
            if shown {
                window.makeKeyAndOrderFront(None);
            } else {
                window.orderOut(None);
            }
        })
        .detach();
    }
}

#[cfg(target_os = "linux")]
pub fn set_shown(window: &Window, shown: bool, _cx: &App) {
    use x11rb::{connection::Connection, protocol::xproto::*, wrapper::ConnectionExt as _};
    if let Ok(RawWindowHandle::Xcb(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        let _ = (|| -> Result<(), Box<dyn std::error::Error>> {
            let (connection, screen) = x11rb::connect(None)?;
            let window = handle.window.get();
            if shown {
                connection.map_window(window)?;
            } else {
                let root = connection.setup().roots[screen].root;
                connection.unmap_window(window)?;
                connection.send_event(
                    false,
                    root,
                    EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                    UnmapNotifyEvent {
                        response_type: UNMAP_NOTIFY_EVENT,
                        sequence: 0,
                        event: root,
                        window,
                        from_configure: false,
                    },
                )?;
            }
            connection.sync()?;
            Ok(())
        })();
    }
}
