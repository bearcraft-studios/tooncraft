//! A scene's frame drawn as an export draws it, at the export's size.
//!
//! Each visible row's drawing at the frame, its visible layers from the bottom up at their
//! opacities (the row's opacity over them), over the paper when the scene shows it. Every layer is
//! brought to the export's size on its own and then laid over the ones below, eight bits a channel
//! after each, as the canvas is composited. Pictures are premultiplied RGBA, row by row, top first.
//!
//! Layers and rows with effects show the pictures their effects make (see `effects`), worked on
//! within `cap` pixels a side. Masks, blend modes and rows' groups are laid as `layered` lays them. A layer moved, turned or scaled by its transform (at the frame, with
//! its Noise and Spin) is first placed on the canvas, blended between pixels.
//!
//! Bringing a layer to size: **Standard** averages the pixels each output pixel covers when it
//! shrinks and blends the nearest four when it grows; **Nearest** takes the pixel under each output
//! pixel's middle. Vector layers are drawn again at the export's size (sharp at any size) except
//! with Nearest, which takes them as they show on the canvas.

use std::sync::Arc;

use crate::blending::blend_pixel;
use crate::brush::BlendMode;
use crate::effects::EffectCache;
use crate::geom::Affine;
use crate::group_loop::RowTime;
use crate::layered::{Layered, clip_part, drawing_part, group_picture, grouped, lay, row_items};
use crate::nested::{EFFECTS, FILLS, Nested, NestedPart, OWN, picture_id};
use crate::project::{AnimationLayer, Clip, DrawingLayer};
use crate::projfile::FileIds;
use crate::raster::{Raster, TILE, round_u8};
use crate::symbol::FILL_EVERYWHERE;
use crate::transform::{is_identity, place, place_exact, place_keeping, snapped};
use crate::vector::VectorArt;

/// How layers are brought to the export's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Resampling {
    #[default]
    Standard,
    Nearest,
    NearestWithSharpVectors,
}

/// One picture of a frame, its opacity and mode, the shapes it was drawn from when it shows a
/// vector layer as it is, and where it shows on the canvas; what it is drawn from (for its
/// texture's number on the GPU) and, a symbol layer's, its frame laid out for the GPU (see
/// `nested`).
struct Part<'a> {
    pixels: &'a Raster,
    vector: Option<&'a VectorArt>,
    opacity: f32,
    blend: BlendMode,
    matrix: Affine,
    source: (u64, u8),
    nested: Option<&'a Arc<Nested>>,
}

/// What a part's picture is (see [`Part::source`]): a layer's own, its effects' (a layer's, a
/// row's or a group's), a symbol's paper filling everything, a page's paper through a camera, a
/// vector layer drawn again in place.
const SHEET: u8 = 3;
const REDRAWN: u8 = 4;

/// `pixels` laid unmoved at full strength, normally.
fn plain(pixels: &Raster, source: (u64, u8)) -> Part<'_> {
    Part {
        pixels,
        vector: None,
        opacity: 1.0,
        blend: BlendMode::Normal,
        matrix: Affine::IDENTITY,
        source,
        nested: None,
    }
}

/// The pictures frame `frame` of `clip` shows, bottom first, with their masks and groups laid out
/// (`fx` holding its effects' pictures: a layer's, a row's or a group's), each carried from the
/// canvas by `view` (the camera's, else none).
fn parts<'a>(clip: &'a Clip, frame: u32, fx: &'a EffectCache, view: Affine) -> Vec<Layered<Part<'a>>> {
    // a row or a group with effects: their picture, on the canvas as it is
    let effected = |id, opacity: f32, blend| {
        fx.get(id).map(|pixels| {
            let opacity = opacity.clamp(0.0, 1.0);
            vec![Layered::One(Part {
                pixels,
                vector: None,
                opacity,
                blend,
                matrix: view,
                source: (id, EFFECTS),
                // (its frame carrying the effects, where the GPU runs them)
                nested: fx.nested(id),
            })]
        })
    };
    let rows = |row: &'a AnimationLayer, time: &RowTime| {
        let Some(d) = row.drawings.iter().find(|d| d.covers(time.frame)) else { return Vec::new() };
        if let Some(shown) = effected(row.id, row.opacity, row.blend.mode()) {
            return shown;
        }
        let local = i64::from(time.frame) - i64::from(d.start);
        let layer = |layer: &'a DrawingLayer| {
            let opacity = layer.opacity_at(local);
            let matrix = fx.world(row, layer, time, local, clip.fps, true).then(view);
            let blend = layer.blend.mode();
            // a symbol whose clip's paper fills everything: that paper under it (its own effects'
            // picture holds it already)
            let fills = layer
                .symbol
                .as_ref()
                .and_then(|u| u.fills.as_ref())
                .filter(|_| opacity > 0.0 && fx.get(layer.id).is_none());
            let part = match fx.get(layer.id) {
                _ if opacity <= 0.0 => None,
                // (a symbol's frame carrying the effects, where the GPU runs them: laid out in
                // place of the picture)
                Some(pixels) => Some(Part {
                    pixels,
                    vector: None,
                    opacity,
                    blend,
                    matrix,
                    source: (layer.id, EFFECTS),
                    nested: fx.nested(layer.id),
                }),
                None if layer.is_clear() && fills.is_none() => None,
                None => Some(Part {
                    pixels: &layer.pixels,
                    vector: layer.shapes(),
                    opacity,
                    blend,
                    matrix,
                    source: (layer.id, OWN),
                    nested: layer.symbol.as_ref().and_then(|u| u.nested.as_ref()),
                }),
            };
            match (fills, part) {
                (Some(paper), Some(part)) => {
                    let under = Part {
                        pixels: paper,
                        vector: None,
                        opacity: 1.0,
                        blend: BlendMode::Normal,
                        matrix: FILL_EVERYWHERE,
                        source: (layer.id, FILLS),
                        nested: None,
                    };
                    let part = Part { opacity: 1.0, blend: BlendMode::Normal, ..part };
                    grouped(layer.blend, opacity, vec![Layered::One(under), Layered::One(part)])
                }
                (_, part) => part.map(Layered::One).into_iter().collect(),
            }
        };
        let content = drawing_part(d, local, 0..d.layers.len(), layer, |g, op| effected(g.id, op, g.blend.mode()));
        row_items(row, content)
    };
    clip_part(clip, frame, 0..clip.layers.len(), rows, |g, op| effected(g.id, op, g.blend.mode()))
}

/// Frame `frame` of `clip` (a canvas of `canvas` pixels) drawn `width` × `height`, effects
/// worked on within `cap` pixels a side. A masked or isolated group is laid together on the canvas
/// first and then brought to size as one picture. A scene with a camera is drawn through it: what
/// the camera frames, at its resolution, brought to the size asked for. Bones bound to layers are
/// matched by the UUIDs `ids` gives them.
#[allow(clippy::too_many_arguments)]
pub fn frame(
    clip: &Clip,
    ids: &FileIds,
    frame: u32,
    canvas: (u32, u32),
    width: u32,
    height: u32,
    resampling: Resampling,
    cap: u32,
) -> Vec<u8> {
    frame_smoothed(clip, ids, frame, canvas, width, height, resampling, cap, Antialiasing::NONE)
}

/// How an export smooths what it draws off the pixels' grid (the Quality card's Anti-Aliasing):
/// the frame is drawn `passes` times, each shifted a little (see [`jitters`]), and the drawings
/// averaged. Unless `always`, only a frame showing a picture moved, turned or scaled by its
/// transform (the camera's included) is drawn more than once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Antialiasing {
    pub passes: usize,
    pub always: bool,
}

impl Antialiasing {
    /// Drawn once.
    pub const NONE: Antialiasing = Antialiasing { passes: 1, always: false };
}

/// Where each of `passes` drawings is shifted to, in output pixels: the first not at all, the
/// others evenly round a circle 0.49 of a pixel across from it.
pub fn jitters(passes: usize) -> Vec<(f32, f32)> {
    let mut out = vec![(0.0, 0.0)];
    let round = passes.saturating_sub(1);
    for i in 0..round {
        let angle = std::f32::consts::TAU * i as f32 / round as f32;
        out.push((0.49 * angle.cos(), 0.49 * angle.sin()));
    }
    out
}

/// As [`frame`], as a picture: drawn into tiles, only where its pictures lie (the page's paper
/// filling them where it shows), when it is drawn at its canvas's size (or its camera's); the same
/// pixels as [`frame`]'s.
#[allow(clippy::too_many_arguments)]
pub fn frame_picture(
    clip: &Clip,
    ids: &FileIds,
    frame: u32,
    canvas: (u32, u32),
    width: u32,
    height: u32,
    cap: u32,
) -> Raster {
    frame_picture_with(clip, &mut EffectCache::default(), ids, frame, canvas, width, height, cap)
}

/// As [`frame_picture`], its effects' pictures brought up to date in `fx` (kept from a frame of
/// the clip drawn before: a picture whose effects work on what they worked on then isn't made
/// again).
#[allow(clippy::too_many_arguments)]
pub(crate) fn frame_picture_with(
    clip: &Clip,
    fx: &mut EffectCache,
    ids: &FileIds,
    frame: u32,
    canvas: (u32, u32),
    width: u32,
    height: u32,
    cap: u32,
) -> Raster {
    fx.update(clip, frame, cap, ids);
    let fx = &*fx;
    if let Some(r) = draw_tiles(clip, fx, frame, canvas, width, height) {
        return r;
    }
    let (w, h) = (width.max(1), height.max(1));
    let (bytes, _) = draw_once(clip, fx, frame, canvas, w, h, Resampling::Standard, (0.0, 0.0));
    let mut r = Raster::new(w, h);
    r.paste(0, 0, w, h, &bytes);
    r.drop_clear_tiles();
    r
}

/// [`draw_once`] drawn into tiles (Standard, not shifted), when the frame is drawn at its canvas's
/// size: each picture laid only over the tiles it has, a tile it lays whole at full strength over
/// nothing shared rather than copied (none when the size differs: then it is brought to size).
/// Without a camera what its pictures lay past the canvas is kept past it, as far as the picture
/// reaches (see [`Raster::reach`]): a symbol's clip lays straight into its holder, uncut; its
/// paper stays on its page.
fn draw_tiles(
    clip: &Clip,
    fx: &EffectCache,
    frame: u32,
    canvas: (u32, u32),
    width: u32,
    height: u32,
) -> Option<Raster> {
    let (w, h) = (width.max(1), height.max(1));
    let page = canvas;
    let (canvas, view, camera) =
        match clip.camera_at(frame).and_then(|(c, m)| Some(((c.width, c.height), m.inverse()?))) {
            Some((size, view)) => (size, view, true),
            None => (canvas, Affine::IDENTITY, false),
        };
    if canvas != (w, h) {
        return None;
    }
    let mut out = Raster::new(w, h);
    let paper = clip.paper_colour_at(frame).premultiplied_bytes();
    let paper_page = clip.background_visible && camera && !clip.background_infinite;
    if clip.background_visible && !paper_page {
        fill(&mut out, paper);
    }
    let (cw, ch) = (canvas.0.max(1), canvas.1.max(1));
    let past = !camera;
    let placed_at = |pixels: &Raster, matrix: Affine| {
        if past { place_keeping(pixels, snapped(matrix), cw, ch, false) } else { place(pixels, matrix, cw, ch, false) }
    };
    let put = |part: &Part<'_>, out: &mut Raster| {
        let matrix = part.matrix;
        let moved = !is_identity(matrix);
        let placed;
        let pixels = if moved && part.vector.is_none() {
            placed = placed_at(part.pixels, matrix);
            &placed
        } else {
            part.pixels
        };
        match part.vector {
            Some(art) if moved => {
                let art = art.mapped(matrix.then(Affine { a: 1.0, d: 1.0, ..Affine::IDENTITY }));
                let drawn = if past { art.render_reaching(w, h) } else { art.render(w, h) };
                over_tiles(out, &drawn, part.opacity, part.blend, past);
            }
            _ => over_tiles(out, pixels, part.opacity, part.blend, past),
        }
    };
    let leaf = |part: &Part<'_>, dst: &mut Raster| {
        if is_identity(part.matrix) {
            lay(dst, part.pixels, part.opacity, part.blend);
        } else {
            lay(dst, &placed_at(part.pixels, part.matrix), part.opacity, part.blend);
        }
    };
    let like = Raster::new(cw, ch);
    if paper_page {
        let mut sheet = Raster::new(page.0.max(1), page.1.max(1));
        sheet.paste(0, 0, page.0.max(1), page.1.max(1), &paper.repeat(page.0.max(1) as usize * page.1.max(1) as usize));
        let sheet = Part { matrix: view, ..plain(&sheet, (0, SHEET)) };
        put(&sheet, &mut out);
    }
    for item in parts(clip, frame, fx, view) {
        match group_picture(&item, &like, &leaf) {
            Some((together, blend)) => {
                let group = Part { blend, ..plain(&together, (0, OWN)) };
                put(&group, &mut out);
            }
            None => {
                if let Layered::One(part) = &item {
                    put(part, &mut out);
                }
            }
        }
    }
    out.drop_clear_tiles();
    Some(out)
}

/// A frame laid out for the GPU (see [`nested_layout`]): the paper filling it, its pictures, and
/// the bytes of those made for it alone.
pub(crate) type Layout = (Option<[u8; 4]>, Vec<Layered<NestedPart>>, u64);

/// What [`frame_picture`] lays for frame `frame` of `clip` (a canvas of `canvas` pixels) drawn
/// `width` × `height`, laid out for the GPU (see `nested`), `fx` holding its effects' pictures:
/// the paper filling it when it shows, and its pictures bottom first with their groups and masks,
/// each placed as placing takes it (a move alone by whole pixels), a moved vector layer drawn
/// again in place as [`frame_picture`] draws it, a symbol layer showing its frame laid out in turn.
/// None when the frame isn't drawn at its canvas's size (or its camera's), as [`frame_picture`]
/// then draws it otherwise. With them, the bytes of the pictures made for it alone.
pub(crate) fn nested_layout(
    clip: &Clip,
    fx: &EffectCache,
    redrawn: &mut Redrawn,
    frame: u32,
    canvas: (u32, u32),
    width: u32,
    height: u32,
) -> Option<Layout> {
    let (w, h) = (width.max(1), height.max(1));
    let page = canvas;
    let (canvas, view, camera) =
        match clip.camera_at(frame).and_then(|(c, m)| Some(((c.width, c.height), m.inverse()?))) {
            Some((size, view)) => (size, view, true),
            None => (canvas, Affine::IDENTITY, false),
        };
    if canvas != (w, h) {
        return None;
    }
    let paper = clip.paper_colour_at(frame).premultiplied_bytes();
    let paper_page = clip.background_visible && camera && !clip.background_infinite;
    let fill = (clip.background_visible && !paper_page).then_some(paper);
    let made = std::cell::Cell::new(0u64);
    let laid = |p: &Part<'_>| {
        if p.source.1 != OWN && p.source.1 != FILLS {
            made.set(made.get() + p.pixels.painted_bytes());
        }
        NestedPart {
            id: picture_id(p.source.0, p.source.1, p.pixels),
            pixels: p.pixels.clone(),
            nested: p.nested.cloned(),
            opacity: p.opacity,
            blend: p.blend,
            matrix: snapped(p.matrix),
        }
    };
    let mut items = Vec::new();
    if paper_page {
        let (pw, ph) = (page.0.max(1), page.1.max(1));
        let mut sheet = Raster::new(pw, ph);
        sheet.paste(0, 0, pw, ph, &paper.repeat(pw as usize * ph as usize));
        items.push(Layered::One(laid(&Part { matrix: view, ..plain(&sheet, (0, SHEET)) })));
    }
    for item in parts(clip, frame, fx, view) {
        match &item {
            // laid alone: a moved vector layer drawn again where it shows
            Layered::One(part) => match part.vector {
                Some(art) if !is_identity(part.matrix) => {
                    let from = (part.pixels.stamp(), part.matrix, camera, (w, h));
                    let (drawn, again) = redrawn.picture(part.source.0, from, || {
                        let art = art.mapped(part.matrix);
                        if camera { art.render(w, h) } else { art.render_reaching(w, h) }
                    });
                    let source = (part.source.0, REDRAWN);
                    let before = made.get();
                    items.push(Layered::One(laid(&plain(&drawn, source).with(part))));
                    // (one drawn for a frame before is that frame's)
                    if again {
                        made.set(before);
                    }
                }
                _ => items.push(Layered::One(laid(part))),
            },
            // in a group every picture is placed
            _ => items.push(item.map(&mut |p| laid(p))),
        }
    }
    Some((fill, items, made.get()))
}

/// What a moved vector layer drawn again in place was drawn from: its picture as it is (by its
/// stamp), where it is moved to, whether a camera cuts it, and the size.
type RedrawnFrom = (u64, Affine, bool, (u32, u32));

/// The vector layers drawn again where they are moved to for the frames laid out last (see
/// [`nested_layout`]), by the layer's id: a part of a rig that lies where it lay is shown by the
/// picture it had, rather than drawn from its shapes again and sent to the GPU again at each frame.
#[derive(Clone, Debug, Default)]
pub(crate) struct Redrawn {
    kept: std::collections::HashMap<u64, (RedrawnFrom, Raster, u64)>,
    /// Counts the pictures asked for, so the ones asked for last are known.
    asked: u64,
}

impl Redrawn {
    /// The most bytes of them kept (the last one always is).
    const MOST: u64 = 48 << 20;

    /// Layer `id`'s picture drawn from `from`: the one kept, or the one `draw` makes; and whether
    /// it was kept.
    fn picture(&mut self, id: u64, from: RedrawnFrom, draw: impl FnOnce() -> Raster) -> (Raster, bool) {
        self.asked += 1;
        let asked = self.asked;
        if let Some((was, picture, used)) = self.kept.get_mut(&id)
            && *was == from
        {
            *used = asked;
            return (picture.clone(), true);
        }
        let picture = draw();
        self.kept.insert(id, (from, picture.clone(), asked));
        let mut bytes: u64 = self.kept.values().map(|(_, p, _)| p.painted_bytes()).sum();
        while bytes > Self::MOST && self.kept.len() > 1 {
            let oldest = self.kept.iter().min_by_key(|(_, (_, _, used))| *used).map(|(id, _)| *id);
            let Some((_, gone, _)) = oldest.and_then(|id| self.kept.remove(&id)) else { break };
            bytes = bytes.saturating_sub(gone.painted_bytes());
        }
        (picture, false)
    }
}

/// The number the frames of the export's smoothing passes (see [`smoothing_layout`]) are laid out
/// under, and that of the groups they lay together once: apart from symbols' clips.
const SMOOTHING_PASS: u64 = u64::MAX - 1;
const SMOOTHING_GROUP: u64 = u64::MAX - 2;

/// A frame smoothed as [`frame_smoothed`] smooths it, laid out for the GPU (see
/// [`smoothing_layout`]): each pass a frame of its own of the export's size, made when asked for,
/// to be averaged as the processor averages its drawings (each channel's bytes summed, the sum's
/// nearest whole share).
#[derive(Clone, Debug)]
pub struct SmoothingLayout {
    frame: u32,
    size: (u32, u32),
    /// The paper filling each pass, if it does.
    fill: Option<[u8; 4]>,
    /// Where each pass is shifted to (output pixels).
    shifts: Vec<(f32, f32)>,
    items: Vec<Laid>,
}

/// What a pass lays, bottom first.
#[derive(Clone, Debug)]
enum Laid {
    /// A picture, its map as its layer has it (each pass places it as the processor does), and,
    /// for a vector layer, its shapes (drawn again where the pass shows them) and its source.
    Picture { part: NestedPart, vector: Option<(VectorArt, u64)> },
    /// A group's pictures laid together (the same frame in every pass), laid in its mode.
    Group { frame: Arc<Nested>, blend: BlendMode },
}

impl SmoothingLayout {
    /// How many passes it has.
    pub fn len(&self) -> usize {
        self.shifts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shifts.is_empty()
    }

    /// Each pass's size (the export's).
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Pass `k` laid out as the processor draws it: every picture where it shows, a move alone to
    /// whole pixels, then (but for the first pass) shifted exactly, blended between pixels; each
    /// group laid as one picture, shifted alike; a vector layer drawn again where it then shows.
    /// Its frame's `made` tells the bytes of the vector layers drawn for it.
    pub fn pass(&self, k: usize) -> Arc<Nested> {
        let shift = self.shifts.get(k).copied().unwrap_or((0.0, 0.0));
        let shifted = shift != (0.0, 0.0);
        let nudge = Affine::translate(crate::geom::Vec2::new(shift.0, shift.1));
        let (w, h) = self.size;
        let mut made = 0u64;
        let blank = Raster::new(1, 1);
        let items = self
            .items
            .iter()
            .map(|laid| match laid {
                Laid::Picture { part, vector } => {
                    let matrix = if shifted { snapped(part.matrix).then(nudge) } else { part.matrix };
                    match vector {
                        // drawn again where it shows (as the processor draws a vector layer moved)
                        Some((art, source)) if !is_identity(matrix) => {
                            let drawn = art.mapped(matrix).render(w, h);
                            made += drawn.painted_bytes();
                            Layered::One(NestedPart {
                                id: picture_id(*source, REDRAWN, &drawn),
                                pixels: drawn,
                                nested: None,
                                matrix: Affine::IDENTITY,
                                ..part.clone()
                            })
                        }
                        // (shifted, placed exactly; else a move alone to whole pixels, as placing
                        // does it)
                        _ => Layered::One(NestedPart {
                            matrix: if shifted { matrix } else { snapped(matrix) },
                            ..part.clone()
                        }),
                    }
                }
                Laid::Group { frame, blend } => Layered::One(NestedPart {
                    id: frame.key | crate::nested::NESTED_BIT,
                    pixels: blank.clone(),
                    nested: Some(frame.clone()),
                    opacity: 1.0,
                    blend: *blend,
                    matrix: if shifted { nudge } else { Affine::IDENTITY },
                }),
            })
            .collect();
        Arc::new(Nested::new(SMOOTHING_PASS, self.frame, self.size, self.fill, items, made))
    }
}

/// Frame `frame` of `clip` (a canvas of `canvas` pixels) smoothed as [`frame_smoothed`] smooths it,
/// laid out for the GPU: each of `aa`'s passes (see [`jitters`]) a frame of its own of the export's
/// size, laid as the processor draws that pass (see [`SmoothingLayout::pass`]), the paper filling
/// it. Effects worked on within `cap` pixels a side, bones matched by `ids`. None where the
/// processor draws it once (one pass, or nothing moved unless always smoothed) or the GPU doesn't
/// draw it this way: another size than its canvas's (or its camera's), or Nearest resampling.
#[allow(clippy::too_many_arguments)]
pub fn smoothing_layout(
    clip: &Clip,
    ids: &FileIds,
    frame: u32,
    canvas: (u32, u32),
    width: u32,
    height: u32,
    resampling: Resampling,
    cap: u32,
    aa: Antialiasing,
) -> Option<SmoothingLayout> {
    let mut fx = EffectCache::default();
    fx.update(clip, frame, cap, ids);
    layout_with(clip, &fx, frame, canvas, (width, height), resampling, aa)
}

/// What an export makes of a frame to smooth (see [`smoothing`]).
#[derive(Debug)]
pub enum Smoothing {
    /// Its passes laid out for the GPU.
    Passes(SmoothingLayout),
    /// The frame drawn here as the processor draws it: once (nothing moved), or smoothed where
    /// the GPU doesn't draw it so.
    Drawn(Vec<u8>),
}

/// Frame `frame` of `clip` to be smoothed as [`frame_smoothed`] smooths it: its passes laid out
/// for the GPU (see [`smoothing_layout`]), else drawn here as [`frame_smoothed`] draws it; its
/// effects worked out once either way.
#[allow(clippy::too_many_arguments)]
pub fn smoothing(
    clip: &Clip,
    ids: &FileIds,
    frame: u32,
    canvas: (u32, u32),
    width: u32,
    height: u32,
    resampling: Resampling,
    cap: u32,
    aa: Antialiasing,
) -> Smoothing {
    let mut fx = EffectCache::default();
    fx.update(clip, frame, cap, ids);
    match layout_with(clip, &fx, frame, canvas, (width, height), resampling, aa) {
        Some(layout) => Smoothing::Passes(layout),
        None => Smoothing::Drawn(smoothed_with(clip, &fx, frame, canvas, width, height, resampling, aa)),
    }
}

/// [`smoothing_layout`] with the frame's effects worked out (`fx`).
fn layout_with(
    clip: &Clip,
    fx: &EffectCache,
    frame: u32,
    canvas: (u32, u32),
    (width, height): (u32, u32),
    resampling: Resampling,
    aa: Antialiasing,
) -> Option<SmoothingLayout> {
    if aa.passes <= 1 || resampling != Resampling::Standard {
        return None;
    }
    let (w, h) = (width.max(1), height.max(1));
    let page = canvas;
    let (canvas, view, camera) =
        match clip.camera_at(frame).and_then(|(c, m)| Some(((c.width, c.height), m.inverse()?))) {
            Some((size, view)) => (size, view, true),
            None => (canvas, Affine::IDENTITY, false),
        };
    if canvas != (w, h) {
        return None;
    }
    let paper = clip.paper_colour_at(frame).premultiplied_bytes();
    let paper_page = clip.background_visible && camera && !clip.background_infinite;
    let fill = (clip.background_visible && !paper_page).then_some(paper);
    let sheet = paper_page.then(|| {
        let (pw, ph) = (page.0.max(1), page.1.max(1));
        let mut sheet = Raster::new(pw, ph);
        sheet.paste(0, 0, pw, ph, &paper.repeat(pw as usize * ph as usize));
        sheet
    });
    let found = parts(clip, frame, fx, view);
    // (as the processor's first drawing tells: a picture moved, turned or scaled, the camera's
    // page among them)
    let moved = sheet.is_some() && !is_identity(view) || found.iter().any(holds_moved);
    if !(aa.always || moved) {
        return None;
    }
    let laid = |p: &Part<'_>, matrix: Affine| NestedPart {
        id: picture_id(p.source.0, p.source.1, p.pixels),
        pixels: p.pixels.clone(),
        nested: p.nested.cloned(),
        opacity: p.opacity,
        blend: p.blend,
        matrix,
    };
    let picture =
        |p: &Part<'_>| Laid::Picture { part: laid(p, p.matrix), vector: p.vector.map(|art| (art.clone(), p.source.0)) };
    let mut items = Vec::new();
    if let Some(sheet) = &sheet {
        items.push(picture(&Part { matrix: view, ..plain(sheet, (0, SHEET)) }));
    }
    for item in &found {
        // a group laid together once, as every pass lays it (its pictures where they show), its
        // own mode left for when it is laid
        let (inner, blend) = match item {
            Layered::One(p) => {
                items.push(picture(p));
                continue;
            }
            Layered::Masked { base, show_base, inverted, members, blend } => {
                let mut place = |p: &Part<'_>| laid(p, snapped(p.matrix));
                let base = base.iter().map(|i| i.map(&mut place)).collect();
                let members = members.iter().map(|i| i.map(&mut place)).collect();
                let inner = Layered::Masked {
                    base,
                    show_base: *show_base,
                    inverted: *inverted,
                    members,
                    blend: BlendMode::Normal,
                };
                (inner, *blend)
            }
            Layered::Group { items: grouped, opacity, blend, tint } => {
                let mut place = |p: &Part<'_>| laid(p, snapped(p.matrix));
                let grouped = grouped.iter().map(|i| i.map(&mut place)).collect();
                (Layered::Group { items: grouped, opacity: *opacity, blend: BlendMode::Normal, tint: *tint }, *blend)
            }
        };
        let frame = Arc::new(Nested::new(SMOOTHING_GROUP, frame, (w, h), None, vec![inner], 0));
        items.push(Laid::Group { frame, blend });
    }
    Some(SmoothingLayout { frame, size: (w, h), fill, shifts: jitters(aa.passes), items })
}

impl<'a> Part<'a> {
    /// It, with `from`'s opacity and mode.
    fn with(self, from: &Part<'_>) -> Part<'a> {
        Part { opacity: from.opacity, blend: from.blend, ..self }
    }
}

/// Every pixel of `out` (within its size; its tiles' parts past it left clear) set to `px`.
fn fill(out: &mut Raster, px: [u8; 4]) {
    let (w, h) = (out.width(), out.height());
    let whole = std::sync::Arc::new(crate::raster::Tile {
        px: px.repeat(crate::raster::TILE_BYTES / 4).into_boxed_slice(),
        version: crate::raster::next_version(),
    });
    let (cols, rows) = out.grid();
    for ty in 0..rows {
        for tx in 0..cols {
            let (x0, y0) = (tx * TILE, ty * TILE);
            let (n, m) = (TILE.min(w - x0), TILE.min(h - y0));
            if (n, m) == (TILE, TILE) {
                out.set_tile(tx, ty, Some(whole.clone()));
                continue;
            }
            let Some(tile) = out.tile_mut(tx, ty) else { continue };
            for row in tile.px.as_chunks_mut::<{ (TILE * 4) as usize }>().0.iter_mut().take(m as usize) {
                for p in row.as_chunks_mut::<4>().0.iter_mut().take(n as usize) {
                    *p = px;
                }
            }
        }
    }
}

/// A picture laid over this many tiles or more is laid on several threads (fewer aren't worth
/// their start).
const OVER_SHARED_FROM: usize = 16;

/// `src`'s tiles over `dst`'s (pictures from the same corner), pixel for pixel, with `mode`, as
/// [`over_raster`] lays them on a whole frame's pixels: cut to both pictures' sizes (with `past`,
/// what lies past them laid too, as far as `dst` reaches). A tile laid whole, at full strength,
/// normally, over none, with no clear pixel that holds colour, is shared; the others are laid on
/// up to eight threads when there are many.
fn over_tiles(dst: &mut Raster, src: &Raster, opacity: f32, mode: BlendMode, past: bool) {
    let (cols, rows) = src.grid();
    let (dw, dh) = (dst.width(), dst.height());
    let row_bytes = (TILE * 4) as usize;
    // each tile to lay: where, the upper's, the lower's, and how much of it across and down
    let mut work = Vec::new();
    for ty in 0..rows {
        for tx in 0..cols {
            let Some(tile) = src.tile(tx, ty) else { continue };
            let (x0, y0) = (tx * TILE, ty * TILE);
            let (n, m) = if past && x0 < dw && y0 < dh {
                (TILE as usize, TILE as usize)
            } else {
                let n = TILE.min(src.width().saturating_sub(x0)).min(dw.saturating_sub(x0)) as usize;
                (n, TILE.min(src.height().saturating_sub(y0)).min(dh.saturating_sub(y0)) as usize)
            };
            if n == 0 || m == 0 {
                continue;
            }
            let under = dst.tile(tx, ty);
            let whole = n == TILE as usize && m == TILE as usize;
            if whole
                && opacity == 1.0
                && mode == BlendMode::Normal
                && under.is_none()
                && tile.px.as_chunks::<4>().0.iter().all(|p| p[3] > 0 || *p == [0; 4])
            {
                dst.set_tile(tx, ty, Some(tile));
                continue;
            }
            work.push((tx, ty, tile, under, n, m));
        }
    }
    let lay = |(_, _, top, under, n, m): &(
        u32,
        u32,
        std::sync::Arc<crate::raster::Tile>,
        Option<std::sync::Arc<crate::raster::Tile>>,
        usize,
        usize,
    )| {
        let mut px = under.as_ref().map_or_else(|| vec![0u8; crate::raster::TILE_BYTES], |t| t.px.to_vec());
        for r in 0..*m {
            let at = r * row_bytes;
            if let (Some(d), Some(s)) = (px.get_mut(at..at + n * 4), top.px.get(at..at + n * 4)) {
                over(d, s, opacity, mode);
            }
        }
        px
    };
    let threads = std::thread::available_parallelism().map_or(1, |t| t.get()).min(8);
    let made: Vec<Vec<u8>> = if work.len() >= OVER_SHARED_FROM && threads >= 2 {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut made: Vec<(usize, Vec<u8>)> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..threads)
                .map(|_| {
                    scope.spawn(|| {
                        let mut mine = Vec::new();
                        loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(job) = work.get(i) else { break };
                            mine.push((i, lay(job)));
                        }
                        mine
                    })
                })
                .collect();
            workers.into_iter().filter_map(|w| w.join().ok()).flatten().collect()
        });
        made.sort_unstable_by_key(|(i, _)| *i);
        made.into_iter().map(|(_, px)| px).collect()
    } else {
        work.iter().map(lay).collect()
    };
    for ((tx, ty, ..), px) in work.iter().zip(made) {
        let tile = crate::raster::Tile { px: px.into_boxed_slice(), version: crate::raster::next_version() };
        dst.set_tile(*tx, *ty, Some(std::sync::Arc::new(tile)));
    }
    // (what lies past the canvas: only where `src` has tiles there)
    if past && src.has_beyond() {
        for (&(tx, ty), top) in src.beyond_tiles().iter().flat_map(|b| b.iter()) {
            let mut px = dst.tile_at(tx, ty).map_or_else(|| vec![0u8; crate::raster::TILE_BYTES], |t| t.px.to_vec());
            over(&mut px, &top.px, opacity, mode);
            if let Some(tile) = dst.tile_mut_at(tx, ty) {
                tile.px.copy_from_slice(&px);
            }
        }
        dst.mark_past_edge();
    }
}

/// As [`frame`], smoothed as `aa` says.
#[allow(clippy::too_many_arguments)]
pub fn frame_smoothed(
    clip: &Clip,
    ids: &FileIds,
    frame: u32,
    canvas: (u32, u32),
    width: u32,
    height: u32,
    resampling: Resampling,
    cap: u32,
    aa: Antialiasing,
) -> Vec<u8> {
    let mut fx = EffectCache::default();
    fx.update(clip, frame, cap, ids);
    smoothed_with(clip, &fx, frame, canvas, width, height, resampling, aa)
}

/// [`frame_smoothed`] with the frame's effects worked out (`fx`).
#[allow(clippy::too_many_arguments)]
fn smoothed_with(
    clip: &Clip,
    fx: &EffectCache,
    frame: u32,
    canvas: (u32, u32),
    width: u32,
    height: u32,
    resampling: Resampling,
    aa: Antialiasing,
) -> Vec<u8> {
    let (first, moved) = draw_once(clip, fx, frame, canvas, width, height, resampling, (0.0, 0.0));
    if aa.passes <= 1 || !(aa.always || moved) {
        return first;
    }
    let mut sum: Vec<u32> = first.iter().map(|v| u32::from(*v)).collect();
    let shifts = jitters(aa.passes);
    for &shift in shifts.iter().skip(1) {
        let (more, _) = draw_once(clip, fx, frame, canvas, width, height, resampling, shift);
        for (s, v) in sum.iter_mut().zip(&more) {
            *s += u32::from(*v);
        }
    }
    let n = shifts.len() as u32;
    sum.into_iter().map(|s| ((s + n / 2) / n).min(255) as u8).collect()
}

/// The frame drawn once, everything shifted `shift` output pixels; whether a picture on it is
/// moved, turned or scaled by its transform.
#[allow(clippy::too_many_arguments)]
fn draw_once(
    clip: &Clip,
    fx: &EffectCache,
    frame: u32,
    canvas: (u32, u32),
    width: u32,
    height: u32,
    resampling: Resampling,
    shift: (f32, f32),
) -> (Vec<u8>, bool) {
    let (w, h) = (width.max(1), height.max(1));
    let mut out = vec![0u8; w as usize * h as usize * 4];
    let page = canvas;
    // through the camera: its picture in place of the canvas
    let (canvas, view, camera) =
        match clip.camera_at(frame).and_then(|(c, m)| Some(((c.width, c.height), m.inverse()?))) {
            Some((size, view)) => (size, view, true),
            None => (canvas, Affine::IDENTITY, false),
        };
    let paper = clip.paper_colour_at(frame).premultiplied_bytes();
    let paper_page = clip.background_visible && camera && !clip.background_infinite;
    if clip.background_visible && !paper_page {
        for px in out.as_chunks_mut::<4>().0 {
            *px = paper;
        }
    }
    let same = canvas == (w, h);
    let (sx, sy) = (w as f32 / canvas.0.max(1) as f32, h as f32 / canvas.1.max(1) as f32);
    let mut scratch = Vec::new();
    let nearest = resampling != Resampling::Standard;
    let (cw, ch) = (canvas.0.max(1), canvas.1.max(1));
    // the shift in canvas pixels
    let nudge = Affine::translate(crate::geom::Vec2::new(shift.0 / sx, shift.1 / sy));
    let shifted = shift != (0.0, 0.0);
    let mut any_moved = false;
    let mut put = |part: &Part<'_>, out: &mut Vec<u8>| {
        any_moved |= !is_identity(part.matrix);
        // shifted: the picture where it shows (a move alone to whole pixels, as drawn once), then
        // the shift exactly
        let matrix = if shifted { snapped(part.matrix).then(nudge) } else { part.matrix };
        let moved = !is_identity(matrix);
        let sharp = resampling != Resampling::Nearest && (!same || moved);
        let placed;
        let pixels = if moved && !(sharp && part.vector.is_some()) {
            placed = if shifted {
                place_exact(part.pixels, matrix, cw, ch, nearest)
            } else {
                place(part.pixels, matrix, cw, ch, nearest)
            };
            &placed
        } else {
            part.pixels
        };
        let mode = part.blend;
        match (part.vector, sharp) {
            (Some(art), true) => {
                let drawn = art.mapped(matrix.then(Affine { a: sx, d: sy, ..Affine::IDENTITY })).render(w, h);
                over_raster(out, w, &drawn, part.opacity, mode);
            }
            _ if same => over_raster(out, w, pixels, part.opacity, mode),
            _ => {
                resample(pixels, w, h, nearest, &mut scratch);
                over(out, &scratch, part.opacity, mode);
            }
        }
    };
    let leaf = |part: &Part<'_>, dst: &mut Raster| {
        if is_identity(part.matrix) {
            lay(dst, part.pixels, part.opacity, part.blend);
        } else {
            lay(dst, &place(part.pixels, part.matrix, cw, ch, nearest), part.opacity, part.blend);
        }
    };
    let like = Raster::new(cw, ch);
    // a page through a camera: the canvas's rectangle where the camera sees it
    if paper_page {
        let mut sheet = Raster::new(page.0.max(1), page.1.max(1));
        sheet.paste(0, 0, page.0.max(1), page.1.max(1), &paper.repeat(page.0.max(1) as usize * page.1.max(1) as usize));
        let sheet = Part { matrix: view, ..plain(&sheet, (0, SHEET)) };
        put(&sheet, &mut out);
    }
    let mut grouped_moved = false;
    for item in parts(clip, frame, fx, view) {
        match group_picture(&item, &like, &leaf) {
            Some((together, blend)) => {
                grouped_moved |= holds_moved(&item);
                let group = Part { blend, ..plain(&together, (0, OWN)) };
                put(&group, &mut out);
            }
            None => {
                if let Layered::One(part) = &item {
                    put(part, &mut out);
                }
            }
        }
    }
    (out, any_moved || grouped_moved)
}

/// Whether a picture laid in `item` is moved, turned or scaled by its transform.
fn holds_moved(item: &Layered<Part<'_>>) -> bool {
    item.leaves().iter().any(|p| !is_identity(p.matrix))
}

/// One channel of `s` over `d` at `opacity`, `keep` being what is left of `d`.
fn blend(d: u8, s: u8, opacity: f32, keep: f32) -> u8 {
    round_u8(f32::from(s) * opacity + f32::from(d) * keep)
}

fn over_pixel(d: &mut [u8; 4], s: &[u8; 4], opacity: f32, mode: BlendMode) {
    if s[3] == 0 {
        return;
    }
    if mode != BlendMode::Normal {
        let under = d.map(|v| f32::from(v) / 255.0);
        let top = s.map(|v| f32::from(v) / 255.0 * opacity);
        *d = blend_pixel(under, top, mode).map(|v| round_u8(v * 255.0));
        return;
    }
    // opaque at full strength: nothing of `d` is left (the sums below give `s` itself)
    if s[3] == 255 && opacity == 1.0 {
        *d = *s;
        return;
    }
    let keep = 1.0 - f32::from(s[3]) / 255.0 * opacity;
    for (d, s) in d.iter_mut().zip(s) {
        *d = blend(*d, *s, opacity, keep);
    }
}

/// `src` (the same size as `dst`) over `dst` with `mode`.
fn over(dst: &mut [u8], src: &[u8], opacity: f32, mode: BlendMode) {
    for (d, s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
        over_pixel(d, s, opacity, mode);
    }
}

/// `src`'s tiles over `dst` (`width` across, the picture's size), pixel for pixel, with `mode`.
fn over_raster(dst: &mut [u8], width: u32, src: &Raster, opacity: f32, mode: BlendMode) {
    let (cols, rows) = src.grid();
    for ty in 0..rows {
        for tx in 0..cols {
            let Some(tile) = src.tile(tx, ty) else { continue };
            for (row, line) in tile.px.as_chunks::<{ (TILE * 4) as usize }>().0.iter().enumerate() {
                let y = ty * TILE + row as u32;
                if y >= src.height() {
                    break;
                }
                let x0 = tx * TILE;
                // a picture larger than the output is cut at its edges
                let n = TILE.min(src.width().saturating_sub(x0)).min(width.saturating_sub(x0)) as usize;
                if n == 0 {
                    continue;
                }
                let at = (y as usize * width as usize + x0 as usize) * 4;
                let Some(d) = dst.get_mut(at..at + n * 4) else { continue };
                let Some(s) = line.get(..n * 4) else { continue };
                over(d, s, opacity, mode);
            }
        }
    }
}

/// The source pixels (and their weights, adding up to 1) each of `out` output pixels takes along
/// an axis `size` source pixels long.
fn taps(size: u32, out: u32, nearest: bool) -> Vec<Vec<(u32, f32)>> {
    let (size, out) = (size.max(1), out.max(1));
    let scale = out as f32 / size as f32;
    let last = size - 1;
    (0..out)
        .map(|i| {
            let middle = (i as f32 + 0.5) / scale;
            if nearest {
                vec![((middle as u32).min(last), 1.0)]
            } else if scale < 1.0 {
                // the stretch of source pixels the output pixel covers, each by how much of it
                let (a, b) = (i as f32 / scale, (i + 1) as f32 / scale);
                let mut list = Vec::new();
                let mut x = a.floor();
                while x < b {
                    let w = (b.min(x + 1.0) - a.max(x)).max(0.0);
                    if w > 0.0 {
                        list.push(((x as u32).min(last), w * scale));
                    }
                    x += 1.0;
                }
                list
            } else {
                // between the two source pixels whose middles it lies between
                let u = (middle - 0.5).clamp(0.0, last as f32);
                let x0 = u.floor();
                let t = u - x0;
                let x0 = x0 as u32;
                if t <= 0.0 || x0 >= last { vec![(x0, 1.0)] } else { vec![(x0, 1.0 - t), (x0 + 1, t)] }
            }
        })
        .collect()
}

/// `src` brought to `width` × `height` into `out`.
pub(crate) fn resample(src: &Raster, width: u32, height: u32, nearest: bool, out: &mut Vec<u8>) {
    out.clear();
    out.resize(width as usize * height as usize * 4, 0);
    let across = taps(src.width(), width, nearest);
    let down = taps(src.height(), height, nearest);
    let empty: Vec<bool> = {
        let (cols, rows) = src.grid();
        (0..rows).flat_map(|ty| (0..cols).map(move |tx| (tx, ty))).map(|(tx, ty)| src.tile(tx, ty).is_none()).collect()
    };
    let cols = src.grid().0;
    let blank = |x: u32, y: u32| empty.get(((y / TILE) * cols + x / TILE) as usize).copied().unwrap_or(true);
    for (px, (y, x)) in
        out.as_chunks_mut::<4>().0.iter_mut().zip((0..height).flat_map(|y| (0..width).map(move |x| (y, x))))
    {
        let (Some(ys), Some(xs)) = (down.get(y as usize), across.get(x as usize)) else { continue };
        let mut sum = [0.0f32; 4];
        for &(sy, wy) in ys {
            for &(sx, wx) in xs {
                if blank(sx, sy) {
                    continue;
                }
                let p = src.pixel(sx, sy);
                let w = wx * wy;
                for (a, v) in sum.iter_mut().zip(p) {
                    *a += f32::from(v) * w;
                }
            }
        }
        for (p, v) in px.iter_mut().zip(sum) {
            *p = round_u8(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colour::Rgba;
    use crate::project::Project;
    use crate::transform::Transform;
    use crate::vector::{VectorArt, VectorShape};

    fn paint(r: &mut Raster, x0: u32, y0: u32, x1: u32, y1: u32, px: [u8; 4]) {
        for y in y0..y1 {
            for x in x0..x1 {
                let tile = r.tile_mut(x / TILE, y / TILE).unwrap();
                let at = (((y % TILE) * TILE + x % TILE) * 4) as usize;
                tile.px[at..at + 4].copy_from_slice(&px);
            }
        }
    }

    fn at(p: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [p[i], p[i + 1], p[i + 2], p[i + 3]]
    }

    #[test]
    fn anti_aliasing_averages_shifted_drawings_of_frames_with_moved_pictures() {
        // the passes: the middle, then evenly round a circle 0.49 across, adding up to nothing
        for n in [33, 17, 9] {
            let j = jitters(n);
            assert_eq!((j.len(), j[0]), (n, (0.0, 0.0)));
            assert!(j[1..].iter().all(|(x, y)| ((x * x + y * y).sqrt() - 0.49).abs() < 1e-5));
            let (sx, sy) = j.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x, b + y));
            assert!(sx.abs() < 1e-5 && sy.abs() < 1e-5);
        }
        assert_eq!(jitters(1), [(0.0, 0.0)]);
        let mut p = Project::new("t", 40, 40, 24);
        let clip = &mut p.scenes[0];
        paint(&mut clip.layers[0].drawings[0].layers[0].pixels, 10, 10, 30, 30, [255, 0, 0, 255]);
        let ids = FileIds::default();
        let high = Antialiasing { passes: 17, always: false };
        let draw = |clip: &Clip, aa| frame_smoothed(clip, &ids, 1, (40, 40), 40, 40, Resampling::Standard, 2048, aa);
        // nothing moved: Automatic draws it once, as without
        let plain = frame(clip, &ids, 1, (40, 40), 40, 40, Resampling::Standard, 2048);
        assert_eq!(draw(clip, high), plain);
        // Always Enabled: the square's edges soften a little, its middle stays
        let always = draw(clip, Antialiasing { passes: 17, always: true });
        assert_ne!(always, plain);
        assert_eq!(at(&always, 40, 20, 20), [255, 0, 0, 255]);
        // (over the white paper: red where it covers, white where not, pink between)
        let edge = [at(&always, 40, 9, 20)[1], at(&always, 40, 10, 20)[1]];
        assert!(edge.iter().any(|g| *g > 0 && *g < 255), "{edge:?}");
        // turned: its edges come out smoother than drawn once
        clip.layers[0].drawings[0].layers[0].transform = Transform { rotation: 0.3, ..Transform::default() };
        let once = frame(clip, &ids, 1, (40, 40), 40, 40, Resampling::Standard, 2048);
        let smooth = draw(clip, high);
        assert_ne!(once, smooth);
        let partial = |px: &[u8]| px.as_chunks::<4>().0.iter().filter(|p| p[1] > 0 && p[1] < 255).count();
        assert!(partial(&smooth) >= partial(&once), "{} {}", partial(&smooth), partial(&once));
        // one pass: as without
        assert_eq!(draw(clip, Antialiasing { passes: 1, always: true }), once);
    }

    #[test]
    fn a_scene_with_a_camera_is_drawn_through_it() {
        let mut p = Project::new("t", 100, 80, 24);
        let mut cam = p.new_camera_row((100, 80));
        let clip = &mut p.scenes[0];
        clip.background = Rgba::from_rgb_hex(0x0000FF);
        // red on the canvas's left half, green on its right
        paint(&mut clip.layers[0].drawings[0].layers[0].pixels, 0, 0, 50, 80, [255, 0, 0, 255]);
        paint(&mut clip.layers[0].drawings[0].layers[0].pixels, 50, 0, 100, 80, [0, 255, 0, 255]);
        // framing the canvas: as without it
        clip.layers.insert(0, cam.clone());
        let plain = frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert_eq!((at(&plain, 100, 10, 40), at(&plain, 100, 90, 40)), ([255, 0, 0, 255], [0, 255, 0, 255]));
        // a camera half as wide over the right half: all green, at the export's size
        if let Some(c) = cam.camera.as_mut() {
            c.width = 50;
        }
        cam.transform = cam.camera.unwrap().placed_on((150, 80));
        clip.layers[0] = cam.clone();
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 50, 80, Resampling::Standard, 2048);
        assert_eq!((at(&f, 50, 1, 40), at(&f, 50, 48, 40)), ([0, 255, 0, 255], [0, 255, 0, 255]));
        // turned a half turn: the halves swap; moved off the page: the paper shows only when it
        // fills everything (else only on its page)
        cam.transform = Transform { rotation: std::f32::consts::PI, ..cam.camera.unwrap().placed_on((100, 80)) };
        clip.layers[0] = cam.clone();
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 50, 80, Resampling::Standard, 2048);
        assert_eq!(at(&f, 50, 10, 40), [0, 255, 0, 255]);
        cam.transform.position = crate::geom::Vec2::new(500.0, 500.0);
        clip.layers[0] = cam;
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 50, 80, Resampling::Standard, 2048);
        assert_eq!(at(&f, 50, 25, 40), [0, 0, 0, 0]);
        clip.background_infinite = true;
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 50, 80, Resampling::Standard, 2048);
        assert_eq!(at(&f, 50, 25, 40), [0, 0, 255, 255]);
    }

    /// A stroke drawn past the page is kept, so a camera framing it shows it whole (it was cut at
    /// the page's edge); the export without a camera stays on the page.
    #[test]
    fn a_stroke_past_the_page_shows_through_a_camera_framing_it() {
        use crate::paint::{PaintMode, StrokePaint};
        let mut p = Project::new("t", 100, 80, 24);
        let mut cam = p.new_camera_row((100, 80));
        let clip = &mut p.scenes[0];
        // a line 12 above the page's top, from x 10 to 94 (a stroke is kept as far as a quarter
        // of the page past its edge, 20 above it here)
        let layer = &mut clip.layers[0].drawings[0].layers[0].pixels;
        let mut s = StrokePaint::round(layer, Rgba::BLACK, 1.0, PaintMode::Paint);
        let line: Vec<crate::brush::Dab> =
            (0..=12).map(|i| crate::brush::Dab::round(10.0 + 7.0 * i as f32, -12.0, 6.0)).collect();
        let r = s.add_dabs(&line);
        s.apply(layer, r);
        let plain = frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert!(plain.as_chunks::<4>().0.iter().all(|p| *p == [255, 255, 255, 255]));
        // a camera of the page's size framing it 40 higher: the line 28 below its top, over no
        // paper (the paper stays on its page, from 40 down)
        cam.transform = cam.camera.unwrap().placed_on((100, 0));
        clip.layers.insert(0, cam);
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        for x in [12, 50, 92] {
            assert_eq!(at(&f, 100, x, 28), [0, 0, 0, 255], "{x}");
        }
        assert_eq!(at(&f, 100, 50, 10), [0, 0, 0, 0]);
        assert_eq!(at(&f, 100, 50, 60), [255, 255, 255, 255]);
    }

    #[test]
    fn the_papers_effects_draw_nothing_and_its_keyed_colour_shows_on_each_frame() {
        use crate::easing::{EaseKind, Easing};
        use crate::effects::{self, Effect, EffectKind};
        use crate::keyframes::{KeyValue, RGB};
        let mut p = Project::new("t", 100, 80, 24);
        let blur_id = p.new_id();
        let key_id = p.new_id();
        let stroke_id = p.new_id();
        let shadow_id = p.new_id();
        let clip = &mut p.scenes[0];
        clip.background = Rgba::from_rgb_hex(0x0000FF);
        paint(&mut clip.layers[0].drawings[0].layers[0].pixels, 40, 30, 60, 50, [255, 0, 0, 255]);
        clip.layers[0].drawings[0].length = 10;
        let ids = FileIds::default();
        let plain = frame(clip, &ids, 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        // a blur, a chroma key keyed to the paper's blue, a stroke and a shadow on the paper
        let mut blur = Effect::new(blur_id, effects::GAUSSIAN_BLUR);
        blur.kind = EffectKind::GaussianBlur { radius: 30.0, clip_to_bounds: false };
        let mut key = Effect::new(key_id, effects::CHROMA_KEY);
        key.kind = EffectKind::ChromaKey { colour: Rgba::from_rgb_hex(0x0000FF), threshold: 0.5, feathering: 0.0 };
        let mut stroke = Effect::new(stroke_id, effects::STROKE);
        if let EffectKind::Stroke { width, .. } = &mut stroke.kind {
            *width = 20.0;
        }
        clip.paper.effects = vec![blur, key, stroke, Effect::new(shadow_id, effects::DROP_SHADOW)];
        let with = frame(clip, &ids, 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert!(with == plain, "the paper's effects changed the picture");
        // its colour keyed from blue on frame 1 to green on frame 5: green from frame 5 on, the
        // drawing over it as before
        let linear = Easing::new(EaseKind::Linear);
        let c = clip.paper.keyframes.channel_mut(crate::project::PAPER_COLOUR, RGB).unwrap();
        c.set(0, KeyValue::Other(serde_json::json!({"r": 0.0, "g": 0.0, "b": 1.0})), &linear);
        c.set(4, KeyValue::Other(serde_json::json!({"r": 0.0, "g": 1.0, "b": 0.0})), &linear);
        let first = frame(clip, &ids, 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert!(first == plain);
        let fifth = frame(clip, &ids, 5, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert_eq!((at(&fifth, 100, 5, 5), at(&fifth, 100, 50, 40)), ([0, 255, 0, 255], [255, 0, 0, 255]));
        let third = frame(clip, &ids, 3, (100, 80), 100, 80, Resampling::Standard, 2048);
        let mid = at(&third, 100, 5, 5);
        assert!(mid[1] > 20 && mid[2] > 20 && mid[3] == 255, "{mid:?}");
    }

    #[test]
    fn a_camera_framing_past_the_page_shows_a_page_paper_on_the_page_alone() {
        let mut p = Project::new("t", 100, 80, 24);
        let mut cam = p.new_camera_row((100, 80));
        let clip = &mut p.scenes[0];
        clip.background = Rgba::from_rgb_hex(0x0000FF);
        // a camera as big as the canvas, moved 50 right: its left half on the page's right half
        cam.transform.position.x += 50.0;
        clip.layers.insert(0, cam);
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert_eq!((at(&f, 100, 20, 40), at(&f, 100, 80, 40)), ([0, 0, 255, 255], [0, 0, 0, 0]));
        clip.background_infinite = true;
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert_eq!((at(&f, 100, 20, 40), at(&f, 100, 80, 40)), ([0, 0, 255, 255], [0, 0, 255, 255]));
    }

    /// A frame drawn into tiles has the pixels the frame drawn whole has (pasted into a picture):
    /// plain, moved, turned and vector layers, see-through ones, a mode, a mask, a row at half
    /// strength, clear pixels holding colour, the paper shown or not, through a camera or not, on a
    /// canvas whose edges cut its last tiles.
    #[test]
    fn a_frame_drawn_into_tiles_has_the_whole_frames_pixels() {
        use crate::blending::Blend;
        use crate::brush::BlendMode;
        use crate::geom::Vec2;
        let (w, h) = (300u32, 200u32);
        let mut p = Project::new("t", w, h, 24);
        let rows: Vec<AnimationLayer> = (0..5).map(|i| p.new_animation_layer(&format!("row {i}"))).collect();
        let mut vector = p.new_vector_layer("v");
        let tri = vec![vec![Vec2::new(20.0, 30.0), Vec2::new(150.0, 60.0), Vec2::new(60.0, 170.0)]];
        vector.vector =
            Some(VectorArt { shapes: vec![VectorShape::filled(&tri, Rgba::new(0.2, 0.6, 0.1, 0.8))].into() });
        vector.redraw();
        vector.transform = Transform { position: Vec2::new(30.0, -10.0), ..Transform::default() };
        let clip = &mut p.scenes[0];
        clip.layers.splice(0..0, rows);
        // an opaque block across tiles, and a soft one with clear pixels holding colour
        fn pic(l: &mut AnimationLayer) -> &mut Raster {
            &mut l.drawings[0].layers[0].pixels
        }
        paint(pic(&mut clip.layers[5]), 0, 0, 300, 130, [200, 10, 10, 255]);
        paint(pic(&mut clip.layers[5]), 64, 64, 128, 128, [12, 30, 40, 0]);
        paint(pic(&mut clip.layers[4]), 40, 20, 260, 190, [60, 60, 100, 128]);
        // turned, at 70 %
        paint(pic(&mut clip.layers[3]), 100, 50, 220, 160, [0, 90, 200, 255]);
        clip.layers[3].drawings[0].layers[0].transform = Transform { rotation: 0.4, ..Transform::default() };
        clip.layers[3].drawings[0].layers[0].opacity = 0.7;
        // multiplied
        paint(pic(&mut clip.layers[2]), 0, 100, 300, 200, [128, 200, 128, 255]);
        clip.layers[2].drawings[0].layers[0].blend = Blend::Mode(BlendMode::Multiply);
        // the vector layer moved, and over it a layer clipped to it, the row at half strength
        let top = {
            let mut t = clip.layers[1].drawings[0].layers[0].clone();
            t.id = 9_999;
            paint(&mut t.pixels, 0, 0, 300, 200, [250, 250, 0, 255]);
            t.masking.clipped = true;
            t
        };
        clip.layers[1].drawings[0].layers = vec![top, vector];
        clip.layers[1].opacity = 0.5;
        // moved by whole pixels
        paint(pic(&mut clip.layers[0]), 10, 10, 70, 90, [5, 5, 5, 255]);
        clip.layers[0].drawings[0].layers[0].transform =
            Transform { position: Vec2::new(-30.0, 75.0), ..Transform::default() };
        let ids = FileIds::default();
        let whole = |clip: &Clip, (cw, ch): (u32, u32)| {
            let bytes = frame(clip, &ids, 1, (w, h), cw, ch, Resampling::Standard, 2048);
            let mut r = Raster::new(cw, ch);
            r.paste(0, 0, cw, ch, &bytes);
            r.drop_clear_tiles();
            r
        };
        let same = |a: &Raster, b: &Raster, what: &str| {
            assert_eq!((a.width(), a.height()), (b.width(), b.height()), "{what}");
            assert_eq!(a.read_rect(a.bounds()), b.read_rect(b.bounds()), "{what}: the pixels");
            let (cols, rows) = a.grid();
            for ty in 0..rows {
                for tx in 0..cols {
                    assert_eq!(a.tile(tx, ty).is_some(), b.tile(tx, ty).is_some(), "{what}: tile {tx}, {ty}");
                }
            }
        };
        for shown in [true, false] {
            clip.background_visible = shown;
            let tiled = frame_picture(clip, &ids, 1, (w, h), w, h, 2048);
            same(&tiled, &whole(clip, (w, h)), &format!("paper {shown}"));
        }
        // through a camera of its own size (a symbol's clip drawn through its camera)
        let mut cam = p.new_camera_row((150, 100));
        cam.transform = cam.camera.unwrap().placed_on((300, 200));
        let clip = &mut p.scenes[0];
        clip.layers.insert(0, cam);
        let tiled = frame_picture(clip, &ids, 1, (w, h), 150, 100, 2048);
        same(&tiled, &whole(clip, (150, 100)), "through the camera");
        // asked for another size: brought to it as the frame is
        let tiled = frame_picture(clip, &ids, 1, (w, h), 75, 50, 2048);
        same(&tiled, &whole(clip, (75, 50)), "another size");
    }

    #[test]
    fn rows_and_layers_lie_over_the_paper_at_their_opacities() {
        let mut p = Project::new("t", 100, 80, 24);
        let clip = &mut p.scenes[0];
        clip.background = Rgba::from_rgb_hex(0x0000FF);
        paint(&mut clip.layers[0].drawings[0].layers[0].pixels, 10, 10, 30, 30, [255, 0, 0, 255]);
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert_eq!(at(&f, 100, 15, 15), [255, 0, 0, 255]);
        assert_eq!(at(&f, 100, 50, 50), [0, 0, 255, 255]);
        // half the row's opacity: half red over blue (laid as one group, eight bits a channel)
        clip.layers[0].opacity = 0.5;
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert_eq!(at(&f, 100, 15, 15), [128, 0, 127, 255]);
        // the paper hidden: clear where nothing is drawn
        clip.background_visible = false;
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert_eq!(at(&f, 100, 50, 50), [0, 0, 0, 0]);
        assert_eq!(at(&f, 100, 15, 15), [128, 0, 0, 128]);
        // a hidden row and a frame without a drawing show nothing
        clip.layers[0].visible = false;
        assert!(
            frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048).iter().all(|v| *v == 0)
        );
        clip.layers[0].visible = true;
        assert!(
            frame(clip, &FileIds::default(), 2, (100, 80), 100, 80, Resampling::Standard, 2048).iter().all(|v| *v == 0)
        );
    }

    #[test]
    fn masked_layers_and_rows_export_as_their_masks_lay_them() {
        use crate::mask::Masking;
        let mut p = Project::new("t", 100, 80, 24);
        let top = p.new_drawing_layer("top");
        let row = p.new_animation_layer("over");
        let clip = &mut p.scenes[0];
        clip.background_visible = false;
        let d = &mut clip.layers[0].drawings[0];
        d.layers.insert(0, top);
        // the base: a red square; over it, clipped: blue all over
        paint(&mut d.layers[1].pixels, 10, 10, 30, 30, [255, 0, 0, 255]);
        paint(&mut d.layers[0].pixels, 0, 0, 100, 80, [0, 0, 255, 255]);
        d.layers[0].masking.clipped = true;
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert_eq!(at(&f, 100, 15, 15), [0, 0, 255, 255]);
        assert_eq!(at(&f, 100, 50, 50), [0; 4]);
        // the base hiding itself, inside out: blue round the square only
        clip.layers[0].drawings[0].layers[1].masking = Masking { hidden: true, inverted: true, ..Masking::default() };
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 50, 40, Resampling::Standard, 2048);
        assert_eq!(at(&f, 50, 7, 7), [0; 4]);
        assert_eq!(at(&f, 50, 25, 25), [0, 0, 255, 255]);
        // a hidden base masks everything away (not inside out)
        let d = &mut clip.layers[0].drawings[0];
        d.layers[1].masking.inverted = false;
        d.layers[1].visible = false;
        assert!(
            frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048).iter().all(|v| *v == 0)
        );
        // rows: green all over on a row above, clipped to the row under it (now the square)
        let d = &mut clip.layers[0].drawings[0];
        d.layers[1].visible = true;
        d.layers[1].masking = Masking::default();
        d.layers[0].visible = false;
        clip.layers.insert(0, row);
        paint(&mut clip.layers[0].drawings[0].layers[0].pixels, 0, 0, 100, 80, [0, 255, 0, 255]);
        clip.layers[0].masking.clipped = true;
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert_eq!(at(&f, 100, 15, 15), [0, 255, 0, 255]);
        assert_eq!(at(&f, 100, 50, 50), [0; 4]);
    }

    #[test]
    fn layers_and_rows_with_modes_meet_what_is_under_them() {
        use crate::blending::Blend;
        use crate::brush::BlendMode;
        let mut p = Project::new("t", 100, 80, 24);
        let row = p.new_animation_layer("over");
        let clip = &mut p.scenes[0];
        clip.background = Rgba::from_rgb_hex(0x0000FF);
        // red on the left half of the bottom row; grey all over on a row above, multiplied
        paint(&mut clip.layers[0].drawings[0].layers[0].pixels, 0, 0, 50, 80, [255, 0, 0, 255]);
        clip.layers.insert(0, row);
        paint(&mut clip.layers[0].drawings[0].layers[0].pixels, 0, 0, 100, 80, [128, 128, 128, 255]);
        clip.layers[0].drawings[0].layers[0].blend = Blend::Mode(BlendMode::Multiply);
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert_eq!(at(&f, 100, 20, 20), [128, 0, 0, 255]);
        assert_eq!(at(&f, 100, 80, 20), [0, 0, 128, 255]);
        // the row in Normal of its own: its layer multiplies nothing under it, the grey lies over all
        clip.layers[0].blend = Blend::Mode(BlendMode::Normal);
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert_eq!(at(&f, 100, 20, 20), [128, 128, 128, 255]);
        // the row in Screen: the grey screened onto the red and the blue
        clip.layers[0].blend = Blend::Mode(BlendMode::Screen);
        let f = frame(clip, &FileIds::default(), 1, (100, 80), 100, 80, Resampling::Standard, 2048);
        assert_eq!(at(&f, 100, 20, 20), [255, 128, 128, 255]);
        assert_eq!(at(&f, 100, 80, 20), [128, 128, 255, 255]);
    }

    #[test]
    fn standard_averages_when_shrinking_and_blends_when_growing() {
        let mut p = Project::new("t", 4, 2, 24);
        let clip = &mut p.scenes[0];
        clip.background_visible = false;
        // white on the left half
        paint(&mut clip.layers[0].drawings[0].layers[0].pixels, 0, 0, 2, 2, [255, 255, 255, 255]);
        // halved: two pixels, each the average of two by two
        let f = frame(clip, &FileIds::default(), 1, (4, 2), 2, 1, Resampling::Standard, 2048);
        assert_eq!(at(&f, 2, 0, 0), [255; 4]);
        assert_eq!(at(&f, 2, 1, 0), [0; 4]);
        // to three across: the middle one half covered
        let f = frame(clip, &FileIds::default(), 1, (4, 2), 3, 2, Resampling::Standard, 2048);
        assert!((127..=128).contains(&at(&f, 3, 1, 0)[3]));
        // doubled: the edge blends, the far pixels stay as they were
        let f = frame(clip, &FileIds::default(), 1, (4, 2), 8, 4, Resampling::Standard, 2048);
        assert_eq!(at(&f, 8, 0, 0), [255; 4]);
        assert_eq!(at(&f, 8, 7, 0), [0; 4]);
        assert!((1..255).contains(&at(&f, 8, 4, 0)[3]));
        // nearest: no blend
        let f = frame(clip, &FileIds::default(), 1, (4, 2), 8, 4, Resampling::Nearest, 2048);
        assert_eq!((at(&f, 8, 3, 0)[3], at(&f, 8, 4, 0)[3]), (255, 0));
    }

    #[test]
    fn vector_layers_are_drawn_again_at_the_export_size_unless_nearest() {
        let mut p = Project::new("t", 20, 20, 24);
        let mut layer = p.new_vector_layer("v");
        let square = vec![vec![
            crate::geom::Vec2::new(5.0, 5.0),
            crate::geom::Vec2::new(15.0, 5.0),
            crate::geom::Vec2::new(15.0, 15.0),
            crate::geom::Vec2::new(5.0, 15.0),
        ]];
        layer.vector =
            Some(VectorArt { shapes: vec![VectorShape::filled(&square, Rgba::from_rgb_hex(0x000000))].into() });
        layer.redraw();
        let clip = &mut p.scenes[0];
        clip.background_visible = false;
        clip.layers[0].drawings[0].layers = vec![layer];
        // four times as big: the square's edge at 20 (drawn again, hard on the pixel grid)
        let sharp = frame(clip, &FileIds::default(), 1, (20, 20), 80, 80, Resampling::Standard, 2048);
        assert_eq!(at(&sharp, 80, 19, 40)[3], 0);
        assert_eq!(at(&sharp, 80, 20, 40)[3], 255);
        assert_eq!(
            sharp,
            frame(clip, &FileIds::default(), 1, (20, 20), 80, 80, Resampling::NearestWithSharpVectors, 2048)
        );
        // nearest takes the canvas's picture: the same, in blocks of four
        let blocky = frame(clip, &FileIds::default(), 1, (20, 20), 80, 80, Resampling::Nearest, 2048);
        assert_eq!(at(&blocky, 80, 20, 40), at(&blocky, 80, 23, 40));
    }

    #[test]
    fn layers_and_rows_with_effects_export_their_effects_pictures() {
        use crate::effects::{self, Effect};
        let mut p = Project::new("t", 40, 40, 24);
        let blur = Effect::new(p.new_id(), effects::GAUSSIAN_BLUR);
        let shadow = Effect::new(p.new_id(), effects::DROP_SHADOW);
        let clip = &mut p.scenes[0];
        clip.background_visible = false;
        paint(&mut clip.layers[0].drawings[0].layers[0].pixels, 10, 10, 20, 20, [255, 255, 255, 255]);
        let plain = frame(clip, &FileIds::default(), 1, (40, 40), 40, 40, Resampling::Standard, 2048);
        assert_eq!(at(&plain, 40, 8, 15)[3], 0);
        clip.layers[0].drawings[0].layers[0].effects.push(blur);
        let blurred = frame(clip, &FileIds::default(), 1, (40, 40), 40, 40, Resampling::Standard, 2048);
        assert!(at(&blurred, 40, 8, 15)[3] > 0);
        // a row's shadow, under its layers, at the row's opacity
        clip.layers[0].drawings[0].layers[0].effects.clear();
        clip.layers[0].effects.push(shadow);
        clip.layers[0].opacity = 0.5;
        let shadowed = frame(clip, &FileIds::default(), 1, (40, 40), 40, 40, Resampling::Standard, 2048);
        assert_eq!(at(&shadowed, 40, 15, 15), [128, 128, 128, 128]);
        assert!(at(&shadowed, 40, 32, 32)[3] > 0);
    }

    #[test]
    fn a_group_with_effects_exports_its_picture_at_its_opacity() {
        use crate::effects::{self, Effect};
        let mut p = Project::new("t", 40, 40, 24);
        let shadow = Effect::new(p.new_id(), effects::DROP_SHADOW);
        let mut g = p.new_row_group("G");
        g.effects.push(shadow);
        let clip = &mut p.scenes[0];
        clip.background_visible = false;
        clip.layers[0].depth = 1;
        clip.layers.insert(0, g);
        clip.settle_groups();
        paint(&mut clip.layers[1].drawings[0].layers[0].pixels, 10, 10, 20, 20, [255, 255, 255, 255]);
        // the group's shadow under what it holds, all of it at the group's opacity
        clip.layers[0].opacity = 0.5;
        let half = frame(clip, &FileIds::default(), 1, (40, 40), 40, 40, Resampling::Standard, 2048);
        assert_eq!(at(&half, 40, 15, 15), [128, 128, 128, 128]);
        assert!(at(&half, 40, 32, 32)[3] > 0);
        // its effects hidden: as it is, at its opacity
        clip.layers[0].effects[0].visible = false;
        let hidden = frame(clip, &FileIds::default(), 1, (40, 40), 40, 40, Resampling::Standard, 2048);
        assert_eq!(at(&hidden, 40, 32, 32)[3], 0);
        assert_eq!(at(&hidden, 40, 15, 15), [128, 128, 128, 128]);
    }

    /// A path layer filled with a gradient, moved, flipped and scaled by its transform, shows the
    /// gradient across its shape where the shape is drawn (white in its middle out to blue at its
    /// rim), whatever the export draws it again at.
    #[test]
    fn a_moved_path_layers_gradient_goes_with_its_shape() {
        use crate::geom::Vec2;
        use crate::vector::Paint;
        use crate::vector::path_layer::PathArt;
        let (w, h) = (200u32, 120u32);
        let mut p = Project::new("t", w, h, 24);
        // a 40 × 40 square at (0, 0): white round its middle, blue 20 out (its sides' middles)
        let fill = serde_json::json!({"g": {"v": 1, "t": 1, "s": [20, 20], "e": [20, 40], "g": {"v": 1, "c": [
            {"v": 1, "c": {"r": 1, "g": 1, "b": 1, "a": 1}, "l": 0},
            {"v": 1, "c": {"r": 0, "g": 0, "b": 1, "a": 1}, "l": 1}]}}});
        let outline = vec![Vec2::new(0.0, 0.0), Vec2::new(40.0, 0.0), Vec2::new(40.0, 40.0), Vec2::new(0.0, 40.0)];
        let shape = VectorShape { fill: Paint::read(Some(&fill)), ..VectorShape::filled(&[outline], Rgba::BLACK) };
        let mut layer = p.new_path_layer("square", PathArt { shape, ..PathArt::default() });
        // its middle to (130, 60), flipped and twice the size: it covers 90..170 × 20..100
        layer.transform = Transform {
            position: Vec2::new(130.0, 60.0),
            scale: Vec2::new(-2.0, 2.0),
            pivot: Some(Vec2::new(20.0, 20.0)),
            auto_pivot: false,
            ..Transform::default()
        };
        let row = p.new_animation_layer("row");
        let clip = &mut p.scenes[0];
        clip.layers.insert(0, row);
        clip.layers[0].drawings[0].layers = vec![layer];
        clip.background_visible = false;
        let f = frame(clip, &FileIds::default(), 1, (w, h), w, h, Resampling::Standard, 2048);
        // white at the shape's middle, blue at its sides' middles, blue-white halfway between
        let middle = at(&f, w, 130, 60);
        assert!(middle.iter().all(|&v| v >= 250), "{middle:?}");
        for (x, y) in [(91, 60), (168, 60), (130, 21), (130, 98)] {
            let [r, g, b, a] = at(&f, w, x, y);
            assert!(r <= 20 && g <= 20 && b >= 240 && a == 255, "({x}, {y}): {:?}", [r, g, b, a]);
        }
        let [r, _, b, _] = at(&f, w, 110, 60);
        assert!((115..=140).contains(&r) && b >= 250, "{:?}", at(&f, w, 110, 60));
    }
}
