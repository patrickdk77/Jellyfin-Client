use super::{Error, Player, PlayerOptions, ffi::RenderParam};
use flume::{Receiver, Sender};
use std::{ffi::c_void, ptr, thread};

pub(super) enum Request {
    Frame,
    Resize(i32, i32),
    #[cfg(target_os = "linux")]
    Hdr(Vec<u64>),
    Stop,
}

pub struct SoftwareVideo {
    requests: Sender<Request>,
    frames: Receiver<(u32, u32, Vec<u8>)>,
    size: (i32, i32),
}

pub(super) unsafe extern "C" fn wake(data: *mut c_void) {
    let sender = unsafe { &*data.cast::<Sender<Request>>() };
    let _ = sender.send(Request::Frame);
}

impl SoftwareVideo {
    pub fn new(mut options: PlayerOptions) -> Result<(Self, Player), Error> {
        if options.hwdec == "auto-safe" {
            options.hwdec = "auto-copy".into();
        }
        options.extra.push(("vo".into(), "libmpv".into()));
        let player = Player::new(None, options)?;
        Ok((Self::attach(player.clone())?, player))
    }

    pub fn attach(owner: Player) -> Result<Self, Error> {
        #[cfg(target_os = "android")]
        let player = owner.inner.core;
        let (requests, inbox) = flume::unbounded();
        let callbacks = requests.clone();
        let (output, frames) = flume::bounded(1);
        let (ready, result) = flume::bounded(1);
        thread::Builder::new()
            .name("mpv-render".into())
            .spawn(move || {
                let core = owner.inner.core;
                let api = core.api;
                let mut ctx = ptr::null_mut();
                let mut params = [
                    RenderParam(1, c"sw".as_ptr().cast_mut().cast()),
                    RenderParam(0, ptr::null_mut()),
                ];
                let code = unsafe { (api.mpv_render_context_create)(&mut ctx, core.handle, params.as_mut_ptr()) };
                if code < 0 {
                    let _ = ready.send(Err(Error::Setup(core.error(code))));
                    return;
                }
                unsafe {
                    (api.mpv_render_context_set_update_callback)(
                        ctx,
                        Some(wake),
                        (&raw const callbacks).cast_mut().cast(),
                    )
                };
                let _ = ready.send(Ok(()));
                let mut size = [0i32; 2];
                while let Ok(request) = inbox.recv() {
                    match request {
                        Request::Stop => break,
                        Request::Resize(w, h) => size = [w, h],
                        #[cfg(target_os = "linux")]
                        Request::Hdr(_) => continue,
                        Request::Frame => {
                            if unsafe { (api.mpv_render_context_update)(ctx) } & 1 == 0 {
                                continue;
                            }
                        }
                    }
                    if size[0] == 0 {
                        continue;
                    }
                    let mut stride = size[0] as usize * 4;
                    let mut pixels = vec![0u8; stride * size[1] as usize];
                    let mut params = [
                        RenderParam(17, size.as_mut_ptr().cast()),
                        RenderParam(
                            18,
                            if cfg!(target_os = "linux") {
                                c"x2bgr10le"
                            } else {
                                c"bgr0"
                            }
                            .as_ptr()
                            .cast_mut()
                            .cast(),
                        ),
                        RenderParam(19, (&raw mut stride).cast()),
                        RenderParam(20, pixels.as_mut_ptr().cast()),
                        RenderParam(0, ptr::null_mut()),
                    ];
                    if unsafe { (api.mpv_render_context_render)(ctx, params.as_mut_ptr()) } >= 0 {
                        for pixel in pixels.as_chunks_mut::<4>().0 {
                            if cfg!(target_os = "linux") {
                                pixel[3] |= 0xc0;
                            } else {
                                pixel[3] = 255;
                            }
                        }
                        if output.send((size[0] as u32, size[1] as u32, pixels)).is_err() {
                            break;
                        }
                    }
                }
                unsafe {
                    (api.mpv_render_context_set_update_callback)(ctx, None, ptr::null_mut());
                    (api.mpv_render_context_free)(ctx);
                }
                drop(owner);
            })
            .map_err(|e| Error::Setup(e.to_string()))?;
        result.recv().map_err(|e| Error::Setup(e.to_string()))??;
        #[cfg(target_os = "android")]
        for (name, value) in [("vo", "libmpv"), ("vid", "auto")] {
            player.set(name, &serde_json::json!(value));
        }
        Ok(Self {
            requests,
            frames,
            size: (0, 0),
        })
    }

    pub fn frame(&mut self, width: u32, height: u32) -> Option<(u32, u32, Vec<u8>)> {
        let scale = (1920. / width.max(1) as f32).min(1080. / height.max(1) as f32).min(1.);
        let size = (
            ((width as f32 * scale) as i32).max(1),
            ((height as f32 * scale) as i32).max(1),
        );
        if size != self.size {
            self.size = size;
            let _ = self.requests.send(Request::Resize(size.0, size.1));
        }
        self.frames.try_recv().ok()
    }
}

impl Drop for SoftwareVideo {
    fn drop(&mut self) {
        let _ = self.requests.send(Request::Stop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpv::Load;
    use std::time::{Duration, Instant};

    #[test]
    #[cfg(target_os = "linux")]
    #[ignore = "requires libmpv"]
    fn software_frames_preserve_ten_bit_gradient() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gradient.y4m");
        let mut data = b"YUV4MPEG2 W1024 H32 F1:1 Ip A1:1 C420p10 XYSCSS=420P10\nFRAME\n".to_vec();
        for _ in 0..32 {
            data.extend((0u16..1024).flat_map(u16::to_le_bytes));
        }
        data.extend([512u16; 16384].into_iter().flat_map(u16::to_le_bytes));
        std::fs::write(&path, data).unwrap();
        let (mut video, player) = SoftwareVideo::new(PlayerOptions {
            hwdec: "no".into(),
            ..Default::default()
        })
        .unwrap();
        player.load(Load {
            url: path.to_string_lossy().into_owned(),
            ..Default::default()
        });
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(8) {
            if let Some((_, _, frame)) = video.frame(1024, 32) {
                let levels: std::collections::HashSet<_> = frame[..4096]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| u32::from_le_bytes(*p) & 1023)
                    .collect();
                if levels.len() > 256 {
                    return;
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("No frame retained more than 256 red levels");
    }

    #[test]
    #[ignore = "requires libmpv"]
    fn software_frames() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.y4m");
        let mut data = b"YUV4MPEG2 W64 H32 F24:1 Ip A1:1 C420jpeg\n".to_vec();
        for y in [60, 180, 60, 180] {
            data.extend_from_slice(b"FRAME\n");
            data.extend_from_slice(&[y; 64 * 32]);
            data.extend_from_slice(&[128; 64 * 16]);
        }
        std::fs::write(&path, data).unwrap();
        let (mut video, player) = SoftwareVideo::new(PlayerOptions::default()).unwrap();
        player.load(Load {
            url: path.to_string_lossy().into_owned(),
            ..Default::default()
        });
        let start = Instant::now();
        let mut dark = false;
        let mut light = false;
        while start.elapsed() < Duration::from_secs(8) {
            if let Some((w, h, frame)) = video.frame(128, 64) {
                assert_eq!((w, h, frame.len()), (128, 64, 128 * 64 * 4));
                let pixel = &frame[128 * 32 * 4..][..4];
                let red = if cfg!(target_os = "linux") {
                    let packed = u32::from_le_bytes(pixel.try_into().unwrap());
                    assert_eq!(packed >> 30, 3);
                    (packed >> 2) as u8
                } else {
                    assert_eq!(pixel[3], 255);
                    pixel[0]
                };
                dark |= (30..90).contains(&red);
                light |= red > 140;
                if dark && light {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        drop(video);
        assert!(player.shutdown(Duration::from_secs(5)));
        assert!(dark && light);
    }
}
