//! The renderer on a real device (skipped where there is no GPU): composites read back pixel by
//! pixel.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use tooncraft_engine::brush::BlendMode;
use tooncraft_engine::geom::{Affine, IRect};
use tooncraft_engine::layered::Layered;
use tooncraft_engine::nested::{NESTED_BIT, Nested, NestedPart};
use tooncraft_engine::raster::Raster;
use tooncraft_gpu::{Frame, FrameLayer, FrameSelection, Gpu, Renderer, UNMOVED, composite_area, read_texture, wgpu};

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

fn target(gpu: &Gpu, w: u32, h: u32) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test target"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn fill(r: &mut Raster, x0: u32, y0: u32, x1: u32, y1: u32, px: [u8; 4]) {
    use tooncraft_engine::raster::TILE;
    for y in y0..y1 {
        for x in x0..x1 {
            let tile = r.tile_mut(x / TILE, y / TILE).unwrap();
            let at = (((y % TILE) * TILE + x % TILE) * 4) as usize;
            tile.px[at..at + 4].copy_from_slice(&px);
        }
    }
}

fn at(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * width + x) * 4) as usize;
    pixels[i..i + 4].try_into().unwrap()
}

fn close(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 2)
}

const IDENTITY: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

#[test]
fn layers_composite_over_the_paper_with_opacity_and_tint() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (100, 80);
    let mut ink = Raster::new(w, h);
    fill(&mut ink, 10, 10, 30, 30, [0, 0, 0, 255]);
    let mut ghost = Raster::new(w, h);
    fill(&mut ghost, 50, 10, 70, 30, [0, 0, 0, 255]);
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let frame = Frame {
        canvas: (w, h),
        paper: Some([1.0, 1.0, 1.0]),
        paper_infinite: false,
        layers: vec![
            Layered::One(FrameLayer {
                nested: None,
                id: 2,
                pixels: &ghost,
                opacity: 0.5,
                tint: Some([1.0, 0.0, 0.0]),
                transform: UNMOVED,
                nearest: false,
                blend: BlendMode::Normal,
            }),
            Layered::One(FrameLayer {
                nested: None,
                id: 1,
                pixels: &ink,
                opacity: 1.0,
                tint: None,
                transform: UNMOVED,
                nearest: false,
                blend: BlendMode::Normal,
            }),
        ],
        selection: None,
        revision: 1,
    };
    let out = target(&gpu, w, h);
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let cmds = r.render(&gpu.device, &gpu.queue, &frame, &view, (w, h), IDENTITY, [0.0, 0.0, 0.0, 1.0]);
    gpu.queue.submit([cmds]);
    let px = r.read_canvas(&gpu).unwrap();
    assert!(close(at(&px, w, 20, 20), [0, 0, 0, 255]));
    // red at half over white
    assert!(close(at(&px, w, 60, 20), [255, 128, 128, 255]), "{:?}", at(&px, w, 60, 20));
    assert!(close(at(&px, w, 90, 70), [255, 255, 255, 255]));
    assert_eq!(r.kept_layers(), 2);
}

#[test]
fn a_masked_group_shows_where_its_base_covers_or_where_it_doesnt_inverted() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (100, 80);
    // the base: a black square on the left, half transparent at its right column; the member: red
    // all over
    let mut base = Raster::new(w, h);
    fill(&mut base, 10, 10, 39, 40, [0, 0, 0, 255]);
    fill(&mut base, 39, 10, 40, 40, [0, 0, 0, 128]);
    let mut ink = Raster::new(w, h);
    fill(&mut ink, 0, 0, w, h, [255, 0, 0, 255]);
    fn layer(id: u64, pixels: &Raster) -> FrameLayer<'_> {
        FrameLayer {
            nested: None,
            id,
            pixels,
            opacity: 1.0,
            tint: None,
            transform: UNMOVED,
            nearest: false,
            blend: BlendMode::Normal,
        }
    }
    let render = |show_base: bool, inverted: bool| {
        let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        let frame = Frame {
            canvas: (w, h),
            paper: Some([1.0, 1.0, 1.0]),
            paper_infinite: false,
            layers: vec![Layered::Masked {
                base: vec![Layered::One(layer(1, &base))],
                show_base,
                inverted,
                members: vec![Layered::One(layer(2, &ink))],
                blend: BlendMode::Normal,
            }],
            selection: None,
            revision: 1,
        };
        let out = target(&gpu, w, h);
        let view = out.create_view(&wgpu::TextureViewDescriptor::default());
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (w, h), IDENTITY, [0.0, 0.0, 0.0, 1.0])]);
        r.read_canvas(&gpu).unwrap()
    };
    let (red, white) = ([255, 0, 0, 255], [255, 255, 255, 255]);
    let px = render(false, false);
    assert!(close(at(&px, w, 20, 20), red));
    assert!(close(at(&px, w, 70, 20), white));
    // the soft column: half the red over white
    assert!(close(at(&px, w, 39, 20), [255, 128, 128, 255]), "{:?}", at(&px, w, 39, 20));
    // a shown base under the red changes nothing where the red covers it
    let px = render(true, false);
    assert!(close(at(&px, w, 20, 20), red));
    assert!(close(at(&px, w, 70, 20), white));
    let px = render(false, true);
    assert!(close(at(&px, w, 20, 20), white));
    assert!(close(at(&px, w, 70, 20), red));
}

#[test]
fn layers_and_groups_with_blend_modes_meet_what_is_under_them() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (100, 80);
    // red on the left half; grey all over on top
    let mut red = Raster::new(w, h);
    fill(&mut red, 0, 0, 50, h, [255, 0, 0, 255]);
    let mut grey = Raster::new(w, h);
    fill(&mut grey, 0, 0, w, h, [128, 128, 128, 255]);
    let mut soft = Raster::new(w, h);
    fill(&mut soft, 60, 0, 70, h, [64, 0, 0, 128]);
    fn layer(id: u64, pixels: &Raster, opacity: f32, blend: BlendMode) -> FrameLayer<'_> {
        FrameLayer { nested: None, id, pixels, opacity, tint: None, transform: UNMOVED, nearest: false, blend }
    }
    let render = |layers: Vec<Layered<FrameLayer<'_>>>| {
        let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        let frame = Frame {
            canvas: (w, h),
            paper: Some([1.0, 1.0, 1.0]),
            paper_infinite: false,
            layers,
            selection: None,
            revision: 1,
        };
        let out = target(&gpu, w, h);
        let view = out.create_view(&wgpu::TextureViewDescriptor::default());
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (w, h), IDENTITY, [0.0, 0.0, 0.0, 1.0])]);
        r.read_canvas(&gpu).unwrap()
    };
    // grey multiplied onto red and white: dark red and grey
    let px = render(vec![
        Layered::One(layer(1, &red, 1.0, BlendMode::Normal)),
        Layered::One(layer(2, &grey, 1.0, BlendMode::Multiply)),
    ]);
    assert!(close(at(&px, w, 20, 20), [128, 0, 0, 255]), "{:?}", at(&px, w, 20, 20));
    assert!(close(at(&px, w, 80, 20), [128, 128, 128, 255]));
    // the same two as a group at half: the grey multiplies the red only, then half of that over white
    let px = render(vec![Layered::Group {
        items: vec![
            Layered::One(layer(1, &red, 1.0, BlendMode::Normal)),
            Layered::One(layer(2, &grey, 1.0, BlendMode::Multiply)),
        ],
        opacity: 0.5,
        blend: BlendMode::Normal,
        tint: None,
    }]);
    assert!(close(at(&px, w, 20, 20), [191, 128, 128, 255]), "{:?}", at(&px, w, 20, 20));
    assert!(close(at(&px, w, 80, 20), [191, 191, 191, 255]), "{:?}", at(&px, w, 80, 20));
    // a group in Screen over the red, tinted green: green screened onto red and white
    let px = render(vec![
        Layered::One(layer(1, &red, 1.0, BlendMode::Normal)),
        Layered::Group {
            items: vec![Layered::One(layer(2, &grey, 1.0, BlendMode::Normal))],
            opacity: 1.0,
            blend: BlendMode::Screen,
            tint: Some([0.0, 1.0, 0.0]),
        },
    ]);
    assert!(close(at(&px, w, 20, 20), [255, 255, 0, 255]), "{:?}", at(&px, w, 20, 20));
    // a shown soft base with an empty run comes out as it is
    let plain = render(vec![Layered::One(layer(3, &soft, 1.0, BlendMode::Normal))]);
    let masked = render(vec![Layered::Masked {
        base: vec![Layered::One(layer(3, &soft, 1.0, BlendMode::Normal))],
        show_base: true,
        inverted: false,
        members: Vec::new(),
        blend: BlendMode::Normal,
    }]);
    assert!(
        close(at(&masked, w, 65, 20), at(&plain, w, 65, 20)),
        "{:?} {:?}",
        at(&masked, w, 65, 20),
        at(&plain, w, 65, 20)
    );
}

#[test]
fn moved_turned_and_scaled_layers_show_where_their_transform_puts_them() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (100, 80);
    let mut ink = Raster::new(w, h);
    fill(&mut ink, 10, 10, 20, 20, [0, 0, 0, 255]);
    let render = |transform: [f32; 6]| {
        let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        let frame = Frame {
            canvas: (w, h),
            paper: Some([1.0, 1.0, 1.0]),
            paper_infinite: false,
            layers: vec![Layered::One(FrameLayer {
                nested: None,
                id: 1,
                pixels: &ink,
                opacity: 1.0,
                tint: None,
                transform,
                nearest: false,
                blend: BlendMode::Normal,
            })],
            selection: None,
            revision: 1,
        };
        let out = target(&gpu, w, h);
        let view = out.create_view(&wgpu::TextureViewDescriptor::default());
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (w, h), IDENTITY, [0.0, 0.0, 0.0, 1.0])]);
        r.read_canvas(&gpu).unwrap()
    };
    let white = [255, 255, 255, 255];
    let black = [0, 0, 0, 255];
    // moved 50 right and 30 down
    let px = render([1.0, 0.0, 0.0, 1.0, 50.0, 30.0]);
    assert!(close(at(&px, w, 65, 45), black));
    assert!(close(at(&px, w, 15, 15), white));
    // turned a quarter clockwise about the origin and moved on: (x, y) shows at (60 - y, x)
    let px = render([0.0, 1.0, -1.0, 0.0, 60.0, 0.0]);
    assert!(close(at(&px, w, 45, 15), black), "{:?}", at(&px, w, 45, 15));
    assert!(close(at(&px, w, 15, 15), white));
    // three times as large: 30..60 each way, its pixels kept as they are
    let px = render([3.0, 0.0, 0.0, 3.0, 0.0, 0.0]);
    assert!(close(at(&px, w, 31, 31), black));
    assert!(close(at(&px, w, 59, 59), black));
    assert!(close(at(&px, w, 61, 61), white));
    // folded flat: gone
    let px = render([0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert!(close(at(&px, w, 15, 15), white));
}

#[test]
fn the_canvas_shows_through_the_view_over_the_surround() {
    let Some(gpu) = gpu() else { return };
    let ink = Raster::new(40, 40);
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let frame = Frame {
        canvas: (40, 40),
        paper: Some([1.0, 1.0, 1.0]),
        paper_infinite: false,
        layers: vec![Layered::One(FrameLayer {
            nested: None,
            id: 7,
            pixels: &ink,
            opacity: 1.0,
            tint: None,
            transform: UNMOVED,
            nearest: false,
            blend: BlendMode::Normal,
        })],
        selection: None,
        revision: 1,
    };
    let (tw, th) = (100, 100);
    let out = target(&gpu, tw, th);
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    // twice the size, its corner at (10, 20)
    let map = [2.0, 0.0, 0.0, 2.0, 10.0, 20.0];
    let surround = [20.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0];
    gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (tw, th), map, surround)]);
    let px = read_texture(&gpu, &out, tw, th).unwrap();
    assert!(close(at(&px, tw, 5, 5), [20, 20, 20, 255]));
    assert!(close(at(&px, tw, 50, 60), [255, 255, 255, 255]));
    assert!(close(at(&px, tw, 89, 99), [255, 255, 255, 255]));
    assert!(close(at(&px, tw, 91, 50), [20, 20, 20, 255]));
}

/// The canvas on the screen read at the level its view makes (the display takes no derivatives
/// of its own): magnified it shows each canvas pixel whole and crisp, at 100 % as it is, and
/// zoomed out to a quarter from its smaller copies, smooth (one white column in four reads a
/// quarter white, where its full-size picture would read black between the white columns).
#[test]
fn the_canvas_is_read_crisp_when_magnified_and_from_its_smaller_copies_when_zoomed_out() {
    let Some(gpu) = gpu() else { return };
    let mut ink = Raster::new(64, 64);
    fill(&mut ink, 0, 0, 64, 64, [0, 0, 0, 255]);
    for x in (0..64).step_by(4) {
        fill(&mut ink, x, 0, x + 1, 64, [255, 255, 255, 255]);
    }
    let frame = Frame {
        canvas: (64, 64),
        paper: Some([1.0, 1.0, 1.0]),
        paper_infinite: false,
        layers: vec![Layered::One(FrameLayer {
            nested: None,
            id: 3,
            pixels: &ink,
            opacity: 1.0,
            tint: None,
            transform: UNMOVED,
            nearest: false,
            blend: BlendMode::Normal,
        })],
        selection: None,
        revision: 1,
    };
    let surround = [0.0, 0.0, 1.0, 1.0];
    let shown = |map: [f32; 6], size: u32| {
        let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        let out = target(&gpu, size, size);
        let view = out.create_view(&wgpu::TextureViewDescriptor::default());
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (size, size), map, surround)]);
        read_texture(&gpu, &out, size, size).unwrap()
    };
    let (white, black) = ([255, 255, 255, 255], [0, 0, 0, 255]);
    // twice the size: each canvas pixel 2 x 2 screen pixels, whole (never blended with the next)
    let px = shown([2.0, 0.0, 0.0, 2.0, 0.0, 0.0], 64);
    for y in [1, 10, 33, 62] {
        for x in 0..64 {
            let want = if (x / 2) % 4 == 0 { white } else { black };
            assert_eq!(at(&px, 64, x, y), want, "at 200 %, ({x}, {y})");
        }
    }
    // at 100 %: as it is
    let px = shown([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], 64);
    for x in 0..64 {
        let want = if x % 4 == 0 { white } else { black };
        assert_eq!(at(&px, 64, x, 20), want, "at 100 %, x {x}");
    }
    // a quarter the size: a quarter white everywhere on the canvas, the surround round it
    let px = shown([0.25, 0.0, 0.0, 0.25, 0.0, 0.0], 32);
    for y in 1..15 {
        for x in 1..15 {
            let got = at(&px, 32, x, y);
            assert!(got[..3].iter().all(|&c| c.abs_diff(64) <= 3) && got[3] == 255, "at 25 %, ({x}, {y}): {got:?}");
        }
    }
    assert_eq!(at(&px, 32, 24, 24), [0, 0, 255, 255]);
}

#[test]
fn only_changed_tiles_go_again_and_a_change_shows_even_at_the_same_revision() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (130, 70);
    let mut ink = Raster::new(w, h);
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, w, h);
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let draw = |r: &mut Renderer, ink: &Raster, revision: u64| {
        let frame = Frame {
            canvas: (w, h),
            paper: None,
            paper_infinite: false,
            layers: vec![Layered::One(FrameLayer {
                nested: None,
                id: 1,
                pixels: ink,
                opacity: 1.0,
                tint: None,
                transform: UNMOVED,
                nearest: false,
                blend: BlendMode::Normal,
            })],
            selection: None,
            revision,
        };
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (w, h), IDENTITY, [0.0; 4])]);
        r.read_canvas(&gpu).unwrap()
    };
    let first = draw(&mut r, &ink, 1);
    assert_eq!(at(&first, w, 129, 69), [0, 0, 0, 0]);
    fill(&mut ink, 120, 60, 130, 70, [0, 0, 255, 255]);
    let second = draw(&mut r, &ink, 1);
    assert!(close(at(&second, w, 129, 69), [0, 0, 255, 255]));
    // undone: the tile is gone, its texture cleared
    let cleared = Raster::new(w, h);
    let third = draw(&mut r, &cleared, 1);
    assert_eq!(at(&third, w, 129, 69), [0, 0, 0, 0]);
}

#[test]
fn a_layer_moved_past_the_page_shows_over_the_surround_with_the_paper_on_the_page_only() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (100, 80);
    let mut ink = Raster::new(w, h);
    fill(&mut ink, 10, 30, 30, 70, [0, 0, 255, 255]);
    // moved 40 down: 70..110, across the bottom edge (80)
    let frame = Frame {
        canvas: (w, h),
        paper: Some([1.0, 1.0, 1.0]),
        paper_infinite: false,
        layers: vec![Layered::One(FrameLayer {
            nested: None,
            id: 1,
            pixels: &ink,
            opacity: 1.0,
            tint: None,
            transform: [1.0, 0.0, 0.0, 1.0, 0.0, 40.0],
            nearest: false,
            blend: BlendMode::Normal,
        })],
        selection: None,
        revision: 1,
    };
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let (tw, th) = (200, 200);
    let out = target(&gpu, tw, th);
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    // the page at (50, 50), at its size
    let map = [1.0, 0.0, 0.0, 1.0, 50.0, 50.0];
    let surround = [20.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0];
    gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (tw, th), map, surround)]);
    // the painted tiles (0..64 by 0..80) moved: down to 120
    let (area, all) = r.read_composite(&gpu).unwrap();
    assert_eq!((area.x, area.y, area.width, area.height), (0, 0, 100, 120));
    // past the edge: the layer alone, no paper under it
    assert!(close(at(&all, area.width, 20, 100), [0, 0, 255, 255]));
    assert_eq!(at(&all, area.width, 50, 100), [0, 0, 0, 0]);
    // the page reads back at its size: the paper, the layer's top part
    let page = r.read_canvas(&gpu).unwrap();
    assert_eq!(page.len(), (w * h * 4) as usize);
    assert!(close(at(&page, w, 50, 60), [255, 255, 255, 255]));
    assert!(close(at(&page, w, 20, 75), [0, 0, 255, 255]));
    // on the screen: the stroke below the page, over the surround beside it
    let px = read_texture(&gpu, &out, tw, th).unwrap();
    assert!(close(at(&px, tw, 70, 150), [0, 0, 255, 255]), "{:?}", at(&px, tw, 70, 150));
    assert!(close(at(&px, tw, 100, 150), [20, 20, 20, 255]));
    assert!(close(at(&px, tw, 100, 100), [255, 255, 255, 255]));
    assert!(close(at(&px, tw, 70, 170), [20, 20, 20, 255]));
    // moved back onto the page: the composite is the page again
    let first = *frame.leaves()[0];
    let frame = Frame {
        layers: vec![Layered::One(FrameLayer { nested: None, transform: UNMOVED, ..first })],
        revision: 2,
        ..frame
    };
    gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (tw, th), map, surround)]);
    let (area, _) = r.read_composite(&gpu).unwrap();
    assert_eq!((area.x, area.y, area.width, area.height), (0, 0, 100, 80));
    let px = read_texture(&gpu, &out, tw, th).unwrap();
    assert!(close(at(&px, tw, 70, 150), [20, 20, 20, 255]));
    assert!(close(at(&px, tw, 70, 110), [0, 0, 255, 255]));
    // a paper that fills everything: its colour round the page in place of the surround, the
    // composite past the page filled too (the layer moved down again over it)
    let frame = Frame {
        paper: Some([1.0, 0.0, 0.0]),
        paper_infinite: true,
        layers: vec![Layered::One(first)],
        revision: 3,
        ..frame
    };
    gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (tw, th), map, surround)]);
    let (area, all) = r.read_composite(&gpu).unwrap();
    assert!(close(at(&all, area.width, 50, 100), [255, 0, 0, 255]));
    let px = read_texture(&gpu, &out, tw, th).unwrap();
    assert!(close(at(&px, tw, 10, 10), [255, 0, 0, 255]), "{:?}", at(&px, tw, 10, 10));
    assert!(close(at(&px, tw, 100, 100), [255, 0, 0, 255]));
    assert!(close(at(&px, tw, 70, 150), [0, 0, 255, 255]));
}

/// A camera far off the page (a scene's camera flown thousands of pixels away, which the canvas
/// follows while playing): the layers there show on the screen over the paper that fills
/// everything, not the paper alone (the composite was kept within a page of the page, so nothing
/// that far ever showed); back over the page, the page shows as before.
#[test]
fn layers_far_off_the_page_show_where_the_view_follows_a_camera_there() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (100, 80);
    let mut car = Raster::new(w, h);
    fill(&mut car, 10, 10, 50, 40, [0, 0, 255, 255]);
    let mut home = Raster::new(w, h);
    fill(&mut home, 40, 30, 60, 50, [0, 255, 0, 255]);
    // the car moved 6000 left and 1500 down; another layer on the page
    let layer = |id, pixels, transform| {
        Layered::One(FrameLayer {
            nested: None,
            id,
            pixels,
            opacity: 1.0,
            tint: None,
            transform,
            nearest: false,
            blend: BlendMode::Normal,
        })
    };
    let frame = Frame {
        canvas: (w, h),
        paper: Some([1.0, 0.5, 0.0]),
        paper_infinite: true,
        layers: vec![layer(1, &car, [1.0, 0.0, 0.0, 1.0, -6000.0, 1500.0]), layer(2, &home, UNMOVED)],
        selection: None,
        revision: 1,
    };
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let (tw, th) = (200, 200);
    let out = target(&gpu, tw, th);
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let surround = [20.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0];
    // the view showing (-6050..-5850, 1450..1650) at 1:1: the car's (−5990..−5950, 1510..1540)
    let camera = [1.0, 0.0, 0.0, 1.0, 6050.0, -1450.0];
    gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (tw, th), camera, surround)]);
    let px = read_texture(&gpu, &out, tw, th).unwrap();
    // the car at (60..100, 60..90) of the screen; the paper round it
    assert!(close(at(&px, tw, 80, 75), [0, 0, 255, 255]), "the car: {:?}", at(&px, tw, 80, 75));
    assert!(close(at(&px, tw, 150, 150), [255, 128, 0, 255]), "the paper: {:?}", at(&px, tw, 150, 150));
    let (area, _) = r.read_composite(&gpu).unwrap();
    assert!(area.x <= -5990 && area.x + area.width as i32 >= -5950, "{area:?}");
    assert!(area.width <= 3 * w && area.height <= 3 * h, "at most three pages: {area:?}");
    // back over the page: the layer there, and the page reads back
    let map = [1.0, 0.0, 0.0, 1.0, 50.0, 50.0];
    let frame = Frame { revision: 2, ..frame };
    gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (tw, th), map, surround)]);
    let px = read_texture(&gpu, &out, tw, th).unwrap();
    assert!(close(at(&px, tw, 100, 90), [0, 255, 0, 255]), "{:?}", at(&px, tw, 100, 90));
    assert!(close(at(&px, tw, 60, 60), [255, 128, 0, 255]), "{:?}", at(&px, tw, 60, 60));
    let page = r.read_canvas(&gpu).unwrap();
    assert!(close(at(&page, w, 50, 40), [0, 255, 0, 255]));
}

#[test]
fn the_screen_round_a_selection_is_hatched_and_a_layer_can_take_whole_pixels() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (100, 80);
    let mut ink = Raster::new(w, h);
    fill(&mut ink, 10, 10, 11, 11, [0, 0, 0, 255]);
    // the left half selected
    let mut mask = Raster::new(w, h);
    fill(&mut mask, 0, 0, 50, 80, [0, 0, 0, 255]);
    let (tw, th) = (300, 200);
    let out = target(&gpu, tw, th);
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let surround = [20.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0];
    let render = |selection: Option<FrameSelection<'_>>, nearest: bool| {
        let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        // half a pixel along: whole pixels, or blended
        let transform = [1.0, 0.0, 0.0, 1.0, 0.5, 0.0];
        let frame = Frame {
            canvas: (w, h),
            paper: Some([1.0, 1.0, 1.0]),
            paper_infinite: false,
            layers: vec![Layered::One(FrameLayer {
                nested: None,
                id: 1,
                pixels: &ink,
                opacity: 1.0,
                tint: None,
                transform,
                nearest,
                blend: BlendMode::Normal,
            })],
            selection,
            revision: 1,
        };
        let map = [1.0, 0.0, 0.0, 1.0, 100.0, 60.0];
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (tw, th), map, surround)]);
        (read_texture(&gpu, &out, tw, th).unwrap(), r.read_canvas(&gpu).unwrap())
    };
    let (plain, page) = render(None, true);
    assert_eq!(at(&page, w, 10, 10), [0, 0, 0, 255]);
    let (_, blended) = render(None, false);
    assert!(at(&blended, w, 10, 10)[0] > 60, "{:?}", at(&blended, w, 10, 10));
    let sel = FrameSelection { id: 9, pixels: &mask, transform: UNMOVED, strength: 1.0, time: 0.0 };
    let (hatched, _) = render(Some(sel), true);
    // inside the selection (the page's left half) nothing changes
    for y in 70..130 {
        for x in 105..145 {
            assert_eq!(at(&hatched, tw, x, y), at(&plain, tw, x, y), "{x}, {y}");
        }
    }
    // outside: stripes, lighter on the dark surround and darker on the white paper
    let row = |x0: u32, x1: u32, y: u32| (x0..x1).map(|x| at(&hatched, tw, x, y)[0]).collect::<Vec<u8>>();
    let surround_row = row(0, 90, 20);
    assert!(surround_row.iter().any(|v| *v > 60) && surround_row.iter().any(|v| *v <= 21), "{surround_row:?}");
    let paper_row = row(160, 195, 100);
    assert!(paper_row.iter().any(|v| *v < 220) && paper_row.iter().any(|v| *v >= 254), "{paper_row:?}");
    // as strong as the setting says: none at all at 0
    let none = FrameSelection { strength: 0.0, ..sel };
    let (faint, _) = render(Some(none), true);
    assert_eq!(at(&faint, tw, 30, 20), at(&plain, tw, 30, 20));
}

/// A layer is sent a run of changed tiles at a time along each row of tiles, not tile by tile: a
/// whole 1000 × 600 layer in 10 writes (it was 160), the right and bottom tiles cut to the
/// picture's edge, every pixel where it belongs; then only the runs changed.
#[test]
fn a_layer_is_sent_a_run_of_changed_tiles_at_a_time() {
    use tooncraft_engine::raster::TILE;
    let Some(gpu) = gpu() else { return };
    let (w, h) = (1000u32, 600u32);
    let shade = |x: u32, y: u32, k: u8| [(x % 251) as u8, (y % 241) as u8, k, 255];
    let mut ink = Raster::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let tile = ink.tile_mut(x / TILE, y / TILE).unwrap();
            let at = (((y % TILE) * TILE + x % TILE) * 4) as usize;
            tile.px[at..at + 4].copy_from_slice(&shade(x, y, 1));
        }
    }
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let draw = |r: &mut Renderer, ink: &Raster, revision: u64| {
        let frame = Frame {
            canvas: (w, h),
            paper: Some([1.0; 3]),
            paper_infinite: false,
            layers: vec![Layered::One(FrameLayer {
                nested: None,
                id: 1,
                pixels: ink,
                opacity: 1.0,
                tint: None,
                transform: UNMOVED,
                nearest: false,
                blend: BlendMode::Normal,
            })],
            selection: None,
            revision,
        };
        let out = target(&gpu, w, h);
        let view = out.create_view(&wgpu::TextureViewDescriptor::default());
        let cmds = r.render(&gpu.device, &gpu.queue, &frame, &view, (w, h), IDENTITY, [0.0, 0.0, 0.0, 1.0]);
        gpu.queue.submit([cmds]);
        r.read_canvas(&gpu).unwrap()
    };
    let px = draw(&mut r, &ink, 1);
    let tiles = w.div_ceil(TILE) * h.div_ceil(TILE);
    println!("a whole {w}×{h} layer: {} writes ({tiles} tile by tile)", r.writes());
    assert_eq!(r.writes(), h.div_ceil(TILE) as usize);
    for (x, y) in [(0, 0), (63, 0), (64, 0), (500, 300), (999, 0), (999, 599), (0, 599), (959, 575), (960, 576)] {
        assert_eq!(at(&px, w, x, y), shade(x, y, 1), "at {x}, {y}");
    }
    // tiles 2, 5 and 6 of the fourth row changed: two runs
    for tx in [2u32, 5, 6] {
        for y in 3 * TILE..4 * TILE {
            for x in tx * TILE..(tx + 1) * TILE {
                let tile = ink.tile_mut(tx, 3).unwrap();
                let at = (((y % TILE) * TILE + x % TILE) * 4) as usize;
                tile.px[at..at + 4].copy_from_slice(&shade(x, y, 9));
            }
        }
    }
    let px = draw(&mut r, &ink, 2);
    assert_eq!(r.writes(), 2);
    assert_eq!(at(&px, w, 2 * TILE + 5, 3 * TILE + 5), shade(2 * TILE + 5, 3 * TILE + 5, 9));
    assert_eq!(at(&px, w, 7 * TILE - 1, 4 * TILE - 1), shade(7 * TILE - 1, 4 * TILE - 1, 9));
    assert_eq!(at(&px, w, 4 * TILE, 3 * TILE), shade(4 * TILE, 3 * TILE, 1));
    // nothing changed: nothing sent
    draw(&mut r, &ink, 3);
    assert_eq!(r.writes(), 0);
}

/// A layer is drawn only over the part of the canvas it can reach (its painted tiles where its
/// transform puts them): moved by parts of a pixel, turned, scaled up and down and mirrored, it lays
/// exactly the pixels it laid drawn over all of the canvas (the same picture with a speck far off
/// painted, whose reach is the whole canvas).
#[test]
fn a_layer_drawn_only_where_it_reaches_lays_what_it_laid_drawn_everywhere() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (640, 420);
    let mut shape = Raster::new(w, h);
    fill(&mut shape, 300, 200, 340, 230, [200, 40, 10, 255]);
    fill(&mut shape, 300, 200, 340, 201, [90, 20, 5, 128]);
    fill(&mut shape, 339, 200, 340, 230, [30, 30, 90, 160]);
    fill(&mut shape, 310, 210, 312, 212, [0, 0, 0, 0]);
    let mut specked = shape.clone();
    fill(&mut specked, 1, 1, 2, 2, [10, 10, 10, 255]);
    let render = |pixels: &Raster, transform: [f32; 6]| {
        let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        let frame = Frame {
            canvas: (w, h),
            paper: Some([1.0, 1.0, 1.0]),
            paper_infinite: false,
            layers: vec![Layered::One(FrameLayer {
                nested: None,
                id: 1,
                pixels,
                opacity: 1.0,
                tint: None,
                transform,
                nearest: false,
                blend: BlendMode::Normal,
            })],
            selection: None,
            revision: 1,
        };
        let out = target(&gpu, w, h);
        let view = out.create_view(&wgpu::TextureViewDescriptor::default());
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (w, h), IDENTITY, [0.0, 0.0, 0.0, 1.0])]);
        r.read_canvas(&gpu).unwrap()
    };
    // about the shape's middle: turned by `turn`, scaled by `scale` (mirrored when negative across),
    // then moved by `by`
    let (cx, cy) = (320.0f32, 215.0f32);
    for (turn, scale, by) in [
        (0.0f32, 1.0f32, (13.37f32, 7.61f32)),
        (0.0, 1.0, (-0.5, 0.25)),
        (0.52, 1.0, (0.3, -0.7)),
        (1.3, 3.7, (2.2, 1.9)),
        (-0.2, 0.3, (40.6, 10.1)),
        (0.0, -1.6, (0.45, 0.55)),
        (0.0, 2.5, (0.0, 0.0)),
    ] {
        let (sin, cos) = turn.sin_cos();
        let (a, b, c, d) = (cos * scale, sin * scale, -sin * scale.abs(), cos * scale.abs());
        let (e, f) = (cx + by.0 - (a * cx + c * cy), cy + by.1 - (b * cx + d * cy));
        let m = [a, b, c, d, e, f];
        let near = render(&shape, m);
        let everywhere = render(&specked, m);
        // the shape's box where it goes, and a margin
        let reach = 26.0 * scale.abs() + 8.0;
        let (mx, my) = (cx + by.0, cy + by.1);
        let mut shown = 0;
        for y in (my - reach).max(0.0) as u32..((my + reach) as u32).min(h) {
            for x in (mx - reach).max(0.0) as u32..((mx + reach) as u32).min(w) {
                let (p, q) = (at(&near, w, x, y), at(&everywhere, w, x, y));
                assert_eq!(p, q, "({x}, {y}) turned {turn}, scaled {scale}, moved {by:?}");
                shown += usize::from(p != [255, 255, 255, 255]);
            }
        }
        assert!(shown > 20, "{shown} pixels of the shape turned {turn}, scaled {scale}, moved {by:?}");
    }
}

/// While one layer moves over others, what lies under it is kept as one picture and only it and
/// what is over it are laid again: every composite is the one a renderer drawing all of it makes,
/// and far fewer pixels are laid.
#[test]
fn a_layer_moving_over_others_lays_only_itself_and_what_is_over_it_as_a_whole_composite_would() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (512, 384);
    let mut backs = Vec::new();
    for (i, colour) in [[200, 30, 30, 255], [30, 200, 30, 160], [30, 30, 200, 120]].into_iter().enumerate() {
        let mut r = Raster::new(w, h);
        let i = i as u32;
        // (short of the page's last tiles: moved, their tiles stay on the page and its area as it is)
        fill(&mut r, 20 * i, 10 * i, w - 70 * i, h - 70 * i, colour);
        backs.push(r);
    }
    let mut dot = Raster::new(w, h);
    fill(&mut dot, 100, 100, 140, 130, [250, 250, 20, 255]);
    let mut over = Raster::new(w, h);
    fill(&mut over, 300, 50, 360, 300, [10, 10, 10, 90]);
    fn layer(id: u64, pixels: &Raster, transform: [f32; 6]) -> Layered<FrameLayer<'_>> {
        Layered::One(FrameLayer {
            nested: None,
            id,
            pixels,
            opacity: 1.0,
            tint: None,
            transform,
            nearest: false,
            blend: BlendMode::Normal,
        })
    }
    let frame = |moved: usize, k: f32| {
        let place = |i: usize| if i == moved { [1.0, 0.0, 0.0, 1.0, 7.3 * k, 3.1 * k] } else { IDENTITY };
        let mut layers: Vec<_> = backs.iter().enumerate().map(|(i, r)| layer(i as u64 + 1, r, place(i))).collect();
        layers.push(layer(10, &dot, place(3)));
        layers.push(layer(11, &over, place(4)));
        Frame {
            canvas: (w, h),
            paper: Some([1.0, 1.0, 1.0]),
            paper_infinite: false,
            layers,
            selection: None,
            revision: (moved * 100) as u64 + k as u64 + 1,
        }
    };
    let out = target(&gpu, w, h);
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let draw = |r: &mut Renderer, f: &Frame<'_>| {
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, f, &view, (w, h), IDENTITY, [0.0, 0.0, 0.0, 1.0])]);
        (r.read_canvas(&gpu).unwrap(), r.laid_pixels())
    };
    let mut kept = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let page = u64::from(w * h);
    // the dot (fourth of five) moving, then the second of the backs
    for moved in [3, 1] {
        for k in 0..6 {
            let f = frame(moved, k as f32);
            let (px, laid) = draw(&mut kept, &f);
            let (whole, all) = draw(&mut Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm), &f);
            assert!(px == whole, "moving layer {moved}, step {k}: the composite differs from a whole one");
            // a whole composite lays the paper and the first back over all of the page, the others
            // over their parts
            assert!(all >= 3 * page, "{all}");
            if k >= 2 {
                // the dot and what is over it alone (the picture under it copied, not laid)
                let most = if moved == 3 { page } else { 3 * page };
                assert!(laid <= most, "moving layer {moved}, step {k}: {laid} pixels laid, {all} drawing all of it");
            }
        }
    }
}

/// A picture shown where `transform` puts it, as it is.
fn placed(id: u64, pixels: &Raster, transform: [f32; 6]) -> FrameLayer<'_> {
    FrameLayer {
        nested: None,
        id,
        pixels,
        opacity: 1.0,
        tint: None,
        transform,
        nearest: false,
        blend: BlendMode::Normal,
    }
}

/// Layers inside groups, under masks (inverted too), tinted at part strength (as an onion skin's
/// neighbours are), with a blend mode, moved off the canvas and holding pixels past the canvas are
/// drawn only where they reach as well: the frame comes out pixel for pixel as with every picture's
/// far corners touched (nothing painted there: their reach is all of the canvas), laying fewer
/// pixels.
#[test]
fn layers_in_groups_and_under_masks_drawn_only_where_they_reach_lay_what_they_laid_drawn_everywhere() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (512, 384);
    let block = |x0, y0, x1, y1, px| {
        let mut r = Raster::new(w, h);
        fill(&mut r, x0, y0, x1, y1, px);
        r
    };
    let mut past = Raster::new(w, h);
    past.paste_any(-40, -30, 70, 60, &[40, 90, 160, 200].repeat(70 * 60));
    let near = [
        block(60, 50, 130, 110, [220, 40, 20, 255]),
        block(100, 80, 180, 150, [20, 40, 150, 150]),
        block(260, 60, 380, 200, [255, 255, 255, 255]),
        block(240, 40, 400, 220, [30, 160, 60, 230]),
        block(300, 240, 420, 330, [90, 90, 90, 255]),
        block(280, 230, 440, 350, [200, 150, 20, 255]),
        block(40, 240, 140, 330, [10, 10, 10, 255]),
        block(150, 200, 230, 300, [180, 60, 200, 255]),
        block(200, 10, 230, 30, [1, 2, 3, 255]),
        past,
    ];
    let everywhere: Vec<Raster> = near
        .iter()
        .map(|r| {
            let mut r = r.clone();
            fill(&mut r, w - 1, 0, w, 1, [0; 4]);
            fill(&mut r, 0, h - 1, 1, h, [0; 4]);
            let b = r.content_tile_bounds();
            assert!(b.x0 <= 0 && b.y0 <= 0 && b.x1 >= w as i32 && b.y1 >= h as i32, "{b:?}");
            r
        })
        .collect();
    let render = |p: &[Raster]| {
        let turned = |t: f32, s: f32, e: f32, f: f32| {
            let (sin, cos) = t.sin_cos();
            [cos * s, sin * s, -sin * s, cos * s, e, f]
        };
        let by = |e: f32, f: f32| [1.0, 0.0, 0.0, 1.0, e, f];
        let one = |i: usize, transform| placed(i as u64 + 1, &p[i], transform);
        let frame = Frame {
            canvas: (w, h),
            paper: Some([1.0, 1.0, 1.0]),
            paper_infinite: false,
            layers: vec![
                Layered::Group {
                    items: vec![
                        Layered::One(one(0, turned(0.2, 1.1, 20.3, -30.6))),
                        Layered::One(one(1, by(-7.5, 3.25))),
                    ],
                    opacity: 0.6,
                    blend: BlendMode::Normal,
                    tint: None,
                },
                Layered::Masked {
                    base: vec![Layered::One(one(2, turned(-0.3, 0.8, 40.2, 90.4)))],
                    show_base: false,
                    inverted: false,
                    members: vec![Layered::One(one(3, by(12.5, -4.5)))],
                    blend: BlendMode::Normal,
                },
                Layered::Masked {
                    base: vec![Layered::One(one(4, by(5.5, 2.5)))],
                    show_base: false,
                    inverted: true,
                    members: vec![Layered::One(one(5, turned(0.1, 1.0, 30.0, -40.0)))],
                    blend: BlendMode::Normal,
                },
                Layered::One(FrameLayer { tint: Some([0.9, 0.1, 0.1]), opacity: 0.4, ..one(6, by(9.7, -3.3)) }),
                Layered::One(FrameLayer { blend: BlendMode::Multiply, ..one(7, turned(0.4, 1.3, -60.0, -20.0)) }),
                Layered::One(one(8, by(900.0, 0.0))),
                Layered::One(one(9, by(50.5, 45.5))),
            ],
            selection: None,
            revision: 1,
        };
        let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        let out = target(&gpu, w, h);
        let view = out.create_view(&wgpu::TextureViewDescriptor::default());
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (w, h), IDENTITY, [0.0, 0.0, 0.0, 1.0])]);
        (r.read_canvas(&gpu).unwrap(), r.laid_pixels())
    };
    let (px, laid) = render(&near);
    let (whole, all) = render(&everywhere);
    for y in 0..h {
        for x in 0..w {
            assert_eq!(at(&px, w, x, y), at(&whole, w, x, y), "({x}, {y})");
        }
    }
    assert!(laid < all, "{laid} pixels laid, {all} with every picture reaching everywhere");
    // everything shows: the group, both masks' members, the tinted one, the one past the canvas
    for (x, y) in [(100, 60), (330, 150), (290, 250), (90, 280), (40, 40)] {
        assert_ne!(at(&px, w, x, y), [255, 255, 255, 255], "({x}, {y})");
    }
}

/// The picture kept under a moving layer is made again whenever what it holds changes: a layer
/// under the moving one painted on, taken back to what it was (an undo), hidden, the paper's colour,
/// the view showing another part (the composite's area moving) and a target of another size. Every
/// frame shows as a renderer drawing all of it shows it, and once it is kept fewer pixels are laid.
#[test]
fn the_picture_kept_under_a_moving_layer_is_made_again_when_anything_under_it_changes() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (512, 384);
    let mut backs = Vec::new();
    for (i, colour) in [[200, 30, 30, 255], [30, 160, 30, 160], [30, 30, 120, 120]].into_iter().enumerate() {
        let mut r = Raster::new(w, h);
        let i = i as u32;
        fill(&mut r, 20 * i, 10 * i, w - 30 * i, h - 5 * i, colour);
        backs.push(r);
    }
    let mut painted = backs[1].clone();
    fill(&mut painted, 90, 90, 200, 160, [5, 5, 60, 255]);
    let mut dot = Raster::new(w, h);
    fill(&mut dot, 100, 100, 140, 130, [250, 250, 20, 255]);
    let mut over = Raster::new(w, h);
    fill(&mut over, 120, 50, 360, 300, [10, 10, 10, 90]);
    let mut far = Raster::new(w, h);
    fill(&mut far, 20, 100, 80, 160, [0, 200, 200, 255]);
    let draw = |r: &mut Renderer, f: &Frame<'_>, map: [f32; 6], size: (u32, u32)| {
        let out = target(&gpu, size.0, size.1);
        let view = out.create_view(&wgpu::TextureViewDescriptor::default());
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, f, &view, size, map, [0.1, 0.1, 0.1, 1.0])]);
        (read_texture(&gpu, &out, size.0, size.1).unwrap(), r.laid_pixels())
    };
    let (white, grey) = ([1.0, 1.0, 1.0], [0.5, 0.5, 0.5]);
    let (page, wide) = ((w, h), (700, 500));
    // the view showing the canvas from (300, 40) on: the far layer too, past the page
    let pan = [1.0, 0.0, 0.0, 1.0, -300.0, -40.0];
    // (the second back painted on, the first back shown, the paper, the view, the target's size)
    let states = [
        (false, true, white, IDENTITY, page),
        (true, true, white, IDENTITY, page),
        (false, true, white, IDENTITY, page),
        (false, false, white, IDENTITY, page),
        (false, true, grey, IDENTITY, page),
        (false, true, grey, pan, page),
        (false, true, grey, IDENTITY, wide),
        (false, true, grey, IDENTITY, page),
    ];
    let mut kept = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let mut k = 0u64;
    let mut areas = Vec::new();
    for (n, (paints, first, paper, map, size)) in states.into_iter().enumerate() {
        // each state three times, the dot moving on: changed, the picture made, the picture used
        for again in 0..3 {
            k += 1;
            let mut layers = Vec::new();
            if first {
                layers.push(Layered::One(placed(1, &backs[0], IDENTITY)));
            }
            layers.push(Layered::One(placed(2, if paints { &painted } else { &backs[1] }, IDENTITY)));
            layers.push(Layered::One(placed(3, &backs[2], IDENTITY)));
            layers.push(Layered::One(placed(10, &dot, [1.0, 0.0, 0.0, 1.0, 7.3 * k as f32, 3.1 * k as f32])));
            layers.push(Layered::One(placed(11, &over, IDENTITY)));
            layers.push(Layered::One(placed(12, &far, [1.0, 0.0, 0.0, 1.0, 640.0, 0.0])));
            let f = Frame {
                canvas: (w, h),
                paper: Some(paper),
                paper_infinite: false,
                layers,
                selection: None,
                revision: k,
            };
            let (px, laid) = draw(&mut kept, &f, map, size);
            let (whole, all) = draw(&mut Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm), &f, map, size);
            assert!(px == whole, "state {n}, frame {again}: it shows other than a whole composite");
            if again == 2 {
                assert!(laid < all, "state {n}: {laid} pixels laid with the picture kept, {all} drawing all of it");
            }
        }
        areas.push(kept.read_composite(&gpu).unwrap().0);
    }
    // (the view past the page and the larger target moved the composite's area)
    assert_ne!(areas[5], areas[0], "the area with the view past the page");
    assert_ne!(areas[6], areas[0], "the area under a larger target");
}

/// A layer dragged over the page's edge changes the composite's area at every step, and what lies
/// under it is still kept as one picture, laid where each new area has it rather than made again:
/// each of sixty such composites is the one a renderer drawing all of it makes, laying only the
/// layer and what is over it.
#[test]
fn the_picture_kept_under_a_layer_dragged_over_the_page_s_edge_stays_while_the_area_changes() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (512, 384);
    let block = |x0, y0, x1, y1, px| {
        let mut r = Raster::new(w, h);
        fill(&mut r, x0, y0, x1, y1, px);
        r
    };
    // under the dot: the page whole, a part of it, a picture moved between pixels, a group, and a
    // picture reaching past the page's right edge
    let whole = block(0, 0, w, h, [200, 30, 30, 255]);
    let part = block(40, 30, 400, 300, [30, 200, 30, 160]);
    let between = block(70, 70, 300, 250, [30, 30, 200, 120]);
    let (a, b) = (block(200, 200, 260, 240, [90, 20, 160, 200]), block(230, 100, 290, 330, [20, 160, 160, 140]));
    let past = block(400, 150, 500, 200, [160, 160, 20, 255]);
    let dot = block(100, 100, 140, 130, [250, 250, 20, 255]);
    let over = block(300, 50, 360, 300, [10, 10, 10, 90]);
    fn one(id: u64, pixels: &Raster, transform: [f32; 6]) -> Layered<FrameLayer<'_>> {
        Layered::One(placed(id, pixels, transform))
    }
    let by = |x: f32, y: f32| [1.0, 0.0, 0.0, 1.0, x, y];
    let frame = |k: usize| {
        let step = k as f32;
        Frame {
            canvas: (w, h),
            paper: Some([1.0, 1.0, 1.0]),
            paper_infinite: false,
            layers: vec![
                one(1, &whole, IDENTITY),
                one(2, &part, IDENTITY),
                one(3, &between, by(10.5, 7.25)),
                Layered::Group {
                    items: vec![one(4, &a, IDENTITY), one(5, &b, by(-3.4, 2.6))],
                    opacity: 0.8,
                    blend: BlendMode::Normal,
                    tint: None,
                },
                one(6, &past, by(60.3, 0.0)),
                // (its tiles cross the left edge from step 6 on, the top one from step 17 on)
                one(10, &dot, by(-40.0 - 4.3 * step, -30.0 - 2.1 * step)),
                one(11, &over, IDENTITY),
            ],
            selection: None,
            revision: k as u64 + 1,
        }
    };
    // (the view zoomed out: it shows the plane round the page)
    let zoomed = [0.5, 0.0, 0.0, 0.5, 128.0, 96.0];
    let out = target(&gpu, w, h);
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let draw = |r: &mut Renderer, f: &Frame<'_>| {
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, f, &view, (w, h), zoomed, [0.0, 0.0, 0.0, 1.0])]);
        (r.read_canvas(&gpu).unwrap(), r.laid_pixels())
    };
    let mut kept = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let page = u64::from(w * h);
    let (mut areas, mut last) = (0, None);
    for k in 0..66 {
        let f = frame(k);
        let area = composite_area(&f, zoomed, (w, h), 8192);
        areas += usize::from(last.replace(area).is_some_and(|before| before != area));
        let (px, laid) = draw(&mut kept, &f);
        let (whole, all) = draw(&mut Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm), &f);
        assert!(px == whole, "step {k}: the composite differs from a whole one");
        assert!(all >= 2 * page, "{all}");
        if k >= 2 {
            // the dot and what is over it alone
            assert!(laid < page, "step {k}: {laid} pixels laid ({all} drawing all of it): what is under the dot too");
        }
    }
    assert!(areas >= 60, "the composite's area changed at {areas} steps");
}

/// A composite's slots take the bindings the composite before made for the same textures: a layer
/// moving over others makes none again, a picture more makes its own alone, and every frame is the
/// one a renderer binding all of it makes.
#[test]
fn a_composite_takes_the_bindings_of_the_one_before_for_what_it_showed() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (256, 256);
    let block = |x0, y0, x1, y1, px| {
        let mut r = Raster::new(w, h);
        fill(&mut r, x0, y0, x1, y1, px);
        r
    };
    let back = block(0, 0, w, h, [200, 30, 30, 255]);
    let (a, b) = (block(20, 20, 120, 90, [30, 200, 30, 160]), block(60, 40, 200, 200, [30, 30, 200, 120]));
    let dot = block(100, 100, 140, 130, [250, 250, 20, 255]);
    let more = block(10, 150, 60, 220, [10, 10, 10, 90]);
    fn one(id: u64, pixels: &Raster, transform: [f32; 6]) -> Layered<FrameLayer<'_>> {
        Layered::One(placed(id, pixels, transform))
    }
    let frame = |k: usize| {
        let mut layers = vec![
            one(1, &back, IDENTITY),
            Layered::Group {
                items: vec![one(2, &a, IDENTITY), one(3, &b, IDENTITY)],
                opacity: 0.7,
                blend: BlendMode::Normal,
                tint: None,
            },
            one(4, &dot, [1.0, 0.0, 0.0, 1.0, 3.5 * k as f32, 1.5 * k as f32]),
        ];
        if k >= 5 {
            layers.push(one(5, &more, IDENTITY));
        }
        Frame {
            canvas: (w, h),
            paper: Some([1.0, 1.0, 1.0]),
            paper_infinite: false,
            layers,
            selection: None,
            revision: k as u64 + 1,
        }
    };
    let out = target(&gpu, w, h);
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let draw = |r: &mut Renderer, f: &Frame<'_>| {
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, f, &view, (w, h), IDENTITY, [0.0, 0.0, 0.0, 1.0])]);
        (r.read_canvas(&gpu).unwrap(), r.binds_made())
    };
    let mut kept = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    for k in 0..8 {
        let f = frame(k);
        let (px, made) = draw(&mut kept, &f);
        let (whole, all) = draw(&mut Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm), &f);
        assert!(px == whole, "step {k}: the composite differs from one binding all of it");
        // the paper, the back, the group and its two, the dot (and then the picture more)
        assert_eq!(all, if k >= 5 { 7 } else { 6 }, "step {k}: bindings made for all of it");
        let anew = match k {
            0 => 6,
            5 => 1,
            _ => 0,
        };
        assert_eq!(made, anew, "step {k}: bindings made");
    }
}

/// A symbol's frame and a group are laid only where they can lay anything (the part of the frame
/// its texture holds where the layer's map puts it; what a group's pictures reach together): the
/// canvas comes out pixel for pixel as with both reaching all of it, far fewer pixels laid. Laid
/// over the whole canvas each, as they were, the four of the paper, the layer, the symbol and the
/// group make four canvases whatever they hold.
#[test]
fn a_symbol_s_frame_and_a_group_are_laid_only_where_they_reach() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (512u32, 384u32);
    let mut under = Raster::new(w, h);
    fill(&mut under, 0, 0, w, h, [60, 120, 30, 255]);
    let mut part = Raster::new(256, 256);
    fill(&mut part, 70, 80, 150, 140, [200, 40, 10, 255]);
    fill(&mut part, 90, 90, 110, 120, [20, 30, 90, 130]);
    let blank = Raster::new(256, 256);
    let mut member = Raster::new(w, h);
    fill(&mut member, 400, 300, 440, 330, [10, 20, 200, 255]);
    let mut specked = member.clone();
    fill(&mut specked, w - 1, 0, w, 1, [0; 4]);
    fill(&mut specked, 0, h - 1, 1, h, [0; 4]);
    let symbol = |key: u64, area: IRect| {
        std::sync::Arc::new(Nested {
            key,
            size: (256, 256),
            area,
            paper: None,
            items: vec![Layered::One(NestedPart {
                id: NESTED_BIT | 5,
                pixels: part.clone(),
                nested: None,
                opacity: 1.0,
                blend: BlendMode::Normal,
                matrix: Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 },
            })],
            made: 0,
            effects: Vec::new(),
            over: None,
            full: None,
            smaller: None,
        })
    };
    // (the frame's texture over its painted tiles alone, and over all of the frame)
    let tight = symbol(1, IRect::new(64, 64, 192, 192));
    let whole = symbol(2, IRect::new(0, 0, 256, 256));
    let render = |symbol: &std::sync::Arc<Nested>, member: &Raster, transform: [f32; 6]| {
        let frame = Frame {
            canvas: (w, h),
            paper: Some([1.0, 1.0, 1.0]),
            paper_infinite: false,
            layers: vec![
                Layered::One(placed(1, &under, IDENTITY)),
                Layered::One(FrameLayer { nested: Some(symbol), opacity: 0.8, ..placed(2, &blank, transform) }),
                Layered::Group {
                    items: vec![Layered::One(placed(3, member, IDENTITY))],
                    opacity: 0.7,
                    blend: BlendMode::Normal,
                    tint: None,
                },
            ],
            selection: None,
            revision: 1,
        };
        let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        let out = target(&gpu, w, h);
        let view = out.create_view(&wgpu::TextureViewDescriptor::default());
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (w, h), IDENTITY, [0.0, 0.0, 0.0, 1.0])]);
        (r.read_canvas(&gpu).unwrap(), r.laid_pixels())
    };
    let (sin, cos) = 0.3f32.sin_cos();
    let canvas = u64::from(w * h);
    for (k, transform) in [
        [2.0, 0.0, 0.0, 2.0, 0.0, -60.0],
        [2.0, 0.0, 0.0, 2.0, 0.5, -60.25],
        [cos * 1.7, sin * 1.7, -sin * 1.7, cos * 1.7, 80.3, -70.6],
    ]
    .into_iter()
    .enumerate()
    {
        let (px, laid) = render(&tight, &member, transform);
        let (all, everywhere) = render(&whole, &specked, transform);
        let mut shown = 0;
        for y in 0..h {
            for x in 0..w {
                assert_eq!(at(&px, w, x, y), at(&all, w, x, y), "({x}, {y}) under {transform:?}");
                shown += usize::from(at(&px, w, x, y) != [60, 120, 30, 255]);
            }
        }
        // (the symbol's block and the group's both show)
        assert!(shown > 4000, "{shown} pixels show under {transform:?}");
        println!("a symbol and a group over a layer: {laid} pixels laid, {everywhere} reaching everywhere");
        assert!(laid < 3 * canvas, "{laid} pixels laid under {transform:?}");
        // (twice the frame's size, it covers the canvas: all four laid over all of it)
        assert!(k == 2 || everywhere >= 4 * canvas, "{everywhere} pixels laid under {transform:?}");
    }
}

/// Row `id` among others: `pixels` laid with `opacity` and `blend`, moved by `shift`.
fn row(id: u64, pixels: &Raster, opacity: f32, blend: BlendMode, shift: f32) -> Layered<FrameLayer<'_>> {
    let transform = [1.0, 0.0, 0.0, 1.0, shift, shift * 0.4];
    Layered::One(FrameLayer { nested: None, id, pixels, opacity, tint: None, transform, nearest: false, blend })
}

/// Eight rows over a paper: the third (the last of `rows`) empty at first, the fourth with
/// `opacity`, the fifth laid with a blend mode, two in a group (one moved by `shift`, one with a
/// blend mode), the last moved a little.
fn rows_frame(rows: &[Raster], opacity: f32, shift: f32, revision: u64) -> Frame<'_> {
    let one = |i: usize, opacity: f32, blend: BlendMode, shift: f32| {
        rows.get(i).map(|r| row(i as u64 + 1, r, opacity, blend, shift))
    };
    let normal = BlendMode::Normal;
    let mut layers: Vec<_> = [
        one(0, 1.0, normal, 0.0),
        one(1, 1.0, normal, 0.0),
        one(7, 1.0, normal, 0.0),
        one(2, opacity, normal, 0.0),
        one(3, 1.0, BlendMode::Multiply, 0.0),
    ]
    .into_iter()
    .flatten()
    .collect();
    let items: Vec<_> =
        [one(4, 1.0, normal, shift), one(5, 1.0, BlendMode::Screen, 0.0)].into_iter().flatten().collect();
    layers.push(Layered::Group { items, opacity: 0.8, blend: normal, tint: None });
    layers.extend(one(6, 1.0, normal, 2.5));
    Frame { canvas: (512, 384), paper: Some([1.0, 1.0, 1.0]), paper_infinite: false, layers, selection: None, revision }
}

#[test]
fn a_stroke_under_other_rows_lays_them_again_only_where_it_went_as_a_whole_composite_would() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (512, 384);
    let colours: [[u8; 4]; 7] = [
        [200, 30, 30, 255],
        [30, 200, 30, 150],
        [30, 30, 200, 110],
        [240, 200, 20, 90],
        [20, 20, 20, 70],
        [250, 250, 250, 40],
        [120, 20, 160, 130],
    ];
    let mut rows: Vec<Raster> = colours
        .iter()
        .zip(0u32..)
        .map(|(c, i)| {
            let mut r = Raster::new(w, h);
            // (painted to the page's corners: the tiles its texture covers stay as a stroke goes)
            fill(&mut r, 0, 0, 6, 6, *c);
            fill(&mut r, w - 6, h - 6, w, h, *c);
            fill(&mut r, 30 + 25 * i, 20 + 15 * i, w - 30 - 40 * i, h - 20 - 30 * i, *c);
            r
        })
        .collect();
    rows.push(Raster::new(w, h));
    let out = target(&gpu, w, h);
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let draw = |r: &mut Renderer, f: &Frame<'_>| {
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, f, &view, (w, h), IDENTITY, [0.0, 0.0, 0.0, 1.0])]);
        (r.read_canvas(&gpu).unwrap(), r.laid_pixels())
    };
    let mut kept = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let page = u64::from(w * h);
    let mut revision = 0;
    let mut check = |rows: &[Raster], opacity: f32, shift: f32, what: &str, most: Option<u64>| {
        revision += 1;
        let f = rows_frame(rows, opacity, shift, revision);
        let (px, laid) = draw(&mut kept, &f);
        let (whole, all) = draw(&mut Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm), &f);
        assert!(px == whole, "{what}: the composite differs from a whole one");
        // (a whole composite lays the paper and each row over the page)
        assert!(all >= 6 * page, "{what}: {all}");
        assert!(most.is_none_or(|most| laid <= most), "{what}: {laid} pixels laid, {all} drawing all of it");
    };
    check(&rows, 1.0, 0.0, "the first frame", None);
    // a stroke on the second row, on the lowest, on the one laid with a blend mode and on the
    // empty one (whose texture is made anew at each step, over more tiles): where it starts, how
    // far a step goes, its colour
    let strokes = [
        (1, 40, 100, 12, 0, [20, 20, 220, 200]),
        (0, 200, 230, 12, 0, [0, 90, 90, 180]),
        (3, 300, 150, 12, 0, [90, 200, 90, 220]),
        (7, 20, 40, 70, 60, [255, 120, 0, 230]),
    ];
    for (i, x, y, dx, dy, px) in strokes {
        for k in 0..6u32 {
            if let Some(r) = rows.get_mut(i) {
                fill(r, x + dx * k, y + dy * k, x + dx * k + 12, y + dy * k + 12, px);
            }
            // (its first step makes the picture kept under it; from the next, the rows over it
            // are laid over the step's tiles alone: half a page at most, of six and more)
            check(&rows, 1.0, 0.0, &format!("row {i}, step {k}"), (k >= 1).then_some(page / 2));
        }
    }
    // a row fading, a row in the group moving, a stroke on the other row in it: what is over them
    // laid again where they reach
    for (opacity, shift) in [(0.9, 0.0), (0.6, 0.0), (0.6, 1.5), (0.6, 3.0), (0.3, 4.5)] {
        check(&rows, opacity, shift, &format!("opacity {opacity}, moved {shift}"), None);
    }
    for k in 0..3u32 {
        if let Some(r) = rows.get_mut(5) {
            fill(r, 100 + 12 * k, 300, 112 + 12 * k, 312, [10, 200, 200, 255]);
        }
        check(&rows, 0.3, 4.5, &format!("in the group, step {k}"), None);
    }
}

/// Played, a storyboard drawn on ones over a row drawn on twos over still rows: once the first
/// frames have gone by, no frame lays the still rows again (the picture kept under what changes
/// holds them, though the row on twos stays the same at every other frame and the storyboard over
/// it changes), and each frame is the composite a renderer drawing all of it makes. Not played, a
/// frame where the row on twos changes lays them all again.
#[test]
fn played_rows_changing_every_few_frames_keep_the_still_rows_under_them_as_one_picture() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (512, 384);
    let page = u64::from(w * h);
    let stills: Vec<Raster> = (0..6u32)
        .map(|i| {
            let mut r = Raster::new(w, h);
            fill(&mut r, 0, 20 * i, w, h - 10 * i, [40 * i as u8, 200 - 30 * i as u8, 90, 120 + 20 * i as u8]);
            r
        })
        .collect();
    // two drawings of the row on twos, and the storyboard's picture of each of four frames
    let twos: Vec<Raster> = (0..2u32)
        .map(|k| {
            let mut r = Raster::new(w, h);
            fill(&mut r, 100 + 40 * k, 150, 260 + 40 * k, 300, [250, 120, 20 * k as u8, 255]);
            r
        })
        .collect();
    let story: Vec<Raster> = (0..4u32)
        .map(|k| {
            let mut r = Raster::new(w, h);
            fill(&mut r, 300, 10, 500, 120, [30 * k as u8, 30, 230, 200]);
            r
        })
        .collect();
    let frame_of = |k: usize| {
        let mut layers: Vec<_> =
            stills.iter().zip(1u64..).map(|(r, id)| row(id, r, 1.0, BlendMode::Normal, 0.0)).collect();
        // (each drawing's picture its own; the storyboard's row one picture changing)
        let d = (k / 2) % 2;
        layers.push(row(10 + d as u64, &twos[d], 1.0, BlendMode::Normal, 0.0));
        layers.push(row(20, &story[k % 4], 1.0, BlendMode::Normal, 0.0));
        Frame {
            canvas: (w, h),
            paper: Some([1.0, 1.0, 1.0]),
            paper_infinite: false,
            layers,
            selection: None,
            revision: k as u64 + 1,
        }
    };
    let out = target(&gpu, w, h);
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let draw = |r: &mut Renderer, f: &Frame<'_>| {
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, f, &view, (w, h), IDENTITY, [0.0, 0.0, 0.0, 1.0])]);
        (r.read_canvas(&gpu).unwrap(), r.laid_pixels())
    };
    for playing in [true, false] {
        let mut kept = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        kept.set_playing(playing);
        let mut most = 0;
        for k in 0..12 {
            let f = frame_of(k);
            let (px, laid) = draw(&mut kept, &f);
            let (whole, all) = draw(&mut Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm), &f);
            assert!(px == whole, "frame {k}, playing {playing}: the composite differs from a whole one");
            // (a whole composite lays the paper and the six still rows over the page at least)
            assert!(all >= 6 * page, "frame {k}: {all}");
            if k >= 3 {
                most = most.max(laid);
            }
        }
        println!("playing {playing}: at most {most} pixels laid a frame from the fourth on (a page {page})");
        if playing {
            assert!(most < page, "{most} pixels laid in a frame, played");
        } else {
            assert!(most >= 6 * page, "{most} pixels laid in a frame, not played");
        }
    }
}

/// A clear picture standing in for one still being unpacked (an undo bringing back a picture let
/// go of, a vector layer drawn again from its shapes) leaves its layer showing what it showed until
/// the picture itself comes: in a composite made whole (the renderer having let go of what it
/// keeps only to draw quicker) and in one made again only where another layer moved over it. Once
/// there, the picture shows in its place. (A tester's canvas showed nothing for a while after each
/// undo: the stand-in's texture was kept, but laid only where its own clear tiles were painted.)
#[test]
fn a_picture_standing_in_for_one_being_unpacked_leaves_its_layer_showing_what_it_showed() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (200, 120);
    let mut ink = Raster::new(w, h);
    fill(&mut ink, 10, 10, 90, 90, [0, 0, 0, 255]);
    // a picture drawn when first wanted: until then a clear one of its size stands in for it
    let mut later = Raster::new(w, h);
    fill(&mut later, 120, 10, 190, 90, [0, 0, 255, 255]);
    let drawn = Raster::drawn(w, h, false, None, std::sync::Arc::new(move |_: u32, _: u32| later.clone()));
    let standing_in = tooncraft_engine::unpack::ready_or_placeholder(&drawn);
    assert!(standing_in.is_placeholder());
    let mut dot = Raster::new(w, h);
    fill(&mut dot, 0, 0, 8, 8, [255, 0, 0, 255]);
    let out = target(&gpu, w, h);
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let draw = |r: &mut Renderer, layer: &Raster, dot_x: f32, revision: u64| {
        let frame = Frame {
            canvas: (w, h),
            paper: Some([1.0; 3]),
            paper_infinite: false,
            layers: vec![
                Layered::One(placed(1, layer, UNMOVED)),
                Layered::One(placed(2, &dot, [1.0, 0.0, 0.0, 1.0, dot_x, 40.0])),
            ],
            selection: None,
            revision,
        };
        gpu.queue.submit([r.render(&gpu.device, &gpu.queue, &frame, &view, (w, h), IDENTITY, [0.0; 4])]);
        r.read_canvas(&gpu).unwrap()
    };
    let black = [0, 0, 0, 255];
    // made whole: after the renderer let go of what it keeps
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    assert!(close(at(&draw(&mut r, &ink, 150.0, 1), w, 50, 50), black));
    let _ = r.trim();
    let px = draw(&mut r, standing_in, 150.0, 2);
    let whole = [(20, 20), (50, 50), (85, 85)].map(|(x, y)| at(&px, w, x, y));
    // made again where the dot went: from right of the square to over its middle row
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let _ = draw(&mut r, &ink, 150.0, 1);
    assert!(close(at(&draw(&mut r, &ink, 150.0, 2), w, 60, 44), black));
    let px = draw(&mut r, standing_in, 40.0, 3);
    let part = [(60, 44), (80, 40), (20, 20)].map(|(x, y)| at(&px, w, x, y));
    assert!(close(at(&px, w, 44, 44), [255, 0, 0, 255]), "the dot moved: {:?}", at(&px, w, 44, 44));
    println!("the square while a clear picture stands in: made whole {whole:?}, made again in part {part:?}");
    assert!(whole.iter().chain(&part).all(|&p| close(p, black)), "made whole {whole:?}, made again in part {part:?}");
    // the picture itself, once unpacked, in its place
    tooncraft_engine::unpack::unpack_now(drawn.packed_part().into_iter().collect());
    let shown = tooncraft_engine::unpack::ready_or_placeholder(&drawn);
    assert!(!shown.is_placeholder());
    let px = draw(&mut r, shown, 40.0, 4);
    assert!(close(at(&px, w, 150, 50), [0, 0, 255, 255]), "{:?}", at(&px, w, 150, 50));
    assert!(close(at(&px, w, 60, 60), [255, 255, 255, 255]), "{:?}", at(&px, w, 60, 60));
}
