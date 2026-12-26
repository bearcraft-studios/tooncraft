//! The canvas's pointers as the system gives them, turned into what they mean: the pen (or a
//! mouse) draws; one finger draws; two fingers move, zoom and turn the canvas (a second finger soon
//! after the first calls the first one's stroke off); a quick tap of two fingers undoes, of three
//! redoes; a quick pinch in fits the canvas again; a pointer held still takes the pipette up (see
//! [`crate::editor::pipette`]); three fingers moved up or down flick through the frames (see
//! [`crate::page_flip`]). A finger's stroke with the brush, the eraser or the smudge lays nothing
//! where it went down: it begins where the finger first moves (or lifts, for a dot), so a finger
//! held still for the pipette leaves no mark; and it takes nothing the finger gave in its first
//! thirtieth of a second (a quicker tap lays no dot). A press the layer can't take (it is
//! locked, say) draws nothing and shows its alert once: see [`crate::editor::lock_check`].

use tooncraft_engine::geom::Vec2;

use crate::applog::input::{InputLog, StrokeEnd};
use crate::editor::pipette::{LONG_PRESS, LONG_PRESS_SLOP};
use crate::editor::{Editor, Tool};
use crate::page_flip::{Flip, PageFlipSettings, PageFlipWheel};

/// What kind of pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PointerKind {
    Touch,
    Pen,
    Mouse,
}

/// Where a pointer is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Phase {
    Down,
    Move,
    Up,
    Cancel,
}

/// One pointer event, in screen units, at `time` seconds.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct PointerEvent {
    pub id: u64,
    pub phase: Phase,
    pub kind: PointerKind,
    pub x: f32,
    pub y: f32,
    /// 0..1 (a finger or mouse: 1).
    pub pressure: f32,
    /// The touch's larger radius in screen units, 0 when unknown.
    pub radius: f32,
    /// A pen's tilt from upright (radians, 0 to a quarter turn when it lies flat) and the way it
    /// leans on the screen (radians, 0 toward the top, turning clockwise); 0 when not known.
    pub tilt: f32,
    pub orientation: f32,
    pub time: f64,
}

/// A pointer the system has down as one lands (see [`Touches::expect_landing`]): which, what
/// kind, and where, in screen units.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct PointerAt {
    pub id: u64,
    pub kind: PointerKind,
    pub x: f32,
    pub y: f32,
}

/// The touch settings (Settings › Gestures).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct GestureSettings {
    pub finger_drawing: bool,
    pub rotate_with_two_fingers: bool,
    pub pinch_to_refocus: bool,
    pub two_finger_tap_undo: bool,
    pub three_finger_tap_redo: bool,
    /// A finger, or the pen, held still takes the pipette up (a mouse always does, unless it may
    /// be a tablet's pen: see [`Touches::mouse_may_be_pen`]); in the fill tool only with
    /// `pipette_in_fill` too.
    pub pipette_finger: bool,
    pub pipette_pen: bool,
    pub pipette_in_fill: bool,
    /// Touch Detection Sensitivity (0..1): how large a touch the taps of two and three fingers
    /// still count (see [`tap_radius_limit`]).
    pub touch_sensitivity: f32,
    pub page_flip: PageFlipSettings,
}

impl Default for GestureSettings {
    fn default() -> GestureSettings {
        GestureSettings {
            finger_drawing: true,
            rotate_with_two_fingers: true,
            pinch_to_refocus: true,
            two_finger_tap_undo: true,
            three_finger_tap_redo: true,
            pipette_finger: true,
            pipette_pen: false,
            pipette_in_fill: false,
            touch_sensitivity: 1.0,
            page_flip: PageFlipSettings::default(),
        }
    }
}

/// The largest touch (its larger radius, interface units) a tap of two or three fingers still
/// counts at Touch Detection Sensitivity `s` (0..1): from 40 at none to 90 just short of all, and
/// no limit at all from 99.9 %. Every tap takes touches up to 40 whatever it says.
pub fn tap_radius_limit(s: f32) -> Option<f32> {
    let s = if s.is_finite() { s } else { 1.0 };
    if s >= 0.999 {
        return None;
    }
    let s = s.clamp(0.0, 1.0);
    Some((s * 90.0 + (1.0 - s) * 40.0).max(40.0))
}

/// A stroke with `tool`, as the log's ring of touches says what a press did (see
/// `applog::touch_ring`).
pub(crate) fn stroke_said(tool: Tool) -> &'static str {
    match tool {
        Tool::Brush => "a stroke",
        Tool::Eraser => "an eraser stroke",
        Tool::Smudge => "a smudge stroke",
        Tool::Pointer => "a transform",
        Tool::Selection => "a selection",
        Tool::Fill => "a fill",
        Tool::Pipette => "the pipette",
        Tool::Text => "the text tool",
        Tool::Path => "the path tool",
        Tool::Bone => "the bone tool",
        Tool::Mesh => "the mesh tool",
    }
}
/// A second finger this soon after the first (seconds) makes the first one's stroke a gesture
/// (later, the stroke is kept).
pub const STROKE_GRACE: f64 = 0.3;
/// A finger's stroke takes nothing it gave in this long (seconds) after it went down: it begins
/// with its first move after that, and a finger lifted sooner lays no dot.
pub const FINGER_START: f64 = 0.03;
/// A tap lasts at most this long (seconds) and moves at most this far (interface units).
pub const TAP_TIME: f64 = 0.35;
pub const TAP_SLOP: f32 = 10.0;
/// A pinch ending this soon (seconds) after it began that in one step (a sixtieth of a second: a
/// frame at 60 Hz) shrank the canvas below this part of what it was fits it again.
pub const QUICK_PINCH_TIME: f64 = 0.4;
pub const QUICK_PINCH_SCALE: f32 = 0.85;
pub const QUICK_PINCH_STEP: f64 = 1.0 / 60.0;

/// What a touch did beyond the editor's own changes, for the interface to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TouchOutcome {
    Undo,
    Redo,
    Refit,
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    id: u64,
    at: Vec2,
    from: Vec2,
}

#[derive(Clone, Copy, Debug)]
struct Gesture {
    centre: Vec2,
    spread: f32,
    angle: f32,
    started: f64,
    scale: f32,
    /// The view as the gesture began (a gesture called off puts it back).
    before: tooncraft_engine::view::View,
    /// The step under way (when it began, and the scale then), and whether a step shrank the
    /// canvas below [`QUICK_PINCH_SCALE`].
    step: (f64, f32),
    shrank: bool,
}

/// A pointer that went down and may yet be held long enough for the pipette.
#[derive(Clone, Copy, Debug)]
struct Hold {
    id: u64,
    kind: PointerKind,
    from: Vec2,
    at: Vec2,
    due: f64,
}

/// A press the tool in hand can't take (the layer locked, say: see [`Editor::press_refusal`]), and
/// what it is to be told: a pen's (or the mouse's) was as it went down, a finger's is as it lifts,
/// for it may yet be one of two turning the canvas, a palm, or held for the pipette.
#[derive(Clone, Copy, Debug)]
struct RefusedPress {
    id: u64,
    kind: PointerKind,
    from: Vec2,
    down: f64,
}

#[derive(Clone, Copy, Debug)]
struct Tap {
    started: f64,
    fingers: usize,
    moved: bool,
}

/// The pointers down on the canvas.
#[derive(Debug, Default)]
pub struct Touches {
    fingers: Vec<Finger>,
    /// The pointer drawing, and when its stroke began.
    drawing: Option<(u64, f64)>,
    /// A finger down whose stroke begins only once it moves or lifts, and when it went down.
    waiting: Option<(u64, f64)>,
    /// The press under way that draws nothing and has its alert.
    refused: Option<RefusedPress>,
    gesture: Option<Gesture>,
    /// Fingers lifted after a gesture don't draw until all are up.
    held: bool,
    tap: Option<Tap>,
    /// A finger put down while a knob of the motion path was dragged (the knob's other handle
    /// stays put while it is down).
    knob_finger: Option<u64>,
    pub settings: GestureSettings,
    /// The pen's pressure curve (Settings › Tools), none for the pressure as it comes.
    pub curve: Option<crate::settings::Curve>,
    /// The mouse may be a tablet's pen (the desktop: where the system hands a pen over as the
    /// mouse, as macOS and X11 do, or the app can't read its tablet): a mouse held still then
    /// takes the pipette up only as the pen's setting says, so a pen resting at a stroke's start
    /// never does with it off.
    pub mouse_may_be_pen: bool,
    hold: Option<Hold>,
    /// A page flip under way.
    flip: Option<Flip>,
    /// The events' clock less the session's (the interfaces stamp events by their own clocks).
    pub(crate) time_offset: f64,
    /// What the log is told of the pointers and their strokes.
    log: InputLog,
    /// The pointer about to land and the pointers the system has down with it (see
    /// [`Touches::expect_landing`]).
    landing: Option<(u64, Vec<PointerAt>)>,
}

impl Touches {
    /// The strokes' lines in the log end with what `lag` (the session's, whose clock began at
    /// `clock`) makes of them.
    pub(crate) fn watch_lag(
        &mut self,
        lag: std::sync::Arc<parking_lot::Mutex<crate::applog::stroke_lag::StrokeLag>>,
        clock: std::time::Instant,
    ) {
        self.log.watch_lag(lag, clock);
    }

    /// Takes one event; returns what it did beyond drawing and moving the canvas.
    pub fn handle(&mut self, e: &mut Editor, ev: PointerEvent) -> Option<TouchOutcome> {
        if ev.phase == Phase::Down {
            self.land_unheard(ev.id, ev.time);
        }
        self.log.event(&ev);
        let at = Vec2::new(ev.x, ev.y);
        if !at.is_finite() {
            return None;
        }
        let mut pressure = if ev.pressure.is_finite() && ev.pressure > 0.0 { ev.pressure.min(1.0) } else { 1.0 };
        if ev.kind == PointerKind::Pen
            && let Some(curve) = &self.curve
        {
            pressure = curve.apply(pressure);
        }
        e.set_pen_time(ev.time);
        // a pointer that went off has let its hold go; one held long enough had taken the pipette
        // up by now
        self.hold_moved(e, ev);
        self.tick(e, ev.time);
        self.follow_hold(ev);
        // a finger's strokes read their speed in coarser time steps
        if ev.phase == Phase::Down {
            e.set_pointer_finger(ev.kind == PointerKind::Touch);
        }
        // only a pen leans; a finger or mouse stands upright pointing right on the screen (a
        // stamp following the pen stays unturned)
        if ev.kind == PointerKind::Pen {
            e.set_pen_angles(ev.tilt, ev.orientation);
        } else {
            e.set_pen_angles(0.0, crate::editor::NO_LEAN);
        }
        match ev.kind {
            PointerKind::Pen | PointerKind::Mouse => {
                self.pen(e, ev, at, pressure);
                None
            }
            PointerKind::Touch => self.touch(e, ev, at),
        }
    }

    /// Where the system expects pointer `id` (of `kind`) to be next: screen points and their raw
    /// pressures, in order. Shown ahead of the stroke it draws, if it draws one.
    pub fn predict(&self, e: &mut Editor, id: u64, kind: PointerKind, points: &[(Vec2, f32)]) {
        if !self.drawing.is_some_and(|(d, _)| d == id) {
            return;
        }
        let points: Vec<(Vec2, f32)> = points
            .iter()
            .filter(|(at, _)| at.is_finite())
            .map(|&(at, p)| {
                let p = if p.is_finite() && p > 0.0 { p.min(1.0) } else { 1.0 };
                match (&self.curve, kind) {
                    (Some(curve), PointerKind::Pen) => (at, curve.apply(p)),
                    _ => (at, p),
                }
            })
            .collect();
        e.stroke_predict(&points);
    }

    /// A pointer lands with `live` down (every pointer of the system's event for it, the new one
    /// among them) at `time`: a finger still held here that isn't among them lost its lift on the
    /// way (some systems keep a three-finger gesture's lifts for themselves) and is called off, so
    /// that it neither turns the canvas about a place nobody touches nor makes two fingers three.
    /// How many were called off.
    pub fn keep_live(&mut self, e: &mut Editor, live: &[u64], time: f64) -> usize {
        self.call_off(e, |id| !live.contains(&id), time)
    }

    /// The fingers `gone` says, called off at `time` where they last were (the knob's finger
    /// let go of); how many.
    fn call_off(&mut self, e: &mut Editor, gone: impl Fn(u64) -> bool, time: f64) -> usize {
        let stale: Vec<Finger> = self.fingers.iter().filter(|f| gone(f.id)).copied().collect();
        for f in &stale {
            let ev = PointerEvent {
                id: f.id,
                phase: Phase::Cancel,
                kind: PointerKind::Touch,
                x: f.at.x,
                y: f.at.y,
                pressure: 1.0,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time,
            };
            self.handle(e, ev);
        }
        if self.knob_finger.is_some_and(&gone) {
            self.knob_finger = None;
            e.set_knob_alone(false);
        }
        stale.len()
    }

    /// Pointer `landing` is about to land with `live` down (every pointer of the system's event
    /// for it, it among them): as it lands, those of them the canvas never heard land are counted
    /// as down first (see [`Touches::land_unheard`]).
    pub fn expect_landing(&mut self, landing: u64, live: Vec<PointerAt>) {
        self.landing = Some((landing, live));
    }

    /// Pointer `id` lands at `time`: the fingers the system had down with it (see
    /// [`Touches::expect_landing`]) that the canvas never heard land are counted as down first,
    /// where they are, beginning nothing, so that the one landing is a second finger (a pinch, a
    /// stroke called off), never a first one drawing alone. (A finger landed on a bar beside the
    /// canvas, whose events reach the canvas with the next one landing on it; one whose swipe in
    /// from the screen's edge the system took.) Their gesture is no tap.
    fn land_unheard(&mut self, id: u64, time: f64) {
        let Some((landing, live)) = self.landing.take_if(|(landing, _)| *landing == id) else { return };
        for p in live {
            let at = Vec2::new(p.x, p.y);
            let known = self.fingers.iter().any(|f| f.id == p.id)
                || self.drawing.is_some_and(|(d, _)| d == p.id)
                || self.knob_finger == Some(p.id);
            if p.id == landing || p.kind != PointerKind::Touch || known || !at.is_finite() {
                continue;
            }
            let ev = PointerEvent {
                id: p.id,
                phase: Phase::Down,
                kind: PointerKind::Touch,
                x: p.x,
                y: p.y,
                pressure: 1.0,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time,
            };
            self.log.landed_unheard(&ev, landing);
            self.fingers.push(Finger { id: p.id, at, from: at });
            let n = self.fingers.len();
            match self.tap.as_mut() {
                Some(t) => {
                    t.fingers = t.fingers.max(n);
                    t.moved = true;
                }
                None => self.tap = Some(Tap { started: time, fingers: n, moved: true }),
            }
        }
    }

    /// The canvas hears no more of pointers `ids`, though the system has them down still (they
    /// landed beside it, on a bar, and the last that landed on it lifted: their lifts never come
    /// here): those counted as fingers are called off at `time`. How many.
    pub fn left(&mut self, e: &mut Editor, ids: &[u64], time: f64) -> usize {
        self.call_off(e, |id| ids.contains(&id), time)
    }

    /// Whether a finger, the pen or the mouse is down.
    pub fn any_down(&self) -> bool {
        !self.fingers.is_empty() || self.drawing.is_some()
    }

    /// How many strokes began so far (for the log's ring of touches: see `applog::touch_ring`).
    pub(crate) fn strokes_begun(&self) -> u64 {
        self.log.begun()
    }

    /// What pointer `id` is doing as it lifts (or is taken back), as the log's ring of touches says
    /// it (see `applog::touch_ring`), and whether that is anything: a stroke with the tool in hand,
    /// a gesture, a page flip, the ruler moved, or nothing.
    pub(crate) fn doing(&self, e: &Editor, id: u64) -> (&'static str, bool) {
        if self.knob_finger == Some(id) {
            return ("holding a motion path knob's other handle", true);
        }
        if self.drawing.is_some_and(|(d, _)| d == id) {
            return (stroke_said(e.tool()), true);
        }
        if self.waiting.is_some_and(|(w, _)| w == id) {
            return ("a finger waiting to draw", false);
        }
        if self.flip.as_ref().is_some_and(|f| f.ids.contains(&id)) {
            return ("a page flip", true);
        }
        let finger = self.fingers.iter().any(|f| f.id == id);
        if finger && e.ruler_pinching() {
            return ("the ruler moved", true);
        }
        if finger && self.gesture.is_some() {
            return ("a gesture", true);
        }
        if finger && self.held {
            return ("nothing (the touches held after a gesture)", false);
        }
        ("nothing", false)
    }

    /// When (the events' clock) a pointer held on the canvas takes the pipette up, if one waits.
    pub fn due(&self) -> Option<f64> {
        self.hold.map(|h| h.due)
    }

    /// The time is `now` (the events' clock): a pointer held long enough takes the pipette up.
    /// True when it did.
    pub fn tick(&mut self, e: &mut Editor, now: f64) -> bool {
        let Some(h) = self.hold.filter(|h| now >= h.due) else { return false };
        self.hold = None;
        let s = &self.settings;
        let on = match h.kind {
            PointerKind::Touch => s.pipette_finger,
            PointerKind::Pen => s.pipette_pen,
            PointerKind::Mouse => !self.mouse_may_be_pen || s.pipette_pen,
        };
        if !on || (e.tool() == Tool::Fill && !s.pipette_in_fill) || !e.long_press_allowed() {
            return false;
        }
        // what the press began is called off (a waiting finger had begun nothing); it moves the
        // loupe from now on
        if self.drawing.is_some() {
            self.cancel_stroke(e, StrokeEnd::Pipette, now);
        }
        self.waiting = None;
        self.refused = None;
        e.long_press_pipette(h.at, h.due);
        self.drawing = Some((h.id, h.due));
        true
    }

    /// The held pointer moved (or lifts) at a place: gone further than [`LONG_PRESS_SLOP`] from
    /// where it went down, it lets its hold go (it went off before its time, as far as can be
    /// told).
    fn hold_moved(&mut self, e: &Editor, ev: PointerEvent) {
        if ev.phase == Phase::Down {
            return;
        }
        let at = Vec2::new(ev.x, ev.y);
        if let Some(h) = self.hold.as_mut().filter(|h| h.id == ev.id) {
            h.at = at;
            if at.distance(h.from) > LONG_PRESS_SLOP * e.viewport().density {
                self.hold = None;
            }
        }
    }

    /// Keeps track of the pointer that may be held: a first pointer down starts it; another
    /// pointer, or its lift, ends it.
    fn follow_hold(&mut self, ev: PointerEvent) {
        match ev.phase {
            Phase::Down => {
                let alone = self.fingers.is_empty() && self.drawing.is_none() && self.waiting.is_none() && !self.held;
                let at = Vec2::new(ev.x, ev.y);
                self.hold = alone.then_some(Hold { id: ev.id, kind: ev.kind, from: at, at, due: ev.time + LONG_PRESS });
            }
            Phase::Move => {}
            Phase::Up | Phase::Cancel => self.hold = None,
        }
    }

    fn pen(&mut self, e: &mut Editor, ev: PointerEvent, at: Vec2, pressure: f32) {
        match ev.phase {
            Phase::Down => {
                // the pen takes over from a finger drawing
                if self.drawing.is_some() {
                    let how = self.log.ended_by_press(&ev);
                    self.stroke_end(e, how, ev.time);
                }
                self.waiting = None;
                self.refused = None;
                self.drawing = if let Some(why) = e.press_refusal(at) {
                    self.log.not_taken(&ev, e.tool());
                    self.refused = Some(RefusedPress { id: ev.id, kind: ev.kind, from: at, down: ev.time });
                    // (told now: held on, it takes no pipette up under the alert)
                    self.hold = None;
                    // (not over a canvas two fingers are turning)
                    if self.gesture.is_none() {
                        e.show_refusal(why);
                    }
                    None
                } else {
                    self.stroke_begin(e, &ev, at, pressure).then_some((ev.id, ev.time))
                };
            }
            Phase::Up | Phase::Cancel if self.refused.is_some_and(|r| r.id == ev.id) => self.refused = None,
            Phase::Move if self.drawing.is_some_and(|(id, _)| id == ev.id) => self.stroke_to(e, &ev, at, pressure),
            Phase::Up if self.drawing.is_some_and(|(id, _)| id == ev.id) => {
                self.stroke_to(e, &ev, at, pressure);
                self.stroke_end(e, StrokeEnd::Lifted, ev.time);
                self.drawing = None;
            }
            Phase::Cancel if self.drawing.is_some_and(|(id, _)| id == ev.id) => {
                self.cancel_stroke(e, StrokeEnd::Cancelled, ev.time);
                self.drawing = None;
            }
            _ => {}
        }
    }

    fn touch(&mut self, e: &mut Editor, ev: PointerEvent, at: Vec2) -> Option<TouchOutcome> {
        let density = e.viewport().density;
        match ev.phase {
            Phase::Down => {
                // a second finger while a knob of the motion path is dragged: no gesture, the
                // knob's other handle stays put
                if self.drawing.is_some_and(|(id, _)| id != ev.id) && e.dragging_knob() {
                    self.knob_finger = Some(ev.id);
                    e.set_knob_alone(true);
                    if let Some(t) = self.tap.as_mut() {
                        t.moved = true;
                    }
                    return None;
                }
                self.fingers.retain(|f| f.id != ev.id);
                self.fingers.push(Finger { id: ev.id, at, from: at });
                let n = self.fingers.len();
                // a finger down while the pen draws: a shape the stroke became is kept round
                if self.drawing.is_some_and(|(id, _)| self.fingers.iter().all(|f| f.id != id)) {
                    e.set_shape_round(true);
                }
                // a touch too large for the sensitivity is no tap's
                let too_large = tap_radius_limit(self.settings.touch_sensitivity)
                    .is_some_and(|limit| ev.radius.is_finite() && ev.radius > limit * density);
                match self.tap.as_mut() {
                    Some(t) => {
                        t.fingers = t.fingers.max(n);
                        t.moved |= too_large;
                    }
                    None => self.tap = Some(Tap { started: ev.time, fingers: n, moved: too_large }),
                }
                if n == 1 {
                    // the transform, path, text tools and the pipette take a finger whatever the
                    // drawing setting says
                    let takes = self.settings.finger_drawing
                        || e.guide_takes(at)
                        || matches!(
                            e.tool(),
                            Tool::Pointer | Tool::Path | Tool::Text | Tool::Bone | Tool::Mesh | Tool::Pipette
                        );
                    // (a palm beside a pen told its layer is locked begins nothing of its own)
                    let beside_refused = self.refused.is_some_and(|r| r.kind != PointerKind::Touch);
                    if takes && self.drawing.is_none() && !self.held && !beside_refused {
                        if e.press_refusal(at).is_some() {
                            self.refused = Some(RefusedPress { id: ev.id, kind: ev.kind, from: at, down: ev.time });
                        } else if self.marks(e, at) {
                            self.waiting = Some((ev.id, ev.time));
                        } else {
                            self.drawing = self.stroke_begin(e, &ev, at, 1.0).then_some((ev.id, ev.time));
                        }
                    } else if !takes {
                        self.log.finger_not_drawing("Settings › Gestures has finger drawing off");
                    }
                } else if n == 2 {
                    self.waiting = None;
                    if self.refused.is_some_and(|r| r.kind == PointerKind::Touch) {
                        self.refused = None;
                    }
                    // two fingers on the ruler's band move and turn it, not the canvas
                    let other = self.fingers.iter().find(|f| f.id != ev.id).map(|f| f.at);
                    if self.drawing.is_none_or(|(id, _)| self.fingers.iter().any(|f| f.id == id))
                        && let Some(first) = other
                        && e.ruler_pinch_takes(first, at)
                    {
                        // the first finger's drag of the ruler stays where it got; a stroke it began is
                        // called off as a second finger's gesture calls it off
                        if let Some((_, began)) = self.drawing.take() {
                            if !e.ruler_pressing() && ev.time - began < STROKE_GRACE {
                                self.cancel_stroke(e, StrokeEnd::Ruler { kept: false }, ev.time);
                            } else {
                                self.stroke_end(e, StrokeEnd::Ruler { kept: true }, ev.time);
                            }
                        }
                        e.ruler_pinch_begin(first, at);
                        if let Some(t) = self.tap.as_mut() {
                            t.moved = true;
                        }
                        return None;
                    }
                    if let Some((id, began)) = self.drawing
                        && self.fingers.iter().any(|f| f.id == id)
                    {
                        if ev.time - began < STROKE_GRACE {
                            self.cancel_stroke(e, StrokeEnd::SecondFinger { kept: false }, ev.time);
                        } else {
                            self.stroke_end(e, StrokeEnd::SecondFinger { kept: true }, ev.time);
                        }
                        self.drawing = None;
                    }
                    self.start_gesture(e, ev.time);
                } else if n == 3 {
                    self.start_flip(e);
                }
                None
            }
            Phase::Move => {
                let slop = TAP_SLOP * density;
                let f = self.fingers.iter_mut().find(|f| f.id == ev.id)?;
                f.at = at;
                if f.at.distance(f.from) > slop
                    && let Some(t) = self.tap.as_mut()
                {
                    t.moved = true;
                }
                if let Some((id, down)) =
                    self.waiting.take_if(|(id, down)| *id == ev.id && ev.time - *down >= FINGER_START)
                {
                    // the stroke begins where the finger first moved once it had been down long enough
                    self.drawing = self.stroke_begin(e, &ev, at, 1.0).then_some((id, down));
                } else if self.waiting.is_some_and(|(id, _)| id == ev.id) {
                    // too soon after it went down: what it gave is dropped
                } else if e.ruler_pinching() {
                    if let [a, b, ..] = self.fingers[..] {
                        e.ruler_pinch_to(a.at, b.at);
                    }
                } else if self.drawing.is_some_and(|(id, _)| id == ev.id) {
                    self.stroke_to(e, &ev, at, 1.0);
                } else if self.gesture.is_some() {
                    self.move_gesture(e, ev.time);
                } else if self.flip.as_ref().is_some_and(|f| f.ids.contains(&ev.id)) {
                    self.move_flip(e);
                }
                None
            }
            Phase::Up | Phase::Cancel => {
                if self.knob_finger == Some(ev.id) {
                    self.knob_finger = None;
                    e.set_knob_alone(false);
                    return None;
                }
                let known = self.fingers.iter().any(|f| f.id == ev.id);
                self.fingers.retain(|f| f.id != ev.id);
                if self.fingers.is_empty() {
                    e.set_shape_round(false);
                }
                // a finger of the two on the ruler lifted: the ruler stays (called off, it goes back);
                // the other draws nothing until it is up too
                if known && e.ruler_pinching() {
                    e.ruler_pinch_end(ev.phase == Phase::Up);
                    self.held = !self.fingers.is_empty();
                }
                // a finger lifted without moving: its dot, where it lifts (none when it was down too
                // short a time to begin a stroke)
                if let Some((id, down)) = self.waiting.take_if(|(id, _)| *id == ev.id)
                    && ev.phase == Phase::Up
                    && ev.time - down >= FINGER_START
                {
                    self.drawing = self.stroke_begin(e, &ev, at, 1.0).then_some((id, down));
                }
                // a finger lifted that could draw nothing: why
                if let Some(r) = self.refused.take_if(|r| r.id == ev.id && r.kind == PointerKind::Touch)
                    && ev.phase == Phase::Up
                    && ev.time - r.down >= FINGER_START
                    && let Some(why) = e.press_refusal(r.from)
                {
                    self.log.not_taken(&ev, e.tool());
                    e.show_refusal(why);
                }
                if self.drawing.is_some_and(|(id, _)| id == ev.id) {
                    if ev.phase == Phase::Up {
                        self.stroke_to(e, &ev, at, 1.0);
                        self.stroke_end(e, StrokeEnd::Lifted, ev.time);
                    } else {
                        self.cancel_stroke(e, StrokeEnd::Cancelled, ev.time);
                    }
                    self.drawing = None;
                }
                // a flipping finger lifted: the flip ends (back to its first frame, as Settings
                // says), the others draw nothing until all are up
                if let Some(flip) = self.flip.take_if(|f| f.ids.contains(&ev.id)) {
                    if let Some(frame) = flip.back_to() {
                        e.go_to_frame(frame);
                    }
                    self.held = !self.fingers.is_empty();
                }
                let mut outcome = None;
                if let Some(g) = self.gesture
                    && self.fingers.len() < 2
                {
                    self.gesture = None;
                    self.held = true;
                    if ev.phase == Phase::Cancel {
                        // called off: the canvas goes back where it was
                        e.gesture_cancelled(g.before);
                    } else {
                        // a quick pinch in fits the canvas, upright; else a turn near square goes
                        // square; the canvas glides there
                        let refit = self.settings.pinch_to_refocus
                            && !e.held().on(crate::app_values::KEEP_FIT)
                            && ev.time - g.started < QUICK_PINCH_TIME
                            && g.shrank;
                        e.gesture_end(refit);
                        if refit {
                            outcome = Some(TouchOutcome::Refit);
                        }
                    }
                }
                if self.fingers.is_empty() {
                    self.held = false;
                    if let Some(t) = self.tap.take()
                        && known
                        && ev.phase == Phase::Up
                        && !t.moved
                        && ev.time - t.started <= TAP_TIME
                        && outcome.is_none()
                    {
                        if t.fingers == 2 && self.settings.two_finger_tap_undo {
                            e.undo_asked_by("a two-finger tap");
                            e.undo();
                            outcome = Some(TouchOutcome::Undo);
                        } else if t.fingers == 3 && self.settings.three_finger_tap_redo {
                            e.undo_asked_by("a three-finger tap");
                            e.redo();
                            outcome = Some(TouchOutcome::Redo);
                        }
                    }
                }
                outcome
            }
        }
    }

    /// The editor's stroke begun for `ev` at `at` (screen units), told to the log; whether it
    /// began.
    fn stroke_begin(&mut self, e: &mut Editor, ev: &PointerEvent, at: Vec2, pressure: f32) -> bool {
        let tool = e.tool();
        let begun = e.stroke_begin(at, pressure);
        if begun {
            // (a painting tool's brush and size, for the stroke's lag in the log)
            let paints = matches!(tool, Tool::Brush | Tool::Eraser | Tool::Smudge);
            let brush = paints.then(|| (e.brush().name.as_str(), e.brush_size_px()));
            self.log.began(ev, tool, brush, e.view().screen_to_canvas(at), e.viewport().density);
            if paints {
                self.log.lays(crate::brushes::tip_words(e.brush()));
            }
        } else {
            self.log.not_taken(ev, tool);
        }
        begun
    }

    /// The editor's stroke on to `at` for `ev`, told to the log.
    fn stroke_to(&mut self, e: &mut Editor, ev: &PointerEvent, at: Vec2, pressure: f32) {
        e.stroke_to(at, pressure);
        self.log.sample(ev, e.view().screen_to_canvas(at));
    }

    /// The editor's stroke ended (kept) `how` at `time`, told to the log.
    fn stroke_end(&mut self, e: &mut Editor, how: StrokeEnd, time: f64) {
        e.stroke_end();
        self.log.ended(how, time);
    }

    /// The editor's stroke called off `how` at `time`, told to the log.
    fn cancel_stroke(&mut self, e: &mut Editor, how: StrokeEnd, time: f64) {
        e.cancel_stroke();
        self.log.ended(how, time);
    }

    /// Whether a finger going down at `at` would lay a mark there at once: the brush, the eraser
    /// and the smudge (not while Liquify is on, nor on a guide's handle). Those strokes wait for
    /// the finger to move or lift.
    fn marks(&self, e: &Editor, at: Vec2) -> bool {
        matches!(e.tool(), Tool::Brush | Tool::Eraser | Tool::Smudge) && !e.liquify_active() && !e.guide_takes(at)
    }

    /// The page flip's wheel while three fingers flip.
    pub fn flip_wheel(&self, e: &Editor) -> Option<PageFlipWheel> {
        self.flip.as_ref().and_then(|f| f.wheel(e))
    }

    /// A third finger down while none has moved off: a page flip (the first two fingers' gesture
    /// gives way), when Settings has it on.
    fn start_flip(&mut self, e: &Editor) {
        let slop = TAP_SLOP * e.viewport().density;
        let still = self.fingers.iter().all(|f| f.at.distance(f.from) <= slop);
        if !self.settings.page_flip.on || !still || self.flip.is_some() {
            return;
        }
        let ([a, b, c], Some(y)) = (self.flip_fingers(), self.flip_middle(None)) else { return };
        self.gesture = None;
        self.flip = Some(Flip::begin(e, self.settings.page_flip, [a, b, c], y));
    }

    /// The first three fingers' ids.
    fn flip_fingers(&self) -> [u64; 3] {
        let mut ids = [0; 3];
        for (slot, f) in ids.iter_mut().zip(&self.fingers) {
            *slot = f.id;
        }
        ids
    }

    /// The flipping fingers' middle height (screen units): `ids`'s, or the first three's.
    fn flip_middle(&self, ids: Option<[u64; 3]>) -> Option<f32> {
        let ys: Vec<f32> = match ids {
            Some(ids) => self.fingers.iter().filter(|f| ids.contains(&f.id)).map(|f| f.at.y).collect(),
            None => self.fingers.iter().take(3).map(|f| f.at.y).collect(),
        };
        (ys.len() == 3).then(|| ys.iter().sum::<f32>() / 3.0)
    }

    /// The flipping fingers moved: the frame they pick (the three-finger tap no longer counts
    /// once it changes), and the wheel shows.
    fn move_flip(&mut self, e: &mut Editor) {
        let Some(ids) = self.flip.as_ref().map(|f| f.ids) else { return };
        let Some(y) = self.flip_middle(Some(ids)) else { return };
        let Some(flip) = self.flip.as_mut() else { return };
        let before = e.frame();
        e.go_to_frame(flip.target(e, y));
        flip.shown = true;
        if e.frame() != before && !flip.changed {
            flip.changed = true;
            if let Some(t) = self.tap.as_mut() {
                t.moved = true;
            }
        }
    }

    /// The first two fingers' middle, spread and angle.
    fn pair(&self) -> Option<(Vec2, f32, f32)> {
        let (a, b) = (self.fingers.first()?.at, self.fingers.get(1)?.at);
        let d = b - a;
        Some((a.lerp(b, 0.5), d.length(), d.y.atan2(d.x)))
    }

    fn start_gesture(&mut self, e: &Editor, time: f64) {
        if let Some((centre, spread, angle)) = self.pair() {
            self.gesture = Some(Gesture {
                centre,
                spread,
                angle,
                started: time,
                scale: 1.0,
                before: e.view(),
                step: (time, 1.0),
                shrank: false,
            });
        }
    }

    fn move_gesture(&mut self, e: &mut Editor, time: f64) {
        let Some((centre, spread, angle)) = self.pair() else { return };
        let Some(g) = self.gesture.as_mut() else { return };
        let scale = if g.spread > 1e-3 && spread > 1e-3 { spread / g.spread } else { 1.0 };
        let mut turn = angle - g.angle;
        if turn > std::f32::consts::PI {
            turn -= std::f32::consts::TAU;
        } else if turn < -std::f32::consts::PI {
            turn += std::f32::consts::TAU;
        }
        let keep_turn = e.held().on(crate::app_values::KEEP_TURN);
        let turn = if self.settings.rotate_with_two_fingers && !keep_turn { turn } else { 0.0 };
        e.gesture(g.centre, centre - g.centre, scale, turn);
        g.scale *= scale;
        // a step of the pinch: how much it shrank the canvas
        let (since, then) = g.step;
        if time - since >= QUICK_PINCH_STEP - 1e-9 {
            if then > 0.0 && g.scale / then < QUICK_PINCH_SCALE {
                g.shrank = true;
            }
            g.step = (time, g.scale);
        }
        *g = Gesture { centre, spread, angle, ..*g };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Viewport;
    use tooncraft_engine::project::Project;

    fn editor() -> Editor {
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e
    }

    fn ev(id: u64, phase: Phase, kind: PointerKind, x: f32, y: f32, time: f64) -> PointerEvent {
        PointerEvent { id, phase, kind, x, y, pressure: 1.0, radius: 0.0, tilt: 0.0, orientation: 0.0, time }
    }

    fn touch(
        t: &mut Touches,
        e: &mut Editor,
        id: u64,
        phase: Phase,
        x: f32,
        y: f32,
        time: f64,
    ) -> Option<TouchOutcome> {
        t.handle(e, ev(id, phase, PointerKind::Touch, x, y, time))
    }

    fn painted(e: &Editor) -> bool {
        e.clip().unwrap().layers[0].drawings.iter().any(|d| !d.is_clear())
    }

    #[test]
    fn the_pressure_curve_changes_only_the_pens_pressure() {
        fn ink(curve: Option<crate::settings::Curve>, kind: PointerKind) -> u64 {
            let (mut e, mut t) = (editor(), Touches::default());
            t.curve = curve;
            t.handle(&mut e, ev(1, Phase::Down, kind, 100.0, 100.0, 0.0));
            t.handle(&mut e, ev(1, Phase::Move, kind, 150.0, 100.0, 0.1));
            t.handle(&mut e, ev(1, Phase::Up, kind, 200.0, 100.0, 0.2));
            let d = e.clip().unwrap().layers[0].drawings.iter().find(|d| !d.is_clear()).unwrap().clone();
            let px = &d.layers[0].pixels;
            (0..200).flat_map(|x| (0..100).map(move |y| (x, y))).map(|(x, y)| u64::from(px.pixel(x, y)[3])).sum()
        }
        let flat = || crate::settings::Curve::from_points(vec![(0.0, 0.0), (1.0, 0.0)]);
        // a curve flat at nothing lightens the pen's stroke, not the mouse's
        assert!(ink(flat(), PointerKind::Pen) < ink(None, PointerKind::Pen));
        assert_eq!(ink(flat(), PointerKind::Mouse), ink(None, PointerKind::Mouse));
    }

    #[test]
    fn the_pen_draws() {
        let (mut e, mut t) = (editor(), Touches::default());
        t.handle(&mut e, ev(1, Phase::Down, PointerKind::Pen, 100.0, 100.0, 0.0));
        t.handle(&mut e, ev(1, Phase::Move, PointerKind::Pen, 150.0, 100.0, 0.1));
        t.handle(&mut e, ev(1, Phase::Up, PointerKind::Pen, 160.0, 100.0, 0.2));
        assert!(painted(&e) && e.can_undo() && !e.stroking());
    }

    #[test]
    fn a_second_finger_soon_after_calls_the_stroke_off_and_moves_the_canvas() {
        let (mut e, mut t) = (editor(), Touches::default());
        touch(&mut t, &mut e, 1, Phase::Down, 100.0, 100.0, 0.0);
        touch(&mut t, &mut e, 1, Phase::Move, 110.0, 100.0, 0.05);
        assert!(painted(&e));
        touch(&mut t, &mut e, 2, Phase::Down, 200.0, 100.0, 0.1);
        assert!(!painted(&e) && !e.can_undo());
        let before = e.view().zoom();
        // spread from 90 to 180 apart: twice the zoom
        touch(&mut t, &mut e, 2, Phase::Move, 290.0, 100.0, 0.5);
        assert!((e.view().zoom() / before - 2.0).abs() < 1e-3);
        touch(&mut t, &mut e, 2, Phase::Up, 290.0, 100.0, 0.6);
        // the finger left behind doesn't draw
        touch(&mut t, &mut e, 1, Phase::Move, 50.0, 50.0, 0.7);
        touch(&mut t, &mut e, 1, Phase::Up, 50.0, 50.0, 0.8);
        assert!(!painted(&e));
    }

    #[test]
    fn a_long_stroke_is_kept_when_a_second_finger_comes() {
        let (mut e, mut t) = (editor(), Touches::default());
        touch(&mut t, &mut e, 1, Phase::Down, 100.0, 100.0, 0.0);
        touch(&mut t, &mut e, 1, Phase::Move, 150.0, 100.0, 0.5);
        touch(&mut t, &mut e, 2, Phase::Down, 200.0, 150.0, 1.0);
        assert!(painted(&e) && e.can_undo());
    }

    /// A three-finger flip whose last lift never came (a system that keeps three-finger gestures'
    /// lifts for itself): the next finger to land says which are down, the lost one is called off,
    /// and one finger then turns nothing, two flip nothing. (Left held, it turned the canvas about
    /// the place nobody touched, and two fingers flipped as three.)
    #[test]
    fn a_finger_whose_lift_never_came_is_called_off_when_the_next_lands() {
        let (mut e, mut t) = (editor(), Touches::default());
        t.settings.page_flip.on = true;
        e.tap_tool(Tool::Pointer);
        for (id, x) in [(1, 100.0), (2, 150.0), (3, 200.0)] {
            touch(&mut t, &mut e, id, Phase::Down, x, 100.0, 0.0);
        }
        assert!(t.flip.is_some());
        for id in [1, 2, 3] {
            touch(&mut t, &mut e, id, Phase::Move, 50.0 * id as f32 + 50.0, 130.0, 0.1);
        }
        // two lifts come, the third doesn't
        touch(&mut t, &mut e, 1, Phase::Up, 100.0, 130.0, 0.2);
        touch(&mut t, &mut e, 2, Phase::Up, 150.0, 130.0, 0.2);
        assert_eq!(t.fingers.len(), 1);
        // a finger lands alone: the system says it is the only one down
        let view = e.view();
        assert_eq!(t.keep_live(&mut e, &[4], 1.0), 1);
        touch(&mut t, &mut e, 4, Phase::Down, 250.0, 120.0, 1.0);
        touch(&mut t, &mut e, 4, Phase::Move, 250.0, 60.0, 1.1);
        assert_eq!(e.view(), view, "one finger turns nothing");
        assert!(t.gesture.is_none() && t.flip.is_none());
        // a second with it pinches, as two fingers do, and doesn't flip
        assert_eq!(t.keep_live(&mut e, &[4, 5], 1.2), 0);
        touch(&mut t, &mut e, 5, Phase::Down, 100.0, 120.0, 1.2);
        assert!(t.gesture.is_some() && t.flip.is_none());
        touch(&mut t, &mut e, 5, Phase::Up, 100.0, 120.0, 1.3);
        touch(&mut t, &mut e, 4, Phase::Up, 250.0, 60.0, 1.3);
        assert!(!t.any_down());
        // every finger down and known: none called off
        touch(&mut t, &mut e, 6, Phase::Down, 100.0, 100.0, 2.0);
        assert_eq!(t.keep_live(&mut e, &[6, 7], 2.1), 0);
        assert_eq!(t.fingers.len(), 1);
    }

    /// A finger the canvas never heard land (on a bar beside it, or swiped in from the screen's
    /// edge as the system's), down as another lands: the one landing is a second finger, never a
    /// first one drawing alone. The two pinch the canvas and draw nothing; a quick tap of the two
    /// undoes nothing (half of it was the bar's); and a finger heard land after the landing was
    /// told (a held back one let go first) is counted once.
    #[test]
    fn a_finger_never_heard_land_makes_the_one_landing_a_second() {
        let (mut e, mut t) = (editor(), Touches::default());
        let bar = PointerAt { id: 1, kind: PointerKind::Touch, x: 20.0, y: 150.0 };
        let landing = PointerAt { id: 2, kind: PointerKind::Touch, x: 200.0, y: 100.0 };
        t.expect_landing(2, vec![bar, landing]);
        touch(&mut t, &mut e, 2, Phase::Down, 200.0, 100.0, 0.0);
        assert_eq!(t.fingers.len(), 2);
        assert!(t.gesture.is_some() && t.drawing.is_none() && t.waiting.is_none() && t.hold.is_none());
        let before = e.view().zoom();
        touch(&mut t, &mut e, 1, Phase::Move, 10.0, 150.0, 0.1);
        touch(&mut t, &mut e, 2, Phase::Move, 290.0, 100.0, 0.1);
        assert!(e.view().zoom() / before > 1.3, "the two pinched");
        touch(&mut t, &mut e, 2, Phase::Up, 290.0, 100.0, 0.2);
        touch(&mut t, &mut e, 1, Phase::Up, 10.0, 150.0, 0.2);
        assert!(!painted(&e) && !t.any_down());
        // a quick tap of the two
        e.add_drawing();
        t.expect_landing(4, vec![PointerAt { id: 3, ..bar }, PointerAt { id: 4, ..landing }]);
        touch(&mut t, &mut e, 4, Phase::Down, 200.0, 100.0, 1.0);
        touch(&mut t, &mut e, 3, Phase::Up, 20.0, 150.0, 1.05);
        assert_eq!(touch(&mut t, &mut e, 4, Phase::Up, 200.0, 100.0, 1.1), None);
        assert!(e.can_undo() && !t.any_down());
        // a pen, or a pointer heard land since the landing was told, isn't counted again
        let pen = PointerAt { id: 5, kind: PointerKind::Pen, ..bar };
        t.expect_landing(7, vec![pen, PointerAt { id: 6, ..bar }, PointerAt { id: 7, ..landing }]);
        touch(&mut t, &mut e, 6, Phase::Down, 20.0, 150.0, 2.0);
        touch(&mut t, &mut e, 7, Phase::Down, 200.0, 100.0, 2.0);
        assert_eq!(t.fingers.iter().map(|f| f.id).collect::<Vec<_>>(), [6, 7]);
        // (the landing told is used once)
        assert!(t.landing.is_none());
    }

    #[test]
    fn two_finger_tap_undoes_and_three_redoes() {
        let (mut e, mut t) = (editor(), Touches::default());
        e.add_drawing();
        touch(&mut t, &mut e, 1, Phase::Down, 100.0, 100.0, 0.0);
        touch(&mut t, &mut e, 2, Phase::Down, 150.0, 100.0, 0.02);
        touch(&mut t, &mut e, 1, Phase::Up, 100.0, 100.0, 0.1);
        assert_eq!(touch(&mut t, &mut e, 2, Phase::Up, 150.0, 100.0, 0.12), Some(TouchOutcome::Undo));
        assert_eq!(e.timeline().rows[0].cells.len(), 1);
        for (id, x) in [(1, 100.0), (2, 150.0), (3, 200.0)] {
            touch(&mut t, &mut e, id, Phase::Down, x, 100.0, 1.0);
        }
        touch(&mut t, &mut e, 1, Phase::Up, 100.0, 100.0, 1.1);
        touch(&mut t, &mut e, 2, Phase::Up, 150.0, 100.0, 1.1);
        assert_eq!(touch(&mut t, &mut e, 3, Phase::Up, 200.0, 100.0, 1.15), Some(TouchOutcome::Redo));
        assert_eq!(e.timeline().rows[0].cells.len(), 2);
        // too slow for a tap
        touch(&mut t, &mut e, 1, Phase::Down, 100.0, 100.0, 2.0);
        touch(&mut t, &mut e, 2, Phase::Down, 150.0, 100.0, 2.0);
        touch(&mut t, &mut e, 1, Phase::Up, 100.0, 100.0, 3.0);
        assert_eq!(touch(&mut t, &mut e, 2, Phase::Up, 150.0, 100.0, 3.0), None);
    }

    /// An opaque block of `rgb` round the canvas point under screen point (`x`, `y`).
    fn block(e: &mut Editor, x: f32, y: f32, rgb: u32) {
        let p = e.view().screen_to_canvas(Vec2::new(x, y)).unwrap();
        let px: Vec<u8> = (0..400).flat_map(|_| [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255]).collect();
        let k = e.selected_drawing_layer();
        let l = e.current_drawing_mut().and_then(|d| d.layers.get_mut(k)).unwrap();
        l.pixels.paste(p.x.round() as i32 - 10, p.y.round() as i32 - 10, 20, 20, &px);
    }

    /// The selected layer's alpha at the canvas point under screen point (`x`, `y`).
    fn ink_at(e: &Editor, x: f32, y: f32) -> u8 {
        let p = e.view().screen_to_canvas(Vec2::new(x, y)).unwrap();
        let k = e.selected_drawing_layer();
        e.current_drawing().and_then(|d| d.layers.get(k)).map_or(0, |l| l.pixels.pixel(p.x as u32, p.y as u32)[3])
    }

    /// The selected layer's ink: how many pixels hold any.
    fn inked(e: &Editor) -> usize {
        let k = e.selected_drawing_layer();
        let Some(l) = e.current_drawing().and_then(|d| d.layers.get(k)) else { return 0 };
        (0..200u32).flat_map(|x| (0..100u32).map(move |y| (x, y))).filter(|&(x, y)| l.pixels.pixel(x, y)[3] > 0).count()
    }

    #[test]
    fn a_finger_held_still_lays_nothing_and_a_quick_tap_lays_its_dot() {
        // held still: nothing under it at any moment, before the pipette or after
        let (mut e, mut t) = (editor(), Touches::default());
        touch(&mut t, &mut e, 1, Phase::Down, 150.0, 100.0, 0.0);
        assert_eq!((inked(&e), e.stroking()), (0, false));
        for now in [0.03, 0.2, 0.399] {
            assert!(!t.tick(&mut e, now));
            assert_eq!(inked(&e), 0, "nothing at {now} s");
        }
        assert!(t.tick(&mut e, 0.4));
        assert_eq!((e.tool(), inked(&e)), (Tool::Pipette, 0));
        touch(&mut t, &mut e, 1, Phase::Up, 150.0, 100.0, 0.8);
        assert_eq!((e.tool(), inked(&e), e.can_undo()), (Tool::Brush, 0, false));
        // a quick tap paints a dot where it lifts, one undo step
        touch(&mut t, &mut e, 2, Phase::Down, 150.0, 100.0, 1.0);
        assert_eq!(inked(&e), 0);
        touch(&mut t, &mut e, 2, Phase::Up, 150.0, 100.0, 1.1);
        assert!(ink_at(&e, 150.0, 100.0) > 0 && e.can_undo());
        // a finger that moves draws from where it first moved
        let (mut e, mut t) = (editor(), Touches::default());
        touch(&mut t, &mut e, 1, Phase::Down, 100.0, 100.0, 0.0);
        touch(&mut t, &mut e, 1, Phase::Move, 104.0, 100.0, 0.05);
        assert!(e.stroking() && ink_at(&e, 104.0, 100.0) > 0);
        // the eraser waits too; the transform tool takes its press at once
        let (mut e, mut t) = (editor(), Touches::default());
        e.tap_tool(Tool::Eraser);
        touch(&mut t, &mut e, 1, Phase::Down, 100.0, 100.0, 0.0);
        assert!(!e.stroking() && t.waiting.is_some());
        let (mut e, mut t) = (editor(), Touches::default());
        e.tap_tool(Tool::Pointer);
        touch(&mut t, &mut e, 1, Phase::Down, 100.0, 100.0, 0.0);
        assert!(t.waiting.is_none());
        // the pen draws at once, as before
        let (mut e, mut t) = (editor(), Touches::default());
        t.handle(&mut e, ev(1, Phase::Down, PointerKind::Pen, 150.0, 100.0, 0.0));
        assert!(e.stroking() && ink_at(&e, 150.0, 100.0) > 0);
    }

    #[test]
    fn a_fingers_stroke_takes_nothing_from_its_first_thirtieth_of_a_second() {
        // a finger landing at 60 and moving 1 unit a millisecond: its moves in the first 30 ms
        // are dropped, the stroke begins at its first move after them (as measured on the
        // reference: a quick finger stroke starts about 30 ms of travel after where it landed)
        let (mut e, mut t) = (editor(), Touches::default());
        e.set_brush_size_px(4.0);
        touch(&mut t, &mut e, 1, Phase::Down, 60.0, 100.0, 0.0);
        for ms in [8, 16, 24] {
            touch(&mut t, &mut e, 1, Phase::Move, 60.0 + ms as f32, 100.0, f64::from(ms) / 1000.0);
            assert!(!e.stroking() && inked(&e) == 0, "nothing yet at {ms} ms");
        }
        touch(&mut t, &mut e, 1, Phase::Move, 92.0, 100.0, 0.032);
        assert!(e.stroking() && ink_at(&e, 92.0, 100.0) > 0);
        touch(&mut t, &mut e, 1, Phase::Up, 110.0, 100.0, 0.05);
        assert!(ink_at(&e, 110.0, 100.0) > 0 && ink_at(&e, 70.0, 100.0) == 0 && ink_at(&e, 60.0, 100.0) == 0);
        // a tap shorter than that lays no dot; one as long lays its dot
        let (mut e, mut t) = (editor(), Touches::default());
        touch(&mut t, &mut e, 1, Phase::Down, 150.0, 100.0, 0.0);
        touch(&mut t, &mut e, 1, Phase::Up, 150.0, 100.0, 0.02);
        assert!(inked(&e) == 0 && !e.can_undo());
        touch(&mut t, &mut e, 2, Phase::Down, 150.0, 100.0, 1.0);
        touch(&mut t, &mut e, 2, Phase::Up, 150.0, 100.0, 1.03);
        assert!(ink_at(&e, 150.0, 100.0) > 0);
        // the pen begins at once
        let (mut e, mut t) = (editor(), Touches::default());
        t.handle(&mut e, ev(1, Phase::Down, PointerKind::Pen, 100.0, 100.0, 0.0));
        t.handle(&mut e, ev(1, Phase::Move, PointerKind::Pen, 108.0, 100.0, 0.008));
        assert!(ink_at(&e, 100.0, 100.0) > 0);
    }

    /// The ink's extent across and down (canvas pixels holding any).
    fn ink_extent(e: &Editor) -> (u32, u32) {
        let k = e.selected_drawing_layer();
        let Some(l) = e.current_drawing().and_then(|d| d.layers.get(k)) else { return (0, 0) };
        let inked: Vec<(u32, u32)> = (0..200u32)
            .flat_map(|x| (0..100u32).map(move |y| (x, y)))
            .filter(|&(x, y)| l.pixels.pixel(x, y)[3] > 0)
            .collect();
        let span = |f: fn(&(u32, u32)) -> u32| {
            let (lo, hi) = (inked.iter().map(f).min().unwrap_or(0), inked.iter().map(f).max().unwrap_or(0));
            if inked.is_empty() { 0 } else { hi - lo + 1 }
        };
        (span(|p| p.0), span(|p| p.1))
    }

    #[test]
    fn a_fingers_stamps_that_follow_the_pen_stay_unturned_and_a_pens_turn_its_way() {
        // a tall narrow shape turned the way the pen points: a finger reads as pointing right, so
        // its dot stands as drawn; a pen pointing up the screen turns it a quarter, lying wide
        let shaped = || {
            let mut e = editor();
            e.open_brush_editor();
            e.edit_brush(|b| {
                let w = &mut b.working;
                w.shape = tooncraft_engine::brush::textures::WAX_STICK.into();
                w.grain = tooncraft_engine::brush::PLAIN_GRAIN.into();
                w.rotation_behaviour = -1.0;
                (w.rotation_jitter, w.scatter, w.size_jitter) = (0.0, 0.0, 0.0);
                w.random_base_rotation = false;
            });
            e.close_brush_editor(true);
            e.set_brush_size_px(40.0);
            e
        };
        let (mut e, mut t) = (shaped(), Touches::default());
        touch(&mut t, &mut e, 1, Phase::Down, 150.0, 100.0, 1.0);
        touch(&mut t, &mut e, 1, Phase::Up, 150.0, 100.0, 1.04);
        let (wide, tall) = ink_extent(&e);
        assert!(tall > 0 && f64::from(tall) > 1.6 * f64::from(wide), "a finger's dot stands: {wide} x {tall}");
        let (mut e, mut t) = (shaped(), Touches::default());
        t.handle(&mut e, ev(1, Phase::Down, PointerKind::Pen, 150.0, 100.0, 0.0));
        t.handle(&mut e, ev(1, Phase::Up, PointerKind::Pen, 150.0, 100.0, 0.01));
        let (wide, tall) = ink_extent(&e);
        assert!(wide > 0 && f64::from(wide) > 1.6 * f64::from(tall), "a pen pointing up lays it wide: {wide} x {tall}");
    }

    #[test]
    fn a_finger_held_takes_the_pipette_up_until_it_lifts_and_what_it_drew_is_called_off() {
        let (mut e, mut t) = (editor(), Touches::default());
        block(&mut e, 150.0, 60.0, 0x3366CC);
        block(&mut e, 175.0, 60.0, 0x22AA44);
        touch(&mut t, &mut e, 1, Phase::Down, 150.0, 100.0, 0.0);
        assert_eq!(ink_at(&e, 150.0, 100.0), 0, "no dot while it is still");
        assert_eq!(t.due(), Some(LONG_PRESS));
        // wandering 9 points keeps it held (and draws from where it moved)
        touch(&mut t, &mut e, 1, Phase::Move, 159.0, 100.0, 0.2);
        touch(&mut t, &mut e, 1, Phase::Move, 155.0, 100.0, 0.3);
        assert!(ink_at(&e, 159.0, 100.0) > 0);
        assert!(!t.tick(&mut e, 0.399));
        assert!(t.tick(&mut e, 0.4));
        assert_eq!(t.due(), None);
        // what it drew is called off; the loupe 40 points above the finger
        assert!(ink_at(&e, 159.0, 100.0) == 0 && ink_at(&e, 155.0, 100.0) == 0 && !e.can_undo());
        let r = |v: f32| (v * 1000.0).round() / 1000.0;
        let l = e.pipette_loupe().unwrap();
        assert_eq!((e.tool(), r(l.x), r(l.y), l.current), (Tool::Pipette, 155.0, 60.0, 0x3366CC));
        touch(&mut t, &mut e, 1, Phase::Move, 175.0, 100.0, 0.6);
        assert_eq!(e.pipette_loupe().map(|l| (r(l.x), r(l.y), l.current)), Some((175.0, 60.0, 0x22AA44)));
        touch(&mut t, &mut e, 1, Phase::Up, 175.0, 100.0, 0.8);
        assert_eq!((e.tool(), e.colour().rgb_hex()), (Tool::Brush, 0x22AA44));
        assert_eq!(e.recent().first().map(|c| c.rgb_hex()), Some(0x22AA44));
        assert!(ink_at(&e, 175.0, 100.0) == 0 && !e.can_undo());
    }

    #[test]
    fn a_hold_needs_no_clock_when_the_pointer_lifts_after_its_time() {
        let (mut e, mut t) = (editor(), Touches::default());
        block(&mut e, 150.0, 60.0, 0x3366CC);
        touch(&mut t, &mut e, 1, Phase::Down, 150.0, 100.0, 0.0);
        touch(&mut t, &mut e, 1, Phase::Up, 150.0, 100.0, 0.5);
        assert_eq!((e.tool(), e.colour().rgb_hex()), (Tool::Brush, 0x3366CC));
        assert!(ink_at(&e, 150.0, 100.0) == 0 && !e.can_undo());
        // lifted sooner: a dot, no pipette
        touch(&mut t, &mut e, 2, Phase::Down, 150.0, 120.0, 1.0);
        touch(&mut t, &mut e, 2, Phase::Up, 150.0, 120.0, 1.39);
        assert!(ink_at(&e, 150.0, 120.0) > 0 && t.due().is_none());
        // a move reported late, already far off: no pipette; the stroke from where it moved
        touch(&mut t, &mut e, 3, Phase::Down, 100.0, 130.0, 2.0);
        touch(&mut t, &mut e, 3, Phase::Move, 120.0, 130.0, 2.5);
        touch(&mut t, &mut e, 3, Phase::Up, 120.0, 130.0, 2.6);
        assert_eq!(e.tool(), Tool::Brush);
        assert!(ink_at(&e, 120.0, 130.0) > 0);
    }

    #[test]
    fn the_gesture_settings_choose_which_pointers_and_tools_take_the_pipette() {
        // the pen only with its setting, a mouse always, a finger by its own
        let held = |kind: PointerKind, settings: GestureSettings, tool: Tool| {
            let (mut e, mut t) = (editor(), Touches::default());
            t.settings = settings;
            e.tap_tool(tool);
            t.handle(&mut e, ev(1, Phase::Down, kind, 150.0, 100.0, 0.0));
            t.tick(&mut e, 0.4) && e.tool() == Tool::Pipette
        };
        let d = GestureSettings::default();
        let off = GestureSettings { pipette_finger: false, pipette_pen: false, pipette_in_fill: false, ..d };
        assert!(held(PointerKind::Touch, d, Tool::Brush));
        assert!(!held(PointerKind::Touch, off, Tool::Brush));
        assert!(!held(PointerKind::Pen, d, Tool::Brush));
        assert!(held(PointerKind::Pen, GestureSettings { pipette_pen: true, ..d }, Tool::Brush));
        assert!(held(PointerKind::Mouse, off, Tool::Brush));
        // in the fill tool only with its setting too
        assert!(!held(PointerKind::Touch, d, Tool::Fill));
        assert!(held(PointerKind::Touch, GestureSettings { pipette_in_fill: true, ..d }, Tool::Fill));
        // the finger takes it even with finger drawing off (it draws nothing meanwhile)
        assert!(held(PointerKind::Touch, GestureSettings { finger_drawing: false, ..d }, Tool::Brush));
        // the eraser and the selection tool too; the pipette itself has no hold
        assert!(held(PointerKind::Touch, d, Tool::Eraser));
        assert!(held(PointerKind::Touch, d, Tool::Selection));
        let (mut e, mut t) = (editor(), Touches::default());
        e.tap_tool(Tool::Pipette);
        touch(&mut t, &mut e, 1, Phase::Down, 150.0, 100.0, 0.0);
        assert!(!t.tick(&mut e, 0.5));
    }

    #[test]
    fn a_mouse_that_may_be_a_tablets_pen_takes_the_pipette_up_only_as_the_pens_setting_says() {
        // (a pen display's pen the system hands over as the mouse: resting at a stroke's start it
        // took the pipette up whatever the settings said, #85)
        // its time come by the clock, or by a move where it rests (the same either way)
        let held = |settings: GestureSettings, may_be_pen: bool, tool: Tool| {
            let by = |clock: bool| {
                let (mut e, mut t) = (editor(), Touches::default());
                (t.settings, t.mouse_may_be_pen) = (settings, may_be_pen);
                e.tap_tool(tool);
                t.handle(&mut e, ev(1, Phase::Down, PointerKind::Mouse, 150.0, 100.0, 0.0));
                if clock {
                    t.tick(&mut e, 0.4) && e.tool() == Tool::Pipette
                } else {
                    t.handle(&mut e, ev(1, Phase::Move, PointerKind::Mouse, 151.0, 100.0, 0.9));
                    e.tool() == Tool::Pipette
                }
            };
            let (clock, moved) = (by(true), by(false));
            assert_eq!(clock, moved, "{tool:?}: the clock's and a move's say");
            clock
        };
        let d = GestureSettings::default();
        let off = GestureSettings { pipette_finger: false, pipette_pen: false, pipette_in_fill: false, ..d };
        let pen_on = GestureSettings { pipette_pen: true, ..d };
        // with the pen's setting off (by default, or with everything off) never
        for tool in [Tool::Brush, Tool::Eraser, Tool::Smudge, Tool::Selection, Tool::Fill, Tool::Pointer] {
            assert!(!held(d, true, tool), "{tool:?}, the settings as they come");
            assert!(!held(off, true, tool), "{tool:?}, every pipette setting off");
            assert!(!held(GestureSettings { pipette_in_fill: true, ..d }, true, tool), "{tool:?}, in the fill tool on");
        }
        // with it on, as a pen's hold: in the fill tool only with that setting too
        assert!(held(pen_on, true, Tool::Brush));
        assert!(held(pen_on, true, Tool::Eraser));
        assert!(!held(pen_on, true, Tool::Fill));
        assert!(held(GestureSettings { pipette_in_fill: true, ..pen_on }, true, Tool::Fill));
        // the finger's setting is the finger's alone
        assert!(!held(GestureSettings { pipette_finger: true, pipette_pen: false, ..d }, true, Tool::Brush));
        // a mouse that is only ever a mouse: always, as before
        assert!(held(off, false, Tool::Brush));
        assert!(held(d, false, Tool::Brush));
    }

    #[test]
    fn a_pen_resting_at_a_strokes_start_draws_the_stroke_whole_with_its_pipette_setting_off() {
        // the pen as a pen, and as the mouse it may come as; held still a second, then drawn on
        let d = GestureSettings::default();
        let off = GestureSettings { pipette_finger: false, pipette_pen: false, pipette_in_fill: false, ..d };
        for kind in [PointerKind::Pen, PointerKind::Mouse] {
            for settings in [d, off] {
                let (mut e, mut t) = (editor(), Touches::default());
                (t.settings, t.mouse_may_be_pen) = (settings, true);
                let colour = e.colour().rgb_hex();
                t.handle(&mut e, ev(1, Phase::Down, kind, 100.0, 100.0, 0.0));
                t.handle(&mut e, ev(1, Phase::Move, kind, 101.0, 100.0, 0.5));
                assert!(!t.tick(&mut e, 1.0) && t.due().is_none(), "{kind:?}: no hold waits");
                for (i, x) in [110.0, 130.0, 150.0, 170.0, 190.0].into_iter().enumerate() {
                    t.handle(&mut e, ev(1, Phase::Move, kind, x, 100.0, 1.1 + 0.05 * i as f64));
                }
                t.handle(&mut e, ev(1, Phase::Up, kind, 190.0, 100.0, 1.4));
                assert_eq!((e.tool(), e.colour().rgb_hex()), (Tool::Brush, colour), "{kind:?}: no pipette");
                assert!(e.pipette_loupe().is_none());
                // where it rested, and all the way along
                for x in [100.0, 130.0, 160.0, 190.0] {
                    assert!(ink_at(&e, x, 100.0) > 0, "{kind:?}: ink at {x}");
                }
                assert!(e.can_undo());
            }
        }
    }

    #[test]
    fn a_move_away_or_a_second_finger_lets_the_hold_go() {
        // 11 points away
        let (mut e, mut t) = (editor(), Touches::default());
        touch(&mut t, &mut e, 1, Phase::Down, 150.0, 100.0, 0.0);
        touch(&mut t, &mut e, 1, Phase::Move, 161.0, 100.0, 0.1);
        touch(&mut t, &mut e, 1, Phase::Move, 150.0, 100.0, 0.2);
        assert!(t.due().is_none() && !t.tick(&mut e, 0.5));
        assert_eq!(e.tool(), Tool::Brush);
        // on a screen of twice the density, 20 pixels are 10 points: still held
        let mut e2 = editor();
        e2.set_viewport(Viewport { width: 600.0, height: 400.0, density: 2.0, insets: [0.0; 4] });
        let mut t2 = Touches::default();
        touch(&mut t2, &mut e2, 1, Phase::Down, 300.0, 200.0, 0.0);
        touch(&mut t2, &mut e2, 1, Phase::Move, 320.0, 200.0, 0.1);
        assert!(t2.tick(&mut e2, 0.4));
        // a second finger: a gesture
        let (mut e, mut t) = (editor(), Touches::default());
        touch(&mut t, &mut e, 1, Phase::Down, 150.0, 100.0, 0.0);
        touch(&mut t, &mut e, 2, Phase::Down, 200.0, 100.0, 0.1);
        assert!(!t.tick(&mut e, 0.5));
        // Liquify keeps its strokes
        let (mut e, mut t) = (editor(), Touches::default());
        e.tap_tool(Tool::Smudge);
        assert!(e.toggle_liquify() && e.liquify_active());
        touch(&mut t, &mut e, 1, Phase::Down, 150.0, 100.0, 0.0);
        assert!(!t.tick(&mut e, 0.5));
        assert_eq!(e.tool(), Tool::Smudge);
    }

    #[test]
    fn a_quick_pinch_in_fits_the_canvas() {
        let (mut e, mut t) = (editor(), Touches::default());
        e.gesture(Vec2::ZERO, Vec2::new(40.0, 0.0), 1.5, 0.0);
        let fitted = {
            let mut f = editor();
            f.fit();
            f.view()
        };
        touch(&mut t, &mut e, 1, Phase::Down, 50.0, 100.0, 0.0);
        touch(&mut t, &mut e, 2, Phase::Down, 250.0, 100.0, 0.0);
        touch(&mut t, &mut e, 2, Phase::Move, 100.0, 100.0, 0.1);
        touch(&mut t, &mut e, 1, Phase::Up, 50.0, 100.0, 0.15);
        assert_eq!(touch(&mut t, &mut e, 2, Phase::Up, 100.0, 100.0, 0.2), None);
        // the canvas glides there as the clock steps it
        assert!(e.view_gliding() && e.view() != fitted);
        e.tick(5.0);
        e.tick(5.0 + crate::editor::VIEW_GLIDE);
        assert_eq!(e.view(), fitted);
        assert!(!e.view_gliding());
    }

    #[test]
    fn the_canvas_glides_to_a_refit_eased_in_and_out_and_a_new_gesture_calls_it_off() {
        let glide = crate::editor::VIEW_GLIDE;
        // a quick pinch in from a view turned 0.4 and zoomed in
        let start = |e: &mut Editor, t: &mut Touches| {
            e.gesture(Vec2::new(150.0, 100.0), Vec2::ZERO, 2.0, 0.4);
            touch(t, e, 1, Phase::Down, 50.0, 100.0, 0.0);
            touch(t, e, 2, Phase::Down, 250.0, 100.0, 0.0);
            touch(t, e, 2, Phase::Move, 100.0, 100.0, 0.1);
            let out = touch(t, e, 1, Phase::Up, 50.0, 100.0, 0.15);
            touch(t, e, 2, Phase::Up, 100.0, 100.0, 0.2);
            out
        };
        let (mut e, mut t) = (editor(), Touches::default());
        assert_eq!(start(&mut e, &mut t), Some(TouchOutcome::Refit));
        let from = e.view();
        let turn = from.rotation();
        assert!((turn - 0.4).abs() < 1e-4, "{turn}");
        // the first step starts the clock where the canvas is
        assert!(e.tick(10.0) && e.view() == from);
        // a quarter of the way in time: 4 · 0.25³ of the way (cubic in and out); half: half
        e.tick(10.0 + glide / 4.0);
        assert!((e.view().rotation() - turn * (1.0 - 0.0625)).abs() < 1e-4, "{}", e.view().rotation());
        e.tick(10.0 + glide / 2.0);
        assert!((e.view().rotation() - turn * 0.5).abs() < 1e-4, "{}", e.view().rotation());
        e.tick(10.0 + glide);
        assert!(e.view().rotation().abs() < 1e-6 && !e.view_gliding() && !e.tick(11.0));
        // a gesture begun while it glides calls the glide off; the gesture moves the canvas on from there
        let (mut e, mut t) = (editor(), Touches::default());
        start(&mut e, &mut t);
        e.tick(20.0);
        e.tick(20.0 + glide / 2.0);
        let midway = e.view();
        touch(&mut t, &mut e, 1, Phase::Down, 50.0, 100.0, 21.0);
        touch(&mut t, &mut e, 2, Phase::Down, 250.0, 100.0, 21.0);
        touch(&mut t, &mut e, 2, Phase::Move, 260.0, 100.0, 21.1);
        assert!(!e.view_gliding() && e.view() != midway);
        let moved = e.view();
        assert!(!e.tick(21.2) && e.view() == moved);
    }

    #[test]
    fn only_a_quick_sharp_pinch_in_fits_and_a_near_square_turn_goes_square() {
        // two fingers 200 apart drawn in to `to` apart in `steps` moves `gap` seconds apart, lifted
        // at `end`
        let pinch = |to: f32, steps: u32, gap: f64, end: f64| {
            let (mut e, mut t) = (editor(), Touches::default());
            e.gesture(Vec2::ZERO, Vec2::new(40.0, 0.0), 1.5, 0.0);
            touch(&mut t, &mut e, 1, Phase::Down, 50.0, 100.0, 0.0);
            touch(&mut t, &mut e, 2, Phase::Down, 250.0, 100.0, 0.0);
            for k in 1..=steps {
                let x = 250.0 - (200.0 - to) * k as f32 / steps as f32;
                touch(&mut t, &mut e, 2, Phase::Move, x, 100.0, gap * f64::from(k));
            }
            let out = touch(&mut t, &mut e, 1, Phase::Up, 50.0, 100.0, end);
            touch(&mut t, &mut e, 2, Phase::Up, 50.0 + to, 100.0, end);
            out
        };
        // in by half within a step: a refit; the same spread over 40 steps of a sixtieth (each
        // above 0.85 of the last), or a sharp one ending after 0.4 s: none
        assert_eq!(pinch(100.0, 1, 0.1, 0.2), Some(TouchOutcome::Refit));
        assert_eq!(pinch(100.0, 40, 1.0 / 60.0, 0.68), None);
        assert_eq!(pinch(100.0, 1, 0.1, 0.45), None);
        // many quick events within a step count as one step
        assert_eq!(pinch(100.0, 10, 0.002, 0.1), Some(TouchOutcome::Refit));
        // a turn left 0.05 off square goes square about the screen's middle, one 0.1 off stays
        let turned = |by: f32| {
            let (mut e, mut t) = (editor(), Touches::default());
            let r = 100.0;
            touch(&mut t, &mut e, 1, Phase::Down, 150.0 - r, 100.0, 0.0);
            touch(&mut t, &mut e, 2, Phase::Down, 150.0 + r, 100.0, 0.0);
            let (s, c) = by.sin_cos();
            touch(&mut t, &mut e, 1, Phase::Move, 150.0 - r * c, 100.0 - r * s, 0.5);
            touch(&mut t, &mut e, 2, Phase::Move, 150.0 + r * c, 100.0 + r * s, 0.5);
            touch(&mut t, &mut e, 1, Phase::Up, 150.0 - r * c, 100.0 - r * s, 0.6);
            touch(&mut t, &mut e, 2, Phase::Up, 150.0 + r * c, 100.0 + r * s, 0.6);
            // squared, it glides there
            e.tick(1.0);
            e.tick(2.0);
            e.view()
        };
        let square = turned(0.05);
        assert!(square.rotation().abs() < 1e-5, "{}", square.rotation());
        let middle = square.to_screen().apply(editor().view().screen_to_canvas(Vec2::new(150.0, 100.0)).unwrap());
        assert!(middle.distance(Vec2::new(150.0, 100.0)) < 1e-2);
        assert!((turned(0.1).rotation() - 0.1).abs() < 1e-4);
        // called off: the canvas goes back where it was
        let (mut e, mut t) = (editor(), Touches::default());
        let before = e.view();
        touch(&mut t, &mut e, 1, Phase::Down, 50.0, 100.0, 0.0);
        touch(&mut t, &mut e, 2, Phase::Down, 250.0, 100.0, 0.0);
        touch(&mut t, &mut e, 2, Phase::Move, 280.0, 130.0, 0.2);
        assert_ne!(e.view(), before);
        touch(&mut t, &mut e, 1, Phase::Cancel, 50.0, 100.0, 0.3);
        touch(&mut t, &mut e, 2, Phase::Cancel, 280.0, 130.0, 0.3);
        assert_eq!(e.view(), before);
    }

    #[test]
    fn a_second_finger_within_three_tenths_calls_the_stroke_off() {
        let stroke = |second: f64| {
            let (mut e, mut t) = (editor(), Touches::default());
            touch(&mut t, &mut e, 1, Phase::Down, 100.0, 100.0, 0.0);
            touch(&mut t, &mut e, 1, Phase::Move, 120.0, 100.0, 0.05);
            touch(&mut t, &mut e, 2, Phase::Down, 200.0, 150.0, second);
            painted(&e)
        };
        assert!(!stroke(0.28));
        assert!(stroke(0.32));
    }

    /// Three fingers at x 100, 150 and 200 put down at height `y`, or moved there one by one.
    fn three(t: &mut Touches, e: &mut Editor, phase: Phase, y: f32, time: f64) -> Option<TouchOutcome> {
        let mut out = None;
        for (id, x) in [(1, 100.0), (2, 150.0), (3, 200.0)] {
            out = touch(t, e, id, phase, x, y, time);
        }
        out
    }

    #[test]
    fn three_fingers_moved_down_flip_to_later_frames_and_back_when_one_lifts() {
        let (mut e, mut t) = (editor(), Touches::default());
        e.go_to_frame(5);
        let view = e.view();
        three(&mut t, &mut e, Phase::Down, 100.0, 0.0);
        assert!(t.flip_wheel(&e).is_none(), "no wheel before the fingers move");
        // 10 points a frame at 50 %: 30 down is 3 on
        three(&mut t, &mut e, Phase::Move, 130.0, 0.1);
        assert_eq!(e.frame(), 8);
        let w = t.flip_wheel(&e).unwrap();
        let middle = w.rows.iter().find(|r| r.alpha >= 1.0).map(|r| r.text.clone());
        assert_eq!(middle, Some("8".into()));
        // a wheel 100 points tall shows two rows and a half either side
        let texts: Vec<&str> = w.rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["6", "7", "8", "9", "10"]);
        // 40 up from where they began: 4 back, stopping at 1; far down: 10 on at the most
        three(&mut t, &mut e, Phase::Move, 60.0, 0.2);
        assert_eq!(e.frame(), 1);
        three(&mut t, &mut e, Phase::Move, 400.0, 0.3);
        assert_eq!(e.frame(), 15);
        assert_eq!(e.view(), view, "the canvas stays put");
        // a finger lifts: back to 5, the wheel gone, no undo step
        assert_eq!(touch(&mut t, &mut e, 1, Phase::Up, 100.0, 400.0, 0.4), None);
        assert_eq!(e.frame(), 5);
        assert!(t.flip_wheel(&e).is_none() && !e.can_undo());
        // the others draw nothing and, the frame having changed, redo nothing
        touch(&mut t, &mut e, 2, Phase::Move, 150.0, 300.0, 0.45);
        touch(&mut t, &mut e, 2, Phase::Up, 150.0, 300.0, 0.5);
        assert_eq!(touch(&mut t, &mut e, 3, Phase::Up, 200.0, 400.0, 0.5), None);
        assert!(!painted(&e));
    }

    #[test]
    fn the_page_flip_follows_its_settings() {
        let flip = |settings: PageFlipSettings, start: u32, to: f32| {
            let (mut e, mut t) = (editor(), Touches::default());
            t.settings.page_flip = settings;
            for f in [4, 8, 12] {
                e.go_to_frame(f);
                e.add_drawing();
            }
            e.go_to_frame(start);
            three(&mut t, &mut e, Phase::Down, 100.0, 0.0);
            three(&mut t, &mut e, Phase::Move, to, 0.1);
            let during = e.frame();
            three(&mut t, &mut e, Phase::Up, to, 0.2);
            (during, e.frame())
        };
        let d = PageFlipSettings::default();
        assert_eq!(flip(d, 5, 120.0), (7, 5));
        // kept where it got to
        assert_eq!(flip(PageFlipSettings { reset: false, ..d }, 5, 120.0), (7, 7));
        // inverted: up is later
        assert_eq!(flip(PageFlipSettings { invert: true, ..d }, 5, 80.0), (7, 5));
        // 2 frames either way at the most; 0 %: 20 points a frame
        assert_eq!(flip(PageFlipSettings { frames: 2, ..d }, 5, 300.0), (7, 5));
        assert_eq!(flip(PageFlipSettings { sensitivity: 0.0, ..d }, 5, 140.0), (7, 5));
        // by drawings (starting at 1, 4, 8, 12): from frame 5 (the one at 4) two on is 12
        assert_eq!(flip(PageFlipSettings { drawings: true, ..d }, 5, 120.0), (12, 5));
        // off: three fingers flip nothing
        assert_eq!(flip(PageFlipSettings { on: false, ..d }, 5, 140.0), (5, 5));
    }

    #[test]
    fn a_three_finger_tap_still_redoes_and_a_finger_moved_first_keeps_its_gesture() {
        let (mut e, mut t) = (editor(), Touches::default());
        e.add_drawing();
        assert!(e.undo());
        e.go_to_frame(5);
        three(&mut t, &mut e, Phase::Down, 100.0, 0.0);
        touch(&mut t, &mut e, 1, Phase::Up, 100.0, 100.0, 0.1);
        touch(&mut t, &mut e, 2, Phase::Up, 150.0, 100.0, 0.1);
        assert_eq!(touch(&mut t, &mut e, 3, Phase::Up, 200.0, 100.0, 0.12), Some(TouchOutcome::Redo));
        // two fingers already pinching: the third flips nothing
        let (mut e, mut t) = (editor(), Touches::default());
        e.go_to_frame(5);
        touch(&mut t, &mut e, 1, Phase::Down, 100.0, 100.0, 0.0);
        touch(&mut t, &mut e, 2, Phase::Down, 150.0, 100.0, 0.0);
        touch(&mut t, &mut e, 2, Phase::Move, 180.0, 100.0, 0.1);
        touch(&mut t, &mut e, 3, Phase::Down, 200.0, 100.0, 0.2);
        three(&mut t, &mut e, Phase::Move, 150.0, 0.3);
        assert_eq!(e.frame(), 5);
        assert!(t.flip_wheel(&e).is_none());
    }

    #[test]
    fn touch_detection_sensitivity_sets_how_large_a_touch_a_tap_takes() {
        // none: 40; half: 65; just short of all: 89.95; from 99.9 % on: no limit
        assert_eq!(tap_radius_limit(0.0), Some(40.0));
        assert_eq!(tap_radius_limit(0.5), Some(65.0));
        assert!(tap_radius_limit(0.998).is_some_and(|r| (r - 89.9).abs() < 1e-3));
        assert_eq!(tap_radius_limit(0.999), None);
        assert_eq!(tap_radius_limit(1.0), None);
        assert_eq!(tap_radius_limit(-1.0), Some(40.0));
        // a two-finger tap with touches `radius` across at sensitivity `s` (density 2): undone?
        let undoes = |s: f32, radius: f32| {
            let (mut e, mut t) = (editor(), Touches::default());
            e.set_viewport(Viewport { width: 600.0, height: 400.0, density: 2.0, insets: [0.0; 4] });
            e.add_drawing();
            t.settings.touch_sensitivity = s;
            let big = |id, phase, x, time| PointerEvent {
                radius: radius * 2.0,
                ..ev(id, phase, PointerKind::Touch, x, 200.0, time)
            };
            t.handle(&mut e, big(1, Phase::Down, 200.0, 0.0));
            t.handle(&mut e, big(2, Phase::Down, 300.0, 0.02));
            t.handle(&mut e, big(1, Phase::Up, 200.0, 0.1));
            t.handle(&mut e, big(2, Phase::Up, 300.0, 0.12)) == Some(TouchOutcome::Undo)
        };
        assert!(undoes(1.0, 120.0), "no limit at 100 %");
        assert!(undoes(0.5, 65.0) && !undoes(0.5, 66.0));
        assert!(undoes(0.0, 40.0) && !undoes(0.0, 41.0));
        // a large touch draws and moves the canvas like any other
        let (mut e, mut t) = (editor(), Touches::default());
        let mut big = ev(9, Phase::Down, PointerKind::Touch, 100.0, 100.0, 5.0);
        big.radius = 60.0;
        t.handle(&mut e, big);
        t.handle(&mut e, PointerEvent { phase: Phase::Move, x: 105.0, time: 5.05, ..big });
        assert!(e.stroking());
    }

    #[test]
    fn a_held_value_keeps_the_canvas_unturned_and_a_quick_pinch_from_fitting() {
        use crate::app_values::{Held, KEEP_FIT, KEEP_TURN};
        // two fingers turned half a radian: the canvas turns, unless a plugin holds its turn
        let turned = |held: Held| {
            let (mut e, mut t) = (editor(), Touches::default());
            e.set_held(held);
            let r = 100.0;
            touch(&mut t, &mut e, 1, Phase::Down, 150.0 - r, 100.0, 0.0);
            touch(&mut t, &mut e, 2, Phase::Down, 150.0 + r, 100.0, 0.0);
            let (s, c) = 0.5_f32.sin_cos();
            touch(&mut t, &mut e, 1, Phase::Move, 150.0 - r * c, 100.0 - r * s, 0.5);
            touch(&mut t, &mut e, 2, Phase::Move, 150.0 + r * c, 100.0 + r * s, 0.5);
            e.view().rotation()
        };
        let free = turned(Held::default());
        assert!((free - 0.5).abs() < 1e-3, "{free}");
        let kept = turned(Held::new(vec![(KEEP_TURN.into(), 1)]));
        assert!(kept.abs() < 1e-6, "{kept}");
        // a quick pinch in fits the canvas, unless a plugin holds its size
        let pinch = |held: Held| {
            let (mut e, mut t) = (editor(), Touches::default());
            e.set_held(held);
            e.gesture(Vec2::ZERO, Vec2::new(40.0, 0.0), 1.5, 0.0);
            touch(&mut t, &mut e, 1, Phase::Down, 50.0, 100.0, 0.0);
            touch(&mut t, &mut e, 2, Phase::Down, 250.0, 100.0, 0.0);
            touch(&mut t, &mut e, 2, Phase::Move, 100.0, 100.0, 0.1);
            let out = touch(&mut t, &mut e, 1, Phase::Up, 50.0, 100.0, 0.15);
            touch(&mut t, &mut e, 2, Phase::Up, 100.0, 100.0, 0.2);
            out
        };
        assert_eq!(pinch(Held::default()), Some(TouchOutcome::Refit));
        assert_eq!(pinch(Held::new(vec![(KEEP_FIT.into(), 1)])), None);
        // a turn near square goes square as near as a plugin holds it (0: never; 0.12 radians)
        let lifted = |by: f32, held: Held| {
            let (mut e, mut t) = (editor(), Touches::default());
            e.set_held(held);
            let r = 100.0;
            let (s, c) = by.sin_cos();
            touch(&mut t, &mut e, 1, Phase::Down, 150.0 - r, 100.0, 0.0);
            touch(&mut t, &mut e, 2, Phase::Down, 150.0 + r, 100.0, 0.0);
            touch(&mut t, &mut e, 1, Phase::Move, 150.0 - r * c, 100.0 - r * s, 0.5);
            touch(&mut t, &mut e, 2, Phase::Move, 150.0 + r * c, 100.0 + r * s, 0.5);
            touch(&mut t, &mut e, 1, Phase::Up, 150.0 - r * c, 100.0 - r * s, 0.6);
            touch(&mut t, &mut e, 2, Phase::Up, 150.0 + r * c, 100.0 + r * s, 0.6);
            e.tick(1.0);
            e.tick(2.0);
            e.view().rotation()
        };
        let within = |hundredths: i64| Held::new(vec![(crate::app_values::SQUARE_WITHIN.into(), hundredths)]);
        assert!(lifted(0.05, Held::default()).abs() < 1e-5);
        assert!((lifted(0.05, within(0)) - 0.05).abs() < 1e-4);
        assert!(lifted(0.1, within(12)).abs() < 1e-5);
        assert!((lifted(0.1, Held::default()) - 0.1).abs() < 1e-4);
        // the usual, as the table gives it, is the app's own
        assert_eq!(
            Held::default().value(crate::app_values::SQUARE_WITHIN) as f32 / 100.0,
            crate::editor::SQUARE_UP_WITHIN
        );
    }
}
