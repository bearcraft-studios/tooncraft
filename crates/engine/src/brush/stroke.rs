//! The stamps a brush lays along a stroke.
//!
//! The pen's samples are smoothed (less while the pen moves fast, when the brush adjusts with
//! speed), then stamps are laid along the smoothed path, one every `spacing` of the mean of two
//! neighbouring stamps' sizes, a pixel apart at least; a pen standing still lays none, one nearly
//! still lays more only as its size grows by a quarter of the brush's at a time. At each
//! place the brush's controls set the stamps: how many and where (stamp count and scatter, only
//! with a scatter), how big (size with its jitter, pressure and speed controls, held between the
//! least and greatest size, then grown by tilt), how strong (flow and opacity), turned how
//! (rotation), how deep the grain bites, and their colour (colour dynamics, wet mix). Every setting
//! with controls takes them as one mix (see [`mix`]): they add up rather than multiply. A leaning
//! pen can stretch a stamp (and squeeze it back moving along its lean), shift it the way it leans,
//! fade it across (gradation) and harden its edge (bleed). A brush with a fall-off runs out of paint
//! along the stroke. Pixel Perfect keeps the smallest stamps on whole pixels without the corners of
//! their steps. A second brush, when the dual brush is on, lays its own stamps along the same pen,
//! smoothed by its own smoothing.

use super::BrushSettings;
use super::smoothing::{GapFiller, SAMPLE_RATE, Smoother};
use crate::colour::Rgba;
use crate::geom::Vec2;

/// A speed of 1 is the pen moving this many canvas pixels a millisecond; speeds go up to
/// [`MOST_SPEED`].
pub const SPEED_UNIT: f32 = 10.0;
pub const MOST_SPEED: f32 = 3.0;
/// Pen times are counted in steps of this many milliseconds (a finger's in steps of
/// [`FINGER_TIME_STEP_MS`]).
pub const TIME_STEP_MS: f64 = 4.0;
pub const FINGER_TIME_STEP_MS: f64 = 8.0;
/// The least distance between stamps, pixels.
pub const LEAST_STEP: f32 = 1.0;

/// The lowest a pen's height over the surface is read at (radians): leaning further counts the
/// same.
pub const LOWEST_ALTITUDE: f32 = 0.38;

/// One setting's value under its controls: of `base`, the share the controls' weights leave
/// (1 − Σ|w|), plus `other` times what each control gives (its input `x` times its weight `w`, or
/// `1 − x` times `−w` for a weight below 0). One control alone gives what [`pressure_factor`]
/// gives; several add up. A jitter is a control whose input is a fresh random number.
pub fn mix(base: f32, other: f32, controls: &[(f32, f32)]) -> f32 {
    let mut share = 1.0;
    let mut gives = 0.0;
    for &(x, w) in controls {
        let w = if w.is_finite() { w.clamp(-1.0, 1.0) } else { 0.0 };
        let x = if x.is_finite() { x } else { 0.0 };
        share -= w.abs();
        gives += if w >= 0.0 { x * w } else { (1.0 - x) * -w };
    }
    share * base + other * gives
}

/// How much a setting follows a pressure-like input `p` (0..1): with `control` 1 it is `p`, with
/// 0 it is whole, with −1 it is whole at no pressure and nothing at full.
pub fn pressure_factor(control: f32, p: f32) -> f32 {
    let c = if control.is_finite() { control.clamp(-1.0, 1.0) } else { 0.0 };
    let p = if p.is_finite() { p.clamp(0.0, 1.0) } else { 1.0 };
    if c >= 0.0 { 1.0 - c + c * p } else { 1.0 + c * p }
}

/// One input sample in canvas pixels: pressure 0..1, tilt 0 (upright) to 1 (flat), the way the
/// pen leans on the canvas (radians, 0 toward the top, turning clockwise), the pen's turn about its
/// own length (its barrel roll, radians; 0 from a pen that doesn't tell it), and when it was taken
/// (seconds), if the input gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    pub tilt: f32,
    pub orientation: f32,
    pub roll: f32,
    pub time: Option<f64>,
}

impl Sample {
    /// A sample with pressure and no tilt, roll or time.
    pub fn new(x: f32, y: f32, pressure: f32) -> Sample {
        Sample { x, y, pressure, tilt: 0.0, orientation: 0.0, roll: 0.0, time: None }
    }

    fn at(self) -> Vec2 {
        Vec2::new(self.x, self.y)
    }

    pub(super) fn lerp(self, other: Sample, t: f32) -> Sample {
        Sample {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
            pressure: self.pressure + (other.pressure - self.pressure) * t,
            tilt: self.tilt + (other.tilt - self.tilt) * t,
            orientation: other.orientation,
            roll: self.roll + wrap_angle(other.roll - self.roll) * t,
            time: other.time,
        }
    }

    fn is_finite(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.pressure.is_finite()
            && self.tilt.is_finite()
            && self.orientation.is_finite()
            && self.roll.is_finite()
    }
}

/// An angle brought into −π … π.
pub fn wrap_angle(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    if !a.is_finite() {
        return 0.0;
    }
    let r = (a + PI).rem_euclid(TAU) - PI;
    if r <= -PI { r + TAU } else { r }
}

/// One stamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dab {
    /// Its centre, canvas pixels.
    pub x: f32,
    pub y: f32,
    /// Half its width (its size; a stamp stretched by tilt is this wide).
    pub radius: f32,
    /// Its height as a share of its width: 1 for a square stamp, less for one stretched across by
    /// tilt.
    pub aspect: f32,
    /// How much it lays (its strength over what the stroke has, at full coverage; above 1 for the
    /// smallest stamps).
    pub flow: f32,
    /// The most the stroke builds up to where it lands, unless it was already past it, 0..1.
    pub opacity: f32,
    /// Its turn, radians.
    pub angle: f32,
    /// For a grain on each stamp: how far it is fixed to the canvas rather than to the stamp
    /// (0..1), and how deep it bites.
    pub grain_movement: f32,
    pub grain_depth: f32,
    /// Its own colour, where colour dynamics change it (else the stroke's).
    pub colour: Option<Rgba>,
    /// The wet mix: how much of the colour the brush carries it keeps rather than take up what is
    /// under it (its wetness), and how far it pulls that colour back toward the brush's (its attack,
    /// fading as the paint runs out), 0..1.
    pub wet: f32,
    pub attack: f32,
    /// How much it fades across, from its left side to its right (a leaning pen's gradation), 0..1.
    pub gradation: f32,
    /// A leaning pen's bleed: the stamp's coverage stretched from between these two (0 and 1 for
    /// none), so thin parts drop out and thick ones fill.
    pub bleed: (f32, f32),
    /// A stamp of the second brush (the dual brush).
    pub second: bool,
    /// Which of its stroke's pictures it lays: 0 the brush's shape; a stroke given a set of
    /// pictures of its own (a brush engine's tips) picks one per stamp.
    pub tip: u16,
    /// Mirrored across and down, besides the brush's own flips.
    pub flip: [bool; 2],
}

impl Dab {
    /// A plain round stamp: whole flow and opacity, no turn, no grain.
    pub fn round(x: f32, y: f32, radius: f32) -> Dab {
        Dab {
            x,
            y,
            radius,
            aspect: 1.0,
            flow: 1.0,
            opacity: 1.0,
            angle: 0.0,
            grain_movement: 1.0,
            grain_depth: 0.0,
            colour: None,
            wet: 0.0,
            attack: 0.0,
            gradation: 0.0,
            bleed: (0.0, 1.0),
            second: false,
            tip: 0,
            flip: [false; 2],
        }
    }

    /// Its shape's coverage `c` (0..1) at `across` (0 its left side, 1 its right, along its turn)
    /// faded by its gradation (before any grain).
    pub fn gradated(&self, c: f32, across: f32) -> f32 {
        if self.gradation <= 0.0 {
            return c;
        }
        let x = across.clamp(0.0, 1.0);
        c * (1.0 - self.gradation * x * x * (3.0 - 2.0 * x))
    }

    /// Its coverage `c` (0..1, its grain in) stretched by its bleed.
    pub fn bled(&self, c: f32) -> f32 {
        let (lo, hi) = self.bleed;
        if lo <= 0.0 && hi >= 1.0 {
            return c;
        }
        ((c - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0)
    }
}

/// The coverage of a round stamp of `radius` and `fall_off` at `dist` from its centre, 0..1.
pub fn dab_coverage(dist: f32, radius: f32, fall_off: f32) -> f32 {
    // a stamp under a pixel wide covers part of one pixel
    let (r, scale) = if radius < 0.5 { (0.5, (radius * 2.0).max(0.0).powi(2)) } else { (radius, 1.0) };
    let edge = (r - dist + 0.5).clamp(0.0, 1.0);
    edge * fall_off_at(dist / r.max(1e-6), fall_off) * scale
}

/// How much of a stamp is left at `t` of the way out from its middle (0..1) with `fall_off`.
pub fn fall_off_at(t: f32, fall_off: f32) -> f32 {
    let f = if fall_off.is_finite() { fall_off.clamp(0.0, 1.0) } else { 0.0 };
    if f <= 0.0 {
        return 1.0;
    }
    let inner = 1.0 - f;
    if t <= inner {
        1.0
    } else {
        let u = ((t - inner) / f.max(1e-6)).clamp(0.0, 1.0);
        1.0 - u * u * (3.0 - 2.0 * u)
    }
}

/// A small fast random source, the same for the same seed (strokes replay alike).
#[derive(Clone, Debug)]
struct Random(u64);

impl Random {
    fn next(&mut self) -> f32 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        ((x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40) as f32) / (1u64 << 24) as f32
    }

    /// −1..1.
    fn signed(&mut self) -> f32 {
        self.next() * 2.0 - 1.0
    }
}

/// Stamps made outside the app's own brush engine (a plugin's): handed the stroke's samples as the
/// brush's smoothing settles them, in the layer's own pixels, it answers the stamps they lay.
pub trait OutsideEngine: Send {
    /// `samples` (in order): the stamps they lay.
    fn add(&mut self, samples: &[Sample]) -> Vec<Dab>;
    /// The stroke ends: its last stamps.
    fn finish(&mut self) -> Vec<Dab>;
}

/// An outside engine a stroke lays its stamps by (shared: a stroke's copies, for its reach ahead,
/// lay nothing of it).
#[derive(Clone)]
pub struct Outside(pub std::sync::Arc<std::sync::Mutex<dyn OutsideEngine>>);

impl std::fmt::Debug for Outside {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Outside")
    }
}

impl Outside {
    fn engine(&self) -> std::sync::MutexGuard<'_, dyn OutsideEngine + 'static> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The colours colour dynamics mix between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colours {
    pub primary: Rgba,
    pub secondary: Rgba,
}

/// Lays stamps along a stroke as its samples come in.
#[derive(Clone, Debug)]
pub struct StrokeBuilder {
    brush: BrushSettings,
    /// The stamp's size from the size slider, pixels.
    size: f32,
    colours: Colours,
    random: Random,
    /// The smoothed pen, where the path has reached, and the smoothing.
    smoothed: Option<Sample>,
    smoother: Smoother,
    /// Fills sparse samples in to the rate the smoothing counts in.
    filler: GapFiller,
    /// Distance along the path since the last stamp.
    since_dab: f32,
    last_raw: Option<Sample>,
    /// The pen's speed (smoothed, in [`SPEED_UNIT`]s, 0 to [`MOST_SPEED`]) and the path's heading
    /// (radians).
    speed: f32,
    heading: f32,
    /// The stroke's own turn when the base rotation is random.
    base: f32,
    /// The paint load (0..1), from the brush's Load: a fall-off drains it stamp by stamp.
    load: f32,
    /// The load the stroke goes on with after its first stamp, when the brush doesn't reload
    /// after a stroke (what the last stroke left).
    carried: Option<f32>,
    /// The stamp being laid is the stroke's first: laid whole, whatever the load.
    first: bool,
    /// The first sample's roll, for a brush whose roll counts from the stroke's start.
    first_roll: Option<f32>,
    /// Pixel Perfect: the stamp held back, its pixel, and the last stamp laid's pixel.
    held: Option<((i64, i64), Dab)>,
    laid_pixel: Option<(i64, i64)>,
    /// Where the smoothed pen went: the stroke's outline for Auto Fill.
    path: Vec<Vec2>,
    /// The last stamp's size (the next step is spaced by it and the next one's), none before the
    /// first.
    last_size: Option<f32>,
    /// The smoothed place before the last one: a stretch bends through it.
    before: Option<Sample>,
    second: Option<Box<StrokeBuilder>>,
    /// A smudge's strength: its stamps carry no paint, only how wet they are.
    smudge: Option<f32>,
    /// Where the pen is expected next (see [`StrokeBuilder::predict`]), until the next sample.
    predicted: Vec<Sample>,
    /// Drawn with a finger: its times counted in coarser steps.
    finger: bool,
    /// The engine that makes its stamps when the app's own doesn't (a plugin's brush engine).
    outside: Option<Outside>,
}

impl StrokeBuilder {
    /// A stroke of `brush` at `size` pixels (the size slider's), from `seed` (strokes with the
    /// same seed and samples lay the same stamps).
    pub fn new(brush: &BrushSettings, size: f32, colours: Colours, seed: u64) -> StrokeBuilder {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let base = if brush.random_base_rotation { random.next() * std::f32::consts::TAU } else { brush.base_rotation };
        let size = if size.is_finite() { size.max(0.1) } else { 1.0 };
        let second = brush.dual.as_ref().map(|d| {
            // the second brush follows the same pen, smoothed by its own smoothing
            let mut b = (**d).clone();
            b.dual = None;
            let s = (size * brush.relative_dual_size.clamp(0.001, 5.0)).max(0.5);
            Box::new(StrokeBuilder::new(&b, s, colours, seed.wrapping_add(0x5151)))
        });
        StrokeBuilder {
            brush: brush.clone(),
            size,
            colours,
            random,
            smoothed: None,
            smoother: Smoother::new(brush.smoothing, brush.adjust_with_speed),
            filler: GapFiller::default(),
            since_dab: 0.0,
            last_raw: None,
            speed: 0.0,
            heading: 0.0,
            base,
            load: if brush.load.is_finite() { brush.load.clamp(0.0, 1.0) } else { 1.0 },
            carried: None,
            first: false,
            first_roll: None,
            held: None,
            laid_pixel: None,
            path: Vec::new(),
            last_size: None,
            before: None,
            second,
            smudge: None,
            predicted: Vec::new(),
            finger: false,
            outside: None,
        }
    }

    /// The same stroke with its stamps made by `engine` (a plugin's brush engine): it is handed the
    /// samples as the brush's smoothing settles them and lays every stamp, its second brush's too
    /// (so the brush's own second brush makes none).
    pub fn with_engine(mut self, engine: Outside) -> StrokeBuilder {
        self.outside = Some(engine);
        self.second = None;
        self
    }

    /// Whether an outside engine makes its stamps.
    pub fn is_outside(&self) -> bool {
        self.outside.is_some()
    }

    /// The same stroke drawn with a finger (`finger`): its speed read from times counted in steps
    /// of [`FINGER_TIME_STEP_MS`] rather than [`TIME_STEP_MS`] (the second brush's too).
    pub fn by_finger(mut self, finger: bool) -> StrokeBuilder {
        self.finger = finger;
        self.second = self.second.take().map(|s| Box::new(s.by_finger(finger)));
        self
    }

    /// The same stroke on a canvas shown turned by `view_turn` (radians, from the canvas to the
    /// screen; with exactly one of the view's flips on, `flipped`) and into a layer turned by
    /// `layer_turn`: the brush's base rotation is measured on the screen, so its stamps keep their
    /// way on the screen as the canvas turns (the second brush's too). A random base is left as
    /// it is.
    pub fn on_view(mut self, view_turn: f32, flipped: bool, layer_turn: f32) -> StrokeBuilder {
        if !self.brush.random_base_rotation && view_turn.is_finite() && layer_turn.is_finite() {
            let half = if flipped { std::f32::consts::PI } else { 0.0 };
            self.base = wrap_angle(self.brush.base_rotation - view_turn + half - layer_turn);
        }
        self.second = self.second.take().map(|s| Box::new(s.on_view(view_turn, flipped, layer_turn)));
        self
    }

    /// The same stroke going on with the load the brush's last stroke left (`left`; none: a full
    /// one), when the brush doesn't reload after a stroke: its first stamp lays whole (as every
    /// stroke's), every stamp after it from what was left. A brush that reloads takes no notice.
    pub fn carrying(mut self, left: Option<f32>) -> StrokeBuilder {
        if !self.brush.load_after_stroke && self.smudge.is_none() {
            self.carried = Some(left.filter(|l| l.is_finite()).unwrap_or(1.0).clamp(0.0, 1.0));
        }
        self
    }

    /// The paint load left (0..1): what the next stroke goes on with when the brush doesn't
    /// reload after a stroke.
    pub fn load(&self) -> f32 {
        self.load
    }

    /// The brush the stroke is laid with.
    pub fn brush(&self) -> &BrushSettings {
        &self.brush
    }

    /// The same stroke as a smudge at `strength` (0..1): each stamp's wetness is 0.8 of the
    /// strength (with the brush's wetness pressure control and jitter); no paint, no attack.
    pub fn smudging(mut self, strength: f32) -> StrokeBuilder {
        self.smudge = Some(if strength.is_finite() { strength.clamp(0.0, 1.0) } else { 1.0 });
        self.second = None;
        self
    }

    /// Takes the next sample and returns the stamps it lays. The first sample lays one stamp at
    /// once.
    pub fn add(&mut self, s: Sample) -> Vec<Dab> {
        if !s.is_finite() {
            return Vec::new();
        }
        if let Some(outside) = self.outside.clone() {
            return self.add_outside(&outside, s);
        }
        // the second brush takes the pen as it comes, through its own smoothing
        let seconds = match self.second.as_mut() {
            Some(second) => second.add(s),
            None => Vec::new(),
        };
        let mut out = self.add_own(s);
        out.extend(seconds.into_iter().map(|d| Dab { second: true, ..d }));
        out
    }

    /// The roll a stamp's controls read: the pen's roll from the way it leans, wrapped to −π … π
    /// (from the stroke's first sample's, when the brush says so).
    fn roll_of(&mut self, s: Sample) -> f32 {
        let r = wrap_angle(s.orientation - std::f32::consts::FRAC_PI_2 - s.roll);
        if !self.brush.roll_from_start {
            return r;
        }
        let first = *self.first_roll.get_or_insert(r);
        wrap_angle(r - first)
    }

    fn add_own(&mut self, s: Sample) -> Vec<Dab> {
        // a real sample takes the place of the guesses
        self.predicted.clear();
        let s = Sample { roll: self.roll_of(s), ..s };
        if let (Some(last), Some(now)) = (self.last_raw, s.time)
            && let Some(then) = last.time
        {
            // milliseconds counted in whole steps; none: the speed stays as it was
            let step = if self.finger { FINGER_TIME_STEP_MS } else { TIME_STEP_MS };
            let ms = ((now - then) * 1000.0 / step).round() * step;
            if ms > 0.0 && ms.is_finite() {
                let raw = (last.at().distance(s.at()) / ms as f32 / SPEED_UNIT).clamp(0.0, MOST_SPEED);
                self.speed = 0.8 * self.speed + 0.2 * raw;
            }
        }
        self.last_raw = Some(s);
        let mut out = Vec::new();
        // sparse samples filled in first, each place smoothed and walked to in turn
        for q in self.filler.add(s) {
            let to = self.smoother.add(q);
            let Some(from) = self.smoothed else {
                self.smoothed = Some(q);
                self.since_dab = 0.0;
                self.path.push(q.at());
                let first = self.first_stamp(q);
                // after the first stamp the stroke goes on with the load the last one left
                if let Some(left) = self.carried.take() {
                    self.load = left;
                }
                out.extend(self.perfect(first));
                continue;
            };
            self.smoothed = Some(to);
            self.path.push(to.at());
            let dabs = self.walk(from, to);
            out.extend(self.perfect(dabs));
        }
        out
    }

    /// A sample smoothed as the brush says and handed to the outside engine: the stamps it lays.
    fn add_outside(&mut self, outside: &Outside, s: Sample) -> Vec<Dab> {
        self.predicted.clear();
        self.last_raw = Some(s);
        let mut settled = Vec::new();
        for q in self.filler.add(s) {
            let to = self.smoother.add(q);
            let at = if self.smoothed.is_some() { to } else { q };
            self.smoothed = Some(at);
            self.path.push(at.at());
            settled.push(at);
        }
        outside.engine().add(&settled)
    }

    /// The stroke ends: the smoothed pen catches up with the last sample along a curve, if the
    /// brush does (the second brush's along its own), and a stamp Pixel Perfect held back is laid.
    /// An outside engine is handed the catch-up going on after the lift at the pen's rate (a
    /// [`SAMPLE_RATE`] step of time each), so an engine that times the stroke's end tapers it
    /// along the catch-up instead of laying all of it at the end's thickness.
    pub fn finish(&mut self) -> Vec<Dab> {
        if let Some(outside) = self.outside.clone() {
            let mut caught = Vec::new();
            if self.brush.catch_up
                && let (Some(from), Some(pen)) = (self.smoothed, self.last_raw)
                && from.at().distance(pen.at()) > 1e-3
            {
                caught = self.smoother.catch_up(pen);
                if let Some(lift) = pen.time {
                    for (i, s) in caught.iter_mut().enumerate() {
                        s.time = Some(lift + (i + 1) as f64 / SAMPLE_RATE);
                    }
                }
                if let Some(last) = caught.last() {
                    self.smoothed = Some(*last);
                }
                self.path.extend(caught.iter().map(|s| s.at()));
            }
            let mut engine = outside.engine();
            let mut out = if caught.is_empty() { Vec::new() } else { engine.add(&caught) };
            out.extend(engine.finish());
            return out;
        }
        let mut out = Vec::new();
        if self.brush.catch_up
            && let (Some(mut from), Some(pen)) = (self.smoothed, self.last_raw)
            && from.at().distance(pen.at()) > 1e-3
        {
            for to in self.smoother.catch_up(pen) {
                let dabs = self.walk(from, to);
                out.extend(self.perfect(dabs));
                self.path.push(to.at());
                from = to;
            }
            self.smoothed = Some(from);
        }
        out.extend(self.held.take().map(|(_, d)| d));
        if let Some(second) = self.second.as_mut() {
            out.extend(second.finish().into_iter().map(|d| Dab { second: true, ..d }));
        }
        out
    }

    /// Where the system expects the pen to be next, after the last sample (its guesses, in
    /// order): [`StrokeBuilder::tail`] reaches on to them. Never laid; the next sample drops them.
    pub fn predict(&mut self, samples: &[Sample]) {
        if self.smoothed.is_none() {
            return;
        }
        let guesses: Vec<Sample> = samples.iter().copied().filter(|s| s.is_finite()).collect();
        self.predicted = guesses.into_iter().map(|s| Sample { roll: self.roll_of(s), ..s }).collect();
        if let Some(second) = self.second.as_mut() {
            second.predict(samples);
        }
    }

    /// The stamps the line's reach to the pen would lay now, shown while the stroke goes on and
    /// never laid (the next sample, or the stroke's end, lays its own): on to where the pen is
    /// expected next when the system guesses (see [`StrokeBuilder::predict`]), else with smoothing
    /// to the pen; when the brush catches up when a stroke ends and doesn't show the gap (each
    /// brush of a dual brush by its own). It changes nothing of the stroke.
    pub fn tail(&mut self) -> Vec<Dab> {
        let mut out = Vec::new();
        // an outside engine's stamps are its own to lay: none shown ahead
        if self.outside.is_some() {
            return out;
        }
        let guessed = !self.predicted.is_empty();
        if self.brush.catch_up
            && !self.brush.show_gap
            && (self.smoother.smooths() || guessed)
            && let (Some(mut from), Some(pen)) = (self.smoothed, self.predicted.last().copied().or(self.last_raw))
        {
            // smoothed, the end's curve to the furthest guess; else straight through the guesses
            let samples = if self.smoother.smooths() { self.smoother.tail(pen) } else { self.predicted.clone() };
            if !samples.is_empty() {
                // a copy of the stroke as it is lays them (its path and second brush left out)
                let (path, second) = (std::mem::take(&mut self.path), self.second.take());
                let mut ghost = self.clone();
                (self.path, self.second) = (path, second);
                for to in samples {
                    let dabs = ghost.walk(from, to);
                    out.extend(ghost.perfect(dabs));
                    from = to;
                }
                out.extend(ghost.held.take().map(|(_, d)| d));
            }
        }
        if let Some(second) = self.second.as_mut() {
            out.extend(second.tail().into_iter().map(|d| Dab { second: true, ..d }));
        }
        out
    }

    /// Where the smoothed pen went, from the stroke's start: the outline Auto Fill fills.
    pub fn path(&self) -> &[Vec2] {
        &self.path
    }

    /// Pixel Perfect on `dabs`: each stamp a pixel or smaller put on its pixel's middle, one held
    /// back until the next shows whether it is the corner of a step (the one before and the one after
    /// touching it from two sides and each other only at a corner), which is dropped; others pass.
    /// Pixel brushes only.
    fn perfect(&mut self, dabs: Vec<Dab>) -> Vec<Dab> {
        if !self.brush.pixel_perfect || self.smudge.is_some() || self.brush.mode != super::BrushMode::Pixel {
            return dabs;
        }
        let mut out = Vec::with_capacity(dabs.len());
        for d in dabs {
            if d.radius * 2.0 > PERFECT_LARGEST {
                // a larger stamp: the one held back goes first
                if let Some((at, held)) = self.held.take() {
                    self.laid_pixel = Some(at);
                    out.push(held);
                }
                out.push(d);
                continue;
            }
            let at = (d.x.floor() as i64, d.y.floor() as i64);
            let d = Dab { x: at.0 as f32 + 0.5, y: at.1 as f32 + 0.5, ..d };
            let Some((held_at, held)) = self.held.take() else {
                self.held = Some((at, d));
                continue;
            };
            if held_at == at {
                // the same pixel again: the newer stamp is kept
                self.held = Some((at, d));
                continue;
            }
            let corner = self.laid_pixel.is_some_and(|last| {
                let diagonal = (last.0 - at.0).abs() == 1 && (last.1 - at.1).abs() == 1;
                let by_new = held_at.0 == at.0 || held_at.1 == at.1;
                let by_last = held_at.0 == last.0 || held_at.1 == last.1;
                diagonal && by_new && by_last
            });
            if !corner {
                self.laid_pixel = Some(held_at);
                out.push(held);
            }
            self.held = Some((at, d));
        }
        out
    }

    /// How far the pen leans, 0..1: not at all while it stands higher over the surface than
    /// the lowest it is read at (0.38 rad) and the brush's tilt threshold together, wholly at
    /// that lowest.
    fn tilt(&self, s: Sample) -> f32 {
        let right = std::f32::consts::FRAC_PI_2;
        let altitude = (1.0 - s.tilt.clamp(0.0, 1.0)) * right;
        let top = (self.brush.tilt_threshold.clamp(0.0, right) + LOWEST_ALTITUDE).min(right);
        let upright = ((altitude - LOWEST_ALTITUDE) / (top - LOWEST_ALTITUDE).max(1e-6)).clamp(0.0, 1.0);
        1.0 - upright
    }

    /// A stamp's size at `s` (the larger of its sides; see `shape_at`).
    #[cfg(test)]
    fn size_at(&mut self, s: Sample) -> f32 {
        self.shape_at(s).size
    }

    /// A stamp's size and shape at `s`: the size slider's under its jitter (a fresh random number),
    /// pressure, speed and roll controls, held between the brush's least (a pixel at least) and
    /// greatest size, then grown by the pen's lean up to ten times; when that grows it past a
    /// tenth, squeezed back the more the stroke goes the way the pen leans (Size Compression),
    /// moved half its growth the way the pen leans (Tilt Shift), and stretched only across, its
    /// height the size before the lean (Horizontal Stretch only).
    fn shape_at(&mut self, s: Sample) -> StampShape {
        let u = self.random.next();
        let b = &self.brush;
        let p = s.pressure.clamp(0.0, 1.0);
        let roll = s.roll.abs() / std::f32::consts::PI;
        let controls = [(u, b.size_jitter), (p, b.size_pressure), (self.speed, b.size_speed), (roll, b.size_roll)];
        let lo = b.min_size.clamp(1.0, 5000.0);
        let hi = b.max_size.clamp(lo, 5000.0);
        let d = mix(self.size, self.size, &controls).clamp(lo, hi);
        let lean = self.tilt(s).powf(2.7);
        let mut grown = d * (1.0 + 9.0 * b.size_tilt.clamp(0.0, 1.0) * lean);
        let mut shape = StampShape { size: grown.max(0.05), aspect: 1.0, shift: (0.0, 0.0) };
        if grown > 1.1 * d {
            // the way the pen leans on the canvas
            let (sin, cos) = s.orientation.sin_cos();
            let lean_way = (sin, -cos);
            if b.size_compression {
                let along = lean_way.0 * self.heading.cos() + lean_way.1 * self.heading.sin();
                let k = 0.8 * along.abs().powi(3);
                grown = k * d + (1.0 - k) * grown;
            }
            if b.size_tilt_shift {
                let by = (grown - d) / 2.0;
                shape.shift = (lean_way.0 * by, lean_way.1 * by);
            }
            shape.size = grown.max(0.05);
            if b.size_tilt_stretch {
                shape.aspect = (d / grown).clamp(1e-3, 1.0);
            }
        }
        shape
    }

    /// The stroke's first stamp, at the first sample: one, unscattered.
    fn first_stamp(&mut self, s: Sample) -> Vec<Dab> {
        let shape = self.shape_at(s);
        self.last_size = Some(shape.size);
        // the first stamp is laid whole, however little paint is loaded
        self.first = true;
        let dab = self.stamp(s, shape, (0.0, 0.0));
        self.first = false;
        vec![dab]
    }

    /// The stamps laid at `s`, all of `shape`: as many as the stamp count gives, each scattered,
    /// when the brush scatters; else one.
    fn stamps(&mut self, s: Sample, shape: StampShape) -> Vec<Dab> {
        let b = &self.brush;
        let p = s.pressure.clamp(0.0, 1.0);
        let scatter = b.scatter.clamp(0.0, 10.0);
        let (count, jitter, pressure) = (b.stamp_count, b.stamp_count_jitter, b.stamp_count_pressure);
        let c = b.scatter_pressure.clamp(-1.0, 1.0);
        let all = b.scatter_all_directions;
        if scatter <= 0.0 {
            return vec![self.stamp(s, shape, (0.0, 0.0))];
        }
        // the count's jitter draws a count of up to ten, weighed against the brush's
        let u = self.random.next() * COUNT_JITTER_MOST;
        let count = mix(count, count, &[(u, jitter), (p, pressure)]).clamp(1.0, 64.0).trunc() as usize;
        let by_pressure = if c >= 0.0 { p } else { 1.0 - p };
        let reach_per_size = scatter * (1.0 - c.abs() + c.abs() * by_pressure) / 2.0;
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            // every stamp of the place its size (the place's), each its own offset
            let d = shape;
            let reach = reach_per_size * d.size;
            let mut off = (0.0, 0.0);
            if reach >= 1e-4 {
                let across = self.random.signed() * reach;
                let along = if all { self.random.signed() * reach } else { 0.0 };
                let (sin, cos) = self.heading.sin_cos();
                off = (cos * along - sin * across, sin * along + cos * across);
            }
            out.push(self.stamp(s, d, off));
        }
        out
    }

    /// One stamp of `shape` at `s` moved by `off`.
    fn stamp(&mut self, s: Sample, shape: StampShape, off: (f32, f32)) -> Dab {
        let size = shape.size;
        let b = &self.brush;
        let p = s.pressure.clamp(0.0, 1.0);
        let lean = self.tilt(s);
        let v = self.speed;
        let roll = s.roll.abs() / std::f32::consts::PI;
        // the paint running out below a fifth of the load (not for wet strokes, nor the stroke's
        // first stamp, which is laid whole)
        let wet_stroke = self.smudge.is_some() || b.wetness > 0.0;
        let load = if wet_stroke || self.first { 1.0 } else { smoothstep((self.load / 0.2).clamp(0.0, 1.0)) };
        let u = self.random.next();
        let flow_controls = [
            (u, b.flow_jitter),
            (p, b.flow_pressure),
            (1.0 - lean, b.flow_tilt),
            (v, b.flow_speed),
            (roll, b.flow_roll),
        ];
        let flow = mix(b.flow, b.flow, &flow_controls).clamp(0.0, 1.0) * load;
        let (lo, hi) = (b.min_opacity.clamp(0.0, 1.0), b.max_opacity.clamp(0.0, 1.0));
        let mut opacity = mix(flow, flow, &[(p, b.opacity_pressure)]).clamp(lo.min(hi), hi);
        // the cap a stamp builds the stroke to: its opacity over its flow
        let cap = if flow > 0.0 { (opacity / flow).min(1.0) } else { 1.0 };
        // the smallest smooth stamps lay more, up to six times
        if b.anti_aliasing && size < 4.0 {
            let k = 1.0 - (size - 1.0) / 3.0;
            opacity *= (1.0 + 6.0 * k * k).clamp(1.0, 6.0);
        }
        // turned toward the stroke's way (above 0) or the way the pen points (below 0), by a jitter
        // toward any way and by the pen's roll, each taking its share from the base
        let behaviour = b.rotation_behaviour.clamp(-1.0, 1.0);
        let way = if behaviour >= 0.0 { self.heading } else { s.orientation - std::f32::consts::FRAC_PI_2 };
        let turn = self.random.next() * std::f32::consts::TAU;
        let rolled = (s.roll + self.base, b.rotation_roll.clamp(-1.0, 1.0));
        let angle = mix(self.base, 1.0, &[(turn, b.rotation_jitter.clamp(0.0, 1.0)), (way, behaviour.abs()), rolled]);
        let u = self.random.next();
        let depth_controls = [
            (u, b.grain_depth_jitter),
            (p, b.grain_depth_pressure),
            (lean, b.grain_depth_tilt),
            (v, b.grain_depth_speed),
        ];
        let depth = mix(b.grain_depth, b.grain_depth, &depth_controls).clamp(0.0, 1.0);
        // the wet mix: a smudge's wetness its strength's 0.8, no attack; a wet brush's own, its
        // attack fading as the paint load runs out below a fifth
        let (colour, wet, attack) = match self.smudge {
            Some(strength) => {
                let u = self.random.next();
                let controls = [(u, b.wetness_jitter), (p, b.wetness_pressure)];
                (None, mix(0.8 * strength, 0.8 * strength, &controls).clamp(0.0, 1.0), 0.0)
            }
            None => {
                let colour = colour_of(b, &mut self.random, self.colours, p);
                let (mut wet, mut attack) = (0.0, 0.0);
                if b.wetness > 0.0 {
                    let u = self.random.next();
                    wet = mix(b.wetness, b.wetness, &[(u, b.wetness_jitter), (p, b.wetness_pressure)]).clamp(0.0, 1.0);
                    let u = self.random.next();
                    let controls =
                        [(u, b.attack_jitter), (p, b.attack_pressure), (lean, b.attack_tilt), (roll, b.attack_roll)];
                    let dry = smoothstep((self.load / 0.2).clamp(0.0, 1.0));
                    attack = mix(b.attack, b.attack, &controls).clamp(0.0, 1.0) * dry;
                }
                (colour, wet, attack)
            }
        };
        // a leaning pen fades the stamp across and hardens its edge
        let (gradation, bleed) = if b.gradation_tilt > 0.0 || b.bleed_tilt > 0.0 {
            let w = (lean * b.bleed_tilt).clamp(0.0, 1.0);
            let lower = ((1.0 - (1.0 - w) * (1.0 - w)) / 2.0).clamp(0.0, 1.0);
            let upper = 2.0 * ((0.1 * w + (1.0 - w) + lower) / 2.0).clamp(0.0, 1.0);
            ((lean * b.gradation_tilt).clamp(0.0, 1.0), (lower, upper))
        } else {
            (0.0, (0.0, 1.0))
        };
        // a fall-off drains the load stamp by stamp
        let fall_off = b.fall_off.clamp(0.0, 1.0);
        if !(self.load >= 1.0 && fall_off <= 0.0) {
            let share = if fall_off > 0.0 { fall_off } else { 1.0 };
            self.load *= 1.0 - opacity.min(1.0) * share * (0.001 + 0.008 * fall_off);
        }
        Dab {
            x: s.x + off.0 + shape.shift.0,
            y: s.y + off.1 + shape.shift.1,
            radius: size / 2.0,
            aspect: shape.aspect,
            flow: opacity.max(0.0),
            opacity: cap,
            angle,
            grain_movement: b.grain_movement.clamp(0.0, 1.0),
            grain_depth: depth,
            colour,
            wet,
            attack,
            gradation,
            bleed,
            second: false,
            tip: 0,
            flip: [false; 2],
        }
    }

    /// Stamps from `from` to `to`.
    fn walk(&mut self, from: Sample, to: Sample) -> Vec<Dab> {
        let path = bend(self.before, from, to);
        self.before = Some(from);
        let mut out = Vec::new();
        let mut at = from;
        for &next in &path {
            out.extend(self.walk_own(at, next));
            at = next;
        }
        out
    }

    /// Stamps from `from` to `to`, each a step on from the last: the spacing of the mean of the
    /// last stamp's size and its own, a pixel at least (carried over from stretch to stretch). A
    /// stretch of no length lays none; a pen that ends the stretch under [`GROWING_REACH`] from the
    /// last stamp lays one where it is when its size there has grown by [`GROWING_SHARE`] of the
    /// brush's size or more (pressing harder on a nearly still pen keeps adding stamps).
    fn walk_own(&mut self, from: Sample, to: Sample) -> Vec<Dab> {
        let mut out = Vec::new();
        let length = from.at().distance(to.at());
        if !(length.is_finite() && length > 0.0) {
            return out;
        }
        self.heading = (to.y - from.y).atan2(to.x - from.x);
        let spacing = self.brush.spacing.clamp(0.0, 2.0);
        let mut at = 0.0;
        // bounded: each step moves on at least a pixel
        for _ in 0..1_000_000 {
            let last = self.last_size.unwrap_or(1.0);
            // where the next stamp would be by the last one's size alone, then its own size there
            let guess = at + ((spacing * last).max(LEAST_STEP) - self.since_dab).max(0.0);
            if guess > length {
                self.since_dab += length - at;
                out.extend(self.grown_at(to, last));
                break;
            }
            let shape = self.shape_at(from.lerp(to, guess / length));
            let size = shape.size;
            let step = (spacing * (last + size) / 2.0).max(LEAST_STEP);
            let next = at + (step - self.since_dab).max(0.0);
            if next > length {
                self.since_dab += length - at;
                out.extend(self.grown_at(to, last));
                break;
            }
            at = next;
            self.since_dab = 0.0;
            self.last_size = Some(size);
            out.extend(self.stamps(from.lerp(to, at / length), shape));
        }
        out
    }

    /// The stamp a nearly still pen at `to` lays as its size grows (see [`StrokeBuilder::walk_own`]):
    /// none unless `to` lies under [`GROWING_REACH`] from the last stamp (`last` its size) and the
    /// size there is [`GROWING_SHARE`] of the brush's size past it. Asking takes nothing from the
    /// stroke's random numbers when no stamp is laid.
    fn grown_at(&mut self, to: Sample, last: f32) -> Vec<Dab> {
        if self.last_size.is_none() || !(self.since_dab > 0.0 && self.since_dab < GROWING_REACH) {
            return Vec::new();
        }
        let random = self.random.clone();
        let shape = self.shape_at(to);
        let grown = shape.size - last;
        if grown.is_nan() || grown < GROWING_SHARE * self.size {
            self.random = random;
            return Vec::new();
        }
        self.since_dab = 0.0;
        self.last_size = Some(shape.size);
        self.stamps(to, shape)
    }
}

/// A pen ending a stretch nearer than this to the last stamp (pixels) lays a stamp where it is
/// when its size has grown by [`GROWING_SHARE`] of the brush's size.
const GROWING_REACH: f32 = 3.0;
const GROWING_SHARE: f32 = 0.25;

/// The most stamps the stamp count's jitter draws at a place (before its weight).
const COUNT_JITTER_MOST: f32 = 10.0;

/// How many straight pieces a bent stretch is walked in.
const BEND_PIECES: usize = 16;
/// Stretches shorter than this (pixels) stay straight.
const LEAST_BENT: f32 = 5.0;
/// Pixel Perfect works on stamps this many pixels across or smaller.
pub const PERFECT_LARGEST: f32 = 1.1;

/// A stamp's size (the larger of its sides), its height as a share of its width, and how far a
/// leaning pen moves it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct StampShape {
    size: f32,
    aspect: f32,
    shift: (f32, f32),
}

/// The places a stretch from `from` to `to` is walked through: straight to `to`, or, when it is
/// long enough and a place `before` came first, along the curve through `before`, `from` and `to`
/// (each reached at its share of the two stretches' lengths, those shares kept between a fifth and
/// four fifths), in short straight pieces; the pressure and the rest go evenly from `from` to `to`.
fn bend(before: Option<Sample>, from: Sample, to: Sample) -> Vec<Sample> {
    let (d1, d2) = (before.map_or(0.0, |b| b.at().distance(from.at())), from.at().distance(to.at()));
    let Some(b) = before.filter(|_| d2 >= LEAST_BENT && d1 > 0.0 && (d1 + d2).is_finite()) else {
        return vec![to];
    };
    let k = (d2 / (d1 + d2)).clamp(0.2, 0.8);
    let u = 1.0 - k;
    let (p0, p1, p2) = (b.at(), from.at(), to.at());
    (1..=BEND_PIECES)
        .map(|i| {
            let t = i as f32 / BEND_PIECES as f32;
            let x = u + k * t;
            // through p0 at 0, p1 at u and p2 at 1
            let l0 = (x - u) * (x - 1.0) / u;
            let l1 = x * (x - 1.0) / (u * (u - 1.0));
            let l2 = x * (x - u) / (1.0 - u);
            let at = p0 * l0 + p1 * l1 + p2 * l2;
            let s = from.lerp(to, t);
            if i == BEND_PIECES { to } else { Sample { x: at.x, y: at.y, ..s } }
        })
        .collect()
}

/// The smooth step `3t² − 2t³` of `t` (0..1).
fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// A stamp's own colour under the brush's colour dynamics, if it has any.
fn colour_of(b: &BrushSettings, random: &mut Random, colours: Colours, p: f32) -> Option<Rgba> {
    let jitter = b.colour_jitter.clamp(0.0, 1.0);
    let control = b.colour_pressure.clamp(-1.0, 1.0);
    let (hj, sj, bj) =
        (b.hue_jitter.clamp(0.0, 1.0), b.saturation_jitter.clamp(0.0, 1.0), b.brightness_jitter.clamp(0.0, 1.0));
    if !(jitter > 0.0 || control != 0.0 || hj > 0.0 || sj > 0.0 || bj > 0.0) {
        return None;
    }
    // how much of the first colour: less at random by the jitter, and with light pressure
    let keep = mix(1.0, 1.0, &[(random.next(), jitter), (p, control)]).clamp(0.0, 1.0);
    let c = crate::colour::mix_oklab(colours.primary, colours.secondary, 1.0 - keep).with_alpha(1.0);
    // the jitters only add: the hue on round the wheel, more saturation, more brightness
    let (h, s, v) = c.to_hsv();
    let h = h + hj * random.next() * 360.0;
    let s = (s + sj * random.next()).clamp(0.0, 1.0);
    let v = (v + bj * random.next()).clamp(0.0, 1.0);
    Some(Rgba::from_hsv(h, s, v))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INK: Colours = Colours { primary: Rgba::BLACK, secondary: Rgba::WHITE };

    fn brush(f: impl FnOnce(&mut BrushSettings)) -> BrushSettings {
        let mut b = BrushSettings::new_brush();
        b.smoothing = 0.0;
        f(&mut b);
        b
    }

    fn line(b: &BrushSettings, size: f32, to: f32) -> Vec<Dab> {
        let mut s = StrokeBuilder::new(b, size, INK, 7);
        let mut dabs = s.add(Sample::new(0.0, 0.0, 1.0));
        dabs.extend(s.add(Sample::new(to, 0.0, 1.0)));
        dabs.extend(s.finish());
        dabs
    }

    #[test]
    fn pressure_scales_the_size() {
        let b = brush(|b| b.size_pressure = 0.8);
        let mut s = StrokeBuilder::new(&b, 52.0, INK, 1);
        assert!((s.size_at(Sample::new(0.0, 0.0, 1.0)) - 52.0).abs() < 1e-4);
        assert!((s.size_at(Sample::new(0.0, 0.0, 0.0)) - 52.0 * 0.2).abs() < 1e-4);
        assert!((pressure_factor(-1.0, 1.0)).abs() < 1e-6);
        assert_eq!(pressure_factor(0.5, f32::NAN), 1.0);
    }

    #[test]
    fn controls_add_up_and_the_size_stays_between_the_least_and_greatest() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        // one control: as the pressure factor; two add up: 80 % pressure and 50 % jitter
        assert!(near(mix(10.0, 10.0, &[(0.25, 0.8)]), 10.0 * pressure_factor(0.8, 0.25)));
        assert!(near(mix(10.0, 10.0, &[(0.5, 0.8), (0.5, 0.5)]), 10.0 * (-0.3 + 0.4 + 0.25)));
        assert!(near(mix(10.0, 10.0, &[(0.5, 0.8), (0.0, 0.5)]), 1.0));
        // a weight below 0 counts what the input leaves
        assert!(near(mix(10.0, 10.0, &[(0.25, -1.0)]), 7.5));
        // a share taken toward another value: half of 2 and half of 1 x 6
        assert!(near(mix(2.0, 1.0, &[(6.0, 0.5)]), 4.0));
        // the size held at the brush's least: 80 % pressure at none would give 10.4 px
        let b = brush(|b| {
            b.size_pressure = 0.8;
            b.min_size = 20.0;
            b.max_size = 40.0;
        });
        let mut s = StrokeBuilder::new(&b, 52.0, INK, 1);
        assert_eq!(s.size_at(Sample::new(0.0, 0.0, 0.0)), 20.0);
        assert_eq!(s.size_at(Sample::new(0.0, 0.0, 1.0)), 40.0);
        // never under a pixel
        let b = brush(|b| b.size_pressure = 1.0);
        let mut s = StrokeBuilder::new(&b, 52.0, INK, 1);
        assert_eq!(s.size_at(Sample::new(0.0, 0.0, 0.0)), 1.0);
    }

    #[test]
    fn small_brushes_step_a_pixel_and_a_still_pen_lays_nothing() {
        // a 5 px brush with no spacing: a stamp every pixel, 11 over 10 px
        let b = brush(|b| b.spacing = 0.0);
        let dabs = line(&b, 5.0, 10.0);
        assert_eq!(dabs.len(), 11, "{dabs:?}");
        assert!(dabs.windows(2).all(|w| (w[1].x - w[0].x - 1.0).abs() < 1e-4));
        // the pen standing still adds nothing
        let mut s = StrokeBuilder::new(&b, 5.0, INK, 1);
        assert_eq!(s.add(Sample::new(3.0, 3.0, 1.0)).len(), 1);
        assert!(s.add(Sample::new(3.0, 3.0, 1.0)).is_empty());
        // the step is the spacing of the mean of the last stamp's size and the next one's: from 10
        // px growing to 30 px under the pressure, the steps grow between 1 and 3 px
        let b = brush(|b| {
            b.spacing = 0.1;
            b.size_pressure = 1.0;
        });
        let mut s = StrokeBuilder::new(&b, 30.0, INK, 1);
        s.add(Sample::new(0.0, 0.0, 1.0 / 3.0));
        let dabs = s.add(Sample::new(60.0, 0.0, 1.0));
        let steps: Vec<f32> = dabs.windows(2).map(|w| w[1].x - w[0].x).collect();
        assert!(steps.windows(2).all(|w| w[1] >= w[0] - 1e-4), "{steps:?}");
        assert!(steps.first().is_some_and(|s| *s > 1.0 && *s < 1.5) && steps.iter().all(|s| *s <= 3.0 + 1e-4));
    }

    #[test]
    fn a_nearly_still_pen_pressing_harder_lays_a_stamp_each_time_its_size_grows_a_quarter() {
        // a 40 px brush sized by pressure, spaced half its size: the pen creeps 0.2 px a sample
        // while the pressure climbs 0.1 a sample, the size 4 px a sample
        let b = brush(|b| {
            b.spacing = 0.5;
            b.size_pressure = 1.0;
        });
        let creep = |step: f32, pressures: &[f32]| {
            let mut s = StrokeBuilder::new(&b, 40.0, INK, 3);
            let mut dabs = Vec::new();
            for (i, p) in pressures.iter().enumerate() {
                dabs.extend(s.add(Sample::new(i as f32 * step, 0.0, *p)));
            }
            dabs
        };
        let growing: Vec<f32> = (1..=10).map(|i| i as f32 / 10.0).collect();
        let dabs = creep(0.2, &growing);
        // the first, then one each time the size is 10 px (a quarter of 40) past the last stamp's
        let xs: Vec<f32> = dabs.iter().map(|d| d.x).collect();
        assert_eq!(xs.len(), 4, "{xs:?}");
        for (x, want) in xs.iter().zip([0.0, 0.6, 1.2, 1.8]) {
            assert!((x - want).abs() < 1e-4, "{xs:?}");
        }
        let sizes: Vec<f32> = dabs.iter().map(|d| d.radius * 2.0).collect();
        assert!(sizes.windows(2).all(|w| w[1] - w[0] >= 10.0 - 1e-3), "{sizes:?}");
        // the same pressure all along lays the first alone; so does a pen that doesn't move at all
        assert_eq!(creep(0.2, &[0.5; 10]).len(), 1);
        assert_eq!(creep(0.0, &growing).len(), 1);
        // a pen moving 4 px a sample is spaced as before: each stamp half the mean of its and the
        // last one's sizes on
        let moving = creep(4.0, &growing);
        let spaced = |w: &[Dab]| w[1].x - w[0].x >= 0.5 * (w[0].radius + w[1].radius) - 1e-3;
        assert!(moving.len() > 1 && moving.windows(2).all(spaced), "{moving:?}");
    }

    #[test]
    fn a_fall_off_runs_the_paint_out_along_the_stroke() {
        let b = brush(|b| {
            b.fall_off = 1.0;
            b.spacing = 0.0;
        });
        let dabs = line(&b, 10.0, 600.0);
        // the load loses 0.9 % a stamp: whole for 170 stamps, then fading below a fifth of it
        assert!(dabs.iter().take(170).all(|d| (d.flow - 1.0).abs() < 1e-5));
        assert!((dabs[250].flow - 0.623).abs() < 0.01, "{}", dabs[250].flow);
        assert!((dabs[400].flow - 0.266).abs() < 0.01 && dabs[600].flow < dabs[400].flow, "{}", dabs[400].flow);
        // without a fall-off the load stays whole
        let plain = line(&brush(|b| b.spacing = 0.0), 10.0, 600.0);
        assert!(plain.iter().all(|d| (d.flow - 1.0).abs() < 1e-5));
    }

    #[test]
    fn the_smallest_stamps_lay_more_and_opacity_caps_the_build_up() {
        let mut s = StrokeBuilder::new(&brush(|_| {}), 1.0, INK, 1);
        assert!((s.add(Sample::new(0.0, 0.0, 1.0))[0].flow - 6.0).abs() < 1e-5);
        let mut s = StrokeBuilder::new(&brush(|b| b.flow = 0.5), 2.5, INK, 1);
        assert!((s.add(Sample::new(0.0, 0.0, 1.0))[0].flow - 1.25).abs() < 1e-5);
        let mut s = StrokeBuilder::new(&brush(|b| b.anti_aliasing = false), 1.0, INK, 1);
        assert_eq!(s.add(Sample::new(0.0, 0.0, 1.0))[0].flow, 1.0);
        // flow 30 %, opacity pressure 100 % at half: stamps lay 15 % and build to half
        let b = brush(|b| {
            b.flow = 0.3;
            b.opacity_pressure = 1.0;
        });
        let mut s = StrokeBuilder::new(&b, 20.0, INK, 1);
        let d = s.add(Sample::new(0.0, 0.0, 0.5))[0];
        assert!((d.flow - 0.15).abs() < 1e-5 && (d.opacity - 0.5).abs() < 1e-5, "{d:?}");
    }

    #[test]
    fn stamps_are_spaced_by_a_tenth_of_their_size() {
        let b = brush(|_| {});
        let mut s = StrokeBuilder::new(&b, 52.0, INK, 1);
        let mut dabs = s.add(Sample::new(0.0, 0.0, 1.0));
        dabs.extend(s.add(Sample::new(100.0, 0.0, 1.0)));
        // 52 px stamps every 5.2 px: one at 0, then 19 more up to 98.8
        assert_eq!(dabs.len(), 20);
        assert!((dabs[1].x - 5.2).abs() < 1e-3 && (dabs[19].x - 98.8).abs() < 1e-2);
        let more = s.add(Sample::new(110.0, 0.0, 1.0));
        assert!((more[0].x - 104.0).abs() < 1e-2, "{more:?}");
    }

    #[test]
    fn smoothing_lags_and_the_end_catches_up_if_asked() {
        let b = brush(|b| b.smoothing = 1.0);
        let mut s = StrokeBuilder::new(&b, 52.0, INK, 1);
        s.add(Sample::new(0.0, 0.0, 1.0));
        let mid = s.add(Sample::new(100.0, 0.0, 1.0));
        assert!(mid.iter().all(|d| d.x < 15.0));
        assert!(s.finish().last().unwrap().x > 94.0);
        assert!(s.finish().is_empty());
        assert!(s.add(Sample::new(f32::NAN, 0.0, 1.0)).is_empty());
        let lazy = brush(|b| {
            b.smoothing = 1.0;
            b.catch_up = false;
        });
        let mut s = StrokeBuilder::new(&lazy, 52.0, INK, 1);
        s.add(Sample::new(0.0, 0.0, 1.0));
        s.add(Sample::new(100.0, 0.0, 1.0));
        assert!(s.finish().is_empty());
    }

    #[test]
    fn the_base_rotation_is_measured_on_the_screen_as_the_canvas_turns() {
        let b = brush(|b| {
            b.base_rotation = 1.0;
            b.rotation_behaviour = 0.0;
            b.rotation_jitter = 0.0;
        });
        let angle = |s: StrokeBuilder| {
            let mut s = s;
            s.add(Sample::new(0.0, 0.0, 1.0))[0].angle
        };
        let close = |a: f32, b: f32| (wrap_angle(a - b)).abs() < 1e-4;
        assert!(close(angle(StrokeBuilder::new(&b, 10.0, INK, 1)), 1.0));
        // the canvas shown turned 0.4 one way: stamps turned 0.4 the other way on it, upright on the screen
        assert!(close(angle(StrokeBuilder::new(&b, 10.0, INK, 1).on_view(0.4, false, 0.0)), 0.6));
        // exactly one flip: a half turn more
        assert!(close(angle(StrokeBuilder::new(&b, 10.0, INK, 1).on_view(0.4, true, 0.0)), 0.6 + std::f32::consts::PI));
        // into a layer turned 0.25: less by that on the layer
        assert!(close(angle(StrokeBuilder::new(&b, 10.0, INK, 1).on_view(0.4, false, 0.25)), 0.35));
        // a random base stays random
        let r = brush(|b| {
            b.random_base_rotation = true;
            b.rotation_behaviour = 0.0;
            b.rotation_jitter = 0.0;
        });
        assert!(close(
            angle(StrokeBuilder::new(&r, 10.0, INK, 1).on_view(0.4, false, 0.0)),
            angle(StrokeBuilder::new(&r, 10.0, INK, 1))
        ));
    }

    #[test]
    fn a_fingers_speed_is_read_in_8_ms_steps() {
        let timed = |x: f32, t: f64| Sample { time: Some(t), ..Sample::new(x, 0.0, 1.0) };
        let speed = |finger: bool| {
            let mut s = StrokeBuilder::new(&brush(|_| {}), 10.0, INK, 1).by_finger(finger);
            s.add(timed(0.0, 0.0));
            // 10 ms later: a pen's 12 ms (three steps of 4), a finger's 8 (one of 8)
            s.add(timed(40.0, 0.010));
            s.speed
        };
        let (pen, finger) = (speed(false), speed(true));
        let raw = |ms: f32| 0.2 * (40.0 / ms / SPEED_UNIT).min(MOST_SPEED);
        assert!((pen - raw(12.0)).abs() < 1e-5, "{pen}");
        assert!((finger - raw(8.0)).abs() < 1e-5, "{finger}");
    }

    #[test]
    fn the_pens_expected_places_are_shown_ahead_and_dropped_at_the_next_sample() {
        let pen = |x: f32| Sample::new(x, 0.0, 1.0);
        let plain = brush(|_| {});
        let mut s = StrokeBuilder::new(&plain, 10.0, INK, 3);
        // nothing to reach from before the first sample
        s.predict(&[pen(5.0)]);
        assert!(s.tail().is_empty());
        let mut laid = Vec::new();
        for i in 0..10 {
            laid.extend(s.add(pen(i as f32 * 4.0)));
        }
        // no smoothing and no guesses: nothing ahead
        assert!(s.tail().is_empty());
        // two guesses 4 px apart past the last sample (36): the reach goes on to 44
        s.predict(&[pen(40.0), pen(44.0)]);
        let ahead = s.tail();
        let reach = ahead.iter().map(|d| d.x).fold(f32::MIN, f32::max);
        let laid_to = laid.iter().map(|d| d.x).fold(f32::MIN, f32::max);
        println!("laid to {laid_to:.1} px, shown to {reach:.1} px");
        assert!(laid_to <= 36.0 + 1e-3 && (reach - 44.0).abs() < 1.5, "{laid_to} {reach}");
        assert!(ahead.iter().all(|d| d.x > laid_to - 1e-3));
        // looking ahead lays nothing: the next sample goes on from 36 as if there had been none
        let mut twin = StrokeBuilder::new(&plain, 10.0, INK, 3);
        for i in 0..10 {
            twin.add(pen(i as f32 * 4.0));
        }
        assert_eq!(s.add(pen(40.0)), twin.add(pen(40.0)));
        // and the guesses are gone with it
        assert!(s.tail().is_empty());
        // a bad guess is left out; shown gap or no catching up: nothing ahead
        s.predict(&[pen(f32::NAN)]);
        assert!(s.tail().is_empty());
        for b in [brush(|b| b.show_gap = true), brush(|b| b.catch_up = false)] {
            let mut s = StrokeBuilder::new(&b, 10.0, INK, 3);
            s.add(pen(0.0));
            s.add(pen(4.0));
            s.predict(&[pen(8.0)]);
            assert!(s.tail().is_empty());
        }
        // smoothed, the end's curve reaches the furthest guess
        let smooth = brush(|b| b.smoothing = 0.3);
        let mut s = StrokeBuilder::new(&smooth, 10.0, INK, 3);
        for i in 0..30 {
            s.add(pen(i as f32 * 2.0));
        }
        let to_pen = s.tail().iter().map(|d| d.x).fold(f32::MIN, f32::max);
        s.predict(&[pen(62.0), pen(66.0)]);
        let to_guess = s.tail().iter().map(|d| d.x).fold(f32::MIN, f32::max);
        assert!((to_pen - 58.0).abs() < 1.5 && (to_guess - 66.0).abs() < 1.5, "{to_pen} {to_guess}");
    }

    #[test]
    fn the_shown_reach_to_the_pen_lays_nothing_and_shows_only_when_the_gap_is_hidden() {
        let pen = |i: usize| Sample::new(i as f32 * 2.0, 0.0, 1.0);
        let run = |b: &BrushSettings, peek: bool| {
            let mut s = StrokeBuilder::new(b, 10.0, INK, 3);
            let mut dabs = Vec::new();
            let mut tails = Vec::new();
            for i in 0..60 {
                dabs.extend(s.add(pen(i)));
                if peek {
                    tails.push(s.tail());
                }
            }
            dabs.extend(s.finish());
            (dabs, tails)
        };
        let smooth = brush(|b| b.smoothing = 0.5);
        let (laid, tails) = run(&smooth, true);
        // looking changes nothing of the stroke
        assert_eq!(laid, run(&smooth, false).0);
        // the last reach goes from where the line is (far behind: its start is anchored) to the pen
        let last = tails.last().unwrap();
        assert!(!last.is_empty());
        assert!((last.last().unwrap().x - 118.0).abs() < 2.0, "{:?}", last.last());
        assert!(last[0].x < 60.0, "{:?}", last.first());
        assert!(last.iter().all(|d| d.x >= -1e-3 && d.x <= 118.0 + 1e-3));
        // shown gap, no catching up, or no smoothing: none
        for b in [
            brush(|b| {
                b.smoothing = 0.5;
                b.show_gap = true;
            }),
            brush(|b| {
                b.smoothing = 0.5;
                b.catch_up = false;
            }),
            brush(|_| {}),
        ] {
            assert!(run(&b, true).1.iter().all(Vec::is_empty));
        }
        // a dual brush's second brush shows its own, marked
        let dual = brush(|b| {
            b.smoothing = 0.5;
            b.dual = Some(Box::new(brush(|d| d.smoothing = 0.5)));
        });
        assert!(run(&dual, true).1.last().unwrap().iter().any(|d| d.second));
    }

    #[test]
    fn scatter_and_stamp_count_spread_more_stamps() {
        let plain = line(&brush(|_| {}), 20.0, 100.0);
        // a stamp count without scatter lays one stamp a place
        let stacked = brush(|b| b.stamp_count = 3.0);
        assert_eq!(line(&stacked, 20.0, 100.0).len(), plain.len());
        let b = brush(|b| {
            b.stamp_count = 3.0;
            b.scatter = 1.0;
        });
        let many = line(&b, 20.0, 100.0);
        // the first stamp alone, then three a place
        assert_eq!(many.len(), 1 + (plain.len() - 1) * 3);
        assert!(many.iter().any(|d| d.y.abs() > 2.0));
        // within half the size times the scatter, across and along (a square, not a disc)
        assert!(many.iter().all(|d| d.y.abs() <= 10.0 + 1e-3));
        let places = plain.iter().skip(1).flat_map(|p| [p, p, p]);
        let offsets: Vec<(f32, f32)> = many.iter().skip(1).zip(places).map(|(d, p)| (d.x - p.x, d.y - p.y)).collect();
        assert!(offsets.iter().all(|(x, y)| x.abs() <= 10.0 + 1e-3 && y.abs() <= 10.0 + 1e-3));
        assert!(offsets.iter().any(|(x, y)| x.hypot(*y) > 10.5), "no corner reached");
        // the count's jitter draws a count of up to ten weighed against the brush's: a whole
        // jitter on three lays 0..30 a place (at least one), about fifteen on average
        let jittered = brush(|b| {
            b.stamp_count = 3.0;
            b.stamp_count_jitter = 1.0;
            b.scatter = 1.0;
        });
        let places = (plain.len() - 1) as f32;
        let per_place = (line(&jittered, 20.0, 100.0).len() - 1) as f32 / places;
        assert!((11.0..18.0).contains(&per_place), "{per_place} a place over {places} places");
        // across the path only: no stamp moves along it
        let across = brush(|b| {
            b.scatter = 1.0;
            b.scatter_all_directions = false;
        });
        let dabs = line(&across, 20.0, 100.0);
        for (d, p) in dabs.iter().zip(&plain).skip(1) {
            assert!((d.x - p.x).abs() < 1e-3);
        }
    }

    #[test]
    fn jitters_vary_the_size_flow_and_turn_the_same_way_for_a_seed() {
        let b = brush(|b| {
            b.size_jitter = 1.0;
            b.flow_jitter = 0.5;
            b.rotation_jitter = 1.0;
        });
        let a = line(&b, 40.0, 200.0);
        assert!(a.iter().any(|d| d.radius < 15.0) && a.iter().all(|d| d.radius <= 20.0 + 1e-4));
        assert!(a.iter().any(|d| d.flow < 0.9) && a.iter().all(|d| d.flow >= 0.5 - 1e-4));
        // a whole rotation jitter: any way round, from 0 to a full turn
        assert!(a.iter().any(|d| d.angle > 3.5) && a.iter().all(|d| (0.0..std::f32::consts::TAU).contains(&d.angle)));
        assert_eq!(a, line(&b, 40.0, 200.0));
    }

    #[test]
    fn rotation_follows_the_stroke_and_opacity_the_pressure() {
        let b = brush(|b| {
            b.rotation_behaviour = 1.0;
            b.opacity_pressure = 1.0;
            b.min_opacity = 0.2;
        });
        let mut s = StrokeBuilder::new(&b, 10.0, INK, 1);
        s.add(Sample::new(0.0, 0.0, 0.0));
        let dabs = s.add(Sample::new(0.0, 50.0, 0.0));
        let d = dabs.last().unwrap();
        assert!((d.angle - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
        assert!((d.opacity - 0.2).abs() < 1e-4);
    }

    #[test]
    fn speed_and_colour_dynamics_take_effect() {
        let b = brush(|b| b.size_speed = 1.0);
        let mut s = StrokeBuilder::new(&b, 40.0, INK, 1);
        s.add(Sample { time: Some(0.0), ..Sample::new(0.0, 0.0, 1.0) });
        let slow = s.add(Sample { time: Some(1.0), ..Sample::new(10.0, 0.0, 1.0) });
        assert!(slow.iter().all(|d| d.radius < 5.0), "{slow:?}");
        // 200 px in 4 ms is past the fastest (3): a fifth of the way there, 0.6 of the size
        let mut s = StrokeBuilder::new(&b, 40.0, INK, 1);
        s.add(Sample { time: Some(0.0), ..Sample::new(0.0, 0.0, 1.0) });
        let fast = s.add(Sample { time: Some(0.004), ..Sample::new(200.0, 0.0, 1.0) });
        assert!((s.speed - 0.6).abs() < 1e-5 && fast.iter().all(|d| (d.radius - 12.0).abs() < 1e-3), "{fast:?}");
        // times under half a step apart don't change the speed
        s.add(Sample { time: Some(0.0055), ..Sample::new(400.0, 0.0, 1.0) });
        assert!((s.speed - 0.6).abs() < 1e-5);
        let c = brush(|b| b.hue_jitter = 1.0);
        let mut s = StrokeBuilder::new(&c, 10.0, Colours { primary: Rgba::from_rgb_hex(0xFF0000), ..INK }, 3);
        s.add(Sample::new(0.0, 0.0, 1.0));
        let dabs = s.add(Sample::new(100.0, 0.0, 1.0));
        assert!(dabs.iter().any(|d| d.colour.is_some_and(|c| c.g > 0.2 || c.b > 0.2)));
        // brightness jitter only lightens; pressure toward the second colour comes with a light touch
        let lighter = brush(|b| b.brightness_jitter = 1.0);
        let grey = Colours { primary: Rgba::from_rgb_hex(0x808080), ..INK };
        let mut s = StrokeBuilder::new(&lighter, 10.0, grey, 5);
        s.add(Sample::new(0.0, 0.0, 1.0));
        assert!(s.add(Sample::new(100.0, 0.0, 1.0)).iter().all(|d| d.colour.is_some_and(|c| c.r >= 0.5 - 1e-3)));
        let pressed = brush(|b| b.colour_pressure = 1.0);
        let mut s = StrokeBuilder::new(&pressed, 10.0, INK, 5);
        let light = s.add(Sample::new(0.0, 0.0, 0.0))[0].colour.unwrap();
        let mut s = StrokeBuilder::new(&pressed, 10.0, INK, 5);
        let heavy = s.add(Sample::new(0.0, 0.0, 1.0))[0].colour.unwrap();
        assert!(light.r > 0.99 && heavy.r < 0.01, "{light:?} {heavy:?}");
    }

    #[test]
    fn tilt_past_the_threshold_grows_the_stamp() {
        let b = brush(|b| b.size_tilt = 1.0);
        let mut s = StrokeBuilder::new(&b, 20.0, INK, 1);
        assert_eq!(s.size_at(Sample { tilt: 0.2, ..Sample::new(0.0, 0.0, 1.0) }), 20.0);
        // lying flat: ten times
        assert!((s.size_at(Sample { tilt: 1.0, ..Sample::new(0.0, 0.0, 1.0) }) - 200.0).abs() < 1e-3);
    }

    #[test]
    fn the_lean_counts_from_the_threshold_down_to_the_lowest_reading() {
        use std::f32::consts::FRAC_PI_2;
        let b = brush(|_| {});
        let s = StrokeBuilder::new(&b, 20.0, INK, 1);
        // the pen's tilt from upright, radians
        let lean = |from_upright: f32| s.tilt(Sample { tilt: from_upright / FRAC_PI_2, ..Sample::new(0.0, 0.0, 1.0) });
        assert_eq!(lean(0.0), 0.0);
        assert_eq!(lean(FRAC_PI_2 - LOWEST_ALTITUDE - b.tilt_threshold - 0.01), 0.0);
        assert!((lean(FRAC_PI_2 - LOWEST_ALTITUDE - b.tilt_threshold / 2.0) - 0.5).abs() < 1e-3);
        assert!(lean(FRAC_PI_2 - LOWEST_ALTITUDE + 1e-4) > 0.999);
        assert_eq!(lean(FRAC_PI_2), 1.0);
    }

    #[test]
    fn grain_bites_deeper_leaning_and_stamps_can_follow_the_pen() {
        use std::f32::consts::{FRAC_PI_2, PI};
        let b = brush(|b| {
            b.grain_depth_tilt = 1.0;
            b.rotation_behaviour = -1.0;
        });
        let mut s = StrokeBuilder::new(&b, 20.0, INK, 1);
        let upright = s.add(Sample::new(0.0, 0.0, 1.0));
        assert_eq!(upright[0].grain_depth, 0.0);
        let mut s = StrokeBuilder::new(&b, 20.0, INK, 1);
        let flat = s.add(Sample { tilt: 1.0, orientation: PI, ..Sample::new(0.0, 0.0, 1.0) });
        assert_eq!(flat[0].grain_depth, 1.0);
        // pointing down the screen turns a stamp a quarter
        assert!((flat[0].angle - FRAC_PI_2).abs() < 1e-5);
    }

    #[test]
    fn the_second_brush_lays_its_own_stamps() {
        let mut b = brush(|b| b.relative_dual_size = 0.5);
        let mut kept = None;
        b.set_dual(true, &mut kept);
        let dabs = line(&b, 40.0, 100.0);
        let second: Vec<_> = dabs.iter().filter(|d| d.second).collect();
        assert!(!second.is_empty() && second.len() < dabs.len());
        assert!(second.iter().all(|d| (d.radius - 10.0).abs() < 1e-3));
    }

    #[test]
    fn a_long_stretch_bends_through_the_place_before() {
        let b = brush(|_| {});
        let mut s = StrokeBuilder::new(&b, 4.0, INK, 1);
        s.add(Sample::new(0.0, 0.0, 1.0));
        s.add(Sample::new(40.0, 0.0, 1.0));
        let turn = s.add(Sample::new(40.0, 40.0, 1.0));
        // straight it would keep to x 40; bent it swings out to 45 and comes back to the pen
        let most = turn.iter().map(|d| d.x).fold(0.0, f32::max);
        assert!((most - 45.0).abs() < 0.5, "{most}");
        assert!(turn.last().is_some_and(|d| (d.x - 40.0).abs() < 1.0 && (d.y - 40.0).abs() < 1.0));
        // a stretch under 5 px stays straight
        let mut s = StrokeBuilder::new(&b, 4.0, INK, 1);
        s.add(Sample::new(0.0, 0.0, 1.0));
        s.add(Sample::new(40.0, 0.0, 1.0));
        assert!(s.add(Sample::new(40.0, 4.0, 1.0)).iter().all(|d| (d.x - 40.0).abs() < 1e-4));
    }

    #[test]
    fn coverage_is_solid_inside_and_soft_at_the_edge() {
        assert_eq!(dab_coverage(0.0, 10.0, 0.0), 1.0);
        assert!((dab_coverage(10.0, 10.0, 0.0) - 0.5).abs() < 1e-6);
        assert_eq!(dab_coverage(11.0, 10.0, 0.0), 0.0);
        assert!(dab_coverage(5.0, 10.0, 1.0) < 1.0 && dab_coverage(5.0, 10.0, 1.0) > 0.0);
        assert!((dab_coverage(0.0, 0.25, 0.0) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn a_leaning_pen_stretches_squeezes_and_shifts_the_stamp() {
        use std::f32::consts::FRAC_PI_2;
        // lying flat and leaning right (its way along x): ten times, 200 px for a 20 px brush
        let flat = Sample { tilt: 1.0, orientation: FRAC_PI_2, ..Sample::new(50.0, 50.0, 1.0) };
        let b = brush(|b| b.size_tilt = 1.0);
        let mut s = StrokeBuilder::new(&b, 20.0, INK, 1);
        assert_eq!(s.shape_at(flat), StampShape { size: 200.0, aspect: 1.0, shift: (0.0, 0.0) });
        // stretched only across: 200 wide, the size before the lean (20) tall
        let b = brush(|b| {
            b.size_tilt = 1.0;
            b.size_tilt_stretch = true;
        });
        let mut s = StrokeBuilder::new(&b, 20.0, INK, 1);
        let shape = s.shape_at(flat);
        assert!((shape.size - 200.0).abs() < 1e-3 && (shape.aspect - 0.1).abs() < 1e-5, "{shape:?}");
        // squeezed back going the way the pen leans: 0.8 of the way to the size (56), none across
        let b = brush(|b| {
            b.size_tilt = 1.0;
            b.size_compression = true;
        });
        let mut s = StrokeBuilder::new(&b, 20.0, INK, 1);
        s.heading = 0.0;
        assert!((s.shape_at(flat).size - 56.0).abs() < 1e-3);
        s.heading = FRAC_PI_2;
        assert!((s.shape_at(flat).size - 200.0).abs() < 1e-3);
        // moved half its growth the way the pen leans: 90 px right
        let b = brush(|b| {
            b.size_tilt = 1.0;
            b.size_tilt_shift = true;
        });
        let mut s = StrokeBuilder::new(&b, 20.0, INK, 1);
        let d = s.add(flat)[0];
        assert!((d.x - 140.0).abs() < 1e-3 && (d.y - 50.0).abs() < 1e-3, "{d:?}");
        // growing no more than a tenth changes nothing else
        let b = brush(|b| {
            b.size_tilt = 0.01;
            b.size_tilt_stretch = true;
            b.size_tilt_shift = true;
        });
        let mut s = StrokeBuilder::new(&b, 20.0, INK, 1);
        let shape = s.shape_at(flat);
        assert!(shape.size <= 22.0 && shape.aspect == 1.0 && shape.shift == (0.0, 0.0), "{shape:?}");
    }

    #[test]
    fn a_leaning_pen_fades_the_stamp_across_and_bleeds_its_edge() {
        let b = brush(|b| {
            b.gradation_tilt = 1.0;
            b.bleed_tilt = 1.0;
        });
        let stamp =
            |tilt: f32| StrokeBuilder::new(&b, 20.0, INK, 1).add(Sample { tilt, ..Sample::new(0.0, 0.0, 1.0) })[0];
        // flat: faded wholly across, coverage stretched from 0.5 to 0.6
        let d = stamp(1.0);
        assert_eq!(d.gradation, 1.0);
        assert!((d.bleed.0 - 0.5).abs() < 1e-6 && (d.bleed.1 - 0.6).abs() < 1e-6, "{:?}", d.bleed);
        assert_eq!((d.gradated(1.0, 0.0), d.gradated(1.0, 1.0)), (1.0, 0.0));
        assert!((d.gradated(1.0, 0.5) - 0.5).abs() < 1e-6);
        assert_eq!((d.bled(0.5), d.bled(0.7)), (0.0, 1.0));
        assert!((d.bled(0.55) - 0.5).abs() < 1e-4);
        // halfway over (lean 0.5): 0.375 to 0.925, the gradation half
        let lean_half = 1.0 - (LOWEST_ALTITUDE + b.tilt_threshold / 2.0) / std::f32::consts::FRAC_PI_2;
        let d = stamp(lean_half);
        assert!((d.gradation - 0.5).abs() < 1e-3, "{}", d.gradation);
        assert!((d.bleed.0 - 0.375).abs() < 1e-3 && (d.bleed.1 - 0.925).abs() < 1e-3, "{:?}", d.bleed);
        // upright: neither
        let d = stamp(0.0);
        assert_eq!((d.gradation, d.bleed), (0.0, (0.0, 1.0)));
        assert_eq!((d.gradated(0.7, 1.0), d.bled(0.3)), (0.7, 0.3));
    }

    #[test]
    fn the_pens_roll_changes_size_flow_and_turn() {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        // a pen leaning right (its way 0) rolled a quarter turn: halfway round (0.5 of the control)
        let rolled = |roll: f32| Sample { orientation: FRAC_PI_2, roll, ..Sample::new(0.0, 0.0, 1.0) };
        let b = brush(|b| b.size_roll = 1.0);
        let first = |b: &BrushSettings, roll: f32| StrokeBuilder::new(b, 20.0, INK, 1).add(rolled(roll))[0];
        assert!((first(&b, FRAC_PI_2).radius - 5.0).abs() < 1e-4);
        assert!((first(&b, PI).radius - 10.0).abs() < 1e-4);
        // none: the least size (a pixel)
        assert!((first(&b, 0.0).radius - 0.5).abs() < 1e-4);
        // flow follows it the same way; the turn takes the roll's angle
        let b = brush(|b| b.flow_roll = 1.0);
        assert!((first(&b, FRAC_PI_2).flow - 0.5).abs() < 1e-4);
        let b = brush(|b| b.rotation_roll = 1.0);
        assert!((first(&b, FRAC_PI_2).angle + FRAC_PI_2).abs() < 1e-4);
        // counted from the stroke's start: the first sample reads none, an eighth of a turn on reads
        // a quarter of the control
        let b = brush(|b| {
            b.size_roll = 1.0;
            b.roll_from_start = true;
        });
        let mut s = StrokeBuilder::new(&b, 20.0, INK, 1);
        assert!((s.add(rolled(1.0))[0].radius - 0.5).abs() < 1e-4);
        let on = s.add(Sample { x: 1.0, ..rolled(1.0 + FRAC_PI_4) });
        assert!(!on.is_empty() && on.iter().all(|d| (d.radius - 2.5).abs() < 1e-3), "{on:?}");
        // angles wrap into the half turn either way
        assert!((wrap_angle(3.0 * PI / 2.0) + FRAC_PI_2).abs() < 1e-5 && (wrap_angle(-PI) - PI).abs() < 1e-5);
    }

    #[test]
    fn pixel_perfect_drops_the_corners_of_steps() {
        // a staircase of pen samples a pixel apart, a 1 px brush: right, down, right, down
        let stairs: Vec<(f32, f32)> = (0..9).map(|i| ((i / 2 + i % 2) as f32 + 0.5, (i / 2) as f32 + 0.5)).collect();
        let pixels = |perfect: bool| {
            let b = brush(|b| {
                b.pixel_perfect = perfect;
                b.spacing = 0.0;
            });
            let mut s = StrokeBuilder::new(&b, 1.0, INK, 1);
            let mut dabs = Vec::new();
            for &(x, y) in &stairs {
                dabs.extend(s.add(Sample::new(x, y, 1.0)));
            }
            dabs.extend(s.finish());
            dabs
        };
        let plain = pixels(false);
        let perfect = pixels(true);
        let at = |d: &Dab| (d.x.floor() as i32, d.y.floor() as i32);
        // without it every step's corner is laid; with it only the diagonal, each on its pixel's
        // middle
        assert!(plain.iter().any(|d| at(d) == (1, 0)));
        let laid: Vec<(i32, i32)> = perfect.iter().map(at).collect();
        assert_eq!(laid, [(0, 0), (1, 1), (2, 2), (3, 3), (4, 4)]);
        assert!(perfect.iter().all(|d| d.x.fract() == 0.5 && d.y.fract() == 0.5));
        // a larger brush is left as it is
        let b = brush(|b| {
            b.pixel_perfect = true;
            b.spacing = 0.0;
        });
        let mut s = StrokeBuilder::new(&b, 5.0, INK, 1);
        s.add(Sample::new(0.3, 0.3, 1.0));
        let on = s.add(Sample::new(3.3, 0.3, 1.0));
        assert!(!on.is_empty() && on.iter().all(|d| d.x.fract() != 0.5));
    }

    #[test]
    fn the_second_brush_smooths_by_its_own_smoothing() {
        // the first brush unsmoothed, the second fully: the second trails at the start while the
        // first reaches the pen, then catches up at the end
        let mut b = brush(|_| {});
        let second = BrushSettings { smoothing: 1.0, pixel_perfect: false, ..BrushSettings::new_brush() };
        let mut kept = Some(Box::new(second));
        b.set_dual(true, &mut kept);
        let mut s = StrokeBuilder::new(&b, 20.0, INK, 1);
        s.add(Sample::new(0.0, 0.0, 1.0));
        let mid = s.add(Sample::new(100.0, 0.0, 1.0));
        let (seconds, firsts): (Vec<Dab>, Vec<Dab>) = mid.into_iter().partition(|d| d.second);
        assert!(firsts.iter().any(|d| d.x > 95.0));
        assert!(seconds.iter().all(|d| d.x < 15.0), "{seconds:?}");
        let end = s.finish();
        assert!(end.iter().filter(|d| d.second).any(|d| d.x > 94.0));
        // the first brush had nothing left to catch up
        assert!(end.iter().all(|d| d.second));
    }

    #[test]
    fn a_wet_brushs_attack_fades_as_its_paint_runs_out() {
        let wet = |load: f32| {
            brush(|b| {
                b.wetness = 0.5;
                b.attack = 1.0;
                b.load = load;
            })
        };
        let first = |b: &BrushSettings| StrokeBuilder::new(b, 20.0, INK, 1).add(Sample::new(0.0, 0.0, 1.0))[0];
        // a full load pulls all the way to the brush's colour; a tenth (half of a fifth) half way
        assert_eq!((first(&wet(1.0)).attack, first(&wet(1.0)).wet), (1.0, 0.5));
        assert!((first(&wet(0.1)).attack - 0.5).abs() < 1e-6);
        assert_eq!(first(&wet(0.0)).attack, 0.0);
        // the flow is the brush's (the attack no longer scales it)
        assert_eq!(first(&wet(0.1)).flow, 1.0);
        // the pressure counts toward the wetness with its control: half at none
        let b = brush(|b| {
            b.wetness = 1.0;
            b.wetness_pressure = 0.5;
        });
        let mut s = StrokeBuilder::new(&b, 20.0, INK, 1);
        assert!((s.add(Sample::new(0.0, 0.0, 0.0))[0].wet - 0.5).abs() < 1e-6);
        // a smudge's wetness: 0.8 of its strength, no attack
        let mut s = StrokeBuilder::new(&brush(|_| {}), 20.0, INK, 1).smudging(0.5);
        let d = s.add(Sample::new(0.0, 0.0, 1.0))[0];
        assert!((d.wet - 0.4).abs() < 1e-6 && d.attack == 0.0);
    }

    /// An engine outside the app: each sample it is handed laid as one stamp there, and two more as
    /// the stroke ends; what it was handed kept.
    struct Echo(std::sync::Arc<std::sync::Mutex<Vec<Sample>>>);

    impl OutsideEngine for Echo {
        fn add(&mut self, samples: &[Sample]) -> Vec<Dab> {
            self.0.lock().unwrap().extend_from_slice(samples);
            samples.iter().map(|s| Dab { tip: 2, ..Dab::round(s.x, s.y, 3.0) }).collect()
        }

        fn finish(&mut self) -> Vec<Dab> {
            vec![Dab::round(-1.0, -1.0, 1.0); 2]
        }
    }

    #[test]
    fn an_outside_engine_lays_every_stamp_from_the_samples_the_smoothing_settles() {
        let handed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let outside = Outside(std::sync::Arc::new(std::sync::Mutex::new(Echo(std::sync::Arc::clone(&handed)))));
        // a dual brush's second brush lays nothing of its own then: the engine lays both
        let b = brush(|b| {
            b.smoothing = 0.5;
            b.dual = Some(Box::new(BrushSettings::new_brush()));
        });
        let mut s = StrokeBuilder::new(&b, 20.0, INK, 1).with_engine(outside);
        assert!(s.is_outside());
        let mut dabs = Vec::new();
        for x in 0..10 {
            dabs.extend(s.add(Sample::new(x as f32 * 10.0, 0.0, 1.0)));
        }
        // no reach ahead shown: the engine's stamps are its own to lay
        s.predict(&[Sample::new(200.0, 0.0, 1.0)]);
        assert!(s.tail().is_empty());
        dabs.extend(s.finish());
        let handed = handed.lock().unwrap().clone();
        // the first as it came, the rest smoothed (behind the pen), then caught up to where it lifted
        assert_eq!((handed[0].x, handed[0].y), (0.0, 0.0));
        assert!(handed[3].x < 30.0, "{}", handed[3].x);
        assert!((handed.last().unwrap().x - 90.0).abs() < 1e-3, "{:?}", handed.last());
        assert_eq!(dabs.len(), handed.len() + 2);
        assert!(dabs.iter().take(handed.len()).all(|d| d.tip == 2 && !d.second));
        assert_eq!(s.path().len(), handed.len());
    }

    #[test]
    fn an_outside_engine_is_handed_the_catch_up_at_the_pens_rate_so_a_timed_end_tapers_along_it() {
        let handed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let outside = Outside(std::sync::Arc::new(std::sync::Mutex::new(Echo(std::sync::Arc::clone(&handed)))));
        let mut s = StrokeBuilder::new(&brush(|b| b.smoothing = 0.3), 20.0, INK, 1).with_engine(outside);
        // a straight line at 1200 px a second, a sample every 240th of one, lifted still moving
        let n = 120;
        for i in 0..n {
            let t = i as f64 / 240.0;
            s.add(Sample { time: Some(t), ..Sample::new(t as f32 * 1200.0, 0.0, 1.0) });
        }
        let settled = handed.lock().unwrap().len();
        s.finish();
        let handed = handed.lock().unwrap().clone();
        let lift = (n - 1) as f64 / 240.0;
        let caught = &handed[settled..];
        assert!(caught.len() > 3, "{}", caught.len());
        // each a sample's time after the one before it, from the lift on
        for (i, c) in caught.iter().enumerate() {
            let want = lift + (i + 1) as f64 / SAMPLE_RATE;
            assert!(c.time.is_some_and(|t| (t - want).abs() < 1e-9), "{i}: {:?} (want {want})", c.time);
        }
        // an engine thinning a stroke's last 50 ms by time (as imported brushes' ends do): the
        // path laid at the end's full thinness (from a sample timed as the last one) and the path
        // its taper spans
        let length = |from: usize, keep: &dyn Fn(&Sample) -> bool| -> f32 {
            handed[from..].windows(2).filter(|w| keep(&w[0])).map(|w| w[0].at().distance(w[1].at())).sum()
        };
        let end = handed.last().and_then(|q| q.time).unwrap_or(0.0);
        let thinnest = length(settled.saturating_sub(1), &|q: &Sample| q.time.is_some_and(|t| end - t < 1e-9));
        let tapered = length(0, &|q: &Sample| q.time.is_some_and(|t| end - t < 0.050));
        let reach = length(settled.saturating_sub(1), &|_: &Sample| true);
        println!(
            "catch-up {reach:.1} px in {} steps: at the end's thinness {thinnest:.1} px, tapered over {tapered:.1} px",
            caught.len()
        );
        assert!(reach > 50.0, "{reach}");
        // was the whole catch-up at the end's thinness (a thin line from where the line had got to)
        assert!(thinnest < 1e-3, "{thinnest}");
        assert!(tapered > 0.2 * reach, "{tapered} of {reach}");
    }

    /// A circle of radius 200 drawn once round in `secs` with samples `hz` times a second, the
    /// stroke's stamps' roundness past the stroke's first sixtieth of a second (laid straight at
    /// 60, the bend not known yet): (the short side of their bounds over the long side, the spread
    /// of their distances from the bounds' middle over the mean distance).
    fn circle_roundness(b: &BrushSettings, secs: f64, hz: f64) -> (f32, f32) {
        let mut s = StrokeBuilder::new(b, 8.0, INK, 7);
        let mut dabs = Vec::new();
        for i in 0..=(secs * hz).round() as usize {
            let t = i as f64 / hz;
            let a = std::f64::consts::TAU * t / secs - std::f64::consts::FRAC_PI_2;
            let (x, y) = ((500.0 + 200.0 * a.cos()) as f32, (500.0 + 200.0 * a.sin()) as f32);
            dabs.extend(s.add(Sample { time: Some(t), ..Sample::new(x, y, 1.0) }));
        }
        dabs.extend(s.finish());
        let first = std::f32::consts::TAU / (60.0 * secs as f32);
        let round = |d: &Dab| (d.y - 500.0).atan2(d.x - 500.0) + std::f32::consts::FRAC_PI_2;
        dabs.retain(|d| round(d).rem_euclid(std::f32::consts::TAU) >= first);
        let (mut lo, mut hi) = (Vec2::new(f32::MAX, f32::MAX), Vec2::new(f32::MIN, f32::MIN));
        for d in &dabs {
            (lo, hi) = (Vec2::new(lo.x.min(d.x), lo.y.min(d.y)), Vec2::new(hi.x.max(d.x), hi.y.max(d.y)));
        }
        let (w, h, middle) = (hi.x - lo.x, hi.y - lo.y, (lo + hi) * 0.5);
        let r: Vec<f32> = dabs.iter().map(|d| Vec2::new(d.x, d.y).distance(middle)).collect();
        let mean = r.iter().sum::<f32>() / r.len() as f32;
        let (least, most) = r.iter().fold((f32::MAX, f32::MIN), |(a, b), &q| (a.min(q), b.max(q)));
        (w.min(h) / w.max(h), (most - least) / mean)
    }

    #[test]
    fn a_circle_sampled_60_times_a_second_comes_out_as_round_as_at_240() {
        // unsmoothed and fast (15 samples round at 60), lightly and more smoothed
        let found: Vec<_> = [(0.0, 0.25), (0.1, 0.8), (0.3, 1.0)]
            .into_iter()
            .map(|(smoothing, secs)| {
                let b = brush(|b| {
                    b.smoothing = smoothing;
                    b.adjust_with_speed = true;
                });
                (smoothing, circle_roundness(&b, secs, 60.0), circle_roundness(&b, secs, 240.0))
            })
            .collect();
        for (smoothing, (aspect_60, spread_60), (aspect_240, spread_240)) in &found {
            eprintln!(
                "smoothing {smoothing}: 60/s {aspect_60:.4} {spread_60:.4}, 240/s {aspect_240:.4} {spread_240:.4}"
            );
        }
        for (smoothing, (aspect_60, spread_60), (aspect_240, spread_240)) in found {
            assert!(
                (aspect_60 - aspect_240).abs() < 0.01 && (spread_60 - spread_240).abs() < 0.01,
                "smoothing {smoothing}: 60/s aspect {aspect_60} spread {spread_60}, 240/s {aspect_240} {spread_240}"
            );
        }
    }
}
