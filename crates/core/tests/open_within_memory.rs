//! A large project opened on a device short of memory (as a tester's tablet: 3.8 GB, 1.6 GB free,
//! the app meant to take 512 MB): it opens, shows its first frame whole, and every frame after it,
//! within that memory; and where the memory isn't there, the open says so instead of going down.
//!
//! Its own test binary: the memory is counted by an allocator of its own, every thread's.

// The counting allocator hands each request to the system's.
#![allow(unsafe_code)]

#[cfg(test)]
mod open_within_memory {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use tooncraft_core::{FileError, Session};
    use tooncraft_engine::project::{Drawing, Project};
    use tooncraft_engine::projfile::{self, EditState};
    use tooncraft_engine::raster::{Packed, Raster};

    /// Bytes held now, and the most held since the peak was last reset.
    static HELD: AtomicUsize = AtomicUsize::new(0);
    static PEAK: AtomicUsize = AtomicUsize::new(0);

    struct Counting;

    fn took(n: usize) {
        let now = HELD.fetch_add(n, Ordering::Relaxed) + n;
        PEAK.fetch_max(now, Ordering::Relaxed);
        // (counted for the engine too, as the app counts it on Android)
        tooncraft_engine::memory::heap_took(n);
    }

    fn gave(n: usize) {
        HELD.fetch_sub(n, Ordering::Relaxed);
        tooncraft_engine::memory::heap_gave(n);
    }

    // SAFETY: each call is the system allocator's, with the caller's own arguments; only counts
    // are kept beside it.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            // SAFETY: as the caller promises for `layout`.
            let p = unsafe { System.alloc(layout) };
            if !p.is_null() {
                took(layout.size());
            }
            p
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            // SAFETY: as the caller promises for `layout`.
            let p = unsafe { System.alloc_zeroed(layout) };
            if !p.is_null() {
                took(layout.size());
            }
            p
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            // SAFETY: `ptr` came from this allocator with `layout`, as the caller promises.
            unsafe { System.dealloc(ptr, layout) };
            gave(layout.size());
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            // SAFETY: as the caller promises for `ptr`, `layout` and `new_size`.
            let p = unsafe { System.realloc(ptr, layout, new_size) };
            if !p.is_null() {
                gave(layout.size());
                took(new_size);
            }
            p
        }
    }

    #[global_allocator]
    static COUNTING: Counting = Counting;

    /// The tests here measure what every thread holds: they run one at a time.
    static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn alone() -> std::sync::MutexGuard<'static, ()> {
        ALONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The bytes held now, made the peak from here on.
    fn peak_from_here() -> usize {
        let now = HELD.load(Ordering::Relaxed);
        PEAK.store(now, Ordering::Relaxed);
        now
    }

    fn mb(bytes: usize) -> f64 {
        bytes as f64 / f64::from(1 << 20)
    }

    const MB: u64 = 1 << 20;
    /// The tester's tablet: all its memory, what was free, and what the app is meant to take.
    const TOTAL: u64 = 3891 * MB;
    const FREE: u64 = 1638 * MB;
    const APP: u64 = 512 * MB;

    const ROWS: u32 = 5;
    const FRAMES: u32 = 20;
    const SIZE: (u32, u32) = (1920, 1080);

    /// The colour drawing `k` (row by row, frame by frame) is painted with.
    fn colour(k: u32) -> [u8; 3] {
        [(k * 2 % 256) as u8, (255 - k / FRAMES * 40) as u8, (64 + k % FRAMES * 8) as u8]
    }

    /// A drawing as a rig's part is: an oval filling most of the canvas in `k`'s colour, stripes
    /// across its left part, a grain in every fourth band of rows (each picture packs to about
    /// 1.5 MB, as painted ones with texture do).
    fn part(k: u32) -> Raster {
        let (w, h) = SIZE;
        let mut r = Raster::new(w, h);
        let [cr, cg, cb] = colour(k);
        let (cx, cy, rx, ry) = (w as f32 / 2.0, h as f32 / 2.0, w as f32 * 0.45, h as f32 * 0.45);
        let (cols, rows) = r.grid();
        for ty in 0..rows {
            for tx in 0..cols {
                let tile = r.tile_mut(tx, ty).unwrap();
                for (i, px) in tile.px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let (x, y) = (tx * 64 + i as u32 % 64, ty * 64 + i as u32 / 64);
                    let (dx, dy) = ((x as f32 - cx) / rx, (y as f32 - cy) / ry);
                    if dx * dx + dy * dy > 1.0 {
                        continue;
                    }
                    let stripe = x < w / 3 && (y / 8 + k).is_multiple_of(6) && !(x / 16).is_multiple_of(3);
                    *px = if stripe { [cr / 2, cg / 2, cb / 2, 255] } else { [cr, cg, cb, 255] };
                    if (y / 4).is_multiple_of(4) {
                        // (a hash of the place: no run repeats)
                        let mut n =
                            x.wrapping_mul(0x9E37_79B9) ^ y.wrapping_mul(0x85EB_CA6B) ^ k.wrapping_mul(0xC2B2_AE35);
                        n ^= n >> 15;
                        n = n.wrapping_mul(0x2C1B_3C6D);
                        n ^= n >> 12;
                        px[0] ^= (n & 7) as u8;
                        px[1] ^= ((n >> 3) & 7) as u8;
                        px[2] ^= ((n >> 6) & 7) as u8;
                    }
                }
            }
        }
        r.drop_clear_tiles();
        r
    }

    /// Writes the project: `ROWS` rows of `FRAMES` one-frame drawings, each a part of its own.
    fn write_project(path: &std::path::Path) -> usize {
        let mut p = Project::new("Big", SIZE.0, SIZE.1, 24);
        let mut rows = Vec::new();
        for row in 0..ROWS {
            let mut layer = p.new_animation_layer(&format!("Part {row}"));
            layer.drawings = (1..=FRAMES)
                .map(|frame| {
                    let mut d: Drawing = p.new_drawing(frame, 1);
                    d.layers[0].pixels = part(row * FRAMES + frame - 1);
                    d
                })
                .collect();
            rows.push(layer);
        }
        p.scenes[0].layers = rows;
        let bytes = projfile::write(&p, &EditState::default(), 1_700_000_000).unwrap();
        std::fs::write(path, &bytes).unwrap();
        bytes.len()
    }

    /// Waits (10 s at most) until the current frame's pictures are all unpacked.
    fn wait_for_frame(s: &Session) -> bool {
        let started = Instant::now();
        while !s.frame_pictures_ready() {
            if started.elapsed() > Duration::from_secs(10) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }

    /// The project file `TC_BIG_PROJECT` names (one kept outside the repository: a tester's own work)
    /// opened as the tester's tablet would: read alone (no limit), then through the session told
    /// the tablet's memory (the read keeping to its share of it), its first frame whole and its
    /// first frames played; the peaks and times printed. With `TC_BIG_BEFORE` set, first read whole
    /// with every picture unpacked, as opens were. `TC_BIG_PROJECT=… cargo test -p tooncraft-core
    /// --test open_within_memory -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_named_project_opens_within_the_tablets_memory() {
        let _alone = alone();
        let Ok(path) = std::env::var("TC_BIG_PROJECT") else { return };
        let len = std::fs::metadata(&path).unwrap().len();
        println!("the file: {:.0} MB", len as f64 / f64::from(1 << 20));
        if std::env::var("TC_BIG_BEFORE").is_ok() {
            let base = peak_from_here();
            let started = Instant::now();
            let unpacked = {
                let bytes = std::fs::read(&path).unwrap();
                let opened = projfile::read(&bytes).unwrap();
                let clips = opened.project.scenes.iter().chain(opened.project.symbols.iter().map(|s| &*s.clip));
                let layers = clips.flat_map(|c| &c.layers).flat_map(|r| &r.drawings).flat_map(|d| &d.layers);
                let mut n = 0;
                for l in layers {
                    if let Some(p) = l.pixels.packed_part() {
                        Packed::unpack(&p);
                        n += 1;
                    }
                }
                n
            };
            println!(
                "read whole, every picture unpacked or drawn ({unpacked}): peak {:.0} MB, {:.1} s",
                mb(PEAK.load(Ordering::Relaxed) - base),
                started.elapsed().as_secs_f64()
            );
        }
        {
            let base = peak_from_here();
            let started = Instant::now();
            let opened = projfile::read_path(std::path::Path::new(&path)).unwrap();
            println!(
                "read piece by piece, no limit: {:.1} s, peak {:.0} MB, held after {:.0} MB ({} symbols; not shown: {:?})",
                started.elapsed().as_secs_f64(),
                mb(PEAK.load(Ordering::Relaxed) - base),
                mb(HELD.load(Ordering::Relaxed) - base),
                opened.project.symbols.len(),
                opened.skipped
            );
            // saved again: its bytes (to compare between builds) and how long it took
            let started = Instant::now();
            let bytes = projfile::write(&opened.project, &opened.state, 1_700_000_000).unwrap();
            let hash =
                bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3));
            println!(
                "saved again in {:.1} s: {} bytes, FNV-1a {hash:016x}",
                started.elapsed().as_secs_f64(),
                bytes.len()
            );
            drop(bytes);
            // what the file keeps to write back, let go of
            let mut project = opened.project;
            let held = HELD.load(Ordering::Relaxed);
            project.file = projfile::FileIds::new();
            println!("of which what the file keeps to write back: {:.0} MB", mb(held - HELD.load(Ordering::Relaxed)));
        }
        let s = Session::new();
        s.set_memory(TOTAL, FREE, APP);
        let base = peak_from_here();
        let started = Instant::now();
        let opened = s.open_project(path.clone());
        let took = started.elapsed();
        let ready = opened.is_ok() && s.frame_pictures_ready();
        let first = PEAK.load(Ordering::Relaxed) - base;
        if opened.is_ok() {
            for frame in 1..=48 {
                tooncraft_engine::unpack::next_frame();
                s.go_to_frame(frame);
                assert!(wait_for_frame(&s), "frame {frame}");
            }
        }
        let after = PEAK.load(Ordering::Relaxed) - base;
        println!(
            "the session (3.8 GB, 1.6 GB free, the app's share 512 MB): {} in {:.1} s at a peak of {:.0} MB, the first frame whole: {ready}; 48 frames played: peak {:.0} MB, held {:.0} MB",
            opened.as_ref().map_or_else(|e| e.to_string(), |o| format!("opened ({} scenes)", o.scenes)),
            took.as_secs_f64(),
            mb(first),
            mb(after),
            mb(HELD.load(Ordering::Relaxed) - base)
        );
        // (its share of the memory free, and what is past it before the next look)
        assert!(opened.is_ok() && ready);
        assert!(mb(after) < f64::from(1638 * 3 / 5) + 200.0, "{:.0} MB", mb(after));
    }

    /// A project of painted 1920 × 1080 pictures taken into an animation clip open in another
    /// project (the Library's Import from Files), then that project saved, as it is at once after
    /// an import: the save took every picture taken in out of its container to pack it again, eight
    /// at a time, and held them (a 44 MB project taken in: 590 MB at a save; a 197 MB pack: 1.1 GB,
    /// past what a phone had free). Those still as their file held them are written as they are:
    /// the save takes little more than the file it writes, and every picture reads back the same.
    #[test]
    fn a_save_after_a_project_is_taken_in_writes_its_pictures_without_unpacking_them() {
        let _alone = alone();
        use tooncraft_core::{ImportFor, ImportPath};
        let dir = std::env::temp_dir().join(format!("tc-save-after-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // the project taken in: 2 rows of 8 one-frame drawings, each a part of its own
        let source = dir.join("Parts.tsproj");
        let mut p = Project::new("Parts", SIZE.0, SIZE.1, 24);
        p.scenes[0].layers = (0..2u32)
            .map(|row| {
                let mut layer = p.new_animation_layer(&format!("Part {row}"));
                layer.drawings = (1..=8u32)
                    .map(|frame| {
                        let mut d: Drawing = p.new_drawing(frame, 1);
                        d.layers[0].pixels = part(row * 8 + frame - 1);
                        d
                    })
                    .collect();
                layer
            })
            .collect();
        let bytes = projfile::write(&p, &EditState::default(), 1_700_000_000).unwrap();
        std::fs::write(&source, &bytes).unwrap();
        drop(p);
        // the project it goes into, open in an animation clip on the tester's tablet
        let path = dir.join("Into.tsproj");
        Session::with_canvas(SIZE.0, SIZE.1, 24).save_project(path.to_string_lossy().into_owned()).unwrap();
        let s = Session::new();
        s.set_memory(TOTAL, FREE, APP);
        s.set_viewport(1280.0, 800.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        s.open_project(path.to_string_lossy().into_owned()).unwrap();
        s.open_clip_library();
        assert!(s.create_animation_clip(s.animation_clip_config()));
        let file = ImportPath { name: "Parts.tsproj".into(), path: source.to_string_lossy().into_owned() };
        assert!(s.start_import(ImportFor::Library, vec![file]));
        let started = Instant::now();
        let report = loop {
            if let Some(r) = s.import_done() {
                break r;
            }
            assert!(started.elapsed() < Duration::from_secs(120), "the import didn't end");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(report.failed.is_empty() && report.clips > 0, "{report:?}");
        // the save after it
        let base = peak_from_here();
        let saving = Instant::now();
        assert!(s.save().unwrap());
        let took = saving.elapsed();
        let peak = PEAK.load(Ordering::Relaxed) - base;
        let saved = std::fs::metadata(&path).unwrap().len() as usize;
        // every picture taken in reads back as it was painted
        let pictures = |f: &std::path::Path| -> Vec<Vec<u8>> {
            let opened = projfile::read_path(f).unwrap();
            let p = opened.project;
            let mut out: Vec<Vec<u8>> = p
                .scenes
                .iter()
                .chain(p.symbols.iter().map(|s| &*s.clip))
                .flat_map(|c| &c.layers)
                .flat_map(|r| &r.drawings)
                .flat_map(|d| &d.layers)
                .filter_map(|l| l.pixels.cropped().map(|(_, px)| px))
                .collect();
            out.sort();
            out
        };
        let (taken, back) = (pictures(&source), pictures(&path));
        let _ = std::fs::remove_dir_all(&dir);
        println!(
            "a project of 16 painted 1920×1080 pictures ({:.1} MB) taken into an open clip: the save after it {} ms, \
             {:.1} MB written, {:.0} MB more held at most",
            mb(bytes.len()),
            took.as_millis(),
            mb(saved),
            mb(peak)
        );
        assert_eq!(taken.len(), 16);
        assert!(taken == back, "the pictures taken in read back otherwise");
        assert!(mb(peak) < mb(saved) + 48.0, "{:.0} MB held for a {:.1} MB file", mb(peak), mb(saved));
    }

    #[test]
    fn a_big_project_opens_and_plays_within_512_mb_and_one_too_big_says_so() {
        let _alone = alone();
        let dir = std::env::temp_dir().join(format!("tc-open-within-memory-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Big.tsproj");
        let file = write_project(&path);

        // before: the whole file read, then every picture unpacked, as opens were
        let base = peak_from_here();
        let started = Instant::now();
        let every = {
            let bytes = std::fs::read(&path).unwrap();
            let opened = projfile::read(&bytes).unwrap();
            let packed: Vec<std::sync::Arc<Packed>> = opened
                .project
                .scenes
                .iter()
                .flat_map(|c| &c.layers)
                .flat_map(|r| &r.drawings)
                .flat_map(|d| &d.layers)
                .filter_map(|l| l.pixels.packed_part())
                .collect();
            for p in &packed {
                Packed::unpack(p);
            }
            packed.iter().map(|p| p.unpacked_bytes()).sum::<u64>()
        };
        let before = PEAK.load(Ordering::Relaxed) - base;
        let before_took = started.elapsed();

        // now: the session told the tablet's memory
        let s = Session::new();
        s.set_memory(TOTAL, FREE, APP);
        // the pictures' share of the app's (256 MB), cut alike with what the GPU and the processor
        // keep, the undo history's pictures (486 MB), the effects' (243 MB) and the videos' (512 MB)
        // (some 3 GB on this device, whole) so that together they take no more than half of the
        // 1.6 GB free: about 69 MB, whatever the machine running the test has free
        let budget = tooncraft_engine::unpack::budget();
        assert!((64 * MB..76 * MB).contains(&budget), "{} MB", budget / MB);
        assert_eq!(tooncraft_engine::unpack::packed_bytes(), 0, "nothing packed yet");
        let base = peak_from_here();
        let started = Instant::now();
        s.open_project(path.to_string_lossy().into_owned()).unwrap();
        let opened_in = started.elapsed();
        // the first frame whole as soon as the open is over, as painted
        assert!(s.frame_pictures_ready(), "the first frame's pictures unpacked by the open");
        let first = PEAK.load(Ordering::Relaxed) - base;
        let t = s.drawing_layer_thumbnail(0, 192, 108).unwrap();
        let middle = ((54 * 192 + 96) * 4) as usize;
        let shown = [t.pixels[middle], t.pixels[middle + 1], t.pixels[middle + 2]];
        let near = |c: [u8; 3]| c.iter().zip(shown).all(|(a, b)| a.abs_diff(b) <= 4);
        assert!((0..ROWS).any(|row| near(colour(row * FRAMES))), "{shown:?}");
        // every frame in turn, as playing: each whole, the pictures within the budget
        let (mut most_held, mut most_packed) = (0, 0);
        for frame in (1..=FRAMES).chain(1..=FRAMES) {
            tooncraft_engine::unpack::next_frame();
            s.go_to_frame(frame);
            assert!(wait_for_frame(&s), "frame {frame}");
            let (held, packed) = (tooncraft_engine::unpack::held_bytes(), tooncraft_engine::unpack::packed_bytes());
            most_held = most_held.max(held);
            most_packed = most_packed.max(packed);
            // (past what is left of the budget only by the frame's own pictures, never let go
            // of while shown)
            let limit = tooncraft_engine::unpack::limit();
            assert!(held <= limit + 5 * 9 * MB, "frame {frame}: {} MB unpacked of {} MB", held / MB, limit / MB);
        }
        let after = PEAK.load(Ordering::Relaxed) - base;
        let let_go = tooncraft_engine::unpack::let_go_count();
        println!(
            "a project of {ROWS} rows × {FRAMES} frames of {}×{} parts: the file {:.1} MB, its pictures {:.0} MB unpacked",
            SIZE.0,
            SIZE.1,
            mb(file),
            mb(every as usize)
        );
        println!(
            "before (read whole, every picture unpacked): peak {:.0} MB, {:.2} s",
            mb(before),
            before_took.as_secs_f64()
        );
        println!(
            "now (512 MB device, pictures within {} MB): opened in {:.2} s at a peak of {:.0} MB; every frame shown twice, peak {:.0} MB, {} MB packed and at most {} MB unpacked (of {} MB left them), {let_go} let go of",
            budget / MB,
            opened_in.as_secs_f64(),
            mb(first),
            mb(after),
            most_packed / MB,
            most_held / MB,
            tooncraft_engine::unpack::limit() / MB
        );
        assert!(mb(before) > 512.0, "the old way doesn't fit: {:.0} MB", mb(before));
        assert!(mb(after) < 512.0, "within the device's 512 MB: {:.0} MB", mb(after));
        assert!(let_go > 0);

        // memory the system won't give: the open says so, the open project stays as it was
        tooncraft_engine::memory::refuse_over_here(Some(64 << 10));
        let refused = s.open_project(path.to_string_lossy().into_owned());
        tooncraft_engine::memory::refuse_over_here(None);
        assert!(matches!(refused, Err(FileError::NotEnoughMemory { .. })), "{refused:?}");
        assert!(refused.unwrap_err().to_string().starts_with("not enough memory"));
        assert!(s.frame_pictures_ready());
        // a file bigger than half the memory free isn't tried
        s.set_memory(TOTAL, file as u64 * 3 / 2, APP);
        let too_big = s.open_project(path.to_string_lossy().into_owned());
        assert!(matches!(too_big, Err(FileError::NotEnoughMemory { .. })), "{too_big:?}");
        println!("refused: {}", too_big.unwrap_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every project file listed (one path a line) in the file `TC_IMPORT_LIST` names (testers' own
    /// and ours, kept outside the repository) taken into an animation clip open in a new project's
    /// Library, on a phone short of memory (3.6 GB, 667 MB free, the app meant to take 512 MB), the
    /// interface asking every 16 ms, then the project saved: none takes the app down, each is taken
    /// in or refused with a reason, the interface never waits long, and the memory taken stays
    /// within what was free. `TC_IMPORT_LIST=… cargo test --release -p tooncraft-core --test
    /// open_within_memory -- --ignored --nocapture every_listed`.
    #[test]
    #[ignore]
    fn every_listed_project_file_goes_into_an_open_clip_within_a_phones_memory() {
        let _alone = alone();
        use tooncraft_core::{ImportFor, ImportPath};
        let Ok(list) = std::env::var("TC_IMPORT_LIST") else { return };
        const PHONE: (u64, u64, u64) = (3642 * MB, 667 * MB, 512 * MB);
        let paths: Vec<String> = std::fs::read_to_string(&list)
            .unwrap()
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect();
        let dir = std::env::temp_dir().join(format!("tc-import-every-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut worst: Vec<String> = Vec::new();
        for (k, path) in paths.iter().enumerate() {
            let len = std::fs::metadata(path).map_or(0, |m| m.len());
            let own = dir.join(format!("p{k}.tsproj"));
            let s = Session::with_canvas(1920, 1080, 24);
            s.save_project(own.to_string_lossy().into_owned()).unwrap();
            drop(s);
            let s = Session::new();
            s.set_memory(PHONE.0, PHONE.1, PHONE.2);
            s.set_viewport(900.0, 400.0, 1.0, 0.0, 0.0, 0.0, 0.0);
            s.open_project(own.to_string_lossy().into_owned()).unwrap();
            s.open_clip_library();
            assert!(s.create_animation_clip(s.animation_clip_config()));
            let base = peak_from_here();
            let started = Instant::now();
            let name = format!("file{k}.tsproj");
            let taken = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                assert!(s.start_import(ImportFor::Library, vec![ImportPath { name, path: path.clone() }]));
                let (mut longest, mut report) = (Duration::ZERO, None);
                while report.is_none() && started.elapsed() < Duration::from_secs(900) {
                    let asked = Instant::now();
                    report = s.import_done();
                    longest = longest.max(asked.elapsed());
                    std::thread::sleep(Duration::from_millis(16));
                }
                let report = report.expect("the import ended");
                let imported_peak = PEAK.load(Ordering::Relaxed).saturating_sub(base);
                let saving = Instant::now();
                let saved = s.save();
                (report, longest, imported_peak, saving.elapsed(), saved.map_err(|e| e.to_string()))
            }));
            let peak = PEAK.load(Ordering::Relaxed).saturating_sub(base);
            let line = match &taken {
                Ok((report, longest, imported_peak, save_took, saved)) => format!(
                    "{:>6.1} MB file: {} clips, failed {:?}; {:.1} s, the longest ask {} ms, {:.0} MB more at most \
                     while imported, {:.0} MB with the save ({} ms, {:?})",
                    len as f64 / f64::from(1 << 20),
                    report.clips,
                    report.failed,
                    started.elapsed().as_secs_f64(),
                    longest.as_millis(),
                    mb(*imported_peak),
                    mb(peak),
                    save_took.as_millis(),
                    saved.as_ref().map(|_| "saved")
                ),
                Err(_) => format!("{:>6.1} MB file: the import panicked", len as f64 / f64::from(1 << 20)),
            };
            println!("{k:>2} {line}");
            match &taken {
                Ok((_, longest, _, _, saved)) if saved.is_ok() && *longest < Duration::from_secs(2) => {}
                _ => worst.push(format!("{k} {line}")),
            }
            if mb(peak) > mb(PHONE.1 as usize) {
                worst.push(format!("{k} over the memory free: {line}"));
            }
            drop(s);
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(worst.is_empty(), "{worst:#?}");
    }

    /// The project file `TC_LIBRARY_PACK` (else `TC_BIG_PROJECT`) names (a tester's own, kept
    /// outside the repository) imported into the Library of a new project, as the tester's tablet would, the interface
    /// asking for what is done every 16 ms as it does: none of its asks waits long (the file is
    /// read on the import's thread), the Library lists its clips at once, and the pictures of the
    /// first screenful of cells (asked for at once, made away from the interface's thread) come
    /// within the tablet's memory. `TC_LIBRARY_PACK=… cargo test -p tooncraft-core --test
    /// open_within_memory -- --ignored --nocapture into_the_library`.
    #[test]
    #[ignore]
    fn the_named_project_goes_into_the_library_without_holding_up_the_interface() {
        let _alone = alone();
        use tooncraft_core::pictures::PictureKey;
        use tooncraft_core::{ImportFor, ImportPath, LibraryItemKind};
        let Ok(path) = std::env::var("TC_LIBRARY_PACK").or_else(|_| std::env::var("TC_BIG_PROJECT")) else { return };
        let s = Session::new();
        s.set_memory(TOTAL, FREE, APP);
        s.set_viewport(1280.0, 800.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        // before: the file was read on the interface's thread when the import ended
        let bytes = std::fs::read(&path).unwrap();
        let reading = Instant::now();
        let read = projfile::read(&bytes).unwrap();
        let read_took = reading.elapsed();
        drop((read, bytes));
        println!("reading the file (what the interface's thread waited for before): {} ms", read_took.as_millis());
        let base = peak_from_here();
        let started = Instant::now();
        assert!(s.start_import(ImportFor::Library, vec![ImportPath { name: "big.tsproj".into(), path }]));
        // the interface's thread: asks each frame, each ask timed
        let (mut longest, mut report) = (Duration::ZERO, None);
        while report.is_none() && started.elapsed() < Duration::from_secs(600) {
            let asked = Instant::now();
            report = s.import_done();
            longest = longest.max(asked.elapsed());
            std::thread::sleep(Duration::from_millis(16));
        }
        let report = report.expect("the import ended");
        let took = started.elapsed();
        let imported_peak = PEAK.load(Ordering::Relaxed);
        println!(
            "imported in {:.1} s: {} clips, {} videos, {} sounds; the longest ask of the interface's thread {} ms; \
             memory {:.0} MB more at most",
            took.as_secs_f64(),
            report.clips,
            report.videos,
            report.sounds,
            longest.as_millis(),
            mb(imported_peak.saturating_sub(base))
        );
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        // the canvas drawn a few times after: the session held as briefly as before the import
        if let Ok(gpu) = tooncraft_gpu::Gpu::headless() {
            let format = tooncraft_gpu::wgpu::TextureFormat::Rgba8Unorm;
            let target = gpu.device.create_texture(&tooncraft_gpu::wgpu::TextureDescriptor {
                label: Some("screen"),
                size: tooncraft_gpu::wgpu::Extent3d { width: 1280, height: 800, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: tooncraft_gpu::wgpu::TextureDimension::D2,
                format,
                usage: tooncraft_gpu::wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = target.create_view(&tooncraft_gpu::wgpu::TextureViewDescriptor::default());
            let mut r = tooncraft_gpu::Renderer::new(&gpu.device, format);
            let mut held: Vec<f64> = (0..10)
                .map(|i| {
                    s.move_view(640.0, 400.0, 3.0 * i as f32, 0.0, 1.0, 0.0);
                    let commands = s.render(&mut r, &gpu.device, &gpu.queue, &view, (1280, 800));
                    gpu.queue.submit([commands]);
                    s.last_frame_times().held.as_secs_f64() * 1000.0
                })
                .collect();
            held.sort_by(f64::total_cmp);
            println!(
                "after the import, the canvas drawn 10 times: the session held {:.1} ms (median), {:.1} ms at most",
                held[5], held[9]
            );
        }
        // the Library: listed at once
        s.open_clip_library();
        let listed = Instant::now();
        let view = s.clip_library();
        let list_took = listed.elapsed();
        let clips: Vec<_> = view.items.iter().filter(|i| i.kind == LibraryItemKind::Clip).collect();
        // its first screenful's pictures asked for, the asks timed
        let peak_before = peak_from_here();
        let asked = Instant::now();
        let first: Vec<_> = clips.iter().take(24).collect();
        for item in &first {
            s.want_picture(PictureKey::Clip { clip: item.id, width: 200, height: 120 }, item.version);
        }
        let ask_took = asked.elapsed();
        let mut got = 0;
        let made = Instant::now();
        while got < first.len() && made.elapsed() < Duration::from_secs(600) {
            got += s.take_clip_pictures().len();
            std::thread::sleep(Duration::from_millis(5));
        }
        let pictures_peak = PEAK.load(Ordering::Relaxed);
        println!(
            "the Library listed {} items ({} clips) in {} ms; {} pictures asked for in {} µs, made in {:.1} s away \
             from the caller, memory {:.0} MB more at most while made (now {:.0} MB held)",
            view.items.len(),
            clips.len(),
            list_took.as_millis(),
            first.len(),
            ask_took.as_micros(),
            made.elapsed().as_secs_f64(),
            mb(pictures_peak.saturating_sub(peak_before)),
            mb(HELD.load(Ordering::Relaxed))
        );
        assert_eq!(got, first.len());
        // before: each cell's picture drawn on the interface's thread as the Library drew it
        let drawing = Instant::now();
        for item in first.iter().skip(12) {
            let _ = s.clip_thumbnail(item.id, 200, 120);
        }
        println!(
            "before: 12 of those pictures drawn on the interface's thread in {:.1} s",
            drawing.elapsed().as_secs_f64()
        );
        assert!(longest < Duration::from_millis(500), "the interface waited {longest:?}");
        assert!(list_took < Duration::from_millis(500), "{list_took:?}");
        assert!(ask_took < Duration::from_millis(50), "{ask_took:?}");
    }
}
