use std::f32::consts::{FRAC_PI_2, FRAC_PI_3};

use tooncraft_engine::bones::Bones;
use tooncraft_engine::effects::{self, EffectKind};
use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::project::Project;

use super::*;
use crate::editor::Viewport;

/// An editor over a 400 × 300 canvas shown at its own size (50 in from the screen's corner), a
/// rig added to the drawing layer (the bone tool in hand).
fn rigged() -> Editor {
    let mut e = Editor::new(Project::new("t", 400, 300, 12));
    e.set_viewport(Viewport { width: 500.0, height: 400.0, density: 1.0, insets: [0.0; 4] });
    assert!(e.add_effect(false, effects::BONES));
    e
}

/// The map from the drawing layer's pixels to the screen.
fn to_screen(e: &Editor) -> Affine {
    e.drawing_layer_world(0).unwrap().then(e.view().to_screen())
}

/// A press through `points` (the layer's pixels).
fn drag(e: &mut Editor, points: &[(f32, f32)]) {
    let m = to_screen(e);
    let at = |&(x, y): &(f32, f32)| m.apply(Vec2::new(x, y));
    let mut it = points.iter();
    let first = it.next().unwrap();
    assert!(e.stroke_begin(at(first), 1.0));
    for p in it {
        e.stroke_to(at(p), 1.0);
    }
    e.stroke_end();
}

fn tap(e: &mut Editor, x: f32, y: f32) {
    drag(e, &[(x, y)]);
}

fn rig(e: &Editor) -> Bones {
    let host = e.rig_host().unwrap();
    e.rig_of_host(host).unwrap().0.clone()
}

fn keys_of(e: &Editor, id: &str) -> Vec<(i64, f32)> {
    let host = e.rig_host().unwrap();
    let keys = e.rig_of_host(host).unwrap().1;
    keys.channel(id)
        .map(|c| c.keys.iter().map(|k| (k.frame, c.float_at(k.frame).unwrap())).collect())
        .unwrap_or_default()
}

fn near(a: Vec2, x: f32, y: f32) -> bool {
    (a.x - x).abs() < 1e-3 && (a.y - y).abs() < 1e-3
}

/// B1 laid from (100, 100) to (200, 100).
fn one_bone() -> Editor {
    let mut e = rigged();
    drag(&mut e, &[(100.0, 100.0), (150.0, 100.0), (200.0, 100.0)]);
    e
}

#[test]
fn a_new_rig_picks_the_bone_tool_in_add_mode_and_the_page_offers_one_rig_a_layer() {
    let mut e = Editor::new(Project::new("t", 400, 300, 12));
    let offered = |e: &Editor| {
        e.effect_groups(false)
            .iter()
            .flat_map(|g| g.items.clone())
            .find(|i| i.kind == effects::BONES)
            .unwrap()
            .available
    };
    assert!(offered(&e));
    e.pick_bone_mode(BoneMode::Transform);
    assert_eq!(e.tool(), Tool::Brush);
    assert!(e.add_effect(false, effects::BONES));
    assert_eq!(e.tool(), Tool::Bone);
    assert_eq!(e.bone_mode(), BoneMode::Add);
    assert_eq!(e.bone_bar(), Some(BoneBar { pointer: false, add: true, transform: false }));
    // a second rig on the same layer is refused
    assert!(!offered(&e));
    assert!(!e.add_effect(false, effects::BONES));
    // the effect let go: the usual bar, the transform tool
    e.select_effect(None);
    assert_eq!(e.bone_bar(), None);
    assert_eq!(e.tool(), Tool::Pointer);
    // selected again; a usual tool picked lets it go
    let id = e.effects(false)[0].id;
    e.select_effect(Some(id));
    assert_eq!(e.tool(), Tool::Bone);
    e.pick_tool(Tool::Brush);
    assert_eq!(e.bone_bar(), None);
    // undoing the rig gives the bone tool up too
    e.select_effect(Some(id));
    assert!(e.undo());
    assert_eq!(e.tool(), Tool::Pointer);
}

#[test]
fn add_mode_lays_named_bones_at_rest_under_the_selected_one_snapping_to_its_tail() {
    let mut e = one_bone();
    let r = rig(&e);
    assert_eq!(r.bones.len(), 1);
    let b1 = &r.bones[0];
    assert_eq!((b1.name.as_str(), b1.parent), ("B1", -1));
    assert!(near(b1.position, 100.0, 100.0));
    assert!((b1.length - 100.0).abs() < 1e-3 && b1.rotation.abs() < 1e-6);
    assert_eq!(e.selected_bone(), Some(0));
    // starting 10 off B1's tail: on the tail, under B1, pointing down
    drag(&mut e, &[(206.0, 108.0), (230.0, 140.0), (200.0, 200.0)]);
    let b2 = rig(&e).bones[1].clone();
    assert_eq!((b2.name.as_str(), b2.parent), ("B2", 0));
    assert!(near(b2.position, 1.0, 0.0), "{:?}", b2.position);
    assert!((b2.rotation - FRAC_PI_2).abs() < 1e-5 && (b2.length - 100.0).abs() < 1e-3);
    // starting 15 off B2's tail: not snapped, still under the selected bone, in its frame
    drag(&mut e, &[(215.0, 200.0), (240.0, 230.0), (215.0, 260.0)]);
    let b3 = rig(&e).bones[2].clone();
    assert_eq!((b3.name.as_str(), b3.parent), ("B3", 1));
    assert!(near(b3.position, 1.0, -15.0), "{:?}", b3.position);
    // a tap lays nothing; each drag was one undo step
    tap(&mut e, 300.0, 50.0);
    assert_eq!(rig(&e).bones.len(), 3);
    for n in [2, 1, 0] {
        assert!(e.undo());
        assert_eq!(rig(&e).bones.len(), n);
    }
}

#[test]
fn taps_select_near_bones_open_the_selected_ones_menu_and_let_go_away_from_them() {
    let mut e = one_bone();
    tap(&mut e, 150.0, 160.0);
    assert_eq!(e.selected_bone(), None);
    tap(&mut e, 150.0, 130.0);
    assert_eq!(e.selected_bone(), Some(0));
    assert!(e.transform_menu().is_none());
    tap(&mut e, 150.0, 130.0);
    let m = e.transform_menu().unwrap();
    let labels: Vec<&str> = m.groups[0].iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, ["Disable Position Editing", "Enable Scale Editing", "Delete"]);
    assert_eq!(m.width, 250.0);
    let at = to_screen(&e).apply(Vec2::new(150.0, 130.0));
    assert!((m.x - at.x).abs() < 1e-3 && (m.y - at.y).abs() < 1e-3);
    // the switches flip and show in the menu
    assert!(e.transform_action(TransformAction::BoneScaleEditing));
    assert!(e.transform_menu().is_none());
    tap(&mut e, 150.0, 130.0);
    let m = e.transform_menu().unwrap();
    assert_eq!(m.groups[0][1].label, "Disable Scale Editing");
    // Delete: the bone gone, one undo step
    assert!(e.transform_action(TransformAction::BoneDelete));
    assert!(rig(&e).bones.is_empty());
    assert_eq!(e.selected_bone(), None);
    assert!(e.undo());
    assert_eq!(rig(&e).bones.len(), 1);
}

#[test]
fn transform_mode_moves_by_the_head_stretches_by_the_tail_and_turns_elsewhere_at_rest_with_effects_hidden() {
    let mut e = one_bone();
    e.pick_bone_mode(BoneMode::Transform);
    e.set_effects_enabled(false);
    let _ = e.take_notice();
    // the position spot a tenth in from the head: the head follows
    drag(&mut e, &[(112.0, 104.0), (130.0, 114.0), (142.0, 124.0)]);
    assert!(near(rig(&e).bones[0].position, 130.0, 120.0), "{:?}", rig(&e).bones[0].position);
    assert_eq!(e.take_notice().as_deref(), Some(REST_NOTICE));
    assert!(e.undo());
    // near the tail with scale editing off: the bone turns about its head as the point taken sweeps
    drag(&mut e, &[(188.0, 100.0), (150.0, 150.0), (100.0, 188.0)]);
    let b = rig(&e).bones[0].clone();
    assert!((b.rotation - FRAC_PI_2).abs() < 1e-4, "{}", b.rotation);
    assert!((b.length - 100.0).abs() < 1e-4);
    assert!(e.undo());
    // scale editing on: the tail stretches it
    e.bt.scale_editing = true;
    drag(&mut e, &[(188.0, 100.0), (210.0, 100.0), (238.0, 100.0)]);
    assert!((rig(&e).bones[0].length - 150.0).abs() < 1e-3);
    assert!(e.undo());
    // position editing off: the head's spot turns it instead
    e.bt.position_editing = false;
    drag(&mut e, &[(112.0, 104.0), (112.0, 130.0), (112.0, 160.0)]);
    assert!(near(rig(&e).bones[0].position, 100.0, 100.0));
    assert!(rig(&e).bones[0].rotation > 0.1);
    // nothing keyed at rest
    assert!(keys_of(&e, "brot,0").is_empty());
}

#[test]
fn with_effects_shown_drags_key_the_pose_in_and_out_of_keyframe_mode() {
    let mut e = one_bone();
    for _ in 0..9 {
        e.extend_drawing();
    }
    e.pick_bone_mode(BoneMode::Transform);
    e.set_keyframe_mode(true);
    e.go_to_frame(5);
    drag(&mut e, &[(188.0, 100.0), (150.0, 150.0), (100.0, 188.0)]);
    // a key at the frame and one on the drawing's first holding the rest turn; the rest kept
    let keys = keys_of(&e, "brot,0");
    assert_eq!(keys.iter().map(|k| k.0).collect::<Vec<_>>(), [0, 4]);
    assert!(keys[0].1.abs() < 1e-6 && (keys[1].1 - FRAC_PI_2).abs() < 1e-4);
    assert_eq!(rig(&e).bones[0].rotation, 0.0);
    // out of keyframe mode a keyed turn still keys (frame 8 holds the last key: pointing down)
    e.set_keyframe_mode(false);
    e.go_to_frame(8);
    drag(&mut e, &[(100.0, 188.0), (150.0, 150.0), (188.0, 100.0)]);
    let keys = keys_of(&e, "brot,0");
    assert_eq!(keys.iter().map(|k| k.0).collect::<Vec<_>>(), [0, 4, 7]);
    // back by the short way: rest, not a whole turn round from the key before
    assert!(keys[2].1.abs() < 1e-4, "{}", keys[2].1);
    // and so does an unkeyed length: a key at the frame, one on the first holding the rest length
    e.bt.scale_editing = true;
    drag(&mut e, &[(190.0, 100.0), (215.0, 100.0), (240.0, 100.0)]);
    let keys = keys_of(&e, "bs,0");
    assert_eq!(keys.iter().map(|k| k.0).collect::<Vec<_>>(), [0, 7]);
    assert!((keys[0].1 - 100.0).abs() < 1e-3 && (keys[1].1 - 150.0).abs() < 1e-2, "{keys:?}");
    assert!((rig(&e).bones[0].length - 100.0).abs() < 1e-4, "{}", rig(&e).bones[0].length);
}

#[test]
fn a_small_turn_across_the_half_turn_or_the_whole_turn_keys_near_the_turn_before_and_tweens_the_short_way() {
    // (head, tail, the drag near the tail, out past the tap's slop and back): pointing left a
    // little up, turned down past the half turn; pointing right a little down, turned up past no
    // turn
    let cases = [
        ((300.0, 100.0), (200.0, 96.0), [(212.0, 96.48), (212.0, 120.0), (212.0, 104.0)]),
        ((100.0, 100.0), (200.0, 104.0), [(188.0, 103.52), (188.0, 70.0), (188.0, 92.0)]),
    ];
    for (head, tail, path) in cases {
        let mut e = rigged();
        let mid = ((head.0 + tail.0) / 2.0, (head.1 + tail.1) / 2.0);
        drag(&mut e, &[head, mid, tail]);
        let rest = rig(&e).bones[0].rotation;
        for _ in 0..9 {
            e.extend_drawing();
        }
        e.pick_bone_mode(BoneMode::Transform);
        e.set_keyframe_mode(true);
        e.go_to_frame(5);
        drag(&mut e, &path);
        let keys = keys_of(&e, "brot,0");
        assert_eq!(keys.iter().map(|k| k.0).collect::<Vec<_>>(), [0, 4], "{keys:?}");
        assert_eq!(keys[0].1, rest);
        // a few degrees from the key before, either way round
        let turn = keys[1].1 - keys[0].1;
        assert!(turn.abs() > 0.03 && turn.abs() < 0.15, "{keys:?}");
        // the frames between turn the short way: within the two keys, pointing as they do
        let host = e.rig_host().unwrap();
        let (lo, hi) = (keys[0].1.min(keys[1].1), keys[0].1.max(keys[1].1));
        for f in 1..4 {
            let v = e.rig_of_host(host).unwrap().1.float_at("brot,0", f).unwrap();
            assert!((lo..=hi).contains(&v), "frame {f}: {v} not within {keys:?}");
        }
    }
}

#[test]
fn with_effects_shown_a_drag_poses_an_unkeyed_bone_out_of_keyframe_mode_and_bends_the_art() {
    let mut e = one_bone();
    for _ in 0..9 {
        e.extend_drawing();
    }
    e.pick_bone_mode(BoneMode::Transform);
    // keyframe mode off and Automatically Add Keyframes off: the drag keys all the same
    e.set_keyframe_mode(false);
    e.set_keyframe_settings(false, true);
    e.go_to_frame(5);
    let _ = e.take_notice();
    drag(&mut e, &[(188.0, 100.0), (150.0, 150.0), (100.0, 188.0)]);
    assert_ne!(e.take_notice().as_deref(), Some(REST_NOTICE));
    let keys = keys_of(&e, "brot,0");
    assert_eq!(keys.iter().map(|k| k.0).collect::<Vec<_>>(), [0, 4]);
    assert!(keys[0].1.abs() < 1e-6 && (keys[1].1 - FRAC_PI_2).abs() < 1e-4, "{keys:?}");
    // the rest pose stays: the pose at the frame turns from it, which bends what the bone pulls
    assert_eq!(rig(&e).bones[0].rotation, 0.0);
    let host = e.rig_host().unwrap();
    let pose = e.shown_pose(host).unwrap();
    assert!((pose.posed[0].rotation - FRAC_PI_2).abs() < 1e-4, "{:?}", pose.posed[0]);
    let pull = pose.skinning[0].unwrap();
    assert!(pull.apply(Vec2::new(200.0, 100.0)).distance(Vec2::new(100.0, 200.0)) < 1e-2);
    assert!(e.undo());
    assert!(keys_of(&e, "brot,0").is_empty());
    // the head moved by its spot keys x and y, the rest position kept
    drag(&mut e, &[(112.0, 104.0), (130.0, 114.0), (142.0, 124.0)]);
    let close = |got: Vec<(i64, f32)>, want: [(i64, f32); 2]| {
        got.len() == 2 && got.iter().zip(want).all(|(g, w)| g.0 == w.0 && (g.1 - w.1).abs() < 1e-3)
    };
    assert!(close(keys_of(&e, "bx,0"), [(0, 100.0), (4, 130.0)]), "{:?}", keys_of(&e, "bx,0"));
    assert!(close(keys_of(&e, "by,0"), [(0, 100.0), (4, 120.0)]), "{:?}", keys_of(&e, "by,0"));
    assert!(near(rig(&e).bones[0].position, 100.0, 100.0));
    // with effects hidden the same drag moves the rest pose and keys nothing
    assert!(e.undo());
    e.set_effects_enabled(false);
    drag(&mut e, &[(112.0, 104.0), (130.0, 114.0), (142.0, 124.0)]);
    assert!(near(rig(&e).bones[0].position, 130.0, 120.0));
    assert!(keys_of(&e, "bx,0").is_empty() && keys_of(&e, "by,0").is_empty());
    assert_eq!(e.take_notice().as_deref(), Some(REST_NOTICE));
}

#[test]
fn keyframe_mode_lists_the_selected_bones_rows_first_while_the_tool_is_in_hand() {
    let mut e = one_bone();
    for _ in 0..9 {
        e.extend_drawing();
    }
    e.set_keyframe_mode(true);
    let labels = |e: &Editor| e.key_rows().into_iter().map(|r| r.label).collect::<Vec<_>>();
    assert_eq!(
        labels(&e),
        ["Bone Position B1", "Bone Rotation B1", "Bone Length B1", "Position", "Rotation", "Scale", "Opacity"]
    );
    // Add Keyframe on Bone Length: the rest length at the frame and on the first
    e.go_to_frame(5);
    e.pick_key_row(Some(2));
    assert!(e.add_keyframe());
    assert_eq!(keys_of(&e, "bs,0"), [(0, 100.0), (4, 100.0)]);
    assert_eq!(e.key_rows()[2].keys, [1, 5]);
    // the layer has more keys: none stays selected
    assert!(e.key_rows()[2].picked.is_empty());
    // picked, eased, moved and deleted as the layer's own
    assert!(e.pick_key(2, 5));
    let bounce = tooncraft_engine::easing::Easing::new(tooncraft_engine::easing::EaseKind::Bounce);
    assert!(e.set_picked_easing(bounce.clone()));
    assert_eq!(e.picked_easing(), Some(bounce));
    assert!(e.move_picked_key(7));
    assert_eq!(e.key_rows()[2].keys, [1, 7]);
    assert!(e.delete_keyframe());
    assert_eq!(e.key_rows()[2].keys, [1]);
    // another tool: the layer's rows alone
    e.pick_tool(Tool::Pointer);
    assert_eq!(labels(&e), ["Position", "Rotation", "Scale", "Opacity"]);
}

#[test]
fn deleting_a_bone_takes_its_keys_and_moves_the_later_ones_down() {
    let mut e = one_bone();
    drag(&mut e, &[(200.0, 100.0), (230.0, 140.0), (200.0, 200.0)]);
    e.set_keyframe_mode(true);
    e.pick_bone_mode(BoneMode::Transform);
    // B2 turned: keyed on brot,1
    drag(&mut e, &[(200.0, 188.0), (230.0, 180.0), (288.0, 100.0)]);
    assert!(!keys_of(&e, "brot,1").is_empty());
    // B1 selected and deleted by its menu
    tap(&mut e, 150.0, 110.0);
    tap(&mut e, 150.0, 110.0);
    assert!(e.transform_action(TransformAction::BoneDelete));
    let r = rig(&e);
    assert_eq!(r.bones.len(), 1);
    assert_eq!((r.bones[0].name.as_str(), r.bones[0].parent), ("B2", -1));
    assert!(near(r.bones[0].position, 200.0, 100.0));
    assert!(keys_of(&e, "brot,1").is_empty() && !keys_of(&e, "brot,0").is_empty());
}

#[test]
fn an_undo_closes_a_bones_menu_which_never_deletes_the_bone_that_took_its_place() {
    // B1 and B2; B1 deleted by its menu, so B2 is the rig's first bone
    let mut e = one_bone();
    drag(&mut e, &[(200.0, 100.0), (230.0, 140.0), (200.0, 200.0)]);
    e.pick_bone_mode(BoneMode::Transform);
    tap(&mut e, 150.0, 110.0);
    tap(&mut e, 150.0, 110.0);
    assert!(e.transform_action(TransformAction::BoneDelete));
    assert_eq!(rig(&e).bones.len(), 1);
    // B2's menu open, the delete is undone: B1 is the first bone again
    tap(&mut e, 205.0, 150.0);
    tap(&mut e, 205.0, 150.0);
    assert!(e.transform_menu().is_some());
    assert!(e.undo());
    assert_eq!(rig(&e).bones.len(), 2);
    // the menu is closed, and its Delete takes no bone
    assert!(e.transform_menu().is_none());
    assert!(!e.transform_action(TransformAction::BoneDelete));
    let names: Vec<String> = rig(&e).bones.iter().map(|b| b.name.clone()).collect();
    assert_eq!(names, ["B1", "B2"]);
}

#[test]
fn the_gizmo_draws_kites_the_limits_and_the_spots() {
    // a kite's widest part: 6 % of its length out, 8 % along; held to 40, and nearer the head
    let k = kite(Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0)).unwrap();
    assert!(near(k[1], 8.0, 6.0) && near(k[2], 100.0, 0.0) && near(k[3], 8.0, -6.0));
    let k = kite(Vec2::new(0.0, 0.0), Vec2::new(1000.0, 0.0)).unwrap();
    assert!(near(k[1], 0.08 * 40.0 / 60.0 * 1000.0, 40.0), "{:?}", k[1]);
    assert!(kite(Vec2::ZERO, Vec2::ZERO).is_none());
    let mut e = one_bone();
    let g = e.bone_gizmo().unwrap();
    assert_eq!(g.bones.len(), 1);
    assert!(g.bones[0].selected && g.spots.is_empty() && g.limits.is_empty());
    assert_eq!((g.colour, g.selected_colour), (0xE3BA29, 0x4D9DBF));
    assert_eq!((g.line_width, g.spot), (1.5, 15.0));
    // transform mode: the position spot a tenth in from the head
    e.pick_bone_mode(BoneMode::Transform);
    let g = e.bone_gizmo().unwrap();
    let spot = to_screen(&e).apply(Vec2::new(110.0, 100.0));
    assert_eq!(g.spots.len(), 1);
    assert!((g.spots[0].x - spot.x).abs() < 1e-3 && (g.spots[0].y - spot.y).abs() < 1e-3);
    // rotation limits: two lines half the bone long at ±60°
    let host = e.rig_host().unwrap();
    e.edit_rig(host, |r, _| {
        r.bones[0].constraints.limits = Some((-FRAC_PI_3, FRAC_PI_3));
        true
    });
    let g = e.bone_gizmo().unwrap();
    assert_eq!(g.limits.len(), 2);
    let head = to_screen(&e).apply(Vec2::new(100.0, 100.0));
    let l = &g.limits[1];
    assert!((l.x0 - head.x).abs() < 1e-3);
    assert!((l.x1 - (head.x + 25.0)).abs() < 1e-3 && (l.y1 - (head.y + 50.0 * FRAC_PI_3.sin())).abs() < 1e-3);
    // another tool, or playing: nothing
    e.pick_tool(Tool::Pointer);
    assert!(e.bone_gizmo().is_none());
}

#[test]
fn the_transform_menu_offers_edit_bones_on_a_layer_with_bones() {
    let mut e = one_bone();
    e.bone_back();
    assert_eq!(e.tool(), Tool::Pointer);
    // something painted for the box to frame
    e.pick_tool(Tool::Brush);
    drag(&mut e, &[(100.0, 100.0), (150.0, 120.0), (200.0, 100.0)]);
    e.pick_tool(Tool::Pointer);
    e.xf.menu = true;
    let m = e.transform_menu().unwrap();
    assert!(m.groups.iter().flatten().any(|i| i.action == TransformAction::EditBones && i.label == "Edit Bones"));
    assert!(e.transform_action(TransformAction::EditBones));
    assert_eq!(e.tool(), Tool::Bone);
    assert!(e.bone_bar().is_some());
}

#[test]
fn a_rig_on_the_row_lays_bones_in_the_rows_space() {
    let mut e = Editor::new(Project::new("t", 400, 300, 12));
    e.set_viewport(Viewport { width: 500.0, height: 400.0, density: 1.0, insets: [0.0; 4] });
    assert!(e.add_effect(true, effects::BONES));
    assert_eq!(e.rig_host().map(|h| h.row), Some(true));
    let v = e.view().to_screen();
    let at = |x, y| v.apply(Vec2::new(x, y));
    assert!(e.stroke_begin(at(50.0, 60.0), 1.0));
    e.stroke_to(at(80.0, 60.0), 1.0);
    e.stroke_to(at(50.0, 120.0), 1.0);
    e.stroke_end();
    let list = e.effect_list(true).unwrap();
    let EffectKind::Bones(r) = &list[0].kind else { panic!() };
    assert!(near(r.bones[0].position, 50.0, 60.0));
    assert!((r.bones[0].rotation - FRAC_PI_2).abs() < 1e-5);
}

/// A rig with bones picked while the bone tool lays bones in add mode (which shows the layers
/// without their effects): the tool turns to its transform mode, so the pose shows, as an effect
/// picked shows the effects.
#[test]
fn a_rig_with_bones_picked_from_add_mode_turns_the_bone_tool_to_transform_mode() {
    let mut e = one_bone();
    let on_layer = e.effects(false)[0].id;
    assert_eq!(e.bone_mode(), BoneMode::Add);
    // a rig on the row (no bones: add mode)
    assert!(e.add_effect(true, effects::BONES));
    assert_eq!((e.tool(), e.bone_mode()), (Tool::Bone, BoneMode::Add));
    assert!(!e.effects_shown());
    // the layer's rig picked again
    e.select_effect(Some(on_layer));
    assert_eq!((e.tool(), e.bone_mode()), (Tool::Bone, BoneMode::Transform));
    assert!(e.effects_shown() && !e.tool_resting());
}

/// With the bone tool in hand the rig is the selected effect, so the delete key does what the right
/// bar's trash does: the rig goes whole (all its bones, the layer left as it was), one undo step
/// bringing it back.
#[test]
fn the_delete_key_takes_the_selected_rig_whole_as_the_trash_does() {
    let mut e = one_bone();
    drag(&mut e, &[(200.0, 100.0), (230.0, 140.0), (200.0, 200.0)]);
    assert_eq!(rig(&e).bones.len(), 2);
    let layers = e.current_drawing().map(|d| d.layers.len());
    assert!(crate::keys::run(&mut e, crate::keys::Shortcut::Delete, 0.0));
    assert!(e.effects(false).is_empty());
    assert_eq!(e.current_drawing().map(|d| d.layers.len()), layers);
    assert!(e.undo());
    let list = e.effect_list(false).unwrap();
    let EffectKind::Bones(r) = &list[0].kind else { panic!() };
    assert_eq!(r.bones.len(), 2);
}
