//! A big downloaded project (eleven scenes and more, characters in symbols inside symbols, hundreds
//! of drawings) is left at once when only another frame was looked at, and without its hundreds of
//! MB written again when a little was changed. (Each save wrote the whole file, and on a phone copied
//! the one before as well; leaving waited for that, behind a save already under way.)
//! `cargo test -p tooncraft-core --test leaving_a_big_project -- --nocapture`; `TOONCRAFT_DRAWINGS`
//! says how many drawings.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use tooncraft_core::Session;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::project::{AnimationLayer, Id, Project};
use tooncraft_engine::projfile::{self, EditState};
use tooncraft_engine::raster::Raster;

const SIZE: (u32, u32) = (1280, 720);
const SCENES: usize = 11;
/// Drawings each symbol holds.
const EACH: usize = 8;

/// Pictures no packing makes small, spread over the canvas.
fn pictures() -> Vec<Raster> {
    let mut p = Project::new("Pictures", SIZE.0, SIZE.1, 24);
    let mut x = 88_172_645u32;
    (0..24)
        .map(|_| {
            let mut d = p.new_drawing(1, 1);
            let to = &mut d.layers[0].pixels;
            for (left, top) in [(20, 20), (1140, 20), (20, 580), (1140, 580)] {
                let px: Vec<u8> = (0..110 * 110)
                    .flat_map(|_| {
                        x ^= x << 13;
                        x ^= x >> 17;
                        x ^= x << 5;
                        let [r, g, b, _] = x.to_le_bytes();
                        [r, g, b, 255]
                    })
                    .collect();
                to.paste(left, top, 110, 110, &px);
            }
            to.clone()
        })
        .collect()
}

fn row_showing(p: &mut Project, name: &str, symbol: Id) -> AnimationLayer {
    let mut row = p.new_animation_layer(name);
    let mut d = p.new_drawing(1, EACH as u32);
    d.layers[0] = p.new_symbol_layer(name, symbol, Vec2::new(SIZE.0 as f32 / 2.0, SIZE.1 as f32 / 2.0));
    row.drawings = vec![d];
    row
}

/// `drawings` painted drawings in symbols, every third of them showing the two before it, the
/// scenes sharing them out.
fn rigs(drawings: usize) -> Project {
    let mut p = Project::new("Rigs", SIZE.0, SIZE.1, 24);
    let pictures = pictures();
    let mut parts: Vec<Id> = Vec::new();
    for n in 0..drawings.div_ceil(EACH) {
        let mut row = p.new_animation_layer("Part");
        for k in 0..EACH {
            let mut d = p.new_drawing(1 + k as u32, 1);
            d.layers[0].pixels = pictures[(n * EACH + k) % pictures.len()].clone();
            row.drawings.push(d);
        }
        let mut rows = vec![row];
        if n % 3 == 2 {
            rows.push(row_showing(&mut p, "Arm", parts[n - 1]));
            rows.push(row_showing(&mut p, "Hand", parts[n - 2]));
        }
        parts.push(p.new_symbol(&format!("Part {n}"), SIZE, 24, rows));
    }
    for n in 1..SCENES {
        let scene = p.new_scene(&format!("Scene {n}"), 24);
        p.scenes.push(scene);
    }
    let bodies: Vec<Id> = parts.iter().copied().skip(2).step_by(3).collect();
    for (n, body) in bodies.iter().enumerate() {
        let row = row_showing(&mut p, "Body", *body);
        p.scenes[n % SCENES].layers.push(row);
    }
    p
}

fn opened(path: &Path) -> (Arc<Session>, f64) {
    let s = Session::new();
    s.set_viewport(420.0, 911.0, 2.57, 0.0, 0.0, 0.0, 0.0);
    let t = Instant::now();
    s.open_project(path.to_string_lossy().into_owned()).unwrap();
    (s, ms(t))
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// When the project's file was written, and how much lies beside it.
fn written(path: &Path) -> (SystemTime, u64) {
    let beside = std::fs::metadata(PathBuf::from(format!("{}.changes", path.display()))).map_or(0, |m| m.len());
    (std::fs::metadata(path).unwrap().modified().unwrap(), beside)
}

struct Gone(PathBuf);

impl Drop for Gone {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_big_project_is_left_without_being_written_again() {
    let drawings = std::env::var("TOONCRAFT_DRAWINGS").ok().and_then(|n| n.parse().ok()).unwrap_or(240);
    let dir = Gone(std::env::temp_dir().join(format!("tooncraft-leave-big-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("Rigs.tsproj");
    let t = Instant::now();
    std::fs::write(&path, projfile::write(&rigs(drawings), &EditState::default(), 1_765_000_000).unwrap()).unwrap();
    let all = std::fs::metadata(&path).unwrap().len();
    println!("{drawings} drawings, {} MB, made in {:.0} ms", all >> 20, ms(t));
    let made = written(&path);

    let (s, open) = opened(&path);
    let t = Instant::now();
    s.close_project().unwrap();
    println!("opened in {open:.0} ms, left unchanged in {:.0} ms", ms(t));
    assert_eq!(written(&path), made);

    // another frame looked at
    let (s, _) = opened(&path);
    s.go_to_frame(3);
    let t = Instant::now();
    s.close_project().unwrap();
    let place = ms(t);
    let (at, beside) = written(&path);
    println!("left after another frame was looked at in {place:.0} ms ({} KB beside it)", beside >> 10);
    assert_eq!(at, made.0, "the file was written again for it");
    assert!(beside > 0 && beside < all / 10, "{beside} of {all} bytes");

    // a little work, saved as it goes on, then left
    let (s, _) = opened(&path);
    let mut saves = Vec::new();
    for n in 0..3 {
        s.rename_layer(0, format!("Named {n}"));
        let t = Instant::now();
        assert!(s.save().unwrap());
        saves.push(ms(t).round());
        let (at, beside) = written(&path);
        assert_eq!(at, made.0, "the file was written again for a name");
        assert!(beside < all / 10, "{beside} of {all} bytes");
    }
    s.rename_layer(0, "Left".to_owned());
    let t = Instant::now();
    s.close_project().unwrap();
    println!("saves of a name {saves:?} ms, left after another in {:.0} ms", ms(t));
    // (generous: a busy PC)
    assert!(place < 15_000.0 && ms(t) < 15_000.0);

    // written into the file meanwhile, on a thread of its own; opened again whole
    let until = Instant::now() + Duration::from_secs(300);
    while written(&path).0 == made.0 {
        assert!(Instant::now() < until, "never put into the file");
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("one whole file again {:.0} ms after", ms(t));
    let (s, _) = opened(&path);
    assert_eq!(s.timeline().rows[0].name, "Left");
    // (what was beside the file stays there until the file has been read)
    assert_eq!(written(&path).1, 0);
}
