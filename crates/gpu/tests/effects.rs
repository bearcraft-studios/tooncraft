//! Effects carried with a symbol's frame and run on the GPU (see `tooncraft_gpu`'s `effects`)
//! against the processor's effects over the frame drawn: the same picture within a level.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use tooncraft_engine::distort::{Perspective, Warp};
use tooncraft_engine::effects::{ADJUSTMENTS, Effect, EffectCache, EffectKind, PERSPECTIVE, PIXELATE, WARP, render};
use tooncraft_engine::geom::{IRect, Vec2};
use tooncraft_engine::layered::Layered;
use tooncraft_engine::project::{DrawingLayer, Id, Project};
use tooncraft_engine::raster::Raster;
use tooncraft_engine::symbol::SymbolPictures;
use tooncraft_engine::transform::Transform;
use tooncraft_gpu::{Frame, FrameLayer, Gpu, Renderer, ShadersMade, wgpu};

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

/// A picture `w` × `h`: soft round blobs of many colours, strong and faint, within a margin of
/// clear pixels (so the box round what is painted isn't the picture's).
fn painted(w: u32, h: u32, seed: u32) -> Raster {
    let mut s = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    let mut next = move || {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        s >> 8
    };
    let blobs: Vec<(f32, f32, f32, [f32; 4])> = (0..9)
        .map(|_| {
            let (x, y) = ((next() % (w - 60) + 30) as f32, (next() % (h - 60) + 30) as f32);
            let radius = (next() % 24 + 5) as f32;
            let a = 0.3 + (next() % 70) as f32 / 100.0;
            let c = [(next() % 256) as f32 / 255.0, (next() % 256) as f32 / 255.0, (next() % 256) as f32 / 255.0, a];
            (x, y, radius, c)
        })
        .collect();
    let mut bytes = vec![0u8; (w * h * 4) as usize];
    for (i, p) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i as u32 % w) as f32, (i as u32 / w) as f32);
        let mut c = [0.0f32; 4];
        for (bx, by, radius, colour) in &blobs {
            let d = ((x - bx).powi(2) + (y - by).powi(2)).sqrt();
            let cover = ((radius - d) / 3.0).clamp(0.0, 1.0) * colour[3];
            for k in 0..3 {
                c[k] = colour[k] * cover + c[k] * (1.0 - cover);
            }
            c[3] = cover + c[3] * (1.0 - cover);
        }
        *p = c.map(|v| (v * 255.0).round() as u8);
        // (premultiplied: no colour above its alpha)
        for k in 0..3 {
            p[k] = p[k].min(p[3]);
        }
    }
    let mut r = Raster::new(w, h);
    r.paste(0, 0, w, h, &bytes);
    r
}

fn effect(p: &mut Project, name: i64, kind: EffectKind) -> Effect {
    let mut e = Effect::new(p.new_id(), name);
    e.kind = kind;
    e
}

fn adjustments(p: &mut Project, hue: f32, saturation: f32, brightness: f32, contrast: f32) -> Effect {
    effect(p, ADJUSTMENTS, EffectKind::Adjustments { hue, saturation, brightness, contrast })
}

fn pixelate(p: &mut Project, cell_size: i64, pivot: (f32, f32)) -> Effect {
    effect(p, PIXELATE, EffectKind::Pixelate { cell_size, pivot: Vec2::new(pivot.0, pivot.1) })
}

fn perspective(p: &mut Project, corners: [(f32, f32); 4]) -> Effect {
    let offsets = corners.map(|(x, y)| Vec2::new(x, y));
    effect(p, PERSPECTIVE, EffectKind::Perspective(Perspective { offsets }))
}

/// A warp whose sixteen points are each moved its own way by up to `by` of the box; with `folds`,
/// set at depths of their own (where the picture folds over itself, the parts in front show).
fn warp(p: &mut Project, by: f32, folds: bool) -> Effect {
    let mut w = Warp::default();
    for (k, o) in w.offsets.iter_mut().enumerate() {
        let (i, j) = ((k % 4) as f32, (k / 4) as f32);
        *o = Vec2::new((i * 1.7 + j * 0.9).sin() * by, (j * 1.3 - i * 0.6).cos() * by);
    }
    if folds {
        for (k, d) in w.depths.iter_mut().enumerate() {
            *d = ((k * 7) % 5) as f32 * 0.1;
        }
    }
    effect(p, WARP, EffectKind::Warp(w))
}

/// A symbol clip of `size` with one row whose only drawing holds `layers` (top first).
fn symbol(p: &mut Project, size: (u32, u32), layers: Vec<DrawingLayer>) -> Id {
    let mut row = p.new_animation_layer("Row");
    let mut d = p.new_drawing(1, 2);
    d.layers = layers;
    d.settle_groups();
    row.drawings = vec![d];
    p.new_symbol("Clip", size, 24, vec![row])
}

fn pixel_layer(p: &mut Project, pixels: Raster) -> DrawingLayer {
    let mut l = p.new_drawing_layer("L");
    l.pixels = pixels;
    l
}

/// The scene's canvas composited at frame 1 as the canvas does, effects shown: with `on_gpu` its
/// symbol layers laid out for the GPU and the effects carried with their frames (how many frames
/// carry effects told, and that no picture of theirs was made on the processor), else everything
/// drawn and worked on by the processor. Read back.
fn composite(gpu: &Gpu, p: &Project, on_gpu: bool) -> (Vec<u8>, usize) {
    composite_at(gpu, p, on_gpu, render::cap(render::DEFAULT_QUALITY))
}

/// As [`composite`], the effects worked on within `cap` pixels a side.
fn composite_at(gpu: &Gpu, p: &Project, on_gpu: bool, cap: u32) -> (Vec<u8>, usize) {
    let (shown, carried, _) = composite_timed(gpu, p, on_gpu, cap);
    (shown, carried)
}

/// As [`composite_at`], with how long the render took (from the renderer made to the canvas read
/// back).
fn composite_timed(gpu: &Gpu, p: &Project, on_gpu: bool, cap: u32) -> (Vec<u8>, usize, std::time::Duration) {
    let (shown, carried, took, _) = composite_with(gpu, p, (on_gpu, cap), |_| {});
    (shown, carried, took)
}

/// As [`composite_timed`], the renderer put through `ready` before the render, with the shader
/// modules and pipelines it made.
fn composite_with(
    gpu: &Gpu,
    p: &Project,
    (on_gpu, cap): (bool, u32),
    ready: impl Fn(&mut Renderer),
) -> (Vec<u8>, usize, std::time::Duration, ShadersMade) {
    let mut p = p.clone();
    let mut pictures = SymbolPictures::of(&p.file).with_gpu(on_gpu);
    p.show_symbols(0, None, 1, &mut pictures);
    let clip = &p.scenes[0];
    let mut fx = EffectCache::default();
    fx.update(clip, 1, cap, &p.file);
    let d = &clip.layers[0].drawings[0];
    let carried = d.layers.iter().filter(|l| fx.nested(l.id).is_some()).count();
    let layers: Vec<Layered<FrameLayer<'_>>> = tooncraft_engine::layered::drawing_items(d, 0, |l| {
        let m = l.matrix_at(0, clip.fps, true);
        let effected = fx.get(l.id);
        let own = l.symbol.as_ref().and_then(|u| u.nested.as_ref()).filter(|_| effected.is_none());
        let nested = fx.nested(l.id).or(own);
        vec![Layered::One(FrameLayer {
            id: l.id,
            pixels: effected.unwrap_or(&l.pixels),
            opacity: l.opacity,
            tint: None,
            transform: [m.a, m.b, m.c, m.d, m.e, m.f],
            nearest: false,
            blend: l.blend.mode(),
            nested,
        })]
    });
    let frame =
        Frame { canvas: (p.width, p.height), paper: None, paper_infinite: false, layers, selection: None, revision: 1 };
    let (w, h) = (p.width, p.height);
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test target"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    ready(&mut r);
    let started = std::time::Instant::now();
    let commands = r.render(&gpu.device, &gpu.queue, &frame, &view, (w, h), [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], [0.0; 4]);
    gpu.queue.submit([commands]);
    let shown = r.read_canvas(gpu).unwrap();
    let took = started.elapsed();
    if on_gpu {
        // nothing of the frames carrying effects was made on the processor
        for l in d.layers.iter().filter(|l| fx.nested(l.id).is_some()) {
            assert!(fx.get(l.id).is_some_and(Raster::is_undrawn), "its effects' picture was read");
            assert!(l.pixels.is_undrawn(), "its frame was drawn on the processor");
        }
    }
    (shown, carried, took, r.shaders_made())
}

/// The largest difference of any channel between `a` and `b`, and how many channels differ.
fn differences(a: &[u8], b: &[u8]) -> (u8, usize) {
    a.iter().zip(b).fold((0, 0), |(most, n), (x, y)| (most.max(x.abs_diff(*y)), n + usize::from(x != y)))
}

/// A scene showing a symbol (one picture, as it is: its composite is the picture's own bytes)
/// under `effects`.
fn one_picture_under(effects: impl Fn(&mut Project) -> Vec<Effect>) -> Project {
    one_picture_sized((300, 220), effects)
}

/// As [`one_picture_under`], the scene, the symbol and its picture `w` × `h`.
fn one_picture_sized((w, h): (u32, u32), effects: impl Fn(&mut Project) -> Vec<Effect>) -> Project {
    let mut p = Project::new("fx", w, h, 24);
    let picture = pixel_layer(&mut p, painted(w, h, 7));
    let clip = symbol(&mut p, (w, h), vec![picture]);
    let mut shown = p.new_symbol_layer("Shown", clip, Vec2::ZERO);
    shown.effects = effects(&mut p);
    p.scenes[0].layers[0].drawings[0].layers = vec![shown];
    p
}

/// Adjustments and Pixelate on a symbol layer are carried with its frame and run on the GPU: the
/// canvas shows what the processor's effects make of the frame drawn, each channel within a level
/// (the frame's composite here is its one picture's bytes, so only the effects' own sums differ),
/// nearly all the same; and neither the frame nor its effects' picture is made on the processor.
#[test]
fn adjustments_and_pixelate_on_the_gpu_are_the_processors_within_a_level() {
    let Some(gpu) = gpu() else { return };
    type Chain = fn(&mut Project) -> Vec<Effect>;
    let chains: [(&str, Chain); 6] = [
        ("hue", |p| vec![adjustments(p, 0.37, 0.0, 0.0, 0.0)]),
        ("all four", |p| vec![adjustments(p, -0.21, 0.4, 0.12, -0.3)]),
        ("contrast up, darker", |p| vec![adjustments(p, 0.0, -0.6, -0.2, 0.8)]),
        ("pixelate", |p| vec![pixelate(p, 20, (0.5, 0.5))]),
        ("pixelate off centre", |p| vec![pixelate(p, 7, (0.25, 1.0))]),
        ("pixelate then adjustments", |p| vec![pixelate(p, 12, (0.5, 0.5)), adjustments(p, 0.5, 0.3, 0.05, 0.25)]),
    ];
    for (name, chain) in chains {
        let p = one_picture_under(chain);
        let (want, none) = composite(&gpu, &p, false);
        let (got, carried) = composite(&gpu, &p, true);
        assert_eq!((none, carried), (0, 1), "{name}");
        let plain = composite(&gpu, &one_picture_under(|_| Vec::new()), false).0;
        assert_ne!(want, plain, "{name}: the effects change the picture");
        let (most, differing) = differences(&got, &want);
        eprintln!("{name}: the largest difference {most}, {differing} of {} channels differ", want.len());
        assert!(most <= 1, "{name}: a channel differs by {most}");
        assert!(differing * 100 <= want.len(), "{name}: {differing} channels differ");
    }
}

/// On a GPU whose new textures start out holding what their memory held and whose copies leave out
/// the blocks they would write all zero (see `stale.rs`), effects show what they show anywhere:
/// their textures too are cleared as they are made. Without that they work on the memory's colour.
#[test]
fn effects_show_the_same_where_new_textures_start_stale() {
    let Some(gpu) = gpu() else { return };
    let cap = render::cap(render::DEFAULT_QUALITY);
    // (one pass starts from a copy of the frame; the second works at a lower quality)
    for (name, cap) in [("at full size", cap), ("made smaller", 160)] {
        let p = one_picture_under(|p| vec![adjustments(p, 0.37, 0.0, 0.2, 0.0)]);
        let plain = composite_with(&gpu, &p, (true, cap), |_| {}).0;
        let cleared = composite_with(&gpu, &p, (true, cap), |r| r.emulate_stale_textures(&gpu.device, true)).0;
        let stale = composite_with(&gpu, &p, (true, cap), |r| r.emulate_stale_textures(&gpu.device, false)).0;
        let ((_, off), (_, left)) = (differences(&cleared, &plain), differences(&stale, &plain));
        eprintln!("{name}: {off} channels off cleared, {left} left stale of {}", plain.len());
        assert_eq!(off, 0, "{name}");
        assert!(left > 1000, "{name}: the test shows nothing");
    }
}

/// At a lower quality, a symbol layer's adjustments and pixelate stay carried with its frame where
/// the frame is larger than the working size: the GPU makes what it paints smaller as the
/// processor does (to the working size, then by the two pixels the chain keeps free, or only by
/// those), runs the effects there and mixes the result back. The canvas shows the processor's
/// picture within a few levels, nearly all within one.
#[test]
fn effects_on_a_symbol_larger_than_the_working_size_stay_on_the_gpu() {
    let Some(gpu) = gpu() else { return };
    type Chain = fn(&mut Project) -> Vec<Effect>;
    let chains: [(&str, Chain); 3] = [
        ("all four", |p| vec![adjustments(p, -0.21, 0.4, 0.12, -0.3)]),
        ("pixelate", |p| vec![pixelate(p, 9, (0.5, 0.5))]),
        ("pixelate then adjustments", |p| vec![pixelate(p, 12, (0.5, 0.5)), adjustments(p, 0.5, 0.3, 0.05, 0.25)]),
    ];
    // made smaller twice; and by the two pixels alone (what it paints a pixel within the size)
    let b = painted(300, 220, 7).content_bounds();
    for cap in [160, b.width().max(b.height()) + 1] {
        for (name, chain) in chains {
            let name = format!("{name} within {cap}");
            let p = one_picture_under(chain);
            let (want, none) = composite_at(&gpu, &p, false, cap);
            let (got, carried) = composite_at(&gpu, &p, true, cap);
            assert_eq!((none, carried), (0, 1), "{name}");
            let plain = composite_at(&gpu, &one_picture_under(|_| Vec::new()), false, cap).0;
            assert_ne!(want, plain, "{name}: the effects change the picture");
            let (most, differing, far) = compared(&name, &got, &want);
            assert!(most <= 4, "{name}: a channel differs by {most}");
            assert!(far * 200 <= want.len(), "{name}: {far} channels differ by more than a level");
            assert!(differing * 10 <= want.len(), "{name}: {differing} channels differ");
        }
    }
}

/// At a lower quality, a perspective or a warp on a symbol layer stays carried with its frame where
/// the bend carries what the frame paints past the working size (with the two pixels its chain
/// keeps free): the GPU makes the painted part smaller as the processor does (or leaves it as it
/// is where it fits), draws the bend from there into a picture as much smaller again as the
/// processor draws it, and mixes the result back. The canvas shows the processor's picture, each
/// channel within a level but along the bent picture's rim.
#[test]
fn a_perspective_and_a_warp_past_the_working_size_stay_on_the_gpu() {
    let Some(gpu) = gpu() else { return };
    type Chain = fn(&mut Project) -> Vec<Effect>;
    const LEANING: [(f32, f32); 4] = [(0.05, 0.1), (-0.1, 0.02), (0.08, -0.06), (-0.03, -0.12)];
    const SPREAD: [(f32, f32); 4] = [(-0.1, -0.08), (0.12, 0.05), (-0.05, 0.1), (0.07, 0.09)];
    let chains: [(&str, Chain); 4] = [
        ("perspective", |p| vec![perspective(p, LEANING)]),
        ("perspective past the box", |p| vec![perspective(p, SPREAD)]),
        ("warp", |p| vec![warp(p, 0.08, false)]),
        ("pixelate then warp", |p| vec![pixelate(p, 9, (0.5, 0.5)), warp(p, 0.08, false)]),
    ];
    // made smaller first; and as it is, drawn smaller by the bend alone
    let b = painted(300, 220, 7).content_bounds();
    for cap in [160, b.width().max(b.height()) + 4] {
        let plain = composite_at(&gpu, &one_picture_under(|_| Vec::new()), false, cap).0;
        for (name, chain) in chains {
            let name = format!("{name} within {cap}");
            let p = one_picture_under(chain);
            let (want, none) = composite_at(&gpu, &p, false, cap);
            let (got, carried) = composite_at(&gpu, &p, true, cap);
            assert_eq!((none, carried), (0, 1), "{name}");
            assert_ne!(want, plain, "{name}: the effects change the picture");
            let (_, differing, far) = compared(&name, &got, &want);
            assert!(far <= 40, "{name}: {far} channels differ by more than a level");
            assert!(differing * 20 <= want.len(), "{name}: {differing} channels differ");
        }
    }
}

/// A perspective on a symbol larger than the working size of the Medium quality, carried at
/// Medium (worked on smaller) and at High (where it fits): Medium takes no longer than High, with
/// a quarter and 10 ms to spare (the box round what is painted is read back first).
#[test]
fn a_perspective_past_the_working_size_is_no_slower_than_within_it() {
    let Some(gpu) = gpu() else { return };
    let p = one_picture_sized((1500, 1100), |p| {
        vec![perspective(p, [(0.05, 0.1), (-0.1, 0.02), (0.08, -0.06), (0.0, 0.0)])]
    });
    let timed = |cap: u32| {
        let runs: Vec<_> = (0..3).map(|_| composite_timed(&gpu, &p, true, cap)).collect();
        assert!(runs.iter().all(|r| r.1 == 1), "carried within {cap}");
        runs.iter().map(|r| r.2.as_secs_f64() * 1000.0).fold(f64::INFINITY, f64::min)
    };
    let (medium, high) = (timed(render::cap(1)), timed(render::cap(2)));
    let bound = high * 1.25 + 10.0;
    eprintln!("a perspective over 1500 x 1100: Medium {medium:.1} ms, High {high:.1} ms (bound {bound:.1} ms)");
    assert!(medium <= bound, "Medium {medium:.1} ms, High {high:.1} ms");
}

/// A perspective or a warp on a symbol layer is carried with its frame and drawn on the GPU through
/// the processor's triangles, alone or after a pixelate: the canvas shows
/// what the processor's effects make of the frame drawn. Where a pixel is taken from is worked
/// out on either side to within a thousandth of a pixel, so a channel may round the other way (a
/// level); only along the bent picture's rim (and where it folds over itself) may a pixel whose
/// middle lies on a triangle's edge be drawn by one and not by the other. And neither the frame
/// nor its effects' picture is made on the processor.
#[test]
fn a_perspective_and_a_warp_on_the_gpu_are_the_processors_but_along_their_rims() {
    let Some(gpu) = gpu() else { return };
    type Chain = fn(&mut Project) -> Vec<Effect>;
    const LEANING: [(f32, f32); 4] = [(0.05, 0.1), (-0.1, 0.02), (0.08, -0.06), (-0.03, -0.12)];
    const SPREAD: [(f32, f32); 4] = [(-0.1, -0.08), (0.12, 0.05), (-0.05, 0.1), (0.07, 0.09)];
    // (how many channels may differ by more than a level, of 264000)
    let chains: [(&str, Chain, usize); 6] = [
        ("perspective", |p| vec![perspective(p, LEANING)], 40),
        ("perspective past the box", |p| vec![perspective(p, SPREAD)], 40),
        (
            "a perspective barely there",
            |p| vec![perspective(p, [(1e-6, -1e-4), (4e-7, 7e-5), (1e-6, -1e-4), (4e-7, 7e-5)])],
            40,
        ),
        ("warp", |p| vec![warp(p, 0.08, false)], 40),
        ("warp folding over itself", |p| vec![warp(p, 0.3, true)], 2000),
        ("pixelate then warp", |p| vec![pixelate(p, 9, (0.5, 0.5)), warp(p, 0.08, false)], 40),
    ];
    let plain = composite(&gpu, &one_picture_under(|_| Vec::new()), false).0;
    for (name, chain, rim) in chains {
        let p = one_picture_under(chain);
        let (want, none) = composite(&gpu, &p, false);
        let (got, carried) = composite(&gpu, &p, true);
        assert_eq!((none, carried), (0, 1), "{name}");
        assert_ne!(want, plain, "{name}: the effects change the picture");
        let (_, differing, far) = compared(name, &got, &want);
        assert!(far <= rim, "{name}: {far} channels differ by more than a level");
        assert!(differing * 20 <= want.len(), "{name}: {differing} channels differ");
    }
    // a pixelate (or a second bend) after a bend works over the box the bend drew into: the
    // processor's
    let p = one_picture_under(|p| vec![perspective(p, LEANING), pixelate(p, 9, (0.5, 0.5))]);
    assert_eq!(composite(&gpu, &p, true).1, 0);
    let p = one_picture_under(|p| vec![perspective(p, LEANING), warp(p, 0.08, false)]);
    assert_eq!(composite(&gpu, &p, true).1, 0);
    // among adjustments too (the GPU's picture would stray by more than a level)
    let p = one_picture_under(|p| vec![adjustments(p, 0.2, 0.3, 0.0, 0.2), perspective(p, LEANING)]);
    assert_eq!(composite(&gpu, &p, true).1, 0);
}

/// A perspective or a warp on a symbol whose picture is turned in its clip works over the turned
/// picture's own box, not the smaller one round its ink: the GPU takes the box the processor takes
/// (told, not found), within the working size and past it. The frame's composite is the processor's
/// within a level, which mixing it again may widen: nearly every channel within eight.
#[test]
fn a_bend_over_a_turned_picture_takes_the_processors_box_on_the_gpu() {
    let Some(gpu) = gpu() else { return };
    type Chain = fn(&mut Project) -> Vec<Effect>;
    const SPREAD: [(f32, f32); 4] = [(-0.1, -0.08), (0.12, 0.05), (-0.05, 0.1), (0.07, 0.09)];
    let chains: [(&str, Chain); 3] = [
        ("perspective", |p| vec![perspective(p, SPREAD)]),
        ("warp", |p| vec![warp(p, 0.08, false)]),
        ("pixelate then warp", |p| vec![pixelate(p, 9, (0.5, 0.5)), warp(p, 0.08, false)]),
    ];
    for cap in [render::cap(render::DEFAULT_QUALITY), 160] {
        for (name, chain) in chains {
            let mut p = one_picture_under(chain);
            p.symbols[0].clip.layers[0].drawings[0].layers[0].transform =
                Transform { rotation: 0.5, ..Transform::still_at(Vec2::new(150.0, 110.0)) };
            // (both boxes, as a pass on the processor gives them)
            let mut q = p.clone();
            q.show_symbols(0, None, 1, &mut SymbolPictures::of(&p.file));
            let l = &q.scenes[0].layers[0].drawings[0].layers[0];
            let (over, ink) = (l.bent_over(), l.pixels.content_bounds());
            assert!(over.width() > ink.width() + 20, "{name}: {over:?}, the ink {ink:?}");
            let (want, none) = composite_at(&gpu, &p, false, cap);
            let (got, carried) = composite_at(&gpu, &p, true, cap);
            assert_eq!((none, carried), (0, 1), "{name}");
            let off = got.iter().zip(&want).filter(|(x, y)| x.abs_diff(**y) > 8).count();
            eprintln!("{name} within {cap}: {off} of {} channels differ by more than eight", want.len());
            assert!(off * 200 <= want.len(), "{name} within {cap}: {off} channels");
        }
    }
}

/// Effects on a symbol inside another symbol, and on a symbol moved between pixels and turned:
/// carried with the frames laid out inside the outer frame too. The frames' composites are the
/// processor's within a level, which the effects' sums can widen (a contrast doubles it): within
/// four levels, nearly all within one.
#[test]
fn effects_inside_a_symbol_and_on_a_moved_one_stay_close_to_the_processors() {
    let Some(gpu) = gpu() else { return };
    let mut p = Project::new("fx", 320, 240, 24);
    let a = pixel_layer(&mut p, painted(200, 160, 3));
    let mut b = pixel_layer(&mut p, painted(200, 160, 4));
    b.transform.position = Vec2::new(12.0, -7.0);
    b.opacity = 0.7;
    let inner = symbol(&mut p, (200, 160), vec![b, a]);
    // the inner symbol twice in the outer one: under a pixelate and adjustments, and moved between
    // pixels under adjustments
    let mut first = p.new_symbol_layer("First", inner, Vec2::ZERO);
    first.effects = vec![pixelate(&mut p, 9, (0.5, 0.5)), adjustments(&mut p, 0.3, 0.2, 0.0, 0.2)];
    let mut second = p.new_symbol_layer("Second", inner, Vec2::new(100.0, 80.0));
    second.transform.position = Vec2::new(190.5, 150.25);
    second.transform.rotation = 0.3;
    second.effects = vec![adjustments(&mut p, -0.4, 0.0, 0.1, 0.0)];
    let outer = symbol(&mut p, (320, 240), vec![second, first]);
    let mut shown = p.new_symbol_layer("Shown", outer, Vec2::ZERO);
    shown.effects = vec![adjustments(&mut p, 0.1, -0.3, 0.0, 0.3)];
    p.scenes[0].layers[0].drawings[0].layers = vec![shown];
    let (want, _) = composite(&gpu, &p, false);
    let (got, carried) = composite(&gpu, &p, true);
    assert_eq!(carried, 1);
    let (most, differing) = differences(&got, &want);
    let far = got.iter().zip(&want).filter(|(x, y)| x.abs_diff(**y) > 1).count();
    eprintln!(
        "the largest difference {most}, {differing} of {} channels differ, {far} by more than a level",
        want.len()
    );
    assert!(most <= 4, "a channel differs by {most}");
    assert!(far * 200 <= want.len(), "{far} channels differ by more than a level");
    assert!(differing * 10 <= want.len(), "{differing} channels differ");
}

/// A symbol clip 300 × 220 whose one picture (painted all over but for a margin) is moved up 70
/// and left 40: what it shows lies past its canvas's top and left.
fn symbol_past_its_canvas(p: &mut Project, seed: u32) -> Id {
    let mut picture = pixel_layer(p, painted(300, 220, seed));
    picture.transform = Transform { position: Vec2::new(-40.0, -70.0), ..Transform::still_at(Vec2::ZERO) };
    symbol(p, (300, 220), vec![picture])
}

/// A scene 300 × 220 showing a symbol holding a picture past its canvas (see
/// [`symbol_past_its_canvas`]), moved back down 70 and right 40 so what lies past its canvas
/// shows, under `effects`.
fn one_picture_past_its_canvas_under(effects: impl Fn(&mut Project) -> Vec<Effect>) -> Project {
    let mut p = Project::new("fx", 300, 220, 24);
    let clip = symbol_past_its_canvas(&mut p, 7);
    let mut shown = p.new_symbol_layer("Shown", clip, Vec2::ZERO);
    shown.transform.position = Vec2::new(40.0, 70.0);
    shown.effects = effects(&mut p);
    p.scenes[0].layers[0].drawings[0].layers = vec![shown];
    p
}

/// A symbol whose frame reaches past its canvas carries its effects all the same, over the whole
/// frame: a pixelate's cells laid from the box round all it paints, a bend over that box with
/// what it carries kept past the canvas, as the processor's effects over the frame drawn.
#[test]
fn effects_on_a_symbol_past_its_canvas_on_the_gpu_are_the_processors() {
    let Some(gpu) = gpu() else { return };
    type Chain = fn(&mut Project) -> Vec<Effect>;
    const LEANING: [(f32, f32); 4] = [(0.05, 0.1), (-0.1, 0.02), (0.08, -0.06), (-0.03, -0.12)];
    // (how many channels may differ by more than a level, of 264000)
    let chains: [(&str, Chain, usize); 5] = [
        ("pixelate", |p| vec![pixelate(p, 20, (0.5, 0.5))], 0),
        ("pixelate then adjustments", |p| vec![pixelate(p, 12, (0.25, 1.0)), adjustments(p, 0.5, 0.3, 0.05, 0.25)], 0),
        ("perspective", |p| vec![perspective(p, LEANING)], 40),
        ("warp", |p| vec![warp(p, 0.08, false)], 40),
        ("pixelate then warp", |p| vec![pixelate(p, 9, (0.5, 0.5)), warp(p, 0.08, false)], 40),
    ];
    let plain = composite(&gpu, &one_picture_past_its_canvas_under(|_| Vec::new()), false).0;
    for (name, chain, rim) in chains {
        let p = one_picture_past_its_canvas_under(chain);
        let (want, none) = composite(&gpu, &p, false);
        let (got, carried) = composite(&gpu, &p, true);
        assert_eq!((none, carried), (0, 1), "{name}");
        assert_ne!(want, plain, "{name}: the effects change the picture");
        let (most, differing, far) = compared(name, &got, &want);
        assert!(far <= rim, "{name}: {far} channels differ by more than a level (the largest {most})");
        assert!(differing * 20 <= want.len(), "{name}: {differing} channels differ");
    }
}

/// The shader modules and pipelines a new renderer makes for the canvas: no effect's.
const CANVAS_SHADERS: ShadersMade = ShadersMade { modules: 6, pipelines: 9 };

/// The effects' shader module and their twelve passes' pipelines.
const EFFECT_SHADERS: ShadersMade = ShadersMade { modules: 1, pipelines: 12 };

/// Each effect's pipeline is made as it is first drawn (the effects' module with the first): a
/// canvas showing no effect makes none, and the first effects a new renderer draws show what they
/// show with every pipeline made ahead, byte for byte: run in place, made smaller first (a bend
/// too), and over a group of rows at its full size. On this machine's GPU and on OpenGL (ES) where
/// it is to be had.
#[test]
fn the_effects_pipelines_made_as_first_drawn_draw_as_those_made_ahead() {
    if let Some(gpu) = gpu() {
        made_as_first_drawn_on(&gpu);
    }
    opengl_thread::on_lasting_thread(|| match Gpu::headless_on(wgpu::Backends::GL) {
        Ok(gl) => {
            gl.device.on_uncaptured_error(Arc::new(|e| panic!("GPU error on OpenGL: {e}")));
            made_as_first_drawn_on(&gl);
        }
        Err(e) => eprintln!("skipped on OpenGL: {e}"),
    });
}

fn made_as_first_drawn_on(gpu: &Gpu) {
    eprintln!("on {:?}", gpu.adapter.get_info().backend);
    let cap = render::cap(render::DEFAULT_QUALITY);
    let none = composite_with(gpu, &one_picture_under(|_| Vec::new()), (true, cap), |_| {}).3;
    assert_eq!(none, CANVAS_SHADERS, "no effect drawn");
    type Chain = fn(&mut Project) -> Vec<Effect>;
    const LEANING: [(f32, f32); 4] = [(0.05, 0.1), (-0.1, 0.02), (0.08, -0.06), (-0.03, -0.12)];
    // (in place, or made smaller within 160 and mixed back)
    let chains: [(&str, Chain, u32); 5] = [
        ("adjustments", |p| vec![adjustments(p, -0.21, 0.4, 0.12, -0.3)], cap),
        ("pixelate", |p| vec![pixelate(p, 20, (0.5, 0.5))], cap),
        ("perspective", |p| vec![perspective(p, LEANING)], cap),
        ("adjustments within 160", |p| vec![adjustments(p, -0.21, 0.4, 0.12, -0.3)], 160),
        ("pixelate then warp within 160", |p| vec![pixelate(p, 9, (0.5, 0.5)), warp(p, 0.08, false)], 160),
    ];
    // the effects' module, and the pipelines of the passes drawn: some, not all
    let some = |made: ShadersMade| {
        made.modules == CANVAS_SHADERS.modules + 1
            && made.pipelines > CANVAS_SHADERS.pipelines
            && made.pipelines < CANVAS_SHADERS.pipelines + EFFECT_SHADERS.pipelines
    };
    for (name, chain, cap) in chains {
        let p = one_picture_under(chain);
        let (first, carried, _, made) = composite_with(gpu, &p, (true, cap), |_| {});
        let (ahead, _, _, all) = composite_with(gpu, &p, (true, cap), |r| r.ready_effects(&gpu.device));
        eprintln!("{name}: {made:?} made as drawn, {all:?} made ahead");
        assert_eq!(carried, 1, "{name}");
        assert!(some(made), "{name}: {made:?}");
        assert_eq!(all, CANVAS_SHADERS + EFFECT_SHADERS, "{name}");
        assert!(first == ahead, "{name}: {} channels differ", differences(&first, &ahead).1);
    }
    let (p, group) = group_of_rows_under(|p| vec![pixelate(p, 16, (0.25, 1.0)), adjustments(p, 0.5, 0.3, 0.05, 0.25)]);
    let (first, carried, made) = scene_with(gpu, &p, (true, cap), false);
    let (ahead, _, all) = scene_with(gpu, &p, (true, cap), true);
    eprintln!("a group of rows: {made:?} made as drawn, {all:?} made ahead");
    assert_eq!(carried, vec![group]);
    assert!(some(made), "a group of rows: {made:?}");
    assert_eq!(all, CANVAS_SHADERS + EFFECT_SHADERS);
    assert!(first == ahead, "a group of rows: {} channels differ", differences(&first, &ahead).1);
}

/// The whole scene composited at frame 1 as the canvas does (its rows and their groups, a row or
/// a group under effects by its picture), effects shown: with `on_gpu` its symbol layers laid out
/// for the GPU and every layer, row and group whose effects are carried shown by its frame (none
/// of their pictures made on the processor), else everything drawn and worked on by the
/// processor. Read back, with the ids of what carried its effects.
fn scene(gpu: &Gpu, p: &Project, on_gpu: bool) -> (Vec<u8>, Vec<Id>) {
    scene_at(gpu, p, on_gpu, render::cap(render::DEFAULT_QUALITY))
}

/// As [`scene`], the effects worked on within `cap` pixels a side.
fn scene_at(gpu: &Gpu, p: &Project, on_gpu: bool, cap: u32) -> (Vec<u8>, Vec<Id>) {
    let (shown, carried, _) = scene_with(gpu, p, (on_gpu, cap), false);
    (shown, carried)
}

/// As [`scene_at`], every effect's pipeline made before the render when `ahead`, with the shader
/// modules and pipelines the renderer made.
fn scene_with(gpu: &Gpu, p: &Project, (on_gpu, cap): (bool, u32), ahead: bool) -> (Vec<u8>, Vec<Id>, ShadersMade) {
    use tooncraft_engine::layered::{clip_part, drawing_part, row_items};
    let mut p = p.clone();
    let mut pictures = SymbolPictures::of(&p.file).with_gpu(on_gpu);
    p.show_symbols(0, None, 1, &mut pictures);
    let clip = &p.scenes[0];
    let mut fx = EffectCache::default();
    fx.update(clip, 1, cap, &p.file);
    let frame_of = |id: Id| fx.nested(id).filter(|_| on_gpu);
    let effected = |id: Id, opacity: f32, blend| {
        fx.get(id).map(|pixels| {
            vec![Layered::One(FrameLayer {
                id,
                pixels,
                opacity,
                tint: None,
                transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                nearest: false,
                blend,
                nested: frame_of(id),
            })]
        })
    };
    let layers: Vec<Layered<FrameLayer<'_>>> = clip_part(
        clip,
        1,
        0..clip.layers.len(),
        |row, time| {
            if let Some(shown) = effected(row.id, row.opacity, row.blend.mode()) {
                return shown;
            }
            let Some(d) = row.drawings.iter().find(|d| d.covers(time.frame)) else { return Vec::new() };
            let local = i64::from(time.frame) - i64::from(d.start);
            let content = drawing_part(
                d,
                local,
                0..d.layers.len(),
                |l| {
                    let m = fx.world(row, l, time, local, clip.fps, true);
                    let own = fx.get(l.id);
                    let symbols = l.symbol.as_ref().and_then(|u| u.nested.as_ref()).filter(|_| own.is_none());
                    vec![Layered::One(FrameLayer {
                        id: l.id,
                        pixels: own.unwrap_or(&l.pixels),
                        opacity: l.opacity_at(local),
                        tint: None,
                        transform: [m.a, m.b, m.c, m.d, m.e, m.f],
                        nearest: false,
                        blend: l.blend.mode(),
                        nested: frame_of(l.id).or(symbols),
                    })]
                },
                |g, op| effected(g.id, op, g.blend.mode()),
            );
            row_items(row, content)
        },
        |g, op| effected(g.id, op, g.blend.mode()),
    );
    let frame =
        Frame { canvas: (p.width, p.height), paper: None, paper_infinite: false, layers, selection: None, revision: 1 };
    let (w, h) = (p.width, p.height);
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test target"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    if ahead {
        r.ready_effects(&gpu.device);
    }
    let commands = r.render(&gpu.device, &gpu.queue, &frame, &view, (w, h), [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], [0.0; 4]);
    gpu.queue.submit([commands]);
    let shown = r.read_canvas(gpu).unwrap();
    let ids = clip
        .layers
        .iter()
        .flat_map(|row| std::iter::once(row.id).chain(row.drawings.iter().flat_map(|d| d.layers.iter().map(|l| l.id))));
    let carried: Vec<Id> = ids.filter(|id| fx.nested(*id).is_some()).collect();
    if on_gpu {
        for id in &carried {
            assert!(fx.get(*id).is_some_and(Raster::is_undrawn), "a carried picture was made on the processor");
        }
        for l in clip.layers.iter().flat_map(|r| &r.drawings).flat_map(|d| &d.layers).filter(|l| l.symbol.is_some()) {
            assert!(l.pixels.is_undrawn(), "a symbol's frame was drawn on the processor");
        }
    }
    (shown, carried, r.shaders_made())
}

/// How `got` differs from `want`: the largest difference, how many channels differ, and how many
/// by more than a level.
fn compared(name: &str, got: &[u8], want: &[u8]) -> (u8, usize, usize) {
    let (most, differing) = differences(got, want);
    let far = got.iter().zip(want).filter(|(x, y)| x.abs_diff(**y) > 1).count();
    eprintln!(
        "{name}: the largest difference {most}, {differing} of {} channels differ, {far} by more than a level",
        want.len()
    );
    (most, differing, far)
}

/// A scene 320 × 240: a group of rows holding two rows, a symbol on each (one moved between
/// pixels and turned, one moved and faint), the group under `effects`; and a row outside it.
fn group_of_rows_under(effects: impl Fn(&mut Project) -> Vec<Effect>) -> (Project, Id) {
    group_of_rows_on((320, 240), effects)
}

/// As [`group_of_rows_under`], on a canvas `w` × `h`.
fn group_of_rows_on((w, h): (u32, u32), effects: impl Fn(&mut Project) -> Vec<Effect>) -> (Project, Id) {
    let mut p = Project::new("fx", w, h, 24);
    let a = pixel_layer(&mut p, painted(200, 160, 3));
    let b = pixel_layer(&mut p, painted(200, 160, 4));
    let (first, second) = (symbol(&mut p, (200, 160), vec![a]), symbol(&mut p, (200, 160), vec![b]));
    let mut g = p.new_row_group("G");
    g.effects = effects(&mut p);
    let group = g.id;
    let mut rows = vec![g];
    for (clip, at, turn, opacity) in [(first, (150.5, 110.25), 0.2, 1.0), (second, (120.0, 130.0), 0.0, 0.8)] {
        let mut row = p.new_animation_layer("Row");
        row.depth = 1;
        let mut shown = p.new_symbol_layer("Shown", clip, Vec2::new(100.0, 80.0));
        shown.transform.position = Vec2::new(at.0, at.1);
        shown.transform.rotation = turn;
        shown.opacity = opacity;
        row.drawings[0].layers = vec![shown];
        rows.push(row);
    }
    let mut outside = p.new_animation_layer("Outside");
    outside.drawings[0].layers[0].pixels = painted(w, h, 9);
    rows.push(outside);
    let scene = &mut p.scenes[0];
    scene.layers = rows;
    scene.settle_groups();
    (p, group)
}

/// A group of rows under a pixelate (and adjustments) carries them with a frame of what it holds:
/// the GPU draws that at the quality's full size over the box round what its symbols paint (found
/// there), runs the effects on it and averages the result back, as the processor does. The
/// symbols' composites placed that large are the processor's within a level, which a pixelate
/// shows a pixel of and the adjustments widen: within four levels, nearly all within one; and
/// neither the symbols nor the group's picture is made on the processor.
#[test]
fn a_group_of_rows_effects_on_the_gpu_work_at_the_full_size_as_the_processors() {
    let Some(gpu) = gpu() else { return };
    type Chain = fn(&mut Project) -> Vec<Effect>;
    let chains: [(&str, Chain); 3] = [
        ("pixelate", |p| vec![pixelate(p, 11, (0.5, 0.5))]),
        ("pixelate then adjustments", |p| vec![pixelate(p, 16, (0.25, 1.0)), adjustments(p, 0.5, 0.3, 0.05, 0.25)]),
        ("adjustments then pixelate", |p| vec![adjustments(p, -0.2, -0.4, 0.1, 0.5), pixelate(p, 7, (0.5, 0.5))]),
    ];
    let plain = scene(&gpu, &group_of_rows_under(|_| Vec::new()).0, false).0;
    for (name, chain) in chains {
        let (p, group) = group_of_rows_under(chain);
        let (want, _) = scene(&gpu, &p, false);
        let (got, carried) = scene(&gpu, &p, true);
        assert_eq!(carried, vec![group], "{name}");
        assert_ne!(want, plain, "{name}: the effects change the picture");
        let (most, differing, far) = compared(name, &got, &want);
        assert!(most <= 4, "{name}: a channel differs by {most}");
        assert!(far * 200 <= want.len(), "{name}: {far} channels differ by more than a level");
        assert!(differing * 10 <= want.len(), "{name}: {differing} channels differ");
    }
}

/// At a lower quality a group of rows under a pixelate (and adjustments) stays on the GPU as at
/// the default one: on a canvas larger than the quality's working size while what it holds fits
/// it (drawn larger, averaged back), and while what it holds is larger than that size too (drawn
/// smaller, its result mixed back to the layer's pixels as the processor's is); either within the
/// bounds the default quality keeps.
#[test]
fn a_group_of_rows_pixelate_stays_on_the_gpu_at_lower_qualities() {
    let Some(gpu) = gpu() else { return };
    let medium = render::cap(1);
    let cases =
        [("a canvas larger than the working size", (1500, 1100), medium), ("what it holds larger", (320, 240), 160)];
    for (name, size, cap) in cases {
        let (p, group) =
            group_of_rows_on(size, |p| vec![pixelate(p, 11, (0.5, 0.5)), adjustments(p, 0.5, 0.3, 0.05, 0.25)]);
        let plain = scene_at(&gpu, &group_of_rows_on(size, |_| Vec::new()).0, false, cap).0;
        let (want, _) = scene_at(&gpu, &p, false, cap);
        let (got, carried) = scene_at(&gpu, &p, true, cap);
        assert_eq!(carried, vec![group], "{name}");
        assert_ne!(want, plain, "{name}: the effects change the picture");
        let (most, differing, far) = compared(name, &got, &want);
        assert!(most <= 4, "{name}: a channel differs by {most}");
        assert!(far * 200 <= want.len(), "{name}: {far} channels differ by more than a level");
        assert!(differing * 10 <= want.len(), "{name}: {differing} channels differ");
    }
}

/// Adjustments alone on a group of rows are carried with a frame of what it holds at its own
/// pixels (the processor works on it as it is), and run over its composite there.
#[test]
fn a_group_of_rows_adjustments_on_the_gpu_are_the_processors() {
    let Some(gpu) = gpu() else { return };
    let (p, group) = group_of_rows_under(|p| vec![adjustments(p, 0.3, 0.2, -0.1, 0.4)]);
    let (want, _) = scene(&gpu, &p, false);
    let (got, carried) = scene(&gpu, &p, true);
    assert_eq!(carried, vec![group]);
    let (most, differing, far) = compared("adjustments", &got, &want);
    assert!(most <= 4, "a channel differs by {most}");
    assert!(far * 200 <= want.len(), "{far} channels differ by more than a level");
    assert!(differing * 10 <= want.len(), "{differing} channels differ");
}

/// At a lower quality, adjustments alone on a group of rows or on a row stay carried where what it
/// holds is larger than the working size: the GPU makes what its frame paints smaller as the
/// processor makes the picture (to the working size, then by the two pixels the chain keeps free),
/// runs them there and mixes the result back. The canvas shows the processor's picture within a
/// level.
#[test]
fn adjustments_on_a_group_or_a_row_larger_than_the_working_size_stay_on_the_gpu() {
    let Some(gpu) = gpu() else { return };
    let chain = |p: &mut Project| vec![adjustments(p, 0.3, 0.2, -0.1, 0.4)];
    let row = {
        let mut p = Project::new("fx", 300, 220, 24);
        let mut top = pixel_layer(&mut p, painted(300, 220, 5));
        top.transform.position = Vec2::new(14.0, -9.0);
        top.opacity = 0.6;
        let bottom = pixel_layer(&mut p, painted(300, 220, 6));
        let effects = chain(&mut p);
        let row = &mut p.scenes[0].layers[0];
        (row.drawings[0].layers, row.effects) = (vec![top, bottom], effects);
        let id = row.id;
        (p, id)
    };
    let cap = 160;
    for (name, (p, carrier)) in [("a group of rows", group_of_rows_under(chain)), ("a row", row)] {
        let (want, _) = scene_at(&gpu, &p, false, cap);
        let (got, carried) = scene_at(&gpu, &p, true, cap);
        assert_eq!(carried, vec![carrier], "{name}");
        let area = carried_area(&p, carrier).unwrap();
        assert!(area.width().max(area.height()) + 2 > cap, "{name}: {area:?} fits the working size");
        let mut plain = p.clone();
        plain.scenes[0].layers.iter_mut().for_each(|r| r.effects.clear());
        assert_ne!(want, scene_at(&gpu, &plain, false, cap).0, "{name}: the effects change the picture");
        let (most, differing, _) = compared(name, &got, &want);
        assert!(most <= 1, "{name}: a channel differs by {most}");
        assert!(differing * 10 <= want.len(), "{name}: {differing} channels differ");
    }
}

/// Adjustments alone on a pixel layer (moved between pixels and faint) are carried with a frame of
/// its picture and run on the GPU: at the default quality as it is, at a lower one (the layer
/// larger than the working size) made smaller there as the processor makes it, then mixed back.
/// The canvas shows the processor's picture within a level, and no picture is made on the
/// processor.
#[test]
fn adjustments_on_a_pixel_layer_are_carried_and_are_the_processors() {
    let Some(gpu) = gpu() else { return };
    let mut p = Project::new("fx", 300, 220, 24);
    let mut l = pixel_layer(&mut p, painted(300, 220, 8));
    l.transform.position = Vec2::new(6.5, -3.25);
    l.opacity = 0.7;
    l.effects = vec![adjustments(&mut p, 0.3, 0.2, -0.1, 0.4)];
    let id = l.id;
    p.scenes[0].layers[0].drawings[0].layers = vec![l];
    let mut plain = p.clone();
    plain.scenes[0].layers[0].drawings[0].layers[0].effects.clear();
    for cap in [render::cap(render::DEFAULT_QUALITY), 160] {
        let (want, _) = scene_at(&gpu, &p, false, cap);
        let (got, carried) = scene_at(&gpu, &p, true, cap);
        assert_eq!(carried, vec![id], "at {cap}");
        assert_ne!(want, scene_at(&gpu, &plain, false, cap).0, "at {cap}: the effects change the picture");
        let (most, differing, _) = compared(&format!("a pixel layer at {cap}"), &got, &want);
        assert!(most <= 1, "at {cap}: a channel differs by {most}");
        assert!(differing * 10 <= want.len(), "at {cap}: {differing} channels differ");
    }
}

/// A row and a group of layers under a pixelate and adjustments, holding pictures alone (one
/// moved by whole pixels, one faint): what they lay at the full size is the pictures' own pixels
/// spread, so only the effects' sums differ from the processor's: within a level.
#[test]
fn a_rows_and_a_group_of_layers_effects_on_the_gpu_are_the_processors_within_a_level() {
    let Some(gpu) = gpu() else { return };
    for on_row in [true, false] {
        let mut p = Project::new("fx", 300, 220, 24);
        let chain = vec![pixelate(&mut p, 9, (0.5, 0.5)), adjustments(&mut p, 0.4, 0.3, 0.05, 0.2)];
        let mut top = pixel_layer(&mut p, painted(300, 220, 5));
        top.transform.position = Vec2::new(14.0, -9.0);
        top.opacity = 0.6;
        let bottom = pixel_layer(&mut p, painted(300, 220, 6));
        let carrier = if on_row {
            p.scenes[0].layers[0].drawings[0].layers = vec![top, bottom];
            p.scenes[0].layers[0].effects = chain;
            p.scenes[0].layers[0].id
        } else {
            let mut g = p.new_layer_group("G");
            g.effects = chain;
            let id = g.id;
            let (mut top, mut bottom) = (top, bottom);
            (top.depth, bottom.depth) = (1, 1);
            let d = &mut p.scenes[0].layers[0].drawings[0];
            d.layers = vec![g, top, bottom];
            d.settle_groups();
            id
        };
        let (want, _) = scene(&gpu, &p, false);
        let (got, carried) = scene(&gpu, &p, true);
        assert_eq!(carried, vec![carrier], "on a row: {on_row}");
        let (most, differing, _) = compared(if on_row { "a row" } else { "a group of layers" }, &got, &want);
        assert!(most <= 1, "a channel differs by {most}");
        assert!(differing * 4 <= want.len(), "{differing} channels differ");
    }
}

/// A scene 320 × 240: a group of rows under `effects` holding a row for each of `shown` (a
/// symbol holding a picture past its canvas, see [`symbol_past_its_canvas`], placed with its top
/// left at the point given), and a row outside it.
fn group_holding_symbols_past_their_canvas(
    effects: impl Fn(&mut Project) -> Vec<Effect>,
    shown: &[(f32, f32)],
) -> (Project, Id) {
    let mut p = Project::new("fx", 320, 240, 24);
    let mut g = p.new_row_group("G");
    g.effects = effects(&mut p);
    let group = g.id;
    let mut rows = vec![g];
    for (k, &(x, y)) in shown.iter().enumerate() {
        let clip = symbol_past_its_canvas(&mut p, 3 + k as u32);
        let mut row = p.new_animation_layer("Row");
        row.depth = 1;
        let mut l = p.new_symbol_layer("Shown", clip, Vec2::ZERO);
        l.transform.position = Vec2::new(x, y);
        row.drawings[0].layers = vec![l];
        rows.push(row);
    }
    let mut outside = p.new_animation_layer("Outside");
    outside.drawings[0].layers[0].pixels = painted(320, 240, 9);
    rows.push(outside);
    let scene = &mut p.scenes[0];
    scene.layers = rows;
    scene.settle_groups();
    (p, group)
}

/// The area of the frame group `id` of `p`'s scene carries its effects with, if any.
fn carried_area(p: &Project, id: Id) -> Option<IRect> {
    let mut p = p.clone();
    p.show_symbols(0, None, 1, &mut SymbolPictures::of(&p.file).with_gpu(true));
    let mut fx = EffectCache::default();
    fx.update(&p.scenes[0], 1, render::cap(render::DEFAULT_QUALITY), &p.file);
    fx.nested(id).map(|n| n.area)
}

/// A group of rows holding a symbol whose frame reaches past its canvas carries its effects with
/// a frame of what it holds all the same. Under a pixelate (worked on at the quality's full size)
/// the box its cells are laid from is the one round what the canvas shows of it, as the
/// processor's; under adjustments alone the frame reaches past the canvas as far as the
/// processor's picture keeps what an unmoved symbol lays there (seen through a symbol showing
/// the group, moved so that part shows), and a moved one beside such a symbol leaves the group
/// the processor's (it cuts that one at the canvas).
#[test]
fn a_group_holding_a_symbol_past_its_canvas_carries_its_effects_on_the_gpu() {
    let Some(gpu) = gpu() else { return };
    type Chain = fn(&mut Project) -> Vec<Effect>;
    let chains: [(&str, Chain); 2] = [
        ("pixelate and adjustments", |p| vec![pixelate(p, 20, (0.5, 0.5)), adjustments(p, 0.3, 0.2, -0.1, 0.4)]),
        ("adjustments", |p| vec![adjustments(p, 0.3, 0.2, -0.1, 0.4)]),
    ];
    let page = IRect::new(0, 0, 320, 240);
    for (name, chain) in chains {
        // moved down and right (what lies past its canvas shows), and unmoved (it doesn't)
        for (place, at) in [("moved", (40.0, 70.0)), ("unmoved", (0.0, 0.0))] {
            let name = format!("{name}, {place}");
            let (p, group) = group_holding_symbols_past_their_canvas(chain, &[at]);
            let (want, _) = scene(&gpu, &p, false);
            let (got, carried) = scene(&gpu, &p, true);
            assert_eq!(carried, vec![group], "{name}");
            let (most, differing, far) = compared(&name, &got, &want);
            assert!(most <= 4, "{name}: a channel differs by {most}");
            assert!(far * 200 <= want.len(), "{name}: {far} channels differ by more than a level");
            assert!(differing * 10 <= want.len(), "{name}: {differing} channels differ");
            let area = carried_area(&p, group).unwrap();
            let past = area.intersect(page) != area;
            assert_eq!(past, name == "adjustments, unmoved", "{name}: {area:?}");
        }
    }
    // an unmoved symbol past the canvas beside a moved one: the processor's
    let (p, group) = group_holding_symbols_past_their_canvas(chains[1].1, &[(0.0, 0.0), (40.0, 70.0)]);
    assert_eq!(carried_area(&p, group), None);
    // what the group keeps past its canvas shows through a symbol holding it, moved
    let (mut p, _) = group_holding_symbols_past_their_canvas(chains[1].1, &[(0.0, 0.0)]);
    let rows = std::mem::take(&mut p.scenes[0].layers);
    let clip = p.new_symbol("Outer", (320, 240), 24, rows);
    let mut outer = p.new_symbol_layer("Outer", clip, Vec2::ZERO);
    outer.transform.position = Vec2::new(40.0, 70.0);
    let mut row = p.new_animation_layer("Row");
    row.drawings[0].layers = vec![outer];
    p.scenes[0].layers = vec![row];
    let plain = {
        let mut q = p.clone();
        q.symbols.iter_mut().for_each(|s| s.clip.layers.iter_mut().for_each(|r| r.effects.clear()));
        composite(&gpu, &q, false).0
    };
    // (the group carried inside the symbol's frame, with a frame reaching past the canvas)
    let mut q = p.clone();
    q.show_symbols(0, None, 1, &mut SymbolPictures::of(&p.file).with_gpu(true));
    let laid = q.scenes[0].layers[0].drawings[0].layers[0].symbol.as_ref().and_then(|u| u.nested.clone()).unwrap();
    let parts = laid.items.iter().flat_map(Layered::leaves);
    let group = parts.filter_map(|part| part.nested.as_ref()).find(|n| !n.effects.is_empty()).unwrap();
    assert!(group.area.y0 < 0, "{:?}", group.area);
    let (want, _) = composite(&gpu, &p, false);
    let (got, _) = composite(&gpu, &p, true);
    assert_ne!(want, plain, "through a symbol: the effects change the picture");
    let (most, differing, far) = compared("through a symbol", &got, &want);
    assert!(most <= 4, "through a symbol: a channel differs by {most}");
    assert!(far * 200 <= want.len(), "through a symbol: {far} channels differ by more than a level");
    assert!(differing * 10 <= want.len(), "through a symbol: {differing} channels differ");
}
