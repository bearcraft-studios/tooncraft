//! Vector layers past 100 %: drawn sharp at the view's scale; pixel layers and views at 100 % or
//! less as before.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tooncraft_engine::brush::BlendMode;
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::layered::Layered;
use tooncraft_engine::raster::{Raster, TILE};
use tooncraft_engine::vector::{VectorArt, VectorShape};
use tooncraft_gpu::{
    Frame, FrameLayer, Gpu, Renderer, SHARP_SEND_TILES, Sharp, UNMOVED, canvas_holds, draw_sharp, holds, holds_for,
    in_sight, plane_for, read_texture, wgpu,
};

fn gpu() -> Option<Gpu> {
    Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok()
}

fn quad(x0: f32, y0: f32, x1: f32, y1: f32, colour: u32) -> VectorShape {
    let pts = vec![Vec2 { x: x0, y: y0 }, Vec2 { x: x1, y: y0 }, Vec2 { x: x1, y: y1 }, Vec2 { x: x0, y: y1 }];
    VectorShape::filled(&[pts], Rgba::from_rgb_hex(colour))
}

fn inked(w: u32, h: u32) -> Raster {
    let mut r = Raster::new(w, h);
    for y in 10..40 {
        for x in 20..70 {
            let tile = r.tile_mut(x / TILE, y / TILE).unwrap();
            let at = (((y % TILE) * TILE + x % TILE) * 4) as usize;
            tile.px[at..at + 4].copy_from_slice(&[200, 0, 30, 255]);
        }
    }
    r
}

fn layer(id: u64, pixels: &Raster) -> Layered<FrameLayer<'_>> {
    Layered::One(FrameLayer {
        nested: None,
        id,
        pixels,
        opacity: 1.0,
        tint: None,
        transform: UNMOVED,
        nearest: false,
        blend: BlendMode::Normal,
    })
}

fn frame<'a>(canvas: (u32, u32), layers: Vec<Layered<FrameLayer<'a>>>) -> Frame<'a> {
    Frame { canvas, paper: Some([1.0, 1.0, 1.0]), paper_infinite: false, layers, selection: None, revision: 1 }
}

/// The sharp pictures of `arts` (id, shapes, own picture) for `view` in a target `target`.
fn sharp_of(arts: &[(u64, &VectorArt, &Raster)], view: [f32; 6], target: (u32, u32)) -> Arc<Sharp> {
    let (plane, holds) = (plane_for(view).unwrap(), holds_for(view, target).unwrap());
    let layers: HashMap<_, _> =
        arts.iter().map(|(id, art, own)| (*id, draw_sharp(art, UNMOVED, own.stamp(), plane, holds))).collect();
    Arc::new(Sharp::new(plane, holds, layers))
}

/// `frame` drawn at `view` into a target `size` pixels, read back.
fn shown(gpu: &Gpu, r: &mut Renderer, frame: &Frame<'_>, view: [f32; 6], size: (u32, u32)) -> Vec<u8> {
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
    let cmds = r.render(&gpu.device, &gpu.queue, frame, &target, size, view, [0.2, 0.2, 0.2, 1.0]);
    gpu.queue.submit([cmds]);
    read_texture(gpu, &out, size.0, size.1).unwrap()
}

/// How many pixels of row `y` within `xs` are part way between the paper and the ink.
fn ramp(px: &[u8], width: u32, y: u32, xs: std::ops::Range<u32>) -> usize {
    xs.filter(|x| {
        let v = px[((y * width + x) * 4) as usize];
        (8..=247).contains(&v)
    })
    .count()
}

const VIEW_400: [f32; 6] = [4.0, 0.0, 0.0, 4.0, -100.0, -100.0];

#[test]
fn a_vector_edge_at_400_percent_has_at_most_two_pixels_of_ramp() {
    let Some(gpu) = gpu() else { return };
    let size = (512, 512);
    // edges at x 60.3 and 180.3: on the screen at 141.2 and 621.2
    let art = VectorArt { shapes: vec![quad(60.3, 50.0, 180.3, 200.0, 0x000000)].into() };
    let own = art.render_reaching(256, 256);
    let f = frame((256, 256), vec![layer(7, &own)]);
    let mut plain = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let before = shown(&gpu, &mut plain, &f, VIEW_400, size);
    let mut sharp = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    sharp.set_sharp(Some(sharp_of(&[(7, &art, &own)], VIEW_400, size)));
    let after = shown(&gpu, &mut sharp, &f, VIEW_400, size);
    for y in [200, 300, 400] {
        let (b, a) = (ramp(&before, size.0, y, 120..170), ramp(&after, size.0, y, 120..170));
        eprintln!("row {y}: ramp {b} px at the canvas's pixels, {a} px sharp");
        assert!(b >= 4, "the canvas-size path shows its pixel ({b})");
        assert!(a <= 2, "sharp: {a} px of ramp");
        // the edge where it was: the first ink within a pixel
        let first = |px: &[u8]| (120..170).find(|x| px[((y * size.0 + x) * 4) as usize] < 128).unwrap();
        assert!(first(&before).abs_diff(first(&after)) <= 2);
    }
}

#[test]
fn pixel_layers_show_bit_exact_as_before() {
    let Some(gpu) = gpu() else { return };
    let size = (512, 512);
    let ink = inked(256, 256);
    let art = VectorArt { shapes: vec![quad(120.5, 20.0, 200.0, 120.0, 0x204080)].into() };
    let own = art.render_reaching(256, 256);
    let view = [4.0, 0.0, 0.0, 4.0, -40.0, 0.0];
    let s = sharp_of(&[(7, &art, &own)], view, size);
    // a pixel layer alone, a renderer holding sharp pictures or not
    let alone = frame((256, 256), vec![layer(5, &ink)]);
    let mut plain = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let mut held = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    held.set_sharp(Some(s.clone()));
    assert!(shown(&gpu, &mut plain, &alone, view, size) == shown(&gpu, &mut held, &alone, view, size));
    // beside a sharp vector layer: everything left of the vector layer as before
    let both = frame((256, 256), vec![layer(5, &ink), layer(7, &own)]);
    let (b, a) = (shown(&gpu, &mut plain, &both, view, size), shown(&gpu, &mut held, &both, view, size));
    assert!(b != a, "the vector layer drawn sharp");
    let left = (4.0 * 120.0 - 40.0) as u32;
    for y in 0..size.1 {
        let row = |px: &[u8]| px[(y * size.0 * 4) as usize..((y * size.0 + left) * 4) as usize].to_vec();
        assert!(row(&b) == row(&a), "row {y} changed");
    }
}

#[test]
fn at_100_percent_or_less_nothing_changes() {
    let Some(gpu) = gpu() else { return };
    let size = (512, 512);
    let ink = inked(256, 256);
    let art = VectorArt { shapes: vec![quad(60.3, 50.0, 180.3, 200.0, 0x000000)].into() };
    let own = art.render_reaching(256, 256);
    let f = frame((256, 256), vec![layer(5, &ink), layer(7, &own)]);
    let s = sharp_of(&[(7, &art, &own)], VIEW_400, size);
    for view in [[1.0, 0.0, 0.0, 1.0, 30.0, 20.0], [0.5, 0.0, 0.0, 0.5, 10.5, 3.25]] {
        let mut plain = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        let mut held = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        held.set_sharp(Some(s.clone()));
        let (b, a) = (shown(&gpu, &mut plain, &f, view, size), shown(&gpu, &mut held, &f, view, size));
        assert!(b == a, "view {view:?}");
        assert!(plain.read_canvas(&gpu).unwrap() == held.read_canvas(&gpu).unwrap());
    }
}

#[test]
fn twenty_vector_layers_at_400_percent_keep_frames_quick() {
    let Some(gpu) = gpu() else { return };
    let (canvas, size) = ((1920, 1080), (2560, 1600));
    let view = [4.0, 0.0, 0.0, 4.0, -2560.0, -1400.0];
    let arts: Vec<VectorArt> = (0..20)
        .map(|i| {
            let (x, y) = (560.0 + 13.7 * i as f32, 300.0 + 9.3 * i as f32);
            VectorArt { shapes: vec![quad(x, y, x + 300.5, y + 200.25, 0x101010 * (i % 15 + 1))].into() }
        })
        .collect();
    let owns: Vec<Raster> = arts.iter().map(|a| a.render_reaching(canvas.0, canvas.1)).collect();
    let started = Instant::now();
    let ids: Vec<(u64, &VectorArt, &Raster)> = (0..20).map(|i| (100 + i as u64, &arts[i], &owns[i])).collect();
    let s = sharp_of(&ids, view, size);
    let drawing = started.elapsed() / 20;
    let f = frame(canvas, ids.iter().map(|(id, _, own)| layer(*id, own)).collect());
    let out = target(&gpu, size);
    let out_view = out.create_view(&wgpu::TextureViewDescriptor::default());
    // a frame as the app has it (drawn, submitted, done on the GPU), then read back apart (a
    // tablet's GPU takes 12-17 ms to read back the 16 MB): its time and textures made, the pixels
    let time = |r: &mut Renderer, view: [f32; 6]| {
        let made = r.textures_made();
        let t = Instant::now();
        let cmds = r.render(&gpu.device, &gpu.queue, &f, &out_view, size, view, [0.2, 0.2, 0.2, 1.0]);
        gpu.queue.submit([cmds]);
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let took = t.elapsed();
        let t = Instant::now();
        let px = read_texture(&gpu, &out, size.0, size.1).unwrap();
        (took, r.textures_made() - made, px, t.elapsed())
    };
    // the canvas's pictures shown first (as the app shows them until the sharp ones come)
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let (p_first, ..) = time(&mut r, view);
    let (p_held, _, plain, read) = time(&mut r, view);
    // then the sharp ones: sent a frame's share at a time, the last ones showing meanwhile; at each
    // pan the next ones (from the second pan on in the textures those before the last left, as far
    // as they fit: the last ones show while the next are sent)
    let painted = |s: &Sharp| -> u64 {
        let bytes = |l: &tooncraft_gpu::SharpLayer| {
            let b = l.pixels.content_tile_bounds();
            u64::from(b.width()) * u64::from(b.height()) * 4
        };
        s.layers.values().map(bytes).sum::<u64>()
    };
    let canvas_bytes = r.texture_bytes().layers;
    let pan = |dx: f32, dy: f32| [4.0, 0.0, 0.0, 4.0, -2560.0 - dx, -1400.0 - dy];
    let mut rounds = Vec::new();
    for (round, view) in [view, pan(37.0, 21.0), pan(70.0, 45.0)].into_iter().enumerate() {
        let s = if round == 0 { s.clone() } else { sharp_of(&ids, view, size) };
        let before = if round == 0 { plain.clone() } else { time(&mut r, view).2 };
        r.set_sharp(Some(s.clone()));
        let (mut sending, mut made, mut tiles) = (Vec::new(), 0, Vec::new());
        while r.sharp_sending() {
            let (t, m, px, _) = time(&mut r, view);
            assert!(!r.sharp_sending() || px == before, "the last pictures show while the next are sent");
            sending.push((t, m));
            tiles.push(r.sharp_tiles_sent());
            made += m;
            assert!(sending.len() < 100);
        }
        // (sent over frames: the frame showing them sends none, their first composite alone)
        assert!(tiles.len() > 1 && tiles.last() == Some(&0), "tiles sent each frame: {tiles:?}");
        let (s_first, _, sharp, _) = time(&mut r, view);
        // (at a pan the last ones show the same pixels: only the canvas's differ)
        assert!(round > 0 || sharp != before);
        let (s_held, ..) = time(&mut r, view);
        let most = sending.iter().map(|s| s.0).max().unwrap_or_default();
        let each: Vec<String> = sending
            .iter()
            .map(|(t, m)| format!("{:.1}{}", t.as_secs_f64() * 1000.0, "*".repeat(*m as usize)))
            .collect();
        eprintln!(
            "round {round}: sent over {} frames (ms, * a texture made): {}; first sharp {s_first:?}, \
             held {s_held:?}; tiles {tiles:?}",
            sending.len(),
            each.join(" ")
        );
        if round == 0 {
            // (sharp pictures never change: their textures hold what is painted, no room round it)
            let bytes = r.texture_bytes().layers - canvas_bytes;
            eprintln!("the sharp pictures' textures {} MB, {} MB painted", bytes >> 20, painted(&s) >> 20);
            assert!(bytes <= painted(&s) * 3 / 2, "sharp textures {} MB", bytes >> 20);
        } else {
            // the textures written over show what a renderer making them anew shows
            let mut fresh = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
            fresh.set_sharp(Some(s.clone()));
            let mut anew = time(&mut fresh, view).2;
            while fresh.sharp_sending() {
                anew = time(&mut fresh, view).2;
            }
            assert!(anew == sharp, "a texture written over shows what it held");
        }
        rounds.push((made, most, s_first, s_held));
    }
    eprintln!(
        "20 vector layers at 400 %: a picture {drawing:?}; the canvas's first {p_first:?}, held {p_held:?}; reading \
         back {read:?} (not in the frames' times)"
    );
    assert!(drawing < Duration::from_millis(250), "a layer's picture {drawing:?}");
    let (made, ..) = rounds[2];
    assert!(made <= 5, "at the second pan {made} of 20 textures made anew, not taken from those let go of");
    for (_, most, s_first, s_held) in rounds {
        for t in [most, s_first, s_held] {
            assert!(t < Duration::from_millis(20), "a frame took {t:?}");
        }
    }
}

/// New pictures sent over several frames are shown by the frame after the one sending their last
/// tiles, which sends none: on a tablet's GPU the last tiles and the first composite of twenty
/// pictures at 2560 × 1600 together held a frame up (14-20 ms). Those sent in one frame are shown
/// by it.
#[test]
fn pictures_sent_over_frames_show_the_frame_after_their_last_tiles() {
    let Some(gpu) = gpu() else { return };
    let (canvas, size) = ((512, 512), (1024, 1024));
    let view = [4.0, 0.0, 0.0, 4.0, -512.0, -512.0];
    // twelve squares over most of the part in sight (canvas 128..384), their edges in it
    let arts: Vec<VectorArt> = (0..12)
        .map(|i| {
            let x = 150.3 + 7.0 * i as f32;
            VectorArt { shapes: vec![quad(x, 140.0, 380.0, 370.0, 0x0a0a0a * (i % 15 + 1))].into() }
        })
        .collect();
    let owns: Vec<Raster> = arts.iter().map(|a| a.render_reaching(canvas.0, canvas.1)).collect();
    let ids: Vec<(u64, &VectorArt, &Raster)> = (0..12).map(|i| (40 + i as u64, &arts[i], &owns[i])).collect();
    let f = frame(canvas, ids.iter().map(|(id, _, own)| layer(*id, own)).collect());
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let before = shown(&gpu, &mut r, &f, view, size);
    r.set_sharp(Some(sharp_of(&ids, view, size)));
    let (mut tiles, mut after) = (Vec::new(), before.clone());
    while r.sharp_sending() {
        after = shown(&gpu, &mut r, &f, view, size);
        tiles.push(r.sharp_tiles_sent());
        assert!(!r.sharp_sending() || after == before, "the last pictures show while the next are sent");
        assert!(tiles.len() < 100);
    }
    eprintln!("tiles sent each frame: {tiles:?}");
    let n = tiles.len();
    assert!(n >= 4, "sent over {n} frames");
    assert!(tiles.iter().all(|t| *t <= SHARP_SEND_TILES));
    assert_eq!(tiles[n - 1], 0, "the frame showing them sends no tiles");
    assert!(tiles[n - 2] > 0, "shown by the frame after the last tiles");
    assert!(after != before, "shown sharp");
    // as one sent in a frame shows them
    let mut fresh = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    shown(&gpu, &mut fresh, &f, view, size);
    fresh.set_sharp(Some(sharp_of(&ids, view, size)));
    let mut anew = shown(&gpu, &mut fresh, &f, view, size);
    while fresh.sharp_sending() {
        anew = shown(&gpu, &mut fresh, &f, view, size);
    }
    assert!(anew == after);
    // one picture, sent in a frame: shown by that frame
    let mut one = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let small = VectorArt { shapes: vec![quad(200.3, 200.0, 230.3, 240.0, 0x000000)].into() };
    let own = small.render_reaching(canvas.0, canvas.1);
    let f = frame(canvas, vec![layer(7, &own)]);
    let plain = shown(&gpu, &mut one, &f, view, size);
    one.set_sharp(Some(sharp_of(&[(7, &small, &own)], view, size)));
    let sharp = shown(&gpu, &mut one, &f, view, size);
    assert!(one.sharp_tiles_sent() > 0 && !one.sharp_sending() && sharp != plain, "shown by the frame sending it");
}

/// A target `size` pixels to draw into and read back.
fn target(gpu: &Gpu, size: (u32, u32)) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test target"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// Bars 2 pixels wide every 5 across a 256² square: scaled down four times they are finer than
/// the canvas's pixels, which only a picture drawn through the scaling shows evenly.
fn bars() -> VectorArt {
    VectorArt { shapes: (0..52).map(|i| quad(5.0 * i as f32, 0.0, 5.0 * i as f32 + 2.0, 256.0, 0x000000)).collect() }
}

/// A quarter of the size, its corner at (64, 64).
const QUARTER: [f32; 6] = [0.25, 0.0, 0.0, 0.25, 64.0, 64.0];

fn placed(id: u64, pixels: &Raster, transform: [f32; 6]) -> Layered<FrameLayer<'_>> {
    match layer(id, pixels) {
        Layered::One(l) => Layered::One(FrameLayer { transform, ..l }),
        other => other,
    }
}

/// The pictures drawn in the canvas's own plane for `arts` (id, shapes, own picture, placing).
fn in_canvas(canvas: (u32, u32), arts: &[(u64, &VectorArt, &Raster, [f32; 6])]) -> Arc<Sharp> {
    let holds = canvas_holds(canvas);
    let layers: HashMap<_, _> =
        arts.iter().map(|(id, art, own, t)| (*id, draw_sharp(art, *t, own.stamp(), UNMOVED, holds))).collect();
    Arc::new(Sharp::new(UNMOVED, holds, layers))
}

/// The most and the mean levels the red of `px` (a target `width` wide) lies from `want` (the
/// bars' coverage over white) on rows and columns `within` of the target, which shows the
/// canvas's pixel (x, y) at (x / k, y / k) for `k` of 1 or 2 (the mean of k × k of them).
fn off_coverage(px: &[u8], width: u32, want: &Raster, within: std::ops::Range<u32>, k: u32) -> (u32, f64) {
    let (mut most, mut sum, mut n) = (0u32, 0u64, 0u64);
    for y in within.clone() {
        for x in within.clone() {
            let mut cover = 0u32;
            for (dx, dy) in (0..k).flat_map(|dy| (0..k).map(move |dx| (dx, dy))) {
                cover += 255 - u32::from(want.pixel(x * k + dx, y * k + dy)[3]);
            }
            let w = cover / (k * k);
            let got = u32::from(px[((y * width + x) * 4) as usize]);
            most = most.max(got.abs_diff(w));
            sum += u64::from(got.abs_diff(w));
            n += 1;
        }
    }
    (most, sum as f64 / n.max(1) as f64)
}

#[test]
fn a_vector_layer_scaled_down_shows_at_100_percent_and_less_as_its_shapes_drawn_scaled() {
    let Some(gpu) = gpu() else { return };
    let (canvas, size) = ((256, 256), (256, 256));
    let art = bars();
    let own = art.render_reaching(canvas.0, canvas.1);
    let [a, b, c, d, e, f] = QUARTER;
    let want = art.mapped(tooncraft_engine::geom::Affine { a, b, c, d, e, f }).render(canvas.0, canvas.1);
    let f = frame(canvas, vec![placed(7, &own, QUARTER)]);
    let s = in_canvas(canvas, &[(7, &art, &own, QUARTER)]);
    // at 100 %: the screen's pixels the canvas's; at 50 %: each the mean of four
    for (view, within, k) in [([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], 66..126, 1), ([0.5, 0.0, 0.0, 0.5, 0.0, 0.0], 33..63, 2)]
    {
        let mut plain = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        let mut held = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        held.set_sharp(Some(s.clone()));
        let before = shown(&gpu, &mut plain, &f, view, size);
        // (the pictures sent over the first frames)
        shown(&gpu, &mut held, &f, view, size);
        while held.sharp_sending() {
            shown(&gpu, &mut held, &f, view, size);
        }
        let after = shown(&gpu, &mut held, &f, view, size);
        let (b, a) =
            (off_coverage(&before, size.0, &want, within.clone(), k), off_coverage(&after, size.0, &want, within, k));
        eprintln!(
            "bars a quarter of their size at {} %: {b:?} levels off at most and on average before, {a:?} drawn scaled",
            100 / k
        );
        assert!(b.1 >= 20.0, "the squeezed picture shows its jags ({b:?})");
        assert!(a.0 <= 12 && a.1 <= 2.0, "drawn scaled: {a:?} levels off");
    }
}

#[test]
fn pictures_in_the_canvas_plane_change_nothing_else_and_nothing_past_100_percent() {
    let Some(gpu) = gpu() else { return };
    let (canvas, size) = ((256, 256), (256, 256));
    let (art, ink) = (bars(), inked(256, 256));
    let own = art.render_reaching(canvas.0, canvas.1);
    let f = frame(canvas, vec![layer(5, &ink), placed(7, &own, QUARTER)]);
    let s = in_canvas(canvas, &[(7, &art, &own, QUARTER)]);
    let at_100 = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut plain = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let mut held = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    held.set_sharp(Some(s.clone()));
    shown(&gpu, &mut held, &f, at_100, size);
    let (b, a) = (shown(&gpu, &mut plain, &f, at_100, size), shown(&gpu, &mut held, &f, at_100, size));
    assert!(b != a, "the scaled vector layer drawn through its scaling");
    // above the vector layer (rows to 64): the pixel layer and the paper as before, to the bit
    let rows = |px: &[u8]| px[..(64 * size.0 * 4) as usize].to_vec();
    assert!(rows(&b) == rows(&a));
    // past 100 % those pictures aren't shown (the view's own are drawn there)
    let at_200 = [2.0, 0.0, 0.0, 2.0, -64.0, -64.0];
    assert!(shown(&gpu, &mut plain, &f, at_200, size) == shown(&gpu, &mut held, &f, at_200, size));
}

/// How many neighbouring pixels of rows `ys` within `xs` are alike and part way between the paper
/// and the ink: an edge shown as the canvas's pixels scaled up (blocky) shows such pairs.
fn alike_pairs(px: &[u8], width: u32, ys: &[u32], xs: std::ops::Range<u32>) -> usize {
    ys.iter()
        .map(|y| {
            let at = |x: u32| px[((y * width + x) * 4) as usize];
            xs.clone().filter(|&x| (8..=247).contains(&at(x)) && at(x) == at(x + 1)).count()
        })
        .sum()
}

/// A tester saw vector layers turn blocky for a moment on a quick zoom out: the pictures drawn for
/// 400 % don't hold what 200 % shows, and until the view's own came the frame was composited at
/// the canvas's pixels. The vector layer shows its own picture blended at the view's scale
/// meanwhile, its edges where they were; the pixel layer beside it as before, to the bit.
#[test]
fn a_zoom_out_past_what_the_pictures_hold_shows_vector_layers_blended_not_as_pixels() {
    let Some(gpu) = gpu() else { return };
    let size = (512, 512);
    let ink = inked(256, 256);
    // edges at x 60.5 and 180.5: at 200 % the canvas's pixels 60 and 180, half covered, on the
    // screen at 120-121 and 360-361
    let art = VectorArt { shapes: vec![quad(60.5, 60.0, 180.5, 200.0, 0x000000)].into() };
    let own = art.render_reaching(256, 256);
    let f = frame((256, 256), vec![layer(5, &ink), layer(7, &own)]);
    let s = sharp_of(&[(7, &art, &own)], VIEW_400, size);
    let at_200 = [2.0, 0.0, 0.0, 2.0, 0.0, 0.0];
    assert!(!holds(s.holds, in_sight(at_200, size).unwrap()), "the pictures for 400 % don't hold 200 %");
    let mut plain = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let mut held = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    held.set_sharp(Some(s));
    // (shown at 400 % first, as the app has them before the zoom)
    shown(&gpu, &mut held, &f, VIEW_400, size);
    let (before, after) = (shown(&gpu, &mut plain, &f, at_200, size), shown(&gpu, &mut held, &f, at_200, size));
    let rows: Vec<u32> = (150..370).step_by(10).collect();
    let pairs = |px: &[u8]| alike_pairs(px, size.0, &rows, 110..132) + alike_pairs(px, size.0, &rows, 350..372);
    let (b, a) = (pairs(&before), pairs(&after));
    eprintln!(
        "zoomed out to 200 % before its pictures come: {b} pairs of edge pixels alike at the canvas's pixels, {a}          blended ({} rows, two edges)",
        rows.len()
    );
    assert!(b >= 2 * rows.len(), "the canvas's pixels show in pairs ({b})");
    assert!(a == 0, "blended: {a} pairs alike");
    for &y in &rows {
        let first = |px: &[u8]| (110..132).find(|x| px[((y * size.0 + x) * 4) as usize] < 128).unwrap();
        assert!(first(&before).abs_diff(first(&after)) <= 1, "row {y}: the edge where it was");
    }
    // above the vector layer (to canvas row 56): the pixel layer and the paper as before, to the bit
    let top = |px: &[u8]| px[..(112 * size.0 * 4) as usize].to_vec();
    assert!(top(&before) == top(&after));
}
