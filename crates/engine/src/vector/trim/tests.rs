use super::*;
use crate::brush::{LineCap, LineJoin};
use crate::colour::Rgba;
use crate::vector::fit;
use crate::vector::path::PathPoint;

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

/// A line 6 wide with round ends through `runs`.
fn lined(subpaths: Vec<Subpath>) -> VectorShape {
    let dot = VectorShape::stroked(&[], Rgba::BLACK, 6.0, LineCap::Round, LineJoin::Round);
    VectorShape { subpaths, ..dot }
}

/// A run of straight pieces.
fn run(pts: &[(f32, f32)]) -> Subpath {
    Subpath { points: pts.iter().map(|&(x, y)| PathPoint::corner(x, y)).collect(), closed: false }
}

fn line(pts: &[(f32, f32)]) -> VectorShape {
    lined(vec![run(pts)])
}

/// What a pen going through `at` (0..1) draws: samples a couple of pixels apart, fitted with curves
/// as a vector brush's line is.
fn drawn(at: impl Fn(f32) -> Vec2) -> VectorShape {
    let pts: Vec<Vec2> = (0..=200).map(|i| at(i as f32 / 200.0)).collect();
    lined(vec![Subpath { points: fit::fit_line(&pts, 1.02), closed: false }])
}

/// The point at `t` of the curve bent from `a` to `c` by `b`.
fn bend(a: Vec2, b: Vec2, c: Vec2, t: f32) -> Vec2 {
    a.lerp(b, t).lerp(b.lerp(c, t), t)
}

/// A point on the circle round `c`, `degrees` clockwise from the right.
fn round(c: Vec2, r: f32, degrees: f32) -> Vec2 {
    let (s, co) = degrees.to_radians().sin_cos();
    v(c.x + r * co, c.y + r * s)
}

fn art(shapes: &[&VectorShape]) -> VectorArt {
    VectorArt { shapes: shapes.iter().map(|s| (*s).clone()).collect() }
}

fn ends(s: &Subpath) -> (Vec2, Vec2) {
    (s.points[0].at, s.points[s.points.len() - 1].at)
}

/// Where two shapes' lines cross, found the slow way: every pair of their pieces made straight
/// very finely.
fn crosses(a: &VectorShape, b: &VectorShape) -> Vec<Vec2> {
    let fine = |s: &VectorShape| -> Vec<Vec<Vec2>> {
        s.subpaths
            .iter()
            .map(|r| {
                let mut p = r.flatten(0.002);
                if r.closed {
                    p.push(p[0]);
                }
                p
            })
            .collect()
    };
    let mut out: Vec<Vec2> = Vec::new();
    for p in fine(a) {
        for q in fine(b) {
            for s in p.windows(2) {
                for t in q.windows(2) {
                    let d = |k: usize, w: &[Vec2]| P::of(w[k]);
                    if let Some((u, _)) = crossing(d(0, s), d(1, s), d(0, t), d(1, t)) {
                        let at = s[0].lerp(s[1], u as f32);
                        if out.iter().all(|o| o.distance(at) > 0.05) {
                            out.push(at);
                        }
                    }
                }
            }
        }
    }
    out
}

/// Every point along `part`'s runs lies on `whole`'s, and its points between its ends are the
/// whole's own, bit for bit: what stays isn't fitted again.
fn kept_as_it_was(part: &VectorShape, whole: &VectorShape) {
    let lines: Vec<(Vec<Vec2>, bool)> = whole.subpaths.iter().map(|s| (s.flatten(0.002), s.closed)).collect();
    let own: Vec<Vec2> = whole.subpaths.iter().flat_map(|s| s.points.iter().map(|p| p.at)).collect();
    for s in &part.subpaths {
        for p in s.flatten(0.01) {
            let d = lines.iter().map(|(l, c)| distance_to_run(l, *c, p)).fold(f32::MAX, f32::min);
            assert!(d < 0.01, "{p:?} is {d} off the line it was");
        }
        let inner = s.points.len().saturating_sub(2);
        for p in s.points.iter().skip(1).take(inner) {
            assert!(own.contains(&p.at), "{:?} is no point of the line it was", p.at);
        }
    }
    let look = |s: &VectorShape| (s.stroke_width, s.cap, s.join, s.align, s.stroke.clone(), s.fill.clone());
    assert_eq!(look(part), look(whole));
}

fn near(a: Vec2, b: Vec2) {
    assert!(a.distance(b) <= 0.01, "{a:?} is {} from {b:?}", a.distance(b));
}

/// The heart's two lines, crossing at the bottom with a tail each past the crossing.
fn heart() -> (VectorShape, VectorShape) {
    let left = drawn(|t| bend(v(300.0, 350.0), v(330.0, 620.0), v(560.0, 800.0), t));
    let right = drawn(|t| match t {
        t if t < 0.35 => round(v(400.0, 330.0), 100.0, 190.0 + 160.0 * t / 0.35),
        t if t < 0.7 => round(v(600.0, 330.0), 100.0, 190.0 + 160.0 * (t - 0.35) / 0.35),
        t => bend(v(698.5, 312.6), v(670.0, 620.0), v(440.0, 800.0), (t - 0.7) / 0.3),
    });
    (left, right)
}

#[test]
fn a_swipe_over_a_tail_takes_it_up_to_the_crossing_and_the_next_leaves_a_clean_corner() {
    let (left, right) = heart();
    let at = crosses(&left, &right);
    assert_eq!(at.len(), 1, "{at:?}");
    let mut a = art(&[&left, &right]);
    // over the second line's tail
    let area = trim_art(&mut a, &run(&[(460.0, 745.0), (462.0, 830.0)])).expect("the tail goes");
    assert!(!area.is_empty());
    assert_eq!(a.shapes[0], left, "the line crossed stays whole");
    assert_eq!(a.shapes[1].subpaths.len(), 1);
    let (start, end) = ends(&a.shapes[1].subpaths[0]);
    assert_eq!(start, ends(&right.subpaths[0]).0);
    near(end, at[0]);
    kept_as_it_was(&a.shapes[1], &right);
    // and the first line's, which now meets only the other's new end there
    assert!(trim_art(&mut a, &run(&[(540.0, 745.0), (538.0, 830.0)])).is_some());
    let first = ends(&a.shapes[0].subpaths[0]);
    assert_eq!((a.shapes.len(), a.shapes[0].subpaths.len()), (2, 1));
    assert_eq!(first.0, ends(&left.subpaths[0]).0);
    near(first.1, at[0]);
    near(first.1, end);
    kept_as_it_was(&a.shapes[0], &left);
    // nothing is left there to take
    let done = a.clone();
    assert!(trim_art(&mut a, &run(&[(420.0, 775.0), (580.0, 775.0)])).is_none());
    assert_eq!(a, done);
}

#[test]
fn one_swipe_over_both_tails_takes_both() {
    let (left, right) = heart();
    let at = crosses(&left, &right)[0];
    let mut a = art(&[&left, &right]);
    assert!(trim_art(&mut a, &run(&[(420.0, 775.0), (500.0, 777.0), (580.0, 775.0)])).is_some());
    for (s, was) in a.shapes.iter().zip([&left, &right]) {
        assert_eq!(s.subpaths.len(), 1);
        near(ends(&s.subpaths[0]).1, at);
        assert_eq!(ends(&s.subpaths[0]).0, ends(&was.subpaths[0]).0);
        kept_as_it_was(s, was);
    }
}

#[test]
fn the_four_tails_of_an_arc_and_a_line_across_it_go() {
    let arc = drawn(|t| round(v(500.0, 600.0), 250.0, 170.0 + 200.0 * t));
    let across = line(&[(150.0, 520.0), (850.0, 540.0)]);
    let at = crosses(&arc, &across);
    assert_eq!(at.len(), 2, "{at:?}");
    let mut a = art(&[&arc, &across]);
    // a swipe a side, over both tails there
    assert!(trim_art(&mut a, &run(&[(220.0, 480.0), (220.0, 560.0), (290.0, 600.0)])).is_some());
    assert!(trim_art(&mut a, &run(&[(780.0, 490.0), (780.0, 570.0), (710.0, 610.0)])).is_some());
    let mut corners = Vec::new();
    for (s, was) in a.shapes.iter().zip([&arc, &across]) {
        assert_eq!(s.subpaths.len(), 1);
        let (p, q) = ends(&s.subpaths[0]);
        let (p, q) = if p.x < q.x { (p, q) } else { (q, p) };
        corners.push((p, q));
        kept_as_it_was(s, was);
    }
    let (l, r) = if at[0].x < at[1].x { (at[0], at[1]) } else { (at[1], at[0]) };
    for (p, q) in corners {
        near(p, l);
        near(q, r);
    }
}

#[test]
fn a_loop_drawn_over_an_edge_loses_its_ends_and_the_edge_stays_whole() {
    let edge = drawn(|t| v(200.0 + 600.0 * t, 300.0 + 20.0 * t + 12.0 * (t * 9.0).sin()));
    let looped = drawn(|t| {
        v(505.0 + 60.0 * (t * 2.0 - 1.0) - 40.0 * (t * std::f32::consts::TAU).sin(), 190.0 + 1040.0 * t * (1.0 - t))
    });
    let at = crosses(&looped, &edge);
    assert_eq!(at.len(), 2, "{at:?}");
    let mut a = art(&[&edge, &looped]);
    assert!(trim_art(&mut a, &run(&[(380.0, 240.0), (620.0, 240.0)])).is_some());
    assert_eq!(a.shapes[0], edge);
    assert_eq!(a.shapes[1].subpaths.len(), 1);
    let (p, q) = ends(&a.shapes[1].subpaths[0]);
    let (first, second) = if at[0].distance(p) < at[1].distance(p) { (at[0], at[1]) } else { (at[1], at[0]) };
    near(p, first);
    near(q, second);
    kept_as_it_was(&a.shapes[1], &looped);
    // over its middle instead: the part between the crossings goes, the ends stay
    let mut a = art(&[&edge, &looped]);
    assert!(trim_art(&mut a, &run(&[(500.0, 400.0), (500.0, 480.0)])).is_some());
    assert_eq!(a.shapes[0], edge);
    let left = &a.shapes[1].subpaths;
    assert_eq!(left.len(), 2);
    assert_eq!((ends(&left[0]).0, ends(&left[1]).1), ends(&looped.subpaths[0]));
    kept_as_it_was(&a.shapes[1], &looped);
}

#[test]
fn a_stroke_crossing_itself_is_trimmed_back_to_there() {
    // the heart in one stroke, its first end's tail and its last's past where it crosses itself
    let one = drawn(|t| match t {
        t if t < 0.25 => bend(v(560.0, 800.0), v(330.0, 620.0), v(302.0, 350.0), t / 0.25),
        t if t < 0.5 => round(v(400.0, 340.0), 98.5, 175.0 + 175.0 * (t - 0.25) / 0.25),
        t if t < 0.75 => round(v(600.0, 340.0), 98.5, 190.0 + 175.0 * (t - 0.5) / 0.25),
        t => bend(v(698.0, 350.0), v(670.0, 620.0), v(440.0, 800.0), (t - 0.75) / 0.25),
    });
    let mut a = art(&[&one]);
    assert!(trim_art(&mut a, &run(&[(420.0, 775.0), (580.0, 775.0)])).is_some());
    assert_eq!(a.shapes[0].subpaths.len(), 1);
    let (p, q) = ends(&a.shapes[0].subpaths[0]);
    near(p, q);
    assert!((p.x - 500.0).abs() < 1.0 && (p.y - 746.0).abs() < 4.0, "{p:?}");
    kept_as_it_was(&a.shapes[0], &one);
    // one tail alone, then the loop's own side: it goes from the crossing round to the end there
    let mut a = art(&[&one]);
    assert!(trim_art(&mut a, &run(&[(540.0, 745.0), (538.0, 830.0)])).is_some());
    let (p, q) = ends(&a.shapes[0].subpaths[0]);
    assert!((p.x - 500.0).abs() < 1.0, "{p:?}");
    assert_eq!(q, ends(&one.subpaths[0]).1);
    assert!(trim_art(&mut a, &run(&[(600.0, 400.0), (760.0, 400.0)])).is_some());
    let (from, to) = ends(&a.shapes[0].subpaths[0]);
    near(from, p);
    assert_eq!((a.shapes[0].subpaths.len(), to), (1, q));
}

#[test]
fn a_line_that_meets_nothing_goes_whole_and_a_near_miss_is_nothing() {
    let wall = line(&[(500.0, 100.0), (500.0, 700.0)]);
    let alone = line(&[(100.0, 400.0), (499.5, 400.0)]);
    let mut a = art(&[&wall, &alone]);
    assert!(trim_art(&mut a, &run(&[(300.0, 350.0), (300.0, 450.0)])).is_some());
    assert_eq!(a.shapes, art(&[&wall]).shapes);
    // a swipe that crosses no line, though it goes over its drawn width, takes nothing
    let mut a = art(&[&wall, &alone]);
    assert!(trim_art(&mut a, &run(&[(200.0, 402.0), (400.0, 402.0)])).is_none());
    assert!(trim_art(&mut a, &run(&[(200.0, 600.0)])).is_none(), "a tap");
    assert_eq!(a, art(&[&wall, &alone]));
    // a closed line alone goes whole too
    let ring = lined(vec![Subpath::polygon(&[v(100.0, 100.0), v(300.0, 100.0), v(200.0, 300.0)])]);
    let mut a = art(&[&ring, &wall]);
    assert!(trim_art(&mut a, &run(&[(200.0, 50.0), (200.0, 150.0)])).is_some());
    assert_eq!(*a.shapes, [wall]);
}

#[test]
fn a_line_ending_on_another_meets_it_and_leaves_no_dot() {
    let wall = line(&[(500.0, 100.0), (500.0, 700.0)]);
    // its end on the wall, a hair before it, and a hair past it
    for x in [500.0, 499.995, 500.005] {
        let stem = line(&[(100.0, 400.0), (x, 400.0)]);
        // the wall under the stem goes up to where the stem ends on it
        let mut a = art(&[&wall, &stem]);
        assert!(trim_art(&mut a, &run(&[(450.0, 600.0), (550.0, 600.0)])).is_some());
        assert_eq!((a.shapes.len(), &a.shapes[1]), (2, &stem), "{x}");
        assert_eq!(a.shapes[0].subpaths.len(), 1);
        near(ends(&a.shapes[0].subpaths[0]).1, v(500.0, 400.0));
        // the stem goes whole, no stub of it left on the wall
        let mut a = art(&[&wall, &stem]);
        assert!(trim_art(&mut a, &run(&[(300.0, 350.0), (300.0, 450.0)])).is_some());
        assert_eq!(a.shapes, art(&[&wall]).shapes, "{x}");
    }
}

#[test]
fn lines_that_only_touch_meet_where_they_touch() {
    let level = line(&[(200.0, 400.0), (800.0, 400.0)]);
    let bowl = drawn(|t| round(v(500.0, 300.0), 100.0, 20.0 + 140.0 * t));
    let mut a = art(&[&level, &bowl]);
    // (the fitted curve's own lowest point, up to its fit off the circle: put on the line)
    let low = bowl.subpaths[0].flatten(0.001).iter().map(|p| p.y).fold(f32::MIN, f32::max);
    for p in &mut a.shapes[1].subpaths[0].points {
        let up = |h: Vec2| v(h.x, h.y + 400.0 - low);
        (p.at, p.inward, p.outward) = (up(p.at), p.inward.map(up), p.outward.map(up));
    }
    let bowl = a.shapes[1].clone();
    assert!(trim_art(&mut a, &run(&[(700.0, 350.0), (700.0, 450.0)])).is_some());
    let end = ends(&a.shapes[0].subpaths[0]).1;
    assert!((end.x - 500.0).abs() < 4.0 && end.y == 400.0, "{end:?}");
    assert!(distance_to_run(&bowl.subpaths[0].flatten(0.001), false, end) < 0.02);
    assert_eq!(a.shapes[1], bowl);
}

#[test]
fn lines_drawn_over_each_other_are_trimmed_alike() {
    // the same line twice, and one that shares a stretch of it, all crossing a wall
    let wall = line(&[(500.0, 100.0), (500.0, 700.0)]);
    let twice = line(&[(100.0, 400.0), (700.0, 400.0)]);
    let mut a = art(&[&wall, &twice, &twice]);
    assert!(trim_art(&mut a, &run(&[(600.0, 350.0), (600.0, 450.0)])).is_some());
    for s in &a.shapes[1..] {
        near(ends(&s.subpaths[0]).1, v(500.0, 400.0));
    }
    // sharing only its middle: the stretch is met at both its ends
    let part = line(&[(150.0, 300.0), (200.0, 400.0), (350.0, 400.0), (400.0, 300.0)]);
    let mut a = art(&[&twice, &part]);
    assert!(trim_art(&mut a, &run(&[(120.0, 350.0), (120.0, 450.0)])).is_some());
    assert_eq!(a.shapes[1], part);
    let left = ends(&a.shapes[0].subpaths[0]);
    assert!(left.0.distance(v(200.0, 400.0)) < 0.02, "{left:?}");
    assert_eq!(left.1, v(700.0, 400.0));
}

#[test]
fn a_closed_line_opens_where_the_others_cross_it() {
    let ring = lined(vec![Subpath::polygon(&[v(300.0, 200.0), v(700.0, 200.0), v(700.0, 600.0), v(300.0, 600.0)])]);
    let bar = line(&[(200.0, 400.0), (800.0, 420.0)]);
    let mut a = art(&[&ring, &bar]);
    // its top half goes, as one piece round its two corners; the bar's ends too
    assert!(trim_art(&mut a, &run(&[(500.0, 150.0), (500.0, 250.0)])).is_some());
    assert_eq!(a.shapes[1], bar);
    let left = &a.shapes[0].subpaths;
    assert_eq!((left.len(), left[0].closed, left[0].points.len()), (1, false, 4));
    let (p, q) = ends(&left[0]);
    near(p, v(700.0, 400.0 + 20.0 * 500.0 / 600.0));
    near(q, v(300.0, 400.0 + 20.0 * 100.0 / 600.0));
    // where it starts and ends (its first point) is no cut: a swipe at the bottom leaves the top whole
    let mut a = art(&[&ring, &bar]);
    assert!(trim_art(&mut a, &run(&[(500.0, 550.0), (500.0, 650.0)])).is_some());
    assert_eq!((a.shapes[0].subpaths.len(), a.shapes[0].subpaths[0].points.len()), (1, 4));
    // met at one place only, it goes whole
    let mut a = art(&[&ring, &line(&[(200.0, 400.0), (400.0, 400.0)])]);
    assert!(trim_art(&mut a, &run(&[(500.0, 150.0), (500.0, 250.0)])).is_some());
    assert_eq!(a.shapes.len(), 1);
}

#[test]
fn a_run_of_several_is_trimmed_alone_and_what_shows_nothing_counts_for_nothing() {
    let wall = line(&[(500.0, 100.0), (500.0, 700.0)]);
    let two = lined(vec![run(&[(100.0, 300.0), (700.0, 300.0)]), run(&[(100.0, 500.0), (700.0, 500.0)])]);
    let mut ghost = line(&[(600.0, 100.0), (600.0, 700.0)]);
    ghost.stroke = Paint::None;
    let mut a = art(&[&wall, &ghost, &two]);
    assert!(trim_art(&mut a, &run(&[(650.0, 450.0), (650.0, 550.0)])).is_some());
    assert_eq!((&a.shapes[0], &a.shapes[1]), (&wall, &ghost));
    assert_eq!(a.shapes[2].subpaths[0], two.subpaths[0]);
    near(ends(&a.shapes[2].subpaths[1]).1, v(500.0, 500.0));
}

fn square(x0: f32, y0: f32, x1: f32, y1: f32) -> VectorShape {
    VectorShape::filled(&[vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)]], Rgba::from_rgb_hex(0x3366cc))
}

fn filled_area(s: &VectorShape) -> f64 {
    area(&flatten_all(&s.subpaths, 0.01))
}

#[test]
fn a_swipe_over_a_filled_shapes_edge_takes_the_part_the_lines_over_it_close_in() {
    let block = square(200.0, 200.0, 600.0, 500.0);
    let cut = line(&[(400.0, 100.0), (440.0, 600.0)]);
    // in from the right: the part right of the line goes, the line stays
    let mut a = art(&[&block, &cut]);
    assert!(trim_art(&mut a, &run(&[(650.0, 350.0), (550.0, 350.0)])).is_some());
    assert_eq!(a.shapes[1], cut);
    let at = |y: f32| 400.0 + 40.0 * (y - 100.0) / 500.0;
    let want = f64::from((at(200.0) + at(500.0)) / 2.0 - 200.0) * 300.0;
    assert!((filled_area(&a.shapes[0]) - want).abs() < 1.0, "{} for {want}", filled_area(&a.shapes[0]));
    let corners: Vec<Vec2> = a.shapes[0].subpaths.iter().flat_map(|s| s.points.iter().map(|p| p.at)).collect();
    assert_eq!(corners.len(), 4, "its own corners and the two on the line: {corners:?}");
    for c in [v(at(200.0), 200.0), v(at(500.0), 500.0)] {
        assert!(corners.iter().any(|p| p.distance(c) < 0.01), "{c:?} in {corners:?}");
    }
    // a swipe that stays inside it takes nothing, over its line only that line
    let mut a = art(&[&block, &cut]);
    assert!(trim_art(&mut a, &run(&[(500.0, 300.0), (550.0, 400.0)])).is_none());
    assert!(trim_art(&mut a, &run(&[(350.0, 300.0), (500.0, 300.0)])).is_some());
    assert_eq!(a.shapes[0], block);
    assert_eq!(a.shapes[1].subpaths.len(), 2, "the line's part over the block went");
    // with nothing over it, the shape goes whole
    let mut a = art(&[&block]);
    assert!(trim_art(&mut a, &run(&[(650.0, 350.0), (550.0, 350.0)])).is_some());
    assert!(a.shapes.is_empty());
}

#[test]
fn a_filled_shape_cut_back_keeps_its_curves() {
    let circle = drawn(|t| round(v(500.0, 400.0), 200.0, 360.0 * t));
    let mut disc = VectorShape { fill: Paint::Colour(Rgba::BLACK), stroke: Paint::None, ..circle };
    disc.subpaths[0].closed = true;
    let bowed = drawn(|t| bend(v(250.0, 350.0), v(500.0, 480.0), v(750.0, 350.0), t));
    let mut a = art(&[&disc, &bowed]);
    assert!(trim_art(&mut a, &run(&[(500.0, 150.0), (500.0, 250.0)])).is_some());
    assert_eq!(a.shapes[1], bowed);
    let left = &a.shapes[0];
    assert_eq!(left.subpaths.len(), 1);
    assert!(left.subpaths[0].closed);
    // a few curves, not a run of short straight pieces
    let most = disc.subpaths[0].points.len() + bowed.subpaths[0].points.len() + 2;
    assert!(left.subpaths[0].points.len() <= most, "{} points", left.subpaths[0].points.len());
    // every point of its edge on the circle's or the bowed line's
    let edges = [disc.subpaths[0].flatten(0.002), bowed.subpaths[0].flatten(0.002)];
    for p in left.subpaths[0].flatten(0.01) {
        let d = distance_to_run(&edges[0], true, p).min(distance_to_run(&edges[1], false, p));
        assert!(d < 0.02, "{p:?} is {d} off both edges");
    }
    let (p, q) = (v(500.0, 595.0), v(500.0, 300.0));
    assert!(left.hit(p, 0.0) && !left.hit(q, 0.0));
}

#[test]
fn the_tail_of_a_filled_stroke_goes_up_to_the_edge_of_the_one_it_crosses() {
    // two strokes of a shape brush: bands 20 wide, crossing
    let level = square(100.0, 390.0, 700.0, 410.0);
    let upright = square(490.0, 100.0, 510.0, 600.0);
    let mut a = art(&[&level, &upright]);
    assert!(trim_art(&mut a, &run(&[(600.0, 350.0), (600.0, 450.0)])).is_some());
    assert_eq!(a.shapes[1], upright);
    // (the part past the other goes; what is under it stays)
    assert!((filled_area(&a.shapes[0]) - 410.0 * 20.0).abs() < 0.5, "{}", filled_area(&a.shapes[0]));
    assert!(a.shapes[0].bounds().x1 <= 512);
}

#[test]
fn a_shape_in_a_space_of_its_own_is_cut_there_where_it_meets_the_others() {
    // a tail drawn on a layer turned, halved and moved; the wall on one that isn't
    let map = Affine::scale(0.5).then(Affine::rotate(0.6)).then(Affine::translate(v(310.0, 120.0)));
    let back = map.inverse().expect("a map");
    let tail = drawn(|t| back.apply(bend(v(100.0, 420.0), v(420.0, 300.0), v(700.0, 460.0), t)));
    let wall = line(&[(500.0, 100.0), (520.0, 700.0)]);
    let seen = VectorShape { subpaths: tail.subpaths.iter().map(|s| s.mapped(map)).collect(), ..tail.clone() };
    let at = crosses(&seen, &wall);
    assert_eq!(at.len(), 1);
    let items = [
        Item::of(&wall, &wall.subpaths, Affine::IDENTITY, true).expect("shows"),
        Item::of(&tail, &tail.subpaths, map, true).expect("shows"),
    ];
    let swipe = run(&[(600.0, 350.0), (600.0, 450.0)]);
    let out = trim(&items, &swipe);
    assert_eq!(out.len(), 1);
    let runs = &out[0].runs;
    assert_eq!((out[0].item, runs.len()), (1, 1));
    assert_eq!(ends(&runs[0]).0, ends(&tail.subpaths[0]).0);
    let end = map.apply(ends(&runs[0]).1);
    assert!(end.distance(at[0]) < 0.01, "{end:?} for {:?}", at[0]);
    kept_as_it_was(&VectorShape { subpaths: runs.clone(), ..tail.clone() }, &tail);
    // one that may not be trimmed still closes the others off
    let fixed = [Item { trims: false, ..items[1] }, items[0]];
    assert!(trim(&fixed, &swipe).is_empty());
    let out = trim(&fixed, &run(&[(450.0, 600.0), (600.0, 600.0)]));
    assert_eq!(out.len(), 1);
    assert!(ends(&out[0].runs[0]).1.distance(at[0]) < 0.01);
}

/// Seeded numbers in 0..1.
fn numbers(mut seed: u64) -> impl FnMut() -> f32 {
    move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((seed >> 40) as f32) / (1u64 << 24) as f32
    }
}

/// A pen's wavering line somewhere on a page `w` × `h`.
fn scrawl(rnd: &mut impl FnMut() -> f32, w: f32, h: f32, length: f32) -> VectorShape {
    let mut p = v(rnd() * w, rnd() * h);
    let mut dir = rnd() * std::f32::consts::TAU;
    let turn = rnd() * 0.06 - 0.03;
    let wave = rnd() * 0.05;
    let mut pts = vec![p];
    for k in 0..(length / 4.0) as usize {
        dir += turn + wave * (k as f32 * 0.2).sin();
        p = p + v(dir.cos(), dir.sin()) * 4.0;
        pts.push(p);
    }
    lined(vec![Subpath { points: fit::fit_line(&pts, 1.02), closed: false }])
}

/// What is left of line `k` of `all` after `swipe`, found the slow way: the line made straight very
/// finely, its meetings with every other piece looked for one by one, and each stretch between two
/// of them that the swipe crosses taken out.
fn slowly(all: &[VectorShape], k: usize, swipe: &Subpath) -> Vec<(f32, f32)> {
    let fine = |s: &Subpath| s.flatten(0.004);
    let own = fine(&all[k].subpaths[0]);
    let far: Vec<f32> = std::iter::once(0.0)
        .chain(own.windows(2).scan(0.0, |sum, w| {
            *sum += w[0].distance(w[1]);
            Some(*sum)
        }))
        .collect();
    let at = |line: &[Vec2], itself: bool| -> Vec<f32> {
        let mut out = Vec::new();
        for (i, s) in own.windows(2).enumerate() {
            for (j, t) in line.windows(2).enumerate() {
                if itself && i.abs_diff(j) < 2 {
                    continue;
                }
                if let Some((u, w)) = crossing(P::of(s[0]), P::of(s[1]), P::of(t[0]), P::of(t[1])) {
                    let g = far[i] + (far[i + 1] - far[i]) * u as f32;
                    if itself && (g - (far[j] + (far[j + 1] - far[j]) * w as f32)).abs() < 1.0 {
                        continue;
                    }
                    out.push(g);
                }
            }
        }
        out
    };
    let mut cuts: Vec<f32> = all
        .iter()
        .enumerate()
        .flat_map(|(j, s)| at(&fine(&s.subpaths[0]), j == k))
        .chain([0.0, far[far.len() - 1]])
        .collect();
    cuts.sort_by(f32::total_cmp);
    let touched = at(&fine(swipe), false);
    let mut out: Vec<(f32, f32)> = Vec::new();
    for w in cuts.windows(2) {
        if w[1] - w[0] < 0.05 || touched.iter().any(|g| (w[0]..=w[1]).contains(g)) {
            continue;
        }
        match out.last_mut() {
            Some(last) if w[0] - last.1 < 0.05 => last.1 = w[1],
            _ => out.push((w[0], w[1])),
        }
    }
    out
}

/// Random drawings and swipes: what is left of every line is what looking at every pair of pieces
/// one by one leaves, to a few hundredths of a pixel.
#[test]
fn trimming_random_drawings_leaves_what_the_slow_way_does() {
    let mut rnd = numbers(0x51ed_270b_9f3a_4417);
    let (mut lines, mut cut, mut gone, mut pieces) = (0, 0, 0, 0);
    for _ in 0..24 {
        let all: Vec<VectorShape> = (0..24)
            .map(|_| {
                let long = 60.0 + rnd() * 700.0;
                scrawl(&mut rnd, 700.0, 500.0, long)
            })
            .collect();
        let swipe = scrawl(&mut rnd, 700.0, 500.0, 1200.0).subpaths.remove(0);
        let items: Vec<Item> = all.iter().filter_map(|s| Item::of(s, &s.subpaths, Affine::IDENTITY, true)).collect();
        let out: BTreeMap<usize, Vec<Subpath>> = trim(&items, &swipe).into_iter().map(|t| (t.item, t.runs)).collect();
        for (k, s) in all.iter().enumerate() {
            let want = slowly(&all, k, &swipe);
            let got = out.get(&k).unwrap_or(&s.subpaths);
            // the point `far` along the line
            let own = s.subpaths[0].flatten(0.004);
            let along = |far: f32| -> Vec2 {
                let mut left = far;
                for w in own.windows(2) {
                    let len = w[0].distance(w[1]);
                    if left <= len {
                        return w[0].lerp(w[1], if len > 0.0 { left / len } else { 0.0 });
                    }
                    left -= len;
                }
                own[own.len() - 1]
            };
            lines += 1;
            cut += usize::from(out.contains_key(&k));
            gone += usize::from(got.is_empty());
            pieces += got.len();
            assert_eq!(got.len(), want.len(), "line {k}: {want:?} for {:?}", got.iter().map(ends).collect::<Vec<_>>());
            for (g, &(a, b)) in got.iter().zip(&want) {
                let (p, q) = ends(g);
                let (dp, dq) = (p.distance(along(a)), q.distance(along(b)));
                assert!(dp < 0.05 && dq < 0.05, "line {k}: {p:?}..{q:?} is {dp} and {dq} off {a}..{b}");
                let length: f32 = g.flatten(0.004).windows(2).map(|w| w[0].distance(w[1])).sum();
                assert!((length - (b - a)).abs() < 0.2, "line {k}: {length} long for {a}..{b}");
            }
            if out.contains_key(&k) {
                kept_as_it_was(&VectorShape { subpaths: got.clone(), ..s.clone() }, s);
            }
        }
    }
    eprintln!("{lines} lines: {cut} trimmed ({gone} gone whole), {pieces} pieces left");
    assert!(cut > 90 && gone > 3 && pieces > lines);
}

/// A layer of 500 strokes is trimmed within two frames: a swipe across all the page, one over a
/// few tails, and hatching (500 lines side by side, all crossing one edge) with all its tails taken
/// at once.
#[test]
fn a_swipe_across_five_hundred_strokes_is_done_within_two_frames() {
    let mut rnd = numbers(0x2545_f491_4f6c_dd1d);
    let mut sketch = VectorArt::default();
    for _ in 0..500 {
        let long = 80.0 + rnd() * 900.0;
        sketch.shapes.push(scrawl(&mut rnd, 1920.0, 1080.0, long));
    }
    let mut hatching = VectorArt::default();
    hatching.shapes.push(line(&[(0.0, 900.0), (1920.0, 880.0)]));
    for k in 0..500 {
        let x = k as f32 * 3.6;
        hatching.shapes.push(drawn(|t| v(x + 600.0 * t * (1.0 - 0.1 * t), 60.0 + 900.0 * t)));
    }
    let wide = Subpath {
        points: fit::fit_line(
            &(0..=300).map(|i| v(i as f32 * 6.4, 540.0 + 300.0 * (i as f32 * 0.05).sin())).collect::<Vec<_>>(),
            1.02,
        ),
        closed: false,
    };
    let short = run(&[(900.0, 500.0), (1000.0, 560.0)]);
    let tails = run(&[(0.0, 930.0), (1920.0, 920.0)]);
    // (a debug build's checks, and a PC busy with other things; two frames of 60 a second otherwise)
    let most = if cfg!(debug_assertions) { 120.0 } else { 33.0 };
    for (name, art, swipe) in [("wide", &sketch, &wide), ("short", &sketch, &short), ("hatching", &hatching, &tails)] {
        let mut best = f64::MAX;
        let mut changed = 0;
        for _ in 0..7 {
            let mut a = art.clone();
            let started = std::time::Instant::now();
            assert!(trim_art(&mut a, swipe).is_some(), "{name}");
            best = best.min(started.elapsed().as_secs_f64() * 1e3);
            changed = art.shapes.iter().filter(|s| !a.shapes.contains(s)).count();
        }
        let points: usize = art.shapes.iter().flat_map(|s| &s.subpaths).map(|s| s.points.len()).sum();
        eprintln!("{name}: {best:.2} ms, {changed} of {} shapes trimmed ({points} points)", art.shapes.len());
        assert!(best < most, "{name} took {best:.1} ms");
        if name == "hatching" {
            assert!(changed > 350, "{changed} tails");
        }
    }
}
