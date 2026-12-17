//! GPU memory on a real device (skipped where there is no GPU): layer textures cover their painted
//! tiles, and frames showing more than the budget are laid in turns within it, looking the same.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use tooncraft_engine::brush::BlendMode;
use tooncraft_engine::geom::IRect;
use tooncraft_engine::layered::Layered;
use tooncraft_engine::raster::{MOST_REACH_PIXELS, MOST_REACH_SIDE, Raster, TILE, TILE_BYTES, Tile, next_version};
use tooncraft_gpu::{
    Budgets, COMPOSITE_BUDGET, Frame, FrameLayer, Gpu, LAYER_BUDGET, Renderer, TextureBytes, UNMOVED, budgets_for, wgpu,
};

mod opengl_thread;

fn gpu() -> Option<Gpu> {
    match Gpu::headless() {
        Ok(g) => {
            g.device.on_uncaptured_error(Arc::new(|e| panic!("GPU error: {e}")));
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

/// A tile of one premultiplied colour.
fn tile_of(px: [u8; 4]) -> Arc<Tile> {
    Arc::new(Tile { px: px.repeat(TILE_BYTES / 4).into_boxed_slice(), version: next_version() })
}

/// A whole `side`² picture of one see-through colour (every tile the same one: little memory on
/// the processor, a whole texture's worth on the GPU).
fn whole(side: u32, k: u32) -> Raster {
    let mut r = Raster::new(side, side);
    let t = tile_of([(k * 37 % 200) as u8, (k * 11 % 60) as u8, (k * 5 % 90) as u8, 100 + (k % 50) as u8]);
    let (cols, rows) = r.grid();
    for ty in 0..rows {
        for tx in 0..cols {
            r.set_tile(tx, ty, Some(Arc::clone(&t)));
        }
    }
    r
}

fn frame<'a>(side: u32, layers: &'a [Raster], revision: u64) -> Frame<'a> {
    Frame {
        canvas: (side, side),
        paper: Some([1.0, 1.0, 1.0]),
        paper_infinite: false,
        layers: layers
            .iter()
            .enumerate()
            .map(|(i, pixels)| {
                Layered::One(FrameLayer {
                    nested: None,
                    id: i as u64 + 1,
                    pixels,
                    opacity: 0.9,
                    tint: None,
                    transform: UNMOVED,
                    nearest: false,
                    blend: BlendMode::Normal,
                })
            })
            .collect(),
        selection: None,
        revision,
    }
}

/// What a renderer did with a frame: the composite read back, the layer textures' most bytes at
/// once, its textures' bytes after, the turns it was laid in, the writes it sent and how long it
/// took (the GPU waited for).
struct Drawn {
    canvas: Vec<u8>,
    peak: u64,
    bytes: TextureBytes,
    turns: usize,
    writes: usize,
    took: Duration,
}

fn draw(gpu: &Gpu, r: &mut Renderer, side: u32, layers: &[Raster], revision: u64) -> Drawn {
    let out = target(gpu, 256, 256);
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let _ = r.take_peak_layer_bytes();
    let started = Instant::now();
    let fit = 256.0 / side as f32;
    let cmds = r.render(
        &gpu.device,
        &gpu.queue,
        &frame(side, layers, revision),
        &view,
        (256, 256),
        [fit, 0.0, 0.0, fit, 0.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    );
    gpu.queue.submit([cmds]);
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let took = started.elapsed();
    Drawn {
        canvas: r.read_canvas(gpu).unwrap(),
        peak: r.take_peak_layer_bytes(),
        bytes: r.texture_bytes(),
        turns: r.turns(),
        writes: r.writes(),
        took,
    }
}

/// The GPU's own count of the memory it has handed out, where the backend keeps one.
fn allocated(gpu: &Gpu) -> Option<u64> {
    gpu.device.generate_allocator_report().map(|r| r.total_allocated_bytes)
}

const MB: u64 = 1 << 20;

/// 30 whole layers of `side`² shown, drawn by a renderer with no budget and by one with `budget`;
/// then a tile of layer 21 changed twice (a stroke going on).
fn thirty_layers(side: u32, budget: u64) {
    let Some(gpu) = gpu() else { return };
    let mut layers: Vec<Raster> = (0..30).map(|k| whole(side, k)).collect();
    let layer_bytes = u64::from(side) * u64::from(side) * 4;
    let before_any = allocated(&gpu);
    // before: every layer's texture kept, whatever they take
    let mut unbounded = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    unbounded.set_layer_budget(u64::MAX);
    let all = draw(&gpu, &mut unbounded, side, &layers, 1);
    let all_allocated = allocated(&gpu);
    drop(unbounded);
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    // now: within the budget
    let mut bounded = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    bounded.set_layer_budget(budget);
    let within = draw(&gpu, &mut bounded, side, &layers, 1);
    let within_allocated = allocated(&gpu);
    println!(
        "30 whole {side}² layers: layer textures {} MB at most ({} MB kept), composite {} MB, {} turn(s) in {} ms \
         without a budget; {} MB at most ({} MB kept), composite {} MB, {} turns in {} ms within {} MB; the GPU's \
         count: {:?} MB before, {:?} MB without, {:?} MB within",
        all.peak / MB,
        all.bytes.layers / MB,
        all.bytes.composite / MB,
        all.turns,
        all.took.as_millis(),
        within.peak / MB,
        within.bytes.layers / MB,
        within.bytes.composite / MB,
        within.turns,
        within.took.as_millis(),
        budget / MB,
        before_any.map(|b| b / MB),
        all_allocated.map(|b| b / MB),
        within_allocated.map(|b| b / MB),
    );
    assert_eq!(all.peak, 30 * layer_bytes);
    assert_eq!(all.turns, 1);
    assert!(within.peak <= budget, "{} MB", within.peak / MB);
    assert!(within.bytes.layers <= budget);
    assert!(within.turns > 1);
    assert!(within.canvas == all.canvas, "the composites differ");
    // a stroke on layer 21: its first change keeps what is under it as one picture
    let mut unbounded = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    unbounded.set_layer_budget(u64::MAX);
    draw(&gpu, &mut unbounded, side, &layers, 1);
    for (step, shade) in [(2, 10u8), (3, 20)] {
        layers[20].set_tile(1, 1, Some(tile_of([shade, 0, 0, 255])));
        let all = draw(&gpu, &mut unbounded, side, &layers, step);
        let within = draw(&gpu, &mut bounded, side, &layers, step);
        println!(
            "a tile of layer 21 changed ({}): {} write(s) in {} ms without a budget; {} writes in {} turns, {} ms, \
             {} MB of layer textures kept within it",
            if step == 2 { "first" } else { "again" },
            all.writes,
            all.took.as_millis(),
            within.writes,
            within.turns,
            within.took.as_millis(),
            within.bytes.layers / MB
        );
        assert!(within.canvas == all.canvas, "the composites differ after change {step}");
        assert_eq!(all.writes, 1);
        assert!(within.peak <= budget);
        if step == 3 {
            // only layer 21 and those over it drawn again; those over it that weren't kept (half
            // the budget) sent again whole
            let kept = budget / 2 / layer_bytes;
            let resent = 10u64.saturating_sub(kept);
            let rows = u64::from(side.div_ceil(TILE));
            assert_eq!(within.writes as u64, 1 + resent * rows);
        }
    }
}

/// Vulkan off (OpenGL ES alone, as on a device without Vulkan, where the canvas falls back to it):
/// a device is made and draws the canvas as the usual way's does, within a level. Skipped where
/// there is no OpenGL: wgpu is built with it for Android and the Windows and Linux desktop app.
/// Its work is done on the lasting thread of [`opengl_thread`].
#[test]
fn with_vulkan_off_opengl_es_draws_the_canvas_the_same() {
    opengl_thread::on_lasting_thread(|| {
        let Some(gpu) = gpu() else { return };
        let gl = match Gpu::headless_on(wgpu::Backends::GL) {
            Ok(g) => g,
            Err(e) => {
                eprintln!("skipped: no OpenGL ({e})");
                return;
            }
        };
        gl.device.on_uncaptured_error(Arc::new(|e| panic!("GPU error on OpenGL ES: {e}")));
        assert_eq!(gl.adapter.get_info().backend, wgpu::Backend::Gl);
        let layers: Vec<Raster> = (0..3).map(|k| whole(256, k)).collect();
        let usual = draw(&gpu, &mut Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm), 256, &layers, 1);
        let on_gl = draw(&gl, &mut Renderer::new(&gl.device, wgpu::TextureFormat::Rgba8Unorm), 256, &layers, 1);
        println!(
            "{:?} and {:?}: {} bytes each",
            gpu.adapter.get_info().backend,
            gl.adapter.get_info().backend,
            usual.canvas.len()
        );
        assert_eq!(usual.canvas.len(), on_gl.canvas.len());
        let most = usual.canvas.iter().zip(&on_gl.canvas).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
        assert!(most <= 1, "the composites differ by {most} levels");
        assert!(on_gl.canvas.iter().any(|&b| b != 255), "nothing drawn on OpenGL ES");
    });
}

/// OpenGL work is done on one thread that lasts (the same one each time, never the test's own, there
/// still after a panic in its work), and a panic in it is the test's.
#[test]
fn opengl_work_is_done_on_one_thread_that_lasts_and_its_panics_are_the_tests() {
    let here = std::thread::current().id();
    let first = opengl_thread::on_lasting_thread(|| std::thread::current().id());
    assert_ne!(first, here);
    assert_eq!(opengl_thread::on_lasting_thread(|| std::thread::current().id()), first);
    let panicked = std::panic::catch_unwind(|| opengl_thread::on_lasting_thread(|| panic!("in the work")));
    let message = panicked.err().and_then(|p| p.downcast_ref::<&str>().map(|s| (*s).to_owned()));
    assert_eq!(message.as_deref(), Some("in the work"));
    assert_eq!(opengl_thread::on_lasting_thread(|| std::thread::current().id()), first);
}

/// The 2765 MB tablet whose GPU device was lost at 343 MB free, its composite then 323 MB.
const TABLET: u64 = 2765 * MB;

/// A 1024² canvas a quarter its size in a 256² screen.
const QUARTER: [f32; 6] = [0.25, 0.0, 0.0, 0.25, 0.0, 0.0];

/// `layers` (`side`², the first laid in Multiply, each placed by `placed`) drawn into a `screen`
/// the canvas shows in as `view` maps it: the textures' bytes after.
fn draw_into(
    gpu: &Gpu,
    r: &mut Renderer,
    (side, layers, revision): (u32, &[Raster], u64),
    placed: [f32; 6],
    screen: (u32, u32),
    view: [f32; 6],
) -> TextureBytes {
    let out = target(gpu, screen.0, screen.1);
    let target_view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let mut f = frame(side, layers, revision);
    for item in &mut f.layers {
        if let Layered::One(l) = item {
            l.transform = placed;
        }
    }
    if let Some(Layered::One(l)) = f.layers.first_mut() {
        l.blend = BlendMode::Multiply;
    }
    let cmds = r.render(&gpu.device, &gpu.queue, &f, &target_view, screen, view, [0.0, 0.0, 0.0, 1.0]);
    gpu.queue.submit([cmds]);
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    r.texture_bytes()
}

/// A 2048² canvas zoomed out to an eighth in the middle of a 1280 × 800 screen, its layers scaled
/// up three times round its middle (the composite reaching a page past each edge): within 768 MB
/// (as before, on any device) it took about what the tablet's did; within the tablet's budgets now
/// a twelfth of its memory, and short of memory half that.
#[test]
fn a_zoomed_out_composite_keeps_within_a_small_device_s_budget() {
    let Some(gpu) = gpu() else { return };
    let side = 2048;
    let layers: Vec<Raster> = (0..2).map(|k| whole(side, k)).collect();
    let roomy = budgets_for(Some(TABLET), Some(1152 * MB));
    let short = budgets_for(Some(TABLET), Some(343 * MB));
    let before = Budgets { composite: COMPOSITE_BUDGET, ..roomy };
    let mut took = Vec::new();
    for (name, b) in [("before", before), ("now", roomy), ("short of memory", short)] {
        let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        r.set_budgets(b);
        let placed = [3.0, 0.0, 0.0, 3.0, -2048.0, -2048.0];
        let bytes =
            draw_into(&gpu, &mut r, (side, &layers, 1), placed, (1280, 800), [0.125, 0.0, 0.0, 0.125, 384.0, 272.0]);
        println!(
            "{name}: the composite {} MB within {} MB (the layers {} MB)",
            bytes.composite / MB,
            b.composite / MB,
            bytes.layers / MB
        );
        assert!(bytes.composite <= b.composite, "{name}: {} MB", bytes.composite / MB);
        took.push(bytes.composite);
        drop(r);
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    }
    assert!(took[0] > 2 * took[2] && took[0] > took[1] && took[1] >= took[2], "{took:?}");
    assert!(took[2] <= 128 * MB);
}

/// Short of memory, a renderer lets go of all but what its last frame drew (the pictures it no
/// longer shows, the copy under a blend mode), and draws the same after; within the budgets of a
/// device short of memory it keeps no picture it doesn't show to begin with.
#[test]
fn short_of_memory_a_renderer_keeps_only_what_its_frame_draws() {
    let Some(gpu) = gpu() else { return };
    let side = 1024;
    let layer = u64::from(side) * u64::from(side) * 4;
    let layers: Vec<Raster> = (0..6).map(|k| whole(side, k)).collect();
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    r.set_budgets(budgets_for(Some(TABLET), Some(1152 * MB)));
    let all = draw_into(&gpu, &mut r, (side, &layers, 1), UNMOVED, (256, 256), QUARTER);
    let first = r.read_canvas(&gpu).unwrap();
    // two shown: the four others kept (they fit what is kept unshown)
    let two = draw_into(&gpu, &mut r, (side, &layers[..2], 2), UNMOVED, (256, 256), QUARTER);
    assert_eq!((all.layers, two.layers), (6 * layer, 6 * layer));
    let freed = r.trim();
    let trimmed = r.texture_bytes();
    println!(
        "kept: {} MB of layers, {} MB of composite before; let go of {} MB: {} MB and {} MB after",
        two.layers / MB,
        two.composite / MB,
        freed / MB,
        trimmed.layers / MB,
        trimmed.composite / MB
    );
    assert_eq!(trimmed.layers, 2 * layer);
    // (the copy under the blend mode, the page's size, went too)
    assert!(trimmed.composite + layer <= two.composite, "{} MB", trimmed.composite / MB);
    assert_eq!(freed, two.total() - trimmed.total());
    // the same six again: sent anew, drawn as before
    draw_into(&gpu, &mut r, (side, &layers, 3), UNMOVED, (256, 256), QUARTER);
    assert!(r.read_canvas(&gpu).unwrap() == first, "the composite after the trim differs");
    // short of memory from the start: the four not shown let go of as the frame is drawn
    let mut short = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    short.set_budgets(budgets_for(Some(TABLET), Some(343 * MB)));
    draw_into(&gpu, &mut short, (side, &layers, 1), UNMOVED, (256, 256), QUARTER);
    let two = draw_into(&gpu, &mut short, (side, &layers[..2], 2), UNMOVED, (256, 256), QUARTER);
    assert_eq!(two.layers, 2 * layer);
}

/// 30 whole 1024² layers (120 MB of textures) against a 32 MB budget: the same proportion as 30
/// whole 4096² layers (1.9 GB) against the least budget, 512 MB.
#[test]
fn thirty_shown_layers_are_laid_within_the_budget_and_look_the_same() {
    thirty_layers(1024, 32 * MB);
}

/// The same at 4096² (1.9 GB of textures without a budget) against [`LAYER_BUDGET`], the
/// desktop's: run by hand, it takes 2 GB of GPU memory.
#[test]
#[ignore]
fn thirty_shown_4096_layers_are_laid_within_the_budget() {
    thirty_layers(4096, LAYER_BUDGET);
}

/// A picture painted in a corner takes a texture round what is painted, not its whole size; a
/// cleared one lets its texture go down to a tile.
/// Cleared and painted again (Clear, then a stroke) between two frames: the layer's texture shows
/// the new paint alone, as a renderer that never saw the old paint draws it.
#[test]
fn a_layer_cleared_and_painted_again_shows_only_the_new_paint() {
    let Some(gpu) = gpu() else { return };
    let side = 1024;
    let px = |d: &Drawn, x: u32, y: u32| {
        let i = ((y * side + x) * 4) as usize;
        <[u8; 4]>::try_from(&d.canvas[i..i + 4]).unwrap()
    };
    let white = [255, 255, 255, 255];
    let mut ink = Raster::new(side, side);
    let red = tile_of([200, 0, 0, 255]);
    for ty in 2..6 {
        for tx in 2..6 {
            ink.set_tile(tx, ty, Some(Arc::clone(&red)));
        }
    }
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let layers = [ink];
    let before = draw(&gpu, &mut r, side, &layers, 1);
    assert_ne!(px(&before, 2 * TILE + 3, 2 * TILE + 3), white);
    // Clear (a new picture of the same size), then a stroke over a row of the old paint and past it
    let [mut ink] = layers;
    ink.clear();
    let blue = tile_of([0, 0, 200, 255]);
    for tx in 4..9 {
        ink.set_tile(tx, 4, Some(Arc::clone(&blue)));
    }
    let layers = [ink];
    let after = draw(&gpu, &mut r, side, &layers, 2);
    let fresh = draw(&gpu, &mut Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm), side, &layers, 1);
    assert_eq!(px(&after, 2 * TILE + 3, 2 * TILE + 3), white, "the old paint back");
    assert_eq!(px(&after, 5 * TILE + 3, 5 * TILE + 3), white, "the old paint back");
    assert_ne!(px(&after, 4 * TILE + 3, 4 * TILE + 3), white);
    assert_ne!(px(&after, 8 * TILE + 3, 4 * TILE + 3), white);
    assert!(after.canvas == fresh.canvas, "as a renderer that never saw the old paint draws it");
}

#[test]
fn a_layer_texture_covers_its_painted_tiles() {
    let Some(gpu) = gpu() else { return };
    let side = 2048;
    let mut ink = Raster::new(side, side);
    let red = tile_of([200, 0, 0, 255]);
    for ty in 3..5 {
        for tx in 6..9 {
            ink.set_tile(tx, ty, Some(Arc::clone(&red)));
        }
    }
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let layers = [ink];
    let drawn = draw(&gpu, &mut r, side, &layers, 1);
    // 3 × 2 tiles painted from (6, 3): those alone (a picture shown as it is takes no room round it)
    assert_eq!(drawn.bytes.layers, u64::from(3 * TILE) * u64::from(2 * TILE) * 4);
    let px = |d: &Drawn, x: u32, y: u32| {
        let i = ((y * side + x) * 4) as usize;
        <[u8; 4]>::try_from(&d.canvas[i..i + 4]).unwrap()
    };
    // red where painted (laid at 0.9 over white), white around
    assert_eq!(px(&drawn, 6 * TILE + 3, 3 * TILE + 3), px(&drawn, 9 * TILE - 1, 5 * TILE - 1));
    assert_ne!(px(&drawn, 6 * TILE + 3, 3 * TILE + 3), [255, 255, 255, 255]);
    assert_eq!(px(&drawn, 6 * TILE - 1, 3 * TILE + 3), [255, 255, 255, 255]);
    assert_eq!(px(&drawn, 100, 1500), [255, 255, 255, 255]);
    // painted further off: a new texture round both, with room to be painted further (the margin:
    // 4, and a quarter of the 15 painted across)
    let [mut ink] = layers;
    ink.set_tile(20, 12, Some(Arc::clone(&red)));
    let layers = [ink];
    let drawn = draw(&gpu, &mut r, side, &layers, 2);
    assert_eq!(drawn.bytes.layers, u64::from(28 * TILE) * u64::from(20 * TILE) * 4);
    assert_ne!(px(&drawn, 20 * TILE + 1, 12 * TILE + 1), [255, 255, 255, 255]);
    assert_ne!(px(&drawn, 6 * TILE + 3, 3 * TILE + 3), [255, 255, 255, 255]);
    // cleared: one tile
    let layers = [Raster::new(side, side)];
    let drawn = draw(&gpu, &mut r, side, &layers, 3);
    assert_eq!(drawn.bytes.layers, u64::from(TILE * TILE) * 4);
    assert_eq!(px(&drawn, 20 * TILE + 1, 12 * TILE + 1), [255, 255, 255, 255]);
}

/// A picture painted all over as far as it may reach, on a layer scaled to a quarter about the
/// page's middle (the page's own pixels four times over each way: on the largest page more than
/// the caps let a picture reach), on 1920 × 1080 and on the largest page (4096²): its texture takes
/// no more than the caps (6144² pixels, 144 MiB, 8192 a side, within what the GPU takes) and it
/// shows where it reaches, the whole page on 1920 × 1080.
#[test]
fn a_picture_painted_as_far_as_it_may_reach_takes_one_texture_within_the_caps() {
    let Some(gpu) = gpu() else { return };
    let most_side = gpu.device.limits().max_texture_dimension_2d;
    let blue = [20u8, 60, 200, 255];
    for (w, h) in [(1920u32, 1080u32), (4096, 4096)] {
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        let at = |v: u32, c: f32| ((v as f32 - c) * 4.0 + c) as i32;
        let mut pixels = Raster::new(w, h);
        pixels.reach_toward(IRect::new(at(0, cx), at(0, cy), at(w, cx), at(h, cy)));
        let reach = pixels.reach();
        let t = TILE as i32;
        let tile = tile_of(blue);
        for ty in reach.y0.div_euclid(t)..(reach.y1 - 1).div_euclid(t) + 1 {
            for tx in reach.x0.div_euclid(t)..(reach.x1 - 1).div_euclid(t) + 1 {
                pixels.set_tile_at(tx, ty, Some(Arc::clone(&tile)));
            }
        }
        let frame = Frame {
            canvas: (w, h),
            paper: Some([1.0, 1.0, 1.0]),
            paper_infinite: false,
            layers: vec![Layered::One(FrameLayer {
                nested: None,
                id: 1,
                pixels: &pixels,
                opacity: 1.0,
                tint: None,
                transform: [0.25, 0.0, 0.0, 0.25, 0.75 * cx, 0.75 * cy],
                nearest: false,
                blend: BlendMode::Normal,
            })],
            selection: None,
            revision: 1,
        };
        let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        let out = target(&gpu, 256, 256);
        let view = out.create_view(&wgpu::TextureViewDescriptor::default());
        let fit = 256.0 / w.max(h) as f32;
        let _ = r.take_peak_layer_bytes();
        let started = Instant::now();
        let cmds = r.render(
            &gpu.device,
            &gpu.queue,
            &frame,
            &view,
            (256, 256),
            [fit, 0.0, 0.0, fit, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        );
        gpu.queue.submit([cmds]);
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let took = started.elapsed();
        let peak = r.take_peak_layer_bytes();
        let canvas = r.read_canvas(&gpu).unwrap();
        let px = |x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            <[u8; 4]>::try_from(&canvas[i..i + 4]).unwrap()
        };
        // where the picture's reach shows on the page
        let shown = |v: i32, c: f32| ((v as f32 - c) / 4.0 + c).clamp(0.0, 1.0e5) as u32;
        let (sx0, sy0) = (shown(reach.x0, cx), shown(reach.y0, cy));
        let (sx1, sy1) = (shown(reach.x1, cx).min(w), shown(reach.y1, cy).min(h));
        println!(
            "{w} x {h}, a layer scaled to a quarter painted as far as it reaches ({} x {} of its pixels): its \
             texture {} MiB at most, the GPU's textures {} MiB, drawn in {} ms; it shows on the page from \
             ({sx0}, {sy0}) to ({sx1}, {sy1}); the GPU takes {most_side} a side",
            reach.width(),
            reach.height(),
            peak >> 20,
            r.texture_bytes().total() >> 20,
            took.as_millis(),
        );
        assert!(reach.width() <= MOST_REACH_SIDE && reach.height() <= MOST_REACH_SIDE, "{reach:?}");
        assert!(reach.width() <= most_side && reach.height() <= most_side, "{reach:?}");
        assert!(peak <= MOST_REACH_PIXELS * 4, "{} MiB", peak >> 20);
        assert!(peak >= MOST_REACH_PIXELS * 4 / 2, "{} MiB: the picture's texture", peak >> 20);
        assert_eq!(px(w / 2, h / 2), blue);
        assert_eq!(px(sx0 + 2, sy0 + 2), blue);
        assert_eq!(px(sx1 - 3, sy1 - 3), blue);
        if (w, h) == (1920, 1080) {
            assert_eq!((sx0, sy0, sx1, sy1), (0, 0, w, h), "the whole page");
            assert_eq!(px(0, 0), blue);
            assert_eq!(px(w - 1, h - 1), blue);
        } else {
            assert!(sx0 > 0 && sx1 < w, "past the caps: not the whole page");
            assert_eq!(px(1, h / 2), [255, 255, 255, 255]);
        }
    }
}
