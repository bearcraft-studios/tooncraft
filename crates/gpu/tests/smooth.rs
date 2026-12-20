//! The export's smoothing on the GPU (skipped where there is none) against the same frames smoothed
//! on the processor: each read back pixel by pixel, within a level, and in less time.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use tooncraft_engine::blending::Blend;
use tooncraft_engine::brush::BlendMode;
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::export::render::{self, Antialiasing, Resampling};
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::project::{DrawingLayer, Id, Project};
use tooncraft_engine::raster::{Raster, TILE};
use tooncraft_engine::symbol::SymbolPictures;
use tooncraft_engine::transform::Transform;
use tooncraft_engine::vector::{VectorArt, VectorShape};
use tooncraft_gpu::{Gpu, Smoother, wgpu};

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

/// A picture `w` × `h` of soft round blobs in a few colours, some half clear, and a gradient band:
/// what placing between pixels and laying over makes many different sums of.
fn painted(w: u32, h: u32, seed: u32) -> Raster {
    let mut r = Raster::new(w, h);
    let mut s = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    let mut next = move || {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        s >> 8
    };
    let blobs: Vec<(f32, f32, f32, [f32; 4])> = (0..6)
        .map(|_| {
            let (x, y) = ((next() % w) as f32, (next() % h) as f32);
            let radius = (next() % (w.min(h) / 3).max(4) + 6) as f32;
            let a = 0.35 + (next() % 65) as f32 / 100.0;
            let c = [(next() % 256) as f32 / 255.0, (next() % 256) as f32 / 255.0, (next() % 256) as f32 / 255.0, a];
            (x, y, radius, c)
        })
        .collect();
    let (cols, rows) = r.grid();
    for ty in 0..rows {
        for tx in 0..cols {
            let mut px = vec![0u8; (TILE * TILE * 4) as usize];
            let mut any = false;
            for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (x, y) = (tx * TILE + i as u32 % TILE, ty * TILE + i as u32 / TILE);
                if x >= w || y >= h {
                    continue;
                }
                let mut c = [0.0f32; 4];
                if (y as f32 - h as f32 / 2.0).abs() < 6.0 {
                    let v = x as f32 / w as f32;
                    c = [v * 0.8, 0.2 * v, (1.0 - v) * 0.8, 0.8];
                }
                for &(bx, by, radius, col) in &blobs {
                    let d = ((x as f32 - bx).powi(2) + (y as f32 - by).powi(2)).sqrt();
                    let k = ((radius - d) / 3.0).clamp(0.0, 1.0) * col[3];
                    if k > 0.0 {
                        for ch in 0..3 {
                            c[ch] = col[ch] * k + c[ch] * (1.0 - k);
                        }
                        c[3] = k + c[3] * (1.0 - k);
                    }
                }
                if c[3] > 0.0 {
                    any = true;
                    for ch in 0..4 {
                        p[ch] = (c[ch] * 255.0).round() as u8;
                    }
                }
            }
            if any {
                r.tile_mut(tx, ty).unwrap().px.copy_from_slice(&px);
            }
        }
    }
    r.drop_clear_tiles();
    r
}

fn layer(p: &mut Project, pixels: Raster, transform: Transform) -> DrawingLayer {
    let mut l = p.new_drawing_layer("L");
    l.pixels = pixels;
    l.transform = transform;
    l
}

/// Turned `rotation`, scaled `scale` about `pivot`, which lands on `at`.
fn moved(pivot: (f32, f32), at: (f32, f32), rotation: f32, scale: (f32, f32)) -> Transform {
    Transform {
        position: Vec2::new(at.0, at.1),
        rotation,
        scale: Vec2::new(scale.0, scale.1),
        pivot: Some(Vec2::new(pivot.0, pivot.1)),
        auto_pivot: false,
    }
}

/// A symbol clip of `size` with one row whose only drawing (frames 1 to 2) holds `layers`.
fn symbol(p: &mut Project, name: &str, size: (u32, u32), layers: Vec<DrawingLayer>) -> Id {
    let mut row = p.new_animation_layer(name);
    let mut d = p.new_drawing(1, 2);
    d.layers = layers;
    d.settle_groups();
    row.drawings = vec![d];
    p.new_symbol(name, size, 24, vec![row])
}

/// A scene `w` × `h` as exports smooth it: a picture turned and scaled, one moved by parts of a
/// pixel alone, one unmoved in Screen, a vector layer moved, a group at 70 % in Multiply whose
/// second layer is clipped to its first (moved by parts of a pixel) over an inverted mask, and a
/// symbol (its frame drawn on the processor, as an export draws it) turned and scaled.
fn scene(w: u32, h: u32) -> Project {
    let mut p = Project::new("smooth", w, h, 24);
    let (sw, sh) = (w * 2 / 3, h * 2 / 3);
    let inner_a = layer(&mut p, painted(sw, sh, 11), moved((50.0, 40.0), (70.0, 52.5), 0.3, (1.2, 0.9)));
    let inner = symbol(&mut p, "Inner", (sw, sh), vec![inner_a]);
    let mut use_inner = p.new_symbol_layer("Inner", inner, Vec2::new(sw as f32 / 2.0, sh as f32 / 2.0));
    use_inner.transform =
        moved((sw as f32 / 2.0, sh as f32 / 2.0), (w as f32 * 0.6, h as f32 * 0.45), 0.41, (0.9, 1.05));
    let turned = layer(
        &mut p,
        painted(w, h, 1),
        moved((w as f32 / 2.0, h as f32 / 2.0), (w as f32 * 0.52, h as f32 * 0.47), 0.37, (1.3, 0.9)),
    );
    let nudged = layer(&mut p, painted(w, h, 2), moved((0.0, 0.0), (3.4, -2.7), 0.0, (1.0, 1.0)));
    let mut screen = layer(&mut p, painted(w, h, 3), Transform::default());
    screen.blend = Blend::Mode(BlendMode::Screen);
    let mut vector = p.new_vector_layer("V");
    let tri = vec![vec![
        Vec2::new(w as f32 * 0.1, h as f32 * 0.15),
        Vec2::new(w as f32 * 0.5, h as f32 * 0.3),
        Vec2::new(w as f32 * 0.2, h as f32 * 0.85),
    ]];
    vector.vector = Some(VectorArt { shapes: vec![VectorShape::filled(&tri, Rgba::new(0.2, 0.6, 0.1, 0.8))].into() });
    vector.redraw();
    vector.transform = moved((0.0, 0.0), (12.3, -4.6), 0.08, (1.0, 1.0));
    let mut group = p.new_layer_group("G");
    group.opacity = 0.7;
    group.blend = Blend::Mode(BlendMode::Multiply);
    let mut base = layer(&mut p, painted(w, h, 4), Transform::default());
    base.depth = 1;
    let mut clipped = layer(&mut p, painted(w, h, 5), moved((0.0, 0.0), (3.6, -2.4), 0.0, (1.0, 1.0)));
    clipped.depth = 1;
    clipped.masking.clipped = true;
    let mut cutter = layer(&mut p, painted(w, h, 6), Transform::default());
    cutter.masking.hidden = true;
    cutter.masking.inverted = true;
    let mut cut = layer(&mut p, painted(w, h, 7), moved((0.0, 0.0), (10.0, 5.0), 0.0, (1.0, 1.0)));
    cut.masking.clipped = true;
    let mut d = p.new_drawing(1, 1);
    d.layers = vec![use_inner, vector, screen, group, clipped, base, nudged, turned, cut, cutter];
    d.settle_groups();
    p.scenes[0].layers[0].drawings = vec![d];
    p
}

/// The scene's frame 1 as an export shows it (its symbols' frames drawn on the processor).
fn shown(p: &Project) -> Project {
    let mut p = p.clone();
    let mut pictures = SymbolPictures::of(&p.file);
    p.show_symbols(0, None, 1, &mut pictures);
    p
}

/// The largest difference of any channel between `a` and `b`, and how many channels differ.
fn differences(a: &[u8], b: &[u8]) -> (u8, usize) {
    a.iter().zip(b).fold((0, 0), |(most, n), (x, y)| (most.max(x.abs_diff(*y)), n + usize::from(x != y)))
}

/// `p`'s frame 1 smoothed with `aa` on the processor and on the GPU (twice: the second with the
/// pictures' textures kept), with the times each took (the GPU's the second, its passes laid out
/// with it).
fn both(gpu: &Gpu, p: &Project, aa: Antialiasing) -> (Vec<u8>, Vec<u8>, Duration, Duration) {
    let clip = &p.scenes[0];
    let (w, h) = (p.width, p.height);
    let started = Instant::now();
    let cpu = render::frame_smoothed(clip, &p.file, 1, (w, h), w, h, Resampling::Standard, 2048, aa);
    let on_cpu = started.elapsed();
    let mut smoother = Smoother::new(&gpu.device);
    let mut once = || {
        let layout = render::smoothing_layout(clip, &p.file, 1, (w, h), w, h, Resampling::Standard, 2048, aa)
            .expect("laid out for the GPU");
        assert_eq!(layout.len(), aa.passes);
        smoother.smoothed(&gpu.device, &gpu.queue, layout.len(), (w, h), |k| layout.pass(k), || false).unwrap()
    };
    let first = once();
    let started = Instant::now();
    let again = once();
    let on_gpu = started.elapsed();
    assert_eq!(first, again, "the same each time");
    (cpu, again, on_cpu, on_gpu)
}

/// Smoothing's 17 passes (High) of a scene with every kind of part, paper shown: on the GPU each
/// pixel is within a level of the processor's average, all but one in two hundred the same (an
/// NVIDIA GPU 0.04 %), in under half the processor's time (an RTX 5060 36 ms, the processor 1.3 s).
#[test]
fn a_smoothed_frame_on_the_gpu_is_within_a_level_of_the_processors() {
    let Some(gpu) = gpu() else { return };
    let p = shown(&scene(320, 220));
    let (cpu, on_gpu, t_cpu, t_gpu) = both(&gpu, &p, Antialiasing { passes: 17, always: false });
    let (most, count) = differences(&cpu, &on_gpu);
    println!(
        "17 passes: {most} at most, {count} of {} channels differ ({:.3} %); processor {t_cpu:?}, GPU {t_gpu:?}",
        cpu.len(),
        count as f64 * 100.0 / cpu.len() as f64
    );
    assert!(cpu.iter().any(|v| *v > 0 && *v < 255), "something is drawn");
    assert!(most <= 1, "{most} at most");
    assert!(count * 200 < cpu.len(), "{count} differ");
    // (a GPU drawn by the processor itself, as on test machines without one, may not be quicker)
    if gpu.adapter.get_info().device_type != wgpu::DeviceType::Cpu {
        assert!(t_gpu * 2 < t_cpu, "GPU {t_gpu:?}, processor {t_cpu:?}");
    }
}

/// Through a camera turned over the page (the page's paper laid where the camera sees it, the
/// rest clear), smoothed always (33 passes, Best), and with the paper hidden: within a level.
#[test]
fn a_smoothed_frame_through_a_camera_or_without_paper_is_within_a_level() {
    let Some(gpu) = gpu() else { return };
    let mut p = scene(320, 220);
    let mut cam = p.new_camera_row((240, 160));
    cam.transform = moved((120.0, 80.0), (170.25, 104.5), 0.12, (1.1, 1.1));
    p.scenes[0].background = Rgba::from_rgb_hex(0x3366CC);
    p.scenes[0].layers.insert(0, cam);
    let p = shown(&p);
    let (cw, ch) = (240, 160);
    let clip = &p.scenes[0];
    let aa = Antialiasing { passes: 33, always: true };
    let cpu = render::frame_smoothed(clip, &p.file, 1, (p.width, p.height), cw, ch, Resampling::Standard, 2048, aa);
    let layout =
        render::smoothing_layout(clip, &p.file, 1, (p.width, p.height), cw, ch, Resampling::Standard, 2048, aa)
            .expect("laid out for the GPU at the camera's size");
    assert_eq!(layout.size(), (cw, ch));
    let on_gpu = Smoother::new(&gpu.device)
        .smoothed(&gpu.device, &gpu.queue, layout.len(), (cw, ch), |k| layout.pass(k), || false)
        .unwrap();
    let (most, count) = differences(&cpu, &on_gpu);
    println!("camera, 33 passes: {most} at most, {count} of {} channels differ", cpu.len());
    assert!(most <= 1 && count * 200 < cpu.len(), "{most} at most, {count} differ");

    let mut p = scene(320, 220);
    p.scenes[0].background_visible = false;
    let p = shown(&p);
    let (cpu, on_gpu, _, _) = both(&gpu, &p, Antialiasing { passes: 9, always: false });
    let (most, count) = differences(&cpu, &on_gpu);
    println!("no paper, 9 passes: {most} at most, {count} of {} channels differ", cpu.len());
    assert!(cpu.chunks(4).any(|px| px[3] == 0), "clear where nothing is");
    assert!(most <= 1 && count * 200 < cpu.len(), "{most} at most, {count} differ");
}

/// What the GPU doesn't smooth is left to the processor: nothing moved (unless always smoothed),
/// one pass, another size than the canvas's, the nearest pixels.
#[test]
fn frames_the_gpu_does_not_smooth_are_told() {
    let mut p = Project::new("still", 64, 48, 24);
    let still = layer(&mut p, painted(64, 48, 9), Transform::default());
    let mut d = p.new_drawing(1, 1);
    d.layers = vec![still];
    p.scenes[0].layers[0].drawings = vec![d];
    let clip = &p.scenes[0];
    let lay = |w, h, resampling, aa| render::smoothing_layout(clip, &p.file, 1, (64, 48), w, h, resampling, 2048, aa);
    let high = Antialiasing { passes: 17, always: false };
    assert!(lay(64, 48, Resampling::Standard, high).is_none(), "nothing moved");
    assert_eq!(lay(64, 48, Resampling::Standard, Antialiasing { passes: 17, always: true }).map(|v| v.len()), Some(17));
    assert!(lay(64, 48, Resampling::Standard, Antialiasing::NONE).is_none(), "one pass");
    assert!(lay(128, 96, Resampling::Standard, Antialiasing { passes: 17, always: true }).is_none(), "scaled");
    assert!(lay(64, 48, Resampling::Nearest, Antialiasing { passes: 17, always: true }).is_none(), "nearest");
}

/// Timing at an export's usual size (run with `--ignored --nocapture`, in release): a 1920 × 1080
/// frame of the scene, High, smoothed on the processor and on the GPU.
#[test]
#[ignore = "timing"]
fn smoothing_speed() {
    let Some(gpu) = gpu() else { return };
    let p = shown(&scene(1920, 1080));
    let aa = Antialiasing { passes: 17, always: false };
    let (cpu, on_gpu, t_cpu, t_gpu) = both(&gpu, &p, aa);
    let (most, count) = differences(&cpu, &on_gpu);
    let clip = &p.scenes[0];
    let started = Instant::now();
    let layout =
        render::smoothing_layout(clip, &p.file, 1, (1920, 1080), 1920, 1080, Resampling::Standard, 2048, aa).unwrap();
    let passes: Vec<_> = (0..layout.len()).map(|k| layout.pass(k)).collect();
    let laid = started.elapsed();
    drop(passes);
    println!(
        "1920x1080, 17 passes: processor {t_cpu:?}, GPU {t_gpu:?} (laying out {laid:?}); {:.1}x; {most} at most, {count} differ",
        t_cpu.as_secs_f64() / t_gpu.as_secs_f64()
    );
    assert!(most <= 1);
}
