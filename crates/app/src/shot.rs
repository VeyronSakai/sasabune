use std::io::Cursor;

use engine::cli::{Failure, unusable};
use engine::glam::Vec2;
use engine::{Assets, Devices, World};

use crate::render::{Overlay, Renderer, Scene};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

pub(crate) fn instance() -> wgpu::Instance {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    // Indirect drawing is not used, so skip setting up its validation.
    descriptor.flags.remove(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL);
    // Vulkan on the Android emulator crashes once drawing starts.
    if cfg!(target_os = "android") && is_emulator() {
        descriptor.backends = wgpu::Backends::GL;
    }
    wgpu::Instance::new(descriptor)
}

fn is_emulator() -> bool {
    let hardware = std::process::Command::new("getprop").arg("ro.hardware").output();
    hardware.is_ok_and(|output| output.stdout.starts_with(b"ranchu"))
}

pub(crate) fn connect(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface>,
) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: surface,
        ..Default::default()
    }))
    .map_err(|error| format!("no GPU found: {error}"))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        // Request only what is needed so that it runs on older devices too.
        required_limits:
            wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
        ..Default::default()
    }))
    .map_err(|error| format!("cannot use the GPU: {error}"))?;
    Ok((adapter, device, queue))
}

/// Draws without opening a window.
pub(crate) struct Camera {
    renderer: Renderer,
}

impl Camera {
    pub fn new() -> Result<Self, Failure> {
        Self::with_format(FORMAT)
    }

    pub(crate) fn with_format(format: wgpu::TextureFormat) -> Result<Self, Failure> {
        let instance = instance();
        let (_, device, queue) = connect(&instance, None).map_err(|e| unusable("gpu", e))?;
        Ok(Self { renderer: Renderer::new(device, queue, format) })
    }

    /// Returns the PNG and any problems found.
    pub fn shoot(
        &mut self,
        assets: &Assets,
        world: &World,
        [width, height]: [u32; 2],
        overlays: &[Overlay],
    ) -> Result<(Vec<u8>, Vec<String>), Failure> {
        let device = self.renderer.device().clone();
        let extent = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shot"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.renderer.format(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let devices = Devices::idle(Vec2::new(width as f32, height as f32));
        let scene =
            Scene { world, assets, size: devices.size, safe: devices.safe, pressed: &[], overlays };
        self.renderer.draw(&scene, &texture.create_view(&Default::default()), [width, height]);

        let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shot"),
            size: u64::from(row * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            extent,
        );
        self.renderer.queue().submit([encoder.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |_| {});
        device
            .poll(wgpu::PollType::Wait { submission_index: None, timeout: None })
            .map_err(|error| unusable("gpu", error))?;
        let mapped = buffer.get_mapped_range(..).map_err(|error| unusable("gpu", error))?;
        let pixels: Vec<u8> = mapped
            .chunks_exact(row as usize)
            .flat_map(|line| &line[..width as usize * 4])
            .copied()
            .collect();
        let mut png = Vec::new();
        image::write_buffer_with_format(
            &mut Cursor::new(&mut png),
            &pixels,
            width,
            height,
            image::ExtendedColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .map_err(|error| unusable("png", error))?;
        Ok((png, self.renderer.warnings().iter().cloned().collect()))
    }
}
