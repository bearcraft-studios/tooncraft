//! A video playing in a scene, as a tester's recording had it: which pictures the decoder is asked
//! for and in which order, whether each is there as its frame is drawn, and (by hand) how smoothly
//! it plays with a decoder that takes the time a phone's does.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tooncraft_engine::project::Project;
use tooncraft_engine::projfile::EditState;
use tooncraft_engine::raster::Raster;
use tooncraft_engine::video::FrameSource;

use crate::sound_api::SoundSamples;
use crate::video::{VideoDecoder, VideoFacts, VideoPicture};
use crate::{Session, gather_away};

const FPS: f64 = 24.0;
/// The pictures of the movie, and from one key picture to the next.
const PICTURES: u32 = 354;
const KEYS: u32 = 250;

/// How a decoder comes to a picture.
#[derive(Clone, Copy, Debug)]
enum Way {
    /// At once.
    Free,
    /// From the key picture before it each time, as the system's retriever does: so many ms to
    /// start and for each picture on the way.
    FromKey(f64, f64),
    /// On from the last one where it is a later one, else from the key picture: the same.
    ReadsOn(f64, f64),
}

/// A movie whose pictures carry their number (red and green), telling which were asked for.
struct Numbered {
    way: Way,
    asked: Mutex<Vec<u32>>,
    last: Mutex<Option<u32>>,
}

impl VideoDecoder for Numbered {
    fn probe(&self, _path: String) -> Option<VideoFacts> {
        Some(VideoFacts { width: 64, height: 36, fps: FPS, duration: f64::from(PICTURES) / FPS, has_sound: false })
    }

    fn picture(&self, _path: String, seconds: f64) -> Option<VideoPicture> {
        let n = (seconds * FPS).round() as u32;
        self.asked.lock().push(n);
        let last = self.last.lock().replace(n);
        let ms = match (self.way, last) {
            (Way::Free, _) => 0.0,
            (Way::ReadsOn(_, each), Some(l)) if l < n && n - l < KEYS => each * f64::from(n - l),
            (Way::FromKey(start, each) | Way::ReadsOn(start, each), _) => start + each * f64::from(n % KEYS + 1),
        };
        std::thread::sleep(Duration::from_secs_f64(ms / 1000.0));
        let pixels = [n as u8, (n >> 8) as u8, 0, 255].repeat(64 * 36);
        Some(VideoPicture { width: 64, height: 36, pixels, layout: Default::default() })
    }

    fn sound(&self, _path: String) -> Option<SoundSamples> {
        None
    }

    fn close(&self, _path: String) {
        *self.last.lock() = None;
    }
}

/// The video's own source, noting what the canvas's thread was given to show.
struct Watched {
    from: Arc<dyn FrameSource>,
    canvas: ThreadId,
    shown: Arc<AtomicU32>,
    waited: Arc<AtomicU32>,
}

/// Nothing shown yet.
const NONE: u32 = u32::MAX;

impl FrameSource for Watched {
    fn picture(&self, index: u32, wait: bool) -> Option<(Arc<Raster>, bool)> {
        let got = self.from.picture(index, wait);
        if std::thread::current().id() == self.canvas {
            if wait {
                self.waited.fetch_add(1, Ordering::SeqCst);
            }
            let [r, g, ..] = got.as_ref().map_or([255; 4], |(p, _)| p.pixel(0, 0));
            let number = if got.is_some() { u32::from(r) | u32::from(g) << 8 } else { NONE };
            self.shown.store(number, Ordering::SeqCst);
        }
        got
    }

    fn ready(&self, index: u32) -> Option<(Arc<Raster>, bool)> {
        self.from.ready(index)
    }
}

/// A session with the movie put into its scene, as Add Layer › Video leaves it.
struct Scene {
    s: Arc<Session>,
    decoder: Arc<Numbered>,
    shown: Arc<AtomicU32>,
    waited: Arc<AtomicU32>,
}

fn scene(name: &str, way: Way) -> Scene {
    let dir = std::env::temp_dir().join(format!("tooncraft-video-plays-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let movie = dir.join("movie.mp4");
    std::fs::write(&movie, b"movie").unwrap();
    let decoder = Arc::new(Numbered { way, asked: Mutex::default(), last: Mutex::default() });
    let s = Session::new();
    s.with(|st| st.editor.open(Project::new("scene", 640, 360, FPS as u32), &EditState::default()));
    s.set_video_decoder(decoder.clone(), dir.join("videos").to_string_lossy().into_owned());
    assert_eq!(s.import_video("movie.mp4".into(), movie.to_string_lossy().into_owned()), None);
    s.set_viewport(1080.0, 2400.0, 2.625, 0.0, 0.0, 0.0, 0.0);
    s.go_to_frame(1);
    let (shown, waited) = (Arc::new(AtomicU32::new(NONE)), Arc::new(AtomicU32::new(0)));
    s.with(|st| {
        let v = st.editor.project.videos.first_mut().unwrap();
        let from = v.source.clone().unwrap();
        let canvas = std::thread::current().id();
        v.source = Some(Arc::new(Watched { from, canvas, shown: shown.clone(), waited: waited.clone() }));
    });
    Scene { s, decoder, shown, waited }
}

impl Scene {
    fn draw(&self) {
        let _ = gather_away(&self.s.shared, 0.0, |_| true);
    }

    /// Draws until the decoder has nothing left to do and stays so (the thread drawing the frames
    /// coming next had its turn too).
    fn settle(&self) {
        let until = Instant::now() + Duration::from_secs(20);
        let mut still = 0;
        while still < 3 {
            assert!(Instant::now() < until, "the decoder never came to rest");
            still = if self.s.videos_busy() { 0 } else { still + 1 };
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn frame(&self) -> u32 {
        self.s.with(|st| st.editor.frame())
    }
}

/// Played a frame at a time, the decoder given the time it takes: it is asked for each picture
/// once, in the order they show, and each is there as its frame is drawn. (The thread drawing the
/// frames coming next asked for theirs, up to two seconds on, in place of those the canvas needed:
/// the decoder went back and forth, and pictures already past were decoded with the ones to come.)
#[test]
fn a_video_playing_has_each_picture_decoded_once_in_order_before_its_frame() {
    let v = scene("order", Way::Free);
    v.draw();
    v.settle();
    v.draw();
    assert_eq!(v.shown.load(Ordering::SeqCst), 0);
    v.s.with(|st| st.editor.play_pause(0.0));
    let mut late = Vec::new();
    for k in 1..=90u32 {
        v.s.with(|st| st.editor.tick(f64::from(k) / FPS + 0.001));
        v.draw();
        let (frame, shown) = (v.frame(), v.shown.load(Ordering::SeqCst));
        if shown != frame - 1 {
            late.push((frame, shown));
        }
        v.settle();
    }
    assert_eq!(v.frame(), 91);
    assert!(late.is_empty(), "frames that showed another picture: {late:?}");
    assert_eq!(v.waited.load(Ordering::SeqCst), 0, "the canvas decoded one itself");
    let asked = v.decoder.asked.lock().clone();
    assert!(asked.windows(2).all(|w| w[1] == w[0] + 1), "decoded out of order or again: {asked:?}");
}

/// The scene played for `seconds` as a phone does, its screen drawn 60 times a second: the pictures
/// shown a second, the longest one stood still (ms), and how many pictures the decoder was asked for.
fn played(name: &str, way: Way, seconds: f64) -> (f64, f64, usize) {
    let v = scene(name, way);
    v.draw();
    v.settle();
    v.draw();
    v.s.with(|st| st.editor.play_pause(0.0));
    let started = Instant::now();
    let (mut last, mut since) = (v.shown.load(Ordering::SeqCst), Instant::now());
    let (mut changes, mut longest) = (0u32, Duration::ZERO);
    while started.elapsed().as_secs_f64() < seconds {
        v.s.with(|st| st.editor.tick(started.elapsed().as_secs_f64()));
        v.draw();
        let shown = v.shown.load(Ordering::SeqCst);
        if shown != last {
            (last, changes) = (shown, changes + 1);
            longest = longest.max(since.elapsed());
            since = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    let asked = v.decoder.asked.lock().len();
    (f64::from(changes) / seconds, longest.max(since.elapsed()).as_secs_f64() * 1000.0, asked)
}

/// How smoothly the scene plays with a decoder starting from the key picture for each picture and
/// with one reading on. A measurement, run by hand: `cargo test -p tooncraft-core --lib
/// video_playback_tests -- --ignored --nocapture --test-threads=1`, the times a decoder takes (ms
/// to start, ms a picture) in `TC_VIDEO_COSTS` (such as "40,3").
#[test]
#[ignore = "a measurement, run by hand"]
fn how_smoothly_a_video_plays() {
    let costs = std::env::var("TC_VIDEO_COSTS").unwrap_or_else(|_| "40,3".into());
    let mut costs = costs.split(',').filter_map(|c| c.trim().parse::<f64>().ok());
    let (start, each) = (costs.next().unwrap_or(40.0), costs.next().unwrap_or(3.0));
    for (name, way) in [("key", Way::FromKey(start, each)), ("on", Way::ReadsOn(start, each))] {
        let (rate, longest, asked) = played(name, way, 14.0);
        println!("{way:?}: {rate:.1} pictures a second, one stood {longest:.0} ms at most, {asked} decoded");
    }
}
