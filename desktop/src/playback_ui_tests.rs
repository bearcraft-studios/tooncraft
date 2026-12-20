//! What a played frame costs the window's thread: the interface laid out and tessellated over a
//! busy animation (the core's own scene of it), its timeline open.

use std::time::{Duration, Instant};

use tooncraft_core::Session;

use crate::ui::{self, UiState};

#[allow(dead_code)]
#[path = "../../crates/core/src/rig_frames_tests/scenes.rs"]
mod scenes;

use scenes::{Drawn, Size};

/// One frame of the editor over `session` at `time`, laid out and tessellated: how long each took.
fn frame(
    ctx: &egui::Context,
    session: &std::sync::Arc<Session>,
    state: &mut UiState,
    time: f64,
) -> (Duration, Duration) {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0))),
        time: Some(time),
        ..Default::default()
    };
    let t = Instant::now();
    let out = ctx.run_ui(raw, |ui| ui::editor(ui, session, state));
    let laid = t.elapsed();
    let t = Instant::now();
    std::hint::black_box(ctx.tessellate(out.shapes, out.pixels_per_point));
    (laid, t.elapsed())
}

/// The editor drawn on each of a busy animation's frames: bare, with keys shown, its panels open.
#[test]
#[ignore = "a measurement, run by hand in release"]
fn the_editor_over_a_busy_animation_timed() {
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    for frames in [96, 240] {
        let size = Size { frames, rows: 10, drawn: Drawn::Pixels, characters: 2, effects: true, sounds: 3 };
        let bytes = tooncraft_engine::projfile::write(
            &scenes::animation(size),
            &tooncraft_engine::projfile::EditState::default(),
            0,
        )
        .unwrap();
        for (name, expanded, keys, panels) in [
            ("the timeline closed", false, false, false),
            ("the timeline open", true, false, false),
            ("the timeline open, keys shown", true, true, false),
            ("the timeline and both panels open", true, false, true),
        ] {
            let session = Session::new();
            session.open_project_file(bytes.clone()).unwrap();
            session.set_timeline_expanded(expanded);
            session.set_keyframe_mode(keys);
            session.select_layer(1);
            let ctx = egui::Context::default();
            ui::prepare(&ctx);
            let mut state = UiState::default();
            (state.layers_open, state.properties_open) = (panels, panels);
            let mut time = 0.0;
            for _ in 0..30 {
                time += 0.016;
                frame(&ctx, &session, &mut state, time);
                std::thread::sleep(Duration::from_millis(5));
            }
            let (mut laid, mut meshed) = (Vec::new(), Vec::new());
            // played against the clock, the window drawn every 16 ms as a 60 Hz screen asks
            session.play_pause();
            for _ in 0..120 {
                let t = Instant::now();
                session.tick();
                time += 0.016;
                let (a, b) = frame(&ctx, &session, &mut state, time);
                laid.push(ms(a));
                meshed.push(ms(b));
                std::thread::sleep(Duration::from_millis(16).saturating_sub(t.elapsed()));
            }
            session.play_pause();
            let mid = |v: &mut Vec<f64>| {
                v.sort_by(f64::total_cmp);
                format!("{:.2} ms ({:.2} at most)", v[v.len() / 2], v[v.len() - 1])
            };
            println!("{frames} frames, {name}: laid out {}, tessellated {}", mid(&mut laid), mid(&mut meshed));
        }
    }
}
