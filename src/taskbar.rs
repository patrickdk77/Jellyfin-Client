use super::*;
use gpui_kit::assets::IconName;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HWND, LPARAM, LRESULT, WPARAM},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW},
        },
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

const BUTTONS: [(&str, &str); 3] = [
    ("previous", texts!("Previous")),
    ("space", texts!("Play")),
    ("next", texts!("Next")),
];

enum Message {
    Clicked(usize),
    Created,
}

pub(super) struct Taskbar {
    window: HWND,
    list: ITaskbarList3,
    icons: [HICON; 4],
    messages: flume::Receiver<Message>,
    added: bool,
    /// `None` writes the tips of the buttons again.
    pub(super) shown: Option<(bool, u64)>,
}

unsafe extern "system" fn listen(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let sender = data as *mut (u32, flume::Sender<Message>);
    unsafe {
        let (created, messages) = &*sender;
        if message == WM_COMMAND && (wide.0 >> 16) as u32 & 0xffff == THBN_CLICKED {
            let _ = messages.send(Message::Clicked(wide.0 & 0xffff));
            return LRESULT(0);
        }
        if message == *created {
            let _ = messages.send(Message::Created);
        }
        if message == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(window, Some(listen), id);
            drop(Box::from_raw(sender));
        }
        DefSubclassProc(window, message, wide, long)
    }
}

impl Taskbar {
    fn new(window: &Window, cx: &App) -> Option<Self> {
        let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
            return None;
        };
        let handle = HWND(handle.hwnd.get() as _);
        let side = (16. * window.scale_factor()).round() as i32;
        let mut light = 0u32;
        let mut length = 4;
        let found = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("SystemUsesLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut light).cast()),
                Some(&mut length),
            )
        };
        let color = if found == ERROR_SUCCESS && light == 1 { 0 } else { 255 };
        let mut icons = [HICON::default(); 4];
        for (icon, name) in icons.iter_mut().zip([
            IconName::SkipBack,
            IconName::Play,
            IconName::SkipForward,
            IconName::Pause,
        ]) {
            let renderer = cx.svg_renderer();
            let svg = renderer.parse_svg(&ClientAssets.load(&name.path()).ok()??).ok()?;
            let image = renderer
                .render_parsed(&svg, SvgSize::ExactSize(size(DevicePixels(side), DevicePixels(side))))
                .ok()?;
            let mut pixels = image.as_bytes(0)?.to_vec();
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel[..3].fill(color);
            }
            let mask = vec![0u8; ((side + 15) / 16 * 2 * side) as usize];
            *icon = unsafe { CreateIcon(None, side, side, 1, 32, mask.as_ptr(), pixels.as_ptr()) }.ok()?;
        }
        let (sender, messages) = flume::unbounded();
        unsafe {
            let list: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok()?;
            list.HrInit().ok()?;
            let created = RegisterWindowMessageW(w!("TaskbarButtonCreated"));
            let data = Box::into_raw(Box::new((created, sender)));
            if !SetWindowSubclass(handle, Some(listen), 1, data as usize).as_bool() {
                drop(Box::from_raw(data));
                return None;
            }
            Some(Self {
                window: handle,
                list,
                icons,
                messages,
                added: false,
                shown: None,
            })
        }
    }

    fn show(&mut self, state: Option<(bool, u64)>) {
        if self.added && self.shown == state {
            return;
        }
        let paused = state.is_none_or(|(paused, _)| paused);
        let buttons = std::array::from_fn::<_, 3, _>(|index| {
            let mut button = THUMBBUTTON {
                dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
                iId: index as u32,
                hIcon: self.icons[if index == 1 && !paused { 3 } else { index }],
                dwFlags: if state.is_some() { THBF_ENABLED } else { THBF_HIDDEN },
                ..Default::default()
            };
            let tip = if index == 1 && !paused {
                t!("Pause")
            } else {
                t(BUTTONS[index].1)
            };
            for (to, from) in button.szTip.iter_mut().zip(tip.encode_utf16()) {
                *to = from;
            }
            button
        });
        unsafe {
            if !self.added {
                self.added = self.list.ThumbBarAddButtons(self.window, &buttons).is_ok();
            } else if self.shown.map(|(paused, _)| paused) != state.map(|(paused, _)| paused) {
                let _ = self.list.ThumbBarUpdateButtons(self.window, &buttons);
            }
            let _ = match state {
                Some((paused, done)) => self.list.SetProgressValue(self.window, done, 1000).and_then(|_| {
                    self.list
                        .SetProgressState(self.window, if paused { TBPF_PAUSED } else { TBPF_NORMAL })
                }),
                None => self.list.SetProgressState(self.window, TBPF_NOPROGRESS),
            };
        }
        self.shown = state;
    }
}

impl Drop for Taskbar {
    fn drop(&mut self) {
        for icon in self.icons {
            let _ = unsafe { DestroyIcon(icon) };
        }
    }
}

/// Whether the clock in the taskbar shows 20:42 and not 8:42 PM. The region settings have its format, like "h:mm tt".
pub(super) fn has_24_hours() -> bool {
    let mut format = [0u16; 80];
    let mut length = size_of_val(&format) as u32;
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Control Panel\\International"),
            w!("sShortTime"),
            RRF_RT_REG_SZ,
            None,
            Some(format.as_mut_ptr().cast()),
            Some(&mut length),
        )
    };
    found == ERROR_SUCCESS && format.contains(&u16::from(b'H'))
}

impl Desktop {
    pub(super) fn taskbar_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.video.as_ref().and_then(|video| {
            let state = video.player.state();
            let length = state.duration.filter(|length| *length > 0.);
            state.loaded.then(|| {
                let done = length.map_or(0., |length| state.position / length * 1000.);
                (state.paused, done as u64)
            })
        });
        if self.taskbar.is_none() && state.is_some() {
            self.taskbar = Some(Taskbar::new(window, cx));
        }
        let Some(Some(taskbar)) = &mut self.taskbar else { return };
        for message in taskbar.messages.try_iter().collect::<Vec<_>>() {
            match message {
                Message::Created => taskbar.added = false,
                Message::Clicked(index) => {
                    if let (Some(video), Some((key, _))) = (&mut self.video, BUTTONS.get(index)) {
                        video.key(key, window);
                        cx.notify();
                    }
                }
            }
        }
        taskbar.show(state);
    }
}
