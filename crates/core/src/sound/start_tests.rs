//! Playback started from anywhere, measured (GitHub #123): a sound with a click at the start of
//! every frame, each as loud as its frame's number says, played from many frames one after another
//! on one modelled output, as somebody listening for a place does. Each click heard is measured
//! against when its frame came to be shown.
//!
//! The output is modelled as a device behaves: a buffer that takes a piece as soon as it has room
//! for it and runs dry when the app is late with the next, what leaves it heard a while later,
//! timestamps when the deck asks (the last frame heard and when).

use super::*;
use crate::editor::Editor;
use tooncraft_engine::audio::{Pcm, to_i16};
use tooncraft_engine::playback::frame_time;
use tooncraft_engine::project::Project;

/// The scene's frames.
const FRAMES: u32 = 1200;

/// A click (8 samples) at the start of each frame at `rate`: 0.1 loud on frame 0, 1 on [`FRAMES`].
fn clicks(rate: f64) -> Pcm {
    let mut samples = vec![0i16; (f64::from(FRAMES) / rate * 44_100.0) as usize + 1];
    for k in 1..=FRAMES {
        let at = (f64::from(k - 1) / rate * 44_100.0).round() as usize;
        samples.iter_mut().skip(at).take(8).for_each(|s| *s = to_i16(loud(k)));
    }
    Pcm::new(44_100, 1, samples)
}

fn loud(frame: u32) -> f32 {
    0.1 + 0.9 * frame as f32 / FRAMES as f32
}

/// The frame whose click is `v` loud.
fn frame_of(v: f32) -> u32 {
    ((v - 0.1) / 0.9 * FRAMES as f32).round() as u32
}

/// What an output is like.
#[derive(Clone, Copy)]
struct Phone {
    rate: u32,
    chunk: usize,
    buffer: usize,
    /// How long after leaving the buffer a sample is heard (seconds).
    after: f64,
    /// How late the app is with its `n`th piece (seconds).
    late: fn(usize) -> f64,
    /// How long the app takes from the button to the sound being started (seconds).
    start: f64,
    /// How long a frame takes to be drawn (seconds).
    drawing: f64,
}

const TABLET: Phone =
    Phone { rate: 48_000, chunk: 512, buffer: 2048, after: 0.02, late: |_| 0.0, start: 0.0, drawing: 0.006 };
/// A cheap phone of 2020: a large buffer, sound heard long after, a slow interface.
const OLD_PHONE: Phone =
    Phone { rate: 44_100, chunk: 512, buffer: 7056, after: 0.12, late: |_| 0.0, start: 0.15, drawing: 0.09 };
/// The same, now and then so busy that its sound runs dry for a tenth of a second.
const BUSY_PHONE: Phone = Phone { late: |n| if n % 300 == 299 { 0.26 } else { 0.0 }, ..OLD_PHONE };

/// The output at work.
struct Device {
    phone: Phone,
    /// The left channel of every frame given.
    given: Vec<f32>,
    /// From which frame on, and since when, the buffer has played without a break.
    lines: Vec<(usize, f64)>,
    /// When the app comes with its next piece, and one made but not taken yet with when it is.
    ready: f64,
    made: Option<(Vec<f32>, f64)>,
    pieces: usize,
}

impl Device {
    fn new(phone: Phone) -> Device {
        Device { phone, given: Vec::new(), lines: vec![(0, 0.0)], ready: 0.0, made: None, pieces: 0 }
    }

    fn rate(&self) -> f64 {
        f64::from(self.phone.rate)
    }

    /// When frame `i` (given already) is heard.
    fn heard_at(&self, i: usize) -> f64 {
        let (from, since) = self.lines.iter().rev().find(|l| l.0 <= i).copied().unwrap();
        since + (i - from) as f64 / self.rate() + self.phone.after
    }

    /// The last frame heard at time `t`.
    fn heard(&self, t: f64) -> Option<usize> {
        let t = t - self.phone.after;
        let k = self.lines.iter().rposition(|l| l.1 <= t)?;
        let (from, since) = self.lines[k];
        let end = self.lines.get(k + 1).map_or(self.given.len(), |l| l.0);
        Some((from + ((t - since) * self.rate()) as usize).min(end.checked_sub(1)?))
    }

    /// Brings the output to time `t`.
    fn run_to(&mut self, deck: &Mutex<Deck>, t: f64) {
        loop {
            if self.made.is_none() {
                let &(from, since) = self.lines.last().unwrap();
                let full = (self.given.len() + self.phone.chunk).saturating_sub(self.phone.buffer);
                let room = since + full.saturating_sub(from) as f64 / self.rate();
                let at = self.ready.max(room);
                if at > t {
                    break;
                }
                let piece = deck.lock().render(self.phone.chunk, at);
                let taken = at + 0.0005 + (self.phone.late)(self.pieces);
                self.made = Some((piece.iter().step_by(2).copied().collect(), taken));
                self.pieces += 1;
            }
            if self.made.as_ref().is_some_and(|m| m.1 > t) {
                break;
            }
            let (piece, at) = self.made.take().unwrap();
            let &(from, since) = self.lines.last().unwrap();
            if at > since + (self.given.len() - from) as f64 / self.rate() {
                // it had run dry: it plays on from here
                self.lines.push((self.given.len(), at));
            }
            self.given.extend(piece);
            self.ready = at;
            let mut deck = deck.lock();
            if deck.wants_told(at)
                && let Some(i) = self.heard(at)
            {
                deck.presented(i as f64, self.heard_at(i), at);
            }
        }
    }
}

/// A click heard: its frame, how long after it was heard its frame was shown (seconds; below 0 the
/// picture was first), and how much of that was the app's choice of frame: what is left without the
/// wait for a picture still being drawn as it was heard, which no choice makes shorter.
#[derive(Clone, Copy, Debug)]
struct Click {
    frame: u32,
    after: f64,
    chosen: f64,
}

/// One play: from which frame, and the clicks heard while it played.
#[derive(Debug)]
struct Played {
    from: u32,
    clicks: Vec<Click>,
}

/// A scene at `rate` played for `seconds` from each of `starts`, one after another, scrubbed to in
/// between, on `phone`; the picture on the sound's clock, or with `follow` off on its own.
fn played(phone: Phone, rate: f64, starts: &[u32], seconds: f64, follow: bool) -> Vec<Played> {
    let whole = rate.round() as u32;
    let mut project = Project::new("P", 64, 48, whole);
    if (rate - f64::from(whole)).abs() > 1e-9 {
        project.scenes[0].exact_fps = tooncraft_engine::project::exact_rate(rate);
    }
    let mut e = Editor::new(project);
    assert!(e.import_sound("Clicks", &clicks(rate), false));
    let mut sync = SoundSync::default();
    let mut out = Device::new(phone);
    let reckoned = (phone.buffer + phone.chunk) as f64 / f64::from(phone.rate);
    sync.out.deck.lock().set_output(phone.rate, reckoned);
    sync.sync(&mut e, true, 0.0);
    let display = 1.0 / 60.0;
    let mut t = 0.7;
    // each play: its start, the output's frames it went out as, the frames shown and when
    let mut plays = Vec::new();
    for &from in starts {
        out.run_to(&sync.out.deck, t);
        e.go_to_frame(from);
        sync.sync(&mut e, true, t);
        t += 0.21;
        out.run_to(&sync.out.deck, t);
        let pressed = t;
        t += phone.start;
        out.run_to(&sync.out.deck, t);
        e.play_pause(t);
        sync.sync(&mut e, true, t);
        let first = sync.out.deck.lock().clock.unwrap().index as usize;
        // (at each time a picture could be chosen, the one chosen)
        let mut shown = vec![(t, e.frame())];
        while t < pressed + seconds {
            out.run_to(&sync.out.deck, t);
            let before = e.frame();
            let heard = if follow { sync.out.heard(t) } else { None };
            e.tick_heard(t, heard);
            sync.sync(&mut e, true, t);
            let busy = if e.frame() != before { phone.drawing } else { 0.0 };
            shown.push((t, e.frame()));
            t = ((t + busy.max(display * 0.5)) / display).ceil() * display + 1e-6;
        }
        e.play_pause(t);
        sync.sync(&mut e, true, t);
        plays.push((from, first, sync.out.deck.lock().given as usize, shown, t));
        t += 0.13;
    }
    out.run_to(&sync.out.deck, t + 2.0);
    plays
        .into_iter()
        .map(|(from, first, last, shown, until)| {
            let click = |i: &usize| out.given[*i] > 0.05 && (*i == first || out.given[*i - 1] <= 0.05);
            let clicks = (first..last)
                .filter(click)
                .filter_map(|i| {
                    let peak = out.given[i..(i + 8).min(last)].iter().copied().fold(0.0, f32::max);
                    let (frame, heard) = (frame_of(peak), out.heard_at(i));
                    // (its frame, or one after it where a slow drawing left it out)
                    let seen = shown.iter().find(|s| s.1 >= frame)?.0;
                    let chance = shown.iter().find(|s| s.0 >= heard)?.0;
                    let chosen = if seen < heard { seen - heard } else { seen - chance };
                    (heard < until).then_some(Click { frame, after: seen - heard, chosen })
                })
                .collect();
            Played { from, clicks }
        })
        .collect()
}

fn starts() -> Vec<u32> {
    vec![1, 2, 3, 7, 24, 25, 50, 99, 100, 173, 240, 241, 333, 420, 512, 600, 777, 901, 1000, 1100]
}

/// Of all the clicks: how many there are, how many have a picture chosen more than a frame off, and
/// how many are shown more than a frame off, slow drawing and all.
fn told(what: &str, rate: f64, plays: &[Played]) -> (usize, usize, usize) {
    let ends = |v: &[f64]| v.iter().fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    let of =
        |f: fn(&Click) -> f64| -> Vec<f64> { plays.iter().flat_map(|p| &p.clicks).map(|c| f(c) * 1000.0).collect() };
    let (off, chosen) = (of(|c| c.after), of(|c| c.chosen));
    let ((least, most), (first, last)) = (ends(&off), ends(&chosen));
    let frame = 1000.0 * frame_time(rate);
    let past = |v: &[f64]| v.iter().filter(|v| v.abs() > frame).count();
    let (out, wrong) = (past(&off), past(&chosen));
    println!(
        "{what}, {rate:.2} fps: {} clicks after {} starts; a click's frame shown {least:+.1} to {most:+.1} ms after \
         it is heard, {out} more than a frame ({frame:.1} ms) off; without the wait for drawing {first:+.1} to \
         {last:+.1} ms, {wrong} more than a frame off",
        off.len(),
        plays.len()
    );
    (off.len(), wrong, out)
}

/// Wherever playback starts, each click is heard within a frame of its frame being chosen to be shown
/// (and shown, where a picture takes less than a frame's time to draw), as much
/// in the first moments as later and at the last start as at the first; and what is heard first is
/// what belongs to the picture then, the sound's start left out by as long as it takes to be heard,
/// never played behind.
#[test]
fn from_any_frame_the_sound_is_with_its_pictures() {
    for (name, phone) in [("a tablet", TABLET), ("an old phone", OLD_PHONE)] {
        for rate in [12.0, 24.0, 30_000.0 / 1001.0, 30.0] {
            let plays = played(phone, rate, &starts(), 1.5, true);
            let (n, wrong, out) = told(name, rate, &plays);
            assert!(n > 200 && wrong == 0, "{name} at {rate} fps: {wrong} of {n}");
            assert!(out == 0 || phone.drawing > frame_time(rate), "{name} at {rate} fps: {out} of {n}");
            let latency = f64::from(phone.buffer as u32) / f64::from(phone.rate) + phone.after;
            for p in &plays {
                let first = p.clicks.first().unwrap().frame;
                let most = (latency * rate).ceil() as u32 + 1;
                assert!((p.from..=p.from + most).contains(&first), "from {}: frame {first} heard first", p.from);
                // none left out or heard twice from there on
                assert!(p.clicks.iter().zip(first..).all(|(c, k)| c.frame == k), "{p:?}");
            }
        }
    }
    // the picture on its own clock and a latency reckoned from the buffer, as it was before #88
    let before = played(OLD_PHONE, 24.0, &starts(), 1.5, false);
    let (n, wrong, _) = told("an old phone, before", 24.0, &before);
    assert!(wrong > n / 2, "{wrong} of {n}");
}

/// Sound that ran dry (a phone too busy to feed it) is heard late from there on: the picture is with
/// it again at once, not up to half a second later when the device happens to be asked.
#[test]
fn sound_that_ran_dry_has_its_pictures_back_at_once() {
    let plays = played(BUSY_PHONE, 24.0, &starts(), 6.0, true);
    let (n, wrong, _) = told("a busy phone", 24.0, &plays);
    // (every 3.5 s it runs dry, some 40 times here: about a click each time is heard with the picture
    // ahead, as nothing tells of a gap before it is heard; six when asked each half a second alone)
    assert!(n > 2000 && wrong * 50 <= n, "{wrong} of {n} clicks more than a frame off");
}

/// The app back after a while: the device's last word is from before it rested, and says nothing of
/// now. It is asked again at once, and what is reckoned holds until it tells.
#[test]
fn a_word_from_before_a_rest_is_left() {
    let mut deck = Deck::default();
    deck.set_output(48_000, 0.1);
    for k in 0..100 {
        deck.render(480, f64::from(k) * 0.01);
    }
    deck.presented(40_000.0, 0.99, 0.99);
    assert!(deck.latency(0.99).unwrap().told && !deck.wants_told(1.0));
    // a minute away; the first piece after it, and the same old word again
    deck.render(480, 61.0);
    assert!(deck.wants_told(61.0));
    deck.presented(40_100.0, 0.992, 61.0);
    let l = deck.latency(61.0).unwrap();
    assert!(!l.told && (l.seconds - 0.11).abs() < 1e-6, "{l:?}");
    assert!(deck.wants_told(61.0));
    // a word of now is taken
    deck.presented(41_000.0, 61.0, 61.0);
    assert!(deck.latency(61.0).unwrap().told);
}
