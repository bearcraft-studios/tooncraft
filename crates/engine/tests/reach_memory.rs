//! The memory a layer's picture takes at the most it may reach (8192 a side, 6144² in all): on a
//! layer scaled to a quarter about the page's middle, a giant brush laid back and forth over the
//! whole page and a quarter page round it (the page's own pixels four times over each way, more
//! than the caps let a picture reach), on 1920 × 1080 and on the largest page (4096²). A first
//! stroke paints all it may; a second paints it all again with the first's picture kept, as its
//! undo step keeps it: the heap's most during it is the most such a stroke takes. Both stay well
//! within what a phone with 4 GB lets the app take (its undo budget is 512 MB; Android's allocator
//! ends the app past about 1.3 GB of tile-sized blocks).
//!
//! Its own test binary: the heap is counted by an allocator of its own, every thread's.

// The counting allocator hands each request to the system's.
#![allow(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use tooncraft_engine::brush::Dab;
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::IRect;
use tooncraft_engine::paint::{PaintMode, StrokePaint};
use tooncraft_engine::raster::{self, MOST_REACH_PIXELS, MOST_REACH_SIDE, Raster};

mod counted_heap {
    use std::alloc::{GlobalAlloc, Layout, System};

    struct Counted;

    // SAFETY: each call is the system allocator's own, with the caller's arguments; only a count
    // is kept beside it.
    unsafe impl GlobalAlloc for Counted {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            // SAFETY: as the caller promises for `layout`.
            let p = unsafe { System.alloc(layout) };
            if !p.is_null() {
                tooncraft_engine::memory::heap_took(layout.size());
            }
            p
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            // SAFETY: as the caller promises for `layout`.
            let p = unsafe { System.alloc_zeroed(layout) };
            if !p.is_null() {
                tooncraft_engine::memory::heap_took(layout.size());
            }
            p
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            // SAFETY: `ptr` came from this allocator with `layout`, as the caller promises.
            unsafe { System.dealloc(ptr, layout) };
            tooncraft_engine::memory::heap_gave(layout.size());
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            // SAFETY: as the caller promises for `ptr`, `layout` and `new_size`.
            let p = unsafe { System.realloc(ptr, layout, new_size) };
            if !p.is_null() {
                tooncraft_engine::memory::heap_gave(layout.size());
                tooncraft_engine::memory::heap_took(new_size);
            }
            p
        }
    }

    #[global_allocator]
    static COUNTED: Counted = Counted;
}

const MB: u64 = 1 << 20;
/// The most the heap may take for such a stroke, beyond what it held before it: the picture before
/// it and after it at the caps (144 MiB each), the stroke's coverage (as much again) and room.
const MOST_HEAP: u64 = 600 * MB;

fn heap() -> u64 {
    tooncraft_engine::memory::heap().unwrap_or(0)
}

/// The heap's most while `run` runs (looked at every millisecond, and as it ends), beyond what it
/// held as it began; and how long it took.
fn heap_peak(run: impl FnOnce()) -> (u64, Duration) {
    let before = heap();
    let peak = Arc::new(AtomicU64::new(before));
    let done = Arc::new(AtomicBool::new(false));
    let watch = {
        let (peak, done) = (Arc::clone(&peak), Arc::clone(&done));
        std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                peak.fetch_max(heap(), Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };
    let started = Instant::now();
    run();
    let took = started.elapsed();
    done.store(true, Ordering::Relaxed);
    let _ = watch.join();
    (peak.load(Ordering::Relaxed).max(heap()).saturating_sub(before), took)
}

/// A giant brush (600 of the layer's pixels across each way from its middle, 150 of the page's)
/// back and forth over all of `area`, laid on `layer` batch by batch as a stroke lays it (its
/// picture made to reach over `area` first, as far as it may, as the editor makes it).
fn sweep(layer: &mut Raster, area: IRect, colour: Rgba) {
    layer.reach_toward(area);
    let mut s = StrokePaint::round(layer, colour, 1.0, PaintMode::Paint).also_within(area);
    let mut y = area.y0 as f32;
    while y < area.y1 as f32 + 400.0 {
        let mut x = area.x0 as f32;
        let mut dabs = Vec::new();
        while x < area.x1 as f32 + 400.0 {
            dabs.push(Dab::round(x, y, 600.0));
            x += 400.0;
        }
        let r = s.add_dabs(&dabs);
        s.apply_changed(layer, r);
        y += 400.0;
    }
}

#[test]
fn a_stroke_over_all_a_picture_may_reach_takes_no_more_than_the_caps_allow() {
    for (w, h) in [(1920u32, 1080u32), (4096, 4096)] {
        // the page and a quarter page round it (as far as strokes keep), in the pixels of a layer
        // scaled to a quarter about the page's middle
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        let page = raster::stroke_area(w, h);
        let at = |x: i32, c: f32| ((x as f32 - c) * 4.0 + c) as i32;
        let area = IRect::new(at(page.x0, cx), at(page.y0, cy), at(page.x1, cx), at(page.y1, cy));
        let mut layer = Raster::new(w, h);
        let cut = raster::cut_here();
        let (first, first_took) = heap_peak(|| sweep(&mut layer, area, Rgba::BLACK));
        let held = layer.painted_bytes();
        let reach = layer.reach();
        // the second, the first's picture kept as an undo step keeps it
        let kept = layer.clone();
        let (second, second_took) = heap_peak(|| sweep(&mut layer, area, Rgba::from_rgb_hex(0x1377eb)));
        println!(
            "{w} x {h}, a layer scaled to a quarter ({} x {} of its pixels asked for): the picture holds {} MiB \
             ({} x {} reached); a first stroke over all of it took {} MiB at most in {} ms, a second over it, the \
             first's picture kept, {} MiB in {} ms; refused {} times",
            area.width(),
            area.height(),
            held / MB,
            reach.width(),
            reach.height(),
            first / MB,
            first_took.as_millis(),
            second / MB,
            second_took.as_millis(),
            raster::cut_here() - cut
        );
        assert!(reach.width() <= MOST_REACH_SIDE && reach.height() <= MOST_REACH_SIDE, "{reach:?}");
        assert!(u64::from(reach.width()) * u64::from(reach.height()) <= MOST_REACH_PIXELS);
        assert!(held <= MOST_REACH_PIXELS * 4, "{} MiB", held / MB);
        assert!(held >= MOST_REACH_PIXELS * 4 * 3 / 4, "painted up to the caps: {} MiB", held / MB);
        assert!(raster::cut_here() > cut, "what lies past the caps is counted as left out");
        assert!(first <= MOST_HEAP && second <= MOST_HEAP, "{} and {} MiB", first / MB, second / MB);
        drop(kept);
    }
}
