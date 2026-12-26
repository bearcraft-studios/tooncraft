//! Playback and scrubbing on a phone: what each frame costs the core, on the app's thread (the
//! interface reading the session again) and on the drawing thread (gathering the frame).

use std::time::{Duration, Instant};

use tooncraft_engine::easing::Easing;
use tooncraft_engine::effects::{Effect, EffectKind, GAUSSIAN_BLUR};
use tooncraft_engine::keyframes::{FLOAT, KeyValue, ROTATION};
use tooncraft_engine::project::{Drawing, Project};
use tooncraft_engine::projfile::EditState;
use tooncraft_engine::raster::Raster;

use crate::editor::Tool;
use crate::{Session, gather_away};

/// A third of a `w` × `h` canvas painted (a character's part).
fn part(w: u32, h: u32, shade: u8) -> Raster {
    let mut r = Raster::new(w, h);
    let (bw, bh) = (w / 3, h * 2 / 3);
    r.paste((w / 3) as i32, (h / 6) as i32, bw, bh, &[shade, shade / 2, 40, 255].repeat((bw * bh) as usize));
    r
}

/// A `w` × `h` scene of `rows` rows, each a drawing every two frames over 48 frames (24 drawings
/// of two layers, painted as a third of the canvas, the pictures shared), every third row turning
/// on keys; with `blur`, every fourth row's drawings blurred.
fn scene(w: u32, h: u32, rows: usize, blur: bool) -> Project {
    let mut p = Project::new("phone", w, h, 24);
    let shared = part(w, h, 90);
    let mut made = Vec::new();
    for i in 0..rows {
        let mut row = p.new_animation_layer(&format!("Part {i}"));
        let mut drawings: Vec<Drawing> = Vec::new();
        for k in 0..24u32 {
            let mut d = p.new_drawing(2 * k + 1, 2);
            d.layers[0].pixels = shared.clone();
            let mut lines = p.new_drawing_layer("Lines");
            lines.pixels = shared.clone();
            d.layers.insert(0, lines);
            if blur && i % 4 == 0 {
                let id = p.new_id();
                let mut fx = Effect::new(id, GAUSSIAN_BLUR);
                fx.kind = EffectKind::GaussianBlur { radius: 12.0, clip_to_bounds: false };
                d.layers[1].effects.push(fx);
            }
            drawings.push(d);
        }
        row.drawings = drawings;
        if i % 3 == 0 {
            let turn = row.keyframes.channel_mut(ROTATION, FLOAT).unwrap();
            turn.set(0, KeyValue::Float(0.0), &Easing::default());
            turn.set(47, KeyValue::Float(20.0), &Easing::default());
        }
        made.push(row);
    }
    p.scenes[0].layers = made;
    p
}

/// A session on `p` in a phone's window (1080 × 2400 pixels at 2.625), the brush in hand.
fn phone(p: Project) -> std::sync::Arc<Session> {
    let s = Session::new();
    s.with(|st| {
        st.editor.open(p, &EditState::default());
        st.editor.tap_tool(Tool::Brush);
    });
    s.set_viewport(1080.0, 2400.0, 2.625, 0.0, 0.0, 0.0, 0.0);
    s
}

/// What the interface reads again each time the session moves on (the editor screen's questions,
/// as a phone's asks them on each frame played or scrubbed to).
fn interface_reads(s: &Session) {
    std::hint::black_box(s.timeline());
    std::hint::black_box(s.tool_state());
    std::hint::black_box(s.wants_frames());
    std::hint::black_box(s.bone_bar());
    std::hint::black_box(s.mesh_bar());
    std::hint::black_box(s.symbol_path());
    std::hint::black_box(s.drawing_layers());
    std::hint::black_box(s.liquify_button());
    std::hint::black_box(s.edit_shape_button());
    std::hint::black_box(s.has_selection());
}

/// What a frame costs: the middle of the scene's 48 (a frame the machine set aside for other work,
/// as while the other tests run, doesn't count).
#[derive(Clone, Copy, Debug)]
struct Costs {
    /// The interface's reads (on the app's thread), the timeline's among them.
    reads: Duration,
    timeline: Duration,
    /// The frame gathered, its pictures made (on the drawing thread).
    gathered: Duration,
}

impl Costs {
    fn ms(d: Duration) -> f64 {
        d.as_secs_f64() * 1000.0
    }
}

/// Each of the 48 frames in turn, played (the clock stepping it) or scrubbed to.
fn per_frame(s: &Session, playing: bool) -> Costs {
    let (mut reads, mut timeline, mut gathered) = (Vec::new(), Vec::new(), Vec::new());
    // the first frame makes every picture: not counted
    let _ = gather_away(&s.shared, 0.0, |_| true);
    if playing {
        s.with(|st| st.editor.play_pause(0.0));
    }
    for f in 1..=48u32 {
        if playing {
            s.with(|st| st.editor.tick((f64::from(f) - 0.5) / 24.0));
        } else {
            s.go_to_frame(f);
        }
        let t = Instant::now();
        interface_reads(s);
        reads.push(t.elapsed());
        let t = Instant::now();
        std::hint::black_box(s.timeline());
        timeline.push(t.elapsed());
        let t = Instant::now();
        std::hint::black_box(gather_away(&s.shared, 0.0, |_| true));
        gathered.push(t.elapsed());
    }
    let middle = |mut v: Vec<Duration>| {
        v.sort();
        v.get(v.len() / 2).copied().unwrap_or_default()
    };
    Costs { reads: middle(reads), timeline: middle(timeline), gathered: middle(gathered) }
}

/// Playback and scrubbing on a phone-sized window over scenes of 12 and 24 rows (576 and 1,152
/// drawing layers), blurred or not, at 1920 × 1080 and at 4096 × 4096. The interface read the
/// timeline on every frame, and the timeline told each drawing's version by hashing each of its
/// layers' tiles (and whether it is clear by looking at them pixel by pixel): 5.5 ms a frame for
/// 12 rows at 1920 × 1080 on the PC (several times that on a phone, and more again on a larger
/// canvas), the frame's budget at 24 fps being 42 ms on the app's thread for everything. Each
/// picture now carries a stamp that changes with it, and keeps whether it is clear.
#[test]
fn a_played_or_scrubbed_frame_reads_the_timeline_quickly_whatever_the_canvas() {
    let mut seen = Vec::new();
    for (w, h, rows, blur, playing) in [
        (1920, 1080, 12, false, true),
        (1920, 1080, 12, false, false),
        (1920, 1080, 24, false, true),
        (1920, 1080, 12, true, true),
        (4096, 4096, 12, false, true),
    ] {
        let s = phone(scene(w, h, rows, blur));
        let c = per_frame(&s, playing);
        println!(
            "{w} × {h}, {rows} rows{}, {}: the interface's reads {:.3} ms (the timeline {:.3} ms), the frame gathered {:.2} ms",
            if blur { " (a quarter blurred)" } else { "" },
            if playing { "played" } else { "scrubbed" },
            Costs::ms(c.reads),
            Costs::ms(c.timeline),
            Costs::ms(c.gathered),
        );
        seen.push(c);
    }
    let [small, scrubbed, many, _blurred, large] = seen.as_slice() else { panic!() };
    // well inside a frame on the PC (5.47 ms and 10.6 ms before), so a phone several times slower
    // keeps up too
    assert!(Costs::ms(small.timeline) < 1.0, "{small:?}");
    assert!(Costs::ms(scrubbed.timeline) < 1.0, "{scrubbed:?}");
    assert!(Costs::ms(many.reads) < 2.0, "{many:?}");
    // the canvas's size no longer counts (8 times the tiles were 8 times the cost)
    assert!(large.timeline < small.timeline * 3 + Duration::from_micros(100), "{large:?} against {small:?}");
}

/// `scene`'s rows of a quarter blurred by a blur on the row instead, its radius keyed from 4 on the
/// first frame to 16 on the last: every frame played shows pictures of its own.
fn keyed_blur(w: u32, h: u32) -> Project {
    let mut p = scene(w, h, 12, false);
    let ids: Vec<_> = (0..3).map(|_| p.new_id()).collect();
    for (row, id) in p.scenes[0].layers.iter_mut().step_by(4).zip(ids) {
        let mut fx = Effect::new(id, GAUSSIAN_BLUR);
        fx.kind = EffectKind::GaussianBlur { radius: 4.0, clip_to_bounds: false };
        let radius = fx.keyframes.channel_mut("ra", FLOAT).unwrap();
        radius.set(0, KeyValue::Float(4.0), &Easing::default());
        radius.set(47, KeyValue::Float(16.0), &Easing::default());
        row.effects.push(fx);
    }
    p
}

/// What a loop of the scene cost a frame on the drawing thread (its mean and its most, ms), and the
/// memory kept for frames out of sight after it.
#[derive(Clone, Copy, Debug)]
struct Round {
    mean: f64,
    most: f64,
    kept: u64,
}

/// `rounds` loops of the 48 frames of `s` played from frame 1 (the clock stepping it from `start`
/// seconds, one frame a step, round and round), each frame gathered as the drawing thread gathers
/// it; the kept pictures within their budget after every frame.
fn played_rounds(s: &Session, start: f64, rounds: u32) -> Vec<Round> {
    s.go_to_frame(1);
    s.with(|st| {
        st.editor.looping.enabled = true;
        st.editor.play_pause(start);
    });
    let mut out = Vec::new();
    for round in 0..rounds {
        let (mut sum, mut most) = (0.0, 0.0f64);
        for k in 0..48u32 {
            // the first step shows frame 1 (where play began), each next one the frame after
            if round + k > 0 {
                s.with(|st| st.editor.tick(start + f64::from(round * 48 + k) / 24.0 + 0.001));
            }
            assert_eq!(s.with(|st| st.editor.frame()), k + 1, "round {round}");
            let t = Instant::now();
            std::hint::black_box(gather_away(&s.shared, 0.0, |_| true));
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            (sum, most) = (sum + ms, most.max(ms));
            let (kept, budget) = s.with(|st| st.editor.effects_kept());
            assert!(kept <= budget, "round {round}, frame {}: {kept} kept of {budget}", k + 1);
        }
        out.push(Round { mean: sum / 48.0, most, kept: s.with(|st| st.editor.effects_kept().0) });
    }
    out
}

/// Plays the keyed blur at `w` × `h` round three times, stops with the brush in hand (effects
/// hidden: the layers show as they are), shows a frame, and plays a loop again; then, on a device
/// whose budget holds about a third of the loop's pictures, three loops more. The loops' costs.
fn keyed_blur_loops(w: u32, h: u32) -> (Vec<Round>, Round, u64, Vec<Round>) {
    let s = phone(keyed_blur(w, h));
    let rounds = played_rounds(&s, 0.0, 3);
    s.with(|st| st.editor.play_pause(10.0));
    s.go_to_frame(20);
    let _ = gather_away(&s.shared, 0.0, |_| true);
    let (kept, budget) = s.with(|st| st.editor.effects_kept());
    assert!(kept > 0 && kept <= budget, "{kept} of {budget}");
    let again = played_rounds(&s, 20.0, 1)[0];
    // room for about a third of the loop's pictures
    let small = rounds[0].kept / 3;
    let s = phone(keyed_blur(w, h));
    s.with(|st| st.editor.set_effects_budget(small));
    let within = played_rounds(&s, 0.0, 3);
    for (i, r) in rounds.iter().enumerate() {
        println!(
            "{w} × {h}, loop {}: {:.2} ms a frame (most {:.2} ms), {} MB kept",
            i + 1,
            r.mean,
            r.most,
            r.kept >> 20
        );
    }
    println!("stopped and played again: {:.2} ms a frame (most {:.2} ms)", again.mean, again.most);
    for (i, r) in within.iter().enumerate() {
        println!(
            "within {} MB, loop {}: {:.2} ms a frame (most {:.2} ms), {} MB kept",
            small >> 20,
            i + 1,
            r.mean,
            r.most,
            r.kept >> 20
        );
    }
    (rounds, again, small, within)
}

/// A row whose blur changes by keys shows pictures of its own on every frame. Played round, the
/// second loop shows each frame's pictures as kept (82 ms a frame made with a quarter of 12 rows
/// blurred at 1920 × 1080 on the PC); stopping with the brush in hand let go of them all, so
/// every play began by making them again: they are now put aside while effects are hidden.
/// Past the budget (a smaller device's) the memory never passes it, the pictures of the frames
/// the loop comes to first are kept, and each loop after the first makes only the rest again.
#[test]
fn a_keyed_blur_played_round_again_shows_each_frames_pictures_as_kept() {
    crate::timed_tries::in_three_tries(|| {
        let (rounds, again, small, within) = keyed_blur_loops(960, 540);
        let [first, second, third] = rounds.as_slice() else { panic!() };
        assert!(second.mean * 5.0 < first.mean, "{rounds:?}");
        assert!(third.mean * 5.0 < first.mean, "{rounds:?}");
        assert!(again.mean * 5.0 < first.mean, "{again:?} against {first:?}");
        let [made, kept_some, kept_more] = within.as_slice() else { panic!() };
        assert!(within.iter().all(|r| r.kept <= small), "{within:?} within {small}");
        // a third or so kept: the later loops cost about two thirds of the first
        assert!(kept_some.mean < made.mean * 0.85, "{within:?}");
        assert!(kept_more.mean < made.mean * 0.85, "{within:?}");
    });
}

/// The same at 1920 × 1080, measured by hand in release.
#[test]
#[ignore = "a measurement, run by hand in release"]
fn a_keyed_blur_at_1920_by_1080_played_round() {
    let (rounds, again, _, within) = keyed_blur_loops(1920, 1080);
    assert!(rounds[1].mean * 20.0 < rounds[0].mean && again.mean * 20.0 < rounds[0].mean, "{rounds:?} {again:?}");
    assert!(within[1].mean < within[0].mean, "{within:?}");
}

/// The keyed blur's first loop at 1920 × 1080 (every frame's pictures made) with the effects'
/// blurs on the GPU (a device of its own here; the canvas's in the apps), against the processor.
/// Measured by hand in release.
#[test]
#[ignore = "a measurement, run by hand in release"]
fn a_keyed_blur_made_on_the_gpu_at_1920_by_1080() {
    let Ok(gpu) = tooncraft_gpu::Gpu::headless() else { return };
    let cpu = played_rounds(&phone(keyed_blur(1920, 1080)), 0.0, 1)[0];
    crate::effects_gpu::blur_effects_on(&gpu);
    let on_gpu = played_rounds(&phone(keyed_blur(1920, 1080)), 0.0, 1)[0];
    crate::effects_gpu::blur_effects_off();
    println!(
        "1920 × 1080, a quarter of 12 rows with a keyed blur, the first loop: processor {:.1} ms a frame (most {:.1}),          GPU {:.1} ms a frame (most {:.1})",
        cpu.mean, cpu.most, on_gpu.mean, on_gpu.most
    );
    assert!(on_gpu.mean < cpu.mean, "{on_gpu:?} against {cpu:?}");
}

/// Play pressed while the canvas holds the session (a slow phone drawing a frame): playback's time
/// runs from when it starts, not from the press, so its first frames aren't rushed past the sound
/// that starts with it (GitHub #123).
#[test]
fn a_wait_for_the_session_is_no_part_of_the_play() {
    let s = Session::new();
    s.with(|st| st.editor.open(Project::new("slow", 64, 64, 1), &EditState::default()));
    s.with(|st| (0..4).for_each(|_| assert!(st.editor.extend_drawing())));
    let (tell, held) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let shared = &s.shared;
        scope.spawn(move || {
            let session = shared.state.lock();
            tell.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(1100));
            drop(session);
        });
        held.recv().unwrap();
        s.play_pause();
    });
    s.tick();
    // at a frame a second: still the first
    assert_eq!(s.with(|st| st.editor.frame()), 1);
    assert!(s.is_playing());
}
