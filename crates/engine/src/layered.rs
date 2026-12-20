//! What a stack of layers shows, laid out: pictures, masked groups and isolated groups, and how
//! each is laid onto what is under it.
//!
//! A picture is laid with its own mode (see `blending`). A masked group (see `mask`) lays its base
//! as an opaque colour (unless the base hides itself), its run over that, keeps the whole where the
//! base covers, and is laid with the base's mode. An isolated group (a row or a group below full
//! opacity or with a mode of its own, the onion skin's neighbours) lays its items together over
//! nothing first, then is laid with its opacity, tint and mode.
//!
//! A row or a group at full opacity in Pass Through has no group of its own: its layers meet
//! everything under it, each with its own mode. A group's members make their masks among themselves.

use std::ops::Range;
use std::sync::Arc;

use crate::blending::{Blend, blend_pixel};
use crate::brush::BlendMode;
use crate::effects::EffectCache;
use crate::geom::Affine;
use crate::group_loop::RowTime;
use crate::groups::{Nested, block_end};
use crate::mask::{Masking, arrange, keep_where};
use crate::project::{AnimationLayer, Clip, Drawing, DrawingLayer};
use crate::raster::{Raster, TILE_BYTES, Tile, next_version};
use crate::transform::back_map;

/// What a stack shows with its masks and groups laid out.
#[derive(Clone, Debug, PartialEq)]
pub enum Layered<T> {
    One(T),
    /// A base and its run: `members` laid over the base (as an opaque colour; over nothing when it
    /// hides itself), kept where `base` covers (or where it doesn't, `inverted`), laid with `blend`.
    Masked {
        base: Vec<Layered<T>>,
        show_base: bool,
        inverted: bool,
        members: Vec<Layered<T>>,
        blend: BlendMode,
    },
    /// `items` laid together over nothing, then laid at `opacity`, coloured `tint` (straight RGB,
    /// its coverage kept) if any, with `blend`.
    Group {
        items: Vec<Layered<T>>,
        opacity: f32,
        blend: BlendMode,
        tint: Option<[f32; 3]>,
    },
}

impl<T> Layered<T> {
    /// Every picture in it, back to front (a base's once).
    pub fn leaves(&self) -> Vec<&T> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    /// The same groups and masks, each picture made by `f` from its own (back to front).
    pub fn map<'a, U>(&'a self, f: &mut impl FnMut(&'a T) -> U) -> Layered<U> {
        self.map_with(f)
    }

    fn map_with<'a, U>(&'a self, f: &mut dyn FnMut(&'a T) -> U) -> Layered<U> {
        fn all<'a, T, U>(list: &'a [Layered<T>], f: &mut dyn FnMut(&'a T) -> U) -> Vec<Layered<U>> {
            let mut out = Vec::with_capacity(list.len());
            for item in list {
                out.push(item.map_with(f));
            }
            out
        }
        match self {
            Layered::One(t) => Layered::One(f(t)),
            Layered::Masked { base, show_base, inverted, members, blend } => Layered::Masked {
                base: all(base, f),
                show_base: *show_base,
                inverted: *inverted,
                members: all(members, f),
                blend: *blend,
            },
            Layered::Group { items, opacity, blend, tint } => {
                Layered::Group { items: all(items, f), opacity: *opacity, blend: *blend, tint: *tint }
            }
        }
    }

    fn collect<'a>(&'a self, out: &mut Vec<&'a T>) {
        match self {
            Layered::One(t) => out.push(t),
            Layered::Masked { base, members, .. } => {
                for item in base.iter().chain(members) {
                    item.collect(out);
                }
            }
            Layered::Group { items, .. } => {
                for item in items {
                    item.collect(out);
                }
            }
        }
    }

    /// How deep its groups go (a picture: 0).
    pub fn depth(&self) -> usize {
        let deepest = |list: &[Layered<T>]| list.iter().map(Layered::depth).max().unwrap_or(0);
        match self {
            Layered::One(_) => 0,
            Layered::Masked { base, members, .. } => 1 + deepest(base).max(deepest(members)),
            Layered::Group { items, .. } => 1 + deepest(items),
        }
    }
}

/// What one entry of a list lays: its switches, the mode it lays a masked group with as a base,
/// and its pictures.
type Entry<T> = (Masking, BlendMode, Vec<Layered<T>>);

/// The entries of `list` from `from` up to `to` (the top one first) laid out with their masks, each
/// by `entry` (given its place and, for a group, what is in it laid out). Guides (and what a guide
/// group holds) are left out altogether, masks and all, unless `guides` says they show.
fn nest<'a, E: Nested, T>(
    list: &'a [E],
    from: usize,
    to: usize,
    guides: bool,
    entry: &mut dyn FnMut(usize, &'a E, Option<Vec<Layered<T>>>) -> Entry<T>,
) -> Vec<Layered<T>> {
    let mut level = Vec::new();
    let mut i = from;
    while let Some(e) = list.get(i).filter(|_| i < to) {
        let end = block_end(list, i).min(to);
        if e.is_guide() && !guides {
            i = end.max(i + 1);
            continue;
        }
        let inner = e.is_group().then(|| nest(list, i + 1, end, guides, entry));
        level.push(entry(i, e, inner));
        i = end.max(i + 1);
    }
    level.reverse();
    arrange(level)
}

/// What a row or group lays of `content` (what is in it, laid out): straight onto what is under it
/// at full opacity in Pass Through, else as one group at its opacity and mode.
pub fn grouped<T>(blend: Blend, opacity: f32, content: Vec<Layered<T>>) -> Vec<Layered<T>> {
    if blend.is_pass_through() && opacity >= 1.0 {
        content
    } else {
        vec![Layered::Group { items: content, opacity: opacity.clamp(0.0, 1.0), blend: blend.mode(), tint: None }]
    }
}

/// A drawing's layers laid out with their groups and masks, `local` frames into it: `leaf` gives
/// each showing layer's pictures (a hidden one shows nothing but still takes part in its masks); a
/// group lays what is in it as `grouped` says.
pub fn drawing_items<'a, T>(
    d: &'a Drawing,
    local: i64,
    leaf: impl FnMut(&'a DrawingLayer) -> Vec<Layered<T>>,
) -> Vec<Layered<T>> {
    drawing_part(d, local, 0..d.layers.len(), leaf, |_, _| None)
}

/// As [`drawing_items`], only the layers in `range` (what a group just before it holds), a group
/// laying what `group` gives for it at its opacity there (its effects' picture) in place of what
/// it holds, when it gives anything.
/// Guides are left out (see [`drawing_part_with_guides`]).
pub fn drawing_part<'a, T>(
    d: &'a Drawing,
    local: i64,
    range: Range<usize>,
    leaf: impl FnMut(&'a DrawingLayer) -> Vec<Layered<T>>,
    group: impl FnMut(&'a DrawingLayer, f32) -> Option<Vec<Layered<T>>>,
) -> Vec<Layered<T>> {
    drawing_part_as(d, local, range, false, leaf, group)
}

/// As [`drawing_part`], guide layers shown too (as the canvas shows them while working).
pub fn drawing_part_with_guides<'a, T>(
    d: &'a Drawing,
    local: i64,
    range: Range<usize>,
    leaf: impl FnMut(&'a DrawingLayer) -> Vec<Layered<T>>,
    group: impl FnMut(&'a DrawingLayer, f32) -> Option<Vec<Layered<T>>>,
) -> Vec<Layered<T>> {
    drawing_part_as(d, local, range, true, leaf, group)
}

fn drawing_part_as<'a, T>(
    d: &'a Drawing,
    local: i64,
    range: Range<usize>,
    guides: bool,
    mut leaf: impl FnMut(&'a DrawingLayer) -> Vec<Layered<T>>,
    mut group: impl FnMut(&'a DrawingLayer, f32) -> Option<Vec<Layered<T>>>,
) -> Vec<Layered<T>> {
    nest(&d.layers, range.start, range.end, guides, &mut |_, l: &'a DrawingLayer, inner| {
        let items = match inner {
            _ if !l.visible => Vec::new(),
            Some(content) => {
                let opacity = l.opacity_at(local);
                group(l, opacity).unwrap_or_else(|| grouped(l.blend, opacity, content))
            }
            None => leaf(l),
        };
        (l.masking, l.blend.mode(), items)
    })
}

/// What row `row` lays of `content` (its drawing laid out): straight onto what is under it at full
/// opacity in Pass Through, else as one group at its opacity and mode.
pub fn row_items<T>(row: &AnimationLayer, content: Vec<Layered<T>>) -> Vec<Layered<T>> {
    grouped(row.blend, row.opacity, content)
}

/// A scene's rows laid out with their groups and masks at scene frame `frame` (from 1): `items`
/// gives what each showing row lays where it is in time (the frame it shows, its looping groups'
/// applied: see `Clip::row_times`; a hidden row, one at no opacity, or one a group round it hides
/// then, lays nothing but still takes part in its masks); a group of rows lays what is in it as
/// `grouped` says.
pub fn clip_items<'a, T>(
    clip: &'a Clip,
    frame: u32,
    items: impl FnMut(&'a AnimationLayer, &RowTime) -> Vec<Layered<T>>,
) -> Vec<Layered<T>> {
    clip_part(clip, frame, 0..clip.layers.len(), items, |_, _| None)
}

/// As [`clip_items`], only the rows in `range` (what a group just before it holds), a group of
/// rows laying what `group` gives for it at its opacity there (its effects' picture) in place of
/// what it holds, when it gives anything.
/// Guide rows are left out (see [`clip_part_with_guides`]).
pub fn clip_part<'a, T>(
    clip: &'a Clip,
    frame: u32,
    range: Range<usize>,
    items: impl FnMut(&'a AnimationLayer, &RowTime) -> Vec<Layered<T>>,
    group: impl FnMut(&'a AnimationLayer, f32) -> Option<Vec<Layered<T>>>,
) -> Vec<Layered<T>> {
    clip_part_as(clip, frame, range, false, items, group)
}

/// As [`clip_part`], guide rows shown too (as the canvas shows them while working).
pub fn clip_part_with_guides<'a, T>(
    clip: &'a Clip,
    frame: u32,
    range: Range<usize>,
    items: impl FnMut(&'a AnimationLayer, &RowTime) -> Vec<Layered<T>>,
    group: impl FnMut(&'a AnimationLayer, f32) -> Option<Vec<Layered<T>>>,
) -> Vec<Layered<T>> {
    clip_part_as(clip, frame, range, true, items, group)
}

fn clip_part_as<'a, T>(
    clip: &'a Clip,
    frame: u32,
    range: Range<usize>,
    guides: bool,
    mut items: impl FnMut(&'a AnimationLayer, &RowTime) -> Vec<Layered<T>>,
    mut group: impl FnMut(&'a AnimationLayer, f32) -> Option<Vec<Layered<T>>>,
) -> Vec<Layered<T>> {
    let times = clip.row_times(frame);
    nest(&clip.layers, range.start, range.end, guides, &mut |i, r: &'a AnimationLayer, inner| {
        let time = times.get(i).and_then(Option::as_ref);
        let opacity = time.map_or(0.0, |t| r.opacity_at(t.frame));
        let items = match (inner, time) {
            (_, None) => Vec::new(),
            _ if !r.visible || opacity <= 0.0 => Vec::new(),
            (_, Some(t)) if !r.shows_on(t.frame) => Vec::new(),
            (Some(content), _) => group(r, opacity).unwrap_or_else(|| grouped(r.blend, opacity, content)),
            (None, Some(t)) => items(r, t),
        };
        (r.masking, r.blend.mode(), items)
    })
}

/// A base as a masked group lays it under its run: its colour, opaque (black where it has none).
fn opaque(c: [f32; 4]) -> [f32; 4] {
    if c[3] > 0.0 { [c[0] / c[3], c[1] / c[3], c[2] / c[3], 1.0] } else { [0.0, 0.0, 0.0, 1.0] }
}

/// A group's colour `g` at `opacity`, coloured `tint` if any.
fn tinted(g: [f32; 4], opacity: f32, tint: Option<[f32; 3]>) -> [f32; 4] {
    let g = match tint {
        Some([r, gr, b]) => [r * g[3], gr * g[3], b * g[3], g[3]],
        None => g,
    };
    g.map(|v| v * opacity.clamp(0.0, 1.0))
}

/// The colour `items` lay over `under` at one point, each picture's colour there (premultiplied,
/// 0..1) and mode given by `leaf`.
pub fn colour_over<T>(under: [f32; 4], items: &[Layered<T>], leaf: &impl Fn(&T) -> ([f32; 4], BlendMode)) -> [f32; 4] {
    items.iter().fold(under, |c, item| match item {
        Layered::One(t) => {
            let (s, mode) = leaf(t);
            // (nothing there: whatever the mode, what is under it stays)
            if s == [0.0; 4] { c } else { blend_pixel(c, s, mode) }
        }
        Layered::Masked { base, show_base, inverted, members, blend } => {
            let b = colour_over([0.0; 4], base, leaf);
            let g = colour_over(if *show_base { opaque(b) } else { [0.0; 4] }, members, leaf);
            let k = if *inverted { 1.0 - b[3] } else { b[3] }.clamp(0.0, 1.0);
            blend_pixel(c, g.map(|v| v * k), *blend)
        }
        Layered::Group { items, opacity, blend, tint } => {
            let g = colour_over([0.0; 4], items, leaf);
            blend_pixel(c, tinted(g, *opacity, *tint), *blend)
        }
    })
}

/// `src` laid over `dst` (pictures of one size) at `opacity` with `mode`.
pub fn lay(dst: &mut Raster, src: &Raster, opacity: f32, mode: BlendMode) {
    if mode == BlendMode::Normal {
        dst.composite_over(src, opacity);
        return;
    }
    let o = if opacity.is_finite() { opacity.clamp(0.0, 1.0) } else { return };
    let (cols, rows) = dst.grid();
    if src.grid() != (cols, rows) || o <= 0.0 {
        return;
    }
    let lay_tile = |tile: &mut Tile, top: &Tile| {
        for (d, s) in tile.px.as_chunks_mut::<4>().0.iter_mut().zip(top.px.as_chunks::<4>().0) {
            if s[3] == 0 {
                continue;
            }
            let under = d.map(|v| f32::from(v) / 255.0);
            let over = s.map(|v| f32::from(v) / 255.0 * o);
            *d = blend_pixel(under, over, mode).map(|v| crate::raster::round_u8(v * 255.0));
        }
    };
    for ty in 0..rows {
        for tx in 0..cols {
            let Some(top) = src.tile(tx, ty) else { continue };
            let Some(tile) = dst.tile_mut(tx, ty) else { continue };
            lay_tile(tile, &top);
        }
    }
    // (and what lies past the canvas, as laying normally lays it)
    for (&(tx, ty), top) in src.beyond_tiles().iter().flat_map(|b| b.iter()) {
        if let Some(tile) = dst.tile_mut_at(tx, ty) {
            lay_tile(tile, top);
        }
    }
    dst.drop_clear_tiles();
}

/// `picture`'s colours made opaque (black where it has none): a shown base under its run.
fn opaque_picture(picture: &Raster) -> Raster {
    let mut out = Raster::new(picture.width(), picture.height());
    let mut black = vec![0u8; TILE_BYTES];
    for px in black.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    let black = Arc::new(Tile { px: black.into_boxed_slice(), version: next_version() });
    let (cols, rows) = out.grid();
    for ty in 0..rows {
        for tx in 0..cols {
            match picture.tile(tx, ty) {
                None => out.set_tile(tx, ty, Some(black.clone())),
                Some(t) => {
                    let mut px = t.px.clone();
                    for p in px.as_chunks_mut::<4>().0 {
                        let c = opaque(p.map(|v| f32::from(v) / 255.0));
                        *p = c.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8);
                    }
                    out.set_tile(tx, ty, Some(Arc::new(Tile { px, version: next_version() })));
                }
            }
        }
    }
    // (past the canvas, where it has colour)
    for (&(tx, ty), t) in picture.beyond_tiles().iter().flat_map(|b| b.iter()) {
        if let Some(tile) = out.tile_mut_at(tx, ty) {
            for (d, p) in tile.px.as_chunks_mut::<4>().0.iter_mut().zip(t.px.as_chunks::<4>().0) {
                let c = opaque(p.map(|v| f32::from(v) / 255.0));
                *d = c.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    out
}

/// A group's own picture (the size of `like`, its opacity, tint and mask applied) and the mode it
/// is laid with; none for a single picture.
pub fn group_picture<T>(
    item: &Layered<T>,
    like: &Raster,
    leaf: &impl Fn(&T, &mut Raster),
) -> Option<(Raster, BlendMode)> {
    let blank = || Raster::new(like.width(), like.height());
    match item {
        Layered::One(_) => None,
        Layered::Masked { base, show_base, inverted, members, blend } => {
            let mut b = blank();
            composite(base, &mut b, leaf);
            let mut g = if *show_base { opaque_picture(&b) } else { blank() };
            composite(members, &mut g, leaf);
            keep_where(&mut g, &b, *inverted);
            Some((g, *blend))
        }
        Layered::Group { items, opacity, blend, tint } => {
            let mut g = blank();
            composite(items, &mut g, leaf);
            let (cols, rows) = g.grid();
            if tint.is_some() || *opacity < 1.0 {
                for ty in 0..rows {
                    for tx in 0..cols {
                        if g.tile(tx, ty).is_none() {
                            continue;
                        }
                        if let Some(t) = g.tile_mut(tx, ty) {
                            tint_tile(t, *opacity, *tint);
                        }
                    }
                }
                // (and what lies past the canvas)
                let past: Vec<(i32, i32)> = g.beyond_tiles().iter().flat_map(|b| b.keys().copied()).collect();
                for (tx, ty) in past {
                    if let Some(t) = g.tile_mut_at(tx, ty) {
                        tint_tile(t, *opacity, *tint);
                    }
                }
                g.drop_clear_tiles();
            }
            Some((g, *blend))
        }
    }
}

/// Each of `tile`'s pixels at `opacity`, tinted by `tint` (see [`tinted`]).
fn tint_tile(tile: &mut Tile, opacity: f32, tint: Option<[f32; 3]>) {
    for p in tile.px.as_chunks_mut::<4>().0 {
        let c = tinted(p.map(|v| f32::from(v) / 255.0), opacity, tint);
        *p = c.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8);
    }
}

/// `items` laid over `dst` (pictures of one size), each picture laid on by `leaf` (with its own
/// opacity and mode, over what it is given).
pub fn composite<T>(items: &[Layered<T>], dst: &mut Raster, leaf: &impl Fn(&T, &mut Raster)) {
    for item in items {
        match group_picture(item, dst, leaf) {
            Some((g, mode)) => lay(dst, &g, 1.0, mode),
            None => {
                if let Layered::One(t) = item {
                    leaf(t, dst);
                }
            }
        }
    }
}

/// A picture laid on the canvas, to look up points in: its pixels, its strength (opacity), the map
/// back from the canvas into it (none: unmoved), its mode, and a symbol's frame laid out (looked up
/// in place of a picture not drawn yet: see `nested::colour_under`).
pub type Placed<'a> = (&'a Raster, f32, Option<Affine>, BlendMode, Option<&'a crate::nested::Nested>);

/// What frame `frame` of `clip` shows, bottom first, laid out, to look up points in: each showing
/// layer's picture (or, with `fx`, what its effects, its row's or a group's round it make) at its
/// strength and mode, where its transform (with its Noise and Spin, `modifiers`) puts it.
pub fn frame_stack<'a>(
    clip: &'a Clip,
    frame: u32,
    fx: Option<&'a EffectCache>,
    modifiers: bool,
) -> Vec<Layered<Placed<'a>>> {
    frame_stack_of(clip, frame, fx, modifiers, |_| true)
}

/// As [`frame_stack`], with only the rows of drawings `keep` takes (the groups round them still
/// laying them as they show).
pub fn frame_stack_of<'a>(
    clip: &'a Clip,
    frame: u32,
    fx: Option<&'a EffectCache>,
    modifiers: bool,
    keep: impl Fn(&AnimationLayer) -> bool,
) -> Vec<Layered<Placed<'a>>> {
    // a group with effects: their picture, on the canvas as it is
    let effected = |id, opacity, mode| -> Option<Vec<Layered<Placed<'a>>>> {
        fx.and_then(|fx| fx.get(id)).map(|shown| vec![Layered::One((shown, opacity, None, mode, None))])
    };
    let rows = |row: &'a AnimationLayer, time: &RowTime| {
        if !keep(row) {
            return Vec::new();
        }
        let Some(d) = row.drawings.iter().find(|d| d.covers(time.frame)) else { return Vec::new() };
        if let Some(shown) = effected(row.id, row.opacity, row.blend.mode()) {
            return shown;
        }
        let local = i64::from(time.frame) - i64::from(d.start);
        let layer = |l: &'a DrawingLayer| {
            let world = match fx {
                Some(fx) => fx.world(row, l, time, local, clip.fps, modifiers),
                None => row.world_at(l, time, local, clip.fps, modifiers),
            };
            let back = back_map(world);
            let pixels = fx.and_then(|fx| fx.get(l.id)).unwrap_or(&l.pixels);
            let opacity = l.opacity_at(local);
            let effected = fx.and_then(|fx| fx.get(l.id)).is_some();
            let nested = crate::nested::of(l).filter(|_| !effected);
            match l.symbol.as_ref().and_then(|u| u.fills.as_ref()).filter(|_| !effected) {
                // a symbol whose clip's paper fills everything: that paper under it (its own
                // effects' picture holds it already)
                Some(paper) => {
                    let under = (paper, 1.0, back_map(crate::symbol::FILL_EVERYWHERE), BlendMode::Normal, None);
                    let over = (pixels, 1.0, back, BlendMode::Normal, nested);
                    grouped(l.blend, opacity, vec![Layered::One(under), Layered::One(over)])
                }
                None => vec![Layered::One((pixels, opacity, back, l.blend.mode(), nested))],
            }
        };
        let content = drawing_part(d, local, 0..d.layers.len(), layer, |g, op| effected(g.id, op, g.blend.mode()));
        row_items(row, content)
    };
    clip_part(clip, frame, 0..clip.layers.len(), rows, |g, op| effected(g.id, op, g.blend.mode()))
}

/// The colour `stack` shows at canvas point `(x, y)` over `under` (premultiplied, 0..1).
pub fn colour_at(stack: &[Layered<Placed<'_>>], under: [f32; 4], x: f32, y: f32) -> [f32; 4] {
    colour_over(under, stack, &|&(pixels, strength, back, mode, nested): &Placed<'_>| {
        (crate::nested::colour_under(pixels, nested, back, x, y).map(|v| v * strength), mode)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blending::Blend;
    use crate::groups::Group;
    use crate::mask::Masking;
    use crate::project::Project;

    #[test]
    fn a_layering_mapped_keeps_its_groups_and_masks_and_visits_pictures_back_to_front() {
        let laid: Layered<u32> = Layered::Group {
            items: vec![
                Layered::One(1),
                Layered::Masked {
                    base: vec![Layered::One(2)],
                    show_base: true,
                    inverted: true,
                    members: vec![Layered::One(3), Layered::One(4)],
                    blend: BlendMode::Multiply,
                },
            ],
            opacity: 0.5,
            blend: BlendMode::Screen,
            tint: Some([1.0, 0.0, 0.0]),
        };
        let mut seen = Vec::new();
        let mapped = laid.map(&mut |n| {
            seen.push(*n);
            format!("#{n}")
        });
        assert_eq!(seen, [1, 2, 3, 4]);
        let Layered::Group { items, opacity, blend, tint } = &mapped else { panic!("{mapped:?}") };
        assert_eq!((*opacity, *blend, *tint), (0.5, BlendMode::Screen, Some([1.0, 0.0, 0.0])));
        assert_eq!(items[0], Layered::One("#1".to_owned()));
        let Layered::Masked { base, show_base, inverted, members, blend } = &items[1] else { panic!() };
        assert_eq!((*show_base, *inverted, *blend), (true, true, BlendMode::Multiply));
        assert_eq!(base, &[Layered::One("#2".to_owned())]);
        assert_eq!(members, &[Layered::One("#3".to_owned()), Layered::One("#4".to_owned())]);
        assert_eq!(mapped.leaves().len(), laid.leaves().len());
    }

    #[test]
    fn guides_show_only_when_asked_and_never_take_part_in_masks() {
        let mut p = Project::new("g", 4, 4, 24);
        // top first: a (clipped), b (a guide), c; then G (a guide group) holding e
        let mut a = p.new_drawing_layer("a");
        let mut b = p.new_drawing_layer("b");
        let c = p.new_drawing_layer("c");
        let mut g = p.new_layer_group("G");
        let mut e = p.new_drawing_layer("e");
        a.masking.clipped = true;
        b.masking.guide = true;
        g.masking.guide = true;
        e.depth = 1;
        let ids = [a.id, b.id, c.id, g.id, e.id];
        let name = |l: &DrawingLayer| ids.iter().position(|i| *i == l.id).unwrap_or(9) as u32;
        let mut d = p.new_drawing(1, 1);
        d.layers = vec![a, b, c, g, e];
        // what the work renders: no guide, a masked by c (the guide b between them takes no part)
        let rendered = drawing_items(&d, 0, |l| one(name(l)));
        let by_c = Layered::Masked {
            base: one(2),
            show_base: true,
            inverted: false,
            members: one(0),
            blend: BlendMode::Normal,
        };
        assert_eq!(rendered, vec![by_c]);
        // on the canvas while working: every guide shown, a masked by the guide b under it
        let shown = drawing_part_with_guides(&d, 0, 0..d.layers.len(), |l| one(name(l)), |_, _| None);
        let names: Vec<u32> = shown.iter().flat_map(Layered::leaves).copied().collect();
        assert_eq!(names, vec![4, 2, 1, 0]);
        // rows the same: a guide row lays nothing in what is rendered, everything on the canvas
        let mut p = Project::new("r", 4, 4, 24);
        let mut guide = p.new_animation_layer("guide");
        guide.drawings.push(p.new_drawing(1, 1));
        guide.masking.guide = true;
        p.scenes[0].layers.insert(0, guide);
        let c = &p.scenes[0];
        let rows: Vec<u64> = c.layers.iter().map(|r| r.id).collect();
        let named = |r: &AnimationLayer, _: &RowTime| one(rows.iter().position(|i| *i == r.id).unwrap_or(9) as u32);
        assert_eq!(clip_items(c, 1, named), one(1));
        let shown = clip_part_with_guides(c, 1, 0..c.layers.len(), named, |_, _| None);
        assert_eq!(shown, vec![Layered::One(1), Layered::One(0)]);
    }

    #[test]
    fn groups_lay_their_members_straight_or_as_one_and_mask_among_themselves() {
        let mut p = Project::new("g", 4, 4, 24);
        // top first: G (a group) holding a (clipped) and b; then c under G
        let mut g = p.new_layer_group("G");
        let mut a = p.new_drawing_layer("a");
        let mut b = p.new_drawing_layer("b");
        let c = p.new_drawing_layer("c");
        (a.depth, b.depth) = (1, 1);
        a.masking.clipped = true;
        let ids = [g.id, a.id, b.id, c.id];
        let name = |l: &DrawingLayer| ids.iter().position(|i| *i == l.id).unwrap_or(9) as u32;
        let mut d = p.new_drawing(1, 1);
        d.layers = vec![g.clone(), a.clone(), b.clone(), c.clone()];
        // Pass Through at full: the members straight on c, a masked by b (never by c)
        let laid = drawing_items(&d, 0, |l| one(name(l)));
        let masked = Layered::Masked {
            base: one(2),
            show_base: true,
            inverted: false,
            members: one(1),
            blend: BlendMode::Normal,
        };
        assert_eq!(laid, vec![Layered::One(3), masked.clone()]);
        // b clipped too: a and b have no base in the group, and show unmasked
        d.layers[2].masking.clipped = true;
        assert_eq!(drawing_items(&d, 0, |l| one(name(l))), vec![Layered::One(3), Layered::One(2), Layered::One(1)]);
        d.layers[2].masking.clipped = false;
        // below full or with a mode: one group at its opacity and mode
        g.opacity = 0.5;
        d.layers[0] = g.clone();
        let laid = drawing_items(&d, 0, |l| one(name(l)));
        assert_eq!(
            laid,
            vec![
                Layered::One(3),
                Layered::Group { items: vec![masked], opacity: 0.5, blend: BlendMode::Normal, tint: None }
            ]
        );
        // hidden: nothing of it; empty: nothing at all
        d.layers[0].visible = false;
        assert_eq!(drawing_items(&d, 0, |l| one(name(l))), one(3));
        d.layers = vec![p.new_layer_group("E"), c];
        d.layers[0].group = Some(Group::default());
        assert_eq!(drawing_items(&d, 0, |l| one(name(l))), one(3));
        let _ = (a, b);
    }

    fn one(n: u32) -> Vec<Layered<u32>> {
        vec![Layered::One(n)]
    }

    #[test]
    fn a_masked_group_lays_its_base_opaque_then_keeps_it_where_the_base_covers() {
        // the base: opaque red at x 0, half covered at x 1, nothing at x 2; the member: blue all over
        let colours = |n: &(u32, u32)| -> ([f32; 4], BlendMode) {
            let c = match *n {
                (0, 0) => [1.0, 0.0, 0.0, 1.0],
                (0, 1) => [0.5, 0.0, 0.0, 0.5],
                (0, _) => [0.0; 4],
                (_, _) => [0.0, 0.0, 1.0, 1.0],
            };
            (c, BlendMode::Normal)
        };
        let at = |x: u32, show_base: bool, inverted: bool, members: bool| {
            let items = vec![Layered::Masked {
                base: vec![Layered::One((0, x))],
                show_base,
                inverted,
                members: if members { vec![Layered::One((1, x))] } else { Vec::new() },
                blend: BlendMode::Normal,
            }];
            colour_over([1.0; 4], &items, &|t| colours(t))
        };
        assert_eq!(at(0, true, false, true), [0.0, 0.0, 1.0, 1.0]);
        // off the base: the white under it
        assert_eq!(at(2, true, false, true), [1.0; 4]);
        // half covered: half the blue over white
        assert_eq!(at(1, false, false, true), [0.5, 0.5, 1.0, 1.0]);
        assert_eq!(at(1, true, false, true), [0.5, 0.5, 1.0, 1.0]);
        // inverted: where the base isn't
        assert_eq!(at(2, false, true, true), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(at(0, false, true, true), [1.0; 4]);
        // a shown base on its own comes out as it is, soft edge and all
        let half_red_over_white = [1.0, 0.5, 0.5, 1.0];
        assert_eq!(at(1, true, false, false), half_red_over_white);
    }

    #[test]
    fn a_group_lays_its_items_together_then_at_its_opacity_tint_and_mode() {
        let colours = |n: &u32| -> ([f32; 4], BlendMode) {
            match n {
                0 => ([1.0, 0.0, 0.0, 1.0], BlendMode::Normal),
                _ => ([0.5, 0.5, 0.5, 1.0], BlendMode::Multiply),
            }
        };
        // the grey multiplies only the red inside the group, then the group lies at half over white
        let items = vec![Layered::Group {
            items: vec![Layered::One(0), Layered::One(1)],
            opacity: 0.5,
            blend: BlendMode::Normal,
            tint: None,
        }];
        let c = colour_over([1.0; 4], &items, &colours);
        assert!((c[0] - 0.75).abs() < 1e-5 && (c[1] - 0.5).abs() < 1e-5);
        // tinted: the group's coverage in the tint's colour
        let items = vec![Layered::Group {
            items: vec![Layered::One(0)],
            opacity: 1.0,
            blend: BlendMode::Normal,
            tint: Some([0.0, 1.0, 0.0]),
        }];
        assert_eq!(colour_over([0.0; 4], &items, &colours), [0.0, 1.0, 0.0, 1.0]);
        // multiplied as a group onto white: the group as it is
        let items =
            vec![Layered::Group { items: vec![Layered::One(0)], opacity: 1.0, blend: BlendMode::Multiply, tint: None }];
        assert_eq!(colour_over([1.0; 4], &items, &colours), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(items[0].depth(), 1);
        assert_eq!(items[0].leaves(), vec![&0]);
    }

    #[test]
    fn rows_in_pass_through_at_full_opacity_lay_their_layers_straight() {
        let mut p = crate::project::Project::new("t", 4, 4, 24);
        let row = &mut p.scenes[0].layers[0];
        assert!(row_items(row, one(1)) == one(1));
        row.opacity = 0.5;
        assert!(matches!(
            row_items(row, one(1)).as_slice(),
            [Layered::Group { opacity: 0.5, blend: BlendMode::Normal, .. }]
        ));
        row.opacity = 1.0;
        row.blend = Blend::Mode(BlendMode::Screen);
        assert!(matches!(row_items(row, one(1)).as_slice(), [Layered::Group { blend: BlendMode::Screen, .. }]));
        // hidden rows lay nothing but still take part
        row.masking = Masking { hidden: true, ..Masking::default() };
        row.visible = false;
        assert!(clip_items(&p.scenes[0], 1, |_, _| one(9)).is_empty());
    }

    /// What each named picture shows at points x 0, 1 and 2 (premultiplied) and its mode.
    fn pictures(name: &str, x: usize) -> ([f32; 4], BlendMode) {
        let c = match name {
            // the base's pieces: red at x 0, green at x 1
            "b1" => [[1.0, 0.0, 0.0, 1.0], [0.0; 4], [0.0; 4]],
            "b2" => [[0.0; 4], [0.0, 1.0, 0.0, 1.0], [0.0; 4]],
            // a base alone: red at x 0, half at x 1
            "base" => [[1.0, 0.0, 0.0, 1.0], [0.5, 0.0, 0.0, 0.5], [0.0; 4]],
            // blue all over
            _ => [[0.0, 0.0, 1.0, 1.0]; 3],
        };
        (c.get(x).copied().unwrap_or([0.0; 4]), BlendMode::Normal)
    }

    fn near(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(p, q)| (p - q).abs() < 1e-5)
    }

    #[test]
    fn a_group_of_layers_masks_the_layer_clipped_to_it_and_is_masked_whole_when_clipped() {
        let mut p = Project::new("g", 4, 4, 24);
        let named = |p: &mut Project, name: &str, depth: usize| {
            let mut l = p.new_drawing_layer(name);
            l.depth = depth;
            l
        };
        // top first: "top" clipped (blue), then G (holding b1 and b2), its base
        let mut top = named(&mut p, "top", 0);
        top.masking.clipped = true;
        let mut g = p.new_layer_group("G");
        g.group = Some(crate::groups::Group::default());
        let (b1, b2) = (named(&mut p, "b1", 1), named(&mut p, "b2", 1));
        let mut d = p.new_drawing(1, 1);
        d.layers = vec![top, g, b1, b2];
        d.settle_groups();
        let grey = [0.5, 0.5, 0.5, 1.0];
        let at = |d: &Drawing, x: usize, under: [f32; 4]| {
            let items = drawing_items(d, 0, |l| vec![Layered::One((l.name.clone(), x))]);
            colour_over(under, &items, &|(n, x): &(String, usize)| pictures(n, *x))
        };
        // the group's two pieces together are the mask: blue over both, the grey beside them
        let blue = [0.0, 0.0, 1.0, 1.0];
        assert_eq!([at(&d, 0, grey), at(&d, 1, grey), at(&d, 2, grey)], [blue, blue, grey]);
        let laid = drawing_items(&d, 0, |l| vec![Layered::One(l.name.clone())]);
        let [Layered::Masked { base, members, blend, .. }] = laid.as_slice() else { panic!("{laid:?}") };
        let base: Vec<&str> = base.iter().flat_map(Layered::leaves).map(String::as_str).collect();
        let members: Vec<&str> = members.iter().flat_map(Layered::leaves).map(String::as_str).collect();
        assert_eq!((base, members, *blend), (vec!["b2", "b1"], vec!["top"], BlendMode::Normal));
        // hidden and inverted on the group: the blue only where neither piece is
        d.layers[1].masking = Masking { hidden: true, inverted: true, ..Masking::default() };
        assert_eq!([at(&d, 0, grey), at(&d, 1, grey), at(&d, 2, grey)], [grey, grey, blue]);
        d.layers[1].masking = Masking::default();
        // the base's mode lays the masked group: a Multiply group multiplies blue into the grey; a
        // group in Pass Through lays it as Normal
        d.layers[1].blend = Blend::Mode(BlendMode::Multiply);
        assert!(near(at(&d, 0, grey), [0.0, 0.0, 0.5, 1.0]));
        assert!(matches!(
            drawing_items(&d, 0, |l| vec![Layered::One(l.name.clone())]).as_slice(),
            [Layered::Masked { blend: BlendMode::Multiply, .. }]
        ));
        d.layers[1].blend = Blend::PassThrough;
        assert_eq!(at(&d, 0, grey), blue);
        // a group clipped to the layer under it: everything in it kept where the base covers
        let mut g = p.new_layer_group("G");
        g.group = Some(crate::groups::Group::default());
        g.masking.clipped = true;
        let mut d = p.new_drawing(1, 1);
        d.layers = vec![g, named(&mut p, "in", 1), named(&mut p, "base", 0)];
        d.settle_groups();
        let white = [1.0; 4];
        assert_eq!([at(&d, 0, white), at(&d, 1, white), at(&d, 2, white)], [blue, [0.5, 0.5, 1.0, 1.0], white]);
    }

    #[test]
    fn a_group_of_rows_masks_the_row_clipped_to_it_and_is_masked_whole_when_clipped() {
        let mut p = Project::new("g", 4, 4, 24);
        let row = |p: &mut Project, name: &str, depth: usize| {
            let mut r = p.new_animation_layer(name);
            r.depth = depth;
            r
        };
        let mut top = row(&mut p, "top", 0);
        top.masking.clipped = true;
        let g = p.new_row_group("G");
        let (b1, b2) = (row(&mut p, "b1", 1), row(&mut p, "b2", 1));
        let clip = &mut p.scenes[0];
        clip.layers = vec![top, g, b1, b2];
        clip.settle_groups();
        let at = |c: &Clip, x: usize, under: [f32; 4]| {
            let items = clip_items(c, 1, |r, _| vec![Layered::One((r.name.clone(), x))]);
            colour_over(under, &items, &|(n, x): &(String, usize)| pictures(n, *x))
        };
        let (blue, white) = ([0.0, 0.0, 1.0, 1.0], [1.0; 4]);
        assert_eq!([at(clip, 0, white), at(clip, 1, white), at(clip, 2, white)], [blue, blue, white]);
        // a Screen group of rows: the masked rows laid with Screen (blue screened on grey)
        clip.layers[1].blend = Blend::Mode(BlendMode::Screen);
        assert!(near(at(clip, 0, [0.5, 0.5, 0.5, 1.0]), [0.5, 0.5, 1.0, 1.0]));
        clip.layers[1].blend = Blend::PassThrough;
        // a group of rows clipped to the row under it
        let mut g = p.new_row_group("G");
        g.masking.clipped = true;
        let (inner, base) = (row(&mut p, "in", 1), row(&mut p, "base", 0));
        let clip = &mut p.scenes[0];
        clip.layers = vec![g, inner, base];
        clip.settle_groups();
        assert_eq!([at(clip, 0, white), at(clip, 1, white), at(clip, 2, white)], [blue, [0.5, 0.5, 1.0, 1.0], white]);
    }

    #[test]
    fn rasters_lay_groups_and_modes_as_points_do() {
        let (w, h) = (4, 1);
        let mut base = Raster::new(w, h);
        base.paste(0, 0, 2, 1, &[0, 0, 0, 255, 0, 0, 0, 128]);
        let mut member = Raster::new(w, h);
        member.paste(0, 0, 4, 1, &[0, 0, 255, 255].repeat(4));
        let pictures = [base, member];
        let items = vec![Layered::Masked {
            base: vec![Layered::One(0usize)],
            show_base: false,
            inverted: false,
            members: vec![Layered::One(1usize)],
            blend: BlendMode::Normal,
        }];
        let mut dst = Raster::new(w, h);
        composite(&items, &mut dst, &|i: &usize, d: &mut Raster| d.composite_over(&pictures[*i], 1.0));
        assert_eq!(dst.pixel(0, 0), [0, 0, 255, 255]);
        assert_eq!(dst.pixel(1, 0), [0, 0, 128, 128]);
        assert_eq!(dst.pixel(2, 0), [0, 0, 0, 0]);
        // multiplied onto red: the blue's multiple of red is black
        let mut red = Raster::new(w, h);
        red.paste(0, 0, 4, 1, &[255, 0, 0, 255].repeat(4));
        lay(&mut red, &pictures[1], 1.0, BlendMode::Multiply);
        assert_eq!(red.pixel(3, 0), [0, 0, 0, 255]);
    }
}
