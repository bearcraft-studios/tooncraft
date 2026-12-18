//! The touches' ring: the last [`KEPT`] presses and lifts on the canvas (which pointer, what kind,
//! its pressure, where, how late after its event the app took it, and as it lifts what it did: a
//! stroke, a gesture, the hand's touch taken back, nothing), kept in a ring of fixed size and
//! written into the log only when lag or a freeze wants explaining: with a slow frame's line, a
//! stroke that lagged (see [`super::stroke_lag`]), the app's thread kept from its input, a gesture
//! of more than one finger that did nothing, and a crash. Each is written once; a write comes at
//! most once each [`WRITE_EVERY`] and says at most [`WRITE_MOST`] of them (a crash's says the last
//! ones, written before or not), so the log's size stays bounded however laggy the drawing (see the
//! test of a half hour's). Besides, a press that started nothing (a tap that hit no tool) says so
//! in a short line of its own, at most once each [`NOTHING_EVERY`], with how many more since.
//!
//! Noting a press or a lift costs a lock held for a copy of a few dozen bytes: nothing is
//! allocated and nothing written then (what is to be written waits for the session to be let go:
//! see [`write_wanted`]); moves aren't noted.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use crate::touch::{Phase, PointerEvent, PointerKind, TouchOutcome};

#[cfg(test)]
use capture::capturing;

/// How many presses and lifts the ring keeps.
pub(crate) const KEPT: usize = 200;

/// The least time between two writes of the ring (but a crash's).
pub(crate) const WRITE_EVERY: Duration = Duration::from_secs(60);

/// The most entries a write says (the newest).
pub(crate) const WRITE_MOST: usize = 30;

/// The least time between two lines of presses that started nothing.
pub(crate) const NOTHING_EVERY: Duration = Duration::from_secs(10);

/// The most pointers followed at once.
const POINTERS_MOST: usize = 10;

/// Places are said to this many window pixels.
const PLACE_STEP: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Down,
    Up,
    /// The system took the pointer back (a palm, or a gesture of its own).
    TakenBack,
    /// Its lift never came (the system's pointers no longer have it, or the canvas hears no more
    /// of it).
    Lost,
}

/// One press or lift, as kept.
#[derive(Clone, Copy, Debug)]
struct Entry {
    at: Instant,
    what: What,
    id: u64,
    kind: Option<PointerKind>,
    pressure: f32,
    /// Where, window pixels.
    place: (f32, f32),
    /// How long after its event the app took it (ms; not a number: not known).
    late: f32,
    /// For a lift: how long it was down, and what it did.
    held: Duration,
    did: &'static str,
}

/// A press: from the first pointer landing with none down to the last lifting.
#[derive(Clone, Copy, Debug)]
struct Press {
    since: Instant,
    kind: PointerKind,
    place: (f32, f32),
    late: f32,
    /// The most pointers down at once.
    pointers: u8,
    /// What it did, as far as told (none yet: nothing); what the last to lift was doing.
    did: Option<&'static str>,
    last: &'static str,
}

/// The ring (see the module's notes), with what waits to be written once the session is let go:
/// the line of a press that started nothing, and a write asked for (and why).
pub(crate) struct Ring {
    entries: [Option<Entry>; KEPT],
    noted: u64,
    written: u64,
    /// The pointers down: each one's id, kind and when it landed.
    down: [Option<(u64, PointerKind, Instant)>; POINTERS_MOST],
    press: Option<Press>,
    last_write: Option<Instant>,
    nothing_told: Option<Instant>,
    /// Presses that started nothing since the last line of them said them.
    nothing_unsaid: u32,
    nothing: Option<String>,
    wanted: Option<&'static str>,
}

/// An input as the ring notes it, read before the touches take it (what a lifting pointer is
/// doing: see [`crate::touch::Touches::doing`]).
pub(crate) enum Seen {
    Down {
        id: u64,
        kind: PointerKind,
        place: (f32, f32),
        pressure: f32,
        late: f32,
    },
    Up {
        id: u64,
        place: (f32, f32),
        doing: (&'static str, bool),
    },
    TakenBack {
        id: u64,
        doing: (&'static str, bool),
    },
    /// The pointers the system has down as one lands: those held here that aren't among them lost
    /// their lifts on the way.
    Pointers(Vec<u64>),
    /// Pointers the canvas hears no more of: their lifts never come here.
    Gone(Vec<u64>),
}

impl Seen {
    /// Event `ev` as the ring notes it (none for moves), taken `late` ms after its event (not a
    /// number: not known), `doing` saying what a pointer is doing as it lifts.
    pub(crate) fn of(ev: &PointerEvent, late: f32, doing: impl Fn(u64) -> (&'static str, bool)) -> Option<Seen> {
        let (id, place) = (ev.id, (ev.x, ev.y));
        Some(match ev.phase {
            Phase::Down => Seen::Down { id, kind: ev.kind, place, pressure: ev.pressure, late },
            Phase::Up => Seen::Up { id, place, doing: doing(id) },
            Phase::Cancel => Seen::TakenBack { id, doing: doing(id) },
            Phase::Move => return None,
        })
    }
}

/// What a touch did beyond drawing and moving the canvas, as the ring says it.
pub(crate) fn outcome_said(outcome: Option<TouchOutcome>) -> Option<&'static str> {
    Some(match outcome? {
        TouchOutcome::Undo => "undo",
        TouchOutcome::Redo => "redo",
        TouchOutcome::Refit => "the canvas fit to the screen",
    })
}

/// What noting an input asks to be logged: a line for a press that started nothing, and whether
/// the ring is to be written (a gesture that did nothing).
#[derive(Default)]
pub(crate) struct Noted {
    pub(crate) nothing: Option<String>,
    pub(crate) write: bool,
}

impl Default for Ring {
    fn default() -> Ring {
        Ring::new()
    }
}

impl Ring {
    pub(crate) const fn new() -> Ring {
        Ring {
            entries: [None; KEPT],
            noted: 0,
            written: 0,
            down: [None; POINTERS_MOST],
            press: None,
            last_write: None,
            nothing_told: None,
            nothing_unsaid: 0,
            nothing: None,
            wanted: None,
        }
    }

    fn push(&mut self, e: Entry) {
        let at = usize::try_from(self.noted % KEPT as u64).unwrap_or(0);
        if let Some(slot) = self.entries.get_mut(at) {
            *slot = Some(e);
        }
        self.noted += 1;
    }

    fn pointers_down(&self) -> usize {
        self.down.iter().flatten().count()
    }

    /// Lets go of pointer `id`: its kind and when it landed, if it was down.
    fn let_go(&mut self, id: u64) -> Option<(PointerKind, Instant)> {
        let slot = self.down.iter_mut().find(|d| d.is_some_and(|(i, _, _)| i == id))?;
        slot.take().map(|(_, kind, since)| (kind, since))
    }

    /// Notes `seen` at `now`, the touches having done `did` with it (beyond what the pointer was
    /// doing: a stroke begun, a tap's undo), if anything: what is to be logged.
    pub(crate) fn note(&mut self, now: Instant, seen: Option<Seen>, did: Option<&'static str>) -> Noted {
        let Some(seen) = seen else {
            self.did(did);
            return Noted::default();
        };
        match seen {
            Seen::Down { id, kind, place, pressure, late } => {
                // (a pointer still held under its number lost its lift)
                let _ = self.let_go(id);
                if self.pointers_down() == 0 {
                    self.press = Some(Press { since: now, kind, place, late, pointers: 0, did: None, last: "" });
                }
                if let Some(slot) = self.down.iter_mut().find(|d| d.is_none()) {
                    *slot = Some((id, kind, now));
                }
                let n = u8::try_from(self.pointers_down()).unwrap_or(u8::MAX);
                if let Some(press) = self.press.as_mut() {
                    press.pointers = press.pointers.max(n);
                }
                let what = What::Down;
                let (held, did) = (Duration::ZERO, "");
                self.push(Entry { at: now, what, id, kind: Some(kind), pressure, place, late, held, did });
            }
            Seen::Up { id, place, doing } => {
                let said = did.unwrap_or(doing.0);
                self.lifted(now, id, What::Up, said, doing.1 || did.is_some(), place);
            }
            Seen::TakenBack { id, doing } => self.lifted(now, id, What::TakenBack, doing.0, true, NOWHERE),
            Seen::Pointers(live) => self.lost(now, |id| !live.contains(&id)),
            Seen::Gone(gone) => self.lost(now, |id| gone.contains(&id)),
        }
        self.did(did);
        if self.pointers_down() > 0 {
            return Noted::default();
        }
        let Some(press) = self.press.take() else { return Noted::default() };
        if press.did.is_some() {
            return Noted::default();
        }
        self.nothing_unsaid += 1;
        let due = self.nothing_told.is_none_or(|told| now.saturating_duration_since(told) >= NOTHING_EVERY);
        let nothing = due.then(|| {
            self.nothing_told = Some(now);
            let more = std::mem::take(&mut self.nothing_unsaid).saturating_sub(1);
            nothing_line(&press, now, more)
        });
        Noted { nothing, write: press.pointers >= 2 }
    }

    /// The press under way did `did`, if anything.
    fn did(&mut self, did: Option<&'static str>) {
        if let (Some(d), Some(press)) = (did, self.press.as_mut()) {
            press.did.get_or_insert(d);
        }
    }

    /// The pointers down that `gone` says lost their lifts, let go of at `now`.
    fn lost(&mut self, now: Instant, gone: impl Fn(u64) -> bool) {
        let ids = self.down;
        for (id, _, _) in ids.into_iter().flatten().filter(|(id, _, _)| gone(*id)) {
            self.lifted(now, id, What::Lost, "", false, NOWHERE);
        }
    }

    /// Pointer `id` lifted (`what` says how) at `now` doing `did` (`something`: anything), last at
    /// `place`.
    fn lifted(&mut self, now: Instant, id: u64, what: What, did: &'static str, something: bool, place: (f32, f32)) {
        let (kind, held) = match self.let_go(id) {
            Some((kind, since)) => (Some(kind), now.saturating_duration_since(since)),
            None => (None, Duration::ZERO),
        };
        if let Some(press) = self.press.as_mut() {
            if something {
                press.did.get_or_insert(did);
            }
            press.last = did;
            if what == What::TakenBack {
                press.did.get_or_insert("taken back by the system");
            }
        }
        self.push(Entry { at: now, what, id, kind, pressure: 0.0, place, late: f32::NAN, held, did });
    }

    /// What the log says of the ring at `now` (`why`: what for), if anything is to be said: the
    /// entries not yet written (the newest [`WRITE_MOST`]), unless one was written within
    /// [`WRITE_EVERY`]; or, `recent` (a crash), the newest whether written or not. Marked written.
    pub(crate) fn said(&mut self, now: Instant, why: &str, recent: bool) -> Option<String> {
        if !recent && self.last_write.is_some_and(|w| now.saturating_duration_since(w) < WRITE_EVERY) {
            return None;
        }
        let oldest = self.noted.saturating_sub(KEPT as u64);
        let from = if recent { oldest } else { self.written.max(oldest) };
        let shown = self.noted.saturating_sub(WRITE_MOST as u64).max(from);
        if shown >= self.noted {
            return None;
        }
        let left_out = shown - from;
        let entries: Vec<Entry> = (shown..self.noted)
            .filter_map(|i| usize::try_from(i % KEPT as u64).ok())
            .filter_map(|i| self.entries.get(i).copied().flatten())
            .collect();
        self.written = self.noted;
        self.last_write = Some(now);
        let n = entries.len();
        let older = if left_out > 0 { format!(", {left_out} before them left out") } else { String::new() };
        let mut out = format!("the last {n} touches ({} in this run so far{older}), oldest first, {why}:", self.noted);
        for e in &entries {
            let ago = now.saturating_duration_since(e.at).as_secs_f32();
            let _ = write!(out, "\n    -{ago:.1} s  ");
            tell_entry(e, &mut out);
        }
        Some(out)
    }
}

/// No place known.
const NOWHERE: (f32, f32) = (f32::NAN, f32::NAN);

/// A pointer's kind, as the log says it.
fn kind_said(kind: Option<PointerKind>) -> &'static str {
    match kind {
        Some(PointerKind::Touch) => "finger",
        Some(PointerKind::Pen) => "pen",
        Some(PointerKind::Mouse) => "mouse",
        None => "pointer",
    }
}

/// `place` as the log says it: " at x,y px" (to [`PLACE_STEP`]), nothing where it isn't known.
fn place_said(place: (f32, f32)) -> String {
    if !(place.0.is_finite() && place.1.is_finite()) {
        return String::new();
    }
    let step = |v: f32| (v / PLACE_STEP).round() as i64 * PLACE_STEP as i64;
    format!(" at {},{} px", step(place.0), step(place.1))
}

/// How late after its event a touch was taken, as the log says it: nothing where it isn't known.
fn late_said(late: f32) -> String {
    if late.is_finite() { format!(", taken {late:.1} ms after its event") } else { String::new() }
}

/// What entry `e` says.
fn tell_entry(e: &Entry, out: &mut String) {
    let kind = kind_said(e.kind);
    let place = place_said(e.place);
    let held = e.held.as_millis();
    let _ = match e.what {
        What::Down => {
            let pressure =
                if e.kind == Some(PointerKind::Pen) { format!(", pressure {:.2}", e.pressure) } else { String::new() };
            write!(out, "down #{} {kind}{pressure}{place}{}", e.id, late_said(e.late))
        }
        What::Up => write!(out, "up #{} {kind}{place} after {held} ms: {}", e.id, e.did),
        What::TakenBack => write!(out, "taken back by the system #{} {kind} after {held} ms: {}", e.id, e.did),
        What::Lost => write!(out, "#{} {kind}'s lift never came, after {held} ms", e.id),
    };
}

/// The line of a press that started nothing, at `now`, with `more` such since the last line.
fn nothing_line(press: &Press, now: Instant, more: u32) -> String {
    let held = now.saturating_duration_since(press.since).as_millis();
    let pointers = if press.pointers > 1 { format!(", {} pointers", press.pointers) } else { String::new() };
    let more = if more > 0 { format!(" ({more} more since the last such line)") } else { String::new() };
    let last = if press.last.is_empty() { String::new() } else { format!(" ({})", press.last) };
    format!(
        "a press started nothing: a {}{} for {held} ms{pointers}{}{last}{more}",
        kind_said(Some(press.kind)),
        place_said(press.place),
        late_said(press.late)
    )
}

/// The app's ring.
static RING: Mutex<Ring> = Mutex::new(Ring::new());

/// Something waits in the ring to be written (see [`write_wanted`]).
static PENDING: AtomicBool = AtomicBool::new(false);

/// `f` on the ring: the app's, or a test's own while its thread captures (see [`capture`]); none
/// where the app's is held elsewhere and `wait` is false.
fn on_ring<R>(wait: bool, f: impl FnOnce(&mut Ring) -> R) -> Option<R> {
    #[cfg(test)]
    let f = match capture::on_ring(f) {
        Ok(r) => return Some(r),
        Err(f) => f,
    };
    let mut ring = if wait {
        RING.lock().unwrap_or_else(PoisonError::into_inner)
    } else {
        match RING.try_lock() {
            Ok(ring) => ring,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        }
    };
    Some(f(&mut ring))
}

/// Whether this thread captures what the ring says (only tests do: see [`capture`]).
#[cfg(not(test))]
fn capturing() -> bool {
    false
}

/// Something waits in the ring to be written.
fn pend() {
    if !capturing() {
        PENDING.store(true, Ordering::Release);
    }
}

/// `text` into the log (or, while the thread captures, among its lines).
fn tell(text: &str) {
    #[cfg(test)]
    if capture::told(text) {
        return;
    }
    log::info!(target: "touches", "{text}");
}

/// The touches took `seen` (as read before they took it), doing `did` with it beyond what its
/// pointer was doing: noted; the line of a press that started nothing, and the ring after a
/// gesture that did nothing, wait for [`write_wanted`]. With neither, nothing (a move).
pub(crate) fn took(seen: Option<Seen>, did: Option<&'static str>) {
    if seen.is_none() && did.is_none() {
        return;
    }
    let now = Instant::now();
    let waits = on_ring(true, |ring| {
        let noted = ring.note(now, seen, did);
        if noted.nothing.is_some() {
            ring.nothing = noted.nothing;
        }
        if noted.write {
            ring.wanted = Some("after a gesture that did nothing");
        }
        ring.nothing.is_some() || ring.wanted.is_some()
    });
    if waits == Some(true) {
        pend();
    }
}

/// Asks for the ring to be written (`why`: what for) once nothing holds the session (see
/// [`write_wanted`]).
pub(crate) fn want(why: &'static str) {
    on_ring(true, |ring| ring.wanted = Some(why));
    pend();
}

/// Writes what waits to be written: the line of a press that started nothing, and the ring if a
/// write was asked for (see [`want`]). Called with the session let go; costs a load where nothing
/// waits.
pub(crate) fn write_wanted() {
    if !capturing() && !PENDING.swap(false, Ordering::AcqRel) {
        return;
    }
    let now = Instant::now();
    let texts = on_ring(false, |ring| {
        let nothing = ring.nothing.take();
        let written = ring.wanted.take().and_then(|why| ring.said(now, why, false));
        (nothing, written)
    });
    match texts {
        Some((nothing, written)) => {
            for text in nothing.iter().chain(written.iter()) {
                tell(text);
            }
        }
        // (held elsewhere: the next call)
        None => pend(),
    }
}

/// Writes the entries not yet written into the log (`why`: what for), unless the ring was written
/// lately (see [`WRITE_EVERY`]); never waits for the ring.
pub(crate) fn write(why: &str) {
    let now = Instant::now();
    if let Some(text) = on_ring(false, |ring| ring.said(now, why, false)).flatten() {
        tell(&text);
    }
}

/// The newest entries as the app crashes (`why`), written before or not, for the crash's lines;
/// none where there are none (or the ring is held).
pub(crate) fn recent(why: &str) -> Option<String> {
    let now = Instant::now();
    on_ring(false, |ring| ring.said(now, why, true)).flatten()
}

/// The ring and its lines on a thread while it captures them (tests): a ring of its own, its lines
/// kept.
#[cfg(test)]
pub(crate) mod capture {
    use std::cell::RefCell;

    use super::Ring;

    thread_local! {
        static CAPTURED: RefCell<Option<(Box<Ring>, Vec<String>)>> = const { RefCell::new(None) };
    }

    /// What `f` does, and the lines the ring told on this thread meanwhile, from a ring of its own.
    pub(crate) fn captured<T>(f: impl FnOnce() -> T) -> (T, Vec<String>) {
        CAPTURED.with(|c| *c.borrow_mut() = Some((Box::new(Ring::new()), Vec::new())));
        let out = f();
        let lines = CAPTURED.with(|c| c.borrow_mut().take()).map(|(_, lines)| lines).unwrap_or_default();
        (out, lines)
    }

    /// Whether this thread captures what the ring says.
    pub(super) fn capturing() -> bool {
        CAPTURED.with(|c| c.borrow().is_some())
    }

    /// `f` on this thread's ring if it captures; else `f` back.
    pub(super) fn on_ring<R, F: FnOnce(&mut Ring) -> R>(f: F) -> Result<R, F> {
        CAPTURED.with(|c| match c.borrow_mut().as_mut() {
            Some((ring, _)) => Ok(f(ring)),
            None => Err(f),
        })
    }

    /// `text` kept if this thread captures; whether it did.
    pub(super) fn told(text: &str) -> bool {
        CAPTURED.with(|c| match c.borrow_mut().as_mut() {
            Some((_, lines)) => {
                lines.push(text.to_owned());
                true
            }
            None => false,
        })
    }
}

#[cfg(test)]
#[path = "touch_ring/tests.rs"]
mod tests;
