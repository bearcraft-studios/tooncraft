//! The picture showing at a time, from a decoder that only gives pictures one after the other from
//! a time on (the Mac's): read on while the pictures asked for follow each other, started again
//! where they don't.

/// What gives a movie's pictures in order.
pub trait Source {
    type Picture;
    /// Starts giving the pictures from `seconds` on (from the one showing then, or from the next
    /// one where the decoder leaves that out); none where it can't be read.
    fn start(&mut self, seconds: f64) -> Option<()>;
    /// The next picture and when it starts showing; none after the last. An error where reading
    /// broke off (the system took the decoder away, or a damaged part).
    fn next(&mut self) -> Result<Option<(f64, Self::Picture)>, ()>;
}

/// How far ahead of the last picture one is still read on to, seconds: further is started anew.
const AHEAD: f64 = 1.0;
/// How much later than asked a picture may start and still be the one showing, seconds: times come
/// rounded to the movie's own units (hundredths of a second in some).
pub const ROUNDED: f64 = 0.001;
/// How far before the time asked for reading starts: a picture and a half, then ever further where
/// what it gives first is later still (one picture may stand for many seconds, a still or a screen
/// recording), then from the movie's start.
const BACK: [f64; 3] = [1.0, 5.0, 30.0];
/// How often reading may break off before the movie counts as ended there.
const BREAKS: u32 = 3;

pub struct Follow<S: Source> {
    source: S,
    fps: f64,
    now: Option<(f64, S::Picture)>,
    next: Option<(f64, S::Picture)>,
    ended: bool,
    /// Whether the picture read last is the movie's first: it stands till it starts, too.
    first: bool,
    /// To be started again: reading broke off after the last picture.
    broken: bool,
    breaks: u32,
    /// How often it was started.
    pub started: u32,
}

impl<S: Source> Follow<S> {
    pub fn new(source: S, fps: f64) -> Follow<S> {
        let fps = if fps.is_finite() && fps > 0.0 { fps } else { 30.0 };
        Follow { source, fps, now: None, next: None, ended: false, first: false, broken: false, breaks: 0, started: 0 }
    }

    /// What it reads.
    pub fn source(&self) -> &S {
        &self.source
    }

    fn start(&mut self, seconds: f64) -> Option<()> {
        (self.now, self.next, self.ended, self.broken) = (None, None, false, false);
        self.started += 1;
        self.source.start(seconds)?;
        self.now = self.read();
        self.next = self.read();
        self.first = seconds <= 0.0;
        self.now.is_some().then_some(())
    }

    fn read(&mut self) -> Option<(f64, S::Picture)> {
        if self.ended {
            return None;
        }
        let got = self.source.next().unwrap_or_else(|()| {
            self.breaks += 1;
            self.broken = self.breaks < BREAKS;
            None
        });
        self.ended = got.is_none();
        got
    }

    /// Whether the picture read last is at or before `at`, and so near that reading on finds the one
    /// showing then.
    fn reads_on_to(&self, at: f64) -> bool {
        let Some((from, _)) = &self.now else { return false };
        let shows = self.next.as_ref().is_some_and(|(next, _)| *next > at);
        (*from <= at || self.first) && (shows || (!self.broken && (self.ended || at - from < AHEAD)))
    }

    /// The picture showing `seconds` in: the first where the movie's pictures start later, the last
    /// past its end.
    pub fn picture(&mut self, seconds: f64) -> Option<&S::Picture> {
        let at = seconds.max(0.0) + ROUNDED;
        if !self.reads_on_to(at) {
            let mut starts = std::iter::once(1.5 / self.fps).chain(BACK).map(|b| at - b).take_while(|t| *t > 0.0);
            loop {
                let from = starts.next();
                let got = self.start(from.unwrap_or(0.0));
                // (past the end there may be nothing from there on: the last picture is before)
                let found = got.is_some() && self.now.as_ref().is_some_and(|(t, _)| *t <= at);
                if found || from.is_none() {
                    break;
                }
            }
        }
        while self.next.as_ref().is_some_and(|(t, _)| *t <= at) {
            (self.now, self.first) = (self.next.take(), false);
            self.next = self.read();
        }
        self.now.as_ref().map(|(_, p)| p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pictures at `times`, each its number; those showing at the start asked for left out where
    /// `late` is set, and reading breaking off once before the one `breaks` names.
    #[derive(Default)]
    struct Fake {
        times: Vec<f64>,
        at: usize,
        late: bool,
        breaks: Option<usize>,
        always: bool,
        given: usize,
    }

    impl Source for Fake {
        type Picture = usize;
        fn start(&mut self, seconds: f64) -> Option<()> {
            let after = self.times.partition_point(|t| *t < seconds);
            let on = self.times.get(after).is_some_and(|t| *t == seconds);
            self.at = if self.late || on { after } else { after.saturating_sub(1) };
            Some(())
        }
        fn next(&mut self) -> Result<Option<(f64, usize)>, ()> {
            if self.breaks == Some(self.at) {
                if !self.always {
                    self.breaks = None;
                }
                return Err(());
            }
            let n = self.at;
            self.at += 1;
            self.given += 1;
            Ok(self.times.get(n).map(|t| (*t, n)))
        }
    }

    fn even(n: usize, fps: f64) -> Vec<f64> {
        // (in 600ths of a second, as movies count)
        (0..n).map(|i| (i as f64 / fps * 600.0).round() / 600.0).collect()
    }

    #[test]
    fn pictures_that_follow_each_other_are_read_once_each() {
        for late in [false, true] {
            for fps in [23.976, 24.0, 29.97, 30.0, 60.0] {
                let mut f = Follow::new(Fake { times: even(200, fps), late, ..Fake::default() }, fps);
                for i in 0..200usize {
                    assert_eq!(f.picture(i as f64 / fps), Some(&i), "{fps} fps, late {late}");
                }
                assert_eq!(f.started, 1);
                assert!(f.source().given <= 201);
                // a picture asked for again, and one a little on: no new start
                assert_eq!(f.picture(199.0 / fps), Some(&199));
                assert_eq!(f.started, 1);
            }
        }
    }

    #[test]
    fn going_back_or_far_on_finds_the_picture_showing() {
        for late in [false, true] {
            let mut f = Follow::new(Fake { times: even(3000, 24.0), late, ..Fake::default() }, 24.0);
            for i in [0usize, 2400, 10, 11, 30, 2999, 5, 0, 1] {
                assert_eq!(f.picture((i as f64 + 0.5) / 24.0), Some(&i), "late {late}");
            }
            // 0, 2400, 10, 2999, 5, 0: one start each (11, 30 and 1 are read on to)
            assert_eq!(f.started, 6, "late {late}");
        }
    }

    #[test]
    fn a_picture_that_stands_long_is_found_from_within_it() {
        // a still for 20 s, one for 90 s, then moving pictures
        let mut times = vec![0.5, 1.0, 21.0];
        times.extend((0..30).map(|i| 111.0 + f64::from(i) / 30.0));
        for late in [false, true] {
            let new = || Follow::new(Fake { times: times.clone(), late, ..Fake::default() }, 30.0);
            for (at, n) in [(0.0, 0), (0.7, 0), (1.0, 1), (15.0, 1), (20.99, 1), (60.0, 2), (110.9, 2), (111.0, 3)] {
                assert_eq!(new().picture(at), Some(&n), "{at} s, late {late}");
            }
            // and played on through them: it is known how long each stands
            let mut f = new();
            for i in 0..100 {
                let at = 1.0 + f64::from(i) * 0.2;
                assert_eq!(f.picture(at), Some(&if at < 20.99 { 1 } else { 2 }), "{at}");
            }
            assert_eq!(f.started, 1);
        }
    }

    #[test]
    fn the_first_picture_stands_till_it_starts_without_reading_anew() {
        // pictures from the third second on, played from the start, then asked for from the start again
        let times: Vec<f64> = (0..48).map(|i| 3.0 + f64::from(i) / 24.0).collect();
        for late in [false, true] {
            let mut f = Follow::new(Fake { times: times.clone(), late, ..Fake::default() }, 24.0);
            for i in 0..120usize {
                assert_eq!(f.picture(i as f64 / 24.0), Some(&i.saturating_sub(72)), "{i}, late {late}");
            }
            assert_eq!(f.started, 1, "late {late}");
            assert_eq!(f.picture(0.0), Some(&0));
            assert_eq!(f.picture(2.9), Some(&0));
            assert_eq!(f.started, 2, "late {late}");
        }
    }

    #[test]
    fn past_the_end_the_last_picture_stays() {
        for late in [false, true] {
            let mut f = Follow::new(Fake { times: even(48, 24.0), late, ..Fake::default() }, 24.0);
            assert_eq!(f.picture(2.4), Some(&47), "late {late}");
            let started = f.started;
            assert_eq!(f.picture(9.0), Some(&47));
            assert_eq!(f.started, started);
            assert_eq!(f.picture(0.0), Some(&0));
        }
        assert_eq!(Follow::new(Fake::default(), 24.0).picture(0.0), None);
        assert_eq!(Follow::new(Fake::default(), 0.0).picture(3.0), None);
    }

    #[test]
    fn reading_that_breaks_off_starts_again_and_a_damaged_part_ends_it() {
        // the system took the decoder away once, before picture 10
        let once = Fake { times: even(48, 24.0), breaks: Some(10), ..Fake::default() };
        let mut f = Follow::new(once, 24.0);
        for i in 0..48usize {
            assert_eq!(f.picture(i as f64 / 24.0), Some(&i));
        }
        assert_eq!(f.started, 2);
        // one that can't be read past there: its last good picture stays, without starting for ever
        let damaged = Fake { times: even(48, 24.0), breaks: Some(10), always: true, ..Fake::default() };
        let mut f = Follow::new(damaged, 24.0);
        for i in 0..40usize {
            assert_eq!(f.picture(i as f64 / 24.0), Some(&i.min(9)));
        }
        assert!(f.started < 12, "{}", f.started);
    }
}
