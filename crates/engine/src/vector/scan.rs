//! Filling outlines with smooth edges: each pixel row is crossed by sixteen lines, and along each
//! line the inside parts (by the winding rule) add their exact length to the pixels they cross.
//! A row is summed once, after its sixteen lines: see [`Row`].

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
    let mut whole = Coverage { rect: IRect::EMPTY, values: Vec::new() };
    let all = |_, bottom| bottom;
    fill(outlines, rule, clip, all, |made| {
        whole = std::mem::replace(made, Coverage { rect: IRect::EMPTY, values: Vec::new() });
    });
    whole
}

/// [`coverage`] a row of tiles at a time, from the top: `each` is given the part of it in each (its
/// rows to the tiles' edge), the one buffer used for all of them. A long line's box is mostly what
/// it doesn't touch: kept whole, the box was made, gone over and let go of for every line of a
/// drawing.
pub fn coverage_in_bands(outlines: &[Vec<Vec2>], rule: FillRule, clip: IRect, mut each: impl FnMut(&Coverage)) {
    let t = crate::raster::TILE as i32;
    fill(outlines, rule, clip, |y, bottom| ((y.div_euclid(t) + 1) * t).min(bottom), |band| each(band));
}

/// The box `outlines` filled by `rule` cover within `clip`, row by row from the top, `each` given
/// every band of rows as it is filled: from row `y` to the one `end_of` says (given `y` and the box's
/// bottom).
fn fill(
    outlines: &[Vec<Vec2>],
    rule: FillRule,
    clip: IRect,
    end_of: impl Fn(i32, i32) -> i32,
    mut each: impl FnMut(&mut Coverage),
) {
    let rect = bounds(outlines).intersect(clip);
    if rect.is_empty() || (rect.width() as usize).saturating_mul(rect.height() as usize) > MOST_PIXELS {
        return;
    }
    let w = rect.width() as usize;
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
    let mut sums = Row::new(w);
    let mut band = Coverage { rect, values: Vec::new() };
    let mut from_row = rect.y0;
    while from_row < rect.y1 {
        let end = end_of(from_row, rect.y1).clamp(from_row + 1, rect.y1);
        band.rect = IRect::new(rect.x0, from_row, rect.x1, end);
        let pixels = w * (end - from_row) as usize;
        if band.values.capacity() < pixels {
            // (memory the system hands over clear: rows no line crosses are never written)
            band.values = vec![0.0; pixels];
        } else {
            band.values.clear();
            band.values.resize(pixels, 0.0);
        }
        for (row, line) in ((from_row - rect.y0) as usize..).zip(band.values.chunks_exact_mut(w)) {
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
                crossings
                    .extend(active.iter().filter(|e| e.top <= y).map(|e| (e.x + (y - e.top) * e.slope, e.winding)));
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
                        sums.add_span(k, rect.x0 as f32, from, x, share);
                    }
                }
            }
            sums.sum_into(line, share);
        }
        each(&mut band);
        from_row = end;
    }
}

fn inside(rule: FillRule, wind: i32) -> bool {
    match rule {
        FillRule::NonZero => wind != 0,
        FillRule::EvenOdd => wind % 2 != 0,
    }
}

/// One pixel row's sums while its sixteen lines cross it. A line writes nothing into the pixels it
/// covers whole: it only turns its bit at the two ends of their run. The pixels a line covers in
/// part keep the amount, with the line's number. After the last line the row is summed once: a
/// pixel only ever covered whole gets its count of lines, and one covered in part by any line
/// gets its amounts added in the lines' order. Both come to the same sums, to the bit, as every
/// line adding to every pixel as it went, sixteen times over.
struct Row {
    /// Per pixel (and one past the last): the lines whose whole cover starts or stops here.
    turns: Vec<u16>,
    /// A bit per entry of `turns` that was turned, 64 to a word: the row is walked by these.
    turned: Vec<u64>,
    /// The amounts of pixels covered in part, in the order met: (pixel, line, amount).
    parts: Vec<(usize, u32, f32)>,
    /// The first and last entry turned in this row (`first > last`: none yet).
    first: usize,
    last: usize,
}

impl Row {
    /// A row `w` pixels long.
    fn new(w: usize) -> Self {
        Row { turns: vec![0; w + 1], turned: vec![0; w / 64 + 1], parts: Vec::new(), first: usize::MAX, last: 0 }
    }

    /// Notes `amount` × the overlap of `[from, to)` (in canvas x) with each pixel of the row,
    /// which starts at canvas x `x0`, for the row's line `k`. One line's spans never overlap.
    fn add_span(&mut self, k: usize, x0: f32, from: f32, to: f32, amount: f32) {
        let pixels = self.turns.len().saturating_sub(1);
        let w = pixels as f32;
        let (a, b) = ((from - x0).clamp(0.0, w), (to - x0).clamp(0.0, w));
        if b <= a {
            return;
        }
        let (first, last) = (a.floor() as usize, (b.ceil() as usize).saturating_sub(1));
        if first == last {
            self.part(first, k, (b - a) * amount);
            return;
        }
        self.part(first, k, (first as f32 + 1.0 - a) * amount);
        // the pixels between the two ends are covered whole
        let (start, end) = (first + 1, last.min(pixels));
        if start < end {
            for at in [start, end] {
                if let (Some(t), Some(word)) = (self.turns.get_mut(at), self.turned.get_mut(at / 64)) {
                    *t ^= 1 << k;
                    *word |= 1 << (at % 64);
                }
            }
            self.first = self.first.min(start);
            self.last = self.last.max(end);
        }
        self.part(last, k, (b - last as f32) * amount);
    }

    /// Notes that line `k` covers `pixel` in part, by `amount`.
    fn part(&mut self, pixel: usize, k: usize, amount: f32) {
        if pixel + 1 < self.turns.len() {
            self.parts.push((pixel, k as u32, amount));
        }
    }

    /// Sums the row's notes into `line` (all zero before), each pixel kept within 0..1, and clears
    /// them for the next row. `share` is what one line adds to a pixel it covers whole.
    fn sum_into(&mut self, line: &mut [f32], share: f32) {
        // (the sort keeps the lines' order within a pixel)
        self.parts.sort_by_key(|p| p.0);
        let mut next = 0;
        // from turn to turn along the row: the pixels between two are covered whole by the same
        // lines. Sixteenths add up exactly, so their count times the share is what adding them
        // one by one came to.
        let (mut on, mut from) = (0u16, 0);
        let words = if self.first > self.last { 0..0 } else { self.first / 64..self.last / 64 + 1 };
        for word in words {
            let mut bits = self.turned.get_mut(word).map(std::mem::take).unwrap_or(0);
            while bits != 0 {
                let at = word * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                if on != 0
                    && let Some(run) = line.get_mut(from..at)
                {
                    run.fill(on.count_ones() as f32 * share);
                }
                next = sum_parts(&self.parts, next, at, on, line, share);
                on ^= self.turns.get_mut(at).map(std::mem::take).unwrap_or(0);
                from = at;
            }
        }
        // (past the last turn no line covers a pixel whole)
        sum_parts(&self.parts, next, usize::MAX, 0, line, share);
        self.parts.clear();
        (self.first, self.last) = (usize::MAX, 0);
    }
}

/// Sums the pixels before `until` that some line covers in part, from `parts[next]` on (sorted by
/// pixel, a pixel's amounts in the lines' order), where the lines in `whole` cover them whole:
/// each line's amount in turn, as they were added before. Gives back where it stopped.
fn sum_parts(
    parts: &[(usize, u32, f32)],
    mut next: usize,
    until: usize,
    whole: u16,
    line: &mut [f32],
    share: f32,
) -> usize {
    let low = |k: u32| (1u32 << k.min(16)) - 1;
    let whole = u32::from(whole);
    while let Some(&(pixel, ..)) = parts.get(next)
        && pixel < until
    {
        let (mut v, mut done) = (0.0f32, 0);
        while let Some(&(p, k, amount)) = parts.get(next)
            && p == pixel
        {
            for _ in 0..(whole & low(k) & !low(done)).count_ones() {
                v += share;
            }
            v += amount;
            done = k;
            next += 1;
        }
        for _ in 0..(whole & !low(done)).count_ones() {
            v += share;
        }
        if let Some(out) = line.get_mut(pixel) {
            *out = v.clamp(0.0, 1.0);
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fill as it was before each row was summed once, kept to compare the pixels against:
    /// every line added to every pixel of its spans as it went.
    fn old_coverage(outlines: &[Vec<Vec2>], rule: FillRule, clip: IRect) -> Coverage {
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
                crossings
                    .extend(active.iter().filter(|e| e.top <= y).map(|e| (e.x + (y - e.top) * e.slope, e.winding)));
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
                        old_add_span(line, rect.x0 as f32, from, x, share);
                    }
                }
            }
        }
        for v in &mut values {
            *v = v.clamp(0.0, 1.0);
        }
        Coverage { rect, values }
    }

    /// Adds `amount` × the overlap of `[from, to)` (in canvas x) with each pixel of `line`, which
    /// starts at canvas x `x0`.
    fn old_add_span(line: &mut [f32], x0: f32, from: f32, to: f32, amount: f32) {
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

    /// A small repeatable source of numbers in 0..1.
    struct Dice(u32);

    impl Dice {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            (self.0 >> 8) as f32 / (1u32 << 24) as f32
        }
    }

    /// Lines of every cap and join, curves, fills that cross themselves, holes, slivers and
    /// shapes on and off the pixel edges: (what it is, its outlines).
    fn many_shapes() -> Vec<(String, Vec<Vec<Vec2>>)> {
        use crate::brush::{LineCap, LineJoin};
        use crate::colour::Rgba;
        use crate::vector::VectorShape;
        let mut all: Vec<(String, Vec<Vec<Vec2>>)> = Vec::new();
        let straight = vec![Vec2::new(20.3, 30.7), Vec2::new(250.9, 61.2)];
        let upright = vec![Vec2::new(70.5, 10.25), Vec2::new(71.0, 200.0)];
        let level = vec![Vec2::new(5.0, 100.5), Vec2::new(300.0, 100.5)];
        let zigzag: Vec<Vec2> =
            (0..14).map(|i| Vec2::new(12.0 + i as f32 * 21.3, if i % 2 == 0 { 40.2 } else { 150.9 })).collect();
        let curve: Vec<Vec2> = (0..160)
            .map(|i| {
                let t = i as f32 * 0.05;
                Vec2::new(130.0 + (60.0 + t * 9.0) * t.cos(), 140.0 + (40.0 + t * 7.0) * (t * 1.3).sin())
            })
            .collect();
        for (name, pts) in
            [("straight", &straight), ("upright", &upright), ("level", &level), ("zigzag", &zigzag), ("curve", &curve)]
        {
            for cap in [LineCap::Butt, LineCap::Round, LineCap::Square] {
                for join in [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel] {
                    for width in [0.4f32, 1.0, 3.3, 20.0, 50.0] {
                        let line = VectorShape::stroked(pts, Rgba::BLACK, width, cap, join);
                        all.push((format!("a {name} line {width} wide, {cap:?} {join:?}"), line.stroke_outlines()));
                    }
                }
            }
        }
        // fills: a star crossing itself, a ring, squares on and off the pixel edges, slivers
        let star: Vec<Vec2> = (0..5)
            .map(|i| {
                let a = i as f32 * 2.0 * std::f32::consts::TAU / 5.0;
                Vec2::new(100.3 + 90.0 * a.sin(), 100.7 - 90.0 * a.cos())
            })
            .collect();
        let round = |cx: f32, cy: f32, r: f32, back: bool| -> Vec<Vec2> {
            let mut c: Vec<Vec2> = (0..48)
                .map(|i| {
                    let a = i as f32 * std::f32::consts::TAU / 48.0;
                    Vec2::new(cx + r * a.cos(), cy + r * a.sin())
                })
                .collect();
            if back {
                c.reverse();
            }
            c
        };
        all.push(("a star".into(), vec![star]));
        all.push(("a ring".into(), vec![round(90.5, 80.25, 70.0, false), round(95.0, 84.0, 40.0, true)]));
        all.push((
            "two rounds over each other".into(),
            vec![round(80.0, 80.0, 60.0, false), round(130.0, 90.0, 60.0, false)],
        ));
        all.push(("a square on the pixels".into(), vec![square(64.0, 64.0, 192.0, 128.0)]));
        all.push(("a square off the pixels".into(), vec![square(63.5, 10.1, 130.25, 77.9)]));
        all.push(("a sliver within a pixel".into(), vec![square(10.2, 10.3, 10.6, 40.4)]));
        all.push(("a sliver across a row".into(), vec![square(3.3, 70.4, 260.1, 70.55)]));
        all.push((
            "squares a hair apart".into(),
            vec![square(10.0, 10.0, 20.5, 30.0), square(20.5, 10.0, 31.2, 30.0), square(31.7, 12.0, 31.9, 28.0)],
        ));
        // crumpled outlines with many crossings in a row
        let mut dice = Dice(0x2545_f491);
        for n in [5usize, 12, 40, 150] {
            for size in [3.0f32, 40.0, 300.0] {
                let crumple: Vec<Vec2> =
                    (0..n).map(|_| Vec2::new(7.3 + dice.next() * size, 9.1 + dice.next() * size)).collect();
                all.push((format!("{n} points crumpled in {size} px"), vec![crumple]));
            }
        }
        all
    }

    #[test]
    fn a_row_summed_once_gives_the_pixels_every_line_adding_as_it_went_gave_to_the_bit() {
        let (mut fills, mut whole, mut part) = (0usize, 0usize, 0usize);
        for (name, outlines) in many_shapes() {
            let b = bounds(&outlines);
            // the whole shape, with room round it; each tile it lies in (every tile edge cuts it
            // somewhere); and odd clips a pixel wide or high through its middle
            let mut clips = vec![IRect::new(b.x0 - 3, b.y0 - 3, b.x1 + 3, b.y1 + 3)];
            for ty in b.y0.div_euclid(64)..=b.y1.div_euclid(64) {
                for tx in b.x0.div_euclid(64)..=b.x1.div_euclid(64) {
                    clips.push(IRect::new(tx * 64, ty * 64, tx * 64 + 64, ty * 64 + 64));
                }
            }
            let (mx, my) = ((b.x0 + b.x1) / 2, (b.y0 + b.y1) / 2);
            clips.push(IRect::new(mx, b.y0, mx + 1, b.y1));
            clips.push(IRect::new(b.x0, my, b.x1, my + 1));
            clips.push(IRect::new(mx - 7, my - 5, mx + 6, my + 9));
            for rule in [FillRule::NonZero, FillRule::EvenOdd] {
                for clip in &clips {
                    let (new, old) = (coverage(&outlines, rule, *clip), old_coverage(&outlines, rule, *clip));
                    assert_eq!(new.rect, old.rect, "{name}, {rule:?} within {clip:?}");
                    assert_eq!(new.values.len(), old.values.len(), "{name}, {rule:?} within {clip:?}");
                    let off = new.values.iter().zip(&old.values).position(|(a, b)| a.to_bits() != b.to_bits());
                    if let Some(i) = off {
                        let (x, y) = (i % new.rect.width() as usize, i / new.rect.width() as usize);
                        panic!(
                            "{name}, {rule:?} within {clip:?}: pixel {x}, {y} of {:?} is {:e}, was {:e}",
                            new.rect, new.values[i], old.values[i]
                        );
                    }
                    fills += 1;
                    whole += new.values.iter().filter(|v| **v == 1.0).count();
                    part += new.values.iter().filter(|v| **v > 0.0 && **v < 1.0).count();
                }
            }
        }
        // (the shapes do reach both kinds of pixel, many times over)
        assert!(fills > 2000 && whole > 500_000 && part > 100_000, "{fills} fills, {whole} whole, {part} in part");
    }

    /// The most a wide line's fill may take against the old way's.
    const FILL_RATIO: f64 = 0.8;

    /// The fill of a wide line is no longer sixteen writes to each pixel: a long 50 px line fills
    /// in well under the time the old way takes (with every line still writing its spans the two
    /// are the same code, and take the same time).
    #[test]
    fn a_wide_lines_fill_takes_well_under_the_time_of_every_line_writing_its_spans() {
        use crate::brush::{LineCap, LineJoin};
        use crate::colour::Rgba;
        use crate::vector::VectorShape;
        let pts: Vec<Vec2> =
            (0..40).map(|i| Vec2::new(60.0 + i as f32 * 45.0, 300.0 + 200.0 * (i as f32 * 0.4).sin())).collect();
        let outlines = VectorShape::stroked(&pts, Rgba::BLACK, 50.0, LineCap::Round, LineJoin::Round).stroke_outlines();
        let clip = IRect::new(0, 0, 1920, 1080);
        let best = |f: &dyn Fn() -> Coverage| {
            (0..7)
                .map(|_| {
                    let t = std::time::Instant::now();
                    std::hint::black_box(f());
                    t.elapsed().as_secs_f64() * 1000.0
                })
                .fold(f64::MAX, f64::min)
        };
        let old = best(&|| old_coverage(&outlines, FillRule::NonZero, clip));
        let new = best(&|| coverage(&outlines, FillRule::NonZero, clip));
        println!("a long 50 px line's fill: {new:.3} ms, the old way {old:.3} ms");
        assert!(new < old * FILL_RATIO, "the fill took {new:.3} ms against the old way's {old:.3} ms");
    }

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
