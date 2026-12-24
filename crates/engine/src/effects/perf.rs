//! How long each effect takes over a whole layer, and a hash of what it makes: run by hand in
//! release (`cargo test -p tooncraft-engine --release --lib effects::perf -- --ignored
//! --nocapture`), the same table before and after a change showing its time and that its
//! pictures stayed the same.

use std::time::Instant;

use super::{EffectKind, StrokeAlign, mesh};
use crate::colour::Rgba;
use crate::geom::{IRect, Vec2};
use crate::raster::Raster;

/// A whole `side`² layer of discs in many colours on clear, their edges smooth (a quarter of a
/// disc's pixels part covered), about half of it covered.
pub(super) fn discs(side: u32) -> Raster {
    let mut r = Raster::new(side, side);
    let cell = 96.0f32;
    let mut px = vec![0u8; side as usize * side as usize * 4];
    for (k, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((k % side as usize) as f32 + 0.5, (k / side as usize) as f32 + 0.5);
        let (cx, cy) = ((x / cell).floor(), (y / cell).floor());
        let (mx, my) = ((cx + 0.5) * cell, (cy + 0.5) * cell);
        let d = ((x - mx).powi(2) + (y - my).powi(2)).sqrt();
        let a = (cell * 0.38 - d).clamp(0.0, 1.0) * if (cx + cy) as i32 % 3 == 0 { 0.6 } else { 1.0 };
        let seed = (cx as u32).wrapping_mul(73_856_093) ^ (cy as u32).wrapping_mul(19_349_663);
        let rgb = [seed & 255, (seed >> 8) & 255, (seed >> 16) & 255].map(|c| c as f32 / 255.0);
        let a8 = (a * 255.0).round();
        *p = [rgb[0] * a8, rgb[1] * a8, rgb[2] * a8, a8].map(|v| v.round() as u8);
    }
    r.paste(0, 0, side, side, &px);
    r
}

/// A whole `side`² layer of line art: dark rings 7 pixels wide in a grid and both diagonals, their
/// edges smooth, about a twentieth of it covered.
pub(super) fn lines(side: u32) -> Raster {
    let mut r = Raster::new(side, side);
    let s = side as f32;
    let cell = 512.0f32;
    let mut px = vec![0u8; side as usize * side as usize * 4];
    for (k, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((k % side as usize) as f32 + 0.5, (k / side as usize) as f32 + 0.5);
        let (mx, my) = (((x / cell).floor() + 0.5) * cell, ((y / cell).floor() + 0.5) * cell);
        let ring = (((x - mx).powi(2) + (y - my).powi(2)).sqrt() - 180.0).abs();
        let diagonals = ((x - y).abs().min((x + y - s).abs())) / std::f32::consts::SQRT_2;
        let a = (3.5 - ring.min(diagonals)).clamp(0.0, 1.0);
        let a8 = (a * 255.0).round();
        *p = [20.0 / 255.0 * a8, 20.0 / 255.0 * a8, 30.0 / 255.0 * a8, a8].map(|v| v.round() as u8);
    }
    r.paste(0, 0, side, side, &px);
    r
}

/// The effects timed, by name.
pub(super) fn cases() -> Vec<(&'static str, Vec<EffectKind>)> {
    let blur = |radius: f32, clip_to_bounds: bool| EffectKind::GaussianBlur { radius, clip_to_bounds };
    let stroke = |width: f32, align: StrokeAlign| EffectKind::Stroke {
        width,
        align,
        colour: Rgba::new(1.0, 0.0, 0.0, 1.0),
        anti_alias: true,
    };
    let mut warp = crate::distort::Warp::default();
    warp.offsets[5] = Vec2::new(0.1, 0.2);
    warp.offsets[10] = Vec2::new(-0.15, 0.05);
    let mut keystone = crate::distort::Perspective::default();
    keystone.offsets[1] = Vec2::new(0.0, 0.25);
    keystone.offsets[3] = Vec2::new(0.0, -0.25);
    vec![
        ("blur r 10", vec![blur(10.0, false)]),
        ("blur r 20 (default)", vec![blur(20.0, false)]),
        ("blur r 40", vec![blur(40.0, false)]),
        ("blur r 40 clipped", vec![blur(40.0, true)]),
        ("blur r 100", vec![blur(100.0, false)]),
        ("drop shadow (default)", vec![EffectKind::new(super::DROP_SHADOW)]),
        (
            "drop shadow r 40",
            vec![EffectKind::DropShadow {
                radius: 40.0,
                colour: Rgba::BLACK,
                opacity: 0.6,
                offset: Vec2::new(20.0, 20.0),
                global: true,
            }],
        ),
        ("stroke 5 outside (default)", vec![stroke(5.0, StrokeAlign::Outside)]),
        ("stroke 5 inside", vec![stroke(5.0, StrokeAlign::Inside)]),
        ("stroke 5 center", vec![stroke(5.0, StrokeAlign::Center)]),
        ("stroke 20 outside", vec![stroke(20.0, StrokeAlign::Outside)]),
        ("stroke 60 outside", vec![stroke(60.0, StrokeAlign::Outside)]),
        ("pixelate (default)", vec![EffectKind::new(super::PIXELATE)]),
        ("pixelate 1 (the chain alone)", vec![EffectKind::Pixelate { cell_size: 1, pivot: Vec2::new(0.5, 0.5) }]),
        ("chroma key (default)", vec![EffectKind::new(super::CHROMA_KEY)]),
        (
            "adjustments (all four)",
            vec![EffectKind::Adjustments { hue: 0.1, saturation: 0.2, brightness: 0.1, contrast: 0.2 }],
        ),
        (
            "adjustments (no hue)",
            vec![EffectKind::Adjustments { hue: 0.0, saturation: 0.2, brightness: 0.1, contrast: 0.2 }],
        ),
        ("sharpness (default)", vec![EffectKind::new(super::SHARPNESS)]),
        ("halftone (default)", vec![EffectKind::Halftone { size: 10.0, rotation: 0.3, bleed: 0.7 }]),
        ("turbulent displace (default)", vec![EffectKind::new(super::TURBULENT_DISPLACE)]),
        (
            "turbulent displace 100%, complexity 5",
            vec![EffectKind::TurbulentDisplace(super::turbulence::Turbulence {
                intensity: 1.0,
                complexity: 5.0,
                ..Default::default()
            })],
        ),
        ("warp", vec![EffectKind::Warp(warp)]),
        ("mesh", vec![EffectKind::Mesh(mesh_over(0.0))]),
        ("perspective", vec![EffectKind::Perspective(keystone)]),
        (
            "blur 20 + stroke 5 + shadow",
            vec![blur(20.0, false), stroke(5.0, StrokeAlign::Outside), EffectKind::new(super::DROP_SHADOW)],
        ),
    ]
}

/// A mesh over the whole of a `side`² layer (its corners and middle, the middle moved), drawn at
/// the size the cases are timed at (`0.0`: the size is given later by [`mesh_for`]).
fn mesh_over(side: f32) -> mesh::Mesh {
    let s = side.max(1.0);
    let mut m = mesh::Mesh {
        points: vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(s, 0.0),
            Vec2::new(s, s),
            Vec2::new(0.0, s),
            Vec2::new(s / 2.0, s / 2.0),
        ],
        ..mesh::Mesh::default()
    };
    m.triangulate();
    m.shown = m.points.clone();
    if let Some(p) = m.shown.get_mut(4) {
        *p = Vec2::new(s * 0.6, s * 0.55);
    }
    m
}

/// The case's effects for a `side`² layer (a mesh's points are in the layer's pixels).
fn mesh_for(effects: &[EffectKind], side: u32) -> Vec<EffectKind> {
    effects
        .iter()
        .map(|k| match k {
            EffectKind::Mesh(_) => EffectKind::Mesh(mesh_over(side as f32)),
            k => k.clone(),
        })
        .collect()
}

/// A short hash of a picture's pixels.
pub(super) fn hash(r: &Raster) -> u64 {
    let bytes = r.read_rect(IRect::from_size(r.width(), r.height()));
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in bytes {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[test]
#[ignore = "a measurement, run by hand in release"]
fn every_effect_timed_over_whole_layers() {
    let filter = std::env::var("FX_CASES").unwrap_or_default();
    let reps: usize = std::env::var("FX_REPS").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let sizes: Vec<(u32, u32)> = std::env::var("FX_SIZES")
        .ok()
        .map(|v| {
            v.split(',')
                .filter_map(|s| {
                    let (side, cap) = s.split_once('@')?;
                    Some((side.parse().ok()?, cap.parse().ok()?))
                })
                .collect()
        })
        .unwrap_or_else(|| vec![(2048, 2048), (4096, 2048), (4096, 4096)]);
    println!("threads {}", std::thread::available_parallelism().map_or(1, |n| n.get()));
    let pictures = std::env::var("FX_PICTURES").unwrap_or_else(|_| "discs,lines".into());
    for (side, cap) in sizes {
        for picture in pictures.split(',') {
            let layer = if picture == "lines" { lines(side) } else { discs(side) };
            for (name, effects) in cases() {
                if !filter.is_empty() && !filter.split(',').any(|f| name.contains(f)) {
                    continue;
                }
                let effects = mesh_for(&effects, side);
                let mut best = f64::INFINITY;
                let mut made = 0;
                for _ in 0..reps.max(1) {
                    let start = Instant::now();
                    let out = super::render::apply(&layer, &effects, cap, [1.0, 0.0, 0.0, 1.0]);
                    best = best.min(start.elapsed().as_secs_f64() * 1000.0);
                    made = out.as_ref().map_or(0, hash);
                }
                println!("fx | {side}² @ {cap} | {picture} | {name} | {best:.1} ms | {made:016x}");
            }
        }
    }
}

#[test]
#[ignore = "a measurement, run by hand in release"]
fn the_chains_steps_timed() {
    let side: u32 = std::env::var("FX_SIDE").ok().and_then(|v| v.parse().ok()).unwrap_or(2048);
    let layer = if std::env::var("FX_PICTURES").is_ok_and(|p| p == "lines") { lines(side) } else { discs(side) };
    let time = |name: &str, f: &mut dyn FnMut()| {
        let mut best = f64::INFINITY;
        for _ in 0..3 {
            let start = Instant::now();
            f();
            best = best.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        println!("step | {side}² | {name} | {best:.1} ms");
    };
    let mut rect = IRect::EMPTY;
    time("painted bounds", &mut || rect = layer.painted_bounds());
    let mut bytes = Vec::new();
    time("read rect", &mut || bytes = layer.read_rect(rect));
    let (w, h) = (rect.width() as usize, rect.height() as usize);
    let mut img = super::render::Img::new(1, 1);
    time("from bytes", &mut || img = super::render::Img::from_bytes(w, h, &bytes));
    let mut padded = img.clone();
    time("padded by 40", &mut || padded = img.padded((40, 40, 40, 40)));
    time("a new picture of that size", &mut || {
        let fresh = super::render::Img::new(padded.w, padded.h);
        std::hint::black_box(&fresh);
    });
    let mut work = padded.clone();
    time("one gaussian (r 40: σ 10.8)", &mut || {
        work = padded.clone();
        super::render::gaussian_blur(&mut work, 10.8);
    });
    time("a copy of the picture", &mut || work = padded.clone());
    time("the effect's blur (r 40)", &mut || {
        work = padded.clone();
        super::render::effect_blur(&mut work, 40.0);
    });
    let mut placed = Raster::new(1, 1);
    time("placed back", &mut || {
        placed = super::render::place_img(work.clone(), Vec2::new(-40.0, -40.0), 1.0, side, side)
    });
    time("half size", &mut || {
        std::hint::black_box(img.resized(w / 2, h / 2));
    });
    let half = img.resized(w / 2, h / 2);
    time("placed back from half size", &mut || {
        placed = super::render::place_img(half.clone(), Vec2::ZERO, 0.5, side, side)
    });
}

#[test]
#[ignore = "a measurement, run by hand in release"]
fn the_blurs_passes_timed() {
    let side: u32 = std::env::var("FX_SIDE").ok().and_then(|v| v.parse().ok()).unwrap_or(2048);
    let layer = discs(side);
    let img = super::render::Img::from_raster(&layer, layer.bounds()).padded((40, 40, 40, 40));
    let mut scratch = Vec::new();
    for sigma in [2.7f32, 5.4, 10.8, 27.0] {
        let mut best = f64::INFINITY;
        for _ in 0..5 {
            let mut work = img.clone();
            let start = Instant::now();
            super::blur::gaussian_blur_in(&mut work, sigma, &mut scratch);
            best = best.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        let taps = super::blur::gaussian_weights(sigma).len();
        let per = best * 1.0e6 / (img.w * img.h * taps * 2) as f64;
        println!("pass | {}² | σ {sigma} ({taps} taps) | both passes {best:.1} ms | {per:.3} ns a pixel-tap", img.w);
    }
}

/// A pixel layer bent by two bones (the lower one turned a little), as the cache bends a layer a
/// rig reaches: timed over whole layers.
#[test]
#[ignore = "a measurement, run by hand in release"]
fn a_layer_bent_by_bones_timed() {
    use crate::bones::pose::Pose;
    use crate::bones::{Bone, Bones, NONE, ROTATION, channel};
    use crate::keyframes::{FLOAT, KeyValue, Keyframes};
    for side in [2048u32, 4096] {
        let s = side as f32;
        let layer = discs(side);
        let bone = |name: &str, y: f32| {
            let mut b = Bone::new(name, NONE, Vec2::new(s * 0.1, y));
            b.length = s * 0.8;
            b
        };
        let rig = Bones { bones: vec![bone("B1", s * 0.3), bone("B2", s * 0.7)], ..Bones::default() };
        let mut keys = Keyframes::default();
        if let Some(c) = keys.channel_mut(&channel(ROTATION, 1), FLOAT) {
            c.set(0, KeyValue::Float(0.2), &crate::easing::Easing::default());
        }
        let Some(bend) = crate::bones::bind::Bend::new(
            rig.clone(),
            Pose::at(&rig, &keys, 0),
            vec![true, true],
            crate::geom::Affine::IDENTITY,
        ) else {
            continue;
        };
        let start = Instant::now();
        let out = crate::bones::skin::bent(&layer, &bend.into());
        let took = start.elapsed().as_secs_f64() * 1000.0;
        println!(
            "fx | {side}² @ - | discs | bones (two, one turned) | {took:.1} ms | {:016x}",
            out.as_ref().map_or(0, hash)
        );
    }
}
