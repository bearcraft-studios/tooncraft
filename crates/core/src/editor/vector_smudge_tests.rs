use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::groups::Group;
use tooncraft_engine::project::Project;
use tooncraft_engine::vector::path::{PathPoint, Subpath};
use tooncraft_engine::vector::path_layer::PathArt;
use tooncraft_engine::vector::{Paint, VectorArt, VectorShape};

use crate::editor::{Editor, Tool, Viewport};

/// A level line of points every 10 canvas pixels from (20, y) to (180, y), stroked.
fn line(y: f32) -> VectorShape {
    VectorShape {
        subpaths: vec![Subpath {
            points: (0..=16).map(|i| PathPoint::corner(20.0 + i as f32 * 10.0, y)).collect(),
            closed: false,
        }],
        stroke: Paint::Colour(Rgba::new(0.0, 0.0, 0.0, 1.0)),
        stroke_width: 2.0,
        ..VectorShape::default()
    }
}

fn path(y: f32) -> PathArt {
    PathArt { shape: line(y), ..PathArt::default() }
}

/// An editor (the canvas 200 × 100 shown 1:1) holding, from the top, an open vector group of two
/// path layers (lines at y 30 and 70), then a vector layer with a line at y 50; the smudge in hand
/// at 40 pixels and full strength.
fn editor() -> Editor {
    let mut p = Project::new("t", 200, 100, 24);
    let mut group = p.new_layer_group("Group");
    group.group = Some(Group { collapsed: false, ..Group::default() });
    let mut a = p.new_path_layer("Upper", path(30.0));
    let mut b = p.new_path_layer("Lower", path(70.0));
    (a.depth, b.depth) = (1, 1);
    let mut v = p.new_vector_layer("Vector");
    v.vector = Some(VectorArt { shapes: vec![line(50.0)].into() });
    v.redraw();
    let d = &mut p.scenes[0].layers[0].drawings[0];
    d.length = 10;
    d.layers = vec![group, a, b, v];
    d.settle_groups();
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e.view = tooncraft_engine::view::View::from_affine(tooncraft_engine::geom::Affine::IDENTITY);
    e.tap_tool(Tool::Smudge);
    e.set_brush_strength(1.0);
    let size = e.brush().slider_for_px(40.0);
    e.set_brush_size(size);
    assert!((e.brush_size_px() - 40.0).abs() <= 1.0, "{}", e.brush_size_px());
    e
}

/// The ys of layer `name`'s first run's points.
fn ys(e: &Editor, name: &str) -> Vec<f32> {
    let l = e.current_drawing().unwrap().layers.iter().find(|l| l.name == name).unwrap();
    let shape = match (&l.vector, &l.path) {
        (Some(v), _) => v.shapes[0].clone(),
        (_, Some(p)) => p.shape.clone(),
        _ => panic!("no shape"),
    };
    shape.subpaths[0].points.iter().map(|p| p.at.y).collect()
}

fn index(e: &Editor, name: &str) -> usize {
    e.current_drawing().unwrap().layers.iter().position(|l| l.name == name).unwrap()
}

/// A smudge stroke straight down across x = 100 from `y0` to `y1` in steps of 2.
fn stroke(e: &mut Editor, y0: f32, y1: f32) -> bool {
    if !e.stroke_begin(Vec2::new(100.0, y0), 1.0) {
        return false;
    }
    let steps = ((y1 - y0) / 2.0).abs() as usize;
    for i in 1..=steps {
        let y = y0 + (y1 - y0) * i as f32 / steps as f32;
        e.stroke_to(Vec2::new(100.0, y), 1.0);
    }
    e.stroke_end();
    true
}

fn moved(e: &Editor, name: &str, y: f32) -> bool {
    ys(e, name).iter().any(|v| (v - y).abs() > 1e-3)
}

#[test]
fn the_smudge_pushes_a_vector_layers_line_the_way_it_goes_as_one_undo_step() {
    let mut e = editor();
    e.select_drawing_layer(index(&e, "Vector"));
    let steps = e.undo_steps();
    assert!(stroke(&mut e, 40.0, 70.0));
    let after = ys(&e, "Vector");
    // the point under the stroke went down the most, those far along the line not at all
    let middle = after[8];
    assert!(middle > 50.5, "{after:?}");
    assert!(after[7] < middle + 1e-4 && after[9] < middle + 1e-4);
    assert_eq!((after[0], after[16]), (50.0, 50.0));
    // across, nothing moved
    let l = &e.current_drawing().unwrap().layers[index(&e, "Vector")];
    let xs: Vec<f32> = l.vector.as_ref().unwrap().shapes[0].subpaths[0].points.iter().map(|p| p.at.x).collect();
    assert!(xs.iter().enumerate().all(|(i, x)| (x - (20.0 + i as f32 * 10.0)).abs() < 1e-4));
    // the paths in the group were never touched; the picture follows the shape
    assert!(!moved(&e, "Upper", 30.0) && !moved(&e, "Lower", 70.0));
    // one undo step takes it all back
    assert_eq!(e.undo_steps(), steps + 1);
    assert!(e.undo());
    assert!(!moved(&e, "Vector", 50.0));
}

#[test]
fn the_vector_group_or_a_path_layer_in_it_pushes_every_path_in_the_group() {
    for chosen in ["Group", "Upper"] {
        let mut e = editor();
        e.select_drawing_layer(index(&e, chosen));
        assert!(stroke(&mut e, 20.0, 80.0), "{chosen}");
        assert!(moved(&e, "Upper", 30.0) && moved(&e, "Lower", 70.0), "{chosen}");
        // the vector layer below the group isn't the group's
        assert!(!moved(&e, "Vector", 50.0), "{chosen}");
    }
}

#[test]
fn only_smudge_selected_path_layers_pushes_the_selected_ones_unless_the_group_is_chosen() {
    // the upper path selected alone: only it
    let mut e = editor();
    e.set_only_smudge_paths(true);
    e.select_drawing_layer(index(&e, "Upper"));
    assert!(stroke(&mut e, 20.0, 80.0));
    assert!(moved(&e, "Upper", 30.0) && !moved(&e, "Lower", 70.0));
    // the group chosen: all of them as before
    let mut e = editor();
    e.set_only_smudge_paths(true);
    e.select_drawing_layer(index(&e, "Group"));
    assert!(stroke(&mut e, 20.0, 80.0));
    assert!(moved(&e, "Upper", 30.0) && moved(&e, "Lower", 70.0));
    // the setting off: a path layer chosen pushes the whole group
    let mut e = editor();
    e.select_drawing_layer(index(&e, "Upper"));
    assert!(stroke(&mut e, 20.0, 80.0));
    assert!(moved(&e, "Lower", 70.0));
}

#[test]
fn a_locked_path_is_left_a_hidden_one_is_pushed_and_a_called_off_stroke_puts_back() {
    let mut e = editor();
    let (upper, lower) = (index(&e, "Upper"), index(&e, "Lower"));
    if let Some(d) = e.current_drawing_mut() {
        d.layers[upper].locked = true;
        d.layers[lower].visible = false;
    }
    e.select_drawing_layer(index(&e, "Group"));
    assert!(stroke(&mut e, 20.0, 80.0));
    assert!(!moved(&e, "Upper", 30.0) && moved(&e, "Lower", 70.0));
    // called off midway (a second finger): what it pushed goes back, no undo step
    let mut e = editor();
    e.select_drawing_layer(index(&e, "Vector"));
    let steps = e.undo_steps();
    assert!(e.stroke_begin(Vec2::new(100.0, 40.0), 1.0));
    for y in [44.0, 48.0, 52.0, 56.0, 60.0] {
        e.stroke_to(Vec2::new(100.0, y), 1.0);
    }
    assert!(moved(&e, "Vector", 50.0));
    e.cancel_stroke();
    assert!(!moved(&e, "Vector", 50.0));
    assert_eq!(e.undo_steps(), steps);
}

#[test]
fn the_settings_hand_their_switches_to_the_editor() {
    use crate::settings::Pref;
    use crate::settings_api::SettingsControl;
    let s = crate::Session::new();
    let now = |s: &crate::Session| {
        s.edit(|e| (e.only_smudge_paths, e.pixel_edit_switching, e.umbrella_always, e.only_keyed_rows))
    };
    assert_eq!(now(&s), (false, false, false, false));
    for pref in [Pref::OnlySmudgePaths, Pref::PixelEditSwitching, Pref::OnlyKeyframed] {
        s.settings_toggle(SettingsControl::Pref { pref }, true);
    }
    s.with(|st| st.set_pref(Pref::UmbrellaRow, 1.0));
    assert_eq!(now(&s), (true, true, true, true));
    s.settings_toggle(SettingsControl::Pref { pref: Pref::PixelEditSwitching }, false);
    s.with(|st| st.set_pref(Pref::UmbrellaRow, 0.0));
    assert_eq!(now(&s), (true, false, false, true));
}
