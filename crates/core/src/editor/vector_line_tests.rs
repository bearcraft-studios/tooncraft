//! A vector line's preview while it is drawn: each batch of points redraws only the tiles its new
//! piece reaches, with the same pixels as the whole line drawn again over the picture as it was
//! (a long line redrawn whole at each batch held a phone's frames up 92-151 ms, longer the longer
//! the line got: An Algerian guy, discord).

use std::time::{Duration, Instant};

use tooncraft_engine::brush::{BrushMode, BrushSettings, Dab, LineCap, LineJoin};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::{IRect, Vec2};
use tooncraft_engine::raster::{Raster, TILE};

use super::{VectorKind, VectorStroke};

/// A line brush `width` wide with `cap` and `join`, Auto Fill on when `fill`.
fn brush(cap: LineCap, join: LineJoin, fill: bool) -> BrushSettings {
    BrushSettings {
        mode: BrushMode::VectorStroke,
        line_cap: cap,
        line_join: join,
        auto_fill: fill,
        ..BrushSettings::default()
    }
}

/// A picture `w` × `h` with a grey band across it and a blue square, under the line.
fn base(w: u32, h: u32) -> Raster {
    let mut r = Raster::new(w, h);
    r.paste(0, (h / 3) as i32, w, 30, &[120, 120, 120, 255].repeat((w * 30) as usize));
    r.paste(40, 20, 50, 50, &[20, 40, 200, 160].repeat(50 * 50));
    r
}

/// The line's points: round a loop that crosses itself and runs off the canvas's right edge,
/// `n` of them.
fn looping(w: f32, h: f32, n: usize) -> Vec<Vec2> {
    (0..n)
        .map(|i| {
            let t = i as f32 / n as f32 * std::f32::consts::TAU * 1.5;
            Vec2::new(w * 0.5 + w * 0.62 * t.sin(), h * 0.5 + h * 0.35 * (2.0 * t).sin())
        })
        .collect()
}

/// A zigzag back and forth across the canvas, top to bottom, `step` pixels between points.
fn zigzag(w: f32, h: f32, step: f32, n: usize) -> Vec<Vec2> {
    let rows = 12.0;
    let run = w - 200.0;
    (0..n)
        .map(|i| {
            let s = i as f32 * step;
            let row = (s / run).floor();
            let along = s - row * run;
            let x = if row as i32 % 2 == 0 { 100.0 + along } else { w - 100.0 - along };
            Vec2::new(x, 80.0 + (row % rows) * (h - 160.0) / rows)
        })
        .collect()
}

/// The picture as the line along `points` drawn whole over `base` leaves it.
fn drawn_whole(s: &VectorStroke, base: &Raster) -> Raster {
    let mut full = base.clone();
    let reach = full.reach();
    s.line(&s.points).draw_within(&mut full, reach);
    full
}

/// The pixels of `a` and `b` within `rect` that differ, and by how much at most.
fn differ(a: &Raster, b: &Raster, rect: IRect) -> (usize, u8) {
    let (pa, pb) = (a.read_rect_any(rect), b.read_rect_any(rect));
    let mut n = 0;
    let mut most = 0;
    for (p, q) in pa.as_chunks::<4>().0.iter().zip(pb.as_chunks::<4>().0) {
        let d = p.iter().zip(q).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
        if d > 0 {
            n += 1;
            most = most.max(d);
        }
    }
    (n, most)
}

#[test]
fn a_vector_lines_preview_redrawn_tile_by_tile_is_the_whole_line_drawn_again() {
    let (w, h) = (300u32, 200u32);
    let cases = [
        ("round 40", LineCap::Round, LineJoin::Round, false, 40.0, 1.0),
        ("miter 12, butt", LineCap::Butt, LineJoin::Miter, false, 12.0, 1.0),
        ("square 9, bevel, half seen", LineCap::Square, LineJoin::Bevel, false, 9.0, 0.5),
        ("round 20, filled, half seen", LineCap::Round, LineJoin::Round, true, 20.0, 0.5),
    ];
    for (name, cap, join, fill, width, alpha) in cases {
        for (path, points) in [("loop", looping(w as f32, h as f32, 240)), ("corners", corners())] {
            let under = base(w, h);
            let mut layer = under.clone();
            let colour = Rgba::from_rgb_hex(0x101010).with_alpha(alpha);
            let mut s = VectorStroke::new(
                VectorKind::Line,
                &under,
                &brush(cap, join, fill),
                (colour, Rgba::from_rgb_hex(0xE0A040)),
                1.0,
                width,
            );
            let (mut worst, mut off, mut batches) = (0u8, 0usize, 0usize);
            for some in points.chunks(3) {
                let dabs: Vec<Dab> = some.iter().map(|p| Dab::round(p.x, p.y, width / 2.0)).collect();
                s.add(&dabs, &mut layer);
                let full = drawn_whole(&s, &under);
                let rect = s.line(&s.points).bounds().union(under.bounds()).intersect(under.reach());
                let (n, most) = differ(&layer, &full, rect);
                worst = worst.max(most);
                off += n;
                batches += 1;
            }
            println!(
                "{name}, {path}: {batches} batches, {off} pixels off the whole line drawn again, by {worst} at most"
            );
            assert!(worst <= 1, "{name}, {path}: a pixel off by {worst}");
            assert!(off <= batches, "{name}, {path}: {off} pixels off in {batches} batches");
        }
    }
}

/// A path of sharp turns (miters at their longest) and a straight run back over itself.
fn corners() -> Vec<Vec2> {
    let turns =
        [(30.0, 150.0), (60.0, 40.0), (90.0, 160.0), (130.0, 30.0), (200.0, 170.0), (40.0, 100.0), (330.0, 90.0)];
    let mut out = Vec::new();
    for pair in turns.windows(2) {
        let (a, b) = (Vec2::new(pair[0].0, pair[0].1), Vec2::new(pair[1].0, pair[1].1));
        let n = (a.distance(b) / 2.0).ceil().max(1.0) as usize;
        out.extend((0..n).map(|i| a.lerp(b, i as f32 / n as f32)));
    }
    out
}

/// A Round Line 50 px drawn across a 1920 × 1080 picture, 4 pen samples a batch (a 240 Hz pen
/// shown at 60 frames a second), 1.5 px apart: how long each batch takes and how many of the
/// picture's tiles each changes (each sent to the GPU again), at its start and once it is long.
#[test]
fn a_long_vector_line_costs_each_batch_about_what_a_short_one_does() {
    let (w, h) = (1920u32, 1080u32);
    let under = base(w, h);
    let mut layer = under.clone();
    let mut s = VectorStroke::new(
        VectorKind::Line,
        &under,
        &brush(LineCap::Round, LineJoin::Round, false),
        (Rgba::from_rgb_hex(0x000000), Rgba::from_rgb_hex(0xFFFFFF)),
        1.0,
        50.0,
    );
    let points = zigzag(w as f32, h as f32, 1.5, 6000);
    let tiles = |r: &Raster| -> Vec<u64> {
        let (cols, rows) = r.grid();
        (0..rows as i32)
            .flat_map(|ty| (0..cols as i32).map(move |tx| (tx, ty)))
            .map(|(tx, ty)| r.tile_version_at(tx, ty))
            .collect()
    };
    let mut times: Vec<Duration> = Vec::new();
    let mut changed: Vec<usize> = Vec::new();
    for some in points.chunks(4) {
        let dabs: Vec<Dab> = some.iter().map(|p| Dab::round(p.x, p.y, 25.0)).collect();
        let before = tiles(&layer);
        let began = Instant::now();
        s.add(&dabs, &mut layer);
        times.push(began.elapsed());
        changed.push(before.iter().zip(tiles(&layer)).filter(|(a, b)| **a != *b).count());
    }
    // the median of the batches, so one batch the machine held up (a 20 ms spike from another
    // job, seen once) doesn't decide it
    let ms = |d: &[Duration]| {
        let mut v: Vec<f64> = d.iter().map(|t| t.as_secs_f64() * 1000.0).collect();
        v.sort_by(f64::total_cmp);
        match v.len() {
            0 => 0.0,
            n if n % 2 == 1 => v[n / 2],
            n => (v[n / 2 - 1] + v[n / 2]) / 2.0,
        }
    };
    let mean = |d: &[Duration]| d.iter().map(Duration::as_secs_f64).sum::<f64>() * 1000.0 / d.len().max(1) as f64;
    let (first, last) = (&times[10..60], &times[times.len() - 50..]);
    let most = times.iter().max().map_or(0.0, |d| d.as_secs_f64() * 1000.0);
    let tiles_first = changed[10..60].iter().max().copied().unwrap_or(0);
    let tiles_last = changed[changed.len() - 50..].iter().max().copied().unwrap_or(0);
    println!(
        "a batch (median, mean): {:.2}, {:.2} ms at the start, {:.2}, {:.2} ms once {} points long (most {most:.2} ms); tiles changed a batch: {tiles_first} at the start, {tiles_last} at the end (of {}; {TILE} px each)",
        ms(first),
        mean(first),
        ms(last),
        mean(last),
        points.len(),
        changed.len()
    );
    // the same pixels as the whole line drawn again
    let full = drawn_whole(&s, &under);
    let (n, most_off) = differ(&layer, &full, under.bounds());
    println!("at its end: {n} pixels off the whole line drawn again, by {most_off} at most");
    assert!(most_off <= 1, "off by {most_off}");
    // each batch changes only the tiles round its own piece, however long the line is (its reach
    // twice the width and more each side of the piece: at most 5 × 5 tiles at 50 px; the whole
    // line redrawn changed 224 at its end)
    assert!(tiles_last <= 25, "{tiles_last} tiles changed by a batch at the end");
    // and costs about what one at the start does (well within a frame)
    assert!(ms(last) < (3.0 * ms(first)).max(ms(first) + 2.0), "{:.2} ms against {:.2} ms", ms(last), ms(first));
    assert!(ms(last) < 8.0, "{:.2} ms a batch", ms(last));
}
