use super::*;

fn at(t0: Instant, ms: u64) -> Instant {
    t0 + Duration::from_millis(ms)
}

fn down(id: u64, kind: PointerKind, x: f32, late: f32) -> Option<Seen> {
    Some(Seen::Down { id, kind, place: (x, 800.0), pressure: 0.42, late })
}

fn up(id: u64, x: f32, doing: (&'static str, bool)) -> Option<Seen> {
    Some(Seen::Up { id, place: (x, 820.0), doing })
}

fn event(phase: Phase, id: u64, kind: PointerKind, x: f32) -> PointerEvent {
    PointerEvent { id, phase, kind, x, y: 40.0, pressure: 0.5, radius: 0.0, tilt: 0.0, orientation: 0.0, time: 0.0 }
}

/// Each press and lift is kept with what it was (the pointer, its kind and pressure, where, how
/// late after its event the app took it) and, lifting, what it did; written once, oldest first,
/// with how long before each was.
#[test]
fn the_ring_says_each_press_and_lift() {
    let t0 = Instant::now();
    let mut ring = Ring::new();
    assert!(ring.note(t0, down(3, PointerKind::Pen, 1203.0, 3.13), None).nothing.is_none());
    assert!(ring.note(at(t0, 300), up(3, 1296.0, ("a stroke", true)), None).nothing.is_none());
    // a finger resting meanwhile, taken back by the system (a palm)
    ring.note(at(t0, 400), down(4, PointerKind::Touch, 100.0, f32::NAN), None);
    ring.note(at(t0, 800), Some(Seen::TakenBack { id: 4, doing: ("nothing", false) }), None);
    // two fingers tapped: an undo
    ring.note(at(t0, 1000), down(5, PointerKind::Touch, 500.0, 2.0), None);
    ring.note(at(t0, 1010), down(6, PointerKind::Touch, 700.0, 2.0), None);
    ring.note(at(t0, 1090), up(5, 500.0, ("a gesture", true)), Some("undo"));
    ring.note(at(t0, 1100), up(6, 700.0, ("a gesture", true)), None);
    // a finger the canvas hears no more of
    ring.note(at(t0, 1140), down(7, PointerKind::Touch, 300.0, 1.0), None);
    ring.note(at(t0, 1200), Some(Seen::Gone(vec![7])), None);
    let said = ring.said(at(t0, 2000), "with a slow frame", false).unwrap();
    assert_eq!(
        said,
        "the last 10 touches (10 in this run so far), oldest first, with a slow frame:\n    -2.0 s  down #3 pen, \
         pressure 0.42 at 1200,800 px, taken 3.1 ms after its event\n    -1.7 s  up #3 pen at 1300,820 px after 300 \
         ms: a stroke\n    -1.6 s  down #4 finger at 100,800 px\n    -1.2 s  taken back by the system #4 finger \
         after 400 ms: nothing\n    -1.0 s  down #5 finger at 500,800 px, taken 2.0 ms after its event\n    -1.0 s  \
         down #6 finger at 700,800 px, taken 2.0 ms after its event\n    -0.9 s  up #5 finger at 500,820 px after 90 \
         ms: undo\n    -0.9 s  up #6 finger at 700,820 px after 90 ms: a gesture\n    -0.9 s  down #7 finger at \
         300,800 px, taken 1.0 ms after its event\n    -0.8 s  #7 finger's lift never came, after 60 ms"
    );
    // written once
    assert!(ring.said(at(t0, 200_000), "again", false).is_none());
    // a crash says the newest, written or not
    assert!(ring.said(at(t0, 200_000), "as the app crashed", true).unwrap().starts_with("the last 10 touches"));
}

/// A press that did nothing says so in a line of its own (at most once each [`NOTHING_EVERY`],
/// with how many more since), and wants the ring written only where it was a gesture of more than
/// one finger; one that drew, or made a gesture, says nothing.
#[test]
fn a_press_that_started_nothing_says_so() {
    let t0 = Instant::now();
    let mut ring = Ring::new();
    ring.note(t0, down(1, PointerKind::Touch, 400.0, 2.5), None);
    let noted = ring.note(at(t0, 90), up(1, 400.0, ("a finger waiting to draw", false)), None);
    assert_eq!(
        noted.nothing.as_deref(),
        Some(
            "a press started nothing: a finger at 400,800 px for 90 ms, taken 2.5 ms after its event (a finger \
             waiting to draw)"
        )
    );
    assert!(!noted.write);
    // two more soon after: counted, not said
    for k in 1..=2 {
        ring.note(at(t0, 1000 * k), down(1, PointerKind::Touch, 400.0, 2.5), None);
        assert!(ring.note(at(t0, 1000 * k + 50), up(1, 400.0, ("nothing", false)), None).nothing.is_none());
    }
    // a pen's stroke, a finger whose stroke began as it lifted (a dot), a tap that undid: nothing said
    ring.note(at(t0, 4000), down(2, PointerKind::Pen, 400.0, 1.0), None);
    assert!(ring.note(at(t0, 4100), up(2, 400.0, ("a stroke", true)), None).nothing.is_none());
    ring.note(at(t0, 4500), down(2, PointerKind::Touch, 400.0, 1.0), None);
    let dot = ring.note(at(t0, 4600), up(2, 400.0, ("a finger waiting to draw", false)), Some("a stroke"));
    assert!(dot.nothing.is_none());
    ring.note(at(t0, 5000), down(2, PointerKind::Touch, 400.0, 1.0), None);
    assert!(ring.note(at(t0, 5100), up(2, 400.0, ("nothing", false)), Some("undo")).nothing.is_none());
    // a stroke begun by a move (a waiting finger), then lifted: nothing said
    ring.note(at(t0, 6000), down(2, PointerKind::Touch, 400.0, 1.0), None);
    ring.note(at(t0, 6040), None, Some("a stroke"));
    assert!(ring.note(at(t0, 6100), up(2, 400.0, ("a stroke", true)), None).nothing.is_none());
    // two fingers tapped past the wait, doing nothing: said with the two before, and the ring
    // wanted
    ring.note(at(t0, 11_000), down(7, PointerKind::Touch, 400.0, 1.0), None);
    ring.note(at(t0, 11_010), down(8, PointerKind::Touch, 600.0, 1.0), None);
    assert!(ring.note(at(t0, 11_080), up(7, 400.0, ("nothing", false)), None).nothing.is_none());
    let noted = ring.note(at(t0, 11_090), up(8, 600.0, ("nothing", false)), None);
    assert_eq!(
        noted.nothing.as_deref(),
        Some(
            "a press started nothing: a finger at 400,800 px for 90 ms, 2 pointers, taken 1.0 ms after its event \
             (nothing) (2 more since the last such line)"
        )
    );
    assert!(noted.write);
}

/// A pointer whose lift never came (the system's pointers no longer list it as another lands, the
/// canvas hears no more of it, or another lands under its number) is let go, so the press ends.
#[test]
fn a_lift_that_never_came_ends_the_press() {
    let t0 = Instant::now();
    let mut ring = Ring::new();
    ring.note(t0, down(1, PointerKind::Touch, 0.0, 1.0), None);
    ring.note(at(t0, 10), down(2, PointerKind::Touch, 0.0, 1.0), None);
    let noted = ring.note(at(t0, 2000), Some(Seen::Pointers(vec![])), None);
    assert!(noted.nothing.is_some() && noted.write);
    let said = ring.said(at(t0, 2000), "now", false).unwrap();
    assert!(said.ends_with("#2 finger's lift never came, after 1990 ms"), "{said}");
    // landing again under a number held
    ring.note(at(t0, 3000), down(1, PointerKind::Pen, 0.0, 1.0), None);
    ring.note(at(t0, 3100), down(1, PointerKind::Pen, 0.0, 1.0), None);
    assert_eq!(ring.pointers_down(), 1);
    // the system still has it as another lands: kept; heard of no more: let go
    ring.note(at(t0, 3200), Some(Seen::Pointers(vec![1, 5])), None);
    assert_eq!(ring.pointers_down(), 1);
    ring.note(at(t0, 3300), Some(Seen::Gone(vec![1])), None);
    assert_eq!(ring.pointers_down(), 0);
}

/// The ring writes at most [`WRITE_MOST`] entries, at most once each [`WRITE_EVERY`] (a crash's
/// whenever), and keeps the last [`KEPT`].
#[test]
fn writes_are_few_and_short() {
    let t0 = Instant::now();
    let mut ring = Ring::new();
    for k in 0..500u64 {
        ring.note(at(t0, k * 10), down(1, PointerKind::Pen, 0.0, 1.0), None);
        ring.note(at(t0, k * 10 + 5), up(1, 0.0, ("a stroke", true)), None);
    }
    let said = ring.said(at(t0, 6000), "after a stroke that lagged", false).unwrap();
    assert!(said.starts_with("the last 30 touches (1000 in this run so far, 170 before them left out)"), "{said}");
    assert_eq!(said.lines().count(), 1 + WRITE_MOST);
    ring.note(at(t0, 7000), down(1, PointerKind::Pen, 0.0, 1.0), None);
    assert!(ring.said(at(t0, 7000), "again", false).is_none(), "within a minute");
    assert!(ring.said(at(t0, 7000), "as the app crashed", true).is_some());
    ring.note(at(t0, 8000), down(1, PointerKind::Pen, 0.0, 1.0), None);
    let later = ring.said(at(t0, 7000) + WRITE_EVERY, "again", false).unwrap();
    assert!(later.starts_with("the last 1 touches (1002 in this run so far)"), "{later}");
}

/// What waits to be written is written once the session is let go ([`write_wanted`]): the line of
/// a press that started nothing as it ends, the ring once a stroke lagged; asked again within a
/// minute, nothing more, and with nothing waiting, nothing. A crash's lines take the newest,
/// written or not.
#[test]
fn what_waits_is_written_once_the_session_is_let_go() {
    let nothing = |_: u64| ("nothing", false);
    let (crash, lines) = capture::captured(|| {
        let tap = |id: u64, x: f32| {
            took(Seen::of(&event(Phase::Down, id, PointerKind::Touch, x), 2.0, nothing), None);
            // (a move notes nothing)
            took(Seen::of(&event(Phase::Move, id, PointerKind::Touch, x), 2.0, nothing), None);
            took(Seen::of(&event(Phase::Up, id, PointerKind::Touch, x), f32::NAN, nothing), None);
        };
        tap(1, 100.0);
        write_wanted();
        write_wanted();
        tap(2, 200.0);
        want("after a stroke that lagged");
        write_wanted();
        want("after a stroke that lagged");
        write_wanted();
        recent("as the app crashed")
    });
    assert_eq!(lines.len(), 2, "{lines:#?}");
    let tap = &lines[0];
    assert!(tap.starts_with("a press started nothing: a finger at 100,40 px for "), "{tap}");
    assert!(tap.ends_with(" ms, taken 2.0 ms after its event (nothing)"), "{tap}");
    let ring = &lines[1];
    let head = "the last 4 touches (4 in this run so far), oldest first, after a stroke that lagged:\n";
    assert!(ring.starts_with(head), "{ring}");
    assert_eq!(ring.lines().count(), 5, "{ring}");
    assert!(ring.contains(" s  down #1 finger at 100,40 px, taken 2.0 ms after its event\n"), "{ring}");
    assert!(ring.contains(" s  up #2 finger at 200,40 px after ") && ring.ends_with(" ms: nothing"), "{ring}");
    let crash = crash.unwrap_or_default();
    assert!(
        crash.starts_with("the last 4 touches (4 in this run so far), oldest first, as the app crashed:"),
        "{crash}"
    );
}

/// The log's size over half an hour of drawing as laggy as can be: a stroke every 1.5 s, every
/// one lagged (the ring asked for each time), and a tap that started nothing every 4 s. What the
/// ring and its lines add stays under 100 KB; what the strokes' lines add (what was queued at
/// the lift, their way to the app and to the screen, and the line of an end shown late, as long as
/// they come, as many as the log's bound on strokes lets through) under 100 KB too. The log keeps 8 MB of a run's.
#[test]
fn half_an_hour_of_laggy_drawing_adds_little_to_the_log() {
    let t0 = Instant::now();
    let mut ring = Ring::new();
    let mut notes = crate::applog::notes::Notes::new();
    let ends = "; 120 samples queued at the lift, all laid 1200 ms after it, the last 120 not shown yet (the oldest \
                1400 ms old); event to app 120 ms median, 480 ms p95, 960 ms at most; on screen 120 ms after handed \
                over (median, estimated); touch to screen 240 ms median, 960 ms p95, 1920 ms at most";
    let late = "stroke's end: the last of a stroke showed only 1400 ms after the lift";
    let (mut bytes, mut stroke_bytes) = (0usize, 0usize);
    let (mut lines, mut writes, mut strokes) = (0, 0, 0);
    let mut ms = 0u64;
    while ms < 30 * 60 * 1000 {
        ring.note(at(t0, ms), down(1, PointerKind::Pen, 1200.0, 3.0), None);
        ring.note(at(t0, ms + 600), up(1, 1500.0, ("a stroke", true)), None);
        if notes.take("stroke", crate::applog::input::STROKES, ends, at(t0, ms + 600)).is_some() {
            stroke_bytes += ends.len();
            strokes += 1;
        }
        if notes.take("stroke's end", crate::applog::input::STROKES, late, at(t0, ms + 700)).is_some() {
            stroke_bytes += late.len();
        }
        if let Some(text) = ring.said(at(t0, ms + 600), "after a stroke that lagged", false) {
            bytes += text.len();
            writes += 1;
        }
        if ms % 4000 < 1500 {
            ring.note(at(t0, ms + 900), down(2, PointerKind::Touch, 300.0, 2.0), None);
            let noted = ring.note(at(t0, ms + 980), up(2, 300.0, ("nothing", false)), None);
            if let Some(line) = noted.nothing {
                bytes += line.len();
                lines += 1;
            }
        }
        ms += 1500;
    }
    println!(
        "half an hour: {writes} writes of the ring, {lines} lines of presses that did nothing, {bytes} bytes; {strokes} \
         strokes' lines told, their ends adding {stroke_bytes} bytes"
    );
    assert!(bytes < 100 << 10, "{bytes} bytes");
    assert!(stroke_bytes < 100 << 10, "{stroke_bytes} bytes");
}

/// Noting a press and a lift costs well under a microsecond each, through the ring's lock as the
/// session takes them (what a lifting pointer was doing asked): the fastest of fifty short runs,
/// spread over a tenth of a second, counts (a busy spell slows some, not all).
#[test]
fn noting_a_press_and_a_lift_costs_well_under_a_microsecond() {
    const PRESSES: usize = 2_000;
    let ring = Mutex::new(Ring::new());
    let mut fastest = f64::MAX;
    let (pressed, lifted) =
        (event(Phase::Down, 1, PointerKind::Pen, 10.0), event(Phase::Up, 1, PointerKind::Pen, 10.0));
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(2));
        let began = Instant::now();
        for _ in 0..PRESSES {
            let seen = Seen::of(std::hint::black_box(&pressed), 2.0, |_| ("a stroke", true));
            ring.lock().unwrap().note(Instant::now(), seen, None);
            let seen = Seen::of(std::hint::black_box(&lifted), f32::NAN, |_| ("a stroke", true));
            ring.lock().unwrap().note(Instant::now(), seen, None);
        }
        fastest = fastest.min(began.elapsed().as_secs_f64() * 1e6 / (2 * PRESSES) as f64);
    }
    println!("noting a press or a lift: {fastest:.3} µs (the fastest of 50 runs)");
    assert!(fastest < 1.0, "{fastest:.3} µs");
}

/// Through the session: a finger's tap too quick to draw started nothing (its line once the
/// session is let go), and a pen's stroke whose events came a fifth of a second after the system
/// timed them lagged: the touches' last presses and lifts go in the log after its line, each with
/// how late it came and what it did.
#[test]
fn a_stroke_that_lagged_through_the_session_writes_the_touches() {
    let s = crate::Session::new();
    s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.fit();
    if s.edit(|e| e.tool()) != crate::editor::Tool::Brush {
        s.tap_tool(crate::editor::Tool::Brush);
    }
    let at = |id: u64, phase: Phase, kind: PointerKind, x: f32, ago: f32| {
        s.pointer_now(id, phase, kind, x, 60.0, 0.6, 0.0, 0.0, 0.0, ago);
    };
    let (((), strokes), ring) = capture::captured(|| {
        crate::applog::notes::capture::captured(|| {
            at(5, Phase::Down, PointerKind::Touch, 50.0, 0.002);
            at(5, Phase::Up, PointerKind::Touch, 50.0, 0.002);
            at(1, Phase::Down, PointerKind::Pen, 100.0, 0.2);
            let sample = crate::PointerSample {
                x: 140.0,
                y: 60.0,
                pressure: 0.6,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                ago: 0.2,
            };
            s.pointer_moves(1, PointerKind::Pen, vec![sample]);
            at(1, Phase::Up, PointerKind::Pen, 170.0, 0.2);
        })
    });
    let stroke = strokes.iter().find(|l| l.starts_with("stroke: ")).unwrap_or_else(|| panic!("{strokes:?}"));
    assert!(
        stroke.ends_with("; event to app 200 ms median, 200 ms p95, 200 ms at most; on screen: no refresh times here"),
        "{stroke}"
    );
    assert_eq!(ring.len(), 2, "{ring:#?}");
    let tap = &ring[0];
    assert!(tap.starts_with("a press started nothing: a finger at 50,60 px for "), "{tap}");
    assert!(tap.contains(" ms, taken 2.0 ms after its event ("), "{tap}");
    let written = &ring[1];
    let head = "the last 4 touches (4 in this run so far), oldest first, after a stroke that lagged:\n";
    assert!(written.starts_with(head), "{written}");
    assert!(written.contains(" s  down #5 finger at 50,60 px, taken 2.0 ms after its event\n"), "{written}");
    assert!(
        written.contains(" s  down #1 pen, pressure 0.60 at 100,60 px, taken 200.0 ms after its event\n"),
        "{written}"
    );
    assert!(written.contains(" s  up #1 pen at 170,60 px after ") && written.ends_with(" ms: a stroke"), "{written}");
}

/// A slow frame's line and a stall's come with the touches' last presses and lifts; a frame that
/// wasn't slow and the thread's answer don't.
#[test]
fn a_slow_frame_and_a_stall_write_the_touches() {
    use crate::applog::{ThreadWatch, WatchTold};
    let s = crate::Session::new();
    let pressed = || took(Seen::of(&event(Phase::Down, 1, PointerKind::Pen, 100.0), 3.0, |_| ("nothing", false)), None);
    // (the frame's and the stall's own lines kept out of the run's notes)
    let written = |f: &dyn Fn()| {
        let ((), ring) = capture::captured(|| {
            pressed();
            crate::applog::notes::capture::captured(f);
        });
        ring
    };
    let frame = |drawn: u64| {
        let g = crate::gather(&mut s.shared.state.lock(), 0.0);
        s.shared.frame_took(&g, Duration::from_millis(drawn));
    };
    let slow = written(&|| frame(1000));
    assert_eq!(slow.len(), 1, "{slow:?}");
    assert!(slow[0].starts_with("the last 1 touches (1 in this run so far), oldest first, with a slow frame:\n"));
    assert!(slow[0].ends_with("down #1 pen, pressure 0.50 at 100,40 px, taken 3.0 ms after its event"), "{slow:?}");
    let stalled = written(&|| ThreadWatch::default().tell(WatchTold::Stalled { ms: 400 }, "at".to_owned()));
    assert_eq!(stalled.len(), 1, "{stalled:?}");
    let head =
        "the last 1 touches (1 in this run so far), oldest first, as the app's thread was kept from its input:\n";
    assert!(stalled[0].starts_with(head), "{stalled:?}");
    // the thread answering again writes nothing
    assert!(written(&|| ThreadWatch::default().tell(WatchTold::Answered { ms: 1 }, String::new())).is_empty());
}
