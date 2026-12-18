//! The effects' passes as they were first written, pixel by pixel and plainly, kept for the tests:
//! the quicker passes must make the same pictures, to the bit.

use super::StrokeAlign;
use super::render::{CLEAR, Img};
use crate::colour::Rgba;
use crate::geom::Vec2;
use crate::raster::Raster;

/// Fills `out` (rows of `w` pixels) by `f(x, y)`.
fn fill_rows(out: &mut [[f32; 4]], w: usize, f: &dyn Fn(usize, usize) -> [f32; 4]) {
    for (y, row) in out.chunks_mut(w.max(1)).enumerate() {
        for (x, p) in row.iter_mut().enumerate() {
            *p = f(x, y);
        }
    }
}

/// A Gaussian blur of spread `sigma` (pixels), in place, the edge pixels repeated outside.
pub(super) fn gaussian_blur(img: &mut Img, sigma: f32) {
    if !super::positive(sigma) || img.w == 0 || img.h == 0 {
        return;
    }
    let reach = (sigma * 4.0).ceil().clamp(1.0, 4096.0) as isize;
    let mut weights: Vec<f32> = (-reach..=reach).map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp()).collect();
    let total: f32 = weights.iter().sum();
    for wgt in &mut weights {
        *wgt /= total;
    }
    let pass = |src: &Img, across: bool| {
        let mut out = Img::new(src.w, src.h);
        fill_rows(&mut out.px, src.w, &|x, y| {
            let mut sum = CLEAR;
            for (k, wgt) in weights.iter().enumerate() {
                let d = k as isize - reach;
                let p = if across {
                    src.clamped(x as isize + d, y as isize)
                } else {
                    src.clamped(x as isize, y as isize + d)
                };
                for (s, v) in sum.iter_mut().zip(p) {
                    *s += v * wgt;
                }
            }
            sum
        });
        out
    };
    let across = pass(img, true);
    *img = pass(&across, false);
}

/// `img` resized to `w` × `h`.
pub(super) fn resized(img: &Img, w: usize, h: usize) -> Img {
    let (w, h) = (w.max(1), h.max(1));
    if (w, h) == (img.w, img.h) {
        return img.clone();
    }
    let across = resize_axis(img, w, true);
    resize_axis(&across, h, false)
}

fn resize_axis(img: &Img, n: usize, across: bool) -> Img {
    let (len, other) = if across { (img.w, img.h) } else { (img.h, img.w) };
    let (w, h) = if across { (n, img.h) } else { (img.w, n) };
    let mut out = Img::new(w, h);
    if len == 0 || other == 0 {
        return out;
    }
    let k = len as f32 / n as f32;
    let get = |i: usize, j: usize| {
        if across { img.clamped(i as isize, j as isize) } else { img.clamped(j as isize, i as isize) }
    };
    fill_rows(&mut out.px, w, &|x, y| {
        let (i, j) = if across { (x, y) } else { (y, x) };
        let mut sum = CLEAR;
        if k > 1.0 {
            let (a, b) = (i as f32 * k, (i + 1) as f32 * k);
            let mut at = a.floor();
            while at < b {
                let wgt = (b.min(at + 1.0) - a.max(at)).max(0.0);
                let p = get(at as usize, j);
                for (s, v) in sum.iter_mut().zip(p) {
                    *s += v * wgt;
                }
                at += 1.0;
            }
            for s in &mut sum {
                *s /= k;
            }
        } else {
            let c = (i as f32 + 0.5) * k - 0.5;
            let c0 = c.floor();
            let t = c - c0;
            let (p, q) = (get(c0.max(0.0) as usize, j), get((c0 + 1.0).max(0.0) as usize, j));
            for ((s, a), b) in sum.iter_mut().zip(p).zip(q) {
                *s = a + (b - a) * t;
            }
        }
        sum
    });
    out
}

fn averaged(img: &Img, origin: Vec2, s: f32, (x0, y0): (i32, i32), (w, h): (usize, usize)) -> Img {
    let gather = |a: f32, b: f32, len: usize, get: &dyn Fn(usize) -> [f32; 4]| {
        let mut sum = CLEAR;
        let end = b.min(len as f32);
        let mut at = a.floor().max(0.0);
        while at < end {
            let wgt = (b.min(at + 1.0) - a.max(at)).max(0.0);
            for (t, v) in sum.iter_mut().zip(get(at as usize)) {
                *t += v * wgt;
            }
            at += 1.0;
        }
        sum.map(|v| v / s)
    };
    let span = |p: usize, start: i32, o: f32| {
        let p = p as f32 + start as f32 - o;
        (p * s, (p + 1.0) * s)
    };
    let mut across = Img::new(w, img.h);
    fill_rows(&mut across.px, w, &|x, y| {
        let (a, b) = span(x, x0, origin.x);
        gather(a, b, img.w, &|i| img.at(i as isize, y as isize))
    });
    let mut out = Img::new(w, h);
    fill_rows(&mut out.px, w, &|x, y| {
        let (a, b) = span(y, y0, origin.y);
        gather(a, b, across.h, &|j| across.at(x as isize, j as isize))
    });
    out
}

/// The working picture `img` (its corner at `origin` in the layer's pixels, `s` of its pixels to
/// one of the layer's) put back on a picture `width` × `height`.
pub(super) fn place(img: &Img, origin: Vec2, s: f32, width: u32, height: u32) -> Raster {
    let mut out = Raster::new(width, height);
    let (ox, oy) = (origin.x, origin.y);
    let x0 = ox.floor().max(0.0) as i32;
    let y0 = oy.floor().max(0.0) as i32;
    let x1 = (ox + img.w as f32 / s).ceil().min(width as f32) as i32;
    let y1 = (oy + img.h as f32 / s).ceil().min(height as f32) as i32;
    if x1 <= x0 || y1 <= y0 || s.is_nan() || s <= 0.0 {
        return out;
    }
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let placed = if s > 1.0 {
        averaged(img, origin, s, (x0, y0), (w, h))
    } else {
        let exact = s == 1.0 && ox.fract() == 0.0 && oy.fract() == 0.0;
        let mut placed = Img::new(w, h);
        fill_rows(&mut placed.px, w, &|x, y| {
            let (x, y) = (x as i32 + x0, y as i32 + y0);
            if exact {
                img.at((x as f32 - ox) as isize, (y as f32 - oy) as isize)
            } else {
                img.bilinear((x as f32 + 0.5 - ox) * s, (y as f32 + 0.5 - oy) * s, false)
            }
        });
        placed
    };
    let mut bytes = vec![0u8; w * h * 4];
    for (p, &v) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(&placed.px) {
        let a = v[3].clamp(0.0, 1.0);
        for (k, (o, c)) in p.iter_mut().zip(v).enumerate() {
            let c = if k < 3 { c.clamp(0.0, a) } else { a };
            *o = (c * 255.0).round() as u8;
        }
    }
    out.paste(x0, y0, w as u32, h as u32, &bytes);
    out
}

/// The drop shadow's picture: the silhouette moved by `o`, blurred by `r` (the effect's blur, see
/// [`gaussian_blur`]), the layer over it.
pub(super) fn drop_shadow(
    img: &Img,
    grow: (usize, usize, usize, usize),
    r: f32,
    o: Vec2,
    rgb: [f32; 3],
    opacity: f32,
) -> Img {
    let (l, t, rr, b) = grow;
    let mut out = Img::new(img.w + l + rr, img.h + t + b);
    let (lf, tf) = (l as f32, t as f32);
    fill_rows(&mut out.px, img.w + l + rr, &|x, y| {
        let a = img.bilinear(x as f32 + 0.5 - lf - o.x, y as f32 + 0.5 - tf - o.y, false)[3] * opacity;
        [rgb[0] * a, rgb[1] * a, rgb[2] * a, a]
    });
    gaussian_blur(&mut out, super::render::SIGMA_PER_RADIUS * r);
    gaussian_blur(&mut out, super::render::SIGMA_PER_RADIUS * r);
    for (y, row) in img.px.chunks(img.w.max(1)).enumerate() {
        for (x, p) in row.iter().enumerate() {
            if let Some(d) = out.px.get_mut((y + t) * out.w + x + l) {
                let keep = 1.0 - p[3];
                for (d, s) in d.iter_mut().zip(p) {
                    *d = s + *d * keep;
                }
            }
        }
    }
    out
}

pub(super) fn pixelate(img: &mut Img, cell: f32, pivot: Vec2) {
    if !super::positive(cell) {
        return;
    }
    let (w, h) = (img.w as f32, img.h as f32);
    let gx = (cell - w % cell) * pivot.x;
    let gy = (cell - h % cell) * pivot.y;
    let src = img.clone();
    fill_rows(&mut img.px, src.w, &|x, y| {
        let cx = ((x as f32 + 0.5 + gx) / cell).floor() * cell;
        let cy = ((y as f32 + 0.5 + gy) / cell).floor() * cell;
        src.clamped(cx.floor() as isize, cy.floor() as isize)
    });
}

fn straight(p: [f32; 4]) -> ([f32; 3], f32) {
    let [r, g, b, a] = p;
    let d = a.max(1.0 / 8_388_608.0);
    ([r / d, g / d, b / d], a)
}

pub(super) fn sharpen(img: &mut Img, amount: f32) {
    let src = img.clone();
    let k = 5.0 * amount;
    fill_rows(&mut img.px, src.w, &|x, y| {
        let (x, y) = (x as isize, y as isize);
        let mut avg = CLEAR;
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            for (s, v) in avg.iter_mut().zip(src.clamped(x + dx, y + dy)) {
                *s += v / 4.0;
            }
        }
        let (ac, aa) = straight(avg);
        let (cc, ca) = straight(src.clamped(x, y));
        let a = (ca + k * (ca - aa)).clamp(0.0, 1.0);
        let c = |i: usize| {
            let (c, n) = (cc.get(i).copied().unwrap_or(0.0), ac.get(i).copied().unwrap_or(0.0));
            (c + k * (c - n)).clamp(0.0, 1.0) * a
        };
        [c(0), c(1), c(2), a]
    });
}

const WIDE: f32 = 45.0;
const FAR: f32 = super::stroke::FAR;

/// The stroke effect, every distance found by looking at each pixel of its window; anti-aliased,
/// near the soft rim the distance to the nearest piece of edge any border pixel round it holds.
pub(super) fn stroke(img: &mut Img, w: f32, align: StrokeAlign, colour: Rgba, anti_alias: bool) {
    use super::stroke::{SLACK, coverage, in_ramp, pieces_of, window};
    if !super::positive(w) || img.w == 0 || img.h == 0 {
        return;
    }
    let level = |p: &[f32; 4]| (p[3] * 255.0).round();
    let covered: Vec<bool> = img.px.iter().map(|p| level(p) > 0.0).collect();
    let open: Vec<bool> = img.px.iter().map(|p| level(p) < 255.0).collect();
    let half = if align == StrokeAlign::Center { w / 2.0 } else { w };
    let (to_covered, to_open) = if w >= WIDE {
        (exact(&covered, img.w, img.h), exact(&open, img.w, img.h))
    } else {
        let n = window(w, half, anti_alias);
        (windowed(&covered, img.w, img.h, n), windowed(&open, img.w, img.h, n))
    };
    let (iw, ih) = (img.w, img.h);
    // the pieces of edge each border pixel holds
    let edge = |seeds: &[bool]| -> Vec<Vec<super::stroke::Piece>> {
        (0..iw * ih)
            .map(|i| {
                let mut held = Vec::new();
                if anti_alias && on_border(seeds, (iw, ih), i % iw, i / iw) {
                    pieces_of(img, seeds, i % iw, i / iw, &mut held);
                }
                held
            })
            .collect()
    };
    let (covered_edge, open_edge) = (edge(&covered), edge(&open));
    // the distance from pixel `i` to the edge of `seeds` (`whole` from the nearest one's middle)
    let near = |seeds: &[bool], edge: &[Vec<super::stroke::Piece>], whole: f32, i: usize, own: bool| -> f32 {
        if !anti_alias || !in_ramp(whole, half) {
            return whole;
        }
        let (x, y) = (i % iw, i / iw);
        if seeds.get(i) == Some(&true) && (own || !on_border(seeds, (iw, ih), x, y)) {
            return 0.0;
        }
        let r = whole + 2.0 * SLACK;
        let reach = r.floor() as isize;
        let mut best = FAR * FAR;
        for yy in y as isize - reach..=y as isize + reach {
            for xx in x as isize - reach..=x as isize + reach {
                if xx < 0 || yy < 0 || xx as usize >= iw || yy as usize >= ih {
                    continue;
                }
                for piece in edge.get(yy as usize * iw + xx as usize).map_or(&[][..], Vec::as_slice) {
                    best = best.min(piece.squared_distance(x as f32, y as f32));
                }
            }
        }
        if best < FAR * FAR { best.sqrt() } else { whole }
    };
    let c = colour.clamped();
    let paint = [c.r * c.a, c.g * c.a, c.b * c.a, c.a];
    for (i, p) in img.px.iter_mut().enumerate() {
        let (dc, dopen) = (to_covered.get(i).copied().unwrap_or(FAR), to_open.get(i).copied().unwrap_or(FAR));
        let a = p[3];
        let d = match align {
            StrokeAlign::Outside => near(&covered, &covered_edge, dc, i, a >= 0.5),
            StrokeAlign::Inside => near(&open, &open_edge, dopen, i, a <= 0.5),
            StrokeAlign::Center => {
                near(&covered, &covered_edge, dc, i, a >= 0.5).max(near(&open, &open_edge, dopen, i, a <= 0.5))
            }
        };
        let Some(mut cov) = coverage(d, half, anti_alias) else {
            continue;
        };
        if anti_alias && align == StrokeAlign::Center {
            cov *= 1.0 - (2.0 - w).max(0.0) * 0.6 * (p[3] - 0.5).abs();
        }
        let s = paint.map(|v| v * cov);
        *p = match align {
            StrokeAlign::Outside => over(*p, s),
            StrokeAlign::Center => over(s, *p),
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
}

/// Whether the pixel at `x`, `y` is a seed with a pixel that is not one among its eight
/// neighbours (pixels past the picture count as neither).
fn on_border(seeds: &[bool], (w, h): (usize, usize), x: usize, y: usize) -> bool {
    let at = |x: isize, y: isize| -> Option<bool> {
        (x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h)
            .then(|| seeds.get(y as usize * w + x as usize) == Some(&true))
    };
    let (x, y) = (x as isize, y as isize);
    at(x, y) == Some(true) && (-1..=1).any(|j| (-1..=1).any(|i| at(x + i, y + j) == Some(false)))
}

fn over(top: [f32; 4], under: [f32; 4]) -> [f32; 4] {
    let keep = 1.0 - top[3];
    [top[0] + under[0] * keep, top[1] + under[1] * keep, top[2] + under[2] * keep, top[3] + under[3] * keep]
}

fn windowed(seed: &[bool], w: usize, h: usize, n: usize) -> Vec<f32> {
    let n = n as isize;
    let is = |x: isize, y: isize| {
        x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && seed.get(y as usize * w + x as usize) == Some(&true)
    };
    let mut row = vec![FAR; w * h];
    for y in 0..h as isize {
        for x in 0..w as isize {
            let found = (0..=n).find(|i| is(x - i, y) || is(x + i, y));
            if let (Some(i), Some(d)) = (found, row.get_mut(y as usize * w + x as usize)) {
                *d = i as f32;
            }
        }
    }
    let mut out = vec![FAR; w * h];
    for y in 0..h as isize {
        for x in 0..w as isize {
            let mut best = FAR;
            for j in -n..=n {
                let yy = y + j;
                if yy < 0 || yy as usize >= h {
                    continue;
                }
                let d = row.get(yy as usize * w + x as usize).copied().unwrap_or(FAR);
                if d < FAR {
                    best = best.min(d.hypot(j as f32));
                }
            }
            if let Some(o) = out.get_mut(y as usize * w + x as usize) {
                *o = best;
            }
        }
    }
    out
}

fn exact(seed: &[bool], w: usize, h: usize) -> Vec<f32> {
    let inf = 1.0e20f64;
    let mut f = vec![inf; w * h];
    for y in 0..h {
        let mut last: Option<usize> = None;
        for x in 0..w {
            if seed.get(y * w + x) == Some(&true) {
                last = Some(x);
            }
            if let (Some(l), Some(v)) = (last, f.get_mut(y * w + x)) {
                *v = ((x - l) as f64).powi(2);
            }
        }
        last = None;
        for x in (0..w).rev() {
            if seed.get(y * w + x) == Some(&true) {
                last = Some(x);
            }
            if let (Some(l), Some(v)) = (last, f.get_mut(y * w + x)) {
                *v = v.min(((l - x) as f64).powi(2));
            }
        }
    }
    let mut out = vec![FAR; w * h];
    let mut column = vec![0.0f64; h];
    let mut d = vec![0.0f64; h];
    for x in 0..w {
        for (y, c) in column.iter_mut().enumerate() {
            *c = f.get(y * w + x).copied().unwrap_or(inf);
        }
        envelope(&column, &mut d);
        for (y, v) in d.iter().enumerate() {
            if let Some(o) = out.get_mut(y * w + x) {
                *o = if *v >= inf / 2.0 { FAR } else { (v.sqrt() as f32).min(FAR) };
            }
        }
    }
    out
}

fn envelope(f: &[f64], d: &mut [f64]) {
    let inf = 1.0e20f64;
    let fq = |q: usize| f.get(q).copied().unwrap_or(inf);
    let finite: Vec<usize> = (0..f.len()).filter(|&q| fq(q) < inf).collect();
    let Some((&first, rest)) = finite.split_first() else {
        d.iter_mut().for_each(|x| *x = inf);
        return;
    };
    let mut v = vec![first];
    let mut z = vec![f64::NEG_INFINITY];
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
