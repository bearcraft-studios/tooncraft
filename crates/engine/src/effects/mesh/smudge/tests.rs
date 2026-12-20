use super::*;
use crate::effects::mesh::Mesh;

/// A mesh of `n` × `n` points `gap` apart (each row a little along from the last, so every cell
/// splits one way).
fn grid(n: usize, gap: f32) -> Mesh {
    let points = (0..n * n)
        .map(|k| Vec2::new((k % n) as f32 * gap + (k / n) as f32 * gap * 0.1, (k / n) as f32 * gap))
        .collect();
    let mut m = Mesh { points, ..Mesh::default() };
    m.triangulate();
    m
}

fn brush(m: &Mesh, size: f32, strength: f32) -> Push {
    Push::new(m.points.clone(), &m.points, m.triangles().collect(), size, strength)
}

#[test]
fn the_push_is_whole_in_the_middle_and_falls_smoothly_to_nothing_at_the_edge() {
    assert_eq!((falloff(0.0), falloff(0.5), falloff(1.0), falloff(2.0)), (1.0, 0.5, 0.0, 0.0));
    let all: Vec<f32> = (0..=20).map(|k| falloff(k as f32 / 20.0)).collect();
    assert!(all.windows(2).all(|w| w[1] < w[0]), "{all:?}");
}

#[test]
fn points_go_with_the_brush_by_how_near_its_middle_they_are() {
    // three loose points: under the brush's middle, half way out, and past its edge
    let points = vec![Vec2::new(0.0, 0.0), Vec2::new(0.0, 50.0), Vec2::new(0.0, 120.0)];
    let mut p = Push::new(points.clone(), &points, Vec::new(), 200.0, 1.0);
    assert_eq!(p.go(Vec2::ZERO, Vec2::new(30.0, 0.0), (1.0, 1.0)), vec![0, 1]);
    let x: Vec<f32> = p.points().iter().map(|p| p.x).collect();
    println!("30 px of brush: middle {:.2}, half way out {:.2}, past the edge {:.2}", x[0], x[1], x[2]);
    // the middle one goes four fifths of the way, the one half way out half of that, the third stays
    assert!((x[0] - 24.0).abs() < 0.1, "{x:?}");
    assert!((x[1] - 11.9).abs() < 0.2, "{x:?}");
    assert_eq!(x[2], 0.0);
    assert!(p.points().iter().zip(&points).all(|(a, b)| a.y == b.y));
}

#[test]
fn the_pens_pressure_and_the_strength_say_how_hard_it_pushes() {
    let push = |strength: f32, pressure: (f32, f32)| {
        let points = vec![Vec2::ZERO];
        let mut p = Push::new(points.clone(), &points, Vec::new(), 400.0, strength);
        p.go(Vec2::ZERO, Vec2::new(10.0, 0.0), pressure);
        p.points()[0].x
    };
    let whole = push(1.0, (1.0, 1.0));
    let (half, light) = (push(1.0, (0.5, 0.5)), push(1.0, (0.1, 0.1)));
    println!("10 px at pressure 1: {whole:.2}, 0.5: {half:.2}, 0.1: {light:.2}");
    assert!((whole - 8.0).abs() < 0.05 && (half - 4.0).abs() < 0.05 && (light - 0.8).abs() < 0.05);
    // the strength as the pressure, a rising pressure by its middle
    assert!((push(0.5, (1.0, 1.0)) - half).abs() < 1e-3);
    assert!((push(1.0, (0.0, 1.0)) - half).abs() < 0.1);
    // none at no pressure or strength, and none for numbers that are none
    assert_eq!((push(1.0, (0.0, 0.0)), push(0.0, (1.0, 1.0)), push(f32::NAN, (1.0, 1.0))), (0.0, 0.0, 0.0));
    let mut p = Push::new(vec![Vec2::ZERO], &[Vec2::ZERO], Vec::new(), 100.0, 1.0);
    assert!(p.go(Vec2::ZERO, Vec2::new(f32::NAN, 0.0), (1.0, 1.0)).is_empty());
    assert!(p.go(Vec2::ZERO, Vec2::ZERO, (1.0, 1.0)).is_empty());
}

/// A brush going right over a row of points and on moves them all alike: none swept up into a heap
/// with the next.
#[test]
fn points_passed_over_move_alike_and_keep_their_order() {
    let points: Vec<Vec2> = (0..41).map(|k| Vec2::new(k as f32 * 25.0, 0.0)).collect();
    let mut p = Push::new(points.clone(), &points, Vec::new(), 200.0, 1.0);
    let mut at = Vec2::new(-200.0, 0.0);
    while at.x < 1500.0 {
        let to = at + Vec2::new(14.0, 0.0);
        p.go(at, to, (1.0, 1.0));
        at = to;
    }
    let by: Vec<f32> = p.points().iter().zip(&points).map(|(a, b)| a.x - b.x).collect();
    let (least, most) = by.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    let gaps = p.points().windows(2).map(|w| w[1].x - w[0].x).fold(f32::MAX, f32::min);
    println!(
        "a brush 200 across passed over 41 points: each moved {least:.0} to {most:.0} px, {gaps:.1} apart at least"
    );
    assert!(least > 235.0 && most < 250.0 && most - least < 1.0, "{by:?}");
    assert!(gaps > 24.5, "{gaps}");
}

#[test]
fn no_stroke_turns_a_triangle_over_or_squeezes_it_to_nothing() {
    let m = grid(12, 40.0);
    let triangles: Vec<[usize; 3]> = m.triangles().collect();
    let sizes: Vec<f32> = triangles.iter().map(|t| doubled(&m.points, *t)).collect();
    // strokes to and fro over all of it, small brushes and large, by a fixed run of numbers
    let mut seed = 7u32;
    let mut next = |most: f32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) as f32 / 65_536.0 * most
    };
    for size in [30.0, 90.0, 200.0, 600.0] {
        let mut p = brush(&m, size, 1.0);
        let mut at = Vec2::new(next(480.0), next(440.0));
        let mut far = 0.0f32;
        for _ in 0..200 {
            let to = Vec2::new(next(480.0), next(440.0));
            p.go(at, to, (1.0, 1.0));
            at = to;
            for (t, size) in triangles.iter().zip(&sizes) {
                let now = doubled(p.points(), *t) / size;
                assert!(now > 0.0, "a brush {size} across turned {t:?} over: {now}");
            }
            far = p.points().iter().zip(&m.points).fold(far, |far, (a, b)| far.max(a.distance(*b)));
        }
        println!("a brush {size} across: points carried up to {far:.0} px, no triangle turned over");
        assert!(far > 20.0, "{size}: hardly moved: {far}");
    }
}
