//! The render threads' turns at the window (Android): each window attached starts a turn, and a
//! render thread draws only while its turn is the current one. Letting go of the window ends the
//! turn and waits for its thread a bounded time, so the interface's thread never waits long on a
//! slow frame: a thread still finishing one is left to end on its own, drawing nothing more, and
//! what it set up for the whole app (the effects' work on its GPU) stays as a newer thread set it.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

/// The longest letting go of the window waits for its render thread to finish the frame it is on
/// (far longer than a frame takes, far shorter than the system's patience with the interface).
pub(crate) const LET_GO_WAIT: Duration = Duration::from_secs(1);

/// Whether the render thread of `turn` is to stop: the window let go of, or another attached.
pub(crate) fn turn_over(st: &crate::State, turn: u64) -> bool {
    st.render_turn != turn
}

/// How often in a row a render thread that fell over starts again, and what is waited before.
const STARTS_AGAIN: u32 = 5;
const START_WAIT: Duration = Duration::from_millis(100);

/// Runs `run`, again after it panicked while its turn isn't `over` ([`STARTS_AGAIN`] times at most).
pub(crate) fn run_again_if_it_falls_over(over: impl Fn() -> bool, mut run: impl FnMut()) {
    for again in 0..=STARTS_AGAIN {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut run)).is_ok() || over() {
            return;
        }
        if again == STARTS_AGAIN {
            log::error!("the canvas's thread fell over {} times: left until the window is made again", again + 1);
            return;
        }
        log::error!("the canvas's thread fell over: started again ({} of {STARTS_AGAIN})", again + 1);
        std::thread::sleep(START_WAIT);
    }
}

/// A render thread, and what tells when it has ended: the sender it holds is let go of as it ends.
pub(crate) struct RenderThread {
    pub(crate) handle: JoinHandle<()>,
    pub(crate) ended: Receiver<()>,
}

impl RenderThread {
    /// Waits up to `limit` for the thread to end, then joins it; whether it ended in time (one that
    /// didn't is left to end on its own).
    pub(crate) fn join_within(self, limit: Duration) -> bool {
        match self.ended.recv_timeout(limit) {
            Err(RecvTimeoutError::Timeout) => false,
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                let _ = self.handle.join();
                true
            }
        }
    }
}

/// Which render thread (by its turn) holds something set up for the whole app.
#[derive(Debug)]
pub(crate) struct Holder(Mutex<Option<u64>>);

impl Holder {
    /// Held by no thread.
    pub(crate) const fn new() -> Holder {
        Holder(Mutex::new(None))
    }

    /// `set` done for the thread of `turn`, which holds it from now on, unless a newer thread (of a
    /// later turn) holds it (whether it was).
    pub(crate) fn take(&self, turn: u64, set: impl FnOnce()) -> bool {
        let mut held = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if held.is_some_and(|t| t > turn) {
            return false;
        }
        set();
        *held = Some(turn);
        true
    }

    /// `unset` done for the thread of `turn` unless a newer one has taken it since (whether it was).
    pub(crate) fn give_back(&self, turn: u64, unset: impl FnOnce()) -> bool {
        let mut held = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if held.is_some_and(|t| t != turn) {
            return false;
        }
        unset();
        *held = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn spawned(work: Duration) -> RenderThread {
        let (tx, ended) = std::sync::mpsc::channel::<()>();
        let handle = std::thread::spawn(move || {
            let _ended = tx;
            std::thread::sleep(work);
        });
        RenderThread { handle, ended }
    }

    /// A render thread that falls over starts again on the same window, not for ever, and not once
    /// its window has gone.
    #[test]
    fn a_render_thread_that_falls_over_starts_again() {
        let runs = std::cell::Cell::new(0);
        let fall_until = |n: u32| {
            runs.set(runs.get() + 1);
            if runs.get() < n {
                std::panic::resume_unwind(Box::new("a frame that fell over"));
            }
        };
        run_again_if_it_falls_over(|| false, || fall_until(3));
        assert_eq!(runs.take(), 3);
        run_again_if_it_falls_over(|| false, || fall_until(u32::MAX));
        assert_eq!(runs.take(), STARTS_AGAIN + 1);
        run_again_if_it_falls_over(|| true, || fall_until(u32::MAX));
        assert_eq!(runs.take(), 1);
    }

    /// Letting go of the window waits for a thread on a quick frame to end, but no longer than its
    /// limit for one on a slow frame (which is left to end on its own), and one that ended by
    /// panicking counts as ended.
    #[test]
    fn letting_go_waits_a_bounded_time() {
        let start = Instant::now();
        assert!(spawned(Duration::from_millis(20)).join_within(Duration::from_secs(5)));
        let quick = start.elapsed();
        assert!(quick >= Duration::from_millis(20) && quick < Duration::from_secs(4), "{quick:?}");

        let start = Instant::now();
        assert!(!spawned(Duration::from_secs(3)).join_within(Duration::from_millis(100)));
        let slow = start.elapsed();
        println!("a quick frame waited for {quick:?}; a slow one let go of after {slow:?}");
        assert!(slow >= Duration::from_millis(100) && slow < Duration::from_secs(2), "{slow:?}");

        let (tx, ended) = std::sync::mpsc::channel::<()>();
        let handle = std::thread::spawn(move || {
            let _ended = tx;
            std::panic::resume_unwind(Box::new("a frame that fell over"));
        });
        assert!(RenderThread { handle, ended }.join_within(Duration::from_secs(5)));
    }

    /// Letting go of the window waits its whole limit, a second, for a render thread on a frame
    /// far slower than that, and no longer.
    #[test]
    fn letting_go_waits_a_second_at_most_for_a_slow_frame() {
        assert_eq!(LET_GO_WAIT, Duration::from_secs(1));
        let start = Instant::now();
        assert!(!spawned(Duration::from_secs(4)).join_within(LET_GO_WAIT));
        let waited = start.elapsed();
        println!("a frame of 4 s let go of after {waited:?}");
        assert!(waited >= LET_GO_WAIT && waited < LET_GO_WAIT + Duration::from_millis(800), "{waited:?}");
    }

    /// A render thread left to end on its own gives back what it set up only while no newer thread
    /// has taken it: the newer thread's stays.
    #[test]
    fn an_older_thread_leaves_a_newer_ones_set_up() {
        let holder = Holder::new();
        let set = std::cell::Cell::new(0);
        assert!(holder.take(1, || set.set(1)));
        assert!(holder.take(2, || set.set(2)));
        // the older thread, late to make its device, takes nothing from the newer one
        assert!(!holder.take(1, || set.set(1)));
        assert!(!holder.give_back(1, || set.set(0)));
        assert_eq!(set.get(), 2);
        assert!(holder.give_back(2, || set.set(0)));
        assert_eq!(set.get(), 0);
        // nothing held: giving back does what it says (and again)
        assert!(holder.give_back(3, || set.set(-1)));
        assert_eq!(set.get(), -1);
    }
}
