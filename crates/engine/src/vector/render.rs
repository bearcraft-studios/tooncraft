//! Laying filled outlines onto a picture: a colour over what is there by the coverage, or the
//! coverage taken out of it.

use crate::colour::Rgba;
use crate::geom::IRect;
use crate::raster::{Raster, TILE, round_u8, tiles_over};
use crate::vector::scan::Coverage;

/// How a filled outline goes onto the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Lay {
    /// The colour over what is there.
    #[default]
    Over,
    /// What is there taken away as far as the outline covers it.
    Erase,
}

/// Where coverage `cov` is laid on `target`: as far as the picture reaches (past its canvas only
/// where the coverage was worked out there; see [`Raster::reach`]), marked as reaching past it
/// when it does.
fn laid_area(target: &mut Raster, cov: &Coverage) -> IRect {
    let rect = cov.rect.intersect(target.reach());
    if !rect.is_empty() && rect.intersect(target.bounds()) != rect {
        target.mark_past_edge();
    }
    rect
}

/// The coverage of row `y` over `[x0, x1)` (within `cov`'s box).
fn row_of(cov: &Coverage, y: i32, x0: i32, x1: i32) -> &[f32] {
    let w = cov.rect.width() as usize;
    let at = (y - cov.rect.y0) as usize * w + (x0 - cov.rect.x0) as usize;
    cov.values.get(at..at + (x1 - x0) as usize).unwrap_or_default()
}

/// Whether any pixel of `row` is covered (the whole row looked at: quicker than stopping).
fn any(row: &[f32]) -> bool {
    row.iter().fold(false, |any, k| any | (*k > 0.0))
}

/// Gives `pixel` each pixel of `target` that `cov` covers, with how far and where it is, tile by
/// tile: a tile it covers nothing of is left as it is, or not there (most of a line's box: a clear
/// tile made there for every line took longer than the line, and went to the GPU with it).
/// `missing`: whether a tile that isn't there is made.
fn each_covered(
    target: &mut Raster,
    cov: &Coverage,
    missing: bool,
    mut pixel: impl FnMut(&mut [u8; 4], f32, (i32, i32)),
) {
    let rect = laid_area(target, cov);
    if rect.is_empty() {
        return;
    }
    let tiles: Vec<(i32, i32)> = tiles_over(rect).collect();
    for (tx, ty) in tiles {
        let (ox, oy) = (tx * TILE as i32, ty * TILE as i32);
        let area = rect.intersect(IRect::new(ox, oy, ox + TILE as i32, oy + TILE as i32));
        if area.is_empty() || (!missing && target.tile_at(tx, ty).is_none()) {
            continue;
        }
        let Some(first) = (area.y0..area.y1).find(|&y| any(row_of(cov, y, area.x0, area.x1))) else { continue };
        let Some(tile) = target.tile_mut_at(tx, ty) else { continue };
        for y in first..area.y1 {
            let row = row_of(cov, y, area.x0, area.x1);
            if !any(row) {
                continue;
            }
            let at = ((y - oy) as u32 * TILE + (area.x0 - ox) as u32) as usize * 4;
            let Some(under) = tile.px.get_mut(at..at + row.len() * 4) else { continue };
            for ((px, k), x) in under.as_chunks_mut::<4>().0.iter_mut().zip(row).zip(area.x0..) {
                if *k > 0.0 {
                    pixel(px, *k, (x, y));
                }
            }
        }
    }
}

/// Colour `c` (straight alpha, within 0..1) over premultiplied pixel `px` as far as `k` covers it.
fn over(px: &mut [u8; 4], c: Rgba, k: f32) {
    let sa = c.a * k;
    let keep = 1.0 - sa;
    let [r, g, b, a] = px.map(|v| f32::from(v) / 255.0);
    let out = [c.r * sa + r * keep, c.g * sa + g * keep, c.b * sa + b * keep, sa + a * keep];
    *px = out.map(|v| round_u8(v * 255.0));
}

/// Lays `colour` (straight alpha) onto `target` as far as `cov` covers each pixel.
pub fn lay(target: &mut Raster, cov: &Coverage, colour: Rgba, how: Lay) {
    let c = colour.clamped();
    match how {
        Lay::Erase => each_covered(target, cov, false, |px, k, _| {
            *px = px.map(|v| round_u8(f32::from(v) / 255.0 * (1.0 - k) * 255.0));
        }),
        Lay::Over => {
            // an opaque colour over a pixel covered whole is the colour itself (nothing of the pixel
            // under it is left)
            let whole = [c.r, c.g, c.b, 1.0].map(|v| round_u8(v * 255.0));
            let opaque = c.a == 1.0;
            each_covered(target, cov, true, |px, k, _| {
                if opaque && k == 1.0 {
                    *px = whole;
                } else {
                    over(px, c, k);
                }
            });
        }
    }
}

/// Lays the colour `colour_of` gives each pixel (straight alpha) onto `target` over what is
/// there, as far as `cov` covers it.
pub fn lay_by(target: &mut Raster, cov: &Coverage, colour_of: impl Fn(i32, i32) -> Rgba) {
    each_covered(target, cov, true, |px, k, (x, y)| over(px, colour_of(x, y).clamped(), k));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Vec2;
    use crate::vector::scan::{FillRule, coverage};

    #[test]
    fn a_shape_lays_its_colour_and_an_eraser_takes_it_away() {
        let mut r = Raster::new(100, 100);
        let sq = vec![Vec2::new(10.0, 10.0), Vec2::new(30.0, 10.0), Vec2::new(30.0, 30.0), Vec2::new(10.0, 30.0)];
        let cov = coverage(&[sq], FillRule::NonZero, IRect::from_size(100, 100));
        lay(&mut r, &cov, Rgba::new(1.0, 0.0, 0.0, 1.0), Lay::Over);
        assert_eq!(r.pixel(20, 20), [255, 0, 0, 255]);
        assert_eq!(r.pixel(5, 5), [0, 0, 0, 0]);
        let half = vec![Vec2::new(0.0, 0.0), Vec2::new(20.0, 0.0), Vec2::new(20.0, 100.0), Vec2::new(0.0, 100.0)];
        let cut = coverage(&[half], FillRule::NonZero, IRect::from_size(100, 100));
        lay(&mut r, &cut, Rgba::BLACK, Lay::Erase);
        assert_eq!(r.pixel(15, 20), [0, 0, 0, 0]);
        assert_eq!(r.pixel(25, 20), [255, 0, 0, 255]);
        // a see-through colour over another: premultiplied
        lay(&mut r, &cov, Rgba::new(0.0, 0.0, 1.0, 0.5), Lay::Over);
        assert_eq!(r.pixel(25, 20), [128, 0, 128, 255]);
    }

    /// Laying as it was, every pixel of the coverage's box in turn and a tile made wherever the box
    /// reaches, kept to compare the pixels against.
    fn old_lay(target: &mut Raster, cov: &Coverage, colour: Rgba, how: Lay) {
        let rect = laid_area(target, cov);
        let c = colour.clamped();
        let tiles: Vec<(i32, i32)> = tiles_over(rect).collect();
        for (tx, ty) in tiles {
            let (ox, oy) = (tx * TILE as i32, ty * TILE as i32);
            let area = rect.intersect(IRect::new(ox, oy, ox + TILE as i32, oy + TILE as i32));
            if area.is_empty() || (how == Lay::Erase && target.tile_at(tx, ty).is_none()) {
                continue;
            }
            let Some(tile) = target.tile_mut_at(tx, ty) else { continue };
            for y in area.y0..area.y1 {
                for x in area.x0..area.x1 {
                    let k = cov.at(x, y);
                    if k <= 0.0 {
                        continue;
                    }
                    let i = (((y - oy) as u32 * TILE + (x - ox) as u32) * 4) as usize;
                    let [r, g, b, a] = &mut tile.px[i..i + 4] else { panic!() };
                    let under = [*r, *g, *b, *a].map(|v| f32::from(v) / 255.0);
                    let out = match how {
                        Lay::Erase => under.map(|v| v * (1.0 - k)),
                        Lay::Over => {
                            let sa = c.a * k;
                            let keep = 1.0 - sa;
                            [
                                c.r * sa + under[0] * keep,
                                c.g * sa + under[1] * keep,
                                c.b * sa + under[2] * keep,
                                sa + under[3] * keep,
                            ]
                        }
                    };
                    for (o, v) in [r, g, b, a].into_iter().zip(out) {
                        *o = (v * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }

    /// Lines and shapes of many sizes and colours laid one over another, whole and a row of tiles at
    /// a time, colours taken out among them: the same pixels as laying each pixel of each box in turn,
    /// and no tile where nothing was laid.
    #[test]
    fn what_is_laid_is_the_same_and_tiles_are_made_only_where_something_is() {
        use crate::vector::scan::coverage_in_bands;
        let mut seed = 7u32;
        let mut next = move |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % n
        };
        let (mut quick, mut banded, mut slow) = (Raster::new(500, 400), Raster::new(500, 400), Raster::new(500, 400));
        for k in 0..60 {
            let points: Vec<Vec2> = (0..3 + next(5))
                .map(|_| Vec2::new(next(5600) as f32 / 10.0 - 30.0, next(4600) as f32 / 10.0 - 30.0))
                .collect();
            let part = |n: u32| n as f32 / 8.0;
            let alpha = if k % 3 == 0 { part(next(9)) } else { 1.0 };
            let colour = Rgba::new(part(next(9)), part(next(9)), part(next(9)), alpha);
            let how = if k % 7 == 6 { Lay::Erase } else { Lay::Over };
            // a thin line round them, or the shape they make
            let outline = if k % 2 == 0 {
                points
            } else {
                let knots: Vec<_> =
                    points.iter().map(|p| crate::vector::outline::Knot { at: *p, radius: 2.5 }).collect();
                crate::vector::outline::outline(&knots, Default::default(), Default::default())
            };
            let outlines = [outline];
            let clip = if k % 5 == 4 { IRect::new(60, 50, 330, 300) } else { IRect::from_size(500, 400) };
            let cov = coverage(&outlines, FillRule::NonZero, clip);
            lay(&mut quick, &cov, colour, how);
            coverage_in_bands(&outlines, FillRule::NonZero, clip, |band| lay(&mut banded, band, colour, how));
            old_lay(&mut slow, &cov, colour, how);
            let all = quick.bounds();
            assert!(quick.read_rect(all) == slow.read_rect(all), "shape {k} ({how:?})");
            assert!(banded.read_rect(all) == slow.read_rect(all), "shape {k} in bands ({how:?})");
        }
        // one thin diagonal: the tiles along it alone
        let line = vec![Vec2::new(2.0, 2.0), Vec2::new(498.0, 396.0), Vec2::new(498.0, 398.0), Vec2::new(2.0, 4.0)];
        let mut r = Raster::new(500, 400);
        let cov = coverage(&[line], FillRule::NonZero, r.bounds());
        lay(&mut r, &cov, Rgba::BLACK, Lay::Over);
        let (cols, rows) = r.grid();
        let made = (0..rows).flat_map(|ty| (0..cols).map(move |tx| (tx, ty))).filter(|&(x, y)| r.tile(x, y).is_some());
        assert!(made.count() <= 20, "tiles made for a line across {cols} × {rows}");
    }

    /// Forty thin lines across a canvas of 2000 × 1200, as a drawing of vector lines: laid a row of
    /// tiles at a time they take a part of what they took, each line's whole box made and every pixel
    /// of it looked at.
    #[test]
    fn long_thin_lines_take_what_they_cover_not_their_boxes() {
        use crate::vector::scan::coverage_in_bands;
        let page = IRect::from_size(2000, 1200);
        let lines: Vec<[Vec<Vec2>; 1]> = (0..40)
            .map(|k| {
                let (x, y) = (k as f32 * 45.0, 10.0 + k as f32 * 7.0);
                let knots = [(x, y), (1990.0 - x, 1190.0 - y)]
                    .map(|(x, y)| crate::vector::outline::Knot { at: Vec2::new(x, y), radius: 3.0 });
                [crate::vector::outline::outline(&knots, Default::default(), Default::default())]
            })
            .collect();
        let timed = |one: &dyn Fn(&mut Raster, &[Vec<Vec2>])| {
            (0..5)
                .map(|_| {
                    let mut r = Raster::new(2000, 1200);
                    let t = std::time::Instant::now();
                    lines.iter().for_each(|l| one(&mut r, l));
                    let took = t.elapsed().as_secs_f64() * 1000.0;
                    (took, r)
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap()
        };
        let (now, quick) = timed(&|r, l| {
            coverage_in_bands(l, FillRule::NonZero, page, |band| lay(r, band, Rgba::BLACK, Lay::Over));
        });
        let (was, slow) = timed(&|r, l| old_lay(r, &coverage(l, FillRule::NonZero, page), Rgba::BLACK, Lay::Over));
        println!("forty lines across 2000 × 1200: {now:.1} ms, {was:.1} ms with each line's whole box");
        assert!(quick.read_rect(page) == slow.read_rect(page), "the same pixels");
        assert!(now < was * 0.6, "{now:.1} ms against {was:.1} ms");
    }
}
