use std::time::{Duration, Instant};

use parking_lot::Mutex;

use super::*;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// What the line says where neither end is known (the desktop, or samples handed over untimed).
const NO_ENDS: &str = "; event to app: no event times here; on screen: no refresh times here";

/// Not known: a sample handed over with no time of its event.
const UNTIMED: f32 = f32::NAN;

/// A sample of `pointer` came at `arrived`, `age` ms after its event, and was taken in, as the
/// session takes each.
fn came(lag: &mut StrokeLag, pointer: u64, arrived: f64, age: f32) {
    lag.event_came(pointer, age);
    lag.taken(pointer, arrived, age);
}

/// A scripted stroke of three frames: each sample's time from coming to the frame that showed it
/// (20, 16; 40, 25, 20; 8 ms), the frames' times (5, 12, 7 ms), the queue's most (3), the stamps'
/// time over the stroke (30 ms on the processor, 6 on the GPU) come out as the line says them. A
/// sample taken in after a frame is gathered is the next frame's, another pointer's isn't the
/// stroke's, a frame gathered before the stroke isn't one of its frames, and a sample still
/// waiting as it ends isn't told.
#[test]
fn a_stroke_s_lag_is_told_from_its_samples_and_frames() {
    let mut lag = StrokeLag::default();
    // a frame gathered before the stroke began
    lag.gathered();
    lag.began(1, "pen", Some(("Pencil".to_owned(), 12.0)), (ms(100), ms(50)));
    lag.shown(0.001, ms(90), None);
    lag.taken(1, 0.000, UNTIMED);
    lag.taken(1, 0.004, UNTIMED);
    lag.queued(2);
    lag.gathered();
    // (after the frame is gathered: the next frame's; and another pointer's)
    lag.taken(1, 0.010, UNTIMED);
    lag.taken(2, 0.011, UNTIMED);
    lag.shown(0.020, ms(5), None);
    lag.taken(1, 0.025, UNTIMED);
    lag.taken(1, 0.030, UNTIMED);
    lag.queued(3);
    lag.gathered();
    lag.shown(0.050, ms(12), None);
    lag.taken(1, 0.060, UNTIMED);
    lag.queued(1);
    lag.gathered();
    lag.shown(0.068, ms(7), None);
    // a frame shown again without being gathered isn't another, and a sample left waiting isn't told
    lag.shown(0.070, ms(100), None);
    lag.taken(1, 0.069, UNTIMED);
    let ended = lag.ended((ms(130), ms(56))).unwrap();
    assert_eq!(
        ended.words,
        format!(
            "“Pencil” at 12 px; pen to paint 20 ms median, 40 ms p95, 40 ms at most; 3 frames, 7.0 ms median, 12 ms \
             slowest; at most 3 samples waiting at once, 2.0 a frame; stamps 10 ms a frame on the processor, 2.0 ms \
             on the GPU{NO_ENDS}"
        )
    );
    assert!(!ended.lagged);
    // forgotten: a finger's stroke no frame showed says so, and its stamps' time in all
    lag.began(3, "touch", None, (ms(0), ms(0)));
    lag.taken(3, 1.0, UNTIMED);
    assert_eq!(
        lag.ended((ms(4), ms(0))).map(|e| e.words),
        Some(format!(
            "touch to paint: no sample shown while it was laid; no frame drawn while it was laid; at most 0 samples \
             waiting at once; stamps 4.0 ms on the processor, 0.0 ms on the GPU{NO_ENDS}"
        ))
    );
    // no stroke: nothing to tell
    assert_eq!(lag.ended((ms(0), ms(0))), None);
}

/// The events' way to the app: each of the stroke's samples' time from its event (as the system
/// timed it) to its being handed over, from the press to the lift; another pointer's and a sample
/// whose time isn't known count for nothing, and a stroke with none known says it isn't known.
#[test]
fn the_events_way_to_the_app_is_told() {
    let mut lag = StrokeLag::default();
    // another pointer's event before it: nothing of the stroke's
    came(&mut lag, 9, 0.000, 30.0);
    // the press, 4 ms after its event, begins it; then a batch of four, the oldest 10 ms before
    // it came
    lag.event_came(1, 4.0);
    lag.began(1, "pen", None, (ms(0), ms(0)));
    lag.taken(1, 0.000, 4.0);
    for age in [10.0, 7.0, 4.0, 1.0] {
        came(&mut lag, 1, 0.010, age);
    }
    // another pointer's, and one whose time isn't known
    came(&mut lag, 2, 0.011, 50.0);
    came(&mut lag, 1, 0.012, UNTIMED);
    // the lift, 2 ms after its event: counted as it comes, before the stroke ends
    lag.event_came(1, 2.0);
    let words = lag.ended((ms(0), ms(0))).unwrap().words;
    assert!(
        words.ends_with("; event to app 4.0 ms median, 10 ms p95, 10 ms at most; on screen: no refresh times here"),
        "{words}"
    );
    lag.taken(1, 0.020, 2.0);
    // forgotten: the next stroke's are its own
    lag.event_came(1, 3.0);
    lag.began(1, "pen", None, (ms(0), ms(0)));
    lag.taken(1, 1.0, 3.0);
    let words = lag.ended((ms(0), ms(0))).unwrap().words;
    assert!(words.contains("; event to app 3.0 ms median, 3.0 ms p95, 3.0 ms at most;"), "{words}");
    // none known: not known
    lag.event_came(1, UNTIMED);
    lag.began(1, "pen", None, (ms(0), ms(0)));
    came(&mut lag, 1, 2.0, UNTIMED);
    let words = lag.ended((ms(0), ms(0))).unwrap().words;
    assert!(words.contains("; event to app: no event times here;"), "{words}");
}

/// An event's age is believed as the interface measured it from the system's own time, within a
/// minute; none at all means it wasn't known (but on Android, where every event is timed), and a
/// negative or a wild one isn't believed.
#[test]
fn event_ages_are_believed_from_the_system_s_own_times() {
    assert_eq!(event_age_ms(0.003), 3.0);
    assert_eq!(event_age_ms(59.0), 59_000.0);
    assert!(event_age_ms(61.0).is_nan());
    assert!(event_age_ms(-0.001).is_nan());
    assert!(event_age_ms(f32::NAN).is_nan());
    assert!(event_age_ms(f32::INFINITY).is_nan());
    assert_eq!(event_age_ms(0.0).is_nan(), !cfg!(target_os = "android"));
}

/// The frames' way to the screen: from each frame's being handed over to its showing (the
/// median), and from each sample's event to the screen showing it (median, p95, most), said
/// estimated where any was; a sample whose event time isn't known counts in neither but the
/// frames'. Told by the system, it says so.
#[test]
fn the_way_to_the_screen_is_told() {
    let screen = |at: f64, told: bool| Some(OnScreen { at, told });
    let mut lag = StrokeLag::default();
    lag.began(1, "pen", None, (ms(0), ms(0)));
    // the press's event 3 ms before it came at 0
    lag.taken(1, 0.000, 3.0);
    lag.gathered();
    // handed over at 5 ms, on the screen at 21: 16 ms after, 21 + 3 from its event
    lag.shown(0.005, ms(4), screen(0.021, false));
    // two more at 10 ms, their events 2 and 6 ms before; one with no event time
    lag.taken(1, 0.010, 2.0);
    lag.taken(1, 0.010, 6.0);
    lag.taken(1, 0.011, UNTIMED);
    lag.gathered();
    // handed over at 15, shown at 29 (14 after): 19 + 2 and 19 + 6 from their events
    lag.shown(0.015, ms(4), screen(0.029, false));
    let ended = lag.ended((ms(0), ms(0))).unwrap();
    assert!(
        ended.words.ends_with(
            "; on screen 14 ms after handed over (median, estimated); pen to screen 24 ms median, 25 ms p95, 25 ms \
             at most"
        ),
        "{}",
        ended.words
    );
    assert!(!ended.lagged);
    // told by the system; a finger's
    lag.began(2, "touch", None, (ms(0), ms(0)));
    lag.taken(2, 0.000, 1.0);
    lag.gathered();
    lag.shown(0.002, ms(1), screen(0.010, true));
    let words = lag.ended((ms(0), ms(0))).unwrap().words;
    assert!(
        words.ends_with(
            "; on screen 8.0 ms after handed over (median, as told); touch to screen 11 ms median, 11 ms p95, 11 ms at \
             most"
        ),
        "{words}"
    );
    // on the screen, but no event times: the whole way isn't known
    lag.began(1, "pen", None, (ms(0), ms(0)));
    lag.taken(1, 0.000, UNTIMED);
    lag.gathered();
    lag.shown(0.002, ms(1), screen(0.010, false));
    let words = lag.ended((ms(0), ms(0))).unwrap().words;
    assert!(
        words.ends_with(
            "; event to app: no event times here; on screen 8.0 ms after handed over (median, estimated); pen to \
             screen: no event times"
        ),
        "{words}"
    );
}

/// A stroke lagged where its whole way from the pen to the screen took more than [`LAGGED_MS`] at
/// its 95th percentile; where the screen's end isn't known, the event's way to the app and on to
/// the frame shown count.
#[test]
fn a_stroke_lagged_past_a_tenth_of_a_second() {
    let stroke = |handed: f64, screen: Option<f64>, age: f32| {
        let mut lag = StrokeLag::default();
        lag.event_came(1, age);
        lag.began(1, "pen", None, (ms(0), ms(0)));
        lag.taken(1, 0.0, age);
        lag.gathered();
        lag.shown(handed, ms(1), screen.map(|at| OnScreen { at, told: false }));
        lag.ended((ms(0), ms(0))).unwrap().lagged
    };
    assert!(!stroke(0.010, Some(0.060), 5.0));
    assert!(stroke(0.010, Some(0.100), 5.0), "100 ms to the screen and 5 before the app");
    assert!(!stroke(0.090, None, 5.0));
    assert!(stroke(0.090, None, 20.0), "20 ms to the app and 90 to the frame");
    assert!(stroke(0.120, None, UNTIMED), "120 ms to the frame, the event's time not known");
}

/// The middles are nearest-rank: the median of an even count is the lower middle one; none is 0.
#[test]
fn percentiles_are_nearest_rank() {
    assert_eq!(percentile(&mut [4.0, 1.0, 3.0, 2.0], 0.5), 2.0);
    assert_eq!(percentile(&mut [5.0, 1.0, 4.0, 2.0, 3.0], 0.5), 3.0);
    let mut hundred: Vec<f32> = (1..=100).rev().map(|k| k as f32).collect();
    assert_eq!(percentile(&mut hundred, 0.95), 95.0);
    assert_eq!(percentile(&mut [], 0.5), 0.0);
}

/// Watching a stroke costs well under a microsecond a sample, as the session does it (the lock
/// round each call, the sample's event's age counted as it comes, the stamps' clock read
/// round a batch of stamps for each sample, a frame every fourth sample with when it shows on the
/// screen), even in a debug build: the fastest of five strokes of 40 000 samples (a busy spell
/// slows one, not all). Working out the line of a stroke as long as it keeps whole (65 536
/// samples, a 240 Hz pen's four and a half minutes) takes a few milliseconds, once, as it ends.
#[test]
fn watching_a_stroke_costs_well_under_a_microsecond_a_sample() {
    const SAMPLES: u32 = 40_000;
    let lag = Mutex::new(StrokeLag::default());
    let mut fastest = Duration::MAX;
    for _ in 0..5 {
        lag.lock().began(1, "pen", Some(("Pencil".to_owned(), 12.0)), (Duration::ZERO, Duration::ZERO));
        let started = Instant::now();
        for k in 0..SAMPLES {
            let at = f64::from(k) / 240.0;
            let age = event_age_ms(std::hint::black_box(0.002));
            lag.lock().event_came(1, age);
            let laying = Instant::now();
            lag.lock().taken(1, at, age);
            std::hint::black_box(laying.elapsed());
            if k % 4 == 3 {
                lag.lock().queued(4);
                lag.lock().gathered();
                let screen = OnScreen { at: at + 0.020, told: false };
                lag.lock().shown(at + 0.008, ms(6), Some(screen));
            }
        }
        fastest = fastest.min(started.elapsed() / SAMPLES);
        let words = lag.lock().ended((ms(1000), Duration::ZERO)).map(|e| e.words).unwrap_or_default();
        assert!(words.contains("10000 frames, 6.0 ms median"), "{words}");
        assert!(words.contains("at most 4 samples waiting at once, 4.0 a frame"), "{words}");
        assert!(words.contains("; event to app 2.0 ms median, 2.0 ms p95, 2.0 ms at most; "), "{words}");
        assert!(words.contains("; on screen 12 ms after handed over (median, estimated); pen to screen "), "{words}");
    }
    // the longest stroke kept whole, its line worked out
    lag.lock().began(1, "pen", None, (Duration::ZERO, Duration::ZERO));
    for k in 0..KEPT as u32 {
        let at = f64::from(k) / 240.0;
        let mut lag = lag.lock();
        came(&mut lag, 1, at, (k % 9) as f32);
        lag.gathered();
        let handed = at + 0.004 + f64::from(k % 7) * 0.001;
        lag.shown(handed, ms(u64::from(k % 11)), Some(OnScreen { at: handed + 0.012, told: false }));
    }
    let ending = Instant::now();
    let words = lag.lock().ended((Duration::ZERO, Duration::ZERO)).map(|e| e.words).unwrap_or_default();
    let ended = ending.elapsed();
    eprintln!("watching a stroke: {fastest:?} a sample at the fastest; a {KEPT}-sample line worked out in {ended:?}");
    assert!(words.contains("pen to paint 7.0 ms median"), "{words}");
    assert!(words.contains("; pen to screen "), "{words}");
    assert!(fastest < Duration::from_micros(1), "{fastest:?} a sample");
    assert!(ended < Duration::from_millis(100), "{ended:?}");
}

/// A session as the tests below hand it input: the brush in hand, the canvas fit in a window of
/// 300 × 200.
fn brush_session() -> std::sync::Arc<crate::Session> {
    let s = crate::Session::new();
    s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.fit();
    if s.edit(|e| e.tool()) != crate::editor::Tool::Brush {
        s.tap_tool(crate::editor::Tool::Brush);
    }
    s
}

/// Through the session, as the Android app hands it a pen's input (each sample with how long
/// before it the system timed it) while the canvas's own thread takes the samples in with its
/// frames, each frame's showing on the screen worked out: the stroke's line tells the events' way
/// to the app (the press's and the lift's among them), the frames' to the screen, and the whole way
/// from the pen to the screen, longer than to the paint by both ends.
#[test]
fn a_pen_stroke_through_the_session_tells_the_whole_way_from_the_pen_to_the_screen() {
    use crate::{Phase, PointerKind, PointerSample};
    let s = brush_session();
    s.shared.frames_take_moves.store(true, std::sync::atomic::Ordering::Release);
    let pen = |phase: Phase, x: f32, ago: f32| {
        s.pointer_now(1, phase, PointerKind::Pen, x, 100.0, 0.6, 0.0, 0.0, 0.0, ago);
    };
    let ((), lines) = crate::applog::notes::capture::captured(|| {
        // each event handed over 3 ms after the system timed it, but the lift's, 9
        pen(Phase::Down, 40.0, 0.003);
        for k in 1..=24u32 {
            let x = 40.0 + 5.0 * k as f32;
            let sample =
                PointerSample { x, y: 100.0, pressure: 0.6, radius: 0.0, tilt: 0.0, orientation: 0.0, ago: 0.003 };
            s.pointer_moves(1, PointerKind::Pen, vec![sample]);
            if k % 8 == 0 {
                let (g, _) = crate::gather_away(&s.shared, 0.0, |_| true).expect("gathered");
                // handed over now, on the screen 20 ms later
                let shows = OnScreen { at: s.shared.now() + 0.020, told: false };
                s.shared.frame_shown(&g, Duration::ZERO, Some(shows));
            }
        }
        pen(Phase::Up, 165.0, 0.009);
    });
    let strokes: Vec<&String> = lines.iter().filter(|l| l.starts_with("stroke: ")).collect();
    assert_eq!(strokes.len(), 1, "{lines:?}");
    let line = strokes[0];
    println!("{line}");
    assert!(line.contains("; event to app 3.0 ms median, 3.0 ms p95, 9.0 ms at most; on screen "), "{line}");
    let after: f32 = line
        .split("; on screen ")
        .nth(1)
        .and_then(|rest| rest.split(" ms after handed over (median, estimated); pen to screen ").next())
        .and_then(|ms| ms.parse().ok())
        .unwrap_or_else(|| panic!("{line}"));
    assert!((18.0..=20.0).contains(&after), "{after} ms: {line}");
    let median = |key: &str| -> f32 {
        line.split(key)
            .nth(1)
            .and_then(|r| r.split(" ms median").next())
            .and_then(|m| m.parse().ok())
            .unwrap_or_else(|| panic!("{key}: {line}"))
    };
    // (each sample's: its way to the app, to the frame and on to the screen; said to the ms)
    assert!(median("; pen to screen ") >= median("; pen to paint ") + 3.0 + 18.0 - 1.0, "{line}");
}

/// Through the session as the desktop hands it input (the events' times its own, no refreshes
/// told): the stroke's line says neither end is known.
#[test]
fn a_stroke_handed_over_untimed_says_neither_end_is_known() {
    use crate::{Phase, PointerEvent, PointerKind};
    let s = brush_session();
    let pen = |phase, x: f32| PointerEvent {
        id: 1,
        phase,
        kind: PointerKind::Pen,
        x,
        y: 100.0,
        pressure: 0.5,
        radius: 0.0,
        tilt: 0.0,
        orientation: 0.0,
        time: s.shared.now(),
    };
    let ((), lines) = crate::applog::notes::capture::captured(|| {
        s.pointer(pen(Phase::Down, 40.0));
        s.pointer(pen(Phase::Move, 80.0));
        let (g, _) = crate::gather_away(&s.shared, 0.0, |_| true).expect("gathered");
        s.shared.frame_took(&g, Duration::ZERO);
        s.pointer(pen(Phase::Up, 120.0));
    });
    let line = lines.iter().find(|l| l.starts_with("stroke: ")).unwrap_or_else(|| panic!("{lines:?}"));
    assert!(line.ends_with(NO_ENDS), "{line}");
}
