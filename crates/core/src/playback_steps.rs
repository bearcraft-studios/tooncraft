//! Playback stepped by whoever shows it, and how often the interface is told of it.
//!
//! The playhead goes by the clock (the sound's while it plays), so it may be stepped from any
//! thread at any time: it lands on the same frame. On Android the canvas's own thread steps it as
//! it draws (see [`step`]), so the canvas plays every frame it can draw however long the interface
//! takes to follow. (The interface's thread alone stepped it: on a tablet of four slow cores, where
//! the editor takes 85 to 170 ms to be drawn again, a scene of two pictures showed 133 of its 345
//! frames, the canvas's thread idle in between.)
//!
//! The interface follows as often as it can afford: told of a change, it asks again once it has
//! drawn it, which tells how long that took; where that is longer than a couple of the display's
//! frames, it is left as long again in peace before it is told of the next ([`Follow`]), so touches
//! are heard and the canvas, the decoders and the sound get the processor. One quicker than that
//! is told of every change, as ever.

use std::time::Duration;

use crate::{Shared, State};

/// How often the canvas's thread looks whether the next frame's time has come while playing.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) const LOOK: Duration = Duration::from_millis(4);

/// An interface that takes longer than this (seconds) to draw a change is slow: two frames of a
/// 60 Hz display, and a little.
const SLOW: f64 = 0.040;

/// The longest (seconds) a slow interface is left before it is told of playback again.
const LEFT_MOST: f64 = 0.5;

/// Steps playback to now (with it what else goes by the clock), the sound kept in step with it, with
/// the session held: whether anything changed.
pub(crate) fn step(shared: &Shared, st: &mut State) -> bool {
    let now = shared.now();
    let heard = st.sound.out.heard(now);
    let before = st.editor.playback_place();
    let stepped = st.editor.tick_heard(now, heard);
    st.sound.watch.tick(before, st.editor.playback_place(), heard);
    if stepped {
        let scrub = st.prefs.on(crate::settings::Pref::ScrubbingAudio);
        let State { sound, editor, .. } = &mut *st;
        sound.sync(editor, scrub, now);
    }
    stepped
}

/// What the canvas's thread does for playback before it waits: steps it while it plays (whether a
/// frame came: it is drawn).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn canvas_steps(shared: &Shared, st: &mut State) -> bool {
    st.editor.playing() && step(shared, st)
}

/// What the interface was told of last, and how long it takes to follow.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Follow {
    /// The run of playback it last asked in (none: nothing played).
    run: Option<u64>,
    /// The revision it was last told of.
    revision: u64,
    /// When it was told, until it asks again: it asks on each of the display's frames, so first
    /// once it has drawn what it was told of.
    told: Option<f64>,
    /// Not told of a change before this.
    until: f64,
}

impl Follow {
    /// The interface asks at `now` (seconds) whether what it shows changed, the session at
    /// `revision`, playing in run `run` or not, `stepped` by this ask: whether it is told so. While
    /// nothing plays, when it was stepped or playing is over since it last asked; while playing, at
    /// each change, but a slow interface is left as long as its last change took it before the next.
    pub(crate) fn asks(&mut self, now: f64, revision: u64, run: Option<u64>, stepped: bool) -> bool {
        let before = std::mem::replace(&mut self.run, run);
        let told = self.told.take();
        if run.is_none() {
            return stepped || before.is_some();
        }
        if run != before {
            self.until = now;
        } else if let Some(took) = told.map(|t| now - t).filter(|t| *t > SLOW) {
            self.until = now + took.min(LEFT_MOST);
        }
        if revision == self.revision || now < self.until {
            return false;
        }
        (self.revision, self.told) = (revision, Some(now));
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use tooncraft_engine::project::Project;
    use tooncraft_engine::projfile::EditState;

    use super::*;
    use crate::idle_frames::{Idle, idle};
    use crate::{Session, gather_away};

    /// A scene of `frames` frames at 24 a second, a small drawing on each.
    fn session(frames: u32) -> Arc<Session> {
        let mut p = Project::new("p", 64, 64, 24);
        let drawings = (1..=frames)
            .map(|f| {
                let mut d = p.new_drawing(f, 1);
                d.layers[0].pixels.paste(f as i32 % 40, 10, 8, 8, &[0, 0, 0, 255].repeat(64));
                d
            })
            .collect();
        p.scenes[0].layers[0].drawings = drawings;
        let s = Session::new();
        s.with(|st| {
            st.editor.open(p, &EditState::default());
            st.editor.looping.enabled = true;
        });
        s
    }

    /// The canvas's thread as `render` runs it, without a window: when it gathered each frame to
    /// draw, each once as it came, until `over`.
    fn canvas(s: &Session, over: &AtomicBool, steps: bool) -> Vec<Instant> {
        let shared = &s.shared;
        let (mut shown, mut last) = (Vec::new(), None);
        while !over.load(Ordering::Relaxed) {
            {
                let mut st = shared.state.lock();
                if steps {
                    canvas_steps(shared, &mut st);
                }
                if st.drawn == st.editor.revision() {
                    match idle(&mut st, false) {
                        Idle::Draw(after, _) | Idle::Look(after) | Idle::Wait(after) => {
                            shared.wake.wait_for(&mut st, after.min(Duration::from_millis(50)));
                        }
                    }
                    continue;
                }
            }
            let Some((g, _)) = gather_away(shared, 0.0, |_| true) else { continue };
            let f = g.about.frame();
            if last.replace(f) != Some(f) {
                shown.push(Instant::now());
            }
        }
        shown
    }

    /// Two seconds of playback at 24 frames a second beside an interface that takes `slow` to draw
    /// each change it is told of (a frame of a 60 Hz display otherwise), as the editor follows it:
    /// how many frames the canvas showed, how many of them in time (a share: those 25 to 60 ms after
    /// the one before; after a wait the player goes through the frames missed one by one, all at
    /// once), how many changes the interface was told of and how long it worked for them (a share of
    /// the time). Without `steps`, as it was: the interface alone steps playback, and draws every
    /// change it comes to.
    fn played(slow: Duration, steps: bool) -> (usize, f64, usize, f64) {
        let s = session(240);
        let over = AtomicBool::new(false);
        let display = Duration::from_micros(16_667);
        std::thread::scope(|scope| {
            let drawn = scope.spawn(|| canvas(&s, &over, steps));
            s.play_pause();
            let began = Instant::now();
            let (mut told, mut worked) = (0, Duration::ZERO);
            while began.elapsed() < Duration::from_secs(2) {
                let changed = if steps { s.tick() } else { s.with(|st| step(&s.shared, st)) };
                if changed {
                    told += 1;
                    let t = Instant::now();
                    std::thread::sleep(slow);
                    worked += t.elapsed();
                }
                std::thread::sleep(display.saturating_sub(slow));
            }
            over.store(true, Ordering::Relaxed);
            let share = worked.as_secs_f64() / began.elapsed().as_secs_f64();
            let shown = drawn.join().unwrap();
            let gaps: Vec<Duration> = shown.windows(2).map(|w| w[1] - w[0]).collect();
            let in_time = gaps.iter().filter(|g| (25..=60).contains(&g.as_millis())).count();
            (shown.len(), in_time as f64 / gaps.len().max(1) as f64, told, share)
        })
    }

    /// A tester's tablet (four slow cores): the editor takes 85 ms to draw a change, and the canvas
    /// showed only the frames it stepped to, 133 of 345. Now the canvas's thread steps playback
    /// itself and shows every frame of the same two seconds, the interface told half as often and
    /// left free half the time.
    #[test]
    fn the_canvas_plays_every_frame_however_slow_the_interface_is() {
        let slow = Duration::from_millis(85);
        let (before, _, _, _) = played(slow, false);
        let (frames, in_time, told, share) = played(slow, true);
        println!(
            "an interface of 85 ms a change, two seconds at 24 frames a second: the canvas showed {before} frames \
             stepped by the interface, {frames} by its own thread, {:.0} % of them in time; the interface told \
             {told} times, at work {:.0} % of the time",
            in_time * 100.0,
            share * 100.0
        );
        assert!(before <= 26, "{before} frames: the interface wasn't slow");
        assert!(frames >= 44, "{frames} of 48 frames shown");
        assert!(in_time >= 0.75, "{:.0} % of the frames in time", in_time * 100.0);
        assert!((6..=14).contains(&told), "told {told} times");
        assert!(share < 0.65, "at work {share:.2} of the time");
    }

    /// An interface quick enough is told of every frame, as it ever was.
    #[test]
    fn a_quick_interface_is_told_of_every_frame() {
        let (frames, _, told, _) = played(Duration::from_millis(6), true);
        println!("an interface of 6 ms a change: {frames} frames shown, told of {told}");
        assert!(frames >= 44 && told >= 40, "{frames} frames shown, told of {told}");
    }

    /// The interface's asks, by numbers: each change told at once while it keeps up; one that took
    /// 100 ms left 100 ms more; nothing held back once playing stops or as it starts again, and
    /// nothing told twice.
    #[test]
    fn a_slow_interface_is_left_as_long_as_its_last_change_took() {
        let mut f = Follow::default();
        let run = Some(3);
        assert!(f.asks(1.0, 7, run, true), "the first change");
        assert!(!f.asks(1.016, 7, run, false), "nothing new");
        // (stepped by the canvas's thread, not by this ask)
        assert!(f.asks(1.033, 8, run, false), "quick: told at once");
        // it took 100 ms over that one: the next told 100 ms after it asked again
        assert!(!f.asks(1.133, 9, run, true));
        assert!(!f.asks(1.22, 10, run, true));
        assert!(f.asks(1.234, 11, run, false));
        assert!(!f.asks(1.334, 12, run, false));
        assert!(f.asks(1.35, 12, None, false), "playing over: told at once");
        assert!(!f.asks(1.366, 12, None, false));
        // (a Liquify stroke or a glide with nothing playing: told as it steps, not of what the
        // pointer itself changed)
        assert!(!f.asks(1.4, 20, None, false) && f.asks(1.416, 21, None, true));
        // played again a while after: told at once, and again as a new run starts
        assert!(f.asks(60.0, 22, Some(4), true));
        assert!(!f.asks(60.1, 23, Some(4), true));
        assert!(f.asks(60.12, 23, Some(5), false));
        // however long one change took, half a second at most
        assert!(!f.asks(64.12, 24, Some(5), true));
        assert!(!f.asks(64.61, 24, Some(5), true));
        assert!(f.asks(64.63, 24, Some(5), true));
    }
}
