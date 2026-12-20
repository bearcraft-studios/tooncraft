//! A project that took a pack of clips into its Library (as a tester's phone did: some 160 clips of
//! vector drawings, symbols inside symbols, on 1920 × 1080) saves about as quickly as the same
//! project opened from its file, while it plays and right after, and leaving it doesn't wait for
//! minutes. (Each of its saves drew every clip's thumbnail again on the processor, the file read
//! having none of theirs: two and a half minutes a save on the phone, the project's screen left
//! saying it saved until the app was closed.)
//! `cargo test -p tooncraft-core --test save_after_import -- --nocapture`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tooncraft_core::{ImportFor, ImportPath, Session};
use tooncraft_engine::brush::{LineCap, LineJoin};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::project::{DrawingLayer, Id, Project};
use tooncraft_engine::projfile::{self, EditState};
use tooncraft_engine::vector::{VectorArt, VectorShape};

const MB: u64 = 1 << 20;
/// The tester's phone: all its memory, what was free, and what the app is meant to take.
const TOTAL: u64 = 3642 * MB;
const FREE: u64 = 667 * MB;
const APP: u64 = 512 * MB;
const SIZE: (u32, u32) = (1920, 1080);
/// The pack's clips: mouths (four frames each) and bodies each showing a mouth.
const MOUTHS: u32 = 40;
const BODIES: u32 = 120;
const NOW: i64 = 1_765_000_000;

/// A vector layer of a character's part, placed by `seed`: a filled outline of many points and a
/// few long lines over it.
fn part(p: &mut Project, seed: u32) -> DrawingLayer {
    let (w, h) = (SIZE.0 as f32, SIZE.1 as f32);
    let (cx, cy) = (w * (0.3 + (seed % 5) as f32 * 0.1), h * (0.35 + (seed % 3) as f32 * 0.1));
    let r = 150.0 + (seed % 7) as f32 * 20.0;
    let outline: Vec<Vec2> = (0..240)
        .map(|i| {
            let t = i as f32 / 240.0 * std::f32::consts::TAU;
            let wobble = 1.0 + 0.25 * (t * 5.0 + seed as f32).sin();
            Vec2::new(cx + r * wobble * t.cos(), cy + r * wobble * t.sin())
        })
        .collect();
    let colour = Rgba::new((seed % 9) as f32 / 9.0, 0.8, 0.2, 1.0);
    let mut shapes = vec![VectorShape::filled(&[outline], colour)];
    for k in 0..6 {
        let line: Vec<Vec2> = (0..120)
            .map(|i| {
                let t = i as f32 / 120.0;
                Vec2::new(cx - r + t * 2.0 * r, cy - r * 0.5 + k as f32 * 30.0 + 15.0 * (t * 9.0 + k as f32).sin())
            })
            .collect();
        shapes.push(VectorShape::stroked(&line, Rgba::BLACK, 6.0, LineCap::Round, LineJoin::Round));
    }
    let mut v = p.new_vector_layer("Lines");
    v.vector = Some(VectorArt { shapes: shapes.into() });
    v.redraw();
    v
}

/// The pack: mouth clips of four drawings, and bodies each a drawing under a mouth's symbol layer.
fn pack() -> Project {
    let mut p = Project::new("Pack", SIZE.0, SIZE.1, 24);
    let mut mouths: Vec<Id> = Vec::new();
    for k in 0..MOUTHS {
        let mut row = p.new_animation_layer("Mouth");
        for frame in 1..=4 {
            let mut d = p.new_drawing(frame, 1);
            d.layers[0] = part(&mut p, k * 4 + frame);
            row.drawings.push(d);
        }
        mouths.push(p.new_symbol(&format!("Mouth {k}"), SIZE, 24, vec![row]));
    }
    for k in 0..BODIES {
        let mut body = p.new_animation_layer("Body");
        let mut d = p.new_drawing(1, 8);
        d.layers[0] = part(&mut p, 1000 + k);
        body.drawings = vec![d];
        let mut face = p.new_animation_layer("Face");
        let mut d = p.new_drawing(1, 8);
        let centre = Vec2::new(SIZE.0 as f32 / 2.0, SIZE.1 as f32 / 2.0);
        d.layers[0] = p.new_symbol_layer("Mouth", mouths[(k % MOUTHS) as usize], centre);
        face.drawings = vec![d];
        p.new_symbol(&format!("Body {k}"), SIZE, 24, vec![face, body]);
    }
    p
}

/// The project open on the phone: one scene of a few drawings.
fn open() -> Project {
    let mut p = Project::new("Star", SIZE.0, SIZE.1, 24);
    let mut row = p.new_animation_layer("Star");
    for frame in 1..=8 {
        let mut d = p.new_drawing(frame, 1);
        d.layers[0] = part(&mut p, 5000 + frame);
        row.drawings.push(d);
    }
    p.scenes[0].layers = vec![row];
    p
}

/// A session on the phone's memory with the project at `path` open.
fn session_on(path: &std::path::Path) -> std::sync::Arc<Session> {
    let s = Session::new();
    s.set_memory(TOTAL, FREE, APP);
    s.set_viewport(420.0, 911.0, 2.57, 0.0, 0.0, 0.0, 0.0);
    s.open_project(path.to_string_lossy().into_owned()).unwrap();
    s
}

/// A change to the open scene (a row renamed) and the save after it, timed (ms).
fn change_and_save(s: &Session, name: &str) -> f64 {
    s.rename_layer(0, name.to_owned());
    let t = Instant::now();
    assert!(s.save().unwrap(), "the change saved");
    t.elapsed().as_secs_f64() * 1000.0
}

#[test]
fn a_project_given_a_pack_of_clips_saves_and_leaves_as_quickly_as_one_opened() {
    let dir = std::env::temp_dir().join(format!("tc-save-after-import-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pack_path = dir.join("pack.tsproj");
    let open_path = dir.join("star.tsproj");
    let pack_bytes = projfile::write(&pack(), &EditState::default(), NOW).unwrap();
    std::fs::write(&pack_path, &pack_bytes).unwrap();
    std::fs::write(&open_path, projfile::write(&open(), &EditState::default(), NOW).unwrap()).unwrap();

    // the pack taken into the Library of the project open
    let s = session_on(&open_path);
    assert!(s.start_import(
        ImportFor::Library,
        vec![ImportPath { name: "pack.tsproj".into(), path: pack_path.to_string_lossy().into_owned() }]
    ));
    let started = Instant::now();
    let report = loop {
        if let Some(r) = s.import_done() {
            break r;
        }
        assert!(started.elapsed() < Duration::from_secs(120), "the import ends");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert!(report.clips >= MOUTHS + BODIES, "{} clips taken", report.clips);

    // saved while it plays (a row renamed before each), then right after it stops, then left
    let playing = AtomicBool::new(true);
    let (first, second) = std::thread::scope(|scope| {
        scope.spawn(|| {
            while playing.load(Ordering::Relaxed) {
                // (played on, started again wherever it stops)
                if !s.is_playing() {
                    s.play_pause();
                }
                s.tick();
                std::thread::sleep(Duration::from_millis(11));
            }
            if s.is_playing() {
                s.play_pause();
            }
        });
        std::thread::sleep(Duration::from_millis(50));
        let t = Instant::now();
        assert!(s.save().unwrap(), "the import saved");
        let first = t.elapsed().as_secs_f64() * 1000.0;
        let second = change_and_save(&s, "Star 2");
        playing.store(false, Ordering::Relaxed);
        (first, second)
    });
    assert!(!s.is_playing());
    let stopped = change_and_save(&s, "Star 3");
    s.rename_layer(0, "Star 4".to_owned());
    let t = Instant::now();
    s.close_project().unwrap();
    let left = t.elapsed().as_secs_f64() * 1000.0;

    // the same project opened from the file those saves wrote: a change saved
    let again = session_on(&open_path);
    let idle = change_and_save(&again, "Star 5");
    let idle2 = change_and_save(&again, "Star 6");
    let idle = idle.max(idle2);
    let bytes = std::fs::metadata(&open_path).map_or(0, |m| m.len());
    println!(
        "{} clips taken in; the project's file {} KB. Saved while playing: {first:.0} ms, then {second:.0} ms; \
         after playing {stopped:.0} ms; left in {left:.0} ms. Opened from its file: {idle:.0} ms",
        report.clips,
        bytes / 1024
    );
    std::fs::remove_dir_all(&dir).ok();
    // within twice the save of the project opened from its file (and a little for the timer)
    let bound = 2.0 * idle + 50.0;
    for (what, ms) in [("the first save", first), ("the next", second), ("after playing", stopped), ("leaving", left)] {
        assert!(ms <= bound, "{what} took {ms:.0} ms, past {bound:.0} ms (twice {idle:.0} ms and 50)");
    }
}
