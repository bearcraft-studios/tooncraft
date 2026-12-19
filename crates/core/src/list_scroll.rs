//! A list scrolled on the desktop, whatever draws it: under the wheel, and by a press (a finger's, a
//! pen's or the mouse's) dragged along it, which sends it gliding on once let go while moving. A
//! press's tremble is no scroll, a press on a gliding list stops it, and it stops at its ends. The
//! glide's numbers are [`crate::chrome::fling_velocity`]'s and [`crate::chrome::fling_step`]'s, the
//! tablet's; the way a press goes is told as beside a slider ([`slider_drag`]).

use crate::chrome::cards::{SliderDrag, slider_drag};
use crate::chrome::{fling_step, fling_velocity};

/// How long a finger rests on a cell of a list before it lifts the cell (seconds), as a row's: moved
/// sooner, it scrolls the list.
pub const CELL_HOLD: f64 = crate::editor::reorder::HOLD_SECONDS;

/// A glide ends when something else moves the list this far from where the glide left it (units).
const MOVED_AWAY: f32 = 0.5;
/// The longest a frame takes that a drag is still followed through (seconds; 20 a second take 0.05).
const SLOW_FRAME: f64 = 0.06;
/// The most places kept of a drag, to tell its speed by.
const SAMPLES: usize = 64;

/// What a frame brings a list.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScrollInput {
    /// A press on the list, nothing lying over it there, went down.
    pub pressed: bool,
    /// The press is still down.
    pub down: bool,
    /// Where the pointer is along the list and across it (none when it has gone).
    pub at: Option<(f32, f32)>,
    /// How far the wheel turned the list on (below 0 back).
    pub wheel: f32,
    /// A press that is on something in the list with a say of its own (a row that can be dragged):
    /// whether it scrolls the list now. None: on nothing such.
    pub held: Option<bool>,
    /// How far the list scrolls at most.
    pub most: f32,
    /// The frame's time (seconds).
    pub now: f64,
}

/// A press on the list.
#[derive(Clone, Debug)]
struct Press {
    start: (f32, f32),
    last: f32,
    seen: f64,
    way: SliderDrag,
    /// A control took it for itself.
    taken: bool,
    /// Let go this frame: kept to its end for what is drawn in the list, gone in the next.
    over: bool,
    /// How far it had scrolled the list, and when.
    times: Vec<f64>,
    offsets: Vec<f32>,
}

/// One list's scrolling between frames: the press on it and its glide.
#[derive(Clone, Debug, Default)]
pub struct ListScroll {
    press: Option<Press>,
    /// Units a second (0: at rest), as of `stepped`, and the scroll it left then.
    glide: f32,
    stepped: f64,
    left: f32,
}

impl ListScroll {
    /// The scroll after a frame's `input`, from `scroll`.
    pub fn frame(&mut self, scroll: f32, input: ScrollInput) -> f32 {
        let most = if input.most.is_finite() { input.most.max(0.0) } else { 0.0 };
        let kept = |v: f32| if v.is_finite() { v.clamp(0.0, most) } else { 0.0 };
        let mut scroll = kept(scroll);
        if self.press.as_ref().is_some_and(|p| p.over) {
            self.press = None;
        }
        // a row brought into sight, a button's jump: the glide has nothing left to say
        if (scroll - self.left).abs() > MOVED_AWAY {
            self.glide = 0.0;
        }
        if input.wheel != 0.0 && input.wheel.is_finite() {
            self.glide = 0.0;
            scroll = kept(scroll + input.wheel);
        }
        if input.pressed
            && let Some(at) = input.at
        {
            self.glide = 0.0;
            self.press = Some(Press {
                start: at,
                last: at.0,
                seen: input.now,
                way: SliderDrag::Undecided,
                taken: false,
                over: false,
                times: Vec::new(),
                offsets: Vec::new(),
            });
        }
        if let Some(p) = self.press.as_mut() {
            if let Some(by) = p.moved(&input, most > 0.5) {
                scroll = kept(scroll + by);
            }
            if !input.down {
                p.over = true;
                self.glide = p.speed(&input);
                self.stepped = input.now;
            }
        }
        if self.glide != 0.0 {
            let step = fling_step(self.glide, (input.now - self.stepped) as f32);
            let to = scroll + step.distance;
            scroll = kept(to);
            // stopped by itself, or by the list's end
            self.glide = if scroll == to { step.velocity } else { 0.0 };
            self.stepped = input.now;
        }
        self.left = scroll;
        scroll
    }

    /// Whether the list glides on by itself: the next press on it stops it, and does nothing else.
    pub fn gliding(&self) -> bool {
        self.glide != 0.0
    }

    /// The glide ends here.
    pub fn stop(&mut self) {
        self.glide = 0.0;
    }

    /// The way the press on the list goes (none: no press on it): along it scrolls, across it is a
    /// slider's, or not told yet.
    pub fn way(&self) -> Option<SliderDrag> {
        self.press.as_ref().map(|p| p.way)
    }

    /// Whether a control took the press on the list.
    pub fn taken(&self) -> bool {
        self.press.as_ref().is_some_and(|p| p.taken)
    }

    /// Something in the list took the press on it: it never scrolls.
    pub fn take(&mut self) {
        if let Some(p) = self.press.as_mut() {
            p.taken = true;
        }
    }
}

impl Press {
    fn scrolls(&self, input: &ScrollInput) -> bool {
        self.way == SliderDrag::Scroll && !self.taken && input.held != Some(false)
    }

    /// How far the press moves the list this frame (none: it doesn't). It follows the pointer from
    /// where it was once told a scroll, so nothing jumps.
    fn moved(&mut self, input: &ScrollInput, can_scroll: bool) -> Option<f32> {
        let (along, across) = input.at.unwrap_or((self.last, self.start.1));
        if input.held == Some(true) {
            self.way = SliderDrag::Scroll;
        } else if self.way == SliderDrag::Undecided {
            self.way = slider_drag(across - self.start.1, along - self.start.0, can_scroll);
        }
        let by = self.last - along;
        let seen = std::mem::replace(&mut self.seen, input.now);
        self.last = along;
        if !self.scrolls(input) {
            self.times.clear();
            self.offsets.clear();
            return None;
        }
        if self.times.is_empty() {
            self.times.push(seen);
            self.offsets.push(0.0);
        } else if self.times.len() >= SAMPLES {
            self.times.remove(0);
            self.offsets.remove(0);
        }
        let gone = self.offsets.last().copied().unwrap_or(0.0);
        self.times.push(input.now);
        self.offsets.push(gone + by);
        Some(by)
    }

    /// How fast the press scrolled the list as it was let go.
    fn speed(&self, input: &ScrollInput) -> f32 {
        if !self.scrolls(input) {
            return 0.0;
        }
        let (mut times, mut offsets) = (self.times.clone(), self.offsets.clone());
        // the lift is told a frame after the last move: it left as it moved, unless that was long ago
        // (nothing drawn while it was held still). Counted as held still for that frame, a drag on a
        // slow machine stopped dead
        if let (&[.., a, b], &[.., t, u]) = (offsets.as_slice(), times.as_slice())
            && a == b
            && u - t < SLOW_FRAME
        {
            times.pop();
            offsets.pop();
        }
        fling_velocity(times, offsets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::{FLING_DECAY, FLING_STOP};

    const FRAME: f64 = 1.0 / 60.0;

    /// A list 2000 units long past what it shows, driven at 60 frames a second.
    struct Run {
        list: ListScroll,
        scroll: f32,
        now: f64,
        most: f32,
    }

    impl Run {
        fn at(scroll: f32) -> Run {
            let mut r = Run { list: ListScroll::default(), scroll, now: 10.0, most: 2000.0 };
            r.rest(1);
            r
        }

        fn step(&mut self, input: ScrollInput) -> f32 {
            self.now += FRAME;
            self.scroll = self.list.frame(self.scroll, ScrollInput { most: self.most, now: self.now, ..input });
            self.scroll
        }

        fn rest(&mut self, frames: usize) -> f32 {
            for _ in 0..frames {
                self.step(ScrollInput::default());
            }
            self.scroll
        }

        fn press(&mut self, along: f32) {
            self.step(ScrollInput { pressed: true, down: true, at: Some((along, 0.0)), ..Default::default() });
        }

        fn to(&mut self, along: f32, across: f32) -> f32 {
            self.step(ScrollInput { down: true, at: Some((along, across)), ..Default::default() })
        }

        fn lift(&mut self, along: f32) -> f32 {
            self.step(ScrollInput { at: Some((along, 0.0)), ..Default::default() })
        }

        /// A flick of `by` units a frame for `frames`, let go while moving.
        fn flick(&mut self, by: f32, frames: usize) -> f32 {
            self.press(400.0);
            for k in 1..=frames {
                self.to(400.0 - by * k as f32, 0.0);
            }
            self.lift(400.0 - by * frames as f32)
        }
    }

    #[test]
    fn a_drag_follows_the_pointer_once_its_way_is_told_and_one_held_still_before_the_lift_stays() {
        let mut r = Run::at(100.0);
        r.press(400.0);
        // within the slop nothing moves; past it the list follows from there
        assert_eq!(r.to(394.0, 0.0), 100.0);
        assert_eq!(r.to(388.0, 0.0), 106.0);
        assert_eq!(r.list.way(), Some(SliderDrag::Scroll));
        assert_eq!(r.to(368.0, 40.0), 126.0);
        // the other way too
        assert_eq!(r.to(378.0, 40.0), 116.0);
        for _ in 0..8 {
            r.to(378.0, 40.0);
        }
        assert_eq!(r.lift(378.0), 116.0);
        assert!(!r.list.gliding());
        assert_eq!(r.rest(30), 116.0);
        assert_eq!(r.list.way(), None);
    }

    #[test]
    fn a_list_let_go_while_moving_glides_on_as_the_tablets_do_and_comes_to_rest() {
        let mut r = Run::at(100.0);
        let lifted = r.flick(20.0, 6);
        assert_eq!(lifted, 220.0);
        assert!(r.list.gliding());
        // at 20 units a frame, 1200 a second
        let (mut last, mut steps, mut frames) = (lifted, Vec::new(), 0);
        while r.list.gliding() {
            let now = r.rest(1);
            steps.push(now - last);
            last = now;
            frames += 1;
            assert!(frames < 240, "still going after 4 s");
        }
        // slower each frame by the tablets' share, half a unit a unit a second all told
        let share = FLING_DECAY.powf(1000.0 / 60.0);
        for w in steps.windows(2).take(60) {
            assert!((w[1] / w[0] - share).abs() < 0.01, "{w:?}");
        }
        let speed = steps[0] / ((1.0 - share) / -(FLING_DECAY.ln() * 1000.0));
        assert!((speed - 1200.0).abs() < 10.0, "{speed}");
        let went = last - lifted;
        assert!((went - (speed - FLING_STOP) * 0.4995).abs() < 2.0, "{went} at {speed}");
        // and stays there
        assert_eq!(r.rest(60), last);
        eprintln!("let go at {speed:.0} units a second: {went:.0} on, at rest after {:.2} s", frames as f64 * FRAME);
    }

    /// At 20 frames a second (a slow tablet PC) the lift comes a whole frame after the last move: the
    /// list still goes on as fast as the finger did. Held still with nothing drawn till the lift, it
    /// stays.
    #[test]
    fn on_a_slow_machine_it_glides_on_as_fast_as_the_finger_went() {
        for (pause, glides) in [(0.05, true), (0.4, false)] {
            let (mut list, mut scroll, mut now) = (ListScroll::default(), 0.0, 5.0);
            let mut step = |along: f32, pressed: bool, down: bool, dt: f64| {
                now += dt;
                let at = Some((along, 0.0));
                scroll = list.frame(scroll, ScrollInput { pressed, down, at, most: 5000.0, now, ..Default::default() });
                (scroll, list.gliding())
            };
            step(900.0, true, true, 0.05);
            for k in 1..=5 {
                step(900.0 - 40.0 * k as f32, false, true, 0.05);
            }
            assert_eq!(step(700.0, false, false, pause), (200.0, glides), "after {pause}");
            let (at, _) = step(700.0, false, false, 0.05);
            // 800 units a second: 38 in the next frame
            let want = if glides { 238.0 } else { 200.0 };
            assert!((at - want).abs() < 1.0, "after {pause}: {at}");
        }
    }

    #[test]
    fn a_taps_tremble_neither_scrolls_nor_glides() {
        let mut r = Run::at(300.0);
        r.press(400.0);
        for d in [3.0, -4.0, 6.0, -5.0, 7.0] {
            assert_eq!(r.to(400.0 + d, d), 300.0);
        }
        assert_eq!(r.lift(407.0), 300.0);
        assert!(!r.list.gliding());
        assert_eq!(r.rest(30), 300.0);
    }

    #[test]
    fn a_press_stops_a_glide_and_its_tremble_does_not_start_another() {
        let mut r = Run::at(100.0);
        r.flick(20.0, 6);
        r.rest(10);
        let before = r.scroll;
        r.press(200.0);
        assert!(!r.list.gliding());
        assert_eq!(r.scroll, before);
        r.to(203.0, 1.0);
        r.lift(205.0);
        assert!(!r.list.gliding());
        assert_eq!(r.rest(30), before);
        // a second flick after one goes on from there
        r.flick(20.0, 6);
        assert!(r.list.gliding());
        assert!(r.rest(10) > before + 120.0);
    }

    #[test]
    fn it_stops_at_its_ends() {
        let mut r = Run::at(1900.0);
        r.flick(30.0, 3);
        r.rest(40);
        assert_eq!((r.scroll, r.list.gliding()), (2000.0, false));
        let mut r = Run::at(80.0);
        r.flick(-30.0, 3);
        r.rest(40);
        assert_eq!((r.scroll, r.list.gliding()), (0.0, false));
        // all in sight: a press goes to what is under it
        r.most = 0.0;
        r.flick(-30.0, 3);
        assert_eq!((r.rest(10), r.list.gliding()), (0.0, false));
        // shortened while gliding (a row deleted): held at its new end
        let mut r = Run::at(900.0);
        r.flick(20.0, 6);
        r.most = 600.0;
        assert_eq!(r.rest(2), 600.0);
        assert!(!r.list.gliding());
    }

    #[test]
    fn the_wheel_turns_it_by_its_notch_alone_and_stops_a_glide() {
        let mut r = Run::at(100.0);
        assert_eq!(r.step(ScrollInput { wheel: 50.0, ..Default::default() }), 150.0);
        assert_eq!(r.rest(30), 150.0);
        assert_eq!(r.step(ScrollInput { wheel: f32::NAN, ..Default::default() }), 150.0);
        assert_eq!(r.step(ScrollInput { wheel: -900.0, ..Default::default() }), 0.0);
        r.flick(20.0, 6);
        r.rest(5);
        let at = r.scroll;
        assert_eq!(r.step(ScrollInput { wheel: -10.0, ..Default::default() }), at - 10.0);
        assert_eq!(r.rest(30), at - 10.0);
    }

    #[test]
    fn moved_by_something_else_it_glides_no_more() {
        let mut r = Run::at(100.0);
        r.flick(20.0, 6);
        r.rest(5);
        r.scroll = 0.0;
        assert_eq!(r.rest(30), 0.0);
    }

    #[test]
    fn a_press_across_or_taken_by_a_control_never_scrolls() {
        // across: a slider's, whatever it does after
        let mut r = Run::at(100.0);
        r.press(400.0);
        r.to(398.0, 30.0);
        assert_eq!(r.list.way(), Some(SliderDrag::Slider));
        r.to(300.0, 40.0);
        assert_eq!((r.lift(250.0), r.list.gliding()), (100.0, false));
        // taken as it went down (a slider's knob)
        r.press(400.0);
        r.list.take();
        r.to(340.0, 0.0);
        r.to(280.0, 0.0);
        assert_eq!((r.lift(220.0), r.list.gliding()), (100.0, false));
    }

    #[test]
    fn a_row_that_can_be_dragged_says_whether_its_press_scrolls() {
        let held = |r: &mut Run, along: f32, down: bool, held: bool| {
            r.step(ScrollInput { down, at: Some((along, 0.0)), held: Some(held), ..Default::default() })
        };
        // lifted and dragged: the list stays, at the lift too
        let mut r = Run::at(100.0);
        r.press(400.0);
        for k in 1..=6 {
            assert_eq!(held(&mut r, 400.0 - 20.0 * k as f32, true, false), 100.0);
        }
        assert_eq!((held(&mut r, 280.0, false, false), r.list.gliding()), (100.0, false));
        // moved before its hold: it scrolls from where it was told to, and glides on
        r.press(400.0);
        assert_eq!(held(&mut r, 380.0, true, false), 100.0);
        assert_eq!(held(&mut r, 360.0, true, true), 120.0);
        assert_eq!(held(&mut r, 340.0, true, true), 140.0);
        held(&mut r, 340.0, false, true);
        assert!(r.list.gliding());
        assert!(r.rest(5) > 160.0);
    }

    #[test]
    fn the_frame_rate_does_not_change_how_far_a_flick_goes() {
        let flick = |fps: f64| {
            let (mut list, mut scroll, mut now) = (ListScroll::default(), 0.0, 5.0);
            let mut step = |list: &mut ListScroll, scroll: &mut f32, input: ScrollInput| {
                now += 1.0 / fps;
                *scroll = list.frame(*scroll, ScrollInput { most: 5000.0, now, ..input });
            };
            let at = |k: usize| Some((1000.0 - 1200.0 / fps as f32 * k as f32, 0.0));
            step(&mut list, &mut scroll, ScrollInput { pressed: true, down: true, at: at(0), ..Default::default() });
            let frames = (fps * 0.2) as usize;
            for k in 1..=frames {
                step(&mut list, &mut scroll, ScrollInput { down: true, at: at(k), ..Default::default() });
            }
            // (let go as it moves)
            step(&mut list, &mut scroll, ScrollInput { at: at(frames + 1), ..Default::default() });
            let lifted = scroll;
            while list.gliding() {
                step(&mut list, &mut scroll, ScrollInput::default());
            }
            scroll - lifted
        };
        let (slow, fast) = (flick(60.0), flick(120.0));
        assert!((slow - fast).abs() < 0.05 * fast, "{slow} at 60 Hz, {fast} at 120");
        assert!(slow > 400.0, "{slow}");
    }
}
