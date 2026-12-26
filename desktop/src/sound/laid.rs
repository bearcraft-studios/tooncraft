//! Sound handed over a piece at a time, each with the time it is to be heard (as a Mac's reader
//! gives it), laid one after the other into one run: the time before the first is silence, what
//! comes before the start (an encoder's own filling) is left out, and gaps stay gaps.

use tooncraft_core::SoundSamples;

/// How far off a piece's time may be from where the one before ended and still follow it at once,
/// seconds: times come rounded.
const LOOSE: f64 = 0.005;
/// The longest silence put in, seconds: a time further on is wrong.
const MOST: f64 = 600.0;

#[derive(Default)]
pub struct Laid {
    parts: Vec<SoundSamples>,
    /// When the last part starts, seconds.
    from: f64,
}

impl Laid {
    /// The next piece: 16-bit samples of `channels` at `rate`, heard from `at` seconds on.
    pub fn put(&mut self, at: f64, rate: u32, channels: u16, samples: &[u8]) {
        let frame = 2 * usize::from(channels.max(1));
        let (hz, first) = (f64::from(rate.max(1)), self.parts.is_empty());
        if self.parts.last().is_none_or(|p| (p.rate, p.channels) != (rate, channels)) {
            self.from += self.parts.last().map_or(0.0, seconds);
            self.parts.push(SoundSamples { rate, channels, samples: Vec::new() });
        }
        let Some(part) = self.parts.last_mut() else { return };
        let have = (part.samples.len() / frame) as f64;
        let off = if at.is_finite() { ((at - self.from) * hz).round() - have } else { 0.0 };
        let loose = if first { 0.0 } else { LOOSE * hz };
        let mut samples = samples;
        if off > loose && off <= MOST * hz {
            part.samples.resize(part.samples.len() + off as usize * frame, 0);
        } else if off < -loose {
            samples = samples.get(-off as usize * frame..).unwrap_or_default();
        }
        part.samples.extend_from_slice(samples);
    }

    /// All of it; none where there was none.
    pub fn whole(self) -> Option<SoundSamples> {
        SoundSamples::joined(self.parts).filter(|s| !s.samples.is_empty())
    }
}

fn seconds(p: &SoundSamples) -> f64 {
    let frame = 2 * usize::from(p.channels.max(1));
    (p.samples.len() / frame) as f64 / f64::from(p.rate.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` frames of mono, each `level`.
    fn piece(n: usize, level: i16) -> Vec<u8> {
        level.to_le_bytes().repeat(n)
    }

    /// The runs of like samples in what `pieces` (each its time, frames and level) make at 1000 Hz.
    fn runs(pieces: &[(f64, usize, i16)]) -> Vec<(i16, usize)> {
        let mut laid = Laid::default();
        for (at, n, level) in pieces {
            laid.put(*at, 1000, 1, &piece(*n, *level));
        }
        let whole = laid.whole().unwrap();
        let mut out: Vec<(i16, usize)> = Vec::new();
        for s in whole.samples.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)) {
            match out.last_mut() {
                Some((level, n)) if *level == s => *n += 1,
                _ => out.push((s, 1)),
            }
        }
        out
    }

    #[test]
    fn pieces_go_where_they_are_heard() {
        // one after the other, their times a little rounded
        assert_eq!(runs(&[(0.0, 100, 1), (0.1004, 100, 2), (0.198, 100, 3)]), [(1, 100), (2, 100), (3, 100)]);
        // a sound that starts late, and one with a gap
        assert_eq!(runs(&[(0.4, 100, 1)]), [(0, 400), (1, 100)]);
        assert_eq!(runs(&[(0.0, 100, 1), (0.2, 100, 2)]), [(1, 100), (0, 100), (2, 100)]);
        // an encoder's filling before the start, part of a piece or all of it
        assert_eq!(runs(&[(-0.03, 100, 1), (0.07, 10, 2)]), [(1, 70), (2, 10)]);
        assert_eq!(runs(&[(-0.2, 100, 1), (-0.1, 100, 2), (0.0, 10, 3)]), [(3, 10)]);
        // a piece over the one before
        assert_eq!(runs(&[(0.0, 100, 1), (0.05, 100, 2)]), [(1, 100), (2, 50)]);
        // no time, or one that can't be: put on at once
        assert_eq!(runs(&[(0.0, 10, 1), (f64::NAN, 10, 2), (1e9, 10, 3)]), [(1, 10), (2, 10), (3, 10)]);
    }

    #[test]
    fn a_sound_whose_rate_shows_only_once_it_has_begun_is_one_sound() {
        let mut laid = Laid::default();
        laid.put(0.0, 48_000, 2, &[1, 0, 1, 0].repeat(480));
        for i in 0..10 {
            laid.put(0.01 + f64::from(i) * 0.1, 24_000, 1, &piece(2400, 5));
        }
        let whole = laid.whole().unwrap();
        assert_eq!((whole.rate, whole.channels), (24_000, 1));
        assert_eq!(whole.samples.len() / 2, 240 + 24_000);
        assert!(Laid::default().whole().is_none());
    }
}
