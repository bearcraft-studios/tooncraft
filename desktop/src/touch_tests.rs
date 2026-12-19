//! A touch screen's fingers on the canvas, as egui-winit hands them on: two move, zoom and turn the
//! canvas, a quick tap of two undoes and of three redoes, and one draws (with Finger Drawing on),
//! once. And one on the lists and the timeline, which follow it and glide on.

use egui::{Event, TouchPhase};
use tooncraft_core::{Pref, Session, SettingsControl, Tool};

use crate::ui::{self, UiState};

const SCREEN: (f32, f32) = (1440.0, 900.0);
/// A frame's time: 50 ms (a tap of a frame is quick, a stroke of a few frames long enough).
const FRAME: f64 = 0.05;
const MID: (f32, f32) = (720.0, 450.0);

thread_local! {
    static CLOCK: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

struct Desk {
    ctx: egui::Context,
    session: std::sync::Arc<Session>,
    state: UiState,
}

impl Desk {
    fn new() -> Desk {
        let ctx = egui::Context::default();
        ui::prepare(&ctx);
        let mut desk = Desk { ctx, session: Session::new(), state: UiState::default() };
        desk.session.tap_tool(Tool::Brush);
        for _ in 0..3 {
            desk.frame(Vec::new());
        }
        desk
    }

    /// One frame with `events`.
    fn frame(&mut self, events: Vec<Event>) {
        let time = CLOCK.with(|c| {
            c.set(c.get() + FRAME);
            c.get()
        });
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SCREEN.0, SCREEN.1))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let (session, state) = (&self.session, &mut self.state);
        self.ctx.run_ui(raw, |ui| ui::editor(ui, session, state)).textures_delta.clear();
    }

    /// Fingers `paths` (each its places, one a frame; all of one length) touching with `force`:
    /// down at the first place, moved through the rest and lifted at the last. Each frame's touches
    /// come as egui-winit gives them: the first finger's also as egui's pointer (the mouse).
    fn fingers(&mut self, paths: &[Vec<(f32, f32)>], force: Option<f32>) {
        self.fingers_from(1, paths, force);
    }

    fn fingers_from(&mut self, first: u64, paths: &[Vec<(f32, f32)>], force: Option<f32>) {
        self.fingers_held(first, paths, force);
        let ends: Vec<(f32, f32)> = paths.iter().map(|p| *p.last().unwrap()).collect();
        self.frame(touches(first, &ends, TouchPhase::End, force));
    }

    /// As [`Desk::fingers_from`], the fingers left down.
    fn fingers_held(&mut self, first: u64, paths: &[Vec<(f32, f32)>], force: Option<f32>) {
        for k in 0..paths[0].len() {
            let at: Vec<(f32, f32)> = paths.iter().map(|p| p[k]).collect();
            let phase = if k == 0 { TouchPhase::Start } else { TouchPhase::Move };
            self.frame(touches(first, &at, phase, force));
        }
    }

    /// A finger's tap at `at`: down in one frame, up in the next.
    fn tap(&mut self, at: (f32, f32)) {
        self.fingers_from(40, &[vec![at]], None);
    }

    /// A finger's flick from `from` by `(x, y)` in six frames.
    fn flick(&mut self, from: (f32, f32), (x, y): (f32, f32)) {
        let at = |k: usize| (from.0 + x * k as f32 / 6.0, from.1 + y * k as f32 / 6.0);
        self.fingers_from(40, &[(0..=6).map(at).collect()], None);
    }

    fn rest(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame(Vec::new());
        }
    }

    /// Where the words `name` show (`inside`, the part of the screen looked at), if they do.
    fn words(&mut self, name: &str, inside: egui::Rect) -> Option<egui::Rect> {
        let time = CLOCK.with(|c| {
            c.set(c.get() + FRAME);
            c.get()
        });
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SCREEN.0, SCREEN.1))),
            time: Some(time),
            ..Default::default()
        };
        let (session, state) = (&self.session, &mut self.state);
        let mut out = self.ctx.run_ui(raw, |ui| ui::editor(ui, session, state));
        out.textures_delta.clear();
        let shown = crate::ui_tests::texts_shown(&out.shapes);
        shown.into_iter().find(|(t, r)| t == name && inside.contains(r.center())).map(|(_, r)| r)
    }

    /// The canvas-to-screen map: its scale, its turn (degrees) and where it puts canvas point `p`.
    fn view(&self) -> View {
        let m = self.session.view_map();
        View { m: [m[0], m[1], m[2], m[3], m[4], m[5]] }
    }

    fn can_undo(&self) -> bool {
        self.session.tool_state().can_undo
    }

    fn can_redo(&self) -> bool {
        self.session.tool_state().can_redo
    }
}

#[derive(Clone, Copy, Debug)]
struct View {
    m: [f32; 6],
}

impl View {
    fn scale(&self) -> f32 {
        self.m[0].hypot(self.m[1])
    }

    fn degrees(&self) -> f32 {
        self.m[1].atan2(self.m[0]).to_degrees()
    }

    fn on_screen(&self, p: (f32, f32)) -> (f32, f32) {
        let m = self.m;
        (m[0] * p.0 + m[2] * p.1 + m[4], m[1] * p.0 + m[3] * p.1 + m[5])
    }

    fn on_canvas(&self, s: (f32, f32)) -> (f32, f32) {
        let m = self.m;
        let det = m[0] * m[3] - m[2] * m[1];
        let (x, y) = (s.0 - m[4], s.1 - m[5]);
        ((m[3] * x - m[2] * y) / det, (m[0] * y - m[1] * x) / det)
    }
}

/// One frame's touches of fingers `first`, `first + 1`, … at `at`, in `phase`, as egui-winit hands
/// them on: each touch, and the first finger's as egui's pointer as well.
pub(crate) fn touches(first: u64, at: &[(f32, f32)], phase: TouchPhase, force: Option<f32>) -> Vec<Event> {
    let mut events = Vec::new();
    for (k, &(x, y)) in at.iter().enumerate() {
        let pos = egui::pos2(x, y);
        events.push(Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(first + k as u64),
            phase,
            pos,
            force,
        });
        if k == 0 {
            let button = |pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            match phase {
                TouchPhase::Start => events.extend([Event::PointerMoved(pos), button(true)]),
                TouchPhase::Move => events.push(Event::PointerMoved(pos)),
                TouchPhase::End | TouchPhase::Cancel => events.extend([button(false), Event::PointerGone]),
            }
        }
    }
    events
}

/// Two fingers' paths over `n` frames, each at `spread` from `centre` turned by `turn` degrees,
/// all three going from their first value to their second.
fn pair(n: usize, centre: [(f32, f32); 2], spread: [f32; 2], turn: [f32; 2]) -> Vec<Vec<(f32, f32)>> {
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let mut paths = vec![Vec::new(), Vec::new()];
    for k in 0..=n {
        let t = k as f32 / n as f32;
        let c = (lerp(centre[0].0, centre[1].0, t), lerp(centre[0].1, centre[1].1, t));
        let r = lerp(spread[0], spread[1], t);
        let a = lerp(turn[0], turn[1], t).to_radians();
        let (dx, dy) = (r * a.cos(), r * a.sin());
        paths[0].push((c.0 - dx, c.1 - dy));
        paths[1].push((c.0 + dx, c.1 + dy));
    }
    paths
}

fn near(a: (f32, f32), b: (f32, f32), within: f32) -> bool {
    (a.0 - b.0).hypot(a.1 - b.1) <= within
}

/// One finger's path across the canvas over `n` frames.
fn line(n: usize) -> Vec<Vec<(f32, f32)>> {
    vec![(0..=n).map(|k| (600.0 + 20.0 * k as f32, 400.0 + 8.0 * k as f32)).collect()]
}

#[test]
fn two_fingers_spreading_zoom_the_canvas_about_their_midpoint() {
    let mut d = Desk::new();
    let before = d.view();
    let under = before.on_canvas(MID);
    d.fingers_held(1, &pair(10, [MID, MID], [100.0, 200.0], [0.0, 0.0]), None);
    let after = d.view();
    let zoom = after.scale() / before.scale();
    assert!((zoom - 2.0).abs() < 0.05, "spread twice as wide: zoomed {zoom}");
    assert!(near(after.on_screen(under), MID, 1.0), "the midpoint's canvas point stays: {:?}", after.on_screen(under));
    assert!((after.degrees() - before.degrees()).abs() < 0.5, "not turned");
    d.frame(touches(1, &[(520.0, 450.0), (920.0, 450.0)], TouchPhase::End, None));
    assert!(!d.can_undo(), "no stroke laid");
}

#[test]
fn two_fingers_turning_turn_the_canvas() {
    let mut d = Desk::new();
    let before = d.view();
    let under = before.on_canvas(MID);
    d.fingers_held(1, &pair(12, [MID, MID], [150.0, 150.0], [0.0, 60.0]), None);
    let after = d.view();
    let turned = after.degrees() - before.degrees();
    assert!((turned - 60.0).abs() < 1.0, "turned with the fingers: {turned}°");
    assert!((after.scale() / before.scale() - 1.0).abs() < 0.02, "not zoomed");
    assert!(near(after.on_screen(under), MID, 1.0), "about their midpoint");
    assert!(!d.can_undo());
}

#[test]
fn two_fingers_moving_together_move_the_canvas() {
    let mut d = Desk::new();
    let before = d.view();
    let to = (MID.0 + 120.0, MID.1 + 80.0);
    d.fingers_held(1, &pair(8, [MID, to], [120.0, 120.0], [30.0, 30.0]), None);
    let after = d.view();
    let corner = before.on_screen((0.0, 0.0));
    assert!(near(after.on_screen((0.0, 0.0)), (corner.0 + 120.0, corner.1 + 80.0), 1.0), "moved with the fingers");
    assert!((after.scale() / before.scale() - 1.0).abs() < 0.01 && (after.degrees() - before.degrees()).abs() < 0.5);
}

#[test]
fn a_quick_tap_of_two_fingers_undoes_and_of_three_redoes() {
    let mut d = Desk::new();
    d.fingers(&line(6), None);
    assert!(d.can_undo(), "a finger's stroke");
    // two fingers down in one frame, up in the next
    d.fingers(&[vec![(500.0, 400.0)], vec![(600.0, 420.0)]], None);
    assert!(!d.can_undo() && d.can_redo(), "two fingers' tap undid the stroke");
    d.frame(Vec::new());
    d.fingers(&[vec![(500.0, 400.0)], vec![(600.0, 420.0)], vec![(700.0, 400.0)]], None);
    assert!(d.can_undo() && !d.can_redo(), "three fingers' tap redid it");
}

#[test]
fn one_finger_draws_with_finger_drawing_on_and_not_with_it_off() {
    let mut d = Desk::new();
    d.fingers(&line(6), None);
    assert!(d.can_undo(), "Finger Drawing on (as it starts): a stroke");
    let mut d = Desk::new();
    d.session.settings_toggle(SettingsControl::Pref { pref: Pref::FingerDrawing }, false);
    d.fingers(&line(6), None);
    assert!(!d.can_undo(), "Finger Drawing off: no stroke");
}

#[test]
fn one_finger_lays_one_stroke_not_a_second_from_the_pointer_egui_makes_of_it() {
    let mut d = Desk::new();
    d.fingers(&line(6), None);
    assert!(d.session.undo(), "a stroke to undo");
    assert!(!d.can_undo(), "only the one: the finger's pointer drew nothing more");
}

/// A touch screen's fingers may press with a pressure: the system says they are fingers, so they
/// still zoom and draw no stroke; a pen's touch, with its pressure, draws as ever.
#[cfg(windows)]
#[test]
fn a_touch_screens_fingers_with_a_pressure_still_move_the_canvas_and_a_pen_draws() {
    let mut d = Desk::new();
    crate::pen::note_fingers([901, 902]);
    let before = d.view();
    d.fingers_from(901, &pair(10, [MID, MID], [100.0, 150.0], [0.0, 0.0]), Some(0.4));
    let zoom = d.view().scale() / before.scale();
    assert!(zoom > 1.4, "the fingers zoomed: {zoom}");
    assert!(!d.can_undo(), "and drew nothing");
    // a pen the system has said nothing of: its pressure makes it a pen
    d.fingers_from(903, &line(6), Some(0.5));
    assert!(d.can_undo(), "the pen drew");
}

/// The easing popover's kinds (#109): they only took the wheel. They follow a finger, go on once it
/// lifts, stop at the next press, which picks none of them, and then take a tap.
#[test]
fn the_easing_kinds_scroll_with_a_finger_and_glide_on() {
    use tooncraft_core::chrome;
    let mut d = Desk::new();
    d.session.set_timeline_expanded(true);
    d.fingers(&line(6), None);
    for _ in 0..30 {
        d.session.extend_drawing();
    }
    d.session.set_keyframe_mode(true);
    d.session.pick_key_row(Some(3));
    d.session.go_to_frame(2);
    d.session.add_keyframe();
    d.session.go_to_frame(5);
    d.session.add_keyframe();
    assert!(d.session.pick_key(3, 5), "the key picked");
    d.session.set_easing_kind(1);
    d.state.popover = Some(ui::Popover::Easing);
    d.state.popover_anchor = egui::pos2(chrome::CURVES_X + 22.0, SCREEN.1 - chrome::TIMELINE_BOTTOM);
    d.rest(3);
    // the kinds' part of the card (at the window's left, 14 above its button)
    let top = SCREEN.1 - chrome::TIMELINE_BOTTOM - 14.0 - 321.0 + 52.0;
    let list = egui::Rect::from_min_size(egui::pos2(24.0, top), egui::vec2(120.0, 256.0));
    let kinds = tooncraft_core::easing_kinds();
    let kind = |d: &Desk| d.session.easing().map(|e| e.kind);
    let sixth = d.words(&kinds[6], list).expect("the seventh kind in sight").center().y;
    let middle = (list.center().x, list.center().y);
    d.flick((middle.0, middle.1 + 30.0), (0.0, -60.0));
    let dragged = d.words(&kinds[6], list).map_or(0.0, |r| r.center().y);
    assert!(sixth - dragged > 30.0, "it was at {sixth}, now {dragged}");
    d.rest(1);
    let glided = d.words(&kinds[6], list).map_or(0.0, |r| r.center().y);
    assert!(dragged - glided > 5.0, "let go at {dragged}, it stays at {glided}");
    assert_eq!(kind(&d), Some(1), "the drag picked none");
    // flicked back, a tap stops it and picks none
    d.flick((middle.0, middle.1 - 30.0), (0.0, 60.0));
    d.rest(1);
    d.tap(middle);
    assert_eq!(kind(&d), Some(1), "the tap that stops it picks none");
    let names: Vec<(usize, f32)> =
        (0..kinds.len()).filter_map(|k| d.words(&kinds[k], list).map(|r| (k, r.center().y))).collect();
    d.rest(3);
    for &(k, y) in &names {
        assert_eq!(d.words(&kinds[k], list).map(|r| r.center().y), Some(y), "{} stands still", kinds[k]);
    }
    // the next tap picks the one under it
    let &(k, y) = names.iter().find(|(k, y)| *k != 1 && (y - middle.1).abs() < 40.0).expect("a kind by the middle");
    d.tap((middle.0, y));
    assert_eq!(kind(&d), Some(k as u32), "{}", kinds[k]);
    assert_eq!(d.state.popover, Some(ui::Popover::Easing));
}

/// The layer's Blend Mode list (#109), as the easing kinds.
#[test]
fn the_layers_blend_modes_scroll_with_a_finger_and_glide_on() {
    let mut d = Desk::new();
    (d.state.properties_open, d.state.blend_page) = (true, true);
    d.session.set_timeline_expanded(true);
    d.rest(3);
    let scroll = |d: &Desk| d.state.blend_scroll.unwrap_or(-1.0);
    let chosen = |d: &Desk| d.session.blend_picker(false).and_then(|p| p.chosen);
    assert_eq!((scroll(&d), chosen(&d)), (0.0, Some(0)));
    let middle = (SCREEN.0 - 180.0, 300.0);
    d.flick((middle.0, middle.1 + 60.0), (0.0, -120.0));
    let dragged = scroll(&d);
    assert!((80.0..=120.0).contains(&dragged), "{dragged}");
    d.rest(2);
    let glided = scroll(&d);
    assert!(glided > dragged + 10.0, "let go at {dragged}, now {glided}");
    // a tap stops it and picks none; the next picks
    d.tap(middle);
    let stopped = scroll(&d);
    d.rest(3);
    assert_eq!((scroll(&d), chosen(&d)), (stopped, Some(0)));
    d.tap(middle);
    if chosen(&d) == Some(0) {
        // (a group's heading lay there: the row under it)
        d.tap((middle.0, middle.1 + 45.0));
    }
    assert!(chosen(&d).is_some_and(|k| k > 2), "{:?}", chosen(&d));
}

/// The brush's blend mode list in the brush editor (#109): it ran past the window's bottom with no
/// way to its last modes.
#[test]
fn the_brushs_blend_modes_scroll_with_a_finger_to_the_last() {
    let mut d = Desk::new();
    assert!(d.session.open_brush_editor());
    d.session.open_editor_picker(Some(tooncraft_core::Control::BlendMode));
    d.rest(3);
    let view = d.session.brush_editor().unwrap();
    let last = view.picker_groups.iter().flat_map(|g| &g.items).next_back().unwrap().clone();
    let count: usize = view.picker_groups.iter().map(|g| g.items.len()).sum();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SCREEN.0, SCREEN.1));
    assert!(d.words(&last, screen).is_none(), "{last} starts out of sight");
    let first = d.words(&view.picker_groups[0].items[0], screen).expect("the first in sight").center();
    let mut flicks = 0;
    while d.words(&last, screen).is_none() && flicks < 12 {
        d.flick((first.x, 700.0), (0.0, -300.0));
        d.rest(6);
        flicks += 1;
    }
    assert!(d.session.brush_editor().unwrap().picker.is_some(), "no flick picked one");
    d.rest(60);
    let at = d.words(&last, screen).unwrap_or_else(|| panic!("{last} out of reach")).center();
    d.tap((at.x, at.y));
    let view = d.session.brush_editor().unwrap();
    assert!(view.picker.is_none(), "picked");
    d.session.open_editor_picker(Some(tooncraft_core::Control::BlendMode));
    assert_eq!(d.session.brush_editor().unwrap().picker_chosen, Some(count as u32 - 1));
}

/// The timeline let go while moving (#109): it stopped dead. Its frames and its rows glide on; a tap
/// stops them, taking the playhead nowhere, and the next one does.
#[test]
fn the_timeline_glides_on_when_the_finger_lifts() {
    let mut d = Desk::new();
    d.session.set_timeline_expanded(true);
    for _ in 0..24 {
        d.session.add_layer();
    }
    d.rest(3);
    let scroll = |d: &Desk| (d.state.timeline_scroll, d.state.timeline_vscroll);
    assert_eq!(scroll(&d), (0.0, 0.0));
    let frame = d.session.timeline().frame;
    let cells = (900.0, SCREEN.1 - tooncraft_core::chrome::TIMELINE_BOTTOM - 100.0);
    // sideways
    d.flick(cells, (-240.0, 0.0));
    let dragged = scroll(&d).0;
    assert!((190.0..=240.0).contains(&dragged), "{dragged}");
    let mut at = vec![dragged];
    for _ in 0..80 {
        d.rest(1);
        at.push(scroll(&d).0);
    }
    assert!(at[2] > dragged + 25.0, "let go at {dragged}, it goes {:?}", &at[..4]);
    assert!(at.windows(2).all(|w| w[1] >= w[0]), "on, never back: {at:?}");
    let rested = at[80];
    assert_eq!(at[70], rested, "at rest within 3.5 s: {at:?}");
    assert_eq!(d.session.timeline().frame, frame, "a drag takes the playhead nowhere");
    // up and down, with a little of the way across
    d.flick(cells, (0.0, -90.0));
    let dragged = scroll(&d).1;
    assert!((60.0..=90.0).contains(&dragged), "{dragged}");
    d.rest(2);
    assert!(scroll(&d).1 > dragged + 15.0, "let go at {dragged}, now {}", scroll(&d).1);
    d.rest(80);
    // flicked back, a tap stops it where it is and does nothing else
    d.flick(cells, (240.0, 0.0));
    d.rest(1);
    let before = scroll(&d).0;
    d.tap(cells);
    let stopped = scroll(&d).0;
    assert!(stopped <= before && stopped > 0.0, "{stopped} from {before}");
    d.rest(4);
    assert_eq!(scroll(&d).0, stopped);
    assert_eq!((d.session.timeline().frame, d.state.popover), (frame, None), "the tap that stops it");
    d.tap(cells);
    assert!(d.session.timeline().frame > frame, "the next tap takes the playhead there");
}
