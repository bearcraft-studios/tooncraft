use std::time::{Duration, Instant};

use super::*;
use crate::applog::notes::capture::captured;
use crate::editor::{Editor, Viewport};
use crate::touch::Touches;
use tooncraft_engine::project::Project;

fn editor() -> Editor {
    let mut e = Editor::new(Project::new("t", 200, 100, 24));
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e
}

fn ev(id: u64, phase: Phase, kind: PointerKind, x: f32, y: f32, pressure: f32, time: f64) -> PointerEvent {
    PointerEvent { id, phase, kind, x, y, pressure, radius: 0.0, tilt: 0.0, orientation: 0.0, time }
}

/// The lines the log is told as `events` go through the canvas's pointers, one by one.
fn told(e: &mut Editor, t: &mut Touches, events: &[PointerEvent]) -> Vec<String> {
    captured(|| {
        for event in events {
            t.handle(e, *event);
        }
    })
    .1
}

fn pen(id: u64, phase: Phase, x: f32, pressure: f32, time: f64) -> PointerEvent {
    ev(id, phase, PointerKind::Pen, x, 100.0, pressure, time)
}

/// A pen tap (down and up in one place) at `x`, at `time`.
fn tap(id: u64, x: f32, time: f64) -> [PointerEvent; 2] {
    [pen(id, Phase::Down, x, 0.4, time), pen(id, Phase::Up, x, 0.0, time + 0.03)]
}

/// A pen's stroke says its samples, its time, its length on the canvas (the screen's 110 units at
/// the canvas's zoom), the pressure it was given while down (not its lift's) and that it lifted.
#[test]
fn a_pen_stroke_is_told_in_one_line_as_it_lifts() {
    let (mut e, mut t) = (editor(), Touches::default());
    let lines = told(
        &mut e,
        &mut t,
        &[
            pen(1, Phase::Down, 100.0, 0.2, 0.0),
            pen(1, Phase::Move, 150.0, 0.5, 0.1),
            pen(1, Phase::Move, 200.0, 0.8, 0.2),
            pen(1, Phase::Up, 210.0, 0.0, 0.3),
        ],
    );
    let length = short(110.0 / e.view().zoom());
    assert_eq!(
        lines,
        [format!(
            "stroke: pen stroke with the brush: 4 samples in 0.30 s, {length} px long on the canvas, pressure \
         0.20–0.80, lifted"
        )]
    );
}

/// A pen that gives no pressure for some samples is told so: those were drawn at full pressure.
#[test]
fn a_pen_s_samples_without_pressure_are_told() {
    let (mut e, mut t) = (editor(), Touches::default());
    let lines = told(
        &mut e,
        &mut t,
        &[
            pen(1, Phase::Down, 100.0, 0.0, 0.0),
            pen(1, Phase::Move, 150.0, 0.5, 0.1),
            pen(1, Phase::Move, 160.0, f32::NAN, 0.15),
            pen(1, Phase::Up, 170.0, 0.0, 0.2),
        ],
    );
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains(", pressure 0.50–0.50, 2 samples with no pressure (drawn at full), lifted"), "{lines:?}");
}

/// Five pen taps in a row are one line (the first told as it is, a dot; the run once a stroke
/// that isn't a dot ends it); a hundred and twenty are told so far at each fiftieth.
#[test]
fn dots_in_a_row_are_told_as_one_run() {
    let (mut e, mut t) = (editor(), Touches::default());
    let mut events: Vec<PointerEvent> =
        (0..5u32).flat_map(|i| tap(1, 60.0 + 20.0 * i as f32, 0.2 * f64::from(i))).collect();
    events.extend([
        pen(1, Phase::Down, 50.0, 0.5, 1.5),
        pen(1, Phase::Move, 120.0, 0.5, 1.6),
        pen(1, Phase::Up, 130.0, 0.5, 1.7),
    ]);
    let lines = told(&mut e, &mut t, &events);
    assert_eq!(lines.len(), 3, "{lines:#?}");
    assert!(
        lines[0].starts_with("stroke: pen stroke with the brush: 2 samples in 0.03 s, 0.0 px long"),
        "{}",
        lines[0]
    );
    assert!(lines[0].ends_with(", a dot, lifted"), "{}", lines[0]);
    assert_eq!(lines[1], "dot strokes: 5 dot strokes in a row (pen, the brush, over 0.83 s)");
    assert!(lines[2].starts_with("stroke: pen stroke with the brush: 3 samples"), "{}", lines[2]);

    // a long run: told so far at 50 and 100, then whole once a pause ends it
    let (mut e, mut t) = (editor(), Touches::default());
    let mut events: Vec<PointerEvent> =
        (0..120u32).flat_map(|i| tap(1, 20.0 + (i % 10) as f32 * 20.0, 0.1 * f64::from(i))).collect();
    events.extend(tap(1, 100.0, 30.0));
    let lines = told(&mut e, &mut t, &events);
    let runs: Vec<&String> = lines.iter().filter(|l| l.starts_with("dot strokes: ")).collect();
    assert_eq!(runs.len(), 3, "{lines:#?}");
    assert!(
        runs[0].starts_with("dot strokes: 50 dot strokes in a row so far (pen, the brush, over 4.9"),
        "{}",
        runs[0]
    );
    assert!(runs[1].starts_with("dot strokes: 100 dot strokes in a row so far"), "{}", runs[1]);
    assert!(runs[2].starts_with("dot strokes: 120 dot strokes in a row (pen"), "{}", runs[2]);
    // the dots told one by one: the first of each run
    assert_eq!(lines.iter().filter(|l| l.ends_with(", a dot, lifted")).count(), 2, "{lines:#?}");
}

/// A pen that goes down again without lifting: told as odd input, and its stroke as ended without
/// a lift (kept); the stroke after is told as it lifts.
#[test]
fn a_repeated_down_is_told_and_ends_the_stroke_without_a_lift() {
    let (mut e, mut t) = (editor(), Touches::default());
    let lines = told(
        &mut e,
        &mut t,
        &[
            pen(1, Phase::Down, 100.0, 0.5, 0.0),
            pen(1, Phase::Move, 150.0, 0.5, 0.05),
            pen(1, Phase::Down, 160.0, 0.5, 0.1),
            pen(1, Phase::Move, 180.0, 0.5, 0.15),
            pen(1, Phase::Up, 190.0, 0.5, 0.2),
        ],
    );
    assert_eq!(lines.len(), 3, "{lines:#?}");
    assert_eq!(lines[0], "odd input: pointer 1 (pen) went down again 0.10 s after its down, without lifting");
    assert!(lines[1].starts_with("stroke not lifted: pen stroke with the brush: 2 samples in 0.10 s"), "{}", lines[1]);
    assert!(lines[1].ends_with(", ended by its pointer going down again without a lift, kept"), "{}", lines[1]);
    assert!(lines[2].starts_with("stroke: pen stroke with the brush: 3 samples in 0.10 s"), "{}", lines[2]);
}

/// A pen whose lift never came, seen as another pen goes down: told, with how long it was down.
#[test]
fn a_lift_that_never_came_is_told_when_another_pen_goes_down() {
    let (mut e, mut t) = (editor(), Touches::default());
    let lines = told(
        &mut e,
        &mut t,
        &[
            pen(1, Phase::Down, 100.0, 0.5, 0.0),
            pen(1, Phase::Move, 150.0, 0.5, 0.05),
            pen(2, Phase::Down, 160.0, 0.5, 0.25),
            pen(2, Phase::Up, 170.0, 0.5, 0.3),
            // a lift for a pointer the log no longer has down, and one never seen
            pen(1, Phase::Up, 150.0, 0.5, 0.4),
            pen(9, Phase::Up, 150.0, 0.5, 0.5),
        ],
    );
    assert_eq!(
        lines[0],
        "odd input: pointer 1 (pen) went down 0.25 s ago and its lift never came (last heard of 0.20 s ago); pointer 2 (pen) went down"
    );
    assert!(lines[1].ends_with(", ended by another pointer going down, kept"), "{}", lines[1]);
    assert!(lines[2].starts_with("stroke: pen stroke with the brush: 2 samples"), "{}", lines[2]);
    assert_eq!(
        &lines[3..],
        [
            "odd input: pointer 1 (pen) lifted without having gone down",
            "odd input: pointer 9 (pen) lifted without having gone down"
        ]
    );
}

/// A mouse's events while a pen draws (a system sending the pen as a mouse too) are counted and
/// told as the pen lifts.
#[test]
fn a_mouse_s_events_in_a_pen_s_stroke_are_told() {
    let (mut e, mut t) = (editor(), Touches::default());
    let mouse = |x: f32, time: f64| ev(0, Phase::Move, PointerKind::Mouse, x, 100.0, 1.0, time);
    let lines = told(
        &mut e,
        &mut t,
        &[
            pen(1, Phase::Down, 100.0, 0.5, 0.0),
            mouse(100.0, 0.01),
            pen(1, Phase::Move, 150.0, 0.5, 0.05),
            mouse(150.0, 0.06),
            mouse(151.0, 0.07),
            pen(1, Phase::Up, 160.0, 0.5, 0.1),
        ],
    );
    assert_eq!(lines.len(), 2, "{lines:#?}");
    assert_eq!(lines[0], "odd input: 3 mouse events came while pen pointer 1 was down");
    assert!(lines[1].starts_with("stroke: pen stroke with the brush: 3 samples"), "{}", lines[1]);
}

/// A pointer that goes down as a pen and comes as a mouse is told, once.
#[test]
fn a_pointer_whose_kind_changes_while_down_is_told_once() {
    let (mut e, mut t) = (editor(), Touches::default());
    let lines = told(
        &mut e,
        &mut t,
        &[
            pen(1, Phase::Down, 100.0, 0.5, 0.0),
            ev(1, Phase::Move, PointerKind::Mouse, 120.0, 100.0, 1.0, 0.05),
            ev(1, Phase::Move, PointerKind::Mouse, 140.0, 100.0, 1.0, 0.06),
            pen(1, Phase::Up, 160.0, 0.5, 0.1),
        ],
    );
    assert_eq!(lines[0], "odd input: pointer 1 went down as a pen and came as a mouse 0.05 s later");
    assert_eq!(lines.iter().filter(|l| l.starts_with("odd input")).count(), 1, "{lines:#?}");
}

/// A stroke the system cancels is told as not lifted, with why; one a second finger calls off too.
#[test]
fn a_cancelled_stroke_is_told_as_not_lifted() {
    let (mut e, mut t) = (editor(), Touches::default());
    let lines = told(
        &mut e,
        &mut t,
        &[
            pen(1, Phase::Down, 100.0, 0.5, 0.0),
            pen(1, Phase::Move, 150.0, 0.5, 0.05),
            pen(1, Phase::Cancel, 150.0, 0.5, 0.1),
        ],
    );
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].starts_with("stroke not lifted: pen stroke with the brush: 2 samples in 0.10 s"), "{}", lines[0]);
    assert!(lines[0].ends_with(", cancelled by the system"), "{}", lines[0]);

    let finger = |id: u64, phase: Phase, x: f32, time: f64| ev(id, phase, PointerKind::Touch, x, 100.0, 1.0, time);
    let (mut e, mut t) = (editor(), Touches::default());
    let lines = told(
        &mut e,
        &mut t,
        &[finger(1, Phase::Down, 100.0, 0.0), finger(1, Phase::Move, 120.0, 0.05), finger(2, Phase::Down, 200.0, 0.1)],
    );
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].starts_with("stroke not lifted: touch stroke with the brush: 1 samples"), "{}", lines[0]);
    assert!(lines[0].ends_with(", called off by a second finger"), "{}", lines[0]);
}

/// A place that isn't a number is told and left out; a press no tool takes, and a finger that
/// draws nothing as Settings says, are told too.
#[test]
fn odd_places_and_presses_not_taken_are_told() {
    let (mut e, mut t) = (editor(), Touches::default());
    let lines = told(&mut e, &mut t, &[ev(4, Phase::Move, PointerKind::Pen, f32::NAN, 3.0, 0.5, 0.0)]);
    assert_eq!(lines, ["odd input: pointer 4 (pen) move at a place that isn't a number: left out"]);

    let (mut e, mut t) = (editor(), Touches::default());
    assert!(e.set_layer_visible(0, false));
    let lines = told(&mut e, &mut t, &[pen(1, Phase::Down, 100.0, 0.5, 0.0), pen(1, Phase::Up, 100.0, 0.5, 0.1)]);
    assert_eq!(
        lines,
        ["press not taken: pen press not taken by the brush (the layer hidden, locked or not one it works on)"]
    );

    let (mut e, mut t) = (editor(), Touches::default());
    t.settings.finger_drawing = false;
    let lines = told(&mut e, &mut t, &[ev(1, Phase::Down, PointerKind::Touch, 100.0, 100.0, 1.0, 0.0)]);
    assert_eq!(
        lines,
        ["press not taken: a finger on the canvas draws nothing: Settings › Gestures has finger drawing off"]
    );
}

/// Through the session, as the interfaces hand it events: a pen's stroke is told, its lag after
/// how it ended (no frame drawn meanwhile here).
#[test]
fn the_session_tells_the_strokes_it_is_handed() {
    let s = crate::Session::new();
    s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    let ((), lines) = captured(|| {
        for event in [
            pen(1, Phase::Down, 100.0, 0.3, 0.0),
            pen(1, Phase::Move, 150.0, 0.6, 0.1),
            pen(1, Phase::Up, 160.0, 0.6, 0.2),
        ] {
            s.pointer(event);
        }
    });
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].starts_with("stroke: pen stroke with the brush: 3 samples in 0.20 s, "), "{}", lines[0]);
    let (name, size, lays) =
        s.edit(|e| (e.brush().name.clone(), e.brush_size_px(), crate::brushes::tip_words(e.brush())));
    let lag = format!(
        ", pressure 0.30–0.60, lifted; “{name}” at {} px, {lays}; pen to paint: no sample shown while it was laid; no \
         frame drawn while it was laid; at most 0 samples waiting at once; stamps ",
        short(size)
    );
    assert!(lines[0].contains(&lag), "{}", lines[0]);
}

/// A long run of strokes is bounded: a thousand strokes in quick succession tell their first
/// fifty.
#[test]
fn many_strokes_tell_a_bounded_number_of_lines() {
    let (mut e, mut t) = (editor(), Touches::default());
    let events: Vec<PointerEvent> = (0..1000u32)
        .flat_map(|i| {
            let at = 0.01 * f64::from(i);
            [
                pen(1, Phase::Down, 50.0, 0.5, at),
                pen(1, Phase::Move, 90.0, 0.5, at + 0.002),
                pen(1, Phase::Up, 100.0, 0.5, at + 0.004),
            ]
        })
        .collect();
    let lines = told(&mut e, &mut t, &events);
    assert_eq!(lines.len(), 50, "{}", lines.len());
}

/// Keeping track of the pointers costs next to nothing beside handling them: a hundred thousand
/// events through the log alone take a few milliseconds (in a debug build, slowest).
#[test]
fn the_log_s_watch_of_the_pointers_is_quick() {
    let mut log = InputLog::default();
    let started = Instant::now();
    let ((), lines) = captured(|| {
        log.event(&pen(1, Phase::Down, 0.0, 0.5, 0.0));
        log.began(&pen(1, Phase::Down, 0.0, 0.5, 0.0), Tool::Brush, None, Some(Vec2::new(0.0, 0.0)), 1.0);
        for i in 1..100_000u32 {
            let event = pen(1, Phase::Move, i as f32 * 0.01, 0.5, f64::from(i) * 0.001);
            log.event(&event);
            log.sample(&event, Some(Vec2::new(i as f32 * 0.01, 0.0)));
        }
        log.event(&pen(1, Phase::Up, 1000.0, 0.5, 100.0));
        log.ended(StrokeEnd::Lifted, 100.0);
    });
    let took = started.elapsed();
    eprintln!("100 000 events watched in {took:?}");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("100000 samples in 100.00 s, 1000 px long"), "{}", lines[0]);
    assert!(took < Duration::from_millis(250), "{took:?}");
}

/// A finger whose lift never came, long unheard of, is told when another pointer is cancelled
/// (or goes down); one heard of lately isn't.
#[test]
fn a_lift_long_unheard_of_is_told_on_a_cancel() {
    let mut log = InputLog::default();
    let finger = |id: u64, phase: Phase, time: f64| ev(id, phase, PointerKind::Touch, 10.0, 10.0, 1.0, time);
    let ((), lines) = captured(|| {
        log.event(&finger(1, Phase::Down, 0.0));
        log.event(&pen(2, Phase::Down, 50.0, 0.5, 1.0));
        log.event(&pen(2, Phase::Move, 60.0, 0.5, 6.5));
        log.event(&pen(2, Phase::Cancel, 60.0, 0.5, 7.0));
        // a finger heard of a moment ago stays
        log.event(&finger(3, Phase::Down, 7.1));
        log.event(&pen(4, Phase::Down, 50.0, 0.5, 7.2));
        log.event(&pen(4, Phase::Cancel, 50.0, 0.5, 7.3));
    });
    assert_eq!(
        lines,
        [
            "odd input: pointer 1 (touch) went down 7.00 s ago and its lift never came (last heard of 7.00 s ago); pointer 2 (pen) was cancelled"
        ]
    );
}
