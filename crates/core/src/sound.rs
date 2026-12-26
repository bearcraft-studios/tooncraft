//! What the speakers play: the scene's pieces of sound mixed from where playback is, kept in step
//! with the frames, and a frame's worth of sound while scrubbing.
//!
//! The interface's sound output pulls samples from a [`SoundOut`] on its own thread; the deck it
//! reads is set by the editor as playback starts, loops, stops and as the frame is moved by hand.
//! Its clock is the scene's time in seconds: playback from frame `f` at the clip's rate (whole or
//! not) starts at `(f − 1) / rate`, as the picture does, ahead by the output's latency (what is
//! played now is heard that much later), and wraps where the picture wraps.
//!
//! The output tells when its samples are heard (a device's timestamp: frame `n` heard at time `t`;
//! or, telling nothing, a latency reckoned from its buffer), so the deck knows how much of a
//! play's sound has been heard at any moment: the latency it starts ahead by is measured from
//! that, and playback's picture follows it while sound plays ([`Deck::heard`]).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use parking_lot::Mutex;
use tooncraft_engine::audio::mix::{Piece, Volume, mix};
use tooncraft_engine::audio::{self, AudioUse, VOLUME};
use tooncraft_engine::groups;
use tooncraft_engine::playback::LoopMode;
use tooncraft_engine::project::{Clip, DrawingLayer, Id, Project};

/// The output's channels.
pub const CHANNELS: u16 = 2;
/// The rate the output runs at unless the interface says otherwise: the sounds' own.
pub const DEFAULT_RATE: u32 = audio::RATE;

/// The pieces of sound scene `clip` of `project` plays over all its frames (see [`pieces_in`]).
pub fn pieces(project: &Project, clip: &Clip) -> Vec<Piece> {
    pieces_in(project, clip, 1, clip.length())
}

/// Whether `clip` has sound: a sound row of its own or in a symbol its drawings show, however deep
/// (muted or not).
pub fn has_sound(project: &Project, clip: &Clip) -> bool {
    fn any(project: &Project, clip: &Clip, chain: &mut Vec<Id>) -> bool {
        if clip.layers.iter().any(|r| r.sound) {
            return true;
        }
        let used = clip.layers.iter().flat_map(|r| &r.drawings).flat_map(|d| &d.layers);
        let mut used: Vec<Id> = used.filter_map(|l| l.symbol.as_ref().map(|u| u.clip)).collect();
        used.sort_unstable();
        used.dedup();
        for id in used {
            if chain.contains(&id) || chain.len() > MOST_NESTED {
                continue;
            }
            let Some(s) = project.symbol(id) else { continue };
            chain.push(id);
            let found = any(project, &s.clip, chain);
            chain.pop();
            if found {
                return true;
            }
        }
        false
    }
    any(project, clip, &mut vec![clip.id])
}

/// How deep symbols inside symbols are heard.
const MOST_NESTED: usize = 8;

/// How far apart two times may be and still be one (seconds).
const SAME_TIME: f64 = 1e-6;

/// The pieces of sound scene `clip` of `project` plays over its frames `first..=last` (from 1),
/// as each frame hears them. A frame hears, for one frame's time from its start:
/// - each sound row that shows then (not muted, not hidden, the groups round it showing) from
///   where its drawing is at the frame the row shows (looping groups round it applied): frame
///   `f` of a drawing from `s` with offset `o` from `(f − s + o) / fps` seconds into its sound;
/// - what the symbols its picture rows show hear (not muted), at the frame of their clip they are
///   at then: at the clip's own rate between frames, one clip frame a frame, as Time keys say,
///   round and round or back and forth; the sound itself always runs at its own speed.
///
/// Where one frame's sound runs on into the next's they are one piece; where it jumps (a loop
/// starting over, a symbol at another rate, a Time key) each frame's sound is a piece of its own,
/// one frame long.
pub fn pieces_in(project: &Project, clip: &Clip, first: u32, last: u32) -> Vec<Piece> {
    let mut hearing = Hearing { project, rows: HashMap::new() };
    let mut out = Vec::new();
    if !hearing.audible(clip) {
        return out;
    }
    let rate = clip.rate();
    let seconds = 1.0 / rate;
    let mut open: HashMap<Vec<Id>, Open> = HashMap::new();
    let mut slices = Vec::new();
    for frame in first.max(1)..=last {
        slices.clear();
        hearing.slices(clip, f64::from(frame), seconds, &mut vec![clip.id], &mut Vec::new(), &mut slices);
        for s in slices.drain(..) {
            match open.get_mut(&s.voice) {
                Some(o) if o.until == frame && (o.next_from - s.from).abs() < SAME_TIME => {
                    o.frames += 1;
                    o.until = frame.saturating_add(1);
                    o.next_from = s.from + seconds;
                    o.gains.push(s.gains.1);
                }
                _ => {
                    let new = Open {
                        pcm: s.pcm,
                        start: frame,
                        frames: 1,
                        until: frame.saturating_add(1),
                        from: s.from,
                        next_from: s.from + seconds,
                        gains: vec![s.gains.0, s.gains.1],
                    };
                    if let Some(done) = open.insert(s.voice, new) {
                        out.push(done.piece(rate));
                    }
                }
            }
        }
        // voices not heard on this frame end
        let ended: Vec<Vec<Id>> = open.iter().filter(|(_, o)| o.until <= frame).map(|(k, _)| k.clone()).collect();
        for k in ended {
            if let Some(done) = open.remove(&k) {
                out.push(done.piece(rate));
            }
        }
    }
    out.extend(open.into_values().map(|o| o.piece(rate)));
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    out
}

/// One frame's sound of one sound layer: which (the symbol layers it is heard through, then its
/// own), where in its sound it starts, and its gain at the frame's start and end.
struct Slice {
    voice: Vec<Id>,
    pcm: Arc<audio::Pcm>,
    from: f64,
    gains: (f32, f32),
}

/// A piece being gathered, frame by frame.
struct Open {
    pcm: Arc<audio::Pcm>,
    /// Its first scene frame, how many it runs for and the frame it would go on at.
    start: u32,
    frames: u32,
    until: u32,
    /// Where in the sound it starts, and where it would go on.
    from: f64,
    next_from: f64,
    /// Its gain at the start of each of its frames and at the end of the last.
    gains: Vec<f32>,
}

impl Open {
    fn piece(self, rate: f64) -> Piece {
        let first = self.gains.first().copied().unwrap_or(1.0);
        let volume = if self.gains.iter().all(|g| *g == first) {
            Volume::plain(first)
        } else {
            Volume { rate, values: self.gains, skip: 0.0 }
        };
        Piece {
            pcm: self.pcm,
            at: f64::from(self.start.max(1) - 1) / rate,
            from: self.from,
            length: f64::from(self.frames) / rate,
            volume,
        }
    }
}

/// What a walk through the clips knows: for each clip met, the rows of it that can be heard.
struct Hearing<'a> {
    project: &'a Project,
    rows: HashMap<Id, Vec<bool>>,
}

impl Hearing<'_> {
    /// Whether anything in `clip` can be heard (see [`Hearing::heard_rows`]).
    fn audible(&mut self, clip: &Clip) -> bool {
        self.heard_rows(clip, &mut vec![clip.id]).iter().any(|h| *h)
    }

    /// Which rows of `clip` can be heard: sound rows that aren't muted and rows holding symbols
    /// whose clips can be, shown with every group round them (a clip already in `chain`, or deeper
    /// than [`MOST_NESTED`], can't be).
    fn heard_rows(&mut self, clip: &Clip, chain: &mut Vec<Id>) -> Vec<bool> {
        if let Some(rows) = self.rows.get(&clip.id) {
            return rows.clone();
        }
        let mut rows = Vec::with_capacity(clip.layers.len());
        for (i, row) in clip.layers.iter().enumerate() {
            let shown = row.visible
                && groups::ancestors(&clip.layers, i).iter().all(|&g| clip.layers.get(g).is_some_and(|r| r.visible));
            let heard = shown
                && if row.sound {
                    !row.muted
                } else if row.is_group() || chain.len() > MOST_NESTED {
                    false
                } else {
                    let used: Vec<Id> = row
                        .drawings
                        .iter()
                        .flat_map(|d| &d.layers)
                        .filter_map(|l| l.symbol.as_ref().filter(|u| l.visible && !u.muted).map(|u| u.clip))
                        .collect();
                    let mut any = false;
                    for id in used {
                        if any || chain.contains(&id) {
                            continue;
                        }
                        let Some(s) = self.project.symbol(id) else { continue };
                        chain.push(id);
                        any = self.heard_rows(&s.clip, chain).iter().any(|h| *h);
                        chain.pop();
                    }
                    any
                };
            rows.push(heard);
        }
        self.rows.insert(clip.id, rows.clone());
        rows
    }

    /// What `clip` hears at its frame `frame` (from 1, not whole between frames) for `seconds`,
    /// heard through the symbol layers `voice` names.
    fn slices(
        &mut self,
        clip: &Clip,
        frame: f64,
        seconds: f64,
        chain: &mut Vec<Id>,
        voice: &mut Vec<Id>,
        out: &mut Vec<Slice>,
    ) {
        let heard = self.heard_rows(clip, chain);
        if !heard.iter().any(|h| *h) {
            return;
        }
        let fps = clip.rate();
        let whole = if frame.is_finite() { frame.floor().clamp(1.0, f64::from(u32::MAX)) } else { 1.0 };
        let part = (frame - whole).clamp(0.0, 1.0);
        // the frame each row shows, its looping groups applied
        let times = if clip.layers.iter().any(|r| r.is_group()) {
            clip.row_frames(whole as u32)
        } else {
            vec![Some(whole as u32); clip.layers.len()]
        };
        for ((row, time), heard) in clip.layers.iter().zip(times).zip(heard) {
            let Some(at) = time.filter(|_| heard) else { continue };
            let Some(d) = row.drawings.iter().find(|d| d.covers(at)) else { continue };
            let local = f64::from(at - d.start) + part;
            for l in &d.layers {
                if row.sound {
                    let Some(a) = &l.audio else { continue };
                    let sound = self.project.sounds.iter().find(|s| s.id == a.sound);
                    let Some(pcm) = sound.and_then(|s| s.pcm.clone()) else { continue };
                    voice.push(l.id);
                    out.push(Slice {
                        voice: voice.clone(),
                        pcm,
                        from: (local + f64::from(a.offset)) / fps,
                        gains: (gain_at(l, a, local), gain_at(l, a, local + seconds * fps)),
                    });
                    voice.pop();
                    continue;
                }
                let Some(u) = l.symbol.as_ref().filter(|u| l.visible && !u.muted) else { continue };
                if chain.contains(&u.clip) || chain.len() > MOST_NESTED {
                    continue;
                }
                let Some(s) = self.project.symbol(u.clip) else { continue };
                let f = u.time_at(&l.keyframes, local, clip.rate(), s.clip.rate(), s.clip.length());
                chain.push(u.clip);
                voice.push(l.id);
                self.slices(&s.clip, f, seconds, chain, voice, out);
                voice.pop();
                chain.pop();
            }
        }
    }
}

/// Sound layer `l`'s gain `local` frames into its drawing (not whole): its volume, or its keys'
/// gains at the whole frames round it, straight between them.
fn gain_at(l: &DrawingLayer, a: &AudioUse, local: f64) -> f32 {
    let Some(c) = l.keyframes.channel(VOLUME).filter(|c| !c.keys.is_empty()) else { return audio::gain(a.volume) };
    let x = if local.is_finite() { local.max(0.0) } else { 0.0 };
    let i = x.floor();
    let g = |f: f64| audio::gain(c.float_at(f as i64).unwrap_or(a.volume));
    let (g0, g1) = (g(i), g(i + 1.0));
    g0 + (g1 - g0) * (x - i) as f32
}

/// Where the deck is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Run {
    /// Nothing to play.
    Still,
    /// Playing from `at` (scene seconds) up to `hi`, then round to `lo` again, or back and forth
    /// (silent on the way back, which doesn't show the ends twice: a `frame` shorter), or
    /// stopping; `back` is what is left of the way back.
    Playing { at: f64, lo: f64, hi: f64, looping: Option<LoopMode>, back: f64, frame: f64 },
    /// A frame's worth while scrubbing: from `at` to `end`.
    Snippet { at: f64, end: f64 },
}

/// When the output hears a sample: its frame `index` (counted from the first the deck gave it)
/// is heard at time `at` (the deck's clock, seconds), as the device `told` at `given`, or as
/// reckoned from the latency when it tells nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Anchor {
    index: f64,
    at: f64,
    told: bool,
    given: f64,
}

/// A play's place on the output: playback's run it goes with, the output frame its first sample
/// went out as, and how far ahead of the picture's start it began (seconds).
#[derive(Clone, Copy, Debug, PartialEq)]
struct PlayClock {
    run: u64,
    index: u64,
    lead: f64,
}

/// How much of a play's sound has been heard: playback's run it goes with, and the seconds heard,
/// counted from the run's first frame as the picture counts them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub run: u64,
    pub seconds: f64,
}

/// What the output last said of when it is heard, for the log: the latency (seconds from a sample
/// being given to it being heard) and whether the device told it (else it was reckoned).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Latency {
    pub seconds: f64,
    pub told: bool,
}

/// How long a device's word on when it is heard is taken (seconds); after that the latency is
/// reckoned again.
const TOLD_FRESH: f64 = 2.0;
/// How often the device is asked when it is heard (seconds).
const ASK_EVERY: f64 = 0.5;
/// The output taking nothing for longer than this (seconds) may have run dry: what it was told of
/// when it is heard no longer holds.
const GAP: f64 = 0.05;
/// How long after such a gap the device is asked at every piece (seconds): the gap itself is heard
/// only once what was queued before it has been.
const ASK_AFTER_GAP: f64 = 0.5;

/// The mixer the output reads.
#[derive(Debug)]
pub struct Deck {
    rate: u32,
    latency: f64,
    pieces: Vec<Piece>,
    run: Run,
    /// Output frames given out since the output was set.
    given: u64,
    /// When the output hears what it is given.
    anchor: Option<Anchor>,
    /// The play under way (or played out) and where it began on the output.
    clock: Option<PlayClock>,
    /// The output was set since [`Deck::take_new_output`] last looked.
    new_output: bool,
    /// When the output last took a piece, and until when the device is asked at each one.
    taken: Option<f64>,
    ask_until: f64,
}

impl Default for Deck {
    fn default() -> Deck {
        Deck {
            rate: DEFAULT_RATE,
            latency: 0.0,
            pieces: Vec::new(),
            run: Run::Still,
            given: 0,
            anchor: None,
            clock: None,
            new_output: false,
            taken: None,
            ask_until: f64::NEG_INFINITY,
        }
    }
}

impl Deck {
    /// Plays `pieces` from scene time `at` (seconds), within `lo..hi`, looping as `looping` says,
    /// the frames `frame` seconds long, with playback's run `run`, at time `now` (the deck's
    /// clock): ahead by the latency the output shows then (else as it was set).
    pub fn play(
        &mut self,
        pieces: Vec<Piece>,
        at: f64,
        lo: f64,
        hi: f64,
        looping: Option<LoopMode>,
        frame: f64,
        run: u64,
        now: f64,
    ) {
        self.pieces = pieces;
        let lead = self.queued(now).unwrap_or(self.latency);
        let at = (at + lead).max(0.0);
        self.run = Run::Playing { at, lo, hi: hi.max(lo), looping, back: 0.0, frame: frame.max(0.0) };
        self.clock = Some(PlayClock { run, index: self.given, lead });
        // ahead of the end by the latency: wrapped as the picture will be
        self.settle();
    }

    /// Plays one frame's worth (`seconds`) of `pieces` from scene time `at`.
    pub fn snippet(&mut self, pieces: Vec<Piece>, at: f64, seconds: f64) {
        self.pieces = pieces;
        self.run = Run::Snippet { at, end: at + seconds.max(0.0) };
        self.clock = None;
    }

    /// Plays nothing.
    pub fn stop(&mut self) {
        self.run = Run::Still;
        self.clock = None;
    }

    /// The device's word: output frame `index` (counted from the first it was given) is heard at
    /// time `at` (the deck's clock; past or to come), said at time `now`. Frames not given yet
    /// can't have been heard: such a word is left, and so is an old one from before the output ran
    /// dry or rested, by which more would have been heard by now than was given.
    pub fn presented(&mut self, index: f64, at: f64, now: f64) {
        let by_now = index + (now - at).max(0.0) * f64::from(self.rate.max(1));
        if by_now.is_finite() && index >= 0.0 && by_now <= self.given as f64 {
            self.anchor = Some(Anchor { index, at, told: true, given: now });
        }
    }

    /// Whether the device should be asked when it is heard (at time `now`): never told, or not
    /// for a while, or the output may have run dry just before.
    pub fn wants_told(&self, now: f64) -> bool {
        now < self.ask_until || !self.anchor.is_some_and(|a| a.told && now - a.given < ASK_EVERY)
    }

    /// The output frame heard at time `now` (not whole), none when it isn't known, or the output
    /// has heard everything it was given (no longer fed, or its word is old).
    fn heard_index(&self, now: f64) -> Option<f64> {
        let a = self.anchor?;
        let i = a.index + (now - a.at) * f64::from(self.rate.max(1));
        (i.is_finite() && i <= self.given as f64).then_some(i)
    }

    /// How long what is given now takes to be heard, at time `now` (none when not known).
    pub fn queued(&self, now: f64) -> Option<f64> {
        let i = self.heard_index(now)?;
        Some(((self.given as f64 - i) / f64::from(self.rate.max(1))).max(0.0))
    }

    /// The latency at time `now`, and whether the device told it.
    pub fn latency(&self, now: f64) -> Option<Latency> {
        let told = self.anchor.is_some_and(|a| a.told);
        self.queued(now).map(|seconds| Latency { seconds, told })
    }

    /// How much of the play under way has been heard at time `now`: none before its first sample
    /// is, when nothing is known of when the output hears, while still, or with nothing to hear
    /// (the picture keeps its own time then).
    pub fn heard(&self, now: f64) -> Option<Heard> {
        let c = self.clock?;
        if self.pieces.is_empty() {
            return None;
        }
        let into = self.heard_index(now)? - c.index as f64;
        (into >= 0.0).then(|| Heard { run: c.run, seconds: c.lead + into / f64::from(self.rate.max(1)) })
    }

    /// The pieces while playing goes on (after an edit).
    pub fn set_pieces(&mut self, pieces: Vec<Piece>) {
        self.pieces = pieces;
    }

    pub fn is_playing(&self) -> bool {
        self.run != Run::Still
    }

    /// Where the deck is in the scene, seconds (none while still).
    pub fn position(&self) -> Option<f64> {
        match self.run {
            Run::Still => None,
            Run::Playing { at, .. } | Run::Snippet { at, .. } => Some(at),
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The output's rate (frames a second) and how long what it is given takes to be heard (a
    /// reckoning, until the device tells): a new output, counted from its first frame.
    pub fn set_output(&mut self, rate: u32, latency: f64) {
        self.rate = rate.clamp(8_000, 192_000);
        self.latency = if latency.is_finite() { latency.clamp(0.0, 1.0) } else { 0.0 };
        self.given = 0;
        self.anchor = None;
        self.clock = None;
        self.new_output = true;
        self.taken = None;
        self.ask_until = f64::NEG_INFINITY;
    }

    /// Whether the output is another one since this was last asked.
    pub(crate) fn take_new_output(&mut self) -> bool {
        std::mem::take(&mut self.new_output)
    }

    /// A start past the end wraps (or stops) as the picture would.
    fn settle(&mut self) {
        if let Run::Playing { at, lo, hi, looping: Some(LoopMode::Normal), frame, .. } = self.run
            && at >= hi
            && hi > lo
        {
            let span = hi - lo;
            let at = lo + (at - lo) % span;
            self.run = Run::Playing { at, lo, hi, looping: Some(LoopMode::Normal), back: 0.0, frame };
        }
    }

    /// The next `frames` frames, two channels interleaved, given at time `now` (the deck's clock):
    /// heard a latency from now unless the device has told otherwise lately.
    pub fn render(&mut self, frames: usize, now: f64) -> Vec<f32> {
        if self.taken.replace(now).is_some_and(|t| now - t > GAP) {
            self.ask_until = now + ASK_AFTER_GAP;
        }
        if now.is_finite() && !self.anchor.is_some_and(|a| a.told && now - a.given < TOLD_FRESH) {
            self.anchor = Some(Anchor { index: self.given as f64, at: now + self.latency, told: false, given: now });
        }
        self.given = self.given.saturating_add(frames as u64);
        let rate = f64::from(self.rate.max(1));
        let mut out = Vec::with_capacity(frames * usize::from(CHANNELS));
        let mut left = frames;
        // each turn plays up to the next place something changes
        for _ in 0..64 {
            if left == 0 {
                break;
            }
            match self.run {
                Run::Still => break,
                Run::Snippet { at, end } => {
                    let n = (((end - at) * rate).round().max(0.0) as usize).min(left);
                    out.extend(mix(&self.pieces, self.rate, CHANNELS, at, n));
                    left -= n;
                    let at = at + n as f64 / rate;
                    self.run = if n == 0 || at >= end - 0.5 / rate { Run::Still } else { Run::Snippet { at, end } };
                }
                Run::Playing { at, lo, hi, looping, back, frame } if back > 0.0 => {
                    // on the way back: silence for as long as it takes
                    let n = ((back * rate).round().max(0.0) as usize).min(left);
                    out.resize(out.len() + n * usize::from(CHANNELS), 0.0);
                    left -= n;
                    let back = (back - n as f64 / rate).max(0.0);
                    let back = if back < 0.5 / rate { 0.0 } else { back };
                    self.run = Run::Playing { at, lo, hi, looping, back, frame };
                }
                Run::Playing { at, lo, hi, looping, frame, .. } => {
                    let n = (((hi - at) * rate).ceil().max(0.0) as usize).min(left);
                    out.extend(mix(&self.pieces, self.rate, CHANNELS, at, n));
                    left -= n;
                    let at = at + n as f64 / rate;
                    if at < hi - 1e-9 {
                        self.run = Run::Playing { at, lo, hi, looping, back: 0.0, frame };
                        continue;
                    }
                    let over = at - hi;
                    self.run = match looping {
                        Some(LoopMode::Normal) => Run::Playing { at: lo + over, lo, hi, looping, back: 0.0, frame },
                        // back to the second frame, silent for as long as the way back shows
                        Some(LoopMode::Boomerang) => {
                            let back = (hi - lo - frame).max(0.0);
                            Run::Playing { at: lo + frame + over, lo, hi, looping, back, frame }
                        }
                        None => Run::Still,
                    };
                }
            }
        }
        out.resize(frames * usize::from(CHANNELS), 0.0);
        out
    }
}

/// Keeps the deck in step with the editor: after each command it compares where playback is with
/// where it was.
#[derive(Debug, Default)]
pub(crate) struct SoundSync {
    pub(crate) out: Arc<SoundOut>,
    last: Option<crate::editor::sound::Cue>,
    /// What the deck's pieces were gathered from (the editor's `heard_revision`).
    revision: u64,
    /// How many times the scene's pieces were gathered for playback (to measure).
    pub(crate) gathered: u64,
    /// The Audio Recording sheet, while it is open.
    pub(crate) recorder: Option<Recorder>,
    /// How the play under way keeps to its sound (told in the log as it ends).
    pub(crate) watch: PlayWatch,
}

impl SoundSync {
    /// The deck on the clock started at `started` (the session's).
    pub(crate) fn on_clock(started: Instant) -> SoundSync {
        SoundSync { out: Arc::new(SoundOut::on_clock(started)), ..SoundSync::default() }
    }

    /// Starts, stops or scrubs the deck as the editor has moved since last time (`scrub`: Settings'
    /// Play Audio While Scrubbing), at time `now` (the editor's clock). A frame moved while playing
    /// (or the frames playback runs over changed) starts a new run of playback there, and the
    /// sound again with it; so does another output while playing (the one before lost: headphones
    /// taken out, the system's sound started again), which would play on from where that one
    /// stopped, behind the picture.
    pub(crate) fn sync(&mut self, editor: &mut crate::editor::Editor, scrub: bool, now: f64) {
        if self.out.deck.lock().take_new_output() {
            editor.playback_on_new_output(now);
        }
        let cue = editor.keep_playback_in_step(now);
        let Some(last) = self.last.replace(cue) else { return };
        let frame_seconds = tooncraft_engine::playback::frame_time(cue.rate);
        let at = f64::from(cue.frame.max(1) - 1) * frame_seconds;
        let same_place = (cue.scene, cue.open) == (last.scene, last.open);
        if cue.playing && (!last.playing || !same_place || cue.run != last.run) {
            let (first, last_frame) = cue.range;
            // from where the picture goes on: within the frames it runs over
            let from = cue.frame.clamp(first.max(1), last_frame.max(first).max(1));
            let at = f64::from(from - 1) * frame_seconds;
            let (lo, hi) = (f64::from(first.max(1) - 1) * frame_seconds, f64::from(last_frame.max(1)) * frame_seconds);
            // (gathered before the deck is held: the output waits for nothing but the swap)
            let pieces = editor.sound_pieces();
            self.gathered += 1;
            let latency = {
                let mut deck = self.out.deck.lock();
                deck.play(pieces, at, lo, hi, cue.looping, frame_seconds, cue.run, now);
                deck.latency(now)
            };
            if last.playing && same_place {
                self.watch.moved();
            } else {
                self.watch.end(now);
                self.watch.begin(from, cue.rate, now, latency, self.out.deck.lock().rate());
            }
            self.revision = editor.heard_revision();
        } else if cue.playing {
            // edits while playing are heard at once
            if editor.heard_revision() != self.revision {
                self.revision = editor.heard_revision();
                let pieces = editor.sound_pieces();
                self.gathered += 1;
                self.out.deck.lock().set_pieces(pieces);
            }
        } else if last.playing {
            // stopped at the end, the deck plays the last frame out; paused, it stops
            let ended = cue.looping.is_none() && cue.frame == cue.range.1 && same_place;
            if !ended {
                self.out.deck.lock().stop();
            }
            self.watch.end(now);
        } else if scrub && same_place && cue.frame != last.frame {
            let pieces = editor.sound_pieces_at(cue.frame);
            self.out.deck.lock().snippet(pieces, at, frame_seconds);
        }
    }
}

/// How a play kept to its sound, for the log: one line a play, as it ends, so a log shared after
/// playing tells whether the picture and the sound were together and what the output said.
#[derive(Debug, Default)]
pub(crate) struct PlayWatch {
    on: Option<Watched>,
}

#[derive(Clone, Copy, Debug)]
struct Watched {
    from: u32,
    rate: f64,
    began: f64,
    latency: Option<Latency>,
    output_rate: u32,
    moves: u32,
    /// Steps of playback, those on the sound's clock, frames left out and steps held.
    ticks: u64,
    by_sound: u64,
    left_out: u64,
    held: u64,
    /// The frames playback came to, and how often the interface was told of one (see
    /// `playback_steps`).
    came: u64,
    told: u64,
    /// After each step on the sound's clock: how far the sound heard was past the start of the
    /// frame shown (seconds; below 0 the picture was ahead), least and most.
    least: f64,
    most: f64,
}

impl PlayWatch {
    pub(crate) fn begin(&mut self, from: u32, rate: f64, now: f64, latency: Option<Latency>, output_rate: u32) {
        self.on = Some(Watched {
            from,
            rate,
            began: now,
            latency,
            output_rate,
            moves: 0,
            ticks: 0,
            by_sound: 0,
            left_out: 0,
            held: 0,
            came: 0,
            told: 0,
            least: f64::INFINITY,
            most: f64::NEG_INFINITY,
        });
    }

    pub(crate) fn moved(&mut self) {
        if let Some(w) = &mut self.on {
            w.moves += 1;
        }
    }

    /// A step of playback: its run and steps before and after, and the sound heard then.
    pub(crate) fn tick(&mut self, before: (u64, u64), after: (u64, u64), heard: Option<Heard>) {
        let Some(w) = &mut self.on else { return };
        w.ticks += 1;
        w.came += u64::from(before != after);
        let Some(h) = heard.filter(|h| h.run == after.0) else { return };
        w.by_sound += 1;
        if before.0 == after.0 {
            w.left_out += after.1.saturating_sub(before.1).saturating_sub(1);
        }
        let past = h.seconds - after.1 as f64 * tooncraft_engine::playback::frame_time(w.rate);
        if past < 0.0 {
            w.held += 1;
        }
        w.least = w.least.min(past);
        w.most = w.most.max(past);
    }

    /// The interface was told of a frame playback came to.
    pub(crate) fn told(&mut self) {
        if let Some(w) = &mut self.on {
            w.told += 1;
        }
    }

    /// The play ends at time `now`: its line told.
    pub(crate) fn end(&mut self, now: f64) {
        if let Some(w) = self.on.take() {
            crate::applog::note("playback sound", w.line(now));
        }
    }
}

impl Watched {
    fn line(&self, now: f64) -> String {
        let ms = |s: f64| (s * 1000.0).round() as i64;
        let fps = if (self.rate - self.rate.round()).abs() < 1e-9 {
            format!("{}", self.rate.round() as i64)
        } else {
            format!("{:.3}", self.rate)
        };
        let output = match self.latency {
            Some(l) => format!(
                "output {} Hz, latency {} ms ({})",
                self.output_rate,
                ms(l.seconds),
                if l.told { "told by the device" } else { "reckoned from its buffer" }
            ),
            None => "no sound output running".to_owned(),
        };
        let moves = if self.moves > 0 { format!(", moved {} times while playing", self.moves) } else { String::new() };
        let kept = if self.by_sound == 0 {
            format!(
                "the picture on its own clock for all {} steps (the output told nothing of when it is heard)",
                self.ticks
            )
        } else {
            format!(
                "the picture on the sound's clock for {} of {} steps, {} frames left out to keep up, {} steps held \
                 for the sound; the sound heard {} to {} ms past the start of the frame shown (a frame lasts {} ms)",
                self.by_sound,
                self.ticks,
                self.left_out,
                self.held,
                ms(self.least),
                ms(self.most),
                ms(tooncraft_engine::playback::frame_time(self.rate)),
            )
        };
        format!(
            "played {:.1} s from frame {} at {fps} fps{moves}; {output}; {kept}; {} frames come to, the interface \
             told of {}",
            (now - self.began).max(0.0),
            self.from,
            self.came,
            self.told
        )
    }
}

/// The Audio Recording sheet's stages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RecordingStage {
    /// Asking the system for the microphone.
    WaitingForPermission,
    /// Refused: the alert says so, the button stays off.
    Denied,
    /// Ready: the red button starts recording.
    Ready,
    Recording,
}

/// The meters' cells, and where their colours change: green below 40, yellow below 56, red on.
pub const METER_CELLS: u32 = 64;
pub const METER_YELLOW_FROM: u32 = 40;
pub const METER_RED_FROM: u32 = 56;
/// The meters' colours, and how faint an unlit cell is.
pub const METER_GREEN: u32 = 0x97D58B;
pub const METER_YELLOW: u32 = 0xE9BB72;
pub const METER_RED: u32 = 0xF46767;
pub const METER_UNLIT_ALPHA: f32 = 0.2;

/// Cell `i`'s colour (0xRRGGBB) of a meter.
#[uniffi::export]
pub fn meter_colour(i: u32) -> u32 {
    if i >= METER_RED_FROM {
        METER_RED
    } else if i >= METER_YELLOW_FROM {
        METER_YELLOW
    } else {
        METER_GREEN
    }
}

/// The cells a level (0..1 of full scale) lights.
pub fn meter_lit(level: f32) -> u32 {
    if level.is_finite() { ((level.clamp(0.0, 1.0) * METER_CELLS as f32) as u32).min(METER_CELLS) } else { 0 }
}

/// What the Audio Recording sheet shows.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct RecordingView {
    pub stage: RecordingStage,
    /// The name field: the clip's name, "Recording…" while recording (then not editable).
    pub name: String,
    pub name_editable: bool,
    /// Each meter's lit cells (left channel, right).
    pub left: u32,
    pub right: u32,
    /// The round button: on once the microphone is allowed; showing stop while recording.
    pub button_enabled: bool,
    pub recording: bool,
}

/// The Audio Recording sheet: its stage, the name typed, what has been recorded (at the
/// microphone's rate and channels, made a 44.1 kHz stereo sound at the end) and the latest levels.
#[derive(Debug)]
pub(crate) struct Recorder {
    pub stage: RecordingStage,
    pub name: String,
    pub samples: Vec<i16>,
    pub rate: u32,
    pub channels: u16,
    pub levels: [f32; 2],
}

impl Recorder {
    pub(crate) fn new() -> Recorder {
        Recorder {
            stage: RecordingStage::WaitingForPermission,
            name: crate::editor::sound::UNNAMED.to_owned(),
            samples: Vec::new(),
            rate: audio::RATE,
            channels: 2,
            levels: [0.0; 2],
        }
    }

    /// The microphone's answer.
    pub(crate) fn permission(&mut self, granted: bool) {
        if self.stage == RecordingStage::WaitingForPermission {
            self.stage = if granted { RecordingStage::Ready } else { RecordingStage::Denied };
        }
    }

    pub(crate) fn start(&mut self) -> bool {
        if self.stage != RecordingStage::Ready {
            return false;
        }
        self.samples.clear();
        self.stage = RecordingStage::Recording;
        true
    }

    /// More of the microphone (`channels` interleaved at `rate`; the first push sets them): kept,
    /// and each channel's level (the root mean square of what came; one channel on both meters)
    /// for the meters.
    pub(crate) fn push(&mut self, samples: &[i16], rate: u32, channels: u16) {
        if self.stage != RecordingStage::Recording || channels == 0 {
            return;
        }
        if self.samples.is_empty() {
            (self.rate, self.channels) = (rate.max(1), channels);
        }
        self.samples.extend_from_slice(samples);
        let n_ch = usize::from(self.channels.max(1));
        for (c, level) in self.levels.iter_mut().enumerate() {
            let (sum, n) = samples
                .iter()
                .skip(c.min(n_ch - 1))
                .step_by(n_ch)
                .fold((0f64, 0usize), |(s, n), v| (s + (f64::from(*v) / 32768.0).powi(2), n + 1));
            *level = if n == 0 { 0.0 } else { (sum / n as f64).sqrt() as f32 };
        }
    }

    /// What was recorded, as the sound taken in: 44.1 kHz, two channels.
    pub(crate) fn sound(&self) -> audio::Pcm {
        let n = usize::from(self.channels.max(1));
        let floats: Vec<f32> = self.samples.iter().map(|v| audio::from_i16(*v)).collect();
        let pcm = audio::Pcm::from_f32(self.rate, self.channels, &floats);
        let stereo = if n == 1 {
            audio::Pcm::new(pcm.rate, 2, pcm.samples.iter().flat_map(|v| [*v, *v]).collect())
        } else {
            pcm
        };
        stereo.resampled(audio::RATE)
    }

    pub(crate) fn view(&self) -> RecordingView {
        let recording = self.stage == RecordingStage::Recording;
        let [left, right] = self.levels;
        RecordingView {
            stage: self.stage,
            name: if recording { "Recording\u{2026}".to_owned() } else { self.name.clone() },
            name_editable: !recording,
            left: if recording { meter_lit(left) } else { 0 },
            right: if recording { meter_lit(right) } else { 0 },
            button_enabled: matches!(self.stage, RecordingStage::Ready | RecordingStage::Recording),
            recording,
        }
    }
}

/// The sound output's side of the deck: the interface's audio thread pulls samples from it,
/// without waiting on the editor.
#[derive(Debug, uniffi::Object)]
pub struct SoundOut {
    pub(crate) deck: Arc<Mutex<Deck>>,
    /// The deck's clock: the session's.
    started: Instant,
}

impl Default for SoundOut {
    fn default() -> SoundOut {
        SoundOut::on_clock(Instant::now())
    }
}

impl SoundOut {
    /// A deck on the clock started at `started`.
    pub(crate) fn on_clock(started: Instant) -> SoundOut {
        SoundOut { deck: Arc::default(), started }
    }
}

#[uniffi::export]
impl SoundOut {
    /// The output's rate (frames a second) and its latency (seconds from being given a sample to
    /// it being heard, as reckoned from its buffer; the device's timestamps, told through
    /// [`SoundOut::presented`], measure it): a new output, its frames counted from here.
    pub fn set_output(&self, rate: u32, latency: f64) {
        self.deck.lock().set_output(rate, latency);
    }

    /// The next `frames` frames to play: two channels interleaved, 16-bit little-endian (silence
    /// when there is nothing to play).
    pub fn render(&self, frames: u32) -> Vec<u8> {
        let out = self.render_f32(frames);
        out.iter().flat_map(|v| audio::to_i16(*v).to_le_bytes()).collect()
    }

    /// The device's timestamp: its frame `position` (counted from the first given since
    /// [`SoundOut::set_output`]) was heard `age` seconds ago.
    pub fn presented(&self, position: u64, age: f64) {
        let now = self.now();
        self.deck.lock().presented(position as f64, now - age, now);
    }

    /// Whether the output should ask the device for a timestamp now (and tell it through
    /// [`SoundOut::presented`]).
    pub fn wants_timestamp(&self) -> bool {
        let now = self.now();
        self.deck.lock().wants_told(now)
    }

    /// Whether anything is playing (the output may rest while nothing is).
    pub fn active(&self) -> bool {
        self.deck.lock().is_playing()
    }

    pub fn rate(&self) -> u32 {
        self.deck.lock().rate()
    }
}

impl SoundOut {
    /// The next `frames` frames to play, two channels interleaved, −1..1.
    pub fn render_f32(&self, frames: u32) -> Vec<f32> {
        self.render_f32_heard_in(frames, None)
    }

    /// [`SoundOut::render_f32`], the first of them heard `delay` seconds from now as the device
    /// says (none when it says nothing).
    pub fn render_f32_heard_in(&self, frames: u32, delay: Option<f64>) -> Vec<f32> {
        let now = self.now();
        let mut deck = self.deck.lock();
        if let Some(d) = delay.filter(|d| d.is_finite() && *d >= 0.0) {
            let at = deck.given as f64;
            deck.presented(at, now + d, now);
        }
        deck.render(frames.min(1 << 16) as usize, now)
    }

    /// How long what the output is given now takes to be heard, and whether the device told it.
    pub fn latency(&self) -> Option<Latency> {
        let now = self.now();
        self.deck.lock().latency(now)
    }

    /// The deck's clock, seconds.
    pub(crate) fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// How much of the play under way has been heard at time `now` (see [`Deck::heard`]).
    pub(crate) fn heard(&self, now: f64) -> Option<Heard> {
        self.deck.lock().heard(now)
    }
}

#[cfg(test)]
mod clock_tests;
#[cfg(test)]
mod start_tests;
#[cfg(test)]
mod tests;
