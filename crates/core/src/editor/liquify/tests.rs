use super::*;
use crate::editor::Viewport;
use tooncraft_engine::project::Project;
use tooncraft_engine::selection::Shape;

fn editor() -> Editor {
    let mut e = Editor::new(Project::new("t", 200, 100, 24));
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e
}

fn screen(e: &Editor, x: f32, y: f32) -> Vec2 {
    e.view().to_screen().apply(Vec2::new(x, y))
}

/// A black bar down the selected layer at x 60..64.
fn bar(e: &mut Editor) {
    let k = e.selected_drawing_layer();
    let px: Vec<u8> = (0..4 * 100).flat_map(|_| [0, 0, 0, 255]).collect();
    if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(k)) {
        l.pixels.paste(60, 0, 4, 100, &px);
    }
}

/// The selected layer's alpha at (x, y), as kept.
fn kept(e: &Editor, x: u32, y: u32) -> u8 {
    let k = e.selected_drawing_layer();
    e.current_drawing().and_then(|d| d.layers.get(k)).map_or(0, |l| l.pixels.pixel(x, y)[3])
}

/// The selected layer's alpha at (x, y), as the canvas shows it.
fn shown(e: &mut Editor, x: u32, y: u32) -> u8 {
    e.liquify_update_preview();
    let k = e.selected_drawing_layer();
    let Some(id) = e.current_drawing().and_then(|d| d.layers.get(k)).map(|l| l.id) else { return 0 };
    match e.liquify_preview(id) {
        Some(p) => p.pixel(x, y)[3],
        None => kept(e, x, y),
    }
}

fn offset(e: &Editor, x: i32, y: i32) -> Vec2 {
    e.lq.session.as_ref().map_or(Vec2::ZERO, |s| s.map.offset(x, y))
}

fn liquify_on(e: &mut Editor) {
    e.pick_tool(Tool::Smudge);
    if !e.liquify_on() {
        assert!(e.toggle_liquify());
    }
    assert!(e.liquify_active() && e.liquify_running());
}

/// A stroke through canvas points `pts` (each its own stretch: no pen times).
fn stroke(e: &mut Editor, pts: &[(f32, f32)]) -> bool {
    let Some(&(x, y)) = pts.first() else { return false };
    let at = screen(e, x, y);
    if !e.stroke_begin(at, 1.0) {
        return false;
    }
    for &(x, y) in pts.iter().skip(1) {
        let at = screen(e, x, y);
        e.stroke_to(at, 1.0);
    }
    e.stroke_end();
    true
}

fn near(a: f32, b: f32, within: f32) -> bool {
    (a - b).abs() <= within
}

#[test]
fn liquify_is_the_smudge_tools_on_pixel_layers_with_its_own_size_and_strength() {
    let mut e = editor();
    assert!(!e.liquify_shown() && !e.toggle_liquify());
    e.pick_tool(Tool::Smudge);
    assert!(e.liquify_shown() && !e.liquify_on() && !e.liquify_active());
    e.set_brush_size(0.5);
    e.set_brush_strength(0.4);
    assert!(e.toggle_liquify());
    // Liquify's own sliders: 180 of 1 … 512 pixels, full strength
    assert_eq!((e.brush_size(), e.brush_size_px(), e.brush_strength()), (DEFAULT_SIZE_SLIDER, 180.0, 1.0));
    e.set_brush_size(1.0);
    e.set_brush_strength(0.25);
    assert_eq!((e.brush_size_px(), e.liquify_size_px()), (512.0, 512.0));
    e.set_brush_size(0.0);
    assert_eq!(e.brush_size_px(), 1.0);
    // off again: the smudge brush's own, as they were
    assert!(e.toggle_liquify());
    assert_eq!((e.brush_size(), e.brush_strength()), (0.5, 0.4));
    assert!(!e.liquify_running());
    // on a vector layer the button hides and the smudge smudges, Liquify left on
    assert!(e.toggle_liquify());
    let v = e.project.new_vector_layer("V");
    if let Some(d) = e.current_drawing_mut() {
        d.layers.push(v);
    }
    e.select_drawing_layer(1);
    assert!(!e.liquify_shown() && e.liquify_on() && !e.liquify_active() && !e.liquify_running());
    e.select_drawing_layer(0);
    assert!(e.liquify_active() && e.liquify_running());
}

#[test]
fn a_push_shows_through_the_map_and_is_kept_when_the_session_ends() {
    let mut e = editor();
    bar(&mut e);
    liquify_on(&mut e);
    assert!(stroke(&mut e, &[(60.0, 50.0), (140.0, 50.0)]));
    // the pixel at 100 reads from 39.6 back along the stroke: the bar shows there
    assert!(near(offset(&e, 100, 50).x, -39.585, 0.01), "{:?}", offset(&e, 100, 50));
    assert!(shown(&mut e, 100, 50) > 200 && shown(&mut e, 62, 50) == 0);
    // the layer itself is as it was, and the stroke is one undo step of the session
    assert_eq!((kept(&e, 100, 50), kept(&e, 62, 50)), (0, 255));
    assert_eq!(e.history.len(), 1);
    // another tool: the session ends, its step gone, one step drawing the layer through the map
    e.pick_tool(Tool::Brush);
    assert!(!e.liquify_running());
    assert_eq!((kept(&e, 100, 50), kept(&e, 62, 50)), (255, 0));
    assert_eq!(e.history.len(), 1);
    assert!(e.undo());
    assert_eq!((kept(&e, 100, 50), kept(&e, 62, 50)), (0, 255));
    assert!(!e.liquify_running());
    assert!(e.redo());
    assert_eq!(kept(&e, 100, 50), 255);
}

#[test]
fn each_stroke_is_an_undo_step_on_the_map_while_the_session_lasts() {
    let mut e = editor();
    bar(&mut e);
    liquify_on(&mut e);
    stroke(&mut e, &[(60.0, 50.0), (140.0, 50.0)]);
    let once = offset(&e, 100, 50).x;
    stroke(&mut e, &[(60.0, 50.0), (140.0, 50.0)]);
    // the second push carries on from where the first left the picture
    assert!(near(offset(&e, 100, 50).x, -79.17, 0.1), "{:?}", offset(&e, 100, 50));
    assert_eq!(e.history.len(), 2);
    assert!(e.undo());
    assert_eq!(offset(&e, 100, 50).x, once);
    assert!(e.redo());
    assert!(near(offset(&e, 100, 50).x, -79.17, 0.1));
    assert!(e.undo() && e.undo());
    assert!(e.lq.session.as_ref().is_some_and(|s| s.map.is_identity()));
    assert!(shown(&mut e, 100, 50) == 0 && shown(&mut e, 62, 50) == 255);
    assert!(e.redo());
    assert_eq!(offset(&e, 100, 50).x, once);
    // Liquify off: the first stroke is kept, the second (undone) is gone with nothing to redo
    assert!(e.toggle_liquify());
    assert_eq!(kept(&e, 100, 50), 255);
    assert!(!e.can_redo());
    assert_eq!(e.history.len(), 1);
}

#[test]
fn another_frame_or_layer_ends_the_session() {
    let mut e = editor();
    bar(&mut e);
    liquify_on(&mut e);
    stroke(&mut e, &[(60.0, 50.0), (140.0, 50.0)]);
    e.go_to_frame(2);
    assert!(!e.liquify_running());
    e.go_to_frame(1);
    assert_eq!(kept(&e, 100, 50), 255);
    // a new session starts on the layer again, its map empty
    assert!(e.liquify_running() && offset(&e, 100, 50) == Vec2::ZERO);
    // a still push moves nothing, yet it is a step of the session (as every stroke laid is)
    let steps = e.history.len();
    stroke(&mut e, &[(100.0, 50.0), (100.0, 50.0)]);
    assert_eq!(e.history.len(), steps + 1);
    assert!(e.lq.session.as_ref().is_some_and(|s| s.map.is_identity()));
    // a new layer selected: the session ends, its still push gone and nothing kept (no step),
    // and one starts on the new layer
    let first = e.lq.session.as_ref().map(|s| s.target);
    assert!(e.add_drawing_layer());
    let steps = e.history.len();
    e.liquify_settle();
    assert_eq!(e.history.len(), steps - 1);
    assert!(e.liquify_running() && e.lq.session.as_ref().map(|s| s.target) != first);
}

#[test]
fn a_scene_moved_in_the_list_keeps_the_session_and_what_it_pushed() {
    let mut e = editor();
    // a second scene after the first, and back to the first
    assert!(e.add_scene());
    e.select_scene(0);
    bar(&mut e);
    liquify_on(&mut e);
    assert!(stroke(&mut e, &[(60.0, 50.0), (140.0, 50.0)]));
    assert!(shown(&mut e, 100, 50) > 200);
    // the open scene dragged under the other in the scenes' list: it stays open, in another place
    assert!(e.move_scene(0, 1));
    assert_eq!(e.scene_index(), 1);
    // the session goes on over its layer, which shows as pushed
    assert!(e.liquify_running() && shown(&mut e, 100, 50) > 200 && shown(&mut e, 62, 50) == 0);
    // and ending it keeps the push in the layer
    e.pick_tool(Tool::Brush);
    assert!(!e.liquify_running());
    assert_eq!((kept(&e, 100, 50), kept(&e, 62, 50)), (255, 0));
}

#[test]
fn the_intensity_scales_what_shows_and_what_is_kept() {
    let mut e = editor();
    bar(&mut e);
    liquify_on(&mut e);
    assert_eq!(e.liquify_intensity(), 1.0);
    stroke(&mut e, &[(60.0, 50.0), (140.0, 50.0)]);
    assert!(e.set_liquify_intensity(0.5));
    // half as far: the bar shows at 80, not at 100
    assert!(shown(&mut e, 80, 50) > 200 && shown(&mut e, 100, 50) == 0);
    e.pick_tool(Tool::Brush);
    assert!(kept(&e, 80, 50) > 200 && kept(&e, 100, 50) == 0);
    // a new session is at full intensity again; at none, nothing is kept and no step taken
    liquify_on(&mut e);
    assert_eq!(e.liquify_intensity(), 1.0);
    let steps = e.history.len();
    stroke(&mut e, &[(60.0, 50.0), (140.0, 50.0)]);
    assert!(e.set_liquify_intensity(0.0));
    assert!(e.toggle_liquify());
    assert_eq!(e.history.len(), steps);
    assert!(kept(&e, 80, 50) > 200);
    // the card shows it as a percentage
    let card = e.liquify_card();
    assert!(matches!(&card.rows[1].kind, EffectRowKind::Slider { text, .. } if text == "100%"));
}

#[test]
fn the_filter_shows_at_once_and_is_kept_with_the_mode() {
    let mut e = editor();
    bar(&mut e);
    liquify_on(&mut e);
    stroke(&mut e, &[(60.0, 50.0), (140.0, 50.0)]);
    // read between pixels the bar's left edge is soft at 99 (from 59.9), nearest it is sharp
    let soft = shown(&mut e, 99, 50);
    assert!(e.choose_liquify_option(EffectControl::LiquifyFilter, 0));
    assert_eq!(e.liquify_filter(), LiquifyFilter::Nearest);
    let sharp = shown(&mut e, 99, 50);
    assert!(near(f32::from(soft), 106.0, 2.0) && sharp == 0, "{soft} {sharp}");
    assert!(!e.choose_liquify_option(EffectControl::LiquifyFilter, 0));
    e.set_liquify_mode(LiquifyMode::Expand);
    let p = e.liquify_prefs();
    assert_eq!((p.on, p.mode, p.filter), (true, 4, 0));
    let mut other = editor();
    other.set_liquify_prefs(&p);
    assert_eq!(other.liquify_prefs(), p);
    // kept between runs in the settings file
    let s = crate::settings::AppSettings { liquify: p, ..Default::default() };
    assert_eq!(crate::settings::AppSettings::from_json(&s.to_json()), s);
    let none = crate::settings::AppSettings::from_json(&serde_json::json!({}));
    assert_eq!(none.liquify, crate::settings::LiquifyPrefs::default());
    assert_eq!((none.liquify.filter, none.liquify.size), (1, DEFAULT_SIZE_SLIDER));
}

#[test]
fn reset_is_a_step_and_reconstruct_restores_the_sessions_strokes() {
    let mut e = editor();
    bar(&mut e);
    liquify_on(&mut e);
    assert!(!e.liquify_reset());
    stroke(&mut e, &[(60.0, 50.0), (140.0, 50.0)]);
    assert!(e.press_liquify_button(EffectControl::LiquifyReset));
    assert!(e.lq.session.as_ref().is_some_and(|s| s.map.is_identity()));
    assert_eq!(e.history.len(), 2);
    assert!(e.undo());
    assert!(near(offset(&e, 100, 50).x, -39.585, 0.01));
    // a tap of Reconstruct: all but gone under its middle, partly back further out
    e.set_liquify_mode(LiquifyMode::Reconstruct);
    stroke(&mut e, &[(100.0, 50.0)]);
    assert!(offset(&e, 100, 50).x.abs() < 0.01, "{:?}", offset(&e, 100, 50));
    let out = offset(&e, 130, 50).x;
    assert!(out < -1.0 && out > -39.0, "{out}");
}

#[test]
fn twirls_go_on_while_the_pen_rests_and_push_does_not() {
    let mut e = editor();
    liquify_on(&mut e);
    e.set_liquify_mode(LiquifyMode::TwirlRight);
    e.set_now(0.0);
    // a tap turns the picture once: 0.0409 radians at 20.5 pixels out of 90
    assert!(e.stroke_begin(screen(&e, 100.0, 50.0), 1.0));
    assert!(near(offset(&e, 120, 50).y, -0.8387, 0.002), "{:?}", offset(&e, 120, 50));
    assert!(e.liquify_wants_frames());
    // still for 50 ms: two more turns (the first frame comes too soon)
    assert!(e.tick(0.05));
    assert!(near(offset(&e, 120, 50).y, -2.51, 0.06), "{:?}", offset(&e, 120, 50));
    // a frame long late catches up six at most, then none until the next is due
    assert!(e.tick(10.0));
    assert!(offset(&e, 120, 50).y < -5.0);
    assert!(!e.tick(10.005));
    e.stroke_end();
    assert!(!e.liquify_wants_frames() && !e.tick(11.0));
    assert_eq!(e.history.len(), 1);
    // Push held still moves nothing
    e.set_liquify_mode(LiquifyMode::Push);
    e.set_now(20.0);
    assert!(e.stroke_begin(screen(&e, 50.0, 50.0), 1.0));
    let before = offset(&e, 60, 50);
    e.tick(20.5);
    assert_eq!(offset(&e, 60, 50), before);
    e.stroke_end();
    assert_eq!(e.history.len(), 2);
}

#[test]
fn the_pens_places_are_laid_a_frame_at_a_time() {
    let mut e = editor();
    bar(&mut e);
    liquify_on(&mut e);
    e.set_pen_time(0.0);
    assert!(e.stroke_begin(screen(&e, 60.0, 50.0), 1.0));
    e.set_pen_time(0.005);
    e.stroke_to(screen(&e, 80.0, 50.0), 1.0);
    e.set_pen_time(0.010);
    e.stroke_to(screen(&e, 100.0, 50.0), 1.0);
    // within the frame nothing is laid yet
    assert!(e.lq.session.as_ref().is_some_and(|s| s.map.is_identity()));
    e.set_pen_time(0.0175);
    e.stroke_to(screen(&e, 140.0, 50.0), 1.0);
    // a frame on: one stretch from the start to the latest place, as one piece
    assert!(near(offset(&e, 100, 50).x, -39.585, 0.01), "{:?}", offset(&e, 100, 50));
    e.set_pen_time(0.02);
    e.stroke_to(screen(&e, 150.0, 50.0), 1.0);
    let waiting = offset(&e, 145, 50);
    // the display's frame lays what came in it
    e.tick(0.03);
    assert_ne!(offset(&e, 145, 50), waiting);
    e.stroke_end();
    assert_eq!(e.history.len(), 1);
}

#[test]
fn the_symmetry_guide_liquifies_each_copy_and_a_mirrored_canvas_keeps_the_twirls_turning() {
    let mut e = editor();
    liquify_on(&mut e);
    e.set_liquify_mode(LiquifyMode::TwirlRight);
    e.edit_guides();
    assert!(e.choose_effect_option(true, crate::editor::guides::GUIDES_CARD, EffectControl::GuideType, 5));
    e.guides_done();
    e.pick_tool(Tool::Smudge);
    // 60 pixels across, so the copies don't meet
    e.set_brush_size(59.0 / 511.0);
    assert_eq!(e.brush_size_px(), 60.0);
    stroke(&mut e, &[(50.0, 50.0)]);
    // the copy across the middle turns the same way (clockwise), not mirrored
    let (o, copy) = (offset(&e, 60, 50), offset(&e, 160, 50));
    assert!(near(o.y, -0.3553, 0.002) && near(copy.y, o.y, 0.002), "{o:?} {copy:?}");
    e.toggle_guides();
    // on a canvas shown mirrored across, Twirl Right still turns clockwise on the screen: in the
    // canvas's own pixels that is the other way
    e.flip_canvas(true);
    stroke(&mut e, &[(100.0, 70.0)]);
    assert!(near(offset(&e, 110, 70).y, 0.3547, 0.002), "{:?}", offset(&e, 110, 70));
}

#[test]
fn a_selection_keeps_liquify_inside_it_and_a_locked_layer_takes_none() {
    let mut e = editor();
    bar(&mut e);
    liquify_on(&mut e);
    // only the right part selected: nothing comes in from the bar outside it, which stays
    e.set_selection(Some(Selection::of(Shape::Rect([80.0, 0.0, 200.0, 100.0]))));
    stroke(&mut e, &[(60.0, 50.0), (140.0, 50.0)]);
    e.pick_tool(Tool::Brush);
    assert_eq!((kept(&e, 62, 50), kept(&e, 101, 50)), (255, 0));
    // a locked layer takes no Liquify stroke
    e.set_selection(None);
    let k = e.selected_drawing_layer();
    assert!(e.set_drawing_layer_locked(k, true));
    e.pick_tool(Tool::Smudge);
    assert!(!stroke(&mut e, &[(60.0, 50.0), (140.0, 50.0)]));
}

#[test]
fn odd_values_are_refused() {
    let mut e = editor();
    liquify_on(&mut e);
    assert!(!e.set_liquify_intensity(f32::NAN));
    e.set_liquify_intensity(7.0);
    assert_eq!(e.liquify_intensity(), 1.0);
    assert!(!e.choose_liquify_option(EffectControl::LiquifyFilter, 9));
    assert!(!e.set_liquify_number(EffectControl::LiquifyFilter, 0.5));
    let p = crate::settings::LiquifyPrefs { on: true, mode: 99, filter: 7, size: f32::NAN, strength: -3.0 };
    e.set_liquify_prefs(&p);
    let kept = e.liquify_prefs();
    assert_eq!((kept.mode, kept.filter, kept.size, kept.strength), (0, 1, DEFAULT_SIZE_SLIDER, 0.0));
}
