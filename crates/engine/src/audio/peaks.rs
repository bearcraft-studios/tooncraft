//! A sound's loudness summary, for drawing its waveform: the lowest and highest sample (of any
//! channel) in each run of [`BUCKET`] frames, gathered again into as many columns as a cell has
//! room for.

use super::{Pcm, from_i16};

/// Frames a bucket of the summary covers.
pub const BUCKET: usize = 256;

/// The lowest and highest sample of each bucket of a sound, in order.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Peaks {
    /// The sound's frames a second.
    pub rate: u32,
    pub buckets: Vec<(i16, i16)>,
}

impl Peaks {
    /// The summary of `pcm`.
    pub fn of(pcm: &Pcm) -> Peaks {
        let c = usize::from(pcm.channels.max(1));
        let buckets = pcm
            .samples
            .chunks(BUCKET * c)
            .map(|run| {
                let lo = run.iter().copied().min().unwrap_or(0);
                let hi = run.iter().copied().max().unwrap_or(0);
                (lo, hi)
            })
            .collect();
        Peaks { rate: pcm.rate.max(1), buckets }
    }

    /// How long the sound lasts, seconds (to the end of its last bucket).
    pub fn seconds(&self) -> f64 {
        (self.buckets.len() * BUCKET) as f64 / f64::from(self.rate.max(1))
    }

    /// The lowest and highest sample (−1..1) in each of `columns` even stretches of the sound from
    /// `from` to `to` seconds; nothing (0, 0) where the sound isn't.
    pub fn columns(&self, from: f64, to: f64, columns: usize) -> Vec<(f32, f32)> {
        self.columns_in(from, to, columns, 0..columns)
    }

    /// Those of [`Peaks::columns`]' `columns` columns in `shown` alone, the rest not worked out: the
    /// part of a long sound's cell on the screen.
    pub fn columns_in(&self, from: f64, to: f64, columns: usize, shown: std::ops::Range<usize>) -> Vec<(f32, f32)> {
        let shown = shown.start.min(columns)..shown.end.min(columns);
        if !from.is_finite() || !to.is_finite() || to <= from {
            return vec![(0.0, 0.0); shown.len()];
        }
        let per_second = f64::from(self.rate.max(1)) / BUCKET as f64;
        let step = (to - from) / columns as f64;
        shown
            .map(|i| {
                let a = (from + step * i as f64) * per_second;
                let b = (from + step * (i + 1) as f64) * per_second;
                // at least the bucket the stretch starts in
                let (first, last) = (a.floor().max(0.0), b.ceil().max(a.floor() + 1.0));
                if first >= self.buckets.len() as f64 || last <= 0.0 {
                    return (0.0, 0.0);
                }
                let (first, last) = (first as usize, (last as usize).min(self.buckets.len()));
                let run = self.buckets.get(first..last).unwrap_or_default();
                let lo = run.iter().map(|b| b.0).min().unwrap_or(0);
                let hi = run.iter().map(|b| b.1).max().unwrap_or(0);
                (from_i16(lo), from_i16(hi))
            })
            .collect()
    }
}
