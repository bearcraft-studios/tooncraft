//! Videos on the session: the system's decoder (an object each interface gives the session), the
//! pictures it decoded kept within a memory budget, a worker that decodes what the canvas asks for
//! (and, while playing, what comes next) so drawing never waits on it, and each video's picture
//! source bound to them.
//!
//! The decoder reads movie files from a folder the interface names: each video's movie is written
//! there once, named after its UUID, the first time a picture of it is wanted.
//!
//! Settings' Video Decoding Memory Usage bounds how many movies the decoder holds open at once
//! (the oldest used let go first, any left unused for two seconds let go) and how many bytes of
//! decoded pictures are kept.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use tooncraft_engine::raster::Raster;
use tooncraft_engine::video::{FrameSource, Video};

use crate::sound_api::SoundSamples;
use crate::video_planes::{PicturePlanes, upright};

/// What the system read of a movie: its picture's size, its frame rate, its length (seconds), and
/// whether it has sound.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct VideoFacts {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration: f64,
    pub has_sound: bool,
}

/// How the bytes of a picture the system decoded lie.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Enum)]
pub enum PictureLayout {
    /// Straight RGBA, row by row, upright.
    #[default]
    Rgba,
    /// As the decoder has them: brightness and colour in planes of their own.
    Planes { planes: PicturePlanes },
}

/// A picture the system decoded: its size and its bytes, as `layout` says.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct VideoPicture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub layout: PictureLayout,
}

/// The system's movie decoder, which each interface gives the session. Every call may come from
/// any thread, one at a time.
#[uniffi::export(with_foreign)]
pub trait VideoDecoder: Send + Sync {
    /// What the movie at `path` is (none when it isn't one the system reads).
    fn probe(&self, path: String) -> Option<VideoFacts>;
    /// The picture showing `seconds` into the movie at `path`, at its own size. Asked for one after
    /// the other while a video plays: a decoder that can reads on from the last.
    fn picture(&self, path: String, seconds: f64) -> Option<VideoPicture>;
    /// The movie's sound, as 16-bit samples at its own rate and channels.
    fn sound(&self, path: String) -> Option<SoundSamples>;
    /// Lets go of the movie at `path` and all it holds for it (it may be asked for again).
    fn close(&self, path: String);
}

/// How many bytes of decoded pictures are kept, by default.
pub const DEFAULT_BUDGET: usize = 512 << 20;

/// The ending a movie written for the decoder gets.
pub(crate) const MOVIE: &str = "mov";

/// What a level of Settings' Video Decoding Memory Usage allows: how many movies are held open
/// at once (each counting as one, or as [`LARGE_WEIGHT_LOW_MEMORY`] for a large one on a device
/// short of memory) and how many bytes of decoded pictures are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodingMemory {
    pub movies: u32,
    pub bytes: usize,
}

/// The levels, Low, Medium and High.
pub const DECODING_MEMORY: [DecodingMemory; 3] = [
    DecodingMemory { movies: 2, bytes: 256 << 20 },
    DecodingMemory { movies: 5, bytes: DEFAULT_BUDGET },
    DecodingMemory { movies: 8, bytes: 1 << 30 },
];

/// The level a new install starts on: Medium.
pub const DEFAULT_DECODING_MEMORY: u32 = 1;

/// Level `level` (0 Low, 1 Medium, 2 High; anything else Medium).
pub fn decoding_memory(level: u32) -> DecodingMemory {
    let i = if (level as usize) < DECODING_MEMORY.len() { level } else { DEFAULT_DECODING_MEMORY };
    DECODING_MEMORY.get(i as usize).copied().unwrap_or(DecodingMemory { movies: 5, bytes: DEFAULT_BUDGET })
}

/// A movie wider or taller than this is large.
pub const LARGE_SIDE: u32 = 2000;
/// A device with less memory free than this when the app starts is short of it.
pub const LOW_MEMORY: u64 = 2_000_000_000;
/// What a large movie counts as on a device short of memory.
pub const LARGE_WEIGHT_LOW_MEMORY: u32 = 2;
/// A movie no picture was decoded from for this long is let go.
pub const IDLE_CLOSE: Duration = Duration::from_secs(2);

/// The movies the decoder holds open, the oldest used first.
#[derive(Debug)]
struct Slots {
    open: Vec<(String, u32, Instant)>,
    movies: u32,
    low_memory: bool,
}

impl Default for Slots {
    fn default() -> Slots {
        Slots { open: Vec::new(), movies: decoding_memory(DEFAULT_DECODING_MEMORY).movies, low_memory: false }
    }
}

impl Slots {
    /// What movie `path` counts as (`large`: wider or taller than [`LARGE_SIDE`]).
    fn weight(&self, large: bool) -> u32 {
        if large && self.low_memory { LARGE_WEIGHT_LOW_MEMORY } else { 1 }
    }

    fn used(&self) -> u32 {
        self.open.iter().map(|(_, w, _)| *w).sum()
    }

    /// Movie `path` used at `now`, held open: the movies to let go of to make room for it, the
    /// oldest used first (a movie larger than all the room there is still opens, alone).
    fn take(&mut self, path: &str, large: bool, now: Instant) -> Vec<String> {
        if let Some(i) = self.open.iter().position(|(p, _, _)| p == path) {
            let entry = self.open.remove(i);
            self.open.push((entry.0, entry.1, now));
            return Vec::new();
        }
        let weight = self.weight(large);
        let mut gone = Vec::new();
        while !self.open.is_empty() && self.used() + weight > self.movies {
            gone.push(self.open.remove(0).0);
        }
        self.open.push((path.to_owned(), weight, now));
        gone
    }

    /// Movie `path`, if held open, used at `now`.
    fn touch(&mut self, path: &str, now: Instant) {
        if let Some(e) = self.open.iter_mut().find(|(p, _, _)| p == path) {
            e.2 = now;
        }
    }

    /// The movies over the room there is now (after the level changed), the oldest used first.
    fn shrink(&mut self) -> Vec<String> {
        let mut gone = Vec::new();
        while self.open.len() > 1 && self.used() > self.movies {
            gone.push(self.open.remove(0).0);
        }
        gone
    }

    /// The movies not used since [`IDLE_CLOSE`] before `now`, let go of.
    fn idle(&mut self, now: Instant) -> Vec<String> {
        let (idle, kept): (Vec<_>, Vec<_>) =
            self.open.drain(..).partition(|(_, _, used)| now.saturating_duration_since(*used) >= IDLE_CLOSE);
        self.open = kept;
        idle.into_iter().map(|(p, _, _)| p).collect()
    }
}
/// How many pictures past the current one are decoded ahead, at least (a fifth of a second of a
/// movie with more of them: see [`ahead_of`]), as far as the pictures kept have room.
pub const AHEAD: u32 = 6;
/// The most decoded ahead, whatever rate the movie names.
const AHEAD_MOST: u32 = 24;
/// A picture ahead the decoder gave nothing for is asked for again this long after.
const FAILED_AGAIN: Duration = Duration::from_secs(5);

/// How many pictures ahead are decoded of a movie of `fps` pictures a second.
fn ahead_of(fps: f64) -> u32 {
    ((fps / 5.0).ceil().clamp(0.0, f64::from(AHEAD_MOST)) as u32).max(AHEAD)
}

/// A picture to decode: which movie, which picture, at what time.
#[derive(Clone, Debug, PartialEq)]
struct Job {
    key: String,
    index: u32,
    seconds: f64,
    bytes: Arc<Vec<u8>>,
    /// The movie is wider or taller than [`LARGE_SIDE`].
    large: bool,
    /// How many pictures past the one shown it is.
    ahead: u32,
}

/// The pictures kept, oldest used first.
#[derive(Default)]
struct Kept {
    pictures: HashMap<(String, u32), Arc<Raster>>,
    order: VecDeque<(String, u32)>,
    bytes: usize,
}

impl Kept {
    fn get(&mut self, key: &(String, u32)) -> Option<Arc<Raster>> {
        let p = self.pictures.get(key)?.clone();
        if let Some(i) = self.order.iter().position(|k| k == key) {
            self.order.remove(i);
        }
        self.order.push_back(key.clone());
        Some(p)
    }

    fn put(&mut self, key: (String, u32), picture: Arc<Raster>, budget: usize) {
        let size = picture_bytes(&picture);
        if let Some(old) = self.pictures.insert(key.clone(), picture) {
            self.bytes = self.bytes.saturating_sub(picture_bytes(&old));
            self.order.retain(|k| *k != key);
        }
        self.bytes += size;
        self.order.push_back(key);
        self.shrink(budget);
    }

    /// Every picture let go of; the bytes they took.
    fn clear(&mut self) -> usize {
        self.pictures.clear();
        self.order.clear();
        std::mem::take(&mut self.bytes)
    }

    /// The oldest used pictures let go of until what is kept is within `budget`.
    fn shrink(&mut self, budget: usize) {
        while self.bytes > budget && self.order.len() > 1 {
            let Some(old) = self.order.pop_front() else { break };
            if let Some(p) = self.pictures.remove(&old) {
                self.bytes = self.bytes.saturating_sub(picture_bytes(&p));
            }
        }
    }

    /// The picture of movie `key` nearest before `index` that is kept (what shows while the one
    /// wanted is decoded).
    fn nearest(&self, key: &str, index: u32) -> Option<Arc<Raster>> {
        self.pictures
            .iter()
            .filter(|((k, i), _)| k == key && *i <= index)
            .max_by_key(|((_, i), _)| *i)
            .or_else(|| self.pictures.iter().filter(|((k, _), _)| k == key).min_by_key(|((_, i), _)| *i))
            .map(|(_, p)| p.clone())
    }
}

fn picture_bytes(r: &Raster) -> usize {
    r.width() as usize * r.height() as usize * 4
}

/// The decoder, the pictures kept and the worker's queue, shared by every video's source.
pub struct VideoDeck {
    decoder: Mutex<Option<Arc<dyn VideoDecoder>>>,
    folder: Mutex<Option<PathBuf>>,
    kept: Mutex<Kept>,
    budget: Mutex<usize>,
    /// The most the device's free memory leaves for them, whatever the budget (see
    /// [`VideoDeck::set_fit`]).
    fit: Mutex<usize>,
    slots: Mutex<Slots>,
    queue: Mutex<VecDeque<Job>>,
    /// Movies written to the folder (by key).
    written: Mutex<HashMap<String, PathBuf>>,
    /// Held while a movie is written to the folder: one at a time.
    writing: Mutex<()>,
    work: Condvar,
    /// Told whenever a picture the canvas waited for is ready.
    ready: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    started: Mutex<bool>,
    /// The movies whose pictures the decoder couldn't give, told in the log (once each).
    told: Mutex<HashSet<String>>,
    /// The movies the decoder has given a picture of.
    gave: Mutex<HashSet<String>>,
    /// The picture of each movie the canvas last showed another in place of: told of as it comes.
    missed: Mutex<HashMap<String, u32>>,
    /// The pictures the decoder gave nothing for, and when.
    failed: Mutex<HashMap<(String, u32), Instant>>,
}

impl std::fmt::Debug for VideoDeck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoDeck").finish_non_exhaustive()
    }
}

impl Default for VideoDeck {
    fn default() -> VideoDeck {
        VideoDeck {
            decoder: Mutex::new(None),
            folder: Mutex::new(None),
            kept: Mutex::new(Kept::default()),
            budget: Mutex::new(DEFAULT_BUDGET),
            fit: Mutex::new(usize::MAX),
            slots: Mutex::new(Slots::default()),
            queue: Mutex::new(VecDeque::new()),
            written: Mutex::new(HashMap::new()),
            writing: Mutex::new(()),
            work: Condvar::new(),
            ready: Mutex::new(None),
            started: Mutex::new(false),
            told: Mutex::new(HashSet::new()),
            gave: Mutex::new(HashSet::new()),
            missed: Mutex::new(HashMap::new()),
            failed: Mutex::new(HashMap::new()),
        }
    }
}

impl VideoDeck {
    pub fn new() -> Arc<VideoDeck> {
        Arc::new(VideoDeck::default())
    }

    /// The system's decoder, and the folder its movies are written to.
    pub fn set_decoder(&self, decoder: Arc<dyn VideoDecoder>, folder: PathBuf) {
        *self.decoder.lock() = Some(decoder);
        *self.folder.lock() = Some(folder);
    }

    pub fn has_decoder(&self) -> bool {
        self.decoder.lock().is_some()
    }

    pub fn decoder(&self) -> Option<Arc<dyn VideoDecoder>> {
        self.decoder.lock().clone()
    }

    /// What is told when a picture the canvas waits for (it showed another in its place) is ready;
    /// those decoded ahead of it come untold: the frame that shows them finds them.
    pub fn on_ready(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.ready.lock() = Some(Box::new(f));
    }

    /// How many bytes of pictures are kept at most.
    pub fn set_budget(&self, bytes: usize) {
        *self.budget.lock() = bytes.max(1);
    }

    /// Settings' Video Decoding Memory Usage: how many movies are held open at once and how many
    /// bytes of pictures are kept (what is over either let go of now).
    pub fn set_memory(&self, memory: DecodingMemory) {
        self.set_budget(memory.bytes);
        {
            let most = self.kept_most();
            self.kept.lock().shrink(most);
        }
        let gone = {
            let mut slots = self.slots.lock();
            slots.movies = memory.movies.max(1);
            slots.shrink()
        };
        self.close_all(gone);
    }

    /// However many bytes of pictures the setting allows, no more than `bytes` are kept from now
    /// on (what the device's free memory leaves for them; what is over is let go of now).
    pub fn set_fit(&self, bytes: usize) {
        *self.fit.lock() = bytes.max(1);
        let most = self.kept_most();
        self.kept.lock().shrink(most);
    }

    /// The bytes of pictures kept at most: the setting's, within what the device leaves for them.
    pub fn kept_most(&self) -> usize {
        (*self.budget.lock()).min(*self.fit.lock())
    }

    /// Lets go of the decoded pictures kept (the system short of memory): those wanted again are
    /// decoded again. The bytes let go of.
    pub fn let_go_of_pictures(&self) -> usize {
        self.kept.lock().clear()
    }

    /// The bytes of decoded pictures kept.
    pub fn kept_bytes(&self) -> usize {
        self.kept.lock().bytes
    }

    /// How many movies may be held open at once and how many bytes of pictures kept.
    pub fn memory(&self) -> (u32, usize) {
        (self.slots.lock().movies, *self.budget.lock())
    }

    /// Whether the device was short of memory (under [`LOW_MEMORY`] free) when the app started.
    pub fn set_low_memory(&self, low: bool) {
        self.slots.lock().low_memory = low;
    }

    /// The movies held open now, the oldest used first.
    pub fn open_movies(&self) -> Vec<String> {
        self.slots.lock().open.iter().map(|(p, _, _)| p.clone()).collect()
    }

    fn close_all(&self, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        let Some(decoder) = self.decoder() else { return };
        for p in paths {
            decoder.close(p);
        }
    }

    /// Lets go of the movies no picture was decoded from for [`IDLE_CLOSE`] before `now`.
    fn close_idle(&self, now: Instant) {
        let gone = self.slots.lock().idle(now);
        self.close_all(gone);
    }

    /// Whether pictures are waiting to be decoded.
    pub fn busy(&self) -> bool {
        !self.queue.lock().is_empty()
    }

    /// The movies written to the folder for videos `keys` that are there now.
    pub fn cached(&self, keys: &[String]) -> Vec<PathBuf> {
        let Some(folder) = self.folder.lock().clone() else { return Vec::new() };
        keys.iter().map(|k| folder.join(format!("{k}.mov"))).filter(|p| p.is_file()).collect()
    }

    /// Lets go of the movies written to the folder for videos `keys`: closed in the decoder and
    /// deleted (written again when next wanted). The bytes their files held.
    pub fn clear_cached(&self, keys: &[String]) -> u64 {
        let Some(folder) = self.folder.lock().clone() else { return 0 };
        let mut freed = 0;
        for key in keys {
            let path = folder.join(format!("{key}.mov"));
            let text = path_text(&path);
            self.written.lock().remove(key);
            let open = {
                let mut slots = self.slots.lock();
                let before = slots.open.len();
                slots.open.retain(|(p, _, _)| *p != text);
                slots.open.len() != before
            };
            if open {
                self.close_all(vec![text]);
            }
            for file in [path, folder.join(format!("{key}.part"))] {
                let len = std::fs::metadata(&file).map_or(0, |m| m.len());
                if std::fs::remove_file(&file).is_ok() {
                    freed += len;
                }
            }
        }
        freed
    }

    /// The movie's file in the folder, written now if it isn't there yet.
    fn movie_path(&self, key: &str, bytes: &[u8]) -> Option<PathBuf> {
        self.written_path(key, MOVIE, bytes)
    }

    /// [`VideoDeck::movie_path`], the file's name ending in `ending` (the system's decoder may go by
    /// it).
    fn written_path(&self, key: &str, ending: &str, bytes: &[u8]) -> Option<PathBuf> {
        // (there still: the system clears an app's cache as it likes, most of all while it is away)
        let there = |p: &PathBuf| std::fs::metadata(p).is_ok_and(|m| m.len() == bytes.len() as u64);
        let known = || self.written.lock().get(key).cloned();
        if let Some(p) = known().filter(there) {
            return Some(p);
        }
        // its pictures and its sound ask for it at once, from two threads: the second waits for the
        // first's file, never writing over it (or taking away its part) while it is written
        let _writing = self.writing.lock();
        if let Some(p) = known() {
            if there(&p) {
                return Some(p);
            }
            log::warn!("a movie's file in the app's cache was gone: written again");
        }
        let folder = self.folder.lock().clone()?;
        let path = folder.join(format!("{key}.{ending}"));
        if !there(&path) {
            std::fs::create_dir_all(&folder).ok()?;
            // (a disk too full for it leaves no part of it behind)
            crate::write_beside(&folder.join(format!("{key}.part")), &path, bytes).ok()?;
        }
        self.written.lock().insert(key.to_owned(), path.clone());
        Some(path)
    }

    /// Tells the log, once for movie `key`, why its picture `job` (none: any) shows nothing.
    fn tell_once(&self, key: &str, why: &str) {
        if self.told.lock().insert(key.to_owned()) {
            log::warn!("a video's picture shows nothing: {why} (told once a movie)");
        }
    }

    /// Decodes a picture now (on this thread) and keeps it.
    fn decode(&self, job: &Job) -> Option<Arc<Raster>> {
        let decoder = self.decoder()?;
        let Some(path) = self.movie_path(&job.key, &job.bytes) else {
            self.tell_once(&job.key, "its movie couldn't be written where the system's decoder reads it");
            return None;
        };
        let path = path_text(&path);
        let gone = self.slots.lock().take(&path, job.large, Instant::now());
        self.close_all(gone);
        let mut picture = decoder.picture(path.clone(), job.seconds);
        // a movie that gave pictures and gives none now: the system took its decoder back (the app
        // away, its media service started again), and one held open never gives another
        if picture.is_none() && self.gave.lock().contains(&job.key) {
            decoder.close(path.clone());
            picture = decoder.picture(path.clone(), job.seconds);
            if picture.is_some() {
                log::info!("a movie's decoder gave no picture: opened again, it does");
            }
        }
        // the time it was last used is when it was done with
        self.slots.lock().touch(&path, Instant::now());
        let Some(picture) = picture else {
            let why = format!("the system's decoder gave no picture {:.3} s into the movie", job.seconds);
            self.tell_once(&job.key, &why);
            return None;
        };
        let Some(raster) = raster_of(&picture).map(Arc::new) else {
            let why = format!(
                "the system's decoder gave a picture of {} × {} pixels in {} bytes ({:?})",
                picture.width,
                picture.height,
                picture.pixels.len(),
                picture.layout
            );
            self.tell_once(&job.key, &why);
            return None;
        };
        self.gave.lock().insert(job.key.clone());
        let budget = self.kept_most();
        self.kept.lock().put((job.key.clone(), job.index), raster.clone(), budget);
        Some(raster)
    }

    /// The sound of a movie, or of a sound file of another `ending`, decoded now (on this thread).
    pub fn sound_of(&self, key: &str, ending: &str, bytes: &[u8]) -> Option<SoundSamples> {
        let decoder = self.decoder()?;
        let path = self.written_path(key, ending, bytes)?;
        let sound = decoder.sound(path_text(&path));
        if ending != MOVIE {
            // (read once: nothing asks for its file again, as a movie's pictures do)
            self.written.lock().remove(key);
            let _ = std::fs::remove_file(&path);
        }
        sound
    }

    /// Asks for picture `index` of a movie, which the canvas shows, to be decoded where it isn't
    /// there (`missed`: another shows in its place), then those after it (see
    /// [`Source::ahead`], up to `last`), in the order they show: a decoder that reads on from its
    /// last picture never goes back. What was asked of that movie behind it or further on is
    /// dropped, but for one the canvas misses elsewhere (another layer showing the same movie) while
    /// this one is there. The pictures shown come before any ahead, whichever movie's.
    fn ask(self: &Arc<Self>, source: &Source, index: u32, missed: bool) {
        let last = index.saturating_add(source.ahead()).min(source.last.max(index));
        if missed {
            self.missed.lock().insert(source.key.clone(), index);
        }
        let any = {
            let mut q = self.queue.lock();
            q.retain(|j| j.key != source.key || (!missed && j.ahead == 0 && !(index..=last).contains(&j.index)));
            let kept = self.kept.lock();
            let failed = self.failed.lock();
            for i in index..=last {
                let k = (source.key.clone(), i);
                let gave_nothing = || i > index && failed.get(&k).is_some_and(|at| at.elapsed() < FAILED_AGAIN);
                if !kept.pictures.contains_key(&k) && !gave_nothing() {
                    q.push_back(Job { ahead: i - index, ..source.job(i) });
                }
            }
            q.make_contiguous().sort_by_key(|j| j.ahead);
            !q.is_empty()
        };
        if any {
            self.start();
            self.work.notify_one();
        }
    }

    /// The worker, started on the first picture asked for.
    fn start(self: &Arc<Self>) {
        let mut started = self.started.lock();
        if *started {
            return;
        }
        *started = true;
        let deck: Weak<VideoDeck> = Arc::downgrade(self);
        let spawned = std::thread::Builder::new().name("video".into()).spawn(move || {
            loop {
                let Some(d) = deck.upgrade() else { return };
                let job = {
                    let mut q = d.queue.lock();
                    while q.is_empty() {
                        d.work.wait_for(&mut q, std::time::Duration::from_secs(1));
                        if q.is_empty() {
                            // movies left unused are let go of
                            parking_lot::MutexGuard::unlocked(&mut q, || d.close_idle(Instant::now()));
                            if Arc::strong_count(&d) <= 1 {
                                return;
                            }
                        }
                    }
                    q.front().cloned()
                };
                let Some(job) = job else { continue };
                let had = d.kept.lock().pictures.contains_key(&(job.key.clone(), job.index));
                // (a decoder that falls over gave nothing: the thread goes on for the next)
                let got = had
                    || std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.decode(&job).is_some()))
                        .unwrap_or_else(|_| {
                            d.tell_once(&job.key, "the system's decoder fell over");
                            false
                        });
                d.queue.lock().retain(|j| !(j.key == job.key && j.index == job.index));
                d.close_idle(Instant::now());
                d.came(&job, got);
                // (told of one ahead too, the whole frame was made again for each picture decoded)
                if got
                    && d.was_missed(&job)
                    && let Some(f) = d.ready.lock().as_ref()
                {
                    f();
                }
            }
        });
        if spawned.is_err() {
            *started = false;
        }
    }

    /// Picture `job` came from the decoder (`got`), or didn't.
    fn came(&self, job: &Job, got: bool) {
        let mut failed = self.failed.lock();
        let k = (job.key.clone(), job.index);
        if got {
            failed.remove(&k);
        } else {
            failed.retain(|_, at| at.elapsed() < FAILED_AGAIN);
            failed.insert(k, Instant::now());
        }
    }

    /// Whether the canvas showed another picture in place of `job`'s (asked once).
    fn was_missed(&self, job: &Job) -> bool {
        let mut missed = self.missed.lock();
        let was = missed.get(&job.key) == Some(&job.index);
        if was {
            missed.remove(&job.key);
        }
        was
    }

    /// The source of a video's pictures, bound to this deck.
    pub fn source(self: &Arc<Self>, key: &str, video: &Video) -> Arc<dyn FrameSource> {
        Arc::new(Source {
            deck: self.clone(),
            key: key.to_owned(),
            fps: f64::from(video.fps),
            last: video.frames().saturating_sub(1),
            bytes: video.bytes.clone(),
            large: video.width > LARGE_SIDE || video.height > LARGE_SIDE,
            size: (video.width as usize).saturating_mul(video.height as usize).saturating_mul(4).max(1),
        })
    }

    /// Drops what was asked for but not decoded yet (the frame moved on).
    pub fn forget_asked(&self) {
        self.queue.lock().clear();
    }
}

fn path_text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// A decoded picture as a layer's picture (premultiplied); none when its size and its pixels
/// don't agree.
pub fn raster_of(p: &VideoPicture) -> Option<Raster> {
    if let PictureLayout::Planes { .. } = p.layout {
        let (w, h, px) = upright(p)?;
        let mut r = Raster::new(w, h);
        r.paste(0, 0, w, h, &px);
        return Some(r);
    }
    let (w, h) = (p.width, p.height);
    if w == 0 || h == 0 || p.pixels.len() != w as usize * h as usize * 4 {
        return None;
    }
    let mut r = Raster::new(w, h);
    if p.pixels.as_chunks::<4>().0.iter().all(|c| c[3] == 255) {
        r.paste(0, 0, w, h, &p.pixels);
        return Some(r);
    }
    let mut px = p.pixels.clone();
    for c in px.as_chunks_mut::<4>().0 {
        let a = u16::from(c[3]);
        if a < 255 {
            for v in &mut c[..3] {
                *v = ((u16::from(*v) * a + 127) / 255) as u8;
            }
        }
    }
    r.paste(0, 0, w, h, &px);
    Some(r)
}

/// One video's pictures, through the deck.
struct Source {
    deck: Arc<VideoDeck>,
    key: String,
    fps: f64,
    /// Its last picture.
    last: u32,
    bytes: Arc<Vec<u8>>,
    /// It is wider or taller than [`LARGE_SIDE`].
    large: bool,
    /// The bytes one of its pictures takes, kept.
    size: usize,
}

impl Source {
    /// How many pictures past the one shown are decoded ahead: [`ahead_of`] its rate, but no more
    /// than the pictures kept have room for beside the one shown and the one before it (each movie
    /// open taking its share). Past that each picture decoded put out one not shown yet, and all of
    /// them were decoded again and again.
    fn ahead(&self) -> u32 {
        let movies = self.deck.slots.lock().open.len().max(1);
        let room = (self.deck.kept_most() / self.size / movies).saturating_sub(2);
        ahead_of(self.fps).min(u32::try_from(room).unwrap_or(u32::MAX))
    }

    /// Picture `index` to decode: at the time it starts (the decoders take the one showing there).
    fn job(&self, index: u32) -> Job {
        Job {
            key: self.key.clone(),
            index,
            seconds: f64::from(index) / self.fps.max(1e-3),
            bytes: self.bytes.clone(),
            large: self.large,
            ahead: 0,
        }
    }
}

impl FrameSource for Source {
    fn picture(&self, index: u32, wait: bool) -> Option<(Arc<Raster>, bool)> {
        let there = self.deck.kept.lock().get(&(self.key.clone(), index));
        if wait {
            return there.or_else(|| self.deck.decode(&self.job(index))).map(|p| (p, true));
        }
        // (one that is there too: asked only once a picture was missing, those ahead were used up
        // before the next was decoded, and every seventh stood still until it was)
        self.deck.ask(self, index, there.is_none());
        match there {
            Some(p) => Some((p, true)),
            // (looked for again: it may have come just before it was asked for, and is told of no
            // more then)
            None => self.ready(index),
        }
    }

    fn ready(&self, index: u32) -> Option<(Arc<Raster>, bool)> {
        let kept = self.deck.kept.lock();
        match kept.pictures.get(&(self.key.clone(), index)) {
            Some(p) => Some((p.clone(), true)),
            None => kept.nearest(&self.key, index).map(|p| (p, false)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    fn picture(width: u32, height: u32, pixels: Vec<u8>) -> VideoPicture {
        VideoPicture { width, height, pixels, layout: PictureLayout::Rgba }
    }

    /// Pictures of one colour each (red = the hundredths of a second they show at), counting the
    /// pictures decoded.
    #[derive(Default)]
    struct Counting {
        decoded: AtomicU32,
        closed: Mutex<Vec<String>>,
        /// When the pictures asked for show (seconds), in turn.
        asked: Mutex<Vec<f64>>,
        /// The first picture (at 25 a second) it gives nothing for (0: none).
        none_from: AtomicU32,
    }

    impl VideoDecoder for Counting {
        fn probe(&self, _path: String) -> Option<VideoFacts> {
            Some(VideoFacts { width: 4, height: 2, fps: 25.0, duration: 2.0, has_sound: false })
        }

        fn picture(&self, _path: String, seconds: f64) -> Option<VideoPicture> {
            self.decoded.fetch_add(1, Ordering::SeqCst);
            self.asked.lock().push(seconds);
            let none_from = self.none_from.load(Ordering::SeqCst);
            if none_from > 0 && seconds * 25.0 > f64::from(none_from) - 0.5 {
                return None;
            }
            let red = (seconds * 100.0).round().min(255.0) as u8;
            Some(picture(4, 2, [red, 0, 0, 255].repeat(8)))
        }

        fn sound(&self, _path: String) -> Option<SoundSamples> {
            None
        }

        fn close(&self, path: String) {
            self.closed.lock().push(path);
        }
    }

    fn deck(dir: &str) -> (Arc<VideoDeck>, Arc<Counting>) {
        let d = VideoDeck::new();
        let c = Arc::new(Counting::default());
        let folder = std::env::temp_dir().join(format!("tooncraft-deck-{dir}-{}", std::process::id()));
        // (an earlier run under the same process number may have left movies there)
        let _ = std::fs::remove_dir_all(&folder);
        d.set_decoder(c.clone(), folder);
        (d, c)
    }

    fn video() -> Video {
        Video::new(1, "v", Arc::new(b"movie".to_vec()), (4, 2), 25.0, 2.0)
    }

    #[test]
    fn a_picture_waited_for_is_decoded_at_its_time_and_kept() {
        let (d, c) = deck("wait");
        let v = video();
        let source = d.source("VID", &v);
        // picture 10 starts 0.4 s in
        let (p, exact) = source.picture(10, true).unwrap();
        assert!(exact);
        assert_eq!(p.pixel(0, 0), [40, 0, 0, 255]);
        // kept: asked again, not decoded again
        assert_eq!(source.picture(10, true).unwrap().0.pixel(3, 1)[0], 40);
        assert_eq!(c.decoded.load(Ordering::SeqCst), 1);
        // the movie written once where the decoder reads it
        let path = d.written.lock().get("VID").cloned().unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"movie");
    }

    #[test]
    fn a_movie_its_pictures_and_its_sound_ask_for_at_once_is_written_once_whole() {
        let (d, _) = deck("at-once");
        let movie = vec![7u8; 4 << 20];
        for round in 0..8 {
            let key = format!("VID{round}");
            let paths: Vec<Option<PathBuf>> = std::thread::scope(|s| {
                let asks: Vec<_> = (0..4).map(|_| s.spawn(|| d.movie_path(&key, &movie))).collect();
                asks.into_iter().map(|a| a.join().unwrap()).collect()
            });
            // every ask has it, whole, and nothing of a write is left beside it
            let path = paths[0].clone().unwrap();
            assert!(paths.iter().all(|p| p.as_ref() == Some(&path)), "{paths:?}");
            assert_eq!(std::fs::read(&path).unwrap().len(), movie.len());
            assert!(!path.with_extension("part").exists());
        }
    }

    #[test]
    fn the_pictures_kept_are_let_go_of_when_memory_is_short_and_decoded_again_when_wanted() {
        let mut kept = Kept::default();
        for i in 0..3 {
            kept.put(("VID".into(), i), Arc::new(Raster::new(100, 50)), DEFAULT_BUDGET);
        }
        assert_eq!(kept.bytes, 3 * 100 * 50 * 4);
        assert_eq!(kept.clear(), 60_000);
        assert_eq!((kept.bytes, kept.pictures.len(), kept.order.len()), (0, 0, 0));
        // the deck's: whatever it kept goes, and a picture asked for again is decoded again
        let (d, c) = deck("trim");
        let v = video();
        let source = d.source("VID", &v);
        assert!(source.picture(10, true).is_some());
        assert!(d.kept_bytes() >= 32);
        assert!(d.let_go_of_pictures() >= 32);
        let decoded = c.decoded.load(Ordering::SeqCst);
        d.let_go_of_pictures();
        assert_eq!(source.picture(10, true).unwrap().0.pixel(0, 0), [40, 0, 0, 255]);
        assert!(c.decoded.load(Ordering::SeqCst) > decoded);
    }

    #[test]
    fn a_projects_cached_movies_are_listed_and_let_go_then_written_again() {
        let (d, c) = deck("cache");
        let v = video();
        let source = d.source("VID", &v);
        assert!(d.cached(&["VID".into()]).is_empty(), "nothing written yet");
        assert!(source.picture(0, true).is_some());
        let cached = d.cached(&["VID".into(), "OTHER".into()]);
        assert_eq!(cached.len(), 1);
        assert_eq!(std::fs::read(&cached[0]).unwrap(), b"movie");
        // let go: closed in the decoder, deleted, its bytes told
        assert_eq!(d.clear_cached(&["VID".into()]), 5);
        assert!(!cached[0].exists());
        assert!(c.closed.lock().iter().any(|p| p.ends_with("VID.mov")));
        assert!(d.cached(&["VID".into()]).is_empty());
        assert_eq!(d.clear_cached(&["VID".into()]), 0, "nothing more");
        // wanted again: written again
        assert!(source.picture(30, true).is_some());
        assert_eq!(d.cached(&["VID".into()]).len(), 1);
    }

    #[test]
    fn a_picture_not_ready_is_asked_for_first_then_the_next_six() {
        let (d, _) = deck("ask");
        let v = video();
        let source = d.source("VID", &v);
        assert!(source.picture(0, true).is_some());
        // picture 20 not ready: picture 0 shows meanwhile, marked as not the one wanted
        let (p, exact) = source.picture(20, false).unwrap();
        assert!(!exact);
        assert_eq!(p.pixel(0, 0)[0], 0);
        // the worker decodes them; picture 20 and those after it are kept
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while d.busy() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(!d.busy());
        for i in 20..=26 {
            assert!(d.kept.lock().pictures.contains_key(&("VID".to_owned(), i)), "{i}");
        }
        assert!(!d.kept.lock().pictures.contains_key(&("VID".to_owned(), 27)));
        assert_eq!(source.picture(20, false).unwrap(), (source.picture(20, true).unwrap().0, true));
    }

    #[test]
    fn asking_further_on_drops_what_was_asked_behind() {
        let d = VideoDeck::new();
        let v = video();
        let source = source_of(&d, &v);
        // no worker: the queue is only filled
        *d.started.lock() = true;
        d.ask(&source, 5, true);
        let asked: Vec<u32> = d.queue.lock().iter().map(|j| j.index).collect();
        assert_eq!(asked, [5, 6, 7, 8, 9, 10, 11]);
        d.ask(&source, 30, true);
        let asked: Vec<u32> = d.queue.lock().iter().map(|j| j.index).collect();
        assert_eq!(asked, [30, 31, 32, 33, 34, 35, 36]);
        // near the end: up to the last picture
        d.ask(&source, 47, true);
        let asked: Vec<u32> = d.queue.lock().iter().map(|j| j.index).collect();
        assert_eq!(asked, [47, 48, 49]);
        assert!((d.queue.lock().front().unwrap().seconds - 1.88).abs() < 1e-9);
    }

    /// Video `v` of the deck `d`, named "VID", as [`VideoDeck::source`] makes it.
    fn source_of(d: &Arc<VideoDeck>, v: &Video) -> Source {
        let (fps, last) = (f64::from(v.fps), v.frames() - 1);
        Source { deck: d.clone(), key: "VID".into(), fps, last, bytes: v.bytes.clone(), large: false, size: 32 }
    }

    /// Waits until nothing is left to decode.
    fn all_decoded(d: &VideoDeck) {
        let until = Instant::now() + Duration::from_secs(20);
        while d.busy() {
            assert!(Instant::now() < until, "the decoder never came to rest");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Played one picture after the other, the decoder given the time it takes: every picture is
    /// there when it shows. (Those ahead were asked for only once one was missing: the seventh,
    /// the fourteenth and so on stood still.)
    #[test]
    fn played_on_every_picture_is_there_when_it_shows() {
        let (d, c) = deck("played");
        let v = video();
        let source = d.source("VID", &v);
        let mut late = Vec::new();
        for i in 0..50 {
            if !source.picture(i, false).is_some_and(|(_, exact)| exact) {
                late.push(i);
            }
            all_decoded(&d);
        }
        assert_eq!(late, [0], "the pictures that weren't there in time");
        // each decoded once, in the order they show
        let asked: Vec<u32> = c.asked.lock().iter().map(|s| (s * 25.0).round() as u32).collect();
        assert_eq!(asked, (0..50).collect::<Vec<_>>());
    }

    #[test]
    fn pictures_topped_up_ahead_stay_in_the_order_they_show() {
        let (d, v) = (VideoDeck::new(), video());
        let source = source_of(&d, &v);
        *d.started.lock() = true;
        let queued = || d.queue.lock().iter().map(|j| j.index).collect::<Vec<_>>();
        d.ask(&source, 5, true);
        // (three decoded, each off the line as the worker takes it)
        for i in 5..8 {
            d.kept.lock().put(("VID".into(), i), Arc::new(Raster::new(4, 2)), DEFAULT_BUDGET);
            d.queue.lock().retain(|j| j.index != i);
        }
        // picture 6 shows: 8 to 11 are still to be decoded, 12 comes after them
        d.ask(&source, 6, false);
        assert_eq!(queued(), [8, 9, 10, 11, 12]);
        // a second movie's picture that shows comes before those ahead of the first
        let other = Source { key: "OTHER".into(), ..source_of(&d, &v) };
        d.ask(&other, 0, true);
        assert_eq!(d.queue.lock().front().map(|j| (j.key.clone(), j.index)), Some(("OTHER".into(), 0)));
    }

    /// Two layers show one movie at two places, the canvas at rest: the picture one of them misses
    /// is still decoded though the other's is there and asks for those after it.
    #[test]
    fn a_picture_missed_stays_asked_for_while_another_layer_shows_the_movie_elsewhere() {
        let (d, v) = (VideoDeck::new(), video());
        let source = source_of(&d, &v);
        *d.started.lock() = true;
        d.kept.lock().put(("VID".into(), 40), Arc::new(Raster::new(4, 2)), DEFAULT_BUDGET);
        assert!(source.picture(3, false).is_some_and(|(_, exact)| !exact));
        assert!(source.picture(40, false).is_some_and(|(_, exact)| exact));
        let queued: Vec<u32> = d.queue.lock().iter().map(|j| j.index).collect();
        assert_eq!(queued, [3, 41, 42, 43, 44, 45, 46]);
    }

    /// The pictures kept have room for four: no more are decoded ahead than stay until they show.
    /// (Six ahead put out the ones to show next, and each was decoded several times.)
    #[test]
    fn short_of_memory_no_picture_is_decoded_twice_to_play_on() {
        let (d, c) = deck("short");
        d.set_budget(4 * 32);
        let v = video();
        let source = d.source("VID", &v);
        for i in 0..50 {
            let _ = source.picture(i, false);
            all_decoded(&d);
        }
        assert_eq!(c.decoded.load(Ordering::SeqCst), 50);
    }

    /// The canvas is told of a picture it waits for, not of those decoded ahead of it.
    #[test]
    fn only_a_picture_the_canvas_waits_for_makes_it_draw_again() {
        let (d, c) = deck("told");
        let told = Arc::new(AtomicU32::new(0));
        let t = told.clone();
        d.on_ready(move || {
            t.fetch_add(1, Ordering::SeqCst);
        });
        let v = video();
        let source = d.source("VID", &v);
        for i in 0..30 {
            let _ = source.picture(i, false);
            all_decoded(&d);
        }
        assert!(c.decoded.load(Ordering::SeqCst) >= 30);
        // (told just after the queue is empty)
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(told.load(Ordering::SeqCst), 1);
    }

    /// A movie whose last pictures the decoder can't give: those ahead aren't asked for again with
    /// every frame that comes nearer to them.
    #[test]
    fn a_picture_ahead_that_cant_be_had_is_not_asked_for_with_every_frame() {
        let (d, c) = deck("missing");
        c.none_from.store(20, Ordering::SeqCst);
        let v = video();
        let source = d.source("VID", &v);
        for i in 0..20 {
            let shown = source.picture(i, false);
            assert!(i == 0 || shown.is_some_and(|(_, exact)| exact), "{i}");
            all_decoded(&d);
        }
        // pictures 20 to 25: once each (a movie that gave pictures before is opened again and tried
        // once more)
        assert_eq!(c.decoded.load(Ordering::SeqCst), 20 + 2 * 6);
    }

    #[test]
    fn a_fast_movie_has_a_fifth_of_a_second_decoded_ahead() {
        let ahead: Vec<u32> = [0.0, 10.0, 24.0, 25.0, 30.0, 60.0, 1000.0].iter().map(|f| ahead_of(*f)).collect();
        assert_eq!(ahead, [6, 6, 6, 6, 6, 12, 24]);
    }

    #[test]
    fn pictures_past_the_budget_go_oldest_used_first() {
        let mut kept = Kept::default();
        let one = || Arc::new(Raster::new(10, 10));
        // 400 bytes each, 1000 kept at most
        kept.put(("A".into(), 1), one(), 1000);
        kept.put(("A".into(), 2), one(), 1000);
        assert!(kept.get(&("A".into(), 1)).is_some());
        kept.put(("A".into(), 3), one(), 1000);
        assert_eq!(kept.bytes, 800);
        assert!(kept.pictures.contains_key(&("A".into(), 1)) && !kept.pictures.contains_key(&("A".into(), 2)));
        // the nearest before a picture, else the first after it
        assert!(kept.nearest("A", 2).is_some_and(|p| Arc::ptr_eq(&p, &kept.pictures[&("A".into(), 1)])));
        assert!(kept.nearest("A", 0).is_some_and(|p| Arc::ptr_eq(&p, &kept.pictures[&("A".into(), 1)])));
        assert!(kept.nearest("B", 0).is_none());
    }

    #[test]
    fn a_decoded_picture_is_premultiplied_and_must_fit_its_size() {
        let p = picture(1, 1, vec![200, 100, 50, 128]);
        assert_eq!(raster_of(&p).unwrap().pixel(0, 0), [100, 50, 25, 128]);
        let short = picture(2, 1, vec![0; 4]);
        assert!(raster_of(&short).is_none());
    }

    #[test]
    fn the_memory_setting_bounds_the_movies_held_open_and_the_pictures_kept() {
        // Low, Medium, High: 2, 5, 8 movies; 256 MB, 512 MB, 1 GB of pictures; Medium otherwise
        let levels: Vec<(u32, usize)> =
            (0..4).map(|l| (decoding_memory(l).movies, decoding_memory(l).bytes >> 20)).collect();
        assert_eq!(levels, [(2, 256), (5, 512), (8, 1024), (5, 512)]);
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut slots = Slots { movies: 2, ..Slots::default() };
        assert!(slots.take("a", false, at(0)).is_empty());
        assert!(slots.take("b", false, at(10)).is_empty());
        // a used again: b is the oldest used and goes for c
        assert!(slots.take("a", false, at(20)).is_empty());
        assert_eq!(slots.take("c", false, at(30)), ["b"]);
        // a large movie counts as one, or as two on a device short of memory
        let mut big = Slots { movies: 5, ..Slots::default() };
        for (k, p) in ["a", "b", "c", "d"].iter().enumerate() {
            assert!(big.take(p, false, at(k as u64)).is_empty());
        }
        assert!(big.take("4k", true, at(10)).is_empty());
        let mut short = Slots { movies: 5, low_memory: true, ..Slots::default() };
        for (k, p) in ["a", "b", "c", "d"].iter().enumerate() {
            assert!(short.take(p, false, at(k as u64)).is_empty());
        }
        assert_eq!(short.take("4k", true, at(10)), ["a"]);
        assert_eq!(short.used(), 5);
        // let go after two seconds unused
        let mut idle = Slots::default();
        idle.take("a", false, at(0));
        idle.take("b", false, at(1500));
        assert!(idle.idle(at(1999)).is_empty());
        assert_eq!(idle.idle(at(2000)), ["a"]);
        assert_eq!(idle.idle(at(3500)), ["b"]);
    }

    #[test]
    fn the_deck_lets_go_of_movies_past_the_setting_and_pictures_past_its_bytes() {
        let (d, c) = deck("slots");
        d.set_memory(decoding_memory(0));
        let movies: Vec<Video> =
            (0..3).map(|i| Video::new(i, "v", Arc::new(vec![i as u8; 4]), (4, 2), 25.0, 2.0)).collect();
        let sources: Vec<_> = movies.iter().enumerate().map(|(i, v)| d.source(&format!("M{i}"), v)).collect();
        for s in &sources {
            assert!(s.picture(0, true).is_some());
        }
        // Low holds two open: the first movie let go when the third opened
        assert_eq!(d.open_movies().len(), 2);
        let closed = c.closed.lock().clone();
        assert_eq!(closed.len(), 1);
        assert!(closed[0].ends_with("M0.mov"), "{closed:?}");
        // the pictures kept: 32 bytes each; a budget of 40 keeps one
        d.set_memory(DecodingMemory { movies: 1, bytes: 40 });
        assert_eq!(d.kept.lock().pictures.len(), 1);
        assert_eq!(d.open_movies().len(), 1);
        assert_eq!(c.closed.lock().len(), 2);
    }

    /// A decoder that gives no picture of movies whose bytes start "none", and pictures whose
    /// pixels don't fill their size of the others.
    struct Failing;

    impl VideoDecoder for Failing {
        fn probe(&self, _path: String) -> Option<VideoFacts> {
            None
        }

        fn picture(&self, path: String, _seconds: f64) -> Option<VideoPicture> {
            let none = std::fs::read(path).is_ok_and(|b| b.starts_with(b"none"));
            (!none).then(|| picture(4, 2, vec![255; 16]))
        }

        fn sound(&self, _path: String) -> Option<SoundSamples> {
            None
        }

        fn close(&self, _path: String) {}
    }

    #[test]
    fn a_movie_whose_pictures_the_decoder_cant_give_is_told_once() {
        let d = VideoDeck::new();
        let folder = std::env::temp_dir().join(format!("tooncraft-deck-failing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        d.set_decoder(Arc::new(Failing), folder);
        let none = Video::new(1, "a", Arc::new(b"none of it".to_vec()), (4, 2), 25.0, 2.0);
        let short = Video::new(2, "b", Arc::new(b"short".to_vec()), (4, 2), 25.0, 2.0);
        // pictures asked for again and again: nothing shows, each movie told once
        for i in 0..5 {
            assert!(d.source("NONE", &none).picture(i, true).is_none());
            assert!(d.source("SHORT", &short).picture(i, true).is_none());
        }
        let told: std::collections::BTreeSet<String> = d.told.lock().iter().cloned().collect();
        assert_eq!(told.into_iter().collect::<Vec<_>>(), ["NONE", "SHORT"]);
        assert_eq!(d.kept_bytes(), 0);
    }

    /// The app away, the system clears its cache, the movie written there with it: the movie is
    /// written again. (Its file was taken to be there for good, and the video stayed blank until the
    /// app was started again.)
    #[test]
    fn a_movie_cleared_from_the_cache_while_the_app_is_away_is_written_again() {
        let (d, _) = deck("cleared");
        let v = video();
        assert!(d.source("VID", &v).picture(3, true).is_some());
        let path = d.written.lock().get("VID").cloned().unwrap();
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        d.let_go_of_pictures();
        assert!(d.source("VID", &v).picture(3, true).is_some());
        assert_eq!(std::fs::read(&path).unwrap(), b"movie");
    }

    /// A decoder whose open movies die (the system's media service gone while the app is away): none
    /// gives a picture until it is closed and opened again; and one that falls over when told to.
    #[derive(Default)]
    struct Dying {
        dead: Mutex<HashSet<String>>,
        falls: std::sync::atomic::AtomicBool,
    }

    impl VideoDecoder for Dying {
        fn probe(&self, _path: String) -> Option<VideoFacts> {
            None
        }

        fn picture(&self, path: String, _seconds: f64) -> Option<VideoPicture> {
            if self.falls.swap(false, Ordering::SeqCst) {
                std::panic::resume_unwind(Box::new("out of memory"));
            }
            let alive = !self.dead.lock().contains(&path);
            alive.then(|| picture(4, 2, vec![255; 32]))
        }

        fn sound(&self, _path: String) -> Option<SoundSamples> {
            None
        }

        fn close(&self, path: String) {
            self.dead.lock().remove(&path);
        }
    }

    fn dying(dir: &str) -> (Arc<VideoDeck>, Arc<Dying>) {
        let (d, c) = (VideoDeck::new(), Arc::new(Dying::default()));
        let folder = std::env::temp_dir().join(format!("tooncraft-deck-{dir}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        d.set_decoder(c.clone(), folder);
        (d, c)
    }

    #[test]
    fn a_movie_whose_decoder_died_while_the_app_was_away_is_opened_again() {
        let (d, c) = dying("died");
        let v = video();
        assert!(d.source("VID", &v).picture(1, true).is_some());
        let path = path_text(&d.written.lock().get("VID").cloned().unwrap());
        c.dead.lock().insert(path);
        assert!(d.source("VID", &v).picture(2, true).is_some());
    }

    #[test]
    fn a_decoder_that_falls_over_once_leaves_the_next_pictures_coming() {
        let (d, c) = dying("falls");
        let v = video();
        let source = d.source("VID", &v);
        c.falls.store(true, Ordering::SeqCst);
        let until = Instant::now() + std::time::Duration::from_secs(20);
        while !source.picture(5, false).is_some_and(|(_, exact)| exact) {
            assert!(Instant::now() < until, "the video stays blank");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!c.falls.load(Ordering::SeqCst));
    }
}
