use std::path::PathBuf;

use tooncraft_engine::project::Project;
use tooncraft_engine::raster::TILE_BYTES;

use crate::editor::{Editor, Step};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tooncraft-undo-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// The whole first layer painted with `paint(x, y)` (each channel), one undo step.
fn paint_all(e: &mut Editor, paint: impl Fn(u32, u32) -> u8) {
    assert!(e.step(Step::Fill, |e| {
        let Some(d) = e.current_drawing_mut() else { return false };
        let px = &mut d.layers[0].pixels;
        let (cols, rows) = px.grid();
        for ty in 0..rows {
            for tx in 0..cols {
                let tile = px.tile_mut(tx, ty).unwrap();
                for (i, p) in tile.px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let (x, y) = (tx * 64 + i as u32 % 64, ty * 64 + i as u32 / 64);
                    p.fill(paint(x, y));
                }
            }
        }
        true
    }));
}

/// A drawing-like picture for shade `s`: flat ground, a few strokes across it.
fn drawing(s: u8) -> impl Fn(u32, u32) -> u8 {
    move |x, y| if (x + 3 * y + u32::from(s) * 17) % 97 < 6 { 255 - s } else { s }
}

fn files_in(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |d| d.flatten().count())
}

#[test]
fn past_its_budget_the_history_moves_its_oldest_pictures_to_files_and_keeps_every_step() {
    let tile = TILE_BYTES as u64;
    // a 1024² layer: 256 tiles, 4 MB a whole-layer step; memory for ten
    let mut e = Editor::new(Project::new("u", 1024, 1024, 24));
    let step = 256 * tile;
    e.undo_budget = 10 * step;
    let root = folder("keeps");
    e.set_undo_folder(&root);
    let dir = e.undo_store.as_ref().map(|s| s.dir.clone()).unwrap();
    let started = std::time::Instant::now();
    for shade in 1..=30 {
        paint_all(&mut e, drawing(shade));
    }
    let took = started.elapsed();
    let in_files = tooncraft_engine::raster::stored_bytes();
    println!(
        "30 whole-layer steps of 4 MB, memory for 10: {} kept, {} MB in memory, {} pictures in files ({} KB); \
         painted, measured and kept in {} ms",
        e.undo_steps(),
        e.undo_bytes() >> 20,
        files_in(&dir),
        in_files >> 10,
        took.as_millis()
    );
    // none let go: every step kept, the memory within the budget, the oldest twenty steps'
    // pictures in files (the first holds a clear layer: nothing to write)
    assert_eq!(e.undo_steps(), 30);
    assert!(e.undo_bytes() <= 10 * step, "{}", e.undo_bytes());
    assert_eq!(files_in(&dir), 19);
    // each picture packed: far smaller than its 4 MB
    assert!(in_files < 19 * step / 8, "{in_files}");
    // undone back to the first, each picture comes back as it was (read back from its file)
    for shade in (1..=29).rev() {
        assert!(e.undo());
        let px = &e.current_drawing().unwrap().layers[0].pixels;
        let want = drawing(shade);
        for (x, y) in [(5, 5), (1000, 7), (512, 900), (3, 1020)] {
            assert_eq!(px.pixel(x, y), [want(x, y); 4], "shade {shade} at ({x}, {y})");
        }
    }
    assert!(e.undo());
    assert_eq!(e.current_drawing().unwrap().layers[0].pixels.pixel(5, 5), [0; 4]);
    assert!(!e.undo());
    // redone to the end, the newest picture as it was
    for _ in 0..30 {
        assert!(e.redo());
    }
    assert_eq!(e.current_drawing().unwrap().layers[0].pixels.pixel(5, 5), [drawing(30)(5, 5); 4]);
    // the history let go (another project opened): its files go
    e.open(Project::new("v", 64, 64, 24), &Default::default());
    assert_eq!(files_in(&dir), 0);
    drop(e);
    assert!(!dir.exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn without_a_folder_or_room_the_oldest_steps_are_let_go_of() {
    let tile = TILE_BYTES as u64;
    let mut e = Editor::new(Project::new("u", 512, 512, 24));
    let step = 64 * tile;
    e.undo_budget = 4 * step;
    for shade in 1..=12 {
        paint_all(&mut e, drawing(shade));
    }
    assert_eq!(e.undo_steps(), 4);
    // a folder that can't be made: as without one
    let blocked = folder("blocked");
    std::fs::write(&blocked, b"a file where the folder would go").unwrap();
    e.set_undo_folder(&blocked.join("inside"));
    assert!(e.undo_store.is_none());
    paint_all(&mut e, drawing(13));
    assert_eq!(e.undo_steps(), 4);
    let _ = std::fs::remove_file(&blocked);
}

#[test]
fn a_run_folder_left_long_ago_is_removed_and_a_new_one_kept() {
    let root = folder("stale");
    let old = root.join("run-1-1");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("1.dvtx"), b"x").unwrap();
    let ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7 * 3600);
    // (a folder's time can't be set everywhere: then only that a fresh one is kept is checked)
    let aged = std::fs::File::open(&old).and_then(|f| f.set_modified(ago)).is_ok();
    let fresh = root.join("run-2-2");
    std::fs::create_dir_all(&fresh).unwrap();
    let store = super::UndoStore::in_folder(&root).unwrap();
    assert_eq!(old.exists(), !aged);
    assert!(fresh.exists() && store.dir.exists());
    drop(store);
    let _ = std::fs::remove_dir_all(&root);
}

/// A second window opened while the first has been idle for hours leaves the first's pictures: its
/// steps still undo. What a run that is over left goes, and so does an old folder with no lock.
#[test]
fn a_second_window_leaves_the_pictures_of_one_still_open() {
    let root = folder("windows");
    let hours_ago = |path: &std::path::Path, hours: u64| {
        let at = std::time::SystemTime::now() - std::time::Duration::from_secs(hours * 3600);
        // (Windows opens a folder only when asked for one)
        let file = if path.is_dir() {
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                const BACKUP_SEMANTICS: u32 = 0x0200_0000;
                std::fs::OpenOptions::new().write(true).custom_flags(BACKUP_SEMANTICS).open(path)
            }
            #[cfg(not(windows))]
            std::fs::File::open(path)
        } else {
            std::fs::OpenOptions::new().write(true).open(path)
        };
        file.and_then(|f| f.set_modified(at)).unwrap();
    };
    let first = super::UndoStore::in_folder(&root).unwrap();
    let kept = first.dir.join("1.dvtx");
    std::fs::write(&kept, b"a picture").unwrap();
    hours_ago(&first.dir, 9);
    hours_ago(&super::lock_of(&first.dir), 9);
    // a run that crashed: its folder and its lock, held by nobody; an old one from before locks; a
    // new one with none yet
    let make = |name: &str, lock: bool, hours: u64| {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("1.dvtx"), b"x").unwrap();
        if lock {
            std::fs::write(super::lock_of(&dir), b"").unwrap();
            hours_ago(&super::lock_of(&dir), hours);
        }
        hours_ago(&dir, hours);
        dir
    };
    let (crashed, old, new) = (make("run-1-1", true, 1), make("run-2-2", false, 7), make("run-3-3", false, 1));
    let second = super::UndoStore::in_folder(&root).unwrap();
    assert!(kept.exists(), "the open window's picture is still there");
    assert!(!crashed.exists() && !super::lock_of(&crashed).exists(), "what a crash left goes at the next start");
    assert!(!old.exists() && new.exists());
    // closed, a window leaves nothing (once its pictures are gone)
    std::fs::remove_file(&kept).unwrap();
    let (a, b) = (first.dir.clone(), second.dir.clone());
    drop((first, second));
    for dir in [a, b] {
        assert!(!dir.exists() && !super::lock_of(&dir).exists());
    }
    let _ = std::fs::remove_dir_all(&root);
}
