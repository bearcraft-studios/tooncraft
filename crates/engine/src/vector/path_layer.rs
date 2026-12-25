//! Path layers: one path drawn in one style (a fill, a stroke of a width, join, cap and side), the
//! stroke's run trimmed from either end and chosen points' corners rounded, each part keyable.
//! Groups holding only path layers are vector groups.

use std::collections::BTreeMap;
use std::f32::consts::PI;

use serde_json::{Map, Value};

use super::path::{PathPoint, Subpath};
use super::{
    MOST_POINTS, Paint, StrokeAlign, VectorArt, VectorShape, cap_code, join_code, others, pair, read_subpath, rgba,
    subpath_json,
};
use crate::brush::{LineCap, LineJoin};
use crate::colour::{Rgba, mix_oklab};
use crate::easing::Easing;
use crate::geom::{IRect, Vec2};
use crate::keyframes::{self, Channel, KeyValue, Keyframes};
use crate::projfile::json::{array_at, bool_at, f64_at, first_key, first_number, get, i64_at, int, num, number};
use crate::raster::Raster;

/// The record's form we write; the older one (1) is read and changed to it.
pub const PATH_VERSION: i64 = 2;

/// The channels a path layer keys beside opacity and its transform: fill and stroke colours, stroke
/// width, start and end trim, and an older file's whole path.
pub const FILL: &str = "fc";
pub const STROKE: &str = "sc";
pub const STROKE_WIDTH: &str = "sw";
pub const START_TRIM: &str = "st";
pub const END_TRIM: &str = "et";
pub const LEGACY_PATH: &str = "lcp";

/// The id of the channel keying point `point` of subpath `subpath` (its place and handles).
pub fn point_channel(subpath: usize, point: usize) -> String {
    format!("cp,{subpath},{point}")
}

/// The id of the channel keying the corner radius at point `point` of subpath `subpath`.
pub fn corner_channel(subpath: usize, point: usize) -> String {
    format!("cr,{subpath},{point}")
}

/// The subpath and point a channel id of the form `<prefix>,s,p` names.
fn indexed(id: &str, prefix: &str) -> Option<(usize, usize)> {
    let rest = id.strip_prefix(prefix)?.strip_prefix(',')?;
    let (s, p) = rest.split_once(',')?;
    Some((s.parse().ok()?, p.parse().ok()?))
}

/// Whether channel `id` changes what a path layer draws (not its opacity or transform).
pub fn draws(id: &str) -> bool {
    matches!(id, FILL | STROKE | STROKE_WIDTH | START_TRIM | END_TRIM | LEGACY_PATH)
        || indexed(id, "cp").is_some()
        || indexed(id, "cr").is_some()
}

/// Whether channel `id` keys the path itself (its points, corners, or an older file's whole path).
pub fn shapes_path(id: &str) -> bool {
    id == LEGACY_PATH || indexed(id, "cp").is_some() || indexed(id, "cr").is_some()
}

/// A path layer's own content: its path and style as a vector shape keeps them, the corners
/// rounded at chosen points, and the trims; with what it drew last (and for which frame).
#[derive(Clone, Debug)]
pub struct PathArt {
    pub shape: VectorShape,
    /// The radius rounding the corner at point `p` of subpath `s`, by `(s, p)`; none or 0 is sharp.
    pub corners: BTreeMap<(usize, usize), f32>,
    /// Where along each subpath's length the stroke starts and ends, 0..1.
    pub start_trim: f32,
    pub end_trim: f32,
    /// What it shows at frame `drawn_at` (from its drawing's first): its keys applied, corners
    /// rounded and trimmed. Not part of what it is.
    pub drawn: VectorArt,
    pub drawn_at: i64,
}

impl PartialEq for PathArt {
    fn eq(&self, o: &PathArt) -> bool {
        (&self.shape, &self.corners, self.start_trim, self.end_trim) == (&o.shape, &o.corners, o.start_trim, o.end_trim)
    }
}

impl Default for PathArt {
    fn default() -> PathArt {
        PathArt {
            shape: VectorShape::default(),
            corners: BTreeMap::new(),
            start_trim: 0.0,
            end_trim: 1.0,
            drawn: VectorArt::default(),
            drawn_at: 0,
        }
    }
}

fn join_of(code: Option<i64>) -> LineJoin {
    match code {
        Some(1) => LineJoin::Round,
        Some(2) => LineJoin::Bevel,
        _ => LineJoin::Miter,
    }
}

fn cap_of(code: Option<i64>) -> LineCap {
    match code {
        Some(1) => LineCap::Round,
        Some(2) => LineCap::Square,
        _ => LineCap::Butt,
    }
}

fn trim(v: Option<f64>, default: f32) -> f32 {
    v.map_or(default, |t| t as f32).clamp(0.0, 1.0)
}

/// A colour of a fill value (`{"c": colour}`), clear ones included.
fn fill_colour(v: &Value) -> Option<Rgba> {
    get(v, "c").map(rgba)
}

impl PathArt {
    /// Reads a record of the current form.
    pub fn read(layer: &Value) -> PathArt {
        let empty = Value::Object(Map::new());
        let path = get(layer, "p").unwrap_or(&empty);
        let mut budget = MOST_POINTS;
        let shape = VectorShape {
            subpaths: array_at(path, "s").iter().filter_map(|s| read_subpath(s, &mut budget)).collect(),
            fill: Paint::read(get(layer, "fC")),
            stroke: Paint::read(get(layer, "sC")),
            stroke_width: f64_at(layer, "sW").map_or(0.0, |w| (w as f32).clamp(0.0, 1.0e5)),
            join: join_of(i64_at(layer, "jS")),
            cap: cap_of(i64_at(layer, "cS")),
            align: StrokeAlign::from_code(i64_at(layer, "sA").unwrap_or(1)),
            other: Map::new(),
            path_other: others(path, &["s", "r"]),
        };
        let mut corners = BTreeMap::new();
        for [at, radius] in array_at(path, "r").as_chunks::<2>().0 {
            let (Some(s), Some(p), Some(r)) = (i64_at(at, "s"), i64_at(at, "p"), number(radius)) else { continue };
            let (Ok(s), Ok(p)) = (usize::try_from(s), usize::try_from(p)) else { continue };
            if (r as f32).is_finite() {
                corners.insert((s, p), (r as f32).clamp(-1.0e6, 1.0e6));
            }
        }
        PathArt {
            shape,
            corners,
            start_trim: trim(f64_at(layer, "sT"), 0.0),
            end_trim: trim(f64_at(layer, "eT"), 1.0),
            ..PathArt::default()
        }
    }

    /// Reads an older record: each property's first key is its value; a property with more keys
    /// gives a channel (the path one channel a point, when every key has as many points and is
    /// closed or open alike, else one channel of the whole paths).
    pub fn read_legacy(layer: &Value) -> (PathArt, Vec<Channel>) {
        let mut channels = Vec::new();
        let first_fill =
            |k: &str| get(layer, k).and_then(first_key).map_or(Paint::None, |f| Paint::read(Some(&fill_of(f))));
        let float = |k: &str, d: f32| get(layer, k).and_then(first_number).map_or(d, |v| v as f32);
        for (key, id) in [("sW", STROKE_WIDTH), ("sT", START_TRIM), ("eT", END_TRIM)] {
            channels.extend(Keyframes::from_inline(id, get(layer, key)));
        }
        for (key, id) in [("fC", FILL), ("sC", STROKE)] {
            let keys = legacy_keys(get(layer, key));
            if keys.len() >= 2 {
                let mut c = Channel::new(id, keyframes::FILL);
                for (frame, v, easing) in keys {
                    c.set(frame, KeyValue::Other(fill_of(v)), &easing);
                }
                channels.push(c);
            }
        }
        let paths = legacy_keys(get(layer, "p"));
        let first = paths.first().map(|(_, v, _)| legacy_path(v)).unwrap_or_default();
        if paths.len() >= 2 {
            let shape_of = |v: &Value| (array_at(v, "cp").len(), bool_at(v, "cl").unwrap_or(false));
            let first_path = paths.first().map_or(&Value::Null, |p| p.1);
            if paths.iter().all(|(_, v, _)| shape_of(v) == shape_of(first_path)) {
                let n = array_at(first_path, "cp").len();
                for j in 0..n {
                    let mut point = Channel::new(&point_channel(0, j), keyframes::POINT);
                    let mut corner = Channel::new(&corner_channel(0, j), keyframes::FLOAT);
                    for (frame, v, easing) in &paths {
                        let Some(p) = array_at(v, "cp").get(j) else { continue };
                        let (at, inward, outward) = legacy_point(p);
                        point.set(*frame, KeyValue::Point { at, inward, outward }, easing);
                        let r = f64_at(p, "r").map_or(0.0, |r| r as f32);
                        corner.set(*frame, KeyValue::Float(r), easing);
                    }
                    channels.push(point);
                    channels.push(corner);
                }
            } else {
                let mut c = Channel::new(LEGACY_PATH, keyframes::LEGACY_PATH);
                for (frame, v, easing) in &paths {
                    c.set(*frame, KeyValue::Other((*v).clone()), easing);
                }
                channels.push(c);
            }
        }
        let (subpaths, corners) = first;
        let shape = VectorShape {
            subpaths,
            fill: first_fill("fC"),
            stroke: first_fill("sC"),
            stroke_width: float("sW", 0.0).clamp(0.0, 1.0e5),
            join: join_of(i64_at(layer, "jS")),
            cap: cap_of(i64_at(layer, "cS")),
            align: StrokeAlign::from_code(i64_at(layer, "sA").unwrap_or(1)),
            ..VectorShape::default()
        };
        let art = PathArt {
            shape,
            corners,
            start_trim: float("sT", 0.0).clamp(0.0, 1.0),
            end_trim: float("eT", 1.0).clamp(0.0, 1.0),
            ..PathArt::default()
        };
        (art, channels)
    }

    /// The path as the file keeps it (`{"s": […]}`, with `"r"` where corners are rounded).
    pub fn path_json(&self) -> Value {
        let mut m = self.shape.path_other.clone();
        m.insert("s".into(), Value::Array(self.shape.subpaths.iter().map(subpath_json).collect()));
        if !self.corners.is_empty() {
            let mut r = Vec::with_capacity(self.corners.len() * 2);
            for (&(s, p), &radius) in &self.corners {
                let mut at = Map::new();
                at.insert("s".into(), Value::from(s));
                at.insert("p".into(), Value::from(p));
                r.push(Value::Object(at));
                r.push(num(radius));
            }
            m.insert("r".into(), Value::Array(r));
        }
        Value::Object(m)
    }

    /// The record's own keys of the current form with their values; none where the file leaves a
    /// default out.
    pub fn fields(&self) -> [(&'static str, Option<Value>); 9] {
        let s = &self.shape;
        let join = join_code(s.join);
        let cap = cap_code(s.cap);
        let align = s.align.code();
        [
            ("p", Some(self.path_json())),
            ("fC", s.fill.json()),
            ("sC", s.stroke.json()),
            ("sW", (s.stroke_width != 0.0).then(|| num(s.stroke_width))),
            ("sT", (self.start_trim != 0.0).then(|| num(self.start_trim))),
            ("eT", (self.end_trim != 1.0).then(|| num(self.end_trim))),
            ("jS", (join != 0).then(|| Value::from(join))),
            ("cS", (cap != 0).then(|| Value::from(cap))),
            ("sA", (align != 1).then(|| Value::from(align))),
        ]
    }

    pub fn is_empty(&self) -> bool {
        self.shape.subpaths.iter().all(|s| s.points.is_empty())
    }

    /// The path and style at `local` (frames from its drawing's first) as keys `keys` give them,
    /// before its corners are rounded and it is trimmed; with the corners' radii there.
    pub fn keyed_at(&self, keys: &Keyframes, local: i64) -> (VectorShape, BTreeMap<(usize, usize), f32>, f32, f32) {
        let mut shape = self.shape.clone();
        let mut corners = self.corners.clone();
        if let Some((a, next)) = keys.channel(LEGACY_PATH).and_then(|c| c.span_at(local))
            && let KeyValue::Other(v) = a
        {
            (shape.subpaths, corners) = match next {
                Some((KeyValue::Other(w), t)) if t > 0.0 => legacy_tween(v, w, t),
                _ => legacy_path(v),
            };
        }
        if let Some(fill) = keys.channel(FILL).and_then(|c| fill_at(c, local)) {
            shape.fill = fill;
        }
        if let Some(stroke) = keys.channel(STROKE).and_then(|c| fill_at(c, local)) {
            shape.stroke = stroke;
        }
        if let Some(w) = keys.float_at(STROKE_WIDTH, local) {
            shape.stroke_width = w.clamp(0.0, 1.0e5);
        }
        let start = keys.float_at(START_TRIM, local).unwrap_or(self.start_trim);
        let end = keys.float_at(END_TRIM, local).unwrap_or(self.end_trim);
        for c in keys.channels.iter().filter(|c| !c.keys.is_empty()) {
            if let Some((s, p)) = indexed(&c.id, "cp") {
                let Some(point) = shape.subpaths.get_mut(s).and_then(|s| s.points.get_mut(p)) else { continue };
                if let Some((at, inward, outward)) = point_at(c, local) {
                    let handle = |d: Vec2| (d != Vec2::ZERO).then_some(at + d);
                    *point = PathPoint { at, inward: handle(inward), outward: handle(outward) };
                }
            } else if let Some(at) = indexed(&c.id, "cr")
                && let Some(r) = c.float_at(local)
            {
                corners.insert(at, r);
            }
        }
        (shape, corners, start, end)
    }

    /// Its value of channel `id` at `local`: the keys' there, else its own; none for a channel not
    /// its own, or a point it hasn't.
    pub fn value_at(&self, keys: &Keyframes, id: &str, local: i64) -> Option<KeyValue> {
        self.values_at(keys, &[id], local).pop().flatten()
    }

    /// Its values of channels `ids` at `local`, in their order, each as [`PathArt::value_at`] has it.
    /// (The path is put together once for them all: it has a channel for each of its points.)
    pub fn values_at(&self, keys: &Keyframes, ids: &[&str], local: i64) -> Vec<Option<KeyValue>> {
        if !ids.iter().any(|id| draws(id)) {
            return vec![None; ids.len()];
        }
        let (shape, corners, start, end) = self.keyed_at(keys, local);
        let value = |id: &str| {
            Some(match id {
                FILL => KeyValue::Other(fill_value(&shape.fill)),
                STROKE => KeyValue::Other(fill_value(&shape.stroke)),
                STROKE_WIDTH => KeyValue::Float(shape.stroke_width),
                START_TRIM => KeyValue::Float(start),
                END_TRIM => KeyValue::Float(end),
                _ => {
                    if let Some((s, p)) = indexed(id, "cp") {
                        let point = shape.subpaths.get(s)?.points.get(p)?;
                        let rel = |h: Option<Vec2>| h.map_or(Vec2::ZERO, |h| h - point.at);
                        KeyValue::Point { at: point.at, inward: rel(point.inward), outward: rel(point.outward) }
                    } else {
                        let at = indexed(id, "cr")?;
                        shape.subpaths.get(at.0)?.points.get(at.1)?;
                        KeyValue::Float(corners.get(&at).copied().unwrap_or(0.0))
                    }
                }
            })
        };
        ids.iter().map(|id| value(id)).collect()
    }

    /// Every point's place, `(subpath, point)`, in order.
    pub fn points(&self) -> Vec<(usize, usize)> {
        let subpaths = self.shape.subpaths.iter().enumerate();
        subpaths.flat_map(|(s, sub)| (0..sub.points.len()).map(move |p| (s, p))).collect()
    }

    /// What it shows at `local` with keys `keys`: their values over its own, the corners rounded,
    /// each subpath trimmed.
    pub fn shape_at(&self, keys: &Keyframes, local: i64) -> VectorShape {
        let (mut shape, corners, start, end) = self.keyed_at(keys, local);
        let subpaths = std::mem::take(&mut shape.subpaths);
        shape.subpaths = subpaths
            .iter()
            .enumerate()
            .map(|(s, sub)| rounded(sub, |p| corners.get(&(s, p)).copied().unwrap_or(0.0)))
            .filter_map(|sub| trimmed(&sub, start, end))
            .collect();
        shape
    }

    /// Draws what it shows at `local` into a clear picture `width` × `height`, keeping it as what it
    /// drew last.
    pub fn draw(&mut self, keys: &Keyframes, local: i64, width: u32, height: u32) -> Raster {
        self.drawn = VectorArt { shapes: vec![self.shape_at(keys, local)].into() };
        self.drawn_at = local;
        self.drawn.render_reaching(width, height)
    }

    /// The pixels what it drew last can touch.
    pub fn bounds(&self) -> IRect {
        self.drawn.bounds()
    }
}

/// A fill as a key holds it (`{"c": colour}`, a clear colour for none, or the gradient).
pub fn fill_value(p: &Paint) -> Value {
    p.json().unwrap_or_else(|| {
        let mut m = Map::new();
        m.insert("c".into(), super::rgba_json(Rgba::new(0.0, 0.0, 0.0, 0.0)));
        Value::Object(m)
    })
}

/// The colour a fill value shows (clear for none), if it is one.
pub fn fill_value_colour(v: &Value) -> Option<Rgba> {
    fill_colour(v)
}

/// Whether the keys change what a path layer draws from one frame to another.
pub fn keyed(keys: &Keyframes) -> bool {
    keys.channels.iter().any(|c| !c.keys.is_empty() && draws(&c.id))
}

/// An older property's keys (`{"k": [{"f", "vl", "e"}…]}`), in frame order.
fn legacy_keys(v: Option<&Value>) -> Vec<(i64, &Value, Easing)> {
    let mut out: Vec<(i64, &Value, Easing)> = v
        .and_then(|v| get(v, "k"))
        .and_then(Value::as_array)
        .map(|keys| {
            keys.iter()
                .take(10_000)
                .filter_map(|k| {
                    let frame = get(k, "f").and_then(int)?;
                    let easing = get(k, "e").map(Easing::from_json).unwrap_or_default();
                    Some((frame, get(k, "vl")?, easing))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|k| k.0);
    out.dedup_by_key(|k| k.0);
    out
}

/// An older fill (`{"v": 1, "c": colour, "g": gradient or null}`) as the current form keeps it.
fn fill_of(v: &Value) -> Value {
    let mut m = Map::new();
    match get(v, "g").filter(|g| !g.is_null()) {
        Some(g) => {
            m.insert("g".into(), g.clone());
        }
        None => {
            m.insert("c".into(), get(v, "c").cloned().unwrap_or(Value::Null));
        }
    }
    Value::Object(m)
}

/// An older path point (`{"po", "in", "ou", "r"}`): its place and its handles relative to it.
fn legacy_point(p: &Value) -> (Vec2, Vec2, Vec2) {
    let at = pair(get(p, "po")).unwrap_or_default();
    let handle = |k: &str| pair(get(p, k)).unwrap_or_default();
    (at, handle("in"), handle("ou"))
}

/// An older path (`{"cp": [point…], "cl": closed}`): one subpath and its corners' radii.
fn legacy_path(v: &Value) -> (Vec<Subpath>, BTreeMap<(usize, usize), f32>) {
    let mut corners = BTreeMap::new();
    let points: Vec<PathPoint> = array_at(v, "cp")
        .iter()
        .take(MOST_POINTS)
        .enumerate()
        .map(|(j, p)| {
            let (at, i, o) = legacy_point(p);
            if let Some(r) = f64_at(p, "r").map(|r| r as f32).filter(|r| r.is_finite() && *r != 0.0) {
                corners.insert((0, j), r);
            }
            let handle = |d: Vec2| (d != Vec2::ZERO).then_some(at + d);
            PathPoint { at, inward: handle(i), outward: handle(o) }
        })
        .collect();
    if points.is_empty() {
        return (Vec::new(), corners);
    }
    (vec![Subpath { points, closed: bool_at(v, "cl").unwrap_or(false) }], corners)
}

/// Migrate Legacy Keyframes: an older file's channel of whole paths (`lcp`, kept where its paths
/// differ in their points) made the current keys of each point of the layer's path. Every key of
/// the old channel keys, at its frame and with its easing, each point of the path it has (its
/// place, handles and corner radius, 0 where it has none); a point it lacks gets no key there,
/// points past the layer's own are let go. The old channel goes. Whether there was one.
pub fn migrate_legacy(keys: &mut Keyframes, art: &PathArt) -> bool {
    let Some(at) = keys.channels.iter().position(|c| c.id == LEGACY_PATH && !c.keys.is_empty()) else {
        return false;
    };
    let old = keys.channels.remove(at);
    for k in &old.keys {
        let KeyValue::Other(path) = &k.value else { continue };
        let points = array_at(path, "cp");
        // an older path is one run: the layer's first
        let Some(run) = art.shape.subpaths.first() else { continue };
        for (j, p) in points.iter().take(run.points.len()).enumerate() {
            let (place, inward, outward) = legacy_point(p);
            let radius = f64_at(p, "r").map_or(0.0, |r| r as f32);
            let radius = if radius.is_finite() { radius } else { 0.0 };
            if let Some(c) = keys.channel_mut(&point_channel(0, j), keyframes::POINT) {
                c.set(k.frame, KeyValue::Point { at: place, inward, outward }, &k.easing);
            }
            if let Some(c) = keys.channel_mut(&corner_channel(0, j), keyframes::FLOAT) {
                c.set(k.frame, KeyValue::Float(radius), &k.easing);
            }
        }
    }
    true
}

/// An older path's point: its place, its handles (offsets from it) and its corner's radius.
type LegacyPoint = (Vec2, Vec2, Vec2, f32);

/// An older path's points as its keys hold them, and whether it is closed.
fn legacy_points(v: &Value) -> (Vec<LegacyPoint>, bool) {
    let points = array_at(v, "cp")
        .iter()
        .take(MOST_POINTS)
        .map(|p| {
            let (at, i, o) = legacy_point(p);
            let r = f64_at(p, "r").map_or(0.0, |r| r as f32);
            (at, i, o, if r.is_finite() { r } else { 0.0 })
        })
        .collect();
    (points, bool_at(v, "cl").unwrap_or(false))
}

/// Two older paths tweened `t` of the way from `a` to `b`: the one with fewer points takes copies of
/// its last up to the other's count, then each point's place, handles and radius move straight; the
/// first's open or closed kept. One subpath and its corners' radii.
fn legacy_tween(a: &Value, b: &Value, t: f32) -> (Vec<Subpath>, BTreeMap<(usize, usize), f32>) {
    let ((mut pa, closed), (mut pb, _)) = (legacy_points(a), legacy_points(b));
    let n = pa.len().max(pb.len());
    for list in [&mut pa, &mut pb] {
        if let Some(&last) = list.last() {
            list.resize(n, last);
        }
    }
    let mut corners = BTreeMap::new();
    let points: Vec<PathPoint> = pa
        .iter()
        .zip(&pb)
        .enumerate()
        .map(|(j, (&(a0, ai, ao, ar), &(b0, bi, bo, br)))| {
            let mix = |x: Vec2, y: Vec2| x + (y - x) * t;
            let at = mix(a0, b0);
            let (i, o) = (mix(ai, bi), mix(ao, bo));
            let r = ar + (br - ar) * t;
            if r != 0.0 {
                corners.insert((0, j), r);
            }
            let handle = |d: Vec2| (d != Vec2::ZERO).then_some(at + d);
            PathPoint { at, inward: handle(i), outward: handle(o) }
        })
        .collect();
    if points.is_empty() {
        return (Vec::new(), corners);
    }
    (vec![Subpath { points, closed }], corners)
}

/// A fill channel's value at `frame`: colours mixed between keys, a gradient tweened toward a
/// gradient after it (else held), a colour before a gradient held.
fn fill_at(c: &Channel, frame: i64) -> Option<Paint> {
    let (a, next) = c.span_at(frame)?;
    let KeyValue::Other(av) = a else { return None };
    let paint = |c: Rgba| Paint::Colour(c);
    let Some(ac) = fill_colour(av) else {
        let held = Paint::read(Some(av));
        if let (Some(ga), Some((KeyValue::Other(bv), e))) = (held.gradient(), next)
            && let Some(gb) = Paint::read(Some(bv)).gradient()
        {
            return Some(Paint::of_gradient(&ga.tween(&gb, e)));
        }
        return Some(held);
    };
    let mixed = match next {
        Some((KeyValue::Other(bv), e)) => fill_colour(bv).map_or(ac, |bc| mix_oklab(ac, bc, e)),
        _ => ac,
    };
    let p = paint(mixed);
    Some(if p.is_none() { Paint::None } else { p })
}

/// A point channel's place and handles (relative) at `frame`: each straight between keys.
fn point_at(c: &Channel, frame: i64) -> Option<(Vec2, Vec2, Vec2)> {
    let (a, next) = c.span_at(frame)?;
    let KeyValue::Point { at, inward, outward } = *a else { return None };
    match next {
        Some((&KeyValue::Point { at: b, inward: bi, outward: bo }, e)) => {
            Some((at.lerp(b, e), inward.lerp(bi, e), outward.lerp(bo, e)))
        }
        _ => Some((at, inward, outward)),
    }
}

/// Subpath `s` with the corner at each point given a radius by `radius` (counted along its points)
/// rounded off: where both pieces meeting there are straight, each is cut back as far as a circle
/// of that radius touching both needs (at most half of either piece, the circle shrunk to fit) and
/// the two cut ends joined by that circle's arc. An open subpath's ends stay as they are.
pub fn rounded(s: &Subpath, radius: impl Fn(usize) -> f32) -> Subpath {
    let n = s.points.len();
    if n < 3 {
        return s.clone();
    }
    let mut points = Vec::with_capacity(n * 2);
    for (i, p) in s.points.iter().enumerate() {
        let r = radius(i);
        let end = !s.closed && (i == 0 || i + 1 == n);
        let (Some(prev), Some(next)) = (s.points.get((i + n - 1) % n), s.points.get((i + 1) % n)) else {
            points.push(*p);
            continue;
        };
        let straight = p.inward.is_none() && p.outward.is_none() && prev.outward.is_none() && next.inward.is_none();
        if r.is_nan() || r <= 0.0 || end || !straight {
            points.push(*p);
            continue;
        }
        let (a, b) = (prev.at - p.at, next.at - p.at);
        let (la, lb) = (a.length(), b.length());
        if la < 1e-4 || lb < 1e-4 {
            points.push(*p);
            continue;
        }
        let (ua, ub) = (a * (1.0 / la), b * (1.0 / lb));
        // the angle between the two pieces at the corner
        let theta = ua.dot(ub).clamp(-1.0, 1.0).acos();
        if theta < 1e-3 || theta > PI - 1e-3 {
            points.push(*p);
            continue;
        }
        let half_tan = (theta / 2.0).tan();
        let mut cut = r / half_tan;
        let mut fit = r;
        let most = la.min(lb) / 2.0;
        if cut > most {
            cut = most;
            fit = cut * half_tan;
        }
        // a circular arc turning through (pi - theta) as one cubic
        let handle = 4.0 / 3.0 * ((PI - theta) / 4.0).tan() * fit;
        let (from, to) = (p.at + ua * cut, p.at + ub * cut);
        points.push(PathPoint { at: from, inward: None, outward: Some(from - ua * handle) });
        points.push(PathPoint { at: to, inward: Some(to - ub * handle), outward: None });
    }
    Subpath { points, closed: s.closed }
}

/// One piece of a subpath as a cubic (a straight piece with its handles on its ends), and whether
/// it is straight.
type Piece = ([Vec2; 4], bool);

fn pieces(s: &Subpath) -> Vec<Piece> {
    let n = s.points.len();
    let count = if s.closed { n } else { n.saturating_sub(1) };
    (0..count)
        .filter_map(|i| {
            let (a, b) = (s.points.get(i)?, s.points.get((i + 1) % n)?);
            let straight = a.outward.is_none() && b.inward.is_none();
            Some(([a.at, a.outward.unwrap_or(a.at), b.inward.unwrap_or(b.at), b.at], straight))
        })
        .collect()
}

/// A piece's length: a straight one's exactly, a curve's estimated from its chord and its handles'
/// polygon (two thirds and one third).
fn piece_length(&([p0, p1, p2, p3], straight): &Piece) -> f32 {
    let chord = p0.distance(p3);
    if straight {
        return chord;
    }
    let polygon = p0.distance(p1) + p1.distance(p2) + p2.distance(p3);
    (2.0 * chord + polygon) / 3.0
}

/// The cubic split at `t` into the part before and the part after.
fn split([p0, p1, p2, p3]: [Vec2; 4], t: f32) -> ([Vec2; 4], [Vec2; 4]) {
    let (a, b, c) = (p0.lerp(p1, t), p1.lerp(p2, t), p2.lerp(p3, t));
    let (d, e) = (a.lerp(b, t), b.lerp(c, t));
    let f = d.lerp(e, t);
    ([p0, a, d, f], [f, e, c, p3])
}

/// The part of the cubic from `t0` to `t1`.
fn part(c: [Vec2; 4], t0: f32, t1: f32) -> [Vec2; 4] {
    let (before, _) = split(c, t1);
    if t1 <= 1e-6 {
        return [before[0]; 4];
    }
    split(before, (t0 / t1).clamp(0.0, 1.0)).1
}

/// Subpath `s` trimmed to run from `start` to `end` of its length (0..1; each piece cut at the
/// matching share of its curve); none when nothing is left. As it is where nothing is trimmed.
pub fn trimmed(s: &Subpath, start: f32, end: f32) -> Option<Subpath> {
    if start <= 0.0 && end >= 1.0 {
        return Some(s.clone());
    }
    let (start, end) = (start.clamp(0.0, 1.0), end.clamp(0.0, 1.0));
    if start >= end {
        return None;
    }
    let list = pieces(s);
    let lengths: Vec<f32> = list.iter().map(piece_length).collect();
    let total: f32 = lengths.iter().sum();
    if list.is_empty() || total <= 0.0 {
        return Some(s.clone());
    }
    // the piece holding length `at`, and how far along it
    let find = |at: f32| -> (usize, f32) {
        let mut run = 0.0;
        for (i, l) in lengths.iter().enumerate() {
            if at <= run + l || i + 1 == lengths.len() {
                return (i, if *l > 0.0 { ((at - run) / l).clamp(0.0, 1.0) } else { 0.0 });
            }
            run += l;
        }
        (0, 0.0)
    };
    let (i0, t0) = find(start * total);
    let (i1, t1) = find(end * total);
    let mut out: Vec<PathPoint> = Vec::new();
    for i in i0..=i1 {
        let Some(&(c, straight)) = list.get(i) else { continue };
        let (from, to) = (if i == i0 { t0 } else { 0.0 }, if i == i1 { t1 } else { 1.0 });
        let [p0, p1, p2, p3] = part(c, from, to);
        if out.is_empty() {
            out.push(PathPoint { at: p0, inward: None, outward: None });
        }
        if let Some(last) = out.last_mut()
            && !straight
        {
            last.outward = Some(p1);
        }
        out.push(PathPoint { at: p3, inward: (!straight).then_some(p2), outward: None });
    }
    Some(Subpath { points: out, closed: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn square_path() -> Subpath {
        Subpath::polygon(&[Vec2::new(10.0, 10.0), Vec2::new(50.0, 10.0), Vec2::new(50.0, 50.0), Vec2::new(10.0, 50.0)])
    }

    #[test]
    fn a_record_reads_and_writes_its_keys_with_defaults_left_out() {
        let layer = json!({
            "v": 2, "tf": {"p": [160, 200], "pv": [160, 200]},
            "p": {"s": [{"p": [{"p": [100, 200], "o": [30, -40]}, {"p": [220, 200], "i": [-30, -40]}], "c": false}],
                  "r": [{"s": 0, "p": 1}, 16]},
            "sC": {"c": {"r": 0, "g": 0, "b": 0, "a": 1}}, "sW": 12, "jS": 1, "cS": 1, "eT": 0.5
        });
        let art = PathArt::read(&layer);
        assert_eq!(art.shape.subpaths.len(), 1);
        assert!(!art.shape.subpaths[0].closed);
        assert_eq!(art.shape.subpaths[0].points[0].outward, Some(Vec2::new(130.0, 160.0)));
        assert!(art.shape.fill.is_none());
        assert_eq!((art.shape.stroke_width, art.shape.join, art.shape.cap), (12.0, LineJoin::Round, LineCap::Round));
        assert_eq!(art.shape.align, StrokeAlign::Center);
        assert_eq!((art.start_trim, art.end_trim), (0.0, 0.5));
        assert_eq!(art.corners.get(&(0, 1)), Some(&16.0));
        let fields: Map<String, Value> =
            art.fields().into_iter().filter_map(|(k, v)| v.map(|v| (k.to_owned(), v))).collect();
        for k in ["p", "sC", "sW", "jS", "cS", "eT"] {
            assert_eq!(fields.get(k), layer.get(k), "{k}");
        }
        assert!(["fC", "sT", "sA"].iter().all(|k| !fields.contains_key(*k)));
        // an empty path is still written
        assert_eq!(PathArt::default().fields()[0].1, Some(json!({"s": []})));
    }

    #[test]
    fn an_older_record_takes_its_first_keys_and_makes_channels_of_the_rest() {
        let key = |f: i64, vl: Value| json!({"v": 1, "f": f, "vl": vl, "e": {"tp": 0}});
        let pt = |x: f64, r: f64| json!({"v": 1, "po": [x, 0], "in": null, "ou": [2, 0], "pT": 0, "r": r});
        let path = |x: f64| json!({"v": 1, "cp": [pt(0.0, 0.0), pt(x, 4.0)], "cl": false});
        let fill = |r: f64| json!({"v": 1, "c": {"r": r, "g": 0, "b": 0, "a": 1}, "g": null});
        let layer = json!({
            "v": 1, "op": {"v": 1, "k": [key(0, json!(1))]}, "bM": 0, "tf": {},
            "p": {"v": 1, "k": [key(0, path(10.0)), key(6, path(20.0))]},
            "sC": {"v": 1, "k": [key(0, fill(1.0)), key(6, fill(0.0))]},
            "sW": {"v": 1, "k": [key(0, json!(3))]},
            "fC": {"v": 1, "k": [key(0, json!({"v": 1, "c": {"r": 0, "g": 0, "b": 0, "a": 0}, "g": null}))]},
            "sT": {"v": 1, "k": [key(0, json!(0))]}, "eT": {"v": 1, "k": [key(0, json!(1)), key(4, json!(0.5))]},
            "jS": 0, "cS": 1, "sA": 1
        });
        let (art, channels) = PathArt::read_legacy(&layer);
        let ids: Vec<&str> = channels.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["et", "sc", "cp,0,0", "cr,0,0", "cp,0,1", "cr,0,1"]);
        assert_eq!(art.shape.subpaths[0].points[1].at, Vec2::new(10.0, 0.0));
        assert_eq!(art.shape.subpaths[0].points[1].outward, Some(Vec2::new(12.0, 0.0)));
        assert_eq!(art.corners.get(&(0, 1)), Some(&4.0));
        assert_eq!((art.shape.stroke_width, art.shape.cap), (3.0, LineCap::Round));
        assert!(art.shape.fill.is_none());
        assert_eq!(art.shape.stroke.colour(), Some(Rgba::new(1.0, 0.0, 0.0, 1.0)));
        let keys = Keyframes { channels };
        // the point moves straight between its keys
        let (shape, _, _, end) = art.keyed_at(&keys, 3);
        assert_eq!(shape.subpaths[0].points[1].at, Vec2::new(15.0, 0.0));
        assert!((end - 0.625).abs() < 1e-5);
        // paths of other point counts keep one channel of the whole paths
        let mut uneven = layer.clone();
        uneven["p"]["k"][1]["vl"]["cp"].as_array_mut().unwrap().push(pt(30.0, 0.0));
        let (_, channels) = PathArt::read_legacy(&uneven);
        assert!(channels.iter().any(|c| c.id == LEGACY_PATH && c.keys.len() == 2));
        assert!(!channels.iter().any(|c| c.id.starts_with("cp,")));
    }

    #[test]
    fn migrating_an_older_channel_of_whole_paths_keys_each_point_the_paths_have() {
        let key = |f: i64, vl: Value, tp: i64| json!({"v": 1, "f": f, "vl": vl, "e": {"tp": tp}});
        let pt = |x: f64, r: Option<f64>| match r {
            Some(r) => json!({"v": 1, "po": [x, 0], "in": [-1, 0], "ou": [2, 0], "pT": 0, "r": r}),
            None => json!({"v": 1, "po": [x, 0], "in": null, "ou": null, "pT": 0}),
        };
        let path = |pts: Vec<Value>| json!({"v": 1, "cp": pts, "cl": false});
        // the first key's path has two points; the second three (one more, let go); the third one
        let layer = json!({
            "v": 1, "op": {"v": 1, "k": [key(0, json!(1), 0)]}, "bM": 0, "tf": {},
            "p": {"v": 1, "k": [
                key(0, path(vec![pt(0.0, None), pt(10.0, Some(4.0))]), 0),
                key(6, path(vec![pt(2.0, None), pt(20.0, Some(2.0)), pt(30.0, None)]), 1),
                key(9, path(vec![pt(5.0, None)]), 0),
            ]},
            "sC": {"v": 1, "k": [key(0, json!({"v": 1, "c": {"r": 1, "g": 0, "b": 0, "a": 1}, "g": null}), 0)]},
            "sW": {"v": 1, "k": [key(0, json!(3), 0)]},
            "fC": {"v": 1, "k": [key(0, json!({"v": 1, "c": {"r": 0, "g": 0, "b": 0, "a": 0}, "g": null}), 0)]},
            "sT": {"v": 1, "k": [key(0, json!(0), 0)]}, "eT": {"v": 1, "k": [key(0, json!(1), 0)]},
            "jS": 0, "cS": 0, "sA": 1
        });
        let (art, channels) = PathArt::read_legacy(&layer);
        let mut keys = Keyframes { channels };
        assert!(keys.channel(LEGACY_PATH).is_some());
        // before: the whole paths tween (frame 3 halfway, the first padded with its last point)
        let before = art.keyed_at(&keys, 3).0;
        assert_eq!(before.subpaths[0].points.len(), 3);
        assert_eq!(before.subpaths[0].points[1].at, Vec2::new(15.0, 0.0));
        assert!(migrate_legacy(&mut keys, &art));
        assert!(keys.channel(LEGACY_PATH).is_none(), "the old channel goes");
        let ids: Vec<&str> = keys.channels.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["cp,0,0", "cr,0,0", "cp,0,1", "cr,0,1"]);
        let frames = |id: &str| keys.channel(id).unwrap().keys.iter().map(|k| k.frame).collect::<Vec<_>>();
        // point 0 is in every path; point 1 not in the last
        assert_eq!((frames("cp,0,0"), frames("cp,0,1"), frames("cr,0,1")), (vec![0, 6, 9], vec![0, 6], vec![0, 6]));
        let c = keys.channel("cp,0,1").unwrap();
        assert_eq!(
            c.keys[1].value,
            KeyValue::Point { at: Vec2::new(20.0, 0.0), inward: Vec2::new(-1.0, 0.0), outward: Vec2::new(2.0, 0.0) }
        );
        assert_eq!(c.keys[1].easing, keys.channel("cp,0,0").unwrap().keys[1].easing, "each key's easing");
        assert_eq!(keys.channel("cr,0,0").unwrap().keys[0].value, KeyValue::Float(0.0));
        // now the points move between their keys, their radii with them
        let (shape, corners, _, _) = art.keyed_at(&keys, 3);
        assert_eq!(shape.subpaths[0].points.len(), 2, "the layer's own points");
        assert_eq!(shape.subpaths[0].points[0].at, Vec2::new(1.0, 0.0));
        assert_eq!(corners.get(&(0, 1)), Some(&3.0));
        // nothing more to migrate
        assert!(!migrate_legacy(&mut keys, &art));
    }

    #[test]
    fn an_older_channel_of_whole_paths_tweens_padding_the_shorter_with_its_last_point() {
        let key = |f: i64, vl: Value| json!({"v": 1, "f": f, "vl": vl, "e": {"tp": 0}});
        let pt = |x: f64, r: f64| json!({"v": 1, "po": [x, 0], "in": null, "ou": [2, 0], "pT": 0, "r": r});
        let layer = json!({
            "v": 1, "op": {"v": 1, "k": [key(0, json!(1))]}, "bM": 0, "tf": {},
            "p": {"v": 1, "k": [
                key(0, json!({"v": 1, "cp": [pt(0.0, 0.0), pt(10.0, 4.0)], "cl": true})),
                key(10, json!({"v": 1, "cp": [pt(20.0, 0.0), pt(30.0, 0.0), pt(50.0, 2.0)], "cl": false})),
            ]},
            "sC": {"v": 1, "k": [key(0, json!({"v": 1, "c": {"r": 1, "g": 0, "b": 0, "a": 1}, "g": null}))]},
            "sW": {"v": 1, "k": [key(0, json!(3))]},
            "fC": {"v": 1, "k": [key(0, json!({"v": 1, "c": {"r": 0, "g": 0, "b": 0, "a": 0}, "g": null}))]},
            "sT": {"v": 1, "k": [key(0, json!(0))]}, "eT": {"v": 1, "k": [key(0, json!(1))]},
            "jS": 0, "cS": 0, "sA": 1
        });
        let (art, channels) = PathArt::read_legacy(&layer);
        let keys = Keyframes { channels };
        assert!(keys.channel(LEGACY_PATH).is_some());
        // halfway: three points, the first path's last standing in for its missing third
        let (shape, corners, _, _) = art.keyed_at(&keys, 5);
        let run = &shape.subpaths[0];
        let xs: Vec<f32> = run.points.iter().map(|p| p.at.x).collect();
        assert_eq!(xs, vec![10.0, 20.0, 30.0]);
        assert!(run.closed, "the first path's");
        assert_eq!(run.points[0].outward, Some(Vec2::new(12.0, 0.0)));
        assert_eq!((corners.get(&(0, 1)), corners.get(&(0, 2))), (Some(&2.0), Some(&3.0)));
        // on the keys, each path as it is
        assert_eq!(art.keyed_at(&keys, 0).0.subpaths[0].points.len(), 2);
        assert_eq!(art.keyed_at(&keys, 10).0.subpaths[0].points.len(), 3);
    }

    #[test]
    fn keys_change_colours_width_and_points() {
        let art = PathArt {
            shape: VectorShape { subpaths: vec![square_path()], ..VectorShape::default() },
            ..PathArt::default()
        };
        let mut keys = Keyframes::default();
        let e = Easing::default();
        let c = keys.channel_mut(FILL, keyframes::FILL).unwrap();
        c.set(0, KeyValue::Other(json!({"c": {"r": 1, "g": 0, "b": 0, "a": 1}})), &e);
        c.set(10, KeyValue::Other(json!({"c": {"r": 0, "g": 0, "b": 0, "a": 0}})), &e);
        let w = keys.channel_mut(STROKE_WIDTH, keyframes::FLOAT).unwrap();
        w.set(0, KeyValue::Float(2.0), &e);
        w.set(10, KeyValue::Float(12.0), &e);
        let p = keys.channel_mut(&point_channel(0, 2), keyframes::POINT).unwrap();
        p.set(0, KeyValue::Point { at: Vec2::new(50.0, 50.0), inward: Vec2::ZERO, outward: Vec2::ZERO }, &e);
        p.set(10, KeyValue::Point { at: Vec2::new(70.0, 70.0), inward: Vec2::new(-4.0, 0.0), outward: Vec2::ZERO }, &e);
        assert!(keyed(&keys));
        let s = art.shape_at(&keys, 5);
        assert!((s.stroke_width - 7.0).abs() < 1e-4);
        assert!((s.fill.colour().unwrap().a - 0.5).abs() < 1e-4);
        assert_eq!(s.subpaths[0].points[2].at, Vec2::new(60.0, 60.0));
        assert_eq!(s.subpaths[0].points[2].inward, Some(Vec2::new(58.0, 60.0)));
        // past the last key, the last values hold; a clear fill draws nothing
        assert!(art.shape_at(&keys, 20).fill.is_none());
        assert!(!keyed(&Keyframes::default()));
    }

    #[test]
    fn gradient_keys_tween_toward_a_gradient_and_hold_before_or_after_a_colour() {
        use crate::vector::gradient::Gradient;
        let art = PathArt {
            shape: VectorShape { subpaths: vec![square_path()], ..VectorShape::default() },
            ..PathArt::default()
        };
        let grad = |x: f32| {
            json!({"g": {"v": 1, "t": 0, "s": [x, 0.0], "e": [100.0, 0.0], "g": {"v": 1, "c": [
                {"v": 1, "c": {"r": 1, "g": 1, "b": 1, "a": 1}, "l": 0},
                {"v": 1, "c": {"r": 0, "g": 0, "b": 0, "a": 1}, "l": 1}]}}})
        };
        let mut keys = Keyframes::default();
        let e = Easing::default();
        let c = keys.channel_mut(FILL, keyframes::FILL).unwrap();
        c.set(0, KeyValue::Other(grad(0.0)), &e);
        c.set(10, KeyValue::Other(grad(40.0)), &e);
        c.set(20, KeyValue::Other(json!({"c": {"r": 1, "g": 0, "b": 0, "a": 1}})), &e);
        c.set(30, KeyValue::Other(grad(0.0)), &e);
        let g: Gradient = art.shape_at(&keys, 5).fill.gradient().unwrap();
        assert!((g.start.x - 20.0).abs() < 1e-4, "{:?}", g.start);
        // a gradient before a colour holds; a colour before a gradient holds
        assert_eq!(art.shape_at(&keys, 15).fill.gradient().unwrap().start.x, 40.0);
        assert_eq!(art.shape_at(&keys, 25).fill, Paint::Colour(Rgba::new(1.0, 0.0, 0.0, 1.0)));
        assert!(art.shape_at(&keys, 31).fill.gradient().is_some());
    }

    #[test]
    fn corners_round_by_their_radius_and_fit_short_pieces() {
        let s = rounded(&square_path(), |p| if p == 0 { 8.0 } else { 0.0 });
        assert_eq!(s.points.len(), 5);
        // the right-angled corner at (10, 10) cut back 8 along each side
        assert_eq!(s.points[0].at, Vec2::new(10.0, 18.0));
        assert_eq!(s.points[1].at, Vec2::new(18.0, 10.0));
        // the arc's middle lies on the circle of radius 8 round (18, 18)
        let [p0, p1, p2, p3] =
            [s.points[0].at, s.points[0].outward.unwrap(), s.points[1].inward.unwrap(), s.points[1].at];
        let mid = crate::vector::path::cubic(p0, p1, p2, p3, 0.5);
        assert!((mid.distance(Vec2::new(18.0, 18.0)) - 8.0).abs() < 0.02, "{mid:?}");
        // a radius too big for the sides is cut to half a side
        let big = rounded(&square_path(), |_| 100.0);
        assert_eq!(big.points.len(), 8);
        assert_eq!(big.points[0].at, Vec2::new(10.0, 30.0));
        assert_eq!(big.points[1].at, Vec2::new(30.0, 10.0));
        // an open run's ends stay sharp
        let open = Subpath { closed: false, ..square_path() };
        assert_eq!(rounded(&open, |_| 5.0).points.len(), 6);
    }

    #[test]
    fn trims_cut_each_run_by_its_length() {
        let line = Subpath {
            points: vec![PathPoint::corner(0.0, 0.0), PathPoint::corner(100.0, 0.0), PathPoint::corner(100.0, 100.0)],
            closed: false,
        };
        let t = trimmed(&line, 0.25, 0.75).unwrap();
        let at: Vec<Vec2> = t.points.iter().map(|p| p.at).collect();
        assert_eq!(at, vec![Vec2::new(50.0, 0.0), Vec2::new(100.0, 0.0), Vec2::new(100.0, 50.0)]);
        assert!(trimmed(&line, 0.6, 0.6).is_none());
        assert!(trimmed(&line, 0.8, 0.2).is_none());
        assert_eq!(trimmed(&line, 0.0, 1.0), Some(line.clone()));
        // a closed run counts its closing piece and opens
        let sq = square_path();
        let half = trimmed(&sq, 0.0, 0.5).unwrap();
        assert!(!half.closed);
        assert_eq!(half.points.last().unwrap().at, Vec2::new(50.0, 50.0));
        let last = trimmed(&sq, 0.875, 1.0).unwrap();
        assert_eq!(
            last.points.iter().map(|p| p.at).collect::<Vec<_>>(),
            vec![Vec2::new(10.0, 30.0), Vec2::new(10.0, 10.0)]
        );
        // a curve is cut at the share of its parameter, its handles shortened with it
        let curve = Subpath {
            points: vec![
                PathPoint { at: Vec2::new(0.0, 0.0), inward: None, outward: Some(Vec2::new(0.0, 40.0)) },
                PathPoint { at: Vec2::new(100.0, 0.0), inward: Some(Vec2::new(100.0, 40.0)), outward: None },
            ],
            closed: false,
        };
        let c = trimmed(&curve, 0.0, 0.5).unwrap();
        assert_eq!(c.points[1].at, Vec2::new(50.0, 30.0));
        assert_eq!(c.points[0].outward, Some(Vec2::new(0.0, 20.0)));
    }

    /// `sub` scaled by `k` and moved by `d`.
    fn placed(sub: &Subpath, k: f32, d: Vec2) -> Subpath {
        let m = |p: Vec2| Vec2::new(p.x * k + d.x, p.y * k + d.y);
        let points =
            sub.points.iter().map(|p| PathPoint { at: m(p.at), inward: p.inward.map(m), outward: p.outward.map(m) });
        Subpath { points: points.collect(), closed: sub.closed }
    }

    /// A path layer of `sub` filled black (with `stroke` units of red stroke) on a canvas `w` × `h`,
    /// its picture drawn as the app draws it.
    fn shape_layer(sub: Subpath, stroke: f32, (w, h): (u32, u32)) -> crate::project::DrawingLayer {
        let mut p = crate::project::Project::new("t", w, h, 24);
        let mut l = p.new_drawing_layer("Shape 1");
        l.pixels = Raster::new(w, h);
        l.path = Some(PathArt {
            shape: VectorShape {
                subpaths: vec![sub],
                fill: Paint::Colour(Rgba::BLACK),
                stroke: if stroke > 0.0 { Paint::Colour(Rgba::new(1.0, 0.0, 0.0, 1.0)) } else { Paint::None },
                stroke_width: stroke,
                ..VectorShape::default()
            },
            ..PathArt::default()
        });
        l.redraw();
        l
    }

    /// A triangle (its point past its box's top, as Add Shape makes it), a star and a thin spike, at
    /// several sizes and places (past the canvas's top and left, inside it, past its bottom and
    /// right, stroked and not), are drawn whole as their layer's picture: every pixel past the
    /// canvas as the same shape drawn well inside a larger canvas has it (within one step of
    /// coverage), and the Layers panel's thumbnail the same as that one's.
    #[test]
    fn a_shape_reaching_past_its_canvas_is_drawn_whole_matching_its_thumbnail() {
        use crate::vector::presets::Preset;
        let canvas = (400u32, 300u32);
        // the room the larger canvas leaves round the smaller (a power of two: coordinates moved
        // by it keep their fractions)
        let room = 512.0;
        let big = (canvas.0 + 2 * room as u32, canvas.1 + 2 * room as u32);
        let spike = Subpath::polygon(&[Vec2::new(50.0, -160.0), Vec2::new(53.0, 60.0), Vec2::new(47.0, 60.0)]);
        let shapes = [("triangle", Preset::Triangle.path().0), ("star", Preset::Star.path().0), ("spike", spike)];
        let mut cut_before = 0;
        for (name, sub) in &shapes {
            for k in [0.5, 1.7, 3.1] {
                for d in
                    [Vec2::new(-40.0, -30.0), Vec2::new(12.5, -3.0), Vec2::new(120.0, 80.0), Vec2::new(330.0, 250.0)]
                {
                    for stroke in [0.0, 9.0] {
                        let what = format!("{name} ×{k} at {d:?}, stroke {stroke}");
                        let l = shape_layer(placed(sub, k, d), stroke, canvas);
                        let reference = shape_layer(placed(sub, k, d + Vec2::new(room, room)), stroke, big);
                        let art = l.path.as_ref().unwrap().drawn.bounds();
                        // what the shape covers, past the canvas too: as drawn inside the larger one
                        let mut worst = 0;
                        for y in art.y0..art.y1 {
                            for x in art.x0..art.x1 {
                                let got = l.pixels.pixel_at(x, y);
                                let want = reference.pixels.pixel_at(x + room as i32, y + room as i32);
                                let diff = got.iter().zip(want).map(|(a, b)| a.abs_diff(b)).max().unwrap_or(0);
                                worst = worst.max(diff);
                                if want[3] > 0 && got[3] == 0 {
                                    cut_before += 1;
                                }
                            }
                        }
                        assert!(worst <= 1, "{what}: off by {worst}");
                        let painted = l.pixels.content_bounds();
                        let whole = reference.pixels.content_bounds();
                        let moved = IRect::new(
                            whole.x0 - room as i32,
                            whole.y0 - room as i32,
                            whole.x1 - room as i32,
                            whole.y1 - room as i32,
                        );
                        assert_eq!(painted, moved, "{what}: the picture's painted part");
                        // the thumbnail shows it whole, as the reference's
                        let a = crate::thumbnail::render_layer(&l, 48, 48);
                        let b = crate::thumbnail::render_layer(&reference, 48, 48);
                        let off = a.iter().zip(&b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
                        assert!(off <= 2, "{what}: the thumbnail off by {off}");
                    }
                }
            }
        }
        assert_eq!(cut_before, 0);
    }

    #[test]
    fn drawing_fills_then_strokes_the_trimmed_rounded_shape() {
        let mut art = PathArt {
            shape: VectorShape {
                subpaths: vec![square_path()],
                fill: Paint::Colour(Rgba::new(0.0, 0.0, 1.0, 1.0)),
                stroke: Paint::Colour(Rgba::new(1.0, 0.0, 0.0, 1.0)),
                stroke_width: 4.0,
                ..VectorShape::default()
            },
            ..PathArt::default()
        };
        let r = art.draw(&Keyframes::default(), 0, 64, 64);
        assert_eq!(r.pixel(30, 30), [0, 0, 255, 255]);
        assert_eq!(r.pixel(30, 10), [255, 0, 0, 255]);
        assert_eq!(r.pixel(10, 10), [255, 0, 0, 255]);
        // rounded at every corner, the corner itself is left clear
        art.corners = (0..4).map(|p| ((0, p), 12.0)).collect();
        let r = art.draw(&Keyframes::default(), 0, 64, 64);
        assert_eq!(r.pixel(9, 9), [0, 0, 0, 0]);
        assert_eq!(r.pixel(30, 30), [0, 0, 255, 255]);
        // trimmed to its top side, only the stroke's top shows and the fill closes on that line
        art.corners.clear();
        art.end_trim = 0.25;
        let r = art.draw(&Keyframes::default(), 0, 64, 64);
        assert_eq!(r.pixel(30, 10), [255, 0, 0, 255]);
        assert_eq!(r.pixel(50, 30), [0, 0, 0, 0]);
        assert_eq!(art.bounds(), art.drawn.bounds());
        assert!(!art.bounds().is_empty());
    }

    #[test]
    fn values_read_where_keys_are_and_else_its_own() {
        let mut art = PathArt {
            shape: VectorShape { subpaths: vec![square_path()], stroke_width: 3.0, ..VectorShape::default() },
            ..PathArt::default()
        };
        art.corners.insert((0, 1), 5.0);
        let mut keys = Keyframes::default();
        let e = Easing::default();
        let w = keys.channel_mut(STROKE_WIDTH, keyframes::FLOAT).unwrap();
        w.set(0, KeyValue::Float(2.0), &e);
        w.set(10, KeyValue::Float(12.0), &e);
        assert_eq!(art.value_at(&keys, STROKE_WIDTH, 5), Some(KeyValue::Float(7.0)));
        assert_eq!(art.value_at(&Keyframes::default(), STROKE_WIDTH, 5), Some(KeyValue::Float(3.0)));
        assert_eq!(art.value_at(&keys, &corner_channel(0, 1), 0), Some(KeyValue::Float(5.0)));
        assert_eq!(art.value_at(&keys, &corner_channel(0, 2), 0), Some(KeyValue::Float(0.0)));
        assert_eq!(art.value_at(&keys, &corner_channel(0, 9), 0), None);
        let at = Vec2::new(50.0, 10.0);
        assert_eq!(
            art.value_at(&keys, &point_channel(0, 1), 0),
            Some(KeyValue::Point { at, inward: Vec2::ZERO, outward: Vec2::ZERO })
        );
        // no fill: a clear colour, as a key holds it
        let Some(KeyValue::Other(fill)) = art.value_at(&keys, FILL, 0) else { panic!() };
        assert_eq!(fill_value_colour(&fill), Some(Rgba::new(0.0, 0.0, 0.0, 0.0)));
        assert_eq!(art.value_at(&keys, "op", 0), None);
        assert_eq!(art.points(), [(0, 0), (0, 1), (0, 2), (0, 3)]);
        // several asked for at once: each as it is alone, in their order
        let (corner, point, none) = (corner_channel(0, 1), point_channel(0, 2), point_channel(3, 0));
        let ids = [corner.as_str(), "op", STROKE_WIDTH, &point, &none, FILL];
        let alone: Vec<Option<KeyValue>> = ids.iter().map(|id| art.value_at(&keys, id, 5)).collect();
        assert_eq!(art.values_at(&keys, &ids, 5), alone);
        assert_eq!(alone.iter().map(Option::is_some).collect::<Vec<_>>(), [true, false, true, true, false, true]);
        assert_eq!(art.values_at(&keys, &["op", "pos"], 5), [None, None]);
    }

    #[test]
    fn channel_ids_name_their_points() {
        assert_eq!(indexed("cp,2,13", "cp"), Some((2, 13)));
        assert_eq!(indexed("cr,0,1", "cp"), None);
        assert_eq!(indexed("cp,x,1", "cp"), None);
        assert!(draws("cr,0,4") && draws(FILL) && !draws("op") && !draws("pos"));
    }
}
