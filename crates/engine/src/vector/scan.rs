//! Filling outlines with smooth edges: each pixel row is crossed by sixteen lines, and along each
//! line the inside parts (by the winding rule) add their exact length to the pixels they cross.

use crate::geom::{IRect, Vec2};

/// Which parts of crossing outlines count as inside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FillRule {
    /// Inside wherever the outlines wind round the point at all.
    #[default]
    NonZero,
    /// Inside where an odd number of outlines lie around the point.
    EvenOdd,
}

/// Lines per pixel row.
const SUB_ROWS: usize = 16;

/// The most pixels one fill covers (beyond it the fill is cut to the clip).
const MOST_PIXELS: usize = 1 << 26;

/// How much of each pixel of `rect` closed `outlines` cover, 0..1, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Coverage {
    pub rect: IRect,
    pub values: Vec<f32>,
}

impl Coverage {
    pub fn at(&self, x: i32, y: i32) -> f32 {
        if x < self.rect.x0 || y < self.rect.y0 || x >= self.rect.x1 || y >= self.rect.y1 {
            return 0.0;
        }
        let i = (y - self.rect.y0) as usize * self.rect.width() as usize + (x - self.rect.x0) as usize;
        self.values.get(i).copied().unwrap_or(0.0)
    }
}

/// One edge going down (or up) the outline, from top to bottom.
#[derive(Clone, Copy, Debug)]
struct Edge {
    top: f32,
    bottom: f32,
    /// x at `top`, and its change per unit of y.
    x: f32,
    slope: f32,
    /// +1 going down the page, -1 going up.
    winding: i32,
}

/// The bounds of the outlines' points, out to whole pixels.
pub fn bounds(outlines: &[Vec<Vec2>]) -> IRect {
    let mut r: Option<(f32, f32, f32, f32)> = None;
    for p in outlines.iter().flatten().filter(|p| p.is_finite()) {
        r = Some(match r {
            None => (p.x, p.y, p.x, p.y),
            Some((a, b, c, d)) => (a.min(p.x), b.min(p.y), c.max(p.x), d.max(p.y)),
        });
    }
    match r {
        None => IRect::EMPTY,
        Some((x0, y0, x1, y1)) => {
            let clamp = |v: f32| v.clamp(-1.0e7, 1.0e7);
            IRect::new(
                clamp(x0).floor() as i32,
                clamp(y0).floor() as i32,
                clamp(x1).ceil() as i32,
                clamp(y1).ceil() as i32,
            )
        }
    }
}

/// How much of each pixel within `clip` the closed `outlines` cover by `rule`.
pub fn coverage(outlines: &[Vec<Vec2>], rule: FillRule, clip: IRect) -> Coverage {
    let mut rect = bounds(outlines).intersect(clip);
    if (rect.width() as usize).saturating_mul(rect.height() as usize) > MOST_PIXELS {
        rect = IRect::EMPTY;
    }
    let (w, h) = (rect.width() as usize, rect.height() as usize);
    let mut values = vec![0.0f32; w * h];
    if rect.is_empty() {
        return Coverage { rect: IRect::EMPTY, values: Vec::new() };
    }
    let mut edges: Vec<Edge> = Vec::new();
    for outline in outlines {
        let n = outline.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            let (Some(&a), Some(&b)) = (outline.get(i), outline.get((i + 1) % n)) else { continue };
            if !a.is_finite() || !b.is_finite() || a.y == b.y {
                continue;
            }
            let (top, bottom, winding) = if a.y < b.y { (a, b, 1) } else { (b, a, -1) };
            // (an edge wholly above or below the rows filled crosses none of their lines: a long
            // line drawn again within a few tiles sorts only the edges there)
            if bottom.y <= rect.y0 as f32 || top.y >= rect.y1 as f32 {
                continue;
            }
            let slope = (bottom.x - top.x) / (bottom.y - top.y);
            edges.push(Edge { top: top.y, bottom: bottom.y, x: top.x, slope, winding });
        }
    }
    edges.sort_by(|a, b| a.top.total_cmp(&b.top));
    let mut next = 0;
    let mut active: Vec<Edge> = Vec::new();
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    let share = 1.0 / SUB_ROWS as f32;
    for row in 0..h {
        let line = values.get_mut(row * w..(row + 1) * w).unwrap_or_default();
        for k in 0..SUB_ROWS {
            let y = (rect.y0 as f32) + row as f32 + (k as f32 + 0.5) * share;
            while let Some(e) = edges.get(next) {
                if e.top > y {
                    break;
                }
                active.push(*e);
                next += 1;
            }
            active.retain(|e| e.bottom > y);
            crossings.clear();
            crossings.extend(active.iter().filter(|e| e.top <= y).map(|e| (e.x + (y - e.top) * e.slope, e.winding)));
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut wind = 0;
            let mut from = 0.0;
            for &(x, dw) in &crossings {
                let was_in = inside(rule, wind);
                wind += dw;
                let now_in = inside(rule, wind);
                if !was_in && now_in {
                    from = x;
                } else if was_in && !now_in {
                    add_span(line, rect.x0 as f32, from, x, share);
                }
            }
        }
    }
    for v in &mut values {
        *v = v.clamp(0.0, 1.0);
    }
    Coverage { rect, values }
}

fn inside(rule: FillRule, wind: i32) -> bool {
    match rule {
        FillRule::NonZero => wind != 0,
        FillRule::EvenOdd => wind % 2 != 0,
    }
}

/// Adds `amount` × the overlap of `[from, to)` (in canvas x) with each pixel of `line`, which
/// starts at canvas x `x0`.
fn add_span(line: &mut [f32], x0: f32, from: f32, to: f32, amount: f32) {
    let w = line.len() as f32;
    let (a, b) = ((from - x0).clamp(0.0, w), (to - x0).clamp(0.0, w));
    if b <= a {
        return;
    }
    let (first, last) = (a.floor() as usize, (b.ceil() as usize).saturating_sub(1));
    if first == last {
        if let Some(v) = line.get_mut(first) {
            *v += (b - a) * amount;
        }
        return;
    }
    if let Some(v) = line.get_mut(first) {
        *v += (first as f32 + 1.0 - a) * amount;
    }
    for v in line.iter_mut().take(last).skip(first + 1) {
        *v += amount;
    }
    if let Some(v) = line.get_mut(last) {
        *v += (b - last as f32) * amount;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    #[test]
    fn a_square_on_whole_pixels_covers_them_fully_and_nothing_else() {
        let c = coverage(&[square(2.0, 3.0, 6.0, 5.0)], FillRule::NonZero, IRect::new(0, 0, 10, 10));
        assert_eq!(c.rect, IRect::new(2, 3, 6, 5));
        assert!(c.values.iter().all(|v| (v - 1.0).abs() < 1e-5));
        assert_eq!(c.at(1, 3), 0.0);
    }

    #[test]
    fn edges_between_pixels_cover_them_in_part() {
        let c = coverage(&[square(2.5, 2.0, 4.0, 4.0)], FillRule::NonZero, IRect::new(0, 0, 10, 10));
        assert!((c.at(2, 2) - 0.5).abs() < 1e-5);
        assert!((c.at(3, 3) - 1.0).abs() < 1e-5);
        // a triangle's diagonal halves the pixels it crosses
        let t = vec![Vec2::new(0.0, 0.0), Vec2::new(4.0, 0.0), Vec2::new(0.0, 4.0)];
        let c = coverage(&[t], FillRule::NonZero, IRect::new(0, 0, 10, 10));
        assert!((c.at(1, 2) - 0.5).abs() < 0.03, "{}", c.at(1, 2));
        let total: f32 = c.values.iter().sum();
        assert!((total - 8.0).abs() < 0.05, "{total}");
    }

    #[test]
    fn the_winding_rule_decides_overlaps_and_holes() {
        let outer = square(0.0, 0.0, 8.0, 8.0);
        // the same way round: a second layer (non-zero fills it, even-odd leaves a hole)
        let inner = square(2.0, 2.0, 6.0, 6.0);
        let both = [outer.clone(), inner.clone()];
        let nz = coverage(&both, FillRule::NonZero, IRect::new(0, 0, 8, 8));
        let eo = coverage(&both, FillRule::EvenOdd, IRect::new(0, 0, 8, 8));
        assert_eq!(nz.at(4, 4), 1.0);
        assert_eq!(eo.at(4, 4), 0.0);
        // the other way round: a hole either way
        let mut back = inner;
        back.reverse();
        let hole = coverage(&[outer, back], FillRule::NonZero, IRect::new(0, 0, 8, 8));
        assert_eq!(hole.at(4, 4), 0.0);
        assert_eq!(hole.at(1, 1), 1.0);
    }

    #[test]
    fn the_clip_and_bad_points_are_safe() {
        let c = coverage(&[square(-5.0, -5.0, 3.0, 3.0)], FillRule::NonZero, IRect::new(0, 0, 4, 4));
        assert_eq!(c.rect, IRect::new(0, 0, 3, 3));
        let nan = vec![Vec2::new(f32::NAN, 0.0), Vec2::new(1.0, 1.0), Vec2::new(0.0, 2.0)];
        let c = coverage(&[nan], FillRule::NonZero, IRect::new(0, 0, 4, 4));
        assert!(c.values.iter().all(|v| v.is_finite()));
        assert!(coverage(&[], FillRule::NonZero, IRect::new(0, 0, 4, 4)).values.is_empty());
    }
}
