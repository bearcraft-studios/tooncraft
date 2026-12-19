//! Trimming: a swipe across a line takes the piece of it from where it meets another line (or
//! itself, or the edge of a filled shape) before the swipe to where it next does, as a whole; a
//! line that meets nothing goes whole. So a swipe over the tails two lines leave past their
//! crossing leaves a clean corner. What stays keeps its curves as they are, cut exactly where they
//! meet, with the line's own width, colour, caps and joins. The swipe itself is a path without
//! width: it touches a line where it crosses the line's middle.
//!
//! A swipe across the edge of a filled shape takes, of the filled shapes under it, the area round
//! it that the lines and edges there close in.
//!
//! The work is done in doubles, in the swipe's space (each shape's runs brought there by its map).
//! Lines are looked at in short bits held by a grid, and a line only as far out from the swipe as
//! its nearest meetings lie, so a swipe across a layer of many lines costs little more than finding
//! the lines under it.

use std::collections::BTreeMap;

use i_overlay::core::fill_rule::FillRule as Rule;
use i_overlay::float::slice::FloatSlice;

use super::cut::{P, Seg, filled_segs, open_run, point_at, segs, stitch, stretch};
use super::path::{Subpath, flatten_all, signed_area};
use super::scan::FillRule;
use super::{Paint, VectorArt, VectorShape, boolean, distance_to_run, even_odd_inside};
use crate::geom::{Affine, IRect, Vec2};

/// Lines this near each other (pixels) touch: an end lying on another line meets it, however its
/// coordinates were rounded.
const TOUCH: f64 = 0.01;
/// How far a part of a curve may stray from a straight line run through evenly to count as one.
const FLAT: f64 = 1.0e-3;
/// How often a pair of curves is halved at most.
const DEEPEST: u32 = 48;
/// A stretch two lines share (or run along each other for) longer than this is met at its two
/// ends; a shorter one at one place.
const LONGEST_TOUCH: f64 = 4.0;
/// A swipe this near a meeting takes the pieces on both sides of it.
const AT: f64 = 0.02;
/// A line crossing itself within this much of its own length doesn't count: a pen's jitter.
const TINY_LOOP: f64 = 1.0;
/// No piece shorter than this is left: it would show only as a dot of the line's width.
const SMALLEST: f64 = 0.05;
/// The longest side of a bit of a line.
const BIT: f64 = 32.0;
/// The most cells the grid has a side.
const CELLS: usize = 512;
/// How finely outlines are made straight to find the areas between them, and how near the edge of
/// such an area a piece of outline lies that is part of it.
const FACE_FLATNESS: f32 = 0.02;
const ON_EDGE: f32 = 0.05;

/// One shape as a trim looks at it: its runs, whether they are the edge of a filled area (else
/// lines), the map from their space into the swipe's, and whether the swipe may take pieces of it
/// (else it only closes off others').
#[derive(Clone, Copy, Debug)]
pub struct Item<'a> {
    pub runs: &'a [Subpath],
    pub filled: bool,
    pub map: Affine,
    pub trims: bool,
}

/// Whether a paint shows at all.
fn shows(p: &Paint) -> bool {
    match p {
        Paint::Colour(c) => c.a > 0.0 && !p.is_none(),
        _ => !p.is_none(),
    }
}

impl<'a> Item<'a> {
    /// `shape` with its runs `runs` (its own, or as its rounded corners leave them) as a trim looks
    /// at it; none for one that shows nothing, which neither goes nor closes anything off.
    pub fn of(shape: &VectorShape, runs: &'a [Subpath], map: Affine, trims: bool) -> Option<Item<'a>> {
        let filled = shows(&shape.fill);
        (filled || (shows(&shape.stroke) && shape.stroke_width > 0.0)).then_some(Item { runs, filled, map, trims })
    }
}

/// A box: left, top, right, bottom.
type Hull = [f64; 4];

const NO_HULL: Hull = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];

fn hull_of(points: &[P]) -> Hull {
    points.iter().fold(NO_HULL, |[a, b, c, d], p| [a.min(p.x), b.min(p.y), c.max(p.x), d.max(p.y)])
}

fn both(a: Hull, b: Hull) -> Hull {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

fn meet_hulls(a: &Hull, b: &Hull) -> bool {
    a[0] <= b[2] + TOUCH && b[0] <= a[2] + TOUCH && a[1] <= b[3] + TOUCH && b[1] <= a[3] + TOUCH
}

fn cross(a: P, b: P) -> f64 {
    a.x * b.y - a.y * b.x
}

/// An affine map in doubles.
#[derive(Clone, Copy)]
struct Map([f64; 6]);

impl Map {
    fn of(m: Affine) -> Map {
        Map([m.a, m.b, m.c, m.d, m.e, m.f].map(f64::from))
    }

    fn apply(&self, p: P) -> P {
        let [a, b, c, d, e, f] = self.0;
        P { x: a * p.x + c * p.y + e, y: b * p.x + d * p.y + f }
    }

    fn inverse(&self) -> Option<Map> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if !det.is_finite() || det.abs() < 1e-18 {
            return None;
        }
        let [a, b, c, d] = [d / det, -b / det, -c / det, a / det];
        Some(Map([a, b, c, d, -(a * e + c * f), -(b * e + d * f)]))
    }

    fn seg(&self, s: &Seg) -> Seg {
        Seg { c: s.c.map(|p| self.apply(p)), straight: s.straight }
    }
}

/// A cubic's two halves.
fn halves(c: &[P; 4]) -> ([P; 4], [P; 4]) {
    let [p0, p1, p2, p3] = *c;
    let (a, b, d) = (p0.lerp(p1, 0.5), p1.lerp(p2, 0.5), p2.lerp(p3, 0.5));
    let (e, f) = (a.lerp(b, 0.5), b.lerp(d, 0.5));
    let m = e.lerp(f, 0.5);
    ([p0, a, e, m], [m, f, d, p3])
}

/// A straight piece as a cubic run through evenly (its handles at its thirds).
fn even(a: P, b: P) -> [P; 4] {
    [a, a.lerp(b, 1.0 / 3.0), a.lerp(b, 2.0 / 3.0), b]
}

/// How far a cubic's handles stray from where an evenly run straight piece has them.
fn stray(c: &[P; 4]) -> f64 {
    let [p0, p1, p2, p3] = *c;
    p1.dist(p0.lerp(p3, 1.0 / 3.0)).max(p2.dist(p0.lerp(p3, 2.0 / 3.0)))
}

/// Whether a cubic goes on along its chord all the way (so it can't cross itself).
fn onward(c: &[P; 4]) -> bool {
    let [p0, p1, p2, p3] = *c;
    let d = p3 - p0;
    d.dot(d) > 0.0 && (p1 - p0).dot(d) >= 0.0 && (p2 - p1).dot(d) >= 0.0 && (p3 - p2).dot(d) >= 0.0
}

/// A short part of one of a run's curves (from `t0` to `t1` along it), never crossing itself.
#[derive(Clone, Debug)]
struct Bit {
    curve: usize,
    t0: f64,
    t1: f64,
    c: [P; 4],
    hull: Hull,
}

impl Bit {
    fn from(&self) -> f64 {
        self.curve as f64 + self.t0
    }

    fn to(&self) -> f64 {
        self.curve as f64 + self.t1
    }
}

/// A run in the swipe's space. A place on it is a number: the curve it lies on and how far along
/// that curve (0..1) it is; on a closed run places go on past the last curve round again.
#[derive(Clone, Debug)]
struct Run {
    item: usize,
    sub: usize,
    closed: bool,
    curves: Vec<Seg>,
    hull: Hull,
    bits: Vec<Bit>,
    /// The run's length up to each bit, and all of it last.
    far: Vec<f64>,
}

impl Run {
    /// Run `sub` (number `k` of item `item`); none without a curve (a dot), or with one that isn't
    /// anywhere.
    fn new(item: usize, k: usize, sub: &Subpath, filled: bool, map: Affine) -> Option<Run> {
        let map = Map::of(map);
        let own = if filled { filled_segs(sub) } else { segs(sub, sub.closed) };
        let curves: Vec<Seg> = own.iter().map(|s| map.seg(s)).collect();
        let hull = curves.iter().fold(NO_HULL, |h, s| both(h, hull_of(&s.c)));
        (!curves.is_empty() && hull.iter().all(|v| v.is_finite())).then(|| Run {
            item,
            sub: k,
            closed: filled || sub.closed,
            curves,
            hull,
            bits: Vec::new(),
            far: Vec::new(),
        })
    }

    /// Its curves cut into bits (once).
    fn cut_into_bits(&mut self) {
        if !self.bits.is_empty() {
            return;
        }
        for (curve, s) in self.curves.iter().enumerate() {
            let side = |h: &Hull| (h[2] - h[0]).max(h[3] - h[1]);
            if s.straight {
                let parts = (side(&hull_of(&s.c)) / BIT).ceil().clamp(1.0, 4096.0) as usize;
                for i in 0..parts {
                    let (t0, t1) = (i as f64 / parts as f64, (i + 1) as f64 / parts as f64);
                    let c = even(s.at(t0), s.at(t1));
                    self.bits.push(Bit { curve, t0, t1, c, hull: hull_of(&c) });
                }
                continue;
            }
            // (halved depth first, so the bits come in order)
            let mut todo = vec![(s.c, 0.0, 1.0, 0)];
            while let Some((c, t0, t1, depth)) = todo.pop() {
                let hull = hull_of(&c);
                if depth >= 12 || side(&hull) < 1e-6 || (side(&hull) <= BIT && onward(&c)) {
                    self.bits.push(Bit { curve, t0, t1, c, hull });
                    continue;
                }
                let (l, r) = halves(&c);
                let m = 0.5 * (t0 + t1);
                todo.push((r, m, t1, depth + 1));
                todo.push((l, t0, m, depth + 1));
            }
        }
        let mut far = 0.0;
        self.far.push(far);
        for b in &self.bits {
            let [p0, p1, p2, p3] = b.c;
            // (between the chord and the handles' way round)
            far += (2.0 * p0.dist(p3) + p0.dist(p1) + p1.dist(p2) + p2.dist(p3)) / 3.0;
            self.far.push(far);
        }
    }

    /// The place past its last curve.
    fn end(&self) -> f64 {
        self.curves.len() as f64
    }

    /// The bit holding place `g` (within the run).
    fn bit_at(&self, g: f64) -> usize {
        self.bits.partition_point(|b| b.from() <= g).saturating_sub(1)
    }

    /// How far along the run place `g` is (a closed run's going on round).
    fn way(&self, g: f64) -> f64 {
        let n = self.end();
        let turns = if self.closed { (g / n).floor() } else { 0.0 };
        let g = (g - turns * n).clamp(0.0, n);
        let i = self.bit_at(g);
        let all = self.far.last().copied().unwrap_or(0.0);
        let (Some(b), Some(&f0), Some(&f1)) = (self.bits.get(i), self.far.get(i), self.far.get(i + 1)) else {
            return turns * all;
        };
        turns * all + f0 + (f1 - f0) * ((g - b.from()) / (b.to() - b.from()).max(1e-300)).clamp(0.0, 1.0)
    }

    /// The length of it between places `a` and `b`, the short way round a closed one.
    fn between(&self, a: f64, b: f64) -> f64 {
        let d = (self.way(a) - self.way(b)).abs();
        if self.closed { d.min(self.far.last().copied().unwrap_or(0.0) - d).max(0.0) } else { d }
    }

    /// The box round the curves from place `a` to place `b`, whole.
    fn round_curves(&self, (a, b): (f64, f64)) -> Hull {
        let n = self.curves.len().max(1) as i64;
        let (first, last) = (a.floor() as i64, (b.ceil() as i64).max(a.floor() as i64 + 1));
        (first..last.min(first + n + 1))
            .filter_map(|k| self.curves.get(k.rem_euclid(n) as usize))
            .fold(NO_HULL, |h, s| both(h, hull_of(&s.c)))
    }

    /// The pieces places `at` (sorted) cut it into, each from one place to the next.
    fn pieces(&self, at: &[f64]) -> Vec<(f64, f64)> {
        let n = self.end();
        let mut ends: Vec<f64> = Vec::with_capacity(at.len() + 2);
        if self.closed {
            let Some(&first) = at.first() else { return vec![(0.0, n)] };
            ends.extend_from_slice(at);
            ends.push(first + n);
        } else {
            ends.push(0.0);
            ends.extend_from_slice(at);
            ends.push(n);
        }
        ends.windows(2).filter_map(|w| if let &[a, b] = w { Some((a, b)) } else { None }).collect()
    }
}

/// A box of the grid's cells: its first and last column and row.
#[derive(Clone, Copy)]
struct Span {
    x: (usize, usize),
    y: (usize, usize),
}

impl Span {
    fn cells(self, cols: usize) -> impl Iterator<Item = usize> {
        (self.y.0..=self.y.1).flat_map(move |y| (self.x.0..=self.x.1).map(move |x| y * cols + x))
    }
}

/// Bits of runs by where they lie: each in every cell its box touches.
struct Grid {
    left: f64,
    top: f64,
    cell: f64,
    cols: usize,
    rows: usize,
    /// Where each cell's bits start in `held` (and where the last ends).
    starts: Vec<usize>,
    held: Vec<usize>,
    /// Each bit's run and number in it.
    bits: Vec<(usize, usize)>,
    /// The asking that last gave each bit, so that none is given twice.
    given: Vec<u32>,
    asked: u32,
}

impl Grid {
    fn new(runs: &[Run]) -> Grid {
        let hull = runs.iter().filter(|r| !r.bits.is_empty()).fold(NO_HULL, |h, r| both(h, r.hull));
        let side = (hull[2] - hull[0]).max(hull[3] - hull[1]).max(0.0);
        let cell = BIT.max(side / (CELLS - 1) as f64);
        let count = |from: f64, to: f64| if to >= from { ((to - from) / cell) as usize + 1 } else { 0 };
        let mut g = Grid {
            left: hull[0],
            top: hull[1],
            cell,
            cols: count(hull[0], hull[2]).min(CELLS),
            rows: count(hull[1], hull[3]).min(CELLS),
            starts: Vec::new(),
            held: Vec::new(),
            bits: Vec::new(),
            given: Vec::new(),
            asked: 0,
        };
        let cells = g.cols * g.rows;
        g.starts = vec![0; cells + 1];
        let spans: Vec<Span> = runs.iter().flat_map(|r| &r.bits).filter_map(|b| g.span(&b.hull)).collect();
        g.bits = runs.iter().enumerate().flat_map(|(r, run)| (0..run.bits.len()).map(move |i| (r, i))).collect();
        g.given = vec![0; g.bits.len()];
        // how many each cell holds, then where each cell's start, then the bits put there
        for span in &spans {
            for k in span.cells(g.cols) {
                if let Some(s) = g.starts.get_mut(k + 1) {
                    *s += 1;
                }
            }
        }
        let mut sum = 0;
        for s in &mut g.starts {
            sum += *s;
            *s = sum;
        }
        let mut next = g.starts.clone();
        g.held = vec![0; sum];
        for (id, span) in spans.iter().enumerate() {
            for k in span.cells(g.cols) {
                if let Some(at) = next.get_mut(k) {
                    if let Some(slot) = g.held.get_mut(*at) {
                        *slot = id;
                    }
                    *at += 1;
                }
            }
        }
        g
    }

    /// The cells a box touches (those at the edge for one past it); none in an empty grid.
    fn span(&self, h: &Hull) -> Option<Span> {
        let cell = |v: f64, from: f64, count: usize| {
            Some((((v - from) / self.cell).floor().max(0.0) as usize).min(count.checked_sub(1)?))
        };
        Some(Span {
            x: (cell(h[0] - TOUCH, self.left, self.cols)?, cell(h[2] + TOUCH, self.left, self.cols)?),
            y: (cell(h[1] - TOUCH, self.top, self.rows)?, cell(h[3] + TOUCH, self.top, self.rows)?),
        })
    }

    /// The bits in the cells box `h` touches, each once: its run and number.
    fn near(&mut self, h: &Hull) -> Vec<(usize, usize)> {
        self.asked = self.asked.wrapping_add(1);
        let mut out = Vec::new();
        let Some(span) = self.span(h) else { return out };
        for k in span.cells(self.cols) {
            let (Some(&a), Some(&b)) = (self.starts.get(k), self.starts.get(k + 1)) else { continue };
            for &id in self.held.get(a..b).unwrap_or_default() {
                let (Some(g), Some(&bit)) = (self.given.get_mut(id), self.bits.get(id)) else { continue };
                if *g != self.asked {
                    *g = self.asked;
                    out.push(bit);
                }
            }
        }
        out
    }
}

/// Part of a curve looked at while two are compared.
#[derive(Clone, Copy)]
struct Part {
    c: [P; 4],
    t0: f64,
    t1: f64,
}

impl Part {
    fn halves(&self) -> (Part, Part) {
        let (l, r) = halves(&self.c);
        let m = 0.5 * (self.t0 + self.t1);
        (Part { c: l, t0: self.t0, t1: m }, Part { c: r, t0: m, t1: self.t1 })
    }

    fn along(&self, s: f64) -> f64 {
        self.t0 + (self.t1 - self.t0) * s
    }
}

/// Whether `b`'s points all lie on one side of `a`'s, farther than a touch, across `a`'s chord.
fn aside(a: &[P; 4], b: &[P; 4]) -> bool {
    let d = a[3] - a[0];
    let len = d.dot(d).sqrt();
    if len < 1e-9 {
        return false;
    }
    let n = P { x: -d.y / len, y: d.x / len };
    let span = |c: &[P; 4]| {
        c.iter().map(|p| n.dot(*p - a[0])).fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(v), h.max(v)))
    };
    let ((a0, a1), (b0, b1)) = (span(a), span(b));
    b0 > a1 + TOUCH || a0 > b1 + TOUCH
}

/// The part of the piece from `a0` to `a1` (0..1 along it) within `r` of the piece from `b0` to
/// `b1`.
fn within(a0: P, a1: P, b0: P, b1: P, r: f64) -> Option<(f64, f64)> {
    let d = a1 - a0;
    let len2 = d.dot(d);
    let e = b1 - b0;
    let side = e.dot(e).sqrt();
    if len2 < 1e-24 {
        let t = if side > 0.0 { ((a0 - b0).dot(e) / (side * side)).clamp(0.0, 1.0) } else { 0.0 };
        return (b0.lerp(b1, t).dist(a0) <= r).then_some((0.0, 1.0));
    }
    let mut got: Option<(f64, f64)> = None;
    let mut take = |from: f64, to: f64| {
        let (from, to) = (from.max(0.0), to.min(1.0));
        if from <= to {
            got = Some(got.map_or((from, to), |(a, b)| (a.min(from), b.max(to))));
        }
    };
    // round each end of the other piece, then beside it
    for c in [b0, b1] {
        let w = a0 - c;
        let (half, rest) = (w.dot(d) / len2, (w.dot(w) - r * r) / len2);
        let root = half * half - rest;
        if root >= 0.0 {
            take(-half - root.sqrt(), -half + root.sqrt());
        }
    }
    if side > 1e-12 {
        let u = e * (1.0 / side);
        let n = P { x: -u.y, y: u.x };
        let (mut from, mut to) = (0.0f64, 1.0f64);
        for (axis, least, most) in [(u, 0.0, side), (n, -r, r)] {
            let (at, by) = ((a0 - b0).dot(axis), d.dot(axis));
            if by.abs() < 1e-300 {
                if at < least || at > most {
                    (from, to) = (1.0, 0.0);
                }
                continue;
            }
            let (p, q) = ((least - at) / by, (most - at) / by);
            (from, to) = (from.max(p.min(q)), to.min(p.max(q)));
        }
        take(from, to);
    }
    got
}

/// Where the piece from `a0` to `a1` crosses the one from `b0` to `b1` (0..1 along each).
fn crossing(a0: P, a1: P, b0: P, b1: P) -> Option<(f64, f64)> {
    let (da, db) = (a1 - a0, b1 - b0);
    let d = cross(da, db);
    let scale = (da.dot(da) * db.dot(db)).sqrt();
    if scale <= 0.0 || d.abs() <= 1e-12 * scale {
        return None;
    }
    let w = b0 - a0;
    let (s, t) = (cross(w, db) / d, cross(w, da) / d);
    const EDGE: f64 = 1e-9;
    let on = |v: f64| (-EDGE..=1.0 + EDGE).contains(&v);
    (on(s) && on(t)).then(|| (s.clamp(0.0, 1.0), t.clamp(0.0, 1.0)))
}

/// A stretch of curve `a` within a touch of curve `b` (places along `a`'s curve), and where they
/// cross in it (places along both).
struct Near {
    from: f64,
    to: f64,
    cross: Option<(f64, f64)>,
}

/// Every stretch of `a` near `b`, halving them until each is as good as straight.
fn near(a: &Part, b: &Part, depth: u32, out: &mut Vec<Near>) {
    if !meet_hulls(&hull_of(&a.c), &hull_of(&b.c)) || aside(&a.c, &b.c) || aside(&b.c, &a.c) {
        return;
    }
    let (sa, sb) = (stray(&a.c), stray(&b.c));
    if (sa <= FLAT && sb <= FLAT) || depth >= DEEPEST {
        let [a0, _, _, a1] = a.c;
        let [b0, _, _, b1] = b.c;
        if let Some((from, to)) = within(a0, a1, b0, b1, TOUCH) {
            let cross = crossing(a0, a1, b0, b1).map(|(s, t)| (a.along(s), b.along(t)));
            out.push(Near { from: a.along(from), to: a.along(to), cross });
        }
        return;
    }
    if sa >= sb {
        let (l, r) = a.halves();
        near(&l, b, depth + 1, out);
        near(&r, b, depth + 1, out);
    } else {
        let (l, r) = b.halves();
        near(a, &l, depth + 1, out);
        near(a, &r, depth + 1, out);
    }
}

/// The way curve `s` goes at `t`.
fn slope(s: &Seg, t: f64) -> P {
    let [p0, p1, p2, p3] = s.c;
    if s.straight {
        return p3 - p0;
    }
    let u = 1.0 - t;
    ((p1 - p0) * (u * u) + (p2 - p1) * (2.0 * u * t) + (p3 - p2) * (t * t)) * 3.0
}

/// A crossing of curves `a` and `b` found near `ta` and `tb`, settled to where they truly cross.
fn settled(a: &Seg, ta: f64, b: &Seg, tb: f64) -> (f64, f64) {
    let (mut t, mut u) = (ta, tb);
    for _ in 0..6 {
        let gap = b.at(u) - a.at(t);
        let (da, db) = (slope(a, t), slope(b, u));
        let d = cross(da, db);
        if d.abs() <= 1e-9 * (da.dot(da) * db.dot(db)).sqrt() {
            break;
        }
        t = (t + cross(gap, db) / d).clamp(0.0, 1.0);
        u = (u + cross(gap, da) / d).clamp(0.0, 1.0);
    }
    let better = a.at(t).dist(b.at(u)) <= a.at(ta).dist(b.at(tb)) && a.at(t).dist(a.at(ta)) <= 4.0 * TOUCH;
    if better { (t, u) } else { (ta, tb) }
}

/// A stretch of a run within a touch of run `with` (places along the run), and the first and the
/// last place in it where the two cross.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Meet {
    with: usize,
    from: f64,
    to: f64,
    cross: Option<(f64, f64)>,
}

impl Meet {
    /// The same one on a closed run, `by` places on.
    fn on(self, by: f64) -> Meet {
        Meet { from: self.from + by, to: self.to + by, cross: self.cross.map(|(a, b)| (a + by, b + by)), ..self }
    }

    /// Where the line is cut for it, as its first and its last such place: where the two cross, the
    /// middle of a touch, the ends of a stretch they share.
    fn places(&self, run: &Run) -> (f64, f64) {
        let long = run.way(self.to) - run.way(self.from) > LONGEST_TOUCH;
        match self.cross {
            Some(c) if !long => c,
            _ if long => (self.from, self.to),
            _ => {
                let m = 0.5 * (self.from + self.to);
                (m, m)
            }
        }
    }
}

/// Adds `m` to `list` (those with each run in order), made one with the last with the same run where
/// they go on.
fn add(list: &mut Vec<Meet>, m: Meet) {
    match list.iter_mut().rev().find(|l| l.with == m.with) {
        Some(last) if m.from <= last.to + 1e-9 => {
            last.to = last.to.max(m.to);
            last.cross = match (last.cross, m.cross) {
                (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
                (a, b) => a.or(b),
            };
        }
        _ => list.push(m),
    }
}

/// The runs lines are looked at among.
struct Field<'a> {
    runs: &'a [Run],
    grid: Grid,
}

impl<'a> Field<'a> {
    fn new(runs: &'a [Run]) -> Field<'a> {
        Field { runs, grid: Grid::new(runs) }
    }

    /// Where bit `i` of `run` (number `own` of the field's own, if it is one) meets the field's
    /// runs, itself too where it crosses itself or ends on itself.
    fn meets(&mut self, run: &Run, own: Option<usize>, i: usize) -> Vec<Meet> {
        let Some(bit) = run.bits.get(i) else { return Vec::new() };
        let Some(curve) = run.curves.get(bit.curve) else { return Vec::new() };
        let part = Part { c: bit.c, t0: bit.t0, t1: bit.t1 };
        let base = bit.curve as f64;
        let mut list: Vec<Meet> = Vec::new();
        let mut found = Vec::new();
        for (r, j) in self.grid.near(&bit.hull) {
            let itself = own == Some(r);
            if itself && j == i {
                continue;
            }
            let Some(other) = self.runs.get(r) else { continue };
            let Some(o) = other.bits.get(j).filter(|o| meet_hulls(&bit.hull, &o.hull)) else { continue };
            let Some(other_curve) = other.curves.get(o.curve) else { continue };
            found.clear();
            near(&part, &Part { c: o.c, t0: o.t0, t1: o.t1 }, 0, &mut found);
            for n in &found {
                let c = n.cross.map(|(t, u)| settled(curve, t, other_curve, u));
                if itself {
                    // only a true crossing, and only of two places apart along it (two bits next to
                    // each other always touch)
                    if let Some((t, u)) = c
                        && run.between(base + t, o.curve as f64 + u) > TINY_LOOP
                    {
                        list.push(Meet { with: r, from: base + t, to: base + t, cross: Some((base + t, base + t)) });
                    }
                    continue;
                }
                let at = c.map(|(t, _)| base + t);
                let (from, to) = (base + n.from, base + n.to);
                list.push(Meet {
                    with: r,
                    from: at.map_or(from, |g| g.min(from)),
                    to: at.map_or(to, |g| g.max(to)),
                    cross: at.map(|g| (g, g)),
                });
            }
        }
        if let Some(own) = own.filter(|_| !run.closed) {
            // its own ends lying on it
            for (g, p) in [(0.0, run.curves.first().map(Seg::start)), (run.end(), run.curves.last().map(Seg::end))] {
                let Some(p) = p else { continue };
                if !meet_hulls(&bit.hull, &[p.x, p.y, p.x, p.y]) {
                    continue;
                }
                found.clear();
                near(&part, &Part { c: [p; 4], t0: 0.0, t1: 0.0 }, 0, &mut found);
                for n in &found {
                    let at = base + 0.5 * (n.from + n.to);
                    if run.between(at, g) > TINY_LOOP {
                        list.push(Meet { with: own, from: at, to: at, cross: Some((at, at)) });
                    }
                }
            }
        }
        list.sort_by(|a, b| a.from.total_cmp(&b.from));
        let mut out = Vec::with_capacity(list.len());
        for m in list {
            add(&mut out, m);
        }
        out
    }
}

/// A run being looked along for its meetings, each bit's kept once found.
struct Walk<'f, 'a, 'r> {
    field: &'f mut Field<'a>,
    run: &'r Run,
    own: Option<usize>,
    known: Vec<Option<Vec<Meet>>>,
}

impl<'f, 'a, 'r> Walk<'f, 'a, 'r> {
    fn new(field: &'f mut Field<'a>, run: &'r Run, own: Option<usize>) -> Walk<'f, 'a, 'r> {
        Walk { known: vec![None; run.bits.len()], field, run, own }
    }

    /// The meetings in bits `first..=last` (a closed run's going on round), in order.
    fn meets(&mut self, first: i64, last: i64) -> Vec<Meet> {
        let m = self.run.bits.len() as i64;
        let mut out = Vec::new();
        if m == 0 {
            return out;
        }
        for i in first..=last {
            let (k, turns) = (i.rem_euclid(m) as usize, i.div_euclid(m) as f64 * self.run.end());
            if self.known.get(k).is_some_and(Option::is_none) {
                let found = self.field.meets(self.run, self.own, k);
                if let Some(slot) = self.known.get_mut(k) {
                    *slot = Some(found);
                }
            }
            for m in self.known.get(k).and_then(Option::as_ref).into_iter().flatten() {
                add(&mut out, m.on(turns));
            }
        }
        out
    }

    /// Where bit `i` (a closed run's going on round) starts and ends.
    fn span(&self, i: i64) -> (f64, f64) {
        let m = (self.run.bits.len() as i64).max(1);
        let turns = i.div_euclid(m) as f64 * self.run.end();
        self.run.bits.get(i.rem_euclid(m) as usize).map_or((0.0, 0.0), |b| (b.from() + turns, b.to() + turns))
    }

    /// The bits round place `g`: the one it lies in, and how far on and back there are any.
    fn round(&self, g: f64) -> (i64, i64, i64) {
        let m = self.run.bits.len() as i64;
        let i = self.run.bit_at(g) as i64;
        if self.run.closed { (i, i - m, i + m) } else { (i, 0, m - 1) }
    }

    /// The nearest place past `g` the line is cut at; none before its end (or all the way round).
    fn after(&mut self, g: f64) -> Option<f64> {
        let (at, least, most) = self.round(g);
        let way = self.run.way(g);
        // (from far enough before it to see a touch it lies in whole)
        let mut first = at;
        while first > least && way - self.run.way(self.span(first).0) < 2.0 * LONGEST_TOUCH {
            first -= 1;
        }
        let mut reach = 1;
        loop {
            let last = (at + reach).min(most);
            let end = self.span(last).1;
            // the nearest place among the meetings seen whole, and where the first of those that go
            // on past what was looked at starts
            let (mut best, mut open) = (f64::INFINITY, f64::INFINITY);
            for m in self.meets(first, last) {
                if last < most && m.to >= end - 1e-9 {
                    open = open.min(m.from);
                    continue;
                }
                let (a, b) = m.places(self.run);
                for p in [a, b].into_iter().filter(|p| self.run.way(*p) - way > AT) {
                    best = best.min(p);
                }
            }
            if best < open {
                return Some(best);
            }
            if last == most {
                return None;
            }
            reach *= 2;
        }
    }

    /// The nearest place before `g` the line is cut at; none after its start (or all the way round).
    fn before(&mut self, g: f64) -> Option<f64> {
        let (at, least, most) = self.round(g);
        let way = self.run.way(g);
        let mut last = at;
        while last < most && self.run.way(self.span(last).1) - way < 2.0 * LONGEST_TOUCH {
            last += 1;
        }
        let mut reach = 1;
        loop {
            let first = (at - reach).max(least);
            let start = self.span(first).0;
            let (mut best, mut open) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
            for m in self.meets(first, last) {
                if first > least && m.from <= start + 1e-9 {
                    open = open.max(m.to);
                    continue;
                }
                let (a, b) = m.places(self.run);
                for p in [a, b].into_iter().filter(|p| way - self.run.way(*p) > AT) {
                    best = best.max(p);
                }
            }
            if best > open {
                return Some(best);
            }
            if first == least {
                return None;
            }
            reach *= 2;
        }
    }

    /// Every place the line is cut at, in order (an open run's own ends left out).
    fn all(&mut self) -> Vec<f64> {
        let m = self.run.bits.len() as i64;
        let (n, run) = (self.run.end(), self.run);
        let mut found: Vec<f64> = Vec::new();
        for m in self.meets(0, m - 1) {
            let (a, b) = m.places(run);
            found.extend([a, b]);
        }
        found.sort_by(f64::total_cmp);
        let mut out: Vec<f64> = Vec::with_capacity(found.len());
        for p in found {
            let end = !run.closed && (run.way(p) <= SMALLEST || run.way(n) - run.way(p) <= SMALLEST);
            if !end && out.last().is_none_or(|&l| run.way(p) - run.way(l) > SMALLEST) {
                out.push(p);
            }
        }
        // (round a closed run the last may be the first again)
        if run.closed
            && out.len() > 1
            && out.first().zip(out.last()).is_some_and(|(&f, &l)| run.way(f + n) - run.way(l) <= SMALLEST)
        {
            out.pop();
        }
        out
    }
}

/// What is left of `run` with the stretches `gone` (from one place to another) taken out, as
/// stretches of its places; pieces too short to show as more than a dot left out.
fn left(run: &Run, gone: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let n = run.end();
    let (start, end, mut gone) = if run.closed {
        let Some(&(a, b)) = gone.first() else { return vec![(0.0, n)] };
        // from where the first ends round to where it starts, the others brought there (one of
        // them may lie across that place)
        let turned = gone.iter().skip(1).flat_map(|&(c, d)| {
            let by = ((b - c) / n).ceil() * n;
            [(c + by, d + by), (c + by - n, d + by - n)]
        });
        (b, a + n, turned.collect::<Vec<_>>())
    } else {
        (0.0, n, gone.to_vec())
    };
    gone.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut at = start;
    for (a, b) in gone.into_iter().chain(std::iter::once((end, end))) {
        let to = a.min(end);
        if to > at && run.way(to) - run.way(at) > SMALLEST {
            out.push((at, to));
        }
        at = at.max(b);
        if at >= end {
            break;
        }
    }
    out
}

/// An area the lines and edges of the shapes close in, as outlines filled by the even-odd rule, and
/// the filled items it is taken out of.
struct Face {
    loops: Vec<Vec<Vec2>>,
    items: Vec<usize>,
}

fn flat(item: &Item) -> Vec<Vec<Vec2>> {
    let runs: Vec<Subpath> = item.runs.iter().map(|s| s.mapped(item.map)).collect();
    flatten_all(&runs, FACE_FLATNESS)
}

/// How far `at` is from the nearest of closed outlines `loops`.
fn off(loops: &[Vec<Vec2>], at: Vec2) -> f32 {
    loops.iter().map(|l| distance_to_run(l, true, at)).fold(f32::MAX, f32::min)
}

/// Whether the piece of `run` from `a` to `b` lies along one of `loops`.
fn lies_along(run: &Run, (a, b): (f64, f64), loops: &[Vec<Vec2>]) -> bool {
    [0.25, 0.5, 0.75]
        .into_iter()
        .all(|k| point_at(&run.curves, a + (b - a) * k).is_some_and(|p| off(loops, p.vec()) <= ON_EDGE))
}

/// The closed in areas of filled shapes swipe `path` goes over: at each stretch of it between the
/// lines and edges it meets (where it starts and ends too), the area round it of the top filled
/// shape there.
fn faces(items: &[Item], field: &mut Field, path: &Run) -> Vec<Face> {
    let runs = field.runs;
    let places = Walk::new(field, path, None).all();
    let mut spots: Vec<f64> = vec![0.0];
    spots.extend(places.windows(2).filter_map(|w| if let &[a, b] = w { Some(0.5 * (a + b)) } else { None }));
    spots.push(path.end());
    let mut outlines: BTreeMap<usize, Vec<Vec<Vec2>>> = BTreeMap::new();
    for (i, item) in items.iter().enumerate() {
        if item.filled && runs.iter().any(|r| r.item == i && meet_hulls(&r.hull, &path.hull)) {
            outlines.insert(i, flat(item));
        }
    }
    // each shape's area cut along every line and edge over it, once
    let mut cut: BTreeMap<usize, Vec<Vec<Vec<Vec2>>>> = BTreeMap::new();
    let mut out: Vec<Face> = Vec::new();
    for g in spots {
        let Some(p) = point_at(&path.curves, g).map(P::vec) else { continue };
        if out.iter().any(|f| even_odd_inside(&f.loops, p)) {
            continue;
        }
        let over: Vec<usize> = outlines.iter().filter(|(_, o)| even_odd_inside(o, p)).map(|(i, _)| *i).collect();
        let Some(&top) = over.last() else { continue };
        if items.get(top).is_none_or(|t| !t.trims) {
            continue;
        }
        let pieces = cut.entry(top).or_insert_with(|| {
            let hull = runs.iter().filter(|r| r.item == top).fold(NO_HULL, |h, r| both(h, r.hull));
            let mut lines: Vec<Vec<[f32; 2]>> = Vec::new();
            for r in runs.iter().filter(|r| r.item != top && meet_hulls(&r.hull, &hull)) {
                let Some((item, sub)) = items.get(r.item).and_then(|t| Some((t, t.runs.get(r.sub)?))) else { continue };
                let mut line: Vec<[f32; 2]> =
                    sub.mapped(item.map).flatten(FACE_FLATNESS).iter().map(|p| [p.x, p.y]).collect();
                if r.closed {
                    line.extend(line.first().copied());
                }
                lines.push(line);
            }
            let area: Vec<Vec<[f32; 2]>> =
                outlines.get(&top).into_iter().flatten().map(|o| o.iter().map(|p| [p.x, p.y]).collect()).collect();
            let shapes = if lines.is_empty() {
                // (nothing over it: all of it)
                vec![area]
            } else {
                area.slice_by(&lines, Rule::EvenOdd)
            };
            shapes
                .into_iter()
                .map(|s| s.into_iter().map(|l| l.into_iter().map(|[x, y]| Vec2::new(x, y)).collect()).collect())
                .collect()
        });
        if let Some(loops) = pieces.iter().find(|l| even_odd_inside(l, p)) {
            let items = over.into_iter().filter(|i| items.get(*i).is_some_and(|t| t.trims)).collect();
            out.push(Face { loops: loops.clone(), items });
        }
    }
    out
}

/// The area closed outlines fill by the even-odd rule.
fn area(loops: &[Vec<Vec2>]) -> f64 {
    let pieces = boolean::union(loops, FillRule::EvenOdd);
    pieces.iter().flatten().map(|l| f64::from(signed_area(l))).sum::<f64>().abs()
}

/// Filled item number `i` without the areas `gone`: its own edge where it stays, closed along the
/// lines and edges of the others that bound what went, all of them keeping their curves. Where that
/// can't be put together for sure, the same area with straight pieces.
fn without(items: &[Item], i: usize, field: &mut Field, gone: &[&Face]) -> Option<Vec<Subpath>> {
    let item = items.get(i)?;
    let back = Map::of(item.map).inverse()?;
    let runs = field.runs;
    let own = flat(item);
    let mut pieces: Vec<(Vec<Seg>, bool)> = Vec::new();
    for (r, run) in runs.iter().enumerate().filter(|(_, r)| r.item == i) {
        let sub = filled_segs(item.runs.get(run.sub)?);
        let places = Walk::new(field, run, Some(r)).all();
        for (a, b) in run.pieces(&places) {
            if !gone.iter().any(|f| lies_along(run, (a, b), &f.loops)) {
                pieces.push((stretch(&sub, a, b), true));
            }
        }
    }
    let reach = gone.iter().flat_map(|f| f.loops.iter().flatten()).map(|p| P::of(*p)).collect::<Vec<_>>();
    let reach = hull_of(&reach);
    for (r, run) in runs.iter().enumerate().filter(|(_, r)| r.item != i && meet_hulls(&r.hull, &reach)) {
        let places = Walk::new(field, run, Some(r)).all();
        for (a, b) in run.pieces(&places) {
            // (an edge between two areas both gone is none)
            let sides = gone.iter().filter(|f| lies_along(run, (a, b), &f.loops)).count();
            if sides == 1 && !lies_along(run, (a, b), &own) {
                pieces.push((stretch(&run.curves, a, b).iter().map(|s| back.seg(s)).collect(), false));
            }
        }
    }
    let made = stitch(pieces);
    // checked against the same area cut as straight pieces
    let home = |l: &Vec<Vec2>| l.iter().map(|p| back.apply(P::of(*p)).vec()).collect::<Vec<Vec2>>();
    let taken: Vec<Vec<Vec2>> = gone.iter().flat_map(|f| f.loops.iter().map(home)).collect();
    let before: Vec<Vec<Vec2>> = flatten_all(item.runs, FACE_FLATNESS);
    let rest = boolean::outlines(&boolean::difference(&before, FillRule::EvenOdd, &taken));
    let round = |loops: &[Vec<Vec2>]| -> f64 {
        loops.iter().flat_map(|l| l.iter().zip(l.iter().cycle().skip(1))).map(|(a, b)| f64::from(a.distance(*b))).sum()
    };
    let (want, slack) = (area(&rest), 0.02 * round(&rest) + 0.05);
    if want <= slack.min(1.0) {
        return Some(Vec::new());
    }
    let got = area(&flatten_all(&made, FACE_FLATNESS));
    if (want - got).abs() <= slack {
        return Some(made);
    }
    Some(rest.iter().filter(|l| l.len() >= 3).map(|l| Subpath::polygon(l)).collect())
}

/// A run of an item and the stretches of it (from one place to another) a swipe takes.
struct Cut<'a> {
    run: &'a Run,
    taken: &'a [(f64, f64)],
}

/// What a swipe leaves of an item it took something of.
#[derive(Clone, Debug, PartialEq)]
pub struct Trimmed {
    /// Its number among the items.
    pub item: usize,
    /// The runs left of it, in its own space; none when all of it went.
    pub runs: Vec<Subpath>,
    /// The box (left, top, right, bottom, in the swipe's space) round the curves that went or were
    /// cut: the rest is the very same.
    pub within: [f32; 4],
}

/// What swipe `swipe` (an open run) leaves of `items` (the bottom one first), those it took
/// something of in their order.
pub fn trim(items: &[Item], swipe: &Subpath) -> Vec<Trimmed> {
    let swipe = Subpath { points: swipe.points.clone(), closed: false };
    let Some(mut path) = Run::new(0, 0, &swipe, false, Affine::IDENTITY) else { return Vec::new() };
    path.cut_into_bits();
    let mut runs: Vec<Run> = items
        .iter()
        .enumerate()
        .flat_map(|(i, t)| t.runs.iter().enumerate().filter_map(move |(k, s)| Run::new(i, k, s, t.filled, t.map)))
        .collect();
    let filled = |item: usize| items.get(item).is_some_and(|t| t.filled);
    // what the swipe crosses
    let mut hits: Vec<(usize, Vec<Meet>)> = Vec::new();
    let (mut over_fill, mut reach) = (false, NO_HULL);
    {
        let over = [path.clone()];
        let mut field = Field::new(&over);
        for (r, run) in runs.iter_mut().enumerate() {
            if !meet_hulls(&run.hull, &path.hull) || items.get(run.item).is_none_or(|t| !t.trims) {
                continue;
            }
            run.cut_into_bits();
            let mut list = Vec::new();
            for i in 0..run.bits.len() {
                if run.bits.get(i).is_some_and(|b| meet_hulls(&b.hull, &path.hull)) {
                    for m in field.meets(run, None, i) {
                        add(&mut list, m);
                    }
                }
            }
            if list.is_empty() {
                continue;
            }
            reach = both(reach, run.hull);
            if filled(run.item) {
                over_fill = true;
            } else {
                hits.push((r, list));
            }
        }
    }
    if hits.is_empty() && !over_fill {
        return Vec::new();
    }
    if over_fill {
        // the areas the swipe goes over are looked at whole
        reach = runs
            .iter()
            .filter(|r| filled(r.item) && meet_hulls(&r.hull, &path.hull))
            .fold(reach, |h, r| both(h, r.hull));
        reach = both(reach, path.hull);
    }
    for run in runs.iter_mut().filter(|r| meet_hulls(&r.hull, &reach)) {
        run.cut_into_bits();
    }
    let runs = runs;
    let mut field = Field::new(&runs);
    let mut gone: BTreeMap<usize, Vec<(f64, f64)>> = BTreeMap::new();
    for (r, list) in hits {
        let Some(run) = runs.get(r) else { continue };
        let n = run.end();
        let mut walk = Walk::new(&mut field, run, Some(r));
        let taken = gone.entry(r).or_default();
        for m in list {
            let (a, b) = m.places(run);
            // (a swipe back and forth over a piece it took already)
            if taken.iter().any(|&(from, to)| run.way(a) - run.way(from) > AT && run.way(to) - run.way(b) > AT) {
                continue;
            }
            let ends = (walk.before(a), walk.after(b));
            taken.push(match ends {
                (Some(from), Some(to)) if run.closed => (from, to.min(from + n)),
                _ if run.closed => (0.0, n),
                (from, to) => (from.unwrap_or(0.0), to.unwrap_or(n)),
            });
        }
    }
    let mut refilled: BTreeMap<usize, Vec<Subpath>> = BTreeMap::new();
    if over_fill {
        let faces = faces(items, &mut field, &path);
        for i in 0..items.len() {
            let of: Vec<&Face> = faces.iter().filter(|f| f.items.contains(&i)).collect();
            if !of.is_empty()
                && let Some(rest) = without(items, i, &mut field, &of)
            {
                refilled.insert(i, rest);
            }
        }
        // and the pieces of lines lying inside them
        for f in &faces {
            let reach = hull_of(&f.loops.iter().flatten().map(|p| P::of(*p)).collect::<Vec<_>>());
            for (r, run) in runs.iter().enumerate() {
                if filled(run.item) || !meet_hulls(&run.hull, &reach) || items.get(run.item).is_none_or(|t| !t.trims) {
                    continue;
                }
                let places = Walk::new(&mut field, run, Some(r)).all();
                for (a, b) in run.pieces(&places) {
                    let inside = point_at(&run.curves, 0.5 * (a + b))
                        .map(P::vec)
                        .is_some_and(|p| even_odd_inside(&f.loops, p) && off(&f.loops, p) > ON_EDGE);
                    if inside {
                        gone.entry(r).or_default().push((a, b));
                    }
                }
            }
        }
    }
    // what is left of each item
    let mut lines: BTreeMap<usize, Vec<Cut>> = BTreeMap::new();
    for (r, taken) in gone.iter().filter(|(_, taken)| !taken.is_empty()) {
        if let Some(run) = runs.get(*r) {
            lines.entry(run.item).or_default().push(Cut { run, taken });
        }
    }
    let within = |h: Hull| h.map(|v| v as f32);
    let mut out: Vec<Trimmed> = Vec::with_capacity(lines.len() + refilled.len());
    for (i, subs) in lines {
        let Some(item) = items.get(i) else { continue };
        let mut rest = Vec::with_capacity(item.runs.len());
        let mut hull = NO_HULL;
        for (k, sub) in item.runs.iter().enumerate() {
            let Some(Cut { run, taken }) = subs.iter().find(|c| c.run.sub == k) else {
                rest.push(sub.clone());
                continue;
            };
            hull = taken.iter().fold(hull, |h, t| both(h, run.round_curves(*t)));
            let own = segs(sub, sub.closed);
            rest.extend(left(run, taken).into_iter().map(|(a, b)| open_run(&stretch(&own, a, b))));
        }
        out.push(Trimmed { item: i, runs: rest, within: within(hull) });
    }
    for (i, rest) in refilled {
        let hull = runs.iter().filter(|r| r.item == i).fold(NO_HULL, |h, r| both(h, r.hull));
        out.push(Trimmed { item: i, runs: rest, within: within(hull) });
    }
    out.sort_by_key(|t| t.item);
    out
}

/// Trims the layer's shapes along `swipe` (canvas pixels; see [`trim`]), those left with nothing
/// gone: where its picture may have changed, none when nothing did.
pub fn trim_art(art: &mut VectorArt, swipe: &Subpath) -> Option<IRect> {
    let of: Vec<(usize, Item)> = art
        .shapes
        .iter()
        .enumerate()
        .filter_map(|(i, s)| Some((i, Item::of(s, &s.subpaths, Affine::IDENTITY, true)?)))
        .collect();
    let items: Vec<Item> = of.iter().map(|(_, t)| *t).collect();
    let numbers: Vec<usize> = of.iter().map(|(i, _)| *i).collect();
    let trimmed: Vec<(usize, Trimmed)> =
        trim(&items, swipe).into_iter().filter_map(|t| Some((*numbers.get(t.item)?, t))).collect();
    let mut changed: Option<IRect> = None;
    // (the last first: one left with nothing goes, and those before it keep their numbers)
    for (i, t) in trimmed.into_iter().rev() {
        let Some(s) = art.shapes.get_mut(i) else { continue };
        // (as far round its curves as the shape's width may reach)
        let all = s.bounds();
        let pad = if s.has_stroke() { s.stroke_width * 2.0 + 2.0 } else { 2.0 };
        let [x0, y0, x1, y1] = t.within;
        let side = |v: f32| v.clamp(-1.0e9, 1.0e9) as i32;
        let here = IRect::new(
            side((x0 - pad).floor()),
            side((y0 - pad).floor()),
            side((x1 + pad).ceil()),
            side((y1 + pad).ceil()),
        );
        changed = Some(changed.unwrap_or(IRect::EMPTY).union(here.intersect(all)));
        if t.runs.is_empty() {
            art.shapes.remove(i);
        } else {
            s.subpaths = t.runs;
        }
    }
    changed
}

#[cfg(test)]
#[path = "trim/tests.rs"]
mod tests;
