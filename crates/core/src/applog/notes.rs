//! Notes: the log's lines of what happens often (each stroke, odd input from the pointers, what the
//! interface opens and closes, slow frames), so that a log someone shares says what they were
//! doing, without a long session's log growing past reading.
//!
//! Each kind of note is bounded by its [`Limit`]: its first lines are told in full, then a line now
//! and then (one each `every`, with a few saved up over a quiet while for the next burst); a line
//! told after some were left out says how many. A whole run tells at most [`RUN_MOST`] notes, the
//! last of them saying so. How many of each kind were left out is told when the app closes and
//! when the log is shared ([`tell_left_out`]).

use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// How many lines of a kind of note are told.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    /// The first lines, told in full.
    pub first: u32,
    /// After them, a line each this long at most ...
    pub every: Duration,
    /// ... with up to this many saved up over a quiet while, for the next burst.
    pub saved: u32,
}

impl Limit {
    /// The first ten lines, then one a minute.
    pub const DEFAULT: Limit = Limit { first: 10, every: Duration::from_secs(60), saved: 1 };
}

/// The most notes a run tells: the last says no more are told (about 1 MB of the log at most).
pub const RUN_MOST: u64 = 10_000;

/// The most kinds kept apart; notes of kinds past them are bounded together as [`OTHER`].
const KINDS_MOST: usize = 256;
const OTHER: &str = "other notes";

/// One kind of note, as told so far.
#[derive(Debug)]
struct Kind {
    name: String,
    /// Lines told.
    told: u64,
    /// Lines that may be told now, past the first (see [`Limit`]), and when the next is added.
    allowance: u32,
    refill_at: Instant,
    /// Lines left out since the last told, and in all.
    skipped: u64,
    left_out: u64,
}

/// The notes told so far in a run, by kind.
#[derive(Debug)]
pub(crate) struct Notes {
    kinds: Vec<Kind>,
    /// Notes told in all, and those left out once [`RUN_MOST`] were.
    told: u64,
    over: u64,
}

impl Notes {
    pub(crate) const fn new() -> Notes {
        Notes { kinds: Vec::new(), told: 0, over: 0 }
    }

    /// A note of `kind`, bounded by `limit`, saying `text` at `now`: the line to tell, or none if
    /// it is left out.
    pub(crate) fn take(&mut self, kind: &str, limit: Limit, text: &str, now: Instant) -> Option<String> {
        if self.told >= RUN_MOST {
            self.over += 1;
            return None;
        }
        if kind != OTHER && self.kinds.len() >= KINDS_MOST && !self.kinds.iter().any(|k| k.name == kind) {
            return self.take(OTHER, limit, text, now);
        }
        let at = match self.kinds.iter().position(|k| k.name == kind) {
            Some(at) => at,
            None => {
                self.kinds.push(Kind {
                    name: kind.to_owned(),
                    told: 0,
                    allowance: 0,
                    refill_at: now,
                    skipped: 0,
                    left_out: 0,
                });
                self.kinds.len() - 1
            }
        };
        let k = self.kinds.get_mut(at)?;
        let saved = limit.saved.max(1);
        if k.told >= u64::from(limit.first) {
            // a line each `every`, up to `saved` kept for later
            while k.allowance < saved && now >= k.refill_at {
                k.allowance += 1;
                k.refill_at = later(k.refill_at, limit.every);
            }
            if k.allowance == 0 {
                k.skipped += 1;
                k.left_out += 1;
                return None;
            }
            if k.allowance == saved {
                // (none was being added while all were kept)
                k.refill_at = later(now, limit.every);
            }
            k.allowance -= 1;
        } else if k.told + 1 == u64::from(limit.first) {
            k.refill_at = later(now, limit.every);
        }
        k.told += 1;
        self.told += 1;
        let mut line = text.to_owned();
        if k.skipped > 0 {
            line.push_str(&format!(" ({} more left out since the last)", k.skipped));
            k.skipped = 0;
        }
        if self.told == RUN_MOST {
            line.push_str(&format!(" (the log's {RUN_MOST}th note this run: no more are told)"));
        }
        Some(line)
    }

    /// How many notes of each kind were left out so far, if any were: `stroke 1203, interface 4,
    /// past the run's bound 0`.
    pub(crate) fn left_out(&self) -> Option<String> {
        let kinds: Vec<String> =
            self.kinds.iter().filter(|k| k.left_out > 0).map(|k| format!("{} {}", k.name, k.left_out)).collect();
        if kinds.is_empty() && self.over == 0 {
            return None;
        }
        let mut line = kinds.join(", ");
        if self.over > 0 {
            if !line.is_empty() {
                line.push_str(", ");
            }
            line.push_str(&format!("past the run's bound {}", self.over));
        }
        Some(line)
    }
}

/// `every` after `at` (`at` itself past the clock's end).
fn later(at: Instant, every: Duration) -> Instant {
    at.checked_add(every).unwrap_or(at)
}

/// This run's notes.
static NOTES: Mutex<Notes> = Mutex::new(Notes::new());

/// A note of `kind` for the log (Info), bounded by [`Limit::DEFAULT`]: see the module's note.
pub fn note(kind: &str, text: impl AsRef<str>) {
    note_with(log::Level::Info, kind, Limit::DEFAULT, text.as_ref());
}

/// A note of `kind` that is a warning, bounded by [`Limit::DEFAULT`].
pub fn note_warning(kind: &str, text: impl AsRef<str>) {
    note_with(log::Level::Warn, kind, Limit::DEFAULT, text.as_ref());
}

/// A note of `kind` at `level`, bounded by `limit`: told in the log as `kind: text` (the kind its
/// target), or left out.
pub fn note_with(level: log::Level, kind: &str, limit: Limit, text: &str) {
    note_and_trail(level, kind, limit, text, text);
}

/// As [`note_with`], the trail saying `trail` in place of the note.
pub(crate) fn note_and_trail(level: log::Level, kind: &str, limit: Limit, text: &str, trail: &str) {
    // every note goes on the trail, told or not; the person's doings in their ring as well
    super::trail(kind, trail);
    super::actions::remember(kind, text);
    let now = Instant::now();
    #[cfg(test)]
    if capture::took(kind, limit, text, now) {
        return;
    }
    let Some(line) = NOTES.lock().take(kind, limit, text, now) else { return };
    log::log!(target: kind, level, "{line}");
}

/// A note of the interface's at `level` (`kind`: what it is of, each kind bounded on its own by
/// [`Limit::DEFAULT`]).
#[uniffi::export]
pub fn log_note(level: super::LogLevel, kind: String, text: String) {
    let level = match level {
        super::LogLevel::Info => log::Level::Info,
        super::LogLevel::Warning => log::Level::Warn,
        super::LogLevel::Error => log::Level::Error,
    };
    note_with(level, &kind, Limit::DEFAULT, &text);
}

/// Tells how many notes of each kind were left out of the log `so_far` ("this run", "so far"), if
/// any were.
pub fn tell_left_out(so_far: &str) {
    let left = NOTES.lock().left_out();
    if let Some(left) = left {
        log::info!(target: "notes", "notes left out {so_far} to keep the log short: {left}");
    }
}

/// The notes told on a thread while it captures them (tests): its own bounds, its lines kept.
#[cfg(test)]
pub(crate) mod capture {
    use std::cell::RefCell;
    use std::time::Instant;

    use super::{Limit, Notes};

    thread_local! {
        static CAPTURED: RefCell<Option<(Notes, Vec<String>)>> = const { RefCell::new(None) };
    }

    /// What `f` does, and the notes it told on this thread (`kind: text`), counted afresh.
    pub(crate) fn captured<T>(f: impl FnOnce() -> T) -> (T, Vec<String>) {
        CAPTURED.with(|c| *c.borrow_mut() = Some((Notes::new(), Vec::new())));
        let out = f();
        let lines = CAPTURED.with(|c| c.borrow_mut().take()).map(|(_, lines)| lines).unwrap_or_default();
        (out, lines)
    }

    /// The note, captured if this thread captures them; whether it was.
    pub(super) fn took(kind: &str, limit: Limit, text: &str, now: Instant) -> bool {
        CAPTURED.with(|c| {
            let mut c = c.borrow_mut();
            let Some((notes, lines)) = c.as_mut() else { return false };
            if let Some(line) = notes.take(kind, limit, text, now) {
                lines.push(format!("{kind}: {line}"));
            }
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lines `n` notes of `kind`, `apart` from each other from `start`, tell under `limit`.
    fn told(notes: &mut Notes, kind: &str, limit: Limit, n: u32, apart: Duration, start: Instant) -> Vec<String> {
        (0..n).filter_map(|i| notes.take(kind, limit, &format!("note {i}"), start + apart * i)).collect()
    }

    /// A kind's first ten notes are told in full, then one a minute, saying how many were left out
    /// between: 10 000 notes a hundredth of a second apart (100 s) tell 11 lines.
    #[test]
    fn ten_thousand_notes_of_a_kind_tell_their_first_ten_then_one_a_minute() {
        let mut notes = Notes::new();
        let start = Instant::now();
        let lines = told(&mut notes, "stroke", Limit::DEFAULT, 10_000, Duration::from_millis(10), start);
        assert_eq!(lines.len(), 11, "{lines:?}");
        assert_eq!(lines[0], "note 0");
        assert_eq!(lines[9], "note 9");
        // the next, a minute after the tenth
        assert_eq!(lines[10], "note 6009 (5999 more left out since the last)");
        assert_eq!(notes.left_out().as_deref(), Some("stroke 9989"));
    }

    /// Over a long day of notes of one kind, the lines stay within the first and one a minute.
    #[test]
    fn a_kind_noted_all_day_tells_at_most_one_line_a_minute_after_its_first() {
        let mut notes = Notes::new();
        let start = Instant::now();
        // a note a second for eight hours
        let lines = told(&mut notes, "slow frame", Limit::DEFAULT, 8 * 3600, Duration::from_secs(1), start);
        assert!(lines.len() <= 10 + 8 * 60, "{}", lines.len());
        assert!(lines.len() >= 10 + 8 * 60 - 1, "{}", lines.len());
    }

    /// A kind that saves up lines tells a burst after a quiet while, bounded by what it saves.
    #[test]
    fn a_kind_that_saves_lines_tells_a_burst_after_a_quiet_while() {
        let limit = Limit { first: 2, every: Duration::from_secs(5), saved: 3 };
        let mut notes = Notes::new();
        let start = Instant::now();
        // two in full, then none for a second's worth of quick ones
        assert_eq!(told(&mut notes, "x", limit, 20, Duration::from_millis(50), start).len(), 2);
        // a minute later: three saved up, then one each five seconds
        let later = start + Duration::from_secs(60);
        let burst = told(&mut notes, "x", limit, 10, Duration::from_millis(10), later);
        assert_eq!(burst.len(), 3, "{burst:?}");
        assert!(burst[0].ends_with("(18 more left out since the last)"), "{}", burst[0]);
        assert_eq!(burst[1], "note 1");
    }

    /// Kinds are bounded each on its own: one noted without end doesn't keep another out.
    #[test]
    fn each_kind_has_its_own_bound() {
        let mut notes = Notes::new();
        let start = Instant::now();
        assert_eq!(told(&mut notes, "a", Limit::DEFAULT, 1000, Duration::from_millis(1), start).len(), 10);
        assert_eq!(told(&mut notes, "b", Limit::DEFAULT, 5, Duration::from_millis(1), start).len(), 5);
        assert_eq!(notes.left_out().as_deref(), Some("a 990"));
    }

    /// A whole run tells at most [`RUN_MOST`] notes, however many kinds there are; the last says
    /// so, and those left out after it are counted.
    #[test]
    fn a_whole_run_stays_under_its_bound() {
        let mut notes = Notes::new();
        let start = Instant::now();
        let mut lines = Vec::new();
        // 100 kinds, each noted 400 times, each kind's first thousand told (40 000 notes)
        let generous = Limit { first: 1000, ..Limit::DEFAULT };
        for i in 0..40_000u32 {
            let kind = format!("kind {}", i % 100);
            if let Some(line) = notes.take(&kind, generous, "x", start + Duration::from_millis(u64::from(i))) {
                lines.push(line);
            }
        }
        assert_eq!(lines.len() as u64, RUN_MOST);
        assert!(lines.last().is_some_and(|l| l.contains("no more are told")), "{:?}", lines.last());
        let left = notes.left_out().unwrap_or_default();
        assert_eq!(left, "past the run's bound 30000");
    }

    /// Past [`KINDS_MOST`] kinds, notes of new kinds are bounded together: the table of kinds
    /// stays small however many the interfaces make up.
    #[test]
    fn kinds_past_the_most_are_bounded_together() {
        let mut notes = Notes::new();
        let start = Instant::now();
        let told =
            (0..10_000u32).filter(|i| notes.take(&format!("kind {i}"), Limit::DEFAULT, "x", start).is_some()).count();
        assert_eq!(notes.kinds.len(), KINDS_MOST + 1);
        // each of the first kinds' first line, then the first ten of the rest together
        assert_eq!(told, KINDS_MOST + 10);
    }

    /// A long session of many kinds (strokes, the interface, slow frames, odd input) under their
    /// own bounds writes a bounded log: a working day's notes stay under the run's bound and one and
    /// a half megabytes.
    #[test]
    fn a_long_session_s_notes_stay_bounded() {
        let mut notes = Notes::new();
        let start = Instant::now();
        let kinds = [
            ("stroke", crate::applog::input::STROKES, Duration::from_millis(800)),
            ("interface", crate::applog::interface::INTERFACE, Duration::from_secs(2)),
            ("slow frame", Limit::DEFAULT, Duration::from_millis(500)),
            ("odd input", crate::applog::input::ODD, Duration::from_secs(1)),
        ];
        let (mut lines, mut bytes) = (0u64, 0usize);
        // eight hours, each kind as often as it says
        let hours = 8;
        for (kind, limit, apart) in kinds {
            let n = u32::try_from(Duration::from_secs(hours * 3600).as_millis() / apart.as_millis()).unwrap();
            for i in 0..n {
                let text = "pen stroke with the brush: 87 samples in 0.62 s, 412 px long on the canvas, \
                            pressure 0.08–0.71, lifted";
                if let Some(line) = notes.take(kind, limit, text, start + apart * i) {
                    lines += 1;
                    bytes += line.len() + 40;
                }
            }
        }
        eprintln!("{lines} notes, {} KB in {hours} hours", bytes / 1024);
        assert!(lines < RUN_MOST, "{lines}");
        assert!(bytes < 1536 << 10, "{bytes}");
    }

    /// A note told on a thread capturing them goes to its own lines (the tests' way of reading
    /// them), with its own bounds.
    #[test]
    fn a_capturing_thread_keeps_its_notes() {
        let ((), lines) = capture::captured(|| {
            note("stroke", "one");
            note_warning("odd input", format!("two {}", 2));
        });
        assert_eq!(lines, ["stroke: one", "odd input: two 2"]);
    }
}
