//! The stroke effect: an outline by distance from the layer's edge.
//!
//! Each pixel's distance to the nearest covered pixel (any alpha) and to the nearest pixel not
//! fully covered is found between pixel centres; an outside stroke counts from the first, an
//! inside one from the second, a centred one from both. Narrow strokes look along rows and then
//! columns within a window as wide as the stroke (so their corners reach a little further than
//! their sides); from 45 pixels on the distances are exact.
//!
//! Anti-aliased, the distance near the stroke's soft rim is then taken to the layer's edge itself
//! rather than to the middles of its pixels: a part-covered pixel holds a straight piece of edge
//! across it, set by how much of it is covered and which way its alpha falls off, and a wholly
//! covered (or clear) pixel its sides facing pixels of the other kind. So the rim follows a smooth
//! edge smoothly, at any width, rather than stepping a pixel at a time with the pixels' middles.
//! Without anti-aliasing the stroke stays as hard as the middles make it.
//!
//! Only the distances the alignment reads are found, rows and columns are shared among threads,
//! and a window's search stops once nothing further along can be nearer; the distances are the
//! same to the bit as looking at every pixel of the window.

use super::StrokeAlign;
use super::render::{Img, bands_of, in_bands};
use crate::colour::Rgba;

/// From this width (working pixels) on, distances are found without a window.
const WIDE: f32 = 45.0;
/// What a distance reads as where nothing is found.
pub(super) const FAR: f32 = 2048.0;
/// A row distance (along a row, in whole pixels) where no seed is in the window.
const NONE: u8 = u8::MAX;
/// How far past the stroke's width an anti-aliased stroke fades out (pixels).
pub(super) const RAMP: f32 = 0.9;
/// A little over the farthest a pixel's piece of edge lies from its middle (half its diagonal,
/// 0.707): the distance to the edge is within this of the distance to the nearest seed's middle.
pub(super) const SLACK: f32 = 0.75;

/// Draws a stroke `w` pixels wide round `img`'s covered part, in place (the picture is grown
/// for it already).
pub(super) fn stroke(img: &mut Img, w: f32, align: StrokeAlign, colour: Rgba, anti_alias: bool) {
    if !super::positive(w) || img.w == 0 || img.h == 0 {
        return;
    }
    let (iw, ih) = (img.w, img.h);
    let half = if align == StrokeAlign::Center { w / 2.0 } else { w };
    let n = window(w, half, anti_alias);
    // covered and fully covered as an 8-bit picture holds them: alpha × 255 rounding above 0
    // (from a half on), and below 255 (under 254.5)
    let field = |seed: &(dyn Fn(&[f32; 4]) -> bool + Sync)| {
        let mut seeds = vec![false; iw * ih];
        let px = &img.px;
        in_bands(&mut seeds, iw, &|y0, band| {
            for (s, p) in band.iter_mut().zip(px.get(y0 * iw..).unwrap_or_default()) {
                *s = seed(p);
            }
        });
        let whole = if w >= WIDE { exact(&seeds, iw, ih) } else { windowed(&seeds, iw, ih, n) };
        let edge = anti_alias.then(|| Edge::new(img, &seeds));
        Field { seeds, whole, edge }
    };
    let to_covered = (align != StrokeAlign::Inside).then(|| field(&|p| p[3] * 255.0 >= 0.5));
    let to_open = (align != StrokeAlign::Outside).then(|| field(&|p| p[3] * 255.0 < 254.5));
    let c = colour.clamped();
    let paint = [c.r * c.a, c.g * c.a, c.b * c.a, c.a];
    // the distance from a field for pixel `i` (at `x`, `y`; `own`: its middle lies on the seeds' side
    // of its own piece of edge; `hint`: the piece of edge nearest the pixel before, to start from):
    // to the edge where that makes a difference to an anti-aliased stroke, else to the nearest
    // seed's middle
    let distance = |field: &Option<Field>, i: usize, x: usize, y: usize, own: bool, hint: &mut Option<Piece>| {
        let Some(f) = field else { return FAR };
        let whole = f.whole.get(i).copied().unwrap_or(FAR);
        match &f.edge {
            Some(edge) if in_ramp(whole, half) => edge.near(f, i, (x, y), own, hint),
            _ => whole,
        }
    };
    in_bands(&mut img.px, iw, &|y0, band| {
        let (mut to_covered_hint, mut to_open_hint) = (None, None);
        for (k, p) in band.iter_mut().enumerate() {
            let i = y0 * iw + k;
            let (x, y) = (k % iw, y0 + k / iw);
            let a = p[3];
            let covered = |hint: &mut Option<Piece>| distance(&to_covered, i, x, y, a >= 0.5, hint);
            let open = |hint: &mut Option<Piece>| distance(&to_open, i, x, y, a <= 0.5, hint);
            let d = match align {
                StrokeAlign::Outside => covered(&mut to_covered_hint),
                StrokeAlign::Inside => open(&mut to_open_hint),
                StrokeAlign::Center => covered(&mut to_covered_hint).max(open(&mut to_open_hint)),
            };
            let Some(mut cov) = coverage(d, half, anti_alias) else {
                continue;
            };
            if anti_alias && align == StrokeAlign::Center {
                cov *= 1.0 - (2.0 - w).max(0.0) * 0.6 * (p[3] - 0.5).abs();
            }
            let s = paint.map(|v| v * cov);
            *p = match align {
                // the layer over its stroke
                StrokeAlign::Outside => over(*p, s),
                StrokeAlign::Center => over(s, *p),
                // the stroke over the layer's colour made opaque, kept within the layer
                StrokeAlign::Inside => {
                    let a = p[3];
                    if a <= 0.0 {
                        [0.0; 4]
                    } else {
                        let opaque = [p[0] / a, p[1] / a, p[2] / a, 1.0];
                        over(s, opaque).map(|v| v * a)
                    }
                }
            };
        }
    });
}

/// `top` over `under`, both premultiplied.
fn over(top: [f32; 4], under: [f32; 4]) -> [f32; 4] {
    let keep = 1.0 - top[3];
    [top[0] + under[0] * keep, top[1] + under[1] * keep, top[2] + under[2] * keep, top[3] + under[3] * keep]
}

/// How far (whole pixels along a row or a column) the narrow strokes' window looks, for a stroke
/// `w` wide reaching `half` from the edge: as wide as the stroke, and anti-aliased one more, and
/// far enough to find every seed a pixel the stroke's soft rim reaches can be measured from.
pub(super) fn window(w: f32, half: f32, anti_alias: bool) -> usize {
    let n = (w.floor() as usize).max(1) + usize::from(anti_alias);
    if anti_alias { n.max((half + RAMP + SLACK).floor().clamp(0.0, 1.0e6) as usize) } else { n }
}

/// Whether a pixel `whole` from the nearest seed's middle may lie on an anti-aliased stroke's soft
/// rim, `half` from the edge (its distance to the edge is within [`SLACK`] of `whole`): elsewhere
/// it is surely within the stroke or surely past it, and `whole` tells which as well.
pub(super) fn in_ramp(whole: f32, half: f32) -> bool {
    whole >= half - SLACK && whole <= half + RAMP + SLACK
}

/// How much of the stroke's colour a pixel `d` from the edge takes, for a stroke reaching `half`
/// from it: anti-aliased, all of it to `half` and fading out over [`RAMP`] past it; else all of it
/// to `half` + 1. None where it takes none.
pub(super) fn coverage(d: f32, half: f32, anti_alias: bool) -> Option<f32> {
    if anti_alias {
        if d >= half + RAMP {
            return None;
        }
        let t = ((d - half) / RAMP).clamp(0.0, 1.0);
        Some(1.0 - t * t * (3.0 - 2.0 * t))
    } else {
        (d <= half + 1.0).then_some(1.0)
    }
}

/// The distances one kind of pixel (covered ones, or ones not fully covered) gives a stroke.
struct Field {
    /// Which pixels are of the kind (the seeds).
    seeds: Vec<bool>,
    /// Each pixel's distance to the nearest seed's middle.
    whole: Vec<f32>,
    /// Where the edge of the seeds runs, for an anti-aliased stroke.
    edge: Option<Edge>,
}

/// Where the edge of a kind of pixel runs: the pieces of it its border pixels hold, row by row.
struct Edge {
    h: usize,
    /// Whether each pixel is a seed with a pixel of the other kind among its eight neighbours.
    border: Vec<bool>,
    /// The pieces, row by row and along each row, with the column of the pixel holding each.
    pieces: Vec<(u32, Piece)>,
    /// Where each row's pieces start in `pieces` (and where the last one's end).
    rows: Vec<usize>,
    /// For each row, where in `pieces` those from each [`BUCKET`] columns on start: `per_row` a row.
    buckets: Vec<u32>,
    per_row: usize,
}

/// How many columns a row's pieces are indexed by at a time.
const BUCKET: usize = 8;

impl Edge {
    /// The edge of the pixels `seeds` marks in `img`, its border pixels found and their pieces
    /// made, rows shared among threads.
    fn new(img: &Img, seeds: &[bool]) -> Edge {
        let (w, h) = (img.w, img.h);
        let mut border = vec![false; w * h];
        let row_of = |y: usize| seeds.get(y * w..(y + 1) * w).unwrap_or_default();
        let mut made = bands_of(&mut border, w, &|y0, band| {
            let mut found: Vec<(u32, u32, Piece)> = Vec::new();
            let mut held = Vec::new();
            for (dy, row) in band.chunks_mut(w.max(1)).enumerate() {
                let y = y0 + dy;
                // the row and those either side of it (none past the picture)
                let (above, here, below) =
                    (y.checked_sub(1).map(row_of), row_of(y), (y + 1 < h).then(|| row_of(y + 1)));
                let other = |r: Option<&[bool]>, x: usize| {
                    r.is_some_and(|r| r.get(x.saturating_sub(1)..(x + 2).min(w)).is_some_and(|s| s.contains(&false)))
                };
                for (x, b) in row.iter_mut().enumerate() {
                    if here.get(x) != Some(&true) || !(other(above, x) || other(Some(here), x) || other(below, x)) {
                        continue;
                    }
                    *b = true;
                    held.clear();
                    pieces_of(img, seeds, x, y, &mut held);
                    found.extend(held.iter().map(|p| (y as u32, x as u32, *p)));
                }
            }
            found
        });
        made.sort_by_key(|(y0, _)| *y0);
        let mut rows = vec![0usize; h + 1];
        let mut pieces = Vec::with_capacity(made.iter().map(|(_, f)| f.len()).sum());
        for (_, found) in made {
            for (y, x, p) in found {
                if let Some(r) = rows.get_mut(y as usize + 1) {
                    *r += 1;
                }
                pieces.push((x, p));
            }
        }
        for y in 0..h {
            let before = rows.get(y).copied().unwrap_or(0);
            if let Some(r) = rows.get_mut(y + 1) {
                *r += before;
            }
        }
        let per_row = w.div_ceil(BUCKET) + 1;
        let mut buckets = vec![0u32; h * per_row];
        for (y, row) in buckets.chunks_mut(per_row).enumerate() {
            let (mut j, to) = (rows.get(y).copied().unwrap_or(0), rows.get(y + 1).copied().unwrap_or(0));
            for (k, b) in row.iter_mut().enumerate() {
                while j < to && pieces.get(j).is_some_and(|(cx, _)| (*cx as usize) < k * BUCKET) {
                    j += 1;
                }
                *b = j as u32;
            }
        }
        Edge { h, border, pieces, rows, buckets, per_row }
    }

    /// The distance from pixel `i` (at `x`, `y`) to the edge of `field`'s seeds; nought where it is
    /// a seed itself away from the border, or on the border with its middle on the seeds' side of
    /// its own piece of edge (`own`). `hint` (a piece of the edge, the nearest one to the pixel
    /// before) starts the search, which then looks no further than a nearer piece could be; it is
    /// left the nearest piece found.
    fn near(&self, field: &Field, i: usize, (x, y): (usize, usize), own: bool, hint: &mut Option<Piece>) -> f32 {
        let whole = field.whole.get(i).copied().unwrap_or(FAR);
        if field.seeds.get(i) == Some(&true) && (own || self.border.get(i) != Some(&true)) {
            return 0.0;
        }
        // the nearest seed's pieces are within SLACK of its middle, so no piece of a pixel further
        // than this from the pixel can be the nearest
        let r = whole + 2.0 * SLACK;
        let reach = r.floor().clamp(0.0, 1.0e6) as isize;
        let (px, py) = (x as f32, y as f32);
        // the least squared distance yet, and how many pixels away (across or down) a piece
        // nearer than that can still be held: a pixel's pieces lie within it
        let mut best = hint.map_or(FAR * FAR, |h| h.squared_distance(px, py));
        let mut within = reach.min(reach_of(best));
        // rows outward from the pixel's own, both ways
        for dy in std::iter::once(0).chain((1..=reach).flat_map(|k| [-k, k])) {
            if dy.abs() > within {
                break;
            }
            let yy = y as isize + dy;
            let left = r * r - (dy * dy) as f32;
            if yy < 0 || yy as usize >= self.h || left < 0.0 {
                continue;
            }
            let span = (left.sqrt().floor() as isize).min(within);
            let (lo, hi) = (x as isize - span, x as isize + span);
            let bucket = (lo.max(0) as usize / BUCKET).min(self.per_row - 1);
            let from = self.buckets.get(yy as usize * self.per_row + bucket).map_or(0, |b| *b as usize);
            let to = self.rows.get(yy as usize + 1).copied().unwrap_or(from);
            for (cx, piece) in self.pieces.get(from..to).unwrap_or_default() {
                let cx = *cx as isize;
                if cx > hi {
                    break;
                }
                if cx < lo {
                    continue;
                }
                let d = piece.squared_distance(px, py);
                if d < best {
                    best = d;
                    within = reach_of(best);
                    *hint = Some(*piece);
                }
            }
        }
        if best < FAR * FAR { best.sqrt() } else { whole }
    }
}

/// How many pixels away (across or down) a pixel can hold a piece of edge nearer than `squared`
/// (a squared distance): its pieces lie within it, half a pixel either way of its middle (and a
/// hair more, for rounding).
fn reach_of(squared: f32) -> isize {
    (squared.sqrt() + 0.5 + 1.0e-3).floor().clamp(0.0, 1.0e6) as isize
}

/// A straight piece of a layer's edge, from one end to the other (a point where they meet), in
/// working pixels (a pixel's middle at its column and row).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Piece {
    /// One end, the way to the other, and one over its squared length (nought for a point).
    a: [f32; 2],
    d: [f32; 2],
    inv: f32,
}

impl Piece {
    /// The piece from `a` to `b`.
    fn new(a: [f32; 2], b: [f32; 2]) -> Piece {
        let d = [b[0] - a[0], b[1] - a[1]];
        let long = d[0] * d[0] + d[1] * d[1];
        Piece { a, d, inv: if long > 0.0 { 1.0 / long } else { 0.0 } }
    }

    /// The squared distance from (`x`, `y`) to the nearest point of the piece.
    pub(super) fn squared_distance(&self, x: f32, y: f32) -> f32 {
        let (qx, qy) = (x - self.a[0], y - self.a[1]);
        let t = ((qx * self.d[0] + qy * self.d[1]) * self.inv).clamp(0.0, 1.0);
        let (ex, ey) = (qx - t * self.d[0], qy - t * self.d[1]);
        ex * ex + ey * ey
    }
}

/// The pieces of edge the border pixel at `x`, `y` holds (a seed, `seeds` marking its kind, with
/// one that is not among its eight neighbours, pixels past the picture counting as neither),
/// added to `out`. Part covered: the straight edge that leaves as much of it
/// covered, across it at right angles to the way its alpha falls off (round its eight neighbours),
/// within the pixel; its middle alone where its alpha falls off no way. Wholly covered or clear:
/// its sides that face a pixel of the other kind, and its corners that meet one only across the
/// corner.
pub(super) fn pieces_of(img: &Img, seeds: &[bool], x: usize, y: usize, out: &mut Vec<Piece>) {
    let (w, h) = (img.w, img.h);
    let (cx, cy) = (x as f32, y as f32);
    let (x, y) = (x as isize, y as isize);
    let a = img.at(x, y)[3];
    let level = a * 255.0;
    if (0.5..254.5).contains(&level) {
        let al = |i: isize, j: isize| img.at(x + i, y + j)[3];
        let gx = (al(1, -1) + 2.0 * al(1, 0) + al(1, 1)) - (al(-1, -1) + 2.0 * al(-1, 0) + al(-1, 1));
        let gy = (al(-1, 1) + 2.0 * al(0, 1) + al(1, 1)) - (al(-1, -1) + 2.0 * al(0, -1) + al(1, -1));
        let g = gx.hypot(gy);
        if g <= 1.0e-6 {
            out.push(Piece::new([cx, cy], [cx, cy]));
            return;
        }
        // pointing out of the covered part, the edge this far along it from the middle
        let (nx, ny) = (-gx / g, -gy / g);
        let s = edge_offset(a, nx, ny);
        let (ex, ey) = (s * nx, s * ny);
        let (tx, ty) = (-ny, nx);
        // the part of the edge's line within the pixel
        let (mut lo, mut hi) = (f32::NEG_INFINITY, f32::INFINITY);
        for (e, t) in [(ex, tx), (ey, ty)] {
            if t.abs() > 1.0e-6 {
                let (p, q) = ((-0.5 - e) / t, (0.5 - e) / t);
                lo = lo.max(p.min(q));
                hi = hi.min(p.max(q));
            }
        }
        let within = lo <= hi && lo.is_finite() && hi.is_finite();
        if !within {
            (lo, hi) = (0.0, 0.0);
        }
        out.push(Piece::new([cx + ex + lo * tx, cy + ey + lo * ty], [cx + ex + hi * tx, cy + ey + hi * ty]));
        return;
    }
    let at = |i: isize, j: isize| -> Option<bool> {
        let (x, y) = (x + i, y + j);
        (x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h)
            .then(|| seeds.get(y as usize * w + x as usize) == Some(&true))
    };
    for (i, j) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        if at(i, j) == Some(false) {
            let (mx, my) = (cx + i as f32 / 2.0, cy + j as f32 / 2.0);
            let (sx, sy) = (j as f32 / 2.0, i as f32 / 2.0);
            out.push(Piece::new([mx - sx, my - sy], [mx + sx, my + sy]));
        }
    }
    for (i, j) in [(1, 1), (-1, 1), (1, -1), (-1, -1)] {
        if at(i, j) == Some(false) && at(i, 0) == Some(true) && at(0, j) == Some(true) {
            let corner = [cx + i as f32 / 2.0, cy + j as f32 / 2.0];
            out.push(Piece::new(corner, corner));
        }
    }
}

/// How far along `n` (a unit direction pointing out of the covered part) from a pixel's middle a
/// straight edge at right angles to it lies that leaves `a` of the pixel covered: the area a
/// half-plane cuts from a unit square, worked back.
pub(super) fn edge_offset(a: f32, nx: f32, ny: f32) -> f32 {
    let a = a.clamp(0.0, 1.0);
    let (u, v) = (nx.abs().min(ny.abs()), nx.abs().max(ny.abs()));
    if u <= 1.0e-6 {
        return a - 0.5;
    }
    // the edge cuts a corner off until this much is covered (and from as much short of all)
    let corner = u / (2.0 * v);
    let half = (u + v) / 2.0;
    if a < corner {
        (2.0 * u * v * a).sqrt() - half
    } else if a > 1.0 - corner {
        half - (2.0 * u * v * (1.0 - a)).sqrt()
    } else {
        (a - 0.5) * v
    }
}

/// Each pixel's distance to the nearest `seed` pixel, looking `n` pixels along its row and then
/// `n` along its column; [`FAR`] where none is in reach.
fn windowed(seed: &[bool], w: usize, h: usize, n: usize) -> Vec<f32> {
    let n = n.min(usize::from(NONE) - 1);
    // along the rows: the nearest seed either way, if within `n`
    let mut row = vec![NONE; w * h];
    in_bands(&mut row, w, &|y0, band| {
        for (dy, out) in band.chunks_mut(w.max(1)).enumerate() {
            let seeds = seed.get((y0 + dy) * w..(y0 + dy + 1) * w).unwrap_or_default();
            let mut last: Option<usize> = None;
            for (x, (o, s)) in out.iter_mut().zip(seeds).enumerate() {
                if *s {
                    last = Some(x);
                }
                if let Some(l) = last.filter(|l| x - l <= n) {
                    *o = (x - l) as u8;
                }
            }
            let mut next: Option<usize> = None;
            for (x, (o, s)) in out.iter_mut().zip(seeds).enumerate().rev() {
                if *s {
                    next = Some(x);
                }
                if let Some(r) = next.filter(|r| r - x <= n) {
                    *o = (*o).min((r - x) as u8);
                }
            }
        }
    });
    // then down the columns: the nearest of the rows' distances, `j` rows away; the search goes
    // out from the pixel's own row and stops once rows that far can't be nearer (a distance
    // `j` rows away is at least `j`)
    let span = 2 * n + 1;
    let ni = n as isize;
    let table: Vec<f32> = (0..=n).flat_map(|d| (-ni..=ni).map(move |j| (d as f32).hypot(j as f32))).collect();
    let at = |d: u8, j: isize| table.get(usize::from(d) * span + (j + ni) as usize).copied().unwrap_or(FAR);
    let mut out = vec![FAR; w * h];
    in_bands(&mut out, w, &|y0, band| {
        for (dy, out) in band.chunks_mut(w.max(1)).enumerate() {
            let y = (y0 + dy) as isize;
            let row_at = |j: isize| {
                let yy = y + j;
                (yy >= 0 && (yy as usize) < h).then(|| row.get(yy as usize * w..(yy as usize + 1) * w)).flatten()
            };
            let rows: Vec<Option<&[u8]>> = (-ni..=ni).map(row_at).collect();
            let row_j = |j: isize| rows.get((j + ni) as usize).copied().flatten();
            for (x, o) in out.iter_mut().enumerate() {
                let mut best = FAR;
                for j in 0..=ni {
                    if j as f32 >= best {
                        break;
                    }
                    for j in if j == 0 { [0, 0] } else { [-j, j] } {
                        if let Some(&d) = row_j(j).and_then(|r| r.get(x)).filter(|d| **d != NONE) {
                            best = best.min(at(d, j));
                        }
                    }
                }
                *o = best;
            }
        }
    });
    out
}

/// Each pixel's exact distance to the nearest `seed` pixel ([`FAR`] when there is none): the
/// squared distances along rows, then the lower envelope of parabolas down each column.
fn exact(seed: &[bool], w: usize, h: usize) -> Vec<f32> {
    let inf = 1.0e20f64;
    // along each row, both ways; then laid out column by column (a column a row)
    let mut f = vec![inf; w * h];
    in_bands(&mut f, w, &|y0, band| {
        for (dy, out) in band.chunks_mut(w.max(1)).enumerate() {
            let seeds = seed.get((y0 + dy) * w..(y0 + dy + 1) * w).unwrap_or_default();
            let mut last: Option<usize> = None;
            for (x, (v, s)) in out.iter_mut().zip(seeds).enumerate() {
                if *s {
                    last = Some(x);
                }
                if let Some(l) = last {
                    *v = ((x - l) as f64).powi(2);
                }
            }
            last = None;
            for (x, (v, s)) in out.iter_mut().zip(seeds).enumerate().rev() {
                if *s {
                    last = Some(x);
                }
                if let Some(l) = last {
                    *v = v.min(((l - x) as f64).powi(2));
                }
            }
        }
    });
    let columns = transposed(&f, w, h, inf);
    let mut by_column = vec![FAR; w * h];
    in_bands(&mut by_column, h, &|x0, band| {
        let mut scratch = Envelope::default();
        let mut d = vec![0.0f64; h];
        for (dx, out) in band.chunks_mut(h.max(1)).enumerate() {
            let column = columns.get((x0 + dx) * h..(x0 + dx + 1) * h).unwrap_or_default();
            scratch.lower(column, &mut d);
            for (o, v) in out.iter_mut().zip(&d) {
                *o = if *v >= inf / 2.0 { FAR } else { (v.sqrt() as f32).min(FAR) };
            }
        }
    });
    transposed(&by_column, h, w, FAR)
}

/// `src` (rows of `w`, `h` of them) laid out column by column: `h`-long rows, `w` of them.
fn transposed<T: Copy + Send + Sync>(src: &[T], w: usize, h: usize, fill: T) -> Vec<T> {
    let mut out = vec![fill; w * h];
    in_bands(&mut out, h, &|x0, band| {
        let cols = band.len() / h.max(1);
        for y in 0..h {
            let from = src.get(y * w + x0..y * w + x0 + cols).unwrap_or_default();
            for (dx, v) in from.iter().enumerate() {
                if let Some(o) = band.get_mut(dx * h + y) {
                    *o = *v;
                }
            }
        }
    });
    out
}

/// The parabolas kept by the lower envelope, kept between lines so as not to be made again.
#[derive(Default)]
struct Envelope {
    finite: Vec<usize>,
    v: Vec<usize>,
    z: Vec<f64>,
}

impl Envelope {
    /// The squared distance transform of one line: `d[q]` = min over p of (q − p)² + f[p] (the
    /// lower envelope of the parabolas rooted at each finite `f[p]`).
    fn lower(&mut self, f: &[f64], d: &mut [f64]) {
        let inf = 1.0e20f64;
        let fq = |q: usize| f.get(q).copied().unwrap_or(inf);
        self.finite.clear();
        self.finite.extend((0..f.len()).filter(|&q| fq(q) < inf));
        let Some((&first, rest)) = self.finite.split_first() else {
            d.iter_mut().for_each(|x| *x = inf);
            return;
        };
        // the parabolas kept, and where each starts to be the lowest
        let (v, z) = (&mut self.v, &mut self.z);
        v.clear();
        z.clear();
        v.push(first);
        z.push(f64::NEG_INFINITY);
        for &q in rest {
            while let (Some(&p), Some(&from)) = (v.last(), z.last()) {
                let s = ((fq(q) + (q * q) as f64) - (fq(p) + (p * p) as f64)) / (2.0 * (q as f64 - p as f64));
                if s <= from && v.len() > 1 {
                    v.pop();
                    z.pop();
                    continue;
                }
                v.push(q);
                z.push(s);
                break;
            }
        }
        let mut j = 0usize;
        for (q, out) in d.iter_mut().enumerate() {
            while z.get(j + 1).is_some_and(|s| *s < q as f64) {
                j += 1;
            }
            let p = v.get(j).copied().unwrap_or(first);
            *out = (q as f64 - p as f64).powi(2) + fq(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_and_windowed_distances_agree_within_the_window() {
        let (w, h) = (40, 30);
        let mut seed = vec![false; w * h];
        for (x, y) in [(5, 5), (30, 20), (20, 10)] {
            seed[y * w + x] = true;
        }
        let e = exact(&seed, w, h);
        let n = windowed(&seed, w, h, 6);
        for y in 0..h {
            for x in 0..w {
                let truth = [(5, 5), (30, 20), (20, 10)]
                    .iter()
                    .map(|&(sx, sy)| ((x as f32 - sx as f32).powi(2) + (y as f32 - sy as f32).powi(2)).sqrt())
                    .fold(f32::MAX, f32::min);
                assert!((e[y * w + x] - truth).abs() < 1e-3, "{x},{y}: {} vs {truth}", e[y * w + x]);
                if truth <= 6.0 {
                    assert!((n[y * w + x] - truth).abs() < 1e-3);
                }
            }
        }
        assert!(exact(&[false; 4], 2, 2).iter().all(|d| *d == FAR));
    }
}
