use tooncraft_engine::colour::Rgba;
use tooncraft_engine::easing::Easing;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::keyframes::KeyValue;
use tooncraft_engine::project::Project;
use tooncraft_engine::vector::path::{PathPoint, Subpath, signed_area};
use tooncraft_engine::vector::path_layer::{PathArt, point_channel};
use tooncraft_engine::vector::{Paint, VectorShape};

use crate::editor::select_tool::SelectionMode;
use crate::editor::{Editor, ScalingMode, Tool, Viewport};

/// A 200 × 100 canvas shown 1:1, over its pixel layer path layer "Shape" holding `runs` (a stroke
/// of 4, filled blue when `filled`), selected; snapping off.
fn editor(runs: Vec<Subpath>, filled: bool) -> Editor {
    let mut p = Project::new("t", 200, 100, 24);
    let art = PathArt {
        shape: VectorShape {
            subpaths: runs,
            fill: if filled { Paint::Colour(Rgba::new(0.0, 0.0, 1.0, 1.0)) } else { Paint::None },
            stroke: Paint::Colour(Rgba::BLACK),
            stroke_width: 4.0,
            ..VectorShape::default()
        },
        ..PathArt::default()
    };
    let l = p.new_path_layer("Shape", art);
    let d = &mut p.scenes[0].layers[0].drawings[0];
    d.length = 10;
    d.layers.insert(0, l);
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e.view = tooncraft_engine::view::View::from_affine(tooncraft_engine::geom::Affine::IDENTITY);
    e.select_drawing_layer(0);
    e.set_transform_snapping(false);
    e
}

/// A line through (20, 40), (100, 60) and (180, 40).
fn vee() -> Subpath {
    Subpath {
        points: [(20.0, 40.0), (100.0, 60.0), (180.0, 40.0)].iter().map(|&(x, y)| PathPoint::corner(x, y)).collect(),
        closed: false,
    }
}

fn square(x0: f32, y0: f32, x1: f32, y1: f32) -> Subpath {
    Subpath::polygon(&[Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)])
}

/// The selection tool's rectangle from `a` to `b` (canvas = screen here).
fn select(e: &mut Editor, a: (f32, f32), b: (f32, f32)) {
    e.tap_tool(Tool::Selection);
    e.set_selection_mode(SelectionMode::Rectangle);
    assert!(e.selection_begin(Vec2::new(a.0, a.1)));
    e.selection_to(Vec2::new(b.0, b.1));
    e.selection_end();
}

/// A press of the transform tool from `a` to `b`, let go.
fn drag(e: &mut Editor, a: (f32, f32), b: (f32, f32)) {
    let (from, to) = (Vec2::new(a.0, a.1), Vec2::new(b.0, b.1));
    assert!(e.transform_begin(from));
    e.transform_to(from + (to - from) * 0.5);
    e.transform_to(to);
    e.transform_end();
}

fn runs(e: &Editor, i: usize) -> Vec<Subpath> {
    e.current_drawing().unwrap().layers[i].path.as_ref().unwrap().shape.subpaths.clone()
}

fn near(a: Vec2, x: f32, y: f32) -> bool {
    (a.x - x).abs() < 1e-2 && (a.y - y).abs() < 1e-2
}

fn ends(s: &Subpath) -> (Vec2, Vec2) {
    (s.points.first().unwrap().at, s.points.last().unwrap().at)
}

fn layer_count(e: &Editor) -> usize {
    e.current_drawing().unwrap().layers.len()
}

#[test]
fn a_line_is_cut_at_the_selection_and_its_middle_moves_in_its_own_layer_in_one_step() {
    let mut e = editor(vec![vee()], false);
    // a key on the middle point at the first frame (keys of points go once the path is cut)
    let l = &mut e.current_drawing_mut().unwrap().layers[0];
    let middle = KeyValue::Point { at: Vec2::new(100.0, 60.0), inward: Vec2::ZERO, outward: Vec2::ZERO };
    l.keyframes.channel_mut(&point_channel(0, 1), tooncraft_engine::keyframes::POINT).unwrap().set(
        0,
        middle,
        &Easing::default(),
    );
    select(&mut e, (60.0, 0.0), (140.0, 100.0));
    e.tap_tool(Tool::Pointer);
    assert!(e.transforms_cut() && !e.transforms_points());
    // the box round the part inside, the line's (60, 50) to (140, 50) through (100, 60)
    let g = e.transform_gizmo().unwrap();
    let (c0, c2) = (g.corners[0], g.corners[2]);
    assert!((c0.x - 60.0).abs() < 1e-2 && (c0.y - 50.0).abs() < 1e-2, "{c0:?}");
    assert!((c2.x - 140.0).abs() < 1e-2 && (c2.y - 60.0).abs() < 1e-2, "{c2:?}");
    // nothing written yet
    assert_eq!(runs(&e, 0), vec![vee()]);
    // dragged 20 down: the two ends stay, the middle comes down beside them, same layer
    drag(&mut e, (100.0, 55.0), (100.0, 75.0));
    assert_eq!(layer_count(&e), 2);
    let r = runs(&e, 0);
    assert_eq!(r.len(), 3);
    assert!(near(ends(&r[0]).0, 20.0, 40.0) && near(ends(&r[0]).1, 60.0, 50.0));
    assert!(near(ends(&r[1]).0, 140.0, 50.0) && near(ends(&r[1]).1, 180.0, 40.0));
    assert_eq!(r[2].points.len(), 3);
    assert!(near(r[2].points[0].at, 60.0, 70.0) && near(r[2].points[1].at, 100.0, 80.0), "{:?}", r[2]);
    assert!(e.current_drawing().unwrap().layers[0].keyframes.channels.iter().all(|c| !c.id.starts_with("cp,")));
    // the selection went along
    let sel = e.selection().unwrap();
    assert!(sel.contains(Vec2::new(100.0, 110.0)) && !sel.contains(Vec2::new(100.0, 10.0)));
    // dragged again: written again from the parts the cut kept (nothing cut twice)
    drag(&mut e, (100.0, 75.0), (100.0, 85.0));
    let r = runs(&e, 0);
    assert_eq!(r.len(), 3);
    assert!(near(r[2].points[1].at, 100.0, 90.0));
    // one undo a drag; the box back where it was each time
    assert!(e.undo());
    assert!(near(runs(&e, 0)[2].points[1].at, 100.0, 80.0));
    assert!(e.undo());
    assert_eq!(runs(&e, 0), vec![vee()]);
    let g = e.transform_gizmo().unwrap();
    assert!((g.corners[2].y - 60.0).abs() < 1e-2);
    assert!(e.current_drawing().unwrap().layers[0].keyframes.channels.iter().any(|c| c.id == "cp,0,1"));
}

#[test]
fn a_filled_shape_s_moved_part_goes_into_a_copy_right_above_and_the_rest_stays() {
    let mut e = editor(vec![square(40.0, 20.0, 80.0, 60.0)], true);
    select(&mut e, (60.0, 0.0), (100.0, 100.0));
    // two points marked: their box; none: the cut
    e.tap_tool(Tool::Pointer);
    assert!(e.transforms_points() && !e.transforms_cut());
    e.take_kept_points(&[]);
    assert!(e.transforms_cut());
    drag(&mut e, (70.0, 40.0), (100.0, 40.0));
    // the copy above (first in the list), the original under it, still chosen
    assert_eq!(layer_count(&e), 3);
    let d = e.current_drawing().unwrap();
    assert_eq!((d.layers[0].name.as_str(), d.layers[1].name.as_str()), ("Shape", "Shape"));
    assert_ne!(d.layers[0].id, d.layers[1].id);
    assert_eq!(e.selected_drawing_layer(), 1);
    let area = |r: &[Subpath]| r.iter().map(|s| signed_area(&s.flatten(0.1)).abs()).sum::<f32>();
    let (moved, kept) = (runs(&e, 0), runs(&e, 1));
    assert!((area(&moved) - 800.0).abs() < 0.5 && (area(&kept) - 800.0).abs() < 0.5);
    assert!(moved[0].closed && kept[0].closed);
    assert!(moved[0].points.iter().all(|p| p.at.x >= 90.0 - 1e-2 && p.at.x <= 110.0 + 1e-2));
    assert!(kept[0].points.iter().all(|p| p.at.x <= 60.0 + 1e-2));
    // a second drag reuses the copy
    drag(&mut e, (100.0, 40.0), (110.0, 40.0));
    assert_eq!(layer_count(&e), 3);
    assert!(runs(&e, 0)[0].points.iter().all(|p| p.at.x >= 100.0 - 1e-2));
    // undone twice: one layer again, whole
    assert!(e.undo() && e.undo());
    assert_eq!(layer_count(&e), 2);
    assert_eq!(runs(&e, 0), vec![square(40.0, 20.0, 80.0, 60.0)]);
}

#[test]
fn a_path_wholly_inside_moves_in_its_own_layer_keeping_its_corners() {
    let mut e = editor(vec![square(40.0, 20.0, 80.0, 60.0)], true);
    e.current_drawing_mut().unwrap().layers[0].path.as_mut().unwrap().corners.insert((0, 0), 5.0);
    // with one point marked (the top left) it is still cut, not framed by its points
    select(&mut e, (30.0, 10.0), (90.0, 70.0));
    e.take_kept_points(&[(0, 0)]);
    e.tap_tool(Tool::Pointer);
    assert!(e.transforms_cut());
    drag(&mut e, (60.0, 40.0), (70.0, 40.0));
    assert_eq!(layer_count(&e), 2);
    let art = e.current_drawing().unwrap().layers[0].path.clone().unwrap();
    assert!(near(art.shape.subpaths[0].points[0].at, 50.0, 20.0));
    assert_eq!(art.corners.get(&(0, 0)).copied(), Some(5.0));
}

#[test]
fn leaving_after_a_move_lets_the_selection_go_and_leaving_unmoved_changes_nothing() {
    let mut e = editor(vec![vee()], false);
    select(&mut e, (60.0, 0.0), (140.0, 100.0));
    e.tap_tool(Tool::Pointer);
    assert!(e.transform_gizmo().is_some());
    e.tap_tool(Tool::Brush);
    assert!(e.has_selection());
    assert_eq!(runs(&e, 0), vec![vee()]);
    e.tap_tool(Tool::Pointer);
    drag(&mut e, (100.0, 55.0), (100.0, 65.0));
    e.tap_tool(Tool::Brush);
    assert!(!e.has_selection());
    // the split stays
    assert_eq!(runs(&e, 0).len(), 3);
}

#[test]
fn an_inverted_selection_moves_what_lies_outside_and_a_soft_one_cuts_nothing() {
    let level = Subpath { points: vec![PathPoint::corner(20.0, 50.0), PathPoint::corner(180.0, 50.0)], closed: false };
    let mut e = editor(vec![level.clone()], false);
    select(&mut e, (10.0, 0.0), (100.0, 100.0));
    // inverted: the points marked again (the right end alone)
    assert!(e.invert_selection());
    assert_eq!(e.selected_on(0), [(0, 1)]);
    e.tap_tool(Tool::Pointer);
    assert!(e.transforms_cut());
    let g = e.transform_gizmo().unwrap();
    // the right half's box: (100, 50) to (180, 50)
    assert!((g.corners[0].x - 100.0).abs() < 1e-2 && (g.corners[2].x - 180.0).abs() < 1e-2);
    drag(&mut e, (140.0, 50.0), (140.0, 60.0));
    let r = runs(&e, 0);
    assert_eq!(r.len(), 2);
    assert!(near(ends(&r[0]).0, 20.0, 50.0) && near(ends(&r[0]).1, 100.0, 50.0), "the left stays: {:?}", r[0]);
    assert!(near(ends(&r[1]).0, 100.0, 60.0) && near(ends(&r[1]).1, 180.0, 60.0));
    // a soft edge: no box, nothing moves
    let mut e = editor(vec![vee()], false);
    select(&mut e, (60.0, 0.0), (140.0, 100.0));
    assert!(e.set_soft_edge(10.0));
    e.tap_tool(Tool::Pointer);
    assert!(e.transform_gizmo().is_none());
    assert_eq!(runs(&e, 0), vec![vee()]);
}

#[test]
fn a_vector_group_cuts_each_path_and_its_box_takes_them_all() {
    let mut p = Project::new("t", 200, 100, 24);
    let filled = |x0: f32, x1: f32| PathArt {
        shape: VectorShape {
            subpaths: vec![square(x0, 20.0, x1, 60.0)],
            fill: Paint::Colour(Rgba::BLACK),
            ..VectorShape::default()
        },
        ..PathArt::default()
    };
    let mut group = p.new_layer_group("Group");
    group.depth = 0;
    let mut a = p.new_path_layer("A", filled(20.0, 60.0));
    let mut b = p.new_path_layer("B", filled(100.0, 140.0));
    a.depth = 1;
    b.depth = 1;
    let d = &mut p.scenes[0].layers[0].drawings[0];
    d.layers.splice(0..0, [group, a, b]);
    d.settle_groups();
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e.view = tooncraft_engine::view::View::from_affine(tooncraft_engine::geom::Affine::IDENTITY);
    e.select_drawing_layer(0);
    e.set_transform_snapping(false);
    // the right half of A and the left half of B
    select(&mut e, (40.0, 0.0), (120.0, 100.0));
    e.tap_tool(Tool::Pointer);
    assert!(e.transforms_cut());
    let g = e.transform_gizmo().unwrap();
    assert!((g.corners[0].x - 40.0).abs() < 1e-2 && (g.corners[2].x - 120.0).abs() < 1e-2);
    drag(&mut e, (80.0, 40.0), (80.0, 70.0));
    // each child a copy right above it, inside the group
    let d = e.current_drawing().unwrap();
    let names: Vec<(&str, usize)> = d.layers.iter().map(|l| (l.name.as_str(), l.depth)).collect();
    assert_eq!(names, [("Group", 0), ("A", 1), ("A", 1), ("B", 1), ("B", 1), ("Layer 1", 0)]);
    assert!(runs(&e, 1)[0].points.iter().all(|q| q.at.y >= 50.0 - 1e-2));
    assert!(runs(&e, 2)[0].points.iter().all(|q| q.at.y <= 60.0 + 1e-2 && q.at.x <= 40.0 + 1e-2));
}

#[test]
fn a_vector_layer_s_shapes_are_cut_and_stay_in_it() {
    let mut p = Project::new("t", 200, 100, 24);
    let mut v = p.new_vector_layer("Ink");
    v.vector.as_mut().unwrap().shapes.push(VectorShape {
        subpaths: vec![square(40.0, 20.0, 80.0, 60.0)],
        fill: Paint::Colour(Rgba::BLACK),
        ..VectorShape::default()
    });
    v.redraw();
    let d = &mut p.scenes[0].layers[0].drawings[0];
    d.layers.insert(0, v);
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e.view = tooncraft_engine::view::View::from_affine(tooncraft_engine::geom::Affine::IDENTITY);
    e.select_drawing_layer(0);
    e.set_transform_snapping(false);
    select(&mut e, (60.0, 0.0), (100.0, 100.0));
    e.tap_tool(Tool::Pointer);
    assert!(e.transforms_cut());
    drag(&mut e, (70.0, 40.0), (70.0, 60.0));
    assert_eq!(layer_count(&e), 2);
    let shapes = &e.current_drawing().unwrap().layers[0].vector.as_ref().unwrap().shapes;
    assert_eq!(shapes.len(), 2);
    // the part left first, the moved part laid over it
    assert!(shapes[0].subpaths[0].points.iter().all(|q| q.at.x <= 60.0 + 1e-2));
    assert!(shapes[1].subpaths[0].points.iter().all(|q| q.at.x >= 60.0 - 1e-2 && q.at.y >= 40.0 - 1e-2));
}

#[test]
fn perspective_and_warp_bend_a_cut_with_no_question_and_a_warp_bends_its_lines() {
    let mut e = editor(vec![square(40.0, 20.0, 80.0, 60.0)], false);
    select(&mut e, (30.0, 10.0), (90.0, 70.0));
    e.take_kept_points(&[]);
    e.tap_tool(Tool::Pointer);
    assert!(e.transforms_cut());
    assert!(e.set_scaling_mode(ScalingMode::Perspective));
    assert!(e.scaling_prompt().is_none() && e.warp_prompt().is_none());
    let g = e.transform_gizmo().unwrap();
    assert_eq!(g.handles.len(), 8);
    // the bottom right corner (80, 60) pulled to (90, 70): straight sides stay straight
    drag(&mut e, (80.0, 60.0), (90.0, 70.0));
    let r = runs(&e, 0);
    assert!(near(r[0].points[2].at, 90.0, 70.0) && near(r[0].points[0].at, 40.0, 20.0), "{r:?}");
    assert!(r[0].points.iter().all(|p| p.inward.is_none() && p.outward.is_none()));
    assert!(e.undo());
    // Warp: the top left point pulled out; the sides get handles and bend
    assert!(e.set_scaling_mode(ScalingMode::Warp));
    let g = e.transform_gizmo().unwrap();
    assert_eq!(g.warp_points.len(), 16);
    drag(&mut e, (40.0, 20.0), (30.0, 10.0));
    let r = runs(&e, 0);
    assert!(near(r[0].points[0].at, 30.0, 10.0), "{r:?}");
    assert!(r[0].points.iter().all(|p| p.inward.is_some() && p.outward.is_some()));
    assert_eq!(r[0].points.len(), 4);
}

#[test]
fn warp_bends_two_or_more_selected_points_keyed_as_the_path_tool_keys() {
    let mut e = editor(vec![square(40.0, 20.0, 80.0, 60.0)], true);
    // the top two corners
    select(&mut e, (30.0, 10.0), (90.0, 30.0));
    e.tap_tool(Tool::Pointer);
    assert!(e.transforms_points());
    assert!(e.set_scaling_mode(ScalingMode::Warp));
    assert!(e.scaling_prompt().is_none() && e.warp_prompt().is_none());
    // the box is the two points' (a line): the warp's top left point pulled up
    let g = e.transform_gizmo().unwrap();
    assert_eq!(g.warp_points.len(), 16);
    let (x, y) = (g.warp_points[0].x, g.warp_points[0].y);
    assert!((x - 40.0).abs() < 1e-2 && (y - 20.0).abs() < 1e-2);
    drag(&mut e, (40.0, 20.0), (40.0, 10.0));
    let r = runs(&e, 0);
    // a box without height isn't bent: nothing moves (as the reference's)
    assert!(near(r[0].points[0].at, 40.0, 20.0));
    // three points: the box has height; the top left one moves up with the grid's corner
    let mut e = editor(vec![square(40.0, 20.0, 80.0, 60.0)], true);
    select(&mut e, (30.0, 10.0), (90.0, 65.0));
    e.take_kept_points(&[(0, 0), (0, 1), (0, 2)]);
    e.tap_tool(Tool::Pointer);
    assert!(e.set_scaling_mode(ScalingMode::Warp));
    drag(&mut e, (40.0, 20.0), (40.0, 10.0));
    let r = runs(&e, 0);
    assert!(near(r[0].points[0].at, 40.0, 10.0), "{r:?}");
    // the unselected point stays, and the selected ones' straight pieces now bend
    assert!(near(r[0].points[3].at, 40.0, 60.0));
    assert!(r[0].points[0].outward.is_some());
}

#[test]
fn the_arrow_keys_move_what_a_selection_cuts_as_a_drag_does() {
    let made = |keys: bool| {
        let mut e = editor(vec![square(20.0, 20.0, 80.0, 80.0)], true);
        select(&mut e, (40.0, 10.0), (60.0, 90.0));
        e.tap_tool(Tool::Pointer);
        assert!(e.transforms_cut());
        let steps = e.undo_steps();
        if keys {
            assert!(e.nudge(10.0, 0.0));
        } else {
            drag(&mut e, (50.0, 50.0), (60.0, 50.0));
        }
        assert_eq!(e.undo_steps(), steps + 1);
        (0..layer_count(&e)).filter(|i| *i + 1 < layer_count(&e)).map(|i| runs(&e, i)).collect::<Vec<_>>()
    };
    let (keys, dragged) = (made(true), made(false));
    assert!(!keys.is_empty());
    assert_eq!(keys, dragged);
}
