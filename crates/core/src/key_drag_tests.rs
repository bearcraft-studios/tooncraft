//! A ball keyed on the first and the last frame, then dragged on the last one, step by step as a
//! person does it: keys added from the timeline, the last frame tapped there, the ball dragged by a
//! finger. The drag lands on the last frame's key wherever on the ball the finger goes down (both
//! keys lie over each other on the ball's middle until one is moved).
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing, clippy::cast_possible_truncation)]

use std::sync::Arc;

use tooncraft_engine::geom::Vec2;
use tooncraft_engine::project::Project;
use tooncraft_engine::projfile::EditState;

use crate::editor::{GridWindow, Tool};
use crate::settings::Pref;
use crate::touch::{Phase, PointerEvent, PointerKind};
use crate::{Session, SettingsControl, chrome};

/// The last frame, the width of a frame's cell in the timeline.
const LAST: u32 = 12;
const CELL: f32 = 40.0;
/// The ball's middle on the canvas, and how far it is dragged.
const BALL: Vec2 = Vec2 { x: 80.0, y: 150.0 };
const ACROSS: f32 = 200.0;

/// A person with the app open, and the time on their clock.
struct Person {
    s: Arc<Session>,
    now: f64,
}

impl Person {
    /// The app on a screen, a ball (100 across) at the left of the canvas on a drawing up to the
    /// last frame, the timeline in keyframe mode, the transform tool in hand.
    fn new(width: f32, height: f32, density: f32) -> Person {
        let mut p = Project::new("ball", 400, 300, 24);
        let d = &mut p.scenes[0].layers[0].drawings[0];
        d.length = LAST;
        d.layers[0].pixels.paste(30, 100, 100, 100, &[0, 0, 0, 255].repeat(100 * 100));
        d.layers[0].settle_pivot();
        let s = Session::new();
        s.with(|st| st.editor.open(p, &EditState::default()));
        s.set_viewport(width, height, density, 0.0, 0.0, 0.0, 0.0);
        s.fit();
        s.settings_toggle(SettingsControl::Pref { pref: Pref::PixelEditSwitching }, false);
        s.set_keyframe_mode(true);
        s.tap_tool(Tool::Pointer);
        s.set_transform_snapping(false);
        Person { s, now: 0.0 }
    }

    fn finger(&mut self, phase: Phase, at: Vec2, after: f64) {
        self.now += after;
        let _ = self.s.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Touch,
            x: at.x,
            y: at.y,
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: self.now,
        });
    }

    /// Where canvas point `p` is on the screen.
    fn on_screen(&self, p: Vec2) -> Vec2 {
        let [a, b, c, d, e, f] = self.s.view_map()[..] else { panic!("a map") };
        Vec2::new(a * p.x + c * p.y + e, b * p.x + d * p.y + f)
    }

    /// A finger's drag from canvas point `from` to `to`.
    fn drag(&mut self, from: Vec2, to: Vec2) {
        let (a, b) = (self.on_screen(from), self.on_screen(to));
        self.finger(Phase::Down, a, 1.0);
        for k in 1..=8 {
            self.finger(Phase::Move, a.lerp(b, k as f32 / 8.0), 0.016);
        }
        self.finger(Phase::Up, b, 0.016);
    }

    /// The row's cell on `frame` tapped in the timeline.
    fn tap_frame(&mut self, frame: u32) {
        self.now += 1.0;
        let window = GridWindow { left: 0.0, width: 800.0, height: 400.0 };
        let x = chrome::frame_x(frame, CELL, 0.0) + CELL / 2.0;
        self.s.grid_press(x, chrome::TIMELINE_ROW / 2.0, CELL, window, self.now);
        let _ = self.s.grid_release(self.now + 0.05);
        assert_eq!(self.s.edit(|e| e.frame()), frame);
    }

    /// The property row's label tapped (unless selected), then the Add Keyframe button.
    fn add_keyframe(&self, row: &str) {
        let at = self.s.key_rows().iter().position(|r| r.label == row).unwrap();
        if !self.s.key_rows()[at].selected {
            self.s.tap_key_row(at as u32);
        }
        assert!(self.s.add_keyframe(), "a key added in {row}");
    }

    /// Where the ball is on `frame`, scrubbed to.
    fn ball_on(&self, frame: u32) -> Vec2 {
        self.s.go_to_frame(frame);
        let v = self.s.transform_values().unwrap();
        Vec2::new(v.x, v.y)
    }

    /// The ball keyed at the left on the first frame and on the last, which is the one shown.
    fn keyed_on_both_ends(&mut self) {
        self.tap_frame(1);
        self.add_keyframe("Position");
        self.tap_frame(LAST);
        self.add_keyframe("Position");
        assert_eq!(self.s.key_rows().iter().find(|r| r.label == "Position").unwrap().keys, [1, LAST]);
    }

    /// The ball stands at the left on the first frame and moves right up to the last.
    fn runs_to_the_right(&self, held: (f32, f32), how: &str) {
        let places: Vec<Vec2> = (1..=LAST).map(|f| self.ball_on(f)).collect();
        assert!(places[0].distance(BALL) < 0.01, "{how}: left on the first frame, not {places:?}");
        // (a key dragged goes under the finger, so further by as much as it was held off its middle)
        let off = Vec2::new(held.0, held.1).length() + 0.5;
        let end = places[places.len() - 1];
        assert!(end.distance(BALL + Vec2::new(ACROSS, 0.0)) < off, "{how}: right on the last frame, not {places:?}");
        assert!(places.windows(2).all(|w| w[1].x > w[0].x), "{how}: to the right all along, not {places:?}");
    }
}

/// The screens: a tablet's and a phone's.
const SCREENS: [(f32, f32, f32); 2] = [(1600.0, 2560.0, 2.0), (1080.0, 2340.0, 3.0)];

#[test]
fn a_ball_dragged_on_the_last_keyframe_moves_there_wherever_it_is_held() {
    for (w, h, density) in SCREENS {
        for held in [(0.0, 0.0), (4.0, -3.0), (-6.0, 5.0), (25.0, -20.0), (-28.0, 22.0)] {
            let how = format!("{w} x {h}, held {held:?} off its middle");
            let mut p = Person::new(w, h, density);
            p.keyed_on_both_ends();
            let from = BALL + Vec2::new(held.0, held.1);
            p.drag(from, from + Vec2::new(ACROSS, 0.0));
            p.runs_to_the_right(held, &how);
            // one undo step, back to both keys at the left
            assert!(p.s.undo());
            assert!([1, LAST].iter().all(|f| p.ball_on(*f).distance(BALL) < 0.01), "{how}: undone");
        }
    }
}

#[test]
fn a_ball_still_held_when_the_first_frame_is_jumped_to_keeps_the_last_ones_move() {
    for held in [(0.0, 0.0), (25.0, -20.0)] {
        let mut p = Person::new(1600.0, 2560.0, 2.0);
        p.keyed_on_both_ends();
        let from = BALL + Vec2::new(held.0, held.1);
        let (a, b) = (p.on_screen(from), p.on_screen(from + Vec2::new(ACROSS, 0.0)));
        p.finger(Phase::Down, a, 1.0);
        p.finger(Phase::Move, a.lerp(b, 0.5), 0.016);
        p.finger(Phase::Move, b, 0.016);
        // the other hand is quicker than the lift
        p.s.fast_reverse();
        p.finger(Phase::Move, b + Vec2::new(1.0, 0.0), 0.016);
        p.finger(Phase::Up, b, 0.016);
        p.runs_to_the_right(held, &format!("held {held:?} off its middle"));
    }
}

#[test]
fn a_ball_keyed_on_both_ends_and_dragged_between_is_keyed_there() {
    for held in [(0.0, 0.0), (25.0, -20.0)] {
        let mut p = Person::new(1600.0, 2560.0, 2.0);
        p.keyed_on_both_ends();
        p.tap_frame(6);
        let from = BALL + Vec2::new(held.0, held.1);
        p.drag(from, from + Vec2::new(ACROSS, 0.0));
        assert_eq!(p.s.key_rows().iter().find(|r| r.label == "Position").unwrap().keys, [1, 6, LAST]);
        assert!([1, LAST].iter().all(|f| p.ball_on(*f).distance(BALL) < 0.01), "held {held:?}: the ends stay");
        assert!(p.ball_on(6).distance(BALL + Vec2::new(ACROSS, 0.0)) < 0.5, "held {held:?}");
    }
}
