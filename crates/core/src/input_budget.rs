//! A frame's pointer input within a time budget: once a frame has spent its budget on what the
//! pointers did, a pointer's moves queued behind are taken as one (the last of each run is kept),
//! so the drawing never falls behind the pointer by more than a frame's work, however fast the
//! mouse or pen sends its moves and however big the brush.

use std::time::{Duration, Instant};

/// What a frame spends on its pointers' moves before it takes the rest of each run as one.
pub const MOVE_BUDGET: Duration = Duration::from_millis(8);

/// For each of a frame's events in order (the pointer it is of and whether it is a move; none
/// for one that isn't a pointer's), whether a later move of the same pointer comes in the frame
/// before anything else of it: a move that may be taken together with the next.
pub fn later_moves(events: &[Option<(u64, bool)>]) -> Vec<bool> {
    let mut later = vec![false; events.len()];
    // (going back: the pointers whose next event is a move)
    let mut next_is_move: Vec<u64> = Vec::new();
    for (k, e) in events.iter().enumerate().rev() {
        let Some((pointer, moving)) = *e else { continue };
        let followed = next_is_move.contains(&pointer);
        if let Some(l) = later.get_mut(k) {
            *l = moving && followed;
        }
        if moving {
            if !followed {
                next_is_move.push(pointer);
            }
        } else {
            next_is_move.retain(|p| *p != pointer);
        }
    }
    later
}

/// A frame's pointer input being handed on: the time spent so far.
#[derive(Clone, Copy, Debug)]
pub struct FrameInput {
    started: Instant,
    budget: Duration,
}

impl FrameInput {
    /// A frame beginning now, spending `budget` on its moves before it takes them together.
    pub fn new(budget: Duration) -> FrameInput {
        FrameInput { started: Instant::now(), budget }
    }

    /// Whether a move may be left out (`later`: a later move of its pointer follows in the frame,
    /// see [`later_moves`]): the frame's budget is spent.
    pub fn skips(&self, later: bool) -> bool {
        later && self.started.elapsed() >= self.budget
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use tooncraft_engine::wet::{WetWork, work_here};

    use super::{FrameInput, MOVE_BUDGET, later_moves};
    use crate::Session;
    use crate::editor::Tool;
    use crate::touch::{Phase, PointerEvent, PointerKind};

    /// Half a second of moves a millisecond apart, each taking `cost` to handle, handed on frame by
    /// frame (a frame every 16 ms, or as long as the last took): how long after the last move they
    /// are all handled, with `budget`, and how many were handled.
    fn handled_after(cost: Duration, budget: Duration) -> (Duration, usize) {
        let times: Vec<f64> = (0..500).map(|t| f64::from(t) / 1000.0).collect();
        let (mut clock, mut next, mut handled) = (Duration::ZERO, 0usize, 0usize);
        while next < times.len() {
            let due = times.iter().skip(next).take_while(|t| **t <= clock.as_secs_f64()).count().max(1);
            let keys: Vec<Option<(u64, bool)>> = (0..due).map(|_| Some((7, true))).collect();
            let later = later_moves(&keys);
            next += due;
            let input = FrameInput::new(budget);
            let began = Instant::now();
            for later in later {
                if input.skips(later) {
                    continue;
                }
                std::thread::sleep(cost);
                handled += 1;
            }
            clock += began.elapsed().max(Duration::from_millis(16));
        }
        (clock.saturating_sub(Duration::from_millis(499)), handled)
    }

    /// Moves that take three times as long to handle as they take to come (a slow machine, a huge
    /// brush): without a budget they queue up and the drawing ends over a second after the pointer
    /// stops; with it, within 100 ms, the last move always handled.
    #[test]
    fn a_frames_budget_keeps_slow_moves_from_queuing_up() {
        let cost = Duration::from_millis(3);
        let (with, handled) = handled_after(cost, MOVE_BUDGET);
        let (without, all) = handled_after(cost, Duration::MAX);
        println!(
            "moves taking 3 ms, coming every 1: done {:.0} ms after the last with the budget ({handled} of 500              handled), {:.0} ms without ({all})",
            with.as_secs_f64() * 1000.0,
            without.as_secs_f64() * 1000.0
        );
        assert!(with < Duration::from_millis(100), "{with:?}");
        assert!(without > Duration::from_secs(1), "{without:?}");
        assert_eq!(all, 500);
    }

    #[test]
    fn a_move_is_taken_with_the_next_only_while_its_pointer_moves_on() {
        // pointer 1 moves twice then lifts; pointer 2 moves between; a wheel (none) in the middle
        let events = [Some((1, true)), Some((2, true)), None, Some((1, true)), Some((1, false)), Some((2, true))];
        assert_eq!(later_moves(&events), [true, true, false, false, false, false]);
        assert!(later_moves(&[]).is_empty());
    }

    fn mouse(phase: Phase, x: f32, y: f32, time: f64) -> PointerEvent {
        PointerEvent {
            id: 0,
            phase,
            kind: PointerKind::Mouse,
            x,
            y,
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time,
        }
    }

    /// The eraser at its greatest size scrubbed frantically over a painted 1920 × 1080 canvas by a
    /// mouse sending a move a millisecond (a second of back and forth, 12,000 pixels a second: the
    /// mouse outrunning the eraser), its moves handed on frame by frame as the desktop hands them
    /// (a frame every 16 ms, or as long as the last took): how long after the mouse stops the
    /// drawing catches up, with `budget`; how much it erased; and the longest one move took.
    fn caught_up_after(budget: Option<Duration>) -> (Duration, u64, Duration) {
        let r = scrub(Tool::Eraser, None, budget);
        (r.caught, r.before.saturating_sub(r.after), r.slowest)
    }

    /// What a scrub did: how long after the mouse stopped the drawing caught up, the longest one
    /// move took, all the moves took, the canvas's ink (its pixels' alpha, summed) before and
    /// after, whether any pixel changed, and the wet mix's work in its moves.
    struct Scrub {
        caught: Duration,
        slowest: Duration,
        spent: Duration,
        before: u64,
        after: u64,
        changed: bool,
        wet: WetWork,
    }

    /// Tool `tool` (at its greatest size where it has one) scrubbed as in [`caught_up_after`] over
    /// a canvas painted in upright stripes 40 px wide: the session's own (1920 × 1080, shown 1:1) or
    /// a new one `side` (fitted into the same view).
    fn scrub(tool: Tool, side: Option<(u32, u32)>, budget: Option<Duration>) -> Scrub {
        let s = Session::new();
        s.set_viewport(1920.0, 1080.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        if let Some((w, h)) = side {
            let p = tooncraft_engine::project::Project::new("big", w, h, 24);
            s.with(|st| st.editor.open(p, &tooncraft_engine::projfile::EditState::default()));
        }
        s.with(|st| {
            if let Some(l) = st.editor.current_drawing_mut().and_then(|d| d.layers.get_mut(0)) {
                let (w, h) = (l.pixels.width(), l.pixels.height());
                let row: Vec<u8> = (0..w)
                    .flat_map(|x| if x / 40 % 2 == 0 { [40, 40, 40, 255] } else { [200, 120, 40, 255] })
                    .collect();
                l.pixels.paste(0, 0, w, h, &row.repeat(h as usize));
            }
            st.editor.changed();
        });
        let ink = |s: &Session| {
            s.with(|st| {
                let p = &st.editor.current_drawing().unwrap().layers[0].pixels;
                p.read_rect(p.bounds()).chunks(4).map(|c| u64::from(c[3])).sum::<u64>()
            })
        };
        let pixels = |s: &Session| {
            s.with(|st| {
                let p = &st.editor.current_drawing().unwrap().layers[0].pixels;
                p.read_rect(p.bounds())
            })
        };
        let (before, was) = (ink(&s), pixels(&s));
        s.tap_tool(tool);
        if tool.has_brush() {
            s.set_brush_size(1.0);
        }
        // (the mouse at time t, in milliseconds: across and back 1,200 pixels every 200 ms, working
        // down the canvas, so that the eraser keeps finding paint)
        let at = |t: u32| {
            let phase = (t % 200) as f32 / 200.0;
            let x = 300.0 + 1200.0 * if phase < 0.5 { phase * 2.0 } else { 2.0 - phase * 2.0 };
            (x, 100.0 + 0.9 * t as f32)
        };
        let last = 1000u32;
        let mut events: Vec<PointerEvent> = (0..=last)
            .map(|t| {
                let (x, y) = at(t);
                let phase = if t == 0 { Phase::Down } else { Phase::Move };
                mouse(phase, x, y, f64::from(t) / 1000.0)
            })
            .collect();
        let (x, y) = at(last);
        events.push(mouse(Phase::Up, x, y, f64::from(last) / 1000.0));
        // frames: each takes the events come by its start, the clock moving on by what it took
        let mut clock = Duration::ZERO;
        let mut next = 0usize;
        // (when the last move was handled: the drawing caught up with the mouse)
        let last_move = events.len() - 2;
        let (mut caught, mut slowest, mut spent) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
        let wet_before = work_here();
        while next < events.len() {
            let due = events.iter().skip(next).take_while(|e| e.time <= clock.as_secs_f64()).count().max(1);
            let frame: Vec<PointerEvent> = events[next..next + due].to_vec();
            let first = next;
            next += due;
            let keys: Vec<Option<(u64, bool)>> = frame.iter().map(|e| Some((e.id, e.phase == Phase::Move))).collect();
            let later = later_moves(&keys);
            let input = FrameInput::new(budget.unwrap_or(Duration::MAX));
            let began = Instant::now();
            for (k, (e, later)) in frame.into_iter().zip(later).enumerate() {
                if input.skips(later) {
                    continue;
                }
                let one = Instant::now();
                s.pointer(e);
                let took = one.elapsed();
                slowest = slowest.max(took);
                spent += took;
                if first + k == last_move {
                    caught = clock + began.elapsed();
                }
            }
            clock += began.elapsed().max(Duration::from_millis(16));
        }
        // how long after the mouse stopped the drawing caught up with it
        let caught = caught.saturating_sub(Duration::from_millis(u64::from(last)));
        let wet = work_here().since(wet_before);
        Scrub { caught, slowest, spent, before, after: ink(&s), changed: pixels(&s) != was, wet }
    }

    /// A big eraser scrubbed fast with the mouse never falls seconds behind it: with the frame's
    /// budget, the drawing catches up within 100 ms of the mouse stopping (or, on a machine so busy
    /// that one move takes over 25 ms, within four of its slowest moves: a frame's budget, the move
    /// it ran out in and the last; the moves never queue up).
    #[test]
    fn a_big_eraser_scrubbed_fast_catches_up_with_the_mouse() {
        let (with, erased, slowest) = caught_up_after(Some(MOVE_BUDGET));
        println!(
            "the eraser at its greatest size, scrubbed fast: caught up {:.0} ms after the mouse stopped (a move              {:.1} ms at most)",
            with.as_secs_f64() * 1000.0,
            slowest.as_secs_f64() * 1000.0
        );
        assert!(erased > 0, "it erased");
        let bound = Duration::from_millis(100).max(slowest * 4);
        assert!(with < bound, "{with:?} against {bound:?}");
    }

    /// The smudge at its greatest size (507 px, a stamp every pixel along the stroke) scrubbed fast
    /// over stripes keeps up as the eraser does: caught up within 100 ms of the mouse stopping (or
    /// four of its slowest moves, as a move can take longer than a frame). Its stamps are mixed in
    /// once a run of them, not stamp by stamp: at least four stamps a pass, and fewer than
    /// [`MIXED_A_STAMP`] pixels mixed a stamp. Counted, not timed, so a busy machine can't fail it
    /// (laid stamp by stamp over each stamp's whole area, one move took 45 s and the drawing caught
    /// up 5 s after the mouse stopped; all at once but mixed stamp by stamp, a move took about
    /// 520 ms; mixed once a run of stamps, about 260 ms at most, and the drawing catches up in about
    /// 300 ms, on a quiet PC in a debug build). No one move takes 5 s, a machine twenty times slower.
    #[test]
    fn a_big_smudge_scrubbed_fast_catches_up_with_the_mouse() {
        let r = scrub(Tool::Smudge, None, Some(MOVE_BUDGET));
        let w = r.wet;
        let a_pass = w.stamps as f64 / w.passes.max(1) as f64;
        let a_stamp = w.mixed as f64 / w.stamps.max(1) as f64;
        println!(
            "the smudge at its greatest size, scrubbed fast: caught up {:.0} ms after the mouse stopped (a move \
             {:.1} ms at most, {:.0} ms in all); {} stamps in {} runs, {a_pass:.1} a pass, {a_stamp:.0} pixels \
             mixed a stamp",
            r.caught.as_secs_f64() * 1000.0,
            r.slowest.as_secs_f64() * 1000.0,
            r.spent.as_secs_f64() * 1000.0,
            w.stamps,
            w.runs,
        );
        assert!(r.changed, "it smudged");
        assert!(w.runs > 0 && w.stamps > 0, "the wet mix laid it: {w:?}");
        let bound = Duration::from_millis(100).max(r.slowest * 4);
        assert!(r.caught < bound, "{:?} against {bound:?}", r.caught);
        assert!(a_pass >= 4.0, "{a_pass:.1} stamps a pass: {w:?}");
        assert!(a_stamp < MIXED_A_STAMP, "{a_stamp:.0} pixels mixed a stamp: {w:?}");
        assert!(r.slowest < Duration::from_secs(5), "{:?}", r.slowest);
    }

    /// The most pixels the big smudge's passes may mix a stamp, on average, in
    /// [`a_big_smudge_scrubbed_fast_catches_up_with_the_mouse`]: mixed once a run of stamps, about
    /// 5,500 (10 stamps a pass); stamp by stamp, about 43,500 (and a move took 2.3 s on a busy PC).
    const MIXED_A_STAMP: f64 = 15_000.0;

    /// The same without the budget, to compare (`cargo test -p tooncraft-core --lib -- --ignored
    /// --nocapture without_the_budget`).
    #[test]
    #[ignore]
    fn a_big_eraser_scrubbed_fast_without_the_budget() {
        let (without, _, _) = caught_up_after(None);
        println!("without the budget: caught up {:.0} ms after the mouse stopped", without.as_secs_f64() * 1000.0);
    }

    /// Every tool that drags over the canvas scrubbed fast (as in [`caught_up_after`], with the
    /// frame's budget) over the 1920 × 1080 canvas shown 1:1 and over the largest, 4096 × 4096,
    /// fitted: how long after the mouse stopped each caught up, its slowest move and all its moves'
    /// time (`cargo test -p tooncraft-core --lib -- --ignored --nocapture fast_drags_measured`).
    #[test]
    #[ignore]
    fn fast_drags_measured() {
        let tools = [
            Tool::Brush,
            Tool::Eraser,
            Tool::Smudge,
            Tool::Selection,
            Tool::Pointer,
            Tool::Pipette,
            Tool::Fill,
            Tool::Path,
        ];
        for side in [None, Some((4096, 4096))] {
            for tool in tools {
                let r = scrub(tool, side, Some(MOVE_BUDGET));
                println!(
                    "{tool:?} over {}: caught up {:.0} ms after the mouse stopped, slowest move {:.1} ms, all moves {:.0} \
                     ms, ink {} -> {}, changed {}",
                    side.map_or("1920 x 1080".to_string(), |(w, h)| format!("{w} x {h}")),
                    r.caught.as_secs_f64() * 1000.0,
                    r.slowest.as_secs_f64() * 1000.0,
                    r.spent.as_secs_f64() * 1000.0,
                    r.before,
                    r.after,
                    r.changed
                );
            }
        }
    }
}
