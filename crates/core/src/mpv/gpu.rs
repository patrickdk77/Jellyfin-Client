use super::{
    Core, Error, Player, PlayerOptions,
    ffi::RenderParam,
    render::{Request, wake},
};
use flume::{Receiver, RecvTimeoutError, Sender};
use glow::HasContext;
use jfc_text::t;
use khronos_egl as egl;
use libloading::Library;
use serde_json::Value;
use std::{
    ffi::{CStr, c_char, c_int, c_void},
    fs::File,
    mem,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::{Path, PathBuf},
    ptr,
    sync::{Arc, OnceLock},
    thread::{self, JoinHandle},
    time::Duration,
};

const BUFFERS: usize = 4;
const BUFFER_WAIT: Duration = Duration::from_millis(2);
const CLOSE_WAIT: Duration = Duration::from_secs(2);

const GBM_FORMAT_ABGR8888: u32 = u32::from_le_bytes(*b"AB24");
const GBM_FORMAT_ABGR2101010: u32 = u32::from_le_bytes(*b"AB30");
const GBM_BO_USE_RENDERING: u32 = 1 << 2;

const PLATFORM_GBM: egl::Enum = 0x31D7;
const LINUX_DMA_BUF: egl::Enum = 0x3270;
const LINUX_DRM_FOURCC: egl::Attrib = 0x3271;
const DMA_BUF_PLANE0_FD: egl::Attrib = 0x3272;
const DMA_BUF_PLANE0_OFFSET: egl::Attrib = 0x3273;
const DMA_BUF_PLANE0_PITCH: egl::Attrib = 0x3274;
const DMA_BUF_PLANE0_MODIFIER_LO: egl::Attrib = 0x3443;
const DMA_BUF_PLANE0_MODIFIER_HI: egl::Attrib = 0x3444;

/// What mpv has to know to write HDR. The light of the video stays as it is, because the desktop fits it to the screen.
const HDR: [(&str, &str); 3] = [
    ("target-prim", "bt.2020"),
    ("target-trc", "pq"),
    ("target-peak", "10000"),
];

/// A picture that is ready.
#[derive(Debug)]
pub struct Frame<T> {
    pub image: Arc<T>,
    /// Whether it is in PQ with the primaries of BT.2020.
    pub is_hdr: bool,
}

pub type Frames<T> = Receiver<Result<Frame<T>, Error>>;
type Egl = egl::DynamicInstance<egl::EGL1_5>;

api! {
    Gbm;
    gbm_create_device: fn(c_int) -> *mut c_void;
    gbm_device_destroy: fn(*mut c_void);
    gbm_bo_create_with_modifiers2: fn(*mut c_void, u32, u32, u32, *const u64, u32, u32) -> *mut c_void;
    gbm_bo_destroy: fn(*mut c_void);
    gbm_bo_get_fd: fn(*mut c_void) -> c_int;
    gbm_bo_get_stride: fn(*mut c_void) -> u32;
    gbm_bo_get_offset: fn(*mut c_void, c_int) -> u32;
    gbm_bo_get_modifier: fn(*mut c_void) -> u64;
}

#[repr(C)]
struct OpenGlInit {
    get_proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    context: *mut c_void,
}

#[repr(C)]
struct DrmParams {
    fd: c_int,
    crtc_id: c_int,
    connector_id: c_int,
    atomic_request: *mut c_void,
    render_fd: c_int,
}

#[repr(C)]
struct OpenGlFramebuffer {
    framebuffer: c_int,
    width: c_int,
    height: c_int,
    internal_format: c_int,
}

fn setup(error: impl ToString) -> Error {
    Error::Setup(error.to_string())
}

fn gbm_format(rgb10: bool) -> u32 {
    if rgb10 {
        GBM_FORMAT_ABGR2101010
    } else {
        GBM_FORMAT_ABGR8888
    }
}

fn gbm() -> Result<&'static Gbm, Error> {
    static GBM: OnceLock<Gbm> = OnceLock::new();
    if let Some(gbm) = GBM.get() {
        return Ok(gbm);
    }
    let library = unsafe { Library::new("libgbm.so.1") }.map_err(setup)?;
    let gbm = unsafe { Gbm::read(&library) }.map_err(setup)?;
    std::mem::forget(library);
    Ok(GBM.get_or_init(|| gbm))
}

fn egl() -> Result<&'static Egl, Error> {
    static EGL: OnceLock<Egl> = OnceLock::new();
    if let Some(egl) = EGL.get() {
        return Ok(egl);
    }
    let egl = unsafe { Egl::load_required() }.map_err(setup)?;
    Ok(EGL.get_or_init(|| egl))
}

unsafe extern "C" fn get_proc_address(egl: *mut c_void, name: *const c_char) -> *mut c_void {
    let (egl, name) = unsafe { (&*egl.cast::<Egl>(), CStr::from_ptr(name)) };
    let function = name.to_str().ok().and_then(|name| egl.get_proc_address(name));
    function.map_or(ptr::null_mut(), |function| function as *mut c_void)
}

#[derive(Debug)]
pub struct DmaBuf {
    pub fd: OwnedFd,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub offset: u32,
    pub modifier: u64,
    pub rgb10: bool,
}

struct Buffer<T> {
    frame: Arc<T>,
    texture: glow::Texture,
    framebuffer: glow::Framebuffer,
}

struct Gpu {
    egl: &'static Egl,
    display: egl::Display,
    context: Option<egl::Context>,
    gbm: &'static Gbm,
    device: *mut c_void,
    node: File,
}

impl Gpu {
    fn open(node: &Path) -> Result<(Self, glow::Context), Error> {
        let node = File::options().read(true).write(true).open(node).map_err(setup)?;
        let (egl, gbm) = (egl()?, gbm()?);
        let device = unsafe { (gbm.gbm_create_device)(node.as_raw_fd()) };
        if device.is_null() {
            return Err(setup(t!("GBM cannot use the graphics card")));
        }
        let display = unsafe { egl.get_platform_display(PLATFORM_GBM, device, &[egl::ATTRIB_NONE]) };
        let display = display.inspect_err(|_| unsafe { (gbm.gbm_device_destroy)(device) });
        let mut gpu = Self {
            display: display.map_err(setup)?,
            egl,
            context: None,
            gbm,
            device,
            node,
        };
        gpu.egl.initialize(gpu.display).map_err(setup)?;
        gpu.egl.bind_api(egl::OPENGL_API).map_err(setup)?;
        let context = gpu.create_context().map_err(setup)?;
        gpu.context = Some(context);
        gpu.egl
            .make_current(gpu.display, None, None, Some(context))
            .map_err(setup)?;
        let gl = unsafe {
            glow::Context::from_loader_function_cstr(|name| get_proc_address(gpu.egl_pointer(), name.as_ptr()))
        };
        Ok((gpu, gl))
    }

    fn egl_pointer(&self) -> *mut c_void {
        (&raw const *self.egl).cast_mut().cast()
    }

    fn create_context(&self) -> Result<egl::Context, egl::Error> {
        let version = [
            egl::CONTEXT_MAJOR_VERSION,
            3,
            egl::CONTEXT_MINOR_VERSION,
            3,
            egl::CONTEXT_OPENGL_PROFILE_MASK,
            egl::CONTEXT_OPENGL_CORE_PROFILE_BIT,
        ];
        // Without this a GPU reset may end the process.
        let survives_reset = [
            egl::CONTEXT_OPENGL_ROBUST_ACCESS,
            egl::TRUE as i32,
            egl::CONTEXT_OPENGL_RESET_NOTIFICATION_STRATEGY,
            egl::LOSE_CONTEXT_ON_RESET,
        ];
        let create = |attributes: &[egl::Int]| {
            let config = unsafe { egl::Config::from_ptr(ptr::null_mut()) };
            let attributes = [&version, attributes, &[egl::NONE]].concat();
            self.egl.create_context(self.display, config, None, &attributes)
        };
        create(&survives_reset).or_else(|_| create(&[]))
    }

    fn allocate(&self, width: u32, height: u32, rgb10: bool, modifiers: &[u64]) -> Result<DmaBuf, Error> {
        let gbm = self.gbm;
        unsafe {
            let bo = (gbm.gbm_bo_create_with_modifiers2)(
                self.device,
                width,
                height,
                gbm_format(rgb10),
                modifiers.as_ptr(),
                modifiers.len() as u32,
                GBM_BO_USE_RENDERING,
            );
            if bo.is_null() {
                return Err(setup(t!(
                    "no video memory for %{width} by %{height} pixels",
                    width = width,
                    height = height
                )));
            }
            let fd = (gbm.gbm_bo_get_fd)(bo);
            let buffer = (fd >= 0).then(|| DmaBuf {
                fd: OwnedFd::from_raw_fd(fd),
                width,
                height,
                stride: (gbm.gbm_bo_get_stride)(bo),
                offset: (gbm.gbm_bo_get_offset)(bo, 0),
                modifier: (gbm.gbm_bo_get_modifier)(bo),
                rgb10,
            });
            (gbm.gbm_bo_destroy)(bo);
            buffer.ok_or_else(|| setup(t!("the video memory cannot be shared")))
        }
    }

    fn draws_rgb10(&self, gl: &glow::Context, modifiers: &[u64]) -> bool {
        !modifiers.is_empty()
            && self
                .allocate(64, 64, true, modifiers)
                .and_then(|image| self.attach(gl, &image))
                .map(|(texture, framebuffer)| unsafe {
                    gl.delete_framebuffer(framebuffer);
                    gl.delete_texture(texture);
                })
                .is_ok()
    }

    fn attach(&self, gl: &glow::Context, buffer: &DmaBuf) -> Result<(glow::Texture, glow::Framebuffer), Error> {
        let attributes = [
            egl::WIDTH as egl::Attrib,
            buffer.width as egl::Attrib,
            egl::HEIGHT as egl::Attrib,
            buffer.height as egl::Attrib,
            LINUX_DRM_FOURCC,
            gbm_format(buffer.rgb10) as egl::Attrib,
            DMA_BUF_PLANE0_FD,
            buffer.fd.as_raw_fd() as egl::Attrib,
            DMA_BUF_PLANE0_OFFSET,
            buffer.offset as egl::Attrib,
            DMA_BUF_PLANE0_PITCH,
            buffer.stride as egl::Attrib,
            DMA_BUF_PLANE0_MODIFIER_LO,
            buffer.modifier as u32 as egl::Attrib,
            DMA_BUF_PLANE0_MODIFIER_HI,
            (buffer.modifier >> 32) as egl::Attrib,
            egl::ATTRIB_NONE,
        ];
        let bind_image = self
            .egl
            .get_proc_address("glEGLImageTargetTexture2DOES")
            .ok_or_else(|| setup(t!("OpenGL cannot draw into shared video memory")))?;
        unsafe {
            let bind_image: unsafe extern "system" fn(u32, *mut c_void) = std::mem::transmute(bind_image);
            let (context, source) = (
                egl::Context::from_ptr(egl::NO_CONTEXT),
                egl::ClientBuffer::from_ptr(ptr::null_mut()),
            );
            let image = self
                .egl
                .create_image(self.display, context, LINUX_DMA_BUF, source, &attributes)
                .map_err(setup)?;
            let texture = gl.create_texture().map_err(setup)?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            bind_image(glow::TEXTURE_2D, image.as_ptr());
            gl.bind_texture(glow::TEXTURE_2D, None);
            let _ = self.egl.destroy_image(self.display, image);
            let framebuffer = gl.create_framebuffer().map_err(setup)?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if status != glow::FRAMEBUFFER_COMPLETE {
                return Err(setup(t!(
                    "OpenGL cannot draw into shared video memory (%{status})",
                    status = format!("{:#x}", status)
                )));
            }
            Ok((texture, framebuffer))
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        let _ = self.egl.make_current(self.display, None, None, None);
        if let Some(context) = self.context {
            let _ = self.egl.destroy_context(self.display, context);
        }
        let _ = self.egl.terminate(self.display);
        unsafe { (self.gbm.gbm_device_destroy)(self.device) };
    }
}

struct Renderer {
    mpv: *mut c_void,
    gl: glow::Context,
    gpu: Gpu,
    player: Player,
    rgb10: bool,
    modifiers: Vec<u64>,
    /// The modifiers for HDR, and the values of `HDR` from before. Empty in SDR.
    hdr: (Vec<u64>, Vec<Value>),
}

impl Renderer {
    fn new(
        options: PlayerOptions,
        render_node: &Path,
        modifiers: Vec<u64>,
        rgb10_modifiers: Vec<u64>,
    ) -> Result<Self, Error> {
        let (gpu, gl) = Gpu::open(render_node)?;
        let rgb10 = gpu.draws_rgb10(&gl, &rgb10_modifiers);
        let player = Player::new(None, options)?;
        let core = player.inner.core;
        let mut init = OpenGlInit {
            get_proc_address,
            context: gpu.egl_pointer(),
        };
        let mut drm = DrmParams {
            fd: -1,
            crtc_id: -1,
            connector_id: -1,
            atomic_request: ptr::null_mut(),
            render_fd: gpu.node.as_raw_fd(),
        };
        let mut params = [
            RenderParam(1, c"opengl".as_ptr().cast_mut().cast()),
            RenderParam(2, (&raw mut init).cast()),
            RenderParam(16, (&raw mut drm).cast()),
            RenderParam(0, ptr::null_mut()),
        ];
        let mut mpv = ptr::null_mut();
        let code = unsafe { (core.api.mpv_render_context_create)(&mut mpv, core.handle, params.as_mut_ptr()) };
        if code < 0 {
            return Err(setup(core.error(code)));
        }
        Ok(Self {
            mpv,
            gl,
            gpu,
            player,
            rgb10,
            modifiers: if rgb10 { rgb10_modifiers } else { modifiers },
            hdr: Default::default(),
        })
    }

    /// Returns after mpv has taken the change over, so that no frame has the colors of another one.
    fn set_hdr(&mut self, modifiers: Vec<u64>) {
        let (_, before) = mem::take(&mut self.hdr);
        let is_wanted = self.gpu.draws_rgb10(&self.gl, &modifiers);
        if !is_wanted && before.is_empty() {
            return;
        }
        let set = |core: Core, values: &[Value]| {
            for ((name, _), value) in HDR.iter().zip(values) {
                core.set(name, value);
            }
        };
        let before = self.while_drawing(|player| {
            let core = player.inner.core;
            // They are from the time before the first change.
            let before = match before.is_empty() {
                true => HDR
                    .iter()
                    .map(|(name, _)| player.get(name))
                    .collect::<Result<_, _>>()
                    .ok()?,
                false => before,
            };
            if is_wanted {
                set(core, &HDR.map(|(_, value)| Value::from(value)));
                if player.get(HDR[1].0) == Ok(Value::from(HDR[1].1)) {
                    return Some(before);
                }
            }
            set(core, &before);
            let _ = player.get(HDR[1].0);
            None
        });
        self.hdr = before.map(|before| (modifiers, before)).unwrap_or_default();
    }

    /// Takes the frames from mpv while `change` waits for an answer. Without that, mpv's output would wait for somebody
    /// to take the next frame, and the answer for the output.
    fn while_drawing<T: Send>(&self, change: impl FnOnce(&Player) -> T + Send) -> T {
        let (api, player) = (self.player.inner.core.api, &self.player);
        thread::scope(|scope| {
            let change = scope.spawn(|| change(player));
            while !change.is_finished() {
                if unsafe { (api.mpv_render_context_update)(self.mpv) } & 1 != 0 {
                    let mut skip: c_int = 1;
                    let mut params = [RenderParam(13, (&raw mut skip).cast()), RenderParam(0, ptr::null_mut())];
                    unsafe { (api.mpv_render_context_render)(self.mpv, params.as_mut_ptr()) };
                }
                thread::sleep(BUFFER_WAIT);
            }
            change.join().expect("a change of mpv's options")
        })
    }

    fn run<T>(
        &mut self,
        share: impl Fn(DmaBuf) -> T,
        inbox: &Receiver<Request>,
        output: &Sender<Result<Frame<T>, Error>>,
    ) -> Result<(), Error> {
        let mut buffers: Vec<Buffer<T>> = Vec::new();
        let (mut width, mut height) = (0, 0);
        let mut redraw = false;
        loop {
            let mut request = if redraw && width > 0 {
                inbox.recv_timeout(BUFFER_WAIT).ok()
            } else {
                inbox.recv().ok()
            };
            while let Some(next) = request {
                match next {
                    Request::Stop => return Ok(()),
                    Request::Resize(..) | Request::Hdr(_) => {
                        for buffer in buffers.drain(..) {
                            unsafe {
                                self.gl.delete_framebuffer(buffer.framebuffer);
                                self.gl.delete_texture(buffer.texture);
                            }
                        }
                        redraw = true;
                        match next {
                            Request::Resize(w, h) => (width, height) = (w as u32, h as u32),
                            Request::Hdr(modifiers) => self.set_hdr(modifiers),
                            _ => (),
                        }
                    }
                    Request::Frame => {
                        let update = self.player.inner.core.api.mpv_render_context_update;
                        redraw |= unsafe { update(self.mpv) } & 1 != 0;
                    }
                }
                request = inbox.try_recv().ok();
            }
            if !redraw || width == 0 {
                continue;
            }
            let is_hdr = !self.hdr.0.is_empty();
            let free = buffers.iter().position(|buffer| Arc::strong_count(&buffer.frame) == 1);
            let index = match free {
                Some(index) => index,
                None if buffers.len() < BUFFERS => {
                    let (rgb10, modifiers) = match is_hdr {
                        true => (true, &self.hdr.0),
                        false => (self.rgb10, &self.modifiers),
                    };
                    let image = self.gpu.allocate(width, height, rgb10, modifiers)?;
                    let (texture, framebuffer) = self.gpu.attach(&self.gl, &image)?;
                    buffers.push(Buffer {
                        frame: Arc::new(share(image)),
                        texture,
                        framebuffer,
                    });
                    buffers.len() - 1
                }
                None => continue,
            };
            self.draw(buffers[index].framebuffer, width, height)?;
            redraw = false;
            let image = buffers[index].frame.clone();
            if output.send(Ok(Frame { image, is_hdr })).is_err() {
                return Ok(());
            }
        }
    }

    fn draw(&self, framebuffer: glow::Framebuffer, width: u32, height: u32) -> Result<(), Error> {
        let core = self.player.inner.core;
        let rgb10 = self.rgb10 || !self.hdr.0.is_empty();
        let mut target = OpenGlFramebuffer {
            framebuffer: framebuffer.0.get() as c_int,
            width: width as c_int,
            height: height as c_int,
            internal_format: if rgb10 { glow::RGB10_A2 } else { glow::RGBA8 } as c_int,
        };
        let mut depth: c_int = if rgb10 { 10 } else { 8 };
        let mut params = [
            RenderParam(3, (&raw mut target).cast()),
            RenderParam(5, (&raw mut depth).cast()),
            RenderParam(0, ptr::null_mut()),
        ];
        let code = unsafe { (core.api.mpv_render_context_render)(self.mpv, params.as_mut_ptr()) };
        if code < 0 {
            return Err(setup(core.error(code)));
        }
        unsafe { self.gl.finish() };
        let reset = self.gpu.egl.get_proc_address("glGetGraphicsResetStatusARB");
        if let Some(reset) = reset {
            let reset: extern "system" fn() -> u32 = unsafe { std::mem::transmute(reset) };
            if reset() != glow::NO_ERROR {
                return Err(setup(t!("the graphics card was reset")));
            }
        }
        Ok(())
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        let api = self.player.inner.core.api;
        unsafe {
            (api.mpv_render_context_set_update_callback)(self.mpv, None, ptr::null_mut());
            (api.mpv_render_context_free)(self.mpv);
        }
    }
}

pub struct GpuVideo {
    requests: Sender<Request>,
    thread: Option<JoinHandle<()>>,
    ended: Receiver<()>,
    size: (u32, u32),
    hdr: Vec<u64>,
}

impl GpuVideo {
    /// Buffers have 10 bits per color when the graphics card can draw into one of the `rgb10_modifiers`.
    /// `share` wraps each buffer once. A buffer is drawn to again when only this player holds its `Arc`.
    /// After an error the picture stays as it is until the `GpuVideo` is dropped.
    pub fn new<T: Send + Sync + 'static>(
        mut options: PlayerOptions,
        render_node: PathBuf,
        modifiers: Vec<u64>,
        rgb10_modifiers: Vec<u64>,
        share: impl Fn(DmaBuf) -> T + Send + 'static,
    ) -> Result<(Self, Player, Frames<T>), Error> {
        options.extra.push(("vo".into(), "libmpv".into()));
        let (requests, inbox) = flume::unbounded();
        let callbacks = requests.clone();
        let (output, frames) = flume::unbounded();
        let (ready, result) = flume::bounded(1);
        let (running, ended) = flume::bounded(0);
        let thread = thread::Builder::new()
            .name("mpv-render".into())
            .spawn(move || {
                let _running = running;
                let mut renderer = match Renderer::new(options, &render_node, modifiers, rgb10_modifiers) {
                    Ok(renderer) => renderer,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let api = renderer.player.inner.core.api;
                unsafe {
                    (api.mpv_render_context_set_update_callback)(
                        renderer.mpv,
                        Some(wake),
                        (&raw const callbacks).cast_mut().cast(),
                    )
                };
                let _ = ready.send(Ok(renderer.player.clone()));
                if let Err(error) = renderer.run(share, &inbox, &output) {
                    let _ = output.send(Err(error));
                    while !matches!(inbox.recv(), Ok(Request::Stop) | Err(_)) {}
                }
            })
            .map_err(setup)?;
        let player = result.recv().map_err(setup)??;
        let video = Self {
            requests,
            thread: Some(thread),
            ended,
            size: (0, 0),
            hdr: Vec::new(),
        };
        Ok((video, player, frames))
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let size = (width.max(1), height.max(1));
        if size != self.size {
            self.size = size;
            let _ = self.requests.send(Request::Resize(size.0 as i32, size.1 as i32));
        }
    }

    /// Frames are in HDR from now on, in buffers with one of the `modifiers`, or in SDR without any.
    /// They stay in SDR if the graphics card cannot draw into such a buffer.
    pub fn set_hdr(&mut self, modifiers: &[u64]) {
        if self.hdr != modifiers {
            self.hdr = modifiers.to_owned();
            let _ = self.requests.send(Request::Hdr(self.hdr.clone()));
        }
    }
}

impl Drop for GpuVideo {
    fn drop(&mut self) {
        let _ = self.requests.send(Request::Stop);
        // The process may exit next, and OpenGL crashes when a thread still uses it then.
        let ended = self.ended.recv_timeout(CLOSE_WAIT) == Err(RecvTimeoutError::Disconnected);
        if let Some(thread) = self.thread.take().filter(|_| ended) {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpv::{Load, SoftwareVideo};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    fn options() -> PlayerOptions {
        PlayerOptions {
            extra: vec![("loop-file".into(), "inf".into())],
            ..Default::default()
        }
    }

    /// Four fields of grey for one second, once for each light curve.
    fn grey_videos(dir: &std::path::Path) -> [(&'static str, String); 3] {
        let light = [300u16, 509, 723, 855];
        let mut data = b"YUV4MPEG2 W64 H32 F24:1 Ip A1:1 C420p10 XYSCSS=420P10\n".to_vec();
        for _ in 0..24 {
            data.extend(b"FRAME\n");
            data.extend((0..64 * 32).flat_map(|at| light[at % 64 / 16].to_le_bytes()));
            data.extend([512u16; 1024].into_iter().flat_map(u16::to_le_bytes));
        }
        std::fs::write(dir.join("grey.y4m"), data).unwrap();
        let curves = [
            ("bt.1886", "bt709", "bt709", "bt709"),
            ("pq", "smpte2084", "bt2020", "bt2020nc"),
            ("hlg", "arib-std-b67", "bt2020", "bt2020nc"),
        ];
        curves.map(|(name, curve, primaries, matrix)| {
            let path = dir.join(format!("{name}.mkv"));
            let colors =
                format!("setparams=color_trc={curve}:color_primaries={primaries}:colorspace={matrix}:range=tv");
            let done = std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(dir.join("grey.y4m"))
                .args([
                    "-vf",
                    &colors,
                    "-c:v",
                    "libx265",
                    "-x265-params",
                    "lossless=1:log-level=none",
                ])
                .arg(&path)
                .status();
            assert!(done.unwrap().success());
            (name, path.to_string_lossy().into_owned())
        })
    }

    #[test]
    #[ignore = "requires libmpv, ffmpeg and a graphics card"]
    fn a_video_has_its_own_colors_after_another_one() {
        let dir = tempfile::tempdir().unwrap();
        let [sdr, pq, hlg] = grey_videos(dir.path());
        let (gpu, gl) = Gpu::open(&render_node()).unwrap();
        // The red of the four fields for each video, one after the other in the same player.
        let play = |videos: &[&(&str, String)]| -> Vec<[u32; 4]> {
            let (mut video, player, frames) =
                GpuVideo::new(options(), render_node(), vec![0], vec![0], |buffer| buffer).unwrap();
            video.resize(64, 32);
            let mut seen = Vec::new();
            for (at, (curve, url)) in videos.iter().enumerate() {
                let id = player.load(Load {
                    url: url.clone(),
                    has_other_colors: at > 0 && videos[at - 1].0 != *curve,
                    ..Default::default()
                });
                let start = Instant::now();
                let mut fields = [0; 4];
                let mut shown = 0;
                while shown < 12 {
                    assert!(start.elapsed() < Duration::from_secs(10), "{curve}");
                    let frame = frames.recv_timeout(Duration::from_secs(8)).unwrap().unwrap();
                    let state = player.state();
                    if state.id != id || state.transfer.as_deref() != Some(*curve) || state.position < 0.1 {
                        continue;
                    }
                    let (texture, framebuffer) = gpu.attach(&gl, &frame.image).unwrap();
                    let mut row = [0; 256];
                    unsafe {
                        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
                        let into = glow::PixelPackData::Slice(Some(&mut row));
                        gl.read_pixels(0, 16, 64, 1, glow::RGBA, glow::UNSIGNED_INT_2_10_10_10_REV, into);
                        gl.delete_framebuffer(framebuffer);
                        gl.delete_texture(texture);
                    }
                    fields = [8, 24, 40, 56usize]
                        .map(|at| u32::from_le_bytes(row[at * 4..][..4].try_into().unwrap()) & 1023);
                    shown += 1;
                }
                seen.push(fields);
            }
            drop((video, frames));
            assert!(player.shutdown(Duration::from_secs(5)));
            seen
        };
        let alone = |video| play(&[video])[0];
        let [sdr_alone, pq_alone, hlg_alone] = [alone(&sdr), alone(&pq), alone(&hlg)];
        assert!(sdr_alone[3].abs_diff(pq_alone[3]) > 20 || sdr_alone[1].abs_diff(pq_alone[1]) > 20);
        let queue = [&sdr, &pq, &sdr, &hlg, &pq, &pq, &hlg, &sdr];
        let expected = [
            sdr_alone, pq_alone, sdr_alone, hlg_alone, pq_alone, pq_alone, hlg_alone, sdr_alone,
        ];
        for (at, (got, wanted)) in play(&queue).into_iter().zip(expected).enumerate() {
            let is_same = got.iter().zip(wanted).all(|(got, wanted)| got.abs_diff(wanted) <= 4);
            assert!(is_same, "video {at}, {}: {got:?} instead of {wanted:?}", queue[at].0);
        }
    }

    #[test]
    fn a_missing_render_node_is_an_error() {
        let node = PathBuf::from("/dev/example-b");
        let error = GpuVideo::new(options(), node, vec![0], vec![0], |buffer| buffer).err();
        assert!(matches!(error, Some(Error::Setup(reason)) if reason.contains("No such file")));
    }

    #[test]
    fn closing_waits_for_the_render_thread_but_not_forever() {
        for (busy, waited) in [(200, true), (10_000, false)] {
            let (requests, _inbox) = flume::unbounded();
            let (running, ended) = flume::bounded(0);
            let done = Arc::new(AtomicBool::new(false));
            let finish = done.clone();
            let thread = thread::spawn(move || {
                let _running = running;
                thread::sleep(Duration::from_millis(busy));
                finish.store(true, Ordering::Relaxed);
            });
            let start = Instant::now();
            drop(GpuVideo {
                requests,
                thread: Some(thread),
                ended,
                size: (0, 0),
                hdr: Vec::new(),
            });
            assert_eq!(done.load(Ordering::Relaxed), waited);
            assert!(start.elapsed() < Duration::from_secs(5));
        }
    }

    fn render_node() -> PathBuf {
        std::fs::read_dir("/dev/dri")
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.to_string_lossy().contains("renderD"))
            .unwrap()
    }

    #[test]
    #[ignore = "requires libmpv and a graphics card"]
    fn gpu_frames_preserve_ten_bit_gradient() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gradient.y4m");
        let mut data = b"YUV4MPEG2 W1024 H32 F24:1 Ip A1:1 C420p10 XYSCSS=420P10\nFRAME\n".to_vec();
        for _ in 0..32 {
            data.extend((0u16..1024).flat_map(u16::to_le_bytes));
        }
        data.extend([512u16; 16384].into_iter().flat_map(u16::to_le_bytes));
        std::fs::write(&path, data).unwrap();

        let (gpu, gl) = Gpu::open(&render_node()).unwrap();
        for (rgb10_modifiers, rgb10) in [(vec![0], true), (vec![], false)] {
            let (mut video, player, frames) =
                GpuVideo::new(options(), render_node(), vec![0], rgb10_modifiers, |buffer| buffer).unwrap();
            player.load(Load {
                url: path.to_string_lossy().into_owned(),
                ..Default::default()
            });
            video.resize(1024, 32);
            let start = Instant::now();
            let mut most = 0;
            while most <= 200 {
                assert!(start.elapsed() < Duration::from_secs(8));
                let frame = frames.recv_timeout(Duration::from_secs(8)).unwrap().unwrap().image;
                assert_eq!(frame.rgb10, rgb10);
                let (texture, framebuffer) = gpu.attach(&gl, &frame).unwrap();
                let mut row = [0; 4096];
                unsafe {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
                    let into = glow::PixelPackData::Slice(Some(&mut row));
                    gl.read_pixels(0, 16, 1024, 1, glow::RGBA, glow::UNSIGNED_INT_2_10_10_10_REV, into);
                    gl.delete_framebuffer(framebuffer);
                    gl.delete_texture(texture);
                }
                let levels: std::collections::HashSet<_> = row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|pixel| u32::from_le_bytes(*pixel) & 1023)
                    .collect();
                most = most.max(levels.len());
            }
            assert_eq!(most > 256, rgb10, "{most} red levels");
            drop((video, frames));
            assert!(player.shutdown(Duration::from_secs(5)));
        }
    }

    #[test]
    #[ignore = "requires libmpv and a graphics card"]
    fn hdr_frames_keep_the_light_of_the_video() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("light.y4m");
        // 100, 203, 1000 and 4000 nits in PQ.
        let light = [509u16, 573, 723, 855];
        let mut data = b"YUV4MPEG2 W64 H32 F24:1 Ip A1:1 C420p10 XYSCSS=420P10\nFRAME\n".to_vec();
        data.extend((0..64 * 32).flat_map(|at| light[at % 64 / 16].to_le_bytes()));
        data.extend([512u16; 1024].into_iter().flat_map(u16::to_le_bytes));
        std::fs::write(&path, data).unwrap();

        let (gpu, gl) = Gpu::open(&render_node()).unwrap();
        let mut options = options();
        let format = "format=gamma=pq:primaries=bt.2020:colormatrix=bt.2020-ncl";
        options.extra.push(("vf".into(), format.into()));
        let (mut video, player, frames) =
            GpuVideo::new(options, render_node(), vec![0], vec![0], |buffer| buffer).unwrap();
        player.load(Load {
            url: path.to_string_lossy().into_owned(),
            ..Default::default()
        });
        video.resize(64, 32);
        // The red of the four fields, in the first frame with the colors that the app has asked for.
        let next = |is_hdr| {
            let start = Instant::now();
            loop {
                assert!(start.elapsed() < Duration::from_secs(8));
                let frame = frames.recv_timeout(Duration::from_secs(8)).unwrap().unwrap();
                if frame.is_hdr != is_hdr {
                    continue;
                }
                let (texture, framebuffer) = gpu.attach(&gl, &frame.image).unwrap();
                let mut row = [0; 256];
                unsafe {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
                    let into = glow::PixelPackData::Slice(Some(&mut row));
                    gl.read_pixels(0, 16, 64, 1, glow::RGBA, glow::UNSIGNED_INT_2_10_10_10_REV, into);
                    gl.delete_framebuffer(framebuffer);
                    gl.delete_texture(texture);
                }
                let red = |at: usize| u32::from_le_bytes(row[at * 4..][..4].try_into().unwrap()) & 1023;
                if red(8) > 100 {
                    return [red(8), red(24), red(40), red(56)];
                }
            }
        };
        let expected = light.map(|light| (u32::from(light) - 64) * 1023 / 876);
        // mpv does not know the light of the whole picture before the second frame.
        let sdr = || [next(false), next(false), next(false)][2];
        let before = sdr();
        assert!(before[3] > expected[3] + 50, "{before:?}");
        for _ in 0..2 {
            video.set_hdr(&[0]);
            let hdr = next(true);
            let is_exact = hdr.iter().zip(expected).all(|(got, wanted)| got.abs_diff(wanted) <= 2);
            assert!(is_exact, "{hdr:?} instead of {expected:?}");
            video.set_hdr(&[]);
            assert_eq!(sdr(), before);
        }
        drop((video, frames));
        assert!(player.shutdown(Duration::from_secs(5)));
    }

    #[test]
    #[ignore = "requires libmpv and a graphics card"]
    fn gpu_frames() {
        let node = render_node();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.y4m");
        let mut data = b"YUV4MPEG2 W64 H32 F24:1 Ip A1:1 C420jpeg\n".to_vec();
        for y in [60, 180, 60, 180] {
            data.extend_from_slice(b"FRAME\n");
            data.extend_from_slice(&[y; 64 * 32]);
            data.extend_from_slice(&[128; 64 * 16]);
        }
        std::fs::write(&path, data).unwrap();

        let (gpu, gl) = Gpu::open(&node).unwrap();
        let center = |buffer: &DmaBuf| {
            let (texture, framebuffer) = gpu.attach(&gl, buffer).unwrap();
            let (x, y) = (buffer.width as i32 / 2, buffer.height as i32 / 2);
            let mut pixel = [0; 4];
            unsafe {
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
                let into = glow::PixelPackData::Slice(Some(&mut pixel));
                gl.read_pixels(x, y, 1, 1, glow::RGBA, glow::UNSIGNED_BYTE, into);
                gl.delete_framebuffer(framebuffer);
                gl.delete_texture(texture);
            }
            assert_eq!(pixel[3], 255);
            pixel[0]
        };

        let (mut video, player, frames) = GpuVideo::new(options(), node, vec![0], vec![0], |buffer| buffer).unwrap();
        let load = Load {
            url: path.to_string_lossy().into_owned(),
            ..Default::default()
        };
        player.load(load.clone());
        video.resize(128, 64);
        let next = || frames.recv_timeout(Duration::from_secs(8)).unwrap().unwrap().image;
        let held = next();
        let first = center(&held);
        let mut others = Vec::new();
        for _ in 0..24 {
            let frame = next();
            assert_eq!((frame.width, frame.height), (128, 64));
            assert!(!Arc::ptr_eq(&frame, &held));
            others.push(center(&frame));
        }
        assert_eq!(center(&held), first);
        assert!(others.iter().any(|pixel| (30..90).contains(pixel)) && others.iter().any(|pixel| *pixel > 140));

        video.resize(64, 48);
        while next().width != 64 {}

        player.set_paused(true);
        while !player.state().paused {
            thread::sleep(Duration::from_millis(5));
        }
        player.stop();
        assert!(player.state().paused);
        drop(video);
        let mut video = SoftwareVideo::attach(player.clone()).unwrap();
        player.load(load);
        let start = Instant::now();
        while video.frame(128, 64).is_none() {
            assert!(start.elapsed() < Duration::from_secs(8));
            thread::sleep(Duration::from_millis(5));
        }
        drop((video, frames));
        assert!(player.shutdown(Duration::from_secs(5)));
    }
}
