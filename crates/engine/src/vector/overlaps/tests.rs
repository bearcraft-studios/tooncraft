use super::*;
use crate::colour::Rgba;
use crate::keyframes::{FLOAT, KeyValue, OPACITY};
use crate::vector::VectorArt;
use crate::vector::path_layer::PathArt;

fn square(x: f32, y: f32, side: f32) -> Subpath {
    Subpath::polygon(&[Vec2::new(x, y), Vec2::new(x + side, y), Vec2::new(x + side, y + side), Vec2::new(x, y + side)])
}

fn shape(sub: Subpath) -> VectorShape {
    VectorShape { subpaths: vec![sub], fill: Paint::Colour(Rgba::new(1.0, 0.0, 0.0, 1.0)), ..VectorShape::default() }
}

fn places(s: &Subpath) -> Vec<(f32, f32)> {
    s.points.iter().map(|p| (p.at.x, p.at.y)).collect()
}

#[test]
fn two_overlapping_squares_each_get_a_point_where_the_other_crosses_it() {
    let cut = cut_where_they_meet(&[vec![square(0.0, 0.0, 10.0)], vec![square(5.0, 5.0, 10.0)]]).unwrap();
    // the first square's right side is crossed at (10, 5), its bottom at (5, 10)
    assert_eq!(places(&cut[0][0]), vec![(0.0, 0.0), (10.0, 0.0), (10.0, 5.0), (10.0, 10.0), (5.0, 10.0), (0.0, 10.0)]);
    // the second's top at (10, 5), its left at (5, 10): the same places exactly
    assert_eq!(places(&cut[1][0]), vec![(5.0, 5.0), (10.0, 5.0), (15.0, 5.0), (15.0, 15.0), (5.0, 15.0), (5.0, 10.0)]);
    assert!(cut.iter().flatten().all(|s| s.closed));
}

#[test]
fn a_shared_stretch_of_outline_is_cut_at_its_ends_and_nowhere_between() {
    // the squares share x = 10 from y = 4 to y = 10
    let cut = cut_where_they_meet(&[vec![square(0.0, 0.0, 10.0)], vec![square(10.0, 4.0, 10.0)]]).unwrap();
    assert_eq!(places(&cut[0][0]), vec![(0.0, 0.0), (10.0, 0.0), (10.0, 4.0), (10.0, 10.0), (0.0, 10.0)]);
    assert_eq!(places(&cut[1][0]), vec![(10.0, 4.0), (20.0, 4.0), (20.0, 14.0), (10.0, 14.0), (10.0, 10.0)]);
    // a square laid exactly over another: they meet only at their own corners
    assert!(cut_where_they_meet(&[vec![square(0.0, 0.0, 10.0)], vec![square(0.0, 0.0, 10.0)]]).is_none());
    // apart, or touching corner to corner: nothing
    assert!(cut_where_they_meet(&[vec![square(0.0, 0.0, 10.0)], vec![square(30.0, 0.0, 10.0)]]).is_none());
    assert!(cut_where_they_meet(&[vec![square(0.0, 0.0, 10.0)], vec![square(10.0, 10.0, 10.0)]]).is_none());
    // a shape's own runs never cut each other
    assert!(cut_where_they_meet(&[vec![square(0.0, 0.0, 10.0), square(5.0, 5.0, 10.0)]]).is_none());
}

#[test]
fn a_curve_is_cut_on_the_line_crossing_it_and_draws_as_it_did() {
    // a round blob (four curves) crossed by a long thin bar
    let k = 0.5523 * 20.0;
    let c = Vec2::new(30.0, 30.0);
    let pt = |x: f32, y: f32, i: (f32, f32), o: (f32, f32)| PathPoint {
        at: c + Vec2::new(x, y),
        inward: Some(c + Vec2::new(x + i.0, y + i.1)),
        outward: Some(c + Vec2::new(x + o.0, y + o.1)),
    };
    let blob = Subpath {
        points: vec![
            pt(20.0, 0.0, (0.0, -k), (0.0, k)),
            pt(0.0, 20.0, (k, 0.0), (-k, 0.0)),
            pt(-20.0, 0.0, (0.0, k), (0.0, -k)),
            pt(0.0, -20.0, (-k, 0.0), (k, 0.0)),
        ],
        closed: true,
    };
    let bar =
        Subpath::polygon(&[Vec2::new(0.0, 28.0), Vec2::new(60.0, 28.0), Vec2::new(60.0, 33.0), Vec2::new(0.0, 33.0)]);
    let mut p = Project::new("t", 64, 64, 24);
    let mut l = p.new_vector_layer("V");
    l.vector = Some(VectorArt { shapes: vec![shape(blob), shape(bar)].into() });
    l.redraw();
    let before = l.pixels.clone();
    assert!(cut_vector_layer(&mut l));
    let shapes = &l.vector.as_ref().unwrap().shapes;
    // the blob crossed four times, the bar's long sides twice each
    assert_eq!((shapes[0].subpaths[0].points.len(), shapes[1].subpaths[0].points.len()), (8, 8));
    // each of the blob's new points is one of the bar's, on the bar's sides
    let bar_points: Vec<Vec2> = shapes[1].subpaths[0].points.iter().map(|q| q.at).collect();
    let new: Vec<Vec2> = shapes[0].subpaths[0]
        .points
        .iter()
        .map(|q| q.at)
        .filter(|q| (q.y - 28.0).abs() < 1e-3 || (q.y - 33.0).abs() < 1e-3)
        .collect();
    assert_eq!(new.len(), 4);
    assert!(new.iter().all(|q| bar_points.contains(q)));
    // drawn again, the same picture: only edge pixels differ, a little (the cut curves flattened
    // into straight pieces of their own), and the area covered stays within a thousandth
    let all = before.bounds();
    let (a, b) = (before.read_rect(all), l.pixels.read_rect(all));
    let worst = a.iter().zip(&b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
    assert!(worst <= 40, "{worst}");
    let cover = |px: &[u8]| px.chunks(4).map(|p| f64::from(p[3])).sum::<f64>();
    let (ca, cb) = (cover(&a), cover(&b));
    assert!((ca - cb).abs() / ca < 1e-3, "{ca} {cb}");
    // done again, nothing more to cut
    assert!(!cut_vector_layer(&mut l));
}

#[test]
fn a_layer_with_a_stroke_that_shows_an_open_run_or_a_rounded_corner_is_left_whole() {
    let mut p = Project::new("t", 32, 32, 24);
    let both = || vec![shape(square(0.0, 0.0, 10.0)), shape(square(5.0, 5.0, 10.0))];
    let mut l = p.new_vector_layer("V");
    // a stroke that shows on one of them
    let mut shapes = both();
    shapes[1].stroke = Paint::Colour(Rgba::new(0.0, 0.0, 0.0, 1.0));
    shapes[1].stroke_width = 2.0;
    l.vector = Some(VectorArt { shapes: shapes.clone().into() });
    assert!(!cut_vector_layer(&mut l));
    // a clear stroke, or one of no width, doesn't count
    shapes[1].stroke = Paint::Colour(Rgba::new(0.0, 0.0, 0.0, 0.0));
    l.vector = Some(VectorArt { shapes: shapes.clone().into() });
    assert!(cut_vector_layer(&mut l));
    shapes[1].stroke = Paint::Colour(Rgba::new(0.0, 0.0, 0.0, 1.0));
    shapes[1].stroke_width = 0.0;
    l.vector = Some(VectorArt { shapes: shapes.into() });
    assert!(cut_vector_layer(&mut l));
    // an open run
    let mut shapes = both();
    shapes[0].subpaths[0].closed = false;
    l.vector = Some(VectorArt { shapes: shapes.into() });
    assert!(!cut_vector_layer(&mut l));
    // a rounded corner
    let mut shapes = both();
    shapes[0].path_other.insert("r".into(), serde_json::json!([{"s": 0, "p": 1}, 3.0]));
    l.vector = Some(VectorArt { shapes: shapes.clone().into() });
    assert!(!cut_vector_layer(&mut l));
    // a corner kept sharp (radius 0) doesn't count, and is let go with the old places
    shapes[0].path_other.insert("r".into(), serde_json::json!([{"s": 0, "p": 1}, 0.0]));
    l.vector = Some(VectorArt { shapes: shapes.into() });
    assert!(cut_vector_layer(&mut l));
    assert!(!l.vector.as_ref().unwrap().shapes[0].path_other.contains_key("r"));
}

fn path_layer(p: &mut Project, name: &str, sub: Subpath) -> DrawingLayer {
    let art = PathArt { shape: shape(sub), ..PathArt::default() };
    let mut l = p.new_path_layer(name, art);
    l.depth = 1;
    l
}

#[test]
fn a_group_of_path_layers_is_cut_unless_one_has_keys_or_it_holds_more_than_path_layers() {
    let mut p = Project::new("t", 32, 32, 24);
    let g = p.new_layer_group("G");
    let a = path_layer(&mut p, "A", square(0.0, 0.0, 10.0));
    let b = path_layer(&mut p, "B", square(5.0, 5.0, 10.0));
    let mut layers = [g.clone(), a.clone(), b.clone()];
    assert!(cut_group(&mut layers, 0));
    let n = |l: &DrawingLayer| l.path.as_ref().unwrap().shape.subpaths[0].points.len();
    assert_eq!((n(&layers[1]), n(&layers[2])), (6, 6));
    // one with keys (any): the group is left whole
    let mut keyed = b.clone();
    keyed.keyframes.channel_mut(OPACITY, FLOAT).unwrap().set(0, KeyValue::Float(0.5), &Default::default());
    let mut layers = [g.clone(), a.clone(), keyed];
    assert!(!cut_group(&mut layers, 0));
    assert_eq!(n(&layers[1]), 4);
    // a pixel layer, or a group, inside it
    let mut pixel = p.new_drawing_layer("P");
    pixel.depth = 1;
    assert!(!cut_group(&mut [g.clone(), a.clone(), b.clone(), pixel], 0));
    let mut inner = p.new_layer_group("H");
    inner.depth = 1;
    let mut deep = b.clone();
    deep.depth = 2;
    assert!(!cut_group(&mut [g.clone(), a.clone(), inner, deep], 0));
    // an empty group, or a path layer that isn't a group
    assert!(!cut_group(&mut [g.clone()], 0));
    assert!(!cut_group(&mut [a.clone(), b.clone()], 0));
}

#[test]
fn every_scene_and_clip_is_gone_through_and_the_layers_changed_counted() {
    let mut p = Project::new("t", 32, 32, 24);
    let mut row = p.new_animation_layer("Row");
    let mut d = p.new_drawing(1, 1);
    let mut v = p.new_vector_layer("V");
    v.vector = Some(VectorArt { shapes: vec![shape(square(0.0, 0.0, 10.0)), shape(square(5.0, 5.0, 10.0))].into() });
    let mut apart = p.new_vector_layer("Apart");
    apart.vector =
        Some(VectorArt { shapes: vec![shape(square(0.0, 0.0, 4.0)), shape(square(20.0, 20.0, 4.0))].into() });
    let g = p.new_layer_group("G");
    let a = path_layer(&mut p, "A", square(0.0, 0.0, 10.0));
    let b = path_layer(&mut p, "B", square(10.0, 4.0, 10.0));
    d.layers = vec![v, apart, g, a, b];
    row.drawings = vec![d];
    p.scenes[0].layers = vec![row];
    assert_eq!(remove_partial_overlaps(&mut p), 2);
    let layers = &p.scenes[0].layers[0].drawings[0].layers;
    assert_eq!(layers[0].vector.as_ref().unwrap().shapes[0].subpaths[0].points.len(), 6);
    assert_eq!(layers[1].vector.as_ref().unwrap().shapes[0].subpaths[0].points.len(), 4);
    assert_eq!(layers[3].path.as_ref().unwrap().shape.subpaths[0].points.len(), 5);
    // gone through again: nothing left to cut
    assert_eq!(remove_partial_overlaps(&mut p), 0);
}

#[test]
fn cuts_too_near_the_one_before_or_the_end_are_one() {
    let c: Cubic = [P { x: 0.0, y: 0.0 }, P { x: 0.0, y: 0.0 }, P { x: 10.0, y: 0.0 }, P { x: 10.0, y: 0.0 }];
    let p = |t: f64| at(&c, t);
    let pieces = cut_curve(&c, vec![(0.5, p(0.5)), (0.505, p(0.505)), (0.25, p(0.25)), (0.995, p(0.995))]);
    assert_eq!(pieces.len(), 3);
    assert_eq!(pieces[0][3], p(0.25));
    assert_eq!(pieces[1][0], p(0.25));
    assert_eq!(pieces[1][3], p(0.5));
    assert_eq!(pieces[2][3], c[3]);
}

/// A circle of four points with handles.
fn circle(cx: f32, cy: f32, r: f32) -> Subpath {
    let k = 0.552_284_8 * r;
    let point = |x: f32, y: f32, dx: f32, dy: f32| PathPoint {
        at: Vec2::new(x, y),
        inward: Some(Vec2::new(x - dx, y - dy)),
        outward: Some(Vec2::new(x + dx, y + dy)),
    };
    Subpath {
        points: vec![
            point(cx + r, cy, 0.0, k),
            point(cx, cy + r, -k, 0.0),
            point(cx - r, cy, 0.0, -k),
            point(cx, cy - r, k, 0.0),
        ],
        closed: true,
    }
}

#[test]
fn two_shapes_joined_keep_their_own_points_and_curves() {
    // overlapping squares: one run round both, through the places their sides cross
    let both = joined(&[square(0.0, 0.0, 10.0)], &[square(5.0, 5.0, 10.0)]).unwrap();
    assert_eq!(both.len(), 1);
    assert_eq!(
        places(&both[0]),
        vec![(0.0, 0.0), (10.0, 0.0), (10.0, 5.0), (15.0, 5.0), (15.0, 15.0), (5.0, 15.0), (5.0, 10.0), (0.0, 10.0)]
    );
    // one wholly inside the other: the outer one as it was
    assert_eq!(joined(&[square(0.0, 0.0, 20.0)], &[square(5.0, 5.0, 5.0)]).unwrap(), vec![square(0.0, 0.0, 20.0)]);
    assert_eq!(joined(&[square(5.0, 5.0, 5.0)], &[square(0.0, 0.0, 20.0)]).unwrap(), vec![square(0.0, 0.0, 20.0)]);
    // overlapping circles: each one's points outside the other kept where they were, and the
    // outline fills what the two filled
    let both = joined(&[circle(0.0, 0.0, 10.0)], &[circle(15.0, 0.0, 10.0)]).unwrap();
    assert_eq!(both.len(), 1);
    let at = places(&both[0]);
    for p in [(0.0, 10.0), (-10.0, 0.0), (0.0, -10.0), (15.0, 10.0), (25.0, 0.0), (15.0, -10.0)] {
        assert!(at.contains(&p), "{p:?} not kept in {at:?}");
    }
    assert_eq!(at.len(), 8);
    let outline = flatten_all(&both, 0.01);
    for y in -12..=12 {
        for x in -12..=27 {
            let p = P { x: f64::from(x) + 0.37, y: f64::from(y) + 0.21 };
            let r = p.x.hypot(p.y).min((p.x - 15.0).hypot(p.y));
            if (r - 10.0).abs() > 0.1 {
                assert_eq!(inside(&outline, p), r < 10.0, "at {p:?}");
            }
        }
    }
    // a stretch of outline the two share can't be told inside or out: left to the caller
    assert!(joined(&[square(0.0, 0.0, 10.0)], &[square(10.0, 4.0, 10.0)]).is_none());
}
