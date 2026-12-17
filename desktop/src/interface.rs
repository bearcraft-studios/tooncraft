//! The interface as egui leaves it, on the window's device: its textures and its drawing.

use std::sync::Arc;

use egui::epaint::ImageDelta;
use egui::{Color32, ImageData, TextureId};
use tooncraft_core::gpu::Gpu;

/// What a clear texel goes up as where a copy of clear ones is left out (see [`Interface`]).
const LEAST: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 1);

pub struct Interface {
    renderer: egui_wgpu::Renderer,
    /// Textures egui let go of in the last frame it gave: that frame may still draw them.
    let_go: Vec<TextureId>,
    /// New textures start out stale here (Intel's GPUs on Direct3D 12, see the gpu crate's
    /// `stale.rs`): the driver leaves out of a copy into one the blocks it would write all zero,
    /// and they showed as boxes of any colour behind the icons and round the drawings' pictures.
    /// egui's textures can't be cleared by drawing as the canvas's are, so their clear texels go
    /// up as black of the least alpha: at most a level of 255 darker.
    guarded: bool,
}

impl Interface {
    /// One drawing into targets of `format`.
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Interface {
        Interface {
            renderer: egui_wgpu::Renderer::new(&gpu.device, format, egui_wgpu::RendererOptions::default()),
            let_go: Vec::new(),
            guarded: tooncraft_core::gpu::starts_stale(&gpu.adapter.get_info()),
        }
    }

    /// Takes in what a frame of egui's changed of its textures, whether it is drawn or not. Those
    /// it lets go of are kept until it has been sent (or, never drawn, until the next).
    pub fn take(&mut self, gpu: &Gpu, mut changed: egui::TexturesDelta) {
        self.sent();
        for (id, deltas) in std::mem::take(&mut changed.set) {
            for delta in &deltas {
                self.upload(gpu, id, delta);
            }
        }
        self.let_go.extend(std::mem::take(&mut changed.free));
    }

    /// Sends `delta` up to texture `id`.
    pub fn upload(&mut self, gpu: &Gpu, id: TextureId, delta: &ImageDelta) {
        let guarded = if self.guarded { without_clear_texels(delta) } else { None };
        self.renderer.update_texture(&gpu.device, &gpu.queue, id, guarded.as_ref().unwrap_or(delta));
    }

    /// Draws `jobs` into `view` (over what is there, or over a colour, as `load` says) with
    /// `encoder`; the uploads it returns go before it, and once both are submitted it is told
    /// ([`Interface::sent`]).
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        (view, load): (&wgpu::TextureView, wgpu::LoadOp<wgpu::Color>),
        jobs: &[egui::ClippedPrimitive],
        screen: &egui_wgpu::ScreenDescriptor,
    ) -> Vec<wgpu::CommandBuffer> {
        let uploads = self.renderer.update_buffers(&gpu.device, &gpu.queue, encoder, jobs, screen);
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("interface"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        self.renderer.render(&mut pass.forget_lifetime(), jobs, screen);
        uploads
    }

    /// The frame's commands have been submitted: the textures it let go of go. (Not before: egui's
    /// renderer destroys them, and the GPU refuses commands that draw a destroyed texture.)
    pub fn sent(&mut self) {
        for id in self.let_go.drain(..) {
            self.renderer.free_texture(&id);
        }
    }
}

/// `delta` with its clear texels as [`LEAST`]; none when it has none.
fn without_clear_texels(delta: &ImageDelta) -> Option<ImageDelta> {
    let ImageData::Color(image) = &delta.image;
    if !image.pixels.contains(&Color32::TRANSPARENT) {
        return None;
    }
    let mut image = (**image).clone();
    for texel in image.pixels.iter_mut().filter(|p| **p == Color32::TRANSPARENT) {
        *texel = LEAST;
    }
    Some(ImageDelta { image: ImageData::Color(Arc::new(image)), ..delta.clone() })
}

#[cfg(test)]
mod tests {
    use egui::epaint::ImageDelta;
    use egui::{Color32, ColorImage, ImageData, TextureOptions};
    use tooncraft_core::gpu::{Gpu, read_texture};

    use super::{Interface, LEAST, without_clear_texels};

    const SIDE: u32 = 64;
    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

    /// A frame of `ctx` drawn by `interface` over black, read back.
    fn drawn(gpu: &Gpu, interface: &mut Interface, ctx: &egui::Context, run: impl FnMut(&mut egui::Ui)) -> Vec<u8> {
        let side = SIDE as f32;
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(side, side))),
            ..Default::default()
        };
        let mut run = run;
        let out = ctx.run_ui(raw, |ui| run(ui));
        interface.take(gpu, out.textures_delta);
        let jobs = ctx.tessellate(out.shapes, out.pixels_per_point);
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test target"),
            size: wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [SIDE, SIDE], pixels_per_point: 1.0 };
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("test") });
        let over = (&view, wgpu::LoadOp::Clear(wgpu::Color::BLACK));
        let uploads = interface.draw(gpu, &mut encoder, over, &jobs, &screen);
        gpu.queue.submit(uploads.into_iter().chain([encoder.finish()]));
        interface.sent();
        read_texture(gpu, &target, SIDE, SIDE).unwrap()
    }

    fn show(ui: &egui::Ui, texture: &egui::TextureHandle) {
        let all = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SIDE as f32, SIDE as f32));
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.ctx().debug_painter().image(texture.id(), all, uv, Color32::WHITE);
    }

    /// A picture let go of by the frame that draws it still (the export page's, as it closed) is
    /// drawn by that frame, and goes after it; so does one let go of by a frame never drawn.
    #[test]
    fn a_texture_let_go_of_in_the_frame_that_draws_it_is_drawn_by_it() {
        let Ok(gpu) = Gpu::headless() else { return eprintln!("skipped: no GPU") };
        let ctx = egui::Context::default();
        let mut interface = Interface::new(&gpu, FORMAT);
        let white = || ColorImage::filled([4, 4], Color32::WHITE);
        let mut held = Some(ctx.load_texture("picture", white(), TextureOptions::NEAREST));
        let id = held.as_ref().unwrap().id();
        drawn(&gpu, &mut interface, &ctx, |ui| show(ui, held.as_ref().unwrap()));
        assert!(interface.renderer.texture(&id).is_some());
        let px = drawn(&gpu, &mut interface, &ctx, |ui| {
            if let Some(t) = held.take() {
                show(ui, &t);
            }
        });
        assert!(px.chunks(4).all(|p| p == [255; 4]), "the picture is missing from the frame that let go of it");
        assert!(interface.renderer.texture(&id).is_none(), "it is kept after");
        // a frame that isn't drawn (a window lost or covered): what it let go of goes at the next
        let other = ctx.load_texture("other", white(), TextureOptions::NEAREST);
        let id = other.id();
        interface.take(&gpu, ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta);
        drop(other);
        interface.take(&gpu, ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta);
        assert!(interface.renderer.texture(&id).is_some());
        interface.take(&gpu, ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta);
        assert!(interface.renderer.texture(&id).is_none());
    }

    /// Where new textures start out stale, no texel goes up clear (a block of such is what the
    /// driver leaves out), the rest as it was; the interface looks the same, within a level.
    #[test]
    fn clear_texels_go_up_as_the_least_alpha_where_new_textures_start_stale() {
        let icon = || {
            let disc = |i: usize| {
                let (x, y) = ((i % 48) as f32 - 23.5, (i / 48) as f32 - 23.5);
                if x.hypot(y) < 12.0 { Color32::from_black_alpha(200) } else { Color32::TRANSPARENT }
            };
            ColorImage::new([48, 48], (0..48 * 48).map(disc).collect())
        };
        let delta = ImageDelta { pos: Some([5, 6]), ..ImageDelta::full(icon(), TextureOptions::NEAREST) };
        let up = without_clear_texels(&delta).unwrap();
        assert_eq!((up.pos, up.options), (delta.pos, delta.options));
        let (ImageData::Color(was), ImageData::Color(now)) = (&delta.image, &up.image);
        assert_eq!(was.size, now.size);
        for (a, b) in was.pixels.iter().zip(&now.pixels) {
            assert_eq!(*b, if *a == Color32::TRANSPARENT { LEAST } else { *a });
        }
        let painted = ColorImage::filled([4, 4], Color32::WHITE);
        assert!(without_clear_texels(&ImageDelta::full(painted, TextureOptions::NEAREST)).is_none());
        // drawn both ways, over white (where a level shows most) as the interface draws its icons
        let Ok(gpu) = Gpu::headless() else { return eprintln!("skipped: no GPU") };
        let shown = |guarded: bool| {
            let ctx = egui::Context::default();
            let mut interface = Interface { guarded, ..Interface::new(&gpu, FORMAT) };
            let icon = ctx.load_texture("icon", icon(), TextureOptions::LINEAR);
            drawn(&gpu, &mut interface, &ctx, |ui| {
                let all = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SIDE as f32, SIDE as f32));
                ui.ctx().debug_painter().rect_filled(all, 0, Color32::WHITE);
                show(ui, &icon);
            })
        };
        let (plain, guarded) = (shown(false), shown(true));
        let at = |px: &[u8], x: usize, y: usize| px.get((y * SIDE as usize + x) * 4).copied();
        assert!(at(&plain, 32, 32) < Some(100) && at(&plain, 2, 2) == Some(255), "the icon isn't drawn");
        let most = plain.iter().zip(&guarded).map(|(a, b)| a.abs_diff(*b)).max();
        eprintln!("the interface with its clear texels guarded: {most:?} level(s) of 255 off at most");
        assert!(most <= Some(1), "{most:?}");
    }
}
