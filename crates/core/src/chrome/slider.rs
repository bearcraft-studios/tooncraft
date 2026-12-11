//! A settings card's slider while a press holds it, as the reference's sliders go: the knob grows
//! from its 12 at rest to 30 while held (and back when let go) over a tenth of a second; the further
//! the finger goes up or down from the track, the finer the knob moves (every 40 points one level
//! more, up to nine, each stretching the track by three quarters of itself again), the value never
//! jumping as the level changes; and let go, the value the finger set in its last moments (younger
//! than 0.033 s for a finger, 0.005 s for a pen) is dropped for the one before, so lifting doesn't
//! nudge it. The interfaces keep the [`SliderGrip`] a press gives and hand it back with each move.
//!
//! The top bar's sliders (Size, Strength, the fill tool's Threshold) go the same way with a knob 30
//! at rest and held, its middle travelling from half a knob in from the slider's left to half a
//! knob in from its right; a press on the knob holds it where it was taken, anywhere else it jumps
//! to the finger. A press on the knob let go within 0.3 s, the value never more than 0.02 from
//! where it was, is a tap: the value goes back to what it was before the press.

use super::cards::{ROW_PAD, SLIDER_KNOB};
use crate::chrome::SLIDER_THUMB;

/// The knob while held, and how long it takes to grow to it or shrink back.
pub const SLIDER_KNOB_HELD: f32 = 30.0;
pub const SLIDER_KNOB_SECONDS: f64 = 0.1;
/// The finer levels: one more each this far up or down from the track's middle, at most this
/// many, each stretching the track by this share of itself.
pub const SLIDER_FINE_STEP: f32 = 40.0;
pub const SLIDER_FINE_LEVELS: u32 = 9;
pub const SLIDER_FINE_STRETCH: f32 = 0.75;
/// How many recent values a press keeps, and how young a value is dropped at the lift (a finger,
/// a pen).
pub const SLIDER_RECENT: usize = 5;
pub const SLIDER_LIFT_FINGER: f64 = 0.033;
pub const SLIDER_LIFT_PEN: f64 = 0.005;
/// A press on a top bar slider's knob is a tap while the value stays this near where it was and
/// it is let go this soon.
pub const BAR_TAP_CHANGE: f32 = 0.02;
pub const BAR_TAP_SECONDS: f64 = 0.3;

/// A slider held by a press: the knob held `held` right of its middle (from
/// [`super::cards::slider_press`], 0 when it jumped to the finger), how fine it moves now
/// (`level`, 0: it follows the finger), where its stretched track starts (`origin`, moved so the
/// value stays when the level changes), the value it set last (`t`, 0 … 1) and its last few values
/// with their times (seconds), oldest first; then the value before the press (`before`), whether
/// the press went down on the knob (`on_knob`), when (`since`), and whether it has gone past a tap
/// (`moved`: the value more than [`BAR_TAP_CHANGE`] from `before`, or held longer than
/// [`BAR_TAP_SECONDS`]).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SliderGrip {
    pub held: f32,
    pub level: u32,
    pub origin: f32,
    pub t: f32,
    pub times: Vec<f64>,
    pub values: Vec<f32>,
    pub before: f32,
    pub on_knob: bool,
    pub since: f64,
    pub moved: bool,
}

/// A top bar slider let go: the value it keeps, and whether the press was a tap on its knob (the
/// value back to what it was; the Size and Strength sliders' preview stays open to type into).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct BarSliderLift {
    pub value: f32,
    pub tap: bool,
}

/// The knob's travel on a card `width` wide: from its middle's first place, how far.
fn travel(width: f32) -> (f32, f32) {
    let from = ROW_PAD + SLIDER_KNOB / 2.0;
    (from, (width - 2.0 * from).max(1e-6))
}

fn keep(grip: &mut SliderGrip, now: f64) {
    grip.times.push(now);
    grip.values.push(grip.t);
    while grip.times.len() > SLIDER_RECENT {
        grip.times.remove(0);
        grip.values.remove(0);
    }
}

/// A press took a slider's knob at time `now`, the knob held `held` right of its middle, the value
/// (after any jump to the finger) `t`.
#[uniffi::export]
pub fn slider_grip(t: f32, held: f32, now: f64) -> SliderGrip {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    let held = if held.is_finite() { held } else { 0.0 };
    let mut grip = SliderGrip {
        held,
        level: 0,
        origin: 0.0,
        t,
        times: Vec::new(),
        values: Vec::new(),
        before: t,
        on_knob: false,
        since: now,
        moved: false,
    };
    keep(&mut grip, now);
    grip
}

/// The finger holding `grip` on a card `width` wide is at `x` from the card's left and `y` from the
/// track's middle at time `now`: the grip with the value it sets (its `t`). Up or down from the
/// track the knob moves finer; back at the plain level with the value at an end and the finger past
/// it, the knob meets the finger again.
#[uniffi::export]
pub fn slider_follow(grip: SliderGrip, width: f32, x: f32, y: f32, now: f64) -> SliderGrip {
    let (from, plain) = travel(width);
    slider_follow_along(grip, from, plain, x, y, now)
}

/// [`slider_follow`] for a slider whose knob's middle travels `length` from `from` (the brush
/// editor's, along its whole track): the finger at `x` across and `y` from the track's middle.
#[uniffi::export]
pub fn slider_follow_along(grip: SliderGrip, from: f32, length: f32, x: f32, y: f32, now: f64) -> SliderGrip {
    let mut grip = grip;
    if !(x.is_finite() && y.is_finite() && from.is_finite() && length.is_finite()) {
        return grip;
    }
    let plain = length.max(1e-6);
    let level = ((y.abs() / SLIDER_FINE_STEP).floor() as u32).min(SLIDER_FINE_LEVELS);
    let span = plain * (1.0 + SLIDER_FINE_STRETCH * level as f32);
    // where the knob's middle would be on the plain track, from its first place
    let at = x - grip.held - from;
    if level != grip.level {
        grip.origin = at - grip.t * span;
        grip.level = level;
    }
    let mut t = ((at - grip.origin) / span).clamp(0.0, 1.0);
    if level == 0 && grip.origin != 0.0 {
        let under = at / plain;
        if (t <= 0.0 && under <= 0.0) || (t >= 1.0 && under >= 1.0) {
            grip.origin = 0.0;
            t = under.clamp(0.0, 1.0);
        }
    }
    grip.t = t;
    keep(&mut grip, now);
    grip
}

/// The value a slider held by `grip` keeps when let go at time `now` (by a `pen` or a finger): the
/// newest one set before the lift's last moments (the oldest kept when they all are that young).
#[uniffi::export]
pub fn slider_lift(grip: SliderGrip, now: f64, pen: bool) -> f32 {
    let young = if pen { SLIDER_LIFT_PEN } else { SLIDER_LIFT_FINGER };
    let settled = grip.times.iter().zip(&grip.values).rev().find(|(at, _)| now - **at >= young).map(|(_, v)| *v);
    settled.or(grip.values.first().copied()).unwrap_or(grip.t)
}

/// The knob's size (its diameter) at time `now`: growing to [`SLIDER_KNOB_HELD`] from a press at
/// `since` while `held`, else shrinking back to its 12 from the lift at `since` (ease in and out).
#[uniffi::export]
pub fn slider_knob_size(held: bool, since: f64, now: f64) -> f32 {
    let t = if SLIDER_KNOB_SECONDS <= 0.0 { 1.0 } else { ((now - since) / SLIDER_KNOB_SECONDS).clamp(0.0, 1.0) as f32 };
    let t = if t.is_finite() { t } else { 1.0 };
    let eased = crate::editor::reorder::ease_in_out(t);
    let (a, b) = if held { (SLIDER_KNOB, SLIDER_KNOB_HELD) } else { (SLIDER_KNOB_HELD, SLIDER_KNOB) };
    a + (b - a) * eased
}

/// The knob's travel on a top bar slider `width` wide: from its middle's first place, how far.
fn bar_travel(width: f32) -> (f32, f32) {
    let from = SLIDER_THUMB / 2.0;
    (from, (width - SLIDER_THUMB).max(1e-6))
}

/// A top bar slider's knob's middle from the slider's left on a slider `width` wide set at `t`.
#[uniffi::export]
pub fn bar_slider_knob_x(width: f32, t: f32) -> f32 {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    let (from, length) = bar_travel(width);
    from + length * t
}

/// Whether a press that has set `grip`'s value is still a tap at time `now`.
fn note_moved(grip: &mut SliderGrip, now: f64) {
    if !grip.moved && ((grip.t - grip.before).abs() > BAR_TAP_CHANGE || now - grip.since > BAR_TAP_SECONDS) {
        grip.moved = true;
    }
}

/// A press at time `now` on a top bar slider `width` wide set at `t`, `x` from its left and `y`
/// from its middle: on the knob it holds the knob where it took it, anywhere else the knob jumps
/// to the finger (the grip's `t`, the value to set now). On a screen where small targets grow
/// (`growth` past 1, see [`crate::interface_size::touch_growth`]) the knob holds a press that much
/// further round it.
#[uniffi::export]
pub fn bar_slider_grip(width: f32, t: f32, x: f32, y: f32, now: f64, growth: f32) -> SliderGrip {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    let (from, length) = bar_travel(width);
    let off = if x.is_finite() { x - bar_slider_knob_x(width, t) } else { 0.0 };
    let g = if growth.is_finite() { growth.max(1.0) } else { 1.0 };
    let half = SLIDER_THUMB / 2.0 * g;
    let on_knob = x.is_finite() && y.is_finite() && off.abs() <= half && y.abs() <= half;
    let (start, held) = if on_knob {
        (t, off)
    } else if x.is_finite() {
        (((x - from) / length).clamp(0.0, 1.0), 0.0)
    } else {
        (t, 0.0)
    };
    let mut grip = slider_grip(start, held, now);
    grip.before = t;
    grip.on_knob = on_knob;
    note_moved(&mut grip, now);
    grip
}

/// The finger holding a top bar slider `width` wide by `grip` is at `x` from its left and `y` from
/// its middle at time `now`: the grip with the value it sets (finer the further up or down).
#[uniffi::export]
pub fn bar_slider_follow(grip: SliderGrip, width: f32, x: f32, y: f32, now: f64) -> SliderGrip {
    let (from, length) = bar_travel(width);
    let mut grip = slider_follow_along(grip, from, length, x, y, now);
    note_moved(&mut grip, now);
    grip
}

/// A top bar slider held by `grip` let go at time `now` (by a `pen` or a finger): the value it
/// keeps (its lift's last moments dropped, as [`slider_lift`]), or, a tap on its knob, the value
/// it had before the press.
#[uniffi::export]
pub fn bar_slider_lift(grip: SliderGrip, now: f64, pen: bool) -> BarSliderLift {
    let value = slider_lift(grip.clone(), now, pen);
    let mut grip = grip;
    grip.t = value;
    note_moved(&mut grip, now);
    let tap = grip.on_knob && !grip.moved;
    BarSliderLift { value: if tap { grip.before } else { value }, tap }
}

/// What a settings card slider's value counts in, for a number typed into the field its value is
/// written in (a tap on the value opens it, as on every card slider).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ValueUnit {
    /// A plain number (whole numbers, turns a second, a count of frames).
    Plain,
    /// Pixels, written with "px".
    Pixels,
    /// A share of one written as a percentage: 50 typed is a half.
    Percent,
    /// An angle kept in radians and written in degrees: 90 typed is a quarter turn.
    Degrees,
    /// Decibels, written with "dB".
    Decibels,
}

/// The number typed into a value field: spaces round it and the unit written after it left out,
/// a comma read as the decimal point. None when the text holds no finite number.
pub(crate) fn typed_number(text: &str) -> Option<f32> {
    let number = text.trim().trim_end_matches(|c: char| c.is_alphabetic() || c.is_whitespace() || c == '%' || c == '°');
    let v: f32 = number.trim_end().replace(',', ".").parse().ok()?;
    v.is_finite().then_some(v)
}

/// Where a number typed into a card slider's value field puts the slider (0 … 1 along it, from
/// `min` to `max`): the number in `text` (spaces round it and the unit written after it left out,
/// a comma read as the decimal point) counted in `unit`, held within the slider's range. None when
/// the text holds no finite number: the value then stays as it was.
#[uniffi::export]
pub fn slider_typed(unit: ValueUnit, min: f32, max: f32, text: String) -> Option<f32> {
    let v = typed_number(&text)?;
    let v = match unit {
        ValueUnit::Percent => v / 100.0,
        ValueUnit::Degrees => v.to_radians(),
        ValueUnit::Plain | ValueUnit::Pixels | ValueUnit::Decibels => v,
    };
    if !v.is_finite() {
        return None;
    }
    let (lo, hi) = (min.min(max), min.max(max));
    let span = hi - lo;
    if span.is_finite() && span > 0.0 { Some(((v.clamp(lo, hi) - lo) / span).clamp(0.0, 1.0)) } else { Some(0.0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::cards::{slider_knob_x, slider_value_at};

    #[test]
    fn a_typed_value_is_read_in_its_units_and_held_within_the_range() {
        let near = |got: Option<f32>, want: f32| got.is_some_and(|t| (t - want).abs() < 1e-5);
        // percentages are shares of one, with or without their sign and spaces
        assert!(near(slider_typed(ValueUnit::Percent, 0.0, 1.0, "50%".into()), 0.5));
        assert!(near(slider_typed(ValueUnit::Percent, 0.0, 1.0, " 37 % ".into()), 0.37));
        assert!(near(slider_typed(ValueUnit::Percent, 0.0, 2.5, "250".into()), 1.0));
        // pixels, a comma as the decimal point, out of range held at the ends
        assert!(near(slider_typed(ValueUnit::Pixels, 0.0, 256.0, "20px".into()), 20.0 / 256.0));
        assert!(near(slider_typed(ValueUnit::Pixels, 0.0, 256.0, "12,5".into()), 12.5 / 256.0));
        assert!(near(slider_typed(ValueUnit::Pixels, 0.0, 256.0, "400".into()), 1.0));
        assert!(near(slider_typed(ValueUnit::Pixels, -64.0, 64.0, "-100 px".into()), 0.0));
        assert!(near(slider_typed(ValueUnit::Plain, 0.0, 10.0, "1e9".into()), 1.0));
        // degrees into radians
        let pi = std::f32::consts::PI;
        assert!(near(slider_typed(ValueUnit::Degrees, -pi, pi, "45°".into()), 0.625));
        assert!(near(slider_typed(ValueUnit::Degrees, -pi, pi, "-90".into()), 0.25));
        // decibels and plain numbers (a unit left in the field is left out)
        assert!(near(slider_typed(ValueUnit::Decibels, -60.0, 0.0, "-12 dB".into()), 0.8));
        assert!(near(slider_typed(ValueUnit::Plain, 0.0, 4.0, "1.5 turns per second".into()), 0.375));
        // no number: nothing changes
        for text in ["", "  ", "abc", "Muted", "nan", "inf", "-", "%", "1.2.3"] {
            assert_eq!(slider_typed(ValueUnit::Plain, 0.0, 1.0, text.into()), None, "{text:?}");
        }
        // a slider without a range sits at its start
        assert_eq!(slider_typed(ValueUnit::Plain, 3.0, 3.0, "7".into()), Some(0.0));
    }

    const W: f32 = 270.0;

    /// A press at `x` (the knob jumping there) followed through `moves` (x, y) a frame apart.
    fn drag(x: f32, moves: &[(f32, f32)]) -> SliderGrip {
        let mut grip = slider_grip(slider_value_at(W, x), 0.0, 0.0);
        for (i, (mx, my)) in moves.iter().enumerate() {
            grip = slider_follow(grip, W, *mx, *my, 0.016 * (i + 1) as f64);
        }
        grip
    }

    #[test]
    fn up_or_down_from_the_track_the_knob_moves_finer_and_never_jumps() {
        let (from, plain) = travel(W);
        // on the track: the knob follows the finger
        let g = drag(100.0, &[(150.0, 0.0), (160.0, 39.0)]);
        assert_eq!(g.level, 0);
        assert!((slider_knob_x(W, g.t) - 160.0).abs() < 1e-3);
        // 40 above: level 1, nothing moves at the change; then 30 across moves it 30 / 1.75 of the
        // plain track's worth
        let g = slider_follow(g, W, 160.0, -40.0, 1.0);
        assert_eq!(g.level, 1);
        assert!((slider_knob_x(W, g.t) - 160.0).abs() < 1e-3);
        let before = g.t;
        let g = slider_follow(g, W, 190.0, -45.0, 1.1);
        assert!(((g.t - before) * plain - 30.0 / 1.75).abs() < 1e-3, "{}", (g.t - before) * plain);
        // far up: nine levels at most (×7.75)
        let g = slider_follow(g, W, 190.0, -1000.0, 1.2);
        assert_eq!(g.level, SLIDER_FINE_LEVELS);
        let before = g.t;
        let g = slider_follow(g, W, 221.0, -1000.0, 1.3);
        assert!(((g.t - before) * plain - 31.0 / 7.75).abs() < 1e-3);
        // back on the track the value stays where it was, then moves one to one again
        let g = slider_follow(g, W, 221.0, 3.0, 1.4);
        assert_eq!(g.level, 0);
        assert!((g.t - before - 31.0 / 7.75 / plain).abs() < 1e-5);
        let t0 = g.t;
        let g = slider_follow(g, W, 231.0, 3.0, 1.5);
        assert!(((g.t - t0) * plain - 10.0).abs() < 1e-3);
        // pushed past the right end at the plain level: the knob meets the finger again coming back
        let g = slider_follow(g, W, 400.0, 0.0, 1.6);
        assert_eq!(g.t, 1.0);
        assert_eq!(g.origin, 0.0);
        let g = slider_follow(g, W, 120.0, 0.0, 1.7);
        assert!((slider_knob_x(W, g.t) - 120.0).abs() < 1e-3);
        assert!(from > 0.0);
        // nothing changes for a point that isn't a number
        let same = slider_follow(g.clone(), W, f32::NAN, 0.0, 1.8);
        assert_eq!(same, g);
    }

    #[test]
    fn a_slider_along_a_whole_track_moves_finer_the_same_way() {
        // the brush editor's: the knob's middle from 20 to 320
        let mut g = slider_grip(0.5, 0.0, 0.0);
        g = slider_follow_along(g, 20.0, 300.0, 200.0, 0.0, 0.1);
        assert!((g.t - 0.6).abs() < 1e-5);
        g = slider_follow_along(g, 20.0, 300.0, 200.0, 85.0, 0.2);
        assert_eq!(g.level, 2);
        g = slider_follow_along(g, 20.0, 300.0, 250.0, 85.0, 0.3);
        assert!((g.t - (0.6 + 50.0 / 2.5 / 300.0)).abs() < 1e-5);
    }

    #[test]
    fn a_held_knob_keeps_its_place_under_the_finger() {
        // taken 4 right of its middle: moving 20 moves it 20, still 4 left of the finger
        let start = slider_value_at(W, 100.0);
        let mut g = slider_grip(start, 4.0, 0.0);
        g = slider_follow(g, W, 124.0, 2.0, 0.1);
        assert!((slider_knob_x(W, g.t) - 120.0).abs() < 1e-3);
    }

    #[test]
    fn the_lift_drops_the_values_of_its_last_moments() {
        // a drag ending in a quick flick: the finger's last 0.033 s dropped
        let mut g = slider_grip(0.2, 0.0, 0.0);
        for (at, x) in [(0.1, 100.0), (0.2, 120.0), (0.3, 140.0), (0.31, 170.0), (0.32, 200.0)] {
            g = slider_follow(g, W, x, 0.0, at);
        }
        assert_eq!(g.times.len(), SLIDER_RECENT);
        let kept = slider_lift(g.clone(), 0.335, false);
        assert!((slider_knob_x(W, kept) - 140.0).abs() < 1e-3, "{}", slider_knob_x(W, kept));
        // a pen's only the last 0.005 s
        let pen = slider_lift(g.clone(), 0.324, true);
        assert!((slider_knob_x(W, pen) - 170.0).abs() < 1e-3);
        // let go a while after the last move: the last value
        assert_eq!(slider_lift(g.clone(), 1.0, false), g.t);
        // a quick tap: the value it jumped to (nothing older)
        let tap = slider_grip(0.7, 0.0, 5.0);
        assert_eq!(slider_lift(tap, 5.01, false), 0.7);
    }

    #[test]
    fn the_knob_grows_while_held_and_shrinks_back_in_a_tenth_of_a_second() {
        assert_eq!(slider_knob_size(true, 0.0, 0.0), SLIDER_KNOB);
        let half = slider_knob_size(true, 0.0, SLIDER_KNOB_SECONDS / 2.0);
        assert!((half - (SLIDER_KNOB + SLIDER_KNOB_HELD) / 2.0).abs() < 1e-3, "{half}");
        assert_eq!(slider_knob_size(true, 0.0, 1.0), SLIDER_KNOB_HELD);
        assert_eq!(slider_knob_size(false, 2.0, 2.0), SLIDER_KNOB_HELD);
        assert_eq!(slider_knob_size(false, 2.0, 2.2), SLIDER_KNOB);
        // slow at first (ease in and out)
        assert!(slider_knob_size(true, 0.0, 0.01) - SLIDER_KNOB < (SLIDER_KNOB_HELD - SLIDER_KNOB) * 0.1);
        assert_eq!(slider_knob_size(true, 0.0, f64::NAN), SLIDER_KNOB_HELD);
    }

    #[test]
    fn a_top_bar_slider_holds_its_knob_where_taken_jumps_elsewhere_and_moves_finer_off_the_track() {
        // 206 wide: the knob's middle from 15 to 191
        let w = crate::chrome::SLIDER_WIDE;
        assert_eq!(bar_slider_knob_x(w, 0.0), 15.0);
        assert_eq!(bar_slider_knob_x(w, 1.0), w - 15.0);
        // set at 0.5 (its middle at 103): taken 6 right of its middle, it keeps that place
        let g = bar_slider_grip(w, 0.5, 109.0, 4.0, 0.0, 1.0);
        assert!(g.on_knob && !g.moved);
        assert_eq!((g.t, g.held, g.before), (0.5, 6.0, 0.5));
        let g = bar_slider_follow(g, w, 129.0, 4.0, 0.5);
        assert!((bar_slider_knob_x(w, g.t) - 123.0).abs() < 1e-3);
        assert!(g.moved);
        // pressed off the knob it jumps to the finger, and that is no tap
        let g = bar_slider_grip(w, 0.5, 59.0, 0.0, 1.0, 1.0);
        assert!(!g.on_knob && g.moved);
        assert!((bar_slider_knob_x(w, g.t) - 59.0).abs() < 1e-3);
        assert_eq!(g.before, 0.5);
        // above the knob's 30 (16 up): not on it
        assert!(!bar_slider_grip(w, 0.5, 103.0, -16.0, 1.0, 1.0).on_knob);
        // 50 below the track: one level finer, 35 across moves it 20
        let g = bar_slider_grip(w, 0.5, 103.0, 0.0, 2.0, 1.0);
        let g = bar_slider_follow(g, w, 103.0, 50.0, 2.1);
        assert_eq!(g.level, 1);
        let before = g.t;
        let g = bar_slider_follow(g, w, 138.0, 50.0, 2.2);
        assert!(((g.t - before) * (w - 30.0) - 20.0).abs() < 1e-3, "{}", (g.t - before) * (w - 30.0));
        // not a number: nothing taken, the value as it was
        let g = bar_slider_grip(w, 0.25, f32::NAN, 0.0, 3.0, 1.0);
        assert_eq!((g.t, g.on_knob), (0.25, false));
    }

    #[test]
    fn on_a_phone_a_top_bar_knob_holds_a_press_further_round_it_than_drawn() {
        // the tester's phone at 72 %: 1.363 times; the knob 30 (15 either side) holds a press 20.4
        // from its middle where it was taken, no jump
        let g = crate::interface_size::touch_growth(1.26, 280.0);
        let w = 200.0;
        let mid = bar_slider_knob_x(w, 0.5);
        let grown = bar_slider_grip(w, 0.5, mid + 20.0, 0.0, 0.0, g);
        assert!(grown.on_knob && (grown.t - 0.5).abs() < 1e-6 && (grown.held - 20.0).abs() < 1e-5);
        // on a tablet the same press jumps the knob to the finger
        let plain = bar_slider_grip(w, 0.5, mid + 20.0, 0.0, 0.0, 1.0);
        assert!(!plain.on_knob && plain.t > 0.5);
        assert!(!bar_slider_grip(w, 0.5, mid + 21.0, 0.0, 0.0, g).on_knob);
    }

    #[test]
    fn a_quick_still_press_on_a_top_bar_knob_is_a_tap_that_keeps_the_value() {
        let w = crate::chrome::SLIDER_NARROW;
        let mid = bar_slider_knob_x(w, 0.4);
        // down on the knob, a wobble of a point, let go at 0.2 s: a tap, the value as before
        let g = bar_slider_grip(w, 0.4, mid + 3.0, 2.0, 10.0, 1.0);
        let g = bar_slider_follow(g, w, mid + 4.0, 2.0, 10.1);
        assert_eq!(bar_slider_lift(g, 10.2, false), BarSliderLift { value: 0.4, tap: true });
        // held past 0.3 s: no tap, the value it set kept
        let g = bar_slider_grip(w, 0.4, mid, 0.0, 20.0, 1.0);
        let g = bar_slider_follow(g, w, mid + 1.0, 0.0, 20.1);
        let lift = bar_slider_lift(g.clone(), 20.5, false);
        assert!(!lift.tap);
        assert_eq!(lift.value, g.t);
        // moved more than 0.02 and back within the time: no tap (it went past once)
        let g = bar_slider_grip(w, 0.4, mid, 0.0, 30.0, 1.0);
        let g = bar_slider_follow(g, w, mid + 10.0, 0.0, 30.05);
        assert!(g.moved);
        let g = bar_slider_follow(g, w, mid, 0.0, 30.1);
        assert!(!bar_slider_lift(g, 30.2, false).tap);
        // a quick press off the knob: no tap (it jumped)
        let g = bar_slider_grip(w, 0.4, mid + 20.0, 0.0, 40.0, 1.0);
        let lift = bar_slider_lift(g.clone(), 40.1, false);
        assert!(!lift.tap);
        assert_eq!(lift.value, g.t);
        // a drag let go with a flick: the flick's last moments dropped, as the cards' sliders
        let mut g = bar_slider_grip(w, 0.1, bar_slider_knob_x(w, 0.1), 0.0, 50.0, 1.0);
        for (at, x) in [(50.1, 60.0), (50.2, 80.0), (50.21, 120.0)] {
            g = bar_slider_follow(g, w, x, 0.0, at);
        }
        let lift = bar_slider_lift(g, 50.24, false);
        assert!(!lift.tap);
        assert!((bar_slider_knob_x(w, lift.value) - 80.0).abs() < 1e-3);
    }
}
