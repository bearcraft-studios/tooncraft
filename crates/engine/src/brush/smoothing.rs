//! A stroke's smoothing: each pen sample gives one smoothed sample, the weighted mean of the last
//! samples (a window of up to a thousand, the more the stronger the smoothing), weighted by a bell
//! centred a quarter of the window behind the pen, so the line trails the pen and rounds its
//! corners. The stroke's first sample fills the window, so the line leaves its start only as the
//! pen draws away from it. With Adjust With Speed, samples far apart (a fast pen) count less than
//! close ones. When the stroke ends the line can catch up with the pen along a curve. The window
//! counts samples at a pen's rate: sparser samples are filled in to it along a curve first.

use std::collections::VecDeque;

use super::stroke::Sample;
use crate::geom::Vec2;

/// The most samples the window holds (at full smoothing), and the copies of the first sample the
/// stroke starts with.
pub const MOST_WINDOW: usize = 1000;
/// Samples this far apart (pixels) or more count least with Adjust With Speed.
pub const FAST_STEP: f32 = 8.0;
/// How many smoothed places the end's curve looks back over for the line's way.
const LOOK_BACK: usize = 10;

/// A stroke's smoothing, sample by sample.
#[derive(Clone, Debug)]
pub struct Smoother {
    /// The smoothing's strength made a curve (`smoothing^1.8`), and the window's length.
    k: f32,
    window: usize,
    by_speed: bool,
    /// The last samples (the newest last) and how much each counts.
    samples: VecDeque<(Sample, f32)>,
    /// The last smoothed places, the newest last.
    recent: VecDeque<Sample>,
    /// How many pen samples it has taken.
    taken: usize,
}

impl Smoother {
    /// The smoothing of `smoothing` (0..1); `by_speed` counts fast samples less.
    pub fn new(smoothing: f32, by_speed: bool) -> Smoother {
        let s = if smoothing.is_finite() { smoothing.clamp(0.0, 1.0) } else { 0.0 };
        let k = s.powf(1.8);
        let window = ((MOST_WINDOW as f32 * k).floor() as usize).clamp(1, MOST_WINDOW);
        Smoother { k, window, by_speed, samples: VecDeque::new(), recent: VecDeque::new(), taken: 0 }
    }

    /// How many samples the window holds.
    pub fn window(&self) -> usize {
        self.window
    }

    /// Whether it changes anything.
    pub fn smooths(&self) -> bool {
        self.k > 0.0 && self.window > 1
    }

    /// The smoothed sample for pen sample `s`: its place and pressure the window's weighted mean,
    /// the rest (tilt, the way the pen leans, time) its own.
    pub fn add(&mut self, s: Sample) -> Sample {
        self.taken = self.taken.saturating_add(1);
        if !self.smooths() {
            self.remember(s);
            return s;
        }
        let weight = match self.samples.back() {
            // the first fills the window
            None => {
                self.samples.extend(std::iter::repeat_n((s, 1.0), MOST_WINDOW.min(self.window)));
                self.remember(s);
                return s;
            }
            Some((last, _)) if self.by_speed => {
                1.0 - 0.95 * (Vec2::new(s.x - last.x, s.y - last.y).length() / FAST_STEP).min(1.0)
            }
            Some(_) => 0.5,
        };
        self.samples.push_back((s, weight));
        while self.samples.len() > self.window {
            self.samples.pop_front();
        }
        // the bell's middle a quarter of the window back and its spread from half the window, both
        // counted in whole samples
        let n = self.samples.len();
        let (middle, half) = ((n / 4) as f32, (n / 2).max(1) as f32);
        let (mut x, mut y, mut p, mut total) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for (j, (q, w)) in self.samples.iter().rev().enumerate() {
            let d = 5.0 * (j as f32 - middle).abs() / half;
            let g = f64::from((-0.5 * d * d).exp() * w);
            x += g * f64::from(q.x);
            y += g * f64::from(q.y);
            p += g * f64::from(q.pressure);
            total += g;
        }
        let out = if total > 0.0 {
            Sample { x: (x / total) as f32, y: (y / total) as f32, pressure: (p / total) as f32, ..s }
        } else {
            s
        };
        self.remember(out);
        out
    }

    fn remember(&mut self, s: Sample) {
        self.recent.push_back(s);
        while self.recent.len() > LOOK_BACK + 1 {
            self.recent.pop_front();
        }
    }

    /// The line's catch-up with the pen at `pen` when the stroke ends, from where the smoothing
    /// reached: a curve leaving along the line's way (bent toward the pen the closer it is, the
    /// more the smoothing), in a third of the window's steps, the pressure easing in; empty when
    /// the line is already there.
    pub fn catch_up(&self, pen: Sample) -> Vec<Sample> {
        self.curve_to(pen, (self.window / 3).max(1))
    }

    /// The line's reach to the pen at `pen` shown while the stroke goes on (never laid): once a
    /// twentieth of the window's samples have come and three smoothed places are known, the end's
    /// curve in a thirtieth of the window's steps (two at least); before then straight to the pen.
    pub fn tail(&self, pen: Sample) -> Vec<Sample> {
        let Some(&from) = self.recent.back() else { return Vec::new() };
        if Vec2::new(pen.x - from.x, pen.y - from.y).length() <= 1e-3 {
            return Vec::new();
        }
        if self.taken >= self.window / 20 && self.recent.len() > 2 {
            self.curve_to(pen, (self.window / 30).max(2))
        } else {
            vec![pen]
        }
    }

    /// From where the smoothing reached to `pen` along the end's curve, in `steps` steps; with
    /// fewer than three smoothed places known, straight to the pen.
    ///
    /// The curve's way is read from the smoothed place two back (`r2`): the line's way now runs
    /// from it, its way before from the oldest place kept to it, and the way to the pen from it.
    /// It leaves toward a point `pull` ahead along the line's way and bends half as far toward it as
    /// a quadratic through that point would: `start (1 - t) + pull t (1 - t) + pen t²`.
    fn curve_to(&self, pen: Sample, steps: usize) -> Vec<Sample> {
        let Some(&from) = self.recent.back() else { return Vec::new() };
        let start = Vec2::new(from.x, from.y);
        let end = Vec2::new(pen.x, pen.y);
        let length = (end - start).length();
        if length.is_nan() || length <= 1e-3 {
            return Vec::new();
        }
        let Some(r2) = self.recent.iter().rev().nth(2).map(|q| Vec2::new(q.x, q.y)) else { return vec![pen] };
        let oldest = self.recent.front().map_or(r2, |q| Vec2::new(q.x, q.y));
        let to_pen = (end - r2).normalized_or(Vec2::ZERO);
        let now = (start - r2).normalized_or(to_pen);
        let over = (r2 - oldest).normalized_or(now);
        let step = start.distance(r2);
        let near = if step > 0.0 { 1.0 - (length / (200.0 * step)).min(1.0) } else { 0.0 };
        let reach = self.k + (1.0 - self.k) * near * (1.0 + over.dot(to_pen)) / 2.0;
        let pull = start + now * (length * reach.clamp(0.0, 1.0));
        (1..=steps)
            .map(|i| {
                let t = i as f32 / steps as f32;
                let at = start * (1.0 - t) + pull * (t * (1.0 - t)) + end * (t * t);
                let pressure = from.pressure + (pen.pressure - from.pressure) * t.powf(1.6);
                Sample { x: at.x, y: at.y, pressure, ..pen }
            })
            .collect()
    }
}

/// How many samples a second the window counts: a pen's, on the tablets the smoothing was made
/// for. Sparser samples (a slower digitizer, or a fast stroke with few samples between events) are
/// filled in to this many first, so the smoothing spans as long and as far as it would with these.
pub const SAMPLE_RATE: f64 = 240.0;
/// The most places one gap is filled with (a tenth of a second's): a longer gap is a resting pen.
const MOST_FILL: usize = 24;

/// Fills the gaps between a pen's samples taken further apart in time than [`SAMPLE_RATE`]'s
/// along a curve through them: each gap a cubic leaving the way the last one arrived and arriving
/// the way a circle through the last three samples would, so a round stroke's sparse samples give
/// a round line, not straight pieces (the stroke's first gap and a corner's are straight). Nothing is held back: each sample comes out as it went in,
/// after the places filled before it. Samples without a time pass as they are.
#[derive(Clone, Debug, Default)]
pub struct GapFiller {
    last: Option<Sample>,
    /// The way of the last gap and the way the line arrived at its end, if bent (unit lengths).
    chord: Option<Vec2>,
    way: Option<Vec2>,
}

impl GapFiller {
    /// The places filled in before `s`, then `s`.
    pub fn add(&mut self, s: Sample) -> Vec<Sample> {
        let Some(last) = self.last.replace(s) else { return vec![s] };
        let gap = Vec2::new(s.x - last.x, s.y - last.y);
        let length = gap.length();
        if length.is_nan() || length <= 1e-3 {
            return vec![s];
        }
        let chord = gap * (1.0 / length);
        // the turn since the last gap: up to a right angle a bend, the curve arriving half of it
        // further round (as on a circle); past it a corner, and the stroke's first gap (its bend
        // not known yet), laid straight
        let turn = self.chord.replace(chord).map(|c| c.cross(chord).atan2(c.dot(chord)));
        let round = |a: f32| {
            let (sin, cos) = a.sin_cos();
            Vec2::new(chord.x * cos - chord.y * sin, chord.x * sin + chord.y * cos)
        };
        let (leave, arrive) = match turn {
            Some(turn) if turn.abs() <= std::f32::consts::FRAC_PI_2 => {
                // leaving the way the last gap arrived; after a straight one, as on the circle
                let leave = self.way.filter(|w| w.dot(chord) > 0.0).unwrap_or_else(|| round(-turn / 2.0));
                (leave, round(turn / 2.0))
            }
            _ => (chord, chord),
        };
        self.way = turn.is_some_and(|t| t.abs() <= std::f32::consts::FRAC_PI_2).then_some(arrive);
        let pieces = match (last.time, s.time) {
            (Some(then), Some(now)) if now > then => {
                ((now - then) * SAMPLE_RATE).round().min(MOST_FILL as f64) as usize
            }
            _ => 1,
        };
        let (from, to) = (Vec2::new(last.x, last.y), Vec2::new(s.x, s.y));
        let (leave, arrive) = (leave * length, arrive * length);
        let mut out: Vec<Sample> = (1..pieces)
            .map(|i| {
                // a cubic Hermite piece: the ends' places and ways
                let u = i as f32 / pieces as f32;
                let (u2, u3) = (u * u, u * u * u);
                let at = from * (2.0 * u3 - 3.0 * u2 + 1.0)
                    + leave * (u3 - 2.0 * u2 + u)
                    + to * (3.0 * u2 - 2.0 * u3)
                    + arrive * (u3 - u2);
                let time = last.time.zip(s.time).map(|(a, b)| a + (b - a) * f64::from(u));
                Sample { x: at.x, y: at.y, time, ..last.lerp(s, u) }
            })
            .collect();
        out.push(s);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_samples_are_filled_in_to_the_pens_rate_along_a_circle_through_them() {
        // a circle of radius 100 round in a second, sampled 60 times a second
        let on = |i: usize, hz: f64| {
            let a = std::f64::consts::TAU * i as f64 / hz;
            Sample { time: Some(i as f64 / hz), ..Sample::new((100.0 * a.cos()) as f32, (100.0 * a.sin()) as f32, 1.0) }
        };
        let mut f = GapFiller::default();
        let all: Vec<Vec<Sample>> = (0..5).map(|i| f.add(on(i, 60.0))).collect();
        // three places filled in each gap, the sample itself last
        assert!(all.iter().skip(1).all(|q| q.len() == 4) && all[4][3] == on(4, 60.0));
        // past the first gap (straight) the places lie on the circle, timed in between
        for (i, q) in all.iter().enumerate().skip(2) {
            for (k, p) in q.iter().enumerate() {
                let r = Vec2::new(p.x, p.y).length();
                assert!((r - 100.0).abs() < 0.01, "{i} {k} {r}");
                let t = p.time.unwrap() - on(i - 1, 60.0).time.unwrap();
                assert!((t - (k + 1) as f64 / 240.0).abs() < 1e-9, "{t}");
            }
        }
        // a pen's own rate, untimed samples and a corner: nothing filled or straight
        let mut f = GapFiller::default();
        assert!((0..5).all(|i| f.add(on(i, 240.0)) == vec![on(i, 240.0)]));
        let mut f = GapFiller::default();
        assert!((0..3).all(|i| f.add(Sample { time: None, ..on(i, 60.0) }).len() == 1));
        let mut f = GapFiller::default();
        let at = |x: f32, y: f32, t: f64| Sample { time: Some(t), ..Sample::new(x, y, 1.0) };
        f.add(at(0.0, 0.0, 0.0));
        f.add(at(60.0, 0.0, 1.0 / 60.0));
        let back = f.add(at(0.0, 10.0, 2.0 / 60.0));
        assert!(back.iter().all(|p| (p.y - p.x / -6.0 - 10.0).abs() < 1e-3), "{back:?}");
    }

    #[test]
    fn the_window_grows_with_the_smoothing_as_measured() {
        let w = |s: f32| Smoother::new(s, true).window();
        assert_eq!((w(0.1), w(0.25), w(0.5), w(0.75), w(1.0)), (15, 82, 287, 595, 1000));
        assert!(!Smoother::new(0.0, true).smooths() && !Smoother::new(0.02, true).smooths());
        // none: samples pass as they are
        let mut s = Smoother::new(0.0, true);
        assert_eq!(s.add(Sample::new(3.0, 4.0, 0.5)), Sample::new(3.0, 4.0, 0.5));
    }

    /// The smoothed places of a pen moving right `step` px a sample, `n` samples.
    fn run(smoothing: f32, by_speed: bool, step: f32, n: usize) -> (Smoother, Vec<Sample>) {
        let mut s = Smoother::new(smoothing, by_speed);
        let out = (0..n).map(|i| s.add(Sample::new(i as f32 * step, 0.0, 1.0))).collect();
        (s, out)
    }

    #[test]
    fn the_line_trails_the_pen_by_a_quarter_of_the_window() {
        // 50 %: a window of 287; once the start's copies have gone by, about 72 samples behind
        let (_, out) = run(0.5, false, 1.0, 1200);
        let lag = 1199.0 - out[1199].x;
        assert!((lag - 71.5).abs() < 0.1, "{lag}");
        // anchored: early on it hardly leaves the start
        assert!(out[30].x < 1.0, "{}", out[30].x);
        // 10 %: 3 samples behind (a whole quarter of the window of 15)
        let (_, out) = run(0.1, false, 1.0, 200);
        assert!((199.0 - out[199].x - 3.0).abs() < 0.1, "{}", out[199].x);
    }

    #[test]
    fn the_bell_sits_a_whole_quarter_of_the_window_back() {
        // 10 %: a window of 15, the bell's middle 3 samples back (not 3.75) and its spread 7 wide:
        // a pen standing at 0 for long, then one sample at each whole place, gives the mean of
        // those places under that bell
        let mut s = Smoother::new(0.1, false);
        for _ in 0..40 {
            s.add(Sample::new(0.0, 0.0, 1.0));
        }
        let mut last = Sample::new(0.0, 0.0, 1.0);
        for i in 1..=20 {
            last = s.add(Sample::new(i as f32, 0.0, 1.0));
        }
        let (mut sum, mut total) = (0.0f64, 0.0f64);
        for j in 0..15 {
            let d = 5.0 * (j as f64 - 3.0).abs() / 7.0;
            let g = (-0.5 * d * d).exp();
            sum += g * (20 - j) as f64;
            total += g;
        }
        assert!((f64::from(last.x) - sum / total).abs() < 1e-3, "{} {}", last.x, sum / total);
    }

    #[test]
    fn fast_samples_count_less_with_adjust_with_speed() {
        // a slow pen then a fast jump: by speed the jump counts a twentieth of a slow sample
        let mut a = Smoother::new(0.25, true);
        let mut b = Smoother::new(0.25, false);
        for i in 0..200 {
            a.add(Sample::new(i as f32 * 0.5, 0.0, 1.0));
            b.add(Sample::new(i as f32 * 0.5, 0.0, 1.0));
        }
        let fa = a.add(Sample::new(200.0, 0.0, 1.0));
        let fb = b.add(Sample::new(200.0, 0.0, 1.0));
        assert!(fa.x < fb.x, "{} {}", fa.x, fb.x);
    }

    #[test]
    fn the_end_catches_up_along_a_curve_with_the_pressure_easing_in() {
        let (s, out) = run(0.5, false, 1.0, 400);
        let last = *out.last().unwrap();
        let pen = Sample { pressure: 0.0, ..Sample::new(399.0, 0.0, 0.0) };
        let tail = s.catch_up(pen);
        // a third of the window's steps, ending on the pen
        assert_eq!(tail.len(), 287 / 3);
        assert_eq!((tail.last().unwrap().x, tail.last().unwrap().pressure), (399.0, 0.0));
        // straight on along a straight line; the pressure eased (t^1.6 a third of the way: 17 %)
        assert!(tail.iter().all(|q| q.y.abs() < 1e-3 && q.x > last.x - 1e-3));
        let third = tail[tail.len() / 3 - 1];
        assert!((third.pressure - (1.0 - (1.0f32 / 3.0).powf(1.6))).abs() < 0.02, "{}", third.pressure);
        // already there: nothing
        assert!(Smoother::new(0.5, false).catch_up(pen).is_empty());
    }

    #[test]
    fn the_shown_reach_to_the_pen_is_straight_at_first_then_the_ends_curve_in_fewer_steps() {
        // 50 %: a window of 287; its twentieth is 14 samples
        let (s, _) = run(0.5, false, 1.0, 13);
        let pen = Sample::new(12.0, 0.0, 1.0);
        assert_eq!(s.tail(pen), vec![pen], "straight to the pen before a twentieth has come");
        let (s, out) = run(0.5, false, 1.0, 400);
        let pen = Sample::new(399.0, 0.0, 1.0);
        let tail = s.tail(pen);
        // a thirtieth of the window's steps (9), on the end's curve, ending on the pen
        assert_eq!(tail.len(), 287 / 30);
        assert_eq!(tail.last().unwrap().x, 399.0);
        let curve = s.catch_up(pen);
        assert!((tail[0].x - curve[curve.len() / 9 - 1].x).abs() < 3.0, "{} {}", tail[0].x, curve[0].x);
        assert!(tail[0].x > out.last().unwrap().x);
        // a tenth: a window of 15, still two steps at least
        let (s, _) = run(0.1, false, 1.0, 100);
        assert_eq!(s.tail(Sample::new(120.0, 0.0, 1.0)).len(), 2);
        // at the pen already: nothing
        let (s, out) = run(0.5, false, 0.0, 50);
        assert!(s.tail(*out.last().unwrap()).is_empty());
    }

    /// The end's curve after a pen running right `step` px a sample at `smoothing`, the pen then
    /// lifted `aside` px off the line's way: the smoother, the curve, and where its rule puts each
    /// of its points (worked out here from the smoothed places).
    fn curve_after(smoothing: f32, step: f32, aside: f32) -> (Smoother, Vec<Sample>, Vec<Vec2>) {
        let (s, out) = run(smoothing, false, step, 400);
        let pen_at = Vec2::new(399.0 * step, aside);
        let curve = s.catch_up(Sample::new(pen_at.x, pen_at.y, 1.0));
        let last = out[399];
        let start = Vec2::new(last.x, last.y);
        let places: Vec<Vec2> = s.recent.iter().map(|q| Vec2::new(q.x, q.y)).collect();
        let r2 = places[places.len() - 3];
        let (now, over, to_pen) = (
            (start - r2).normalized_or(Vec2::ZERO),
            (r2 - places[0]).normalized_or(Vec2::ZERO),
            (pen_at - r2).normalized_or(Vec2::ZERO),
        );
        let length = start.distance(pen_at);
        let near = 1.0 - (length / (200.0 * start.distance(r2))).min(1.0);
        let reach = s.k + (1.0 - s.k) * near * (1.0 + over.dot(to_pen)) / 2.0;
        let pull = start + now * (length * reach);
        let n = curve.len();
        let rule = (1..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                start * (1.0 - t) + pull * (t * (1.0 - t)) + pen_at * (t * t)
            })
            .collect();
        (s, curve, rule)
    }

    #[test]
    fn the_ends_curve_takes_its_way_from_two_places_back_and_bends_half_a_quadratics_way() {
        // slow, middling and fast pens, at 10 %, 50 % and 90 %, the pen lifted off to the side
        for smoothing in [0.1, 0.5, 0.9] {
            for step in [0.5, 2.0, 8.0] {
                let (s, curve, rule) = curve_after(smoothing, step, 40.0);
                assert_eq!(curve.len(), (s.window() / 3).max(1));
                let off = curve.iter().zip(&rule).map(|(q, r)| Vec2::new(q.x, q.y).distance(*r)).fold(0.0f32, f32::max);
                // how far the curve swings past the straight way to the pen, ahead along the line
                let ahead = curve.iter().map(|q| q.x - 399.0 * step).fold(0.0f32, f32::max);
                println!(
                    "{smoothing} at {step} px a sample: {} steps, {ahead:.2} px past the pen's x, {off:.4} px off the rule",
                    curve.len()
                );
                assert!(off < 1e-3, "{smoothing} {step}: {off} px off the rule");
            }
        }
    }

    #[test]
    fn a_stroke_of_fewer_than_three_smoothed_places_ends_straight_on_the_pen() {
        let mut s = Smoother::new(0.5, false);
        s.add(Sample::new(0.0, 0.0, 1.0));
        s.add(Sample::new(1.0, 0.0, 1.0));
        let pen = Sample::new(30.0, 20.0, 0.4);
        assert_eq!(s.catch_up(pen), vec![pen]);
        assert_eq!(s.tail(pen), vec![pen]);
        // the third place known: a curve
        s.add(Sample::new(2.0, 0.0, 1.0));
        assert_eq!(s.catch_up(pen).len(), s.window() / 3);
    }
}
