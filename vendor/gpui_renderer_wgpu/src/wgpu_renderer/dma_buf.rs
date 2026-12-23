use super::{InstanceBinding, WgpuRendererCore, WgpuResources};
use anyhow::{Context as _, Result};
use ash::{ext, khr, vk};
use gpui::{
    AtlasTextureId, AtlasTextureKind, AtlasTile, Bounds, DmaBufFrame, DmaBufSupport,
    PolychromeSprite, Scene, TileId, point,
};
use std::{
    iter, mem,
    path::Path,
    sync::{Arc, Weak},
};
use wgpu::hal::{self, CommandEncoder as _, api::Vulkan};

#[derive(Clone)]
pub(super) struct ImportedFrame {
    frame: Weak<DmaBufFrame>,
    texture: wgpu::Texture,
    pub(super) bind_group: wgpu::BindGroup,
}

pub(super) struct FrameSurface {
    pub(super) index: usize,
    pub(super) instances: InstanceBinding,
    pub(super) imported: ImportedFrame,
    frame: Arc<DmaBufFrame>,
}

impl WgpuResources {
    pub(super) fn dma_buf_support(&self) -> Option<DmaBufSupport> {
        let device = unsafe { self.device.as_hal::<Vulkan>() }?;
        let extensions = device.enabled_device_extensions();
        let importable = [
            khr::external_memory_fd::NAME,
            ext::external_memory_dma_buf::NAME,
            ext::image_drm_format_modifier::NAME,
        ]
        .iter()
        .all(|name| extensions.contains(name));
        if !importable {
            return None;
        }

        let instance = device.shared_instance().raw_instance();
        let physical_device = device.raw_physical_device();
        let mut node = vk::PhysicalDeviceDrmPropertiesEXT::default();
        let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut node);
        unsafe { instance.get_physical_device_properties2(physical_device, &mut properties) };
        if node.has_render != vk::TRUE {
            return None;
        }
        let node = format!("/sys/dev/char/{}:{}", node.render_major, node.render_minor);
        let render_node = Path::new("/dev/dri").join(std::fs::read_link(node).ok()?.file_name()?);

        let query = |format, modifiers: &mut [vk::DrmFormatModifierPropertiesEXT]| {
            let mut list = vk::DrmFormatModifierPropertiesListEXT::default();
            if !modifiers.is_empty() {
                list = list.drm_format_modifier_properties(modifiers);
            }
            let mut properties = vk::FormatProperties2::default().push_next(&mut list);
            unsafe {
                instance.get_physical_device_format_properties2(
                    physical_device,
                    format,
                    &mut properties,
                )
            };
            list.drm_format_modifier_count as usize
        };
        let sampled = vk::FormatFeatureFlags::SAMPLED_IMAGE
            | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR;
        let single_plane = |format| -> Vec<u64> {
            let mut modifiers = vec![Default::default(); query(format, &mut [])];
            let count = query(format, &mut modifiers);
            modifiers
                .iter()
                .take(count)
                .filter(|modifier| {
                    modifier.drm_format_modifier_plane_count == 1
                        && modifier
                            .drm_format_modifier_tiling_features
                            .contains(sampled)
                })
                .map(|modifier| modifier.drm_format_modifier)
                .collect()
        };
        let modifiers = single_plane(vk::Format::R8G8B8A8_UNORM);
        (!modifiers.is_empty()).then(|| DmaBufSupport {
            render_node,
            modifiers,
            rgb10_modifiers: single_plane(vk::Format::A2B10G10R10_UNORM_PACK32),
        })
    }
}

impl WgpuRendererCore {
    pub(super) fn prepare_frame_surfaces(
        &mut self,
        scene: &Scene,
        instance_offset: &mut u64,
    ) -> Result<Vec<FrameSurface>> {
        self.resources
            .imported_frames
            .retain(|imported| imported.frame.strong_count() > 0);

        let mut surfaces = Vec::new();
        for (index, surface) in scene.surfaces.iter().enumerate() {
            let Some(frame) = &surface.frame else {
                continue;
            };
            let Some(imported) = self.imported_frame(frame) else {
                continue;
            };
            let sprite = PolychromeSprite {
                order: 0,
                pad: 0,
                tile: AtlasTile {
                    texture_id: AtlasTextureId {
                        index: 0,
                        kind: AtlasTextureKind::Polychrome,
                    },
                    tile_id: TileId(0),
                    padding: 0,
                    bounds: Bounds::new(point(0.into(), 0.into()), frame.size),
                },
                grayscale: false.into(),
                opacity: surface.opacity,
                bounds: surface.bounds,
                content_mask: surface.content_mask.clone(),
                corner_radii: surface.corner_radii,
            };
            surfaces.push(FrameSurface {
                index,
                instances: self.write_instance_binding(
                    "frame_surface_bind_group",
                    instance_offset,
                    &[sprite],
                )?,
                imported,
                frame: frame.clone(),
            });
        }
        Ok(surfaces)
    }

    fn imported_frame(&mut self, frame: &Arc<DmaBufFrame>) -> Option<ImportedFrame> {
        let cached = self
            .resources
            .imported_frames
            .iter()
            .find(|imported| imported.frame.as_ptr() == Arc::as_ptr(frame));
        if let Some(imported) = cached {
            return Some(imported.clone());
        }
        if frame.import_error.get().is_some() {
            return None;
        }

        let texture = match self.resources.import(frame) {
            Ok(texture) => texture,
            Err(error) => {
                let lost = error
                    .downcast_ref::<hal::DeviceError>()
                    .is_some_and(|error| matches!(error, hal::DeviceError::Lost));
                if !lost {
                    log::error!("could not import a DMA-BUF: {error:#}");
                    frame.import_error.set(format!("{error:#}")).ok();
                }
                return None;
            }
        };
        let imported = ImportedFrame {
            frame: Arc::downgrade(frame),
            bind_group: self.create_texture_bind_group(
                "imported_frame_bind_group",
                &texture.create_view(&wgpu::TextureViewDescriptor::default()),
            ),
            texture,
        };
        self.resources.imported_frames.push(imported.clone());
        Some(imported)
    }

    /// Submits `commands`, which draw `surfaces`, and keeps their frames until the GPU has read them.
    pub(super) fn submit(&self, commands: wgpu::CommandBuffer, surfaces: Vec<FrameSurface>) {
        let queue = &self.resources.queue;
        if surfaces.is_empty() {
            queue.submit(iter::once(commands));
            return;
        }
        queue.submit([
            self.transfer_frames(&surfaces, true),
            commands,
            self.transfer_frames(&surfaces, false),
        ]);
        let frames: Vec<_> = surfaces.into_iter().map(|surface| surface.frame).collect();
        queue.on_submitted_work_done(move || drop(frames));
    }

    /// Takes the images over from the API that wrote them, or gives them back.
    fn transfer_frames(&self, surfaces: &[FrameSurface], acquire: bool) -> wgpu::CommandBuffer {
        let device = &self.resources.device;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("transfer_frames_encoder"),
        });
        let Some(device) = (unsafe { device.as_hal::<Vulkan>() }) else {
            return encoder.finish();
        };
        // wgpu-hal maps `STORAGE_READ_WRITE` to `VK_IMAGE_LAYOUT_GENERAL`, the layout of an image
        // that another API owns.
        let mut usage = hal::StateTransition {
            from: wgpu::TextureUses::STORAGE_READ_WRITE,
            to: wgpu::TextureUses::RESOURCE,
        };
        let mut owner = hal::QueueFamilyOwnershipTransfer {
            src: hal::QueueFamily::External,
            dst: hal::QueueFamily::Explicit(device.queue_family_index()),
        };
        if !acquire {
            mem::swap(&mut usage.from, &mut usage.to);
            mem::swap(&mut owner.src, &mut owner.dst);
        }
        for (index, surface) in surfaces.iter().enumerate() {
            let repeated = surfaces[..index]
                .iter()
                .any(|earlier| Arc::ptr_eq(&earlier.frame, &surface.frame));
            if repeated {
                continue;
            }
            unsafe {
                let Some(texture) = surface.imported.texture.as_hal::<Vulkan>() else {
                    continue;
                };
                encoder.as_hal_mut::<Vulkan, _, _>(|encoder| {
                    if let Some(encoder) = encoder {
                        encoder.transition_textures(iter::once(hal::TextureBarrier {
                            texture: &*texture,
                            range: wgpu::wgt::ImageSubresourceRange::default(),
                            usage: usage.clone(),
                            queue_family_ownership_transfer: Some(owner),
                        }));
                    }
                });
            }
        }
        encoder.finish()
    }
}

impl WgpuResources {
    fn import(&self, frame: &DmaBufFrame) -> Result<wgpu::Texture> {
        let size = wgpu::Extent3d {
            width: frame.size.width.0.try_into()?,
            height: frame.size.height.0.try_into()?,
            depth_or_array_layers: 1,
        };
        let format = if frame.rgb10 {
            wgpu::TextureFormat::Rgb10a2Unorm
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let dimension = wgpu::TextureDimension::D2;
        let fd = frame.fd.try_clone()?;
        unsafe {
            let device = self
                .device
                .as_hal::<Vulkan>()
                .context("the renderer does not use Vulkan")?;
            let texture = device.texture_from_dmabuf_fd(
                fd,
                &hal::TextureDescriptor {
                    label: Some("dma_buf"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension,
                    format,
                    usage: wgpu::TextureUses::RESOURCE,
                    memory_flags: hal::MemoryFlags::empty(),
                    texture_binding_view_dimension: None,
                    view_formats: Vec::new(),
                },
                frame.modifier,
                frame.stride.into(),
                frame.offset.into(),
            )?;
            Ok(self.device.create_texture_from_hal::<Vulkan>(
                texture,
                &wgpu::TextureDescriptor {
                    label: Some("dma_buf"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                },
                wgpu::TextureUses::RESOURCE,
                true,
            ))
        }
    }
}
