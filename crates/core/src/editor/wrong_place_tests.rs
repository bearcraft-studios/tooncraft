//! Edits land on what the person has selected or holds, wherever its place in a list went meanwhile:
//! rows deleted above the selected one, the arrow keys, sliders dragged twice, keys held while the
//! drawing changes, a looped row's copy in the transform hierarchy.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;

use tooncraft_engine::easing::{EaseKind, Easing};
use tooncraft_engine::effects;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::groups::Group;
use tooncraft_engine::keyframes::{KeyValue, OPACITY, ROTATION};
use tooncraft_engine::project::{Clip, Id, Project};
use tooncraft_engine::projfile::EditState;

use super::hierarchy::HierarchyDrop;
use super::reorder::LayerList;
use super::select_tool::SelectionMode;
use super::{EffectControl, GridWindow, Tool};
use crate::editor::KeyMenuAction;
use crate::keys::{Shortcut, run};
use crate::{RowAction, Session, chrome};

const CELL: f32 = 40.0;
const WINDOW: GridWindow = GridWindow { left: 0.0, width: 800.0, height: 600.0 };

/// The app open on a 200 × 100 canvas with rows of the names given (top first), each holding
/// drawings of 5 frames from frame 1, 6 …, a 20 × 20 square at (40, 40) on each.
fn app(rows: &[(&str, u32)]) -> Arc<Session> {
    let mut p = Project::new("t", 200, 100, 24);
    let mut made = Vec::new();
    for &(name, drawings) in rows {
        let mut row = p.new_animation_layer(name);
        row.drawings = (0..drawings)
            .map(|k| {
                let mut d = p.new_drawing(1 + 5 * k, 5);
                d.layers[0].pixels.paste(40, 40, 20, 20, &[0, 0, 0, 255].repeat(20 * 20));
                d.layers[0].settle_pivot();
                d
            })
            .collect();
        made.push(row);
    }
    p.scenes[0].layers = made;
    let s = Session::new();
    s.with(|st| st.editor.open(p, &EditState::default()));
    s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.fit();
    s.edit(|e| {
        e.set_transform_snapping(false);
        e.set_pixel_edit_switching(false);
    });
    s
}

fn clip<T>(s: &Session, f: impl FnOnce(&Clip) -> T) -> T {
    s.edit(|e| f(e.clip().unwrap()))
}

fn selected(s: &Session) -> String {
    s.edit(|e| e.clip().unwrap().layers[e.layer].name.clone())
}

fn names(s: &Session) -> Vec<String> {
    clip(s, |c| c.layers.iter().map(|r| r.name.clone()).collect())
}

fn id_of(s: &Session, name: &str) -> Id {
    clip(s, |c| c.layers.iter().find(|r| r.name == name).unwrap().id)
}

fn arrow(s: &Session, k: Shortcut) -> bool {
    s.edit(|e| run(e, k, 0.0))
}

// ---- rows deleted ----

#[test]
fn a_row_deleted_above_the_selected_one_leaves_the_selection_on_its_row() {
    let s = app(&[("A", 1), ("B", 1), ("C", 1), ("D", 1)]);
    s.select_layer(2);
    assert!(s.row_action(0, RowAction::Delete));
    assert_eq!((names(&s), selected(&s)), (vec!["B".into(), "C".into(), "D".into()], "C".into()));
    // what comes next lands there
    s.set_layer_opacity(0.5);
    assert_eq!(clip(&s, |c| c.layers.iter().map(|r| r.opacity).collect::<Vec<_>>()), [1.0, 0.5, 1.0]);
    assert!(s.undo() && s.undo());
    assert_eq!((names(&s).len(), selected(&s)), (4, "C".into()));
    // one below: it stays too
    assert!(s.row_action(3, RowAction::Delete));
    assert_eq!(selected(&s), "C");
    // itself: the row now in its place, the last when it was the last
    assert!(s.row_action(1, RowAction::Delete));
    assert_eq!(selected(&s), "C");
    assert!(s.row_action(1, RowAction::Delete));
    assert_eq!((names(&s), selected(&s)), (vec!["A".into()], "A".into()));
}

#[test]
fn the_paper_stays_selected_when_a_row_goes() {
    let s = app(&[("A", 1), ("B", 1), ("C", 1)]);
    s.edit(|e| e.layer = 3);
    assert!(s.edit(|e| e.paper_selected()));
    assert!(s.edit(|e| e.delete_layer(0)));
    assert!(s.edit(|e| e.paper_selected()));
}

#[test]
fn a_selected_group_deleted_with_drawings_below_keeps_the_row_and_leaves_the_hierarchy() {
    let s = app(&[("G", 0), ("A", 1), ("B", 1), ("C", 2), ("D", 1)]);
    s.edit(|e| {
        let c = e.clip_mut().unwrap();
        c.layers[0].group = Some(Group::default());
        c.layers[1].depth = 1;
        c.settle_groups();
    });
    let (g, b) = (id_of(&s, "G"), id_of(&s, "B"));
    assert!(s.hierarchy_drop(g, HierarchyDrop::Root));
    assert!(s.hierarchy_drop(b, HierarchyDrop::Into { id: g }));
    s.select_layer(3);
    s.edit(|e| e.swipe_entry(LayerList::Rows, g));
    assert!(s.edit(|e| e.delete_chosen_drawings()));
    assert_eq!((names(&s), selected(&s)), (vec!["B".into(), "C".into(), "D".into()], "C".into()));
    assert!(clip(&s, |c| !c.hierarchy.contains(g) && !c.hierarchy.contains(b)));
}

// ---- the arrow keys ----

/// The first drawing's layer `k` of row 0: its place.
fn place(s: &Session, k: usize) -> Vec2 {
    clip(s, |c| c.layers[0].drawings[0].layers[k].transform.position)
}

#[test]
fn the_arrows_move_the_lifted_pixels_not_the_layer() {
    let s = app(&[("A", 1)]);
    s.edit(|e| {
        let at = |x: f32, y: f32| e.view().to_screen().apply(Vec2::new(x, y));
        let (a, b) = (at(30.0, 30.0), at(50.0, 70.0));
        e.tap_tool(Tool::Selection);
        e.set_selection_mode(SelectionMode::Rectangle);
        assert!(e.selection_begin(a));
        e.selection_to(b);
        e.selection_end();
        e.tap_tool(Tool::Pointer);
    });
    let was = place(&s, 0);
    assert!(arrow(&s, Shortcut::MoveRightFar) && arrow(&s, Shortcut::MoveDown));
    let lifted = s.edit(|e| {
        let l = e.sel.lift.as_ref().unwrap();
        l.transform.position - l.middle()
    });
    assert!((lifted - Vec2::new(10.0, 1.0)).length() < 1e-3, "{lifted:?}");
    assert_eq!(place(&s, 0), was);
    // dropped: the half inside the selection lies 10 further, the other half where it was
    s.edit(|e| e.drop_lift());
    let alpha = |x, y| clip(&s, |c| c.layers[0].drawings[0].layers[0].pixels.pixel(x, y)[3]);
    assert_eq!((alpha(42, 45), alpha(52, 45), alpha(55, 40)), (0, 255, 255));
}

#[test]
fn the_arrows_leave_locked_and_hidden_layers_and_rows() {
    let s = app(&[("A", 1)]);
    s.tap_tool(Tool::Pointer);
    let was = place(&s, 0);
    assert!(arrow(&s, Shortcut::MoveRight));
    assert_eq!(place(&s, 0), was + Vec2::new(1.0, 0.0));
    assert!(s.undo());
    let steps = s.edit(|e| e.undo_steps());
    for (k, set) in [
        |c: &mut Clip| c.layers[0].drawings[0].layers[0].locked = true,
        |c: &mut Clip| c.layers[0].drawings[0].layers[0].visible = false,
        |c: &mut Clip| c.layers[0].locked = true,
        |c: &mut Clip| c.layers[0].visible = false,
    ]
    .into_iter()
    .enumerate()
    {
        let before = clip(&s, Clone::clone);
        s.edit(|e| set(e.clip_mut().unwrap()));
        assert!(!arrow(&s, Shortcut::MoveRight), "{k}");
        assert_eq!((place(&s, 0), s.edit(|e| e.undo_steps())), (was, steps), "{k}");
        s.edit(|e| *e.clip_mut().unwrap() = before);
    }
}

#[test]
fn the_arrows_move_every_selected_layer_in_one_step() {
    let s = app(&[("A", 1)]);
    s.edit(|e| {
        assert!(e.duplicate_drawing_layer(0));
        let other = e.current_drawing().unwrap().layers[1].id;
        e.swipe_entry(LayerList::DrawingLayers, other);
        e.tap_tool(Tool::Pointer);
        assert!(e.transforms_several());
    });
    let (was, steps) = (place(&s, 0), s.edit(|e| e.undo_steps()));
    assert!(arrow(&s, Shortcut::MoveLeftFar) && arrow(&s, Shortcut::MoveLeft));
    for k in 0..2 {
        assert!((place(&s, k) - was - Vec2::new(-11.0, 0.0)).length() < 1e-3, "{k}: {:?}", place(&s, k));
    }
    assert_eq!(s.edit(|e| e.undo_steps()), steps + 2);
    assert!(s.undo() && s.undo());
    assert_eq!((place(&s, 0), place(&s, 1)), (was, was));
}

// ---- sliders ----

#[test]
fn a_slider_dragged_twice_is_undone_drag_by_drag() {
    let s = app(&[("A", 1)]);
    s.press_begins();
    for v in [0.9, 0.7, 0.5] {
        s.set_drawing_layer_opacity(v);
    }
    s.press_begins();
    for v in [0.4, 0.3] {
        s.set_drawing_layer_opacity(v);
    }
    assert!(s.undo());
    assert_eq!(s.drawing_layer_opacity(), Some(0.5));
    assert!(s.undo());
    assert_eq!(s.drawing_layer_opacity(), Some(1.0));
}

#[test]
fn two_numbers_of_one_effect_make_two_steps() {
    let s = app(&[("A", 1)]);
    assert!(s.add_effect(false, effects::DROP_SHADOW));
    let id = s.effect_card(false).unwrap().id;
    let steps = s.edit(|e| e.undo_steps());
    for (control, v) in [
        (EffectControl::OffsetX, 11.0),
        (EffectControl::OffsetX, 12.0),
        (EffectControl::OffsetY, 13.0),
        (EffectControl::OffsetY, 14.0),
    ] {
        assert!(s.set_effect_number(false, id, control, v));
    }
    assert_eq!(s.edit(|e| e.undo_steps()), steps + 2);
}

// ---- keys ----

/// One row of two drawings (frames 1 to 5 and 6 to 10), each layer keyed in opacity and rotation on
/// its first and third frames; keyframe mode on, frame 1.
fn keyed() -> Arc<Session> {
    keyed_rows(&[("A", 2)])
}

/// [`keyed`], with these rows.
fn keyed_rows(rows: &[(&str, u32)]) -> Arc<Session> {
    let s = app(rows);
    s.edit(|e| {
        for d in e.clip_mut().unwrap().layers.iter_mut().flat_map(|r| &mut r.drawings) {
            for ch in [OPACITY, ROTATION] {
                for f in [0, 2] {
                    let v = KeyValue::Float(0.5 + f as f32 / 10.0);
                    super::keys::key(&mut d.layers[0].keyframes, ch, f, v, &Easing::new(EaseKind::Linear), None);
                }
            }
        }
    });
    s.set_keyframe_mode(true);
    s.go_to_frame(1);
    s
}

/// Drawing `d`'s opacity keys' frames.
fn key_frames(s: &Session, d: usize) -> Vec<i64> {
    clip(s, |c| {
        let k = &c.layers[0].drawings[d].layers[0].keyframes;
        k.channel(OPACITY).unwrap().keys.iter().map(|k| k.frame).collect()
    })
}

fn row_at(s: &Session, label: &str) -> usize {
    s.key_rows().iter().position(|r| r.label == label).unwrap()
}

/// The middle of the opacity row's cell on scene frame `frame`.
fn cell(s: &Session, frame: u32) -> (f32, f32) {
    let line = s.key_rows()[row_at(s, "Opacity")].line;
    let y = chrome::TIMELINE_ROW + chrome::KEY_ROW * line as f32 + chrome::KEY_ROW / 2.0;
    (chrome::frame_x(frame, CELL, 0.0) + CELL / 2.0, y)
}

/// The opacity key on frame 3 held until it lifts and moved a frame on.
fn hold_a_key(s: &Session) {
    let (x, y) = cell(s, 3);
    s.grid_press(x, y, CELL, WINDOW, 1.0);
    s.grid_move(x + 1.0, y, 1.6);
    let (x, y) = cell(s, 4);
    s.grid_move(x, y, 1.7);
    assert_eq!(s.key_rows()[row_at(s, "Opacity")].keys, [1, 4]);
}

#[test]
fn a_key_held_while_another_drawing_is_reached_moves_nothing() {
    let s = keyed();
    // (let go on its own drawing it lands)
    hold_a_key(&s);
    s.grid_release(1.8);
    assert_eq!((key_frames(&s, 0), key_frames(&s, 1)), (vec![0, 3], vec![0, 2]));
    assert!(s.undo());
    // stepped on to the next drawing meanwhile, at once let go or moved on
    for moved in [false, true] {
        hold_a_key(&s);
        s.go_to_frame(7);
        assert_eq!(s.key_rows()[row_at(&s, "Opacity")].keys, [6, 8], "the other's keys stay put");
        if moved {
            let (x, y) = cell(&s, 5);
            s.grid_move(x, y, 1.8);
        }
        s.grid_release(1.9);
        assert_eq!((key_frames(&s, 0), key_frames(&s, 1)), (vec![0, 2], vec![0, 2]), "{moved}");
        s.go_to_frame(1);
    }
    // gone and back (the frames played round): the drag stays over
    hold_a_key(&s);
    s.go_to_frame(7);
    let _ = s.grid_view(1.75);
    s.go_to_frame(1);
    s.grid_release(1.9);
    assert_eq!(key_frames(&s, 0), [0, 2]);
}

#[test]
fn a_key_menu_open_while_another_row_is_selected_deletes_none_of_its_keys() {
    let s = keyed_rows(&[("A", 1), ("B", 1)]);
    for t in [1.0, 2.0] {
        let (x, y) = cell(&s, 3);
        s.grid_press(x, y, CELL, WINDOW, t);
        s.grid_release(t + 0.05);
    }
    assert!(!s.key_menu().is_empty());
    s.select_layer(1);
    s.key_menu_action(KeyMenuAction::Delete);
    let left = clip(&s, |c| {
        let k = &c.layers[1].drawings[0].layers[0].keyframes;
        k.channel(OPACITY).unwrap().keys.len()
    });
    assert_eq!(left, 2);
}

#[test]
fn easing_another_row_is_another_step() {
    let s = keyed();
    let steps = s.edit(|e| e.undo_steps());
    for (label, kind) in
        [("Opacity", EaseKind::Cubic), ("Opacity", EaseKind::Quadratic), ("Rotation", EaseKind::Quadratic)]
    {
        let row = row_at(&s, label);
        s.edit(|e| {
            e.set_picked_rows(Some(row), [row].into());
            assert!(e.set_picked_easing(Easing::new(kind)), "{label}");
        });
    }
    assert_eq!(s.edit(|e| e.undo_steps()), steps + 2);
}

// ---- Loop Drawings ----

#[test]
fn loop_drawings_on_part_of_a_row_keeps_the_copy_following_its_parent() {
    let s = app(&[("A", 3)]);
    assert!(s.edit(|e| e.add_transform_layer()));
    let (t, a) = (id_of(&s, "Transform"), id_of(&s, "A"));
    assert!(s.hierarchy_drop(t, HierarchyDrop::Root));
    assert!(s.hierarchy_drop(a, HierarchyDrop::Into { id: t }));
    let picked: Vec<Id> = clip(&s, |c| {
        let r = c.layers.iter().find(|r| r.id == a).unwrap();
        r.drawings.iter().take(2).map(|d| d.id).collect()
    });
    s.select_layer(1);
    s.go_to_frame(1);
    s.edit(|e| {
        e.secondary_drawings = vec![picked[1]];
        assert!(e.loop_drawings());
    });
    let copy = clip(&s, |c| c.layers.iter().find(|r| r.drawings.iter().any(|d| d.id == picked[0])).unwrap().id);
    assert_ne!(copy, a, "a copy of the row holds them");
    assert_eq!(clip(&s, |c| (c.hierarchy.parent_of(a), c.hierarchy.parent_of(copy))), (Some(t), Some(t)));
    // the parent moved: the looped drawings go along as the row's others do
    let origin = |row: Id, d: usize| {
        clip(&s, |c| {
            let r = c.layers.iter().find(|r| r.id == row).unwrap();
            let d = &r.drawings[d];
            r.world_of(&d.layers[0], d.start, 0, c.fps, true).apply(Vec2::ZERO)
        })
    };
    let (kept, looped) = (origin(a, 0), origin(copy, 0));
    s.edit(|e| {
        let c = e.clip_mut().unwrap();
        let row = c.layers.iter_mut().find(|r| r.id == t).unwrap();
        row.transform.position = row.transform.position + Vec2::new(30.0, 5.0);
        c.settle_groups();
    });
    assert_eq!((origin(a, 0) - kept, origin(copy, 0) - looped), (Vec2::new(30.0, 5.0), Vec2::new(30.0, 5.0)));
}
