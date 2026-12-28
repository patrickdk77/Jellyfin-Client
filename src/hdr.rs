//! HDR on Linux with Wayland. The video gets a surface of its own below the window, and the desktop puts both together.
//! The window stays SDR and is transparent where the video is.

use gpui_kit::{Bounds, DevicePixels, DmaBufFrame, Global, Pixels, Size, Window};
use jfc_core::mpv::Light;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use std::{
    mem::{ManuallyDrop, replace, take},
    os::fd::AsFd,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
    backend::{Backend, ObjectId},
    delegate_noop, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer::{self, WlBuffer},
        wl_callback::{self, WlCallback},
        wl_compositor::WlCompositor,
        wl_region::WlRegion,
        wl_registry::{self, WlRegistry},
        wl_subcompositor::WlSubcompositor,
        wl_subsurface::WlSubsurface,
        wl_surface::WlSurface,
    },
};
use wayland_protocols::wp::{
    color_management::v1::client::{
        wp_color_management_surface_feedback_v1::{self as feedback, WpColorManagementSurfaceFeedbackV1},
        wp_color_management_surface_v1::WpColorManagementSurfaceV1,
        wp_color_manager_v1::{self as manager, Feature, Primaries, RenderIntent, TransferFunction, WpColorManagerV1},
        wp_image_description_creator_params_v1::WpImageDescriptionCreatorParamsV1,
        wp_image_description_info_v1::{self as info, WpImageDescriptionInfoV1},
        wp_image_description_v1::{self as description, WpImageDescriptionV1},
    },
    linux_dmabuf::zv1::client::{
        zwp_linux_buffer_params_v1::{self as params, ZwpLinuxBufferParamsV1},
        zwp_linux_dmabuf_v1::{self as dmabuf, ZwpLinuxDmabufV1},
    },
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
};

/// Ten bits for each color. The other two mean nothing, so nothing of the desktop shines through.
const XBGR2101010: u32 = u32::from_le_bytes(*b"XB30");

static IS_OFFERED: AtomicBool = AtomicBool::new(false);

/// Whether the desktop can take HDR. The monitor can still be in SDR mode.
pub(super) fn is_offered() -> bool {
    IS_OFFERED.load(Ordering::Relaxed)
}

/// No video can be in HDR from now on.
pub(super) fn withdraw() {
    IS_OFFERED.store(false, Ordering::Relaxed);
}

/// Whose colors an image description has.
#[derive(Clone, Copy)]
enum Colors {
    Screen,
    Video,
}

/// What the desktop has said.
#[derive(Default)]
struct Answers {
    intents: Vec<RenderIntent>,
    features: Vec<Feature>,
    transfers: Vec<TransferFunction>,
    primaries: Vec<Primaries>,
    /// What a buffer in `XBGR2101010` may look like. Empty as soon as the desktop has refused one.
    modifiers: Vec<u64>,
    /// The answer to `create`, or `None` if the desktop has refused the buffer.
    created: Option<WlBuffer>,
    /// White of the interface and the brightest light that the colors of the screen have.
    white: u32,
    brightest: u32,
    /// The brightest light that the screen can show. GNOME 48 does not say it.
    limit: Option<u32>,
    /// Whether the colors of the screen are the ones of HDR.
    is_wide: bool,
    is_hdr: bool,
    /// The colors of the video, as soon as the desktop has taken them.
    video: Option<WpImageDescriptionV1>,
    /// The frames that the desktop still reads.
    held: Vec<(WlBuffer, Arc<DmaBufFrame>)>,
    /// Comes when the new place of the video is on the screen, together with what the window has drawn for it.
    placed: Option<WlCallback>,
}

impl Answers {
    fn takes_hdr(&self) -> bool {
        self.features.contains(&Feature::Parametric)
            && self.intents.contains(&RenderIntent::Perceptual)
            && self.transfers.contains(&TransferFunction::St2084Pq)
            && self.primaries.contains(&Primaries::Bt2020)
            && !self.modifiers.is_empty()
    }
}

/// In SDR mode nothing on the screen is brighter than white. The units are nits. KDE says so only of a screen at full
/// brightness, but its colors are the ones of the monitor then and not BT.2020.
fn shows_hdr(white: u32, brightest: u32, limit: Option<u32>, is_wide: bool) -> bool {
    is_wide && limit.unwrap_or(brightest) > white
}

struct Globals {
    compositor: WlCompositor,
    subcompositor: WlSubcompositor,
    viewporter: WpViewporter,
    dmabuf: ZwpLinuxDmabufV1,
    manager: WpColorManagerV1,
}

/// The surface with the video.
struct Picture {
    surface: WlSurface,
    subsurface: WlSubsurface,
    viewport: WpViewport,
    colors: WpColorManagementSurfaceV1,
    /// The colors that the desktop has for it.
    known: Option<WpImageDescriptionV1>,
    /// x, y, width and height in the window.
    place: [i32; 4],
    /// The size of the frame that is there.
    size: Size<DevicePixels>,
    is_shown: bool,
    is_above: bool,
    /// Whether a change waits for what the window draws next.
    is_synced: bool,
}

/// The app has one for its whole life.
pub(super) struct Layer {
    /// These two are never dropped, not even if the desktop cannot show HDR. It goes on to send events to the queue, and
    /// gpui closes the connection when the app ends.
    connection: ManuallyDrop<Connection>,
    queue: ManuallyDrop<EventQueue<Answers>>,
    answers: Answers,
    globals: Globals,
    window: WlSurface,
    /// Nobody needs it before the first HDR video.
    picture: Option<Picture>,
    /// The light that the desktop was told last.
    light: Option<Light>,
    buffers: Vec<(Weak<DmaBufFrame>, WlBuffer)>,
    /// The size of the last buffers that the desktop has taken.
    taken: Option<Size<DevicePixels>>,
    /// Cinnamon puts its windows together in SDR, and passes on the light of a video only if nothing else is on the screen.
    has_to_be_alone: bool,
}

impl Global for Layer {}

impl Layer {
    /// `None` if the desktop cannot show HDR, or if it shares no kind of buffer for that with the graphics card.
    pub(super) fn new(window: &Window) -> Option<Self> {
        let drawn = window.gpu_specs()?.dma_buf?.rgb10_modifiers;
        let (RawWindowHandle::Wayland(surface), RawDisplayHandle::Wayland(display)) = (
            HasWindowHandle::window_handle(window).ok()?.as_raw(),
            window.display_handle().ok()?.as_raw(),
        ) else {
            return None;
        };
        let connection = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let connection = ManuallyDrop::new(Connection::from_backend(connection));
        let window = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast()) }.ok()?;
        let window = WlSurface::from_id(&connection, window).ok()?;
        let (list, queue) = registry_queue_init::<Answers>(&connection).ok()?;
        let mut queue = ManuallyDrop::new(queue);
        let handle = queue.handle();
        // Without it there is nothing to ask the desktop for, and nobody would read the answers.
        let manager = list.bind(&handle, 1..=2, ()).ok()?;
        let globals = Globals {
            compositor: list.bind(&handle, 4..=4, ()).ok()?,
            subcompositor: list.bind(&handle, 1..=1, ()).ok()?,
            viewporter: list.bind(&handle, 1..=1, ()).ok()?,
            // Version 3 lists the modifiers in events.
            dmabuf: list.bind(&handle, 3..=3, ()).ok()?,
            manager,
        };
        let mut answers = Answers::default();
        queue.roundtrip(&mut answers).ok()?;
        answers.modifiers.retain(|modifier| drawn.contains(modifier));
        if !answers.takes_hdr() {
            return None;
        }
        let feedback = globals.manager.get_surface_feedback(&window, &handle, ());
        feedback.get_preferred_parametric(&handle, Colors::Screen);
        let _ = connection.flush();
        IS_OFFERED.store(true, Ordering::Relaxed);
        Some(Self {
            connection,
            queue,
            answers,
            globals,
            window,
            picture: None,
            light: None,
            buffers: Vec::new(),
            taken: None,
            has_to_be_alone: std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|name| name.contains("Cinnamon")),
        })
    }

    /// The modifiers for the frames of a video with this `light`. Empty if the screen is not in HDR mode.
    pub(super) fn modifiers(&mut self, light: Option<Light>) -> &[u64] {
        self.follow();
        let Some(light) = light.filter(|_| self.answers.is_hdr) else {
            return &[];
        };
        if self.light != Some(light) {
            self.light = Some(light);
            self.describe(light);
        }
        let _ = self.connection.flush();
        match self.answers.video {
            Some(_) => &self.answers.modifiers,
            None => &[],
        }
    }

    /// Tells the desktop the colors of a video. The ones of the video before stay until the answer is here.
    fn describe(&self, light: Light) {
        let handle = self.queue.handle();
        let creator = self.globals.manager.create_parametric_creator(&handle, ());
        creator.set_tf_named(TransferFunction::St2084Pq);
        creator.set_primaries_named(Primaries::Bt2020);
        let has_mastering = self.answers.features.contains(&Feature::SetMasteringDisplayPrimaries);
        let limits = Limits::new(light, has_mastering, self.globals.manager.version());
        if let Some([min, max]) = limits.mastering {
            creator.set_mastering_luminance(min, max);
        }
        if let Some([rx, ry, gx, gy, bx, by, wx, wy]) = limits.primaries {
            creator.set_mastering_display_primaries(rx, ry, gx, gy, bx, by, wx, wy);
        }
        if let Some(peak) = limits.peak {
            creator.set_max_cll(peak);
        }
        if let Some(average) = limits.average {
            creator.set_max_fall(average);
        }
        creator.create(&handle, Colors::Video);
    }

    /// Reads the answers of the desktop. When the video is at its new place, its frames no longer wait for the window.
    fn follow(&mut self) {
        let _ = self.queue.dispatch_pending(&mut self.answers);
        if let Some(picture) = &mut self.picture
            && picture.is_shown
            && picture.is_synced
            && self.answers.placed.is_none()
        {
            picture.is_synced = false;
            picture.subsurface.set_desync();
        }
    }

    fn describe_buffer(&self, frame: &DmaBufFrame) -> ZwpLinuxBufferParamsV1 {
        let params = self.globals.dmabuf.create_params(&self.queue.handle(), ());
        let [high, low] = [(frame.modifier >> 32) as u32, frame.modifier as u32];
        params.add(frame.fd.as_fd(), 0, frame.offset, frame.stride, high, low);
        params
    }

    /// Whether the desktop can read this frame. If not, videos stay in SDR from now on.
    /// The desktop ends the app for a buffer that it cannot read, unless it is asked with `create`. That takes a moment,
    /// so only the first frame of each size goes that way. The others have the same layout and come from the same card.
    pub(super) fn takes(&mut self, frame: &Arc<DmaBufFrame>) -> bool {
        if self.taken != Some(frame.size) && !self.answers.modifiers.is_empty() {
            let (width, height) = (frame.size.width.0, frame.size.height.0);
            self.describe_buffer(frame)
                .create(width, height, XBGR2101010, params::Flags::empty());
            let _ = self.queue.roundtrip(&mut self.answers);
            if let Some(buffer) = self.answers.created.take() {
                self.buffers.push((Arc::downgrade(frame), buffer));
                self.taken = Some(frame.size);
            } else {
                self.answers.modifiers.clear();
                withdraw();
            }
        }
        !self.answers.modifiers.is_empty()
    }

    fn attach(&mut self, frame: &Arc<DmaBufFrame>) {
        self.follow();
        let handle = self.queue.handle();
        self.buffers.retain(|(frame, buffer)| {
            let is_used = frame.strong_count() > 0;
            if !is_used {
                buffer.destroy();
            }
            is_used
        });
        let known = self
            .buffers
            .iter()
            .find(|(known, _)| known.as_ptr() == Arc::as_ptr(frame));
        let buffer = match known {
            Some((_, buffer)) => buffer.clone(),
            None => {
                let params = self.describe_buffer(frame);
                let (width, height) = (frame.size.width.0, frame.size.height.0);
                let buffer = params.create_immed(width, height, XBGR2101010, params::Flags::empty(), &handle, ());
                params.destroy();
                self.buffers.push((Arc::downgrade(frame), buffer.clone()));
                buffer
            }
        };
        let Some(picture) = &mut self.picture else { return };
        if let Some(colors) = &self.answers.video
            && picture.known.as_ref() != Some(colors)
        {
            picture.colors.set_image_description(colors, RenderIntent::Perceptual);
            picture.known = Some(colors.clone());
        }
        picture.size = frame.size;
        picture.surface.attach(Some(&buffer), 0, 0);
        picture.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.answers.held.push((buffer, frame.clone()));
    }

    /// Shows the next frame at once, if the video is on the screen. `false` if it has another size than the one before.
    /// The window has to draw then, or the desktop would squeeze the frame into the old place.
    pub(super) fn show(&mut self, frame: &Arc<DmaBufFrame>) -> bool {
        let Some(picture) = self.picture.as_ref().filter(|picture| picture.is_shown) else {
            return true;
        };
        let has_place = picture.size == frame.size;
        if has_place {
            self.attach(frame);
            self.commit();
        }
        has_place
    }

    /// Puts the video at `place`, in one step with what the window draws now.
    pub(super) fn place(&mut self, frame: &Arc<DmaBufFrame>, place: Bounds<Pixels>) {
        // The window can have something to show again.
        self.raise(false);
        let place = whole(place);
        let globals = &self.globals;
        let handle = self.queue.handle();
        let picture = self.picture.get_or_insert_with(|| {
            let surface = globals.compositor.create_surface(&handle, ());
            let subsurface = globals
                .subcompositor
                .get_subsurface(&surface, &self.window, &handle, ());
            subsurface.place_below(&self.window);
            // The pointer belongs to the window.
            let nowhere = globals.compositor.create_region(&handle, ());
            surface.set_input_region(Some(&nowhere));
            nowhere.destroy();
            // Cinnamon takes the two bits of a frame that mean nothing for opacity.
            let everywhere = globals.compositor.create_region(&handle, ());
            everywhere.add(0, 0, i32::MAX, i32::MAX);
            surface.set_opaque_region(Some(&everywhere));
            everywhere.destroy();
            Picture {
                viewport: globals.viewporter.get_viewport(&surface, &handle, ()),
                colors: globals.manager.get_surface(&surface, &handle, ()),
                surface,
                subsurface,
                known: None,
                place: [0; 4],
                size: Size::default(),
                is_shown: false,
                is_above: false,
                is_synced: false,
            }
        });
        let is_new = !replace(&mut picture.is_shown, true) || picture.size != frame.size;
        if !is_new && picture.place == place {
            return;
        }
        picture.place = place;
        let [x, y, width, height] = place;
        picture.subsurface.set_position(x, y);
        picture.viewport.set_destination(width, height);
        // gpui can take a while from drawing to handing over, and frames of the video come in between.
        picture.is_synced = true;
        picture.subsurface.set_sync();
        self.answers.placed = Some(picture.surface.frame(&handle, ()));
        if is_new {
            self.attach(frame);
        }
        self.commit();
    }

    /// Puts the video above a window that shows nothing, for a desktop that needs it, and below it again.
    /// This does not wait for the next picture of the window. The desktop asks a window that is covered for none, so gpui
    /// would wait for ever.
    pub(super) fn raise(&mut self, is_alone: bool) {
        let is_above = is_alone && self.has_to_be_alone;
        let Some(picture) = self.picture.as_mut().filter(|picture| picture.is_shown) else {
            return;
        };
        if picture.is_above == is_above {
            return;
        }
        picture.is_above = is_above;
        if is_above {
            picture.subsurface.place_above(&self.window);
        } else {
            picture.subsurface.place_below(&self.window);
        }
        self.window.commit();
        let _ = self.connection.flush();
    }

    fn commit(&self) {
        if let Some(picture) = &self.picture {
            picture.surface.commit();
            let _ = self.connection.flush();
        }
    }

    /// Takes the video off the screen, in one step with what the window draws next.
    pub(super) fn hide(&mut self) {
        self.raise(false);
        let Some(picture) = self.picture.as_mut().filter(|picture| picture.is_shown) else {
            return;
        };
        picture.is_shown = false;
        picture.is_synced = true;
        picture.subsurface.set_sync();
        picture.surface.attach(None, 0, 0);
        self.commit();
        // Nobody draws into these frames again.
        for (_, buffer) in self.buffers.drain(..) {
            buffer.destroy();
        }
        self.answers.held.clear();
    }
}

/// Whole pixels, and at least all of `place`. The window covers what is too much, but the desktop would show in a gap.
fn whole(place: Bounds<Pixels>) -> [i32; 4] {
    let [left, top] = [place.left(), place.top()].map(|side| f32::from(side).floor() as i32);
    let [right, bottom] = [place.right(), place.bottom()].map(|side| f32::from(side).ceil() as i32);
    [left, top, (right - left).max(1), (bottom - top).max(1)]
}

/// `Light` in the units of the protocol. Values that contradict each other are missing, because the desktop would end the
/// app for them.
#[derive(Debug, Default, PartialEq)]
struct Limits {
    mastering: Option<[u32; 2]>,
    primaries: Option<[i32; 8]>,
    peak: Option<u32>,
    average: Option<u32>,
}

impl Limits {
    /// Up to version 1 of the protocol, a video may not be brighter than the screen of its makers.
    fn new(light: Light, has_mastering: bool, version: u32) -> Self {
        let whole = |value: f64| (1. ..=10_000.).contains(&value).then(|| value.round() as u32);
        let min = (light.min.max(0.) * 10_000.).round() as u32;
        let max = whole(light.max).filter(|max| has_mastering && min < max * 10_000);
        let mastering = max.map(|max| [min, max]);
        let fits = |value: &u32| version > 1 || max.is_none_or(|max| *value <= max && min < value * 10_000);
        let peak = whole(light.peak).filter(fits);
        let average = whole(light.average).filter(fits);
        let primaries = light
            .primaries
            .filter(|primaries| mastering.is_some() && are_colors(primaries));
        Self {
            mastering,
            primaries: primaries.map(|values| values.map(|value| (value * 1_000_000.).round() as i32)),
            peak,
            average: average.filter(|average| peak.is_none_or(|peak| *average <= peak)),
        }
    }
}

/// Whether red, green, blue and white exist, and the first three are apart from each other.
fn are_colors(&[rx, ry, gx, gy, bx, by, wx, wy]: &[f64; 8]) -> bool {
    let area = (gx - rx) * (by - ry) - (bx - rx) * (gy - ry);
    [rx + ry, gx + gy, bx + by, wx + wy].iter().all(|sum| *sum < 1.001) && area.abs() > 0.001
}

impl Dispatch<WlRegistry, GlobalListContents> for Answers {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpLinuxDmabufV1, ()> for Answers {
    fn event(
        answers: &mut Self,
        _: &ZwpLinuxDmabufV1,
        event: dmabuf::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let dmabuf::Event::Modifier {
            format: XBGR2101010,
            modifier_hi,
            modifier_lo,
        } = event
        {
            answers
                .modifiers
                .push(u64::from(modifier_hi) << 32 | u64::from(modifier_lo));
        }
    }
}

impl Dispatch<WpColorManagerV1, ()> for Answers {
    fn event(
        answers: &mut Self,
        _: &WpColorManagerV1,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            manager::Event::SupportedIntent {
                render_intent: WEnum::Value(intent),
            } => answers.intents.push(intent),
            manager::Event::SupportedFeature {
                feature: WEnum::Value(feature),
            } => answers.features.push(feature),
            manager::Event::SupportedTfNamed {
                tf: WEnum::Value(transfer),
            } => answers.transfers.push(transfer),
            manager::Event::SupportedPrimariesNamed {
                primaries: WEnum::Value(primaries),
            } => {
                answers.primaries.push(primaries);
            }
            _ => (),
        }
    }
}

impl Dispatch<WpColorManagementSurfaceFeedbackV1, ()> for Answers {
    fn event(
        _: &mut Self,
        feedback: &WpColorManagementSurfaceFeedbackV1,
        event: feedback::Event,
        _: &(),
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        // The window is on another monitor, or the user has switched HDR on or off.
        if matches!(
            event,
            feedback::Event::PreferredChanged { .. } | feedback::Event::PreferredChanged2 { .. }
        ) {
            feedback.get_preferred_parametric(handle, Colors::Screen);
        }
    }
}

impl Dispatch<WpImageDescriptionV1, Colors> for Answers {
    fn event(
        answers: &mut Self,
        colors: &WpImageDescriptionV1,
        event: description::Event,
        whose: &Colors,
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        let is_ready = match event {
            description::Event::Ready { .. } | description::Event::Ready2 { .. } => true,
            description::Event::Failed { .. } => false,
            _ => return,
        };
        match whose {
            Colors::Video => {
                let new = is_ready.then(|| colors.clone());
                if let Some(old) = replace(&mut answers.video, new) {
                    old.destroy();
                }
                if !is_ready {
                    colors.destroy();
                }
            }
            Colors::Screen => {
                if is_ready {
                    colors.get_information(handle, ());
                }
                colors.destroy();
            }
        }
    }
}

impl Dispatch<WpImageDescriptionInfoV1, ()> for Answers {
    fn event(
        answers: &mut Self,
        _: &WpImageDescriptionInfoV1,
        event: info::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            info::Event::Luminances {
                reference_lum, max_lum, ..
            } => (answers.white, answers.brightest) = (reference_lum, max_lum),
            info::Event::TargetLuminance { max_lum, .. } => answers.limit = Some(max_lum),
            info::Event::PrimariesNamed {
                primaries: WEnum::Value(primaries),
            } => answers.is_wide = primaries == Primaries::Bt2020,
            info::Event::Done => {
                let (limit, is_wide) = (answers.limit.take(), take(&mut answers.is_wide));
                answers.is_hdr = shows_hdr(answers.white, answers.brightest, limit, is_wide);
            }
            _ => (),
        }
    }
}

impl Dispatch<ZwpLinuxBufferParamsV1, ()> for Answers {
    fn event(
        answers: &mut Self,
        params: &ZwpLinuxBufferParamsV1,
        event: params::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let params::Event::Created { buffer } = event {
            answers.created = Some(buffer);
        }
        params.destroy();
    }

    event_created_child!(Answers, ZwpLinuxBufferParamsV1, [
        params::EVT_CREATED_OPCODE => (WlBuffer, ()),
    ]);
}

impl Dispatch<WlBuffer, ()> for Answers {
    fn event(
        answers: &mut Self,
        buffer: &WlBuffer,
        event: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            answers.held.retain(|(held, _)| held != buffer);
        }
    }
}

impl Dispatch<WlCallback, ()> for Answers {
    fn event(
        answers: &mut Self,
        callback: &WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        answers.placed.take_if(|placed| placed == callback);
    }
}

delegate_noop!(Answers: ignore WlSurface);
delegate_noop!(Answers: WlCompositor);
delegate_noop!(Answers: WlRegion);
delegate_noop!(Answers: WlSubcompositor);
delegate_noop!(Answers: WlSubsurface);
delegate_noop!(Answers: WpViewporter);
delegate_noop!(Answers: WpViewport);
delegate_noop!(Answers: WpColorManagementSurfaceV1);
delegate_noop!(Answers: WpImageDescriptionCreatorParamsV1);

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px, size};

    const FILM: Light = Light {
        min: 0.005,
        max: 1000.,
        peak: 900.,
        average: 400.,
        primaries: Some([0.68, 0.32, 0.265, 0.69, 0.15, 0.06, 0.3127, 0.329]),
    };

    #[test]
    fn the_desktop_gets_the_light_of_the_film() {
        let limits = Limits::new(FILM, true, 1);
        assert_eq!(limits.mastering, Some([50, 1000]));
        assert_eq!(limits.primaries.unwrap()[..2], [680_000, 320_000]);
        assert_eq!((limits.peak, limits.average), (Some(900), Some(400)));
        // Some desktops do not take what the screen of the makers could show.
        let limits = Limits::new(FILM, false, 1);
        assert_eq!((limits.mastering, limits.primaries), (None, None));
        assert_eq!((limits.peak, limits.average), (Some(900), Some(400)));
    }

    #[test]
    fn a_film_can_be_brighter_than_the_screen_of_its_makers() {
        let film = Light { peak: 1400., ..FILM };
        let limits = |version| Limits::new(film, true, version);
        assert_eq!((limits(1).mastering, limits(1).peak), (Some([50, 1000]), None));
        assert_eq!((limits(2).mastering, limits(2).peak), (Some([50, 1000]), Some(1400)));
        let film = Light { average: 1500., ..film };
        assert_eq!(Limits::new(film, true, 2).average, None);
    }

    #[test]
    fn a_film_with_wrong_light_does_not_end_the_app() {
        assert_eq!(Limits::new(Light::default(), true, 1), Limits::default());
        let limits = |change: fn(&mut Light)| {
            let mut light = FILM;
            change(&mut light);
            let limits = Limits::new(light, true, 1);
            (limits.mastering, limits.peak, limits.average)
        };
        let mastering = Some([50, 1000]);
        assert_eq!(limits(|light| light.peak = 4000.), (mastering, None, Some(400)));
        assert_eq!(limits(|light| light.average = 950.), (mastering, Some(900), None));
        assert_eq!(limits(|light| light.max = 100_000.), (None, Some(900), Some(400)));
        assert_eq!(limits(|light| light.min = 1000.), (None, Some(900), Some(400)));
        assert_eq!(limits(|light| light.max = f64::NAN), (None, Some(900), Some(400)));
        // Less than a whole number apart.
        let light = Light {
            min: 0.99996,
            max: 1.,
            ..Default::default()
        };
        assert_eq!(Limits::new(light, true, 2), Limits::default());
    }

    #[test]
    fn wrong_colors_stay_away_from_the_desktop() {
        let has_primaries = |change: fn(&mut [f64; 8])| {
            let mut film = FILM;
            change(film.primaries.as_mut().unwrap());
            Limits::new(film, true, 1).primaries.is_some()
        };
        assert!(has_primaries(|_| ()));
        assert!(has_primaries(
            |p| *p = [0.708, 0.292, 0.17, 0.797, 0.131, 0.046, 0.3127, 0.329]
        ));
        assert!(!has_primaries(|p| *p = [0.3127, 0.329].repeat(4).try_into().unwrap()));
        assert!(!has_primaries(|p| p[0] = 0.9));
        assert!(!has_primaries(|p| p[7] = f64::NAN));
    }

    #[test]
    fn the_screen_decides_about_hdr() {
        // GNOME 48 in both modes, and GNOME 50 in both modes.
        assert!(shows_hdr(203, 10_000, None, true));
        assert!(!shows_hdr(80, 80, None, false));
        assert!(shows_hdr(203, 10_000, Some(10_000), true));
        assert!(!shows_hdr(80, 80, Some(80), false));
        // HDR colors on a screen that has no more light than white.
        assert!(!shows_hdr(203, 10_000, Some(203), true));
        // KDE in SDR mode, on a monitor at 60 % brightness and on a laptop, where white can get brighter.
        assert!(!shows_hdr(122, 200, Some(200), false));
        assert!(!shows_hdr(200, 200, Some(385), false));
        // KDE in HDR mode, and Cinnamon.
        assert!(shows_hdr(203, 1000, Some(1000), true));
        assert!(shows_hdr(203, 10_000, Some(1000), true));
    }

    #[test]
    fn no_gap_between_the_video_and_its_bars() {
        let place = Bounds::new(point(px(10.4), px(0.)), size(px(100.2), px(50.)));
        assert_eq!(whole(place), [10, 0, 101, 50]);
        assert_eq!(whole(Bounds::default()), [0, 0, 1, 1]);
    }

    #[test]
    fn a_desktop_without_pq_stays_in_sdr() {
        let answers = |transfer| Answers {
            intents: vec![RenderIntent::Perceptual],
            features: vec![Feature::Parametric],
            transfers: vec![transfer],
            primaries: vec![Primaries::Srgb, Primaries::Bt2020],
            modifiers: vec![0],
            ..Default::default()
        };
        assert!(answers(TransferFunction::St2084Pq).takes_hdr());
        assert!(!answers(TransferFunction::Gamma22).takes_hdr());
        // No kind of buffer that the graphics card can draw into.
        let mut answers = answers(TransferFunction::St2084Pq);
        answers.modifiers.clear();
        assert!(!answers.takes_hdr());
    }
}
