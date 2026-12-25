//! Small pictures: a layer's for the Layers panel (what it holds in its own space, a group's what
//! its layers show, cropped to the box round it and fitted whole into the place, centred), and
//! those along the timeline's cells (a drawing's or a group of rows' content at a frame, cropped
//! to the box round it and fitted into [`CELL_PICTURE`]). Each pixel the average of a few samples
//! of the canvas under it; masks and blend modes laid as they show. Premultiplied RGBA.

use std::hash::{Hash, Hasher};

use crate::geom::Affine;
use crate::groups;
use crate::layered::{Layered, colour_over, drawing_items};
use crate::nested::Nested;
use crate::project::{Clip, Drawing, DrawingLayer, Id, Project};
use crate::raster::Raster;
use crate::transform::back_map;

/// Where a layer shows on its drawing's first frame.
fn first_frame_map(layer: &DrawingLayer) -> crate::geom::Affine {
    layer.matrix_at(0, 1, false)
}

/// Changes whenever what the drawing's thumbnail shows changes: its layers, their visibility and
/// opacity, and their pixels.
pub fn version(drawing: &Drawing) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for layer in &drawing.layers {
        layer_version(layer).hash(&mut h);
    }
    h.finish()
}

/// Changes whenever the layer's picture, visibility, opacity, masking, blend mode, transform or
/// keys change.
pub fn layer_version(layer: &DrawingLayer) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (layer.id, layer.visible, layer.opacity.to_bits(), layer.depth, layer.is_group()).hash(&mut h);
    let m = layer.masking;
    (m.clipped, m.hidden, m.inverted, layer.blend.raw()).hash(&mut h);
    let m = first_frame_map(layer);
    [m.a, m.b, m.c, m.d, m.e, m.f].map(f32::to_bits).hash(&mut h);
    // its keys (and its groups') change it further on in its drawing
    if !layer.keyframes.is_empty() || layer.groups.iter().any(|g| !g.keyframes.is_empty()) {
        format!("{:?}{:?}", layer.keyframes, layer.groups).hash(&mut h);
    }
    // its pixels by their stamp: one number, however many tiles (the timeline asks for every
    // drawing's on each frame played); a symbol's picture drawn only when read, by its frame laid
    // out until it is
    let p = &layer.pixels;
    (p.width(), p.height(), p.stamp(), p.is_undrawn()).hash(&mut h);
    crate::nested::of(layer).map(|n| n.key).hash(&mut h);
    h.finish()
}

/// Changes whenever layer `layer`'s own picture (see [`render_layer`]) does: with its pixels and the
/// frame its symbol shows, and with nothing that only places it or lays it over the others (its
/// transform, opacity, eye, masking and keys), so moving a layer makes no thumbnail again.
pub fn picture_version(layer: &DrawingLayer) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let p = &layer.pixels;
    (layer.id, layer.is_group(), p.width(), p.height(), p.stamp(), p.is_undrawn()).hash(&mut h);
    crate::nested::of(layer).map(|n| n.key).hash(&mut h);
    layer.symbol.as_ref().and_then(|u| u.framed).hash(&mut h);
    h.finish()
}

/// A layer ready to look many points up in: the pictures it reads with their tiles taken once (a
/// symbol's frame of many packed pictures otherwise finds them again at each point).
struct Look {
    pixels: Raster,
    nested: Option<Nested>,
    back: Option<Affine>,
    opacity: f32,
    mode: crate::brush::BlendMode,
}

impl Look {
    fn of(l: &DrawingLayer, back: Option<Affine>, opacity: f32) -> Look {
        let (pixels, nested) = crate::nested::for_lookups(&l.pixels, crate::nested::of(l));
        Look { pixels, nested, back, opacity, mode: l.blend.mode() }
    }
}

/// What the drawing's layers show laid together (a group's thumbnail: what it holds, as if alone),
/// each where it lies on its first frame: the box round it cropped and fitted whole into `width` ×
/// `height` pixels (at least one each way), centred, clear round it; masks and blend modes laid as
/// they show.
pub fn render(drawing: &Drawing, width: u32, height: u32) -> Vec<u8> {
    let items = drawing_items(drawing, 0, |l| {
        if l.opacity > 0.0 { vec![Layered::One((l, back_map(first_frame_map(l))))] } else { Vec::new() }
    });
    let mut bounds = None;
    take_in_layers(&mut bounds, drawing, 0, first_frame_map);
    let looks: Vec<Layered<Look>> = items
        .iter()
        .map(|i| i.map(&mut |&(l, back): &(&DrawingLayer, Option<Affine>)| Look::of(l, back, l.opacity)))
        .collect();
    render_items(&looks, bounds, width, height)
}

/// One layer's picture, whether it shows or not, unmasked, in its own space (its transform left
/// out): the box round what it holds cropped and fitted whole into `width` × `height`, centred,
/// clear round it, wherever it lies on the canvas (the Layers panel's thumbnail).
pub fn render_layer(layer: &DrawingLayer, width: u32, height: u32) -> Vec<u8> {
    let b = crate::nested::shown_bounds(layer);
    let bounds = (!b.is_empty()).then_some([b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32]);
    render_items(&[Layered::One(Look::of(layer, None, 1.0))], bounds, width, height)
}

/// `items` (bottom first) composited, the box `bounds` (canvas units) fitted whole into `width` ×
/// `height` pixels; clear without one.
fn render_items(items: &[Layered<Look>], bounds: Option<[f32; 4]>, width: u32, height: u32) -> Vec<u8> {
    let bounds = bounds.filter(|[x0, y0, x1, y1]| !items.is_empty() && x1 > x0 && y1 > y0);
    covering(bounds.map(|b| fitting(b, width, height)), width, height, |cx, cy| {
        colour_over([0.0; 4], items, &|l: &Look| {
            let c = crate::nested::colour_under(&l.pixels, l.nested.as_ref(), l.back, cx, cy);
            (c.map(|v| v * l.opacity), l.mode)
        })
    })
}

/// The box `[x0, y0, x1, y1]` grown on its short side to the shape of a `width` × `height` picture,
/// about its middle: covering the picture with it fits the box whole, centred.
fn fitting([x0, y0, x1, y1]: [f32; 4], width: u32, height: u32) -> [f32; 4] {
    let (w, h) = (width.clamp(1, 1024) as f32, height.clamp(1, 1024) as f32);
    let (bw, bh) = (x1 - x0, y1 - y0);
    let (fw, fh) = if bw * h > bh * w { (bw, bw * h / w) } else { (bh * w / h, bh) };
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    [cx - fw / 2.0, cy - fh / 2.0, cx + fw / 2.0, cy + fh / 2.0]
}

/// A picture `width` × `height` pixels (at least one, at most 1024 each way) of the part `source`
/// of the canvas (`[x0, y0, x1, y1]`) scaled to cover it, centred, its overflow cut off: each pixel
/// the average of a few samples of `colour` (premultiplied, 0..1) at canvas points under it. Clear
/// with no source.
fn covering(source: Option<[f32; 4]>, width: u32, height: u32, colour: impl Fn(f32, f32) -> [f32; 4]) -> Vec<u8> {
    let (w, h) = (width.clamp(1, 1024), height.clamp(1, 1024));
    let mut out = vec![0u8; (w * h * 4) as usize];
    let Some([x0, y0, x1, y1]) = source else { return out };
    let (cw, ch) = (x1 - x0, y1 - y0);
    let scale = (w as f32 / cw).max(h as f32 / ch);
    if !(cw > 0.0 && ch > 0.0 && scale.is_finite()) {
        return out;
    }
    let (ox, oy) = (x0 + (cw - w as f32 / scale) / 2.0, y0 + (ch - h as f32 / scale) / 2.0);
    // samples across each output pixel: enough to see thin lines, at most four by four
    let n = (1.0 / scale).ceil().clamp(1.0, 4.0) as u32;
    let step = 1.0 / (scale * n as f32);
    for (i, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i as u32 % w) as f32, (i as u32 / w) as f32);
        let mut sum = [0.0f32; 4];
        for sy in 0..n {
            for sx in 0..n {
                let cx = ox + x / scale + (sx as f32 + 0.5) * step;
                let cy = oy + y / scale + (sy as f32 + 0.5) * step;
                if cx < x0 || cy < y0 {
                    continue;
                }
                for (a, c) in sum.iter_mut().zip(colour(cx, cy)) {
                    *a += c;
                }
            }
        }
        let count = (n * n) as f32;
        for (p, v) in px.iter_mut().zip(sum) {
            *p = (v / count * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// The largest picture along a timeline cell (a drawing's or a group of rows' content): its box
/// fitted into this many pixels.
pub const CELL_PICTURE: (u32, u32) = (180, 100);

/// What `colour` shows inside `bounds` (canvas units, `[x0, y0, x1, y1]`) scaled up or down to
/// fit [`CELL_PICTURE`], its shape kept (whole pixels): its width, height and premultiplied RGBA.
/// None when the box is empty.
fn cropped(bounds: [f32; 4], colour: impl Fn(f32, f32) -> [f32; 4]) -> Option<(u32, u32, Vec<u8>)> {
    let [x0, y0, x1, y1] = bounds;
    let (bw, bh) = (x1 - x0, y1 - y0);
    let scale = (CELL_PICTURE.0 as f32 / bw).min(CELL_PICTURE.1 as f32 / bh);
    if !(bw > 0.0 && bh > 0.0 && scale.is_finite()) {
        return None;
    }
    let (w, h) = ((bw * scale) as u32, (bh * scale) as u32);
    if w == 0 || h == 0 {
        return None;
    }
    Some((w, h, covering(Some(bounds), w, h, colour)))
}

/// Takes into `b` the box round what drawing `d`'s layers show `local` frames into it, each where
/// `map` puts it: every layer that shows there (its groups too, at some opacity) with something
/// drawn.
fn take_in_layers(b: &mut Option<[f32; 4]>, d: &Drawing, local: i64, map: impl Fn(&DrawingLayer) -> Affine) {
    for (i, l) in d.layers.iter().enumerate() {
        let hidden = groups::hidden_by(&d.layers, i, |l| !l.visible) || groups::guided(&d.layers, i);
        if l.is_group() || l.opacity_at(local) <= 0.0 || hidden {
            continue;
        }
        let painted = crate::nested::shown_bounds(l);
        crate::project::take_in(b, map(l), painted);
    }
}

/// The last frame (from 0 at its first) on which any of drawing `d`'s layers (or groups of layers)
/// has a key that moves it in its cell's pictures: past it nothing in them moves. 0 with no such
/// keys. A symbol layer's Time keys aren't among them: each picture shows the symbol at the frame
/// the scene is on. (They were: a mouth keyed to another of its markers every few frames had a
/// picture made for each place along its cell, all the same, at every frame scrubbed to.)
fn last_key(d: &Drawing) -> i64 {
    let keys = d.layers.iter().flat_map(|l| {
        let moves = |c: &&crate::keyframes::Channel| l.symbol.is_none() || c.id != crate::symbol::TIME;
        l.keyframes.channels.iter().filter(moves).flat_map(|c| &c.keys)
    });
    keys.map(|k| k.frame).max().unwrap_or(0).max(0)
}

/// The frame of drawing `d` (from 0 at its first) from which its cell's pictures hold: its last
/// key (0 for a drawing without keys), [`u32::MAX`] for one past what a frame counts.
pub fn held_from(d: &Drawing) -> u32 {
    u32::try_from(last_key(d)).unwrap_or(u32::MAX)
}

/// The frame of drawing `d` (from 0 at its first) whose picture its cell shows for its frame
/// `local`: held at its last key, so a drawing without keys shows one picture all along.
pub fn picture_frame(d: &Drawing, local: u32) -> u32 {
    local.min(held_from(d))
}

/// The box round what drawing `d` shows `local` frames into it, on its canvas (each layer where
/// its own transform puts it there); none when nothing is drawn.
pub fn drawing_bounds(d: &Drawing, local: u32) -> Option<[f32; 4]> {
    let local = i64::from(local);
    let mut b = None;
    take_in_layers(&mut b, d, local, |l| l.matrix_at(local, 1, false));
    b.filter(|[x0, y0, x1, y1]| x1 > x0 && y1 > y0)
}

/// What drawing `d` shows `local` frames into it (each layer where its own transform puts it, at
/// its opacity there, masks and blend modes laid as they show), cropped to the box round it and
/// scaled up or down to fit [`CELL_PICTURE`]: its width, height and premultiplied RGBA. None when
/// nothing of it shows.
pub fn drawing_picture(d: &Drawing, local: u32) -> Option<(u32, u32, Vec<u8>)> {
    let bounds = drawing_bounds(d, local)?;
    let local = i64::from(local);
    let items = drawing_items(d, local, |l| {
        let strength = l.opacity_at(local);
        let back = back_map(l.matrix_at(local, 1, false));
        if strength > 0.0 { vec![Layered::One((l, back, strength))] } else { Vec::new() }
    });
    cropped(bounds, |cx, cy| {
        colour_over([0.0; 4], &items, &|&(l, back, strength): &(&DrawingLayer, Option<Affine>, f32)| {
            let c = crate::nested::colour_under(&l.pixels, crate::nested::of(l), back, cx, cy);
            (c.map(|v| v * strength), l.blend.mode())
        })
    })
}

/// The box round what the rows inside group of rows `g` of `clip` show at scene frame `frame`, on
/// the canvas (`[x0, y0, x1, y1]`, the groups' transforms applied): every visible layer of every
/// showing row's drawing there; none when nothing is drawn.
pub fn group_bounds(clip: &Clip, g: usize, frame: u32) -> Option<[f32; 4]> {
    let end = groups::block_end(&clip.layers, g);
    clip.layers.get(g).filter(|r| r.is_group())?;
    // a hidden group (or one inside a hidden group) shows nothing
    let mut at = Some(g);
    while let Some(k) = at {
        if !clip.layers.get(k).is_some_and(|r| r.visible) {
            return None;
        }
        at = groups::parent(&clip.layers, k);
    }
    let times = clip.row_times(frame);
    let mut b = None;
    for k in g + 1..end {
        let (Some(row), Some(Some(time))) = (clip.layers.get(k), times.get(k)) else { continue };
        if row.is_group() || !row.visible || !row.shows_on(time.frame) || groups::guided(&clip.layers, k) {
            continue;
        }
        let Some(d) = row.drawing_at(time.frame).and_then(|j| row.drawings.get(j)) else { continue };
        let local = i64::from(time.frame) - i64::from(d.start);
        take_in_layers(&mut b, d, local, |l| row.world_at(l, time, local, clip.fps, false));
    }
    b.filter(|[x0, y0, x1, y1]| x1 > x0 && y1 > y0)
}

/// What group of rows `g` of `clip` shows at scene frame `frame` (the rows inside it as they show
/// there, its loop played, laid as the groups round them lay them), cropped to the box round it and
/// scaled up or down to fit [`CELL_PICTURE`]: its width, height and premultiplied RGBA. None when
/// nothing of it shows there (or `g` isn't a group of rows).
pub fn group_picture(clip: &Clip, g: usize, frame: u32) -> Option<(u32, u32, Vec<u8>)> {
    let bounds = group_bounds(clip, g, frame)?;
    let end = groups::block_end(&clip.layers, g);
    let inside: std::collections::HashSet<u64> =
        clip.layers.get(g + 1..end).unwrap_or_default().iter().map(|r| r.id).collect();
    let stack = crate::layered::frame_stack_of(clip, frame, None, false, |r| inside.contains(&r.id));
    cropped(bounds, |cx, cy| crate::layered::colour_at(&stack, [0.0; 4], cx, cy))
}

/// Changes whenever what group of rows `g` of `clip` shows at any frame changes: what is in it,
/// each row's switches, transform, keys and mode, and each drawing's frames and picture.
pub fn group_version(clip: &Clip, g: usize) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let end = groups::block_end(&clip.layers, g);
    for r in clip.layers.get(g..end).unwrap_or_default() {
        (r.id, r.visible, r.opacity.to_bits(), r.depth, r.blend.raw()).hash(&mut h);
        format!("{:?}{:?}{:?}{:?}", r.group, r.transform, r.keyframes, r.masking).hash(&mut h);
        for d in &r.drawings {
            (d.id, d.start, d.length, version(d)).hash(&mut h);
        }
    }
    h.finish()
}

/// Changes whenever what any frame of `clip` (of `project`) shows may change: its paper, its rows
/// (their switches, transforms, keys, effects, masks, cameras and hierarchy), their drawings and
/// the layers in them, and the clips its symbol layers show, in turn. Not with the frame shown, nor
/// with anything outside the clip (the pictures the project gives its symbol layers as it plays
/// are left out: the clips they show count instead).
pub fn clip_version(project: &Project, clip: &Clip) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    hash_clip(project, clip, &mut h, &mut Vec::new());
    h.finish()
}

fn hash_clip(project: &Project, clip: &Clip, h: &mut impl Hasher, seen: &mut Vec<Id>) {
    // a clip shown more than once (or inside itself) counts once
    if seen.contains(&clip.id) {
        return;
    }
    seen.push(clip.id);
    (clip.id, clip.fps, clip.background_visible, clip.background_infinite, clip.background_in_symbols).hash(h);
    format!("{:?}{:?}{:?}", clip.background, clip.paper, clip.hierarchy).hash(h);
    for r in &clip.layers {
        (r.id, r.visible, r.opacity.to_bits(), r.depth, r.blend.raw(), r.drawings.len()).hash(h);
        format!(
            "{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}",
            r.group,
            r.transform,
            r.keyframes,
            r.masking,
            r.effects,
            r.groups,
            r.camera,
            r.video,
            r.parallax,
            r.transform_layer
        )
        .hash(h);
        for d in &r.drawings {
            (d.id, d.start, d.length).hash(h);
            for l in &d.layers {
                let Some(u) = &l.symbol else {
                    layer_version(l).hash(h);
                    format!("{:?}", l.effects).hash(h);
                    // a path's or a text's own content (what each drew last, and for which frame,
                    // is left out: its pixels count)
                    if let Some(a) = &l.path {
                        format!("{:?}{:?}{:?}", a.shape, a.corners, (a.start_trim, a.end_trim)).hash(h);
                    }
                    if let Some(t) = &l.text {
                        format!("{:?}{:?}{:?}{:?}{:?}{:?}", t.text, t.colour, t.stroke_colour, t.align, t.font, t.wrap)
                            .hash(h);
                        [t.stroke_width, t.size, t.line_spacing, t.letter_spacing, t.end_trim, t.width]
                            .map(f32::to_bits)
                            .hash(h);
                    }
                    continue;
                };
                // a symbol layer: how it shows its clip, and that clip (its picture is the project's
                // to give, frame by frame)
                (l.id, l.visible, l.opacity.to_bits(), l.depth, l.blend.raw(), u.clip, u.time, u.own_rate, u.looping)
                    .hash(h);
                format!(
                    "{:?}{:?}{:?}{:?}{:?}{:?}{:?}",
                    u.mode, u.framed, l.keyframes, l.groups, l.masking, l.transform, l.effects
                )
                .hash(h);
                if let Some(s) = project.symbol(u.clip) {
                    (s.width, s.height).hash(h);
                    hash_clip(project, &s.clip, h, seen);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Project;
    use crate::raster::TILE;

    /// A symbol layer keyed to another of its clip's frames every few frames, as picking its markers
    /// keys it, moves nothing in its cell's pictures (they show the symbol where the scene is): one
    /// picture holds all along the cell, the same as each place's own. Keys that move the layer
    /// still count.
    #[test]
    fn a_symbols_time_keys_make_no_picture_of_their_own() {
        use crate::easing::Easing;
        use crate::keyframes::{FLOAT, INT, KeyValue, ROTATION};
        let mut p = Project::new("t", 200, 100, 24);
        let mut inner = p.new_animation_layer("Mouths");
        inner.drawings = (1..=14)
            .map(|f| {
                let mut d = p.new_drawing(f, 1);
                d.layers[0].pixels.paste(60, 20, 10 + 4 * f, 20, &[255; 4].repeat(((10 + 4 * f) * 20) as usize));
                d
            })
            .collect();
        let clip = p.new_symbol("Mouth", (200, 100), 24, vec![inner]);
        let mut l = p.new_symbol_layer("Mouth", clip, crate::geom::Vec2::new(100.0, 50.0));
        for k in 0..32i64 {
            let time = l.keyframes.channel_mut(crate::symbol::TIME, INT).unwrap();
            time.set(3 * k, KeyValue::Int(1 + 5 * k % 14), &Easing::default());
        }
        let row = &mut p.scenes[0].layers[0];
        row.drawings[0].length = 96;
        row.drawings[0].layers = vec![l];
        p.show_symbols(0, None, 40, &mut crate::symbol::SymbolPictures::default().with_gpu(true));
        let d = p.scenes[0].layers[0].drawings[0].clone();
        assert_eq!(held_from(&d), 0, "its Time keys alone");
        let first = drawing_picture(&d, 0).unwrap();
        assert!(first.2.iter().any(|v| *v > 0), "the mouth shows");
        for f in [1, 30, 93, 95] {
            assert_eq!(drawing_picture(&d, f), Some(first.clone()), "frame {f}");
            assert_eq!(picture_frame(&d, f), 0);
        }
        // turned by keys: its pictures move as far as those go
        let mut d = d;
        let turn = d.layers[0].keyframes.channel_mut(ROTATION, FLOAT).unwrap();
        turn.set(0, KeyValue::Float(0.0), &Easing::default());
        turn.set(24, KeyValue::Float(30.0), &Easing::default());
        assert_eq!(held_from(&d), 24);
        assert_ne!(drawing_picture(&d, 12), drawing_picture(&d, 0));
    }

    /// A symbol layer whose frame lays many packed pictures (a rig's parts, as a project's file holds
    /// them) has the thumbnail it had when each point found every picture's tiles again, sooner.
    #[test]
    fn a_rigs_thumbnail_is_the_same_looked_up_through_pictures_taken_once() {
        use crate::raster::PackedSource;
        use crate::texture::{Texture, encode};
        use std::sync::Arc;
        let mut p = Project::new("t", 1920, 1080, 24);
        let mut inner = p.new_animation_layer("Parts");
        let mut d = p.new_drawing(1, 1);
        d.layers = (0..24u32)
            .map(|k| {
                let mut l = p.new_drawing_layer(&format!("part {k}"));
                let (w, h) = (400u32, 300u32);
                let pixels =
                    (0..w * h).flat_map(|i| [(i % 200) as u8, (k * 9) as u8, 40, 200 + (k % 50) as u8]).collect();
                let bytes = encode(&Texture { width: w as u16, height: h as u16, pixels }).unwrap();
                let source = PackedSource { bytes: Arc::new(bytes), at: (60 * k as i32, 30 * k as i32), area: (w, h) };
                l.pixels = Raster::packed(1920, 1080, source);
                l
            })
            .collect();
        inner.drawings = vec![d];
        let clip = p.new_symbol("Rig", (1920, 1080), 24, vec![inner]);
        let l = p.new_symbol_layer("Rig", clip, crate::geom::Vec2::new(960.0, 540.0));
        p.scenes[0].layers[0].drawings[0].layers = vec![l];
        p.show_symbols(0, None, 1, &mut crate::symbol::SymbolPictures::default().with_gpu(true));
        let l = p.scenes[0].layers[0].drawings[0].layers[0].clone();
        assert!(l.pixels.is_undrawn() && crate::nested::of(&l).is_some(), "laid out, not drawn");
        let started = std::time::Instant::now();
        let now = render_layer(&l, 100, 100);
        let took = started.elapsed();
        // as it was: each point looked up in the layer's own pictures
        let started = std::time::Instant::now();
        let b = crate::nested::shown_bounds(&l);
        let b = fitting([b.x0, b.y0, b.x1, b.y1].map(|v| v as f32), 100, 100);
        let before = covering(Some(b), 100, 100, |x, y| {
            colour_over([0.0; 4], &[Layered::One(&l)], &|l: &&DrawingLayer| {
                (crate::nested::colour_under(&l.pixels, crate::nested::of(l), None, x, y), l.blend.mode())
            })
        });
        println!("a rig of 24 packed parts at 100 px: {took:?}, each point finding its tiles {:?}", started.elapsed());
        assert!(now.iter().any(|v| *v > 0));
        assert!(now == before, "the same picture");
    }

    /// A layer's own picture changes with its pixels, not with where or how it is laid.
    #[test]
    fn a_layers_picture_version_follows_its_pixels_alone() {
        let mut p = Project::new("t", 200, 100, 24);
        let mut l = p.new_drawing(1, 1).layers[0].clone();
        l.pixels.paste(20, 20, 40, 30, &[9, 9, 9, 255].repeat(40 * 30));
        let (was, laid, shown) = (picture_version(&l), layer_version(&l), render_layer(&l, 40, 40));
        l.visible = false;
        l.opacity = 0.4;
        l.masking.clipped = true;
        l.transform.position = crate::geom::Vec2::new(31.0, -8.0);
        assert_ne!(layer_version(&l), laid);
        assert_eq!((picture_version(&l), render_layer(&l, 40, 40)), (was, shown.clone()));
        l.pixels.paste(20, 20, 20, 30, &[200, 9, 9, 255].repeat(20 * 30));
        assert_ne!(picture_version(&l), was);
        assert_ne!(render_layer(&l, 40, 40), shown);
    }

    #[test]
    fn a_drawings_thumbnail_is_what_it_shows_cropped_fitted_and_follows_changes() {
        let mut p = Project::new("t", 200, 100, 24);
        let mut d = p.new_drawing(1, 1);
        let blank = version(&d);
        assert!(render(&d, 40, 25).iter().all(|v| *v == 0));
        // paint the left half black
        for ty in 0..2 {
            let tile = d.layers[0].pixels.tile_mut(0, ty).unwrap();
            for px in tile.px.as_chunks_mut::<4>().0 {
                px.copy_from_slice(&[0, 0, 0, 255]);
            }
            let tile = d.layers[0].pixels.tile_mut(1, ty).unwrap();
            for (i, px) in tile.px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                if (i as u32 % TILE) < 36 {
                    px.copy_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
        assert_ne!(version(&d), blank);
        // the 100 x 100 painted fitted whole into 40 x 25: 25 x 25 in the middle (7.5 to 32.5)
        let t = render(&d, 40, 25);
        assert_eq!(t.len(), 40 * 25 * 4);
        let at = |x: usize, y: usize| t[(y * 40 + x) * 4 + 3];
        assert_eq!((at(0, 12), at(6, 12), at(8, 12), at(31, 12), at(33, 12), at(39, 12)), (0, 0, 255, 255, 0, 0));
        assert!(at(20, 0) == 255 && at(20, 24) == 255);
        d.layers[0].visible = false;
        assert!(render(&d, 40, 25).iter().all(|v| *v == 0));
    }

    #[test]
    fn a_layers_thumbnail_shows_what_it_holds_whole_wherever_it_lies_on_the_canvas() {
        // a 1920 x 1080 canvas, a ball near its left edge (as the demo's first pose): covering the
        // thumbnail with the canvas's middle left it out, so the thumbnail showed nothing
        let mut p = Project::new("t", 1920, 1080, 24);
        let mut d = p.new_drawing(1, 1);
        d.layers[0].pixels.paste(240, 600, 180, 120, &[200, 60, 40, 255].repeat(180 * 120));
        let t = render_layer(&d.layers[0], 40, 40);
        let alpha = |t: &[u8], x: usize, y: usize| t[(y * 40 + x) * 4 + 3];
        // 180 x 120 fitted into 40 x 40: 40 across, 26.7 down from 6.7
        assert_eq!((alpha(&t, 0, 20), alpha(&t, 39, 20), alpha(&t, 20, 8), alpha(&t, 20, 31)), (255, 255, 255, 255));
        assert_eq!((alpha(&t, 20, 5), alpha(&t, 20, 34)), (0, 0));
        assert_eq!(&t[(20 * 40 + 20) * 4..(20 * 40 + 20) * 4 + 4], &[200, 60, 40, 255]);
        // in its own space: moved, turned or scaled, the same thumbnail
        let mut moved = d.layers[0].clone();
        moved.transform.position = crate::geom::Vec2::new(900.0, -300.0);
        moved.transform.scale = crate::geom::Vec2::new(0.25, 0.25);
        assert_eq!(render_layer(&moved, 40, 40), t);
        // a group's: what it holds where each lies, fitted (here the ball and a mark to its right)
        let mut g = p.new_drawing(1, 1);
        g.layers[0].pixels.paste(240, 600, 180, 120, &[200, 60, 40, 255].repeat(180 * 120));
        g.layers[0].pixels.paste(1600, 600, 20, 120, &[0, 0, 255, 255].repeat(20 * 120));
        let t = render(&g, 40, 40);
        // 240..1620 across (1380) fitted into 40: the ball at the left, the mark at the right
        assert!(alpha(&t, 1, 20) == 255 && alpha(&t, 39, 20) > 0 && alpha(&t, 20, 20) == 0);
        assert!(render_layer(&p.new_drawing_layer("empty"), 40, 40).iter().all(|v| *v == 0));
    }

    #[test]
    fn a_drawing_s_thumbnail_shows_its_masks_and_a_layer_s_its_own_pixels() {
        let mut p = Project::new("t", 100, 100, 24);
        let mut d = p.new_drawing(1, 1);
        let top = p.new_drawing_layer("top");
        d.layers.insert(0, top);
        // the base: the left half; the top layer: everything, masked by it
        d.layers[1].pixels.paste(0, 0, 50, 100, &[0, 0, 0, 255].repeat(50 * 100));
        d.layers[0].pixels.paste(0, 0, 100, 100, &[255, 0, 0, 255].repeat(100 * 100));
        let before = version(&d);
        d.layers[0].masking.clipped = true;
        assert_ne!(version(&d), before);
        let t = render(&d, 10, 10);
        let at = |t: &[u8], x: usize| t[(5 * 10 + x) * 4..(5 * 10 + x) * 4 + 4].to_vec();
        assert_eq!(at(&t, 2), vec![255, 0, 0, 255]);
        assert_eq!(at(&t, 7), vec![0, 0, 0, 0]);
        // the layer's own thumbnail: all of it
        assert_eq!(at(&render_layer(&d.layers[0], 10, 10), 7), vec![255, 0, 0, 255]);
    }

    #[test]
    fn a_groups_picture_is_its_content_at_the_frame_looped_cropped_and_fitted() {
        use crate::groups::Group;
        use crate::playback::LoopMode;
        let mut p = Project::new("t", 200, 100, 24);
        let mut scene = p.scenes[0].clone();
        // a group (frames 1 to 6, round and round) holding a row of two drawings: a black block
        // 20 x 10 at (10, 10) on frame 1, a red one 10 x 10 at (100, 50) on frame 2
        let mut g = p.new_row_group("G");
        g.group = Some(Group { end: Some(6), looping: Some(LoopMode::Normal), ..Group::default() });
        let mut row = p.new_animation_layer("R");
        row.depth = 1;
        row.drawings[0].layers[0].pixels.paste(10, 10, 20, 10, &[0, 0, 0, 255].repeat(200));
        let mut red = p.new_drawing(2, 1);
        red.layers[0].pixels.paste(100, 50, 10, 10, &[255, 0, 0, 255].repeat(100));
        row.drawings.push(red);
        // a row outside the group, painted blue all over, isn't in its picture
        let mut other = p.new_animation_layer("O");
        other.drawings[0].layers[0].pixels.paste(0, 0, 200, 100, &[0, 0, 255, 255].repeat(200 * 100));
        scene.layers = vec![g, row, other];
        scene.settle_groups();
        // frame 1: the black block alone, 2:1 fitted into 180 x 100: 180 x 90, all black
        let (w, h, px) = group_picture(&scene, 0, 1).unwrap();
        assert_eq!((w, h), (180, 90));
        assert!(px.as_chunks::<4>().0.iter().all(|p| *p == [0, 0, 0, 255]));
        // frame 2: the red square, 100 x 100
        let (w, h, px) = group_picture(&scene, 0, 2).unwrap();
        assert_eq!((w, h, px[..4].to_vec()), (100, 100, vec![255, 0, 0, 255]));
        // past its content (two frames) it starts over; past its last frame nothing
        assert_eq!(group_picture(&scene, 0, 3).map(|(w, h, _)| (w, h)), Some((180, 90)));
        assert!(group_picture(&scene, 0, 7).is_none());
        // the group moved: the same picture (cropped to where it lies)
        scene.layers[0].transform.position = crate::geom::Vec2::new(30.0, 5.0);
        scene.settle_groups();
        assert_eq!(group_picture(&scene, 0, 1).map(|(w, h, _)| (w, h)), Some((180, 90)));
        // hidden, or not a group: nothing
        assert!(group_picture(&scene, 1, 1).is_none());
        scene.layers[0].visible = false;
        assert!(group_picture(&scene, 0, 1).is_none());
        // the version follows what is in it, not what is beside it
        let before = group_version(&scene, 0);
        scene.layers[1].drawings[1].layers[0].pixels.paste(0, 0, 10, 10, &[0, 255, 0, 255].repeat(100));
        assert_ne!(group_version(&scene, 0), before);
        let before = group_version(&scene, 0);
        scene.layers[2].visible = false;
        assert_eq!(group_version(&scene, 0), before);
    }

    /// Every pixel of a picture.
    fn pixels(px: &[u8]) -> &[[u8; 4]] {
        px.as_chunks::<4>().0
    }

    #[test]
    fn a_drawings_picture_is_cropped_to_what_it_shows_and_fitted() {
        let mut p = Project::new("t", 200, 100, 24);
        let mut d = p.new_drawing(1, 1);
        assert!(drawing_picture(&d, 0).is_none());
        // a black block 20 x 10 in the corner: scaled up to 180 x 90, all of it black (not the
        // canvas shrunk with the block a speck in it)
        d.layers[0].pixels.paste(170, 80, 20, 10, &[0, 0, 0, 255].repeat(200));
        assert_eq!(drawing_bounds(&d, 0), Some([170.0, 80.0, 190.0, 90.0]));
        let (w, h, px) = drawing_picture(&d, 0).unwrap();
        assert_eq!((w, h), (180, 90));
        assert!(pixels(&px).iter().all(|p| *p == [0, 0, 0, 255]));
        // a dot 2 x 2: a square 100 x 100
        let mut dot = p.new_drawing(1, 1);
        dot.layers[0].pixels.paste(5, 5, 2, 2, &[255, 0, 0, 255].repeat(4));
        let (w, h, px) = drawing_picture(&dot, 0).unwrap();
        assert_eq!((w, h), (100, 100));
        assert!(pixels(&px).iter().all(|p| *p == [255, 0, 0, 255]));
        // a second layer far off widens the box: the block now at the right, the rest clear
        let mut far = p.new_drawing_layer("far");
        far.pixels.paste(10, 0, 10, 10, &[0, 0, 255, 255].repeat(100));
        d.layers.insert(0, far);
        assert_eq!(drawing_bounds(&d, 0), Some([10.0, 0.0, 190.0, 90.0]));
        let (w, h, px) = drawing_picture(&d, 0).unwrap();
        assert_eq!((w, h), (180, 90));
        assert_eq!(px[..4], [0, 0, 255, 255]);
        assert_eq!(pixels(&px)[(w * h - 1) as usize], [0, 0, 0, 255]);
        assert_eq!(pixels(&px)[(w * 40 + 90) as usize], [0, 0, 0, 0]);
        // hidden, in a hidden group or at no opacity, a layer adds nothing to the box
        d.layers[0].visible = false;
        assert_eq!(drawing_bounds(&d, 0), Some([170.0, 80.0, 190.0, 90.0]));
        d.layers[0].visible = true;
        d.layers[0].opacity = 0.0;
        assert_eq!(drawing_bounds(&d, 0), Some([170.0, 80.0, 190.0, 90.0]));
        d.layers[0].opacity = 1.0;
        let mut g = p.new_layer_group("G");
        g.visible = false;
        d.layers.insert(0, g);
        d.layers[1].depth = 1;
        d.settle_groups();
        assert_eq!(drawing_bounds(&d, 0), Some([170.0, 80.0, 190.0, 90.0]));
        assert_eq!(drawing_picture(&d, 0).map(|(w, h, _)| (w, h)), Some((180, 90)));
    }

    #[test]
    fn a_drawings_picture_shows_what_lies_past_the_page() {
        let mut p = Project::new("t", 200, 100, 24);
        let mut d = p.new_drawing(1, 1);
        d.layers[0].pixels.paste(0, 0, 20, 10, &[0, 0, 0, 255].repeat(200));
        // the layer moved 50 to the left: its block lies off the page, and still fills the picture
        d.layers[0].transform.position.x -= 50.0;
        assert_eq!(drawing_bounds(&d, 0), Some([-50.0, 0.0, -30.0, 10.0]));
        let (w, h, px) = drawing_picture(&d, 0).unwrap();
        assert_eq!((w, h), (180, 90));
        assert!(pixels(&px).iter().all(|p| *p == [0, 0, 0, 255]));
    }

    #[test]
    fn a_drawings_picture_follows_its_keys_and_holds_after_the_last() {
        use crate::easing::{EaseKind, Easing};
        use crate::keyframes::{FLOAT, KeyValue, SCALE_X};
        let mut p = Project::new("t", 200, 100, 24);
        let mut d = p.new_drawing(1, 8);
        d.layers[0].pixels.paste(90, 40, 20, 20, &[0, 0, 0, 255].repeat(400));
        // no keys: one picture all along
        assert_eq!((0..8).map(|f| picture_frame(&d, f)).collect::<Vec<_>>(), [0; 8]);
        let before = version(&d);
        // stretched to twice as wide from frame 0 to frame 4 (counted from its first)
        let e = Easing::new(EaseKind::Linear);
        let x = d.layers[0].keyframes.channel_mut(SCALE_X, FLOAT).unwrap();
        x.set(0, KeyValue::Float(1.0), &e);
        x.set(4, KeyValue::Float(2.0), &e);
        // its first frame looks the same, but the cell's pictures change further on
        assert_ne!(version(&d), before);
        assert_eq!((0..8).map(|f| picture_frame(&d, f)).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 4, 4, 4]);
        assert_eq!(drawing_picture(&d, 0).map(|(w, h, _)| (w, h)), Some((100, 100)));
        assert_eq!(drawing_picture(&d, 4).map(|(w, h, _)| (w, h)), Some((180, 90)));
    }
}
