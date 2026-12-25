//! Keys on a path of many points (a merged drawing is one path of every shape it was made of): its
//! Control Points and Corner Radius rows stand for a channel for each point. What Add Keyframe, a
//! move, an easing, a copy and paste, a loop, a delete, a drag of points and the radius slider leave
//! on every channel, and how long each holds the interface.

use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use tooncraft_engine::colour::Rgba;
use tooncraft_engine::easing::{EaseKind, Easing};
use tooncraft_engine::effects::{self, Effect, EffectKind};
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::keyframes::{Channel, Keyframes};
use tooncraft_engine::project::{DrawingLayer, Project};
use tooncraft_engine::vector::path::{PathPoint, Subpath};
use tooncraft_engine::vector::path_layer::{PathArt, corner_channel, point_channel};
use tooncraft_engine::vector::{Paint, VectorShape};

use super::select::KeyMenuAction;
use super::value_at;
use crate::editor::path_tool::set_points;
use crate::editor::{Editor, EffectControl, KeyRowAction, Viewport};

/// The points of each shape.
const POINTS: usize = 20;
/// The places of the rows Control Points and Corner Radius.
const ROWS: [usize; 2] = [4, 5];

/// Shape `k`: a ring of points 5 across, every fourth with handles, 12 from the ones beside it.
fn shape(k: usize) -> Subpath {
    let middle = Vec2::new(10.0 + 12.0 * (k % 32) as f32, 10.0 + 12.0 * (k / 32) as f32);
    let points = (0..POINTS).map(|p| {
        let (s, c) = (p as f32 / POINTS as f32 * std::f32::consts::TAU).sin_cos();
        let at = middle + Vec2::new(c, s) * 5.0;
        let handle = |k: f32| (p % 4 == 0).then_some(at + Vec2::new(-s, c) * k);
        PathPoint { at, inward: handle(-1.5), outward: handle(1.5) }
    });
    Subpath { points: points.collect(), closed: true }
}

/// An editor on a drawing over frames 1 to 12 with one path layer of `shapes` shapes, some of its
/// corners rounded, in keyframe mode with both rows of its points selected.
fn editor(shapes: usize) -> Editor {
    let mut p = Project::new("t", 400, 400, 24);
    let mut art = PathArt {
        shape: VectorShape {
            subpaths: (0..shapes).map(shape).collect(),
            fill: Paint::Colour(Rgba::new(0.0, 0.0, 0.0, 1.0)),
            ..VectorShape::default()
        },
        ..PathArt::default()
    };
    art.corners = (0..shapes).map(|s| ((s, 1), 0.5)).collect();
    let layer = p.new_path_layer("Path", art);
    let mut d = p.new_drawing(1, 12);
    d.layers = vec![layer];
    p.scenes[0].layers[0].drawings = vec![d];
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 400.0, height: 400.0, density: 1.0, insets: [0.0; 4] });
    e.set_keyframe_mode(true);
    e.set_picked_rows(Some(ROWS[0]), BTreeSet::from(ROWS));
    let rows = e.key_rows();
    assert_eq!(ROWS.map(|r| rows[r].label.as_str()), ["Control Points", "Corner Radius"]);
    e
}

fn layer(e: &Editor) -> &DrawingLayer {
    &e.current_drawing().unwrap().layers[0]
}

/// Every channel of both rows, the points' first.
fn channels(shapes: usize) -> Vec<String> {
    let all = || (0..shapes).flat_map(|s| (0..POINTS).map(move |p| (s, p)));
    all().map(|(s, p)| point_channel(s, p)).chain(all().map(|(s, p)| corner_channel(s, p))).collect()
}

/// `f` of every one of both rows' channels: all the same.
fn on_all<T: PartialEq + std::fmt::Debug>(e: &Editor, shapes: usize, f: impl Fn(&Channel) -> T) -> T {
    let by_id: HashMap<&str, &Channel> = layer(e).keyframes.channels.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut each = channels(shapes).into_iter().map(|id| f(by_id[id.as_str()]));
    let first = each.next().unwrap();
    assert!(each.all(|x| x == first), "every channel {first:?}");
    first
}

fn frames(c: &Channel) -> Vec<i64> {
    c.keys.iter().map(|k| k.frame).collect()
}

/// The path layer's keys with one at `local` on each of `ids`, put on one after another.
fn one_by_one(e: &Editor, ids: &[String], local: i64) -> Keyframes {
    let mut l = layer(e).clone();
    for id in ids {
        let Some(value) = value_at(&l, id, local) else { continue };
        let first = value_at(&l, id, 0);
        super::key(&mut l.keyframes, id, local, value, e.default_easing(), first);
    }
    l.keyframes
}

/// Selects both rows' keys at `locals` (frames from the drawing's first).
fn pick(e: &mut Editor, locals: &[i64]) {
    e.set_picked_keys(ROWS.into_iter().flat_map(|r| locals.iter().map(move |l| (r, *l))).collect());
}

#[test]
fn add_keyframe_keys_every_point_as_one_after_another_would() {
    let mut e = editor(6);
    let ids = channels(6);
    // nothing keyed yet: a key there and one on the first frame
    e.go_to_frame(5);
    let wanted = one_by_one(&e, &ids, 4);
    assert!(e.add_keyframe());
    assert_eq!(layer(&e).keyframes, wanted);
    assert_eq!(on_all(&e, 6, frames), [0, 4]);
    // some points put elsewhere on frame 9, their keys there alone
    e.go_to_frame(9);
    let keying = e.opacity_keying();
    let moved: Vec<(usize, usize, PathPoint)> = (0..6).map(|s| (s, 3, PathPoint::corner(300.0, 7.0))).collect();
    assert!(e.edit_layer(0, |l| set_points(&keying, l, &moved)));
    // between keys, the others there and these: the values the keys give
    for frame in [7, 9, 12] {
        let local = i64::from(frame) - 1;
        e.go_to_frame(frame);
        let wanted = one_by_one(&e, &ids, local);
        assert!(e.add_keyframe());
        assert_eq!(layer(&e).keyframes, wanted, "{frame}");
        // again on the same frame: nothing new
        assert!(!e.add_keyframe());
        assert_eq!(layer(&e).keyframes, wanted, "{frame}");
    }
    assert_eq!(on_all(&e, 6, frames), [0, 4, 6, 8, 11]);
    // one undo step each
    assert!(e.undo());
    assert_eq!(on_all(&e, 6, frames), [0, 4, 6, 8]);
}

#[test]
fn every_points_keys_move_ease_copy_loop_and_go_together() {
    let mut e = editor(3);
    e.go_to_frame(5);
    assert!(e.add_keyframe());
    // the key on frame 5 to frame 8
    pick(&mut e, &[4]);
    assert!(e.move_picked_key(8));
    assert_eq!(on_all(&e, 3, frames), [0, 7]);
    let quad = Easing::new(EaseKind::Quadratic);
    pick(&mut e, &[0]);
    assert!(e.set_picked_easing(quad.clone()));
    assert_eq!(on_all(&e, 3, |c| (c.keys[0].easing.clone(), c.keys[1].easing.kind)), (quad, EaseKind::Linear));
    // copied and pasted from frame 3 on
    assert!(e.key_row_action(KeyRowAction::Copy));
    assert!(e.can_paste_keys());
    assert!(e.paste_keys(Some(3)));
    assert_eq!(on_all(&e, 3, frames), [0, 2, 7, 9]);
    let same = on_all(&e, 3, |c| c.keys[0].value == c.keys[1].value && c.keys[2].value == c.keys[3].value);
    assert!(same);
    // looped over frames 1 to 10 by the key menu (a second tap on a selected key)
    pick(&mut e, &[0, 9]);
    assert_eq!(e.tap_key(ROWS[0], 10), Some(ROWS[0]));
    assert!(e.key_menu_action(KeyMenuAction::Loop));
    assert_eq!(on_all(&e, 3, |c| (c.keys[3].easing.kind, c.keys[3].easing.looped)), (EaseKind::Loop, 3));
    // the keys on frame 3 deleted, then all
    pick(&mut e, &[2]);
    assert!(e.delete_keyframe());
    assert_eq!(on_all(&e, 3, frames), [0, 7, 9]);
    assert!(e.key_row_action(KeyRowAction::DeleteKeyframes));
    assert!(layer(&e).keyframes.is_empty());
}

#[test]
fn points_dragged_and_the_radius_slider_key_what_each_point_had() {
    let mut e = editor(2);
    e.go_to_frame(5);
    let own = layer(&e).path.clone().unwrap();
    let keying = e.opacity_keying();
    let all: Vec<(usize, usize, PathPoint)> = own
        .points()
        .into_iter()
        .map(|(s, p)| (s, p, PathPoint::corner(own.shape.subpaths[s].points[p].at.x + 9.0, 50.0)))
        .collect();
    assert!(e.edit_layer(0, |l| set_points(&keying, l, &all)));
    // each point's own place on the first frame, where it was put on this one
    for &(s, p, to) in &all {
        let c = layer(&e).keyframes.channel(&point_channel(s, p)).unwrap();
        assert_eq!(frames(c), [0, 4]);
        assert_eq!(Some(&c.keys[0].value), own.value_at(&Keyframes::default(), &c.id, 0).as_ref());
        assert_eq!(c.point_at(4), Some(to.at));
    }
    assert_eq!(layer(&e).path.as_ref().unwrap().shape, own.shape, "its own points stay");
    // the radius: 0.5 at each shape's second point, 0 at the others, before
    assert!(e.set_effect_number(false, 0, EffectControl::PathCornerRadius, 2.0));
    for (s, p) in own.points() {
        let c = layer(&e).keyframes.channel(&corner_channel(s, p)).unwrap();
        let was = if p == 1 { 0.5 } else { 0.0 };
        assert_eq!((c.float_at(0), c.float_at(4), frames(c)), (Some(was), Some(2.0), vec![0, 4]));
    }
    // out of keyframe mode, without keys: its own points and corners
    let mut e = editor(2);
    e.set_keyframe_mode(false);
    let keying = e.opacity_keying();
    assert!(e.edit_layer(0, |l| set_points(&keying, l, &all)));
    assert!(e.set_effect_number(false, 0, EffectControl::PathCornerRadius, 2.0));
    let art = layer(&e).path.as_ref().unwrap();
    assert!(all.iter().all(|(s, p, to)| art.shape.subpaths[*s].points[*p] == *to && art.corners[&(*s, *p)] == 2.0));
    assert!(layer(&e).keyframes.is_empty());
}

/// How long each thing done with the keys of a path of `shapes` shapes takes, by its name.
fn times(shapes: usize) -> Vec<(&'static str, Duration)> {
    let mut e = editor(shapes);
    let mut out = Vec::new();
    let mut time = |name: &'static str, e: &mut Editor, f: &mut dyn FnMut(&mut Editor) -> bool| {
        let began = Instant::now();
        assert!(f(e), "{name}");
        out.push((name, began.elapsed()));
    };
    time("draw the path", &mut e, &mut |e| {
        e.edit_layer(0, |l| {
            l.redraw();
            true
        })
    });
    e.go_to_frame(5);
    time("add keyframe", &mut e, &mut Editor::add_keyframe);
    e.go_to_frame(9);
    time("add keyframe again", &mut e, &mut Editor::add_keyframe);
    time("list the rows", &mut e, &mut |e| !e.key_rows().is_empty());
    pick(&mut e, &[4]);
    time("move a key", &mut e, &mut |e| e.move_picked_key(7));
    time("ease a key", &mut e, &mut |e| e.set_picked_easing(Easing::new(EaseKind::Sine)));
    time("copy keys", &mut e, &mut |e| e.key_row_action(KeyRowAction::Copy));
    time("paste keys", &mut e, &mut |e| e.paste_keys(Some(2)));
    pick(&mut e, &[0, 8]);
    time("loop keys", &mut e, &mut |e| e.tap_key(ROWS[0], 9).is_some() && e.key_menu_action(KeyMenuAction::Loop));
    pick(&mut e, &[8]);
    time("delete a key", &mut e, &mut Editor::delete_keyframe);
    e.go_to_frame(3);
    let keying = e.opacity_keying();
    let all: Vec<(usize, usize, PathPoint)> = (0..shapes)
        .flat_map(|s| shape(s).points.into_iter().enumerate().map(move |(p, at)| (s, p, at)))
        .map(|(s, p, q)| (s, p, PathPoint::corner(q.at.x + 2.0, q.at.y + 1.0)))
        .collect();
    time("drag every point", &mut e, &mut |e| e.edit_layer(0, |l| set_points(&keying, l, &all)));
    time("the radius slider", &mut e, &mut |e| e.set_effect_number(false, 0, EffectControl::PathCornerRadius, 2.0));
    // a mesh of as many points
    let mut mesh = Effect::new(900_000, effects::MESH);
    if let EffectKind::Mesh(m) = &mut mesh.kind {
        m.points = (0..shapes * POINTS).map(|i| Vec2::new((i % 400) as f32, (i / 400) as f32)).collect();
    }
    e.current_drawing_mut().unwrap().layers[0].effects = vec![mesh];
    let row = e.key_rows().iter().position(|r| r.label == "Control Points");
    e.set_picked_rows(row, row.into_iter().collect());
    time("add keyframe on a mesh", &mut e, &mut Editor::add_keyframe);
    let keyed = &layer(&e).effects[0].keyframes.channels;
    assert!(keyed.len() == 2 * shapes * POINTS && keyed.iter().all(|c| frames(c) == [0, 2]));
    out
}

#[test]
fn keys_on_a_thousand_shapes_never_hold_the_interface() {
    // (in a debug build 1000 shapes, 20 000 points, take 12 to 84 ms each; the most leaves room for
    // a busy machine, and grows with the shapes)
    for shapes in [10, 100, 1000] {
        let times = times(shapes);
        let list: Vec<String> = times.iter().map(|(n, t)| format!("{n} {:.1}", t.as_secs_f64() * 1e3)).collect();
        println!("{shapes} shapes, {} points, ms: {}", shapes * POINTS, list.join(", "));
        let most = Duration::from_millis(100 + shapes as u64);
        for (name, took) in times {
            assert!(took < most, "{name} on {shapes} shapes took {took:?}, over {most:?}");
        }
    }
}
