//! Work that got lost, or came back, on a way out of where it was made: by the calls the apps make,
//! on a project file saved and opened again.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tooncraft_engine::geom::Affine;
use tooncraft_engine::project::{DrawingLayer, Project};
use tooncraft_engine::raster::Raster;
use tooncraft_engine::text::TextArt;
use tooncraft_engine::vector::path::{PathPoint, Subpath};
use tooncraft_engine::vector::path_layer::PathArt;
use tooncraft_engine::vector::{Paint, VectorArt, VectorShape};

use crate::chrome;
use crate::editor::grid::GridWindow;
use crate::editor::{Editor, Tool};
use crate::library::ProjectConfig;
use crate::{DrawingAction, Phase, PointerEvent, PointerKind, Session};

const BLACK: [u8; 4] = [0, 0, 0, 255];

/// A session on a project file of its own, 200 × 100 pixels shown 1:1, its first layer holding a
/// black square at (40..60, 40..60); the file and its folder gone with it.
struct Work {
    s: Arc<Session>,
    dir: PathBuf,
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn open(path: &Path) -> Arc<Session> {
    let s = Session::new();
    s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.open_project(path.to_string_lossy().into_owned()).unwrap();
    s.set_transform_snapping(false);
    one_to_one(&s);
    s
}

fn one_to_one(s: &Session) {
    s.with(|st| st.editor.view = tooncraft_engine::view::View::from_affine(Affine::IDENTITY));
}

impl Work {
    fn new(name: &str) -> Work {
        Work::of(name, |p| square(&mut p.scenes[0].layers[0].drawings[0].layers[0]))
    }

    /// As [`Work::new`], the project as `make` leaves an empty one.
    fn of(name: &str, make: impl FnOnce(&mut Project)) -> Work {
        let dir = std::env::temp_dir().join(format!("tooncraft-in-hand-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Work.tsproj");
        let first = Session::with_canvas(200, 100, 12);
        first.with(|st| make(&mut st.editor.project));
        first.save_project(path.to_string_lossy().into_owned()).unwrap();
        Work { s: open(&path), dir }
    }

    /// The file opened afresh, as after the app was ended.
    fn again(&self) -> Arc<Session> {
        open(&self.dir.join("Work.tsproj"))
    }
}

fn square(l: &mut DrawingLayer) {
    l.pixels.paste(40, 40, 20, 20, &BLACK.repeat(20 * 20));
    l.settle_pivot();
}

fn point(s: &Session, id: u64, kind: PointerKind, phase: Phase, (x, y): (f32, f32), time: f64) {
    s.pointer(PointerEvent { id, phase, kind, x, y, pressure: 0.8, radius: 0.0, tilt: 0.0, orientation: 0.0, time });
}

fn pen(s: &Session, phase: Phase, x: f32, y: f32) {
    point(s, 1, PointerKind::Pen, phase, (x, y), 0.0);
}

fn drag(s: &Session, from: (f32, f32), to: (f32, f32)) {
    pen(s, Phase::Down, from.0, from.1);
    pen(s, Phase::Move, (from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
    pen(s, Phase::Move, to.0, to.1);
    pen(s, Phase::Up, to.0, to.1);
}

/// The square of the open drawing selected (the transform tool's second tap) and moved 30 right,
/// not dropped yet.
fn move_the_square(s: &Session) {
    s.tap_tool(Tool::Pointer);
    if !s.has_selection() {
        s.tap_tool(Tool::Pointer);
    }
    assert!(s.has_selection());
    drag(s, (50.0, 50.0), (80.0, 50.0));
    assert!(s.with(|st| st.editor.lift_pending()), "the moved pixels wait to be dropped");
}

/// Where the square is: its left and right edge.
fn at(l: &Raster) -> (i32, i32) {
    let b = l.content_bounds();
    (b.x0, b.x1)
}

const WAS: (i32, i32) = (40, 60);
const MOVED: (i32, i32) = (70, 90);

/// The square in scene `scene`'s drawing `drawing` of its first row, as the project has it.
fn kept(s: &Session, scene: usize, drawing: usize) -> (i32, i32) {
    s.with(|st| at(&st.editor.project.scenes[scene].layers[0].drawings[drawing].layers[0].pixels))
}

fn line(y: f32) -> VectorShape {
    VectorShape {
        subpaths: vec![Subpath {
            points: (0..=16).map(|i| PathPoint::corner(20.0 + i as f32 * 10.0, y)).collect(),
            closed: false,
        }],
        stroke: Paint::Colour(tooncraft_engine::colour::Rgba::BLACK),
        stroke_width: 4.0,
        ..VectorShape::default()
    }
}

/// A vector layer with a line at y 50.
fn vector_layer(p: &mut Project) -> DrawingLayer {
    let mut v = p.new_vector_layer("Vector");
    v.vector = Some(VectorArt { shapes: vec![line(50.0)].into() });
    v.redraw();
    v
}

#[test]
fn a_drawing_cleared_from_its_menu_stays_clear_when_it_is_drawn_again() {
    let w = Work::of("clear", |p| {
        let v = vector_layer(p);
        let path = p.new_path_layer("Path", PathArt { shape: line(30.0), ..PathArt::default() });
        let text = p.new_text_layer("Text", TextArt { text: "Hi".into(), size: 40.0, ..TextArt::default() });
        p.scenes[0].layers[0].drawings[0].layers = vec![v, path, text];
    });
    assert!(w.s.drawing_action(DrawingAction::Clear));
    // each layer drawn from what it holds, as the next stroke on it and an open of the file do
    let left = |s: &Session| {
        s.with(|st| {
            let mut layers = st.editor.project.scenes[0].layers[0].drawings[0].layers.clone();
            layers
                .iter_mut()
                .map(|l| {
                    l.redraw();
                    l.pixels.is_clear()
                })
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(left(&w.s), vec![true; 3]);
    assert!(w.s.save().unwrap());
    assert_eq!(left(&w.again()), vec![true; 3]);
    // one undo step brings all three back
    assert!(w.s.undo());
    assert_eq!(left(&w.s), vec![false; 3]);
}

#[test]
fn a_project_undone_to_its_start_saves_and_is_left() {
    let w = Work::of("undone", |_| {});
    drag(&w.s, (60.0, 50.0), (120.0, 50.0));
    // the clock's save writes the drawing, then it is undone
    assert!(w.s.save().unwrap());
    let clear = |s: &Session| s.with(|st| st.editor.current_drawing().is_none_or(|d| d.layers[0].pixels.is_clear()));
    assert!(!clear(&w.again()));
    while w.s.undo() {}
    assert!(clear(&w.s));
    w.s.close_project().unwrap();
    assert!(clear(&w.again()), "what was undone stays undone");
}

#[test]
fn moved_pixels_land_in_their_clip_when_it_is_left_by_the_breadcrumb() {
    let w = Work::new("clip");
    let s = &w.s;
    let clip = ProjectConfig { name: "Clip".into(), width: 200, height: 100, fps: 12, keyframing: false };
    assert!(s.create_animation_clip(clip));
    one_to_one(s);
    s.add_drawing();
    s.with(|st| st.editor.current_drawing_mut().map(|d| square(&mut d.layers[0]))).unwrap();
    move_the_square(s);
    let in_clip = |s: &Session| {
        s.with(|st| {
            let rows = &st.editor.project.symbols[0].clip.layers;
            rows.iter().flat_map(|r| &r.drawings).map(|d| at(&d.layers[0].pixels)).collect::<Vec<_>>()
        })
    };
    assert_eq!(in_clip(s), [WAS]);
    assert!(s.leave_symbol());
    assert_eq!(in_clip(s), [MOVED]);
    // a step of its own, taken back in the clip
    assert!(s.undo());
    assert_eq!(in_clip(s), [WAS]);
}

#[test]
fn moved_pixels_land_in_their_scene_when_another_opens_and_the_selection_stays_behind() {
    let w = Work::new("scene");
    let s = &w.s;
    s.add_scene();
    s.select_scene(0);
    one_to_one(s);
    move_the_square(s);
    s.select_scene(1);
    assert_eq!(kept(s, 0, 0), MOVED);
    assert!(!s.has_selection());
    assert!(s.undo());
    assert_eq!(kept(s, 0, 0), WAS);
    // a selection with nothing moved doesn't go along either, to a scene there or a new one
    assert!(s.has_selection());
    s.select_scene(1);
    assert!(!s.has_selection());
    s.select_scene(0);
    one_to_one(s);
    s.tap_tool(Tool::Pointer);
    assert!(s.has_selection());
    s.add_scene();
    assert!(!s.has_selection());
    assert!(s.undo());
    assert!(s.has_selection(), "undone, the scene comes back with it");
}

#[test]
fn moved_pixels_land_when_the_animation_plays() {
    let w = Work::of("play", |p| {
        let mut second = p.new_drawing(2, 3);
        square(&mut second.layers[0]);
        let row = &mut p.scenes[0].layers[0];
        square(&mut row.drawings[0].layers[0]);
        row.drawings.push(second);
    });
    let s = &w.s;
    move_the_square(s);
    s.with(|st| {
        let e = &mut st.editor;
        e.set_reset_on_pause(false);
        e.play_pause(0.0);
        for k in 1..=12 {
            e.tick(f64::from(k) * 0.02);
            if e.frame() == 2 {
                break;
            }
        }
        assert!(e.playing());
        e.play_pause(0.3);
        assert_eq!(e.frame(), 2, "paused on the other drawing");
    });
    // a drag on the drawing it paused on, straight away: the first one's move isn't thrown away for it
    drag(s, (50.0, 50.0), (60.0, 50.0));
    s.tap_tool(Tool::Brush);
    assert_eq!(kept(s, 0, 0), MOVED);
}

#[test]
fn moved_pixels_are_in_the_file_the_project_is_left_with_and_in_an_export() {
    let w = Work::new("leave");
    move_the_square(&w.s);
    w.s.close_project().unwrap();
    assert_eq!(kept(&w.again(), 0, 0), MOVED);

    let w = Work::new("export");
    move_the_square(&w.s);
    w.s.export_open();
    assert_eq!(kept(&w.s, 0, 0), MOVED);
    assert!(w.s.undo());
    assert_eq!(kept(&w.s, 0, 0), WAS);
}

/// The app sent to the background, or the clock's save, and the app ended before the move was
/// dropped: the file has it, while in the app it stays in hand.
#[test]
fn a_save_on_the_way_keeps_moved_pixels_and_leaves_them_in_hand() {
    let w = Work::new("save");
    let s = &w.s;
    move_the_square(s);
    assert!(s.save().unwrap());
    assert_eq!(kept(&w.again(), 0, 0), MOVED);
    assert!(s.with(|st| st.editor.lift_pending()) && s.has_selection());
    assert_eq!(kept(s, 0, 0), WAS);
    // nothing changed since: nothing written again, dropped or not
    assert!(!s.save().unwrap());
    // moved back by undo: the file follows
    assert!(s.undo());
    assert!(s.save().unwrap());
    assert_eq!(kept(&w.again(), 0, 0), WAS);
}

#[test]
fn a_save_on_the_way_keeps_a_liquify_session_and_leaves_it_open() {
    let w = Work::new("liquify");
    let s = &w.s;
    s.tap_tool(Tool::Smudge);
    s.with(|st| st.editor.liquify_on() || st.editor.toggle_liquify());
    s.with(|st| st.editor.set_brush_size(0.2));
    drag(s, (50.0, 50.0), (90.0, 50.0));
    assert!(s.with(|st| st.editor.liquify_running()));
    assert!(s.save().unwrap());
    let saved = w.again().with(|st| st.editor.project.scenes[0].layers[0].drawings[0].layers[0].pixels.clone());
    assert_ne!(at(&saved), WAS, "the file has what the session made");
    assert!(s.with(|st| st.editor.liquify_running()));
    assert_eq!(kept(s, 0, 0), WAS);
    // ended for good, the project is what the file has already
    s.tap_tool(Tool::Brush);
    let ended = s.with(|st| st.editor.project.scenes[0].layers[0].drawings[0].layers[0].pixels.clone());
    assert!(ended == saved);
}

#[test]
fn a_redo_never_throws_moved_pixels_away() {
    let w = Work::new("redo");
    let s = &w.s;
    s.add_drawing_layer();
    assert!(s.undo());
    // the whole layer's pixels, with no selection: no step before the move
    s.with(|st| st.editor.set_pixel_edit_switching(true));
    s.tap_tool(Tool::Pointer);
    drag(s, (50.0, 50.0), (80.0, 50.0));
    assert!(s.with(|st| st.editor.lift_pending()));
    s.redo();
    assert_eq!(kept(s, 0, 0), MOVED);
    assert!(s.undo());
    assert_eq!(kept(s, 0, 0), WAS);
}

const FW: f32 = 80.0;

/// The end grip of the one drawing (frames 1 to 3) held and dragged to frame 5.
fn hold_the_grip(s: &Session) {
    let x = |f: u32| chrome::frame_x(f, FW, 0.0);
    s.grid_press(x(4) - 4.0, 25.0, FW, GridWindow { left: 0.0, width: 800.0, height: 300.0 }, 0.0);
    s.grid_move(x(6) + 10.0, 25.0, 0.1);
    assert_eq!(length(s), 5);
}

fn length(s: &Session) -> u32 {
    s.with(|st| st.editor.project.scenes[0].layers[0].drawings[0].length)
}

#[test]
fn a_stroke_or_an_undo_while_a_grip_is_dragged_isnt_written_over() {
    let make = |p: &mut Project| p.scenes[0].layers[0].drawings[0].length = 3;
    let clear =
        |s: &Session| s.with(|st| st.editor.project.scenes[0].layers[0].drawings[0].layers[0].pixels.is_clear());
    let to = chrome::frame_x(8, FW, 0.0) + 10.0;

    let w = Work::of("grip-stroke", make);
    hold_the_grip(&w.s);
    drag(&w.s, (60.0, 50.0), (120.0, 50.0));
    assert!(!clear(&w.s));
    w.s.grid_move(to, 25.0, 0.3);
    w.s.grid_release(0.4);
    assert!(!clear(&w.s), "the stroke stays");
    assert_eq!(length(&w.s), 5);
    // two steps: the stroke, then the retiming
    assert!(w.s.undo());
    assert_eq!((clear(&w.s), length(&w.s)), (true, 5));
    assert!(w.s.undo());
    assert_eq!(length(&w.s), 3);

    // an undo meanwhile takes back the retiming, and the grip brings nothing back
    let w = Work::of("grip-undo", make);
    drag(&w.s, (60.0, 50.0), (120.0, 50.0));
    hold_the_grip(&w.s);
    assert!(w.s.undo());
    assert_eq!((clear(&w.s), length(&w.s)), (false, 3));
    assert!(w.s.undo());
    w.s.grid_move(to, 25.0, 0.3);
    w.s.grid_release(0.4);
    assert_eq!((clear(&w.s), length(&w.s)), (true, 3), "the stroke undone stays undone");
}

fn layers(s: &Session) -> usize {
    s.with(|st| st.editor.current_drawing().map_or(0, |d| d.layers.len()))
}

#[test]
fn a_brush_on_a_group_is_one_step_and_a_pinch_leaves_no_layer() {
    let w = Work::new("group");
    let s = &w.s;
    s.add_layer_group();
    assert!(s.with(|st| st.editor.group_chosen()));
    s.tap_tool(Tool::Brush);
    let (before, steps) = (layers(s), s.with(|st| st.editor.undo_steps()));
    // the first finger draws already as the second comes down
    let touch = |id, phase, at, time| point(s, id, PointerKind::Touch, phase, at, time);
    touch(1, Phase::Down, (60.0, 50.0), 0.0);
    for k in 1..=8 {
        touch(1, Phase::Move, (60.0 + 5.0 * k as f32, 50.0), 0.02 * f64::from(k));
    }
    assert!(s.with(|st| st.editor.painting()), "the finger draws");
    assert_eq!(layers(s), before + 1);
    touch(2, Phase::Down, (150.0, 80.0), 0.2);
    touch(2, Phase::Move, (160.0, 90.0), 0.22);
    touch(2, Phase::Up, (160.0, 90.0), 0.9);
    touch(1, Phase::Up, (100.0, 50.0), 0.92);
    assert_eq!((layers(s), s.with(|st| st.editor.undo_steps())), (before, steps));
    assert!(s.with(|st| st.editor.group_chosen()));
    // a stroke kept: its layer with it, both gone by one undo
    one_to_one(s);
    drag(s, (60.0, 50.0), (120.0, 50.0));
    assert_eq!((layers(s), s.with(|st| st.editor.undo_steps())), (before + 1, steps + 1));
    assert!(s.undo());
    assert_eq!(layers(s), before);
}

#[test]
fn a_step_taken_during_a_vector_smudge_stroke_is_undone_alone() {
    let w = Work::of("smudge", |p| {
        let v = vector_layer(p);
        p.scenes[0].layers[0].drawings[0].layers = vec![v];
    });
    let s = &w.s;
    s.tap_tool(Tool::Smudge);
    s.with(|st| {
        st.editor.set_brush_strength(1.0);
        st.editor.set_brush_size(0.5);
    });
    let down = |e: &Editor| {
        let l = e.current_drawing().and_then(|d| d.layers.iter().find(|l| l.is_vector()));
        l.and_then(|l| l.vector.as_ref())
            .is_some_and(|v| v.shapes[0].subpaths[0].points.iter().any(|p: &PathPoint| p.at.y > 50.5))
    };
    pen(s, Phase::Down, 100.0, 45.0);
    for k in 1..=6 {
        pen(s, Phase::Move, 100.0, 45.0 + 5.0 * k as f32);
    }
    assert!(s.with(|st| down(&st.editor)));
    s.add_drawing_layer();
    pen(s, Phase::Up, 100.0, 75.0);
    assert_eq!(layers(s), 2);
    assert!(s.undo());
    assert_eq!(layers(s), 1);
    assert!(s.with(|st| down(&st.editor)), "the smudge is a step of its own");
    assert!(s.undo());
    assert!(!s.with(|st| down(&st.editor)));
}
