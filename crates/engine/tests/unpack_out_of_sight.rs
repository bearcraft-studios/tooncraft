//! Pictures waiting to be unpacked as the app goes out of sight (playing lines up the frames
//! coming next) are unpacked when they are next shown, and so are those of the project opened
//! again: none stays clear, the canvas white until the app is started again.
//!
//! Its own test binary: the line of pictures waiting and the budget are the process's.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use tooncraft_engine::raster::{PackedSource, Raster};
use tooncraft_engine::texture::{Texture, encode};
use tooncraft_engine::unpack;

const SIDE: u16 = 512;
/// The pictures of the frames played next.
const COUNT: usize = 48;
/// The longest a frame waits for them all, well past what unpacking them takes.
const WITHIN: Duration = Duration::from_secs(20);

/// A file's picture, wholly painted grey `shade`.
fn packed(shade: u8) -> Raster {
    let px = [shade, shade, shade, 255].repeat(usize::from(SIDE) * usize::from(SIDE));
    let bytes = encode(&Texture { width: SIDE, height: SIDE, pixels: px }).unwrap();
    let source = PackedSource { bytes: Arc::new(bytes), at: (0, 0), area: (SIDE.into(), SIDE.into()) };
    Raster::packed(SIDE.into(), SIDE.into(), source)
}

/// Draws frames as the canvas does, each asking for `pictures`, until all show or [`WITHIN`]
/// passes; how many still stood clear, and the time it took.
fn clear_after_frames(pictures: &[Raster]) -> (usize, Duration) {
    let started = Instant::now();
    loop {
        unpack::next_frame();
        let clear = pictures.iter().filter(|r| unpack::ready_or_placeholder(r).is_placeholder()).count();
        if clear == 0 || started.elapsed() > WITHIN {
            return (clear, started.elapsed());
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

#[test]
fn pictures_waiting_as_the_app_goes_out_of_sight_show_when_it_comes_back_and_in_the_project_opened_again() {
    unpack::set_budget(1 << 30);
    for round in 0..3u8 {
        // (from the second round on: the project opened again, its pictures made anew, many where
        // the last ones were in memory)
        let pictures: Vec<Raster> = (0..COUNT).map(|k| packed(round * 60 + k as u8)).collect();
        // playing: the frames coming next lined up for the workers, and the app goes out of sight
        // at once, most of them still waiting
        unpack::unpack_next(pictures.iter().filter_map(Raster::packed_part).collect());
        unpack::let_go_all();
        // back in sight: the frames drawn ask for them
        let (clear, took) = clear_after_frames(&pictures);
        println!(
            "round {round}: {} of {COUNT} pictures shown {:.0} ms after the app came back",
            COUNT - clear,
            took.as_secs_f64() * 1000.0
        );
        assert_eq!(clear, 0, "round {round}: pictures left clear for good");
        let shade = round * 60 + 7;
        assert_eq!(pictures[7].pixel(3, 3), [shade, shade, shade, 255]);
        drop(pictures);
        unpack::let_go_all();
    }
}
