//! A clip's frame drawn small (a thumbnail, a marker's picture in Select From Markers): each picture
//! is looked up only where it has anything, and a pixel past all of them not at all; the same
//! pixels as looking every point up in every picture.

use std::time::Instant;

use super::write::render_frame_on;
use crate::blending::Blend;
use crate::brush::BlendMode;
use crate::geom::{Affine, Vec2};
use crate::project::{Clip, Project};

const CANVAS: (u32, u32) = (300, 200);

/// Frame 1 of `clip` without a camera, `w` × `h`, every point looked up in every picture, as it was
/// drawn.
fn plain(p: &Project, clip: &Clip, w: u32, h: u32) -> Vec<u8> {
    let mut fx = crate::effects::EffectCache::default();
    fx.update(clip, 1, crate::effects::render::cap(crate::effects::render::DEFAULT_QUALITY), &p.file);
    let stack = crate::layered::frame_stack(clip, 1, Some(&fx), true);
    let (sx, sy) = (CANVAS.0 as f32 / w as f32, CANVAS.1 as f32 / h as f32);
    let m = Affine { a: sx, b: 0.0, c: 0.0, d: sy, e: 0.0, f: 0.0 };
    let n = sx.max(sy).ceil().clamp(1.0, 4.0) as u32;
    let paper = clip.background_visible.then(|| clip.paper_colour_at(1).clamped());
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0.0f32; 4];
            for j in 0..n {
                for k in 0..n {
                    let at = m.apply(Vec2::new(
                        x as f32 + (k as f32 + 0.5) / n as f32,
                        y as f32 + (j as f32 + 0.5) / n as f32,
                    ));
                    let under = paper.map_or([0.0; 4], |p| [p.r, p.g, p.b, 1.0]);
                    for (a, c) in sum.iter_mut().zip(crate::layered::colour_at(&stack, under, at.x, at.y)) {
                        *a += c;
                    }
                }
            }
            let count = (n * n) as f32;
            let a = sum[3] / count;
            let mut px =
                sum.map(|v| ((if a > 0.0 { v / count / a } else { 0.0 }) * 255.0).round().clamp(0.0, 255.0) as u8);
            px[3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            out.extend(px);
        }
    }
    out
}

#[test]
fn a_small_frame_looked_up_where_its_pictures_are_is_as_looked_up_everywhere() {
    let mut seed = 3u32;
    let mut next = move |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % n
    };
    for k in 0..60u32 {
        let mut p = Project::new("t", CANVAS.0, CANVAS.1, 24);
        let rows = (0..1 + next(4))
            .map(|i| {
                let mut row = p.new_animation_layer(&format!("Row {i}"));
                let l = &mut row.drawings[0].layers[0];
                let (w, h) = (4 + next(80), 4 + next(60));
                let (x, y) = (next(CANVAS.0 - w), next(CANVAS.1 - h));
                let a = [255u8, 120, 255][next(3) as usize];
                l.pixels.paste(x as i32, y as i32, w, h, &[a / 2, a / 4, a, a].repeat((w * h) as usize));
                let t = &mut l.transform;
                (t.pivot, t.position) = (Some(Vec2::new(150.0, 100.0)), Vec2::new(150.0, 100.0));
                match next(4) {
                    0 => t.rotation = next(600) as f32 / 100.0,
                    1 => t.scale = Vec2::new(0.3 + next(20) as f32 / 10.0, 0.8),
                    2 => t.position = Vec2::new(next(400) as f32 - 50.0, next(300) as f32 - 50.0),
                    _ => {}
                }
                l.opacity = [1.0, 0.5, 1.0][next(3) as usize];
                if k % 6 == 5 && i == 0 {
                    l.blend = Blend::Mode([BlendMode::Erase, BlendMode::Multiply, BlendMode::Screen][next(3) as usize]);
                }
                // the rows over the last kept to it, or to where it isn't, its own shown or not
                row.masking.clipped = k % 3 == 1;
                row.masking.inverted = k % 2 == 0;
                row.masking.hidden = k % 4 == 1;
                row
            })
            .collect::<Vec<_>>();
        let clip = &mut p.scenes[0];
        clip.layers = rows;
        if let Some(last) = clip.layers.last_mut() {
            last.masking.clipped = false;
        }
        clip.background_visible = k % 5 == 0;
        let clip = p.scenes[0].clone();
        for (w, h) in [(90, 60), (40, 70), (301, 20)] {
            let quick = render_frame_on(&clip, &p.file, CANVAS, 1, w, h);
            assert!(quick == plain(&p, &clip, w, h), "scene {k} at {w} × {h}");
        }
    }
}

/// A picture in a corner of a large canvas, as a mouth in its symbol: drawing the frame small takes a
/// part of what one filling the canvas takes (it took the same: every point of the canvas was looked
/// up in it).
#[test]
fn a_small_frame_takes_what_its_pictures_cover() {
    let frame = |w: u32, h: u32| {
        let mut p = Project::new("t", 1920, 1080, 24);
        let mut row = p.new_animation_layer("Mouth");
        let d = &mut row.drawings[0];
        let one = d.layers[0].clone();
        d.layers = (0..3)
            .map(|_| {
                let mut l = one.clone();
                l.pixels.paste(40, 500, w, h, &[30, 10, 15, 255].repeat((w * h) as usize));
                l
            })
            .collect();
        p.scenes[0].layers = vec![row];
        p.scenes[0].background_visible = false;
        let clip = p.scenes[0].clone();
        (0..5)
            .map(|_| {
                let t = Instant::now();
                std::hint::black_box(render_frame_on(&clip, &p.file, (1920, 1080), 1, 373, 210));
                t.elapsed().as_secs_f64() * 1000.0
            })
            .fold(f64::INFINITY, f64::min)
    };
    let (small, whole) = (frame(300, 180), frame(1800, 560));
    println!("a frame drawn 373 × 210: {small:.2} ms for a mouth in it, {whole:.2} ms for one half filled");
    assert!(small * 4.0 < whole, "{small:.2} ms against {whole:.2} ms");
}
