//! Pointer events reaching the session: a move never waits on a frame holding the session, and a
//! pointer's moves come in one go (the transform tool takes the last of them alone).

use std::time::{Duration, Instant};

use tooncraft_engine::geom::Vec2;
use tooncraft_engine::project::Project;
use tooncraft_engine::projfile::EditState;

use crate::editor::Tool;
use crate::settings::Pref;
use crate::touch::{Phase, PointerAt, PointerEvent, PointerKind, TouchOutcome};
use crate::{PointerSample, Session, SettingsControl};

/// A session on a 400 × 300 canvas with a square painted at (150..250, 100..200), fitted to a
/// 1000 × 800 screen, the transform tool in hand moving the layer itself (not its pixels).
fn session() -> std::sync::Arc<Session> {
    let s = Session::new();
    let mut p = Project::new("p", 400, 300, 24);
    p.scenes[0].layers[0].drawings[0].layers[0].pixels.paste(150, 100, 100, 100, &[0, 0, 0, 255].repeat(100 * 100));
    s.with(|st| st.editor.open(p, &EditState::default()));
    s.set_viewport(1000.0, 800.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.fit();
    s.settings_toggle(SettingsControl::Pref { pref: Pref::PixelEditSwitching }, false);
    s.tap_tool(Tool::Pointer);
    s.set_transform_snapping(false);
    s
}

/// Canvas point `at` on the screen.
fn on_screen(s: &Session, at: (f32, f32)) -> (f32, f32) {
    let m = s.view_map();
    let [a, b, c, d, e, f] = [m[0], m[1], m[2], m[3], m[4], m[5]];
    (a * at.0 + c * at.1 + e, b * at.0 + d * at.1 + f)
}

fn event(phase: Phase, at: (f32, f32)) -> PointerEvent {
    PointerEvent {
        id: 1,
        phase,
        kind: PointerKind::Mouse,
        x: at.0,
        y: at.1,
        pressure: 1.0,
        radius: 0.0,
        tilt: 0.0,
        orientation: 0.0,
        time: 0.0,
    }
}

fn sample(at: (f32, f32)) -> PointerSample {
    PointerSample { x: at.0, y: at.1, pressure: 1.0, radius: 0.0, tilt: 0.0, orientation: 0.0, ago: 0.0 }
}

/// Where the layer's transform puts the square's middle (canvas units; (200, 150) unmoved).
fn place(s: &Session) -> Vec2 {
    s.edit(|e| {
        e.current_drawing()
            .and_then(|d| d.layers.first())
            .map_or(Vec2::ZERO, |l| l.transform.matrix().apply(Vec2::new(200.0, 150.0)))
    })
}

/// While a frame holds the session (here held for 300 ms), the moves of a transform drag return
/// at once and wait beside it; the next to hold the session takes them in, the last alone, and
/// the layer is where the pointer went.
#[test]
fn a_move_while_a_frame_holds_the_session_waits_beside_it_and_is_taken_in_next() {
    let s = session();
    let start = place(&s);
    let from = on_screen(&s, (200.0, 150.0));
    let to = on_screen(&s, (260.0, 190.0));
    s.pointer(event(Phase::Down, from));
    let before = s.revision();
    let longest = std::thread::scope(|scope| {
        let held = s.shared.state.lock();
        let mover = scope.spawn(|| {
            let mut longest = Duration::ZERO;
            for k in 1..=20 {
                let f = k as f32 / 20.0;
                let at = (from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
                let t = Instant::now();
                s.pointer(event(Phase::Move, at));
                s.pointer_moves(1, PointerKind::Mouse, vec![sample(at)]);
                s.pointer_predicted(
                    1,
                    PointerKind::Mouse,
                    vec![crate::PredictedPoint { x: at.0, y: at.1, pressure: 1.0 }],
                );
                let _ = s.touch_due();
                longest = longest.max(t.elapsed());
            }
            longest
        });
        std::thread::sleep(Duration::from_millis(300));
        drop(held);
        mover.join().unwrap()
    });
    println!("the longest a move waited while a frame held the session: {longest:?}");
    assert!(longest < Duration::from_millis(50), "{longest:?}");
    // taken in by the next to hold the session: one move (the last) for the transform tool
    let after = s.revision();
    assert!(after.wrapping_sub(before) <= 2, "{before} then {after}");
    let moved = place(&s) - start;
    assert!((moved.x - 60.0).abs() < 0.01 && (moved.y - 40.0).abs() < 0.01, "{moved:?}");
    s.pointer(event(Phase::Up, to));
    assert!((place(&s).x - start.x - 60.0).abs() < 0.01);
    // one undo step
    s.edit(|e| e.undo());
    assert_eq!(place(&s), start);
}

/// A pointer's moves in one go: the transform tool takes the last alone (the session's revision
/// moves on once for ten places), a brush every place (a stroke round a corner passes through it).
#[test]
fn a_pointers_moves_in_one_go_take_the_last_alone_for_the_transform_tool_and_every_one_for_a_stroke() {
    let s = session();
    let start = place(&s);
    let from = on_screen(&s, (200.0, 150.0));
    s.pointer(event(Phase::Down, from));
    s.pointer(event(Phase::Move, on_screen(&s, (205.0, 150.0))));
    let before = s.revision();
    let samples: Vec<PointerSample> =
        (1..=10).map(|k| sample(on_screen(&s, (205.0 + 5.0 * k as f32, 150.0)))).collect();
    s.pointer_moves(1, PointerKind::Mouse, samples);
    let after = s.revision();
    assert_eq!(after.wrapping_sub(before), 1, "{before} then {after}");
    assert!((place(&s).x - start.x - 55.0).abs() < 0.01);
    s.pointer(event(Phase::Up, on_screen(&s, (255.0, 150.0))));
    // a brush (on a layer not moved): through the corner at (350, 50)
    let s = session();
    s.tap_tool(Tool::Brush);
    let corner = (350.0, 50.0);
    s.pointer(event(Phase::Down, on_screen(&s, (300.0, 50.0))));
    s.pointer_moves(
        1,
        PointerKind::Mouse,
        [(320.0, 50.0), (340.0, 50.0), corner, (350.0, 70.0), (350.0, 90.0)].map(|p| sample(on_screen(&s, p))).to_vec(),
    );
    s.pointer(event(Phase::Up, on_screen(&s, (350.0, 100.0))));
    let at_corner =
        s.edit(|e| e.current_drawing().and_then(|d| d.layers.first()).map_or([0; 4], |l| l.pixels.pixel_at(349, 51)));
    assert!(at_corner[3] > 0, "the stroke missed the corner: {at_corner:?}");
}

/// A two-finger event's sample: each finger's place, and how long before now it was taken.
type PinchStep = ((f32, f32), (f32, f32), f32);

/// Two fingers' places, as the interface hands over a two-finger event's samples: a place of
/// each in turn, in the order they happened, each with how long before now it was.
fn pinch_moves(s: &Session, steps: &[PinchStep]) {
    for &(a, b, ago) in steps {
        s.pointer_moves(1, PointerKind::Touch, vec![PointerSample { ago, ..sample(a) }]);
        s.pointer_moves(2, PointerKind::Touch, vec![PointerSample { ago, ..sample(b) }]);
    }
}

/// A slow pinch in whose samples come in together after the interface's thread stalled (a
/// tester's canvas glided back to the fit: every sample was stamped when it was handed over, so the
/// stalled 0.3 s of pinching counted as one sixtieth's step, shrinking the canvas below 0.85
/// in it, and the pinch was taken for a quick one): each sample keeps its own time, so the
/// canvas stays where the pinch left it. A pinch that is quick (half its spread in a step)
/// still fits the canvas, however late its samples come.
#[test]
fn a_slow_pinchs_samples_that_come_in_late_keep_their_own_times_and_fit_nothing() {
    let pinch = |ages: bool, steps: u32, each: f32| {
        let s = session();
        s.move_view(500.0, 400.0, 0.0, 0.0, 2.0, 0.0);
        let (y, mid) = (400.0, 500.0);
        let half = |k: u32| 200.0 * each.powi(k as i32);
        let age = |k: u32| if ages { (steps - k) as f32 / 60.0 } else { 0.0 };
        let down = if ages { (steps as f32 + 1.0) / 60.0 } else { 0.0 };
        assert!(s.pointer_now(1, Phase::Down, PointerKind::Touch, mid - 200.0, y, 1.0, 0.0, 0.0, 0.0, down).is_none());
        assert!(s.pointer_now(2, Phase::Down, PointerKind::Touch, mid + 200.0, y, 1.0, 0.0, 0.0, 0.0, down).is_none());
        let moves: Vec<_> = (1..=steps).map(|k| ((mid - half(k), y), (mid + half(k), y), age(k))).collect();
        pinch_moves(&s, &moves);
        // the next event, a frame later
        std::thread::sleep(Duration::from_millis(20));
        let last = half(steps) * 0.995;
        pinch_moves(&s, &[((mid - last, y), (mid + last, y), 0.0)]);
        let out = s.pointer_now(1, Phase::Up, PointerKind::Touch, mid - last, y, 1.0, 0.0, 0.0, 0.0, 0.0);
        let _ = s.pointer_now(2, Phase::Up, PointerKind::Touch, mid + last, y, 1.0, 0.0, 0.0, 0.0, 0.0);
        (out, s.edit(|e| e.view_gliding()))
    };
    // 18 sixtieths of a slow pinch (0.98 of the spread a sixtieth), 0.3 s, come in at once
    assert_eq!(pinch(true, 18, 0.98), (None, false), "kept their own times: no fit");
    // stamped when handed over, as they were: taken for one step, so for a quick pinch
    assert_eq!(pinch(false, 18, 0.98), (Some(TouchOutcome::Refit), true), "stamped on arrival");
    // a quick pinch (0.7 of the spread in a sixtieth) late as well: still fits
    assert_eq!(pinch(true, 2, 0.7), (Some(TouchOutcome::Refit), true), "a quick pinch");
}

/// A pen sending 470 samples a second (a tablet's, one sample an event, the system's guess after
/// each and the interface asking when a held pen is due and what to show, as Android does) while
/// the canvas's own thread draws a frame every 17 ms (a tester's line trailed the pen and caught
/// up in chunks, the interface's thread busy painting for up to 1.75 s): no event paints on the
/// interface's thread (each only puts its samples by, at most 5 ms), every frame takes every
/// sample since the last and shows the line reaching the latest (its reach to the pen drawn
/// after the frame's last move, not up to a sixtieth of a second of the pen's own time old), and
/// the stroke is whole when the pen lifts. Then, the stroke over, moves are taken as they come.
#[test]
fn a_fast_pens_samples_wait_for_the_frame_and_every_frame_shows_the_line_at_the_pen() {
    let s = session();
    s.tap_tool(Tool::Brush);
    // the legacy Brush Pen (its smoothing draws the line's reach to the pen ahead of it)
    let lib = s.brush_library();
    let mut picked = false;
    for c in 0..lib.collections.len() as u32 {
        s.show_brush_collection(c);
        if let Some(i) = s.brush_library().brushes.iter().position(|b| b.name == "Brush Pen") {
            s.pick_brush(i as u32);
            picked = true;
            break;
        }
    }
    assert!(picked);
    s.shared.frames_take_moves.store(true, std::sync::atomic::Ordering::Release);
    // 1000 canvas pixels a second along y = 250 (below the square), 470 samples a second
    let rate = 470.0f32;
    let canvas_at = |k: u32| (40.0 + 1000.0 * k as f32 / rate, 250.0);
    let pen = |s: &Session, phase: Phase, k: u32| {
        let (x, y) = on_screen(s, canvas_at(k));
        s.pointer_now(1, phase, PointerKind::Pen, x, y, 0.6, 0.0, 0.0, 0.0, 0.0);
    };
    let painted = |s: &Session, (x, y): (f32, f32)| {
        s.edit(|e| {
            e.current_drawing()
                .and_then(|d| d.layers.first())
                .map_or(0, |l| l.pixels.pixel_at(x.round() as i32, y.round() as i32)[3])
        })
    };
    pen(&s, Phase::Down, 0);
    let (mut slowest, mut frames, mut short) = (Duration::ZERO, 0, Vec::new());
    for k in 1..=130u32 {
        let at = on_screen(&s, canvas_at(k));
        let next = on_screen(&s, canvas_at(k + 1));
        let t = Instant::now();
        s.pointer_moves(1, PointerKind::Pen, vec![PointerSample { pressure: 0.6, ..sample(at) }]);
        s.pointer_predicted(1, PointerKind::Pen, vec![crate::PredictedPoint { x: next.0, y: next.1, pressure: 0.6 }]);
        let _ = s.touch_due();
        let _ = s.pipette_loupe();
        slowest = slowest.max(t.elapsed());
        assert!(crate::moves_waiting(&s.shared), "sample {k} was taken in on the interface's thread");
        // a frame every 8 samples (17 ms): it takes them all in and shows the line at the pen
        if k % 8 == 0 {
            let _ = crate::gather_away(&s.shared, 0.0, |_| true);
            assert!(!crate::moves_waiting(&s.shared));
            frames += 1;
            if painted(&s, canvas_at(k)) == 0 {
                short.push(k);
            }
        }
    }
    pen(&s, Phase::Up, 130);
    println!("{frames} frames; the slowest event took {slowest:?}");
    assert!(short.is_empty(), "frames after samples {short:?} showed the line short of the pen");
    assert!(slowest < Duration::from_millis(5), "{slowest:?}");
    // the stroke whole once the pen lifts (the samples after the last frame taken by the lift)
    let gaps: Vec<u32> = (1..=130).filter(|&k| painted(&s, canvas_at(k)) == 0).collect();
    assert!(gaps.is_empty(), "no paint under samples {gaps:?}");
    assert!(!crate::moves_waiting(&s.shared));
    // no stroke: a move is taken as it comes
    s.tap_tool(Tool::Pointer);
    pen(&s, Phase::Down, 0);
    s.pointer_moves(1, PointerKind::Pen, vec![sample(on_screen(&s, canvas_at(5)))]);
    assert!(!crate::moves_waiting(&s.shared));
    pen(&s, Phase::Up, 5);
}

/// A pen stroke's line in the log ends with its lag, as the session watches it: the brush and its
/// size, its samples' time to the frame that showed them, the frames gathered while it was laid
/// (a frame every 8 samples, as the canvas's own thread takes them in), the most samples waiting
/// in the queue at once (8) and how many a frame showed (the press and 24 samples over 3 frames).
#[test]
fn a_pen_stroke_s_line_tells_its_lag() {
    let s = session();
    s.tap_tool(Tool::Brush);
    let (name, size) = s.edit(|e| (e.brush().name.clone(), e.brush_size_px()));
    s.shared.frames_take_moves.store(true, std::sync::atomic::Ordering::Release);
    let canvas_at = |k: u32| (40.0 + 4.0 * k as f32, 250.0);
    let pen = |s: &Session, phase: Phase, k: u32| {
        let (x, y) = on_screen(s, canvas_at(k));
        s.pointer_now(1, phase, PointerKind::Pen, x, y, 0.6, 0.0, 0.0, 0.0, 0.0);
    };
    let started = Instant::now();
    let ((), lines) = crate::applog::notes::capture::captured(|| {
        pen(&s, Phase::Down, 0);
        for k in 1..=24u32 {
            let at = on_screen(&s, canvas_at(k));
            s.pointer_moves(1, PointerKind::Pen, vec![PointerSample { pressure: 0.6, ..sample(at) }]);
            if k % 8 == 0 {
                let (g, _) = crate::gather_away(&s.shared, 0.0, |_| true).expect("gathered");
                s.shared.frame_took(&g, Duration::ZERO);
            }
        }
        pen(&s, Phase::Up, 24);
    });
    let took = started.elapsed();
    let strokes: Vec<&String> = lines.iter().filter(|l| l.starts_with("stroke: ")).collect();
    assert_eq!(strokes.len(), 1, "{lines:?}");
    let line = strokes[0];
    println!("{line}");
    let short = crate::applog::input::short;
    let lays = s.edit(|e| crate::brushes::tip_words(e.brush()));
    assert!(line.contains(&format!(", lifted; “{name}” at {} px, {lays}; pen to paint ", short(size))), "{line}");
    assert!(line.contains(" ms at most; 3 frames, "), "{line}");
    assert!(line.contains("; at most 8 samples waiting at once, 8.3 a frame; stamps "), "{line}");
    // no sample waited longer than the whole stroke took
    let most: f32 = line
        .split(" ms at most")
        .next()
        .and_then(|l| l.rsplit(", ").next())
        .and_then(|n| n.parse().ok())
        .expect("the most");
    assert!(most <= took.as_secs_f32() * 1000.0, "{most} ms of {took:?}");
}

/// A Round Line pen stroke along canvas row `y` on `s` (pointer `id`): the width of the line it
/// made (canvas pixels).
fn round_line(s: &Session, y: f32, id: u64) -> f32 {
    let pen = |phase, x: f32| PointerEvent {
        id,
        kind: PointerKind::Pen,
        pressure: 0.5,
        ..event(phase, on_screen(s, (x, y)))
    };
    s.pointer(pen(Phase::Down, 50.0));
    for k in 1..=10 {
        s.pointer(pen(Phase::Move, 50.0 + 25.0 * k as f32));
    }
    s.pointer(pen(Phase::Up, 300.0));
    s.edit(|e| {
        let d = e.current_drawing().unwrap();
        let art = d.layers.iter().find_map(|l| l.vector.as_ref()).unwrap();
        art.shapes.last().unwrap().stroke_width
    })
}

/// #71: a line drawn after the app was left mid-stroke and came back to is as wide as one drawn
/// before: the stroke called off as the system takes the pointer (and one never called off,
/// taken over by the pen's next press), the project saved and the caches let go of as the app
/// leaves the front; and as wide after a restart from what was kept.
#[test]
fn a_line_after_leaving_mid_stroke_and_coming_back_is_as_wide_as_before() {
    let dir = std::env::temp_dir().join(format!("tooncraft-leaving-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let open = || {
        let s = Session::new();
        s.set_brush_folder(dir.join("brushes").to_string_lossy().into_owned());
        s.set_settings_folder(dir.join("settings").to_string_lossy().into_owned());
        s.with(|st| st.editor.open(Project::new("p", 400, 300, 24), &EditState::default()));
        s.set_viewport(1000.0, 800.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        s.fit();
        s
    };
    let s = open();
    s.tap_tool(Tool::Brush);
    let (c, b) = s.with(|st| st.editor.library().find("tooncraft.brush.round_line")).unwrap();
    s.open_brush_library();
    s.show_brush_collection(c as u32);
    s.pick_brush(b as u32);
    s.set_brush_size(0.05);
    let before = round_line(&s, 40.0, 1);
    // leaving mid-stroke: called off, saved, the caches let go of
    let pen = |phase, x: f32| PointerEvent { id: 1, kind: PointerKind::Pen, ..event(phase, on_screen(&s, (x, 80.0))) };
    s.pointer(pen(Phase::Down, 50.0));
    s.pointer(pen(Phase::Move, 120.0));
    s.pointer(pen(Phase::Cancel, 120.0));
    let _ = s.save();
    s.with(|st| st.editor.trim_caches());
    let back = round_line(&s, 120.0, 1);
    // a stroke left under way (no word it was called off): the next press takes over
    s.pointer(pen(Phase::Down, 50.0));
    s.pointer(pen(Phase::Move, 120.0));
    let _ = s.save();
    let taken_over = round_line(&s, 160.0, 2);
    let _ = s.save();
    drop(s);
    let again = open();
    let restarted = round_line(&again, 200.0, 1);
    eprintln!("widths: {before} before, {back} back, {taken_over} after one left under way, {restarted} restarted");
    assert!(before > 0.0);
    assert_eq!([back, taken_over, restarted], [before; 3]);
    drop(again);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A finger whose lift never reached the session is called off when the system next says which
/// pointers are down, once: the canvas then holds no finger but those the system has.
#[test]
fn pointers_down_calls_off_a_finger_the_system_no_longer_has() {
    let s = session();
    let finger = |id: u64, phase: Phase, x: f32, time: f64| {
        s.pointer(PointerEvent { id, kind: PointerKind::Touch, time, ..event(phase, (x, 400.0)) });
    };
    for (id, x) in [(1, 300.0), (2, 400.0), (3, 500.0)] {
        finger(id, Phase::Down, x, 0.0);
    }
    finger(1, Phase::Up, 300.0, 0.2);
    finger(2, Phase::Up, 400.0, 0.2);
    assert!(s.with(|st| st.touches.any_down()), "the third finger's lift never came");
    let at = |id, x| PointerAt { id, kind: PointerKind::Touch, x, y: 400.0 };
    assert_eq!(s.pointers_down(4, vec![at(4, 600.0)]), 1);
    assert!(!s.with(|st| st.touches.any_down()));
    finger(4, Phase::Down, 600.0, 1.0);
    assert_eq!(s.pointers_down(5, vec![at(4, 600.0), at(5, 700.0)]), 0);
}

/// A 400 × 300 picture as a project's file gives it, packed (unpacked when wanted), an opaque
/// black square at (150..250, 100..200).
fn packed_square() -> tooncraft_engine::raster::Raster {
    use tooncraft_engine::texture::{Texture, encode};
    let (w, h) = (400u16, 300u16);
    let mut px = vec![0u8; usize::from(w) * usize::from(h) * 4];
    for y in 100..200usize {
        for x in 150..250usize {
            px[(y * usize::from(w) + x) * 4 + 3] = 255;
        }
    }
    let bytes = encode(&Texture { width: w, height: h, pixels: px }).unwrap();
    let source = tooncraft_engine::raster::PackedSource {
        bytes: std::sync::Arc::new(bytes),
        at: (0, 0),
        area: (w.into(), h.into()),
    };
    tooncraft_engine::raster::Raster::packed(w.into(), h.into(), source)
}

/// A session on a 400 × 300 project whose one layer's picture is [`packed_square`] (as a file's
/// pictures come in), fitted to a 1000 × 800 screen, the brush in hand painting red 24 pixels
/// across, and the canvas's own thread taking a stroke's moves in with its frames (as on Android).
fn packed_session() -> std::sync::Arc<Session> {
    let s = Session::new();
    let mut p = Project::new("p", 400, 300, 24);
    let l = &mut p.scenes[0].layers[0].drawings[0].layers[0];
    l.pixels = packed_square();
    l.untyped = false;
    s.with(|st| st.editor.open(p, &EditState::default()));
    s.set_viewport(1000.0, 800.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.fit();
    s.tap_tool(Tool::Brush);
    s.with(|st| {
        st.editor.set_colour(tooncraft_engine::colour::Rgba::from_rgb_hex(0xff0000));
        st.editor.set_brush_size_px(24.0);
    });
    s.shared.frames_take_moves.store(true, std::sync::atomic::Ordering::Release);
    s
}

/// The layer's picture as the next frame gathers it (the canvas's frame, the moves waiting taken
/// in first), and whether it was a stand-in for one not unpacked (the canvas then keeps showing
/// what it showed for the layer).
fn frame_picture(s: &Session) -> (tooncraft_engine::raster::Raster, bool) {
    let id = s.edit(|e| e.current_drawing().map(|d| d.layers[0].id)).unwrap();
    let (g, _) = crate::gather_away(&s.shared, 0.0, |_| true).expect("gathered");
    let layer = g.layers.iter().flat_map(tooncraft_engine::layered::Layered::leaves).find(|l| l.id == id);
    let pixels = layer.expect("the layer shows").pixels.clone();
    let stand_in = pixels.is_placeholder();
    (pixels, stand_in)
}

/// Frames gathered until the layer's picture shows itself (a packed picture's first frames show a
/// stand-in while the workers unpack it; 5 s at most).
fn settled(s: &Session) {
    let began = Instant::now();
    while frame_picture(s).1 {
        assert!(began.elapsed() < Duration::from_secs(5), "the picture never came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A finger touch on `s` at canvas point `at`, `ago` seconds before now.
fn finger(s: &Session, id: u64, phase: Phase, at: (f32, f32), ago: f32) {
    let (x, y) = on_screen(s, at);
    s.pointer_now(id, phase, PointerKind::Touch, x, y, 1.0, 0.0, 0.0, 0.0, ago);
}

/// Touch `id` at canvas point `at` on `s`, as the system tells it among the pointers down as one
/// lands.
fn touch_at(s: &Session, id: u64, at: (f32, f32)) -> PointerAt {
    let (x, y) = on_screen(s, at);
    PointerAt { id, kind: PointerKind::Touch, x, y }
}

/// Finger `id` on `s` to canvas point `at`, `ago` seconds before now.
fn finger_to(s: &Session, id: u64, at: (f32, f32), ago: f32) {
    s.pointer_moves(id, PointerKind::Touch, vec![PointerSample { ago, ..sample(on_screen(s, at)) }]);
}

/// The two fingers on `s` apart and turning, in screen units from where they were (`a`, `b`)
/// as the second landed (`tb` seconds before now): step `k` of twelve, 20 ms apart.
fn pinch_step(s: &Session, a: (f32, f32), b: (f32, f32), tb: f32, k: u32) {
    let (ago, d) = (tb - 0.02 * k as f32, k as f32);
    s.pointer_moves(1, PointerKind::Touch, vec![PointerSample { ago, ..sample((a.0 - 3.0 * d, a.1 + 1.5 * d)) }]);
    s.pointer_moves(2, PointerKind::Touch, vec![PointerSample { ago, ..sample((b.0 + 3.0 * d, b.1 - 1.5 * d)) }]);
}

/// The two fingers on `s` lifted where [`pinch_step`] left them.
fn pinch_lift(s: &Session, a: (f32, f32), b: (f32, f32)) {
    s.pointer_now(2, Phase::Up, PointerKind::Touch, b.0 + 36.0, b.1 - 18.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.pointer_now(1, Phase::Up, PointerKind::Touch, a.0 - 36.0, a.1 + 18.0, 1.0, 0.0, 0.0, 0.0, 0.0);
}

fn red(p: [u8; 4]) -> bool {
    p[3] > 200 && p[0] > 200 && p[1] < 60 && p[2] < 60
}

/// A tester's phone (a 2.9 GB one, warned of short memory every few seconds) pinched the canvas
/// with the brush in hand: the first finger's stroke, called off as the second landed, stayed on
/// the canvas, large and soft, all through the pinch, and went only some seconds later. The
/// memory warning had let go of the layer's picture as it was before the stroke (the canvas drew
/// the stroke's instead), the stroke called off brought that picture back still packed, and a
/// frame shows a picture still packed as a clear stand-in, keeping what the canvas last showed
/// for the layer: the stroke. One finger down and drawing over the square, a memory warning (or
/// none), a second finger 0.13 s after the first, both moving as a pinch, both up: from the second
/// finger's landing on, every frame shows the layer's own picture, whole and without the stroke;
/// after, the picture is as it was and no undo step was added.
#[test]
fn a_stroke_a_second_finger_calls_off_shows_in_no_frame_from_its_landing_on() {
    for warned in [false, true] {
        let s = packed_session();
        let before = s.edit(|e| e.current_drawing().map(|d| d.layers[0].pixels.clone())).unwrap();
        // the picture shown (and so unpacked) before the stroke
        settled(&s);
        // the first finger lands left of the square and draws across it, 15 ms a move (taken in
        // by the frames)
        let t0 = 0.5f32;
        assert_eq!(s.pointers_down(1, vec![touch_at(&s, 1, (160.0, 150.0))]), 0);
        finger(&s, 1, Phase::Down, (160.0, 150.0), t0);
        for k in 1..=8 {
            finger_to(&s, 1, (160.0 + 10.0 * k as f32, 150.0), t0 - 0.015 * k as f32);
            if k % 4 == 0 {
                let _ = frame_picture(&s);
            }
        }
        assert!(s.edit(|e| e.painting()), "the first finger's stroke is under way");
        let (shown, _) = frame_picture(&s);
        assert!(red(shown.pixel_at(200, 150)), "the stroke shows before the second finger lands");
        if warned {
            // the system is short of memory (the phone's log: level 15, its pictures let go of)
            let _ = s.trim_memory(15);
        }
        // the second finger, 0.13 s after the first: the stroke is called off
        let tb = t0 - 0.13;
        assert_eq!(s.pointers_down(2, vec![touch_at(&s, 1, (240.0, 150.0)), touch_at(&s, 2, (300.0, 150.0))]), 0);
        finger(&s, 2, Phase::Down, (300.0, 150.0), tb);
        assert!(!s.edit(|e| e.painting()), "warned {warned}: the stroke is called off as the second finger lands");
        let mut frames = Vec::new();
        let (shown, stand_in) = frame_picture(&s);
        frames.push((stand_in, red(shown.pixel_at(200, 150)), shown.pixel_at(200, 150)[3]));
        // the pinch: the fingers apart and turning
        let (a, b) = (on_screen(&s, (240.0, 150.0)), on_screen(&s, (300.0, 150.0)));
        for k in 1..=12 {
            pinch_step(&s, a, b, tb, k);
            if k % 3 == 0 {
                let (shown, stand_in) = frame_picture(&s);
                frames.push((stand_in, red(shown.pixel_at(200, 150)), shown.pixel_at(200, 150)[3]));
            }
        }
        pinch_lift(&s, a, b);
        let (shown, stand_in) = frame_picture(&s);
        frames.push((stand_in, red(shown.pixel_at(200, 150)), shown.pixel_at(200, 150)[3]));
        eprintln!("warned {warned}: frames from the second finger on (stand-in, red, alpha): {frames:?}");
        // every frame: the picture itself (no stand-in), the square there, no stroke
        assert!(
            frames.iter().all(|&(stand_in, red, alpha)| !stand_in && !red && alpha == 255),
            "warned {warned}: {frames:?}"
        );
        // the picture as it was, no undo step
        let after = s.edit(|e| e.current_drawing().map(|d| d.layers[0].pixels.clone())).unwrap();
        assert!(after == before, "warned {warned}: the picture changed");
        assert!(!s.edit(|e| e.can_undo()), "warned {warned}: an undo step was added");
    }
}

/// With finger drawing on (as it is unless Settings turns it off), one finger alone still draws:
/// it lays its stroke over the square, every frame while it draws shows it, and lifting keeps it
/// as an undo step.
#[test]
fn one_finger_alone_still_draws() {
    let s = packed_session();
    assert!(s.with(|st| st.touches.settings.finger_drawing));
    let before = s.edit(|e| e.current_drawing().map(|d| d.layers[0].pixels.clone())).unwrap();
    settled(&s);
    let t0 = 0.5f32;
    assert_eq!(s.pointers_down(1, vec![touch_at(&s, 1, (160.0, 150.0))]), 0);
    finger(&s, 1, Phase::Down, (160.0, 150.0), t0);
    let mut shown_red = Vec::new();
    for k in 1..=12 {
        finger_to(&s, 1, (160.0 + 10.0 * k as f32, 150.0), t0 - 0.02 * k as f32);
        if k % 4 == 0 {
            let (shown, stand_in) = frame_picture(&s);
            // (two moves behind the finger)
            shown_red.push(!stand_in && red(shown.pixel_at(140 + 10 * k, 150)));
        }
    }
    finger(&s, 1, Phase::Up, (280.0, 150.0), 0.0);
    let (shown, stand_in) = frame_picture(&s);
    assert_eq!(shown_red, [true; 3], "every frame while it drew showed the stroke reaching the finger");
    assert!(!stand_in && red(shown.pixel_at(200, 150)) && red(shown.pixel_at(270, 150)));
    let after = s.edit(|e| e.current_drawing().map(|d| d.layers[0].pixels.clone())).unwrap();
    assert!(after != before && red(after.pixel_at(200, 150)));
    assert!(s.edit(|e| e.can_undo()), "the stroke is an undo step");
}

/// As [`a_stroke_a_second_finger_calls_off_shows_in_no_frame_from_its_landing_on`], through the
/// canvas's own drawing (a GPU without a window; none there, skipped): after a memory warning
/// mid-stroke, no frame drawn from the second finger's landing on shows the stroke where it was,
/// and each shows the square there.
#[test]
fn no_frame_drawn_after_a_second_finger_shows_the_stroke_it_called_off() {
    use crate::undo_frames_tests::{at, dark, frame, red, target};
    use tooncraft_gpu::{Gpu, Renderer, wgpu};
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (1000, 800);
    let s = packed_session();
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, size);
    let shows = |r: &mut Renderer| {
        let px = frame(&s, &gpu, r, &out, size);
        let p = at(&s, &px, size, 200.0, 150.0);
        (red(p), dark(p))
    };
    // the square before the stroke (once the workers have unpacked its picture)
    let began = Instant::now();
    while shows(&mut r) != (false, true) {
        assert!(began.elapsed() < Duration::from_secs(5), "the square never showed");
        std::thread::sleep(Duration::from_millis(5));
    }
    let t0 = 0.5f32;
    assert_eq!(s.pointers_down(1, vec![touch_at(&s, 1, (160.0, 150.0))]), 0);
    finger(&s, 1, Phase::Down, (160.0, 150.0), t0);
    for k in 1..=8 {
        finger_to(&s, 1, (160.0 + 10.0 * k as f32, 150.0), t0 - 0.015 * k as f32);
        if k % 4 == 0 {
            let _ = shows(&mut r);
        }
    }
    assert_eq!(shows(&mut r), (true, false), "the stroke under way shows over the square");
    let _ = s.trim_memory(15);
    let tb = t0 - 0.13;
    assert_eq!(s.pointers_down(2, vec![touch_at(&s, 1, (240.0, 150.0)), touch_at(&s, 2, (300.0, 150.0))]), 0);
    finger(&s, 2, Phase::Down, (300.0, 150.0), tb);
    let mut drawn = vec![shows(&mut r)];
    let (a, b) = (on_screen(&s, (240.0, 150.0)), on_screen(&s, (300.0, 150.0)));
    for k in 1..=12 {
        pinch_step(&s, a, b, tb, k);
        if k % 3 == 0 {
            drawn.push(shows(&mut r));
        }
    }
    pinch_lift(&s, a, b);
    drawn.push(shows(&mut r));
    eprintln!("frames drawn from the second finger on (red, the square): {drawn:?}");
    assert!(drawn.iter().all(|&d| d == (false, true)), "{drawn:?}");
}

/// The layer's picture as the session holds it.
fn layer_picture(s: &Session) -> tooncraft_engine::raster::Raster {
    s.edit(|e| e.current_drawing().map(|d| d.layers[0].pixels.clone())).unwrap()
}

/// How the first finger of a touch reached the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FirstFinger {
    /// It landed on the canvas and drew, heard as ever.
    Heard,
    /// It landed at the screen's bottom edge and went up as the system's swipe in (its bars
    /// shown): the canvas was told it was down, its landing and moves held back as a swipe's and
    /// dropped; its moves and its lift reach the canvas from the second finger's landing on.
    Swiped,
    /// It landed on a bar beside the canvas: its events reach the canvas only from the second
    /// finger's landing on, with the second's, and none once the second has lifted.
    OnABar,
}

/// A tester's tablet drew a line under the second finger of a pinch (its log's "odd input"
/// lines: a lift that never went down): the canvas never heard the first finger land, its swipe
/// in from the screen's edge the system's (held back and dropped), or landed on a bar beside the
/// canvas (whose events reach the canvas only with the next finger's landing on it). The second
/// then landed as a first finger and drew. Each way, and with the first finger heard as ever:
/// the second finger, 0.13 s after the first, pinches the canvas with it and nothing is drawn
/// (the picture as it was, no undo step, no frame showing a stroke), and once both are up (or,
/// for the one on a bar, heard of no more) no finger is held.
#[test]
fn a_second_finger_pinches_whatever_became_of_the_first_ones_landing() {
    for first in [FirstFinger::Heard, FirstFinger::Swiped, FirstFinger::OnABar] {
        let s = packed_session();
        let before = layer_picture(&s);
        settled(&s);
        let view = s.view_map();
        let (t0, tb) = (0.5f32, 0.37f32);
        // where the first finger is as the second lands (screen units)
        let a = match first {
            FirstFinger::Heard => on_screen(&s, (240.0, 150.0)),
            FirstFinger::Swiped => (500.0, 600.0),
            FirstFinger::OnABar => (30.0, 400.0),
        };
        match first {
            FirstFinger::Heard => {
                assert_eq!(s.pointers_down(1, vec![touch_at(&s, 1, (160.0, 150.0))]), 0);
                finger(&s, 1, Phase::Down, (160.0, 150.0), t0);
                for k in 1..=8 {
                    finger_to(&s, 1, (160.0 + 10.0 * k as f32, 150.0), t0 - 0.015 * k as f32);
                }
                assert!(s.edit(|e| e.painting()), "the first finger draws");
            }
            FirstFinger::Swiped => {
                let at_edge = PointerAt { id: 1, kind: PointerKind::Touch, x: 500.0, y: 798.0 };
                assert_eq!(s.pointers_down(1, vec![at_edge]), 0);
            }
            FirstFinger::OnABar => {}
        }
        let b = on_screen(&s, (300.0, 150.0));
        let first_at = PointerAt { id: 1, kind: PointerKind::Touch, x: a.0, y: a.1 };
        assert_eq!(s.pointers_down(2, vec![first_at, touch_at(&s, 2, (300.0, 150.0))]), 0);
        finger(&s, 2, Phase::Down, (300.0, 150.0), tb);
        let mut strokes = vec![s.edit(|e| e.painting())];
        let (shown, _) = frame_picture(&s);
        let mut inked = vec![red(shown.pixel_at(300, 150))];
        for k in 1..=12 {
            pinch_step(&s, a, b, tb, k);
            if k % 3 == 0 {
                let (shown, _) = frame_picture(&s);
                strokes.push(s.edit(|e| e.painting()));
                inked.push((0..12).any(|d| red(shown.pixel_at(300 + 3 * d, 150 - d))));
            }
        }
        // the second lifts first
        s.pointer_now(2, Phase::Up, PointerKind::Touch, b.0 + 36.0, b.1 - 18.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        if first == FirstFinger::OnABar {
            // (its lift never comes here: the canvas is told it hears no more of it)
            assert_eq!(s.pointers_left(vec![1]), 1);
        } else {
            s.pointer_now(1, Phase::Up, PointerKind::Touch, a.0 - 36.0, a.1 + 18.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        }
        let _ = frame_picture(&s);
        let after = layer_picture(&s);
        let (moved, held) = (s.view_map() != view, s.with(|st| st.touches.any_down()));
        let undo = s.edit(|e| e.can_undo());
        eprintln!(
            "{first:?}: stroke under way {strokes:?}, ink shown {inked:?}; the picture as before {}, an undo step {undo}, \
             the canvas moved {moved}, a finger held after {held}",
            after == before
        );
        assert!(strokes.iter().all(|s| !s) && inked.iter().all(|i| !i), "{first:?}: the second finger drew");
        assert!(after == before && !undo, "{first:?}: the picture changed");
        assert!(moved, "{first:?}: the two fingers moved nothing");
        assert!(!held, "{first:?}: a finger is held with none down");
    }
}

/// A finger landed on a bar beside the canvas and one on the canvas: the one on the bar lifting
/// first (its lift reaching the canvas with the other's events) or not heard of after the other
/// lifts, no finger is left held (it would keep saving waiting, as a finger down does), and the
/// next finger alone draws as ever.
#[test]
fn a_finger_on_a_bar_is_held_no_longer_than_the_canvas_hears_of_it() {
    for bar_lifts_first in [true, false] {
        let s = packed_session();
        settled(&s);
        let bar = PointerAt { id: 1, kind: PointerKind::Touch, x: 30.0, y: 400.0 };
        assert_eq!(s.pointers_down(2, vec![bar, touch_at(&s, 2, (300.0, 150.0))]), 0);
        finger(&s, 2, Phase::Down, (300.0, 150.0), 0.3);
        assert!(s.with(|st| st.touches.any_down()));
        if bar_lifts_first {
            s.pointer_now(1, Phase::Up, PointerKind::Touch, 30.0, 400.0, 1.0, 0.0, 0.0, 0.0, 0.2);
            assert!(s.with(|st| st.touches.any_down()), "the finger on the canvas is still down");
            finger(&s, 2, Phase::Up, (300.0, 150.0), 0.1);
        } else {
            finger(&s, 2, Phase::Up, (300.0, 150.0), 0.2);
            assert!(s.with(|st| st.touches.any_down()), "the finger on the bar is down still, as far as is told");
            assert_eq!(s.pointers_left(vec![1]), 1);
        }
        assert!(!s.with(|st| st.touches.any_down()), "bar lifts first {bar_lifts_first}: a finger is held");
        // a finger alone draws
        assert_eq!(s.pointers_down(3, vec![touch_at(&s, 3, (160.0, 150.0))]), 0);
        finger(&s, 3, Phase::Down, (160.0, 150.0), 0.3);
        finger_to(&s, 3, (200.0, 150.0), 0.2);
        finger(&s, 3, Phase::Up, (240.0, 150.0), 0.1);
        assert!(
            red(layer_picture(&s).pixel_at(200, 150)),
            "bar lifts first {bar_lifts_first}: the next finger drew nothing"
        );
    }
}

/// What a frame showed at (200, 150) after an undo or a redo: a stand-in, red, its alpha.
fn looked(s: &Session) -> (bool, bool, u8) {
    let (shown, stand_in) = frame_picture(s);
    let p = shown.pixel_at(200, 150);
    (stand_in, red(p), p[3])
}

/// A finger's stroke across the square on `s` from (160, 150) to (240, 150), lifted and kept.
fn kept_stroke(s: &Session) {
    assert_eq!(s.pointers_down(1, vec![touch_at(s, 1, (160.0, 150.0))]), 0);
    finger(s, 1, Phase::Down, (160.0, 150.0), 0.5);
    for k in 1..=8 {
        finger_to(s, 1, (160.0 + 10.0 * k as f32, 150.0), 0.5 - 0.03 * k as f32);
    }
    finger(s, 1, Phase::Up, (240.0, 150.0), 0.0);
}

/// A tester's phone short of memory (warned every few seconds): an undo brought back the layer's
/// picture from before the stroke, which a warning had let go of, and the frames drew a clear
/// stand-in for it until it was unpacked again, under which the canvas keeps what it last showed
/// for the layer: the stroke undone stayed in sight meanwhile. A finger's stroke over the square,
/// kept; a memory warning (or none); an undo: from the undo on, every frame shows the picture it
/// brings back, whole (the square there, no stroke). A redo (after another warning, or none)
/// likewise shows the stroke from its first frame; the next press ends it.
#[test]
fn an_undo_or_a_redo_shows_what_it_brings_back_from_its_first_frame() {
    let mut trouble = Vec::new();
    for warned in [false, true] {
        let s = packed_session();
        let before = layer_picture(&s);
        settled(&s);
        kept_stroke(&s);
        let (shown, _) = frame_picture(&s);
        assert!(red(shown.pixel_at(200, 150)), "warned {warned}: the stroke shows");
        assert!(s.edit(|e| e.can_undo()));
        if warned {
            let _ = s.trim_memory(15);
        }
        assert!(s.undo());
        let undone: Vec<_> = (0..4).map(|_| looked(&s)).collect();
        if warned {
            let _ = s.trim_memory(15);
        }
        assert!(s.redo());
        let redone: Vec<_> = (0..4).map(|_| looked(&s)).collect();
        // the next press: the pictures come as they are unpacked again
        let kept = s.edit(|e| e.brought_back_count());
        assert!(s.undo());
        assert!(layer_picture(&s) == before);
        kept_stroke(&s);
        let after_press = s.edit(|e| e.brought_back_count());
        eprintln!(
            "warned {warned}: frames after the undo {undone:?}, after the redo {redone:?} (stand-in, red, alpha); \
             {kept} layer(s) drawn whole until the next press, {after_press} after it"
        );
        if !undone.iter().all(|&(stand_in, red, alpha)| !stand_in && !red && alpha == 255) {
            trouble.push(format!("warned {warned}: after the undo {undone:?}"));
        }
        if !redone.iter().all(|&(stand_in, red, _)| !stand_in && red) {
            trouble.push(format!("warned {warned}: after the redo {redone:?}"));
        }
        if kept == 0 || after_press != 0 {
            trouble.push(format!("warned {warned}: {kept} drawn whole until the press, {after_press} after"));
        }
    }
    assert!(trouble.is_empty(), "{trouble:#?}");
}

/// As [`an_undo_or_a_redo_shows_what_it_brings_back_from_its_first_frame`], through the canvas's
/// own drawing (a GPU without a window; none there, skipped): after a memory warning, no frame
/// drawn from an undo on shows the stroke it took back, each shows the square there, and from a
/// redo on each shows the stroke again.
#[test]
fn no_frame_drawn_after_an_undo_shows_the_stroke_it_took_back() {
    use crate::undo_frames_tests::{at, dark, frame, red, target};
    use tooncraft_gpu::{Gpu, Renderer, wgpu};
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (1000, 800);
    let s = packed_session();
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, size);
    let shows = |r: &mut Renderer| {
        let px = frame(&s, &gpu, r, &out, size);
        let p = at(&s, &px, size, 200.0, 150.0);
        (red(p), dark(p))
    };
    // the square before the stroke (once the workers have unpacked its picture)
    let began = Instant::now();
    while shows(&mut r) != (false, true) {
        assert!(began.elapsed() < Duration::from_secs(5), "the square never showed");
        std::thread::sleep(Duration::from_millis(5));
    }
    kept_stroke(&s);
    assert_eq!(shows(&mut r), (true, false), "the stroke shows over the square");
    let _ = s.trim_memory(15);
    assert!(s.undo());
    let undone: Vec<_> = (0..6).map(|_| shows(&mut r)).collect();
    let _ = s.trim_memory(15);
    assert!(s.redo());
    let redone: Vec<_> = (0..6).map(|_| shows(&mut r)).collect();
    eprintln!("frames drawn after the undo {undone:?}, after the redo {redone:?} (red, the square)");
    assert!(undone.iter().all(|&d| d == (false, true)), "after the undo {undone:?}");
    assert!(redone.iter().all(|&d| d == (true, false)), "after the redo {redone:?}");
}
