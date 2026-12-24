use tooncraft_engine::effects::mesh::Mesh;
use tooncraft_engine::effects::{self, EffectKind};
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::project::Project;

use super::*;
use crate::editor::Viewport;

/// An editor over a 400 × 300 canvas whose layer has a white block from (100, 100) to (200, 200).
fn editor() -> Editor {
    let mut p = Project::new("t", 400, 300, 12);
    p.scenes[0].layers[0].drawings[0].layers[0].pixels.paste(100, 100, 100, 100, &[255; 100 * 100 * 4]);
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 500.0, height: 400.0, density: 1.0, insets: [0.0; 4] });
    e
}

fn screen(e: &Editor, x: f32, y: f32) -> Vec2 {
    e.view().to_screen().apply(Vec2::new(x, y))
}

fn tap(e: &mut Editor, x: f32, y: f32) {
    let at = screen(e, x, y);
    assert!(e.stroke_begin(at, 1.0));
    e.stroke_end();
}

fn drag(e: &mut Editor, from: (f32, f32), to: (f32, f32)) {
    let (a, b) = (screen(e, from.0, from.1), screen(e, to.0, to.1));
    assert!(e.stroke_begin(a, 1.0));
    e.stroke_to(a.lerp(b, 0.5), 1.0);
    e.stroke_to(b, 1.0);
    e.stroke_end();
}

fn mesh(e: &Editor) -> (Mesh, tooncraft_engine::keyframes::Keyframes) {
    let fx = &e.project.scenes[0].layers[0].drawings[0].layers[0].effects[0];
    let EffectKind::Mesh(m) = &fx.kind else { panic!("not a mesh") };
    (m.clone(), fx.keyframes.clone())
}

/// A mesh laid by taps at the block's corners and middle.
fn laid() -> Editor {
    let mut e = editor();
    assert!(e.add_effect(false, effects::MESH));
    for (x, y) in [(100.0, 100.0), (200.0, 100.0), (200.0, 200.0), (100.0, 200.0), (150.0, 150.0)] {
        tap(&mut e, x, y);
    }
    e
}

#[test]
fn a_new_mesh_picks_the_tool_in_add_mode_and_taps_lay_points_and_triangles() {
    let mut e = editor();
    assert!(e.add_effect(false, effects::MESH));
    assert_eq!((e.tool, e.mesh_mode()), (Tool::Mesh, MeshMode::Add));
    // add mode shows the layers without their effects
    assert!(e.effects_enabled() && !e.effects_shown());
    tap(&mut e, 100.0, 100.0);
    tap(&mut e, 200.0, 100.0);
    assert_eq!(mesh(&e).0.points.len(), 2);
    assert!(mesh(&e).0.indices.is_empty());
    tap(&mut e, 150.0, 200.0);
    let (m, _) = mesh(&e);
    assert_eq!(m.points, vec![Vec2::new(100.0, 100.0), Vec2::new(200.0, 100.0), Vec2::new(150.0, 200.0)]);
    assert_eq!(m.triangles().count(), 1);
    // each tap one undo step
    e.undo();
    assert_eq!(mesh(&e).0.points.len(), 2);
    // a drag in add mode lays nothing
    drag(&mut e, (50.0, 50.0), (80.0, 80.0));
    assert_eq!(mesh(&e).0.points.len(), 2);
    // a mesh with three points or more picks transform mode when selected again
    let mut e = laid();
    let id = mesh_id(&e);
    e.select_effect(None);
    assert_eq!(e.tool, Tool::Pointer);
    e.select_effect(Some(id));
    assert_eq!((e.tool, e.mesh_mode()), (Tool::Mesh, MeshMode::Transform));
    assert!(e.effects_shown());
}

#[test]
fn effects_show_only_while_the_tool_in_hand_works_with_them() {
    use crate::editor::bone_tool::BoneMode;
    let mut e = editor();
    assert!(e.add_effect(false, effects::DROP_SHADOW));
    // the brush put down for the effect taken up again
    e.tap_tool(Tool::Brush);
    // the FX switch on: by the tool's own rule
    let shows = |e: &mut Editor, tool: Tool| {
        e.tool = tool;
        e.effects_shown()
    };
    for tool in [Tool::Pointer, Tool::Pipette] {
        assert!(shows(&mut e, tool), "{tool:?}");
    }
    for tool in [Tool::Selection, Tool::Brush, Tool::Eraser, Tool::Smudge, Tool::Fill, Tool::Text, Tool::Path] {
        assert!(!shows(&mut e, tool), "{tool:?}");
    }
    // the bone and mesh tools: not in their add modes
    e.bt.mode = BoneMode::Add;
    assert!(!shows(&mut e, Tool::Bone));
    e.bt.mode = BoneMode::Transform;
    assert!(shows(&mut e, Tool::Bone));
    for (mode, on) in [(MeshMode::Add, false), (MeshMode::Cut, true), (MeshMode::Transform, true)] {
        e.mt.mode = mode;
        assert_eq!(shows(&mut e, Tool::Mesh), on, "{mode:?}");
    }
    // the FX switch off: none
    e.set_effects_enabled(false);
    assert!(!shows(&mut e, Tool::Pointer) && !shows(&mut e, Tool::Pipette));
    e.set_effects_enabled(true);
    // the canvas: the shadowed picture under the transform tool, the layer as it is under the brush
    let own = |e: &mut Editor| -> bool {
        let layer: *const tooncraft_engine::raster::Raster =
            &e.project.scenes[0].layers[0].drawings[0].layers[0].pixels;
        let frame = e.render_frame();
        frame.layers.iter().flat_map(|l| l.leaves()).any(|l| std::ptr::eq(l.pixels, layer))
    };
    e.pick_tool(Tool::Pointer);
    assert!(!own(&mut e));
    e.pick_tool(Tool::Brush);
    assert!(own(&mut e));
    // the transform tool on a selection's pixels shows them as they are too
    e.pick_tool(Tool::Selection);
    e.set_selection_mode(crate::editor::SelectionMode::Rectangle);
    let (a, b) = (screen(&e, 90.0, 90.0), screen(&e, 210.0, 210.0));
    assert!(e.stroke_begin(a, 1.0));
    e.stroke_to(a.lerp(b, 0.5), 1.0);
    e.stroke_to(b, 1.0);
    e.stroke_end();
    e.pick_tool(Tool::Pointer);
    assert!(e.has_selection() && !e.effects_shown());
    // and playback draws them whatever the tool
    e.pick_tool(Tool::Brush);
    e.play_pause(0.0);
    assert!(e.effects_shown());
}

fn mesh_id(e: &Editor) -> Id {
    e.project.scenes[0].layers[0].drawings[0].layers[0].effects[0].id
}

#[test]
fn the_gizmo_shows_every_triangles_edges_and_the_points() {
    let mut e = laid();
    e.pick_mesh_mode(MeshMode::Transform);
    let g = e.mesh_gizmo().unwrap();
    assert_eq!(g.points.len(), 5);
    assert_eq!(g.edges.len(), 4 * 3);
    let corner = screen(&e, 100.0, 100.0);
    assert!((g.points[0].x - corner.x).abs() < 1e-3 && (g.points[0].y - corner.y).abs() < 1e-3);
    assert_eq!(
        (g.halo, g.halo_width, g.line, g.line_width, g.point, g.dragged_point),
        (0xFFFFFF, 2.0, 0x4D9DBF, 0.5, 10.0, 20.0)
    );
    assert_eq!(g.dragged, None);
    // a hidden mesh shows nothing
    let id = mesh_id(&e);
    e.set_effect_visible(false, id, false);
    assert!(e.mesh_gizmo().is_none());
}

#[test]
fn a_drag_while_effects_show_keys_the_point_and_leaves_where_it_rests() {
    let mut e = laid();
    e.pick_mesh_mode(MeshMode::Transform);
    assert!(!e.keyframe_mode);
    // the middle point, taken from 20 away (within the 30 reach), goes under the finger
    drag(&mut e, (165.0, 160.0), (170.0, 175.0));
    let (m, keys) = mesh(&e);
    assert_eq!(m.points[4], Vec2::new(150.0, 150.0), "where it rests stays");
    assert_eq!(keys.float_at("cx,4", 0), Some(170.0));
    assert_eq!(keys.float_at("cy,4", 0), Some(175.0));
    assert_eq!(m.shown(&keys, 0)[4], Vec2::new(170.0, 175.0));
    // one undo step
    e.undo();
    assert!(mesh(&e).1.is_empty());
    // a press away from every point moves nothing
    drag(&mut e, (300.0, 50.0), (320.0, 60.0));
    assert!(mesh(&e).1.is_empty());
}

#[test]
fn a_mesh_point_dragged_slowly_by_a_finger_is_never_taken_over_by_the_pipette() {
    use crate::touch::{Phase, PointerEvent, PointerKind, Touches};
    let mut e = laid();
    e.pick_mesh_mode(MeshMode::Transform);
    let mut t = Touches::default();
    let from = screen(&e, 160.0, 160.0);
    let ev = |phase, at: Vec2, time| PointerEvent {
        id: 1,
        phase,
        kind: PointerKind::Touch,
        x: at.x,
        y: at.y,
        pressure: 1.0,
        radius: 0.0,
        tilt: 0.0,
        orientation: 0.0,
        time,
    };
    t.handle(&mut e, ev(Phase::Down, from, 0.0));
    assert!(e.mesh_point_held(), "the middle point held");
    // a slow drag: within the long press's reach for longer than it waits
    for k in 1..=12 {
        t.handle(&mut e, ev(Phase::Move, from + Vec2::new(0.25 * k as f32, 0.0), 0.1 * f64::from(k)));
        assert!(!t.tick(&mut e, 0.1 * f64::from(k) + 0.05), "{k}");
    }
    assert_eq!(e.tool, Tool::Mesh);
    assert!(e.pipette_loupe().is_none());
    // then on past the press's own 10 before a drag moves the point, and up there
    for k in 1..=4 {
        t.handle(&mut e, ev(Phase::Move, from + Vec2::new(3.0 + 4.25 * k as f32, 0.0), 1.2 + 0.02 * f64::from(k)));
    }
    let to = from + Vec2::new(20.0, 0.0);
    assert_eq!(e.tool, Tool::Mesh);
    t.handle(&mut e, ev(Phase::Up, to, 1.3));
    // the point went with the finger
    let (m, keys) = mesh(&e);
    let want = e.view().screen_to_canvas(to).expect("on the canvas");
    assert!(m.shown(&keys, 0)[4].distance(want) < 0.01, "{:?} {want:?}", m.shown(&keys, 0)[4]);
    // with no point held, a finger held still takes the pipette up as before
    let away = screen(&e, 300.0, 50.0);
    t.handle(&mut e, ev(Phase::Down, away, 2.0));
    assert!(e.mesh_pressing() && !e.mesh_point_held());
    assert!(t.tick(&mut e, 3.0));
    assert_eq!(e.tool, Tool::Pipette);
}

#[test]
fn with_effects_hidden_a_drag_moves_where_the_point_rests_and_lays_the_triangles_again() {
    let mut e = laid();
    e.pick_mesh_mode(MeshMode::Transform);
    e.set_effects_enabled(false);
    // the middle point dragged past the right edge: the triangles laid again round it
    drag(&mut e, (150.0, 150.0), (250.0, 150.0));
    let (m, keys) = mesh(&e);
    assert!(keys.is_empty());
    assert_eq!(m.points[4], Vec2::new(250.0, 150.0));
    // now outside the square: three triangles round the square's hull and the point
    assert_eq!(m.triangles().count(), 3);
}

#[test]
fn cut_mode_takes_points_away_by_a_tap_and_triangles_by_a_drag() {
    let mut e = laid();
    e.pick_mesh_mode(MeshMode::Transform);
    // a key on point 4, then point 2 taken away: point 4's key becomes point 3's
    drag(&mut e, (150.0, 150.0), (160.0, 150.0));
    e.pick_mesh_mode(MeshMode::Cut);
    tap(&mut e, 205.0, 195.0);
    let (m, keys) = mesh(&e);
    assert_eq!(m.points.len(), 4);
    assert_eq!(keys.float_at("cx,3", 0), Some(160.0));
    assert!(keys.channel("cx,4").is_none());
    // a tap far from every point takes nothing away
    tap(&mut e, 300.0, 50.0);
    assert_eq!(mesh(&e).0.points.len(), 4);
    // a fresh mesh: a stroke across its top triangle cuts it away
    let mut e = laid();
    e.pick_mesh_mode(MeshMode::Cut);
    assert_eq!(mesh(&e).0.triangles().count(), 4);
    drag(&mut e, (150.0, 105.0), (150.0, 120.0));
    let (m, _) = mesh(&e);
    assert_eq!(m.triangles().count(), 3);
    assert_eq!(m.deleted.len(), 1);
    e.undo();
    assert_eq!(mesh(&e).0.triangles().count(), 4);
}

#[test]
fn the_back_button_lets_the_mesh_go_and_a_usual_tool_does_too() {
    let mut e = laid();
    e.mesh_back();
    assert_eq!((e.tool, e.effect_pick), (Tool::Pointer, None));
    let id = mesh_id(&e);
    e.select_effect(Some(id));
    assert_eq!(e.tool, Tool::Mesh);
    e.pick_tool(Tool::Brush);
    assert_eq!(e.effect_pick, None);
    assert!(e.mesh_bar().is_none());
}

#[test]
fn bones_carry_the_meshs_points_on_the_canvas_and_in_the_gizmo() {
    let mut e = laid();
    let mesh_id = mesh_id(&e);
    // a rig on the same layer: one bone along the block's top edge, turned a quarter at frame 1
    assert!(e.add_effect(false, effects::BONES));
    let v = e.view().to_screen();
    let at = |x: f32, y: f32| v.apply(Vec2::new(x, y));
    assert!(e.stroke_begin(at(100.0, 150.0), 1.0));
    e.stroke_to(at(150.0, 150.0), 1.0);
    e.stroke_to(at(200.0, 150.0), 1.0);
    e.stroke_end();
    // the bone moved 40 right, keyed (a rest-pose move with effects hidden is not what is wanted)
    let rig = e.project.scenes[0].layers[0].drawings[0].layers[0].effects[1].id;
    {
        let fx = &mut e.project.scenes[0].layers[0].drawings[0].layers[0].effects[1];
        let ch = fx.keyframes.channel_mut("bx,0", tooncraft_engine::keyframes::FLOAT).unwrap();
        ch.set(0, tooncraft_engine::keyframes::KeyValue::Float(140.0), &tooncraft_engine::easing::Easing::default());
    }
    let _ = rig;
    e.select_effect(Some(mesh_id));
    e.pick_mesh_mode(MeshMode::Transform);
    let g = e.mesh_gizmo().unwrap();
    // every point carried 40 right (one bone: a plain move)
    let middle = screen(&e, 190.0, 150.0);
    assert!((g.points[4].x - middle.x).abs() < 0.05 && (g.points[4].y - middle.y).abs() < 0.05, "{:?}", g.points[4]);
    // the canvas: the block drawn 40 further right through the mesh (not bent a second time)
    e.render_frame();
    let shown = e.effects.get(e.project.scenes[0].layers[0].drawings[0].layers[0].id).unwrap();
    assert_eq!(shown.pixel(235, 150)[3], 255);
    assert_eq!(shown.pixel(120, 150)[3], 0);
}

/// A bone turned 1.2 radians bending the mesh: a point dragged shows under the finger at every
/// move, keyed where the bend takes it there (keyed at the finger's place itself, a 110 px drag
/// up moved it about 18 px on a tablet, and an up-right drag sent it right and down).
#[test]
fn a_point_bent_by_a_turned_bone_follows_the_finger() {
    use tooncraft_engine::easing::Easing;
    use tooncraft_engine::keyframes::{FLOAT, KeyValue};
    let mut e = laid();
    let mesh_id = mesh_id(&e);
    assert!(e.add_effect(false, effects::BONES));
    let v = e.view().to_screen();
    let at = |x: f32, y: f32| v.apply(Vec2::new(x, y));
    assert!(e.stroke_begin(at(100.0, 150.0), 1.0));
    e.stroke_to(at(150.0, 150.0), 1.0);
    e.stroke_to(at(200.0, 150.0), 1.0);
    e.stroke_end();
    {
        let fx = &mut e.project.scenes[0].layers[0].drawings[0].layers[0].effects[1];
        let ch = fx.keyframes.channel_mut("brot,0", FLOAT).unwrap();
        ch.set(0, KeyValue::Float(1.2), &Easing::default());
    }
    e.select_effect(Some(mesh_id));
    e.pick_mesh_mode(MeshMode::Transform);
    let shown = |e: &Editor, i: usize| {
        let p = e.mesh_gizmo().unwrap().points[i];
        Vec2::new(p.x, p.y)
    };
    // the middle point dragged 110 px up the screen, a corner up and right
    for (i, by) in [(4usize, Vec2::new(0.0, -110.0)), (1, Vec2::new(60.0, -60.0))] {
        let from = shown(&e, i);
        let to = from + by;
        assert!(e.stroke_begin(from, 1.0));
        let mut worst = 0.0f32;
        for k in 1..=4 {
            let finger = from.lerp(to, k as f32 / 4.0);
            e.stroke_to(finger, 1.0);
            worst = worst.max(shown(&e, i).distance(finger));
        }
        e.stroke_end();
        let off = shown(&e, i).distance(to);
        println!(
            "point {i} dragged by {by:?}: {off:.4} px from the finger at the end, {worst:.4} px at worst on the way"
        );
        assert!(off < 0.05 && worst < 0.05, "point {i}: {off} px off at the end, {worst} at worst");
    }
}

/// A mesh on a layer with a rig of its own, on a row with another: its points show, and are drawn,
/// where the two take them one after the other (its own first), and a point dragged stays under the
/// finger; the same with its own rig at rest.
#[test]
fn a_mesh_under_two_rigs_is_shown_drawn_and_dragged_where_both_take_it() {
    use tooncraft_engine::bones::{Bone, Bones, NONE};
    use tooncraft_engine::easing::Easing;
    use tooncraft_engine::effects::Effect;
    use tooncraft_engine::keyframes::{FLOAT, KeyValue};
    // one bone along y 150 from x 100 to 200, its channel `name` at `v`
    let rig = |e: &mut Editor, name: &str, v: f32| {
        let mut fx = Effect::new(e.project.new_id(), effects::BONES);
        let mut bone = Bone::new("B1", NONE, Vec2::new(100.0, 150.0));
        bone.length = 100.0;
        fx.kind = EffectKind::Bones(Bones { bones: vec![bone], ..Bones::default() });
        fx.keyframes.channel_mut(name, FLOAT).unwrap().set(0, KeyValue::Float(v), &Easing::default());
        fx
    };
    // its own moves it 40 right (or rests), the row's turns that a quarter about (100, 150)
    for (own, middle) in [(140.0, (100.0, 240.0)), (100.0, (100.0, 200.0))] {
        let mut e = laid();
        let mesh_id = mesh_id(&e);
        let (inner, outer) = (rig(&mut e, "bx,0", own), rig(&mut e, "brot,0", std::f32::consts::FRAC_PI_2));
        let row = &mut e.project.scenes[0].layers[0];
        row.drawings[0].layers[0].effects.push(inner);
        row.effects.push(outer);
        e.select_effect(Some(mesh_id));
        e.pick_mesh_mode(MeshMode::Transform);
        let shown = |e: &Editor| {
            let p = e.mesh_gizmo().unwrap().points[4];
            Vec2::new(p.x, p.y)
        };
        let want = screen(&e, middle.0, middle.1);
        assert!(shown(&e).distance(want) < 0.05, "own at {own}: {:?}, not {want:?}", shown(&e));
        e.render_frame();
        let picture = e.effects.get(e.project.scenes[0].layers[0].drawings[0].layers[0].id).unwrap();
        // the block, 100 a side, round its middle point
        let (x, y) = (middle.0 as i32, middle.1 as i32);
        for (dx, dy, inside) in [(0, 0, true), (-45, -45, true), (45, 45, true), (-55, 0, false), (0, -55, false)] {
            assert_eq!(picture.pixel_at(x + dx, y + dy)[3] > 0, inside, "own at {own}: ({dx}, {dy}) off its middle");
        }
        let to = want + Vec2::new(30.0, -40.0);
        assert!(e.stroke_begin(want, 1.0));
        e.stroke_to(want.lerp(to, 0.5), 1.0);
        e.stroke_to(to, 1.0);
        e.stroke_end();
        assert!(shown(&e).distance(to) < 0.05, "own at {own}: {:?}, the finger at {to:?}", shown(&e));
    }
}

/// The canvas of [`checked`], whole.
const PAGE: tooncraft_engine::geom::IRect = tooncraft_engine::geom::IRect { x0: 0, y0: 0, x1: 400, y1: 300 };

/// Where [`checked`]'s mesh has its points: the block's corners and its middle.
const LAID: [(f32, f32); 5] = [(100.0, 100.0), (200.0, 100.0), (200.0, 200.0), (100.0, 200.0), (150.0, 150.0)];

/// An editor over a 400 × 300 canvas whose layer has a block from (100, 100) to (200, 200) checked
/// black and white pixel by pixel (any mixing of neighbours greys it), its drawing three frames
/// long, under a mesh laid at the block's corners and middle, in transform mode at frame 1.
fn checked() -> Editor {
    let mut p = Project::new("t", 400, 300, 12);
    let px: Vec<u8> = (0..100u32 * 100)
        .flat_map(|k| if (k % 100 + k / 100) % 2 == 0 { [255, 255, 255, 255] } else { [0, 0, 0, 255] })
        .collect();
    p.scenes[0].layers[0].drawings[0].layers[0].pixels.paste(100, 100, 100, 100, &px);
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 500.0, height: 400.0, density: 1.0, insets: [0.0; 4] });
    while e.project.scenes[0].layers[0].drawings[0].length < 3 {
        assert!(e.extend_drawing());
    }
    assert_eq!(e.project.scenes[0].layers[0].drawings.len(), 1);
    e.go_to_frame(1);
    assert!(e.add_effect(false, effects::MESH));
    for (x, y) in LAID {
        tap(&mut e, x, y);
    }
    e.pick_mesh_mode(MeshMode::Transform);
    e
}

#[test]
fn a_point_held_while_the_frame_changes_is_keyed_on_the_frame_it_was_dragged_on() {
    let mut e = laid();
    for _ in 0..9 {
        e.extend_drawing();
    }
    e.pick_mesh_mode(MeshMode::Transform);
    e.go_to_frame(10);
    let id = mesh_id(&e);
    e.select_effect(Some(id));
    drag(&mut e, (150.0, 150.0), (160.0, 150.0));
    let ends = |e: &Editor| {
        let keys = mesh(e).1;
        [0, 9].map(|f| keys.float_at("cx,4", f).map(f32::round))
    };
    assert_eq!(ends(&e), [Some(150.0), Some(160.0)]);
    let (from, to) = (screen(&e, 160.0, 150.0), screen(&e, 180.0, 150.0));
    assert!(e.stroke_begin(from, 1.0));
    e.stroke_to(to, 1.0);
    e.go_to_frame(1);
    e.stroke_to(to + Vec2::new(2.0, 0.0), 1.0);
    e.stroke_end();
    assert_eq!(ends(&e), [Some(150.0), Some(180.0)]);
    assert!(e.undo());
    assert_eq!(ends(&e), [Some(150.0), Some(160.0)]);
}

/// Every point of the mesh dragged by (`dx`, `dy`) from where it shows at `frame` (by `from` past
/// where it rests), keyed there.
fn drag_all(e: &mut Editor, frame: u32, from: (f32, f32), (dx, dy): (f32, f32)) {
    e.go_to_frame(frame);
    let id = mesh_id(e);
    e.select_effect(Some(id));
    assert_eq!((e.tool, e.mesh_mode()), (Tool::Mesh, MeshMode::Transform));
    for (x, y) in LAID {
        let (x, y) = (x + from.0, y + from.1);
        drag(e, (x, y), (x + dx, y + dy));
    }
}

/// What the canvas shows of the layer at `frame`: its picture under its effects, the page's
/// pixels row by row.
fn shown_at(e: &mut Editor, frame: u32) -> Vec<u8> {
    e.go_to_frame(frame);
    assert!(e.effects_shown(), "frame {frame}");
    e.render_frame();
    let id = e.project.scenes[0].layers[0].drawings[0].layers[0].id;
    e.effects.get(id).unwrap_or_else(|| panic!("frame {frame}: no picture of the effects")).read_rect(PAGE)
}

/// The most levels any channel of any pixel of `got` lies from the layer as it is painted moved
/// whole by (`dx`, `dy`) pixels (clear round it).
fn worst_from_moved(e: &Editor, got: &[u8], (dx, dy): (i32, i32)) -> u8 {
    let own = &e.project.scenes[0].layers[0].drawings[0].layers[0].pixels;
    let mut worst = 0;
    for (i, px) in got.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = ((i % 400) as i32 - dx, (i / 400) as i32 - dy);
        let want = if x >= 0 && y >= 0 && x < 400 && y < 300 { own.pixel(x as u32, y as u32) } else { [0; 4] };
        for (a, b) in px.iter().zip(want) {
            worst = worst.max(a.abs_diff(b));
        }
    }
    worst
}

#[test]
fn a_mesh_moved_at_frame_one_shows_its_picture_sharp_and_steady_on_every_frame() {
    let mut e = checked();
    drag_all(&mut e, 1, (0.0, 0.0), (30.0, 20.0));
    let (m, keys) = mesh(&e);
    for (i, p) in m.points.iter().enumerate() {
        let (x, y) = (
            keys.float_at(&effects::mesh::channel(true, i), 0).unwrap(),
            keys.float_at(&effects::mesh::channel(false, i), 0).unwrap(),
        );
        assert!((x - p.x - 30.0).abs() < 0.01 && (y - p.y - 20.0).abs() < 0.01, "point {i}: {x}, {y}");
    }
    // on the frame keyed and the two after it (the one key holds): the block as it is painted, 30
    // right and 20 down, pixel for pixel (a picture drawn smaller and stretched back, or taken
    // from between its pixels, would grey the checks by up to 128 levels); nothing round it
    let first = shown_at(&mut e, 1);
    assert!(first.as_chunks::<4>().0.iter().filter(|p| p[3] == 255).count() == 100 * 100);
    for frame in [1, 2, 3, 2, 1] {
        let got = shown_at(&mut e, frame);
        let worst = worst_from_moved(&e, &got, (30, 20));
        assert!(worst <= 1, "frame {frame}: {worst} levels from the layer moved");
        // drawn again, and on every frame: the same pixels
        assert!(got == first, "frame {frame}: not the picture of frame 1");
        assert!(shown_at(&mut e, frame) == got, "frame {frame}: another picture when drawn again");
    }
    // while playing, and with the mesh taken up again after another tool showed the layer plain
    e.go_to_frame(2);
    e.play_pause(0.0);
    assert!(e.playing());
    e.render_frame();
    let id = e.project.scenes[0].layers[0].drawings[0].layers[0].id;
    assert!(e.effects.get(id).unwrap().read_rect(PAGE) == first, "playing");
    e.play_pause(0.1);
    assert!(!e.playing());
    e.pick_tool(Tool::Brush);
    assert!(!e.effects_shown());
    e.render_frame();
    let id = mesh_id(&e);
    e.select_effect(Some(id));
    for frame in [3, 1, 2] {
        assert!(shown_at(&mut e, frame) == first, "frame {frame}: after the brush");
    }
}

#[test]
fn a_mesh_keyed_on_two_frames_shows_its_picture_whole_between_them() {
    let mut e = checked();
    drag_all(&mut e, 1, (0.0, 0.0), (30.0, 20.0));
    // on frame 3 every point taken 20 further right and 10 further down
    drag_all(&mut e, 3, (30.0, 20.0), (20.0, 10.0));
    // the frames keyed: the block as it is painted, moved as far, pixel for pixel
    for (frame, by) in [(1, (30, 20)), (3, (50, 30)), (1, (30, 20))] {
        let got = shown_at(&mut e, frame);
        let worst = worst_from_moved(&e, &got, by);
        assert!(worst <= 1, "frame {frame}: {worst} levels from the layer moved");
        assert!(shown_at(&mut e, frame) == got, "frame {frame}: another picture when drawn again");
    }
    // the frame between: the block where its points' keys put it there (every point alike), solid
    // from a pixel inside its edges and clear from a pixel outside them
    let (m, keys) = mesh(&e);
    let at = |x: bool, i: usize| keys.float_at(&effects::mesh::channel(x, i), 1).unwrap();
    let (dx, dy) = (at(true, 0) - m.points[0].x, at(false, 0) - m.points[0].y);
    assert!((30.0..=50.0).contains(&dx) && (20.0..=30.0).contains(&dy), "{dx}, {dy}");
    for (i, p) in m.points.iter().enumerate() {
        assert!((at(true, i) - p.x - dx).abs() < 0.01 && (at(false, i) - p.y - dy).abs() < 0.01, "point {i}");
    }
    let got = shown_at(&mut e, 2);
    let (mut holes, mut strays) = (0, 0);
    for (i, px) in got.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = ((i % 400) as f32 + 0.5 - dx, (i / 400) as f32 + 0.5 - dy);
        // how far inside the block's edges this pixel's middle lies (below 0: outside them)
        let inside = (x - 100.0).min(200.0 - x).min(y - 100.0).min(200.0 - y);
        holes += usize::from(inside >= 1.0 && px[3] != 255);
        strays += usize::from(inside <= -1.0 && px[3] != 0);
    }
    assert_eq!((holes, strays), (0, 0), "pixels not solid inside the block, and painted outside it");
    assert!(shown_at(&mut e, 2) == got, "frame 2: another picture when drawn again");
}

mod made;
