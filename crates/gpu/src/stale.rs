//! New textures that start out holding what their memory held before, and what is put into them.
//!
//! A texture reads clear until it is written: wgpu clears it first, unless the first write covers
//! all of it. But a texture that can't be drawn into is cleared by copying zeros in, and Intel's
//! Direct3D 12 driver leaves out of a copy into a new texture the blocks of texels it would write
//! all zero: on an Iris Xe they came out in whatever colour the memory held, a box round each
//! drawing on the canvas and behind the interface's icons, another at each start
//! (gfx-rs/wgpu#10651: wgpu makes the textures there without having their memory zeroed). The same
//! driver runs Intel's other GPUs under other names, and other drivers' new textures have come out
//! so too (an Adreno's on OpenGL ES, an old GeForce's on Vulkan). What is drawn into a texture has
//! none of it.
//!
//! So where that can be, each texture something is copied into is made one that can be drawn into
//! and is cleared by drawing as it is made ([`NewTextures::texture`]): a block left out of a copy
//! is then clear. Tablets and phones keep wgpu's own clear, but for Adreno GPUs on OpenGL ES.
//!
//! The clear is wgpu's own: a write that covers part of a texture first has wgpu clear all of it,
//! by drawing where it can be drawn into, in the commands it sends ahead of the next ones; so one
//! clear texel is written as each is made. (A clear sent on its own made the first frame that
//! makes many textures 10 ms longer: 10.5 to 17.9 ms where it took 3.3 to 4.6, twenty vector
//! layers zoomed in on a GeForce; the texel's took 3.3 to 8.3.)
//!
//! Tests on other GPUs have textures start so, and copies made as that driver makes them
//! ([`NewTextures::emulated`]).

use crate::CANVAS_FORMAT;

/// Intel's number among the makers of GPUs (PCI).
const INTEL: u32 = 0x8086;

/// What a new texture's memory holds in a test ([`NewTextures::emulated`]).
pub const STALE: [u8; 4] = [0, 255, 0, 255];

/// Whether new textures are known to start out stale on a GPU: Intel's on Direct3D 12, whatever
/// it is named, and Adreno GPUs on OpenGL ES.
pub fn starts_stale(info: &wgpu::AdapterInfo) -> bool {
    match info.backend {
        wgpu::Backend::Dx12 => info.vendor == INTEL || info.name.starts_with("Intel"),
        wgpu::Backend::Gl => info.name.to_ascii_lowercase().contains("adreno"),
        _ => false,
    }
}

/// Whether new textures are cleared by drawing as they are made: on every GPU of a computer, and
/// where they are known to start out stale.
pub fn clears_new_textures(info: &wgpu::AdapterInfo) -> bool {
    cfg!(not(any(target_os = "android", target_os = "ios"))) || starts_stale(info)
}

/// How a renderer makes the textures pictures are copied into, and copies into them.
#[derive(Clone)]
pub(crate) struct NewTextures {
    /// Each cleared by drawing as it is made.
    cleared: bool,
    /// The driver's way with zeros, drawn (tests).
    emulated: Option<(wgpu::Device, wgpu::RenderPipeline)>,
}

impl NewTextures {
    pub(crate) fn on(device: &wgpu::Device) -> NewTextures {
        NewTextures { cleared: clears_new_textures(&device.adapter_info()), emulated: None }
    }

    /// As on a GPU whose new textures start out stale ([`STALE`]) and whose copies leave the
    /// blocks of 4 by 4 texels they would write all zero as they were; cleared as they are made,
    /// or not.
    pub(crate) fn emulated(device: &wgpu::Device, cleared: bool) -> NewTextures {
        NewTextures { cleared, emulated: Some((device.clone(), zeros_left_out(device))) }
    }

    /// Whether each is cleared as it is made.
    pub(crate) fn cleared(&self) -> bool {
        self.cleared
    }

    /// A texture as `desc` asks, something to be copied into its first level.
    pub(crate) fn texture(
        &self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        desc: &wgpu::TextureDescriptor<'_>,
    ) -> wgpu::Texture {
        if !self.cleared && self.emulated.is_none() {
            return device.create_texture(desc);
        }
        let usage = desc.usage | wgpu::TextureUsages::RENDER_ATTACHMENT;
        let texture = device.create_texture(&wgpu::TextureDescriptor { usage, ..desc.clone() });
        if self.emulated.is_some() {
            let [r, g, b, a] = STALE.map(|v| f64::from(v) / 255.0);
            fill(device, queue, &texture, wgpu::Color { r, g, b, a });
        }
        match (self.cleared, &self.emulated) {
            (true, Some(_)) => fill(device, queue, &texture, wgpu::Color::TRANSPARENT),
            (true, None) => {
                let one = wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 };
                let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: None, rows_per_image: None };
                queue.write_texture(texture.as_image_copy(), &[0; 4], layout, one);
            }
            (false, _) => {}
        }
        texture
    }

    /// `queue.write_texture`, of pixels of 4 bytes.
    pub(crate) fn write(
        &self,
        queue: &wgpu::Queue,
        into: wgpu::TexelCopyTextureInfo<'_>,
        data: &[u8],
        row_bytes: u32,
        size: wgpu::Extent3d,
    ) {
        let put = |(x, y): (u32, u32), (width, height): (u32, u32)| {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d { x: into.origin.x + x, y: into.origin.y + y, z: into.origin.z },
                    ..into
                },
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: u64::from(y) * u64::from(row_bytes) + u64::from(x) * 4,
                    bytes_per_row: Some(row_bytes),
                    rows_per_image: None,
                },
                wgpu::Extent3d { width, height, ..size },
            );
        };
        if self.emulated.is_none() {
            return put((0, 0), (size.width, size.height));
        }
        for y in (0..size.height).step_by(4) {
            let height = (size.height - y).min(4);
            let painted = |x: u32| {
                (y..y + height).any(|y| {
                    let at = y as usize * row_bytes as usize + x as usize * 4;
                    let texels = data.get(at..at + (size.width - x).min(4) as usize * 4);
                    texels.is_some_and(|t| t.iter().any(|b| *b != 0))
                })
            };
            for x in (0..size.width).step_by(4).filter(|x| painted(*x)) {
                put((x, y), ((size.width - x).min(4), height));
            }
        }
    }

    /// `encoder.copy_texture_to_texture`, between first levels of the canvas's format.
    pub(crate) fn copy(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        from: wgpu::TexelCopyTextureInfo<'_>,
        into: wgpu::TexelCopyTextureInfo<'_>,
        size: wgpu::Extent3d,
    ) {
        let Some((device, pipeline)) = &self.emulated else {
            return encoder.copy_texture_to_texture(from, into, size);
        };
        let source = first_level(from.texture);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stale copy"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&source) }],
        });
        let mut pass = crate::begin(encoder, "stale copy", &first_level(into.texture), wgpu::LoadOp::Load);
        // (the target's pixels, moved so that the viewport's corner is the source's)
        let side = |t: &wgpu::Texture| (t.width() as f32, t.height() as f32);
        let moved = |a: u32, b: u32| a as f32 - b as f32;
        let (w, h) = side(from.texture);
        pass.set_viewport(moved(into.origin.x, from.origin.x), moved(into.origin.y, from.origin.y), w, h, 0.0, 1.0);
        pass.set_scissor_rect(into.origin.x, into.origin.y, size.width, size.height);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// All of `texture`'s first level `colour`, by drawing.
fn fill(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture, colour: wgpu::Color) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("new texture") });
    drop(crate::begin(&mut encoder, "new texture", &first_level(texture), wgpu::LoadOp::Clear(colour)));
    queue.submit([encoder.finish()]);
}

fn first_level(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor { mip_level_count: Some(1), ..Default::default() })
}

/// What [`NewTextures::copy`] draws with where that driver is emulated.
fn zeros_left_out(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("stale copy"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/stale.wgsl").into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("stale copy"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(CANVAS_FORMAT.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::{clears_new_textures, starts_stale};

    fn gpu(name: &str, vendor: u32, backend: wgpu::Backend) -> wgpu::AdapterInfo {
        wgpu::AdapterInfo {
            name: name.into(),
            vendor,
            ..wgpu::AdapterInfo::new(wgpu::DeviceType::IntegratedGpu, backend)
        }
    }

    /// The GPU of the reports, the same driver's under its other names, and no other by its name;
    /// but a computer clears them on every GPU.
    #[test]
    fn intels_textures_start_stale_on_direct3d_12_and_a_computer_clears_every_gpus() {
        use wgpu::Backend::{Dx12, Gl, Vulkan};
        for name in
            ["Intel(R) Iris(R) Xe Graphics", "Intel(R) UHD Graphics", "Intel(R) Graphics", "Intel(R) Arc(TM) A750"]
        {
            assert!(starts_stale(&gpu(name, 0x8086, Dx12)), "{name}");
            assert!(starts_stale(&gpu(name, 0, Dx12)), "{name}");
            assert!(!starts_stale(&gpu(name, 0x8086, Vulkan)), "{name}");
        }
        assert!(starts_stale(&gpu("Adreno (TM) 610", 0x5143, Gl)));
        for other in [
            gpu("Adreno (TM) 610", 0x5143, Vulkan),
            gpu("Mali-G57 MC2", 0x13b5, Gl),
            gpu("NVIDIA GeForce RTX 5060", 0x10de, Dx12),
            gpu("AMD Radeon(TM) Graphics", 0x1002, Dx12),
        ] {
            assert!(!starts_stale(&other), "{other:?}");
            assert!(clears_new_textures(&other), "{other:?}");
        }
    }
}
