use std::sync::Arc;

use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::project::Project;
use tooncraft_engine::projfile::samples;

use super::{Entry, picked};
use crate::editor::multi::DropOn;
use crate::editor::reorder::LayerList;
use crate::editor::transform::TransformAction;
use crate::editor::{Editor, Tool, Viewport};
use crate::settings::Pref;
use crate::touch::{Phase, PointerEvent, PointerKind};
use crate::{Session, SettingsControl};

/// The rig's project file (see `samples::rig`) opened as a project file taken in from a download
/// opens, fitted to a 1000 × 800 screen, the transform tool in hand; `pixel_edits`: Automatic
/// Pixel Edit Mode Switching, on unless it is switched off (a pixel layer's pixels are then what
/// the tool moves).
fn opened_rig(pixel_edits: bool) -> Arc<Session> {
    let s = Session::new();
    s.open_project_file(samples::rig()).unwrap();
    s.set_viewport(1000.0, 800.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.fit();
    s.settings_toggle(SettingsControl::Pref { pref: Pref::PixelEditSwitching }, pixel_edits);
    s.tap_tool(Tool::Pointer);
    s
}

/// A finger's tap at canvas point `at`.
fn tap(s: &Session, at: (f32, f32)) {
    let m = s.view_map();
    let (x, y) = (m[0] * at.0 + m[2] * at.1 + m[4], m[1] * at.0 + m[3] * at.1 + m[5]);
    for phase in [Phase::Down, Phase::Up] {
        let kind = PointerKind::Mouse;
        s.pointer(PointerEvent {
            id: 1,
            phase,
            kind,
            x,
            y,
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    }
}

/// What the transform tool works on, by name: the selected row when it is a group of rows, else
/// the selected layer.
fn chosen(s: &Session) -> String {
    s.edit(|e| {
        let row = &e.clip().unwrap().layers[e.selected_layer()];
        if row.is_group() {
            return row.name.clone();
        }
        e.current_drawing().unwrap().layers[e.selected_drawing_layer()].name.clone()
    })
}

/// The transform menu's sections, by their items' labels (none while it is closed).
fn menu(s: &Session) -> Vec<Vec<String>> {
    s.transform_menu()
        .map(|m| m.groups.iter().map(|g| g.iter().map(|i| i.label.clone()).collect()).collect())
        .unwrap_or_default()
}

fn has_enter_group(menu: &[Vec<String>]) -> bool {
    menu.concat().iter().any(|l| l == "Enter Group")
}

/// A rig of groups taken in from a project file: a tap on one of its parts takes the whole rig,
/// whose menu offers Enter Group; that chooses the part at its bottom, and taps then pick parts at
/// that level (a group among them entered the same way). A tap off the rig leaves it, and a tap
/// on it again takes it whole. A group of rows the same.
#[test]
fn a_tap_on_an_imported_rig_takes_its_group_whose_menu_enters_it() {
    // as the app comes, and with pixel layers moved whole
    for pixel_edits in [true, false] {
        enters_the_rig(&opened_rig(pixel_edits));
    }
}

fn enters_the_rig(s: &Session) {
    assert_eq!(chosen(s), "Prop");
    // a tap on the hand: the rig, round all its parts
    tap(s, (75.0, 46.0));
    assert_eq!(chosen(s), "Rig");
    let g = s.transform_gizmo().unwrap();
    let m = s.view_map();
    let canvas = |p: crate::editor::transform::GizmoPoint| ((p.x - m[4]) / m[0], (p.y - m[5]) / m[3]);
    let (top_left, bottom_right) = (canvas(g.corners[0]), canvas(g.corners[2]));
    assert!((top_left.0 - 40.0).abs() < 0.01 && (top_left.1 - 26.0).abs() < 0.01, "{top_left:?}");
    assert!((bottom_right.0 - 78.0).abs() < 0.01 && (bottom_right.1 - 60.0).abs() < 0.01, "{bottom_right:?}");
    // a tap on its box: its menu, Enter Group last in a section of its own
    tap(s, (50.0, 50.0));
    let m = menu(s);
    assert_eq!(
        (m.first().unwrap(), m.last().unwrap()),
        (&vec!["Enable Pivot Editing".to_owned()], &vec!["Enter Group".to_owned()])
    );
    let steps = s.edit(|e| e.history.len());
    assert!(s.transform_action(TransformAction::EnterGroup));
    assert_eq!(chosen(s), "Body");
    assert_eq!(s.edit(|e| e.history.len()), steps);
    // inside the rig: a tap on the hand takes the arm, a group, entered the same way
    tap(s, (75.0, 46.0));
    assert_eq!(chosen(s), "Arm");
    tap(s, (66.0, 46.0));
    assert!(has_enter_group(&menu(s)));
    assert!(s.transform_action(TransformAction::EnterGroup));
    assert_eq!(chosen(s), "Upper Arm");
    // from inside the arm, a tap on the head takes it (right inside the rig, as the arm is)
    tap(s, (50.0, 30.0));
    assert_eq!(chosen(s), "Head");
    // the way out: a tap off the rig takes what is there; a tap on the rig takes it whole again
    tap(s, (160.0, 50.0));
    assert_eq!(chosen(s), "Prop");
    tap(s, (50.0, 50.0));
    assert_eq!(chosen(s), "Rig");
    // a group of rows: taken whole, entered at its bottom row, its rows then picked one by one
    tap(s, (115.0, 50.0));
    assert_eq!(chosen(s), "Walker");
    tap(s, (115.0, 50.0));
    assert_eq!(menu(s), [vec!["Enable Pivot Editing"], vec!["Duplicate"], vec!["Enter Group"]]);
    assert!(s.transform_action(TransformAction::EnterGroup));
    assert_eq!((chosen(s), s.edit(|e| e.selected_layer())), ("Legs".to_owned(), 2));
    tap(s, (115.0, 50.0));
    assert_eq!((chosen(s), s.edit(|e| e.selected_layer())), ("Torso".to_owned(), 1));
}

/// A 200 × 100 canvas shown 1:1 at the screen's top left, the transform tool in hand: a red
/// square at (120..140, 40..60) on the top layer, selected, and a black one at (40..60, 40..60)
/// in a group of layers made here under it.
fn group_made_here() -> Editor {
    let mut e = Editor::new(Project::new("t", 200, 100, 24));
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e.view = tooncraft_engine::view::View::from_affine(Affine::IDENTITY);
    let paint = |e: &mut Editor, x: i32, rgba: [u8; 4]| {
        let l = e.current_drawing_mut().and_then(|d| d.layers.get_mut(0)).unwrap();
        l.pixels.paste(x, 40, 20, 20, &rgba.repeat(400));
        l.settle_pivot();
    };
    paint(&mut e, 40, [0, 0, 0, 255]);
    assert!(e.add_drawing_layer());
    paint(&mut e, 120, [255, 0, 0, 255]);
    e.select_drawing_layer(1);
    assert!(e.add_layer_group());
    let d = e.current_drawing().unwrap();
    let (group, square) = (d.layers[1].id, d.layers[2].id);
    assert_eq!(e.move_entries(LayerList::DrawingLayers, &[square], DropOn::Into(group)), Ok(true));
    let d = e.current_drawing().unwrap();
    let shape: Vec<(usize, bool)> = d.layers.iter().map(|l| (l.depth, l.is_group())).collect();
    assert_eq!(shape, [(0, false), (0, true), (1, false)]);
    e.tap_tool(Tool::Pointer);
    e.set_transform_snapping(false);
    e.select_drawing_layer(0);
    e
}

fn tap_at(e: &mut Editor, x: f32, y: f32) {
    assert!(e.stroke_begin(Vec2::new(x, y), 1.0));
    e.stroke_end();
}

/// A group made here is taken and entered as an imported one is.
#[test]
fn a_tap_on_a_group_made_here_takes_the_group_too() {
    let mut e = group_made_here();
    tap_at(&mut e, 50.0, 50.0);
    assert_eq!(e.selected_drawing_layer(), 1);
    tap_at(&mut e, 50.0, 50.0);
    let m = e.transform_menu().unwrap();
    assert_eq!(m.groups.last().unwrap().iter().map(|i| i.action).collect::<Vec<_>>(), [TransformAction::EnterGroup]);
    assert!(e.transform_action(TransformAction::EnterGroup));
    assert_eq!(e.selected_drawing_layer(), 2);
    // out on the red square, and back on the group
    tap_at(&mut e, 130.0, 50.0);
    assert_eq!(e.selected_drawing_layer(), 0);
    tap_at(&mut e, 50.0, 50.0);
    assert_eq!(e.selected_drawing_layer(), 1);
}

/// The rule alone, on paths of entries (a row, groups and layers; `true` for a group).
#[test]
fn the_pick_goes_by_the_groups_the_layer_and_the_selection_share() {
    let row = (Entry::Row(0), false);
    let layer = |i: usize, group: bool| (Entry::Layer(0, 7, i), group);
    // Rig (1) holding Arm (2) holding Hand (3); Body (4) in Rig; Prop (5) beside Rig
    let hand = [row, layer(1, true), layer(2, true), layer(3, false)];
    let body = [row, layer(1, true), layer(4, false)];
    let prop = [row, layer(5, false)];
    let rig = [row, layer(1, true)];
    // nothing selected (a frame without a drawing): the layer itself
    assert_eq!(picked(None, &hand), Some(Entry::Layer(0, 7, 3)));
    // from beside the rig: the rig
    assert_eq!(picked(Some(&prop[..]), &hand), Some(Entry::Layer(0, 7, 1)));
    // the rig selected: it stays
    assert_eq!(picked(Some(&rig[..]), &hand), Some(Entry::Layer(0, 7, 1)));
    // from inside the rig: what the rig holds there (the arm), or the layer itself
    assert_eq!(picked(Some(&body[..]), &hand), Some(Entry::Layer(0, 7, 2)));
    assert_eq!(picked(Some(&hand[..]), &body), Some(Entry::Layer(0, 7, 4)));
    // from inside, out of the rig: what is there
    assert_eq!(picked(Some(&body[..]), &prop), Some(Entry::Layer(0, 7, 5)));
    // in another top row's drawing, or a group of rows: their outermost group
    let walker = (Entry::Row(1), true);
    let torso = [walker, (Entry::Row(2), false), (Entry::Layer(2, 9, 0), false)];
    assert_eq!(picked(Some(&body[..]), &torso), Some(Entry::Row(1)));
    let legs = [walker, (Entry::Row(3), false), (Entry::Layer(3, 8, 0), false)];
    assert_eq!(picked(Some(&legs[..]), &torso), Some(Entry::Layer(2, 9, 0)));
}
