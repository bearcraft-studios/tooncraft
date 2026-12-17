//! New textures on a GPU where they start out holding what their memory held, and whose driver
//! leaves out of a copy the blocks of texels it would write all zero (Intel's on Direct3D 12; see
//! `stale.rs`), made so here on whatever GPU there is (skipped where there is none).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use tooncraft_engine::brush::BlendMode;
use tooncraft_engine::layered::Layered;
use tooncraft_engine::raster::{Raster, TILE};
use tooncraft_gpu::{Frame, FrameItem, FrameLayer, Gpu, Renderer, STALE, UNMOVED, clears_new_textures, wgpu};

const CANVAS: (u32, u32) = (10 * TILE, 7 * TILE);

fn gpu() -> Option<Gpu> {
    match Gpu::headless() {
        Ok(g) => {
            g.device.on_uncaptured_error(std::sync::Arc::new(|e| panic!("GPU error: {e}")));
            Some(g)
        }
        Err(e) => {
            eprintln!("skipped: {e}");
            None
        }
    }
}

/// A picture of the canvas's size with `colour` where `painted` says.
fn picture(colour: [u8; 4], painted: impl Fn(u32, u32) -> bool) -> Raster {
    let mut r = Raster::new(CANVAS.0, CANVAS.1);
    for y in 0..CANVAS.1 {
        for x in (0..CANVAS.0).filter(|x| painted(*x, y)) {
            let at = (((y % TILE) * TILE + x % TILE) * 4) as usize;
            r.tile_mut(x / TILE, y / TILE).unwrap().px[at..at + 4].copy_from_slice(&colour);
        }
    }
    r
}

/// A ball of `radius` round (`x`, `y`), clear round it.
fn ball((x, y): (u32, u32), radius: f32) -> Raster {
    picture([230, 90, 60, 255], |px, py| (px as f32 - x as f32).hypot(py as f32 - y as f32) < radius)
}

fn layer(id: u64, pixels: &Raster, blend: BlendMode, right: f32) -> FrameItem<'_> {
    let transform = [1.0, 0.0, 0.0, 1.0, right, 0.0];
    let transform = if right == 0.0 { UNMOVED } else { transform };
    Layered::One(FrameLayer { id, pixels, opacity: 1.0, tint: None, transform, nearest: false, blend, nested: None })
}

/// The canvas after each of `frames`, shown one after another on one renderer over no paper: as
/// this GPU makes new textures (none), or as a GPU whose new ones start stale, each cleared as it
/// is made or not.
fn canvases(gpu: &Gpu, frames: &[Vec<FrameItem<'_>>], stale: Option<bool>) -> Vec<Vec<u8>> {
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    if let Some(cleared) = stale {
        r.emulate_stale_textures(&gpu.device, cleared);
    }
    let (width, height) = CANVAS;
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test target"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let shown = |(i, layers): (usize, &Vec<FrameItem<'_>>)| {
        let frame = Frame {
            canvas: CANVAS,
            paper: None,
            paper_infinite: false,
            layers: layers.clone(),
            selection: None,
            revision: i as u64 + 1,
        };
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, CANVAS, UNMOVED, [0.0; 4])]);
        r.read_canvas(gpu).unwrap()
    };
    frames.iter().enumerate().map(shown).collect()
}

/// Where new textures start out stale the canvas shows what it shows anywhere, whatever is copied
/// into one: a drawing's own picture (its box came out green or grey on an Iris Xe), what lies
/// under a blend mode, and the picture kept of what lies under the layer worked on. Without the
/// clear, each of them shows what the memory held.
#[test]
fn clear_parts_stay_clear_where_new_textures_start_stale() {
    let Some(gpu) = gpu() else { return };
    let normal = BlendMode::Normal;
    let (small, wide) = (ball((TILE / 2, TILE / 2), 20.0), ball((4 * TILE, 3 * TILE), 150.0));
    // (pictures without a clear block: nothing of their own is left out)
    let left = picture([200, 180, 40, 255], |x, y| x < 2 * TILE && y < 2 * TILE);
    let both = picture([60, 120, 220, 255], |x, y| x < 4 * TILE && y < 2 * TILE);
    let scenes: [(&str, Vec<Vec<FrameItem<'_>>>); 4] = [
        ("a drawing of one tile", vec![vec![layer(1, &small, normal, 0.0)]]),
        ("a drawing of several tiles", vec![vec![layer(1, &wide, normal, 0.0)]]),
        (
            "what lies under a blend mode",
            vec![vec![layer(1, &left, normal, 0.0), layer(2, &both, BlendMode::Multiply, 0.0)]],
        ),
        (
            "what lies under the layer moved",
            (0..4).map(|i| vec![layer(1, &left, normal, 0.0), layer(2, &left, normal, 40.0 * i as f32)]).collect(),
        ),
    ];
    for (name, frames) in &scenes {
        let plain = canvases(&gpu, frames, None);
        let cleared = canvases(&gpu, frames, Some(true));
        let stale = canvases(&gpu, frames, Some(false));
        let texels = |px: &[Vec<u8>], of: &dyn Fn(&[u8], &[u8]) -> bool| {
            let frames = px.iter().zip(&plain);
            frames.map(|(a, b)| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| of(a, b)).count()).sum::<usize>()
        };
        let off = |a: &[u8], b: &[u8]| a != b;
        let green = |a: &[u8], b: &[u8]| a == STALE && a != b;
        eprintln!(
            "{name}: {} texels off cleared, {} left stale ({} of the memory's own colour)",
            texels(&cleared, &off),
            texels(&stale, &off),
            texels(&stale, &green)
        );
        assert_eq!(texels(&cleared, &off), 0, "{name}");
        assert!(texels(&stale, &off) > 1000, "{name}: the test shows nothing");
    }
}

/// A renderer clears the textures it copies into as it makes them on every computer's GPU.
#[test]
fn a_computers_renderer_clears_new_textures() {
    let Some(gpu) = gpu() else { return };
    let r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    assert!(r.clears_new_textures());
    assert!(clears_new_textures(&gpu.adapter.get_info()));
}
