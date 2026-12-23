use std::{mem::zeroed, ptr::null};
use windows_sys::Win32::{Foundation::HWND, Graphics::Gdi::*};

fn best(rates: &[u32], current: u32, fps: f64) -> Option<u32> {
    let error = |rate: u32| {
        let hz = match rate {
            23 | 29 | 47 | 59 | 71 | 119 | 143 | 239 => f64::from(rate + 1) / 1.001,
            _ => f64::from(rate),
        };
        let repeats = (hz / fps).round();
        (fps > 0. && repeats >= 1.)
            .then(|| ((hz / (fps * repeats) - 1.).abs() * 10_000.).round() as u32)
            .filter(|error| *error <= 20)
    };
    rates
        .iter()
        .filter_map(|&rate| Some((error(rate)?, rate != current, u32::MAX - rate, rate)))
        .min()
        .map(|(.., rate)| rate)
}

pub fn matcher(window: isize) -> flume::Sender<Option<f64>> {
    let (tx, rx) = flume::unbounded::<Option<f64>>();
    std::thread::spawn(move || {
        let mut switched: Option<[u16; 32]> = None;
        loop {
            let fps = rx.recv();
            unsafe {
                let mut monitor: MONITORINFOEXW = zeroed();
                monitor.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
                GetMonitorInfoW(
                    MonitorFromWindow(window as HWND, MONITOR_DEFAULTTONEAREST),
                    (&raw mut monitor).cast(),
                );
                let device = switched.unwrap_or(monitor.szDevice);
                let mut mode: DEVMODEW = zeroed();
                mode.dmSize = size_of::<DEVMODEW>() as u16;
                let mut current = mode;
                let rate = fps.ok().flatten().and_then(|fps| {
                    if EnumDisplaySettingsW(device.as_ptr(), ENUM_CURRENT_SETTINGS, &mut current) == 0 {
                        return None;
                    }
                    let mut rates = Vec::new();
                    let mut index = 0;
                    while EnumDisplaySettingsW(device.as_ptr(), index, &mut mode) != 0 {
                        index += 1;
                        if mode.dmPelsWidth == current.dmPelsWidth
                            && mode.dmPelsHeight == current.dmPelsHeight
                            && mode.dmBitsPerPel == current.dmBitsPerPel
                            && mode.Anonymous2.dmDisplayFlags & DM_INTERLACED == 0
                        {
                            rates.push(mode.dmDisplayFrequency);
                        }
                    }
                    best(&rates, current.dmDisplayFrequency, fps)
                });
                match rate {
                    Some(rate) if rate != current.dmDisplayFrequency => {
                        current.dmDisplayFrequency = rate;
                        current.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY;
                        let changed = ChangeDisplaySettingsExW(
                            device.as_ptr(),
                            &current,
                            std::ptr::null_mut(),
                            CDS_FULLSCREEN,
                            null(),
                        );
                        if changed == DISP_CHANGE_SUCCESSFUL {
                            switched = Some(device);
                        }
                    }
                    None if switched.take().is_some() => {
                        ChangeDisplaySettingsExW(device.as_ptr(), null(), std::ptr::null_mut(), 0, null());
                    }
                    _ => (),
                }
            }
            if fps.is_err() {
                return;
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::best;

    #[test]
    fn picks_the_rate_that_fits_the_video() {
        let tv = [23, 24, 25, 29, 30, 50, 59, 60];
        assert_eq!(best(&tv, 60, 23.976), Some(23));
        assert_eq!(best(&tv, 60, 24.), Some(24));
        assert_eq!(best(&tv, 60, 25.), Some(50));
        assert_eq!(best(&tv, 60, 29.97), Some(59));
        assert_eq!(best(&tv, 60, 30.), Some(60));
        assert_eq!(best(&tv, 24, 60.), Some(60));
        assert_eq!(best(&[60, 120, 144], 60, 23.976), Some(144));
        assert_eq!(best(&[60, 120, 144], 120, 23.976), Some(120));
        assert_eq!(best(&[60], 60, 23.976), None);
        assert_eq!(best(&[60], 60, 0.), None);
    }
}
