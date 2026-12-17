//! A layer's transform: where its content shows. The content keeps its own coordinates (for a
//! drawing's layer, canvas pixels before the transform); the transform scales it, then turns it,
//! both about its pivot, and puts the pivot at its position:
//!
//! `M(x) = position + R(rotation) · S(scale) · (x − pivot)`
//!
//! Rotation is in radians, positive turning clockwise on the y-down canvas. A flip is a negative
//! scale. Without a pivot the content turns and scales about its own origin.
//!
//! Keys override the plain values frame by frame: a position channel (with its motion path) or
//! position across and down, rotation, and scale across and down. The pivot is never keyed.

use serde_json::{Map, Value, json};

use crate::easing::Easing;
use crate::geom::{Affine, IRect, Vec2};
use crate::keyframes::{
    Channel, FLOAT, KeyValue, Keyframes, POINT, POSITION, POSITION_X, POSITION_Y, ROTATION, SCALE_X, SCALE_Y,
};
use crate::projfile::json::{array_at, bool_at, get, int, number};
use crate::raster::{Raster, TILE, tile_rect, tiles_over};

/// The channels a transform's keys are kept in.
pub const CHANNELS: [&str; 6] = [POSITION, POSITION_X, POSITION_Y, ROTATION, SCALE_X, SCALE_Y];

/// The least size a scale keeps (a smaller one would fold the content away).
pub const MIN_SCALE: f32 = 1e-4;

/// Where a layer's content shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub position: Vec2,
    /// Radians, clockwise on the canvas.
    pub rotation: f32,
    pub scale: Vec2,
    /// The point of the content it turns and scales about, which lands on `position`; none: the
    /// content's origin.
    pub pivot: Option<Vec2>,
    /// The pivot follows the content's middle as the content changes (while no transform keys
    /// are kept).
    pub auto_pivot: bool,
}

impl Default for Transform {
    fn default() -> Transform {
        Transform { position: Vec2::ZERO, rotation: 0.0, scale: Vec2::new(1.0, 1.0), pivot: None, auto_pivot: true }
    }
}

/// Whether two values are the same as far as showing goes.
fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-5 * (1.0 + a.abs().max(b.abs()))
}

impl Transform {
    /// A transform leaving content where it is, about `pivot`.
    pub fn still_at(pivot: Vec2) -> Transform {
        Transform { position: pivot, pivot: Some(pivot), ..Transform::default() }
    }

    /// The pivot, the content's origin when there is none.
    pub fn pivot_point(&self) -> Vec2 {
        self.pivot.unwrap_or(Vec2::ZERO)
    }

    /// The turn and scale alone (no move).
    pub fn linear(&self) -> Affine {
        let (s, c) = finite(self.rotation, 0.0).sin_cos();
        let (sx, sy) = (finite(self.scale.x, 1.0), finite(self.scale.y, 1.0));
        Affine { a: c * sx, b: s * sx, c: -s * sy, d: c * sy, e: 0.0, f: 0.0 }
    }

    /// The map from the content's points to where they show.
    pub fn matrix(&self) -> Affine {
        let l = self.linear();
        let p = finite_point(self.position);
        let t = p - l.apply(finite_point(self.pivot_point()));
        Affine { e: t.x, f: t.y, ..l }
    }

    /// Whether it leaves the content where it is.
    pub fn is_identity(&self) -> bool {
        let pv = self.pivot_point();
        near(self.rotation, 0.0)
            && near(self.scale.x, 1.0)
            && near(self.scale.y, 1.0)
            && near(self.position.x, pv.x)
            && near(self.position.y, pv.y)
    }

    /// The same placement about a new pivot: the position moves so nothing shows moved.
    pub fn with_pivot(&self, pivot: Vec2) -> Transform {
        let moved = self.linear().apply(pivot - self.pivot_point());
        Transform { position: self.position + moved, pivot: Some(pivot), ..*self }
    }

    /// Its plain values with `keys` over them at frame `local`: the position along its channel
    /// (else across and down from theirs), rotation and scale from theirs.
    pub fn tweened(&self, keys: &Keyframes, local: i64) -> Transform {
        let mut t = *self;
        match keys.channel(POSITION).filter(|c| c.kind == POINT).and_then(|c| c.point_at(local)) {
            Some(p) => t.position = p,
            None => {
                if let Some(x) = keys.float_at(POSITION_X, local) {
                    t.position.x = x;
                }
                if let Some(y) = keys.float_at(POSITION_Y, local) {
                    t.position.y = y;
                }
            }
        }
        if let Some(r) = keys.float_at(ROTATION, local) {
            t.rotation = r;
        }
        if let Some(x) = keys.float_at(SCALE_X, local) {
            t.scale.x = x;
        }
        if let Some(y) = keys.float_at(SCALE_Y, local) {
            t.scale.y = y;
        }
        t
    }

    /// The short form newer layers keep (`p r s pv up`): the position always, the rotation when
    /// turned, the scale when scaled, the pivot when set, the pivot's following only when off.
    pub fn json(&self) -> Value {
        let mut m = Map::new();
        m.insert("p".into(), pair(self.position));
        if self.rotation != 0.0 {
            m.insert("r".into(), crate::projfile::json::num(self.rotation));
        }
        if self.scale != Vec2::new(1.0, 1.0) {
            m.insert("s".into(), pair(self.scale));
        }
        if let Some(pv) = self.pivot {
            m.insert("pv".into(), pair(pv));
        }
        if !self.auto_pivot {
            m.insert("up".into(), Value::Bool(false));
        }
        Value::Object(m)
    }

    /// The older keyed form (`v pX pY r sX sY pi aU`), each part one key holding its value.
    pub fn legacy_json(&self) -> Value {
        let n = crate::projfile::json::num;
        let one = |vl: Value| json!({"v": 1, "k": [{"v": 1, "f": 0, "vl": vl, "e": {"md": 2, "tp": 0}}]});
        let position = |v: f32| one(json!({"v": 1, "vl": n(v), "i": 0, "o": 0}));
        let pv = self.pivot_point();
        json!({
            "v": 1,
            "pX": position(self.position.x),
            "pY": position(self.position.y),
            "r": one(n(self.rotation)),
            "sX": one(n(self.scale.x)),
            "sY": one(n(self.scale.y)),
            "pi": [n(pv.x), n(pv.y)],
            "aU": self.auto_pivot,
        })
    }

    /// Reads a transform in either form, with the keys the older form keeps inline (parts with
    /// more than one key), as channels.
    pub fn read(tf: Option<&Value>) -> (Transform, Vec<Channel>) {
        let Some(tf) = tf.filter(|v| v.is_object()) else { return (Transform::default(), Vec::new()) };
        let at = |a: &[Value], i: usize| a.get(i).and_then(number).map(|v| v as f32).filter(|v| v.is_finite());
        let point = |k: &str| {
            let a = array_at(tf, k);
            Some(Vec2::new(at(a, 0)?, at(a, 1)?))
        };
        if let Some(position) = point("p") {
            let scale = point("s").unwrap_or(Vec2::new(1.0, 1.0));
            let rotation = get(tf, "r").and_then(number).map_or(0.0, |r| finite(r as f32, 0.0));
            let auto_pivot = bool_at(tf, "up").unwrap_or(true);
            return (Transform { position, rotation, scale, pivot: point("pv"), auto_pivot }, Vec::new());
        }
        legacy(tf, point("pi"))
    }
}

/// The older keyed form: each part's first key is its plain value; parts with more keys become
/// channels (the position as one channel when across and down share their frames and curves).
fn legacy(tf: &Value, pivot: Option<Vec2>) -> (Transform, Vec<Channel>) {
    let keys = |k: &str| get(tf, k).and_then(|c| get(c, "k")).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    // a key's value: a number, or a position's `{"vl": n, "i": …, "o": …}`
    let value = |key: &Value| -> Option<(f32, f32, f32)> {
        let vl = get(key, "vl")?;
        let n = |v: Option<&Value>| v.and_then(number).map_or(0.0, |x| finite(x as f32, 0.0));
        if vl.is_object() {
            Some((n(get(vl, "vl")), n(get(vl, "i")), n(get(vl, "o"))))
        } else {
            Some((n(Some(vl)), 0.0, 0.0))
        }
    };
    let first = |k: &str| keys(k).first().and_then(value).map(|v| v.0);
    let easing = |key: &Value| get(key, "e").map(Easing::from_json).unwrap_or_default();
    let frame = |key: &Value| get(key, "f").and_then(int);
    let float_channel = |k: &str, id: &str| -> Option<Channel> {
        let list = keys(k);
        if list.len() < 2 {
            return None;
        }
        let mut c = Channel::new(id, FLOAT);
        for key in list {
            if let (Some(f), Some((v, _, _))) = (frame(key), value(key)) {
                c.set(f, KeyValue::Float(v), &easing(key));
            }
        }
        Some(c)
    };
    let pv = pivot.unwrap_or(Vec2::ZERO);
    let t = Transform {
        position: Vec2::new(first("pX").unwrap_or(pv.x), first("pY").unwrap_or(pv.y)),
        rotation: first("r").unwrap_or(0.0),
        scale: Vec2::new(first("sX").unwrap_or(1.0), first("sY").unwrap_or(1.0)),
        pivot,
        auto_pivot: bool_at(tf, "aU").unwrap_or(true),
    };
    let mut channels: Vec<Channel> =
        [("r", ROTATION), ("sX", SCALE_X), ("sY", SCALE_Y)].iter().filter_map(|(k, id)| float_channel(k, id)).collect();
    let (xs, ys) = (keys("pX"), keys("pY"));
    if xs.len() > 1 || ys.len() > 1 {
        let paired =
            xs.len() == ys.len() && xs.iter().zip(ys).all(|(a, b)| frame(a) == frame(b) && easing(a) == easing(b));
        if paired {
            let mut c = Channel::new(POSITION, POINT);
            for (a, b) in xs.iter().zip(ys) {
                let (Some(f), Some((x, xi, xo)), Some((y, yi, yo))) = (frame(a), value(a), value(b)) else { continue };
                let value =
                    KeyValue::Point { at: Vec2::new(x, y), inward: Vec2::new(xi, yi), outward: Vec2::new(xo, yo) };
                c.set(f, value, &easing(a));
            }
            channels.push(c);
        } else {
            channels.extend(float_channel("pX", POSITION_X));
            channels.extend(float_channel("pY", POSITION_Y));
        }
    }
    (t, channels)
}

fn finite(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

fn finite_point(p: Vec2) -> Vec2 {
    Vec2::new(finite(p.x, 0.0), finite(p.y, 0.0))
}

fn pair(p: Vec2) -> Value {
    Value::Array(vec![crate::projfile::json::num(p.x), crate::projfile::json::num(p.y)])
}

/// Whether `keys` hold any of a transform's channels.
pub fn has_keys(keys: &Keyframes) -> bool {
    CHANNELS.iter().any(|c| keys.channel(c).is_some())
}

/// A group's transform (and keys) above a layer: groups pass their placement on to what is in
/// them, and their parallax depth (see [`crate::parallax`]).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Parent {
    pub transform: Transform,
    pub keyframes: Keyframes,
    pub parallax: f32,
}

impl Parent {
    /// Its map at frame `local` (its own frames).
    pub fn matrix_at(&self, local: i64) -> Affine {
        self.transform.tweened(&self.keyframes, local).matrix()
    }
}

/// The maps of `parents` (outermost first) at `local`, one after another: inner maps first.
pub fn parents_at(parents: &[Parent], local: i64) -> Affine {
    parents.iter().rev().fold(Affine::IDENTITY, |m, p| m.then(p.matrix_at(local)))
}

/// Whether `m` moves nothing.
pub fn is_identity(m: Affine) -> bool {
    let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
    close(m.a, 1.0) && close(m.b, 0.0) && close(m.c, 0.0) && close(m.d, 1.0) && m.e.abs() < 1e-4 && m.f.abs() < 1e-4
}

/// Whether `m` only moves by whole pixels: its move.
pub fn whole_move(m: Affine) -> Option<(i32, i32)> {
    let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
    let whole = |v: f32| (v.is_finite() && (v - v.round()).abs() < 1e-4 && v.abs() < 1e7).then(|| v.round() as i32);
    if close(m.a, 1.0) && close(m.b, 0.0) && close(m.c, 0.0) && close(m.d, 1.0) {
        return Some((whole(m.e)?, whole(m.f)?));
    }
    None
}

/// The rectangle `r` covers once mapped by `m` (its corners' box), widened to whole pixels.
pub fn mapped_bounds(m: Affine, r: IRect) -> IRect {
    if r.is_empty() {
        return IRect::EMPTY;
    }
    let corners =
        [(r.x0, r.y0), (r.x1, r.y0), (r.x0, r.y1), (r.x1, r.y1)].map(|(x, y)| m.apply(Vec2::new(x as f32, y as f32)));
    if !corners.iter().all(|c| c.is_finite()) {
        return IRect::EMPTY;
    }
    let clamp = |v: f32| v.clamp(-1.0e7, 1.0e7) as i32;
    IRect::new(
        clamp(corners.iter().map(|c| c.x).fold(f32::INFINITY, f32::min).floor()),
        clamp(corners.iter().map(|c| c.y).fold(f32::INFINITY, f32::min).floor()),
        clamp(corners.iter().map(|c| c.x).fold(f32::NEG_INFINITY, f32::max).ceil()),
        clamp(corners.iter().map(|c| c.y).fold(f32::NEG_INFINITY, f32::max).ceil()),
    )
}

/// The pixel of `src` at `(x, y)` (between pixels, blended from the four nearest; or the one under
/// it with `nearest`), premultiplied, clear off the picture.
pub fn sample(src: &Raster, x: f32, y: f32, nearest: bool) -> [f32; 4] {
    let beyond = src.has_beyond();
    // (its own tiles reach a little past the canvas where its edge cuts them)
    let (cols, rows) = src.grid();
    let (gw, gh) = (i64::from(cols) * i64::from(TILE), i64::from(rows) * i64::from(TILE));
    let get = |ix: i64, iy: i64| -> [f32; 4] {
        if ix < 0 || iy < 0 || ix >= gw || iy >= gh {
            // (what lies past the canvas)
            return match (beyond, i32::try_from(ix), i32::try_from(iy)) {
                (true, Ok(x), Ok(y)) => src.pixel_at(x, y).map(f32::from),
                _ => [0.0; 4],
            };
        }
        src.pixel(ix as u32, iy as u32).map(f32::from)
    };
    sample_by(get, x, y, nearest)
}

/// As [`sample`], the pixels read by `get` (whole pixels' places in, premultiplied channels out).
#[inline]
fn sample_by(get: impl Fn(i64, i64) -> [f32; 4], x: f32, y: f32, nearest: bool) -> [f32; 4] {
    if !x.is_finite() || !y.is_finite() {
        return [0.0; 4];
    }
    if nearest {
        return get(x.floor() as i64, y.floor() as i64);
    }
    let (fx, fy) = (x - 0.5, y - 0.5);
    let (ix, iy) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - ix, fy - iy);
    let (ix, iy) = (ix as i64, iy as i64);
    let (a, b, c, d) = (get(ix, iy), get(ix + 1, iy), get(ix, iy + 1), get(ix + 1, iy + 1));
    let mut out = [0.0; 4];
    for (k, o) in out.iter_mut().enumerate() {
        let v = |p: [f32; 4]| p.get(k).copied().unwrap_or(0.0);
        let top = v(a) + (v(b) - v(a)) * tx;
        let bottom = v(c) + (v(d) - v(c)) * tx;
        *o = top + (bottom - top) * ty;
    }
    out
}

/// The pixel of `src` under point `(x, y)` of the space `inv` maps back into it (none: its own
/// space), clear off the picture.
pub fn pixel_under(src: &Raster, inv: Option<Affine>, x: f32, y: f32) -> [u8; 4] {
    let q = inv.map_or(Vec2::new(x, y), |m| m.apply(Vec2::new(x, y)));
    if !(q.x >= 0.0 && q.y >= 0.0 && q.x < src.width() as f32 && q.y < src.height() as f32) {
        // (what lies past the canvas)
        if src.has_beyond() && q.x.is_finite() && q.y.is_finite() && q.x.abs() < 1.0e7 && q.y.abs() < 1.0e7 {
            return src.pixel_at(q.x.floor() as i32, q.y.floor() as i32);
        }
        return [0; 4];
    }
    src.pixel(q.x as u32, q.y as u32)
}

/// `m` with a move alone made one by whole pixels: a picture that is only moved (not turned,
/// scaled or flipped) is laid pixel for pixel, never blended between its pixels, moved by the
/// nearest whole number of them (a half going on: 2.5 goes 3, 2.49 goes 2).
pub fn snapped(m: Affine) -> Affine {
    let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
    let only_moved = close(m.a, 1.0) && close(m.b, 0.0) && close(m.c, 0.0) && close(m.d, 1.0);
    if only_moved && m.e.is_finite() && m.f.is_finite() {
        Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: (m.e + 0.5).floor(), f: (m.f + 0.5).floor() }
    } else {
        m
    }
}

/// The map back from where a layer shows into its pixels (a move alone by whole pixels, as
/// [`snapped`]), none when it shows unmoved.
pub fn back_map(m: Affine) -> Option<Affine> {
    let m = snapped(m);
    if is_identity(m) {
        None
    } else {
        Some(m.inverse().unwrap_or(Affine { a: 0.0, b: 0.0, c: 0.0, d: 0.0, e: -1.0e9, f: -1.0e9 }))
    }
}

/// A layer's picture `src` drawn through `m` (from its pixels to the new picture's) into a clear
/// picture of `width` × `height`, blended between pixels (or the nearest with `nearest`); a move
/// alone goes by whole pixels ([`snapped`]).
pub fn place(src: &Raster, m: Affine, width: u32, height: u32, nearest: bool) -> Raster {
    place_exact(src, snapped(m), width, height, nearest)
}

/// As [`place`], a move alone blended between pixels too (a selection's lifted pixels, dropped
/// with the Resizing Filter).
pub fn place_exact(src: &Raster, m: Affine, width: u32, height: u32, nearest: bool) -> Raster {
    let mut out = Raster::new(width, height);
    if (src.width(), src.height()) == (out.width(), out.height()) && is_identity(m) && !src.has_beyond() {
        return src.clone();
    }
    let area = out.bounds();
    place_into(src, m, &mut out, area, nearest);
    out
}

/// As [`place_exact`], what lands past the canvas kept as far as the picture's reach (see
/// [`Raster::reach`]), which grows to take it in as far as it may (see [`Raster::reach_over`]):
/// a selection's lifted pixels dropped past the page, a layer's pixels moved there.
pub fn place_keeping(src: &Raster, m: Affine, width: u32, height: u32, nearest: bool) -> Raster {
    let mut out = Raster::new(width, height);
    out.reach_over(mapped_bounds(m, src.content_tile_bounds()));
    let area = out.reach();
    place_into(src, m, &mut out, area, nearest);
    out
}

/// A place reaching this many of the picture's tiles is shared among threads (fewer aren't worth
/// their start); they make this many tiles each at a time before those are laid.
const PLACE_SHARED_FROM: usize = 24;
const PLACE_BATCH: usize = 32;

/// Tiles placed on one thread: each one's column and row, and its pixels.
type PlacedTiles = Vec<((i32, i32), Vec<u8>)>;

/// `src` drawn through `m` into `out` (clear) within `area`: tile by tile, a large one shared
/// among threads.
fn place_into(src: &Raster, m: Affine, out: &mut Raster, area: IRect, nearest: bool) {
    let Some(inv) = m.inverse() else { return };
    let reach = mapped_bounds(m, src.content_tile_bounds()).intersect(area);
    if reach.is_empty() {
        return;
    }
    let tiles: Vec<(i32, i32)> = tiles_over(reach).collect();
    let threads =
        std::thread::available_parallelism().map_or(1, |n| n.get()).min(8).min(tiles.len() / PLACE_SHARED_FROM);
    let bytes = (TILE * TILE * 4) as usize;
    if threads < 2 {
        let mut block = vec![0u8; bytes];
        for &t in &tiles {
            if place_tile(src, inv, t, area, nearest, &mut block) {
                lay_placed(out, t, &block, area);
            }
        }
        return;
    }
    for batch in tiles.chunks(threads * PLACE_BATCH) {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let made: Vec<PlacedTiles> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..threads)
                .map(|_| {
                    scope.spawn(|| {
                        let mut mine = Vec::new();
                        let mut block = vec![0u8; bytes];
                        while let Some(&t) = batch.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                            if place_tile(src, inv, t, area, nearest, &mut block) {
                                mine.push((t, block.clone()));
                            }
                        }
                        mine
                    })
                })
                .collect();
            workers.into_iter().filter_map(|w| w.join().ok()).collect()
        });
        for (t, block) in made.into_iter().flatten() {
            lay_placed(out, t, &block, area);
        }
    }
}

/// Tile `(tx, ty)` of `src` drawn through the inverse map `inv` into `block` (its pixels outside
/// `area` clear); whether any has ink.
fn place_tile(src: &Raster, inv: Affine, (tx, ty): (i32, i32), area: IRect, nearest: bool, block: &mut [u8]) -> bool {
    let o = tile_rect(tx, ty);
    let reader = src.reader();
    let mut ink = false;
    for (i, px) in block.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (o.x0 + (i as u32 % TILE) as i32, o.y0 + (i as u32 / TILE) as i32);
        *px = [0; 4];
        if x < area.x0 || y < area.y0 || x >= area.x1 || y >= area.y1 {
            continue;
        }
        let q = inv.apply(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
        let s = sample_by(|ix, iy| reader.at(ix, iy).map(f32::from), q.x, q.y, nearest);
        if s[3] > 0.0 {
            *px = s.map(crate::raster::round_u8);
            ink |= px[3] > 0;
        }
    }
    ink
}

/// `block` laid as tile `(tx, ty)` of `out`, placed within `area`.
fn lay_placed(out: &mut Raster, (tx, ty): (i32, i32), block: &[u8], area: IRect) {
    let o = tile_rect(tx, ty);
    let bounds = out.bounds();
    if let Some(tile) = out.tile_mut_at(tx, ty) {
        tile.px.copy_from_slice(block);
        if o.intersect(bounds) != o && area.intersect(bounds) != area {
            out.mark_past_edge();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::easing::EaseKind;
    use serde_json::json;

    fn close(a: Vec2, b: Vec2) -> bool {
        a.distance(b) < 1e-3
    }

    /// A large picture placed (turned, scaled and moved) is shared among threads, laying the same
    /// pixels as one tile after another on one thread.
    #[test]
    fn a_large_place_shared_among_threads_lays_what_one_thread_does() {
        let (w, h) = (2048, 1536);
        let mut src = Raster::new(w, h);
        let (cols, rows) = src.grid();
        for ty in 0..rows {
            for tx in 0..cols {
                if (tx + ty) % 5 == 0 {
                    continue;
                }
                let Some(tile) = src.tile_mut(tx, ty) else { continue };
                for (i, px) in tile.px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let v = ((i as u32 * 7 + tx * 13 + ty * 29) % 251) as u8;
                    *px = [v / 2, v / 3, v / 4, v];
                }
            }
        }
        let m = Affine::translate(Vec2::new(-1024.0, -768.0))
            .then(Affine::rotate(0.3))
            .then(Affine::scale(0.9))
            .then(Affine::translate(Vec2::new(1100.0, 700.0)));
        let started = std::time::Instant::now();
        let shared = place_exact(&src, m, w, h, false);
        let took_shared = started.elapsed();
        let mut one = Raster::new(w, h);
        let (inv, area) = (m.inverse().unwrap(), one.bounds());
        let mut block = vec![0u8; (TILE * TILE * 4) as usize];
        let started = std::time::Instant::now();
        for t in tiles_over(mapped_bounds(m, src.content_tile_bounds()).intersect(area)) {
            if place_tile(&src, inv, t, area, false, &mut block) {
                lay_placed(&mut one, t, &block, area);
            }
        }
        let took_one = started.elapsed();
        println!("{w}×{h} placed: shared {took_shared:?}, one thread {took_one:?}");
        assert!(!shared.is_clear());
        assert!(shared == one);
    }

    /// A place reads its picture through a reader taking its tiles once: each pixel what sampling
    /// the picture pixel by pixel gives (its edges, past its canvas, packed or not, turned, scaled,
    /// moved by part of a pixel, nearest or blended).
    #[test]
    fn a_place_reads_what_sampling_the_picture_pixel_by_pixel_reads() {
        let (w, h) = (150, 100);
        let mut src = Raster::new(w, h);
        let (cols, rows) = src.grid();
        for ty in 0..rows {
            for tx in 0..cols {
                let Some(tile) = src.tile_mut(tx, ty) else { continue };
                for (i, px) in tile.px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let v = ((i as u32 * 13 + tx * 31 + ty * 7) % 256) as u8;
                    *px = [v / 2, v / 3, v / 4, v];
                }
            }
        }
        // pixels past its canvas too
        if let Some(t) = src.tile_mut_at(-1, -1) {
            for px in t.px.as_chunks_mut::<4>().0 {
                *px = [10, 20, 30, 200];
            }
        }
        for m in [
            Affine::translate(Vec2::new(-75.0, -50.0))
                .then(Affine::rotate(0.3))
                .then(Affine::translate(Vec2::new(80.0, 60.0))),
            Affine::scale(1.7).then(Affine::translate(Vec2::new(10.3, -4.6))),
            Affine::translate(Vec2::new(30.4, 20.6)),
        ] {
            for nearest in [false, true] {
                let placed = place_exact(&src, m, w, h, nearest);
                let inv = m.inverse().unwrap();
                for y in 0..h {
                    for x in 0..w {
                        let q = inv.apply(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
                        let s = sample(&src, q.x, q.y, nearest);
                        let want = if s[3] > 0.0 { s.map(|v| v.round().clamp(0.0, 255.0) as u8) } else { [0; 4] };
                        assert_eq!(placed.pixel(x, y), want, "({x}, {y}) {m:?} nearest {nearest}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_matrix_scales_then_turns_about_the_pivot_and_puts_it_at_the_position() {
        let t = Transform {
            position: Vec2::new(100.0, 50.0),
            rotation: std::f32::consts::FRAC_PI_2,
            scale: Vec2::new(2.0, 3.0),
            pivot: Some(Vec2::new(10.0, 20.0)),
            auto_pivot: true,
        };
        let m = t.matrix();
        // the pivot lands on the position
        assert!(close(m.apply(Vec2::new(10.0, 20.0)), Vec2::new(100.0, 50.0)));
        // one unit right of the pivot: scaled 2, then a quarter turn clockwise (down the canvas)
        assert!(close(m.apply(Vec2::new(11.0, 20.0)), Vec2::new(100.0, 52.0)));
        // one unit down: scaled 3, turned to the left
        assert!(close(m.apply(Vec2::new(10.0, 21.0)), Vec2::new(97.0, 50.0)));
        assert!(!t.is_identity());
        assert!(Transform::still_at(Vec2::new(5.0, 6.0)).is_identity());
        assert!(Transform::still_at(Vec2::new(5.0, 6.0)).matrix() == Affine::IDENTITY);
        // no pivot: about the origin
        let t = Transform { position: Vec2::new(3.0, 4.0), ..Transform::default() };
        assert!(close(t.matrix().apply(Vec2::ZERO), Vec2::new(3.0, 4.0)));
    }

    #[test]
    fn a_new_pivot_keeps_the_content_in_place() {
        let t = Transform {
            position: Vec2::new(40.0, 30.0),
            rotation: 0.6,
            scale: Vec2::new(1.5, -0.5),
            pivot: Some(Vec2::new(5.0, 5.0)),
            auto_pivot: true,
        };
        let u = t.with_pivot(Vec2::new(60.0, -10.0));
        assert_eq!(u.pivot, Some(Vec2::new(60.0, -10.0)));
        for p in [Vec2::ZERO, Vec2::new(7.0, 90.0), Vec2::new(-30.0, 2.0)] {
            assert!(close(t.matrix().apply(p), u.matrix().apply(p)));
        }
    }

    #[test]
    fn both_forms_are_read_and_the_short_one_written_as_the_app_writes_it() {
        let (t, keys) =
            Transform::read(Some(&json!({"p": [141, 575], "pv": [141, 575], "r": 0.52359873, "s": [2, 1]})));
        assert!(keys.is_empty());
        assert_eq!(t.position, Vec2::new(141.0, 575.0));
        assert_eq!(t.pivot, Some(Vec2::new(141.0, 575.0)));
        assert!((t.rotation - std::f32::consts::FRAC_PI_6).abs() < 1e-6);
        assert_eq!(t.scale, Vec2::new(2.0, 1.0));
        assert!(t.auto_pivot);
        // written back: the same keys, the same values once read
        let written = t.json();
        let keys: Vec<&str> = written.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(keys, ["p", "pv", "r", "s"]);
        assert_eq!(Transform::read(Some(&written)).0, t);
        // defaults left out; the pivot's following written only when off
        let t = Transform { pivot: None, auto_pivot: false, ..Transform::default() };
        assert_eq!(t.json(), json!({"p": [0, 0], "up": false}));
        assert_eq!(Transform::read(Some(&t.json())).0, t);
        // no pivot read: none
        assert_eq!(Transform::read(Some(&json!({"p": [1, 2]}))).0.pivot, None);
    }

    #[test]
    fn the_older_form_gives_plain_values_and_channels_for_parts_with_keys() {
        let key = |f: i64, vl: serde_json::Value| json!({"v": 1, "f": f, "vl": vl, "e": {"md": 2, "tp": 0}});
        let pos = |v: f64| json!({"v": 1, "vl": v, "i": 0, "o": 0});
        let tf = json!({
            "v": 1,
            "pX": {"v": 1, "k": [key(0, pos(10.0)), key(5, pos(30.0))]},
            "pY": {"v": 1, "k": [key(0, pos(20.0)), key(5, pos(40.0))]},
            "r": {"v": 1, "k": [key(0, json!(0.5))]},
            "sX": {"v": 1, "k": [key(0, json!(1)), key(4, json!(2))]},
            "sY": {"v": 1, "k": [key(0, json!(1))]},
            "pi": [127, 145.5],
            "aU": true,
        });
        let (t, channels) = Transform::read(Some(&tf));
        assert_eq!(t.position, Vec2::new(10.0, 20.0));
        assert_eq!(t.pivot, Some(Vec2::new(127.0, 145.5)));
        assert_eq!((t.rotation, t.scale), (0.5, Vec2::new(1.0, 1.0)));
        let ids: Vec<&str> = channels.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, [SCALE_X, POSITION]);
        let p = channels.iter().find(|c| c.id == POSITION).unwrap();
        assert_eq!(p.point_at(5), Some(Vec2::new(30.0, 40.0)));
        // across and down keyed at different frames: two channels of their own
        let tf = json!({
            "pX": {"v": 1, "k": [key(0, pos(10.0)), key(5, pos(30.0))]},
            "pY": {"v": 1, "k": [key(0, pos(20.0)), key(3, pos(40.0))]},
            "pi": [0, 0],
        });
        let ids: Vec<String> = Transform::read(Some(&tf)).1.into_iter().map(|c| c.id).collect();
        assert_eq!(ids, [POSITION_X, POSITION_Y]);
        // the older form as written reads back
        let t = Transform { rotation: 0.25, scale: Vec2::new(2.0, 0.5), ..Transform::still_at(Vec2::new(8.0, 9.0)) };
        assert_eq!(Transform::read(Some(&t.legacy_json())), (t, Vec::new()));
    }

    #[test]
    fn keys_override_the_plain_values() {
        let mut keys = Keyframes::default();
        let e = Easing::new(EaseKind::Linear);
        let rot = keys.channel_mut(ROTATION, FLOAT).unwrap();
        rot.set(0, KeyValue::Float(0.0), &e);
        rot.set(10, KeyValue::Float(1.0), &e);
        let x = keys.channel_mut(POSITION_X, FLOAT).unwrap();
        x.set(0, KeyValue::Float(100.0), &e);
        let t = Transform::still_at(Vec2::new(5.0, 6.0));
        let at = t.tweened(&keys, 5);
        assert!((at.rotation - 0.5).abs() < 1e-6);
        assert_eq!(at.position, Vec2::new(100.0, 6.0));
        assert!(has_keys(&keys));
        // a position channel wins over across and down
        let p = keys.channel_mut(POSITION, POINT).unwrap();
        p.set(0, KeyValue::Point { at: Vec2::new(1.0, 2.0), inward: Vec2::ZERO, outward: Vec2::ZERO }, &e);
        assert_eq!(t.tweened(&keys, 5).position, Vec2::new(1.0, 2.0));
    }

    #[test]
    fn groups_pass_their_placement_on_innermost_first() {
        let outer = Parent {
            transform: Transform { position: Vec2::new(10.0, 0.0), ..Transform::default() },
            ..Parent::default()
        };
        let inner =
            Parent { transform: Transform { scale: Vec2::new(2.0, 2.0), ..Transform::default() }, ..Parent::default() };
        let m = parents_at(&[outer, inner], 0);
        // scaled by the inner group, then moved by the outer
        assert!(close(m.apply(Vec2::new(3.0, 4.0)), Vec2::new(16.0, 8.0)));
    }

    #[test]
    fn a_picture_placed_through_a_map() {
        let mut src = Raster::new(100, 80);
        src.paste(10, 10, 4, 4, &[255; 64]);
        // moved by whole pixels: the same pixels further on
        let moved = place(&src, Affine::translate(Vec2::new(20.0, 5.0)), 100, 80, false);
        assert_eq!(moved.pixel(32, 17), [255; 4]);
        assert_eq!(moved.pixel(12, 12), [0; 4]);
        assert_eq!(moved.painted_bounds(), IRect::new(30, 15, 34, 19));
        // doubled about the origin: twice as large
        let big = place(&src, Affine::scale(2.0), 100, 80, true);
        assert_eq!(big.painted_bounds(), IRect::new(20, 20, 28, 28));
        // unmoved: the same picture
        assert_eq!(place(&src, Affine::IDENTITY, 100, 80, false), src);
        // off the picture: nothing
        assert!(place(&src, Affine::translate(Vec2::new(500.0, 0.0)), 100, 80, false).is_clear());
        assert_eq!(whole_move(Affine::translate(Vec2::new(3.0, -2.0))), Some((3, -2)));
        assert_eq!(whole_move(Affine::translate(Vec2::new(3.5, 0.0))), None);
    }

    #[test]
    fn a_picture_only_moved_lands_on_whole_pixels_unblended() {
        // the app's export of a layer keyed from (540.5, 360.5) to (995.5, 645.62) shows its edge
        // rows as when unmoved (244, 155, 134 down the top edge) at frames 3 to 5: moved by the
        // nearest whole pixels (y +142.56 → +143, +285.12 → +285, x +426.56 → +427, and +455.5 →
        // +456 on our own file there)
        let mut src = Raster::new(40, 40);
        src.paste(10, 10, 4, 4, &[255; 64]);
        let moves =
            [(2.4, 3.6, 12, 14), (2.6, -0.4, 13, 10), (-1.5, 0.5, 9, 11), (0.49, 0.0, 10, 10), (2.5, 2.49, 13, 12)];
        for (dx, dy, x0, y0) in moves {
            let moved = place(&src, Affine::translate(Vec2::new(dx, dy)), 40, 40, false);
            assert_eq!(moved.painted_bounds(), IRect::new(x0, y0, x0 + 4, y0 + 4), "moved by ({dx}, {dy})");
            assert_eq!(moved.pixel(x0 as u32, y0 as u32), [255; 4]);
        }
        // the same where a layer's pixel is looked up (the pipette, thumbnails)
        let back = back_map(Affine::translate(Vec2::new(2.4, 3.6))).unwrap();
        assert_eq!(back.apply(Vec2::new(12.5, 14.5)), Vec2::new(10.5, 10.5));
        // a slight move stays where it was
        assert!(back_map(Affine::translate(Vec2::new(0.3, -0.2))).is_none());
        // turned or scaled: still blended
        assert_eq!(snapped(Affine::scale(2.0)), Affine::scale(2.0));
        let turned = Affine::rotate(0.1).then(Affine::translate(Vec2::new(0.5, 0.5)));
        assert_eq!(snapped(turned), turned);
        let soft = place(&src, turned, 40, 40, false);
        assert!(soft.painted_bounds().width() > 4);
    }
}
