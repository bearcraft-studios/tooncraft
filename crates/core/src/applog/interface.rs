//! What the log says of the interface, as both apps tell the session: the popovers, panels, pages
//! and dialogs opened and closed, by name ([`Session::interface_shown`], or one at a time with
//! [`Session::note_interface`]), Back or Escape pressed ([`Session::note_back`]), and a frame of the
//! interface's that was slow, with what it showed ([`Session::note_interface_frame`]). A log someone
//! shares then says what they were doing when it went wrong.

use std::time::Duration;

use super::notes::{Limit, note_with};
use crate::Session;

/// The interface's notes: the first hundred, then one each ten seconds (twenty saved up over a
/// quiet while).
pub(crate) const INTERFACE: Limit = Limit { first: 100, every: Duration::from_secs(10), saved: 20 };
/// Slow frames of the interface's: the first ten, then one each half minute (three saved up).
pub(crate) const SLOW_FRAMES: Limit = Limit { first: 10, every: Duration::from_secs(30), saved: 3 };

/// How long after an interface frame ends it may be told, at most, ms (the system tells it after).
const TOLD_AFTER_MS: u64 = 100;

const KIND: &str = "interface";
const SLOW: &str = "slow interface frame";

/// The longest a name is told, characters.
const NAME_MOST: usize = 60;

/// `name` as the log says it: its words in lower case, whichever way the interface wrote it
/// (`KEY_ROW_MENU`, `KeyRowMenu` and `key row menu` are all `key row menu`), at most
/// [`NAME_MOST`] characters.
pub(crate) fn said(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    let mut before: Option<char> = None;
    for c in name.chars() {
        if out.chars().count() >= NAME_MOST {
            break;
        }
        if !c.is_alphanumeric() {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            before = None;
            continue;
        }
        // a capital after a small letter or a digit begins a word
        if c.is_uppercase() && before.is_some_and(|b| b.is_lowercase() || b.is_numeric()) && !out.ends_with(' ') {
            out.push(' ');
        }
        out.extend(c.to_lowercase());
        before = Some(c);
    }
    out.trim_end().to_owned()
}

/// What the interface shows open, by name (as [`said`] gives them), as last told.
#[derive(Debug, Default)]
pub(crate) struct Shown(Vec<String>);

impl Shown {
    /// What is open now (`open`, by name): each that changed, and whether it is open now; those
    /// closed first, then those opened, each in its order.
    pub(crate) fn now(&mut self, open: &[String]) -> Vec<(String, bool)> {
        let mut names: Vec<String> = Vec::with_capacity(open.len());
        for name in open.iter().map(|n| said(n)).filter(|n| !n.is_empty()) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        if names == self.0 {
            return Vec::new();
        }
        let closed = self.0.iter().filter(|n| !names.contains(n)).map(|n| (n.clone(), false));
        let opened = names.iter().filter(|n| !self.0.contains(n)).map(|n| (n.clone(), true));
        let changes = closed.chain(opened).collect();
        self.0 = names;
        changes
    }

    /// What is open, for a line of the log: `settings, layers panel`, or `nothing`.
    fn list(&self) -> String {
        if self.0.is_empty() { "nothing".to_owned() } else { self.0.join(", ") }
    }
}

/// Tells `what` (as [`said`] gives it) opened or closed.
fn told(what: &str, open: bool) {
    let line = format!("{what} {}", if open { "opened" } else { "closed" });
    note_with(log::Level::Info, KIND, INTERFACE, &line);
}

/// A slow frame's line: `ms` in all, `parts` as the interface measured them, what was open and
/// what the canvas showed (`canvas`, if the session could be looked at without waiting).
pub(crate) fn slow_line(ms: u64, parts: &str, open: &str, canvas: Option<&str>) -> String {
    let parts = parts.trim();
    let mut line = if parts.is_empty() { format!("{ms} ms") } else { format!("{ms} ms ({parts})") };
    line.push_str(&format!("; open: {open}"));
    if let Some(canvas) = canvas {
        line.push_str(&format!("; {canvas}"));
    }
    line
}

#[uniffi::export]
impl Session {
    /// The interface opened (or closed) `what`: a popover, panel, page or dialog, by its name. A
    /// line in the log, bounded with the interface's others.
    pub fn note_interface(&self, what: String, open: bool) {
        let what = said(&what);
        if !what.is_empty() {
            told(&what, open);
        }
    }

    /// What the interface shows open now, by name (its popovers, panels, pages and dialogs): each
    /// not open before is told opened, each gone told closed. Nothing is told while it stays as it
    /// was, so the interface may call it with each frame.
    pub fn interface_shown(&self, open: Vec<String>) {
        let changes = self.shared.shown.lock().now(&open);
        for (what, open) in changes {
            told(&what, open);
        }
    }

    /// A key or button that goes back was pressed (`what`: "Back", "Escape").
    pub fn note_back(&self, what: String) {
        note_with(log::Level::Info, KIND, INTERFACE, &format!("{} pressed", said(&what)));
    }

    /// A frame of the interface's (the whole window: its controls and the canvas) took `ms`, its
    /// time going as `parts` says (as the interface measured it: "interface 80 ms, drawn 30 ms").
    /// One taking [`slow_frame_ms`] or more goes in the log (bounded), with what the interface
    /// shows open and what the canvas showed.
    pub fn note_interface_frame(&self, ms: u64, parts: String) {
        if ms < slow_frame_ms() {
            return;
        }
        let open = self.shared.shown.lock().list();
        // (never waiting on the session: what a slow frame shows is told only if it is free)
        let held = self.shared.state.try_lock().map(|st| (CanvasAbout::of(&st.editor), brush_in_hand(&st.editor)));
        let canvas = held.as_ref().map(|(about, _)| about.to_string());
        let mut line = slow_line(ms, &parts, &open, canvas.as_deref());
        // the plugins' calls while it was drawn (it is told a little after it ends)
        let now = std::time::Instant::now();
        let from = now.checked_sub(Duration::from_millis(ms.saturating_add(TOLD_AFTER_MS))).unwrap_or(now);
        if let Some(calls) = super::frame_costs::calls_during(from, now) {
            line.push_str("; ");
            line.push_str(&calls);
        }
        // how hot the device runs (the system slows a hot one)
        if let Some(heat) = super::device::heat_said() {
            line.push_str("; ");
            line.push_str(&heat);
        }
        note_with(log::Level::Warn, SLOW, SLOW_FRAMES, &line);
        // one of the run's worst moments?
        super::worst::offer(ms, super::worst::Moment::Interface, || {
            let doing = match &held {
                Some((about, brush)) => about.doing(brush.as_deref(), None),
                None => super::worst::last_shown(),
            };
            super::worst::with_heat(format!("{}; open: {open}; {doing}", parts.trim()))
        });
    }
}

/// What the canvas shows, for a slow frame's line: its frame, the zoom, the tool in hand, whether
/// it plays and whether a stroke is under way; and for the run's worst moments the rows, the
/// canvas's size and whether effects show. Taken as each frame is gathered; told only for a slow
/// one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CanvasAbout {
    frame: u32,
    zoom: f32,
    tool: crate::editor::Tool,
    playing: bool,
    stroking: bool,
    rows: usize,
    canvas: (u32, u32),
    effects: bool,
}

impl CanvasAbout {
    /// The frame shown.
    #[cfg(test)]
    pub(crate) fn frame(&self) -> u32 {
        self.frame
    }

    pub(crate) fn of(e: &crate::editor::Editor) -> CanvasAbout {
        CanvasAbout {
            frame: e.frame(),
            zoom: e.view().zoom(),
            tool: e.tool(),
            playing: e.playing(),
            stroking: e.stroking(),
            rows: e.clip().map_or(0, |c| c.layers.len()),
            canvas: e.canvas_size(),
            effects: e.effects_shown(),
        }
    }

    /// What the app was doing, for one of the run's worst moments: `the brush ("Pencil") in hand,
    /// 14 rows, 32 pictures on a 1920×1080 canvas, zoom 37%, frame 12, effects shown, playing`
    /// (the brush named when it is told, the pictures counted when they are).
    pub(crate) fn doing(&self, brush: Option<&str>, pictures: Option<usize>) -> String {
        let mut out = format!("the {}", super::input::tool_name(self.tool));
        if let Some(brush) = brush {
            out.push_str(&format!(" ({brush:?})"));
        }
        let rows = if self.rows == 1 { "1 row".to_owned() } else { format!("{} rows", self.rows) };
        let canvas = format!("{}\u{d7}{} canvas", self.canvas.0, self.canvas.1);
        let canvas = match pictures {
            Some(1) => format!("1 picture on a {canvas}"),
            Some(n) => format!("{n} pictures on a {canvas}"),
            None => format!("a {canvas}"),
        };
        out.push_str(&format!(
            " in hand, {rows}, {canvas}, zoom {}%, frame {}, effects {}, {}",
            super::input::short(self.zoom * 100.0),
            self.frame,
            if self.effects { "shown" } else { "hidden" },
            if self.playing { "playing" } else { "not playing" }
        ));
        if self.stroking {
            out.push_str(", a stroke under way");
        }
        out
    }
}

/// The brush in hand by its name, while the tool in hand paints with one (the brush, the eraser,
/// the smudge).
pub(crate) fn brush_in_hand(e: &crate::editor::Editor) -> Option<String> {
    use crate::editor::Tool;
    matches!(e.tool(), Tool::Brush | Tool::Eraser | Tool::Smudge).then(|| e.brush().name.clone())
}

impl std::fmt::Display for CanvasAbout {
    /// `frame 12, zoom 37%, the brush in hand, playing, a stroke under way` (frames counted from
    /// one, as the timeline shows them).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "frame {}, zoom {}%, the {} in hand",
            self.frame,
            super::input::short(self.zoom * 100.0),
            super::input::tool_name(self.tool)
        )?;
        if self.playing {
            f.write_str(", playing")?;
        }
        if self.stroking {
            f.write_str(", a stroke under way")?;
        }
        Ok(())
    }
}

/// A frame taking this long (ms) or more is slow, for the log.
#[uniffi::export]
pub fn slow_frame_ms() -> u64 {
    u64::try_from(crate::SLOW_FRAME.as_millis()).unwrap_or(100)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::applog::notes::capture::captured;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    /// Both apps' names come out the same: the desktop's `KeyRowMenu`, the Android app's
    /// `KEY_ROW_MENU`.
    #[test]
    fn a_name_is_told_in_lower_case_words_however_it_is_written() {
        assert_eq!(said("KeyRowMenu"), "key row menu");
        assert_eq!(said("KEY_ROW_MENU"), "key row menu");
        assert_eq!(said("Layers panel"), "layers panel");
        assert_eq!(said("  Add Effect   page "), "add effect page");
        assert_eq!(said("PSD"), "psd");
        assert_eq!(said("Help\npage 3"), "help page 3");
        assert_eq!(said(""), "");
        assert_eq!(said(&"x".repeat(500)).len(), NAME_MOST);
    }

    /// What opens and closes is told once as it changes, nothing while it stays.
    #[test]
    fn what_opens_and_closes_is_told_as_it_changes() {
        let mut shown = Shown::default();
        assert_eq!(
            shown.now(&names(&["Settings", "Layers panel"])),
            [("settings".to_owned(), true), ("layers panel".to_owned(), true)]
        );
        // each frame the same: nothing
        for _ in 0..1000 {
            assert!(shown.now(&names(&["Settings", "Layers panel"])).is_empty());
        }
        assert_eq!(
            shown.now(&names(&["LAYERS_PANEL", "Colour"])),
            [("settings".to_owned(), false), ("colour".to_owned(), true)]
        );
        assert_eq!(shown.list(), "layers panel, colour");
        assert_eq!(shown.now(&[]), [("layers panel".to_owned(), false), ("colour".to_owned(), false)]);
        assert_eq!(shown.list(), "nothing");
    }

    /// The session tells the log of the interface's popovers, panels and Back, as lines; a slow
    /// frame says what was open and what the canvas showed; a quick one says nothing.
    #[test]
    fn the_session_tells_the_interface_opened_and_closed_and_its_slow_frames() {
        let s = Session::new();
        let ((), lines) = captured(|| {
            s.interface_shown(names(&["Menu"]));
            s.interface_shown(names(&["Menu"]));
            s.interface_shown(names(&["Settings", "LayersPanel"]));
            s.note_back("Escape".to_owned());
            s.interface_shown(names(&["LayersPanel"]));
            s.note_interface("Share Log".to_owned(), true);
            s.note_interface_frame(40, "quick".to_owned());
            s.note_interface_frame(250, "interface 200 ms, drawn 50 ms".to_owned());
        });
        assert_eq!(lines.len(), 8, "{lines:#?}");
        assert_eq!(
            lines[..7],
            [
                "interface: menu opened",
                "interface: menu closed",
                "interface: settings opened",
                "interface: layers panel opened",
                "interface: escape pressed",
                "interface: settings closed",
                "interface: share log opened",
            ]
        );
        // (the zoom as the new session fits its canvas)
        let slow = &lines[7];
        assert!(
            slow.starts_with(
                "slow interface frame: 250 ms (interface 200 ms, drawn 50 ms); open: layers panel; frame 1, zoom "
            ),
            "{slow}"
        );
        // (a plugin test's calls may run meanwhile and be named after it)
        assert!(slow.contains("%, the brush in hand"), "{slow}");
    }

    /// A slow frame's line without parts or a canvas to tell says what it can.
    #[test]
    fn a_slow_frame_s_line_says_what_it_can() {
        assert_eq!(slow_line(120, " ", "nothing", None), "120 ms; open: nothing");
        assert_eq!(
            slow_line(3000, "layout 2900 ms", "settings", Some("frame 3, zoom 50%, the eraser in hand, playing")),
            "3000 ms (layout 2900 ms); open: settings; frame 3, zoom 50%, the eraser in hand, playing"
        );
    }

    /// The interface's notes are bounded: a thousand opens and closes a second apart tell the
    /// first hundred, then one each ten seconds.
    #[test]
    fn the_interface_s_notes_are_bounded() {
        let s = Session::new();
        let ((), lines) = captured(|| {
            for i in 0..1000 {
                s.interface_shown(if i % 2 == 0 { names(&["Menu"]) } else { Vec::new() });
            }
        });
        // all in well under ten seconds: the first hundred alone
        assert_eq!(lines.len(), 100, "{}", lines.len());
    }
}
