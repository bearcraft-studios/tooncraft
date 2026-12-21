//! What a stroke's line in the log says of its lag, after how it ended (see [`super::input`]): the
//! brush and its size, how long its samples took from coming in to the frame that first showed
//! them painted (median, 95th percentile, most), the frames made while it was laid (how many, their
//! median and slowest time), the most samples waiting in the queue at once and how many a frame
//! showed, the time its stamps took to lay a frame on the processor and on the GPU, and how much of
//! it was still to be laid as the pen lifted and how long after that it was. Then the two
//! ends the app doesn't see itself: from each sample's event (the pen's or the finger's, as the
//! system timed it) to the app's taking it, and from each frame's being handed over to its showing
//! on the screen, with the whole way from the pen to the screen; where the platform can't tell
//! either, the line says so.
//!
//! A sample counts as shown by the first frame made once its paint was laid, not by the first made
//! once it was taken in: a wet brush's, a smudge's and Liquify's wait for the rest of their
//! sixtieth of a second's (see `crate::editor::WET_FRAME`), a guided stroke's for its line to be chosen, and a
//! picture made away from the session (an effect's, Liquify's) shows the stroke as it was when its
//! making began. Nothing else of a stroke waits past the frame that takes it in: stamps are laid as
//! their samples are taken in, those laid on the GPU read back before going on, and the lift lays
//! all that is left. What no frame had shown by then is said in the line, and the frame showing it
//! tells how long after the lift it did where that took long.
//!
//! An event's time is the system's own: Android hands each sample over with how long before that
//! the system timed it (its `MotionEvent` times; see [`event_age_ms`]). The desktop times its input
//! as it takes it, so it has no earlier time to tell. When a frame shows on the screen is worked
//! out from the screen's refreshes where the system tells them (Android 13 and later; an estimate,
//! said so: see [`super::on_screen`]).
//!
//! Cheap enough to watch every sample: a sample costs the push of the time it came, a frame a pass
//! over the samples it shows; the middles are worked out once, as the stroke ends.

use std::time::Duration;

use super::input::short;
use super::on_screen::OnScreen;

/// The most samples' delays and frames' times a stroke keeps for its middles (a 240 Hz pen's four
/// and a half minutes); its counts and most go on past them.
const KEPT: usize = 1 << 16;

/// A stroke whose whole way from the pen to the screen took longer than this at its 95th
/// percentile lagged: the touches' last presses and lifts go in the log after its line (see
/// [`super::touch_ring`]).
pub(crate) const LAGGED_MS: f32 = 100.0;

/// The oldest an event is believed to be as it is handed over (seconds): older, its time is on
/// another clock.
const AGE_MOST: f32 = 60.0;

/// Whether the interface times every event it hands over from the system's own time of it (as
/// Android's does), so that a wait of none is a true one.
const EVERY_EVENT_TIMED: bool = cfg!(target_os = "android");

/// How long before it was handed over an input event came (ms), as the interface measured it
/// from the system's own time of it (`ago`, seconds), where that is believed: not a number where
/// it isn't. A wait of none is believed only where every event is timed (Android, at a
/// millisecond's grain before Android 14, so none is a true wait there); elsewhere it means the
/// time wasn't known.
pub(crate) fn event_age_ms(ago: f32) -> f32 {
    let timed = ago > 0.0 || (EVERY_EVENT_TIMED && ago >= 0.0);
    if ago.is_finite() && ago <= AGE_MOST && timed { ago * 1000.0 } else { f32::NAN }
}

/// Times kept for their middles: the first [`KEPT`], with how many and the most of all.
#[derive(Debug, Default)]
struct Times {
    kept: Vec<f32>,
    count: u32,
    most: f32,
}

impl Times {
    fn add(&mut self, ms: f32) {
        self.count = self.count.saturating_add(1);
        self.most = self.most.max(ms);
        if self.kept.len() < KEPT {
            self.kept.push(ms);
        }
    }

    /// The median and the 95th percentile (nearest-rank).
    fn middles(&mut self) -> (f32, f32) {
        (percentile(&mut self.kept, 0.5), percentile(&mut self.kept, 0.95))
    }

    /// `21 ms median, 38 ms p95, 64 ms at most`.
    fn said(&mut self) -> String {
        let (median, p95) = self.middles();
        format!("{} ms median, {} ms p95, {} ms at most", short(median), short(p95), short(self.most))
    }

    fn clear(&mut self) {
        self.kept.clear();
        self.count = 0;
        self.most = 0.0;
    }
}

/// What a frame shows of the stroke: how many of the first samples waiting, and whether the end of
/// the last one whose pen lifted.
#[derive(Clone, Copy, Debug)]
struct Mark {
    samples: usize,
    end: bool,
}

/// What a stroke's end tells: the words of its lag, and whether it lagged (see [`LAGGED_MS`]).
#[derive(Debug, PartialEq)]
pub(crate) struct Ended {
    pub(crate) words: String,
    pub(crate) lagged: bool,
}

/// A stroke's lag as it is laid (see the module's note): told of its samples as they are taken
/// in, of each frame as it is gathered and as it is shown.
#[derive(Debug, Default)]
pub(crate) struct StrokeLag {
    /// The stroke's pointer while one is laid, its kind as the log names it, and its brush (name
    /// and size in pixels) when it paints.
    pointer: Option<u64>,
    kind: &'static str,
    brush: Option<(String, f32)>,
    /// What the brush lays: its mode and the shape it stamps.
    lays: Option<String>,
    /// When the samples taken into the stroke and not yet shown came (the session's clock,
    /// seconds) and how long before that their events came (ms; not a number where it isn't
    /// known), what the frame being gathered showed of them as its pictures' making began, and
    /// what the frame being made shows (none while no frame of the stroke is being made).
    waiting: Vec<(f64, f32)>,
    gathering: Option<Mark>,
    gathered: Option<Mark>,
    /// Each sample's time from coming to being shown (ms); each frame's time.
    delays: Times,
    frames: Times,
    /// The most samples waiting in the queue at once.
    queued_most: usize,
    /// The stamps' clock as the stroke began (the processor's, the GPU's).
    stamps_from: (Duration, Duration),
    /// The event being taken in: its pointer, and how long after its event it came (ms).
    coming: Option<(u64, f32)>,
    /// The lift being taken in: its pointer, when it came, and how many samples were to be laid
    /// still. When the last stroke's lift came, until a frame shows its end.
    lift: Option<(u64, f64, usize)>,
    ending: Option<f64>,
    /// From each of the stroke's events to the app's taking it (the one beginning it to its
    /// lift); from each frame's being handed over to its showing on the screen; from each sample's
    /// event to the screen showing it; whether any frame's showing was only estimated.
    to_app: Times,
    to_screen: Times,
    pen_to_screen: Times,
    estimated: bool,
}

impl StrokeLag {
    /// A stroke began with pointer `pointer` (of `kind`, as the log names it), with `brush` when it
    /// paints; `stamps` is the stamps' clock now (see `tooncraft_engine::paint::stamps_time`).
    pub(crate) fn began(
        &mut self,
        pointer: u64,
        kind: &'static str,
        brush: Option<(String, f32)>,
        stamps: (Duration, Duration),
    ) {
        self.forget();
        self.pointer = Some(pointer);
        self.kind = kind;
        self.brush = brush;
        self.stamps_from = stamps;
        // (the event beginning it came its time after its own)
        if let Some((_, age)) = self.coming.filter(|&(p, age)| p == pointer && age.is_finite()) {
            self.to_app.add(age);
        }
    }

    /// What the brush of the stroke just begun lays.
    pub(crate) fn lays(&mut self, words: String) {
        self.lays = Some(words);
    }

    /// An event of pointer `pointer` that came `age` ms after the system timed it (see
    /// [`event_age_ms`]) is being taken in: its way to the app counts for the stroke under way
    /// when it is its pointer's (its lift's too), or for the one it begins.
    pub(crate) fn event_came(&mut self, pointer: u64, age: f32) {
        self.coming = Some((pointer, age));
        if self.pointer == Some(pointer) && age.is_finite() {
            self.to_app.add(age);
        }
    }

    /// A sample of pointer `pointer` that came at `arrived` (the session's clock), its event
    /// `age` ms before (see [`event_age_ms`]), was taken in: one of the stroke's when it is its
    /// pointer's, waiting to be shown.
    pub(crate) fn taken(&mut self, pointer: u64, arrived: f64, age: f32) {
        self.coming = None;
        self.lift = None;
        if self.pointer != Some(pointer) || !arrived.is_finite() {
            return;
        }
        if self.waiting.len() < KEPT {
            self.waiting.push((arrived, age));
        }
    }

    /// `waiting` samples waited in the queue to be taken in together.
    pub(crate) fn queued(&mut self, waiting: usize) {
        if self.pointer.is_some() {
            self.queued_most = self.queued_most.max(waiting);
        }
    }

    /// The lift of pointer `pointer` came at `at` (the session's clock) with `queued` samples of its
    /// stroke still to be laid, and is being taken in.
    pub(crate) fn lifting(&mut self, pointer: u64, at: f64, queued: usize) {
        self.lift = Some((pointer, at, queued));
    }

    /// The lift left nothing a frame still has to show.
    pub(crate) fn nothing_to_show(&mut self) {
        self.ending = None;
    }

    /// What a frame made now shows: the samples taken in but for the last `unlaid`, whose paint is
    /// still to be laid (see `Editor::samples_unlaid`).
    fn mark(&self, unlaid: usize) -> Option<Mark> {
        let end = self.ending.is_some();
        (end || self.pointer.is_some()).then(|| Mark { samples: self.waiting.len().saturating_sub(unlaid), end })
    }

    /// A frame begins to be gathered, the last `unlaid` samples still to be laid: what is made of it
    /// away from the session shows the stroke as it is now.
    pub(crate) fn gathering(&mut self, unlaid: usize) {
        self.gathering = self.mark(unlaid);
    }

    /// A frame is gathered: it shows the samples laid so far (all but the last `unlaid`), or, with
    /// something of it `made` away from the session, those laid as that began.
    pub(crate) fn gathered(&mut self, unlaid: usize, made: bool) {
        let began = self.gathering.take();
        self.gathered = if made { began } else { self.mark(unlaid) };
    }

    /// The frame last gathered was handed over (or drawn) at `now` (the session's clock), made in
    /// `took`; it shows on the screen as `on_screen` says, where that is known. How long after the
    /// lift the last stroke's end showed (ms), when this frame is the first to show it and that
    /// took longer than [`LAGGED_MS`].
    pub(crate) fn shown(&mut self, now: f64, took: Duration, on_screen: Option<OnScreen>) -> Option<f32> {
        let Mark { samples, end } = self.gathered.take()?;
        let late = self.ending.take_if(|_| end).map(|lift| ms_between(lift, on_screen.map_or(now, |s| s.at)));
        let late = late.filter(|ms| *ms > LAGGED_MS);
        if self.pointer.is_none() {
            return late;
        }
        let gathered = samples.min(self.waiting.len());
        for (arrived, age) in self.waiting.drain(..gathered) {
            self.delays.add(ms_between(arrived, now));
            if let Some(screen) = on_screen
                && age.is_finite()
            {
                self.pen_to_screen.add(ms_between(arrived, screen.at) + age);
            }
        }
        self.frames.add(took.as_secs_f32() * 1000.0);
        if let Some(screen) = on_screen {
            self.to_screen.add(ms_between(now, screen.at));
            self.estimated |= !screen.told;
        }
        late
    }

    /// The stroke ended at `now` (the session's clock; `stamps`, the stamps' clock then), all of it
    /// laid: what its line says of its lag and whether it lagged, and it is forgotten, but for its
    /// end still to be shown. None when no stroke was being watched.
    pub(crate) fn ended(&mut self, now: f64, stamps: (Duration, Duration)) -> Option<Ended> {
        let pointer = self.pointer?;
        let lift = self.lift.filter(|(p, ..)| *p == pointer).map(|(_, at, queued)| {
            // (the oldest sample no frame has shown, as far back as its event where that is known)
            let oldest = self
                .waiting
                .first()
                .map_or(0.0, |&(arrived, age)| ms_between(arrived, now) + if age.is_finite() { age } else { 0.0 });
            Lift { at, queued, laid: ms_between(at, now), unshown: self.waiting.len(), oldest }
        });
        let words = self.words(stamps, lift.as_ref());
        let after = lift.as_ref().map_or(0.0, |l| l.laid.max(l.oldest));
        let lagged = self.whole_p95().max(after) > LAGGED_MS;
        self.forget();
        self.ending = lift.map(|l| l.at);
        Some(Ended { words, lagged })
    }

    /// The 95th percentile of the whole way from the pen to the screen, or as much of it as is
    /// known: from the event to the app and on to the frame shown, else from the app on.
    fn whole_p95(&mut self) -> f32 {
        if self.pen_to_screen.count > 0 {
            return self.pen_to_screen.middles().1;
        }
        let to_app = if self.to_app.count > 0 { self.to_app.middles().1 } else { 0.0 };
        to_app + self.delays.middles().1
    }

    /// `“Pencil” at 12 px; pen to paint 21 ms median, 38 ms p95, 64 ms at most; 84 frames, 9.2 ms
    /// median, 31 ms slowest; at most 12 samples waiting at once, 2.5 a frame; stamps 4.1 ms a
    /// frame on the processor, 0.0 ms on the GPU; 6 samples queued at the lift, all laid 9.5 ms
    /// after it, the last 8 not shown yet (the oldest 24 ms old); event to app 3.0 ms median, 4.0 ms
    /// p95, 9.0 ms at most; on screen 26 ms after handed over (median, estimated); pen to screen
    /// 32 ms median, 45 ms p95, 70 ms at most`.
    fn words(&mut self, stamps: (Duration, Duration), lift: Option<&Lift>) -> String {
        let mut parts = Vec::with_capacity(9);
        if let Some((name, size)) = &self.brush {
            let lays = self.lays.as_deref().map_or_else(String::new, |w| format!(", {w}"));
            parts.push(format!("“{name}” at {} px{lays}", short(*size)));
        }
        if self.delays.count > 0 {
            parts.push(format!("{} to paint {}", self.kind, self.delays.said()));
        } else {
            parts.push(format!("{} to paint: no sample shown while it was laid", self.kind));
        }
        let frames = self.frames.count;
        if frames > 0 {
            parts.push(format!(
                "{frames} frames, {} ms median, {} ms slowest",
                short(self.frames.middles().0),
                short(self.frames.most)
            ));
        } else {
            parts.push("no frame drawn while it was laid".to_owned());
        }
        let mut queue = format!("at most {} samples waiting at once", self.queued_most);
        if frames > 0 {
            queue.push_str(&format!(", {:.1} a frame", self.delays.count as f32 / frames as f32));
        }
        parts.push(queue);
        let cpu = stamps.0.saturating_sub(self.stamps_from.0).as_secs_f32() * 1000.0;
        let gpu = stamps.1.saturating_sub(self.stamps_from.1).as_secs_f32() * 1000.0;
        if frames > 0 {
            let per = frames as f32;
            parts.push(format!(
                "stamps {} ms a frame on the processor, {} ms on the GPU",
                short(cpu / per),
                short(gpu / per)
            ));
        } else {
            parts.push(format!("stamps {} ms on the processor, {} ms on the GPU", short(cpu), short(gpu)));
        }
        if let Some(lift) = lift {
            let mut said =
                format!("{} samples queued at the lift, all laid {} ms after it", lift.queued, short(lift.laid));
            if lift.unshown > 0 {
                let oldest = short(lift.oldest);
                said.push_str(&format!(", the last {} not shown yet (the oldest {oldest} ms old)", lift.unshown));
            }
            parts.push(said);
        }
        self.ends(&mut parts);
        parts.join("; ")
    }

    /// What the line says of the ends the app doesn't see itself: the events' way to it, and the
    /// frames' to the screen, with the whole way from the pen to the screen.
    fn ends(&mut self, parts: &mut Vec<String>) {
        if self.to_app.count > 0 {
            parts.push(format!("event to app {}", self.to_app.said()));
        } else {
            parts.push("event to app: no event times here".to_owned());
        }
        if self.to_screen.count == 0 {
            parts.push("on screen: no refresh times here".to_owned());
            return;
        }
        // (estimated: at the refresh after the compositor's latch that takes the frame)
        let how = if self.estimated { "estimated" } else { "as told" };
        let median = self.to_screen.middles().0;
        parts.push(format!("on screen {} ms after handed over (median, {how})", short(median)));
        if self.pen_to_screen.count > 0 {
            parts.push(format!("{} to screen {}", self.kind, self.pen_to_screen.said()));
        } else {
            parts.push(format!("{} to screen: no event times", self.kind));
        }
    }

    /// Ready for the next stroke (what it holds kept, emptied).
    fn forget(&mut self) {
        self.pointer = None;
        self.brush = None;
        self.lays = None;
        self.waiting.clear();
        self.gathering = None;
        self.gathered = None;
        self.delays.clear();
        self.frames.clear();
        self.queued_most = 0;
        self.to_app.clear();
        self.to_screen.clear();
        self.pen_to_screen.clear();
        self.estimated = false;
    }
}

/// How a stroke stood as its pen lifted at `at` (the session's clock): the samples still to be laid
/// then, how long after it they all were (ms), and the samples no frame had shown by then, with how
/// old the oldest was (ms).
#[derive(Debug)]
struct Lift {
    at: f64,
    queued: usize,
    laid: f32,
    unshown: usize,
    oldest: f32,
}

/// From `from` to `to` (the session's clock, seconds), ms; none when `to` isn't after it.
fn ms_between(from: f64, to: f64) -> f32 {
    ((to - from).max(0.0) * 1000.0) as f32
}

/// The `p` (0..1) nearest-rank percentile of `values` (sorted here), 0 when there are none.
fn percentile(values: &mut [f32], p: f32) -> f32 {
    values.sort_unstable_by(f32::total_cmp);
    let rank = (p * values.len() as f32).ceil() as usize;
    values.get(rank.saturating_sub(1)).copied().unwrap_or(0.0)
}

#[cfg(test)]
#[path = "stroke_lag/tests.rs"]
mod tests;
