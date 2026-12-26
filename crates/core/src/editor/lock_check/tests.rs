use tooncraft_engine::brush::BrushMode;
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::effects;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::project::{DrawingLayer, Project};
use tooncraft_engine::text::TextArt;

use crate::editor::reorder::LayerList;
use crate::editor::{Editor, Refused, SelectionAction, Tool, Viewport};
use crate::keys::{self, Shortcut};
use crate::touch::{Phase, PointerEvent, PointerKind, Touches};
use crate::{DrawingAction, LayerAction, RowAction, Session};

const PAINTING: [Tool; 4] = [Tool::Brush, Tool::Eraser, Tool::Smudge, Tool::Fill];

/// One row "Layer 1" with one drawing of one pixel layer, painted on (so that a rubber, the smudge
/// and Clear have something).
fn editor() -> Editor {
    let mut e = Editor::new(Project::new("t", 200, 100, 24));
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    let at = e.view().to_screen();
    assert!(e.stroke_begin(at.apply(Vec2::new(20.0, 50.0)), 1.0));
    e.stroke_to(at.apply(Vec2::new(180.0, 50.0)), 1.0);
    e.stroke_end();
    // (a fill on the line shows)
    e.set_colour(Rgba::new(1.0, 0.0, 0.0, 1.0));
    e
}

/// The same with the one drawing's layers those `f` makes (top first), the first of them selected.
fn with_layers(f: impl FnOnce(&mut Project) -> Vec<DrawingLayer>) -> Editor {
    let mut e = editor();
    let layers = f(&mut e.project);
    let d = e.project.scenes[0].layers[0].drawings.first_mut().unwrap();
    d.layers = layers;
    d.settle_groups();
    e.drawing_layer = 0;
    e
}

fn ev(id: u64, phase: Phase, kind: PointerKind, x: f32, y: f32, time: f64) -> PointerEvent {
    PointerEvent { id, phase, kind, x, y, pressure: 1.0, radius: 0.0, tilt: 0.0, orientation: 0.0, time }
}

/// A stroke of the `kind` of pointer across the canvas, from time `t0`.
fn stroke(t: &mut Touches, e: &mut Editor, kind: PointerKind, t0: f64) {
    t.handle(e, ev(9, Phase::Down, kind, 100.0, 100.0, t0));
    t.handle(e, ev(9, Phase::Move, kind, 130.0, 100.0, t0 + 0.05));
    t.handle(e, ev(9, Phase::Move, kind, 160.0, 110.0, t0 + 0.1));
    t.handle(e, ev(9, Phase::Up, kind, 170.0, 110.0, t0 + 0.12));
}

fn pen(e: &mut Editor) {
    stroke(&mut Touches::default(), e, PointerKind::Pen, 0.0);
}

fn why(e: &Editor) -> Option<Refused> {
    e.locked_prompt().map(|(_, _, why)| why)
}

/// The rows as they are (what a refused press must leave alone).
fn rows(e: &Editor) -> Vec<tooncraft_engine::project::AnimationLayer> {
    e.clip().unwrap().layers.clone()
}

#[test]
fn painting_on_a_locked_or_hidden_layer_or_row_asks_and_paints_only_when_drawn_again() {
    // what is switched, what the alert names and why
    type Switch = fn(&mut Editor, bool) -> bool;
    let cases: [(Switch, &str, Refused); 4] = [
        (|e, on| e.set_drawing_layer_locked(0, on), "Pixel Layer", Refused::Locked),
        (|e, on| e.set_drawing_layer_visible(0, !on), "Pixel Layer", Refused::Hidden),
        (|e, on| e.set_layer_locked(0, on), "Animation Layer", Refused::Locked),
        (|e, on| e.set_layer_visible(0, !on), "Animation Layer", Refused::Hidden),
    ];
    for tool in PAINTING {
        for kind in [PointerKind::Pen, PointerKind::Mouse, PointerKind::Touch] {
            for (switch, layer, reason) in cases {
                let what = format!("{tool:?} by {kind:?}: {layer} {reason:?}");
                let mut e = editor();
                e.pick_tool(tool);
                assert!(switch(&mut e, true), "{what}");
                let (before, mut t) = (rows(&e), Touches::default());
                stroke(&mut t, &mut e, kind, 0.0);
                let asked = e.locked_prompt();
                assert_eq!(asked.map(|(_, k, w)| (k, w)), Some((layer, reason)), "{what}");
                assert!(rows(&e) == before, "{what}: something was painted");
                // left as it is: asked again at the next press
                assert!(!e.answer_locked_prompt(false) && rows(&e) == before, "{what}");
                stroke(&mut t, &mut e, kind, 1.0);
                assert_eq!(why(&e), Some(reason), "{what}");
                // unlocked (or shown): the stroke isn't made by itself, the next one is
                assert!(e.answer_locked_prompt(true), "{what}");
                assert_eq!(why(&e), None, "{what}");
                let mut free = editor();
                assert!(switch(&mut free, true) && switch(&mut free, false));
                let layers = |e: &Editor| e.current_drawing().unwrap().layers.clone();
                assert!(layers(&e)[0].pixels == layers(&free)[0].pixels, "{what}: painted by itself");
                let open = rows(&e);
                stroke(&mut t, &mut e, kind, 2.0);
                assert_eq!(why(&e), None, "{what}");
                assert!(rows(&e) != open, "{what}: nothing painted once it could be");
            }
        }
    }
}

#[test]
fn a_layer_in_a_locked_or_hidden_group_is_painted_on_without_a_word() {
    for lock in [true, false] {
        let mut e = with_layers(|p| {
            let mut child = p.new_drawing_layer("Ink");
            child.depth = 1;
            vec![p.new_layer_group("Group"), child]
        });
        assert!(if lock { e.set_drawing_layer_locked(0, true) } else { e.set_drawing_layer_visible(0, false) });
        e.select_drawing_layer(1);
        assert_eq!(e.selected_drawing_layer(), 1);
        pen(&mut e);
        assert_eq!(why(&e), None);
        assert!(!e.current_drawing().unwrap().layers[1].pixels.is_clear());
    }
}

#[test]
fn a_brush_that_makes_its_own_layer_isnt_stopped_by_the_one_selected() {
    // a pixel brush on a locked text or vector layer paints on a new layer above it
    for text in [true, false] {
        let mut e = with_layers(|p| {
            vec![if text { p.new_text_layer("Words", TextArt::default()) } else { p.new_vector_layer("Lines") }]
        });
        assert_eq!(e.brush().mode, BrushMode::Pixel);
        assert!(e.set_drawing_layer_locked(0, true));
        pen(&mut e);
        assert_eq!(why(&e), None);
        let d = e.current_drawing().unwrap();
        assert_eq!((d.layers.len(), d.layers[0].pixels.is_clear(), d.layers[1].locked), (2, false, true));
        // the row's lock holds all the same
        assert!(e.set_layer_locked(0, true));
        e.select_drawing_layer(1);
        pen(&mut e);
        assert_eq!(why(&e), Some(Refused::Locked));
        assert_eq!(e.current_drawing().unwrap().layers.len(), 2);
    }
}

#[test]
fn the_smudge_offers_to_rasterize_what_it_cant_smear() {
    let mut e = with_layers(|p| vec![p.new_text_layer("Words", TextArt::default())]);
    e.pick_tool(Tool::Smudge);
    pen(&mut e);
    assert_eq!(e.locked_prompt(), Some(("Words".to_owned(), "Text Layer", Refused::NeedsPixels)));
    assert!(!e.answer_locked_prompt(false));
    assert!(e.current_drawing().unwrap().layers[0].is_text());
    pen(&mut e);
    assert!(e.answer_locked_prompt(true));
    assert!(e.current_drawing().unwrap().layers[0].is_pixel());
    pen(&mut e);
    assert_eq!(why(&e), None);
    // the eraser has nothing to say on a text
    let mut e = with_layers(|p| vec![p.new_text_layer("Words", TextArt::default())]);
    e.pick_tool(Tool::Eraser);
    pen(&mut e);
    assert_eq!(why(&e), None);
}

#[test]
fn painting_on_the_background_offers_the_layer_above_it_or_a_new_one() {
    for tool in PAINTING {
        let mut e = editor();
        e.pick_tool(tool);
        e.select_paper();
        let before = rows(&e);
        pen(&mut e);
        assert_eq!(e.locked_prompt(), Some(("Background".to_owned(), "Animation Layer", Refused::Paper)), "{tool:?}");
        assert_eq!(e.row_offered(), Some("Layer 1"));
        assert!(!e.answer_locked_prompt(false) && e.paper_selected());
        pen(&mut e);
        assert!(e.answer_locked_prompt(true));
        assert_eq!((e.paper_selected(), e.selected_layer()), (false, 0));
        assert!(rows(&e) == before, "{tool:?}");
        pen(&mut e);
        assert_eq!(why(&e), None);
        assert!(rows(&e) != before, "{tool:?}");
    }
    // the nearest row that can be drawn on; none: a new one
    let mut e = editor();
    assert!(e.add_layer() && e.add_layer());
    let bottom = rows(&e).len() - 1;
    assert!(e.set_layer_locked(bottom, true));
    e.select_paper();
    let name = rows(&e)[bottom - 1].name.clone();
    assert_eq!(e.row_offered(), Some(name.as_str()));
    for k in 0..bottom {
        assert!(e.set_layer_visible(k, false));
    }
    e.select_paper();
    assert_eq!(e.row_offered(), None);
    pen(&mut e);
    assert!(e.answer_locked_prompt(true));
    assert_eq!(rows(&e).len(), bottom + 2);
    assert!(!e.paper_selected());
    pen(&mut e);
    assert_eq!(why(&e), None);
    assert!(rows(&e)[e.selected_layer()].drawings.iter().any(|d| !d.is_clear()));
}

#[test]
fn a_locked_background_asks_to_be_unlocked_first() {
    let mut e = editor();
    assert!(e.set_paper_locked(true));
    e.select_paper();
    pen(&mut e);
    assert_eq!(e.locked_prompt(), Some(("Background".to_owned(), "Animation Layer", Refused::Locked)));
    assert!(e.answer_locked_prompt(true));
    assert!(!e.clip().unwrap().paper.locked && e.paper_selected());
}

#[test]
fn a_press_asks_once_and_a_held_one_takes_up_no_pipette() {
    let mut e = editor();
    assert!(e.set_drawing_layer_locked(0, true));
    let mut t = Touches::default();
    t.settings.pipette_pen = true;
    t.handle(&mut e, ev(1, Phase::Down, PointerKind::Pen, 100.0, 100.0, 0.0));
    assert_eq!(why(&e), Some(Refused::Locked));
    e.answer_locked_prompt(false);
    // the same press going on, held and lifted: nothing more
    t.handle(&mut e, ev(1, Phase::Move, PointerKind::Pen, 100.5, 100.0, 0.2));
    assert_eq!(t.due(), None);
    assert!(!t.tick(&mut e, 2.0));
    t.handle(&mut e, ev(1, Phase::Move, PointerKind::Pen, 180.0, 120.0, 2.1));
    t.handle(&mut e, ev(1, Phase::Up, PointerKind::Pen, 180.0, 120.0, 2.2));
    assert_eq!(why(&e), None);
    // a finger held still is the pipette's, not the alert's
    t.handle(&mut e, ev(2, Phase::Down, PointerKind::Touch, 100.0, 100.0, 3.0));
    assert!(t.tick(&mut e, 3.5));
    t.handle(&mut e, ev(2, Phase::Up, PointerKind::Touch, 100.0, 100.0, 3.6));
    assert_eq!(why(&e), None);
}

/// A finger held still took the pipette up, and a key put the brush back before it lifted: it asks
/// nothing (its press was the pipette's, whatever is in hand as it ends).
#[test]
fn a_finger_that_took_the_pipette_up_asks_nothing_whatever_tool_it_lifts_with() {
    let mut e = editor();
    assert!(e.set_drawing_layer_locked(0, true));
    let mut t = Touches::default();
    t.handle(&mut e, ev(1, Phase::Down, PointerKind::Touch, 100.0, 100.0, 0.0));
    assert!(t.tick(&mut e, 0.5));
    assert_eq!(e.tool(), Tool::Pipette);
    keys::press(&mut e, Shortcut::Tool { tool: Tool::Brush }, 0.6);
    assert_eq!(e.tool(), Tool::Brush);
    t.handle(&mut e, ev(1, Phase::Up, PointerKind::Touch, 100.0, 100.0, 0.7));
    assert_eq!(why(&e), None);
    // the next press asks as ever
    stroke(&mut t, &mut e, PointerKind::Touch, 1.0);
    assert_eq!(why(&e), Some(Refused::Locked));
}

#[test]
fn fingers_turning_the_canvas_or_tapping_never_ask() {
    let touch = PointerKind::Touch;
    let tools = [PAINTING.as_slice(), &[Tool::Path, Tool::Text]].concat();
    for tool in tools {
        for (second, last) in [(0.05, 0.1), (0.05, 0.6), (0.5, 1.0)] {
            let mut e = editor();
            e.pick_tool(tool);
            assert!(e.set_layer_locked(0, true));
            e.locked_prompt = None;
            let mut t = Touches::default();
            t.settings.pipette_finger = false;
            t.handle(&mut e, ev(1, Phase::Down, touch, 100.0, 100.0, 0.0));
            t.handle(&mut e, ev(1, Phase::Move, touch, 102.0, 100.0, second - 0.01));
            assert_eq!(why(&e), None, "{tool:?}: asked while the finger was down");
            t.handle(&mut e, ev(2, Phase::Down, touch, 200.0, 100.0, second));
            t.handle(&mut e, ev(2, Phase::Move, touch, 230.0, 130.0, second + 0.02));
            assert_eq!(why(&e), None, "{tool:?}");
            t.handle(&mut e, ev(1, Phase::Up, touch, 102.0, 100.0, last));
            t.handle(&mut e, ev(2, Phase::Move, touch, 235.0, 130.0, last + 0.1));
            t.handle(&mut e, ev(2, Phase::Up, touch, 235.0, 130.0, last + 0.2));
            assert_eq!(why(&e), None, "{tool:?}: asked by the fingers of a gesture");
        }
        // called off by the system: a palm
        let mut e = editor();
        e.pick_tool(tool);
        assert!(e.set_layer_locked(0, true));
        let mut t = Touches::default();
        t.handle(&mut e, ev(1, Phase::Down, touch, 100.0, 100.0, 0.0));
        t.handle(&mut e, ev(1, Phase::Cancel, touch, 100.0, 100.0, 0.1));
        assert_eq!(why(&e), None, "{tool:?}: asked for a touch called off");
    }
}

#[test]
fn a_palm_never_asks() {
    let touch = PointerKind::Touch;
    // finger drawing off: a finger draws nothing anyway
    let mut e = editor();
    assert!(e.set_drawing_layer_locked(0, true));
    let mut t = Touches::default();
    t.settings.finger_drawing = false;
    stroke(&mut t, &mut e, touch, 0.0);
    assert_eq!(why(&e), None);
    // down before the pen: the pen asks, the palm lifting doesn't ask again
    t.settings.finger_drawing = true;
    t.handle(&mut e, ev(1, Phase::Down, touch, 250.0, 180.0, 1.0));
    t.handle(&mut e, ev(2, Phase::Down, PointerKind::Pen, 100.0, 100.0, 1.1));
    assert_eq!(why(&e), Some(Refused::Locked));
    e.answer_locked_prompt(false);
    t.handle(&mut e, ev(2, Phase::Up, PointerKind::Pen, 100.0, 100.0, 1.3));
    t.handle(&mut e, ev(1, Phase::Up, touch, 250.0, 180.0, 1.4));
    assert_eq!(why(&e), None);
    // down after it, while the pen is still down
    t.handle(&mut e, ev(2, Phase::Down, PointerKind::Pen, 100.0, 100.0, 2.0));
    e.answer_locked_prompt(false);
    t.handle(&mut e, ev(3, Phase::Down, touch, 250.0, 180.0, 2.1));
    t.handle(&mut e, ev(3, Phase::Up, touch, 250.0, 180.0, 2.2));
    assert_eq!(why(&e), None);
    t.handle(&mut e, ev(2, Phase::Up, PointerKind::Pen, 100.0, 100.0, 2.3));
    // the next finger asks again
    stroke(&mut t, &mut e, touch, 3.0);
    assert_eq!(why(&e), Some(Refused::Locked));
}

#[test]
fn a_press_on_something_else_or_with_another_tool_doesnt_ask() {
    let mut e = editor();
    assert!(e.set_drawing_layer_locked(0, true));
    for tool in [Tool::Selection, Tool::Pipette, Tool::Pointer, Tool::Mesh, Tool::Bone] {
        e.pick_tool(tool);
        pen(&mut e);
        assert_eq!(why(&e), None, "{tool:?}");
    }
}

#[test]
fn the_path_text_and_bone_tools_ask_where_they_would_draw() {
    // the path tool: a locked layer or row, not a hidden layer (its path goes beside it)
    for (locked, asked) in [(true, Some(Refused::Locked)), (false, None)] {
        let mut e = editor();
        e.pick_tool(Tool::Path);
        assert!(if locked { e.set_drawing_layer_locked(0, true) } else { e.set_drawing_layer_visible(0, false) });
        let layers = e.current_drawing().unwrap().layers.len();
        pen(&mut e);
        assert_eq!(why(&e), asked);
        assert_eq!(e.current_drawing().unwrap().layers.len() > layers, asked.is_none());
    }
    for tool in [Tool::Path, Tool::Text] {
        for hidden in [true, false] {
            let mut e = editor();
            e.pick_tool(tool);
            assert!(if hidden { e.set_layer_visible(0, false) } else { e.set_layer_locked(0, true) });
            let before = rows(&e);
            pen(&mut e);
            assert_eq!(why(&e), Some(if hidden { Refused::Hidden } else { Refused::Locked }), "{tool:?}");
            assert!(rows(&e) == before);
        }
    }
    let mut e = editor();
    assert!(e.add_effect(false, effects::BONES));
    e.pick_tool(Tool::Bone);
    assert!(e.set_drawing_layer_locked(0, true));
    pen(&mut e);
    assert_eq!(why(&e), Some(Refused::Locked));
}

#[test]
fn a_tool_taken_up_with_nothing_to_work_on_asks() {
    let mut e = editor();
    e.pick_tool(Tool::Brush);
    assert!(e.set_drawing_layer_visible(0, false));
    assert!(!e.tap_tool_from_bar(Tool::Pointer, 0.0));
    assert_eq!(why(&e), Some(Refused::Hidden));
    e.answer_locked_prompt(false);
    // in hand already: its options, no alert
    assert!(e.tap_tool_from_bar(Tool::Pointer, 1.0));
    assert_eq!(why(&e), None);
    // by its key
    e.pick_tool(Tool::Brush);
    keys::press(&mut e, Shortcut::Tool { tool: Tool::Pointer }, 0.0);
    assert_eq!(why(&e), Some(Refused::Hidden));
    e.answer_locked_prompt(true);
    e.pick_tool(Tool::Brush);
    keys::press(&mut e, Shortcut::Tool { tool: Tool::Pointer }, 0.0);
    assert_eq!(why(&e), None);
    // the others work on what they make: only on a layer of their own kind
    assert!(e.set_drawing_layer_locked(0, true));
    for tool in [Tool::Brush, Tool::Path, Tool::Text, Tool::Selection, Tool::Fill] {
        e.tap_tool_from_bar(tool, 0.0);
        assert_eq!(why(&e), None, "{tool:?}");
    }
    let mut e = with_layers(|p| vec![p.new_text_layer("Words", TextArt::default())]);
    assert!(e.set_drawing_layer_locked(0, true));
    e.tap_tool_from_bar(Tool::Text, 0.0);
    assert_eq!(why(&e), Some(Refused::Locked));
}

/// What plugins (and the app by itself) call goes on as it did: no alert, no refusal of ours.
#[test]
fn what_isnt_the_persons_doing_never_asks() {
    let mut e = editor();
    assert!(e.set_drawing_layer_locked(0, true));
    let at = e.view().to_screen().apply(Vec2::new(50.0, 50.0));
    assert!(!e.stroke_begin(at, 1.0));
    e.pick_tool(Tool::Pointer);
    e.tap_tool(Tool::Brush);
    keys::run(&mut e, Shortcut::Tool { tool: Tool::Pointer }, 0.0);
    e.pick_tool(Tool::Brush);
    assert_eq!(why(&e), None);
    assert!(e.set_layer_locked(0, true));
    assert!(e.add_drawing_layer() && e.delete_drawing_layer(1));
    assert!(e.add_drawing() && e.add_layer() && e.delete_layer(1));
    assert_eq!(why(&e), None);
}

#[test]
fn edits_of_a_locked_or_hidden_row_ask_and_change_nothing() {
    type Edit = fn(&Session);
    let edits: [(&str, Edit); 11] = [
        ("Add Drawing", |s| s.add_drawing()),
        ("Duplicate Drawing", |s| s.duplicate_drawing()),
        ("Extend Drawing", |s| s.extend_drawing()),
        ("Delete Drawing", |s| s.delete_drawing()),
        ("a layer", |s| s.add_drawing_layer()),
        ("a group", |s| s.add_layer_group()),
        ("the menu's Add Drawing", |s| {
            s.drawing_action(DrawingAction::AddDrawing);
        }),
        ("the menu's Duplicate", |s| {
            s.drawing_action(DrawingAction::Duplicate);
        }),
        ("the menu's Split", |s| {
            s.drawing_action(DrawingAction::SplitDrawing);
        }),
        ("the menu's Delete", |s| {
            s.drawing_action(DrawingAction::Delete);
        }),
        ("the key for a drawing", |s| {
            s.edit(|e| keys::press(e, Shortcut::AddDrawing, 0.0));
        }),
    ];
    for (what, edit) in edits {
        for hidden in [true, false] {
            let s = Session::with_canvas(200, 100, 24);
            s.extend_drawing();
            s.edit(|e| if hidden { e.set_layer_visible(0, false) } else { e.set_layer_locked(0, true) });
            let before = s.edit(|e| rows(e));
            edit(&s);
            let asked = s.edit(|e| why(e));
            assert_eq!(asked, Some(if hidden { Refused::Hidden } else { Refused::Locked }), "{what}");
            assert!(s.edit(|e| rows(e)) == before, "{what} was done");
            assert!(s.answer_locked_group_prompt(true));
            let free = s.edit(|e| rows(e));
            edit(&s);
            assert_eq!(s.edit(|e| why(e)), None, "{what}");
            assert!(s.edit(|e| rows(e)) != free, "{what} wasn't done once it could be");
        }
    }
}

#[test]
fn deleting_asks_for_what_is_locked_but_not_for_what_is_hidden() {
    type Delete = fn(&mut Editor) -> bool;
    let ways: [(&str, Delete); 2] = [
        ("the menu", |e| crate::run_layer_action(e, 0, LayerAction::Delete)),
        ("the delete key", |e| keys::press(e, Shortcut::Delete, 0.0)),
    ];
    for (what, delete) in ways {
        for hidden in [true, false] {
            let mut e = with_layers(|p| vec![p.new_drawing_layer("A"), p.new_drawing_layer("B")]);
            assert!(if hidden { e.set_drawing_layer_visible(0, false) } else { e.set_drawing_layer_locked(0, true) });
            assert_eq!(delete(&mut e), hidden, "{what}");
            assert_eq!(why(&e), (!hidden).then_some(Refused::Locked), "{what}");
            assert_eq!(e.current_drawing().unwrap().layers.len(), if hidden { 1 } else { 2 }, "{what}");
        }
    }
    // the only layer, locked: not emptied either
    let mut e = editor();
    assert!(e.set_drawing_layer_locked(0, true));
    assert!(!keys::press(&mut e, Shortcut::Delete, 0.0));
    assert!(!e.current_drawing().unwrap().is_clear());
    // one locked among those selected: none goes
    let mut e = with_layers(|p| ["A", "B", "C"].map(|n| p.new_drawing_layer(n)).to_vec());
    assert!(e.set_drawing_layer_locked(1, true));
    let b = e.current_drawing().unwrap().layers[1].id;
    e.swipe_entry(LayerList::DrawingLayers, b);
    assert!(!ways[0].1(&mut e));
    assert_eq!(e.locked_prompt().map(|(name, _, _)| name).as_deref(), Some("B"));
    assert_eq!(e.current_drawing().unwrap().layers.len(), 3);
    // a row
    let s = Session::with_canvas(200, 100, 24);
    s.edit(|e| e.add_layer() && e.set_layer_locked(0, true));
    assert!(!s.row_action(0, RowAction::Delete));
    assert_eq!(s.edit(|e| (why(e), rows(e).len())), (Some(Refused::Locked), 2));
    assert!(s.answer_locked_group_prompt(true) && s.row_action(0, RowAction::Delete));
}

#[test]
fn clearing_and_cutting_pixels_ask() {
    for hidden in [true, false] {
        let switch = |e: &mut Editor| {
            if hidden { e.set_drawing_layer_visible(0, false) } else { e.set_drawing_layer_locked(0, true) }
        };
        let asked = Some(if hidden { Refused::Hidden } else { Refused::Locked });
        let mut e = editor();
        assert!(switch(&mut e));
        assert!(!crate::run_layer_action(&mut e, 0, LayerAction::Clear));
        assert_eq!(why(&e), asked);
        // what a selection holds: the trash, Cut
        e.answer_locked_prompt(false);
        assert!(e.plugin_select([10.0, 40.0, 60.0, 60.0], false));
        assert!(!keys::press(&mut e, Shortcut::Delete, 0.0));
        assert_eq!(why(&e), asked);
        e.answer_locked_prompt(false);
        assert!(!e.selection_action(SelectionAction::Cut));
        assert_eq!(why(&e), asked);
        assert!(!e.current_drawing().unwrap().is_clear() && e.has_selection());
        // copying takes nothing off: no alert
        e.answer_locked_prompt(false);
        e.selection_action(SelectionAction::Copy);
        assert_eq!(why(&e), None);
    }
}

#[test]
fn keys_put_in_a_locked_or_hidden_layer_ask() {
    for hidden in [true, false] {
        let s = Session::with_canvas(200, 100, 24);
        s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        s.edit(pen);
        s.edit(|e| {
            e.set_keyframe_mode(true);
            e.pick_key_row(Some(0));
            assert!(e.key_picked());
            assert!(if hidden { e.set_drawing_layer_visible(0, false) } else { e.set_drawing_layer_locked(0, true) });
        });
        let before = s.edit(|e| rows(e));
        assert!(!s.add_keyframe());
        let asked = Some(if hidden { Refused::Hidden } else { Refused::Locked });
        assert_eq!(s.edit(|e| why(e)), asked);
        assert!(s.edit(|e| rows(e)) == before);
        assert!(s.answer_locked_group_prompt(true));
        assert!(s.add_keyframe());
        s.edit(|e| if hidden { e.set_drawing_layer_visible(0, false) } else { e.set_drawing_layer_locked(0, true) });
        assert!(!s.delete_keyframe());
        assert_eq!(s.edit(|e| why(e)), asked);
    }
}

/// What the interfaces read: the part that shows, and the alert's words.
#[test]
fn the_alert_shows_and_says_what_its_button_does() {
    let s = Session::with_canvas(200, 100, 24);
    s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    let bit = 1u64 << (crate::editor_parts::EditorPart::LockedGroupPrompt as u32);
    let said = |s: &Session| {
        s.pointer(ev(1, Phase::Down, PointerKind::Pen, 100.0, 100.0, 0.0));
        s.pointer(ev(1, Phase::Up, PointerKind::Pen, 100.0, 100.0, 0.1));
        assert!(s.parts_shown() & bit != 0);
        let ask = s.locked_group_prompt().unwrap();
        s.answer_locked_group_prompt(false);
        assert!(s.parts_shown() & bit == 0 && s.locked_group_prompt().is_none());
        [ask.title, ask.message, ask.confirm]
    };
    s.edit(|e| e.set_layer_visible(0, false));
    assert_eq!(
        said(&s),
        ["Animation Layer Hidden", "\u{201c}Layer 1\u{201d} is hidden, so it can't be changed.", "Show"]
    );
    s.select_paper();
    assert_eq!(
        said(&s),
        ["Nothing to Draw On", "\u{201c}Background\u{201d} holds only a color. Add a layer to draw on.", "Add Layer"]
    );
    s.edit(|e| e.set_layer_visible(0, true));
    assert_eq!(
        said(&s),
        [
            "Nothing to Draw On",
            "\u{201c}Background\u{201d} holds only a color. Draw on \u{201c}Layer 1\u{201d} instead.",
            "Select Layer"
        ]
    );
}
