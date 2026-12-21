//! What the log says of the pointers on the canvas, as `crate::touch` hands their events and
//! strokes on: each stroke's line as it ends (its pointer, its tool, its samples, its length on the
//! canvas, the pressure the system gave, how it ended), a run of dots in a row as one line, a press
//! no tool took, and input that is odd: a pointer going down again without lifting, a lift that
//! never came, a lift that never went down, a pointer down whose landing never came, a mouse's
//! events in a pen's stroke, a pointer whose kind changes while it is down, a place that isn't a
//! number. Each is a note of its own kind (see
//! [`super::notes`]), so that a run of one doesn't keep the others out. In a session, a stroke's
//! line ends with what its frames made of it (see [`super::stroke_lag`]).

use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use tooncraft_engine::geom::Vec2;

use super::notes::{Limit, note_with};
use super::stroke_lag::StrokeLag;
use crate::editor::Tool;
use crate::touch::{Phase, PointerEvent, PointerKind};

/// Strokes: the first fifty, then one each ten seconds (ten saved up over a pause).
pub(crate) const STROKES: Limit = Limit { first: 50, every: Duration::from_secs(10), saved: 10 };
/// Odd input: the first twenty, then one a minute (three saved up).
pub(crate) const ODD: Limit = Limit { first: 20, every: Duration::from_secs(60), saved: 3 };

/// The kinds of note.
const STROKE: &str = "stroke";
const NOT_LIFTED: &str = "stroke not lifted";
const DOTS: &str = "dot strokes";
const STROKE_END: &str = "stroke's end";
const ODD_INPUT: &str = "odd input";
const NOT_TAKEN: &str = "press not taken";

/// A stroke that never goes further than this from where it began (interface units) is a dot.
const DOT_SLOP: f32 = 1.0;
/// A dot beginning longer than this after the last (seconds) begins another run.
const DOT_GAP: f64 = 2.0;
/// A run of dots under way is told each time it reaches another this many.
const DOTS_TOLD_EVERY: u32 = 50;
/// A pointer not heard of for this long (seconds) whose lift never came is told when another
/// goes down.
const STALE: f64 = 5.0;
/// The most pointers kept as down (the oldest go first).
const DOWN_MOST: usize = 16;

/// How a stroke ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StrokeEnd {
    /// Its pointer lifted.
    Lifted,
    /// The system called it off (its Cancel: the window lost the focus, the pen left the screen's
    /// range, the system took the touch).
    Cancelled,
    /// A second finger came: a gesture. Kept if the stroke had gone on long enough.
    SecondFinger { kept: bool },
    /// Two fingers on the ruler took over.
    Ruler { kept: bool },
    /// Held still: the pipette took over.
    Pipette,
    /// The pen went down while a finger drew.
    PenTookOver,
    /// Its own pointer went down again before it lifted.
    PressedAgain,
    /// Another pen or mouse went down before it lifted.
    AnotherPress,
}

impl StrokeEnd {
    fn words(self) -> &'static str {
        match self {
            StrokeEnd::Lifted => "lifted",
            StrokeEnd::Cancelled => "cancelled by the system",
            StrokeEnd::SecondFinger { kept: false } => "called off by a second finger",
            StrokeEnd::SecondFinger { kept: true } => "ended by a second finger, kept",
            StrokeEnd::Ruler { kept: false } => "called off by two fingers on the ruler",
            StrokeEnd::Ruler { kept: true } => "ended by two fingers on the ruler, kept",
            StrokeEnd::Pipette => "called off: held still, the pipette took over",
            StrokeEnd::PenTookOver => "ended by the pen going down, kept",
            StrokeEnd::PressedAgain => "ended by its pointer going down again without a lift, kept",
            StrokeEnd::AnotherPress => "ended by another pointer going down, kept",
        }
    }

    /// Whether the system's input itself went wrong (rather than a gesture taking over).
    fn odd(self) -> bool {
        matches!(self, StrokeEnd::Cancelled | StrokeEnd::PressedAgain | StrokeEnd::AnotherPress)
    }
}

/// A stroke under way, as the log keeps it.
#[derive(Clone, Copy, Debug)]
struct Stroke {
    id: u64,
    kind: PointerKind,
    tool: Tool,
    /// When it began and when it was last heard of (the events' clock, seconds).
    began: f64,
    last: f64,
    samples: u32,
    /// Where it began on the screen, the farthest it went from there, and one interface unit
    /// there (screen units).
    from: Vec2,
    farthest: f32,
    unit: f32,
    /// Where it was last on the canvas, and how far it went there (canvas pixels).
    at: Option<Vec2>,
    length: f32,
    /// The pressure the system gave while it was down (the least, the most), and how many samples
    /// came with none (a pen's: drawn at full pressure).
    pressure: Option<(f32, f32)>,
    unpressed: u32,
}

impl Stroke {
    fn sample(&mut self, ev: &PointerEvent, canvas: Option<Vec2>) {
        self.samples = self.samples.saturating_add(1);
        if ev.time.is_finite() {
            self.last = ev.time;
        }
        let at = Vec2::new(ev.x, ev.y);
        if at.is_finite() {
            self.farthest = self.farthest.max(at.distance(self.from));
        }
        if let Some(p) = canvas.filter(|p| p.is_finite()) {
            if let Some(before) = self.at {
                self.length += p.distance(before);
            }
            self.at = Some(p);
        }
        // a lift's pressure is often none: only while down
        if ev.phase != Phase::Up {
            if ev.pressure.is_finite() && ev.pressure > 0.0 {
                let p = ev.pressure;
                self.pressure = Some(self.pressure.map_or((p, p), |(lo, hi)| (lo.min(p), hi.max(p))));
            } else {
                self.unpressed = self.unpressed.saturating_add(1);
            }
        }
    }

    /// Whether it never left where it began.
    fn dot(&self) -> bool {
        self.farthest <= DOT_SLOP * self.unit.max(1e-3)
    }

    /// Its line in the log, ended `how`.
    fn line(&self, how: StrokeEnd) -> String {
        let mut line = format!(
            "{} stroke with the {}: {} samples in {:.2} s, {} px long on the canvas",
            kind_name(self.kind),
            tool_name(self.tool),
            self.samples,
            (self.last - self.began).max(0.0),
            short(self.length)
        );
        if self.kind == PointerKind::Pen {
            match self.pressure {
                Some((lo, hi)) => line.push_str(&format!(", pressure {lo:.2}–{hi:.2}")),
                None => line.push_str(", no pressure"),
            }
            if self.unpressed > 0 && self.pressure.is_some() {
                line.push_str(&format!(", {} samples with no pressure (drawn at full)", self.unpressed));
            }
        }
        if self.dot() {
            line.push_str(", a dot");
        }
        line.push_str(&format!(", {}", how.words()));
        line
    }
}

/// Dots in a row: one pointer kind and tool, each beginning within [`DOT_GAP`] of the last.
#[derive(Clone, Copy, Debug)]
struct Dots {
    count: u32,
    kind: PointerKind,
    tool: Tool,
    first: f64,
    last: f64,
}

/// A pointer down, as the log keeps it.
#[derive(Clone, Copy, Debug)]
struct Down {
    id: u64,
    kind: PointerKind,
    /// When it went down and when it was last heard of.
    at: f64,
    heard: f64,
    /// A mouse's events while it (a pen) was down.
    mice: u32,
    /// It came as another kind after it went down (told once).
    changed: bool,
}

/// The pointers and strokes the log keeps track of (see the module's note).
#[derive(Debug, Default)]
pub(crate) struct InputLog {
    down: Vec<Down>,
    stroke: Option<Stroke>,
    dots: Option<Dots>,
    /// What the frames make of the stroke under way, kept with the session's (none for pointers
    /// handled alone, as in tests), and when the session's clock began: its line ends with it.
    lag: Option<(Arc<Mutex<StrokeLag>>, Instant)>,
    /// Strokes begun so far (for the touches' ring: a press that began one did something).
    begun: u64,
}

impl InputLog {
    /// The strokes' lines end with what `lag` (the session's, whose clock began at `clock`) makes
    /// of them.
    pub(crate) fn watch_lag(&mut self, lag: Arc<Mutex<StrokeLag>>, clock: Instant) {
        self.lag = Some((lag, clock));
    }

    /// What the brush of the stroke just begun lays (see [`crate::brushes::tip_words`]).
    pub(crate) fn lays(&mut self, words: String) {
        if let Some((lag, _)) = &self.lag {
            lag.lock().lays(words);
        }
    }

    /// How many strokes began so far.
    pub(crate) fn begun(&self) -> u64 {
        self.begun
    }

    /// An event as the system gave it, before anything is done with it: what is odd about it is
    /// told.
    pub(crate) fn event(&mut self, ev: &PointerEvent) {
        let kind = kind_name(ev.kind);
        if !(ev.x.is_finite() && ev.y.is_finite()) {
            odd(format!(
                "pointer {} ({kind}) {} at a place that isn't a number: left out",
                ev.id,
                phase_name(ev.phase)
            ));
            return;
        }
        let time = if ev.time.is_finite() { ev.time } else { 0.0 };
        // a mouse's events while a pen is down
        if ev.kind == PointerKind::Mouse {
            for d in self.down.iter_mut().filter(|d| d.kind == PointerKind::Pen && d.id != ev.id) {
                d.mice = d.mice.saturating_add(1);
            }
        }
        match ev.phase {
            Phase::Down => {
                // dots further apart are no longer a run
                if self.dots.is_some_and(|d| time - d.last > DOT_GAP) {
                    self.tell_dots();
                }
                if let Some(i) = self.down.iter().position(|d| d.id == ev.id) {
                    let d = self.down.remove(i);
                    odd(format!(
                        "pointer {} ({kind}) went down again {:.2} s after its down, without lifting",
                        ev.id,
                        (time - d.at).max(0.0)
                    ));
                    tell_mice(&d);
                }
                // the lifts that never came: another pen (or mouse) down, or a pointer long unheard of
                let same = |d: &Down| d.kind == ev.kind && ev.kind != PointerKind::Touch;
                self.lifts_never_came(ev, time, &format!("pointer {} ({kind}) went down", ev.id), same);
                if self.down.len() >= DOWN_MOST {
                    self.down.remove(0);
                }
                self.down.push(Down { id: ev.id, kind: ev.kind, at: time, heard: time, mice: 0, changed: false });
            }
            Phase::Move | Phase::Up | Phase::Cancel => {
                let lifts = matches!(ev.phase, Phase::Up | Phase::Cancel);
                match self.down.iter().position(|d| d.id == ev.id) {
                    Some(i) => {
                        if let Some(d) = self.down.get_mut(i) {
                            d.heard = time;
                            if d.kind != ev.kind && !d.changed {
                                d.changed = true;
                                odd(format!(
                                    "pointer {} went down as a {} and came as a {} {:.2} s later",
                                    ev.id,
                                    kind_name(d.kind),
                                    kind,
                                    (time - d.at).max(0.0)
                                ));
                            }
                        }
                        if lifts {
                            let d = self.down.remove(i);
                            tell_mice(&d);
                        }
                        // a cancel: the others long unheard of are gone too
                        if ev.phase == Phase::Cancel {
                            let said = format!("pointer {} ({kind}) was cancelled", ev.id);
                            self.lifts_never_came(ev, time, &said, |_| false);
                        }
                    }
                    // (a move unheard of is a hover)
                    None if lifts => odd(format!(
                        "pointer {} ({kind}) {} without having gone down",
                        ev.id,
                        if ev.phase == Phase::Up { "lifted" } else { "was cancelled" }
                    )),
                    None => {}
                }
            }
        }
    }

    /// Finger `ev` (its landing as the canvas counts it) was down as pointer `landing` landed, the
    /// canvas never having heard it land: told, and counted as down from here.
    pub(crate) fn landed_unheard(&mut self, ev: &PointerEvent, landing: u64) {
        odd(format!(
            "pointer {} ({}) was down as pointer {landing} landed, its own landing never heard: a finger from there",
            ev.id,
            kind_name(ev.kind)
        ));
        self.event(ev);
    }

    /// The pointers down whose lift never came, seen as `ev` comes at `time` (`seen`, what it did):
    /// those `gone` says, and those not heard of for [`STALE`]; told, and forgotten.
    fn lifts_never_came(&mut self, ev: &PointerEvent, time: f64, seen: &str, gone: impl Fn(&Down) -> bool) {
        let (gone, kept): (Vec<Down>, Vec<Down>) =
            self.down.drain(..).partition(|d| d.id != ev.id && (gone(d) || time - d.heard >= STALE));
        self.down = kept;
        for d in gone {
            odd(format!(
                "pointer {} ({}) went down {:.2} s ago and its lift never came (last heard of {:.2} s ago); {seen}",
                d.id,
                kind_name(d.kind),
                (time - d.at).max(0.0),
                (time - d.heard).max(0.0),
            ));
            tell_mice(&d);
        }
    }

    /// A stroke began with `ev` (at `canvas` on the canvas), the `tool` in hand (painting with
    /// `brush`: its name and size in pixels); `unit` is an interface unit on the screen.
    pub(crate) fn began(
        &mut self,
        ev: &PointerEvent,
        tool: Tool,
        brush: Option<(&str, f32)>,
        canvas: Option<Vec2>,
        unit: f32,
    ) {
        if self.stroke.is_some() {
            let time = self.stroke.map_or(0.0, |s| s.last);
            self.ended(StrokeEnd::AnotherPress, time);
        }
        let time = if ev.time.is_finite() { ev.time } else { 0.0 };
        let mut s = Stroke {
            id: ev.id,
            kind: ev.kind,
            tool,
            began: time,
            last: time,
            samples: 0,
            from: Vec2::new(ev.x, ev.y),
            farthest: 0.0,
            unit: if unit.is_finite() && unit > 0.0 { unit } else { 1.0 },
            at: None,
            length: 0.0,
            pressure: None,
            unpressed: 0,
        };
        s.sample(ev, canvas);
        self.stroke = Some(s);
        self.begun = self.begun.wrapping_add(1);
        if let Some((lag, _)) = &self.lag {
            let brush = brush.map(|(name, size)| (name.to_owned(), size));
            lag.lock().began(ev.id, kind_name(ev.kind), brush, tooncraft_engine::paint::stamps_time());
        }
    }

    /// The stroke under way went on to `ev` (at `canvas` on the canvas).
    pub(crate) fn sample(&mut self, ev: &PointerEvent, canvas: Option<Vec2>) {
        if let Some(s) = self.stroke.as_mut().filter(|s| s.id == ev.id) {
            s.sample(ev, canvas);
        }
    }

    /// How a stroke under way ends as `ev` (a press) goes down: its own pointer again, the pen
    /// over a finger, or another pointer.
    pub(crate) fn ended_by_press(&self, ev: &PointerEvent) -> StrokeEnd {
        match self.stroke {
            Some(s) if s.id == ev.id => StrokeEnd::PressedAgain,
            Some(s) if s.kind == PointerKind::Touch && ev.kind == PointerKind::Pen => StrokeEnd::PenTookOver,
            _ => StrokeEnd::AnotherPress,
        }
    }

    /// The stroke under way ended `how` at `time`: its line told (a dot in a run of them is told
    /// with the run).
    pub(crate) fn ended(&mut self, how: StrokeEnd, time: f64) {
        let Some(mut s) = self.stroke.take() else { return };
        let lag = self.lag.as_ref().and_then(|(lag, clock)| {
            lag.lock().ended(clock.elapsed().as_secs_f64(), tooncraft_engine::paint::stamps_time())
        });
        // the touches' last presses and lifts after a stroke that lagged, once the session is let
        // go (see `touch_ring`)
        if lag.as_ref().is_some_and(|l| l.lagged) {
            super::touch_ring::want("after a stroke that lagged");
        }
        if time.is_finite() && time > s.last {
            s.last = time;
        }
        if how == StrokeEnd::Lifted && s.dot() {
            match self.dots.as_mut() {
                Some(d) if d.kind == s.kind && d.tool == s.tool && s.began - d.last <= DOT_GAP => {
                    d.count = d.count.saturating_add(1);
                    d.last = s.last;
                    if d.count.is_multiple_of(DOTS_TOLD_EVERY) {
                        note_with(log::Level::Info, DOTS, STROKES, &dots_line(d, " so far"));
                    }
                    return;
                }
                _ => {
                    self.tell_dots();
                    self.dots = Some(Dots { count: 1, kind: s.kind, tool: s.tool, first: s.began, last: s.last });
                }
            }
        } else {
            self.tell_dots();
        }
        let mut line = s.line(how);
        if let Some(lag) = lag {
            line.push_str("; ");
            line.push_str(&lag.words);
        }
        match how {
            StrokeEnd::Lifted => note_with(log::Level::Info, STROKE, STROKES, &line),
            how if how.odd() => note_with(log::Level::Warn, NOT_LIFTED, STROKES, &line),
            _ => note_with(log::Level::Info, NOT_LIFTED, STROKES, &line),
        }
    }

    /// A press of `ev`'s the `tool` didn't take (nothing to do, or a layer it can't work on).
    pub(crate) fn not_taken(&mut self, ev: &PointerEvent, tool: Tool) {
        let why = match tool {
            Tool::Brush | Tool::Eraser | Tool::Smudge => " (the layer hidden, locked or not one it works on)",
            _ => "",
        };
        note_with(
            log::Level::Info,
            NOT_TAKEN,
            Limit::DEFAULT,
            &format!("{} press not taken by the {}{why}", kind_name(ev.kind), tool_name(tool)),
        );
    }

    /// A finger's press on the canvas that draws nothing, as Settings says (`why`).
    pub(crate) fn finger_not_drawing(&mut self, why: &str) {
        note_with(log::Level::Info, NOT_TAKEN, Limit::DEFAULT, &format!("a finger on the canvas draws nothing: {why}"));
    }

    /// Tells a run of dots, once it is more than one, and forgets it.
    fn tell_dots(&mut self) {
        if let Some(d) = self.dots.take().filter(|d| d.count > 1) {
            note_with(log::Level::Info, DOTS, STROKES, &dots_line(&d, ""));
        }
    }
}

/// The end of a stroke whose line is told showed only `ms` after the lift (see
/// [`StrokeLag::shown`]): told, with the touches' last presses and lifts.
pub(crate) fn end_showed_late(ms: f32) {
    let line = format!("the last of a stroke showed only {} ms after the lift", short(ms));
    note_with(log::Level::Info, STROKE_END, STROKES, &line);
    super::touch_ring::want("after a stroke that lagged");
}

/// `5 dot strokes in a row (pen, brush, over 1.20 s)`, and `so_far` after the count.
fn dots_line(d: &Dots, so_far: &str) -> String {
    format!(
        "{} dot strokes in a row{so_far} ({}, the {}, over {:.2} s)",
        d.count,
        kind_name(d.kind),
        tool_name(d.tool),
        (d.last - d.first).max(0.0)
    )
}

/// A mouse's events that came while pen `d` was down, told.
fn tell_mice(d: &Down) {
    if d.mice > 0 {
        odd(format!("{} mouse events came while pen pointer {} was down", d.mice, d.id));
    }
}

fn odd(text: String) {
    note_with(log::Level::Warn, ODD_INPUT, ODD, &text);
}

fn kind_name(kind: PointerKind) -> &'static str {
    match kind {
        PointerKind::Pen => "pen",
        PointerKind::Touch => "touch",
        PointerKind::Mouse => "mouse",
    }
}

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Down => "down",
        Phase::Move => "move",
        Phase::Up => "up",
        Phase::Cancel => "cancel",
    }
}

/// The tool as the log names it.
pub(crate) fn tool_name(tool: Tool) -> &'static str {
    match tool {
        Tool::Pointer => "transform tool",
        Tool::Selection => "selection tool",
        Tool::Brush => "brush",
        Tool::Eraser => "eraser",
        Tool::Smudge => "smudge",
        Tool::Fill => "fill tool",
        Tool::Pipette => "pipette",
        Tool::Text => "text tool",
        Tool::Path => "path tool",
        Tool::Bone => "bone tool",
        Tool::Mesh => "mesh tool",
    }
}

/// `x` for the log: to a tenth under 10, whole from there.
pub(crate) fn short(x: f32) -> String {
    if x.abs() < 10.0 { format!("{x:.1}") } else { format!("{x:.0}") }
}

#[cfg(test)]
#[path = "input/tests.rs"]
mod tests;
