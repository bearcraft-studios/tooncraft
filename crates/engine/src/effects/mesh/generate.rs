//! A mesh made by itself over what a picture shows ([`over`]).
//!
//! The picture's paint is looked at on a grid of cells fine enough for the spacing asked for, and
//! the mesh's outline drawn a little outside its edge (so the edge bends cleanly, the triangles at
//! it holding all of it): one outline round each part of the paint standing apart, and one round
//! each hole, but holes too small to bend by themselves, which are filled. Along an outline a point
//! comes about every spacing, with more where a corner or a narrow place needs them for the lines
//! between them to stay clear of the paint. Inside, points lie evenly in rows, each half a step
//! along from the last, and settle toward their neighbours' middle.
//!
//! The triangles are the Delaunay triangles of the points (as every mesh's are, so it can be worked
//! on further by hand), less those outside the outlines. Where an outline's line isn't among their
//! edges (two outlines near each other) a point is put on its middle until it is, so a triangle
//! leaves the shape only where two parts stand nearer than a sixth of the spacing.
//!
//! A mesh that would have more than [`MOST_MADE`] points is made again at a larger spacing (its
//! outline farther out then, parts near each other growing together).

use std::collections::HashSet;

use super::{Mesh, Triangle, delaunay, sorted};
use crate::geom::{IRect, Vec2};
use crate::raster::{Raster, TILE, tile_rect, tiles_over};

/// Point Spacing: its least, its greatest and where it starts (shares of the plain spacing).
pub const LEAST_SHARE: f32 = 0.5;
pub const MOST_SHARE: f32 = 5.0;
pub const DEFAULT_SHARE: f32 = 1.0;
/// At a Point Spacing of 100 % this many steps go along the paint's longer side.
pub const STEPS_ALONG: f32 = 12.0;
/// The most points a mesh made by itself has.
pub const MOST_MADE: usize = 800;

/// Points are never nearer than this (the picture's pixels).
const LEAST_SPACING: f32 = 4.0;
/// Paint under this alpha (of 255) isn't seen: no mesh is made for it.
const LEAST_ALPHA: u8 = 4;
/// How far outside the paint the outline goes: this share of the spacing, this many pixels at least.
const MARGIN: f32 = 0.12;
const LEAST_MARGIN: f32 = 2.0;
/// The lines between the outline's points keep this share of the margin clear of the paint, and go
/// no farther from the outline than this share of the spacing.
const CLEAR: f32 = 0.35;
const BOW: f32 = 0.25;
/// Outline points nearer each other than this share of the spacing are thinned where they can be.
const CROWDED: f32 = 0.45;
/// A hole under this share of the spacing across is filled.
const HOLE: f32 = 0.6;
/// The inner points keep this share of the spacing from the outline.
const INSIDE: f32 = 0.55;
/// An outline's line is halved (to be among the triangles' edges) down to this share of the spacing.
const HALVED: f32 = 1.0 / 6.0;
/// The grid: cells a sixteenth of the spacing across, at most this many along the longer side.
const CELLS_A_STEP: f32 = 16.0;
const MOST_CELLS: f32 = 768.0;
/// A painted cell's paint lies within this of its middle (cells).
const CELL: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Points are kept to an eighth of a pixel.
const PARTS: f32 = 8.0;

/// The mesh over `picture`'s paint at Point Spacing `share` (1: [`STEPS_ALONG`] steps along its
/// longer side), its points in the picture's pixels moved by `offset`; none over no paint.
pub fn over(picture: &Raster, share: f32, offset: Vec2) -> Option<Mesh> {
    let area = painted_area(picture);
    if area.is_empty() {
        return None;
    }
    let longest = area.width().max(area.height()) as f32;
    let mut spacing = spacing_for(longest, share);
    let side = (spacing / CELLS_A_STEP).floor().max((longest / MOST_CELLS).ceil()).max(1.0);
    let cells = Cells::of(picture, area, side);
    for _ in 0..24 {
        match made(&cells, spacing, offset) {
            Ok(mesh) if mesh.draws() => return Some(mesh),
            Ok(_) => break,
            Err(points) => spacing *= (points as f32 / MOST_MADE as f32).sqrt().max(1.05) * 1.05,
        }
    }
    // (not come to: at a spacing past the paint's size the outline is one of a few points)
    Some(boxed(area, offset))
}

/// The spacing (pixels) at Point Spacing `share` over paint `longest` pixels along its longer side.
fn spacing_for(longest: f32, share: f32) -> f32 {
    let share = if share.is_finite() { share.clamp(LEAST_SHARE, MOST_SHARE) } else { DEFAULT_SHARE };
    (longest / STEPS_ALONG * share).max(LEAST_SPACING)
}

/// The box round the paint that is seen.
fn painted_area(picture: &Raster) -> IRect {
    let mut out: Option<(i32, i32, i32, i32)> = None;
    each_painted(picture, &mut |x, y| {
        out = Some(match out {
            None => (x, y, x, y),
            Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
        });
    });
    out.map_or(IRect::EMPTY, |(x0, y0, x1, y1)| IRect::new(x0, y0, x1 + 1, y1 + 1))
}

/// Calls `f` with every pixel of `picture` (past its canvas too) whose paint is seen.
fn each_painted(picture: &Raster, f: &mut impl FnMut(i32, i32)) {
    let within = picture.content_bounds();
    for (tx, ty) in tiles_over(within) {
        let Some(tile) = picture.tile_at(tx, ty) else { continue };
        let at = tile_rect(tx, ty);
        for (y, row) in (at.y0..).zip(tile.px.as_chunks::<{ (TILE * 4) as usize }>().0) {
            if y < within.y0 || y >= within.y1 {
                continue;
            }
            for (x, p) in (at.x0..).zip(row.as_chunks::<4>().0) {
                if p[3] >= LEAST_ALPHA && x >= within.x0 && x < within.x1 {
                    f(x, y);
                }
            }
        }
    }
}

/// Four points round `area` in two triangles.
fn boxed(area: IRect, offset: Vec2) -> Mesh {
    let m = LEAST_MARGIN;
    let (x0, y0, x1, y1) = (area.x0 as f32 - m, area.y0 as f32 - m, area.x1 as f32 + m, area.y1 as f32 + m);
    let points = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| Vec2::new(x, y) + offset).to_vec();
    let mut mesh = Mesh { points, ..Mesh::default() };
    mesh.triangulate();
    mesh
}

/// Which cells of a grid over the paint hold some of it.
struct Cells {
    /// The grid's top left corner (pixels) and a cell's side.
    corner: Vec2,
    side: f32,
    w: usize,
    h: usize,
    painted: Vec<bool>,
}

impl Cells {
    fn of(picture: &Raster, area: IRect, side: f32) -> Cells {
        let k = (side as i32).max(1);
        let count = |v: u32| (v as usize).div_ceil(k as usize).max(1);
        let (w, h) = (count(area.width()), count(area.height()));
        let mut painted = vec![false; w * h];
        each_painted(picture, &mut |x, y| {
            let (cx, cy) = (((x - area.x0) / k) as usize, ((y - area.y0) / k) as usize);
            if let Some(c) = painted.get_mut(cy * w + cx) {
                *c = true;
            }
        });
        Cells { corner: Vec2::new(area.x0 as f32, area.y0 as f32), side: k as f32, w, h, painted }
    }
}

/// A number for every cell of a grid `w` × `h`.
struct Field {
    w: usize,
    h: usize,
    v: Vec<f32>,
}

impl Field {
    fn at(&self, x: usize, y: usize) -> f32 {
        if x >= self.w { f32::INFINITY } else { self.v.get(y * self.w + x).copied().unwrap_or(f32::INFINITY) }
    }

    /// The number at `p` (the cells' middles at whole numbers), mixed from the four round it.
    fn smooth(&self, p: Vec2) -> f32 {
        let x = p.x.clamp(0.0, (self.w as f32 - 1.01).max(0.0));
        let y = p.y.clamp(0.0, (self.h as f32 - 1.01).max(0.0));
        let (i, j) = (x as usize, y as usize);
        let (u, v) = (x - i as f32, y - j as f32);
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        mix(mix(self.at(i, j), self.at(i + 1, j), u), mix(self.at(i, j + 1), self.at(i + 1, j + 1), u), v)
    }
}

/// How far (cells) each cell of a grid `w` × `h` is from the nearest of those `marked`.
fn distances(w: usize, h: usize, marked: &[bool]) -> Field {
    // down and up each column, then across each row the least of what its cells' columns give
    let mut down = vec![f32::INFINITY; w * h];
    let mut last = vec![f32::INFINITY; w];
    for y in 0..h {
        along_row(&mut down, &mut last, marked, y);
    }
    last.fill(f32::INFINITY);
    for y in (0..h).rev() {
        along_row(&mut down, &mut last, marked, y);
    }
    let mut v = vec![f32::INFINITY; w * h];
    for (out, column) in v.chunks_mut(w.max(1)).zip(down.chunks(w.max(1))) {
        across(column, out);
    }
    Field { w, h, v }
}

/// Row `y` of [`distances`]' way down or up the columns: `last` each column's distance from the
/// marked cell met last, the least of it kept in `out`.
fn along_row(out: &mut [f32], last: &mut [f32], marked: &[bool], y: usize) {
    let row = y * last.len()..(y + 1) * last.len();
    let (Some(out), Some(marked)) = (out.get_mut(row.clone()), marked.get(row)) else { return };
    for ((o, l), m) in out.iter_mut().zip(last).zip(marked) {
        *l = if *m { 0.0 } else { *l + 1.0 };
        *o = o.min(*l);
    }
}

/// Each place along a row's least distance from the marked cells, by how far off in its own column
/// each place's nearest is (`column`): the lower edge of the parabolas they stand for.
fn across(column: &[f32], out: &mut [f32]) {
    // each parabola's middle, its height there and from where on it is the lowest
    let mut low: Vec<(f32, f32, f32)> = Vec::new();
    for (x, &d) in column.iter().enumerate() {
        if !d.is_finite() {
            continue;
        }
        let (x, f) = (x as f32, d * d);
        let mut from = f32::NEG_INFINITY;
        while let Some(&(px, pf, pfrom)) = low.last() {
            let meet = ((f + x * x) - (pf + px * px)) / (2.0 * (x - px));
            if meet > pfrom {
                from = meet;
                break;
            }
            low.pop();
        }
        low.push((x, f, from));
    }
    let mut k = 0;
    for (x, o) in out.iter_mut().enumerate() {
        let x = x as f32;
        while low.get(k + 1).is_some_and(|n| n.2 <= x) {
            k += 1;
        }
        *o = low.get(k).map_or(f32::INFINITY, |&(px, f, _)| ((x - px) * (x - px) + f).sqrt());
    }
}

/// The paint and what is made from it at one spacing: a grid with room round it for the outline.
struct Plan {
    /// Where the grid's first cell's middle lies (pixels) and a cell's side.
    corner: Vec2,
    side: f32,
    /// How far each cell is from the paint (or a hole filled), and the outline's distance (cells).
    from_paint: Field,
    margin: f32,
    /// How far each cell inside the outline is from what is outside it.
    within: Field,
    /// The spacing (cells), and how near the paint the outline's lines may come.
    spacing: f32,
    clear: f32,
}

impl Plan {
    fn new(cells: &Cells, spacing: f32) -> Plan {
        let side = cells.side;
        let margin_px = (MARGIN * spacing).max(LEAST_MARGIN);
        let margin = margin_px / side + CELL;
        let pad = margin.ceil() as usize + 3;
        let (w, h) = (cells.w + 2 * pad, cells.h + 2 * pad);
        let mut painted = vec![false; w * h];
        for (y, row) in cells.painted.chunks(cells.w.max(1)).enumerate() {
            let from = (y + pad) * w + pad;
            if let Some(to) = painted.get_mut(from..from + row.len()) {
                to.copy_from_slice(row);
            }
        }
        let mut from_paint = distances(w, h, &painted);
        fill_small_holes(&mut from_paint, margin, (HOLE * spacing / side).powi(2));
        let outside: Vec<bool> = from_paint.v.iter().map(|d| *d > margin).collect();
        let within = distances(w, h, &outside);
        let first = 0.5 - pad as f32;
        Plan {
            corner: cells.corner + Vec2::new(first, first) * side,
            side,
            from_paint,
            margin,
            within,
            spacing: spacing / side,
            clear: CELL + CLEAR * margin_px / side,
        }
    }

    /// Grid place `p` in pixels moved by `offset`, kept to an eighth of a pixel.
    fn pixel(&self, p: Vec2, offset: Vec2) -> Vec2 {
        let q = self.corner + p * self.side + offset;
        Vec2::new((q.x * PARTS).round() / PARTS, (q.y * PARTS).round() / PARTS)
    }

    /// The grid place of `p` (pixels moved by `offset`).
    fn cell(&self, p: Vec2, offset: Vec2) -> Vec2 {
        (p - offset - self.corner) * (1.0 / self.side)
    }
}

/// The holes (cells farther than `margin` from the paint, none of them at the grid's edge) of fewer
/// than `most` cells made part of the paint.
fn fill_small_holes(from_paint: &mut Field, margin: f32, most: f32) {
    let (w, h) = (from_paint.w, from_paint.h);
    let open: Vec<bool> = from_paint.v.iter().map(|d| *d > margin).collect();
    let open = |i: usize| open.get(i).copied().unwrap_or(false);
    let mut seen = vec![false; w * h];
    let mut stack = Vec::new();
    for start in (0..w * h).filter(|i| open(*i)) {
        let mut new = |i: usize| seen.get_mut(i).is_some_and(|s| !std::mem::replace(s, true));
        if !new(start) {
            continue;
        }
        let (mut hole, mut edge) = (Vec::new(), false);
        stack.push(start);
        while let Some(i) = stack.pop() {
            hole.push(i);
            let (x, y) = (i % w, i / w);
            if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                edge = true;
                continue;
            }
            stack.extend([i - 1, i + 1, i - w, i + w].into_iter().filter(|j| open(*j) && new(*j)));
        }
        if !edge && (hole.len() as f32) < most {
            for i in hole {
                if let Some(d) = from_paint.v.get_mut(i) {
                    *d = 0.0;
                }
            }
        }
    }
}

/// No side follows.
const NONE: u32 = u32::MAX;

/// The closed lines where `field` is `level`, on its grid (the cells' middles at whole numbers),
/// each through the sides of the squares between four cells.
fn contours(field: &Field, level: f32) -> Vec<Vec<Vec2>> {
    let (w, h) = (field.w, field.h);
    // a side is named by the cell it starts at: twice its number across, one more down
    let side = |x: usize, y: usize, down: bool| ((y * w + x) * 2 + usize::from(down)) as u32;
    let mut next = vec![NONE; w * h * 2];
    for y in 0..h.saturating_sub(1) {
        for x in 0..w.saturating_sub(1) {
            let v = [field.at(x, y), field.at(x + 1, y), field.at(x + 1, y + 1), field.at(x, y + 1)];
            let [a, b, c, d] = v.map(|v| v <= level);
            let (top, left) = (side(x, y, false), side(x, y, true));
            let (bottom, right) = (side(x, y + 1, false), side(x + 1, y, true));
            let mut go = |from: u32, to: u32| {
                if let Some(n) = next.get_mut(from as usize) {
                    *n = to;
                }
            };
            // the inside kept on the same hand all along
            match (a, b, c, d) {
                (false, false, false, false) | (true, true, true, true) => {}
                (true, false, false, false) => go(top, left),
                (false, true, false, false) => go(right, top),
                (true, true, false, false) => go(right, left),
                (false, false, true, false) => go(bottom, right),
                (false, true, true, false) => go(bottom, top),
                (true, true, true, false) => go(bottom, left),
                (false, false, false, true) => go(left, bottom),
                (true, false, false, true) => go(top, bottom),
                (true, true, false, true) => go(right, bottom),
                (false, false, true, true) => go(left, right),
                (true, false, true, true) => go(top, right),
                (false, true, true, true) => go(left, top),
                // two corners across from each other: joined when the square's middle is inside
                (true, false, true, false) => {
                    let joined = v.iter().sum::<f32>() / 4.0 <= level;
                    go(top, if joined { right } else { left });
                    go(bottom, if joined { left } else { right });
                }
                (false, true, false, true) => {
                    let joined = v.iter().sum::<f32>() / 4.0 <= level;
                    go(left, if joined { top } else { bottom });
                    go(right, if joined { bottom } else { top });
                }
            }
        }
    }
    let place = |s: u32| {
        let (i, down) = (s as usize / 2, s % 2 == 1);
        let (x, y) = (i % w.max(1), i / w.max(1));
        let (p, q) = (field.at(x, y), if down { field.at(x, y + 1) } else { field.at(x + 1, y) });
        let t = (level - p) / (q - p);
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.5 };
        if down { Vec2::new(x as f32, y as f32 + t) } else { Vec2::new(x as f32 + t, y as f32) }
    };
    let mut out = Vec::new();
    for start in 0..next.len() {
        let mut line = Vec::new();
        let mut at = start as u32;
        while let Some(n) = next.get_mut(at as usize).filter(|n| **n != NONE) {
            line.push(place(at));
            at = std::mem::replace(n, NONE);
        }
        if line.len() >= 3 {
            out.push(line);
        }
    }
    out
}

/// One outline: the fine closed line it follows.
struct Ring(Vec<Vec2>);

impl Ring {
    /// Place `i` along it (past the end it goes on from the start).
    fn at(&self, i: usize) -> Vec2 {
        self.0.get(i % self.0.len().max(1)).copied().unwrap_or(Vec2::ZERO)
    }

    /// How far the line strays from the straight one between places `i` and `j` at most, and where.
    fn bow(&self, i: usize, j: usize) -> (f32, usize) {
        let (a, b) = (self.at(i), self.at(j));
        let along = b - a;
        let length = along.length();
        let off = |k: usize| {
            let v = self.at(k) - a;
            if length > 1e-6 { along.cross(v).abs() / length } else { v.length() }
        };
        (i + 1..j).map(|k| (off(k), k)).fold((0.0, i), |best, now| if now.0 > best.0 { now } else { best })
    }

    /// Whether the straight line from place `i` to `j` will do for the outline there.
    fn straight(&self, i: usize, j: usize, plan: &Plan) -> bool {
        if self.bow(i, j).0 > BOW * plan.spacing {
            return false;
        }
        let (a, b) = (self.at(i), self.at(j));
        let steps = (a.distance(b).ceil() as usize).max(2);
        (1..steps).all(|k| plan.from_paint.smooth(a.lerp(b, k as f32 / steps as f32)) >= plan.clear)
    }

    /// Puts the places needed between `i` and `j`, for straight lines between them to do, in `out`.
    fn bend(&self, i: usize, j: usize, plan: &Plan, deeper: u32, out: &mut Vec<usize>) {
        if j < i + 2 || deeper == 0 || self.straight(i, j, plan) {
            return;
        }
        let (bow, k) = self.bow(i, j);
        // (hardly bent, but too near the paint: halved)
        let k = if bow > 1e-3 && k > i { k } else { (i + j) / 2 };
        self.bend(i, k, plan, deeper - 1, out);
        out.push(k);
        self.bend(k, j, plan, deeper - 1, out);
    }

    /// The outline's points: places along it about the spacing apart, with more at its corners and
    /// narrow places, in order.
    fn points(&self, plan: &Plan) -> Vec<usize> {
        let n = self.0.len();
        let mut length = 0.0;
        let mut so_far = Vec::with_capacity(n);
        for i in 0..n {
            so_far.push(length);
            length += self.at(i).distance(self.at(i + 1));
        }
        let count = ((length / plan.spacing).round() as usize).max(3);
        let mut even: Vec<usize> = (0..count)
            .map(|k| so_far.partition_point(|s| *s < length * k as f32 / count as f32).min(n.saturating_sub(1)))
            .collect();
        even.dedup();
        let first = even.first().copied().unwrap_or(0);
        let mut out = Vec::new();
        for (k, &i) in even.iter().enumerate() {
            out.push(i);
            let j = even.get(k + 1).copied().unwrap_or(first + n);
            self.bend(i, j, plan, 12, &mut out);
        }
        self.thin(out, plan)
    }

    /// `places` (rising, all within once round of the first) without those crowding the next where
    /// the outline holds without them.
    fn thin(&self, mut places: Vec<usize>, plan: &Plan) -> Vec<usize> {
        let n = self.0.len().max(1);
        let mut k = 0;
        while k < places.len() && places.len() > 3 {
            let last = places.len() - 1;
            let get = |k: usize| places.get(k).copied().unwrap_or(0);
            // (counted one round on, so the place before the first is under it)
            let here = get(k) + n;
            let before = if k == 0 { get(last) } else { get(k - 1) + n };
            let after = if k == last { get(0) + 2 * n } else { get(k + 1) + n };
            let gap = |a: usize, b: usize| self.at(a).distance(self.at(b));
            let crowded = gap(before, here).min(gap(here, after)) < CROWDED * plan.spacing;
            if crowded && before < here && here < after && self.straight(before, after, plan) {
                places.remove(k);
            } else {
                k += 1;
            }
        }
        places.into_iter().map(|i| i % n).collect()
    }
}

/// A line of an outline, between two of the mesh's points: their numbers, the outline and the
/// places on it they are at (the second counted on past its end where it goes round).
struct Line {
    points: (usize, usize),
    ring: usize,
    places: (usize, usize),
}

/// The points in the making: the outlines' first, then those inside (grid places).
struct Points {
    outline: Vec<Vec2>,
    inner: Vec<Vec2>,
}

impl Points {
    fn count(&self) -> usize {
        self.outline.len() + self.inner.len()
    }

    /// Every point in pixels moved by `offset`.
    fn pixels(&self, plan: &Plan, offset: Vec2) -> Vec<Vec2> {
        self.outline.iter().chain(&self.inner).map(|p| plan.pixel(*p, offset)).collect()
    }
}

/// The mesh over `cells` with its points `spacing` pixels apart, moved by `offset`; or how many
/// points it would have, when that is too many.
fn made(cells: &Cells, spacing: f32, offset: Vec2) -> Result<Mesh, usize> {
    let plan = Plan::new(cells, spacing);
    let rings: Vec<Ring> = contours(&plan.from_paint, plan.margin).into_iter().map(Ring).collect();
    let mut points = Points { outline: Vec::new(), inner: Vec::new() };
    let mut lines = Vec::new();
    for (r, ring) in rings.iter().enumerate() {
        let places = ring.points(&plan);
        let base = points.outline.len();
        for (k, &i) in places.iter().enumerate() {
            points.outline.push(ring.at(i));
            let next = (k + 1) % places.len();
            let j = places.get(next).copied().unwrap_or(i);
            let j = if j > i { j } else { j + ring.0.len() };
            lines.push(Line { points: (base + k, base + next), ring: r, places: (i, j) });
        }
        if points.outline.len() > 2 * MOST_MADE {
            return Err(points.outline.len());
        }
    }
    points.inner = inner_points(&plan);
    if points.count() > MOST_MADE {
        return Err(points.count());
    }
    halve_missing(&mut points, lines, &rings, &plan, offset);
    if points.count() > MOST_MADE {
        return Err(points.count());
    }
    settle(&mut points, &plan, offset);
    let mut all = points.pixels(&plan, offset);
    let mut mesh = Mesh::default();
    // (points no triangle uses are left out, and the rest laid again)
    for _ in 0..4 {
        mesh = Mesh { deleted: outside(&all, &plan, offset), points: all.clone(), ..Mesh::default() };
        mesh.triangulate();
        let used: HashSet<u32> = mesh.indices.iter().copied().collect();
        if used.len() == all.len() {
            break;
        }
        all = (0u32..).zip(all).filter(|(i, _)| used.contains(i)).map(|(_, p)| p).collect();
    }
    Ok(mesh)
}

/// The points inside the outline: in rows across the grid, the spacing apart, each row half a step
/// along from the last, those too near the outline left out.
fn inner_points(plan: &Plan) -> Vec<Vec2> {
    let s = plan.spacing;
    let down = s * 3f32.sqrt() / 2.0;
    let (w, h) = (plan.within.w as f32, plan.within.h as f32);
    let (cols, rows) = ((w / 2.0 / s) as i32 + 2, (h / 2.0 / down) as i32 + 1);
    let mut out = Vec::new();
    for j in -rows..=rows {
        for i in -cols..=cols {
            let half = if j.rem_euclid(2) == 1 { 0.5 } else { 0.0 };
            let p = Vec2::new(w / 2.0 + (i as f32 + half) * s, h / 2.0 + j as f32 * down);
            let on = p.x >= 0.0 && p.y >= 0.0 && p.x < w - 1.0 && p.y < h - 1.0;
            if on && plan.within.smooth(p) >= INSIDE * s {
                out.push(p);
            }
        }
    }
    out
}

/// Puts a point on the middle of every one of the outlines' `lines` that is no edge of the
/// triangles, until all are (or are too short to halve).
fn halve_missing(points: &mut Points, mut lines: Vec<Line>, rings: &[Ring], plan: &Plan, offset: Vec2) {
    for _ in 0..8 {
        let edges: HashSet<(u32, u32)> = delaunay(&points.pixels(plan, offset))
            .into_iter()
            .flat_map(|[a, b, c]| [(a, b), (b, c), (c, a)])
            .map(|(a, b)| (a.min(b), a.max(b)))
            .collect();
        let before = lines.len();
        let mut now = Vec::with_capacity(before + 8);
        for line in lines {
            let ((u, v), (i, j)) = (line.points, line.places);
            let there = edges.contains(&(u.min(v) as u32, u.max(v) as u32));
            let at = |k: usize| points.outline.get(k).copied().unwrap_or(Vec2::ZERO);
            let short = at(u).distance(at(v)) * plan.side < (HALVED * plan.spacing * plan.side).max(1.0);
            let Some(ring) = rings.get(line.ring).filter(|_| !there && !short && j >= i + 2) else {
                now.push(line);
                continue;
            };
            let (k, new) = ((i + j) / 2, points.outline.len());
            points.outline.push(ring.at(k));
            now.push(Line { points: (u, new), ring: line.ring, places: (i, k) });
            now.push(Line { points: (new, v), ring: line.ring, places: (k, j) });
        }
        lines = now;
        if lines.len() == before || points.count() > MOST_MADE {
            return;
        }
    }
}

/// Moves each inner point half way to the middle of the points it shares triangles with, twice,
/// where that keeps it off the outline.
fn settle(points: &mut Points, plan: &Plan, offset: Vec2) {
    let first = points.outline.len();
    for _ in 0..2 {
        let all = points.pixels(plan, offset);
        let at = |i: u32| all.get(i as usize).map_or(Vec2::ZERO, |p| plan.cell(*p, offset));
        let mut near: Vec<(Vec2, f32)> = vec![(Vec2::ZERO, 0.0); points.inner.len()];
        // (a point inside has each neighbour in two of its triangles: each counts twice)
        for [a, b, c] in delaunay(&all) {
            for (i, j, k) in [(a, b, c), (b, c, a), (c, a, b)] {
                if let Some(n) = (i as usize).checked_sub(first).and_then(|i| near.get_mut(i)) {
                    *n = (n.0 + at(j) + at(k), n.1 + 2.0);
                }
            }
        }
        for (p, (sum, count)) in points.inner.iter_mut().zip(near) {
            if count <= 0.0 {
                continue;
            }
            let to = p.lerp(sum * (1.0 / count), 0.5);
            if plan.within.smooth(to) >= (INSIDE - 0.05) * plan.spacing {
                *p = to;
            }
        }
    }
}

/// Which of the Delaunay triangles of `points` (pixels moved by `offset`) lie outside the outlines:
/// those holding no paint whose middle is outside, or that reach across a hollow.
fn outside(points: &[Vec2], plan: &Plan, offset: Vec2) -> Vec<Triangle> {
    // how many cells at the paint each row holds up to each place
    let (w, h) = (plan.from_paint.w, plan.from_paint.h);
    let mut up_to = Vec::with_capacity((w + 1) * h);
    for row in plan.from_paint.v.chunks(w.max(1)) {
        let mut count = 0u32;
        up_to.push(0);
        up_to.extend(row.iter().map(|d| {
            count += u32::from(*d <= 1.0);
            count
        }));
    }
    let painted = |y: usize, from: usize, to: usize| {
        let at = |x: usize| up_to.get(y * (w + 1) + x.min(w)).copied().unwrap_or(0);
        at(to) > at(from)
    };
    let holds_paint = |[a, b, c]: [Vec2; 3]| {
        let (top, bottom) = (a.y.min(b.y).min(c.y), a.y.max(b.y).max(c.y));
        let (from, to) = (top.max(0.0).ceil() as usize, bottom.max(0.0).floor() as usize);
        (from..=to.min(h.saturating_sub(1))).any(|row| {
            let y = row as f32;
            let (mut x0, mut x1) = (f32::INFINITY, f32::NEG_INFINITY);
            for (p, q) in [(a, b), (b, c), (c, a)] {
                if (p.y <= y) != (q.y <= y) {
                    let x = p.x + (q.x - p.x) * (y - p.y) / (q.y - p.y);
                    (x0, x1) = (x0.min(x), x1.max(x));
                }
            }
            let (x0, x1) = (x0.max(0.0).ceil(), x1.max(0.0).floor());
            x1 >= x0 && x0.is_finite() && painted(row, x0 as usize, x1 as usize + 1)
        })
    };
    let past = |p: Vec2| plan.from_paint.smooth(p) - plan.margin;
    delaunay(points)
        .into_iter()
        .filter(|t| {
            let t = t.map(|i| points.get(i as usize).map_or(Vec2::ZERO, |p| plan.cell(*p, offset)));
            let [a, b, c] = t;
            let hollow = [(a, b), (b, c), (c, a)].iter().any(|(p, q)| past(p.lerp(*q, 0.5)) > 0.3 * plan.spacing);
            !holds_paint(t) && (hollow || past((a + b + c) * (1.0 / 3.0)) > 0.0)
        })
        .map(sorted)
        .collect()
}

#[cfg(test)]
mod tests;
