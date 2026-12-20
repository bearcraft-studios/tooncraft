//! Vector layers: shapes kept as outlines (each a fill and a stroke along a path of cubic curves),
//! drawn, cut, filled and edited as shapes, and drawn into a picture for showing.

pub mod boolean;
pub mod cut;
pub mod fit;
pub mod gradient;
pub mod live;
pub mod outline;
pub mod overlaps;
pub mod path;
pub mod path_edit;
pub mod path_layer;
pub mod presets;
pub mod render;
pub mod scan;
pub mod smudge;
pub mod tools;
pub mod trim;

use serde_json::{Map, Value};

use crate::brush::{LineCap, LineJoin};
use crate::colour::Rgba;
use crate::geom::{Affine, IRect, Vec2};
use crate::projfile::json::{array_at, bool_at, f64_at, get, i64_at, num, number};
use crate::raster::Raster;

use self::outline::Knot;
use self::path::{FLATNESS, PathPoint, Subpath, flatten_all};
use self::render::{Lay, lay};
use self::scan::{Coverage, FillRule, coverage};

/// How a shape's fill or stroke is coloured.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Paint {
    /// Nothing (the file's clear colour).
    #[default]
    None,
    Colour(Rgba),
    /// A gradient fill, kept as read (`{"g": …}`, see [`gradient::Gradient`]).
    Gradient(Value),
}

impl Paint {
    pub fn is_none(&self) -> bool {
        match self {
            Paint::None => true,
            // the file counts a colour as clear when every part is under one step of 255
            Paint::Colour(c) => [c.r, c.g, c.b, c.a].iter().all(|v| (v.clamp(0.0, 1.0) * 255.0).floor() <= 0.0),
            Paint::Gradient(_) => false,
        }
    }

    /// The gradient it holds, if it is one.
    pub fn gradient(&self) -> Option<gradient::Gradient> {
        match self {
            Paint::Gradient(v) => gradient::Gradient::read(v),
            _ => None,
        }
    }

    /// A gradient as a paint.
    pub fn of_gradient(g: &gradient::Gradient) -> Paint {
        Paint::Gradient(g.json())
    }

    /// Lays the paint onto `target` as far as `cov` covers each pixel (a gradient's colour taken at
    /// each pixel's middle); nothing for none.
    pub fn lay(&self, target: &mut Raster, cov: &Coverage) {
        match self {
            Paint::None => {}
            Paint::Colour(c) => lay(target, cov, *c, Lay::Over),
            Paint::Gradient(_) => {
                if let Some(g) = self.gradient() {
                    render::lay_by(target, cov, |x, y| g.colour_at(Vec2::new(x as f32 + 0.5, y as f32 + 0.5)));
                }
            }
        }
    }

    /// Lays the paint onto `target` where `outlines` filled by `rule` cover it within `clip`.
    fn lay_outlines(&self, target: &mut Raster, outlines: &[Vec<Vec2>], rule: FillRule, clip: IRect) {
        match self {
            Paint::None => {}
            Paint::Colour(c) => scan::coverage_in_bands(outlines, rule, clip, |part| lay(target, part, *c, Lay::Over)),
            // (read once for the whole)
            Paint::Gradient(_) => self.lay(target, &coverage(outlines, rule, clip)),
        }
    }

    /// The paint as it shows on its shape mapped by `m`: a gradient's points carried with the
    /// shape (see [`gradient::Gradient::mapped`]); a colour or none as it is.
    pub fn mapped(&self, m: Affine) -> Paint {
        let Paint::Gradient(v) = self else { return self.clone() };
        let Some(g) = gradient::Gradient::read(v).map(|g| g.mapped(m)) else { return self.clone() };
        let mut out = v.clone();
        if let Some(points) = out.get_mut("g").and_then(Value::as_object_mut) {
            points.insert("s".into(), Value::Array(vec![num(g.start.x), num(g.start.y)]));
            points.insert("e".into(), Value::Array(vec![num(g.end.x), num(g.end.y)]));
        }
        Paint::Gradient(out)
    }

    /// The colour it stands for where one colour is wanted (a gradient's first stop's).
    pub fn colour(&self) -> Option<Rgba> {
        match self {
            Paint::None => None,
            Paint::Colour(c) => Some(*c),
            Paint::Gradient(g) => {
                let first = get(g, "g").and_then(|grad| get(grad, "g")).map(|grad| array_at(grad, "c"));
                Some(first.and_then(|c| c.first()).and_then(|c| get(c, "c")).map_or(Rgba::BLACK, rgba))
            }
        }
    }

    /// The paint a fill value holds (`{"c": colour}` or `{"g": gradient}`; none when missing or clear).
    pub fn read(v: Option<&Value>) -> Paint {
        let Some(v) = v else { return Paint::None };
        if let Some(c) = get(v, "c") {
            let c = Paint::Colour(rgba(c));
            return if c.is_none() { Paint::None } else { c };
        }
        if get(v, "g").is_some() {
            return Paint::Gradient(v.clone());
        }
        Paint::None
    }

    pub(crate) fn json(&self) -> Option<Value> {
        if self.is_none() {
            return None;
        }
        match self {
            Paint::None => None,
            Paint::Colour(c) => {
                let mut m = Map::new();
                m.insert("c".into(), rgba_json(*c));
                Some(Value::Object(m))
            }
            Paint::Gradient(g) => Some(g.clone()),
        }
    }
}

pub(crate) fn rgba(v: &Value) -> Rgba {
    let part = |k: &str, d: f64| f64_at(v, k).unwrap_or(d) as f32;
    Rgba::new(part("r", 0.0), part("g", 0.0), part("b", 0.0), part("a", 1.0)).clamped()
}

pub(crate) fn rgba_json(c: Rgba) -> Value {
    let c = c.clamped();
    let mut m = Map::new();
    for (k, v) in [("r", c.r), ("g", c.g), ("b", c.b), ("a", c.a)] {
        m.insert(k.into(), num(v));
    }
    Value::Object(m)
}

/// Where a stroke lies against its shape's outline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StrokeAlign {
    Inside,
    #[default]
    Center,
    Outside,
}

impl StrokeAlign {
    pub(crate) fn code(self) -> i64 {
        match self {
            StrokeAlign::Inside => 0,
            StrokeAlign::Center => 1,
            StrokeAlign::Outside => 2,
        }
    }

    pub(crate) fn from_code(c: i64) -> StrokeAlign {
        match c {
            0 => StrokeAlign::Inside,
            2 => StrokeAlign::Outside,
            _ => StrokeAlign::Center,
        }
    }
}

pub(crate) fn cap_code(c: LineCap) -> i64 {
    match c {
        LineCap::Butt => 0,
        LineCap::Round => 1,
        LineCap::Square => 2,
    }
}

pub(crate) fn join_code(j: LineJoin) -> i64 {
    match j {
        LineJoin::Miter => 0,
        LineJoin::Round => 1,
        LineJoin::Bevel => 2,
    }
}

/// The most points read into one shape, and shapes into one layer.
pub const MOST_POINTS: usize = 200_000;
pub const MOST_SHAPES: usize = 20_000;

/// One shape of a vector layer: its path, filled (by the even-odd rule) and then stroked.
#[derive(Clone, Debug, PartialEq)]
pub struct VectorShape {
    pub subpaths: Vec<Subpath>,
    pub fill: Paint,
    pub stroke: Paint,
    /// The stroke's full width, canvas pixels.
    pub stroke_width: f32,
    /// Miter and butt where the file says nothing.
    pub join: LineJoin,
    pub cap: LineCap,
    pub align: StrokeAlign,
    /// Keys we don't show (in the shape and in its path, such as rounded corners), kept as read.
    pub other: Map<String, Value>,
    pub path_other: Map<String, Value>,
}

impl Default for VectorShape {
    fn default() -> VectorShape {
        VectorShape {
            subpaths: Vec::new(),
            fill: Paint::None,
            stroke: Paint::None,
            stroke_width: 0.0,
            join: LineJoin::Miter,
            cap: LineCap::Butt,
            align: StrokeAlign::Center,
            other: Map::new(),
            path_other: Map::new(),
        }
    }
}

impl VectorShape {
    /// A filled shape of the outlines `outlines` (closed runs of straight pieces).
    pub fn filled(outlines: &[Vec<Vec2>], colour: Rgba) -> VectorShape {
        VectorShape {
            subpaths: outlines.iter().filter(|o| o.len() >= 3).map(|o| Subpath::polygon(o)).collect(),
            fill: Paint::Colour(colour),
            ..VectorShape::default()
        }
    }

    /// A stroke along `points` (open), `width` wide.
    pub fn stroked(points: &[Vec2], colour: Rgba, width: f32, cap: LineCap, join: LineJoin) -> VectorShape {
        VectorShape {
            subpaths: vec![Subpath {
                points: points.iter().map(|p| PathPoint::corner(p.x, p.y)).collect(),
                closed: false,
            }],
            stroke: Paint::Colour(colour),
            stroke_width: width.max(0.0),
            cap,
            join,
            ..VectorShape::default()
        }
    }

    pub fn has_stroke(&self) -> bool {
        !self.stroke.is_none() && self.stroke_width > 0.0
    }

    pub fn has_fill(&self) -> bool {
        !self.fill.is_none()
    }

    /// The path as closed runs of straight pieces (as its fill takes them).
    pub fn fill_outlines(&self) -> Vec<Vec<Vec2>> {
        flatten_all(&self.subpaths, FLATNESS)
    }

    /// The stroke's outlines (one per run), filled by the non-zero rule; empty without a stroke.
    pub fn stroke_outlines(&self) -> Vec<Vec<Vec2>> {
        if !self.has_stroke() {
            return Vec::new();
        }
        // inside and outside strokes are drawn twice as wide and cut by the outline
        let radius = if self.align == StrokeAlign::Center { self.stroke_width / 2.0 } else { self.stroke_width };
        self.subpaths
            .iter()
            .map(|s| {
                let mut pts = s.flatten(FLATNESS);
                let cap = if s.closed {
                    // round the corner where it closes: carry on past the start to the second point
                    let (first, second) = (pts.first().copied(), pts.get(1).copied());
                    pts.extend(first);
                    pts.extend(second);
                    LineCap::Butt
                } else {
                    self.cap
                };
                let knots: Vec<Knot> = pts.iter().map(|p| Knot { at: *p, radius }).collect();
                outline::outline(&knots, cap, self.join)
            })
            .filter(|o| o.len() >= 3)
            .collect()
    }

    /// Everything the shape covers (fill and stroke) as outlines filled by the non-zero rule.
    pub fn covered(&self) -> Vec<Vec<Vec2>> {
        let mut out = Vec::new();
        if self.has_fill() {
            out.extend(boolean::outlines(&boolean::union(&self.fill_outlines(), FillRule::EvenOdd)));
        }
        out.extend(self.stroke_outlines());
        out
    }

    /// The pixels it can touch (its points and handles, and its stroke's reach round them).
    pub fn bounds(&self) -> IRect {
        let mut r: Option<(f32, f32, f32, f32)> = None;
        let points = self.subpaths.iter().flat_map(|s| &s.points).flat_map(|p| [Some(p.at), p.inward, p.outward]);
        for q in points.flatten().filter(|q| q.is_finite()) {
            r = Some(match r {
                None => (q.x, q.y, q.x, q.y),
                Some((a, b, c, d)) => (a.min(q.x), b.min(q.y), c.max(q.x), d.max(q.y)),
            });
        }
        let Some((x0, y0, x1, y1)) = r else { return IRect::EMPTY };
        let pad = if self.has_stroke() { self.stroke_width * 2.0 + 2.0 } else { 1.0 }.min(1.0e6);
        let whole = |v: f32| v.clamp(-1.0e7, 1.0e7);
        IRect::new(
            whole(x0 - pad).floor() as i32,
            whole(y0 - pad).floor() as i32,
            whole(x1 + pad).ceil() as i32,
            whole(y1 + pad).ceil() as i32,
        )
    }

    /// Lays the shape onto `target`.
    pub fn draw(&self, target: &mut Raster) {
        self.draw_within(target, IRect::from_size(target.width(), target.height()));
    }

    /// As [`VectorShape::draw`], within `clip` (past the picture's canvas as far as it reaches).
    pub fn draw_within(&self, target: &mut Raster, clip: IRect) {
        let cut = self.has_stroke() && self.align != StrokeAlign::Center;
        if !cut {
            if self.has_fill() {
                self.fill.lay_outlines(target, &self.fill_outlines(), FillRule::EvenOdd, clip);
            }
            if self.has_stroke() {
                self.stroke.lay_outlines(target, &self.stroke_outlines(), FillRule::NonZero, clip);
            }
            return;
        }
        let fill = coverage(&self.fill_outlines(), FillRule::EvenOdd, clip);
        if self.has_fill() {
            self.fill.lay(target, &fill);
        }
        if !self.stroke.is_none() {
            let mut cov = coverage(&self.stroke_outlines(), FillRule::NonZero, clip);
            clip_stroke(&mut cov, &fill, self.align);
            self.stroke.lay(target, &cov);
        }
    }

    /// Whether canvas point `at` is on the shape (its fill, or within `slack` of its stroke or
    /// edge).
    pub fn hit(&self, at: Vec2, slack: f32) -> bool {
        let fill = self.fill_outlines();
        let inside = even_odd_inside(&fill, at);
        if self.has_fill() && inside {
            return true;
        }
        let near = |reach: f32| {
            self.subpaths.iter().any(|s| distance_to_run(&s.flatten(FLATNESS), s.closed, at) <= reach + slack)
        };
        if self.has_stroke() {
            let side_ok = match self.align {
                StrokeAlign::Center => true,
                StrokeAlign::Inside => inside || slack > 0.0,
                StrokeAlign::Outside => !inside || slack > 0.0,
            };
            let reach = if self.align == StrokeAlign::Center { self.stroke_width / 2.0 } else { self.stroke_width };
            return side_ok && near(reach);
        }
        self.has_fill() && slack > 0.0 && near(0.0)
    }

    /// The shape moved, turned or scaled by `m` (its stroke width scaled with it, its gradients'
    /// points carried with it).
    pub fn mapped(&self, m: Affine) -> VectorShape {
        let mut s = self.clone();
        s.subpaths = self.subpaths.iter().map(|p| p.mapped(m)).collect();
        s.stroke_width = self.stroke_width * m.scale_factor();
        s.fill = self.fill.mapped(m);
        s.stroke = self.stroke.mapped(m);
        s
    }

    /// Reads a shape leniently (a missing path is an empty one); none when it isn't an object.
    pub fn read(v: &Value) -> Option<VectorShape> {
        v.as_object()?;
        let empty = Value::Object(Map::new());
        let path = get(v, "p").unwrap_or(&empty);
        let mut budget = MOST_POINTS;
        let subpaths: Vec<Subpath> = array_at(path, "s").iter().filter_map(|s| read_subpath(s, &mut budget)).collect();
        Some(VectorShape {
            subpaths,
            fill: Paint::read(get(v, "f")),
            stroke: Paint::read(get(v, "sC")),
            stroke_width: f64_at(v, "sW").map_or(0.0, |w| (w as f32).clamp(0.0, 1.0e5)),
            join: match i64_at(v, "jS") {
                Some(1) => LineJoin::Round,
                Some(2) => LineJoin::Bevel,
                _ => LineJoin::Miter,
            },
            cap: match i64_at(v, "cS") {
                Some(1) => LineCap::Round,
                Some(2) => LineCap::Square,
                _ => LineCap::Butt,
            },
            align: StrokeAlign::from_code(i64_at(v, "sA").unwrap_or(1)),
            other: others(v, &["p", "f", "sC", "sW", "jS", "cS", "sA"]),
            path_other: others(path, &["s"]),
        })
    }

    /// The shape as the file keeps it: defaults left out.
    pub fn json(&self) -> Value {
        let mut m = self.other.clone();
        let mut path = self.path_other.clone();
        path.insert("s".into(), Value::Array(self.subpaths.iter().map(subpath_json).collect()));
        m.insert("p".into(), Value::Object(path));
        set_or_remove(&mut m, "f", self.fill.json());
        set_or_remove(&mut m, "sC", self.stroke.json());
        set_or_remove(&mut m, "sW", (self.stroke_width != 0.0).then(|| num(self.stroke_width)));
        let join = join_code(self.join);
        set_or_remove(&mut m, "jS", (join != 0).then(|| Value::from(join)));
        let cap = cap_code(self.cap);
        set_or_remove(&mut m, "cS", (cap != 0).then(|| Value::from(cap)));
        let align = self.align.code();
        set_or_remove(&mut m, "sA", (align != 1).then(|| Value::from(align)));
        Value::Object(m)
    }
}

pub(crate) fn set_or_remove(m: &mut Map<String, Value>, key: &str, v: Option<Value>) {
    match v {
        Some(v) => {
            m.insert(key.to_owned(), v);
        }
        None => {
            m.remove(key);
        }
    }
}

pub(crate) fn others(v: &Value, known: &[&str]) -> Map<String, Value> {
    v.as_object()
        .map(|m| m.iter().filter(|(k, _)| !known.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

pub(crate) fn pair(v: Option<&Value>) -> Option<Vec2> {
    let a = v?.as_array()?;
    let (x, y) = (number(a.first()?)? as f32, number(a.get(1)?)? as f32);
    let p = Vec2::new(x, y);
    (p.is_finite() && x.abs() < 1.0e7 && y.abs() < 1.0e7).then_some(p)
}

pub(crate) fn read_subpath(v: &Value, budget: &mut usize) -> Option<Subpath> {
    let mut points = Vec::new();
    for p in array_at(v, "p") {
        if *budget == 0 {
            break;
        }
        let Some(at) = pair(get(p, "p")) else { continue };
        *budget -= 1;
        let handle = |k: &str| pair(get(p, k)).filter(|d| *d != Vec2::ZERO).map(|d| at + d);
        points.push(PathPoint { at, inward: handle("i"), outward: handle("o") });
    }
    if points.is_empty() {
        return None;
    }
    // closed unless it says otherwise
    let closed = bool_at(v, "c").unwrap_or(true);
    Some(Subpath { points, closed })
}

pub(crate) fn subpath_json(s: &Subpath) -> Value {
    let points = s
        .points
        .iter()
        .map(|p| {
            let mut m = Map::new();
            m.insert("p".into(), Value::Array(vec![num(p.at.x), num(p.at.y)]));
            for (k, h) in [("i", p.inward), ("o", p.outward)] {
                let d = h.map_or(Vec2::ZERO, |h| h - p.at);
                if d != Vec2::ZERO {
                    m.insert(k.into(), Value::Array(vec![num(d.x), num(d.y)]));
                }
            }
            Value::Object(m)
        })
        .collect();
    let mut m = Map::new();
    m.insert("p".into(), Value::Array(points));
    if !s.closed {
        m.insert("c".into(), Value::Bool(false));
    }
    Value::Object(m)
}

/// Keeps the part of the stroke's coverage on its side of the outline.
fn clip_stroke(stroke: &mut Coverage, fill: &Coverage, align: StrokeAlign) {
    let w = stroke.rect.width() as usize;
    if w == 0 {
        return;
    }
    let (x0, y0) = (stroke.rect.x0, stroke.rect.y0);
    for (i, v) in stroke.values.iter_mut().enumerate() {
        let f = fill.at(x0 + (i % w) as i32, y0 + (i / w) as i32);
        *v *= match align {
            StrokeAlign::Inside => f,
            StrokeAlign::Outside => 1.0 - f,
            StrokeAlign::Center => 1.0,
        };
    }
}

/// Whether `at` lies inside the closed outlines by the even-odd rule.
pub fn even_odd_inside(outlines: &[Vec<Vec2>], at: Vec2) -> bool {
    let mut inside = false;
    for o in outlines {
        let n = o.len();
        for i in 0..n {
            let (Some(&a), Some(&b)) = (o.get(i), o.get((i + 1) % n)) else { continue };
            if (a.y > at.y) != (b.y > at.y) {
                let x = a.x + (at.y - a.y) / (b.y - a.y) * (b.x - a.x);
                if x > at.x {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

/// How far `at` is from a run of straight pieces.
pub fn distance_to_run(pts: &[Vec2], closed: bool, at: Vec2) -> f32 {
    let n = pts.len();
    if n == 1 {
        return pts.first().map_or(f32::MAX, |p| p.distance(at));
    }
    let pieces = if closed { n } else { n.saturating_sub(1) };
    (0..pieces)
        .filter_map(|i| Some(segment_distance(*pts.get(i)?, *pts.get((i + 1) % n)?, at)))
        .fold(f32::MAX, f32::min)
}

fn segment_distance(a: Vec2, b: Vec2, p: Vec2) -> f32 {
    let ab = b - a;
    let len2 = ab.dot(ab);
    let t = if len2 > 0.0 { ((p - a).dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
    (a + ab * t).distance(p)
}

/// A vector layer's shapes, the bottom one first.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct VectorArt {
    pub shapes: Shapes,
}

/// A layer's shapes: a list its copies share until one of them is changed. (Each frame played takes
/// a copy of its scene to make its pictures from with the session let go; every shape of every
/// drawing in it was copied, 25 ms a frame with the session held for ten rows of lines.)
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Shapes(std::sync::Arc<Vec<VectorShape>>);

impl std::ops::Deref for Shapes {
    type Target = Vec<VectorShape>;

    fn deref(&self) -> &Vec<VectorShape> {
        &self.0
    }
}

impl std::ops::DerefMut for Shapes {
    fn deref_mut(&mut self) -> &mut Vec<VectorShape> {
        std::sync::Arc::make_mut(&mut self.0)
    }
}

impl From<Vec<VectorShape>> for Shapes {
    fn from(shapes: Vec<VectorShape>) -> Shapes {
        Shapes(std::sync::Arc::new(shapes))
    }
}

impl FromIterator<VectorShape> for Shapes {
    fn from_iter<I: IntoIterator<Item = VectorShape>>(shapes: I) -> Shapes {
        shapes.into_iter().collect::<Vec<_>>().into()
    }
}

impl IntoIterator for Shapes {
    type Item = VectorShape;
    type IntoIter = std::vec::IntoIter<VectorShape>;

    fn into_iter(self) -> Self::IntoIter {
        std::sync::Arc::unwrap_or_clone(self.0).into_iter()
    }
}

impl<'a> IntoIterator for &'a Shapes {
    type Item = &'a VectorShape;
    type IntoIter = std::slice::Iter<'a, VectorShape>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut Shapes {
    type Item = &'a mut VectorShape;
    type IntoIter = std::slice::IterMut<'a, VectorShape>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl VectorArt {
    /// The shapes drawn into a clear picture `width` × `height`.
    pub fn render(&self, width: u32, height: u32) -> Raster {
        let mut r = Raster::new(width, height);
        for s in &self.shapes {
            s.draw(&mut r);
        }
        r
    }

    /// The shapes drawn as a layer's picture `width` × `height`: whole, past its canvas too as far
    /// as the picture reaches, which goes as far as the shapes do within the caps (see
    /// [`VectorArt::reach`]), so that a corner, a point or a stroke past the canvas's edge in the
    /// layer's own space still shows where its transform puts it, however far it lies.
    pub fn render_reaching(&self, width: u32, height: u32) -> Raster {
        let mut r = Raster::new(width, height);
        r.reach_over(self.bounds());
        let clip = r.reach();
        for s in &self.shapes {
            s.draw_within(&mut r, clip);
        }
        r
    }

    /// Its picture drawn again on `target` within `area` (canvas pixels), `target` showing it as
    /// it was everywhere else: the whole tiles `area` reaches cleared and the shapes reaching them
    /// drawn there, the same pixels as [`VectorArt::render_reaching`] (a stroke's end changes a
    /// part of a layer: drawing all its shapes again took longer the more it held).
    pub fn render_within(&self, target: &mut Raster, area: IRect) {
        // (the picture reaching as far as the shapes there go, within the caps)
        target.reach_over(area.intersect(self.bounds()));
        let reach = target.reach();
        let area = area.intersect(reach);
        if area.is_empty() {
            return;
        }
        let t = crate::raster::TILE as i32;
        let (tx0, ty0) = (area.x0.div_euclid(t), area.y0.div_euclid(t));
        let (tx1, ty1) = ((area.x1 - 1).div_euclid(t) + 1, (area.y1 - 1).div_euclid(t) + 1);
        for ty in ty0..ty1 {
            for tx in tx0..tx1 {
                target.set_tile_at(tx, ty, None);
            }
        }
        let clip = IRect::new(tx0 * t, ty0 * t, tx1 * t, ty1 * t).intersect(reach);
        for s in self.shapes.iter().filter(|s| !s.bounds().intersect(clip).is_empty()) {
            s.draw_within(target, clip);
        }
    }

    /// How far a picture of the shapes `width` × `height` reaches (see
    /// [`VectorArt::render_reaching`]): as far as the shapes go, within the caps of
    /// [`Raster::reach_over`]; none when that is no farther than the canvas's size gives.
    pub fn reach(&self, width: u32, height: u32) -> Option<IRect> {
        let mut r = Raster::new(width, height);
        let before = r.reach();
        r.reach_over(self.bounds());
        let reach = r.reach();
        (reach != before).then_some(reach)
    }

    /// Whether the shapes reach past a canvas `width` × `height`.
    pub fn reaches_past(&self, width: u32, height: u32) -> bool {
        let b = self.bounds();
        !b.is_empty() && b.intersect(IRect::from_size(width, height)) != b
    }

    /// The topmost shape under canvas point `at` (within `slack` of a stroke or edge).
    pub fn hit(&self, at: Vec2, slack: f32) -> Option<usize> {
        self.shapes.iter().rposition(|s| s.hit(at, slack))
    }

    pub fn is_empty(&self) -> bool {
        self.shapes.is_empty()
    }

    /// Reads the file's shape list (`s`).
    pub fn read(shapes: &[Value]) -> VectorArt {
        VectorArt { shapes: shapes.iter().take(MOST_SHAPES).filter_map(VectorShape::read).collect() }
    }

    pub fn json(&self) -> Value {
        Value::Array(self.shapes.iter().map(VectorShape::json).collect())
    }

    /// The shapes' bounds, out to whole pixels.
    pub fn bounds(&self) -> IRect {
        self.shapes.iter().map(VectorShape::bounds).fold(IRect::EMPTY, IRect::union)
    }

    /// Every shape moved, turned or scaled by `m`.
    pub fn mapped(&self, m: Affine) -> VectorArt {
        VectorArt { shapes: self.shapes.iter().map(|s| s.mapped(m)).collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn square(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    #[test]
    fn a_shape_reads_and_writes_as_the_file_keeps_it() {
        let v = json!({
            "p": {"s": [{"p": [
                {"p": [100, 200], "i": [0, -30], "o": [0, 30]},
                {"p": [160, 260], "i": [-30, 0], "o": [30, 0]},
                {"p": [220, 200]}
            ]}]},
            "f": {"c": {"r": 0.25, "g": 0.5, "b": 1, "a": 1}}
        });
        let s = VectorShape::read(&v).unwrap();
        assert_eq!(s.subpaths.len(), 1);
        assert!(s.subpaths[0].closed);
        assert_eq!(s.subpaths[0].points[0].outward, Some(Vec2::new(100.0, 230.0)));
        assert_eq!(s.subpaths[0].points[2].inward, None);
        assert_eq!(s.fill, Paint::Colour(Rgba::new(0.25, 0.5, 1.0, 1.0)));
        assert!(s.stroke.is_none());
        assert_eq!(s.json(), v);
        let open = json!({
            "p": {"s": [{"p": [{"p": [0, 0]}, {"p": [10, 5]}], "c": false}], "r": [{"s": 0, "p": 1}, 3]},
            "sC": {"c": {"r": 0, "g": 0, "b": 0, "a": 1}}, "sW": 12, "jS": 1, "cS": 1, "zz": true
        });
        let s = VectorShape::read(&open).unwrap();
        assert!(!s.subpaths[0].closed);
        assert_eq!((s.stroke_width, s.join, s.cap), (12.0, LineJoin::Round, LineCap::Round));
        assert_eq!(s.json(), open);
    }

    #[test]
    fn clear_colours_and_defaults_are_left_out() {
        let s = VectorShape {
            subpaths: vec![Subpath::polygon(&square(0.0, 0.0, 1.0, 1.0))],
            fill: Paint::Colour(Rgba::new(0.001, 0.0, 0.002, 0.003)),
            ..VectorShape::default()
        };
        let j = s.json();
        assert!(j.get("f").is_none() && j.get("sW").is_none() && j.get("jS").is_none() && j.get("sA").is_none());
        let back = VectorShape::read(&j).unwrap();
        assert!(back.fill.is_none());
    }

    #[test]
    fn a_gradient_fill_is_drawn_across_the_shape_from_its_start_to_its_end() {
        // a square 0 … 40 filled red to blue from x 0 to 40
        let g = json!({"g": {"v": 1, "t": 0, "s": [0, 0], "e": [40, 0], "g": {"v": 1, "c": [
            {"v": 1, "c": {"r": 1, "g": 0, "b": 0, "a": 1}, "l": 0},
            {"v": 1, "c": {"r": 0, "g": 0, "b": 1, "a": 1}, "l": 1}]}}});
        let s = VectorShape::filled(&[square(0.0, 0.0, 40.0, 40.0)], Rgba::BLACK);
        let s = VectorShape { fill: Paint::read(Some(&g)), ..s };
        let r = VectorArt { shapes: vec![s.clone()].into() }.render(48, 48);
        let [r0, _, b0, a0] = r.pixel(0, 20);
        let [r1, _, b1, _] = r.pixel(19, 20);
        let [r2, _, b2, _] = r.pixel(39, 20);
        assert!(r0 > 245 && b0 < 10 && a0 == 255, "{:?}", r.pixel(0, 20));
        assert!((120..=135).contains(&r1) && (120..=135).contains(&b1), "{:?}", r.pixel(19, 20));
        assert!(r2 < 10 && b2 > 245, "{:?}", r.pixel(39, 20));
        // the same down the column; outside the shape nothing
        assert_eq!(r.pixel(19, 5), r.pixel(19, 35));
        assert_eq!(r.pixel(44, 20), [0, 0, 0, 0]);
        // a gradient stroke the same way
        let stroked = VectorShape { fill: Paint::None, stroke: Paint::read(Some(&g)), stroke_width: 4.0, ..s };
        let r = VectorArt { shapes: vec![stroked].into() }.render(48, 48);
        assert!(r.pixel(0, 20)[0] > 200 && r.pixel(40, 20)[2] > 200, "{:?} {:?}", r.pixel(0, 20), r.pixel(40, 20));
    }

    #[test]
    fn gradients_are_kept_as_read_and_stand_for_their_first_colour() {
        let g = json!({"g": {"v": 1, "t": 0, "s": [0, 0], "e": [1, 1],
            "g": {"v": 1, "c": [{"v": 1, "c": {"r": 1, "g": 0, "b": 0, "a": 1}, "l": 0}]}}});
        let v = json!({"p": {"s": [{"p": [{"p": [0, 0]}, {"p": [4, 0]}, {"p": [4, 4]}]}]}, "f": g});
        let s = VectorShape::read(&v).unwrap();
        assert_eq!(s.fill.colour(), Some(Rgba::new(1.0, 0.0, 0.0, 1.0)));
        assert_eq!(s.json(), v);
    }

    #[test]
    fn shapes_fill_by_even_odd_and_strokes_go_on_top() {
        // a square with a square hole: even-odd leaves the middle clear whichever way it runs
        let mut s = VectorShape::filled(&[square(10.0, 10.0, 50.0, 50.0), square(20.0, 20.0, 40.0, 40.0)], Rgba::BLACK);
        let r = VectorArt { shapes: vec![s.clone()].into() }.render(64, 64);
        assert_eq!(r.pixel(15, 15), [0, 0, 0, 255]);
        assert_eq!(r.pixel(30, 30), [0, 0, 0, 0]);
        s.stroke = Paint::Colour(Rgba::new(1.0, 0.0, 0.0, 1.0));
        s.stroke_width = 4.0;
        let r = VectorArt { shapes: vec![s.clone()].into() }.render(64, 64);
        // the stroke straddles the outer edge
        assert_eq!(r.pixel(10, 30), [255, 0, 0, 255]);
        assert_eq!(r.pixel(8, 30), [255, 0, 0, 255]);
        s.align = StrokeAlign::Inside;
        let r = VectorArt { shapes: vec![s.clone()].into() }.render(64, 64);
        assert_eq!(r.pixel(8, 30), [0, 0, 0, 0]);
        assert_eq!(r.pixel(12, 30), [255, 0, 0, 255]);
    }

    #[test]
    fn an_open_stroke_draws_its_width_and_caps() {
        let s = VectorShape::stroked(
            &[Vec2::new(10.0, 20.0), Vec2::new(50.0, 20.0)],
            Rgba::BLACK,
            10.0,
            LineCap::Round,
            LineJoin::Round,
        );
        let r = VectorArt { shapes: vec![s.clone()].into() }.render(64, 64);
        assert_eq!(r.pixel(30, 17), [0, 0, 0, 255]);
        assert_eq!(r.pixel(30, 27), [0, 0, 0, 0]);
        assert_eq!(r.pixel(7, 20), [0, 0, 0, 255]);
        let butt = VectorShape { cap: LineCap::Butt, ..s.clone() };
        let r = VectorArt { shapes: vec![butt].into() }.render(64, 64);
        assert_eq!(r.pixel(7, 20), [0, 0, 0, 0]);
    }

    #[test]
    fn taps_find_the_topmost_shape() {
        let art = VectorArt {
            shapes: vec![
                VectorShape::filled(&[square(0.0, 0.0, 40.0, 40.0)], Rgba::BLACK),
                VectorShape::filled(&[square(20.0, 20.0, 60.0, 60.0)], Rgba::WHITE),
                VectorShape::stroked(
                    &[Vec2::new(0.0, 80.0), Vec2::new(60.0, 80.0)],
                    Rgba::BLACK,
                    4.0,
                    LineCap::Butt,
                    LineJoin::Miter,
                ),
            ]
            .into(),
        };
        assert_eq!(art.hit(Vec2::new(10.0, 10.0), 0.0), Some(0));
        assert_eq!(art.hit(Vec2::new(30.0, 30.0), 0.0), Some(1));
        assert_eq!(art.hit(Vec2::new(30.0, 81.5), 0.0), Some(2));
        assert_eq!(art.hit(Vec2::new(30.0, 85.0), 0.0), None);
        assert_eq!(art.hit(Vec2::new(30.0, 85.0), 4.0), Some(2));
        assert_eq!(art.hit(Vec2::new(100.0, 100.0), 0.0), None);
    }

    #[test]
    fn moving_a_shape_moves_its_handles_and_scales_its_stroke() {
        let s = VectorShape::stroked(
            &[Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0)],
            Rgba::BLACK,
            2.0,
            LineCap::Butt,
            LineJoin::Miter,
        );
        let m = s.mapped(Affine::scale(2.0).then(Affine::translate(Vec2::new(5.0, 5.0))));
        assert_eq!(m.subpaths[0].points[1].at, Vec2::new(25.0, 5.0));
        assert!((m.stroke_width - 4.0).abs() < 1e-5);
    }

    #[test]
    fn bad_shapes_are_read_as_far_as_they_go() {
        let art = VectorArt::read(&[json!(null), json!({"p": {"s": [{"p": [{"p": ["x", 1]}]}]}}), json!({"f": {}})]);
        assert_eq!(art.shapes.len(), 2);
        assert!(art.shapes.iter().all(|s| s.subpaths.is_empty() && !s.has_fill()));
        assert!(art.render(8, 8).is_clear());
    }
}
