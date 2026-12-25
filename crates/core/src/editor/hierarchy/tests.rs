use tooncraft_engine::effects;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::project::Project;

use super::*;
use crate::editor::camera::RowAddItem;
use crate::editor::transform::GizmoPoint;
use crate::editor::{Tool, Viewport};

/// An editor on a 200 × 100 canvas shown 1:1 at the screen's top left: "Layer 1" holding a drawing
/// over frames 1–10 whose layer is painted at (40..60, 40..60).
fn editor() -> Editor {
    let mut p = Project::new("h", 200, 100, 24);
    let mut d = p.new_drawing(1, 10);
    d.layers[0].pixels.paste(40, 40, 20, 20, &[255; 20 * 20 * 4]);
    p.scenes[0].layers[0].drawings = vec![d];
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e
}

/// Where the row named `name`'s first drawing's first layer puts its origin at the current frame.
fn origin(e: &Editor, name: &str) -> Vec2 {
    let c = e.clip().unwrap();
    let row = c.layers.iter().find(|r| r.name == name).unwrap();
    let d = &row.drawings[0];
    let local = i64::from(e.frame()) - i64::from(d.start);
    row.world_of(&d.layers[0], e.frame(), local, c.fps, true).apply(Vec2::ZERO)
}

fn id_of(e: &Editor, name: &str) -> u64 {
    e.clip().unwrap().layers.iter().find(|r| r.name == name).unwrap().id
}

fn names(rows: &[HierarchyRow]) -> Vec<(&str, u32)> {
    rows.iter().map(|r| (r.name.as_str(), r.depth)).collect()
}

#[test]
fn add_layers_transform_layer_puts_in_a_row_that_draws_nothing() {
    let mut e = editor();
    assert!(e.row_add_menu()[1].contains(&RowAddItem::TransformLayer));
    assert_eq!(crate::editor::camera::row_add_label(RowAddItem::TransformLayer), "Transform Layer");
    assert!(e.add_transform_layer());
    let c = e.clip().unwrap();
    let t = &c.layers[0];
    // "Transform" on top, selected, its box 0.4 of the 100-pixel side round the canvas's corner
    assert_eq!((t.name.as_str(), e.layer, t.drawings.len()), ("Transform", 0, 0));
    assert_eq!(t.transform_layer.map(|l| l.bounds), Some([-20.0, -20.0, 40.0, 40.0]));
    assert!(c.hierarchy.is_empty());
    // a second one: also "Transform"
    assert!(e.add_transform_layer());
    assert_eq!(e.clip().unwrap().layers[0].name, "Transform");
    // shown alone with its Effects and Transform cards; it takes Noise, Orient, Spin and Parallax
    assert!(e.camera_selected() && e.transform_layer_selected() && e.property_tabs().is_empty());
    assert!(!e.properties_blank());
    let kinds: Vec<i64> = e.effect_groups(true).iter().flat_map(|g| g.items.iter().map(|i| i.kind)).collect();
    let mut sorted = kinds.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, [effects::NOISE, effects::ORIENT, effects::SPIN, effects::PARALLAX]);
    // the timeline: one cell over the scene; its menu without fill reference, rasterizing or masks
    let row = e.timeline().rows.into_iter().find(|r| r.index == 0).unwrap();
    assert!(row.transform_layer && row.cells.is_empty() && (row.span_start, row.span_end) == (1, 0));
    assert_eq!(e.row_add_menu().len(), 2);
    // one undo step each
    assert!(e.undo() && e.undo());
    assert!(e.clip().unwrap().layers.iter().all(|r| !r.is_transform_layer()));
}

#[test]
fn the_transform_tool_frames_a_transform_layer_by_its_box_and_moves_it() {
    let mut e = editor();
    assert!(e.add_transform_layer());
    e.tap_tool(Tool::Pointer);
    // its box round the canvas's corner, where the view shows it
    let g = e.transform_gizmo().unwrap();
    let at = |x: f32, y: f32| {
        let p = e.view().to_screen().apply(Vec2::new(x, y));
        GizmoPoint { x: p.x, y: p.y }
    };
    assert_eq!((g.corners[0], g.corners[2]), (at(-20.0, -20.0), at(20.0, 20.0)));
    // hidden, it can still be moved
    e.clip_mut().unwrap().layers[0].visible = false;
    assert!(e.transform_gizmo().is_some());
}

#[test]
fn rows_dropped_into_the_tree_follow_their_parent_and_stay_where_they_show() {
    let mut e = editor();
    assert!(e.add_transform_layer());
    let (t, l) = (id_of(&e, "Transform"), id_of(&e, "Layer 1"));
    // the transform layer moved to (100, 50) first
    e.clip_mut().unwrap().layers[0].transform.position = Vec2::new(100.0, 50.0);
    let lists = e.hierarchy_lists();
    assert_eq!((names(&lists.all), lists.tree.len()), (vec![("Transform", 0), ("Layer 1", 0)], 0));
    // the empty tree: a root; the transform layer then the row on its middle: its child
    assert_eq!(e.hierarchy_drop_at(10.0), HierarchyDrop::Root);
    assert!(e.hierarchy_drop(t, HierarchyDrop::Root));
    assert_eq!(
        (e.hierarchy_drop_at(5.0), e.hierarchy_drop_at(30.0)),
        (HierarchyDrop::Above { id: t }, HierarchyDrop::Into { id: t })
    );
    assert_eq!(e.hierarchy_drop_at(60.0), HierarchyDrop::Root);
    assert_eq!(origin(&e, "Layer 1"), Vec2::ZERO);
    assert!(e.hierarchy_drop(l, HierarchyDrop::Into { id: t }));
    let lists = e.hierarchy_lists();
    assert_eq!((names(&lists.tree), lists.all.len()), (vec![("Transform", 0), ("Layer 1", 1)], 0));
    assert_eq!(lists.tree[1].indent, 12.0);
    // it didn't jump: its layer took (−100, −50) under the transform layer
    assert!(origin(&e, "Layer 1").length() < 1e-3, "{:?}", origin(&e, "Layer 1"));
    let layer = &e.clip().unwrap().layers[1].drawings[0].layers[0];
    assert!((layer.transform.position - Vec2::new(-100.0, -50.0)).length() < 1e-3);
    // now it follows: the transform layer 30 to the right takes it along
    e.clip_mut().unwrap().layers[0].transform.position.x += 30.0;
    e.clip_mut().unwrap().settle_groups();
    assert!((origin(&e, "Layer 1") - Vec2::new(30.0, 0.0)).length() < 1e-3);
    // a loop is refused: the transform layer under its own child
    assert!(!e.hierarchy_drop(t, HierarchyDrop::Into { id: l }));
    // dragged back to the first list: out with what is under it, both where they show
    let before = origin(&e, "Layer 1");
    assert!(e.hierarchy_drop(t, HierarchyDrop::Remove));
    assert!(e.clip().unwrap().hierarchy.is_empty());
    assert!((origin(&e, "Layer 1") - before).length() < 1e-3);
    // each drop one undo step
    assert!(e.undo());
    assert_eq!(names(&e.hierarchy_lists().tree), vec![("Transform", 0), ("Layer 1", 1)]);
}

#[test]
fn a_keyed_row_is_keyed_where_it_is_parented_and_siblings_drop_above() {
    use tooncraft_engine::easing::Easing;
    use tooncraft_engine::keyframes::{KeyValue, POINT, POSITION};
    let mut e = editor();
    assert!(e.add_transform_layer());
    assert!(e.add_transform_layer());
    let ids: Vec<u64> = e.clip().unwrap().layers.iter().map(|r| r.id).collect();
    let (t2, t1) = (ids[0], ids[1]);
    // the lower transform layer keyed across over frames 1–11, moved 50 down
    {
        let r = &mut e.clip_mut().unwrap().layers[1];
        r.transform.position = Vec2::new(0.0, 50.0);
        let c = r.keyframes.channel_mut(POSITION, POINT).unwrap();
        for (f, x) in [(0, 0.0), (10, 100.0)] {
            c.set(
                f,
                KeyValue::Point { at: Vec2::new(x, 50.0), inward: Vec2::ZERO, outward: Vec2::ZERO },
                &Easing::default(),
            );
        }
    }
    // the upper one moved 100 to the right
    e.clip_mut().unwrap().layers[0].transform.position = Vec2::new(100.0, 0.0);
    e.go_to_frame(6);
    assert!(e.hierarchy_drop(t2, HierarchyDrop::Root));
    // the keyed one dropped above it at frame 6: a key there keeps it in place
    assert!(e.hierarchy_drop(t1, HierarchyDrop::Above { id: t2 }));
    assert_eq!(e.clip().unwrap().hierarchy.roots, vec![t2, t1]);
    assert_eq!(names(&e.hierarchy_lists().tree).into_iter().map(|(_, d)| d).collect::<Vec<_>>(), vec![0, 0]);
    // now under the other one: it keeps its place (50, 50) at frame 6 with a key there (−50, 50)
    assert!(e.hierarchy_drop(t1, HierarchyDrop::Into { id: t2 }));
    let r = &e.clip().unwrap().layers[1];
    let keys = r.keyframes.channel(POSITION).map(|c| c.keys.iter().map(|k| k.frame).collect::<Vec<_>>());
    assert_eq!(keys, Some(vec![0, 5, 10]));
    let world = r.transform_layer_matrix_at(6, 24, true).apply(Vec2::ZERO);
    assert!((world - Vec2::new(50.0, 50.0)).length() < 1e-3, "{world:?}");
}

#[test]
fn a_transform_rows_cell_menu_opens_the_popover_and_its_row_menu_is_short() {
    let s = crate::Session::with_canvas(200, 100, 24);
    assert!(s.row_add(RowAddItem::TransformLayer));
    assert_eq!(s.row_cell_menu(0), Some("Edit Transform Hierarchy".to_owned()));
    assert_eq!(s.row_cell_menu(1), None);
    let menu: Vec<crate::RowAction> = s.row_menu(0).into_iter().flatten().collect();
    use crate::RowAction as A;
    assert_eq!(menu, [A::Rename, A::Lock, A::Copy, A::Duplicate, A::Delete]);
}

#[test]
fn a_tap_on_a_transform_rows_cell_picks_it_and_a_second_opens_its_menu() {
    let mut e = editor();
    assert!(e.add_transform_layer());
    e.select_layer(1);
    let fw = crate::chrome::FRAME_WIDTH;
    // the transform row is on top: its cell's frames along the grid's first row
    let at = |frame: u32| Vec2::new(crate::chrome::frame_x(frame, fw, 0.0) + 10.0, 10.0);
    // the first tap picks the row and the frame; the second there opens its own menu over the
    // current frame's column, at the row's top
    assert_eq!(e.grid_tap(at(4), fw), None);
    assert_eq!((e.selected_layer(), e.frame()), (0, 4));
    let menu = e.grid_tap(at(4), fw).unwrap();
    assert_eq!((menu.frame, menu.y, menu.cell_menu), (4, 0.0, Some(0)));
    // a tap on another frame of it only goes there; no empty frame's menu on it
    assert_eq!(e.grid_tap(at(7), fw), None);
    assert_eq!((e.selected_layer(), e.frame()), (0, 7));
    // a drawing's menu is still the drawing menu
    e.select_layer(1);
    assert_eq!(
        e.grid_tap(Vec2::new(crate::chrome::frame_x(7, fw, 0.0) + 10.0, 60.0), fw).map(|m| m.cell_menu),
        Some(None)
    );
}

#[test]
fn the_popovers_measures_and_colours_are_the_lists_and_themes() {
    use crate::chrome::{DARK, LIGHT};
    let z = crate::hierarchy_api::hierarchy_sizes();
    // held 0.2 s (not the other lists' 0.5) a row lifts as theirs do
    assert_eq!((z.hold, z.lift_scale, z.lift_seconds, z.hold_slop, z.drag_start), (0.2, 1.1, 0.2, 10.0, 4.0));
    // the tree's arrow and name fit its rows; the cell's pattern is a frame wide and a row tall
    assert!(z.arrow_x + z.arrow_box / 2.0 < z.tree_name_x && z.tree_name_x < z.width - z.all_width);
    assert_eq!((z.pattern_width, z.pattern_height), (crate::chrome::FRAME_WIDTH, z.row));
    // the rows: the foreground at 5 % over the popover (dark), the fourth background (light);
    // round them in the tree, the popover's ground (dark) or none (light: the tree's own)
    let over = |under: u32, ink: u32, a: f32| -> u32 {
        [16, 8, 0].iter().fold(0, |out, s| {
            let (u, i) = ((under >> s) & 0xFF, (ink >> s) & 0xFF);
            out | (((u as f32 + (i as f32 - u as f32) * a).round() as u32) << s)
        })
    };
    assert_eq!(DARK.hierarchy_row, over(DARK.background3, DARK.foreground, 0.05));
    assert_eq!(DARK.hierarchy_tree_ground, DARK.background3);
    assert_eq!((LIGHT.hierarchy_row, LIGHT.hierarchy_tree_ground), (LIGHT.background4, LIGHT.background2));
}

#[test]
fn a_long_name_ends_inside_its_row_in_either_list() {
    // a long name, as a picture imported under its file's name has
    let mut e = editor();
    let long = "Untitled6_20261210131402_with_more_after_it";
    assert!(e.rename_layer(0, long));
    assert!(e.add_transform_layer());
    assert!(e.add_transform_layer());
    let ids: Vec<u64> = e.clip().unwrap().layers.iter().map(|r| r.id).collect();
    let lists = e.hierarchy_lists();
    // the first list: the name 14 in from the row's left, its room ending 14 before its right
    let first = lists.all.iter().find(|r| r.name == long).unwrap();
    assert_eq!((first.name_left, first.name_room), (14.0, 150.0 - 14.0 - 14.0));
    // the tree: after the arrow, a row deeper in moved right by its indent, the room the less
    assert!(e.hierarchy_drop(ids[0], HierarchyDrop::Root));
    assert!(e.hierarchy_drop(ids[1], HierarchyDrop::Into { id: ids[0] }));
    assert!(e.hierarchy_drop(ids[2], HierarchyDrop::Into { id: ids[1] }));
    let tree = e.hierarchy_lists().tree;
    let rows: Vec<(u32, f32, f32)> = tree.iter().map(|r| (r.depth, r.name_left, r.name_room)).collect();
    assert_eq!(rows, [(0, 68.5, 167.5), (1, 80.5, 155.5), (2, 92.5, 143.5)]);
    assert_eq!(tree[2].name, long);
    // every name ends 14 before its list's right edge
    for r in &tree {
        assert_eq!(r.name_left + r.name_room + NAME_END, POPOVER_WIDTH - ALL_WIDTH);
    }
}

/// A scene of transform layer "T" (moved 50 across) over rows "A", "B" and "C" (each a drawing over
/// frames 1–10): A and B follow T, C follows A; row `selected` selected.
fn rig(selected: usize) -> (Editor, [u64; 4]) {
    let mut p = Project::new("h", 200, 100, 24);
    let mut t = p.new_transform_row((200, 100));
    t.transform.position = Vec2::new(50.0, 0.0);
    let mut rows = vec![t];
    for name in ["A", "B", "C"] {
        let mut r = p.new_animation_layer(name);
        r.drawings = vec![p.new_drawing(1, 10)];
        rows.push(r);
    }
    let ids = [rows[0].id, rows[1].id, rows[2].id, rows[3].id];
    let c = &mut p.scenes[0];
    c.layers = rows;
    c.hierarchy.add(ids[0], None, 0);
    c.hierarchy.add(ids[1], Some(ids[0]), 0);
    c.hierarchy.add(ids[2], Some(ids[0]), 1);
    c.hierarchy.add(ids[3], Some(ids[1]), 0);
    c.settle_groups();
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e.select_layer(selected);
    (e, ids)
}

fn hierarchy(e: &Editor) -> tooncraft_engine::hierarchy::Hierarchy {
    e.clip().unwrap().hierarchy.clone()
}

#[test]
fn a_row_dragged_in_the_tree_closes_its_place_and_the_rows_make_room_where_it_would_land() {
    use HierarchyList::Tree;
    let (e, [t, a, b, c]) = rig(1);
    // the tree as it shows: T, then B and A under it (the last child first), C under A
    let lists = e.hierarchy_lists();
    assert_eq!(lists.tree.iter().map(|r| r.id).collect::<Vec<_>>(), [t, b, a, c]);
    let drag = |y: f32, was: Option<HierarchyHover>| e.hierarchy_drag(a, Tree, Some(Tree), y, was);
    let tops = |v: &HierarchyDragView| v.tree_tops.clone();
    let (s, n) = (Some, None);
    // A held: its place closes, C riding along under it; on T's upper edge room opens above T
    let v = drag(5.0, None);
    assert_eq!((v.hover.drop, v.hover.gap), (Some(HierarchyDrop::Above { id: t }), Some(0)));
    assert_eq!(tops(&v), [s(50.0), s(100.0), n, n]);
    // on the rest of T or of B: under it, no room made
    assert_eq!(drag(30.0, None).hover.drop, Some(HierarchyDrop::Into { id: t }));
    assert_eq!(tops(&drag(30.0, None)), [s(0.0), s(50.0), n, n]);
    assert_eq!((drag(75.0, None).hover.drop, drag(75.0, None).hover.gap), (Some(HierarchyDrop::Into { id: b }), None));
    // on B's upper edge: room above B
    let above_b = drag(52.0, None);
    assert_eq!((above_b.hover.drop, above_b.hover.gap), (Some(HierarchyDrop::Above { id: b }), Some(1)));
    assert_eq!(tops(&above_b), [s(0.0), s(100.0), n, n]);
    // over the room made: it lands there still; below it, on B (moved down), under B
    assert_eq!(drag(60.0, Some(above_b.hover)).hover, above_b.hover);
    assert_eq!(drag(110.0, Some(above_b.hover)).hover.drop, Some(HierarchyDrop::Into { id: b }));
    // below the rows: a root, room after the last
    let root = drag(160.0, None);
    assert_eq!(
        (root.hover.drop, root.hover.gap, tops(&root)),
        (Some(HierarchyDrop::Root), Some(2), vec![s(0.0), s(50.0), n, n])
    );
    // over neither list: nowhere, nothing makes room; over the first list (empty) it leaves
    let away = e.hierarchy_drag(a, Tree, None, 0.0, Some(above_b.hover));
    assert_eq!((away.hover.drop, away.hover.list, tops(&away)), (None, None, vec![s(0.0), s(50.0), n, n]));
    let out = e.hierarchy_drag(a, Tree, Some(HierarchyList::All), 10.0, None);
    assert_eq!((out.hover.drop, out.hover.gap), (Some(HierarchyDrop::Remove), Some(0)));
    // let go on B: A goes under B with C still under it
    let mut e = e;
    assert!(e.hierarchy_drop(a, HierarchyDrop::Into { id: b }));
    let h = hierarchy(&e);
    assert_eq!((h.parent_of(a), h.parent_of(c)), (Some(b), Some(a)));
}

#[test]
fn a_row_dragged_from_the_first_list_opens_room_in_either_list_and_lands_only_in_the_tree() {
    use HierarchyList::{All, Tree};
    let (mut e, [t, ..]) = rig(1);
    assert!(e.add_transform_layer());
    assert!(e.add_transform_layer());
    let lists = e.hierarchy_lists();
    let (x, y) = (lists.all[0].id, lists.all[1].id);
    let (s, n) = (Some, None);
    // over the tree's first row's upper edge: room above it, the held row's place closed
    let v = e.hierarchy_drag(x, All, Some(Tree), 3.0, None);
    assert_eq!(v.hover.drop, Some(HierarchyDrop::Above { id: t }));
    assert_eq!((v.all_tops, v.tree_tops), (vec![n, s(0.0)], vec![s(50.0), s(100.0), s(150.0), s(200.0)]));
    // over the first list: room by the row under it (above its upper half, below its lower), but
    // let go there nothing changes
    let v = e.hierarchy_drag(x, All, Some(All), 10.0, None);
    assert_eq!((v.hover.drop, v.hover.gap, v.all_tops), (None, Some(0), vec![n, s(50.0)]));
    let v = e.hierarchy_drag(x, All, Some(All), 30.0, None);
    assert_eq!((v.hover.drop, v.hover.gap, v.all_tops), (None, Some(1), vec![n, s(0.0)]));
    // the other row dragged below the tree's rows: a root at the bottom, as it lands
    let v = e.hierarchy_drag(y, All, Some(Tree), 500.0, None);
    assert_eq!((v.hover.drop, v.hover.gap), (Some(HierarchyDrop::Root), Some(4)));
    assert!(e.hierarchy_drop(y, HierarchyDrop::Root));
    let tree: Vec<u64> = e.hierarchy_lists().tree.iter().map(|r| r.id).collect();
    assert_eq!(tree.last(), Some(&y));
}

#[test]
fn a_duplicate_follows_its_original_s_parent_and_a_lone_root_s_copy_stays_out() {
    let (mut e, [t, a, b, c]) = rig(1);
    assert!(e.duplicate_layer(1));
    let copy = e.clip().unwrap().layers[1].id;
    assert_ne!(copy, a);
    // at the end of T's list (on top in the popover), following T; C stays under A
    let h = hierarchy(&e);
    assert_eq!(h.children_of(t), [a, b, copy]);
    assert_eq!((h.children_of(a), h.roots.clone()), (&[c][..], vec![t]));
    assert_eq!(origin(&e, "A"), Vec2::new(50.0, 0.0));
    assert!(e.undo());
    // T duplicated alone: its copy isn't in the hierarchy
    e.select_layer(0);
    assert!(e.duplicate_layer(0));
    let t2 = e.clip().unwrap().layers[0].id;
    assert!(!hierarchy(&e).contains(t2) && hierarchy(&e).children_of(t) == [a, b]);
    // T and A duplicated together: A's copy follows T's copy, which becomes a root on top
    assert!(e.undo());
    e.select_layer(0);
    e.secondary_rows = vec![a];
    assert!(e.duplicate_chosen(crate::editor::LayerList::Rows, 0));
    let h = hierarchy(&e);
    let rows: Vec<u64> = e.clip().unwrap().layers.iter().map(|r| r.id).collect();
    let (t2, a2) = (rows[0], rows[2]);
    assert!(![t, a, b, c].contains(&t2) && ![t, a, b, c].contains(&a2), "{rows:?}");
    assert_eq!(h.children_of(t2), [a2]);
    assert_eq!(h.roots, [t, t2]);
    assert_eq!(h.children_of(t), [a, b]);
}

#[test]
fn pasted_rows_follow_the_parent_they_followed_when_the_scene_has_it() {
    let (mut e, [t, a, b, _]) = rig(1);
    assert!(e.copy_rows(1));
    assert!(e.paste_rows(false));
    let pasted = e.clip().unwrap().layers[1].id;
    assert_eq!(hierarchy(&e).children_of(t), [a, b, pasted]);
    // into another scene: no T there, so the copy follows nothing
    assert!(e.add_scene());
    assert!(e.paste_rows(false));
    assert!(hierarchy(&e).is_empty());
    // T and A copied as two rows: A's copy follows the T it followed, T's copy nothing
    let (mut e, [t, a, b, _]) = rig(0);
    e.secondary_rows = vec![a];
    assert!(e.copy_rows(0));
    assert!(e.paste_rows(false));
    let rows: Vec<u64> = e.clip().unwrap().layers.iter().map(|r| r.id).collect();
    let (t2, a2) = (rows[0], rows[1]);
    let h = hierarchy(&e);
    assert_eq!(h.children_of(t), [a, b, a2]);
    assert!(!h.contains(t2));
}

#[test]
fn a_deleted_row_takes_what_followed_it_out_of_the_hierarchy_in_one_step() {
    let (mut e, [t, a, b, c]) = rig(1);
    assert_eq!(origin(&e, "C"), Vec2::new(50.0, 0.0));
    assert!(e.delete_layer(1));
    let h = hierarchy(&e);
    // C followed A: out too, back where its own place puts it
    assert!(!h.contains(a) && !h.contains(c));
    assert_eq!(h.children_of(t), [b]);
    assert_eq!(origin(&e, "C"), Vec2::ZERO);
    assert!(e.undo());
    assert_eq!(hierarchy(&e).children_of(a), [c]);
    assert_eq!(origin(&e, "C"), Vec2::new(50.0, 0.0));
}

#[test]
fn create_symbol_puts_the_new_row_under_the_parent_its_rows_shared() {
    let (mut e, [t, a, b, c]) = rig(1);
    e.secondary_rows = vec![b];
    assert!(e.create_symbol_from_rows(1));
    let rows: Vec<(u64, String)> = e.clip().unwrap().layers.iter().map(|r| (r.id, r.name.clone())).collect();
    let made = rows.iter().find(|(id, _)| ![t, a, b, c].contains(id)).unwrap().0;
    let h = hierarchy(&e);
    // the new row under T, C (which followed A) under the new row; A and B gone from the scene's
    assert_eq!(h.children_of(t), [made]);
    assert_eq!(h.children_of(made), [c]);
    assert!(!h.contains(a) && !h.contains(b));
    assert_eq!(origin(&e, "C"), Vec2::new(50.0, 0.0));
    // the clip keeps the links among the rows it got (A's list, C kept out)
    let clip = &e.project.symbols.last().unwrap().clip;
    assert!(clip.hierarchy.roots.is_empty());
    assert_eq!(clip.hierarchy.children, vec![(a, vec![])]);
    // rows following different parents: the new row follows nothing and C drops out
    let (mut e, [_, a, b, c]) = rig(1);
    let mut t2 = e.project.new_transform_row((200, 100));
    t2.name = "T2".to_owned();
    let t2_id = t2.id;
    let scene = &mut e.project.scenes[0];
    scene.layers.push(t2);
    scene.hierarchy.remove_keeping_children(b);
    scene.hierarchy.add(t2_id, None, 1);
    scene.hierarchy.add(b, Some(t2_id), 0);
    e.secondary_rows = vec![b];
    assert!(e.create_symbol_from_rows(1));
    let h = hierarchy(&e);
    assert!(!h.contains(c) && !h.contains(a) && !h.contains(b));
    assert!(h.children.iter().all(|(_, kids)| kids.is_empty()));
}

/// Where the canvas puts frame `layers`' picture holding (`x`, `y`) of its own: the point through
/// its transform (none when no picture has paint there).
fn shown_at(e: &mut Editor, x: u32, y: u32) -> Option<Vec2> {
    let frame = e.render_frame();
    frame.layers.iter().flat_map(|l| l.leaves()).find(|l| l.pixels.pixel(x, y)[3] > 0).map(|l| {
        let [a, b, c, d, tx, ty] = l.transform;
        Vec2::new(a * x as f32 + c * y as f32 + tx, b * x as f32 + d * y as f32 + ty)
    })
}

/// The painted pixels of frame `frame` drawn as an export draws it, and their bounds.
fn painted(e: &Editor) -> (usize, [u32; 4]) {
    use tooncraft_engine::export::render::{Resampling, frame};
    let c = e.clip().unwrap();
    let rgba = frame(c, &e.project.file, e.frame(), (200, 100), 200, 100, Resampling::Standard, 4096);
    let (mut n, mut b) = (0, [u32::MAX, u32::MAX, 0, 0]);
    for (i, px) in rgba.as_chunks::<4>().0.iter().enumerate() {
        if px[3] > 128 && px[0] < 128 {
            let (x, y) = ((i % 200) as u32, (i / 200) as u32);
            n += 1;
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    (n, b)
}

#[test]
fn a_parent_dragged_with_the_transform_tool_takes_its_child_along_whole_during_the_drag_and_after() {
    // "Layer 1" (its square at 40..60) the parent of a row above it whose square is at 100..120
    let mut p = Project::new("h", 200, 100, 24);
    let black: Vec<u8> = [0, 0, 0, 255].repeat(20 * 20);
    let mut d = p.new_drawing(1, 10);
    d.layers[0].pixels.paste(40, 40, 20, 20, &black);
    d.layers[0].settle_pivot();
    p.scenes[0].layers[0].drawings = vec![d];
    let mut child = p.new_animation_layer("Child");
    let mut d = p.new_drawing(1, 10);
    d.layers[0].pixels.paste(100, 40, 20, 20, &black);
    d.layers[0].settle_pivot();
    child.drawings = vec![d];
    p.scenes[0].layers.insert(0, child);
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e.view = tooncraft_engine::view::View::from_affine(tooncraft_engine::geom::Affine::IDENTITY);
    let (parent, kid) = (id_of(&e, "Layer 1"), id_of(&e, "Child"));
    assert!(e.hierarchy_drop(parent, HierarchyDrop::Root));
    assert!(e.hierarchy_drop(kid, HierarchyDrop::Into { id: parent }));
    assert_eq!(painted(&e), (800, [40, 40, 119, 59]));
    // the parent picked and dragged 30 right and 10 down with the transform tool
    e.select_layer(1);
    e.tap_tool(Tool::Pointer);
    e.set_transform_snapping(false);
    assert!(e.stroke_begin(Vec2::new(50.0, 50.0), 1.0));
    e.stroke_to(Vec2::new(65.0, 55.0), 1.0);
    // half way: both squares half way on the canvas, whole
    assert_eq!(shown_at(&mut e, 40, 40), Some(Vec2::new(55.0, 45.0)));
    assert_eq!(shown_at(&mut e, 100, 40), Some(Vec2::new(115.0, 45.0)));
    assert_eq!(painted(&e), (800, [55, 45, 134, 64]));
    e.stroke_to(Vec2::new(80.0, 60.0), 1.0);
    e.stroke_end();
    // let go: both moved whole, nothing left where they were
    assert_eq!(shown_at(&mut e, 40, 40), Some(Vec2::new(70.0, 50.0)));
    assert_eq!(shown_at(&mut e, 100, 40), Some(Vec2::new(130.0, 50.0)));
    assert_eq!(painted(&e), (800, [70, 50, 149, 69]));
    // the next frame of the drawings too
    e.go_to_frame(5);
    assert_eq!(painted(&e), (800, [70, 50, 149, 69]));
}

/// Rows "P" (a black square at 40..60) and "C" (one at 100..120) over frames 1–10, C following P
/// in the hierarchy; the view the canvas's pixels.
fn pair() -> Editor {
    let mut p = Project::new("h", 200, 100, 24);
    let black: Vec<u8> = [0, 0, 0, 255].repeat(20 * 20);
    let mut d = p.new_drawing(1, 10);
    d.layers[0].pixels.paste(40, 40, 20, 20, &black);
    d.layers[0].settle_pivot();
    p.scenes[0].layers[0].drawings = vec![d];
    p.scenes[0].layers[0].name = "P".into();
    let mut child = p.new_animation_layer("C");
    let mut d = p.new_drawing(1, 10);
    d.layers[0].pixels.paste(100, 40, 20, 20, &black);
    d.layers[0].settle_pivot();
    child.drawings = vec![d];
    p.scenes[0].layers.insert(0, child);
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e.view = tooncraft_engine::view::View::from_affine(tooncraft_engine::geom::Affine::IDENTITY);
    let (parent, kid) = (id_of(&e, "P"), id_of(&e, "C"));
    assert!(e.hierarchy_drop(parent, HierarchyDrop::Root));
    assert!(e.hierarchy_drop(kid, HierarchyDrop::Into { id: parent }));
    e
}

/// A drag with the selected tool from `from` to `to` (screen points), through the middle.
fn drag(e: &mut Editor, from: (f32, f32), to: (f32, f32)) {
    assert!(e.stroke_begin(Vec2::new(from.0, from.1), 1.0));
    e.stroke_to(Vec2::new((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0), 1.0);
    e.stroke_to(Vec2::new(to.0, to.1), 1.0);
    e.stroke_end();
}

#[test]
fn a_parent_keyed_in_keyframe_mode_takes_its_child_along_between_its_keys() {
    let mut e = pair();
    e.set_keyframe_mode(true);
    e.select_layer(1);
    e.tap_tool(Tool::Pointer);
    e.set_transform_snapping(false);
    // P keyed 10 right on frame 1 and 50 right on frame 9
    e.go_to_frame(1);
    drag(&mut e, (50.0, 50.0), (60.0, 50.0));
    e.go_to_frame(9);
    drag(&mut e, (60.0, 50.0), (100.0, 50.0));
    let mut moves = Vec::new();
    for f in [1, 3, 5, 7, 9, 10] {
        e.go_to_frame(f);
        let p = shown_at(&mut e, 40, 40).unwrap() - Vec2::new(40.0, 40.0);
        let c = shown_at(&mut e, 100, 40).unwrap() - Vec2::new(100.0, 40.0);
        // the child moved as its parent did, on every frame between the keys too
        assert!((p - c).length() < 1e-3, "frame {f}: P moved {p:?}, C {c:?}");
        moves.push(p.x);
    }
    assert!((moves[0] - 10.0).abs() < 1e-3 && (moves[4] - 50.0).abs() < 1e-3, "{moves:?}");
    assert!(moves[1] > 10.5 && moves[3] < 49.5, "{moves:?}");
}

#[test]
fn a_child_under_a_turned_parent_follows_the_finger_when_dragged() {
    let mut e = pair();
    // P turned a quarter about its square's middle: C swings round with it
    e.clip_mut().unwrap().layers[1].drawings[0].layers[0].transform.rotation = std::f32::consts::FRAC_PI_2;
    e.clip_mut().unwrap().settle_groups();
    let was = shown_at(&mut e, 110, 50).unwrap();
    assert!((was - Vec2::new(50.0, 110.0)).length() < 1e-3, "{was:?}");
    // C dragged 30 right on the screen: its middle 30 right of where it was
    e.select_layer(0);
    e.tap_tool(Tool::Pointer);
    e.set_transform_snapping(false);
    drag(&mut e, (was.x, was.y), (was.x + 30.0, was.y));
    let now = shown_at(&mut e, 110, 50).unwrap();
    assert!((now - was - Vec2::new(30.0, 0.0)).length() < 1e-3, "{was:?} → {now:?}");
}

#[test]
fn a_group_of_layers_on_a_row_following_a_parent_is_boxed_where_it_shows() {
    // "Layer 1": a drawing holding group "G" with "A" (a square at 40..60) in it, following a
    // transform layer moved 50 right
    let mut p = Project::new("h", 200, 100, 24);
    let black: Vec<u8> = [0, 0, 0, 255].repeat(20 * 20);
    let mut d = p.new_drawing(1, 10);
    let mut g = p.new_layer_group("G");
    g.depth = 0;
    let mut a = p.new_drawing_layer("A");
    a.pixels.paste(40, 40, 20, 20, &black);
    a.settle_pivot();
    a.depth = 1;
    d.layers = vec![g, a];
    d.settle_groups();
    p.scenes[0].layers[0].drawings = vec![d];
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e.view = tooncraft_engine::view::View::from_affine(tooncraft_engine::geom::Affine::IDENTITY);
    assert!(e.add_transform_layer());
    let (t, l) = (id_of(&e, "Transform"), id_of(&e, "Layer 1"));
    assert!(e.hierarchy_drop(t, HierarchyDrop::Root));
    assert!(e.hierarchy_drop(l, HierarchyDrop::Into { id: t }));
    e.clip_mut().unwrap().layers[0].transform.position = Vec2::new(50.0, 0.0);
    e.clip_mut().unwrap().settle_groups();
    assert_eq!(painted(&e), (400, [90, 40, 109, 59]));
    // the transform tool's box round the group and round the layer in it: both where it shows
    e.select_layer(1);
    let mut boxes = Vec::new();
    for i in [0usize, 1] {
        e.select_drawing_layer(i);
        e.tap_tool(Tool::Pointer);
        let g = e.transform_gizmo().unwrap();
        boxes.push((g.corners[0], g.corners[2]));
        e.tap_tool(Tool::Brush);
    }
    let at = |x: f32, y: f32| GizmoPoint { x, y };
    assert_eq!(boxes, [(at(90.0, 40.0), at(110.0, 60.0)); 2]);
    // dragged 20 down, the group takes what is in it there
    e.select_drawing_layer(0);
    e.tap_tool(Tool::Pointer);
    e.set_transform_snapping(false);
    drag(&mut e, (100.0, 50.0), (100.0, 70.0));
    assert_eq!(painted(&e), (400, [90, 60, 109, 79]));
}

/// What each row follows is as its rows are now: settled again, the scene is the same.
fn assert_settled(e: &Editor, when: &str) {
    let now = e.clip().unwrap();
    let mut again = now.clone();
    again.settle_groups();
    for (a, b) in now.layers.iter().zip(&again.layers) {
        assert_eq!(a.followed, b.followed, "{}, {when}", a.name);
    }
    assert!(*now == again, "{when}");
}

/// Where the middles of [`pair`]'s two squares show at the current frame, P's first.
fn middles(e: &mut Editor) -> [Vec2; 2] {
    [shown_at(e, 50, 50).unwrap(), shown_at(e, 110, 50).unwrap()]
}

#[test]
fn rows_lengthened_by_their_grips_hold_the_pose_on_the_last_frame_and_a_drag_there_moves_one_part() {
    let mut e = pair();
    // P 20 right and turned: C swings round with it
    let l = &mut e.clip_mut().unwrap().layers[1].drawings[0].layers[0];
    l.transform.position.x += 20.0;
    l.transform.rotation = 0.5;
    e.clip_mut().unwrap().settle_groups();
    e.go_to_frame(10);
    let held = middles(&mut e);
    assert!((held[1] - Vec2::new(110.0, 50.0)).length() > 25.0, "{held:?}");
    // both drawings two frames longer, P's first
    for row in [1, 0] {
        e.select_layer(row);
        e.go_to_frame(10);
        assert!(e.retime_begin(true));
        for by in [1, 2] {
            e.retime_to(by);
            assert_settled(&e, "while its end grip is dragged");
        }
        e.retime_end();
        assert_settled(&e, "its end grip let go");
    }
    // the pose of frame 10 on the new frames too
    for f in [11, 12] {
        e.go_to_frame(f);
        assert_eq!(middles(&mut e), held, "frame {f}");
    }
    // C dragged on the last frame, plain and in keyframe mode: C moves as far as the finger, P stays
    e.select_layer(0);
    e.tap_tool(Tool::Pointer);
    e.set_transform_snapping(false);
    for keyed in [false, true] {
        e.set_keyframe_mode(keyed);
        let [_, c] = held;
        drag(&mut e, (c.x, c.y), (c.x + 10.0, c.y - 6.0));
        let [p2, c2] = middles(&mut e);
        assert_eq!(p2, held[0]);
        assert!((c2 - c - Vec2::new(10.0, -6.0)).length() < 1e-3, "{c:?} → {c2:?}");
        assert!(e.undo());
        assert_eq!(middles(&mut e), held);
        assert_settled(&e, "the drag undone");
    }
    // each step back and forth
    for _ in 0..2 {
        assert!(e.undo());
        assert_settled(&e, "undone");
    }
    for _ in 0..2 {
        assert!(e.redo());
        assert_settled(&e, "redone");
    }
}

#[test]
fn a_parent_starting_later_by_its_grip_takes_its_child_along_on_the_same_frames() {
    let mut e = pair();
    e.set_keyframe_mode(true);
    e.select_layer(1);
    e.tap_tool(Tool::Pointer);
    e.set_transform_snapping(false);
    // P keyed 10 right on frame 1 and 50 right on frame 9
    e.go_to_frame(1);
    drag(&mut e, (50.0, 50.0), (60.0, 50.0));
    e.go_to_frame(9);
    drag(&mut e, (60.0, 50.0), (100.0, 50.0));
    // its start two frames later: its keys come along, and C with them
    e.go_to_frame(1);
    assert!(e.retime_begin(false));
    e.retime_to(2);
    assert_settled(&e, "while its start grip is dragged");
    e.retime_end();
    assert_eq!(e.clip().unwrap().layers[1].drawings[0].start, 3);
    for f in 3..=10 {
        e.go_to_frame(f);
        let [p, c] = middles(&mut e);
        assert!((c - p - Vec2::new(60.0, 0.0)).length() < 1e-3, "frame {f}: P {p:?}, C {c:?}");
    }
    // the first frame, C dragged there: P stays, C goes with the finger
    e.go_to_frame(3);
    let [p, c] = middles(&mut e);
    e.select_layer(0);
    drag(&mut e, (c.x, c.y), (c.x, c.y + 12.0));
    let [p2, c2] = middles(&mut e);
    assert!(p2 == p && (c2 - c - Vec2::new(0.0, 12.0)).length() < 1e-3, "{c:?} → {c2:?}");
}

#[test]
fn a_drawing_made_by_a_stroke_is_followed_as_the_others_are() {
    let mut e = pair();
    e.select_layer(1);
    e.go_to_frame(14);
    assert!(e.current_drawing().is_none());
    e.tap_tool(Tool::Brush);
    assert!(e.stroke_begin(Vec2::new(20.0, 20.0), 1.0));
    e.stroke_to(Vec2::new(60.0, 20.0), 1.0);
    e.stroke_end();
    assert!(e.current_drawing().is_some());
    assert_settled(&e, "painted on an empty frame");
}

#[test]
fn a_group_of_rows_retimed_by_its_grips_takes_what_follows_a_row_in_it_along() {
    use tooncraft_engine::groups::Group;
    // G holding P; C, over it, follows P
    let mut e = pair();
    let mut g = e.project.new_row_group("G");
    g.group = Some(Group { start: Some(1), end: Some(10), ..Group::default() });
    let id = g.id;
    let clip = e.clip_mut().unwrap();
    clip.layers.insert(1, g);
    clip.layers[2].depth = 1;
    clip.settle_groups();
    e.select_layer(1);
    e.go_to_frame(2);
    assert!(e.retime_drawing_begin(id, false));
    e.retime_to(3);
    assert_eq!(e.clip().unwrap().layers[2].drawings[0].start, 4);
    assert_settled(&e, "while the group's start grip is dragged");
    e.retime_end();
    assert_settled(&e, "the group's start grip let go");
}

#[test]
fn settling_a_large_rig_is_no_wait_when_a_stroke_lifts() {
    use tooncraft_engine::easing::Easing;
    use tooncraft_engine::keyframes::{FLOAT, KeyValue, ROTATION};
    // 350 rows of two drawings, each of three layers with ten keys, each row following another (up
    // to eight in a chain)
    let mut p = Project::new("h", 200, 100, 24);
    let rows: Vec<_> = (0..350)
        .map(|k| {
            let mut row = p.new_animation_layer(&format!("R{k}"));
            row.drawings = [1, 11].map(|start| p.new_drawing(start, 10)).into();
            for d in &mut row.drawings {
                d.layers = (0..3).map(|_| p.new_drawing_layer("L")).collect();
                for l in &mut d.layers {
                    let turn = l.keyframes.channel_mut(ROTATION, FLOAT).unwrap();
                    (0..10).for_each(|f| turn.set(f, KeyValue::Float(f as f32), &Easing::default()));
                }
            }
            row
        })
        .collect();
    let ids: Vec<u64> = rows.iter().map(|r| r.id).collect();
    let clip = &mut p.scenes[0];
    clip.layers = rows;
    for (k, id) in ids.iter().enumerate() {
        clip.hierarchy.add(*id, (k > 0).then(|| ids[(k - 1) / 2]), 0);
    }
    let took = (0..5).map(|_| {
        let began = std::time::Instant::now();
        clip.settle_groups();
        began.elapsed()
    });
    let took = took.min().unwrap();
    println!("350 rows settled in {:.1} ms", took.as_secs_f64() * 1e3);
    assert_eq!(clip.layers[349].followed.as_ref().map(|f| f.links.len()), Some(8));
    assert!(took < std::time::Duration::from_millis(60), "{took:?}");
}
