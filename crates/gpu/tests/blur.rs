//! The effects' blur on a real device (skipped where there is no GPU): the processor's pixels
//! within a level, at the radii the effects use, and how long each takes.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;
use std::time::Instant;

use tooncraft_engine::colour::Rgba;
use tooncraft_engine::effects::EffectKind;
use tooncraft_engine::effects::render::{
    Img, LEAST_SENT, SIGMA_PER_RADIUS, apply, blur_weights, effect_blur, gaussian_blur, set_blurrer,
};
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::raster::Raster;
use tooncraft_gpu::Gpu;
use tooncraft_gpu::blur::Blur;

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

/// A picture `w` × `h`: discs of colour and thin lines over clear, premultiplied, smooth edges.
fn picture(w: usize, h: usize) -> Img {
    let mut img = Img::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32, y as f32);
            let disc = |cx: f32, cy: f32, r: f32| (r - ((fx - cx).hypot(fy - cy))).clamp(0.0, 1.0);
            let a = disc(w as f32 * 0.3, h as f32 * 0.4, h as f32 * 0.2).max(disc(
                w as f32 * 0.7,
                h as f32 * 0.6,
                h as f32 * 0.15,
            ));
            let line = if (x + 2 * y) % 41 == 0 { 0.8 } else { 0.0 };
            let alpha = a.max(line);
            img.px[y * w + x] = [alpha * (fx / w as f32), alpha * 0.5, alpha * (fy / h as f32), alpha];
        }
    }
    img
}

/// The most two pictures differ by, in levels of 255 (each channel rounded as stored), and how
/// many channels differ at all.
fn levels_apart(a: &Img, b: &Img) -> (u32, usize) {
    let level = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as i32;
    let mut most = 0;
    let mut differ = 0;
    for (p, q) in a.px.iter().zip(&b.px) {
        for c in 0..4 {
            let d = (level(p[c]) - level(q[c])).unsigned_abs();
            most = most.max(d);
            differ += usize::from(d > 0);
        }
    }
    (most, differ)
}

/// The processor's effect blur (the Gaussian of σ = 0.27 r twice).
fn on_processor(img: &Img, r: f32) -> Img {
    let mut out = img.clone();
    gaussian_blur(&mut out, SIGMA_PER_RADIUS * r);
    gaussian_blur(&mut out, SIGMA_PER_RADIUS * r);
    out
}

#[test]
fn the_gpu_blur_gives_the_processors_pixels_within_a_level() {
    let Some(gpu) = gpu() else { return };
    let Some(blur) = Blur::new(&gpu) else {
        eprintln!("skipped: no compute shaders");
        return;
    };
    for (w, h, r) in [(300, 200, 4.0), (640, 480, 16.0), (512, 512, 40.0), (400, 300, 100.0)] {
        let img = picture(w, h);
        let cpu = on_processor(&img, r);
        let mut out = img.clone();
        blur.run(&mut out.px, (w, h), &blur_weights(SIGMA_PER_RADIUS * r), 2).unwrap();
        let (most, differ) = levels_apart(&cpu, &out);
        println!("{w} × {h}, radius {r}: at most {most} level apart, {differ} of {} channels differ", w * h * 4);
        assert!(most <= 1, "{w} × {h}, radius {r}: {most} levels apart");
        assert!(differ * 1000 <= w * h * 4, "{w} × {h}, radius {r}: {differ} channels differ");
    }
    // a picture too large for the device's buffers is refused, never drawn wrong
    assert!(!blur.fits(1 << 20, 1 << 20));
    let mut tiny = Img::new(4, 4);
    assert!(blur.run(&mut tiny.px, (5, 4), &blur_weights(2.0), 2).is_err());
}

#[test]
fn the_effects_blur_goes_to_the_gpu_when_given_one() {
    let Some(gpu) = gpu() else { return };
    let Some(blur) = Blur::new(&gpu) else { return };
    let blur = Arc::new(blur);
    let sent = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let (b, n) = (Arc::clone(&blur), Arc::clone(&sent));
    set_blurrer(Some(Arc::new(move |img: &mut Img, weights: &[f32], times: u32| {
        n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        b.run(&mut img.px, (img.w, img.h), weights, times).is_ok()
    })));
    // large enough: on the GPU, the processor's pixels within a level
    let img = picture(600, 400);
    let mut out = img.clone();
    effect_blur(&mut out, 20.0);
    assert_eq!(sent.load(std::sync::atomic::Ordering::Relaxed), 1);
    assert!(levels_apart(&on_processor(&img, 20.0), &out).0 <= 1);
    // a small one stays on the processor
    let small = picture(100, 100);
    const { assert!(100 * 100 < LEAST_SENT) };
    let mut out = small.clone();
    effect_blur(&mut out, 20.0);
    assert_eq!(sent.load(std::sync::atomic::Ordering::Relaxed), 1);
    assert_eq!(out, on_processor(&small, 20.0));
    // a wide blur is worked out on a smaller picture: that one, large enough, goes to the GPU once
    // for each of its two Gaussians (the processor's pixels within a level, looked at below)
    let wide = picture(1100, 900);
    let before = sent.load(std::sync::atomic::Ordering::Relaxed);
    let mut wide_on_gpu = wide.clone();
    effect_blur(&mut wide_on_gpu, 32.0);
    assert_eq!(sent.load(std::sync::atomic::Ordering::Relaxed), before + 2);
    // a layer's effects whole (a blur, then a drop shadow over it), as the canvas shows them: the
    // picture within a level of the processor's
    // (a disc 380 across: large enough to go to the GPU)
    let mut layer = Raster::new(1000, 800);
    let disc: Vec<u8> = (0..600 * 400)
        .flat_map(|i| {
            let (x, y) = ((i % 600) as f32 - 300.0, (i / 600) as f32 - 200.0);
            let a = ((190.0 - x.hypot(y)).clamp(0.0, 1.0) * 255.0) as u8;
            [a / 2, a / 3, a, a]
        })
        .collect();
    layer.paste(200, 200, 600, 400, &disc);
    let effects = [
        EffectKind::GaussianBlur { radius: 16.0, clip_to_bounds: false },
        EffectKind::DropShadow {
            radius: 20.0,
            // (a black one's strength alone is blurred, on the processor: quicker than going there)
            colour: Rgba::new(0.1, 0.2, 0.4, 1.0),
            opacity: 0.6,
            offset: Vec2::new(12.0, 9.0),
            global: true,
        },
    ];
    let linear = [1.0, 0.0, 0.0, 1.0];
    let before = sent.load(std::sync::atomic::Ordering::Relaxed);
    let on_gpu = apply(&layer, &effects, 2048, linear).unwrap();
    assert_eq!(sent.load(std::sync::atomic::Ordering::Relaxed), before + 2);
    set_blurrer(None);
    let mut wide_on_cpu = wide.clone();
    effect_blur(&mut wide_on_cpu, 32.0);
    let (most, _) = levels_apart(&wide_on_cpu, &wide_on_gpu);
    println!("a wide blur (radius 32) over 1100 × 900: the GPU at most {most} level from the processor");
    assert!(most <= 1, "{most}");
    let on_cpu = apply(&layer, &effects, 2048, linear).unwrap();
    let reach = on_cpu.reach();
    let (a, b) = (on_cpu.read_rect_any(reach), on_gpu.read_rect_any(reach));
    let most = a.iter().zip(&b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
    let differ = a.iter().zip(&b).filter(|(x, y)| x != y).count();
    println!(
        "blur 16 and drop shadow 20 over a disc 380 across: at most {most} level apart, {differ} of {} channels differ",
        a.len()
    );
    assert!(most <= 1, "{most}");
}

/// How long the blur takes on the processor and on the GPU (sent, blurred and read back), at the
/// working sizes the effects use; measured by hand in release.
#[test]
#[ignore = "a measurement, run by hand in release"]
fn the_gpu_blur_timed_against_the_processor() {
    let Some(gpu) = gpu() else { return };
    let Some(blur) = Blur::new(&gpu) else { return };
    for (side, r) in [(1024, 16.0), (2048, 16.0), (2048, 40.0), (2048, 100.0)] {
        let img = picture(side, side);
        let t = Instant::now();
        let cpu = on_processor(&img, r);
        let cpu_ms = t.elapsed().as_secs_f64() * 1000.0;
        let mut out = img.clone();
        // the first run makes the pipeline's work ready; the second is timed
        blur.run(&mut out.px, (side, side), &blur_weights(SIGMA_PER_RADIUS * r), 2).unwrap();
        let mut out = img.clone();
        let t = Instant::now();
        blur.run(&mut out.px, (side, side), &blur_weights(SIGMA_PER_RADIUS * r), 2).unwrap();
        let gpu_ms = t.elapsed().as_secs_f64() * 1000.0;
        let (most, _) = levels_apart(&cpu, &out);
        println!(
            "{side}², radius {r}: processor {cpu_ms:.1} ms, GPU {gpu_ms:.1} ms (×{:.1}), {most} level apart",
            cpu_ms / gpu_ms
        );
        assert!(most <= 1);
    }
    // a drop shadow round a disc: its colours' blur on the GPU, or (black) its strength's alone on the
    // processor
    let blur = Arc::new(blur);
    set_blurrer(Some(Arc::new(move |img: &mut Img, weights: &[f32], times: u32| {
        blur.run(&mut img.px, (img.w, img.h), weights, times).is_ok()
    })));
    for side in [512u32, 1024, 2048] {
        let mut layer = Raster::new(side, side);
        let half = side as f32 / 2.0;
        let disc: Vec<u8> = (0..side * side)
            .flat_map(|i| {
                let (x, y) = ((i % side) as f32 - half, (i / side) as f32 - half);
                if x.hypot(y) < half * 0.9 { [90, 60, 30, 255] } else { [0; 4] }
            })
            .collect();
        layer.paste(0, 0, side, side, &disc);
        let shadow = |colour| {
            let kind = EffectKind::DropShadow {
                radius: 20.0,
                colour,
                opacity: 0.6,
                offset: Vec2::new(12.0, 9.0),
                global: true,
            };
            let one = |_| {
                let t = Instant::now();
                std::hint::black_box(apply(&layer, std::slice::from_ref(&kind), 4096, [1.0, 0.0, 0.0, 1.0]));
                t.elapsed().as_secs_f64() * 1000.0
            };
            (0..5).map(one).fold(f64::INFINITY, f64::min)
        };
        let (black, coloured) = (shadow(Rgba::BLACK), shadow(Rgba::new(0.2, 0.4, 0.6, 1.0)));
        println!("a shadow over {side}²: black {black:.1} ms on the processor, coloured {coloured:.1} ms on the GPU");
    }
    set_blurrer(None);
}
