//! When a frame handed over shows on the screen, as far as the screen's refreshes tell it, for a
//! stroke's line in the log (see [`super::stroke_lag`]). The compositor takes a frame at its first
//! latch after the frame is handed over, and the refresh showing what a latch took comes a while
//! after it. Where the system tells both (Android 13 and later: its choreographer's frame
//! timelines, see `crate::window`), the frame's showing is worked out from them. It is an estimate
//! (a frame whose GPU work isn't done by that latch shows a refresh later), and the line says so.
//! Elsewhere (the desktop, older Android) nothing is told, and the line says that.
// (the refreshes are told on Android alone: elsewhere only the tests work a showing out)
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::time::{Duration, Instant};

/// The shortest and the longest time between refreshes believed (400 Hz, 10 Hz).
const SHORTEST_REFRESH: Duration = Duration::from_micros(2500);
const LONGEST_REFRESH: Duration = Duration::from_millis(100);

/// Refreshes told longer ago than this many no longer hold (the screen's rate may have changed).
const STALE_REFRESHES: u32 = 3;

/// The screen's refreshes as last told: a latch of the compositor's, the time between latches,
/// and when they were told.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Timeline {
    pub(crate) latch: Instant,
    pub(crate) period: Duration,
    pub(crate) told: Instant,
}

impl Timeline {
    /// Whether it still holds at `now`: told within the last few refreshes, at a believable rate.
    pub(crate) fn fresh(&self, now: Instant) -> bool {
        (SHORTEST_REFRESH..=LONGEST_REFRESH).contains(&self.period)
            && now.saturating_duration_since(self.told) <= self.period * STALE_REFRESHES
    }

    /// The first latch at `at` or after it.
    pub(crate) fn latch_from(&self, at: Instant) -> Instant {
        let period = self.period.as_nanos().max(1);
        if at >= self.latch {
            let after = (at - self.latch).as_nanos().div_ceil(period) * period;
            self.latch.checked_add(nanos(after)).unwrap_or(at)
        } else {
            let before = (self.latch - at).as_nanos() / period * period;
            self.latch.checked_sub(nanos(before)).unwrap_or(at)
        }
    }
}

fn nanos(n: u128) -> Duration {
    Duration::from_nanos(u64::try_from(n).unwrap_or(u64::MAX))
}

/// When a frame shows on the screen (the session's clock, seconds), and whether the system told
/// it (else it is the estimate of [`estimate`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OnScreen {
    pub(crate) at: f64,
    pub(crate) told: bool,
}

/// When a frame handed over at `handed` shows on the screen, on the session's clock (which began
/// at `clock`): at the refresh `shows_after` the compositor's first latch at or after `handed`, on
/// the `timeline` told while it holds. None where either isn't told.
pub(crate) fn estimate(
    timeline: Option<Timeline>,
    handed: Instant,
    shows_after: Option<Duration>,
    clock: Instant,
) -> Option<OnScreen> {
    let timeline = timeline.filter(|t| t.fresh(handed))?;
    let at = timeline.latch_from(handed).checked_add(shows_after?)?;
    Some(OnScreen { at: at.saturating_duration_since(clock).as_secs_f64(), told: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame shows on the screen at the refresh after the compositor's first latch at or after
    /// its handing over (estimated), on the session's clock; not known without the refreshes told,
    /// with refreshes told too long ago or at an unbelievable rate, or without how long after a
    /// latch its refresh comes.
    #[test]
    fn a_frame_shows_on_the_screen_a_refresh_after_its_latch() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let timeline = Timeline { latch: t0 + ms(5), period: ms(10), told: t0 };
        let after = Some(ms(12));
        let shows = |handed: u64| estimate(Some(timeline), t0 + ms(handed), after, t0).map(|o| o.at);
        let close = |got: Option<f64>, want: f64| got.is_some_and(|g| (g - want).abs() < 1e-6);
        // handed over at 7 ms: the latch at 15, shown at 27
        assert!(close(shows(7), 0.027), "{:?}", shows(7));
        // exactly at a latch: that one
        assert!(close(shows(15), 0.027), "{:?}", shows(15));
        // before the latch told: the one before it there
        assert!(close(shows(4), 0.017), "{:?}", shows(4));
        // (on the session's clock, which began 1 ms before)
        let earlier = estimate(Some(timeline), t0 + ms(7), after, t0 - ms(1)).map(|o| o.at);
        assert!(close(earlier, 0.028), "{earlier:?}");
        assert!(estimate(Some(timeline), t0 + ms(7), after, t0).is_some_and(|o| !o.told), "estimated");
        assert_eq!(estimate(None, t0, after, t0), None);
        assert_eq!(estimate(Some(timeline), t0, None, t0), None);
        // told four refreshes ago: no longer believed; nor a refresh of half a second
        assert_eq!(estimate(Some(timeline), t0 + ms(41), after, t0), None);
        let slow = Timeline { period: ms(500), ..timeline };
        assert_eq!(estimate(Some(slow), t0 + ms(7), after, t0), None);
    }
}
