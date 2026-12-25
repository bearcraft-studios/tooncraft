//! The pictures effects make for a frame, kept until what they were made from changes.
//!
//! A drawing layer with effects shows the picture its effects make of it, in its own coordinates
//! (its transform places it after); a pixel layer reached by a rig of bones (its own, or one on a
//! group, row or group of rows round it: see `bones::bind`) shows it bent as the bones are posed
//! (see `bones::skin`), a vector or path layer its shapes bent point by point (`bones::vector`)
//! under its effects, and a text or symbol layer is placed where the bones carry it rigidly. A row
//! with effects shows its drawing's layers laid together where they show on the canvas (each with
//! its own effects, transform and opacity, masks laid as they show) with the row's effects run over
//! them, as one picture, at the row's opacity. A group
//! (of layers or of rows) with effects shows what it holds laid together the same way, at full
//! opacity in Normal, with its effects run over that, as one picture laid at its own opacity and
//! mode (Pass Through as Normal); groups inside groups first.
//!
//! A symbol layer whose frame is laid out for the screen's GPU (see `nested`), under effects the
//! GPU runs, has them carried with that frame instead (see [`EffectCache::nested`]): the GPU runs
//! them over the frame's composite, and the picture kept here is made, on the processor as any
//! other, only when something reads it.
//!
//! Pictures made for frames shown before are kept while their layers, groups and rows are out of
//! sight (within a budget of memory), so that a scene played again, or a frame gone back to, shows
//! them without making them again.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::render::FullPicture;
use super::timing::{self, EffectTime, Owner};
use super::{EffectKind, drawn_at, render};
use crate::bones::bind::{Bends, InScene, RowInScene};
use crate::bones::{self, Follows};
use crate::brush::BlendMode;
use crate::effects::Effect;
use crate::geom::{Affine, IRect};
use crate::group_loop::RowTime;
use crate::groups::{block_end, hidden_by};
use crate::keyframes::Keyframes;
use crate::layered::{Layered, clip_part, composite, drawing_part, lay, row_items};
use crate::mask::Masking;
use crate::nested::{self, Nested};
use crate::project::{AnimationLayer, Clip, Drawing, DrawingLayer, Id};
use crate::projfile::FileIds;
use crate::raster::Raster;
use crate::text::TextArt;
use crate::transform::{is_identity, mapped_bounds, place, snapped};
use crate::vector::VectorArt;

/// What a layer's picture can be drawn from again at another size: its shapes, or its text (with
/// its keys, at its frame).
#[derive(Clone, Copy)]
enum Redraw<'a> {
    Shapes(&'a VectorArt),
    Text(&'a TextArt, &'a Keyframes, i64),
}

/// What a picture shown comes from: its layer's, row's or group's id, which of its pictures it is
/// (see `nested::OWN`), and the frame laid out for the GPU it shows, if it shows one.
type From<'a> = (Id, u8, Option<&'a Arc<Nested>>);

/// A layer as it shows in its row: its picture, opacity, where it lies on the canvas, its mode,
/// what it can be drawn from again at another size, and what it comes from.
type Shown<'a> = (&'a Raster, f32, Affine, BlendMode, Option<Redraw<'a>>, From<'a>);

/// A picture a group's frame for the GPU keeps, to make the group's picture from on the processor
/// when that is read: with its opacity, where it lies and its mode.
type Own = (Raster, f32, Affine, BlendMode);

/// A row's turn and scale onto the canvas: none (rows aren't moved; their layers are).
const IDENTITY: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

/// One entry under a picture of effects: its picture's tiles' versions (none for a group or a
/// hidden layer), its opacity's bits, where it lies (the map's bits), and its masking, mode's
/// number, depth, whether it is a group and whether it shows.
type Source = (Vec<u64>, u32, [u32; 6], (Masking, i64, usize, bool, bool));

/// What a picture of effects was made from: the pictures under them (by their tiles' versions,
/// their opacities and where they show), the effects' settings and the working size; for a layer
/// bent by bones, every rig bending it, with its pose, its pull and where the layer lies in its
/// space.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    sources: Vec<Source>,
    effects: Vec<EffectKind>,
    cap: u32,
    bend: Option<Bends>,
}

fn bits(m: Affine) -> [u32; 6] {
    [m.a, m.b, m.c, m.d, m.e, m.f].map(f32::to_bits)
}

/// A picture's size and its tiles' versions: the same for the same pixels (copies share tiles). One
/// still packed by its stamp, and never unpacked for it: let go of and unpacked again, its tiles are
/// new ones (a scene whose pictures don't all stay unpacked had every shadow and blur in it made
/// again each time round).
fn fingerprint(r: &Raster) -> Vec<u64> {
    if r.packed_part().is_some() {
        return vec![u64::MAX - 1, r.stamp()];
    }
    let (cols, rows) = r.grid();
    let mut out = Vec::with_capacity((cols * rows) as usize + 2);
    out.push(u64::from(r.width()));
    out.push(u64::from(r.height()));
    out.extend((0..rows).flat_map(|ty| (0..cols).map(move |tx| (tx, ty))).map(|(tx, ty)| r.tile_version(tx, ty)));
    out
}

/// Every picture laid out in `items` (by its tiles' versions, opacity, place and mode) and how
/// they are laid (masks and groups), as numbers: the same for the same look.
fn shape_of(items: &[Layered<Shown<'_>>], out: &mut Vec<u64>) {
    for item in items {
        match item {
            Layered::One((r, opacity, m, mode, _, (_, _, frame))) => {
                out.push(1);
                // (a frame laid out for the GPU by its number: its picture is never drawn to be
                // told apart)
                match frame {
                    Some(n) => out.extend([u64::MAX, n.key]),
                    None => out.extend(fingerprint(r)),
                }
                out.push(u64::from(opacity.to_bits()));
                out.extend(bits(*m).map(u64::from));
                out.push(mode.raw().unsigned_abs());
            }
            Layered::Masked { base, show_base, inverted, members, blend } => {
                out.extend([2, u64::from(*show_base), u64::from(*inverted), blend.raw().unsigned_abs()]);
                shape_of(base, out);
                out.push(3);
                shape_of(members, out);
                out.push(4);
            }
            Layered::Group { items, opacity, blend, tint } => {
                out.extend([5, u64::from(opacity.to_bits()), blend.raw().unsigned_abs()]);
                out.extend(tint.iter().flatten().map(|v| u64::from(v.to_bits())));
                shape_of(items, out);
                out.push(6);
            }
        }
    }
}

/// What a group's picture is made from: what it holds laid out (`items`), its effects and the
/// working size.
fn group_key(items: &[Layered<Shown<'_>>], effects: Vec<EffectKind>, cap: u32) -> Key {
    let mut shape = Vec::new();
    shape_of(items, &mut shape);
    Key { sources: vec![(shape, 0, [0; 6], (Masking::default(), 0, 0, true, true))], effects, cap, bend: None }
}

/// A canvas the size of layer `l`'s picture.
fn canvas(l: &DrawingLayer) -> (u32, u32) {
    (l.pixels.width(), l.pixels.height())
}

/// `items` laid together on a clear canvas `w` × `h`, each picture where its map and then `to` put
/// it: shapes and text drawn again there (when `to` moves or scales them) rather than their
/// pictures stretched.
fn laid_out_at(items: &[Layered<Shown<'_>>], to: Affine, (w, h): (u32, u32)) -> Raster {
    let mut together = Raster::new(w, h);
    let plain = is_identity(to);
    composite(items, &mut together, &|&(r, opacity, m, mode, redraw, _): &Shown<'_>, dst: &mut Raster| {
        let m = if plain { m } else { m.then(to) };
        let drawn = match redraw.filter(|_| !plain) {
            Some(Redraw::Shapes(art)) => art.mapped(m).render(w, h),
            Some(Redraw::Text(t, keys, local)) => t.draw_mapped(keys, local, m, (w, h)),
            None if is_identity(m) && (r.width(), r.height()) == (w, h) => {
                lay(dst, r, opacity, mode);
                return;
            }
            None => place(r, m, w, h, false),
        };
        lay(dst, &drawn, opacity, mode);
    });
    together
}

/// The box round what `items` show, each where its map and then `to` put it (past the picture they
/// are laid on too).
fn items_bounds(items: &[Layered<Shown<'_>>], to: Affine) -> IRect {
    fn walk(items: &[Layered<Shown<'_>>], to: Affine, out: &mut IRect) {
        for item in items {
            match item {
                Layered::One((r, _, m, _, _, _)) => *out = out.union(mapped_bounds(m.then(to), r.content_bounds())),
                Layered::Masked { base, members, .. } => {
                    walk(base, to, out);
                    walk(members, to, out);
                }
                Layered::Group { items, .. } => walk(items, to, out),
            }
        }
    }
    let mut out = IRect::EMPTY;
    walk(items, to, &mut out);
    out
}

/// What the effects of a group or a row run over: what it holds drawn at the quality's full size,
/// or laid out as it shows.
enum Laid {
    Full(FullPicture),
    Plain(Raster),
}

/// A layer in a group or a row under a perspective or a warp, and where it lies on the canvas.
type Member<'a> = (&'a DrawingLayer, Affine);

/// What a [`Key`] holds of the layers `members` a bend's box is round, hidden ones too.
fn member_sources(members: &[Member<'_>]) -> Vec<Source> {
    let picture = |l: &DrawingLayer| match nested::of_layer(l) {
        Some(n) => vec![u64::MAX, n.key],
        None => fingerprint(&l.pixels),
    };
    members.iter().map(|&(l, m)| (picture(l), 1, bits(m), Default::default())).collect()
}

/// What `items` give `effects` to run over, each where its map and then `to` put it on a picture
/// `size` big: drawn at the quality's full size when they work there (and `items` show something),
/// else laid out as they show. A perspective or a warp works over all they show and the box of each
/// of the layers `members`, hidden ones too, as its handles have it: cut at the picture's edge, its
/// box shrank as something in it moved past the edge, and the rest was pushed.
fn laid_for(
    items: &[Layered<Shown<'_>>],
    members: &[Member<'_>],
    to: Affine,
    size: (u32, u32),
    cap: u32,
    effects: &[EffectKind],
) -> Laid {
    let started = std::time::Instant::now();
    let shows = items_bounds(items, to);
    let bounds = if render::laid_over_box(effects) {
        members.iter().fold(shows, |b, &(l, m)| b.union(mapped_bounds(m.then(to), l.bent_over())))
    } else {
        shows.intersect(IRect::from_size(size.0, size.1))
    };
    if render::needs_full_size(effects)
        && let Some(p) = FullPicture::draw(bounds, cap, |m, w, h| laid_out_at(items, to.then(m), (w, h)))
    {
        timing::record_as(timing::DRAWN_FULL_SIZE, started.elapsed());
        return Laid::Full(p);
    }
    let laid = Laid::Plain(laid_out_at(items, to, size));
    timing::record_as(timing::LAID_TOGETHER, started.elapsed());
    laid
}

/// Where a group's effects work when its own space isn't the canvas's (the group, or a group round
/// it, turned, flipped or scaled): what it holds laid in its own space on a picture `size` big over
/// the box round what of it the canvas shows, grown by that box's longer side each way (room for
/// its effects to spread or carry it) as far as the canvas reaches; `to` maps the canvas onto that
/// picture, `back` the picture onto the canvas.
#[derive(Clone, Copy, Debug)]
struct OwnSpace {
    to: Affine,
    back: Affine,
    size: (u32, u32),
}

impl OwnSpace {
    /// The own space of a group whose space maps onto the canvas by `space`, holding `items` (laid
    /// out on the canvas `size`): none while `space` only moves (effects work alike there), when it
    /// can't be undone, or when what it holds shows nothing.
    fn of(space: Affine, items: &[Layered<Shown<'_>>], size: (u32, u32)) -> Option<OwnSpace> {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
        if close(space.a, 1.0) && close(space.b, 0.0) && close(space.c, 0.0) && close(space.d, 1.0) {
            return None;
        }
        let inv = space.inverse().filter(|m| m.is_finite())?;
        let shows = items_bounds(items, Affine::IDENTITY).intersect(IRect::from_size(size.0, size.1));
        let held = mapped_bounds(inv, shows);
        if held.is_empty() {
            return None;
        }
        let grow = i32::try_from(held.width().max(held.height())).unwrap_or(i32::MAX / 4).min(1 << 24);
        let room = IRect::new(held.x0 - grow, held.y0 - grow, held.x1 + grow, held.y1 + grow);
        let shown = room.intersect(mapped_bounds(inv, IRect::from_size(size.0, size.1)));
        let pixels = u64::from(shown.width()) * u64::from(shown.height());
        if shown.is_empty() || pixels > crate::raster::MOST_CONTENT_PIXELS {
            return None;
        }
        let corner = crate::geom::Vec2::new(shown.x0 as f32, shown.y0 as f32);
        Some(OwnSpace {
            to: inv.then(Affine::translate(corner * -1.0)),
            back: Affine::translate(corner).then(space),
            size: (shown.width(), shown.height()),
        })
    }

    /// Where what it holds is laid (`to`) and on how big a picture: its own space when it has one,
    /// else the canvas `size`.
    fn laying(own: Option<&OwnSpace>, size: (u32, u32)) -> (Affine, (u32, u32)) {
        own.map_or((Affine::IDENTITY, size), |o| (o.to, o.size))
    }

    /// The map from the own space of a group (or row), which lies on the canvas by `space`, onto
    /// the picture its effects run over.
    fn onto_picture(own: Option<&OwnSpace>, space: Affine) -> Affine {
        own.map_or(space, |o| space.then(o.to))
    }

    /// What a [`Key`] holds of it.
    fn source(own: Option<&OwnSpace>) -> Option<Source> {
        own.map(|o| (vec![u64::from(o.size.0), u64::from(o.size.1)], 0, bits(o.to), Default::default()))
    }
}

/// What a picture at full size was drawn from: the pictures under it (as a [`Key`]'s), the working
/// size and the bend of bones.
type FullKey = (Vec<Source>, u32, Option<Bends>);

fn full_key(key: &Key) -> FullKey {
    (key.sources.clone(), key.cap, key.bend.clone())
}

/// The most memory the pictures kept for frames out of sight may hold, by default (see
/// [`EffectCache::set_budget`]).
pub const KEPT_BYTES: u64 = 512 << 20;

/// A layer whose bend by bones took this long or longer (a frame of a 60 Hz screen) is held bent
/// as it was while the transform tool drags it (see [`EffectCache::hold_bends`]).
pub const LIVE_BEND_MOST: Duration = Duration::from_millis(16);

/// A picture made for a frame shown before, kept while what it shows is out of sight: what it was
/// made from, the picture, the scene frame it was made for, the memory it holds, and when it was
/// kept (a count).
#[derive(Clone, Debug)]
struct Kept {
    key: Key,
    picture: Option<Raster>,
    frame: u32,
    bytes: u64,
    when: u64,
}

/// The pictures effects made, by the drawing layer's, row's or group's id; and where bones carry
/// text and symbol layers.
#[derive(Clone, Debug)]
pub struct EffectCache {
    entries: HashMap<Id, (Key, Option<Raster>)>,
    /// The scene frame each of `entries` was made for.
    made_at: HashMap<Id, u32>,
    placed: HashMap<Id, Affine>,
    /// The frames laid out for the GPU of symbol layers whose effects are carried with them, by
    /// the layer's id (see [`EffectCache::nested`]).
    carried: HashMap<Id, Arc<Nested>>,
    /// What layers, groups and rows whose effects work at the quality's full size show, drawn at
    /// that size: kept while only their effects change (a warp being dragged draws only the warp).
    full: HashMap<Id, (FullKey, FullPicture)>,
    /// The pictures made for frames shown before that this one doesn't show, within `budget`
    /// bytes all told (`kept_bytes`); see [`EffectCache::trim_kept`].
    kept: HashMap<Id, Vec<Kept>>,
    kept_bytes: u64,
    budget: u64,
    /// Counts the pictures kept, so the ones kept last are known.
    kept_count: u64,
    /// The frame being brought up to date, and the scene's length.
    frame: u32,
    length: u32,
    /// What each effect run took since they were last asked for (see [`EffectCache::take_times`]).
    times: Vec<EffectTime>,
    /// Whether bends are held (see [`EffectCache::hold_bends`]), and each held layer's maps into
    /// its rigs' spaces as the hold found it.
    hold: bool,
    held_maps: HashMap<Id, Vec<Affine>>,
    /// The last picture made of each layer bent by bones: what it took to make, and the layer's
    /// maps into its rigs' spaces it was bent at.
    bent_last: HashMap<Id, (Duration, Vec<Affine>)>,
    /// How many pictures were drawn at full size, and how many pictures effects made (for the
    /// tests).
    #[cfg(test)]
    draws: usize,
    #[cfg(test)]
    made: usize,
}

impl Default for EffectCache {
    fn default() -> EffectCache {
        EffectCache::with_budget(KEPT_BYTES)
    }
}

/// The scene being brought up to date: its rows' times, and the file's UUIDs (bones bound to layers
/// name them).
struct Scene<'a> {
    clip: &'a Clip,
    times: &'a [Option<RowTime>],
    ids: &'a FileIds,
}

impl EffectCache {
    /// An empty cache keeping pictures of frames out of sight within `budget` bytes.
    pub fn with_budget(budget: u64) -> EffectCache {
        EffectCache {
            entries: HashMap::new(),
            made_at: HashMap::new(),
            placed: HashMap::new(),
            carried: HashMap::new(),
            full: HashMap::new(),
            kept: HashMap::new(),
            kept_bytes: 0,
            budget,
            kept_count: 0,
            frame: 1,
            length: 1,
            times: Vec::new(),
            hold: false,
            held_maps: HashMap::new(),
            bent_last: HashMap::new(),
            #[cfg(test)]
            draws: 0,
            #[cfg(test)]
            made: 0,
        }
    }

    /// Keeps pictures of frames out of sight within `budget` bytes from now on (letting go of
    /// those past it).
    pub fn set_budget(&mut self, budget: u64) {
        self.budget = budget;
        self.trim_kept();
    }

    /// The memory the pictures kept for frames out of sight hold.
    pub fn kept_bytes(&self) -> u64 {
        self.kept_bytes
    }

    /// Whether it holds no picture at all (nothing it was brought up to date for has effects).
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.kept.is_empty() && self.full.is_empty()
    }

    /// Holds bends while `hold` (a drag of the transform tool under way): a layer bent by bones
    /// whose last bend took [`LIVE_BEND_MOST`] or longer is bent as it lay when the hold found it,
    /// that picture carried as the layer moves, scales or turns, and bent where it lies once the
    /// hold ends. A layer bent quicker is bent again wherever it goes. (A layer moved within a rig's
    /// reach was bent again at every move of the drag: on a phone, the frames came a second apart.)
    pub fn hold_bends(&mut self, hold: bool) {
        self.hold = hold;
        if !hold {
            self.held_maps.clear();
        }
    }

    /// Whether bends are held (see [`EffectCache::hold_bends`]).
    pub fn holds_bends(&self) -> bool {
        self.hold
    }

    /// Layer `id`'s bend `bend` (in its own space): while bends are held and its last bend was
    /// slow (see [`EffectCache::hold_bends`]), as the layer lay in its rigs' spaces in the picture
    /// shown as the hold began (a rig moving with the layer leaves its own the same, one it moves
    /// within doesn't; the first frame of a drag may come after its first moves).
    fn held_bend(&mut self, id: Id, bend: Option<Bends>) -> Option<Bends> {
        let bend = bend?;
        let Some((took, shown)) = self.bent_last.get(&id) else { return Some(bend) };
        if !(self.hold && *took >= LIVE_BEND_MOST) {
            return Some(bend);
        }
        // (the maps came from bends made: they turn back)
        bend.with_maps(self.held_maps.entry(id).or_insert_with(|| shown.clone()))
    }

    /// Lets go of the pictures drawn at the quality's full size (each can be large): drawn again
    /// when their effects next change. The pictures the effects made stay.
    pub fn let_full_go(&mut self) {
        self.full.clear();
    }

    /// What each effect run since the last ask took, with what it ran on (at most
    /// [`timing::TIMES_MOST`], the slowest), for the log's slow frames.
    pub fn take_times(&mut self) -> Vec<EffectTime> {
        std::mem::take(&mut self.times)
    }

    /// How many pictures effects made so far.
    #[cfg(test)]
    pub(crate) fn made(&self) -> usize {
        self.made
    }

    /// Takes every bend made so far for a slow one, so that they are held while bends are.
    #[cfg(test)]
    pub(crate) fn slow_bends(&mut self) {
        self.bent_last.values_mut().for_each(|(took, _)| *took = LIVE_BEND_MOST);
    }

    /// Puts the pictures shown aside for while effects aren't shown: none is shown (the layers show
    /// as they are), each kept as if out of sight (within the budget, as [`EffectCache::update`]
    /// keeps them), so a scene played again once effects show finds what it made before.
    pub fn set_aside(&mut self) {
        let shown: Vec<Id> = self.entries.keys().copied().collect();
        for id in shown {
            let at = self.made_at.remove(&id).unwrap_or(self.frame);
            if let Some((key, picture)) = self.entries.remove(&id) {
                self.keep(id, key, picture, at);
            }
        }
        self.made_at.clear();
        self.placed.clear();
        self.carried.clear();
        self.full.clear();
        self.trim_kept();
    }

    /// Whether `id`'s picture of `key` is at hand: made for this frame already, or kept from a
    /// frame before (taken back in). When it is to be made, a picture kept of it for this same
    /// frame is let go of (what it was made from has changed since); the one it shows now, made
    /// for another frame (its settings keyed, say), is kept for when that frame comes again.
    fn have(&mut self, id: Id, key: &Key) -> bool {
        if self.made_from(id, key) {
            return true;
        }
        let frame = self.frame;
        if let Some((old, picture)) = self.entries.remove(&id) {
            let at = self.made_at.remove(&id).unwrap_or(frame);
            if at != frame {
                self.keep(id, old, picture, at);
            }
        }
        let mut found = None;
        let mut freed = 0;
        if let Some(list) = self.kept.get_mut(&id) {
            if let Some(i) = list.iter().position(|k| k.key == *key) {
                found = Some(list.swap_remove(i));
            } else {
                list.retain(|k| {
                    let stale = k.frame == frame;
                    if stale {
                        freed += k.bytes;
                    }
                    !stale
                });
            }
            if list.is_empty() {
                self.kept.remove(&id);
            }
        }
        if let Some(k) = found {
            self.kept_bytes = self.kept_bytes.saturating_sub(k.bytes);
            self.made_at.insert(id, k.frame);
            self.entries.insert(id, (k.key, k.picture));
            return true;
        }
        self.kept_bytes = self.kept_bytes.saturating_sub(freed);
        self.made_at.insert(id, frame);
        #[cfg(test)]
        {
            self.made += 1;
        }
        false
    }

    /// Keeps `id`'s picture of `key`, made for scene frame `frame`, while it is out of sight.
    fn keep(&mut self, id: Id, key: Key, picture: Option<Raster>, frame: u32) {
        // the picture's tiles, and its key's numbers
        let bytes = picture.as_ref().map_or(0, Raster::painted_bytes)
            + key.sources.iter().map(|s| s.0.len() as u64 * 8).sum::<u64>();
        self.kept_count += 1;
        let when = self.kept_count;
        self.kept.entry(id).or_default().push(Kept { key, picture, frame, bytes, when });
        self.kept_bytes += bytes;
    }

    /// Lets go of kept pictures while they hold more than the budget, those whose frames come
    /// furthest ahead first (the scene played on from the frame shown, round and round, needs them
    /// last), of one frame the one kept last. So a scene longer than the budget holds, played round
    /// and round, keeps showing the frames kept first without making them again (letting go of the
    /// ones kept first would leave none to show).
    fn trim_kept(&mut self) {
        let (now, length) = (i64::from(self.frame), i64::from(self.length.max(1)));
        while self.kept_bytes > self.budget {
            let ahead = |k: &Kept| (i64::from(k.frame) - now).rem_euclid(length);
            let last = self
                .kept
                .iter()
                .flat_map(|(id, list)| list.iter().enumerate().map(move |(i, k)| ((ahead(k), k.when), *id, i)))
                .max_by_key(|(order, _, _)| *order);
            let Some((_, id, i)) = last else { break };
            if let Some(list) = self.kept.get_mut(&id) {
                if i < list.len() {
                    let k = list.swap_remove(i);
                    self.kept_bytes = self.kept_bytes.saturating_sub(k.bytes);
                }
                if list.is_empty() {
                    self.kept.remove(&id);
                }
            }
        }
    }

    /// The picture the effects of drawing layer or row `id` made for the frame last updated
    /// (none: show it as it is).
    pub fn get(&self, id: Id) -> Option<&Raster> {
        self.entries.get(&id).and_then(|(_, r)| r.as_ref())
    }

    /// Symbol layer `id`'s frame laid out for the GPU with the layer's effects carried (run over
    /// its composite there), for the frame last updated: shown in place of the picture
    /// [`EffectCache::get`] gives, which is then never read for it (reading it makes it on the
    /// processor). None: the layer shows that picture, or itself.
    pub fn nested(&self, id: Id) -> Option<&Arc<Nested>> {
        self.carried.get(&id)
    }

    /// Where layer `l` of `row` lies on the canvas with the row at `time`, `local` frames into its
    /// drawing: where bones carry it (a text or symbol layer reached by a posed rig, at the frame
    /// last updated), else where its transform puts it (with its Noise and Spin, `modifiers`).
    pub fn world(
        &self,
        row: &AnimationLayer,
        l: &DrawingLayer,
        time: &RowTime,
        local: i64,
        fps: u32,
        modifiers: bool,
    ) -> Affine {
        match self.placed.get(&l.id) {
            Some(m) => *m,
            None => row.world_at(l, time, local, fps, modifiers),
        }
    }

    /// Brings the pictures up to date for frame `frame` of `clip`, effects working within `cap`
    /// pixels a side: every visible drawing layer, group of layers, row and group of rows with
    /// effects drawing there (at the frame it shows, its looping groups' applied), or bent by bones,
    /// gets its picture (made again only when what it comes from changed); the others are let go.
    /// Bones bound to layers are matched by the UUIDs `ids` gives them.
    pub fn update(&mut self, clip: &Clip, frame: u32, cap: u32, ids: &FileIds) {
        let mut live = HashSet::new();
        (self.frame, self.length) = (frame, clip.length());
        self.placed.clear();
        let times = clip.row_times(frame);
        let scene = Scene { clip, times: &times, ids };
        for (r, (row, time)) in clip.layers.iter().zip(&times).enumerate() {
            let Some(time) = time.as_ref().filter(|_| row.visible) else { continue };
            let Some(d) = row.drawings.iter().find(|d| d.covers(time.frame)) else { continue };
            self.update_row(&scene, r, d, cap, &mut live);
        }
        // groups of rows, those inside others first
        let mut groups: Vec<usize> =
            (0..clip.layers.len()).filter(|&g| clip.layers.get(g).is_some_and(|r| r.is_group())).collect();
        groups.sort_by_key(|&g| Reverse(clip.layers.get(g).map_or(0, |r| r.depth)));
        for g in groups {
            self.update_row_group(clip, frame, g, times.get(g).and_then(Option::as_ref), cap, &mut live);
        }
        // what this frame doesn't show is kept for when it shows again, while the clip holds it
        // and within the scene
        let gone: Vec<Id> = self.entries.keys().filter(|id| !live.contains(id)).copied().collect();
        for id in gone {
            let at = self.made_at.remove(&id).unwrap_or(frame);
            if let Some((key, picture)) = self.entries.remove(&id) {
                self.keep(id, key, picture, at);
            }
        }
        self.made_at.retain(|id, _| live.contains(id));
        self.bent_last.retain(|id, _| live.contains(id));
        self.held_maps.retain(|id, _| live.contains(id));
        self.carried.retain(|id, _| live.contains(id));
        self.full.retain(|id, _| live.contains(id));
        let held = ids_in(clip);
        let length = self.length;
        let mut freed = 0;
        self.kept.retain(|id, list| {
            list.retain(|k| {
                let keep = held.contains(id) && k.frame <= length;
                if !keep {
                    freed += k.bytes;
                }
                keep
            });
            !list.is_empty()
        });
        self.kept_bytes = self.kept_bytes.saturating_sub(freed);
        self.trim_kept();
    }

    /// A picture laid as it is on the canvas, at `opacity` and `mode`: a group's effects' picture.
    fn effected(&self, id: Id, opacity: f32, mode: BlendMode) -> Option<Vec<Layered<Shown<'_>>>> {
        let from = (id, nested::EFFECTS, self.nested(id));
        self.get(id).map(|r| vec![Layered::One((r, opacity, Affine::IDENTITY, mode, None, from))])
    }

    /// The layers `range` of drawing `d` (shown by `row` at `time`) laid out where they show on the
    /// canvas, each with its effects' picture, a group with effects as its picture.
    fn layers_shown<'a>(
        &'a self,
        row: &'a AnimationLayer,
        d: &'a Drawing,
        (time, fps): (&RowTime, u32),
        range: Range<usize>,
    ) -> Vec<Layered<Shown<'a>>> {
        let local = i64::from(time.frame) - i64::from(d.start);
        let layer = |l: &'a DrawingLayer| {
            // a layer showing its own pixels can be drawn again from its shapes or text
            let own = self.get(l.id);
            // a symbol whose clip's paper fills everything: that paper under it (its own effects'
            // picture holds it already)
            if let Some(paper) = l.symbol.as_ref().and_then(|u| u.fills.as_ref()).filter(|_| own.is_none()) {
                let m = crate::symbol::FILL_EVERYWHERE;
                let under: Shown<'a> = (paper, 1.0, m, BlendMode::Normal, None, (l.id, nested::FILLS, None));
                let frame = l.symbol.as_ref().and_then(|u| u.nested.as_ref());
                let over: Shown<'a> = (
                    &l.pixels,
                    1.0,
                    self.world(row, l, time, local, fps, true),
                    BlendMode::Normal,
                    None,
                    (l.id, nested::OWN, frame),
                );
                return crate::layered::grouped(
                    l.blend,
                    l.opacity_at(local),
                    vec![Layered::One(under), Layered::One(over)],
                );
            }
            let redraw = match own {
                Some(_) => None,
                None => l
                    .shapes()
                    .map(Redraw::Shapes)
                    .or_else(|| l.text.as_ref().map(|t| Redraw::Text(t, &l.keyframes, local))),
            };
            let shown: Shown<'a> = (
                own.unwrap_or(&l.pixels),
                l.opacity_at(local),
                self.world(row, l, time, local, fps, true),
                l.blend.mode(),
                redraw,
                match own {
                    Some(_) => (l.id, nested::EFFECTS, self.nested(l.id)),
                    None => (l.id, nested::OWN, l.symbol.as_ref().and_then(|u| u.nested.as_ref())),
                },
            );
            vec![Layered::One(shown)]
        };
        drawing_part(d, local, range, layer, |g, opacity| self.effected(g.id, opacity, g.blend.mode()))
    }

    /// The layers `range` of drawing `d` (shown by `row` at `time`), hidden ones too, each with where
    /// it lies on the canvas.
    fn members<'a>(
        &self,
        row: &AnimationLayer,
        d: &'a Drawing,
        (time, fps): (&RowTime, u32),
        range: Range<usize>,
    ) -> Vec<Member<'a>> {
        let local = i64::from(time.frame) - i64::from(d.start);
        let layers = d.layers.get(range).unwrap_or_default().iter().filter(|l| !l.is_group());
        layers.map(|l| (l, self.world(row, l, time, local, fps, true))).collect()
    }

    /// The rows `range` of `clip` laid out as they show at scene frame `frame`, each with its
    /// effects' pictures, a group with effects as its picture.
    fn rows_shown<'a>(&'a self, clip: &'a Clip, frame: u32, range: Range<usize>) -> Vec<Layered<Shown<'a>>> {
        let rows = |row: &'a AnimationLayer, time: &RowTime| {
            let Some(d) = row.drawings.iter().find(|d| d.covers(time.frame)) else { return Vec::new() };
            if let Some(shown) = self.effected(row.id, row.opacity, row.blend.mode()) {
                return shown;
            }
            row_items(row, self.layers_shown(row, d, (time, clip.fps), 0..d.layers.len()))
        };
        clip_part(clip, frame, range, rows, |g, opacity| self.effected(g.id, opacity, g.blend.mode()))
    }

    /// The numbers picture `r` of `id` is known by in a key: its frame's number where it shows one
    /// laid out for the GPU (the one carrying `id`'s effects, else `own`, its symbol's), which is
    /// never drawn to be told apart; else its tiles' versions.
    fn print(&self, id: Id, r: &Raster, own: Option<&Arc<Nested>>) -> Vec<u64> {
        match self.nested(id).or(own.filter(|_| self.get(id).is_none())) {
            Some(n) => vec![u64::MAX, n.key],
            None => fingerprint(r),
        }
    }

    /// Group or row `id`'s effects carried with its frame laid out for the GPU (`carried`: the
    /// frame, and its pictures kept), on a canvas `size`; `was` the frame it had, kept while it is
    /// the same. Its picture here is made, on the processor from the pictures kept, only when read.
    fn carry(
        &mut self,
        id: Id,
        key: Key,
        was: Option<Arc<Nested>>,
        carried: (Nested, Vec<Layered<Own>>),
        size: (u32, u32),
    ) {
        let (frame, kept) = carried;
        // (what it lays past the canvas kept there: see [`group_frame`])
        let past = frame.area.intersect(IRect::from_size(size.0, size.1)) != frame.area;
        self.carried.insert(id, was.filter(|f| f.key == frame.key).unwrap_or_else(|| Arc::new(frame)));
        if self.have(id, &key) {
            return;
        }
        self.full.remove(&id);
        let (kinds, cap) = (key.effects.clone(), key.cap);
        let draw = move |_, _| {
            let none = (0, nested::OWN, None);
            let items: Vec<Layered<Shown<'_>>> = kept
                .iter()
                .map(|item| item.map(&mut |(r, opacity, m, mode)| (r, *opacity, *m, *mode, None, none)))
                .collect();
            match laid_for(&items, &[], Affine::IDENTITY, size, cap, &kinds) {
                Laid::Full(p) => p.apply(size, &kinds, cap, IDENTITY),
                Laid::Plain(together) => render::apply(&together, &kinds, cap, IDENTITY).unwrap_or(together),
            }
        };
        let made = Raster::drawn_when_read(size.0, size.1, past, Arc::new(draw));
        self.entries.insert(id, (key, Some(made)));
    }

    /// Whether `id`'s picture was made from `key`.
    fn made_from(&self, id: Id, key: &Key) -> bool {
        self.entries.get(&id).is_some_and(|(k, _)| k == key)
    }

    /// Whether `id`'s effects work at the quality's full size on a picture kept from what `key`
    /// names (only its effects changed).
    fn full_from(&self, id: Id, key: &Key) -> bool {
        render::needs_full_size(&key.effects) && self.full.get(&id).is_some_and(|(k, _)| *k == full_key(key))
    }

    /// Keeps `id`'s picture of `key`'s effects run over `laid` (what it holds laid together; none:
    /// its picture at full size kept from before), on a canvas `size`: run in its own space `own`
    /// when it has one (`laid` laid there), the result placed back on the canvas.
    fn keep_group(&mut self, id: Id, key: Key, laid: Option<Laid>, size: (u32, u32), own: Option<OwnSpace>) {
        let (work, linear) = match own {
            Some(o) => (o.size, [o.back.a, o.back.b, o.back.c, o.back.d]),
            None => (size, IDENTITY),
        };
        let made = match laid {
            Some(Laid::Plain(together)) => {
                self.full.remove(&id);
                render::apply(&together, &key.effects, key.cap, linear).or(Some(together))
            }
            Some(Laid::Full(p)) => {
                #[cfg(test)]
                {
                    self.draws += 1;
                }
                let made = p.apply(work, &key.effects, key.cap, linear);
                self.full.insert(id, (full_key(&key), p));
                Some(made)
            }
            None => self.full.get(&id).map(|(_, p)| p.apply(work, &key.effects, key.cap, linear)),
        };
        let made = match own {
            Some(o) => made.map(|m| place(&m, o.back, size.0, size.1, false)),
            None => made,
        };
        self.entries.insert(id, (key, made));
    }

    /// Group of rows `g` of `clip` at scene frame `frame` (`time` where it is in time): with effects
    /// drawing there and showing, its picture of what it holds.
    fn update_row_group(
        &mut self,
        clip: &Clip,
        frame: u32,
        g: usize,
        time: Option<&RowTime>,
        cap: u32,
        live: &mut HashSet<Id>,
    ) {
        let (Some(group), Some(time)) = (clip.layers.get(g), time) else { return };
        if !group.shows_on(time.frame) || hidden_by(&clip.layers, g, |r| !r.visible) {
            return;
        }
        let effects = drawn_at(&group.effects, i64::from(time.frame) - 1);
        if effects.is_empty() {
            return;
        }
        let inside = g + 1..block_end(&clip.layers, g);
        let rows = clip.layers.get(inside.clone()).unwrap_or_default();
        // holding no drawings: no picture (an old one let go)
        let Some(size) = rows.iter().flat_map(|r| &r.drawings).find_map(|d| d.layers.first()).map(canvas) else {
            return;
        };
        live.insert(group.id);
        let was = self.carried.remove(&group.id);
        let (mut key, own, carried) = {
            let items = self.rows_shown(clip, frame, inside.clone());
            // its effects work in its own space (its transform and the groups' round it place them)
            let space = group.group_matrix_in(time, true);
            let own = OwnSpace::of(space, &items, size);
            let effects = laid_by(effects, OwnSpace::onto_picture(own.as_ref(), space));
            let mut key = group_key(&items, effects, cap);
            key.sources.extend(OwnSpace::source(own.as_ref()));
            // carried for the GPU only while that space is the canvas's
            let carried = if own.is_none() { group_frame(&items, group.id, size, &key.effects, cap) } else { None };
            (key, own, carried)
        };
        if let Some(carried) = carried {
            self.carry(group.id, key, was, carried, size);
            return;
        }
        // (what a bend's box is round)
        let times = clip.row_times(frame);
        let mut members = Vec::new();
        if render::laid_over_box(&key.effects) {
            for (row, time) in rows.iter().zip(times.get(inside.clone()).unwrap_or_default()) {
                let Some(time) = time else { continue };
                let Some(d) = row.drawings.iter().find(|d| d.covers(time.frame)) else { continue };
                members.extend(self.members(row, d, (time, clip.fps), 0..d.layers.len()));
            }
            key.sources.extend(member_sources(&members));
        }
        if !self.have(group.id, &key) {
            let (to, at) = OwnSpace::laying(own.as_ref(), size);
            let ((), list) = timing::timed(|| {
                let laid = (!self.full_from(group.id, &key))
                    .then(|| laid_for(&self.rows_shown(clip, frame, inside), &members, to, at, cap, &key.effects));
                self.keep_group(group.id, key, laid, size, own);
            });
            timing::keep(&mut self.times, Owner::RowGroup, &group.name, list);
        }
    }

    /// Layer `l`'s effects drawing at `local` (at `at`), and the bend of the bones reaching it: the
    /// first shown Mesh or Warp effect takes the bones for its points (the layer itself is then
    /// left as it is); else see [`EffectCache::bones_of`]. Last, when bones bend it either way, its
    /// map into each rig's space it is bent at.
    fn effects_of(
        &mut self,
        scene: &Scene<'_>,
        at: &InScene<'_>,
        l: &DrawingLayer,
        local: i64,
    ) -> (Vec<EffectKind>, Option<Bends>, Option<Vec<Affine>>) {
        let Some(target) = l.effects.iter().find(|e| e.visible && bends_points(e)) else {
            let bend = self.bones_of(scene, at, l);
            let bent = bend.as_ref().map(Bends::maps);
            return (drawn_at(&l.effects, local), bend, bent);
        };
        let bend = at.effect_bend(scene.ids, target.id).and_then(|bend| {
            let (row, time) = (scene.clip.layers.get(at.row)?, scene.times.get(at.row)?.as_ref()?);
            bend.in_space(row.world_at(l, time, at.local(), scene.clip.fps, true))
        });
        let bend = self.held_bend(l.id, bend);
        let bent = bend.as_ref().map(Bends::maps);
        let effects = l
            .effects
            .iter()
            .filter(|e| e.visible && e.kind.draws())
            .map(|e| {
                let mut k = e.at(local);
                if let Some(bend) = bend.as_ref().filter(|_| e.id == target.id) {
                    match &mut k {
                        // (the box round what is painted read only here: reading it draws a
                        // picture drawn when read, a symbol's frame laid out for the GPU)
                        EffectKind::Warp(w) => *w = bend.warp_points(l.bent_over(), w),
                        EffectKind::Mesh(m) => m.shown = bend.mesh_points(m.shown_points()),
                        _ => {}
                    }
                }
                k
            })
            .filter(|k| !k.is_identity())
            .collect();
        (effects, None, bent)
    }

    /// Where the bones reaching layer `l` (at `at`) carry it: a text or symbol layer placed (kept
    /// in `placed`); for a pixel, vector or path layer, its bend in its own space.
    fn bones_of(&mut self, scene: &Scene<'_>, at: &InScene<'_>, l: &DrawingLayer) -> Option<Bends> {
        let how = bones::follows(l)?;
        let bend = at.bend(scene.ids)?;
        if how == Follows::Rigidly {
            let parent = at.parent_space()?;
            let t = bend.in_space(parent)?.rigid(l.transform_at(at.local(), scene.clip.fps, true))?;
            self.placed.insert(l.id, t.matrix().then(parent));
            return None;
        }
        let (row, time) = (scene.clip.layers.get(at.row)?, scene.times.get(at.row)?.as_ref()?);
        let bend = bend.in_space(row.world_at(l, time, at.local(), scene.clip.fps, true));
        self.held_bend(l.id, bend)
    }

    fn update_row(&mut self, scene: &Scene<'_>, r: usize, d: &Drawing, cap: u32, live: &mut HashSet<Id>) {
        let (Some(row), Some(Some(time))) = (scene.clip.layers.get(r), scene.times.get(r)) else { return };
        let fps = scene.clip.fps;
        let frame = time.frame;
        let local = i64::from(frame) - i64::from(d.start);
        for (i, l) in d.layers.iter().enumerate().filter(|(_, l)| l.visible && !l.is_group()) {
            // a layer bent by bones: a pixel layer's picture after its effects (as it is laid), a
            // vector or path layer's points before them; a text or symbol layer carried whole; or,
            // with a Mesh or Warp effect, only that effect's points
            let at = InScene { clip: scene.clip, times: scene.times, row: r, drawing: d, layer: i };
            let (effects, bend, bent) = self.effects_of(scene, &at, l, local);
            // (its frame with effects carried, if it had one: kept below while it is the same)
            let was_carried = self.carried.remove(&l.id);
            if effects.is_empty() && bend.is_none() {
                continue;
            }
            live.insert(l.id);
            // a symbol whose clip's paper fills everything round it: its effects run over that
            // paper too (over the box round its ink alone), the paper's colour part of what
            // they're made from
            let paper = l.symbol.as_ref().and_then(|u| u.fills.as_ref()).filter(|_| !effects.is_empty());
            // a symbol's frame laid out for the GPU under effects the GPU runs: carried with the
            // frame and run over its composite there, the picture here made only when read
            if let Some((n, smaller)) = carried_frame(l, &effects, cap).filter(|_| bend.is_none() && paper.is_none()) {
                let place = (Masking::default(), 0, 0, false, true);
                let over = carried_over(l, &effects);
                let mut sources = vec![(vec![n.key], CARRIED, [0; 6], place)];
                sources.extend(over.map(box_source));
                let key = Key { sources, effects, cap, bend: None };
                let number = Nested::over_key(Nested::effects_key(n.key, &key.effects), over);
                let number = if smaller { Nested::smaller_key(number, cap.max(4)) } else { number };
                // (what a bend carries past the page is kept, as [`render::apply`] keeps it: the
                // layer's own place may show it there)
                let past = render::laid_over_box(&key.effects);
                let frame = was_carried.filter(|f| f.key == number).unwrap_or_else(|| {
                    let bound = if past { l.pixels.reach() } else { kept_within(&l.pixels) };
                    let frame = n.with_effects(key.effects.clone(), over, bound);
                    Arc::new(if smaller { frame.made_smaller(cap.max(4), bound) } else { frame })
                });
                self.carried.insert(l.id, frame);
                if !self.have(l.id, &key) {
                    let (own, kinds) = (l.pixels.clone(), key.effects.clone());
                    let made = Raster::drawn_when_read(
                        own.width(),
                        own.height(),
                        own.has_beyond() || past,
                        Arc::new(move |_, _| {
                            render::apply_over(&own, over, &kinds, cap, IDENTITY).unwrap_or_else(|| own.clone())
                        }),
                    );
                    self.entries.insert(l.id, (key, Some(made)));
                }
                continue;
            }
            // a pixel layer under effects the GPU runs on its own pixels (adjustments): carried as
            // a frame of its picture and run over it there (made smaller there first where it is
            // larger than the working size), the picture here made only when read
            if bend.is_none()
                && let Some(frame) = pixel_frame(l, &effects, cap)
            {
                let place = (Masking::default(), 0, 0, false, true);
                let sources = vec![(fingerprint(&l.pixels), 0, bits(Affine::IDENTITY), place)];
                let key = Key { sources, effects, cap, bend: None };
                self.carried
                    .insert(l.id, was_carried.filter(|f| f.key == frame.key).unwrap_or_else(|| Arc::new(frame)));
                if !self.have(l.id, &key) {
                    let (own, kinds) = (l.pixels.clone(), key.effects.clone());
                    let made = Raster::drawn_when_read(
                        own.width(),
                        own.height(),
                        own.has_beyond(),
                        Arc::new(move |_, _| render::apply(&own, &kinds, cap, IDENTITY).unwrap_or_else(|| own.clone())),
                    );
                    self.entries.insert(l.id, (key, Some(made)));
                }
                continue;
            }
            // the effects work in the layer's own space; a shadow in global space reads its turn
            // and scale
            let m = self.world(row, l, time, local, fps, true);
            // only a shadow in global space reads the turn and scale: the others are made once
            let global = effects.iter().any(|k| matches!(k, EffectKind::DropShadow { global: true, .. }));
            let linear = if global { Affine { e: 0.0, f: 0.0, ..m } } else { Affine::IDENTITY };
            let place = (Masking::default(), 0, 0, false, true);
            // (a symbol's frame laid out for the GPU by its number: its picture, drawn again whenever
            // memory let go of it, is new each time, and its effects were made again with it)
            let own = nested::of_layer(l).map_or_else(|| fingerprint(&l.pixels), |n| vec![u64::MAX, n.key]);
            let mut sources = vec![(own, 0, bits(linear), place)];
            // the box its perspective or warp works over, where that isn't found in its picture
            let over = l.bend_box().filter(|_| paper.is_none() && render::laid_over_box(&effects));
            sources.extend(over.map(box_source));
            if let Some(p) = paper {
                sources.push((vec![u64::from(u32::from_le_bytes(p.pixel(1, 1)))], 1, [0; 6], place));
            }
            let key = Key { sources, effects, cap, bend };
            if !self.have(l.id, &key) {
                let papered = paper.map(|p| crate::symbol::over_paper(&l.pixels, p));
                let own = papered.as_ref().unwrap_or(&l.pixels);
                let size = (l.pixels.width(), l.pixels.height());
                let started = Instant::now();
                let bent_art =
                    key.bend.as_ref().filter(|_| !l.is_pixel()).and_then(|b| bones::vector::bent_art(l.shapes()?, b));
                let linear = [m.a, m.b, m.c, m.d];
                // shapes and text under a pixelate, halftone, perspective, mesh or warp are worked
                // on at the quality's full size (drawn there once while only the effects change)
                let full = render::needs_full_size(&key.effects);
                let art = bent_art.as_ref().or_else(|| l.shapes()).filter(|_| full);
                let text = l.text.as_ref().filter(|_| full && art.is_none());
                let (made, list) = timing::timed(|| match (art, text) {
                    (None, None) => {
                        // drawn past the picture's edges as far as it reaches, as the shapes unbent
                        // are: a bone may carry a shape out of its layer's own box
                        let shaped = bent_art.as_ref().map(|art| art.render_reaching(size.0, size.1));
                        let made = render::apply_over(shaped.as_ref().unwrap_or(own), over, &key.effects, cap, linear);
                        match &key.bend {
                            Some(bend) if l.is_pixel() => {
                                let started = std::time::Instant::now();
                                let bent = bones::skin::bent(made.as_ref().unwrap_or(&l.pixels), bend).or(made);
                                timing::record_as(timing::BENT_BY_BONES, started.elapsed());
                                bent
                            }
                            _ => made.or(shaped),
                        }
                    }
                    (art, text) => {
                        let fkey = full_key(&key);
                        if self.full.get(&l.id).is_none_or(|(k, _)| *k != fkey) {
                            let started = std::time::Instant::now();
                            let drawn = match (art, text) {
                                (Some(art), _) => {
                                    FullPicture::draw(art.bounds(), cap, |m, w, h| art.mapped(m).render(w, h))
                                }
                                (None, Some(t)) => FullPicture::draw(t.bounds(), cap, |m, w, h| {
                                    t.draw_mapped(&l.keyframes, local, m, (w, h))
                                }),
                                (None, None) => None,
                            };
                            timing::record_as(timing::DRAWN_FULL_SIZE, started.elapsed());
                            #[cfg(test)]
                            {
                                self.draws += usize::from(drawn.is_some());
                            }
                            match drawn {
                                Some(p) => self.full.insert(l.id, (fkey, p)),
                                None => self.full.remove(&l.id),
                            };
                        }
                        self.full.get(&l.id).map(|(_, p)| p.apply(size, &key.effects, cap, linear))
                    }
                });
                self.entries.insert(l.id, (key, made));
                if let Some(maps) = bent {
                    self.bent_last.insert(l.id, (started.elapsed(), maps));
                }
                timing::keep(&mut self.times, Owner::Layer, &l.name, list);
            }
        }
        // groups of layers, those inside others first: what each holds laid together
        let size = d.layers.first().map_or((1, 1), canvas);
        let mut groups: Vec<usize> =
            (0..d.layers.len()).filter(|&i| d.layers.get(i).is_some_and(|l| l.is_group())).collect();
        groups.sort_by_key(|&i| Reverse(d.layers.get(i).map_or(0, |l| l.depth)));
        for i in groups {
            let Some(g) = d.layers.get(i) else { continue };
            let effects = drawn_at(&g.effects, local);
            if effects.is_empty() || hidden_by(&d.layers, i, |l| !l.visible) {
                continue;
            }
            live.insert(g.id);
            let inside = i + 1..block_end(&d.layers, i);
            let was = self.carried.remove(&g.id);
            let (mut key, own, carried) = {
                let items = self.layers_shown(row, d, (time, fps), inside.clone());
                // its effects work in its own space (its transform and the groups round it place them)
                let space = self.world(row, g, time, local, fps, true);
                let own = OwnSpace::of(space, &items, size);
                let effects = laid_by(effects, OwnSpace::onto_picture(own.as_ref(), space));
                let mut key = group_key(&items, effects, cap);
                key.sources.extend(OwnSpace::source(own.as_ref()));
                // carried for the GPU only while that space is the canvas's
                let carried = if own.is_none() { group_frame(&items, g.id, size, &key.effects, cap) } else { None };
                (key, own, carried)
            };
            if let Some(carried) = carried {
                self.carry(g.id, key, was, carried, size);
                continue;
            }
            // (what a bend's box is round)
            let mut members = Vec::new();
            if render::laid_over_box(&key.effects) {
                members = self.members(row, d, (time, fps), inside.clone());
                key.sources.extend(member_sources(&members));
            }
            if !self.have(g.id, &key) {
                let (to, at) = OwnSpace::laying(own.as_ref(), size);
                let ((), list) = timing::timed(|| {
                    let laid = (!self.full_from(g.id, &key)).then(|| {
                        let items = self.layers_shown(row, d, (time, fps), inside);
                        laid_for(&items, &members, to, at, cap, &key.effects)
                    });
                    self.keep_group(g.id, key, laid, size, own);
                });
                timing::keep(&mut self.times, Owner::LayerGroup, &g.name, list);
            }
        }
        let effects = self.row_effects(scene, r, d, time);
        if effects.is_empty() {
            return;
        }
        live.insert(row.id);
        // the drawing's layers and groups as they show (a hidden one shows nothing but takes part
        // in its masks; a group with effects by its picture)
        let sources = d
            .layers
            .iter()
            .map(|l| {
                let place = (l.masking, l.blend.mode().raw(), l.depth, l.is_group(), l.visible);
                let opacity = l.opacity_at(local).to_bits();
                match self.get(l.id) {
                    Some(made) if l.is_group() => (self.print(l.id, made, None), opacity, [0; 6], place),
                    _ if l.visible && !l.is_group() => (
                        self.print(l.id, self.get(l.id).unwrap_or(&l.pixels), nested::of_layer(l)),
                        opacity,
                        bits(self.world(row, l, time, local, fps, true)),
                        place,
                    ),
                    _ => (Vec::new(), opacity, [0; 6], place),
                }
            })
            .collect();
        let mut key = Key { sources, effects, cap, bend: None };
        let mut members = Vec::new();
        if render::laid_over_box(&key.effects) {
            members = self.members(row, d, (time, fps), 0..d.layers.len());
            key.sources.extend(member_sources(&members));
        }
        let was = self.carried.remove(&row.id);
        let all = 0..d.layers.len();
        let carried = group_frame(&self.layers_shown(row, d, (time, fps), all), row.id, size, &key.effects, cap);
        if let Some(carried) = carried {
            self.carry(row.id, key, was, carried, size);
            return;
        }
        if self.have(row.id, &key) {
            return;
        }
        let ((), list) = timing::timed(|| {
            let laid = (!self.full_from(row.id, &key)).then(|| {
                let items = self.layers_shown(row, d, (time, fps), 0..d.layers.len());
                laid_for(&items, &members, Affine::IDENTITY, size, cap, &key.effects)
            });
            self.keep_group(row.id, key, laid, size, None);
        });
        timing::keep(&mut self.times, Owner::Row, &row.name, list);
    }
}

impl EffectCache {
    /// Row `r`'s effects drawing at its frame (`time`; `d` the drawing it shows): the first shown
    /// Mesh or Warp effect's points moved by the bones reaching the row (its own rig, or one on a
    /// group of rows round it), the warp's box round what the drawing's layers show.
    fn row_effects(&self, scene: &Scene<'_>, r: usize, d: &Drawing, time: &RowTime) -> Vec<EffectKind> {
        let Some(row) = scene.clip.layers.get(r) else { return Vec::new() };
        let frame = i64::from(time.frame) - 1;
        // (its picture is laid on the canvas: a mesh's points go there from the row's own space)
        let space = row.space_at(time, true);
        let Some(target) = row.effects.iter().find(|e| e.visible && bends_points(e)) else {
            return laid_by(drawn_at(&row.effects, frame), space);
        };
        let size = d.layers.first().map_or((1, 1), canvas);
        let at = RowInScene { clip: scene.clip, times: scene.times, row: r };
        let Some(bend) = at.effect_bend(scene.ids, target.id, size) else {
            return laid_by(drawn_at(&row.effects, frame), space);
        };
        let area = self.row_area(row, d, time, scene.clip.fps);
        row.effects
            .iter()
            .filter(|e| e.visible && e.kind.draws())
            .map(|e| {
                let mut k = laid_at(e.at(frame), space);
                if e.id == target.id {
                    match &mut k {
                        EffectKind::Warp(w) => *w = bend.warp_points(area, w),
                        EffectKind::Mesh(m) => m.shown = bend.mesh_points(m.shown_points()),
                        _ => {}
                    }
                }
                k
            })
            .filter(|k| !k.is_identity())
            .collect()
    }

    /// The box round drawing `d`'s layers' boxes on the canvas (row `row` at `time`), hidden ones'
    /// too, out to whole pixels: what a warp on the row works over.
    fn row_area(&self, row: &AnimationLayer, d: &Drawing, time: &RowTime, fps: u32) -> IRect {
        let local = i64::from(time.frame) - i64::from(d.start);
        let mut b: Option<[f32; 4]> = None;
        for l in d.layers.iter().filter(|l| !l.is_group()) {
            let c = l.bent_over();
            if c.is_empty() {
                continue;
            }
            let m = self.world(row, l, time, local, fps, true);
            for (x, y) in [(c.x0, c.y0), (c.x1, c.y0), (c.x0, c.y1), (c.x1, c.y1)] {
                let p = m.apply(crate::geom::Vec2::new(x as f32, y as f32));
                b = Some(match b {
                    None => [p.x, p.y, p.x, p.y],
                    Some([x0, y0, x1, y1]) => [x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)],
                });
            }
        }
        let whole = |v: f32| v.clamp(-1.0e7, 1.0e7);
        b.map_or(IRect::EMPTY, |[x0, y0, x1, y1]| {
            IRect::new(
                whole(x0).floor() as i32,
                whole(y0).floor() as i32,
                whole(x1).ceil() as i32,
                whole(y1).ceil() as i32,
            )
        })
    }
}

/// What `items` show laid together for a group lying on the canvas `size` by `space` (in its own
/// space where it has one), `effects` run over it; and the map from that picture into the group's
/// space.
fn laid_in_space(
    items: &[Layered<Shown<'_>>],
    space: Affine,
    size: (u32, u32),
    effects: Vec<EffectKind>,
    cap: u32,
) -> Option<(Raster, Affine)> {
    let own = OwnSpace::of(space, items, size);
    let (to, at) = OwnSpace::laying(own.as_ref(), size);
    let onto = OwnSpace::onto_picture(own.as_ref(), space);
    let linear = own.map_or(IDENTITY, |o| [o.back.a, o.back.b, o.back.c, o.back.d]);
    let laid = laid_out_at(items, to, at);
    let picture = render::apply(&laid, &laid_by(effects, onto), cap, linear).unwrap_or(laid);
    Some((picture, onto.inverse()?))
}

/// `effects` with the points of the meshes among them taken by `m` (from the space they are kept in
/// onto the picture the effects run over): the only effects that name places of the picture.
fn laid_by(effects: Vec<EffectKind>, m: Affine) -> Vec<EffectKind> {
    effects.into_iter().map(|k| laid_at(k, m)).collect()
}

/// As [`laid_by`], for one effect.
fn laid_at(kind: EffectKind, m: Affine) -> EffectKind {
    match kind {
        EffectKind::Mesh(mesh) if !is_identity(m) => EffectKind::Mesh(mesh.mapped(m)),
        kind => kind,
    }
}

impl EffectCache {
    /// What effect `effect` of `host` (a drawing layer, a group of layers, a row or a group of rows
    /// of `clip`) runs over at scene frame `frame`: the layer's picture, or what the group or row
    /// holds laid together as it shows, with the host's effects before that one run over it; and
    /// the map from the picture's pixels into the host's own space (where a mesh's points are
    /// kept). None where it shows nothing there.
    pub fn runs_over(
        &self,
        clip: &Clip,
        frame: u32,
        cap: u32,
        ids: &FileIds,
        (host, effect): (Id, Id),
    ) -> Option<(Raster, Affine)> {
        let times = clip.row_times(frame);
        let before = |list: &[Effect], frame: i64| {
            let k = list.iter().position(|e| e.id == effect).unwrap_or(0);
            drawn_at(list.get(..k).unwrap_or_default(), frame)
        };
        // the pictures of what a group or a row holds, made as they show (this cache left as it is)
        let shown = || {
            let mut cache = self.clone();
            cache.update(clip, frame, cap, ids);
            cache
        };
        for (r, (row, time)) in clip.layers.iter().zip(&times).enumerate() {
            let Some(time) = time.as_ref() else { continue };
            if row.id == host && row.is_group() {
                let inside = r + 1..block_end(&clip.layers, r);
                let rows = clip.layers.get(inside.clone()).unwrap_or_default();
                let size = rows.iter().flat_map(|r| &r.drawings).find_map(|d| d.layers.first()).map(canvas)?;
                let effects = before(&row.effects, i64::from(time.frame) - 1);
                let cache = shown();
                let items = cache.rows_shown(clip, frame, inside);
                return laid_in_space(&items, row.group_matrix_in(time, true), size, effects, cap);
            }
            let Some(d) = row.drawings.iter().find(|d| d.covers(time.frame)) else { continue };
            let size = d.layers.first().map_or((1, 1), canvas);
            let at = (time, clip.fps);
            if row.id == host {
                let effects = before(&row.effects, i64::from(time.frame) - 1);
                let cache = shown();
                let items = cache.layers_shown(row, d, at, 0..d.layers.len());
                // (a row's effects always work on the canvas)
                let space = row.space_at(time, true);
                let laid = laid_out_at(&items, Affine::IDENTITY, size);
                let picture = render::apply(&laid, &laid_by(effects, space), cap, IDENTITY).unwrap_or(laid);
                return Some((picture, space.inverse()?));
            }
            let Some((i, l)) = d.layers.iter().enumerate().find(|(_, l)| l.id == host) else { continue };
            let local = i64::from(time.frame) - i64::from(d.start);
            let effects = before(&l.effects, local);
            if l.is_group() {
                let cache = shown();
                let items = cache.layers_shown(row, d, at, i + 1..block_end(&d.layers, i));
                let space = cache.world(row, l, time, local, clip.fps, true);
                return laid_in_space(&items, space, size, effects, cap);
            }
            // (a symbol whose clip's paper fills everything round it: over that paper, as it shows)
            let papered =
                l.symbol.as_ref().and_then(|u| u.fills.as_ref()).map(|p| crate::symbol::over_paper(&l.pixels, p));
            let own = papered.as_ref().unwrap_or(&l.pixels);
            let m = self.world(row, l, time, local, clip.fps, true);
            let over = l.bend_box().filter(|_| papered.is_none());
            let made = render::apply_over(own, over, &effects, cap, [m.a, m.b, m.c, m.d]);
            return Some((made.unwrap_or_else(|| own.clone()), Affine::IDENTITY));
        }
        None
    }
}

/// What marks a source as a symbol's frame laid out for the GPU, named by the frame's number (in
/// the place of a picture's opacity, which a layer's own source leaves 0).
const CARRIED: u32 = 2;

/// The box symbol layer `l`'s effects `effects` work over when they are carried with its frame, where
/// that is told (see [`DrawingLayer::bend_box`]): as far as its picture reaches, as the processor
/// takes it (see [`render::apply_over`]).
fn carried_over(l: &DrawingLayer, effects: &[EffectKind]) -> Option<IRect> {
    let over = l.bend_box().filter(|_| render::laid_over_box(effects))?;
    Some(over.intersect(l.pixels.reach())).filter(|b| !b.is_empty())
}

/// What a [`Key`] holds of the box effects work over.
fn box_source(b: IRect) -> Source {
    let sides = [b.x0, b.y0, b.x1, b.y1].map(|v| u64::from(u32::from_ne_bytes(v.to_ne_bytes())));
    (sides.to_vec(), 3, [0; 6], Default::default())
}

/// The frame laid out for the GPU of symbol layer `l` when its effects `effects` (worked on
/// within `cap` pixels a side) can be carried with it: a chain the GPU runs (see
/// [`nested::chain_runs_on_gpu`]), over a frame drawn at its own size (no camera's), and whether
/// the GPU works on it within `cap` (see [`Nested::made_smaller`]): one larger than that (its
/// longest side within `cap` with the two pixels the effects' chain keeps free; under a perspective
/// or a warp, as far as the bend carries it) made smaller there as the processor makes it.
fn carried_frame<'a>(l: &'a DrawingLayer, effects: &[EffectKind], cap: u32) -> Option<(&'a Arc<Nested>, bool)> {
    let u = l.symbol.as_ref()?;
    let n = u.nested.as_ref()?;
    let area = carried_over(l, effects).map_or(n.area, |b| n.area.union(b));
    let longest = area.width().max(area.height());
    let fits = longest.saturating_add(2) <= cap.max(4) && nested::bends_within(effects, area, cap);
    // (a bend whose points aren't numbers stays the processor's)
    let finite = effects.iter().filter_map(nested::bend_points).flatten().all(|p| p.is_finite());
    let runs = !effects.is_empty() && nested::chain_runs_on_gpu(effects) && finite;
    (!n.area.is_empty() && u.framed.is_none() && runs).then_some((n, !fits))
}

/// The frame for the GPU carrying pixel layer `l`'s effects `effects` (worked on within `cap`
/// pixels a side), when the GPU makes what the processor would: each effect its to run and none
/// worked on at the quality's full size (adjustments alone), over a frame of the layer's own
/// picture as it is, made smaller first where it is larger than `cap` allows. None when the layer
/// paints nothing.
fn pixel_frame(l: &DrawingLayer, effects: &[EffectKind], cap: u32) -> Option<Nested> {
    if !l.is_pixel() || render::needs_full_size(effects) {
        return None;
    }
    let size = (l.pixels.width(), l.pixels.height());
    let shown: Shown<'_> = (&l.pixels, 1.0, Affine::IDENTITY, BlendMode::Normal, None, (l.id, nested::OWN, None));
    group_frame(&[Layered::One(shown)], l.id, size, effects, cap).map(|(frame, _)| frame).filter(|f| !f.area.is_empty())
}

/// Where picture `r` keeps what effects make of it: its canvas, or as far past it as it reaches
/// when it holds pixels there (see [`Raster::reach`]).
fn kept_within(r: &Raster) -> IRect {
    if r.has_beyond() { r.reach() } else { r.bounds() }
}

/// What group or row `id` shows (`items`, laid on a canvas `size`) as a frame for the GPU carrying
/// its effects `effects` (worked on within `cap` pixels a side), with its pictures to keep, when
/// the GPU can make what the processor would: each effect its to run (see
/// [`nested::runs_on_gpu`]); under a pixelate (worked on at the quality's full size, the result
/// averaged back or, at a quality smaller than what it holds, mixed back), nothing drawn again
/// from shapes or text at that size; else a frame worked on at its own pixels, made smaller first
/// where it is larger than `cap` allows, as the processor makes it (see [`Nested::made_smaller`]).
///
/// What lies past the canvas: worked on at full size, the processor works on what the canvas
/// shows (the box round what is painted cut to it, the result brought back to it), and so does
/// the frame. Else it keeps what a picture laid as it is (unmoved, the canvas's size) holds past
/// the canvas, as far as a picture reaches, and cuts any other at the canvas: the frame then
/// reaches as far, and a picture placed anywhere past the canvas beside such a one stays the
/// processor's.
fn group_frame(
    items: &[Layered<Shown<'_>>],
    id: Id,
    size: (u32, u32),
    effects: &[EffectKind],
    cap: u32,
) -> Option<(Nested, Vec<Layered<Own>>)> {
    if effects.is_empty() || !effects.iter().all(nested::runs_on_gpu) {
        return None;
    }
    let (cap, full) = (cap.max(4), render::needs_full_size(effects));
    let whole = IRect::from_size(size.0, size.1);
    let (mut unmoved_past, mut moved_past) = (false, false);
    for &(r, _, m, _, redraw, (_, _, frame)) in items.iter().flat_map(Layered::leaves) {
        if full && redraw.is_some() {
            return None;
        }
        let own = frame.map_or_else(|| r.known_bounds(), |n| n.area);
        let reach = mapped_bounds(if full { m } else { snapped(m) }, own);
        if reach.intersect(whole) != reach {
            if is_identity(m) && (r.width(), r.height()) == size {
                unmoved_past = true;
            } else {
                moved_past = true;
            }
        }
    }
    let bound = match (full, unmoved_past, moved_past) {
        (false, true, true) => return None,
        (false, true, false) => crate::raster::reach_of(size.0, size.1),
        _ => whole,
    };
    let parts = items
        .iter()
        .map(|item| {
            item.map(&mut |&(r, opacity, m, mode, _, (source, kind, frame)): &Shown<'_>| nested::NestedPart {
                id: nested::picture_id(source, kind, r),
                pixels: r.clone(),
                nested: frame.cloned(),
                opacity,
                blend: mode,
                matrix: if full { m } else { snapped(m) },
            })
        })
        .collect();
    let frame = Nested::group(id, size, parts, effects.to_vec(), full.then_some(cap), bound);
    // larger than the working size (with the two pixels the chain keeps free): worked on within it
    let fits = full || frame.area.width().max(frame.area.height()).saturating_add(2) <= cap;
    let frame = if fits { frame } else { frame.made_smaller(cap, bound) };
    let kept =
        items.iter().map(|item| item.map(&mut |&(r, opacity, m, mode, ..): &Shown<'_>| (r.clone(), opacity, m, mode)));
    Some((frame, kept.collect()))
}

/// The ids of every row, drawing layer and group `clip` holds (on any frame).
fn ids_in(clip: &Clip) -> HashSet<Id> {
    clip.layers
        .iter()
        .flat_map(|r| std::iter::once(r.id).chain(r.drawings.iter().flat_map(|d| d.layers.iter().map(|l| l.id))))
        .collect()
}

/// Whether effect `e` is one whose points the bones move: a Warp, or a Mesh with a triangle to draw
/// through (one without, just added or cut away whole, passes the layer on as it is, so the bones
/// bend the layer itself: neither the mesh nor the bones may make a drawing vanish).
fn bends_points(e: &Effect) -> bool {
    match &e.kind {
        EffectKind::Mesh(m) => m.draws(),
        EffectKind::Warp(_) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects;
    use crate::project::Project;

    mod alike;
    mod boxes;
    mod full_size;
    mod kept;
    mod let_go;

    #[test]
    fn pictures_are_made_once_and_again_only_when_their_sources_change() {
        let mut p = Project::new("t", 64, 64, 24);
        let blur = Effect::new(p.new_id(), effects::GAUSSIAN_BLUR);
        let clip = &mut p.scenes[0];
        let l = &mut clip.layers[0].drawings[0].layers[0];
        l.pixels.paste(20, 20, 4, 4, &[255; 64]);
        l.effects.push(blur);
        let id = l.id;
        let mut cache = EffectCache::default();
        cache.update(clip, 1, 2048, &FileIds::default());
        let first = cache.get(id).unwrap().clone();
        assert!(first.pixel(15, 21)[3] > 0);
        // the same sources: the same picture (its tiles not made again)
        cache.update(clip, 1, 2048, &FileIds::default());
        assert_eq!(fingerprint(cache.get(id).unwrap()), fingerprint(&first));
        // painted again: made again
        clip.layers[0].drawings[0].layers[0].pixels.paste(40, 40, 2, 2, &[255; 16]);
        cache.update(clip, 1, 2048, &FileIds::default());
        assert_ne!(fingerprint(cache.get(id).unwrap()), fingerprint(&first));
        // a frame with no drawing there: let go
        cache.update(clip, 5, 2048, &FileIds::default());
        assert!(cache.get(id).is_none());
    }

    /// Each effect run is timed with what it ran on, the row's effects over its layers laid
    /// together too; a picture already made isn't timed again, and asking empties the times.
    #[test]
    fn each_effect_run_is_timed_with_what_it_ran_on() {
        let mut p = Project::new("t", 64, 64, 24);
        let blur = Effect::new(p.new_id(), effects::GAUSSIAN_BLUR);
        let stroke = Effect::new(p.new_id(), effects::STROKE);
        let shadow = Effect::new(p.new_id(), effects::DROP_SHADOW);
        let clip = &mut p.scenes[0];
        clip.layers[0].name = "Ink row".into();
        clip.layers[0].effects.push(shadow);
        let l = &mut clip.layers[0].drawings[0].layers[0];
        l.name = "Ink".into();
        l.pixels.paste(20, 20, 4, 4, &[255; 64]);
        l.effects.push(blur);
        l.effects.push(stroke);
        let mut cache = EffectCache::default();
        cache.update(clip, 1, 2048, &FileIds::default());
        let times = cache.take_times();
        let said: Vec<(&str, Owner, &str)> = times.iter().map(|t| (t.kind, t.owner, t.name.as_str())).collect();
        assert_eq!(
            said,
            [
                ("Gaussian Blur", Owner::Layer, "Ink"),
                ("Stroke", Owner::Layer, "Ink"),
                (timing::LAID_TOGETHER, Owner::Row, "Ink row"),
                ("Drop Shadow", Owner::Row, "Ink row"),
            ]
        );
        assert!(cache.take_times().is_empty(), "asked once");
        // nothing changed: nothing made, nothing timed
        cache.update(clip, 1, 2048, &FileIds::default());
        assert!(cache.take_times().is_empty());
    }

    /// A mesh just added (or cut away whole) has no triangle to draw through: the layer under it
    /// shows as it is, its picture never gone for an effect not yet laid.
    #[test]
    fn a_layer_whose_only_effect_is_a_mesh_without_a_triangle_shows_as_it_is() {
        let mut p = Project::new("t", 64, 64, 24);
        let mesh = Effect::new(p.new_id(), effects::MESH);
        let clip = &mut p.scenes[0];
        let l = &mut clip.layers[0].drawings[0].layers[0];
        l.pixels.paste(20, 20, 4, 4, &[255; 64]);
        l.effects.push(mesh);
        let id = l.id;
        let mut cache = EffectCache::default();
        for points in [0, 1, 2] {
            if let EffectKind::Mesh(m) = &mut clip.layers[0].drawings[0].layers[0].effects[0].kind {
                m.points = (0..points).map(|i| crate::geom::Vec2::new(5.0 + 10.0 * i as f32, 5.0)).collect();
                m.triangulate();
            }
            cache.update(clip, 1, 2048, &FileIds::default());
            assert!(cache.get(id).is_none_or(|r| r.pixel(21, 21)[3] == 255), "{points} points");
        }
        // with three points round the block it draws the block through its triangle(s)
        if let EffectKind::Mesh(m) = &mut clip.layers[0].drawings[0].layers[0].effects[0].kind {
            m.points = vec![
                crate::geom::Vec2::new(10.0, 10.0),
                crate::geom::Vec2::new(40.0, 10.0),
                crate::geom::Vec2::new(10.0, 40.0),
                crate::geom::Vec2::new(40.0, 40.0),
            ];
            m.triangulate();
        }
        cache.update(clip, 1, 2048, &FileIds::default());
        assert_eq!(cache.get(id).unwrap().pixel(21, 21)[3], 255);
        // a blur beside it: the empty mesh passes the picture on (the blur drawn)
        let blur = Effect::new(p.new_id(), effects::GAUSSIAN_BLUR);
        let clip = &mut p.scenes[0];
        let l = &mut clip.layers[0].drawings[0].layers[0];
        if let EffectKind::Mesh(m) = &mut l.effects[0].kind {
            *m = effects::mesh::Mesh::default();
        }
        l.effects.push(blur);
        cache.update(clip, 1, 2048, &FileIds::default());
        assert!(cache.get(id).unwrap().pixel(21, 21)[3] > 0);
    }

    #[test]
    fn a_rows_effects_run_over_its_layers_laid_together() {
        let mut p = Project::new("t", 64, 64, 24);
        let mut stroke = Effect::new(p.new_id(), effects::STROKE);
        stroke.kind = EffectKind::Stroke {
            width: 2.0,
            align: effects::StrokeAlign::Outside,
            colour: crate::colour::Rgba::new(1.0, 0.0, 0.0, 1.0),
            anti_alias: false,
        };
        let top = p.new_drawing_layer("Top");
        let clip = &mut p.scenes[0];
        clip.layers[0].drawings[0].layers.insert(0, top);
        clip.layers[0].drawings[0].layers[0].pixels.paste(10, 10, 4, 4, &[255; 64]);
        clip.layers[0].drawings[0].layers[1].pixels.paste(30, 30, 4, 4, &[255; 64]);
        clip.layers[0].effects.push(stroke);
        let row = clip.layers[0].id;
        let mut cache = EffectCache::default();
        cache.update(clip, 1, 2048, &FileIds::default());
        let shown = cache.get(row).unwrap();
        // both layers in it, each outlined
        assert_eq!(shown.pixel(11, 11), [255, 255, 255, 255]);
        assert_eq!(shown.pixel(31, 31), [255, 255, 255, 255]);
        assert_eq!(shown.pixel(8, 11), [255, 0, 0, 255]);
        assert_eq!(shown.pixel(28, 31), [255, 0, 0, 255]);
        // hidden effects: nothing kept
        clip.layers[0].effects[0].visible = false;
        cache.update(clip, 1, 2048, &FileIds::default());
        assert!(cache.get(row).is_none());
    }

    /// A red stroke 2 wide round the outside, without smoothing.
    fn red_stroke(p: &mut Project) -> Effect {
        let mut stroke = Effect::new(p.new_id(), effects::STROKE);
        stroke.kind = EffectKind::Stroke {
            width: 2.0,
            align: effects::StrokeAlign::Outside,
            colour: crate::colour::Rgba::new(1.0, 0.0, 0.0, 1.0),
            anti_alias: false,
        };
        stroke
    }

    #[test]
    fn a_group_of_rows_effects_run_over_what_it_holds_laid_together() {
        let mut p = Project::new("t", 64, 64, 24);
        let stroke = red_stroke(&mut p);
        // G (frames 1 to 4) holding rows A and B, a white block on each; C under it, outside
        let mut g = p.new_row_group("G");
        g.group = Some(crate::groups::Group { end: Some(4), ..Default::default() });
        g.effects.push(stroke);
        let mut rows = vec![g];
        for (name, at, depth) in [("A", 10, 1), ("B", 30, 1), ("C", 50, 0)] {
            let mut r = p.new_animation_layer(name);
            r.depth = depth;
            r.drawings[0].length = 8;
            r.drawings[0].layers[0].pixels.paste(at, at, 4, 4, &[255; 64]);
            rows.push(r);
        }
        let clip = &mut p.scenes[0];
        clip.layers = rows;
        clip.settle_groups();
        let g = clip.layers[0].id;
        let mut cache = EffectCache::default();
        cache.update(clip, 1, 2048, &FileIds::default());
        let shown = cache.get(g).unwrap();
        // both rows in it, each outlined; the row outside it not in it
        assert_eq!(shown.pixel(11, 11), [255, 255, 255, 255]);
        assert_eq!(shown.pixel(8, 11), [255, 0, 0, 255]);
        assert_eq!(shown.pixel(28, 31), [255, 0, 0, 255]);
        assert_eq!(shown.pixel(51, 51), [0, 0, 0, 0]);
        let first = fingerprint(shown);
        // the canvas's colours (the pipette's) show it, at the group's opacity
        clip.layers[0].opacity = 0.5;
        {
            let stack = crate::layered::frame_stack(clip, 1, Some(&cache), false);
            assert_eq!(crate::layered::colour_at(&stack, [0.0; 4], 8.5, 11.5), [0.5, 0.0, 0.0, 0.5]);
            assert_eq!(crate::layered::colour_at(&stack, [0.0; 4], 51.5, 51.5), [1.0; 4]);
        }
        clip.layers[0].opacity = 1.0;
        // made once: the same picture while nothing in it changes
        cache.update(clip, 1, 2048, &FileIds::default());
        assert_eq!(fingerprint(cache.get(g).unwrap()), first);
        // painted again inside it: made again; beside it: not
        clip.layers[1].drawings[0].layers[0].pixels.paste(20, 40, 2, 2, &[255; 16]);
        cache.update(clip, 1, 2048, &FileIds::default());
        let second = fingerprint(cache.get(g).unwrap());
        assert_ne!(second, first);
        clip.layers[3].drawings[0].layers[0].pixels.paste(40, 50, 2, 2, &[255; 16]);
        cache.update(clip, 1, 2048, &FileIds::default());
        assert_eq!(fingerprint(cache.get(g).unwrap()), second);
        // past its last frame, or hidden: let go
        cache.update(clip, 5, 2048, &FileIds::default());
        assert!(cache.get(g).is_none());
        clip.layers[0].visible = false;
        cache.update(clip, 1, 2048, &FileIds::default());
        assert!(cache.get(g).is_none());
        // shown again: made; then holding no drawings: let go, not kept from before
        clip.layers[0].visible = true;
        cache.update(clip, 1, 2048, &FileIds::default());
        assert!(cache.get(g).is_some());
        clip.layers[1].drawings.clear();
        clip.layers[2].drawings.clear();
        cache.update(clip, 1, 2048, &FileIds::default());
        assert!(cache.get(g).is_none());
    }

    #[test]
    fn a_group_inside_a_group_is_made_first_and_shows_in_the_outer_ones_picture() {
        let mut p = Project::new("t", 64, 64, 24);
        let (inner_stroke, outer_stroke) = (red_stroke(&mut p), red_stroke(&mut p));
        // O holding I holding A (a white block): I's stroke 2 wide, then O's 2 more round that
        let mut outer = p.new_row_group("O");
        outer.effects.push(outer_stroke);
        let mut inner = p.new_row_group("I");
        inner.depth = 1;
        inner.effects.push(inner_stroke);
        let mut a = p.new_animation_layer("A");
        a.depth = 2;
        a.drawings[0].layers[0].pixels.paste(20, 20, 4, 4, &[255; 64]);
        let clip = &mut p.scenes[0];
        clip.layers = vec![outer, inner, a];
        clip.settle_groups();
        let mut cache = EffectCache::default();
        cache.update(clip, 1, 2048, &FileIds::default());
        let (o, i) = (clip.layers[0].id, clip.layers[1].id);
        assert_eq!(cache.get(i).unwrap().pixel(18, 21), [255, 0, 0, 255]);
        assert_eq!(cache.get(i).unwrap().pixel(16, 21), [0, 0, 0, 0]);
        assert_eq!(cache.get(o).unwrap().pixel(16, 21), [255, 0, 0, 255]);
    }

    #[test]
    fn a_group_of_layers_effects_run_over_its_layers_laid_together() {
        let mut p = Project::new("t", 64, 64, 24);
        let stroke = red_stroke(&mut p);
        // a drawing: G holding Top and Bottom, a block on each; Base under G, outside it
        let mut g = p.new_layer_group("G");
        g.effects.push(stroke);
        let mut top = p.new_drawing_layer("Top");
        let mut bottom = p.new_drawing_layer("Bottom");
        let mut base = p.new_drawing_layer("Base");
        (top.depth, bottom.depth) = (1, 1);
        top.pixels.paste(10, 10, 4, 4, &[255; 64]);
        bottom.pixels.paste(30, 30, 4, 4, &[255; 64]);
        base.pixels.paste(50, 50, 4, 4, &[255; 64]);
        let clip = &mut p.scenes[0];
        let d = &mut clip.layers[0].drawings[0];
        d.layers = vec![g, top, bottom, base];
        d.settle_groups();
        let g = d.layers[0].id;
        let mut cache = EffectCache::default();
        cache.update(clip, 1, 2048, &FileIds::default());
        let shown = cache.get(g).unwrap();
        assert_eq!(shown.pixel(8, 11), [255, 0, 0, 255]);
        assert_eq!(shown.pixel(28, 31), [255, 0, 0, 255]);
        assert_eq!(shown.pixel(51, 51), [0, 0, 0, 0]);
        // hidden: let go
        clip.layers[0].drawings[0].layers[0].visible = false;
        cache.update(clip, 1, 2048, &FileIds::default());
        assert!(cache.get(g).is_none());
    }

    /// A group of rows `G` over rows A and B (a block on each), under `effects`.
    fn group_under(p: &mut Project, effects: Vec<Effect>) -> Id {
        let mut g = p.new_row_group("G");
        g.effects = effects;
        let id = g.id;
        let mut rows = vec![g];
        for (name, at) in [("A", 10), ("B", 30)] {
            let mut r = p.new_animation_layer(name);
            r.depth = 1;
            r.drawings[0].layers[0].pixels.paste(at, at, 4, 4, &[255, 128, 0, 255].repeat(16));
            rows.push(r);
        }
        let clip = &mut p.scenes[0];
        clip.layers = rows;
        clip.settle_groups();
        id
    }

    fn effect_of(p: &mut Project, name: i64, kind: EffectKind) -> Effect {
        let mut e = Effect::new(p.new_id(), name);
        e.kind = kind;
        e
    }

    #[test]
    fn a_groups_effects_the_gpu_runs_are_carried_with_a_frame_of_what_it_holds() {
        let mut p = Project::new("t", 64, 64, 24);
        let pivot = crate::geom::Vec2::new(0.5, 0.5);
        let pixelate = effect_of(&mut p, crate::effects::PIXELATE, EffectKind::Pixelate { cell_size: 3, pivot });
        let adjust = EffectKind::Adjustments { hue: 0.3, saturation: 0.0, brightness: 0.0, contrast: 0.0 };
        let adjust = effect_of(&mut p, crate::effects::ADJUSTMENTS, adjust);
        let g = group_under(&mut p, vec![pixelate, adjust.clone()]);
        let mut cache = EffectCache::default();
        cache.update(&p.scenes[0], 1, 2048, &FileIds::default());
        // carried: a frame of both rows' pictures, worked on at the quality's full size, its
        // picture not made
        let frame = cache.nested(g).cloned().unwrap();
        assert_eq!((frame.full, frame.effects.len(), frame.size), (Some(2048), 2, (64, 64)));
        assert_eq!(frame.items.iter().flat_map(Layered::leaves).count(), 2);
        assert!(cache.get(g).is_some_and(Raster::is_undrawn));
        // the same frame while nothing changes; read, its picture is the processor's
        cache.update(&p.scenes[0], 1, 2048, &FileIds::default());
        assert!(Arc::ptr_eq(&frame, cache.nested(g).unwrap()));
        assert!(cache.get(g).is_some_and(Raster::is_undrawn));
        let items = cache.rows_shown(&p.scenes[0], 1, 1..3);
        let Laid::Full(drawn) = laid_for(&items, &[], Affine::IDENTITY, (64, 64), 2048, &frame.effects) else {
            panic!("not drawn at full size")
        };
        let want = drawn.apply((64, 64), &frame.effects, 2048, IDENTITY);
        let whole = IRect::new(0, 0, 64, 64);
        assert_eq!(cache.get(g).unwrap().read_rect(whole), want.read_rect(whole));
        assert_ne!(want.pixel(11, 11), [255, 128, 0, 255]);
        // adjustments alone: at its own pixels
        p.scenes[0].layers[0].effects = vec![adjust];
        cache.update(&p.scenes[0], 1, 2048, &FileIds::default());
        let own = cache.nested(g).cloned().unwrap();
        assert_eq!((own.full, own.smaller), (None, None));
        // the working size no larger than the canvas: carried still, worked on within it (made
        // smaller first as the processor makes it), its picture not made; read, the processor's
        cache.update(&p.scenes[0], 1, 64, &FileIds::default());
        let smaller = cache.nested(g).cloned().unwrap();
        assert_eq!((smaller.full, smaller.smaller), (None, Some(64)));
        assert_ne!(smaller.key, own.key);
        assert!(cache.get(g).is_some_and(Raster::is_undrawn));
        let items = cache.rows_shown(&p.scenes[0], 1, 1..3);
        let Laid::Plain(together) = laid_for(&items, &[], Affine::IDENTITY, (64, 64), 64, &smaller.effects) else {
            panic!("drawn at full size")
        };
        let want = render::apply(&together, &smaller.effects, 64, IDENTITY).unwrap();
        assert_eq!(cache.get(g).unwrap().read_rect(whole), want.read_rect(whole));
        // nor under an effect the GPU doesn't run
        let stroke = red_stroke(&mut p);
        p.scenes[0].layers[0].effects.push(stroke);
        cache.update(&p.scenes[0], 1, 2048, &FileIds::default());
        assert!(cache.nested(g).is_none());
        assert_eq!(cache.get(g).unwrap().pixel(9, 11), [255, 0, 0, 255]);
        // nor while its own space isn't the canvas's (flipped about the middle): worked on there
        // by the processor, its picture placed back where what it holds lies
        p.scenes[0].layers[0].effects.pop();
        let middle = crate::geom::Vec2::new(32.0, 32.0);
        p.scenes[0].layers[0].transform = crate::transform::Transform {
            position: middle,
            scale: crate::geom::Vec2::new(-1.0, 1.0),
            pivot: Some(middle),
            auto_pivot: false,
            ..crate::transform::Transform::default()
        };
        cache.update(&p.scenes[0], 1, 2048, &FileIds::default());
        assert!(cache.nested(g).is_none());
        let shown = cache.get(g).unwrap();
        assert!(!shown.is_undrawn());
        assert_eq!((shown.pixel(11, 11)[3], shown.pixel(51, 11)[3]), (255, 0));
    }

    /// A group holding a picture past the canvas: under adjustments alone its frame reaches past
    /// the canvas as far as the processor's picture of it keeps what an unmoved picture holds
    /// there (its picture, read, keeps that too); under a pixelate (worked on at full size over
    /// what the canvas shows) it stays within the canvas; and a moved picture reaching past the
    /// canvas beside the unmoved one leaves it the processor's (which cuts that one there).
    #[test]
    fn a_groups_frame_reaches_past_the_canvas_as_far_as_its_picture_keeps() {
        let mut p = Project::new("t", 64, 64, 24);
        let adjust = EffectKind::Adjustments { hue: 0.3, saturation: 0.0, brightness: 0.0, contrast: 0.0 };
        let adjust = effect_of(&mut p, crate::effects::ADJUSTMENTS, adjust);
        let g = group_under(&mut p, vec![adjust]);
        // row A's picture holds a block past the canvas's top too
        p.scenes[0].layers[1].drawings[0].layers[0].pixels.paste_any(20, -40, 8, 8, &[0, 128, 255, 255].repeat(64));
        let mut cache = EffectCache::default();
        cache.update(&p.scenes[0], 1, 2048, &FileIds::default());
        let page = IRect::new(0, 0, 64, 64);
        let area = cache.nested(g).map(|n| n.area).unwrap();
        assert!(area.y0 <= -40 && area.y1 >= 34, "{area:?}");
        let shown = cache.get(g).unwrap();
        assert!(shown.is_undrawn() && shown.has_beyond());
        assert_eq!(shown.pixel_at(23, -37)[3], 255);
        assert_eq!(shown.pixel(31, 31)[3], 255);
        // under a pixelate: within the canvas
        let pivot = crate::geom::Vec2::new(0.5, 0.5);
        let pixelate = effect_of(&mut p, crate::effects::PIXELATE, EffectKind::Pixelate { cell_size: 3, pivot });
        p.scenes[0].layers[0].effects.insert(0, pixelate);
        cache.update(&p.scenes[0], 1, 2048, &FileIds::default());
        let area = cache.nested(g).map(|n| n.area).unwrap();
        assert!(!area.is_empty() && area.intersect(page) == area, "{area:?}");
        // adjustments alone, row B's picture moved up past the canvas: the processor's
        p.scenes[0].layers[0].effects.remove(0);
        let up = crate::geom::Vec2::new(0.0, -40.0);
        let still = crate::transform::Transform::still_at(crate::geom::Vec2::ZERO);
        p.scenes[0].layers[2].drawings[0].layers[0].transform = crate::transform::Transform { position: up, ..still };
        cache.update(&p.scenes[0], 1, 2048, &FileIds::default());
        assert!(cache.nested(g).is_none());
        assert!(cache.get(g).is_some_and(|r| !r.is_undrawn()));
    }

    /// A group's effects work in its own space: a perspective on a group flipped (by its own
    /// transform, or by a group round it) leans what it holds the way the group's own picture
    /// leans, flipped with it on the canvas.
    #[test]
    fn a_flipped_groups_perspective_leans_the_way_its_own_space_does() {
        use crate::geom::Vec2;
        use crate::transform::Transform;
        // a bar 10 wide (60..70 × 20..80 in the group's own space), its top carried a box's width
        // to the right there; the group flipped about x = 50, so on the canvas the bar stands at
        // 30..40 and its top leans left, to 20..30
        let flip = Transform {
            position: Vec2::new(50.0, 50.0),
            scale: Vec2::new(-1.0, 1.0),
            pivot: Some(Vec2::new(50.0, 50.0)),
            auto_pivot: false,
            ..Transform::default()
        };
        let lean = |p: &mut Project| {
            let mut e = Effect::new(p.new_id(), effects::PERSPECTIVE);
            let right = Vec2::new(1.0, 0.0);
            e.kind = EffectKind::Perspective(crate::distort::Perspective {
                offsets: [right, right, Vec2::ZERO, Vec2::ZERO],
            });
            e
        };
        for outer in [false, true] {
            let mut p = Project::new("t", 100, 100, 24);
            let mut g = p.new_layer_group("G");
            g.effects.push(lean(&mut p));
            let mut bar = p.new_drawing_layer("Bar");
            bar.pixels.paste(60, 20, 10, 60, &[255; 2400]);
            bar.depth = 1;
            let mut layers = vec![g, bar];
            if outer {
                // flipped by a group round it instead
                let mut round = p.new_layer_group("Round");
                round.transform = flip;
                layers.iter_mut().for_each(|l| l.depth += 1);
                layers.insert(0, round);
            } else {
                layers[0].transform = flip;
            }
            let clip = &mut p.scenes[0];
            let d = &mut clip.layers[0].drawings[0];
            d.layers = layers;
            d.settle_groups();
            let g = d.layers[usize::from(outer)].id;
            let mut cache = EffectCache::default();
            cache.update(clip, 1, 2048, &FileIds::default());
            let shown = cache.get(g).unwrap();
            let ink = |x: u32, y: u32| shown.pixel(x, y)[3] > 128;
            // the foot where the bar stands, the top leaning left
            assert!(ink(35, 78) && !ink(25, 78), "outer {outer}: the foot");
            assert!(ink(25, 22) && !ink(35, 22) && !ink(45, 22), "outer {outer}: the top");
        }
    }

    /// A mesh on a group (of layers, or of rows) that was moved, turned or scaled takes its picture
    /// from where its points rest in the group's own space, which is where the mesh tool shows
    /// them; laid over what the group holds with no point moved, it changes nothing.
    #[test]
    fn a_mesh_on_a_moved_group_takes_its_picture_from_where_its_points_rest() {
        use crate::effects::mesh::Mesh;
        use crate::geom::Vec2;
        use crate::transform::Transform;
        // round the block both groups hold (30..50 each way in their own space)
        let points = [(28.0, 28.0), (52.0, 28.0), (52.0, 52.0), (28.0, 52.0)].map(|(x, y)| Vec2::new(x, y));
        let moves = [
            (
                "moved",
                Transform {
                    position: Vec2::new(25.0, 10.0),
                    pivot: Some(Vec2::ZERO),
                    auto_pivot: false,
                    ..Transform::default()
                },
            ),
            (
                "turned and scaled",
                Transform {
                    position: Vec2::new(60.0, 50.0),
                    rotation: std::f32::consts::FRAC_PI_2,
                    scale: Vec2::new(1.5, 1.5),
                    pivot: Some(Vec2::new(40.0, 40.0)),
                    auto_pivot: false,
                },
            ),
        ];
        for (what, transform) in moves {
            for rows in [false, true] {
                let mut p = Project::new("t", 120, 120, 24);
                let mesh_id = p.new_id();
                let g = if rows {
                    let mut g = p.new_row_group("G");
                    g.transform = transform;
                    let mut r = p.new_animation_layer("A");
                    r.depth = 1;
                    r.drawings[0].layers[0].pixels.paste(30, 30, 20, 20, &[255; 1600]);
                    let id = g.id;
                    p.scenes[0].layers = vec![g, r];
                    p.scenes[0].settle_groups();
                    id
                } else {
                    let mut g = p.new_layer_group("G");
                    g.transform = transform;
                    let mut l = p.new_drawing_layer("Block");
                    l.depth = 1;
                    l.pixels.paste(30, 30, 20, 20, &[255; 1600]);
                    let id = g.id;
                    let d = &mut p.scenes[0].layers[0].drawings[0];
                    d.layers = vec![g, l];
                    d.settle_groups();
                    id
                };
                let mut mesh = Mesh { points: points.to_vec(), ..Mesh::default() };
                mesh.triangulate();
                let set = |p: &mut Project, mesh: Option<&Mesh>| {
                    let list = if rows {
                        &mut p.scenes[0].layers[0].effects
                    } else {
                        &mut p.scenes[0].layers[0].drawings[0].layers[0].effects
                    };
                    list.clear();
                    if let Some(m) = mesh {
                        let mut e = Effect::new(mesh_id, effects::MESH);
                        e.kind = EffectKind::Mesh(m.clone());
                        list.push(e);
                    }
                };
                // what shows on the canvas: every inked pixel, with the mesh and without it
                let ink = |p: &Project| -> Vec<bool> {
                    let mut cache = EffectCache::default();
                    cache.update(&p.scenes[0], 1, 2048, &FileIds::default());
                    let stack = crate::layered::frame_stack(&p.scenes[0], 1, Some(&cache), false);
                    (0..120 * 120)
                        .map(|k| {
                            let at = ((k % 120) as f32 + 0.5, (k / 120) as f32 + 0.5);
                            // (the paper black, the block white)
                            crate::layered::colour_at(&stack, [0.0, 0.0, 0.0, 1.0], at.0, at.1)[0] > 0.5
                        })
                        .collect()
                };
                let plain = ink(&p);
                let count = plain.iter().filter(|i| **i).count();
                assert!(count >= 390, "{what}, rows {rows}: the block shows ({count})");
                set(&mut p, Some(&mesh));
                let meshed = ink(&p);
                let off = meshed.iter().zip(&plain).filter(|(a, b)| a != b).count();
                println!("a group {what} (of rows: {rows}): {off} of {count} pixels differ under a mesh at rest");
                assert!(off <= count / 20, "{what}, rows {rows}: {off} of {count}");
                // what the mesh runs over: the block, in the group's own space
                let (picture, to_own) =
                    EffectCache::default().runs_over(&p.scenes[0], 1, 2048, &FileIds::default(), (g, mesh_id)).unwrap();
                let held = picture.content_bounds();
                let (a, b) = (
                    to_own.apply(Vec2::new(held.x0 as f32, held.y0 as f32)),
                    to_own.apply(Vec2::new(held.x1 as f32, held.y1 as f32)),
                );
                let near = |p: Vec2, x: f32| (p.x - x).abs() < 1.1 && (p.y - x).abs() < 1.1;
                assert!(near(a, 30.0) && near(b, 50.0), "{what}, rows {rows}: {a:?} {b:?}");
            }
        }
    }

    /// What an effect runs over is the layer as its effects before it leave it, not those after.
    #[test]
    fn an_effect_runs_over_what_those_before_it_make() {
        let mut p = Project::new("t", 64, 64, 24);
        let (first, second) = (red_stroke(&mut p), red_stroke(&mut p));
        let mesh = Effect::new(p.new_id(), effects::MESH);
        let id = mesh.id;
        let l = &mut p.scenes[0].layers[0].drawings[0].layers[0];
        l.pixels.paste(20, 20, 10, 10, &[255; 400]);
        l.effects = vec![first, mesh, second];
        let host = l.id;
        let over = |effect: Id| {
            let cache = EffectCache::default();
            let (r, m) = cache.runs_over(&p.scenes[0], 1, 2048, &FileIds::default(), (host, effect)).unwrap();
            assert!(is_identity(m));
            r.content_bounds()
        };
        // the stroke before it, 2 px round the block; the one after it not
        assert_eq!(over(id), IRect::new(18, 18, 32, 32));
        assert_eq!(over(p.scenes[0].layers[0].drawings[0].layers[0].effects[0].id), IRect::new(20, 20, 30, 30));
        assert!(EffectCache::default().runs_over(&p.scenes[0], 1, 2048, &FileIds::default(), (0, id)).is_none());
    }
}
