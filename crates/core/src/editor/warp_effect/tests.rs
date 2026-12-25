use tooncraft_engine::distort::Warp;
use tooncraft_engine::effects::{self, EffectKind};
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::keyframes::Keyframes;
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

fn warped() -> Editor {
    let mut e = editor();
    assert!(e.add_effect(false, effects::WARP));
    e
}

fn screen(e: &Editor, x: f32, y: f32) -> Vec2 {
    e.view().to_screen().apply(Vec2::new(x, y))
}

fn drag(e: &mut Editor, from: (f32, f32), to: (f32, f32)) {
    let (a, b) = (screen(e, from.0, from.1), screen(e, to.0, to.1));
    assert!(e.stroke_begin(a, 1.0));
    e.stroke_to(a.lerp(b, 0.5), 1.0);
    e.stroke_to(b, 1.0);
    e.stroke_end();
}

fn warp_of(e: &Editor) -> (Warp, Keyframes) {
    let fx = e.project.scenes[0].layers[0].drawings[0].layers[0].effects.iter().find(|x| x.kind.file_kind() == 124);
    let fx = fx.unwrap();
    let EffectKind::Warp(w) = &fx.kind else { panic!("not a warp") };
    (*w, fx.keyframes.clone())
}

const THIRD: f32 = 100.0 / 3.0;

#[test]
fn a_selected_warp_puts_the_transform_tool_in_warp_mode_with_its_points() {
    let mut e = warped();
    assert_eq!((e.tool, e.scaling_mode()), (Tool::Pointer, ScalingMode::Warp));
    // no settings card: it is edited on the canvas
    assert!(e.effect_cards(false).is_empty());
    let g = e.transform_gizmo().unwrap();
    assert_eq!(g.warp_points.len(), 16);
    assert!(g.warp_lines.is_empty() && g.handles.is_empty() && !g.rotation_shown && g.box_shown);
    // point 5 at the block's thirds
    let p = screen(&e, 100.0 + THIRD, 100.0 + THIRD);
    assert!((g.warp_points[5].x - p.x).abs() < 1e-3 && (g.warp_points[5].y - p.y).abs() < 1e-3);
    // the box round the points: the block
    let c = screen(&e, 200.0, 200.0);
    assert!((g.corners[2].x - c.x).abs() < 1e-3 && (g.corners[2].y - c.y).abs() < 1e-3);
    // another effect selected: Warp mode gives way to Uniform
    assert!(e.add_effect(false, effects::GAUSSIAN_BLUR));
    assert!(e.transform_gizmo().unwrap().warp_points.is_empty());
    assert_eq!(e.scaling_mode(), ScalingMode::Uniform);
}

#[test]
fn a_point_dragged_goes_under_the_finger_and_to_the_front() {
    let mut e = warped();
    drag(&mut e, (100.0 + THIRD, 100.0 + THIRD), (140.0, 150.0));
    let (w, keys) = warp_of(&e);
    // out of keyframe mode: the plain offset, in fractions of the block
    assert!(keys.is_empty());
    assert!((w.offsets[5].x - (0.4 - 1.0 / 3.0)).abs() < 1e-4 && (w.offsets[5].y - (0.5 - 1.0 / 3.0)).abs() < 1e-4);
    assert_eq!((w.depths[5], w.custom[5]), (FRONT, false));
    assert!(w.offsets.iter().enumerate().all(|(k, o)| k == 5 || *o == Vec2::ZERO));
    // the canvas shows the block bent: the middle pulled down and right
    e.render_frame();
    let id = e.project.scenes[0].layers[0].drawings[0].layers[0].id;
    assert!(e.effects.get(id).is_some());
    // one undo step
    e.undo();
    assert_eq!(warp_of(&e).0, Warp::default());
}

#[test]
fn in_keyframe_mode_a_drag_keys_every_points_channels() {
    let mut e = warped();
    e.set_keyframe_mode(true);
    drag(&mut e, (100.0 + THIRD, 100.0 + THIRD), (140.0, 150.0));
    let (w, keys) = warp_of(&e);
    // the plain offsets stay nought; all 32 channels keyed at the frame
    assert!(w.offsets.iter().all(|o| *o == Vec2::ZERO));
    assert_eq!(keys.channels.len(), 32);
    assert!((keys.float_at("cx,1,1", 0).unwrap() - (0.4 - 1.0 / 3.0)).abs() < 1e-4);
    assert_eq!(keys.float_at("cy,3,3", 0), Some(0.0));
    // the depth is never keyed
    assert_eq!(w.depths[5], FRONT);
}

#[test]
fn a_drag_of_the_picture_moves_the_points_near_where_it_started_by_their_weights() {
    // a block 600 across (from 300 to 900 of a 1200 × 900 canvas), large enough on the screen that
    // its middle lies out of the points' reach
    let mut p = Project::new("t", 1200, 900, 12);
    p.scenes[0].layers[0].drawings[0].layers[0].pixels.paste(300, 150, 600, 600, &[255; 600 * 600 * 4]);
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 1500.0, height: 1200.0, density: 1.0, insets: [0.0; 4] });
    assert!(e.add_effect(false, effects::WARP));
    // from the middle, 60 right: the inner four by 2.047 · 0.1 of the block, the rest not at all
    drag(&mut e, (600.0, 450.0), (660.0, 450.0));
    let (w, _) = warp_of(&e);
    for k in [5, 6, 9, 10] {
        assert!((w.offsets[k].x - 0.2047).abs() < 2e-3 && w.offsets[k].y.abs() < 1e-4, "{k}: {:?}", w.offsets[k]);
    }
    for k in [0, 1, 2, 3, 4, 7, 8, 11, 12, 13, 14, 15] {
        assert_eq!(w.offsets[k], Vec2::ZERO, "{k}");
    }
    // all four came to the front in turn: the last one in front, the others pushed back
    assert_eq!(w.depths.iter().filter(|d| **d == FRONT).count(), 1);
    assert!(w.depths.iter().filter(|d| **d < 0.0).count() == 4);
    // a press off the picture does nothing
    let a = screen(&e, 300.0, 50.0);
    assert!(!e.stroke_begin(a, 1.0));
}

#[test]
fn a_tap_on_a_point_opens_its_depth_menu() {
    let mut e = warped();
    let at = screen(&e, 100.0, 100.0);
    assert!(e.stroke_begin(at, 1.0));
    e.stroke_end();
    let menu = e.transform_menu().unwrap();
    assert_eq!(menu.width, DEPTH_MENU_WIDTH);
    let labels: Vec<String> = menu.groups.concat().into_iter().map(|i| i.label).collect();
    assert_eq!(labels, vec!["Move to Front", "Move to Middle", "Move to Back"]);
    assert!(e.transform_action(TransformAction::WarpBack));
    let (w, _) = warp_of(&e);
    assert_eq!((w.depths[0], w.custom[0]), (BACK, true));
    assert!(e.transform_menu().is_none());
    e.undo();
    assert_eq!(warp_of(&e).0.depths[0], 0.0);
}

#[test]
fn warp_mode_on_a_layer_without_a_warp_asks_and_adds_one() {
    let mut e = editor();
    assert!(!e.set_scaling_mode(ScalingMode::Warp));
    let ask = e.warp_prompt().unwrap();
    assert!(ask.edit_contents, "a pixel layer may bend its pixels instead");
    assert!(!e.answer_warp_prompt(WarpAnswer::Cancel));
    assert!(e.warp_prompt().is_none());
    assert!(e.project.scenes[0].layers[0].drawings[0].layers[0].effects.is_empty());
    assert!(!e.set_scaling_mode(ScalingMode::Warp));
    assert!(e.answer_warp_prompt(WarpAnswer::AddEffect));
    assert_eq!(e.take_notice().as_deref(), Some(ADDED_NOTICE));
    assert_eq!(e.scaling_mode(), ScalingMode::Warp);
    assert!(e.warp_host().is_some());
    // with a Warp effect there already: Warp mode picks it, no alert
    e.select_effect(None);
    e.set_scaling_mode(ScalingMode::Uniform);
    assert!(e.set_scaling_mode(ScalingMode::Warp));
    assert!(e.warp_prompt().is_none() && e.warp_host().is_some());
    // Edit Layer Contents lifts the pixels to bend once
    let mut e = editor();
    e.set_scaling_mode(ScalingMode::Warp);
    assert!(e.answer_warp_prompt(WarpAnswer::EditLayerContents));
    assert!(e.sel.lift.is_some() && e.scaling_mode() == ScalingMode::Warp);
}

#[test]
fn a_warp_moved_by_bones_cannot_be_dragged() {
    let mut e = warped();
    let warp_id = e.project.scenes[0].layers[0].drawings[0].layers[0].effects[0].id;
    // a rig on the layer, one bone along the block, moved 40 right by a key
    assert!(e.add_effect(false, effects::BONES));
    let v = e.view().to_screen();
    let at = |x: f32, y: f32| v.apply(Vec2::new(x, y));
    assert!(e.stroke_begin(at(100.0, 150.0), 1.0));
    e.stroke_to(at(150.0, 150.0), 1.0);
    e.stroke_to(at(200.0, 150.0), 1.0);
    e.stroke_end();
    {
        let fx = &mut e.project.scenes[0].layers[0].drawings[0].layers[0].effects[1];
        let ch = fx.keyframes.channel_mut("bx,0", tooncraft_engine::keyframes::FLOAT).unwrap();
        ch.set(0, tooncraft_engine::keyframes::KeyValue::Float(140.0), &tooncraft_engine::easing::Easing::default());
    }
    e.select_effect(Some(warp_id));
    // the points shown carried 40 right
    let g = e.transform_gizmo().unwrap();
    let p = screen(&e, 140.0 + THIRD, 100.0 + THIRD);
    assert!((g.warp_points[5].x - p.x).abs() < 0.05, "{:?}", g.warp_points[5]);
    // a drag: refused with the notice, nothing changes
    drag(&mut e, (140.0 + THIRD, 100.0 + THIRD), (150.0, 160.0));
    assert_eq!(e.take_notice().as_deref(), Some(BONES_NOTICE));
    assert_eq!(warp_of(&e).0, Warp::default());
    // the canvas: the block drawn 40 right through the warp (the layer not bent again)
    e.render_frame();
    let shown = e.effects.get(e.project.scenes[0].layers[0].drawings[0].layers[0].id).unwrap();
    assert_eq!(shown.pixel(235, 150)[3], 255);
    assert_eq!(shown.pixel(120, 150)[3], 0);
}

#[test]
fn a_warp_on_a_group_spans_what_it_holds_and_bends_it_together() {
    // a group holding two layers: the block's top (100 to 130) and its bottom (140 to 200), a
    // clear gap between
    let mut p = Project::new("t", 400, 300, 12);
    let mut g = p.new_layer_group("G");
    g.depth = 0;
    let mut bottom = p.new_drawing_layer("Bottom");
    bottom.pixels.paste(100, 140, 100, 60, &[255; 100 * 60 * 4]);
    bottom.depth = 1;
    let d = &mut p.scenes[0].layers[0].drawings[0];
    d.layers[0].pixels.paste(100, 100, 100, 30, &[255; 100 * 30 * 4]);
    d.layers[0].depth = 1;
    d.layers.insert(0, g);
    d.layers.push(bottom);
    d.settle_groups();
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 500.0, height: 400.0, density: 1.0, insets: [0.0; 4] });
    e.select_drawing_layer(0);
    assert!(e.add_effect(false, effects::WARP));
    // its points over both: the box round the block
    let g = e.transform_gizmo().unwrap();
    assert_eq!(g.warp_points.len(), 16);
    let p = screen(&e, 100.0 + THIRD, 100.0 + THIRD);
    assert!((g.warp_points[5].x - p.x).abs() < 1e-3 && (g.warp_points[5].y - p.y).abs() < 1e-3);
    let c = screen(&e, 200.0, 200.0);
    assert!((g.corners[2].x - c.x).abs() < 1e-3 && (g.corners[2].y - c.y).abs() < 1e-3);
    // a point dragged bends the group's picture
    drag(&mut e, (100.0 + THIRD, 100.0 + THIRD), (140.0, 150.0));
    let group = &e.project.scenes[0].layers[0].drawings[0].layers[0];
    let fx = group.effects.iter().find(|x| x.kind.file_kind() == 124).unwrap();
    let EffectKind::Warp(w) = &fx.kind else { panic!("not a warp") };
    assert!((w.offsets[5].x - (0.4 - 1.0 / 3.0)).abs() < 1e-4 && (w.offsets[5].y - (0.5 - 1.0 / 3.0)).abs() < 1e-4);
    let id = group.id;
    e.render_frame();
    let shown = e.effects.get(id).expect("the group's warped picture");
    // the gap pulled down some 3.3 under the point (B1(⅓)² of its 16.7): the top's paint over
    // where the gap began, the gap over the bottom's first rows; the outline stays
    assert!(shown.pixel(133, 131)[3] > 250, "{:?}", shown.pixel(133, 131));
    assert!(shown.pixel(133, 141)[3] < 5, "{:?}", shown.pixel(133, 141));
    assert_eq!(shown.pixel(101, 101)[3], 255);
    assert_eq!(shown.pixel(150, 198)[3], 255);
}

#[test]
fn a_groups_or_a_rows_bend_stands_round_its_hidden_layers_too() {
    for row in [false, true] {
        // a block from (100, 100) to (200, 200), and a hidden one from (240, 50) to (260, 70)
        let mut p = Project::new("t", 400, 300, 12);
        let g = p.new_layer_group("G");
        let mut hidden = p.new_drawing_layer("Hidden");
        hidden.pixels.paste(240, 50, 20, 20, &[255; 20 * 20 * 4]);
        hidden.visible = false;
        let d = &mut p.scenes[0].layers[0].drawings[0];
        d.layers[0].pixels.paste(100, 100, 100, 100, &[255; 100 * 100 * 4]);
        d.layers.push(hidden);
        if !row {
            d.layers.iter_mut().for_each(|l| l.depth = 1);
            d.layers.insert(0, g);
        }
        d.settle_groups();
        let mut e = Editor::new(p);
        e.set_viewport(Viewport { width: 500.0, height: 400.0, density: 1.0, insets: [0.0; 4] });
        e.select_drawing_layer(0);
        assert!(e.add_effect(row, effects::WARP));
        let gizmo = e.transform_gizmo().unwrap();
        for (k, (x, y)) in [(100.0, 50.0), (260.0, 50.0), (260.0, 200.0), (100.0, 200.0)].into_iter().enumerate() {
            let (at, want) = (&gizmo.corners[k], screen(&e, x, y));
            assert!((at.x - want.x).abs() < 1e-3 && (at.y - want.y).abs() < 1e-3, "row {row}, corner {k}");
        }
    }
}

#[test]
fn warp_and_perspective_mode_stay_through_steps_and_frames_while_there_is_something_to_bend() {
    let mode = |e: &mut Editor| {
        e.transform_gizmo();
        e.scaling_mode()
    };
    // a selection's pixels, not lifted yet: a step elsewhere, then another frame and back
    for bend in [ScalingMode::Warp, ScalingMode::Perspective] {
        let mut e = editor();
        for _ in 0..3 {
            e.extend_drawing();
        }
        assert!(e.select_layer_contents());
        e.tap_tool(Tool::Pointer);
        assert!(e.set_scaling_mode(bend));
        assert!(e.sel.lift.is_none());
        assert!(e.set_drawing_layer_opacity(0.5));
        assert_eq!(mode(&mut e), bend, "after a step");
        e.go_to_frame(2);
        assert_eq!(mode(&mut e), bend, "on another frame");
        // the selection let go: nothing to bend any more
        assert!(e.clear_selection());
        assert_eq!(e.scaling_mode(), ScalingMode::Uniform);
    }
    // a selected Warp effect's points
    let mut e = warped();
    e.extend_drawing();
    e.go_to_frame(2);
    assert_eq!(mode(&mut e), ScalingMode::Warp);
    // pixels bent and dropped by the step after: that is over
    let mut e = editor();
    assert!(e.select_layer_contents());
    e.tap_tool(Tool::Pointer);
    assert!(e.set_scaling_mode(ScalingMode::Warp));
    let g = e.transform_gizmo().unwrap();
    let at = Vec2::new(g.warp_points[0].x, g.warp_points[0].y);
    assert!(e.stroke_begin(at, 1.0));
    e.stroke_to(at + Vec2::new(-20.0, -20.0), 1.0);
    e.stroke_end();
    assert!(e.lift_pending());
    e.go_to_frame(1);
    e.add_drawing();
    assert!(!e.lift_pending());
    assert_eq!(e.scaling_mode(), ScalingMode::Uniform);
}
