use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::project::Project;
use tooncraft_engine::vector::path::Subpath;
use tooncraft_engine::vector::path_layer::PathArt;
use tooncraft_engine::vector::{Paint, VectorShape};

use super::*;
use crate::editor::path_tool::{SELECTION_POINT, TRANSFORM_POINT};
use crate::editor::select_tool::SelectionMode;
use crate::editor::{Tool, TransformAction, Viewport};

/// A 200 × 100 canvas: over its pixel layer a path layer whose one run goes round the square
/// 20 … 60 and down to a fifth point at (40, 80), the first point's outward handle at (30, 20);
/// the path layer selected, snapping off.
fn editor() -> Editor {
    let mut p = Project::new("t", 200, 100, 24);
    let corners = [
        Vec2::new(20.0, 20.0),
        Vec2::new(60.0, 20.0),
        Vec2::new(60.0, 60.0),
        Vec2::new(20.0, 60.0),
        Vec2::new(40.0, 80.0),
    ];
    let mut run = Subpath::polygon(&corners);
    if let Some(first) = run.points.first_mut() {
        first.outward = Some(Vec2::new(30.0, 20.0));
    }
    let art = PathArt {
        shape: VectorShape {
            subpaths: vec![run],
            fill: Paint::Colour(Rgba::new(0.0, 0.0, 1.0, 1.0)),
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
    e.select_drawing_layer(0);
    e.set_transform_snapping(false);
    e
}

/// Canvas point (`x`, `y`) on the screen.
fn screen(e: &Editor, x: f32, y: f32) -> Vec2 {
    e.view().to_screen().apply(Vec2::new(x, y))
}

/// The path's points (their places).
fn points(e: &Editor) -> Vec<Vec2> {
    e.current_drawing().unwrap().layers[0].path.as_ref().unwrap().shape.subpaths[0]
        .points
        .iter()
        .map(|q| q.at)
        .collect()
}

fn near(a: Vec2, x: f32, y: f32) -> bool {
    (a.x - x).abs() < 1e-3 && (a.y - y).abs() < 1e-3
}

/// The selection tool's rectangle from canvas point `a` to `b`.
fn select(e: &mut Editor, a: (f32, f32), b: (f32, f32)) {
    e.tap_tool(Tool::Selection);
    e.set_selection_mode(SelectionMode::Rectangle);
    let (from, to) = (screen(e, a.0, a.1), screen(e, b.0, b.1));
    assert!(e.selection_begin(from));
    e.selection_to(to);
    e.selection_end();
}

/// A press of the transform tool from canvas point `a` to `b`, let go.
fn drag(e: &mut Editor, a: (f32, f32), b: (f32, f32)) {
    let (from, to) = (screen(e, a.0, a.1), screen(e, b.0, b.1));
    assert!(e.transform_begin(from));
    e.transform_to(from + (to - from) * 0.5);
    e.transform_to(to);
    e.transform_end();
}

#[test]
fn the_selection_tool_marks_the_points_inside_it_and_shows_them() {
    let mut e = editor();
    // with no selection the selection tool shows every point small and dimmed
    e.tap_tool(Tool::Selection);
    let g = e.path_gizmo().unwrap();
    assert_eq!((g.points.len(), g.sizes.clone(), g.full.clone()), (5, vec![SELECTION_POINT; 5], vec![false; 5]));
    assert!(g.knobs.is_empty() && g.selected.is_none());
    // a rectangle round the square's right side: its two points
    select(&mut e, (50.0, 10.0), (70.0, 70.0));
    assert_eq!(e.selected_on(0), [(0, 1), (0, 2)]);
    let g = e.path_gizmo().unwrap();
    assert_eq!(g.sizes, [SELECTION_POINT, 1.0, 1.0, SELECTION_POINT, SELECTION_POINT]);
    assert_eq!(g.full, [false, true, true, false, false]);
    // another area taking away the top one: marked again, in place of those before
    e.set_selection_subtracts(true);
    select(&mut e, (55.0, 15.0), (65.0, 25.0));
    assert_eq!(e.selected_on(0), [(0, 2)]);
    // Deselect lets them go
    assert!(e.clear_selection());
    assert!(e.selected_on(0).is_empty());
    // the transform tool's second tap round the layer's content marks every point
    e.set_selection_subtracts(false);
    e.tap_tool(Tool::Pointer);
    assert!(e.select_layer_contents());
    assert_eq!(e.selected_on(0).len(), 5);
    // another layer selected lets them go
    e.select_drawing_layer(1);
    e.select_drawing_layer(0);
    assert!(e.selected_on(0).is_empty());
}

#[test]
fn the_transform_tool_frames_two_or_more_selected_points_and_moves_them_alone() {
    let mut e = editor();
    // one point selected: the layer as a whole
    select(&mut e, (55.0, 55.0), (65.0, 65.0));
    e.tap_tool(Tool::Pointer);
    assert!(!e.transforms_points());
    // the square's four points: their box (not the fifth point's), only they shown, smaller
    select(&mut e, (10.0, 10.0), (70.0, 70.0));
    e.tap_tool(Tool::Pointer);
    assert!(e.transforms_points());
    let g = e.transform_gizmo().unwrap();
    let (c0, c2) = (g.corners[0], g.corners[2]);
    let (s0, s2) = (screen(&e, 20.0, 20.0), screen(&e, 60.0, 60.0));
    assert!((c0.x - s0.x).abs() < 1e-3 && (c0.y - s0.y).abs() < 1e-3 && (c2.x - s2.x).abs() < 1e-3);
    assert!(g.pivot.is_none());
    let pg = e.path_gizmo().unwrap();
    assert_eq!((pg.points.len(), pg.sizes.clone(), pg.full.clone()), (4, vec![TRANSFORM_POINT; 4], vec![true; 4]));
    // dragged 10 right: the four points (and the first one's handle) with it, the fifth stays,
    // one undo step
    drag(&mut e, (40.0, 40.0), (50.0, 40.0));
    let p = points(&e);
    assert!(near(p[0], 30.0, 20.0) && near(p[2], 70.0, 60.0) && near(p[4], 40.0, 80.0), "{p:?}");
    let handle = e.current_drawing().unwrap().layers[0].path.as_ref().unwrap().shape.subpaths[0].points[0].outward;
    assert!(handle.is_some_and(|h| near(h, 40.0, 20.0)));
    assert!(e.undo());
    assert!(near(points(&e)[0], 20.0, 20.0));
    // the bottom right handle dragged out to (80, 80): scaled about the opposite corner, 1.5 times
    drag(&mut e, (60.0, 60.0), (80.0, 80.0));
    let p = points(&e);
    assert!(near(p[0], 20.0, 20.0) && near(p[1], 80.0, 20.0) && near(p[2], 80.0, 80.0), "{p:?}");
    assert!(near(p[4], 40.0, 80.0));
    assert!(e.undo());
    // the layer itself stays put
    assert_eq!(e.current_drawing().unwrap().layers[0].transform.rotation, 0.0);
}

#[test]
fn a_flip_mirrors_the_selected_points_and_their_handles_about_the_boxs_middle() {
    let mut e = editor();
    select(&mut e, (10.0, 10.0), (70.0, 70.0));
    e.tap_tool(Tool::Pointer);
    assert!(e.flip_layer(true));
    let p = points(&e);
    assert!(near(p[0], 60.0, 20.0) && near(p[1], 20.0, 20.0) && near(p[4], 40.0, 80.0), "{p:?}");
    let handle = e.current_drawing().unwrap().layers[0].path.as_ref().unwrap().shape.subpaths[0].points[0].outward;
    assert!(handle.is_some_and(|h| near(h, 50.0, 20.0)));
    // one undo step
    assert!(e.undo());
    assert!(near(points(&e)[0], 20.0, 20.0));
}

#[test]
fn the_boxs_menu_offers_the_pivot_and_a_double_tap_takes_up_the_path_tool() {
    let mut e = editor();
    select(&mut e, (10.0, 10.0), (70.0, 70.0));
    e.tap_tool(Tool::Pointer);
    let at = screen(&e, 40.0, 40.0);
    e.pen_time = Some(1.0);
    assert!(e.transform_begin(at));
    e.pen_time = Some(1.05);
    e.transform_end();
    let menu = e.transform_menu().unwrap();
    let actions: Vec<Vec<TransformAction>> = menu.groups.iter().map(|g| g.iter().map(|i| i.action).collect()).collect();
    assert_eq!(actions, [vec![TransformAction::ToggleTemporaryPivot]]);
    // a second tap soon after: the path tool, the points still selected
    e.pen_time = Some(1.2);
    assert!(e.transform_begin(at));
    e.pen_time = Some(1.25);
    e.transform_end();
    assert_eq!(e.tool(), Tool::Path);
    assert_eq!(e.selected_on(0).len(), 4);
}

#[test]
fn moved_points_let_the_selection_go_when_the_tool_changes_and_the_file_keeps_selected_points() {
    let mut e = editor();
    select(&mut e, (10.0, 10.0), (70.0, 70.0));
    // kept in the project file's edit state, and taken back from it
    assert_eq!(e.edit_state().selected_points, [(0, 0), (0, 1), (0, 2), (0, 3)]);
    e.take_kept_points(&[(0, 4), (0, 1), (3, 0), (0, 9)]);
    assert_eq!(e.selected_on(0), [(0, 4), (0, 1)]);
    e.take_kept_points(&[(0, 0), (0, 1), (0, 2), (0, 3)]);
    e.tap_tool(Tool::Pointer);
    drag(&mut e, (40.0, 40.0), (55.0, 40.0));
    assert!(near(points(&e)[0], 35.0, 20.0));
    // the brush taken up: the selection goes, the points with it
    e.tap_tool(Tool::Brush);
    assert!(!e.has_selection());
    assert!(e.selected_on(0).is_empty());
}

#[test]
fn the_arrow_keys_move_the_selected_points_alone_in_one_step() {
    let mut e = editor();
    select(&mut e, (50.0, 10.0), (70.0, 70.0));
    e.tap_tool(Tool::Pointer);
    assert!(e.transforms_points());
    let (layer, steps) = (e.current_drawing().unwrap().layers[0].transform.position, e.undo_steps());
    assert!(e.nudge(10.0, 0.0) && e.nudge(0.0, 1.0));
    let now = points(&e);
    assert!(near(now[0], 20.0, 20.0) && near(now[1], 70.0, 21.0) && near(now[2], 70.0, 61.0), "{now:?}");
    assert_eq!(e.undo_steps(), steps + 2);
    assert!(e.undo());
    assert!(near(points(&e)[1], 70.0, 20.0));
    assert!(e.undo());
    assert!(near(points(&e)[1], 60.0, 20.0));
    assert_eq!(e.current_drawing().unwrap().layers[0].transform.position, layer);
}
