//! The Gaussian blur under the Gaussian Blur effect and the drop shadow: across the rows, then down
//! the columns, the edge pixels repeated past the picture's edges.
//!
//! Each output value is the sum, from zero and in the weights' order, of the values the weights
//! cover times their weights. Worked out that way it comes out the same to the bit however the
//! work is shared among threads or run several pixels at a time, and what lies wholly over clear
//! stays clear without being added up.

use super::render::{Img, bands_of, in_bands};

/// The weights of a Gaussian of spread `sigma` (pixels), from `reach` pixels before to `reach`
/// after (4 σ, 1 to 4096), adding up to one.
pub(super) fn gaussian_weights(sigma: f32) -> Vec<f32> {
    let reach = (sigma * 4.0).ceil().clamp(1.0, 4096.0) as isize;
    let mut weights: Vec<f32> = (-reach..=reach).map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp()).collect();
    let total: f32 = weights.iter().sum();
    for wgt in &mut weights {
        *wgt /= total;
    }
    weights
}

/// A Gaussian blur of spread `sigma` (pixels), in place, the edge pixels repeated outside.
pub fn gaussian_blur(img: &mut Img, sigma: f32) {
    gaussian_blur_in(img, sigma, &mut Vec::new());
}

/// [`gaussian_blur`], working in `scratch` (made the picture's size), which a blur run again
/// right after can use again.
pub(super) fn gaussian_blur_in(img: &mut Img, sigma: f32, scratch: &mut Vec<[f32; 4]>) {
    if !super::positive(sigma) || img.w == 0 || img.h == 0 {
        return;
    }
    let size = (img.w, img.h);
    blurred(&mut img.px, size, &gaussian_weights(sigma), scratch);
}

/// [`gaussian_blur_in`] run `times` times over one number a pixel (`w` × `h` of them, row by row): the
/// same sums for it as among a picture's four.
pub(super) fn gaussian_blur_plane(px: &mut [[f32; 1]], (w, h): (usize, usize), sigma: f32, times: u32) {
    if !super::positive(sigma) || w == 0 || h == 0 {
        return;
    }
    let weights = gaussian_weights(sigma);
    let mut scratch = Vec::new();
    for _ in 0..times {
        blurred(px, (w, h), &weights, &mut scratch);
    }
}

/// The blur of `weights` over `px` (`w` × `h` pixels of `C` numbers each), in place.
fn blurred<const C: usize>(px: &mut [[f32; C]], (w, h): (usize, usize), weights: &[f32], scratch: &mut Vec<[f32; C]>) {
    scratch.resize(px.len(), [0.0; C]);
    let live = blur_across(px, (w, h), weights, scratch);
    blur_down(scratch, (w, h), &live, weights, px);
}

/// Values a run of sums is worked out for at once (eight pixels).
const RUN: usize = 32;

/// Columns of pixels the downward pass takes at a time (the rows it reads for them stay at hand).
const STRIP: usize = 64;

/// `out[i]` = the sum over the taps of `taps[k][at + i] × weights[k]`, from zero, `k` in order.
fn weighted_sum(taps: &[&[f32]], weights: &[f32], at: usize, out: &mut [f32]) {
    let (runs, rest) = out.as_chunks_mut::<RUN>();
    let mut i = at;
    for run in runs {
        let mut acc = [0.0f32; RUN];
        for (tap, &wgt) in taps.iter().zip(weights) {
            if let Some(v) = tap.get(i..).and_then(<[f32]>::first_chunk::<RUN>) {
                for (a, x) in acc.iter_mut().zip(v) {
                    *a += *x * wgt;
                }
            }
        }
        *run = acc;
        i += RUN;
    }
    for (j, o) in rest.iter_mut().enumerate() {
        let mut acc = 0.0f32;
        for (tap, &wgt) in taps.iter().zip(weights) {
            acc += tap.get(i + j).copied().unwrap_or(0.0) * wgt;
        }
        *o = acc;
    }
}

/// The first and one past the last pixel of `row` that isn't clear.
fn shown_span<const C: usize>(row: &[[f32; C]]) -> Option<(usize, usize)> {
    let first = row.iter().position(|p| *p != [0.0; C])?;
    let last = row.iter().rposition(|p| *p != [0.0; C])?;
    Some((first, last + 1))
}

/// The blur's pass across the rows of `src` into `out` (the end pixels repeated past each end);
/// for each row, the pixels past which it is clear.
fn blur_across<const C: usize>(
    src: &[[f32; C]],
    (w, h): (usize, usize),
    weights: &[f32],
    out: &mut [[f32; C]],
) -> Vec<(usize, usize)> {
    let clear = [0.0; C];
    let reach = weights.len() / 2;
    let mut live = vec![(0usize, 0usize); h];
    let made = bands_of(out, w, &|y0, band| {
        // the row with its end pixels repeated `reach` times past each end
        let mut ext = vec![clear; w + 2 * reach];
        let mut spans = Vec::with_capacity(band.len() / w.max(1));
        for (dy, row_out) in band.chunks_mut(w.max(1)).enumerate() {
            let row = src.get((y0 + dy) * w..(y0 + dy + 1) * w).unwrap_or_default();
            let Some((first, end)) = shown_span(row) else {
                row_out.fill(clear);
                spans.push((0, 0));
                continue;
            };
            let (left, right) = (row.first().copied().unwrap_or(clear), row.last().copied().unwrap_or(clear));
            let (head, rest) = ext.split_at_mut(reach);
            head.fill(left);
            let (middle, tail) = rest.split_at_mut(w);
            middle.copy_from_slice(row);
            tail.fill(right);
            // the extended row's shown pixels, and the output pixels whose taps reach them
            let shown_from = if first == 0 { 0 } else { first + reach };
            let shown_to = if end == w { w + 2 * reach } else { end + reach };
            let (x0, x1) = (shown_from.saturating_sub(2 * reach), shown_to.min(w));
            spans.push((x0, x1));
            let (before, rest) = row_out.split_at_mut(x0.min(w));
            before.fill(clear);
            let (live, after) = rest.split_at_mut(x1.saturating_sub(x0).min(rest.len()));
            after.fill(clear);
            let flat = ext.as_flattened();
            let taps: Vec<&[f32]> = (0..weights.len()).map(|k| flat.get(k * C..).unwrap_or_default()).collect();
            weighted_sum(&taps, weights, x0 * C, live.as_flattened_mut());
        }
        spans
    });
    for (y0, spans) in made {
        for (l, span) in live.iter_mut().skip(y0).zip(spans) {
            *l = span;
        }
    }
    live
}

/// The blur's pass down the columns of `src` (`w` × `h`) into `out` (the end rows repeated past
/// each end), given for each row of `src` the pixels past which it is clear.
fn blur_down<const C: usize>(
    src: &[[f32; C]],
    (w, h): (usize, usize),
    live: &[(usize, usize)],
    weights: &[f32],
    out: &mut [[f32; C]],
) {
    if w == 0 || h == 0 {
        return;
    }
    let reach = weights.len() / 2;
    let flat = src.as_flattened();
    let row = |y: usize| flat.get(y * w * C..(y + 1) * w * C).unwrap_or_default();
    // for each strip of columns, how many rows down to each row show something in it
    let strips = w.div_ceil(STRIP);
    let mut shown = vec![0u32; strips * (h + 1)];
    for s in 0..strips {
        let (c0, c1) = (s * STRIP, ((s + 1) * STRIP).min(w));
        let mut count = 0;
        for y in 0..h {
            if live.get(y).is_some_and(|&(a, b)| a < b && a < c1 && b > c0) {
                count += 1;
            }
            if let Some(c) = shown.get_mut(s * (h + 1) + y + 1) {
                *c = count;
            }
        }
    }
    let shown_in = |s: usize, from: usize, to: usize| {
        let at = |y: usize| shown.get(s * (h + 1) + y).copied().unwrap_or(0);
        at(to) > at(from)
    };
    in_bands(out, w, &|y0, band| {
        let rows_here = band.len() / w;
        // the rows each output row's taps read: rows `y0 − reach` on, the end rows repeated
        let rows: Vec<&[f32]> =
            (0..rows_here + 2 * reach).map(|j| row((y0 + j).saturating_sub(reach).min(h - 1))).collect();
        let band = band.as_flattened_mut();
        for s in 0..strips {
            let (c0, c1) = (s * STRIP, ((s + 1) * STRIP).min(w));
            for dy in 0..rows_here {
                let y = y0 + dy;
                let Some(o) = band.get_mut((dy * w + c0) * C..(dy * w + c1) * C) else { continue };
                if !shown_in(s, y.saturating_sub(reach), (y + reach).min(h - 1) + 1) {
                    o.fill(0.0);
                    continue;
                }
                let taps = rows.get(dy..dy + weights.len()).unwrap_or_default();
                weighted_sum(taps, weights, c0 * C, o);
            }
        }
    });
}
