//! The last things the person did: tools taken up, what the interface opened and closed (and Back
//! pressed), imports, exports begun and ended, opens, the clipboard, plugins turned on and off,
//! undos and redos, and what was deleted. The same done again and again is kept once, with how many
//! times.
//! Each goes in the log as its note (see [`ACTION_KINDS`]) and in a small ring kept in memory
//! ([`ACTIONS_MOST`]), which a crash's and a panic's lines carry ([`actions_block`]). The next run,
//! told how this one ended, reads them back from its log when it didn't close as it should
//! ([`actions_in_log`]), so a report of a crash in native code or the GPU's driver, which says
//! nothing itself, still says what led to it. Never a name of the person's or what was drawn: the
//! notes already leave those out.

use std::collections::VecDeque;

use parking_lot::Mutex;

/// How many of the last things done are kept and told.
pub const ACTIONS_MOST: usize = 30;

/// The kinds of note that are things the person did.
pub(crate) const ACTION_KINDS: [&str; 10] =
    ["tool", "interface", "import", "export", "open", "clipboard", "plugin", "undo", "redo", "deleted"];

/// The longest a thing done is kept, characters.
const TEXT_MOST: usize = 160;

/// Tools taken up, in the log: the first two hundred, then one each five seconds (ten saved up).
pub(crate) const TOOLS: super::Limit = super::Limit { first: 200, every: std::time::Duration::from_secs(5), saved: 10 };

/// Undos and redos, and what was deleted, in the log: as [`TOOLS`].
pub(crate) const UNDOS: super::Limit = TOOLS;

/// Something done so many `times` in a row, as it is told: once as it is, else with how many.
fn times_told(text: &str, times: u32) -> String {
    if times > 1 { format!("{text} ({times} times in a row)") } else { text.to_owned() }
}

/// The last things done: when last (Unix ms), what kind, what, and how many times in a row.
#[derive(Debug, Default)]
pub(crate) struct Actions(VecDeque<(i64, &'static str, String, u32)>);

impl Actions {
    pub(crate) const fn new() -> Actions {
        Actions(VecDeque::new())
    }

    /// `text` of `kind` (one of [`ACTION_KINDS`]) done at `at`.
    fn add(&mut self, at: i64, kind: &'static str, text: &str) {
        let text: String = text.chars().take(TEXT_MOST).collect();
        if let Some((when, _, _, times)) = self.0.back_mut().filter(|(_, k, t, _)| *k == kind && *t == text) {
            *when = at;
            *times += 1;
            return;
        }
        while self.0.len() >= ACTIONS_MOST {
            self.0.pop_front();
        }
        self.0.push_back((at, kind, text, 1));
    }

    /// As lines, the oldest first: `14:03:07.250 tool: the eraser taken up`.
    fn lines(&self) -> Vec<String> {
        let told = |(at, kind, text, times): &(i64, &str, String, u32)| {
            format!("{} {kind}: {}", super::clock(*at), times_told(text, *times))
        };
        self.0.iter().map(told).collect()
    }
}

static ACTIONS: Mutex<Actions> = Mutex::new(Actions::new());

/// A note of `kind` saying `text` was made: kept in the ring if it is a thing the person did.
/// Never waits (a panic while the ring is held leaves it out).
pub(crate) fn remember(kind: &str, text: &str) {
    let Some(&kind) = ACTION_KINDS.iter().find(|k| **k == kind) else { return };
    let now = crate::unix_now_ms();
    #[cfg(test)]
    if capture::took(now, kind, text) {
        return;
    }
    if let Some(mut actions) = ACTIONS.try_lock() {
        actions.add(now, kind, text);
    }
}

/// The ring's lines, the oldest first (none if it is held just now: never waits).
pub(crate) fn action_lines() -> Vec<String> {
    #[cfg(test)]
    if let Some(lines) = capture::lines() {
        return lines;
    }
    ACTIONS.try_lock().map(|a| a.lines()).unwrap_or_default()
}

/// The ring as lines to put under a crash's or a panic's: `\nthe last 3 things the person did,
/// the oldest first:\n  14:03:07.250 tool: ...`; empty if nothing was done.
pub(crate) fn actions_block() -> String {
    let lines = action_lines();
    if lines.is_empty() {
        return String::new();
    }
    format!("\n{}", done_words(&lines))
}

/// Things done (`lines`, the oldest first) under a line saying what they are: `the last 3 things
/// the person did, the oldest first:` (`the last thing the person did:` for one), a line each.
pub(crate) fn done_words(lines: &[String]) -> String {
    let head = match lines.len() {
        1 => "the last thing the person did:".to_owned(),
        n => format!("the last {n} things the person did, the oldest first:"),
    };
    format!("{head}\n  {}", lines.join("\n  "))
}

/// The last [`ACTIONS_MOST`] things done in a run's log (its text), as its notes say, the oldest
/// first: `14:03:07.250 tool: the eraser taken up`. Read from either app's form of a line (the
/// core's `14:03:07.250 INFO tool: ...`, the desktop's `[2026-11-29T14:03:07Z INFO  tool] ...`).
pub(crate) fn actions_in_log(log: &str) -> Vec<String> {
    let mut found: VecDeque<(&str, &str, String, u32)> = VecDeque::new();
    for line in log.lines() {
        let Some((time, kind, text)) = note_of(line) else { continue };
        if !ACTION_KINDS.contains(&kind) {
            continue;
        }
        let text: String = text.chars().take(TEXT_MOST).collect();
        if let Some((when, _, _, times)) = found.back_mut().filter(|(_, k, t, _)| *k == kind && *t == text) {
            *when = time;
            *times += 1;
            continue;
        }
        if found.len() >= ACTIONS_MOST {
            found.pop_front();
        }
        found.push_back((time, kind, text, 1));
    }
    found.iter().map(|(time, kind, text, times)| format!("{time} {kind}: {}", times_told(text, *times))).collect()
}

/// A log line's time, kind (its target) and message, in either app's form; none for a line that
/// goes on a message above it.
fn note_of(line: &str) -> Option<(&str, &str, &str)> {
    const LEVELS: [&str; 5] = ["ERROR", "WARN", "INFO", "DEBUG", "TRACE"];
    if let Some(rest) = line.strip_prefix('[') {
        let (head, message) = rest.split_once("] ")?;
        let mut parts = head.split_whitespace();
        let stamp = parts.next()?;
        let level = parts.next()?;
        let kind = parts.next()?;
        // `2026-11-29T14:03:07Z`: the time of day
        let time = stamp.split_once('T').map_or(stamp, |(_, t)| t.trim_end_matches('Z'));
        return LEVELS.contains(&level).then_some((time, kind, message));
    }
    let mut parts = line.splitn(3, ' ');
    let time = parts.next()?;
    let level = parts.next()?;
    let (kind, message) = parts.next()?.split_once(": ")?;
    (time.contains(':') && LEVELS.contains(&level) && !kind.contains(' ')).then_some((time, kind, message))
}

/// The ring of a thread capturing it (tests): its own.
#[cfg(test)]
pub(crate) mod capture {
    use std::cell::RefCell;

    use super::Actions;

    thread_local! {
        static CAPTURED: RefCell<Option<Actions>> = const { RefCell::new(None) };
    }

    /// What `f` does, with this thread's things done kept apart from the app's (and read back by
    /// [`super::action_lines`] on it).
    pub(crate) fn captured<T>(f: impl FnOnce() -> T) -> T {
        CAPTURED.with(|c| *c.borrow_mut() = Some(Actions::new()));
        let out = f();
        CAPTURED.with(|c| c.borrow_mut().take());
        out
    }

    pub(super) fn took(at: i64, kind: &'static str, text: &str) -> bool {
        CAPTURED.with(|c| {
            let mut c = c.borrow_mut();
            let Some(actions) = c.as_mut() else { return false };
            actions.add(at, kind, text);
            true
        })
    }

    pub(super) fn lines() -> Option<Vec<String>> {
        CAPTURED.with(|c| c.borrow().as_ref().map(Actions::lines))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ring keeps the last thirty things done, the oldest going first, of the kinds that are
    /// the person's doing only.
    #[test]
    fn the_ring_keeps_the_last_thirty_things_done() {
        capture::captured(|| {
            assert_eq!(actions_block(), "");
            remember("stroke", "a stroke of 40 points");
            remember("save", "saved in 30 ms");
            for i in 0..45 {
                remember("tool", &format!("tool {i}"));
            }
            remember("plugin", "plugin jane.timer turned on");
            let lines = action_lines();
            assert_eq!(lines.len(), ACTIONS_MOST);
            assert!(lines[0].ends_with(" tool: tool 16"), "{}", lines[0]);
            assert!(lines[29].ends_with(" plugin: plugin jane.timer turned on"), "{}", lines[29]);
            let block = actions_block();
            assert!(block.starts_with("\nthe last 30 things the person did, the oldest first:\n  "), "{block}");
        });
    }

    /// The notes of things done go on the ring as they are made: a tool taken up, a panel opened,
    /// Back pressed, an import, a plugin turned on.
    #[test]
    fn the_notes_of_things_done_go_on_the_ring() {
        let s = crate::Session::new();
        let lines = capture::captured(|| {
            s.tap_tool(crate::Tool::Eraser);
            s.note_interface("LayersPanel".into(), true);
            s.note_back("Back".into());
            super::super::work::told("import", false, "a .png imported in 12 ms");
            super::super::note("stroke", "a stroke");
            action_lines()
        });
        let said: Vec<&str> = lines.iter().map(|l| l.split_once(' ').map_or("", |(_, t)| t)).collect();
        assert_eq!(
            said,
            [
                "tool: the eraser taken up",
                "interface: layers panel opened",
                "interface: back pressed",
                "import: a .png imported in 12 ms",
            ]
        );
    }

    /// The things done are read back from a run's log in either app's form, the last thirty, the
    /// oldest first; other lines and lines under a message are passed by.
    #[test]
    fn the_things_done_are_read_back_from_a_run_s_log() {
        let mut log = String::from(
            "ToonCraft 0.0.1 log, 2026-11-29 14:03:07 UTC\n\
             14:03:07.300 INFO device: ToonCraft 0.0.1\n\
             14:03:08.000 INFO tool: the eraser taken up\n\
             14:03:09.000 WARN slow interface frame: 300 ms\n\
             14:03:09.500 INFO interface: settings opened (2 more left out since the last)\n\
             14:03:10.000 ERROR tooncraft_core::applog: panic: panicked at x.rs:3:9:\n\
             the boom\n\
             \x20 14:03:08.000 tool: the eraser taken up\n\
             [2026-11-29T14:04:00Z INFO  export] export started from the Video tab\n\
             [2026-11-29T14:04:01Z INFO  tooncraft_desktop] something else\n",
        );
        assert_eq!(
            actions_in_log(&log),
            [
                "14:03:08.000 tool: the eraser taken up",
                "14:03:09.500 interface: settings opened (2 more left out since the last)",
                "14:04:00 export: export started from the Video tab",
            ]
        );
        for i in 0..40 {
            log.push_str(&format!("14:05:{i:02}.000 INFO plugin: plugin {i} turned on\n"));
        }
        let read = actions_in_log(&log);
        assert_eq!(read.len(), ACTIONS_MOST);
        assert_eq!(read[0], "14:05:10.000 plugin: plugin 10 turned on");
        assert_eq!(read[29], "14:05:39.000 plugin: plugin 39 turned on");
    }

    /// Keeping a thing done costs next to nothing: a note of another kind is passed by at once, one
    /// kept is an allocation (well under ten microseconds each in a debug build).
    #[test]
    fn keeping_a_thing_done_costs_next_to_nothing() {
        let mut ring = Actions::new();
        let n = 20_000u32;
        let started = std::time::Instant::now();
        for _ in 0..n {
            remember("stroke", "a stroke of 40 points");
        }
        let passed = started.elapsed() / n;
        let started = std::time::Instant::now();
        for i in 0..n {
            ring.add(i64::from(i), "tool", "the eraser taken up");
        }
        let kept = started.elapsed() / n;
        println!("a thing done: {passed:?} passed by, {kept:?} kept");
        assert!(passed < std::time::Duration::from_micros(1) && kept < std::time::Duration::from_micros(10));
    }
}
