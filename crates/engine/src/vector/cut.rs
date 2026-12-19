//! Cutting paths along a selection, as the transform tool does with a selection over a path
//! layer: each run split where it crosses the selection's outline into the part inside and the
//! part outside, its curves kept as curves (cut exactly where they cross, never made straight).
//! A run that isn't filled is cut along its line, into open pieces; a filled one as an area, into
//! closed pieces made of its own curves and the selection's outline. Also the box round runs'
//! curves (their extremes, not their points), and runs bent point by point (a perspective or a
//! warp), each handle by where its end goes.
//!
//! The work is done in doubles, in the space the runs are in (the selection's outline is carried
//! there first).

use std::ops::{Add, Mul, Sub};

use super::boolean;
use super::path::{PathPoint, Subpath};
use super::scan::FillRule;
use crate::geom::{Affine, Vec2};
use crate::selection::Selection;

/// Two crossings closer than this (the runs' units) are one.
const SAME: f64 = 1e-3;
/// Pieces' ends this close meet when filled pieces are joined into closed runs.
const MEET: f64 = 1e-2;
/// How finely a filled path is made straight for telling what lies inside it.
const INSIDE_FLATNESS: f32 = 0.05;
/// Bisection steps finding where a curve crosses a line.
const STEPS: usize = 60;

/// A point in doubles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct P {
    pub x: f64,
    pub y: f64,
}

impl P {
    pub fn of(v: Vec2) -> P {
        P { x: f64::from(v.x), y: f64::from(v.y) }
    }

    pub fn vec(self) -> Vec2 {
        Vec2::new(self.x as f32, self.y as f32)
    }

    pub fn dot(self, o: P) -> f64 {
        self.x * o.x + self.y * o.y
    }

    pub fn dist(self, o: P) -> f64 {
        ((self.x - o.x).powi(2) + (self.y - o.y).powi(2)).sqrt()
    }

    pub fn lerp(self, o: P, t: f64) -> P {
        self + (o - self) * t
    }
}

impl Add for P {
    type Output = P;
    fn add(self, o: P) -> P {
        P { x: self.x + o.x, y: self.y + o.y }
    }
}

impl Sub for P {
    type Output = P;
    fn sub(self, o: P) -> P {
        P { x: self.x - o.x, y: self.y - o.y }
    }
}

impl Mul<f64> for P {
    type Output = P;
    fn mul(self, k: f64) -> P {
        P { x: self.x * k, y: self.y * k }
    }
}

/// One piece of a run: a cubic curve, or a straight line (its handles then at its ends, and
/// its points along it in proportion).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Seg {
    pub c: [P; 4],
    pub straight: bool,
}

impl Seg {
    fn line(a: P, b: P) -> Seg {
        Seg { c: [a, a, b, b], straight: true }
    }

    pub fn start(&self) -> P {
        self.c[0]
    }

    pub fn end(&self) -> P {
        self.c[3]
    }

    pub fn at(&self, t: f64) -> P {
        let [p0, p1, p2, p3] = self.c;
        if self.straight {
            return p0.lerp(p3, t);
        }
        let u = 1.0 - t;
        p0 * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + p3 * (t * t * t)
    }

    /// The part from `t0` to `t1`.
    pub fn part(&self, t0: f64, t1: f64) -> Seg {
        if self.straight {
            return Seg::line(self.at(t0), self.at(t1));
        }
        // the part up to t1, then that part's part from t0 / t1
        let right_of = |c: [P; 4], t: f64| {
            let [p0, p1, p2, p3] = c;
            let (q0, q1, q2) = (p0.lerp(p1, t), p1.lerp(p2, t), p2.lerp(p3, t));
            let (r0, r1) = (q0.lerp(q1, t), q1.lerp(q2, t));
            let s = r0.lerp(r1, t);
            ([p0, q0, r0, s], [s, r1, q2, p3])
        };
        let (left, _) = right_of(self.c, t1);
        let c = if t1 > 1e-12 && t0 > 1e-12 { right_of(left, t0 / t1).1 } else { left };
        Seg { c, straight: false }
    }

    fn reversed(&self) -> Seg {
        let [a, b, c, d] = self.c;
        Seg { c: [d, c, b, a], straight: self.straight }
    }

    /// The box round its control points.
    fn hull(&self) -> [f64; 4] {
        let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for p in self.c {
            b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
        }
        b
    }

    /// Its curve's polynomial along `n` from `a`, lowest power first: n · (B(t) − a).
    fn along(&self, n: P, a: P) -> [f64; 4] {
        let [p0, p1, p2, p3] = self.c;
        if self.straight {
            return [n.dot(p0 - a), n.dot(p3 - p0), 0.0, 0.0];
        }
        let k1 = (p1 - p0) * 3.0;
        let k2 = (p0 - p1 * 2.0 + p2) * 3.0;
        let k3 = p3 - p0 + (p1 - p2) * 3.0;
        [n.dot(p0 - a), n.dot(k1), n.dot(k2), n.dot(k3)]
    }

    /// The curve's extremes across and down, with its ends.
    fn extremes(&self) -> Vec<P> {
        let mut out = vec![self.start(), self.end()];
        if self.straight {
            return out;
        }
        let [p0, p1, p2, p3] = self.c;
        // the derivative's roots, each way
        for axis in [0, 1] {
            let g = |p: P| if axis == 0 { p.x } else { p.y };
            let (a, b, c) = (g(p1) - g(p0), g(p2) - g(p1), g(p3) - g(p2));
            let (qa, qb, qc) = (a - 2.0 * b + c, 2.0 * (b - a), a);
            for t in quadratic(qa, qb, qc) {
                if t > 0.0 && t < 1.0 {
                    out.push(self.at(t));
                }
            }
        }
        out
    }
}

/// The roots of a·t² + b·t + c.
fn quadratic(a: f64, b: f64, c: f64) -> Vec<f64> {
    let scale = a.abs().max(b.abs()).max(c.abs());
    if scale == 0.0 || !scale.is_finite() {
        return Vec::new();
    }
    if a.abs() < 1e-12 * scale {
        return if b.abs() < 1e-12 * scale { Vec::new() } else { vec![-c / b] };
    }
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return Vec::new();
    }
    let r = disc.sqrt();
    vec![(-b - r) / (2.0 * a), (-b + r) / (2.0 * a)]
}

/// The roots in 0..=1 of the polynomial `k` (lowest power first, cubic at most): the interval cut
/// where it turns, then each part with a change of sign halved down to the root.
fn roots01(k: [f64; 4]) -> Vec<f64> {
    let [k0, k1, k2, k3] = k;
    let scale = k0.abs().max(k1.abs()).max(k2.abs()).max(k3.abs());
    // nothing, or the line itself (lying along the other): no crossing
    if !scale.is_finite() || scale <= 0.0 || (k1.abs() + k2.abs() + k3.abs()) < 1e-12 * scale {
        return Vec::new();
    }
    let f = |t: f64| ((k3 * t + k2) * t + k1) * t + k0;
    let mut cuts = vec![0.0];
    let mut turns: Vec<f64> = quadratic(3.0 * k3, 2.0 * k2, k1).into_iter().filter(|t| *t > 0.0 && *t < 1.0).collect();
    turns.sort_by(f64::total_cmp);
    cuts.extend(turns);
    cuts.push(1.0);
    let mut out: Vec<f64> = Vec::new();
    for w in cuts.windows(2) {
        let &[lo, hi] = w else { continue };
        let (flo, fhi) = (f(lo), f(hi));
        if flo == 0.0 {
            out.push(lo);
            continue;
        }
        if hi == 1.0 && fhi == 0.0 {
            out.push(hi);
            continue;
        }
        if flo.signum() == fhi.signum() {
            continue;
        }
        let (mut a, mut b) = (lo, hi);
        for _ in 0..STEPS {
            let m = 0.5 * (a + b);
            if f(m).signum() == flo.signum() {
                a = m;
            } else {
                b = m;
            }
        }
        out.push(0.5 * (a + b));
    }
    out.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
    out
}

/// Run `sub`'s pieces (a closed run's last back to its first when `closed`).
pub(super) fn segs(sub: &Subpath, closed: bool) -> Vec<Seg> {
    let n = sub.points.len();
    let pieces = if closed { n } else { n.saturating_sub(1) };
    (0..pieces)
        .filter_map(|i| {
            let a = sub.points.get(i)?;
            let b = sub.points.get((i + 1) % n)?;
            let straight = a.outward.is_none() && b.inward.is_none();
            let c = [a.at, a.outward.unwrap_or(a.at), b.inward.unwrap_or(b.at), b.at].map(P::of);
            Some(Seg { c, straight })
        })
        .collect()
}

/// Run `sub`'s pieces as a fill takes it: an open run closed by a straight piece.
pub(super) fn filled_segs(sub: &Subpath) -> Vec<Seg> {
    if sub.closed {
        return segs(sub, true);
    }
    let mut closed = sub.clone();
    if let Some(first) = closed.points.first_mut() {
        first.inward = None;
    }
    if let Some(last) = closed.points.last_mut() {
        last.outward = None;
    }
    closed.closed = true;
    segs(&closed, true)
}

/// Pieces back into an open run: a point at each piece's start and one at the last one's end,
/// each with the handles of the curves meeting there.
pub(super) fn open_run(pieces: &[Seg]) -> Subpath {
    let handle = |h: P, at: P| (h != at).then(|| h.vec());
    let mut points: Vec<PathPoint> = Vec::with_capacity(pieces.len() + 1);
    let mut inward: Option<Vec2> = None;
    for s in pieces {
        let [p0, p1, p2, p3] = s.c;
        let outward = if s.straight { None } else { handle(p1, p0) };
        points.push(PathPoint { at: p0.vec(), inward, outward });
        inward = if s.straight { None } else { handle(p2, p3) };
    }
    if let Some(last) = pieces.last() {
        points.push(PathPoint { at: last.end().vec(), inward, outward: None });
    }
    Subpath { points, closed: false }
}

/// Pieces joined end to start into a closed run.
fn closed_run(pieces: &[Seg]) -> Subpath {
    let handle = |h: P, at: P| (h != at).then(|| h.vec());
    let n = pieces.len();
    let points = (0..n)
        .filter_map(|j| {
            let s = pieces.get(j)?;
            let prev = pieces.get((j + n - 1) % n)?;
            let inward = if prev.straight { None } else { handle(prev.c[2], s.start()) };
            let outward = if s.straight { None } else { handle(s.c[1], s.start()) };
            Some(PathPoint { at: s.start().vec(), inward, outward })
        })
        .collect();
    Subpath { points, closed: true }
}

/// The part of pieces `segs` from place `g0` to `g1` (a piece's number and how far along it;
/// past the last piece going round again from the first).
pub(super) fn stretch(segs: &[Seg], g0: f64, g1: f64) -> Vec<Seg> {
    let n = segs.len();
    let mut out = Vec::new();
    if n == 0 {
        return out;
    }
    let mut g = g0;
    while g < g1 - 1e-12 {
        let k = g.floor();
        let end = (k + 1.0).min(g1);
        let (t0, t1) = (g - k, end - k);
        if let Some(s) = segs.get((k as usize) % n)
            && t1 - t0 > 1e-12
        {
            out.push(if t0 <= 0.0 && t1 >= 1.0 { *s } else { s.part(t0.max(0.0), t1.min(1.0)) });
        }
        g = end;
    }
    out
}

/// The point at place `g` of pieces `segs`.
pub(super) fn point_at(segs: &[Seg], g: f64) -> Option<P> {
    let n = segs.len();
    if n == 0 {
        return None;
    }
    let mut k = g.floor().max(0.0);
    let mut t = (g - k).clamp(0.0, 1.0);
    // a joint (or the end) as the end of the piece before it
    if t <= 0.0 && k >= 1.0 {
        k -= 1.0;
        t = 1.0;
    }
    segs.get((k as usize) % n).map(|s| s.at(t))
}

/// What a selection covers, as clean outlines (outer edges and holes) in some space: its areas
/// laid in their order, each adding to or taking from what the ones before it made. Inverting
/// is left to the caller (it swaps inside and outside).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Region {
    loops: Vec<Vec<P>>,
}

impl Region {
    /// Selection `sel`'s areas (canvas pixels) carried into another space by `map`.
    pub fn of(sel: &Selection, map: Affine) -> Region {
        let mut outlines: Vec<Vec<Vec2>> = Vec::new();
        for a in sel.areas.iter().filter(|a| !a.shape.is_degenerate()) {
            let outline: Vec<Vec2> = a.shape.outline().into_iter().map(|p| map.apply(p)).collect();
            // each area alone as the mask lays it (non-zero), its outer edges one way round
            let own = boolean::outlines(&boolean::union(&[outline], FillRule::NonZero));
            outlines = if a.additive {
                outlines.extend(own);
                boolean::outlines(&boolean::union(&outlines, FillRule::NonZero))
            } else {
                boolean::outlines(&boolean::difference(&outlines, FillRule::NonZero, &own))
            };
        }
        Region {
            loops: outlines
                .into_iter()
                .map(|o| o.into_iter().map(P::of).collect::<Vec<P>>())
                .filter(|o| o.len() >= 3)
                .collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.loops.is_empty()
    }

    /// Its outlines (each closed).
    pub fn outlines(&self) -> Vec<Vec<Vec2>> {
        self.loops.iter().map(|l| l.iter().map(|p| p.vec()).collect()).collect()
    }

    fn holds(&self, p: P) -> bool {
        even_odd(&self.loops, p)
    }

    /// Whether point `p` lies inside.
    pub fn contains(&self, p: Vec2) -> bool {
        self.holds(P::of(p))
    }

    /// Each outline as straight pieces.
    fn loop_segs(&self) -> Vec<Vec<Seg>> {
        self.loops
            .iter()
            .map(|l| {
                let n = l.len();
                (0..n).filter_map(|i| Some(Seg::line(*l.get(i)?, *l.get((i + 1) % n)?))).collect()
            })
            .collect()
    }

    /// The box round it.
    fn hull(&self) -> [f64; 4] {
        let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for p in self.loops.iter().flatten() {
            b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
        }
        b
    }
}

/// Whether `p` lies inside `loops` by the even-odd rule.
fn even_odd(loops: &[Vec<P>], p: P) -> bool {
    let mut inside = false;
    for l in loops {
        let n = l.len();
        for i in 0..n {
            let (Some(a), Some(b)) = (l.get(i), l.get((i + 1) % n)) else { continue };
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
                if p.x < x {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

fn overlap(a: [f64; 4], b: [f64; 4], grow: f64) -> bool {
    a[0] <= b[2] + grow && b[0] <= a[2] + grow && a[1] <= b[3] + grow && b[1] <= a[3] + grow
}

/// Where curve `s` crosses line `l` (both straight pieces): the places along each (0..=1).
fn crossings(s: &Seg, l: &Seg) -> Vec<(f64, f64)> {
    let (a, b) = (l.start(), l.end());
    let d = b - a;
    let len2 = d.dot(d);
    if !len2.is_finite() || len2 <= 0.0 {
        return Vec::new();
    }
    let n = P { x: -d.y, y: d.x };
    roots01(s.along(n, a))
        .into_iter()
        .filter_map(|t| {
            let u = (s.at(t) - a).dot(d) / len2;
            (-1e-9..=1.0 + 1e-9).contains(&u).then_some((t, u.clamp(0.0, 1.0)))
        })
        .collect()
}

/// A run's places sorted and those at one point made one (a closed run's last and first too).
fn tidy(mut gs: Vec<f64>, segs: &[Seg], closed: bool) -> Vec<f64> {
    gs.retain(|g| g.is_finite());
    gs.sort_by(f64::total_cmp);
    let at = |g: f64| point_at(segs, g);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9 || at(a).zip(at(b)).is_none_or(|(p, q)| p.dist(q) < SAME);
    let mut out: Vec<f64> = Vec::with_capacity(gs.len());
    for g in gs {
        if out.last().is_none_or(|&l| !near(l, g)) {
            out.push(g);
        }
    }
    if closed && out.len() >= 2 && out.first().zip(out.last()).is_some_and(|(&f, &l)| near(l, f)) {
        out.pop();
    }
    if !closed {
        // a crossing at an end cuts nothing off
        let n = segs.len() as f64;
        out.retain(|&g| !near(g, 0.0) && !near(g, n));
    }
    out
}

/// Run pieces `segs` cut at places `cuts` (sorted), each stretch sorted by `side` (true:
/// kept on the first side) and neighbours on one side joined: the stretches, each with its side;
/// none when the run isn't cut (then all of it is on `side` of a test point).
fn split_run(
    segs: &[Seg],
    closed: bool,
    cuts: &[f64],
    side: impl Fn(P) -> bool,
) -> Result<Vec<(Vec<Seg>, bool)>, bool> {
    let n = segs.len() as f64;
    let start = point_at(segs, 0.0);
    let Some(&first) = cuts.first() else {
        return Err(start.is_some_and(&side));
    };
    // the stretches between cuts, and the side of each
    let mut bounds: Vec<f64> = Vec::with_capacity(cuts.len() + 2);
    if closed {
        bounds.extend_from_slice(cuts);
        bounds.push(first + n);
    } else {
        bounds.push(0.0);
        bounds.extend_from_slice(cuts);
        bounds.push(n);
    }
    let count = bounds.len().saturating_sub(1);
    let sides: Vec<bool> = (0..count)
        .map(|k| {
            let (a, b) = (bounds.get(k).copied().unwrap_or(0.0), bounds.get(k + 1).copied().unwrap_or(n));
            // an open run's end stretches go by its ends, the others by their middles
            let probe = if !closed && k == 0 {
                point_at(segs, 0.0)
            } else if !closed && k + 1 == count {
                point_at(segs, n)
            } else {
                point_at(segs, 0.5 * (a + b))
            };
            probe.is_some_and(&side)
        })
        .collect();
    if sides.iter().all(|s| Some(s) == sides.first()) {
        return Err(sides.first().copied().unwrap_or(false));
    }
    // a closed run starts at a cut where the side changes
    let rotate =
        if closed { (0..count).find(|&k| sides.get(k) != sides.get((k + count - 1) % count)).unwrap_or(0) } else { 0 };
    let mut out: Vec<(f64, f64, bool)> = Vec::new();
    for j in 0..count {
        let k = (j + rotate) % count;
        let (Some(&a), Some(&b), Some(&s)) = (bounds.get(k), bounds.get(k + 1), sides.get(k)) else { continue };
        // carried on past the end once round
        let (a, b) = if closed && j + rotate >= count { (a + n, b + n) } else { (a, b) };
        match out.last_mut() {
            Some(last) if last.2 == s => last.1 = b,
            _ => out.push((a, b, s)),
        }
    }
    Ok(out.into_iter().map(|(a, b, s)| (stretch(segs, a, b), s)).collect())
}

/// How a run, or a layer's path, comes out of a cut.
#[derive(Clone, Debug, PartialEq)]
pub enum Split {
    /// All of it inside.
    Inside,
    /// All of it outside.
    Outside,
    /// Cut: what lies inside, and what lies outside.
    Both { inside: Vec<Subpath>, outside: Vec<Subpath> },
}

impl Split {
    /// `self` with inside and outside swapped (an inverted selection).
    pub fn swapped(self) -> Split {
        match self {
            Split::Inside => Split::Outside,
            Split::Outside => Split::Inside,
            Split::Both { inside, outside } => Split::Both { inside: outside, outside: inside },
        }
    }
}

/// Runs `runs` (not filled) cut along their lines where they cross `region`'s outline: each
/// stretch inside or outside an open run of its own (a run wholly on one side kept whole).
pub fn cut_lines(runs: &[Subpath], region: &Region) -> Split {
    let edges = region.loop_segs();
    let hull = region.hull();
    let (mut inside, mut outside) = (Vec::new(), Vec::new());
    let mut cut = false;
    for sub in runs {
        let segs = segs(sub, sub.closed);
        if segs.is_empty() {
            // a lone point: on the side it lies
            if sub.points.first().is_some_and(|q| region.contains(q.at)) {
                inside.push(sub.clone());
            } else {
                outside.push(sub.clone());
            }
            continue;
        }
        let mut gs = Vec::new();
        for (i, s) in segs.iter().enumerate() {
            if !overlap(s.hull(), hull, 0.0) {
                continue;
            }
            for e in edges.iter().flatten() {
                if overlap(s.hull(), e.hull(), 0.0) {
                    gs.extend(crossings(s, e).into_iter().map(|(t, _)| i as f64 + t));
                }
            }
        }
        let cuts = tidy(gs, &segs, sub.closed);
        match split_run(&segs, sub.closed, &cuts, |p| region.holds(p)) {
            Err(true) => inside.push(sub.clone()),
            Err(false) => outside.push(sub.clone()),
            Ok(stretches) => {
                cut = true;
                for (pieces, side) in stretches {
                    let run = open_run(&pieces);
                    if side { inside.push(run) } else { outside.push(run) }
                }
            }
        }
    }
    settle(runs, inside, outside, cut)
}

/// The two sides as a split: all on one side unless something was cut or the runs part ways.
fn settle(runs: &[Subpath], inside: Vec<Subpath>, outside: Vec<Subpath>, cut: bool) -> Split {
    if !cut && outside.is_empty() && inside.len() == runs.len() {
        Split::Inside
    } else if !cut && inside.is_empty() {
        Split::Outside
    } else {
        Split::Both { inside, outside }
    }
}

/// Filled runs `runs` (an open one closed by a straight piece, filled by the even-odd rule) cut
/// as an area by `region`: where they overlap, and what is left of them, each as closed runs of
/// their own curves and the region's outline.
pub fn cut_area(runs: &[Subpath], region: &Region) -> Split {
    // each run closed as the fill takes it
    let loops: Vec<Vec<Seg>> = runs.iter().filter(|s| s.points.len() >= 2).map(filled_segs).collect();
    let flat: Vec<Vec<P>> = runs
        .iter()
        .map(|s| s.flatten(INSIDE_FLATNESS).into_iter().map(P::of).collect::<Vec<P>>())
        .filter(|o| o.len() >= 3)
        .collect();
    let edges = region.loop_segs();
    let mut path_cuts: Vec<Vec<f64>> = vec![Vec::new(); loops.len()];
    let mut edge_cuts: Vec<Vec<f64>> = vec![Vec::new(); edges.len()];
    let hull = region.hull();
    for (i, l) in loops.iter().enumerate() {
        for (k, s) in l.iter().enumerate() {
            if !overlap(s.hull(), hull, 0.0) {
                continue;
            }
            for (j, e) in edges.iter().enumerate() {
                for (m, edge) in e.iter().enumerate() {
                    if !overlap(s.hull(), edge.hull(), 0.0) {
                        continue;
                    }
                    for (t, u) in crossings(s, edge) {
                        if let Some(c) = path_cuts.get_mut(i) {
                            c.push(k as f64 + t);
                        }
                        if let Some(c) = edge_cuts.get_mut(j) {
                            c.push(m as f64 + u);
                        }
                    }
                }
            }
        }
    }
    let mut ins: Vec<(Vec<Seg>, bool)> = Vec::new();
    let mut outs: Vec<(Vec<Seg>, bool)> = Vec::new();
    let mut whole_in: Vec<Vec<Seg>> = Vec::new();
    let mut whole_out: Vec<Vec<Seg>> = Vec::new();
    let mut cut = false;
    for (l, gs) in loops.iter().zip(path_cuts) {
        let cuts = tidy(gs, l, true);
        match split_run(l, true, &cuts, |p| region.holds(p)) {
            Err(true) => whole_in.push(l.clone()),
            Err(false) => whole_out.push(l.clone()),
            Ok(stretches) => {
                cut = true;
                for (pieces, side) in stretches {
                    if side { ins.push((pieces, true)) } else { outs.push((pieces, true)) }
                }
            }
        }
    }
    // the region's outline inside the area edges both sides
    let mut edge_pieces: Vec<Vec<Seg>> = Vec::new();
    for (e, gs) in edges.iter().zip(edge_cuts) {
        let cuts = tidy(gs, e, true);
        match split_run(e, true, &cuts, |p| even_odd(&flat, p)) {
            Err(true) => {
                cut = true;
                whole_in.push(e.clone());
                whole_out.push(e.clone());
            }
            Err(false) => {}
            Ok(stretches) => {
                edge_pieces.extend(stretches.into_iter().filter(|(_, side)| *side).map(|(p, _)| p));
            }
        }
    }
    if !cut && ins.is_empty() && outs.is_empty() {
        let all_in = whole_out.is_empty();
        let all_out = whole_in.is_empty();
        if all_in && !all_out {
            return Split::Inside;
        }
        if all_out {
            return Split::Outside;
        }
    }
    ins.extend(edge_pieces.iter().map(|p| (p.clone(), false)));
    outs.extend(edge_pieces.into_iter().map(|p| (p, false)));
    let mut inside: Vec<Subpath> = whole_in.iter().map(|l| closed_run(l)).collect();
    let mut outside: Vec<Subpath> = whole_out.iter().map(|l| closed_run(l)).collect();
    inside.extend(stitch(ins));
    outside.extend(stitch(outs));
    Split::Both { inside, outside }
}

/// Pieces (each the path's own, or the outline's) joined end to start into closed runs: each run
/// goes on from where it ends with the piece starting (or, turned round, ending) there, the
/// other kind first; a run that can't go on is closed where it is.
pub(super) fn stitch(mut pieces: Vec<(Vec<Seg>, bool)>) -> Vec<Subpath> {
    // the path's own pieces first, so each run starts on one
    pieces.sort_by_key(|(_, own)| !*own);
    let mut used = vec![false; pieces.len()];
    let mut out = Vec::new();
    for start in 0..pieces.len() {
        if used.get(start).copied().unwrap_or(true) {
            continue;
        }
        let Some((first, own)) = pieces.get(start) else { continue };
        if let Some(u) = used.get_mut(start) {
            *u = true;
        }
        let mut chain: Vec<Seg> = first.clone();
        let mut last_own = *own;
        let Some(begin) = chain.first().map(Seg::start) else { continue };
        while let Some(end) = chain.last().map(Seg::end) {
            if chain.len() > 1 && end.dist(begin) < MEET {
                break;
            }
            // the nearest free piece meeting the end, the other kind first
            let mut best: Option<(usize, bool, f64, bool)> = None;
            for (k, (p, kind)) in pieces.iter().enumerate() {
                if used.get(k).copied().unwrap_or(true) {
                    continue;
                }
                let (Some(s), Some(e)) = (p.first().map(Seg::start), p.last().map(Seg::end)) else { continue };
                for (d, turned) in [(s.dist(end), false), (e.dist(end), true)] {
                    if d >= MEET {
                        continue;
                    }
                    let other = *kind != last_own;
                    let better = match best {
                        None => true,
                        Some((_, _, bd, bo)) => (other && !bo) || (other == bo && d < bd),
                    };
                    if better {
                        best = Some((k, turned, d, other));
                    }
                }
            }
            let Some((k, turned, _, _)) = best else { break };
            if let Some(u) = used.get_mut(k) {
                *u = true;
            }
            let Some((p, kind)) = pieces.get(k) else { break };
            last_own = *kind;
            if turned {
                chain.extend(p.iter().rev().map(Seg::reversed));
            } else {
                chain.extend(p.iter().copied());
            }
        }
        if chain.is_empty() {
            continue;
        }
        out.push(closed_run(&chain));
    }
    out
}

/// Runs `runs` cut by `region`: as an area when `filled`, else along their lines; with the
/// selection `inverted`, inside and outside swapped.
pub fn cut(runs: &[Subpath], filled: bool, region: &Region, inverted: bool) -> Split {
    let split = if region.is_empty() {
        Split::Outside
    } else if filled {
        cut_area(runs, region)
    } else {
        cut_lines(runs, region)
    };
    if inverted { split.swapped() } else { split }
}

/// The box round runs `runs`' curves (their extremes, not their handles), `[x0, y0, x1, y1]`;
/// none for runs without points.
pub fn curve_bounds(runs: &[Subpath]) -> Option<[f32; 4]> {
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    let mut take = |p: P| b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
    for sub in runs {
        for q in &sub.points {
            take(P::of(q.at));
        }
        for s in segs(sub, sub.closed) {
            for p in s.extremes() {
                take(p);
            }
        }
    }
    b.iter().all(|v| v.is_finite()).then(|| b.map(|v| v as f32))
}

/// Runs `runs` with each point taken where `f` takes it, and each handle where `f` takes its end;
/// with `bend_lines` (a warp) a straight piece's ends first given handles at its thirds (⅔ of the
/// point and ⅓ of its neighbour), so the piece bends with what bends it.
pub fn bent(runs: &[Subpath], f: impl Fn(Vec2) -> Vec2, bend_lines: bool) -> Vec<Subpath> {
    runs.iter()
        .map(|sub| {
            let n = sub.points.len();
            let points = (0..n)
                .filter_map(|i| {
                    let q = sub.points.get(i)?;
                    let prev = if sub.closed || i > 0 { sub.points.get((i + n - 1) % n) } else { None };
                    let next = if sub.closed || i + 1 < n { sub.points.get((i + 1) % n) } else { None };
                    let at = f(q.at);
                    let end = |own: Option<Vec2>, other: Option<&PathPoint>, other_handle: Option<Vec2>| {
                        let e = match (own, other) {
                            (Some(h), _) => h,
                            (None, Some(o)) if bend_lines && other_handle.is_none() && n > 1 => {
                                q.at * (2.0 / 3.0) + o.at * (1.0 / 3.0)
                            }
                            _ => return None,
                        };
                        let m = f(e);
                        (m != at).then_some(m)
                    };
                    let inward = end(q.inward, prev, prev.and_then(|p| p.outward));
                    let outward = end(q.outward, next, next.and_then(|p| p.inward));
                    Some(PathPoint { at, inward, outward })
                })
                .collect();
            Subpath { points, closed: sub.closed }
        })
        .collect()
}

#[cfg(test)]
#[path = "cut/tests.rs"]
mod tests;
