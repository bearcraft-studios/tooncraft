//! The smudge on a mesh: its points pushed along the way a round brush goes ([`Push`]).
//!
//! The brush's way is cut into short steps. In each, a point under the brush moves along with it: at
//! its middle by [`PUSH_GAIN`] of the way the brush goes at full strength (as Liquify's Push carries a
//! picture), less and less toward its edge (a smooth step), by the strength and the pen's pressure.
//! So every point falls behind in the end, after up to some two and a half times the brush's radius,
//! those passed over alike moved alike: they keep their order, where a brush that held on to the
//! points at its middle would sweep them up into a heap.
//!
//! No step turns a triangle inside out or squeezes it under a tenth of the size it has at rest
//! (or under what it has already): the points that would are held back, and the brush slides past
//! them.

use crate::geom::Vec2;
use crate::liquify::PUSH_GAIN;

/// The brush's sizes (canvas pixels across), and the size and strength it starts at.
pub const MIN_SIZE: f32 = 10.0;
pub const MAX_SIZE: f32 = 1000.0;
pub const DEFAULT_SIZE: f32 = 200.0;
pub const DEFAULT_STRENGTH: f32 = 1.0;

/// The way is cut into steps this share of the brush's radius long, at most this many at once.
const STEP: f32 = 0.2;
const MOST_STEPS: f32 = 256.0;
/// A triangle is squeezed no smaller than this share of its size at rest.
const SQUEEZED: f32 = 0.1;

/// How strongly the brush pushes at `share` of its radius from its middle: all in the middle,
/// falling smoothly to nothing at its edge.
pub fn falloff(share: f32) -> f32 {
    let g = (1.0 - share).clamp(0.0, 1.0);
    g * g * (3.0 - 2.0 * g)
}

/// A brush at work on a mesh: the points where they are now, and the triangles between them.
#[derive(Clone, Debug)]
pub struct Push {
    points: Vec<Vec2>,
    triangles: Vec<[usize; 3]>,
    /// Twice the size each triangle keeps at least.
    least: Vec<f32>,
    radius: f32,
    strength: f32,
}

impl Push {
    /// A brush `size` across at `strength` (0..1) over `points`, between which `triangles` lie;
    /// `rest` where the points rest (in the same space).
    pub fn new(points: Vec<Vec2>, rest: &[Vec2], triangles: Vec<[usize; 3]>, size: f32, strength: f32) -> Push {
        let least = triangles.iter().map(|t| doubled(rest, *t).abs() * SQUEEZED).collect();
        let sane = |v: f32, most: f32| if v.is_finite() { v.clamp(0.0, most) } else { 0.0 };
        Push { points, triangles, least, radius: sane(size, 1.0e6) / 2.0, strength: sane(strength, 1.0) }
    }

    /// Where the points are now.
    pub fn points(&self) -> &[Vec2] {
        &self.points
    }

    /// The brush goes from `from` to `to`, the pen's pressure (0..1) `pressure` at either end. The
    /// numbers of the points it moved, rising.
    pub fn go(&mut self, from: Vec2, to: Vec2, pressure: (f32, f32)) -> Vec<usize> {
        let way = to - from;
        let length = way.length();
        if !(from.is_finite() && length.is_finite() && length > 0.0 && self.radius > 0.0) {
            return Vec::new();
        }
        let steps = (length / (self.radius * STEP)).ceil().clamp(1.0, MOST_STEPS);
        let mut moved = vec![false; self.points.len()];
        for k in 0..steps as usize {
            let t = k as f32 / steps;
            let p = pressure.0 + (pressure.1 - pressure.0) * (t + 0.5 / steps);
            let weight = PUSH_GAIN * self.strength * if p.is_finite() { p.clamp(0.0, 1.0) } else { 1.0 };
            self.step(from + way * t, way * (1.0 / steps), weight, &mut moved);
        }
        moved.iter().enumerate().filter(|(_, m)| **m).map(|(i, _)| i).collect()
    }

    /// One step `by` from `at`.
    fn step(&mut self, at: Vec2, by: Vec2, weight: f32, moved: &mut [bool]) {
        // how far each point under the brush goes, as a share of the step
        let mut go: Vec<f32> = self.points.iter().map(|p| weight * falloff(p.distance(at) / self.radius)).collect();
        if go.iter().all(|g| *g <= 0.0) {
            return;
        }
        let mut after = self.points.clone();
        // points whose triangles would turn over are held back by half, at last wholly
        for round in 0..64 {
            for ((a, p), g) in after.iter_mut().zip(&self.points).zip(&go) {
                *a = *p + by * *g;
            }
            let mut held = false;
            for (t, least) in self.triangles.iter().zip(&self.least) {
                if t.iter().all(|&i| go.get(i).is_none_or(|g| *g <= 0.0)) {
                    continue;
                }
                let (was, now) = (doubled(&self.points, *t), doubled(&after, *t));
                // (a thousandth let go: carried along whole, it measures a little more or less)
                if was == 0.0 || now * was.signum() >= least.min(was.abs() * 0.999) {
                    continue;
                }
                held = true;
                for &i in t {
                    if let Some(g) = go.get_mut(i) {
                        *g = if round < 4 { *g * 0.5 } else { 0.0 };
                    }
                }
            }
            if !held {
                for ((m, a), p) in moved.iter_mut().zip(&after).zip(&self.points) {
                    *m |= a != p;
                }
                self.points = after;
                return;
            }
        }
    }
}

/// Twice the size of triangle `t` of `points`, by which way round it goes.
fn doubled(points: &[Vec2], t: [usize; 3]) -> f32 {
    let [a, b, c] = t.map(|i| points.get(i).copied().unwrap_or(Vec2::ZERO));
    (b - a).cross(c - a)
}

#[cfg(test)]
mod tests;
