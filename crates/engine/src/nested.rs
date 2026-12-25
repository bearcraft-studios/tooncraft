//! A symbol layer's frame laid out for the screen's GPU: what its clip's frame shows, as pictures
//! with their places, opacities and modes in their groups and masks, each symbol in it laid out
//! the same way in turn.
//!
//! The GPU lays each such frame in a picture of its own (the clip's canvas, or its camera's frame,
//! cut to its holder's canvas; only over the part its pictures reach), and its holder lays that
//! picture as it would lay the frame drawn on the processor (see `symbol`). The sums are the
//! processor's: each picture placed (blended between its four nearest pixels; a move alone by
//! whole pixels) and rounded to bytes, then laid over what is under it and rounded again; so the
//! screen shows what the processor would draw, within a level where the two round a sum on
//! either side of a half. Nothing is drawn on the processor for it but what the frame itself
//! makes (effects, keyed paths and text, moved vector layers drawn again in place).
//!
//! A symbol layer under effects the GPU runs (see [`chain_runs_on_gpu`]) has them carried with its
//! frame ([`Nested::effects`]): the GPU runs them over the frame's composite, as the processor runs
//! them over the frame drawn, so neither the frame nor its effects are made on the processor.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::brush::BlendMode;
use crate::effects::EffectKind;
use crate::geom::{Affine, IRect, Vec2};
use crate::layered::{Layered, colour_over};
use crate::project::DrawingLayer;
use crate::raster::{Packed, Raster};
use crate::transform::{back_map, mapped_bounds, pixel_under, place, whole_move};

/// A symbol's frame laid out (see the module).
#[derive(Clone, Debug)]
pub struct Nested {
    /// The same number, the same picture: its clip and size and everything it lays.
    pub key: u64,
    /// Its picture's size in pixels.
    pub size: (u32, u32),
    /// The part of it its pictures (or its paper) may cover, within its size; empty for none.
    pub area: IRect,
    /// Its clip's paper filling it (premultiplied), when that shows.
    pub paper: Option<[u8; 4]>,
    /// Back to front.
    pub items: Vec<Layered<NestedPart>>,
    /// The bytes of the pictures made for it alone (its effects', vector layers drawn again in
    /// place, a page's paper through a camera): the rest it shares with the project's layers.
    pub made: u64,
    /// The effects run over its composite, in order, each the GPU's to run (see [`runs_on_gpu`]):
    /// its picture is what they make of what it lays (see [`Nested::with_effects`]).
    pub effects: Vec<EffectKind>,
    /// The box its effects work over, a perspective or a warp among them, where that is told (within
    /// its area); else the box round what it paints, found there.
    pub over: Option<IRect>,
    /// With the working size of the effects' quality: what it lays is worked on at that full size,
    /// as the processor works on a group's picture (see [`Nested::group`]).
    pub full: Option<u32>,
    /// With the working size of the effects' quality: its effects work within that size, as the
    /// processor works on a picture larger than it (see [`Nested::made_smaller`]).
    pub smaller: Option<u32>,
}

/// Whether the GPU runs effect `kind` over a laid-out frame's composite as the processor runs it
/// over the frame drawn: the adjustments (each pixel's colour changed) and the pixelate (over the
/// box round what is painted, found there).
pub fn runs_on_gpu(kind: &EffectKind) -> bool {
    matches!(kind, EffectKind::Adjustments { .. } | EffectKind::Pixelate { .. })
}

/// The points a bending effect's picture lies among, in fractions of the box it bends (a
/// perspective's corners, a warp's points); none for any other effect.
pub fn bend_points(kind: &EffectKind) -> Option<Vec<Vec2>> {
    match kind {
        EffectKind::Perspective(p) => Some((0..4).map(|k| p.corner(k)).collect()),
        EffectKind::Warp(w) => {
            Some((0..crate::distort::WARP_SIDE * crate::distort::WARP_SIDE).map(|k| w.point(k)).collect())
        }
        _ => None,
    }
}

/// Whether the GPU runs the chain `effects` over a symbol's frame laid out, at the frame's own
/// pixels, as the processor runs it over the frame drawn: adjustments and pixelates (see
/// [`runs_on_gpu`]); or one perspective or warp (the frame's composite drawn through the bend's
/// triangles), last, alone or after pixelates. A pixelate or a second bend after a bend works
/// over the box the first drew into, and among adjustments the GPU's picture strays from the
/// processor's by more than a level: those chains stay the processor's.
pub fn chain_runs_on_gpu(effects: &[EffectKind]) -> bool {
    match effects.iter().filter(|k| bend_points(k).is_some()).count() {
        0 => effects.iter().all(runs_on_gpu),
        1 => effects.split_last().is_some_and(|(last, before)| {
            bend_points(last).is_some() && before.iter().all(|k| matches!(k, EffectKind::Pixelate { .. }))
        }),
        _ => false,
    }
}

/// How far past each side (left, top, right, bottom; whole pixels) the bend among `effects`
/// may carry what lies in a box no larger than `w` × `h`; nothing without a bend; none when
/// the bend's points aren't numbers.
fn bend_growth(effects: &[EffectKind], (w, h): (u32, u32)) -> Option<[i32; 4]> {
    let Some(points) = effects.iter().find_map(bend_points) else { return Some([0; 4]) };
    if !points.iter().all(|p| p.is_finite()) {
        return None;
    }
    let (w, h) = (w as f32, h as f32);
    let most = |v: f32, side: f32| (v.max(0.0) * side).ceil().min(1.0e6) as i32 + 1;
    let (mut lo, mut hi) = (Vec2::ZERO, Vec2::new(1.0, 1.0));
    for p in points {
        lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    Some([most(-lo.x, w), most(-lo.y, h), most(hi.x - 1.0, w), most(hi.y - 1.0, h)])
}

/// Whether the bend among `effects` (none: yes) draws what a frame covering `area` paints
/// within `cap` pixels a side as it is, never made smaller to fit: then the GPU's picture, drawn
/// at the frame's own pixels, is the processor's.
pub fn bends_within(effects: &[EffectKind], area: IRect, cap: u32) -> bool {
    let Some([l, t, r, b]) = bend_growth(effects, (area.width(), area.height())) else { return false };
    let (w, h) = (i64::from(area.width()), i64::from(area.height()));
    let grown = (w + i64::from(l) + i64::from(r)).max(h + i64::from(t) + i64::from(b));
    grown <= i64::from(cap.max(4)) - 2
}

/// One picture of a laid-out frame: its texture's number, its pixels or the symbol frame it shows,
/// its opacity and mode, and the map from its pixels to the frame's (a move alone by whole pixels).
#[derive(Clone, Debug)]
pub struct NestedPart {
    pub id: u64,
    pub pixels: Raster,
    pub nested: Option<Arc<Nested>>,
    pub opacity: f32,
    pub blend: BlendMode,
    pub matrix: Affine,
}

/// The numbers of the textures of a laid-out frame's pictures carry this bit (and never the two
/// above it): apart from those of the canvas's own layers.
pub const NESTED_BIT: u64 = 1 << 61;

/// What a source's picture is (see [`picture_id`]): its own pixels, its effects' picture, or the
/// paper filling a symbol.
pub const OWN: u8 = 0;
pub const EFFECTS: u8 = 1;
pub const FILLS: u8 = 2;

/// The texture number of picture `pixels` (drawn from what `source` names, as `kind` says): the
/// same for every copy of the same pixels, another for any other.
pub fn picture_id(source: u64, kind: u8, pixels: &Raster) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (source, kind, pixels.stamp(), pixels.packed_id(), pixels.width(), pixels.height()).hash(&mut h);
    NESTED_BIT | (h.finish() & (NESTED_BIT - 1))
}

impl NestedPart {
    /// Where it may cover the frame it is laid in (its pixels' painted part, or its symbol frame's
    /// area, mapped), told without unpacking its pixels.
    pub fn reach(&self) -> IRect {
        let own = match &self.nested {
            Some(n) => n.area,
            None => self.pixels.known_bounds(),
        };
        mapped_bounds(self.matrix, own)
    }
}

/// `r` grown out to whole tiles.
pub fn tile_aligned(r: IRect) -> IRect {
    if r.is_empty() {
        return r;
    }
    let t = crate::raster::TILE as i32;
    let down = |v: i32| v.div_euclid(t) * t;
    let up = |v: i32| v.saturating_add(t - 1).div_euclid(t) * t;
    IRect::new(down(r.x0), down(r.y0), up(r.x1), up(r.y1))
}

/// All of the plane a frame could hold.
const EVERYWHERE: IRect = IRect { x0: -(1 << 24), y0: -(1 << 24), x1: 1 << 24, y1: 1 << 24 };

/// Where `items` may cover their frame.
fn items_reach(items: &[Layered<NestedPart>]) -> IRect {
    items.iter().fold(IRect::EMPTY, |acc, item| {
        let r = match item {
            Layered::One(p) => p.reach(),
            // (kept where the base covers: within its reach; where it doesn't, within the run's,
            // but a shown base is opaque everywhere)
            Layered::Masked { base, inverted: false, .. } => items_reach(base),
            Layered::Masked { show_base: true, .. } => EVERYWHERE,
            Layered::Masked { members, .. } => items_reach(members),
            Layered::Group { items, .. } => items_reach(items),
        };
        acc.union(r)
    })
}

impl Nested {
    /// A frame of `size` laying `items` over `paper`, for clip `clip`'s frame `frame`, `made`
    /// bytes of its pictures made for it alone: its area and its number worked out.
    pub fn new(
        clip: u64,
        frame: u32,
        size: (u32, u32),
        paper: Option<[u8; 4]>,
        items: Vec<Layered<NestedPart>>,
        made: u64,
    ) -> Nested {
        let whole = IRect::new(0, 0, size.0 as i32, size.1 as i32);
        Nested::within(clip, frame, size, whole, paper, items, made)
    }

    /// As [`Nested::new`], its pictures showing anywhere within `bound` (a clip without a camera:
    /// past its canvas too, as far as its pictures reach there), its paper on its page only.
    pub fn within(
        clip: u64,
        frame: u32,
        size: (u32, u32),
        bound: IRect,
        paper: Option<[u8; 4]>,
        items: Vec<Layered<NestedPart>>,
        made: u64,
    ) -> Nested {
        let whole = IRect::new(0, 0, size.0 as i32, size.1 as i32);
        // what lies wholly past its bound lays nothing there (whatever its mode: laying nothing
        // leaves what is under it), so it is left out, its pictures never unpacked for it
        let mut items = items;
        items.retain(|item| !items_reach(std::slice::from_ref(item)).intersect(bound).is_empty());
        // (in whole tiles, as placing on the processor lays every pixel of the tiles it reaches:
        // a picture scaled up spreads a little past where its corners land)
        let reach = tile_aligned(items_reach(&items)).intersect(bound);
        let area = if paper.is_some() { whole.union(reach) } else { reach };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (clip, frame, size, paper).hash(&mut h);
        for item in &items {
            hash_item(item, &mut h);
        }
        let (key, effects) = (h.finish(), Vec::new());
        Nested { key, size, area, paper, items, made, effects, over: None, full: None, smaller: None }
    }

    /// What group or row `id` lays together on a canvas `size` (`items`, bottom first) under
    /// `effects` run over that as one picture, each the GPU's to run (see [`runs_on_gpu`]). With
    /// `full` (the quality's working size), the effects work at that full size, as the processor
    /// runs a pixelate over a group (see `effects::render::full_work`): what it lays is drawn
    /// that much larger over the box round its pictures' painted parts (each picture's box where
    /// its map puts it; a frame's found where it is composited), the effects run there and the
    /// result is averaged back. Its parts' maps are then as their layers have them (a move alone
    /// not yet made one by whole pixels: it is scaled first), and all of them count, whether or
    /// not they reach the canvas. What it lays shows within `bound` (the canvas, or as far past it
    /// as the processor's picture of it keeps).
    pub fn group(
        id: u64,
        size: (u32, u32),
        items: Vec<Layered<NestedPart>>,
        effects: Vec<EffectKind>,
        full: Option<u32>,
        bound: IRect,
    ) -> Nested {
        let area = tile_aligned(items_reach(&items)).intersect(bound);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (id, 0x6E_u8, size, full).hash(&mut h);
        for item in &items {
            hash_item(item, &mut h);
        }
        let key = Nested::effects_key(h.finish(), &effects);
        Nested { key, size, area, paper: None, items, made: 0, effects, over: None, full, smaller: None }
    }

    /// This frame with its effects worked on within `cap` pixels a side, as the processor works
    /// on a picture larger than that (see `effects::render::smaller_work` and `bent_work`): the box
    /// round what its composite paints made that much smaller first (or, under a perspective or a
    /// warp, drawn smaller by the bend), the effects run there and the result mixed back. Another
    /// picture, under a number of its own. Under a bend its area reaches further, within `bound`:
    /// twice as far as a pixel worked on that small covers, and two pixels more, past where the
    /// bend carries what it paints (where the processor's picture, mixed back, may land).
    pub fn made_smaller(self, cap: u32, bound: IRect) -> Nested {
        let cap = cap.max(4);
        let a = self.area;
        let area = if a.is_empty() || !self.effects.iter().any(|k| bend_points(k).is_some()) {
            a
        } else {
            let room = 2 * a.width().max(a.height()).div_ceil(cap - 2).min(1 << 20) as i32 + 2;
            IRect::new(a.x0 - room, a.y0 - room, a.x1 + room, a.y1 + room).intersect(bound)
        };
        Nested { key: Nested::smaller_key(self.key, cap), smaller: Some(cap), area, ..self }
    }

    /// The number of the frame numbered `key` worked on within `cap` (see [`Nested::made_smaller`]).
    pub fn smaller_key(key: u64, cap: u32) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (key, 0x57_u8, cap).hash(&mut h);
        h.finish()
    }

    /// The number of the frame numbered `key` under `effects` (see [`Nested::with_effects`]).
    pub fn effects_key(key: u64, effects: &[EffectKind]) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (key, 0xEF_u8, effects.len()).hash(&mut h);
        for kind in effects {
            match kind {
                EffectKind::Adjustments { hue, saturation, brightness, contrast } => {
                    (1u8, [hue, saturation, brightness, contrast].map(|v| v.to_bits())).hash(&mut h);
                }
                EffectKind::Pixelate { cell_size, pivot } => {
                    (2u8, cell_size, pivot.x.to_bits(), pivot.y.to_bits()).hash(&mut h);
                }
                EffectKind::Perspective(p) => {
                    (3u8, p.offsets.map(|o| (o.x.to_bits(), o.y.to_bits()))).hash(&mut h);
                }
                EffectKind::Warp(w) => {
                    let points = w.offsets.map(|o| (o.x.to_bits(), o.y.to_bits()));
                    (4u8, points, w.depths.map(f32::to_bits), w.custom).hash(&mut h);
                }
                _ => 0u8.hash(&mut h),
            }
        }
        h.finish()
    }

    /// The number of the frame numbered `key` whose effects work over the box `over` (none: as it
    /// is).
    pub fn over_key(key: u64, over: Option<IRect>) -> u64 {
        let Some(b) = over else { return key };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (key, 0x0B_u8, b.x0, b.y0, b.x1, b.y1).hash(&mut h);
        h.finish()
    }

    /// This frame with `effects` run over its composite after those it has (a chain the GPU
    /// runs: see [`chain_runs_on_gpu`]): another picture, under a number of its own, covering
    /// as much more as a bend among them may carry its picture over, within `bound` (where the
    /// processor's picture of the frame keeps what the effects make: its holder's canvas, or
    /// that picture's reach past it). They work over the box `over` (within `bound`) where one is
    /// given, else over the box round what the frame paints.
    pub fn with_effects(&self, effects: Vec<EffectKind>, over: Option<IRect>, bound: IRect) -> Nested {
        let key = Nested::over_key(Nested::effects_key(self.key, &effects), over);
        let mut all = self.effects.clone();
        all.extend(effects);
        // (what is bent lies in that box, or else anywhere in its area)
        let from = over.unwrap_or(self.area);
        let area = match bend_growth(&all, (from.width(), from.height())) {
            Some([l, t, r, b]) if !self.area.is_empty() && (over.is_some() || [l, t, r, b] != [0; 4]) => {
                let bent = IRect::new(from.x0 - l, from.y0 - t, from.x1 + r, from.y1 + b);
                self.area.union(bent).intersect(bound)
            }
            _ => self.area,
        };
        Nested { key, area, effects: all, over, ..self.clone() }
    }

    /// Every frame laid out in it, in turn (each once), those inside another before it, then
    /// itself last.
    pub fn in_order(self: &Arc<Nested>) -> Vec<Arc<Nested>> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        collect(self, &mut out, &mut seen);
        out
    }

    /// The packed pictures it lays (and the frames in it lay) that aren't unpacked yet, each once,
    /// into `out`; each marked as drawn in the frame shown now (kept unpacked until the next).
    pub fn packed(&self, out: &mut Vec<Arc<Packed>>, seen: &mut HashSet<u64>) {
        self.packed_marking(out, seen, true);
    }

    /// As [`Nested::packed`], those found marked as drawn now only with `mark` (a frame laid out
    /// ahead of being shown leaves them to be let go of as any picture read).
    pub fn packed_marking(&self, out: &mut Vec<Arc<Packed>>, seen: &mut HashSet<u64>, mark: bool) {
        if !seen.insert(self.key) {
            return;
        }
        for item in &self.items {
            for part in item.leaves() {
                match &part.nested {
                    Some(n) => n.packed_marking(out, seen, mark),
                    None => {
                        if mark {
                            part.pixels.mark_drawn();
                        }
                        if let Some(p) = part.pixels.packed_part().filter(|p| !p.is_unpacked())
                            && !out.iter().any(|q| Arc::ptr_eq(q, &p))
                        {
                            out.push(p);
                        }
                    }
                }
            }
        }
    }

    /// The colour it shows at point `(x, y)` of its pixels (premultiplied, 0..1), clear past its
    /// area: each picture's pixel under the point (not blended between pixels), laid as its groups
    /// and masks lay them, over its paper (on its page). Quick for a point, to look things up in (a
    /// thumbnail, the pipette) without drawing the frame.
    pub fn colour_at(&self, x: f32, y: f32) -> [f32; 4] {
        let a = self.area;
        if !(x >= a.x0 as f32 && y >= a.y0 as f32 && x < a.x1 as f32 && y < a.y1 as f32) {
            return [0.0; 4];
        }
        let page = x >= 0.0 && y >= 0.0 && x < self.size.0 as f32 && y < self.size.1 as f32;
        let under = self.paper.filter(|_| page).map_or([0.0; 4], |p| p.map(|v| f32::from(v) / 255.0));
        colour_over(under, &self.items, &|p: &NestedPart| {
            let back = back_map(p.matrix);
            let c = match &p.nested {
                Some(n) if n.effects.is_empty() => {
                    let q = back.map_or(Vec2::new(x, y), |m| m.apply(Vec2::new(x, y)));
                    n.colour_at(q.x, q.y)
                }
                // (a frame under effects: its picture, which they are made over when it is read)
                _ => pixel_under(&p.pixels, back, x, y).map(|v| f32::from(v) / 255.0),
            };
            (c.map(|v| v * p.opacity.clamp(0.0, 1.0)), p.blend)
        })
    }

    /// The box round what the processor's picture of it paints on its holder's canvas `page`, told
    /// from the pictures it lays without drawing it: `ink` gives the box round what a part's own
    /// picture paints (asked again for each frame a picture shows on: worth keeping by its id). A
    /// part turned or scaled is placed alone, and only when it may reach past the others. None where
    /// only the picture drawn tells: something see-through or erased, a run masked by a base that
    /// hides itself, or a picture reaching past the page. (The transform tool's box round a symbol
    /// layer had its whole frame drawn on the processor at each frame scrubbed to and each marker
    /// picked, the interface held meanwhile.)
    pub fn painted_on(&self, page: IRect, ink: &mut dyn FnMut(&NestedPart) -> IRect) -> Option<IRect> {
        // (adjustments change colours alone; worked on at another size, the edges change too)
        let colours_alone = self.effects.iter().all(|k| matches!(k, EffectKind::Adjustments { .. }));
        if self.paper.is_some() || !colours_alone || self.full.is_some() || self.smaller.is_some() {
            return None;
        }
        let mut known = IRect::EMPTY;
        // those turned or scaled, with the box they can't reach past
        let mut turned: Vec<(IRect, &NestedPart)> = Vec::new();
        let inside = IRect::from_size(self.size.0, self.size.1);
        for part in painting(&self.items)? {
            let inner = part.nested.as_ref().and_then(|n| n.painted_on(inside, ink));
            let own = inner.unwrap_or_else(|| ink(part));
            if own.is_empty() {
                continue;
            }
            let reach = match whole_move(part.matrix) {
                Some((x, y)) => IRect::new(own.x0 + x, own.y0 + y, own.x1 + x, own.y1 + y),
                None => mapped_bounds(part.matrix, own),
            };
            if reach.intersect(page) != reach {
                return None;
            }
            if whole_move(part.matrix).is_some() {
                known = known.union(reach);
            } else {
                turned.push((reach, part));
            }
        }
        // (the farthest reaching first: the others then mostly lie within it)
        turned.sort_by_key(|(r, _)| std::cmp::Reverse(u64::from(r.width()) * u64::from(r.height())));
        for (reach, part) in turned {
            if known.union(reach) != known {
                known =
                    known.union(place(&part.pixels, part.matrix, page.width(), page.height(), false).painted_bounds());
            }
        }
        Some(known)
    }

    /// A copy to look up many points in (see [`Nested::colour_at`]): each picture a lookup reads
    /// with its tiles taken once (see [`Raster::for_reading`]), each frame in it the same way (one
    /// copy for each frame however often it is laid).
    pub fn for_lookups(&self) -> Nested {
        self.for_lookups_with(&mut std::collections::HashMap::new())
    }

    fn for_lookups_with(&self, done: &mut std::collections::HashMap<u64, Arc<Nested>>) -> Nested {
        let mut part = |p: &NestedPart| {
            let (pixels, nested) = match p.nested.as_ref().filter(|n| n.effects.is_empty()) {
                // looked up through its frame: its own picture never read
                Some(n) => {
                    let ready = match done.get(&n.key) {
                        Some(ready) => Arc::clone(ready),
                        None => {
                            let ready = Arc::new(n.for_lookups_with(done));
                            done.insert(n.key, Arc::clone(&ready));
                            ready
                        }
                    };
                    (p.pixels.clone(), Some(ready))
                }
                None => (p.pixels.for_reading(), p.nested.clone()),
            };
            NestedPart { id: p.id, pixels, nested, opacity: p.opacity, blend: p.blend, matrix: p.matrix }
        };
        Nested {
            key: self.key,
            size: self.size,
            area: self.area,
            paper: self.paper,
            items: self.items.iter().map(|l| l.map(&mut part)).collect(),
            made: self.made,
            effects: self.effects.clone(),
            over: self.over,
            full: self.full,
            smaller: self.smaller,
        }
    }

    /// How many pictures it lays, those of the frames in it counted where each is laid.
    pub fn picture_count(&self) -> usize {
        self.items.iter().flat_map(Layered::leaves).map(|p| p.nested.as_ref().map_or(1, |n| n.picture_count())).sum()
    }
}

/// The pictures of `items` that paint what they lay: every one at full strength, a base shown under
/// its run the base alone (the run is kept where it covers). None when something else tells what is
/// painted.
fn painting(items: &[Layered<NestedPart>]) -> Option<Vec<&NestedPart>> {
    let mut out = Vec::new();
    for item in items {
        match item {
            Layered::One(p) if p.opacity >= 1.0 && p.blend != BlendMode::Erase => out.push(p),
            Layered::Group { items, opacity, blend, tint: None } if *opacity >= 1.0 && *blend != BlendMode::Erase => {
                out.extend(painting(items)?);
            }
            Layered::Masked { base, show_base: true, inverted: false, blend, .. } if *blend != BlendMode::Erase => {
                out.extend(painting(base)?);
            }
            _ => return None,
        }
    }
    Some(out)
}

fn collect(n: &Arc<Nested>, out: &mut Vec<Arc<Nested>>, seen: &mut HashSet<u64>) {
    if !seen.insert(n.key) {
        return;
    }
    for item in &n.items {
        for part in item.leaves() {
            if let Some(inner) = &part.nested {
                collect(inner, out, seen);
            }
        }
    }
    out.push(Arc::clone(n));
}

fn hash_item(item: &Layered<NestedPart>, h: &mut impl Hasher) {
    match item {
        Layered::One(p) => {
            (1u8, p.id, p.nested.as_ref().map(|n| n.key), p.opacity.to_bits(), p.blend.raw()).hash(h);
            [p.matrix.a, p.matrix.b, p.matrix.c, p.matrix.d, p.matrix.e, p.matrix.f].map(f32::to_bits).hash(h);
        }
        Layered::Masked { base, show_base, inverted, members, blend } => {
            (2u8, *show_base, *inverted, blend.raw()).hash(h);
            base.iter().for_each(|i| hash_item(i, h));
            3u8.hash(h);
            members.iter().for_each(|i| hash_item(i, h));
            4u8.hash(h);
        }
        Layered::Group { items, opacity, blend, tint } => {
            (5u8, opacity.to_bits(), blend.raw(), tint.map(|t| t.map(f32::to_bits))).hash(h);
            items.iter().for_each(|i| hash_item(i, h));
            6u8.hash(h);
        }
    }
}

/// The colour picture `pixels` shows at point `(x, y)` of the space `back` maps back into it (none:
/// its own), premultiplied, 0..1: a symbol's picture not drawn yet (see `symbol`) read from its
/// frame laid out (`nested`) instead, so that looking it up never draws it.
pub fn colour_under(pixels: &Raster, nested: Option<&Nested>, back: Option<Affine>, x: f32, y: f32) -> [f32; 4] {
    match nested.filter(|n| pixels.is_undrawn() && n.effects.is_empty()) {
        Some(n) => {
            let q = back.map_or(Vec2::new(x, y), |m| m.apply(Vec2::new(x, y)));
            n.colour_at(q.x, q.y)
        }
        None => pixel_under(pixels, back, x, y).map(|v| f32::from(v) / 255.0),
    }
}

/// Picture `pixels` and the frame `nested` it shows made ready to look up many points in with
/// [`colour_under`], as it looks them up: the pictures it reads with their tiles taken once (see
/// [`Raster::for_reading`] and [`Nested::for_lookups`]).
pub fn for_lookups(pixels: &Raster, nested: Option<&Nested>) -> (Raster, Option<Nested>) {
    match nested.filter(|n| pixels.is_undrawn() && n.effects.is_empty()) {
        Some(n) => (pixels.clone(), Some(n.for_lookups())),
        None => (pixels.for_reading(), None),
    }
}

/// The box round what layer `l` shows (see [`DrawingLayer::content_bounds`]), a symbol's picture not
/// drawn yet taking its frame's laid-out area instead (so that it isn't drawn for it).
pub fn shown_bounds(l: &DrawingLayer) -> IRect {
    match l.symbol.as_ref().and_then(|u| u.nested.as_ref()).filter(|_| l.pixels.is_undrawn()) {
        Some(n) if l.symbol.as_ref().is_some_and(|u| u.framed.is_none()) => n.area,
        _ => l.content_bounds(),
    }
}

/// The frame laid out for symbol layer `l`, shared, if it has one.
pub fn of_layer(l: &DrawingLayer) -> Option<&Arc<Nested>> {
    l.symbol.as_ref().and_then(|u| u.nested.as_ref())
}

/// The frame laid out for symbol layer `l`, if it has one.
pub fn of(l: &DrawingLayer) -> Option<&Nested> {
    l.symbol.as_ref().and_then(|u| u.nested.as_deref())
}

#[cfg(test)]
mod painted_tests;
#[cfg(test)]
mod still_tests;
