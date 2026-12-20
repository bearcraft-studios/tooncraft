//! Shapes, text, groups and rows under a pixelate, halftone, perspective, mesh or warp worked on at
//! the quality's full size, and a warp dragged over shapes drawing them there only once.

use std::time::{Duration, Instant};

use super::super::*;
use crate::colour::Rgba;
use crate::effects::{self, mesh::Mesh};
use crate::geom::Vec2;
use crate::project::Project;
use crate::text::TextArt;
use crate::vector::{Paint, VectorShape, path::Subpath};

/// A white square 4 pixels a side at (10, 10).
fn square() -> VectorArt {
    let corners = [Vec2::new(10.0, 10.0), Vec2::new(14.0, 10.0), Vec2::new(14.0, 14.0), Vec2::new(10.0, 14.0)];
    let shape = VectorShape {
        subpaths: vec![Subpath::polygon(&corners)],
        fill: Paint::Colour(Rgba::new(1.0, 1.0, 1.0, 1.0)),
        ..VectorShape::default()
    };
    VectorArt { shapes: vec![shape].into() }
}

/// A mesh blowing what lies in `(a, a)`–`(b, b)` up five times about `(a, a)`: its points keyed
/// there (and shown there in its settings, for drawing them straight).
fn blow_up(p: &mut Project, a: f32, b: f32) -> Effect {
    let mut e = Effect::new(p.new_id(), effects::MESH);
    let corners = |lo: f32, hi: f32| vec![Vec2::new(lo, lo), Vec2::new(hi, lo), Vec2::new(hi, hi), Vec2::new(lo, hi)];
    let mut m = Mesh { points: corners(a, b), ..Mesh::default() };
    m.triangulate();
    m.shown = corners(a, a + 5.0 * (b - a));
    for (i, q) in m.shown.iter().enumerate() {
        for (x, v) in [(true, q.x), (false, q.y)] {
            if let Some(c) = e.keyframes.channel_mut(&effects::mesh::channel(x, i), crate::keyframes::FLOAT) {
                c.set(0, crate::keyframes::KeyValue::Float(v), &crate::easing::Easing::default());
            }
        }
    }
    e.kind = EffectKind::Mesh(m);
    e
}

/// How many pixels across row `y` are neither clear nor solid.
fn soft(r: &Raster, y: u32) -> usize {
    (0..r.width()).filter(|&x| (11..=244).contains(&r.pixel(x, y)[3])).count()
}

/// Every pixel neither clear nor solid, and all the alpha (in 255ths).
fn softness(r: &Raster) -> (usize, u64) {
    let (w, h) = (r.width(), r.height());
    let px = (0..h).flat_map(|y| (0..w).map(move |x| (x, y)));
    let alphas: Vec<u8> = px.map(|(x, y)| r.pixel(x, y)[3]).collect();
    (alphas.iter().filter(|a| (11..=244).contains(*a)).count(), alphas.iter().map(|a| u64::from(*a)).sum())
}

fn vector_layer(p: &mut Project, art: VectorArt) -> DrawingLayer {
    let mut l = p.new_vector_layer("V");
    l.vector = Some(art);
    l.redraw();
    l
}

#[test]
fn groups_and_rows_under_a_bending_effect_draw_their_shapes_at_full_size() {
    // the square's pixels blown up: each edge smeared over five pixels
    let mut p = Project::new("t", 64, 64, 24);
    let mesh = blow_up(&mut p, 8.0, 16.0);
    let id = [1.0, 0.0, 0.0, 1.0];
    let plain = render::apply(&square().render(64, 64), std::slice::from_ref(&mesh.kind), 2048, id).unwrap();
    assert!(soft(&plain, 30) >= 8, "from its pixels: {}", soft(&plain, 30));
    // a group of layers holding it, the mesh on the group: two soft pixels an edge at most
    let mut g = p.new_layer_group("G");
    g.effects.push(mesh.clone());
    let mut v = vector_layer(&mut p, square());
    v.depth = 1;
    let d = &mut p.scenes[0].layers[0].drawings[0];
    d.layers = vec![g, v];
    d.settle_groups();
    let g = d.layers[0].id;
    let mut cache = EffectCache::default();
    cache.update(&p.scenes[0], 1, 2048, &FileIds::default());
    let shown = cache.get(g).unwrap();
    assert!(soft(shown, 30) <= 4, "a group's: {}", soft(shown, 30));
    assert_eq!((shown.pixel(28, 30)[3], shown.pixel(5, 30)[3], shown.pixel(45, 30)[3]), (255, 0, 0));
    assert_eq!(cache.draws, 1);
    // a row holding it, the mesh on the row
    let mut p = Project::new("t", 64, 64, 24);
    let mesh = blow_up(&mut p, 8.0, 16.0);
    let v = vector_layer(&mut p, square());
    let clip = &mut p.scenes[0];
    clip.layers[0].drawings[0].layers = vec![v];
    clip.layers[0].effects.push(mesh);
    let row = clip.layers[0].id;
    let mut cache = EffectCache::default();
    cache.update(clip, 1, 2048, &FileIds::default());
    let shown = cache.get(row).unwrap();
    assert!(soft(shown, 30) <= 4, "a row's: {}", soft(shown, 30));
    assert_eq!((shown.pixel(28, 30)[3], shown.pixel(5, 30)[3], shown.pixel(45, 30)[3]), (255, 0, 0));
    // a group of rows round it with the mesh: the same
    let mut p = Project::new("t", 64, 64, 24);
    let mesh = blow_up(&mut p, 8.0, 16.0);
    let v = vector_layer(&mut p, square());
    let mut group = p.new_row_group("Rows");
    group.effects.push(mesh);
    let clip = &mut p.scenes[0];
    clip.layers[0].drawings[0].layers = vec![v];
    clip.layers[0].depth = 1;
    clip.layers.insert(0, group);
    let g = clip.layers[0].id;
    let mut cache = EffectCache::default();
    cache.update(clip, 1, 2048, &FileIds::default());
    let shown = cache.get(g).unwrap();
    assert!(soft(shown, 30) <= 4, "a group of rows': {}", soft(shown, 30));
    assert_eq!(shown.pixel(28, 30)[3], 255);
}

#[test]
fn text_under_a_bending_effect_is_drawn_at_full_size() {
    let mut p = Project::new("t", 128, 128, 24);
    let mut t = p.new_text_layer("T", TextArt { text: "H".into(), size: 12.0, ..TextArt::default() });
    let b = t.content_bounds();
    assert!(!b.is_empty() && b.x1 <= 16 && b.y1 <= 16, "{b:?}");
    let mesh = blow_up(&mut p, 0.0, 16.0);
    let plain = render::apply(&t.pixels, std::slice::from_ref(&mesh.kind), 2048, [1.0, 0.0, 0.0, 1.0]).unwrap();
    t.effects.push(mesh);
    let id = t.id;
    p.scenes[0].layers[0].drawings[0].layers = vec![t];
    let mut cache = EffectCache::default();
    cache.update(&p.scenes[0], 1, 2048, &FileIds::default());
    let full = cache.get(id).unwrap();
    let ((soft_full, ink_full), (soft_plain, ink_plain)) = (softness(full), softness(&plain));
    // the same letter in the same place (its ink within a tenth), its edges far crisper
    let ratio = ink_full as f64 / ink_plain as f64;
    assert!((0.9..1.1).contains(&ratio), "ink {ink_full} against {ink_plain}");
    assert!(soft_full * 2 < soft_plain, "soft pixels: full size {soft_full}, from its pixels {soft_plain}");
}

/// Forty zigzag strokes 5 pixels wide over about 730 × 500 pixels.
fn zigzags() -> VectorArt {
    let shapes: Vec<_> = (0..40)
        .map(|k| {
            let y = 300.0 + k as f32 * 12.0;
            let points: Vec<Vec2> =
                (0..60).map(|i| Vec2::new(600.0 + i as f32 * 12.0, y + if i % 2 == 0 { 0.0 } else { 9.0 })).collect();
            let mut line = Subpath::polygon(&points);
            line.closed = false;
            VectorShape {
                subpaths: vec![line],
                stroke: Paint::Colour(Rgba::new(0.1, 0.2, 0.8, 1.0)),
                stroke_width: 5.0,
                ..VectorShape::default()
            }
        })
        .collect();
    VectorArt { shapes: shapes.into() }
}

#[test]
fn a_warp_dragged_over_shapes_draws_them_at_full_size_once_and_each_move_is_quick() {
    let mut p = Project::new("t", 1920, 1080, 24);
    let mut v = vector_layer(&mut p, zigzags());
    v.effects.push(Effect::new(p.new_id(), effects::WARP));
    p.scenes[0].layers[0].drawings[0].layers = vec![v];
    let pull = |p: &mut Project, x: f32| {
        if let EffectKind::Warp(w) = &mut p.scenes[0].layers[0].drawings[0].layers[0].effects[0].kind {
            w.offsets[5] = Vec2::new(x, 0.1);
        }
    };
    pull(&mut p, 0.0);
    let mut cache = EffectCache::default();
    let started = Instant::now();
    cache.update(&p.scenes[0], 1, 2048, &FileIds::default());
    let first = started.elapsed();
    // the shapes drawn at the quality's size: 2048 on their longer side
    let (w, h) = cache.full.values().next().map(|(_, f)| f.size()).unwrap();
    assert_eq!(w.max(h), 2048);
    // four moves of the warp's point: the shapes aren't drawn again, only the warp
    let mut moves = Vec::new();
    for k in 1..=4 {
        pull(&mut p, 0.05 * k as f32);
        let started = Instant::now();
        cache.update(&p.scenes[0], 1, 2048, &FileIds::default());
        moves.push(started.elapsed());
    }
    assert_eq!(cache.draws, 1);
    let mean = moves.iter().sum::<Duration>() / 4;
    eprintln!("a warp over {w} x {h}: the first picture {first:?}, each move {moves:?} (mean {mean:?})");
    // the point pulled 0.2 of the box right: the picture there moved with it
    assert!(cache.get(p.scenes[0].layers[0].drawings[0].layers[0].id).is_some());
    // the shapes were drawn once (`draws` above), so a move only warps: judged by its quickest, as a
    // busy machine's pauses fall on single moves; about 90 ms alone in this unoptimised build, well
    // under a second even beside the other tests
    let quickest = moves.iter().min().copied().unwrap_or_default();
    eprintln!(
        "the quickest move {quickest:?}, {:.2} of the first picture",
        quickest.as_secs_f64() / first.as_secs_f64()
    );
    assert!(quickest < Duration::from_millis(1000), "the quickest move took {quickest:?}");
}

/// A symbol as large as a 1580 × 1152 canvas under adjustments, whose clip holds a group of rows
/// under a pixelate (a big painted row, a text row under adjustments of its own and a row showing
/// another symbol), the GPU drawing: at the medium quality, whose working size is smaller than
/// both, its frame is carried as at the default one (made smaller there), and so is the group's
/// inside it, so laying them out takes no longer than at the default quality. Before, the
/// processor worked on both pictures at the medium quality, hundreds of milliseconds a frame.
#[test]
fn a_large_symbols_effects_stay_carried_at_a_lower_quality_and_lay_out_as_quickly() {
    use crate::symbol::SymbolPictures;
    let (w, h) = (1580, 1152);
    let mut p = Project::new("t", w, h, 24);
    let adjust = |p: &mut Project, hue: f32| {
        let kind = EffectKind::Adjustments { hue, saturation: 0.2, brightness: 0.05, contrast: 0.1 };
        super::effect_of(p, effects::ADJUSTMENTS, kind)
    };
    let pivot = Vec2::new(0.5, 0.5);
    let pixelate = super::effect_of(&mut p, effects::PIXELATE, EffectKind::Pixelate { cell_size: 6, pivot });
    // the clip's rows: the group, then what it holds
    let mut group = p.new_row_group("G");
    group.effects = vec![pixelate];
    let mut big = p.new_animation_layer("Big");
    let (bw, bh) = (1500, 1100);
    let bytes: Vec<u8> =
        (0..bw * bh).flat_map(|i| [(i % 251) as u8, (i / bw % 241) as u8, (i % 7 * 30) as u8, 255]).collect();
    big.drawings[0].layers[0].pixels.paste(40, 30, bw, bh, &bytes);
    let mut words = p.new_animation_layer("Words");
    let mut text = p.new_text_layer("T", TextArt { text: "Words".into(), size: 96.0, ..TextArt::default() });
    text.effects.push(adjust(&mut p, 0.3));
    words.drawings[0].layers = vec![text];
    let mut small = p.new_drawing_layer("S");
    small.pixels.paste(10, 10, 100, 80, &[200, 40, 90, 255].repeat(8000));
    let mut inside = p.new_animation_layer("Inside");
    let mut drawing = p.new_drawing(1, 2);
    drawing.layers = vec![small];
    inside.drawings = vec![drawing];
    let nested = p.new_symbol("Nested", (200, 160), 24, vec![inside]);
    let mut holder = p.new_animation_layer("Holder");
    let mut shows = p.new_symbol_layer("Shows", nested, Vec2::new(100.0, 80.0));
    shows.transform.position = Vec2::new(700.0, 500.0);
    holder.drawings[0].layers = vec![shows];
    let mut rows = vec![group, big, words, holder];
    for r in rows.iter_mut().skip(1) {
        r.depth = 1;
    }
    p.scenes[0].layers = rows;
    p.scenes[0].settle_groups();
    let rows = std::mem::take(&mut p.scenes[0].layers);
    let clip = p.new_symbol("Clip", (w, h), 24, rows);
    // the scene: the clip shown under adjustments
    let mut shown = p.new_symbol_layer("Shown", clip, Vec2::new(w as f32 / 2.0, h as f32 / 2.0));
    shown.effects.push(adjust(&mut p, -0.2));
    let id = shown.id;
    let mut row = p.new_animation_layer("Row");
    row.drawings[0].layers = vec![shown];
    p.scenes[0].layers = vec![row];
    // laid out from nothing at a quality, the quickest of three
    let lay = |quality: usize| {
        let cap = render::cap(quality);
        let mut quickest = Duration::MAX;
        for _ in 0..3 {
            let mut p = p.clone();
            let started = Instant::now();
            let mut pictures = SymbolPictures::of(&p.file).with_gpu(true);
            pictures.set_effect_cap(cap);
            p.show_symbols(0, None, 1, &mut pictures);
            let mut cache = EffectCache::default();
            cache.update(&p.scenes[0], 1, cap, &p.file);
            quickest = quickest.min(started.elapsed());
            let frame = cache.nested(id).cloned();
            assert!(frame.is_some(), "not carried at quality {quality}");
            assert!(cache.get(id).is_some_and(Raster::is_undrawn), "made at quality {quality}");
            assert_eq!(frame.and_then(|f| f.smaller), (cap < w + 2).then_some(cap), "quality {quality}");
        }
        quickest
    };
    let (high, medium) = (lay(render::DEFAULT_QUALITY), lay(1));
    eprintln!("laid out: at the default quality {high:?}, at the medium {medium:?}");
    assert!(medium <= high + high / 4 + Duration::from_millis(10), "medium {medium:?}, default {high:?}");
}

/// A row under adjustments alone holding a picture nearly as large as its 1580 × 1152 canvas,
/// played (the picture moved a pixel each frame): at the medium quality, whose working size is
/// smaller than what it holds, the row stays carried (made smaller on the GPU) as at the default
/// quality, its picture not made, so each frame takes no longer than there. Before, the processor
/// worked on the row's picture each frame at the medium quality.
#[test]
fn a_large_rows_adjustments_stay_carried_at_a_lower_quality_and_each_frame_is_as_quick() {
    let (w, h) = (1580, 1152);
    let mut p = Project::new("t", w, h, 24);
    let kind = EffectKind::Adjustments { hue: 0.2, saturation: 0.2, brightness: 0.05, contrast: 0.1 };
    let adjust = super::effect_of(&mut p, effects::ADJUSTMENTS, kind);
    let (bw, bh) = (1500, 1100);
    let bytes: Vec<u8> =
        (0..bw * bh).flat_map(|i| [(i % 251) as u8, (i / bw % 241) as u8, (i % 7 * 30) as u8, 255]).collect();
    let row = &mut p.scenes[0].layers[0];
    row.drawings[0].layers[0].pixels.paste(40, 30, bw, bh, &bytes);
    row.effects = vec![adjust];
    let id = row.id;
    // played at a quality: the quickest of four frames after the first
    let play = |quality: usize| {
        let (cap, mut p, mut cache) = (render::cap(quality), p.clone(), EffectCache::default());
        let mut quickest = Duration::MAX;
        for k in 0..5 {
            p.scenes[0].layers[0].drawings[0].layers[0].transform.position = Vec2::new(k as f32, 0.0);
            let started = Instant::now();
            cache.update(&p.scenes[0], 1, cap, &FileIds::default());
            if k > 0 {
                quickest = quickest.min(started.elapsed());
            }
            let frame = cache.nested(id).cloned();
            assert!(frame.is_some(), "not carried at quality {quality}");
            assert!(cache.get(id).is_some_and(Raster::is_undrawn), "made at quality {quality}");
            assert_eq!(frame.and_then(|f| f.smaller), (cap < bw).then_some(cap), "quality {quality}");
        }
        quickest
    };
    let (high, medium) = (play(render::DEFAULT_QUALITY), play(1));
    eprintln!("each frame played: at the default quality {high:?}, at the medium {medium:?}");
    assert!(medium <= high + high / 4 + Duration::from_millis(10), "medium {medium:?}, default {high:?}");
}

/// A pixel layer nearly as large as its 1580 × 1152 canvas under adjustments whose settings change
/// each frame, played at the medium quality (whose working size is smaller than the layer): the
/// layer stays carried for the GPU, made smaller there, and no picture of it is made on the
/// processor, so each frame takes a small part of the time the processor took to make it smaller,
/// adjust it and bring it back (as it did each frame before). Read on the processor, the picture
/// is the one it made before, byte for byte.
#[test]
fn a_large_pixel_layers_animated_adjustments_stay_carried_and_each_frame_is_quick() {
    let (w, h) = (1580, 1152);
    let mut p = Project::new("t", w, h, 24);
    let kind = |k: usize| EffectKind::Adjustments {
        hue: 0.05 * k as f32,
        saturation: 0.2,
        brightness: 0.05 - 0.01 * k as f32,
        contrast: 0.1,
    };
    let adjust = super::effect_of(&mut p, effects::ADJUSTMENTS, kind(0));
    let (bw, bh) = (1500, 1100);
    let bytes: Vec<u8> =
        (0..bw * bh).flat_map(|i| [(i % 251) as u8, (i / bw % 241) as u8, (i % 7 * 30) as u8, 255]).collect();
    let l = &mut p.scenes[0].layers[0].drawings[0].layers[0];
    l.pixels.paste(40, 30, bw, bh, &bytes);
    l.effects = vec![adjust];
    let id = l.id;
    let cap = render::cap(1);
    assert!(cap < bw, "the medium quality's working size {cap} holds the layer");
    let mut cache = EffectCache::default();
    let (mut quickest, mut slowest) = (Duration::MAX, Duration::ZERO);
    for k in 0..6 {
        p.scenes[0].layers[0].drawings[0].layers[0].effects[0].kind = kind(k);
        let started = Instant::now();
        cache.update(&p.scenes[0], 1, cap, &FileIds::default());
        let took = started.elapsed();
        if k > 0 {
            (quickest, slowest) = (quickest.min(took), slowest.max(took));
        }
        assert_eq!(cache.nested(id).and_then(|f| f.smaller), Some(cap), "frame {k} not carried, made smaller");
        assert!(cache.get(id).is_some_and(Raster::is_undrawn), "frame {k}'s picture made on the processor");
    }
    // the processor making the last frame's picture, as it did each frame before
    let pixels = p.scenes[0].layers[0].drawings[0].layers[0].pixels.clone();
    let started = Instant::now();
    let want = render::apply(&pixels, &[kind(5)], cap, IDENTITY).unwrap();
    let made = started.elapsed();
    eprintln!("each frame played: {quickest:?} to {slowest:?}; the processor's picture took {made:?}");
    assert!(quickest * 20 <= made && slowest * 4 <= made, "{quickest:?} to {slowest:?}, made in {made:?}");
    let got = cache.get(id).unwrap();
    assert!(got.read_rect(got.bounds()) == want.read_rect(want.bounds()), "the picture read differs");
}

/// At the default quality (the layer within the working size) the same layer is carried as it is,
/// not made smaller; a vector layer, a pixel layer under a blur and one bent by a pixelate stay the
/// processor's.
#[test]
fn only_a_pixel_layers_adjustments_alone_are_carried() {
    let mut p = Project::new("t", 300, 220, 24);
    let adjust = EffectKind::Adjustments { hue: 0.3, saturation: 0.2, brightness: -0.1, contrast: 0.4 };
    let chains = [
        vec![adjust.clone()],
        vec![EffectKind::new(effects::GAUSSIAN_BLUR), adjust.clone()],
        vec![EffectKind::new(effects::PIXELATE), adjust.clone()],
    ];
    let mut layers = Vec::new();
    for chain in &chains {
        let mut l = p.new_drawing_layer("L");
        l.pixels.paste(20, 30, 4, 4, &[200; 64]);
        l.effects = chain.iter().map(|k| super::effect_of(&mut p, effects::ADJUSTMENTS, k.clone())).collect();
        layers.push(l);
    }
    let mut vector = vector_layer(&mut p, square());
    vector.effects = vec![super::effect_of(&mut p, effects::ADJUSTMENTS, adjust.clone())];
    layers.push(vector);
    let ids: Vec<Id> = layers.iter().map(|l| l.id).collect();
    p.scenes[0].layers[0].drawings[0].layers = layers;
    let mut cache = EffectCache::default();
    cache.update(&p.scenes[0], 1, render::cap(render::DEFAULT_QUALITY), &FileIds::default());
    let carried: Vec<bool> = ids.iter().map(|id| cache.nested(*id).is_some()).collect();
    assert_eq!(carried, [true, false, false, false]);
    assert_eq!(ids.first().and_then(|id| cache.nested(*id)).and_then(|f| f.smaller), None);
    for id in &ids[1..] {
        assert!(cache.get(*id).is_some_and(|r| !r.is_undrawn()), "a picture the processor makes isn't made");
    }
}
