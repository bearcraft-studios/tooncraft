//! What the view shows of layers laid out away from the page shows whole, on a real device (skipped
//! where there is none): a tester's phone showed a scene of characters laid out far from its page,
//! zoomed out, only inside a rectangle in the middle of the screen.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use tooncraft_engine::brush::BlendMode;
use tooncraft_engine::layered::Layered;
use tooncraft_engine::raster::{Raster, TILE};
use tooncraft_gpu::{Budgets, Frame, FrameLayer, Gpu, Renderer, UNMOVED, read_texture, wgpu};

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

/// A picture on a 1920 × 1080 canvas painted over its top left `w` × `h` pixels.
fn figure(w: u32, h: u32, px: [u8; 4]) -> Raster {
    let mut r = Raster::new(1920, 1080);
    for y in 0..h {
        for x in 0..w {
            let tile = r.tile_mut(x / TILE, y / TILE).unwrap();
            let at = (((y % TILE) * TILE + x % TILE) * 4) as usize;
            tile.px[at..at + 4].copy_from_slice(&px);
        }
    }
    r
}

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

fn by(x: f32, y: f32) -> [f32; 6] {
    [1.0, 0.0, 0.0, 1.0, x, y]
}

/// `layers` on a white page `canvas` pixels, the paper filling everything round it too.
fn frame<'a>(canvas: (u32, u32), layers: Vec<Layered<FrameLayer<'a>>>, revision: u64) -> Frame<'a> {
    Frame { canvas, paper: Some([1.0; 3]), paper_infinite: true, layers, selection: None, revision }
}

/// `f` drawn at `view` into a target `size` pixels, read back.
fn shown(gpu: &Gpu, r: &mut Renderer, f: &Frame<'_>, view: [f32; 6], size: (u32, u32)) -> Vec<u8> {
    let out = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test target"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target = out.create_view(&wgpu::TextureViewDescriptor::default());
    let cmds = r.render(&gpu.device, &gpu.queue, f, &target, size, view, [1.0; 4]);
    gpu.queue.submit([cmds]);
    read_texture(gpu, &out, size.0, size.1).unwrap()
}

fn at(px: &[u8], size: (u32, u32), x: f32, y: f32) -> [u8; 4] {
    let i = ((y as u32 * size.0 + x as u32) * 4) as usize;
    px[i..i + 4].try_into().unwrap()
}

/// Whether `a` and `b` are one colour, within a rounding.
fn close(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 2)
}

/// The box round all that isn't white: x0, y0, x1, y1.
fn box_of(px: &[u8], size: (u32, u32)) -> [u32; 4] {
    let mut b = [u32::MAX, u32::MAX, 0, 0];
    for y in 0..size.1 {
        for x in 0..size.0 {
            let i = ((y * size.0 + x) * 4) as usize;
            if px[i..i + 3].iter().any(|v| *v < 200) {
                b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
            }
        }
    }
    b
}

/// How many pixels of `a` and `b` are more than 64 levels apart in any channel.
fn apart(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(a, b)| (0..4).any(|c| a[c].abs_diff(b[c]) > 64))
        .count()
}

/// A phone's whole screen (the bars lie over the canvas): the tester's picture is of one this size.
const PHONE: (u32, u32) = (1080, 2264);

/// The zoom at which the part that showed on it (471 × 382 pixels of the screen, about its middle)
/// is as many of the canvas's pixels as the screen has.
const ZOOM: f32 = 0.27126;

/// The view at `zoom` with canvas point `(x, y)` in the middle of `size`.
fn looking_at(size: (u32, u32), zoom: f32, (x, y): (f32, f32)) -> [f32; 6] {
    [zoom, 0.0, 0.0, zoom, size.0 as f32 / 2.0 - zoom * x, size.1 as f32 / 2.0 - zoom * y]
}

const SHADES: [[u8; 4]; 5] =
    [[200, 30, 30, 255], [20, 20, 20, 255], [210, 120, 30, 255], [40, 90, 190, 255], [150, 30, 140, 255]];

/// Where the twenty-seven figures stand: nine across, three down.
fn places() -> impl Iterator<Item = (usize, f32, f32)> {
    (0..27).map(|i| (i, 582.0 * (i % 9) as f32, 1186.0 * (i / 9) as f32))
}

/// Twenty-seven characters, each 592 × 944, laid out right of a 1920 × 1080 page and looked at
/// zoomed out to 27 % on a phone, the page out of sight: every one in sight shows whole, the
/// screen as it is with the same characters on a page large enough to hold them all. (They showed
/// cut to 304..775 across and 941..1323 down the canvas, the rectangle the tester's picture shows:
/// as many of the canvas's pixels as the screen has, round its middle.)
#[test]
fn characters_laid_out_far_from_the_page_show_whole_zoomed_out_on_a_phone() {
    let Some(gpu) = gpu() else { return };
    let figures: Vec<Raster> = SHADES.iter().map(|px| figure(592, 944, *px)).collect();
    let laid = |x0: f32, y0: f32| -> Vec<Layered<FrameLayer<'_>>> {
        places().map(|(i, x, y)| layer(i as u64 + 1, &figures[i % 5], by(x0 + x, y0 + y))).collect()
    };
    // (their middle)
    let (mx, my) = (2624.0, 1658.0);
    let off = frame((1920, 1080), laid(3000.0, 200.0), 1);
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let got = shown(&gpu, &mut r, &off, looking_at(PHONE, ZOOM, (3000.0 + mx, 200.0 + my)), PHONE);
    let bytes = r.texture_bytes().composite;
    let on_page = frame((5300, 3400), laid(0.0, 0.0), 1);
    let mut whole = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let want = shown(&gpu, &mut whole, &on_page, looking_at(PHONE, ZOOM, (mx, my)), PHONE);
    let (has, wants, wrong) = (box_of(&got, PHONE), box_of(&want, PHONE), apart(&got, &want));
    let ink = want.as_chunks::<4>().0.iter().filter(|p| p[..3].iter().any(|v| *v < 200)).count();
    println!(
        "what shows lies in {has:?}, on a page holding it all in {wants:?}; {wrong} pixels of {ink} painted ones \
         differ; the composite took {} MB",
        bytes >> 20
    );
    assert!(has.iter().zip(wants).all(|(a, b)| a.abs_diff(b) <= 1), "{has:?} for {wants:?}");
    assert!(wrong * 100 <= ink, "{wrong} pixels of {ink}");
    // the composite at most twice the screen's pixels each way, with its smaller copies
    let screen = u64::from(PHONE.0 + 64) * u64::from(PHONE.1 + 64) * 4;
    assert!(bytes <= 4 * screen * 4 / 3 * 5 / 4, "{} MB", bytes >> 20);
}

/// A layer farther than a page's size from the page, both in sight, zoomed out and at the canvas's
/// size: it shows, as the page does. (It didn't: the composite reached at most a page's size past
/// each edge.)
#[test]
fn a_layer_farther_than_a_page_from_the_page_shows_beside_it() {
    let Some(gpu) = gpu() else { return };
    let size = (1000, 1000);
    let (red, blue) = (figure(200, 200, SHADES[0]), figure(100, 100, SHADES[3]));
    let layers =
        || vec![layer(1, &red, by(950.0, 100.0)), layer(2, &blue, UNMOVED), layer(3, &blue, by(-520.0, -450.0))];
    for zoom in [0.4, 0.6] {
        let f = frame((300, 200), layers(), 1);
        let view = looking_at(size, zoom, (350.0, 0.0));
        let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        let px = shown(&gpu, &mut r, &f, view, size);
        let on = |x: f32, y: f32| at(&px, size, view[0] * x + view[4], view[3] * y + view[5]);
        println!("at {zoom}: {:?} {:?} {:?}", on(1050.0, 200.0), on(50.0, 50.0), on(-470.0, -400.0));
        assert!(close(on(50.0, 50.0), SHADES[3]), "the layer on the page at {zoom}");
        assert!(close(on(1050.0, 200.0), SHADES[0]), "the layer right of it at {zoom}");
        assert!(close(on(-470.0, -400.0), SHADES[3]), "the layer left of and over it at {zoom}");
        assert!(close(on(600.0, 100.0), [255; 4]), "nothing between them at {zoom}");
    }
}

/// Where the composite has no room past the page within its budget (a phone short of memory, a
/// group of layers with a mode), what reaches past the page shows all the same, the composite
/// made smaller and within the budget.
#[test]
fn layers_past_the_page_show_where_the_budget_has_no_room_round_it() {
    let Some(gpu) = gpu() else { return };
    let size = (1000, 1000);
    let (red, blue) = (figure(400, 300, SHADES[0]), figure(300, 300, SHADES[3]));
    let group = Layered::Group {
        items: vec![layer(1, &red, by(-500.0, 100.0)), layer(2, &blue, by(1100.0, 300.0))],
        opacity: 1.0,
        blend: BlendMode::Multiply,
        tint: None,
    };
    let f = frame((1000, 600), vec![group], 1);
    let view = looking_at(size, 0.5, (500.0, 300.0));
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let mb = 1 << 20;
    r.set_budgets(Budgets { layers: 256 * mb, unshown: 64 * mb, nested: 64 * mb, composite: 24 * mb });
    let px = shown(&gpu, &mut r, &f, view, size);
    let on = |x: f32, y: f32| at(&px, size, view[0] * x + view[4], view[3] * y + view[5]);
    let bytes = r.texture_bytes().composite;
    println!("{:?} {:?}; the composite's textures {} MB", on(-400.0, 250.0), on(1300.0, 450.0), bytes >> 20);
    assert!(close(on(-400.0, 250.0), SHADES[0]), "left of the page");
    assert!(close(on(1300.0, 450.0), SHADES[3]), "right of it");
    assert!(bytes <= 24 * mb * 5 / 4, "{} MB", bytes >> 20);
}

/// The view moved a little over layers far from the page keeps the composite; one of them dragged
/// there draws as a renderer making the composite anew draws it, laying only it and what is over
/// it.
#[test]
fn the_composite_far_from_the_page_is_kept_through_small_pans_and_drags() {
    let Some(gpu) = gpu() else { return };
    let figures: Vec<Raster> = SHADES.iter().map(|px| figure(592, 944, *px)).collect();
    let small = figure(200, 200, [0, 160, 60, 255]);
    let scene = |k: usize| {
        let mut layers: Vec<_> =
            places().map(|(i, x, y)| layer(i as u64 + 1, &figures[i % 5], by(3000.0 + x, 200.0 + y))).collect();
        layers.push(layer(40, &small, by(4000.0 + 31.0 * k as f32, 900.0 + 17.0 * k as f32)));
        layers.push(layer(41, &small, by(5200.0, 1500.0)));
        frame((1920, 1080), layers, k as u64 + 1)
    };
    let view = looking_at(PHONE, ZOOM, (5624.0, 1858.0));
    let mut kept = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let first = scene(0);
    shown(&gpu, &mut kept, &first, view, PHONE);
    assert_eq!(kept.turns(), 1);
    for k in 1..=6 {
        let pan = [view[0], 0.0, 0.0, view[3], view[4] + 4.0 * k as f32, view[5] - 3.0 * k as f32];
        shown(&gpu, &mut kept, &first, pan, PHONE);
        assert_eq!(kept.turns(), 0, "a pan of {} pixels makes the composite again", 4 * k);
    }
    shown(&gpu, &mut kept, &first, view, PHONE);
    for k in 1..12 {
        let f = scene(k);
        let px = shown(&gpu, &mut kept, &f, view, PHONE);
        let laid = kept.laid_pixels();
        let mut anew = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        let whole = shown(&gpu, &mut anew, &f, view, PHONE);
        assert!(px == whole, "step {k}: it shows other than a composite made anew");
        if k >= 3 {
            assert!(laid * 10 < anew.laid_pixels(), "step {k}: {laid} pixels laid of {}", anew.laid_pixels());
        }
    }
}
