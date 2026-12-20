//! What the tools do to a vector layer: a line fitted to a stroke, a stamped stroke traced into a
//! filled outline, strokes merged into the shape below, the eraser's cut, and the fill tool's
//! recolouring and new shapes.

use i_overlay::core::fill_rule::FillRule as Rule;
use i_overlay::float::clip::FloatClip;
use i_overlay::string::clip::ClipRule;

use crate::colour::Rgba;
use crate::geom::{IRect, Vec2};
use crate::raster::{Raster, TILE, tile_rect};
use crate::vector::boolean::{self, Pieces};
use crate::vector::path::{PathPoint, Subpath, signed_area};
use crate::vector::scan::{self, FillRule};
use crate::vector::{Paint, VectorArt, VectorShape, even_odd_inside};
use crate::vector::{fit, overlaps};

/// The least alpha (of 255) a traced stroke's outline encloses.
pub const TRACE_THRESHOLD: u8 = 123;
/// Traced outlines of this many points or fewer are dropped.
const SMALLEST_TRACE: usize = 4;

/// How far a fitted line may stray from the stroke, by the brush's vector smoothing (0..1): from a
/// thousandth of a pixel to three pixels.
pub fn line_tolerance(smoothing: f32) -> f32 {
    let s = smoothing.clamp(0.0, 1.0);
    s * 3.0 + (1.0 - s) * 0.001
}

/// How far a traced outline may stray, by the vector smoothing (never under 0.04).
pub fn outline_tolerance(smoothing: f32) -> f32 {
    let s = smoothing.clamp(0.04, 1.0);
    s * 3.0 + (1.0 - s) * 0.05
}

/// The points of `pts` (an open run) that keep the run within `tolerance` of itself.
pub fn simplify(pts: &[Vec2], tolerance: f32) -> Vec<Vec2> {
    let n = pts.len();
    if n <= 2 {
        return pts.to_vec();
    }
    let mut keep = vec![false; n];
    if let Some(k) = keep.first_mut() {
        *k = true;
    }
    if let Some(k) = keep.last_mut() {
        *k = true;
    }
    let mut stack = vec![(0usize, n - 1)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (Some(&pa), Some(&pb)) = (pts.get(a), pts.get(b)) else { continue };
        let mut far = (0.0f32, a);
        for (i, p) in pts.iter().enumerate().take(b).skip(a + 1) {
            let d = crate::vector::distance_to_run(&[pa, pb], false, *p);
            if d > far.0 {
                far = (d, i);
            }
        }
        if far.0 > tolerance {
            if let Some(k) = keep.get_mut(far.1) {
                *k = true;
            }
            stack.push((a, far.1));
            stack.push((far.1, b));
        }
    }
    pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// A closed run simplified the same way (cut at its two farthest-apart points).
pub fn simplify_closed(pts: &[Vec2], tolerance: f32) -> Vec<Vec2> {
    if pts.len() <= 4 {
        return pts.to_vec();
    }
    let Some(&first) = pts.first() else { return Vec::new() };
    let far =
        pts.iter().enumerate().max_by(|a, b| a.1.distance(first).total_cmp(&b.1.distance(first))).map_or(0, |m| m.0);
    let mut a: Vec<Vec2> = pts.get(..=far).map(<[Vec2]>::to_vec).unwrap_or_default();
    let mut b: Vec<Vec2> = pts.get(far..).map(<[Vec2]>::to_vec).unwrap_or_default();
    b.push(first);
    a = simplify(&a, tolerance);
    b = simplify(&b, tolerance);
    a.pop();
    b.pop();
    a.extend(b);
    a
}

/// A smooth open path through `pts` fitted within `tolerance` (see [`fit::fit_line`]).
pub fn fit_line(pts: &[Vec2], tolerance: f32) -> Vec<PathPoint> {
    fit::fit_line(pts, tolerance)
}

/// A vector brush's line through its stamps: fitted as a smooth curve (within the tolerance its
/// vector smoothing gives) when it smooths its lines or lays its stamps closer than half its size
/// apart; else through the stamps as they came.
pub fn line_points(pts: &[Vec2], smoothing: f32, spacing: f32) -> Vec<PathPoint> {
    if smoothing > 0.0 || spacing < 0.5 {
        fit::fit_line(pts, line_tolerance(smoothing))
    } else {
        pts.iter().map(|p| PathPoint::corner(p.x, p.y)).collect()
    }
}

/// The outlines of where `picture`'s alpha reaches `threshold` (between pixel centres, so edges
/// fall between pixels), each closed run with the inside on its right on the page.
///
/// Only the tiles holding pixels are looked at (and the pixel round them), past the canvas too as
/// far as the picture holds pixels: the work and the memory follow what is painted, not the box
/// round it (a stroke traced from one end of a wide area to the other is a thin band of tiles).
pub fn trace(picture: &Raster, threshold: u8) -> Vec<Vec<Vec2>> {
    // where its pixels may lie: past the canvas as far as it reaches once it holds any there
    let limit = if picture.has_beyond() { picture.reach() } else { picture.bounds() };
    let t = TILE as i32;
    let (cols, _) = picture.grid();
    let cols = cols.max(1) as usize;
    let mut held: Vec<(i32, i32)> = picture
        .all_tiles()
        .iter()
        .enumerate()
        .filter(|(_, tile)| tile.is_some())
        .map(|(k, _)| ((k % cols) as i32, (k / cols) as i32))
        .collect();
    if let Some(b) = picture.beyond_tiles() {
        held.extend(b.keys().copied());
    }
    held.retain(|&(tx, ty)| !tile_rect(tx, ty).intersect(limit).is_empty());
    // a cell (four pixel centres, its top left at pixel (x, y)) has an edge only with a corner in
    // a tile holding pixels: its top left lies in that tile or the one left of, above or above
    // left of it. Each cell is taken in the tile of its top left.
    let mut visit: Vec<(i32, i32)> =
        held.iter().flat_map(|&(tx, ty)| [(tx, ty), (tx - 1, ty), (tx, ty - 1), (tx - 1, ty - 1)]).collect();
    visit.sort_unstable();
    visit.dedup();
    let th = f32::from(threshold);
    // the alpha at pixel (x, y), none outside the picture's pixels
    let pixels = picture.reader();
    let inside_limit = |x: i32, y: i32| x >= limit.x0 && x < limit.x1 && y >= limit.y0 && y < limit.y1;
    let at = |x: i32, y: i32| {
        if inside_limit(x, y) { f32::from(pixels.at(i64::from(x), i64::from(y))[3]) } else { 0.0 }
    };
    // an edge between pixel centres: across (from (x, y) to (x+1, y)) or down (to (x, y+1))
    type Edge = (bool, i32, i32);
    let point = |e: Edge| -> Vec2 {
        let (across, x, y) = e;
        let (a, b) = if across { (at(x, y), at(x + 1, y)) } else { (at(x, y), at(x, y + 1)) };
        let f = if (b - a).abs() > 1e-6 { ((th - a) / (b - a)).clamp(0.0, 1.0) } else { 0.5 };
        let (fx, fy) = if across { (x as f32 + f, y as f32) } else { (x as f32, y as f32 + f) };
        Vec2::new(fx + 0.5, fy + 0.5)
    };
    let mut next: std::collections::HashMap<Edge, Edge> = std::collections::HashMap::new();
    // the edges where the walk leaves the inside, by their cell's row and column (and their
    // order in it): each outline is walked from the first of its found in that order, so the same
    // picture always traces the same
    let mut found: Vec<(i32, i32, u8, Edge)> = Vec::new();
    // a tile's pixels and those of the column right of it and the row under it
    let n = TILE as usize + 1;
    let mut block = vec![0.0f32; n * n];
    for (tx, ty) in visit {
        let (bx, by) = (tx * t, ty * t);
        let tiles = [
            picture.tile_at(tx, ty),
            picture.tile_at(tx + 1, ty),
            picture.tile_at(tx, ty + 1),
            picture.tile_at(tx + 1, ty + 1),
        ];
        if tiles.iter().all(Option::is_none) {
            continue;
        }
        for j in 0..n {
            for i in 0..n {
                let (x, y) = (bx + i as i32, by + j as i32);
                let which = usize::from(i == n - 1) + 2 * usize::from(j == n - 1);
                let a = match tiles.get(which).and_then(Option::as_ref) {
                    Some(tile) if inside_limit(x, y) => {
                        let k = ((y.rem_euclid(t) * t + x.rem_euclid(t)) * 4 + 3) as usize;
                        tile.px.get(k).map_or(0.0, |&v| f32::from(v))
                    }
                    _ => 0.0,
                };
                if let Some(s) = block.get_mut(j * n + i) {
                    *s = a;
                }
            }
        }
        let sample = |i: usize, j: usize| block.get(j * n + i).copied().unwrap_or(0.0);
        for j in 0..n - 1 {
            for i in 0..n - 1 {
                // corners clockwise from the top left, and the edges after each
                let v = [sample(i, j), sample(i + 1, j), sample(i + 1, j + 1), sample(i, j + 1)];
                let c = v.map(|s| s >= th);
                if c.iter().all(|&k| !k) || c.iter().all(|&k| k) {
                    continue;
                }
                let (x, y) = (bx + i as i32, by + j as i32);
                let e: [Edge; 4] = [(true, x, y), (false, x + 1, y), (true, x, y + 1), (false, x, y)];
                let corner = |k: usize| c.get(k % 4).copied().unwrap_or(false);
                let edge = |k: usize| e.get(k % 4).copied().unwrap_or((true, 0, 0));
                // edges where the walk leaves the inside, and where it comes back in
                let leaving: Vec<usize> = (0..4).filter(|&k| corner(k) && !corner(k + 1)).collect();
                let entering: Vec<usize> = (0..4).filter(|&k| !corner(k) && corner(k + 1)).collect();
                match (leaving.as_slice(), entering.as_slice()) {
                    ([a], [b]) => {
                        next.insert(edge(*a), edge(*b));
                        found.push((y, x, 0, edge(*a)));
                    }
                    ([a0, a1], [b0, b1]) => {
                        // a saddle: the middle decides whether the insides meet
                        let mid = v.iter().sum::<f32>() / 4.0 >= th;
                        // leaving edge k pairs with the entering edge after it (cutting off the
                        // outside corner between) when the insides meet, else the one before
                        let pair = |a: usize| {
                            let want = if mid { (a + 1) % 4 } else { (a + 3) % 4 };
                            if *b0 == want { *b0 } else { *b1 }
                        };
                        next.insert(edge(*a0), edge(pair(*a0)));
                        next.insert(edge(*a1), edge(pair(*a1)));
                        found.extend([(y, x, 0, edge(*a0)), (y, x, 1, edge(*a1))]);
                    }
                    _ => {}
                }
            }
        }
    }
    found.sort_unstable_by_key(|&(y, x, k, _)| (y, x, k));
    let mut out = Vec::new();
    for (_, _, _, start) in found {
        if !next.contains_key(&start) {
            continue;
        }
        let mut run = Vec::new();
        let mut e = start;
        while let Some(n) = next.remove(&e) {
            run.push(point(e));
            e = n;
            if e == start {
                break;
            }
        }
        if run.len() > SMALLEST_TRACE {
            out.push(run);
        }
    }
    out
}

/// A stamped stroke as the filled shape it traces to, in `colour`: each outline cut at its corners
/// and fitted with curves within the tolerance the vector smoothing gives; none when nothing is
/// left.
pub fn traced_shape(picture: &Raster, colour: Rgba, smoothing: f32) -> Option<VectorShape> {
    let tolerance = outline_tolerance(smoothing);
    let subpaths: Vec<Subpath> = trace(picture, TRACE_THRESHOLD)
        .iter()
        .map(|r| fit::fit_outline(r, tolerance))
        .filter(|s| s.points.len() >= 2)
        .collect();
    if subpaths.is_empty() {
        return None;
    }
    Some(VectorShape { subpaths, fill: Paint::Colour(colour), ..VectorShape::default() })
}

/// The fewest points (a pixel apart) a shape's outline needs to be fitted with curves again after
/// it was merged or cut; smaller ones stay straight pieces.
const FEWEST_TO_REFIT: usize = 12;

/// Pieces of a merge or a cut as closed runs, fitted with curves again (taken a pixel apart, cut at
/// their corners) within `tolerance`.
fn refit(pieces: &Pieces, tolerance: f32) -> Vec<Subpath> {
    pieces
        .iter()
        .flatten()
        .filter(|c| c.len() >= 3)
        .map(|c| {
            let even = fit::resample(c, 1.0);
            if even.len() < FEWEST_TO_REFIT { Subpath::polygon(c) } else { fit::fit_outline(&even, tolerance) }
        })
        .collect()
}

/// An open run cut out of a line, fitted with curves again (taken a pixel apart) within
/// `tolerance`; a short one kept as it is.
fn refit_line(run: &[Vec2], tolerance: f32) -> Vec<PathPoint> {
    let mut even = Vec::with_capacity(run.len());
    for w in run.windows(2) {
        let (Some(&a), Some(&b)) = (w.first(), w.get(1)) else { continue };
        let parts = (a.distance(b).round() as usize).clamp(1, 100_000);
        even.extend((0..parts).map(|k| a.lerp(b, k as f32 / parts as f32)));
    }
    even.extend(run.last());
    if even.len() < FEWEST_TO_REFIT {
        return run.iter().map(|p| PathPoint::corner(p.x, p.y)).collect();
    }
    fit::fit_line(&even, tolerance)
}

/// Whether two paints are the same colour.
fn same_paint(a: &Paint, b: &Paint) -> bool {
    match (a, b) {
        (Paint::Colour(x), Paint::Colour(y)) => x.premultiplied_bytes() == y.premultiplied_bytes(),
        _ => a == b,
    }
}

/// How far a merged outline may stray (on average squared, as [`fit::fit_outline`] takes it) when
/// the two can't be joined keeping their curves and the join is fitted with curves again: both
/// shapes were fitted once already, so the merge keeps closely to what they are; fitted as loosely
/// as the brush smooths, every stroke merged would reshape the whole outline.
const MERGED_TOLERANCE: f32 = 0.02;

/// Puts a new brush shape on the layer: on top (or at the bottom when drawn behind), merged into
/// the shape it lands on when `merge` is on, that shape has no stroke, the same fill and they
/// overlap. The merged outline keeps both shapes' curves, cut where they meet, so what was drawn
/// before stays as it was drawn. Returns the shape's index.
pub fn place(art: &mut VectorArt, shape: VectorShape, behind: bool, merge: bool) -> usize {
    let candidate = if behind { 0 } else { art.shapes.len().saturating_sub(1) };
    if merge
        && !shape.has_stroke()
        && let Some(under) = art.shapes.get_mut(candidate)
        && under.stroke_width == 0.0
        && under.has_fill()
        && same_paint(&under.fill, &shape.fill)
    {
        let (a, b) = (under.fill_outlines(), shape.fill_outlines());
        if !boolean::intersection(&clean(&a), &clean(&b)).is_empty() {
            under.subpaths = overlaps::joined(&under.subpaths, &shape.subpaths).unwrap_or_else(|| {
                let joined = boolean::union(&[clean(&a), clean(&b)].concat(), FillRule::NonZero);
                refit(&joined, MERGED_TOLERANCE)
            });
            return candidate;
        }
    }
    if behind {
        art.shapes.insert(0, shape);
        0
    } else {
        art.shapes.push(shape);
        art.shapes.len() - 1
    }
}

/// Outlines filled by the even-odd rule made into outlines that fill the same by non-zero.
fn clean(outlines: &[Vec<Vec2>]) -> Vec<Vec<Vec2>> {
    boolean::outlines(&boolean::union(outlines, FillRule::EvenOdd))
}

/// A run of a line this long or shorter (pixels) is a dot: a tap of the pen, or a hair of a line a
/// cut left at its very end. A clip finds no piece of line in it to cut (its pieces have no
/// length), so a cut takes a dot whole where it covers it, and leaves none.
const DOT: f32 = 0.01;

/// The length of a run of straight pieces.
fn run_length(run: &[Vec2]) -> f32 {
    run.windows(2).map(|w| if let [a, b] = w { a.distance(*b) } else { 0.0 }).sum()
}

/// Whether `at` lies inside the closed outlines by the non-zero rule.
fn non_zero_inside(outlines: &[Vec<Vec2>], at: Vec2) -> bool {
    let mut winding = 0i32;
    for o in outlines {
        let n = o.len();
        for i in 0..n {
            let (Some(&a), Some(&b)) = (o.get(i), o.get((i + 1) % n)) else { continue };
            if (a.y > at.y) != (b.y > at.y) && a.x + (at.y - a.y) / (b.y - a.y) * (b.x - a.x) > at.x {
                winding += if b.y > a.y { 1 } else { -1 };
            }
        }
    }
    winding != 0
}

/// Cuts the area `cut` (outlines filled by non-zero) out of the layer: filled shapes lose it, lines
/// are cut where they cross it (the pieces outside keep their width; a dot goes whole when the cut
/// covers it, and no dot is left), and shapes left with nothing go; what the cut crossed fitted
/// with curves again within `tolerance`, the rest kept as it was. Returns whether anything changed.
pub fn erase(art: &mut VectorArt, cut: &[Vec<Vec2>], tolerance: f32) -> bool {
    let reach = scan::bounds(cut);
    if reach.is_empty() {
        return false;
    }
    let mut changed = false;
    let mut kept = Vec::with_capacity(art.shapes.len());
    for mut shape in std::mem::take(&mut art.shapes) {
        if shape.bounds().intersect(reach).is_empty() {
            kept.push(shape);
            continue;
        }
        let lines = shape.has_stroke() && shape.subpaths.iter().all(|s| !s.closed);
        if lines || !shape.has_fill() {
            let area: Vec<Vec<[f32; 2]>> = cut.iter().map(|c| c.iter().map(|p| [p.x, p.y]).collect()).collect();
            let mut cut_here = false;
            let mut left = Vec::with_capacity(shape.subpaths.len());
            for s in std::mem::take(&mut shape.subpaths) {
                let mut pts = s.flatten(crate::vector::path::FLATNESS);
                if s.closed
                    && let Some(&f) = pts.first()
                {
                    pts.push(f);
                }
                if run_length(&pts) <= DOT {
                    // a dot: the clip sees nothing of it, so it goes whole where the cut covers it
                    if pts.first().is_some_and(|p| non_zero_inside(cut, *p)) {
                        cut_here = true;
                    } else {
                        left.push(s);
                    }
                    continue;
                }
                // (a run wholly to one side of the cut is left as it is, unclipped)
                let (x0, y0, x1, y1) = (reach.x0 as f32, reach.y0 as f32, reach.x1 as f32, reach.y1 as f32);
                if pts.iter().all(|p| p.x < x0)
                    || pts.iter().all(|p| p.x > x1)
                    || pts.iter().all(|p| p.y < y0)
                    || pts.iter().all(|p| p.y > y1)
                {
                    left.push(s);
                    continue;
                }
                let run = [pts.iter().map(|p| [p.x, p.y]).collect::<Vec<[f32; 2]>>()];
                let inside = run.clip_by(&area, Rule::NonZero, ClipRule { invert: false, boundary_included: false });
                if inside.iter().all(|r| r.len() < 2) {
                    left.push(s);
                    continue;
                }
                cut_here = true;
                let outside = run.clip_by(&area, Rule::NonZero, ClipRule { invert: true, boundary_included: true });
                left.extend(outside.into_iter().filter_map(|r| {
                    let run: Vec<Vec2> = r.iter().map(|[x, y]| Vec2::new(*x, *y)).collect();
                    // (a hair past the cut's edge left no dot)
                    (run_length(&run) > DOT).then(|| Subpath { points: refit_line(&run, tolerance), closed: false })
                }));
            }
            shape.subpaths = left;
            if !cut_here {
                kept.push(shape);
                continue;
            }
            changed = true;
        } else {
            let fill = shape.fill_outlines();
            if boolean::intersection(&clean(&fill), cut).is_empty() {
                kept.push(shape);
                continue;
            }
            changed = true;
            shape.subpaths = refit(&boolean::difference(&fill, FillRule::EvenOdd, cut), tolerance);
        }
        if !shape.subpaths.is_empty() {
            kept.push(shape);
        }
    }
    art.shapes = kept.into();
    changed
}

/// The shapes a recolouring tap on shape `index` reaches: it, and every shape of its colour that
/// touches or overlaps one reached (when `connected`).
pub fn recolour_reach(art: &VectorArt, index: usize, connected: bool) -> Vec<usize> {
    let Some(first) = art.shapes.get(index) else { return Vec::new() };
    if !connected {
        return vec![index];
    }
    let colour_of = |s: &VectorShape| if s.has_fill() { s.fill.clone() } else { s.stroke.clone() };
    let colour = colour_of(first);
    let areas: Vec<Option<Vec<Vec<Vec2>>>> =
        art.shapes.iter().map(|s| same_paint(&colour_of(s), &colour).then(|| s.covered())).collect();
    let bounds: Vec<IRect> = art.shapes.iter().map(VectorShape::bounds).collect();
    let mut reached = vec![index];
    let mut todo = vec![index];
    while let Some(i) = todo.pop() {
        let Some(Some(a)) = areas.get(i) else { continue };
        for (j, other) in areas.iter().enumerate() {
            let Some(b) = other else { continue };
            if reached.contains(&j) {
                continue;
            }
            let (bi, bj) =
                (bounds.get(i).copied().unwrap_or(IRect::EMPTY), bounds.get(j).copied().unwrap_or(IRect::EMPTY));
            if bi.intersect(bj).is_empty() {
                continue;
            }
            // touching counts: each grown by a hair
            if !boolean::intersection(&grown(a), b).is_empty() {
                reached.push(j);
                todo.push(j);
            }
        }
    }
    reached.sort_unstable();
    reached
}

/// Outlines with a little width round their edges (so shapes that only touch overlap).
fn grown(outlines: &[Vec<Vec2>]) -> Vec<Vec<Vec2>> {
    let mut out = outlines.to_vec();
    out.extend(outlines.iter().filter_map(|o| band(o, 0.05)));
    out
}

/// A band `radius` either side of the closed outline `o`; none for one too short.
fn band(o: &[Vec2], radius: f32) -> Option<Vec<Vec2>> {
    let ring: Vec<Vec2> = o.iter().chain(o.first()).copied().collect();
    let knots: Vec<crate::vector::outline::Knot> =
        ring.iter().map(|p| crate::vector::outline::Knot { at: *p, radius }).collect();
    let band = crate::vector::outline::outline(&knots, crate::brush::LineCap::Butt, crate::brush::LineJoin::Bevel);
    (band.len() >= 3).then_some(band)
}

/// How far a new fill reaches under the lines round its area, pixels: its edge then lies under
/// them rather than along their soft inner edge, where the two edges' part-covered pixels let what
/// lies behind show through as a faint seam.
pub const FILL_UNDER_LINES: f32 = 1.0;

/// `region` (as [`enclosed`] gives it: its edge, then the islands in it) with its edge carried out
/// `by` pixels, under the lines round it; the islands as they are.
pub fn reaching_under(region: &[Vec<Vec2>], by: f32) -> Vec<Vec<Vec2>> {
    let Some(edge) = region.first() else { return Vec::new() };
    let Some(ring) = band(edge, by) else { return region.to_vec() };
    let pieces = boolean::joined(std::slice::from_ref(edge), &[ring]);
    let outer =
        pieces.iter().filter_map(|p| p.first()).max_by(|a, b| signed_area(a).abs().total_cmp(&signed_area(b).abs()));
    match outer {
        Some(o) if signed_area(o).abs() >= signed_area(edge).abs() => {
            std::iter::once(o.clone()).chain(region.iter().skip(1).cloned()).collect()
        }
        _ => region.to_vec(),
    }
}

/// Recolours shape `index`: its fill, or a line's stroke.
pub fn recolour(shape: &mut VectorShape, colour: Rgba) -> bool {
    let paint = Paint::Colour(colour);
    let target = if shape.has_fill() { &mut shape.fill } else { &mut shape.stroke };
    if same_paint(target, &paint) {
        return false;
    }
    *target = paint;
    true
}

/// The lines the fill looked at round an area it found open: the edges of the shapes' covered
/// parts, every outline (outer and inner), as closed polylines.
pub fn open_lines(art: &VectorArt) -> Vec<Vec<Vec2>> {
    let all: Vec<Vec<Vec2>> = art.shapes.iter().flat_map(|s| s.covered()).collect();
    boolean::union(&all, FillRule::NonZero).into_iter().flatten().filter(|c| c.len() > 1).collect()
}

/// The closed area round canvas point `at` that the layer's shapes enclose, as outlines filled by
/// the even-odd rule (its edge, then the islands inside it), and the lowest shape on its edge;
/// none when the shapes leave it open.
pub fn enclosed(art: &VectorArt, at: Vec2) -> Option<(Vec<Vec<Vec2>>, usize)> {
    let covered: Vec<(usize, Vec<Vec<Vec2>>)> = art.shapes.iter().map(|s| s.covered()).enumerate().collect();
    let all: Vec<Vec<Vec2>> = covered.iter().flat_map(|(_, c)| c.iter().cloned()).collect();
    let pieces = boolean::union(&all, FillRule::NonZero);
    // the smallest hole holding the point
    let mut best: Option<(f32, &Vec<Vec2>)> = None;
    for piece in &pieces {
        for hole in piece.iter().skip(1) {
            if even_odd_inside(std::slice::from_ref(hole), at) {
                let size = signed_area(hole).abs();
                if best.is_none_or(|(s, _)| size < s) {
                    best = Some((size, hole));
                }
            }
        }
    }
    let (_, edge) = best?;
    let mut region = vec![edge.clone()];
    for piece in &pieces {
        let Some(outer) = piece.first() else { continue };
        if std::ptr::eq(outer, edge) {
            continue;
        }
        let inner = outer.first().is_some_and(|p| even_odd_inside(std::slice::from_ref(edge), *p))
            && signed_area(outer).abs() < signed_area(edge).abs();
        if inner {
            region.push(outer.clone());
        }
    }
    // the lowest shape touching the area's edge
    let edge_band = grown(std::slice::from_ref(edge));
    let lowest = covered
        .iter()
        .find(|(_, c)| !boolean::intersection(&edge_band, c).is_empty())
        .map_or(art.shapes.len(), |(i, _)| *i);
    Some((region, lowest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brush::{LineCap, LineJoin};
    use crate::vector::outline::{Knot, disc, outline};

    fn square(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    fn ring(x0: f32, y0: f32, x1: f32, y1: f32, w: f32) -> VectorShape {
        let pts = [Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1), Vec2::new(x0, y0)];
        VectorShape::stroked(&pts, Rgba::BLACK, w, LineCap::Round, LineJoin::Round)
    }

    #[test]
    fn a_fill_reaches_a_pixel_under_the_lines_round_it_and_keeps_its_islands() {
        let region = vec![square(10.0, 10.0, 50.0, 40.0), square(20.0, 20.0, 30.0, 30.0)];
        let grown = reaching_under(&region, FILL_UNDER_LINES);
        assert_eq!(grown.len(), 2);
        assert_eq!(grown[1], region[1]);
        // 40 x 30 grown a pixel each way: 42 x 32, less at most a pixel at each corner
        let area = signed_area(&grown[0]).abs();
        assert!((42.0 * 32.0 - 4.0..=42.0 * 32.0 + 0.01).contains(&area), "{area}");
        assert!(grown[0].iter().all(|p| p.x >= 8.99 && p.x <= 51.01 && p.y >= 8.99 && p.y <= 41.01));
        assert!(reaching_under(&[], 1.0).is_empty());
    }

    #[test]
    fn tolerances_follow_the_smoothing() {
        assert!((line_tolerance(0.0) - 0.001).abs() < 1e-6);
        assert!((line_tolerance(1.0) - 3.0).abs() < 1e-6);
        assert!((line_tolerance(0.35) - (1.05 + 0.65 * 0.001)).abs() < 1e-5);
        assert!((outline_tolerance(0.0) - (0.12 + 0.96 * 0.05)).abs() < 1e-5);
    }

    #[test]
    fn simplifying_keeps_corners_and_drops_points_on_lines() {
        let pts: Vec<Vec2> =
            (0..=10).map(|i| Vec2::new(i as f32, 0.0)).chain((1..=10).map(|i| Vec2::new(10.0, i as f32))).collect();
        assert_eq!(simplify(&pts, 0.1), vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0)]);
        let fitted = fit_line(&pts, 0.1);
        assert_eq!(fitted.len(), 3);
        assert!(fitted[0].inward.is_none() && fitted[2].outward.is_none());
        assert!(fitted[1].inward.is_some() && fitted[1].outward.is_some());
        let closed = simplify_closed(&disc(Vec2::new(50.0, 50.0), 20.0), 0.5);
        assert!(closed.len() >= 8 && closed.len() < disc(Vec2::new(50.0, 50.0), 20.0).len());
    }

    #[test]
    fn a_stamped_disc_traces_to_a_round_outline_and_a_ring_keeps_its_hole() {
        let mut r = Raster::new(100, 100);
        let cov = scan::coverage(&[disc(Vec2::new(50.0, 50.0), 20.0)], FillRule::NonZero, IRect::from_size(100, 100));
        crate::vector::render::lay(&mut r, &cov, Rgba::BLACK, crate::vector::render::Lay::Over);
        let runs = trace(&r, TRACE_THRESHOLD);
        assert_eq!(runs.len(), 1);
        let area = signed_area(&runs[0]).abs();
        assert!((area - std::f32::consts::PI * 400.0).abs() < 25.0, "{area}");
        // a ring: two runs, the hole the other way round
        let mut r = Raster::new(100, 100);
        let mut inner = disc(Vec2::new(50.0, 50.0), 10.0);
        inner.reverse();
        let cov =
            scan::coverage(&[disc(Vec2::new(50.0, 50.0), 25.0), inner], FillRule::NonZero, IRect::from_size(100, 100));
        crate::vector::render::lay(&mut r, &cov, Rgba::BLACK, crate::vector::render::Lay::Over);
        let shape = traced_shape(&r, Rgba::BLACK, 0.0).unwrap();
        assert_eq!(shape.subpaths.len(), 2);
        let back = VectorArt { shapes: vec![shape].into() }.render(100, 100);
        assert_eq!(back.pixel(50, 50)[3], 0);
        assert_eq!(back.pixel(50, 32)[3], 255);
        assert!(trace(&Raster::new(10, 10), TRACE_THRESHOLD).is_empty());
    }

    /// A stamped stroke lying across the canvas's edge traces whole: its part past the edge too
    /// (a Vector Shape stroke drawn past the page keeps going there).
    #[test]
    fn a_stroke_across_the_canvas_edge_traces_whole() {
        let mut r = Raster::new(100, 100);
        r.paste_any(-30, 40, 160, 20, &[0, 0, 0, 255].repeat(160 * 20));
        let runs = trace(&r, TRACE_THRESHOLD);
        assert_eq!(runs.len(), 1);
        let (lo, hi) = runs[0].iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p.x), hi.max(p.x)));
        assert!((lo + 30.0).abs() <= 1.0 && (hi - 130.0).abs() <= 1.0, "{lo} {hi}");
        let area = signed_area(&runs[0]).abs();
        assert!((area - 3200.0).abs() < 40.0, "{area}");
    }

    #[test]
    fn strokes_merge_into_the_shape_below_when_they_overlap_in_its_colour() {
        let mut art = VectorArt::default();
        let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
        place(&mut art, VectorShape::filled(&[square(0.0, 0.0, 10.0, 10.0)], red), false, true);
        // overlapping, same colour: one shape
        place(&mut art, VectorShape::filled(&[square(5.0, 5.0, 15.0, 15.0)], red), false, true);
        assert_eq!(art.shapes.len(), 1);
        // apart, or another colour, or merging off: a shape of its own
        place(&mut art, VectorShape::filled(&[square(50.0, 50.0, 60.0, 60.0)], red), false, true);
        assert_eq!(art.shapes.len(), 2);
        place(&mut art, VectorShape::filled(&[square(52.0, 52.0, 58.0, 58.0)], Rgba::BLACK), false, true);
        assert_eq!(art.shapes.len(), 3);
        place(&mut art, VectorShape::filled(&[square(52.0, 52.0, 58.0, 58.0)], Rgba::BLACK), false, false);
        assert_eq!(art.shapes.len(), 4);
        // behind goes to the bottom
        assert_eq!(place(&mut art, VectorShape::filled(&[square(0.0, 90.0, 5.0, 95.0)], Rgba::WHITE), true, true), 0);
    }

    #[test]
    fn the_eraser_cuts_fills_and_lines() {
        let mut art = VectorArt {
            shapes: vec![
                VectorShape::filled(&[square(0.0, 0.0, 30.0, 10.0)], Rgba::BLACK),
                VectorShape::stroked(
                    &[Vec2::new(0.0, 50.0), Vec2::new(30.0, 50.0)],
                    Rgba::BLACK,
                    4.0,
                    LineCap::Butt,
                    LineJoin::Miter,
                ),
                VectorShape::filled(&[square(80.0, 80.0, 90.0, 90.0)], Rgba::BLACK),
            ]
            .into(),
        };
        let cut = square(10.0, -5.0, 20.0, 60.0);
        assert!(erase(&mut art, &[cut], 0.2));
        // the fill is two pieces now, the line two pieces of the same width, the far shape untouched
        assert_eq!(art.shapes.len(), 3);
        let r = art.render(100, 100);
        assert_eq!(r.pixel(15, 5)[3], 0);
        assert_eq!(r.pixel(5, 5)[3], 255);
        assert_eq!(r.pixel(15, 50)[3], 0);
        assert_eq!(r.pixel(25, 50)[3], 255);
        assert_eq!(art.shapes[1].subpaths.len(), 2);
        assert_eq!(art.shapes[1].stroke_width, 4.0);
        // erasing all of a shape removes it; erasing nothing changes nothing
        assert!(erase(&mut art, &[square(70.0, 70.0, 100.0, 100.0)], 0.2));
        assert_eq!(art.shapes.len(), 2);
        assert!(!erase(&mut art, &[square(200.0, 200.0, 210.0, 210.0)], 0.2));
        let blob = outline(&[Knot::new(0.0, 0.0, 60.0)], LineCap::Round, LineJoin::Round);
        assert!(erase(&mut art, &[blob], 0.2));
        assert!(art.shapes.iter().all(|s| !s.subpaths.is_empty()));
    }

    #[test]
    fn taps_recolour_a_shape_or_its_connected_shapes_of_one_colour() {
        let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
        let art = VectorArt {
            shapes: vec![
                VectorShape::filled(&[square(0.0, 0.0, 10.0, 10.0)], red),
                VectorShape::filled(&[square(10.0, 0.0, 20.0, 10.0)], red),
                VectorShape::filled(&[square(20.0, 0.0, 30.0, 10.0)], Rgba::BLACK),
                VectorShape::filled(&[square(40.0, 0.0, 50.0, 10.0)], red),
            ]
            .into(),
        };
        assert_eq!(recolour_reach(&art, 0, true), vec![0, 1]);
        assert_eq!(recolour_reach(&art, 0, false), vec![0]);
        let mut s = art.shapes[2].clone();
        assert!(recolour(&mut s, red));
        assert!(!recolour(&mut s, red));
        let mut line = ring(0.0, 0.0, 5.0, 5.0, 2.0);
        assert!(recolour(&mut line, red));
        assert_eq!(line.stroke, Paint::Colour(red));
    }

    #[test]
    fn a_tap_inside_closed_lines_finds_their_area_and_an_open_one_none() {
        let art =
            VectorArt { shapes: vec![ring(10.0, 10.0, 60.0, 60.0, 4.0), ring(30.0, 30.0, 40.0, 40.0, 2.0)].into() };
        let (region, lowest) = enclosed(&art, Vec2::new(20.0, 20.0)).unwrap();
        assert_eq!(lowest, 0);
        // the area between the rings, the small ring's inside left out
        let fill = VectorShape::filled(&region, Rgba::BLACK);
        let r = VectorArt { shapes: vec![fill].into() }.render(100, 100);
        assert_eq!(r.pixel(20, 20)[3], 255);
        assert_eq!(r.pixel(35, 35)[3], 0);
        assert_eq!(r.pixel(80, 80)[3], 0);
        // inside the small ring
        let (small, lowest) = enclosed(&art, Vec2::new(35.0, 35.0)).unwrap();
        assert_eq!(lowest, 1);
        assert_eq!(small.len(), 1);
        // outside everything, or inside a line left open
        assert!(enclosed(&art, Vec2::new(90.0, 90.0)).is_none());
        let open = VectorArt {
            shapes: vec![VectorShape::stroked(
                &[Vec2::new(10.0, 10.0), Vec2::new(60.0, 10.0), Vec2::new(60.0, 60.0)],
                Rgba::BLACK,
                4.0,
                LineCap::Round,
                LineJoin::Round,
            )]
            .into(),
        };
        assert!(enclosed(&open, Vec2::new(40.0, 30.0)).is_none());
    }

    #[test]
    fn a_stroke_merged_into_a_shape_leaves_the_rest_of_it_as_it_was_drawn() {
        use crate::brush::stroke::{Colours, Sample, StrokeBuilder};
        use crate::brush::{BrushMode, BrushSettings};
        use crate::paint::{PaintMode, StrokePaint};
        // a vector shape brush that smooths its outlines as far as it goes: stamped without
        // spacing, hard-edged, 41 px wide
        let brush = BrushSettings {
            mode: BrushMode::VectorShape,
            spacing: 0.0,
            vector_smoothing: 1.0,
            anti_aliasing: false,
            ..BrushSettings::new_brush()
        };
        let (w, h) = (800u32, 400u32);
        // a stroke of it from one point to another, as the shape its stamps trace to
        let stroke = |from: Vec2, to: Vec2| {
            let ink = Colours { primary: Rgba::BLACK, secondary: Rgba::BLACK };
            let mut builder = StrokeBuilder::new(&brush, 41.0, ink, 1);
            let steps = from.distance(to).ceil().max(1.0) as usize;
            let mut dabs = Vec::new();
            for k in 0..=steps {
                let at = from.lerp(to, k as f32 / steps as f32);
                dabs.extend(builder.add(Sample::new(at.x, at.y, 1.0)));
            }
            dabs.extend(builder.finish());
            let mut stamped = Raster::new(w, h);
            let mut paint = StrokePaint::new(&Raster::new(w, h), Rgba::BLACK, 1.0, &brush, PaintMode::Paint);
            let rect = paint.add_dabs(&dabs);
            paint.apply(&mut stamped, rect);
            traced_shape(&stamped, Rgba::BLACK, brush.vector_smoothing).unwrap()
        };
        let mut art = VectorArt::default();
        place(&mut art, stroke(Vec2::new(100.0, 300.0), Vec2::new(700.0, 300.0)), false, true);
        let before = art.render(w, h);
        // five short strokes off its right half, each merged into it
        for k in 0..5 {
            let x = 250.0 + 90.0 * k as f32;
            let tick = stroke(Vec2::new(x, 300.0), Vec2::new(x + 20.0, 200.0 + 30.0 * k as f32));
            place(&mut art, tick, false, true);
        }
        assert_eq!(art.shapes.len(), 1);
        let after = art.render(w, h);
        // its left end, well away from them, is as it was drawn (two of them graze its edge, where
        // the outlines are joined by a close refit instead, under half a pixel off)
        let moved = (0..h)
            .flat_map(|y| (0..200u32).map(move |x| (x, y)))
            .filter(|&(x, y)| before.pixel(x, y)[3].abs_diff(after.pixel(x, y)[3]) > 64)
            .count();
        assert!(moved <= 32, "{moved} pixels of the first stroke's far end moved");
    }

    /// A tester's video: dots left where vector lines were erased, which the eraser never took
    /// after. A line with no length (as a tap of the pen leaves, or a cut at a line's very end)
    /// gave the clip no piece to cut. Such a dot goes when a cut covers it, and one beside the cut
    /// stays as it was (a cut across another piece of its line dropped it).
    #[test]
    fn the_eraser_takes_a_dot_it_covers_and_keeps_one_beside_it() {
        let line = |pts: &[Vec2]| VectorShape::stroked(pts, Rgba::BLACK, 8.0, LineCap::Round, LineJoin::Round);
        let at = Vec2::new(1500.25, 900.75);
        let hair = Vec2::new(1.0e-4, 0.0);
        let dots = [vec![at], vec![at, at], vec![at, at, at], vec![at, at + hair]];
        for (k, dot) in dots.iter().enumerate() {
            for (beside, gone) in [(0.0, true), (30.0, false)] {
                let pts: Vec<Vec2> = dot.iter().map(|p| *p + Vec2::new(beside, 0.0)).collect();
                // with a line of the same shape off to the side, which the cut crosses
                let mut shape = line(&pts);
                shape.subpaths.push(Subpath {
                    points: vec![PathPoint::corner(1480.0, 880.0), PathPoint::corner(1520.0, 880.0)],
                    closed: false,
                });
                let mut art = VectorArt { shapes: vec![shape, line(&pts)].into() };
                let cut = disc(at, 24.0);
                let before = art.clone();
                assert!(erase(&mut art, &[cut], 0.2), "dot {k}, {beside} px aside");
                let dots_left = art
                    .shapes
                    .iter()
                    .flat_map(|s| &s.subpaths)
                    .filter(|s| s.points.iter().all(|p| p.at.distance(pts[0]) < 0.01))
                    .count();
                if gone {
                    assert_eq!(dots_left, 0, "dot {k}: still there after a cut over it: {:?}", art.shapes);
                    assert_eq!(art.shapes.len(), 1, "dot {k}: the dot alone goes");
                } else {
                    assert_eq!(dots_left, 2, "dot {k}, {beside} px aside: {:?}", art.shapes);
                    assert_eq!(art.shapes[1], before.shapes[1], "dot {k}, {beside} px aside: as it was");
                    assert_eq!(art.shapes[0].subpaths[0], before.shapes[0].subpaths[0], "dot {k}: as it was");
                }
            }
        }
    }

    /// A line ending a hair (1 to 30 thousandths of a pixel) past a cut's edge, at all sorts of
    /// places: what the cut leaves there has length, else nothing is left there (a dot of the
    /// line's width showed where it was cut).
    #[test]
    fn a_cut_leaves_no_dot_at_a_line_end_a_hair_past_it() {
        let line = |pts: &[Vec2]| VectorShape::stroked(pts, Rgba::BLACK, 8.0, LineCap::Round, LineJoin::Round);
        let mut dots = Vec::new();
        for i in 0..200 {
            let edge = 300.0 + i as f32 * 7.37;
            let past = 1.0e-3 * (1 + i % 30) as f32;
            let y = 200.0 + i as f32 * 3.1;
            let mut art =
                VectorArt { shapes: vec![line(&[Vec2::new(edge - 60.0, y), Vec2::new(edge + past, y)])].into() };
            let cut = vec![
                Vec2::new(edge - 40.0, y - 20.0),
                Vec2::new(edge, y - 20.0),
                Vec2::new(edge, y + 20.0),
                Vec2::new(edge - 40.0, y + 20.0),
            ];
            assert!(erase(&mut art, &[cut], 0.2));
            for s in art.shapes.iter().flat_map(|s| &s.subpaths) {
                let length: f32 =
                    s.flatten(crate::vector::path::FLATNESS).windows(2).map(|w| w[0].distance(w[1])).sum();
                if length <= DOT {
                    dots.push((edge, past, length));
                }
            }
        }
        assert!(dots.is_empty(), "{} dots left at a cut's edge: {:?}", dots.len(), &dots[..dots.len().min(5)]);
    }

    /// The eraser on a line already cut into many pieces (each piece now clipped on its own, those
    /// away from the cut not at all): how long one cut takes, a debug build's numbers printed.
    #[test]
    fn a_cut_across_a_line_of_many_pieces_is_quick() {
        // a zigzag line cut into 400 pieces, across a 400 x 400 area
        let mut shape = VectorShape::stroked(&[], Rgba::BLACK, 6.0, LineCap::Round, LineJoin::Round);
        shape.subpaths = (0..400)
            .map(|i| {
                let (x, y) = (100.0 + (i % 20) as f32 * 20.0, 100.0 + (i / 20) as f32 * 20.0);
                let pts: Vec<PathPoint> =
                    (0..8).map(|k| PathPoint::corner(x + k as f32 * 2.0, y + (k % 2) as f32 * 3.0)).collect();
                Subpath { points: pts, closed: false }
            })
            .collect();
        // an eraser stroke's outline across the middle, traced as the eraser's is
        let mut stamp = Raster::new(600, 600);
        let path = [Vec2::new(80.0, 290.0), Vec2::new(300.0, 330.0), Vec2::new(520.0, 280.0)];
        VectorShape::stroked(&path, Rgba::BLACK, 50.0, LineCap::Round, LineJoin::Round).draw(&mut stamp);
        let tol = outline_tolerance(0.05);
        let cut: Vec<Vec<Vec2>> =
            trace(&stamp, TRACE_THRESHOLD).iter().map(|c| simplify_closed(c, tol)).filter(|c| c.len() >= 3).collect();
        let start = std::time::Instant::now();
        let mut left = 0;
        for _ in 0..10 {
            let mut art = VectorArt { shapes: vec![shape.clone()].into() };
            assert!(erase(&mut art, &cut, tol));
            left = art.shapes[0].subpaths.len();
        }
        let each = start.elapsed().as_secs_f64() * 100.0;
        eprintln!("a cut across a line of 400 pieces: {each:.2} ms each, {left} pieces left");
        assert!((300..400).contains(&left), "{left} pieces left");
        assert!(each < 250.0, "{each:.2} ms a cut");
    }
}

#[cfg(test)]
#[path = "tools_trace_tests.rs"]
mod trace_tests;
